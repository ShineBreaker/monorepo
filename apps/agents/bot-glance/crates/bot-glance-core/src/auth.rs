use crate::i18n::{self, Localizable, LocalizedMessage};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

/// 登录 URL 与会话 cookie 都远小于此值，超限即视为异常文件。
const PRIVATE_FILE_LIMIT: u64 = 8192;
const COOKIE_PREFIX: &str = "dsh-auth-";
/// `dsh-auth-` 之后是 authority 的 SHA-256 的无填充 base64url，恰好 43 个字符。
const COOKIE_NAME_BODY_LENGTH: usize = 43;
const STARTUP_LINE_PREFIX: &str = "dsh web:";

#[derive(Clone, Eq, PartialEq)]
pub struct LaunchUrl {
    base_url: Url,
    token: String,
}

impl LaunchUrl {
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// `dsh web` 启动行打印的完整登录 URL；登录交换请求的就是它。
    pub fn launch_url(&self) -> Url {
        let mut url = self.base_url.clone();
        url.query_pairs_mut().append_pair("token", &self.token);
        url
    }

    pub fn endpoint_url(&self, endpoint: &str) -> Result<Url, url::ParseError> {
        self.base_url.join(endpoint)
    }

    pub fn redacted_url(&self) -> String {
        format!("{}?token={}", self.base_url, redact(&self.token))
    }
}

impl fmt::Debug for LaunchUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LaunchUrl")
            .field("url", &self.redacted_url())
            .field("token", &redact(&self.token))
            .finish()
    }
}

/// 此刻 DSH 的基址：最近一次粘贴的启动行最能代表它当前的地址（例如端口变了），
/// 启动行读不出来时才用配置。连接桥和主窗口的页面共用这一条规则，才不会出现
/// 桥接已经连上了新地址、页面却还在加载旧地址。
pub fn dsh_base(launch_url: Option<&LaunchUrl>, configured: &Url) -> Url {
    launch_url.map_or_else(|| configured.clone(), |launch| launch.base_url().clone())
}

/// DSH 登录交换签发的浏览器会话 cookie（owner Peer）。签名密钥由 DSH 持久保存，
/// 因此 DSH 重启后它依然有效，不需要新的 launch token。
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionCookie {
    name: String,
    value: String,
    expires_at: u64,
}

impl SessionCookie {
    pub fn header_value(&self) -> String {
        format!("{}={}", self.name, self.value)
    }

    pub fn is_valid_at(&self, now: SystemTime) -> bool {
        UNIX_EPOCH
            .checked_add(Duration::from_secs(self.expires_at))
            .is_some_and(|expires| now < expires)
    }

    /// 这个 cookie 是否为 `base` 的 authority 签发；DSH 按 `host:port` 区分会话，
    /// 给别的地址签发的 cookie 既不会生效，也不该被发出去。
    pub fn matches_base(&self, base: &Url) -> bool {
        self.name == session_cookie_name(base)
    }

    /// 还原成 DSH 签发时的 `Set-Cookie` 头，供 WebView 的 cookie 存储按标准规则解析
    /// （没有 Domain 属性，因此只回应这一个主机）。
    pub fn set_cookie_header(&self, base: &Url) -> String {
        let remaining = self
            .expires_at
            .saturating_sub(unix_seconds(SystemTime::now()))
            .max(1);
        let secure = if base.scheme() == "https" {
            "; Secure"
        } else {
            ""
        };
        format!(
            "{}={}; Max-Age={remaining}; Path=/; HttpOnly; SameSite=Strict{secure}",
            self.name, self.value
        )
    }
}

impl fmt::Debug for SessionCookie {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionCookie")
            .field("name", &self.name)
            .field("value", &"***")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug)]
pub enum AuthError {
    NotFound(PathBuf),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    UnsafePermissions(PathBuf),
    WrongOwner(PathBuf),
    TooLarge(PathBuf),
    /// 凭据位置上不是普通文件（目录、命名管道、设备等）。
    NotRegularFile(PathBuf),
    /// 既没有可用的 `XDG_CONFIG_HOME` 也没有可用的 `HOME`。
    NoConfigDir,
    InvalidContent,
    InvalidUrl,
    InvalidSession,
    InvalidCookie,
    Serialize(serde_json::Error),
}

