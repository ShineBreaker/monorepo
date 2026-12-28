use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use url::Url;

#[derive(Debug, Eq, PartialEq)]
pub enum PathError {
    NoConfigDir,
}

impl fmt::Display for PathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConfigDir => {
                formatter.write_str("no absolute XDG_CONFIG_HOME or HOME is available")
            }
        }
    }
}

impl Error for PathError {}

pub fn config_dir() -> Result<PathBuf, PathError> {
    config_home().map(|directory| directory.join("bot-glance"))
}

pub fn config_home() -> Result<PathBuf, PathError> {
    config_home_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

fn config_home_from(
    config_home: Option<OsString>,
    home: Option<OsString>,
) -> Result<PathBuf, PathError> {
    absolute_dir(config_home)
        .or_else(|| absolute_dir(home).map(|home| home.join(".config")))
        .ok_or(PathError::NoConfigDir)
}

fn absolute_dir(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

#[derive(Debug, Eq, PartialEq)]
pub struct InvalidBaseUrl;

impl fmt::Display for InvalidBaseUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid HTTP(S) base URL")
    }
}

impl Error for InvalidBaseUrl {}

pub fn parse_base_url(value: &str) -> Result<Url, InvalidBaseUrl> {
    let mut url = Url::parse(value).map_err(|_| InvalidBaseUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(InvalidBaseUrl);
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| InvalidBaseUrl)?
            .push("");
    }
    Ok(url)
}

/// 同目录下写 0600 的唯一临时文件再 rename 覆盖：读取方（以及目录监视器）看到的永远是完整文件。
pub fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;
    let name = path.file_name().map_or("config.toml".to_owned(), |name| {
        name.to_string_lossy().into_owned()
    });
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = directory.join(format!(".{name}.{}.{nanos}.tmp", std::process::id()));

    let options = {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
    };
    let mut file = options.open(&temporary)?;
    let written = (|| -> io::Result<()> {
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, path));
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

/// 日志只保留 token 末 4 位，例如 `?token=***a1b2`。
pub fn redact(secret: &str) -> String {
    let visible = match secret.char_indices().nth_back(3) {
        Some((index, _)) => &secret[index..],
        None => secret,
    };
    format!("***{visible}")
}

pub fn redact_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let token = rest.find("token=").map(|at| at + "token=".len());
        let cookie = rest.match_indices("-auth-").find_map(|(at, marker)| {
            let start = at + marker.len();
            let length = rest[start..]
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                .count();
            (length > 0 && rest[start + length..].starts_with('=')).then_some(start + length + 1)
        });
        let Some(start) = [token, cookie].into_iter().flatten().min() else {
            break;
        };
        let secret = &rest[start..];
        let length = secret
            .find(|character: char| {
                !character.is_ascii()
                    || !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_directory_needs_an_absolute_base() {
        assert_eq!(
            config_home_from(Some("/xdg".into()), Some("/home".into())).ok(),
            Some(PathBuf::from("/xdg"))
        );
        // 空值与相对路径按 XDG 规范视为未设置，回退到 ~/.config。
        assert_eq!(
            config_home_from(Some("relative".into()), Some("/home".into())).ok(),
            Some(PathBuf::from("/home/.config"))
        );
        for (config_home, home) in [
            (Some("".into()), Some("relative".into())),
            (None, Some("".into())),
            (None, None),
        ] {
            assert!(matches!(
                config_home_from(config_home, home),
                Err(PathError::NoConfigDir)
            ));
        }
    }

    #[test]
    fn redact_text_only_masks_token_values() {
        assert_eq!(redact_text("?token=AbCdEfGh"), "?token=***EfGh");
        let ordinary = "user-auth-service status=running";
        assert_eq!(redact_text(ordinary), ordinary);
        let line = concat!("?token=", "first.part&x=1 token=", "second_value; λ");
        let masked = "?token=***part&x=1 token=***alue; λ";
        assert_eq!(redact_text(line), masked);
        assert_eq!(redact_text(masked), masked);
    }
}
