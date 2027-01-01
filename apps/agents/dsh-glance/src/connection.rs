//! dsh-glance 的 DSH 登录交换与重连退避：读取 `~/.config/dsh-glance/launch-url`，
//! 用 token 换取会话 cookie 并写入 `session`，再把状态送给主窗口。

use crate::auth;
use crate::dsh_client::{BridgeStatus, ConnectError};
use crate::i18n;
use crate::retry::RETRY_DELAYS;
use async_channel::Sender;
use std::sync::Mutex;
use std::time::SystemTime;
use url::Url;

/// 每次请求独占一个接收端。GTK 丢弃旧接收端时，中断网络等待或退避，不保留常驻线程。
pub fn spawn(configured: Url) -> async_channel::Receiver<BridgeStatus> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new()
        .name("dsh-glance-connect".to_owned())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    log::error!("cannot build the DSH connection runtime: {error}");
                    return;
                }
            };
            runtime.block_on(async move {
                tokio::select! {
                    biased;
                    _ = sender.closed() => (),
                    _ = connect(&configured, &sender) => (),
                }
            });
        })
    {
        log::warn!("cannot spawn the DSH connection thread: {error}");
    }
    receiver
}

async fn connect(configured: &Url, sender: &Sender<BridgeStatus>) {
    let mut delays = RETRY_DELAYS.into_iter().enumerate();
    let terminal = loop {
        match connect_once(configured, sender).await {
            Ok(base) => break BridgeStatus::Connected(base),
            Err(error @ (ConnectError::Credentials(_) | ConnectError::Unauthorized)) => {
                break BridgeStatus::NeedsSetup(error);
            }
            Err(error) => {
                let Some((index, delay)) = delays.next() else {
                    break BridgeStatus::Failed(error);
                };
                if sender
                    .send(BridgeStatus::Connecting { attempt: index + 1 })
                    .await
                    .is_err()
                {
                    return;
                }
                tokio::time::sleep(delay).await;
            }
        }
    };
    if sender.send(terminal).await.is_err() {
        log::debug!("discarded superseded DSH connection result");
    }
}

async fn connect_once(
    configured: &Url,
    sender: &Sender<BridgeStatus>,
) -> Result<Url, ConnectError> {
    let launch = match auth::load_launch_url() {
        Ok(url) => Some(url),
        Err(auth::AuthError::NotFound(_)) => None,
        Err(error) => return Err(ConnectError::Credentials(error)),
    };
    let base = auth::dsh_base(launch.as_ref(), configured);
    let saved = || {
        let cookie = auth::load_session().map_err(ConnectError::Credentials)?;
        if cookie.is_valid_at(SystemTime::now()) && cookie.matches_base(&base) {
            Ok(cookie)
        } else {
            Err(ConnectError::Unauthorized)
        }
    };
    let client = http_client(&base)?;
    let (cookie, fresh) = if let Some(launch_url) = launch.as_ref() {
        match exchange(&client, launch_url).await {
            Ok(cookie) => (cookie, true),
            Err(ConnectError::Unauthorized) => (saved()?, false),
            Err(error) => return Err(error),
        }
    } else {
        (saved()?, false)
    };
    let response = client
        .get(base.clone())
        .header("Cookie", cookie.header_value())
        .send()
        .await
        .map_err(|_| ConnectError::Unreachable)?;
    check_status(response.status().as_u16())?;
    if fresh {
        // 仅提交已通过首页探测的凭据。先串行化再检查取消，旧写入不能晚于新请求落盘。
        static SAVE: Mutex<()> = Mutex::new(());
        let _guard = SAVE.lock().map_err(|_| ConnectError::Disconnected)?;
        if sender.is_closed() {
            return Err(ConnectError::Disconnected);
        }
        auth::save_session(&cookie).map_err(ConnectError::Credentials)?;
    }
    Ok(base)
}

fn check_status(status: u16) -> Result<(), ConnectError> {
    match status {
        200..=299 => Ok(()),
        401 => Err(ConnectError::Unauthorized),
        403 => Err(ConnectError::Forbidden),
        _ => Err(ConnectError::Diagnostic(i18n::t_args(
            "core.dsh.probe_failed",
            &[("status", &status.to_string())],
        ))),
    }
}

async fn exchange(
    client: &reqwest::Client,
    launch_url: &auth::LaunchUrl,
) -> Result<auth::SessionCookie, ConnectError> {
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

fn http_client(base: &Url) -> Result<reqwest::Client, ConnectError> {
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
    builder.build().map_err(|error| {
        log::error!("cannot build the DSH HTTP client: {error}");
        ConnectError::Unreachable
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_successful_probe_connects() {
        assert!(check_status(200).is_ok());
        assert!(matches!(check_status(401), Err(ConnectError::Unauthorized)));
        assert!(matches!(check_status(403), Err(ConnectError::Forbidden)));
        for status in [302, 404, 500, 503] {
            assert!(check_status(status)
                .unwrap_err()
                .to_string()
                .contains(&status.to_string()));
        }
    }
}