impl Localizable for AuthError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::NotFound(path) => {
                LocalizedMessage::new("mw.auth.not_found").text("path", path.display().to_string())
            }
            Self::Io { path, source } => LocalizedMessage::new("mw.auth.io")
                .text("path", path.display().to_string())
                .text("source", source.to_string()),
            Self::UnsafePermissions(path) => LocalizedMessage::new("mw.auth.unsafe_permissions")
                .text("path", path.display().to_string()),
            Self::WrongOwner(path) => LocalizedMessage::new("mw.auth.wrong_owner")
                .text("path", path.display().to_string()),
            Self::TooLarge(path) => {
                LocalizedMessage::new("mw.auth.too_large").text("path", path.display().to_string())
            }
            Self::NotRegularFile(path) => LocalizedMessage::new("mw.auth.not_regular_file")
                .text("path", path.display().to_string()),
            Self::NoConfigDir => LocalizedMessage::new("mw.auth.no_config_dir"),
            Self::InvalidContent => LocalizedMessage::new("mw.auth.invalid_content"),
            Self::InvalidUrl => LocalizedMessage::new("mw.auth.invalid_url"),
            Self::InvalidSession => LocalizedMessage::new("mw.auth.invalid_session"),
            Self::InvalidCookie => LocalizedMessage::new("mw.auth.invalid_cookie"),
            Self::Serialize(error) => {
                LocalizedMessage::new("mw.auth.serialize").text("error", error.to_string())
            }
        }
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 日志兼容：Display 固定输出英文技术诊断，不随界面语言变化。
        formatter.write_str(&self.localize().render(i18n::Locale::En))
    }
}

impl Error for AuthError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Serialize(error) => Some(error),
            Self::NotFound(_)
            | Self::UnsafePermissions(_)
            | Self::WrongOwner(_)
            | Self::TooLarge(_)
            | Self::NotRegularFile(_)
            | Self::NoConfigDir
            | Self::InvalidContent
            | Self::InvalidUrl
            | Self::InvalidSession
            | Self::InvalidCookie => None,
        }
    }
}

pub fn launch_url_path() -> Result<PathBuf, AuthError> {
    Ok(config_dir()?.join("launch-url"))
}

pub fn session_path() -> Result<PathBuf, AuthError> {
    Ok(config_dir()?.join("session"))
}

/// 应用配置目录：`$XDG_CONFIG_HOME/bot-glance`，未设置时是 `~/.config/bot-glance`。
/// 空值或相对路径都算没有可用的配置目录：凭据不能落在随当前目录漂移的位置。
pub fn config_dir() -> Result<PathBuf, AuthError> {
    app_config_dir("bot-glance")
}

/// DSH 前端 dsh-glance 的配置目录：`$XDG_CONFIG_HOME/dsh-glance`。
/// DSH 外观插件会把登录启动行同步到这里，bot-glance 的 DSH 后端可只读回退到这份凭据。
pub fn frontend_config_dir() -> Result<PathBuf, AuthError> {
    app_config_dir("dsh-glance")
}

