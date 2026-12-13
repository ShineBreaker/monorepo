use serde::Deserialize;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Deserialize, Eq, PartialEq)]
pub struct Credentials {
    pub id: String,
    secret: String,
}

impl Credentials {
    pub fn secret(&self) -> &str {
        &self.secret
    }

    pub fn redacted_secret(&self) -> String {
        let secret_chars: Vec<char> = self.secret.chars().collect();
        if secret_chars.len() <= 4 {
            return "***".to_owned();
        }
        format!(
            "***{}",
            secret_chars[secret_chars.len() - 4..]
                .iter()
                .collect::<String>()
        )
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("id", &self.id)
            .field("secret", &self.redacted_secret())
            .finish()
    }
}

#[derive(Debug)]
pub enum RegistryError {
    NotFound(PathBuf),
    Io { path: PathBuf, source: io::Error },
    Parse(serde_json::Error),
    MissingField(&'static str),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => {
                write!(formatter, "DSH web registry is missing: {}", path.display())
            }
            Self::Io { path, source } => write!(
                formatter,
                "cannot read DSH web registry {}: {source}",
                path.display()
            ),
            Self::Parse(error) => write!(formatter, "cannot parse DSH web registry: {error}"),
            Self::MissingField(field) => write!(formatter, "DSH web registry has an empty {field}"),
        }
    }
}

impl Error for RegistryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse(error) => Some(error),
            Self::NotFound(_) | Self::MissingField(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct RegistryDocument {
    id: String,
    secret: String,
}

pub fn registry_path(dsh_home: impl AsRef<Path>) -> PathBuf {
    expand_home(dsh_home.as_ref()).join("remote-web-ui-registry/web.json")
}

pub fn load(dsh_home: impl AsRef<Path>) -> Result<Credentials, RegistryError> {
    load_from_path(registry_path(dsh_home))
}

pub fn load_from_path(path: impl AsRef<Path>) -> Result<Credentials, RegistryError> {
    let path = path.as_ref();
    let contents = fs::read_to_string(path).map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            RegistryError::NotFound(path.to_owned())
        } else {
            RegistryError::Io {
                path: path.to_owned(),
                source,
            }
        }
    })?;
    let document: RegistryDocument =
        serde_json::from_str(&contents).map_err(RegistryError::Parse)?;
    if document.id.is_empty() {
        return Err(RegistryError::MissingField("id"));
    }
    if document.secret.is_empty() {
        return Err(RegistryError::MissingField("secret"));
    }
    Ok(Credentials {
        id: document.id,
        secret: document.secret,
    })
}

fn expand_home(path: &Path) -> PathBuf {
    let path_string = path.to_string_lossy();
    if path_string == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(relative) = path_string.strip_prefix("~/") {
        return std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(relative))
            .unwrap_or_else(|| path.to_owned());
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{load_from_path, Credentials, RegistryError};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("dsh-glance-registry-{}-{id}", std::process::id()))
            .join("web.json")
    }

    #[test]
    fn missing_web_json_returns_a_specific_error() {
        let path = temp_file();
        assert!(matches!(
            load_from_path(&path),
            Err(RegistryError::NotFound(_))
        ));
    }

    #[test]
    fn debug_output_and_redacted_token_never_expose_the_secret() {
        let mut secret = String::from("private-test-token-");
        secret.push_str("1234");
        let credentials = Credentials {
            id: "registry-id".to_owned(),
            secret,
        };
        let debug = format!("{credentials:?}");
        let suffix: String = credentials
            .secret()
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        assert_eq!(credentials.redacted_secret(), format!("***{suffix}"));
        assert!(debug.contains(&credentials.redacted_secret()));
        assert!(!debug.contains(credentials.secret()));
        assert_eq!(
            Credentials {
                id: "x".to_owned(),
                secret: "tiny".to_owned()
            }
            .redacted_secret(),
            "***"
        );
    }

    #[test]
    fn parses_registry_credentials_without_exposing_them_in_debug() {
        let path = temp_file();
        fs::create_dir_all(path.parent().expect("temporary registry parent"))
            .expect("create temporary registry directory");
        fs::write(&path, r#"{"id":"registry-id","secret":"private-secret"}"#)
            .expect("write fixture registry");

        let credentials = load_from_path(&path).expect("read credentials");
        assert_eq!(credentials.id, "registry-id");
        assert_eq!(credentials.secret(), "private-secret");
        assert!(!format!("{credentials:?}").contains("private-secret"));
        fs::remove_dir_all(path.parent().expect("temporary registry parent"))
            .expect("remove temporary registry");
    }
}
