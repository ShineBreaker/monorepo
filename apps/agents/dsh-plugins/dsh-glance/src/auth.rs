use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

/// 登录 URL 与会话 cookie 都远小于此值，超限即视为异常文件。
const PRIVATE_FILE_LIMIT: u64 = 8192;
const COOKIE_PREFIX: &str = "dsh-auth-";
/// `dsh-auth-` 之后是 authority 的 SHA-256 的无填充 base64url。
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
    Io { path: PathBuf, source: io::Error },
    UnsafePermissions(PathBuf),
    WrongOwner(PathBuf),
    TooLarge(PathBuf),
    InvalidContent,
    InvalidUrl,
    InvalidSession,
    InvalidCookie,
    Serialize(serde_json::Error),
}

impl fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => {
                write!(
                    formatter,
                    "DSH credential file is missing: {}",
                    path.display()
                )
            }
            Self::Io { path, source } => write!(
                formatter,
                "cannot access DSH credential file {}: {source}",
                path.display()
            ),
            Self::UnsafePermissions(path) => write!(
                formatter,
                "DSH credential file must have owner-only permissions: {}",
                path.display()
            ),
            Self::WrongOwner(path) => write!(
                formatter,
                "DSH credential file must be owned by the current user: {}",
                path.display()
            ),
            Self::TooLarge(path) => write!(
                formatter,
                "DSH credential file is too large: {}",
                path.display()
            ),
            Self::InvalidContent => {
                formatter.write_str("DSH launch URL file must contain exactly one URL")
            }
            Self::InvalidUrl => formatter.write_str(
                "DSH launch URL must be an HTTP(S) URL with one non-empty token parameter",
            ),
            Self::InvalidSession => {
                formatter.write_str("DSH session cookie file is missing or malformed")
            }
            Self::InvalidCookie => {
                formatter.write_str("DSH login exchange did not return a valid session cookie")
            }
            Self::Serialize(error) => {
                write!(formatter, "cannot encode the DSH session cookie: {error}")
            }
        }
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
            | Self::InvalidContent
            | Self::InvalidUrl
            | Self::InvalidSession
            | Self::InvalidCookie => None,
        }
    }
}

pub fn launch_url_path() -> PathBuf {
    config_dir().join("launch-url")
}

pub fn session_path() -> PathBuf {
    config_dir().join("session")
}

pub fn load_launch_url() -> Result<LaunchUrl, AuthError> {
    load_launch_url_from_path(launch_url_path())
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
    save_launch_url_to_path(launch_url_path(), value)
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
    load_session_from_path(session_path())
}

pub fn load_session_from_path(path: impl AsRef<Path>) -> Result<SessionCookie, AuthError> {
    let content = read_private(path.as_ref())?;
    serde_json::from_str(content.trim()).map_err(|_| AuthError::InvalidSession)
}

pub fn save_session(cookie: &SessionCookie) -> Result<(), AuthError> {
    save_session_to_path(session_path(), cookie)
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

fn config_dir() -> PathBuf {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    config_home.join("dsh-glance")
}

/// 凭据只能来自当前用户独占的普通文件，拒绝符号链接与组/其他用户可读的权限位。
fn read_private(path: &Path) -> Result<String, AuthError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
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

/// 先写同目录的 0600 临时文件再重命名，避免中途崩溃留下半截凭据。
fn write_private(path: &Path, contents: &str) -> Result<(), AuthError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|source| io_error(path, source))?;
        }
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = write_then_rename(&options, &temporary, path, contents);
    result.map_err(|source| {
        let _ = fs::remove_file(&temporary);
        io_error(path, source)
    })
}

fn write_then_rename(
    options: &OpenOptions,
    temporary: &Path,
    path: &Path,
    contents: &str,
) -> io::Result<()> {
    let mut file = options.open(temporary)?;
    file.write_all(contents.as_bytes())?;
    drop(file);
    fs::rename(temporary, path)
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
        if metadata.uid() != unsafe { libc::geteuid() } {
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
        load_launch_url_from_path, load_session_from_path, parse_session_cookie,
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
            .join(format!("dsh-glance-auth-{}-{id}", std::process::id()))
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
        let path = super::launch_url_path();
        assert!(path.ends_with("dsh-glance/launch-url"));
        assert!(session_path().ends_with("dsh-glance/session"));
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
        write_private(&path, "{\"name\":\"dsh-auth-x\"}\n");
        assert!(matches!(
            load_session_from_path(&path),
            Err(AuthError::InvalidSession)
        ));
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
}