fn app_config_dir(name: &str) -> Result<PathBuf, AuthError> {
    config_dir_named_from(
        name,
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

fn config_dir_named_from(
    name: &str,
    config_home: Option<OsString>,
    home: Option<OsString>,
) -> Result<PathBuf, AuthError> {
    absolute_dir(config_home)
        .or_else(|| absolute_dir(home).map(|home| home.join(".config")))
        .ok_or(AuthError::NoConfigDir)
        .map(|config_home| config_home.join(name))
}

#[cfg(test)]
fn config_dir_from(
    config_home: Option<OsString>,
    home: Option<OsString>,
) -> Result<PathBuf, AuthError> {
    config_dir_named_from("bot-glance", config_home, home)
}

/// DSH 连接实际读取的 launch-url：优先 bot-glance 自己的凭据；缺失时只读回退到
/// dsh-glance 的自动同步文件。写操作仍固定落到 bot-glance 自己的路径。
pub fn resolve_launch_url_path() -> Result<PathBuf, AuthError> {
    let own = launch_url_path()?;
    if own.is_file() {
        return Ok(own);
    }
    let frontend = frontend_config_dir()?.join("launch-url");
    if frontend.is_file() {
        return Ok(frontend);
    }
    Ok(own)
}

/// 与 [`resolve_launch_url_path`] 选中的配置目录配套的 session 路径。
pub fn resolve_session_path() -> Result<PathBuf, AuthError> {
    let Some(directory) = resolve_launch_url_path()?.parent().map(Path::to_path_buf) else {
        return session_path();
    };
    Ok(directory.join("session"))
}

fn absolute_dir(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// DSH 给会话 cookie 取的名字：`dsh-auth-` 加 authority 的 SHA-256 无填充 base64url。
/// authority 与 DSH 的 `requestAudience` 一致，取自请求的 `Host` 头；
/// HTTPS 下带协议（origin），HTTP 下只有主机名加非默认端口。
pub fn session_cookie_name(base: &Url) -> String {
    let mut authority = String::from(base.host_str().unwrap_or_default());
    if let Some(port) = base.port() {
        authority.push(':');
        authority.push_str(&port.to_string());
    }
    if base.scheme() == "https" {
        authority = format!("https://{authority}");
    }
    format!(
        "{COOKIE_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(authority))
    )
}

pub fn load_launch_url() -> Result<LaunchUrl, AuthError> {
    load_launch_url_from_path(launch_url_path()?)
}

pub fn load_launch_url_from_path(path: impl AsRef<Path>) -> Result<LaunchUrl, AuthError> {
    let content = read_private(path.as_ref())?;
    let trimmed = content.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(AuthError::InvalidContent);
    }
    parse_launch_url(trimmed)
}

/// 校验并保存用户提供的登录 URL（可整行粘贴 `dsh web` 的启动行）。
pub fn save_launch_url(value: &str) -> Result<LaunchUrl, AuthError> {
    save_launch_url_to_path(launch_url_path()?, value)
}

pub fn save_launch_url_to_path(
    path: impl AsRef<Path>,
    value: &str,
) -> Result<LaunchUrl, AuthError> {
    if value.trim().chars().any(char::is_control) {
        return Err(AuthError::InvalidContent);
    }
    let launch_url = parse_launch_url(value.trim())?;
    write_private(path.as_ref(), &format!("{}\n", launch_url.launch_url()))?;
    Ok(launch_url)
}

pub fn load_session() -> Result<SessionCookie, AuthError> {
    load_session_from_path(session_path()?)
}

pub fn load_session_from_path(path: impl AsRef<Path>) -> Result<SessionCookie, AuthError> {
    let content = read_private(path.as_ref())?;
    let cookie: SessionCookie =
        serde_json::from_str(content.trim()).map_err(|_| AuthError::InvalidSession)?;
    // 这个文件只该是 bot-glance 自己写的；读出来不是 DSH 会话 cookie 的形状，就当它坏了。
    if !is_cookie_name(&cookie.name) || !is_cookie_value(&cookie.value) {
        return Err(AuthError::InvalidSession);
    }
    Ok(cookie)
}

pub fn save_session(cookie: &SessionCookie) -> Result<(), AuthError> {
    save_session_to_path(session_path()?, cookie)
}

pub fn save_session_to_path(
    path: impl AsRef<Path>,
    cookie: &SessionCookie,
) -> Result<(), AuthError> {
    let mut document = serde_json::to_string(cookie).map_err(AuthError::Serialize)?;
    document.push('\n');
    write_private(path.as_ref(), &document)
}

/// 从登录交换响应的 `Set-Cookie` 解析会话 cookie；DSH 总是以 `Max-Age` 给出绝对寿命。
pub fn parse_session_cookie(set_cookie: &str, now: SystemTime) -> Result<SessionCookie, AuthError> {
    let mut attributes = set_cookie.split(';');
    let pair = attributes.next().unwrap_or_default().trim();
    let (name, value) = pair
        .split_once('=')
        .filter(|(name, value)| is_cookie_name(name) && is_cookie_value(value))
        .ok_or(AuthError::InvalidCookie)?;
    let max_age = attributes
        .filter_map(|attribute| attribute.trim().strip_prefix("Max-Age="))
        .find_map(|value| value.parse::<u64>().ok())
        .ok_or(AuthError::InvalidCookie)?;
    let expires_at = unix_seconds(now)
        .checked_add(max_age)
        .ok_or(AuthError::InvalidCookie)?;
    Ok(SessionCookie {
        name: name.to_owned(),
        value: value.to_owned(),
        expires_at,
    })
}

/// 凭据只能来自当前用户独占的普通文件，拒绝符号链接与组/其他用户可读的权限位。
fn read_private(path: &Path) -> Result<String, AuthError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK：只读打开命名管道会一直等到有写入方，带上它才能打开后按类型拒绝。
        // 普通文件上这个标志没有作用，不必清除。
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            AuthError::NotFound(path.to_owned())
        } else {
            io_error(path, source)
        }
    })?;
    let metadata = file.metadata().map_err(|source| io_error(path, source))?;
    if metadata.len() > PRIVATE_FILE_LIMIT {
        return Err(AuthError::TooLarge(path.to_owned()));
    }
    if !metadata.is_file() {
        return Err(AuthError::NotRegularFile(path.to_owned()));
    }
    validate_file_metadata(path, &metadata)?;

    let mut content = String::new();
    file.take(PRIVATE_FILE_LIMIT + 1)
        .read_to_string(&mut content)
        .map_err(|source| io_error(path, source))?;
    if content.len() as u64 > PRIVATE_FILE_LIMIT {
        return Err(AuthError::TooLarge(path.to_owned()));
    }
    Ok(content)
}

