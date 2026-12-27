//! dsh-glance 的 DSH 登录交换与重连退避：读取 `~/.config/dsh-glance/launch-url`，
//! 用 token 换取会话 cookie 并写入 `session`，再把状态送给主窗口。

use crate::auth;
use crate::config::Config;
use crate::dsh_client::ConnectError;
use crate::i18n::{self, Localizable};
use crate::main_window::BridgeSnapshot;
use crate::retry::{MAX_RETRIES, RETRY_DELAYS};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::SystemTime;
use url::Url;

static ACTIVE_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn spawn(config: Config, generation: u64, send: impl Fn(BridgeSnapshot) + Send + 'static) {
    ACTIVE_GENERATION.store(generation, Ordering::SeqCst);
    let result = std::thread::Builder::new()
        .name("dsh-glance-connect".to_owned())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                log::error!("cannot build the tokio runtime for DSH connection");
                return;
            };
            runtime.block_on(async move {
                let send = Arc::new(send);
                emit(&send, generation, BridgeSnapshot::Connecting { attempt: 0 });
                let mut attempt = 0usize;
                loop {
                    match connect_once(&config).await {
                        Ok(()) => {
                            emit(&send, generation, BridgeSnapshot::Connected);
                            return;
                        }
                        Err(error) => {
                            if matches!(
                                error,
                                ConnectError::Credentials(_) | ConnectError::Unauthorized
                            ) {
                                emit(
                                    &send,
                                    generation,
                                    BridgeSnapshot::NeedsSetup(error.localize()),
                                );
                                return;
                            }
                            if attempt >= MAX_RETRIES {
                                emit(&send, generation, BridgeSnapshot::Failed(error.localize()));
                                return;
                            }
                            attempt += 1;
                            emit(&send, generation, BridgeSnapshot::Connecting { attempt });
                            tokio::time::sleep(RETRY_DELAYS[attempt - 1]).await;
                            if !is_active(generation) {
                                return;
                            }
                        }
                    }
                }
            });
        });
    if let Err(error) = result {
        log::warn!("cannot spawn the DSH connection thread: {error}");
    }
}

fn is_active(generation: u64) -> bool {
    ACTIVE_GENERATION.load(Ordering::SeqCst) == generation
}

fn emit(send: &Arc<impl Fn(BridgeSnapshot)>, generation: u64, status: BridgeSnapshot) {
    if is_active(generation) {
        send(status);
    }
}

async fn connect_once(config: &Config) -> Result<(), ConnectError> {
    let launch = match auth::load_launch_url() {
        Ok(url) => Some(url),
        Err(auth::AuthError::NotFound(_)) => None,
        Err(error) => return Err(ConnectError::Credentials(error)),
    };
    let base = auth::dsh_base(launch.as_ref(), &config.dsh.url);
    let mut session = auth::load_session()
        .ok()
        .filter(|cookie| cookie.is_valid_at(SystemTime::now()) && cookie.matches_base(&base));
    if let Some(launch_url) = launch.as_ref() {
        match exchange(launch_url).await {
            Ok(cookie) => {
                auth::save_session(&cookie).map_err(ConnectError::Credentials)?;
                session = Some(cookie);
            }
            Err(ConnectError::Unauthorized) if session.is_some() => {}
            Err(error) => return Err(error),
        }
    }
    let Some(cookie) = session else {
        return Err(ConnectError::Unauthorized);
    };
    let client = http_client(&base);
    let response = client
        .get(base.clone())
        .header("Cookie", cookie.header_value())
        .send()
        .await
        .map_err(|_| ConnectError::Unreachable)?;
    match response.status().as_u16() {
        401 => Err(ConnectError::Unauthorized),
        403 => Err(ConnectError::Forbidden),
        _ => Ok(()),
    }
}

async fn exchange(launch_url: &auth::LaunchUrl) -> Result<auth::SessionCookie, ConnectError> {
    let client = http_client(launch_url.base_url());
    let response = client
        .get(launch_url.launch_url())
        .send()
        .await
        .map_err(|_| ConnectError::Unreachable)?;
    match response.status().as_u16() {
        303 => {
            let now = SystemTime::now();
            for value in response.headers().get_all(reqwest::header::SET_COOKIE) {
                let Ok(value) = value.to_str() else {
                    continue;
                };
                if let Ok(cookie) = auth::parse_session_cookie(value, now) {
                    if cookie.matches_base(launch_url.base_url()) {
                        return Ok(cookie);
                    }
                }
            }
            Err(auth::AuthError::InvalidCookie.into())
        }
        401 => Err(ConnectError::Unauthorized),
        status => Err(ConnectError::Diagnostic(i18n::t_args(
            "core.dsh.exchange_failed",
            &[("status", &status.to_string())],
        ))),
    }
}

fn http_client(base: &Url) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(format!("dsh-glance/{}", env!("CARGO_PKG_VERSION")));
    if base.host_str().is_some_and(|host| {
        host == "localhost" || host.starts_with("127.") || host == "[::1]" || host == "::1"
    }) {
        builder = builder.no_proxy();
    }
    builder.build().expect("the reqwest configuration is valid")
}