/// 先写同目录的 0600 临时文件，落盘后再重命名，避免中途崩溃留下半截凭据。
fn write_private(path: &Path, contents: &str) -> Result<(), AuthError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|source| io_error(path, source))?;
        }
    }
    // 临时名带上进程号与纳秒时间：并发保存或此前崩溃留下的同名文件不会被覆盖，也不会被误删。
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let temporary = path.with_extension(format!("tmp-{}-{nanos}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // 没创建成功就不是我们的文件，不能删。
    let mut file = options
        .open(&temporary)
        .map_err(|source| io_error(path, source))?;
    // 此后临时文件归本次调用所有，任何失败都要清掉它。
    let written = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, path));
    drop(file);
    if let Err(source) = written {
        let _ = fs::remove_file(&temporary);
        return Err(io_error(path, source));
    }
    // 目录项也要落盘，崩溃后重命名的结果才不会丢；做不到时凭据已可用，只是持久性没有保证。
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        if let Err(error) = fs::File::open(parent).and_then(|directory| directory.sync_all()) {
            log::warn!(
                "could not flush {} after saving a credential: {error}",
                parent.display()
            );
        }
    }
    Ok(())
}

fn io_error(path: &Path, source: io::Error) -> AuthError {
    AuthError::Io {
        path: path.to_owned(),
        source,
    }
}

fn validate_file_metadata(path: &Path, metadata: &fs::Metadata) -> Result<(), AuthError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 {
            return Err(AuthError::UnsafePermissions(path.to_owned()));
        }
        // SAFETY: geteuid() takes no arguments, has no preconditions, and cannot fail.
        let euid = unsafe { libc::geteuid() };
        if metadata.uid() != euid {
            return Err(AuthError::WrongOwner(path.to_owned()));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, metadata);
    }
    Ok(())
}

/// 校验 HTTP(S) 基址并保证以 `/` 结尾，才能可靠地拼接 `api/...` 这类相对端点。
pub fn parse_base_url(value: &str) -> Result<Url, AuthError> {
    let mut url = Url::parse(value).map_err(|_| AuthError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AuthError::InvalidUrl);
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| AuthError::InvalidUrl)?
            .push("");
    }
    Ok(url)
}

fn parse_launch_url(value: &str) -> Result<LaunchUrl, AuthError> {
    // 允许整行粘贴启动行，省去手工截取 URL。
    let value = value
        .strip_prefix(STARTUP_LINE_PREFIX)
        .map(str::trim)
        .unwrap_or(value);
    let mut url = Url::parse(value).map_err(|_| AuthError::InvalidUrl)?;

    let mut token = None;
    let mut count = 0;
    for (key, value) in url.query_pairs() {
        count += 1;
        if key == "token" {
            token = Some(value.into_owned());
        }
    }
    let token = token
        .filter(|token| !token.is_empty())
        .ok_or(AuthError::InvalidUrl)?;
    if count != 1 || !token.bytes().all(is_base64url_byte) {
        return Err(AuthError::InvalidUrl);
    }

    url.set_query(None);
    Ok(LaunchUrl {
        base_url: parse_base_url(url.as_str())?,
        token,
    })
}

/// 日志只保留 token 末 4 位，例如 `?token=***a1b2`。
fn redact(secret: &str) -> String {
    let visible = match secret.char_indices().nth_back(3) {
        Some((index, _)) => &secret[index..],
        None => secret,
    };
    format!("***{visible}")
}

/// 给准备写日志的任意文本打码：`token=<secret>` 的值，以及 `dsh-auth-<name>=<value>`
/// 的 cookie 值。已经打过码的文本再过一遍不会变化。
pub fn redact_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let token = rest.find("token=").map(|at| at + "token=".len());
        let cookie = rest
            .find(COOKIE_PREFIX)
            .and_then(|at| rest[at..].find('=').map(|equals| at + equals + 1));
        let Some(start) = [token, cookie].into_iter().flatten().min() else {
            break;
        };
        let secret = &rest[start..];
        let length = secret
            .find(|character: char| {
                !character.is_ascii() || !(is_base64url_byte(character as u8) || character == '.')
            })
            .unwrap_or(secret.len());
        output.push_str(&rest[..start]);
        if length == 0 {
            // 模式后面没有值（或已是打码形式），跳过模式本身继续找。
            rest = secret;
            continue;
        }
        output.push_str(&redact(&secret[..length]));
        rest = &secret[length..];
    }
    output.push_str(rest);
    output
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn is_base64url(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(is_base64url_byte)
}

fn is_base64url_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn is_cookie_name(name: &str) -> bool {
    name.strip_prefix(COOKIE_PREFIX)
        .is_some_and(|body| body.len() == COOKIE_NAME_BODY_LENGTH && is_base64url(body))
}

/// DSH 签发的值形如 `v1.<payload>.<hmac>`；三段均为 base64url，不可能夹带 cookie 分隔符。
fn is_cookie_value(value: &str) -> bool {
    let Some((version, remainder)) = value.split_once('.') else {
        return false;
    };
    let Some((payload, signature)) = remainder.rsplit_once('.') else {
        return false;
    };
    matches!(version, "v1" | "v2") && is_base64url(payload) && is_base64url(signature)
}

#[cfg(all(test, unix))]
mod tests {
    use super::{
        config_dir_from, load_launch_url_from_path, load_session_from_path, parse_session_cookie,
        save_launch_url_to_path, save_session_to_path, session_path, AuthError, LaunchUrl,
    };
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, UNIX_EPOCH};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("bot-glance-auth-{}-{id}", std::process::id()))
            .join("launch-url")
    }

    fn write_private(path: &Path, value: &str) {
        fs::create_dir_all(path.parent().expect("temporary auth parent"))
            .expect("create temporary auth directory");
        fs::write(path, value).expect("write credential fixture");
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .expect("set private file permissions");
    }

    fn remove_temp(path: &Path) {
        fs::remove_dir_all(path.parent().expect("temporary auth parent"))
            .expect("remove temporary auth directory");
    }

    fn now() -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    fn private_mode(path: &Path) -> u32 {
        fs::metadata(path)
            .expect("credential file metadata")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn default_paths_live_in_the_application_config_directory() {
        let path = super::launch_url_path().expect("a configuration directory exists");
        assert!(path.is_absolute() && path.ends_with("bot-glance/launch-url"));
        assert!(session_path()
            .expect("a configuration directory exists")
            .ends_with("bot-glance/session"));
    }

    #[test]
    fn the_config_directory_needs_an_absolute_base() {
        let dsh = |base: &str| Some(PathBuf::from(base).join("bot-glance"));
        assert_eq!(
            config_dir_from(Some("/xdg".into()), Some("/home".into())).ok(),
            dsh("/xdg")
        );
        // 空值与相对路径按 XDG 规范视为未设置，回退到 ~/.config。
        assert_eq!(
            config_dir_from(Some("relative".into()), Some("/home".into())).ok(),
            dsh("/home/.config")
        );
        for (config_home, home) in [
            (Some("".into()), Some("relative".into())),
            (None, Some("".into())),
            (None, None),
        ] {
            assert!(matches!(
                config_dir_from(config_home, home),
                Err(AuthError::NoConfigDir)
            ));
        }
    }

    /// 参考值由 Python `hashlib` + `base64.urlsafe_b64encode` 独立算出。
    #[test]
    fn cookie_names_match_the_dsh_authority_hash() {
        for (base, expected) in [
            (
                "http://127.0.0.1:3080/",
                "dsh-auth-VPhEEcLKeqRDBoBalzN2Nm7CnfxKhLE00pKIDWxt1sw",
            ),
            (
                "http://localhost:3080/",
                "dsh-auth-3P1npbr6A0WZtg9fc6pvzzRV6z81xhUb9pbaqG9fjUc",
            ),
            (
                "https://dsh.example/",
                "dsh-auth-sQFYIdIORPACQA0-VOqtf-TfLSJbcm61I7h61N9LycY",
            ),
            (
                "https://dsh.example:8443/",
                "dsh-auth-RdbqyR3Ptu8Iuzu4U33k1sXvaM3iYaRncdyBuI-eLUg",
            ),
            (
                "http://[::1]:3080/",
                "dsh-auth-u3llDp9p7hxCIXlfSqfynIw5dXxyqT8JjHLEjp4x0DY",
            ),
        ] {
            let base = url::Url::parse(base).expect("a valid base URL");
            assert_eq!(super::session_cookie_name(&base), expected, "{base}");
        }
    }

    /// 真实的 Set-Cookie 行（来自 DSH 的登录交换）。
    const DSH_SET_COOKIE: &str = "dsh-auth-VPhEEcLKeqRDBoBalzN2Nm7CnfxKhLE00pKIDWxt1sw=v1.eyJhIjoxfQ.c2lnbmF0dXJl; Max-Age=2592000; Path=/; HttpOnly; SameSite=Strict";

    #[test]
    fn a_cookie_only_answers_for_the_authority_that_issued_it() {
        let cookie =
            parse_session_cookie(DSH_SET_COOKIE, now()).expect("parse the Set-Cookie header");
        let base = |value: &str| url::Url::parse(value).expect("a valid base URL");
        assert!(cookie.matches_base(&base("http://127.0.0.1:3080/")));
        assert!(cookie.matches_base(&base("http://127.0.0.1:3080/mounted/")));
        // 端口、主机名拼写、协议或凭据路径上的任何一个不同，都是另一套会话。
        for other in [
            "http://127.0.0.1:3081/",
            "http://localhost:3080/",
            "https://127.0.0.1:3080/",
            "http://127.0.0.1/",
        ] {
            assert!(!cookie.matches_base(&base(other)), "{other}");
        }
    }

    #[test]
    fn the_set_cookie_header_keeps_the_attributes_dsh_issues() {
        let base = |value: &str| url::Url::parse(value).expect("a valid base URL");
        // 寿命从此刻起算：断言不依赖日历，哪一天跑都成立。
        let cookie = parse_session_cookie(DSH_SET_COOKIE, std::time::SystemTime::now())
            .expect("parse the Set-Cookie header");

        // 剩余寿命是个正数；其余属性与 DSH 签发时逐项一致。
        let header = cookie.set_cookie_header(&base("http://127.0.0.1:3080/"));
        let (pair, attributes) = header.split_once("; ").unwrap();
        assert_eq!(
            pair,
            "dsh-auth-VPhEEcLKeqRDBoBalzN2Nm7CnfxKhLE00pKIDWxt1sw=v1.eyJhIjoxfQ.c2lnbmF0dXJl"
        );
        let attributes: Vec<&str> = attributes.split("; ").collect();
        let remaining: u64 = attributes[0]
            .strip_prefix("Max-Age=")
            .and_then(|value| value.parse().ok())
            .expect("Max-Age comes first");
        // 剩余寿命就是 DSH 给的 Max-Age，前后读表最多差一秒。
        assert!((2_592_000i64 - remaining as i64).abs() <= 1);
        assert_eq!(&attributes[1..], ["Path=/", "HttpOnly", "SameSite=Strict"]);
        assert!(!header.contains("Domain="), "the cookie stays host-only");

        let header = cookie.set_cookie_header(&base("https://dsh.example/"));
        assert!(header.ends_with("SameSite=Strict; Secure"));
    }

    #[test]
    fn named_pipes_and_directories_are_rejected_without_blocking() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary auth parent"))
            .expect("create temporary auth directory");
        let c_path = std::ffi::CString::new(path.as_os_str().to_string_lossy().as_bytes())
            .expect("a valid path");
        // SAFETY: c_path 以 NUL 结尾，且指向一个此刻还不存在的路径。
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);

        let probe_path = path.clone();
        let probe = std::thread::spawn(move || load_launch_url_from_path(&probe_path));
        let outcome = probe.join().expect("reading a named pipe must not block");
        assert!(
            matches!(outcome, Err(AuthError::NotRegularFile(_))),
            "{outcome:?}"
        );
        fs::remove_file(&path).expect("remove the named pipe");

        fs::create_dir(&path).expect("create a directory at the credential location");
        assert!(matches!(
            load_launch_url_from_path(&path),
            Err(AuthError::NotRegularFile(_))
        ));
        remove_temp(&path);
    }

    #[test]
    fn concurrent_saves_leave_no_temporary_files_behind() {
        let path = temp_file();
        let cookie =
            parse_session_cookie(DSH_SET_COOKIE, now()).expect("parse the Set-Cookie header");
        let workers: Vec<_> = (0..16)
            .map(|index| {
                let path = path.clone();
                let mut cookie = cookie.clone();
                cookie.expires_at += index;
                std::thread::spawn(move || save_session_to_path(&path, &cookie))
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .expect("a saving thread")
                .expect("save succeeds");
        }
        let mut entries: Vec<_> = fs::read_dir(path.parent().expect("temporary auth parent"))
            .expect("list the credential directory")
            .map(|entry| entry.expect("a directory entry").file_name())
            .collect();
        entries.sort();
        assert_eq!(entries, [std::ffi::OsString::from("launch-url")]);
        assert_eq!(
            load_session_from_path(&path)
                .expect("reload session cookie")
                .name,
            cookie.name
        );
        remove_temp(&path);
    }

    #[test]
    fn missing_credential_files_return_specific_errors() {
        assert!(matches!(
            load_launch_url_from_path(temp_file()),
            Err(AuthError::NotFound(_))
        ));
        assert!(matches!(
            load_session_from_path(temp_file()),
            Err(AuthError::NotFound(_))
        ));
    }

    #[test]
    fn rejects_files_readable_by_group_or_other_users() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary auth parent"))
            .expect("create temporary auth directory");
        fs::write(&path, "http://127.0.0.1:3080/?token=private").expect("write launch URL fixture");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
            .expect("set fixture permissions");
        assert!(matches!(
            load_launch_url_from_path(&path),
            Err(AuthError::UnsafePermissions(_))
        ));
        assert!(matches!(
            load_session_from_path(&path),
            Err(AuthError::UnsafePermissions(_))
        ));
        remove_temp(&path);
    }

    #[test]
    fn parses_launch_url_and_keeps_tokens_out_of_debug_output() {
        let path = temp_file();
        write_private(&path, "https://dsh.example/mounted/?token=private-token\n");
        let launch_url = load_launch_url_from_path(&path).expect("read launch URL");
        assert_eq!(
            launch_url.base_url().as_str(),
            "https://dsh.example/mounted/"
        );
        assert_eq!(launch_url.token(), "private-token");
        assert_eq!(
            launch_url.launch_url().as_str(),
            "https://dsh.example/mounted/?token=private-token"
        );
        assert_eq!(
            launch_url
                .endpoint_url("api/session/create")
                .unwrap()
                .as_str(),
            "https://dsh.example/mounted/api/session/create"
        );
        let debug = format!("{launch_url:?}");
        assert!(debug.contains("token=***oken"));
        assert!(!debug.contains("private-token"));
        assert_eq!(
            launch_url.redacted_url(),
            "https://dsh.example/mounted/?token=***oken"
        );
        remove_temp(&path);
    }

    #[test]
    fn rejects_unsupported_or_ambiguous_urls() {
        for value in [
            "file:///tmp/?token=secret",
            "https://example.test/?token=secret&token=second",
            "http://example.test/?token=secret&mode=extra",
            "http://example.test/?token=",
            "http://example.test/?token=secret#fragment",
            "http://user@example.test/?token=secret",
            "http://example.test/?token=bad%20token",
        ] {
            assert!(super::parse_launch_url(value).is_err(), "{value}");
        }
    }

    #[test]
    fn accepts_the_dsh_web_startup_line_verbatim() {
        let path = temp_file();
        let launch_url = save_launch_url_to_path(
            &path,
            "  dsh web: http://127.0.0.1:3080/ui/?token=AbC_123-xyz\n",
        )
        .expect("save a pasted startup line");
        assert_eq!(launch_url.base_url().as_str(), "http://127.0.0.1:3080/ui/");
        assert_eq!(launch_url.token(), "AbC_123-xyz");
        assert_eq!(
            fs::read_to_string(&path).expect("saved launch URL"),
            "http://127.0.0.1:3080/ui/?token=AbC_123-xyz\n"
        );
        assert_eq!(private_mode(&path), 0o600);
        remove_temp(&path);
    }

    #[test]
    fn login_exchange_cookie_is_parsed_and_stored_privately() {
        let cookie = parse_session_cookie(
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=v1.eyJhIjoxfQ.c2lnbmF0dXJl; Max-Age=2592000; Path=/; Expires=Wed, 13 Jan 2027 04:45:44 GMT; HttpOnly; SameSite=Strict",
            now(),
        )
        .expect("parse the Set-Cookie header");
        assert_eq!(
            cookie.header_value(),
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=v1.eyJhIjoxfQ.c2lnbmF0dXJl"
        );
        assert_eq!(cookie.expires_at, 1_800_000_000 + 2_592_000);
        assert!(cookie.is_valid_at(now() + Duration::from_secs(2_592_000 - 1)));
        assert!(!cookie.is_valid_at(now() + Duration::from_secs(2_592_000)));
        assert!(!format!("{cookie:?}").contains("c2lnbmF0dXJl"));

        let path = temp_file();
        save_session_to_path(&path, &cookie).expect("save session cookie");
        assert_eq!(private_mode(&path), 0o600);
        assert_eq!(
            load_session_from_path(&path).expect("reload session cookie"),
            cookie
        );
        remove_temp(&path);
    }

    #[test]
    fn rejects_cookies_that_dsh_would_never_issue() {
        for header in [
            "session=abc; Max-Age=60",
            "dsh-auth-short=v1.abc.sig; Max-Age=60",
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=abc; Max-Age=60",
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=v1.a.b.c; Max-Age=60",
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=v1.a.b; Path=/",
            "dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw=v1.a.b; Max-Age=soon",
        ] {
            assert!(
                matches!(
                    parse_session_cookie(header, now()),
                    Err(AuthError::InvalidCookie)
                ),
                "{header}"
            );
        }
    }

    #[test]
    fn malformed_session_files_are_reported() {
        let path = temp_file();
        for content in [
            "{\"name\":\"dsh-auth-x\"}\n",
            // 字段齐全，但不是 DSH 会话 cookie 的形状：值里夹带了 cookie 的属性分隔符。
            concat!(
                "{\"name\":\"dsh-auth-w3iJaA6qw3qDSBs2Itl-h4S-Y-ZeYCC-N_iZO-eI_qw\",",
                "\"value\":\"v1.a.b; Path=/\",\"expires_at\":1802592000}\n"
            ),
        ] {
            write_private(&path, content);
            assert!(
                matches!(
                    load_session_from_path(&path),
                    Err(AuthError::InvalidSession)
                ),
                "{content}"
            );
        }
        remove_temp(&path);
    }

    #[test]
    fn constructs_browser_launch_url_without_changing_mount_path() {
        let launch_url = LaunchUrl {
            base_url: url::Url::parse("http://127.0.0.1:3080/dsh/").expect("base URL"),
            token: "token".to_owned(),
        };
        assert_eq!(
            launch_url.launch_url().as_str(),
            "http://127.0.0.1:3080/dsh/?token=token"
        );
        let short = LaunchUrl {
            base_url: url::Url::parse("http://127.0.0.1:3080/").expect("base URL"),
            token: "ab".to_owned(),
        };
        assert_eq!(short.redacted_url(), "http://127.0.0.1:3080/?token=***ab");
    }

    #[test]
    fn redact_text_masks_tokens_and_cookies_inside_log_lines() {
        let line = "GET http://127.0.0.1:3080/?token=AbCdEfGhIjKlMnOp 失败; Cookie: dsh-auth-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=v1.eyJhIjoxfQ.c2lnbmF0dXJl; Path=/; token= 空值 token=&x=1";
        let redacted = super::redact_text(line);

        assert_eq!(
            redacted,
            "GET http://127.0.0.1:3080/?token=***MnOp 失败; Cookie: dsh-auth-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=***dXJl; Path=/; token= 空值 token=&x=1"
        );
        assert_eq!(super::redact_text(&redacted), redacted, "打码必须是幂等的");
        assert_eq!(
            super::redact_text("没有任何凭据的普通日志"),
            "没有任何凭据的普通日志"
        );
    }

    #[test]
    fn auth_errors_localize_with_paths_and_bilingual_reasons() {
        use crate::i18n::{Locale, Localizable};
        let path = PathBuf::from("/tmp/bot-glance/session");
        let cases = [
            (AuthError::NotFound(path.clone()), "mw.auth.not_found"),
            (
                AuthError::Io {
                    path: path.clone(),
                    source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
                },
                "mw.auth.io",
            ),
            (
                AuthError::UnsafePermissions(path.clone()),
                "mw.auth.unsafe_permissions",
            ),
            (AuthError::WrongOwner(path.clone()), "mw.auth.wrong_owner"),
            (AuthError::TooLarge(path.clone()), "mw.auth.too_large"),
            (
                AuthError::NotRegularFile(path.clone()),
                "mw.auth.not_regular_file",
            ),
            (AuthError::NoConfigDir, "mw.auth.no_config_dir"),
            (AuthError::InvalidContent, "mw.auth.invalid_content"),
            (AuthError::InvalidUrl, "mw.auth.invalid_url"),
            (AuthError::InvalidSession, "mw.auth.invalid_session"),
            (AuthError::InvalidCookie, "mw.auth.invalid_cookie"),
            (
                AuthError::Serialize(
                    serde_json::from_str::<i32>("not-json").expect_err("invalid JSON"),
                ),
                "mw.auth.serialize",
            ),
        ];
        for (error, key) in cases {
            let message = error.localize();
            assert_eq!(message.key, key);
            let zh = message.render(Locale::ZhCn);
            let en = message.render(Locale::En);
            assert!(!zh.is_empty() && !en.is_empty(), "{key}");
            assert!(!zh.contains(key), "{key}: {zh}");
            assert!(!en.contains(key), "{key}: {en}");
            assert_eq!(error.to_string(), en, "{key}");
        }
        assert_eq!(
            AuthError::NotFound(path).localize().render(Locale::ZhCn),
            "找不到凭据文件：/tmp/bot-glance/session"
        );
        assert_eq!(
            AuthError::NotFound(PathBuf::from("/tmp/bot-glance/session"))
                .localize()
                .render(Locale::En),
            "Credential file not found: /tmp/bot-glance/session"
        );
    }

    /// 启动行里的地址优先于配置：DSH 换了端口、用户重新粘贴启动行之后，桥接与页面都得跟着去新地址。
    #[test]
    fn the_launch_line_decides_where_dsh_is() {
        let configured = url::Url::parse("http://127.0.0.1:3081").unwrap();
        let launch =
            super::parse_launch_url("http://127.0.0.1:3082/?token=AbCdEfGhIjKlMnOp").unwrap();
        assert_eq!(
            super::dsh_base(Some(&launch), &configured).as_str(),
            "http://127.0.0.1:3082/"
        );
        assert_eq!(super::dsh_base(None, &configured), configured);
    }
}
