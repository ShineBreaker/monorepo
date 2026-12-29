//! 宠物资源路径解析 SSOT：运行时传 `std::env::var_os`，测试传纯函数，避免触碰宿主真实环境。
//!
//! 规则与现有 dsh-pet 发现保持同口径：环境变量只有“非空且绝对路径”才生效，空串/相对路径静默回落。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use url::Url;

pub fn env(k: &str) -> Option<OsString> {
    std::env::var_os(k)
}

pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn is_absolute_non_empty(value: &OsString) -> bool {
    !value.is_empty() && Path::new(value).is_absolute()
}

fn absolute_env(lookup: EnvLookup<'_>, key: &str) -> Option<PathBuf> {
    lookup(key).filter(is_absolute_non_empty).map(PathBuf::from)
}

fn home_dir(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    absolute_env(lookup, "HOME")
}

/// bot-glance 自有托管数据根：`BOT_GLANCE_DATA_DIR` > `XDG_DATA_HOME/bot-glance` > `HOME/.local/share/bot-glance`。
pub fn managed_data_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    absolute_env(lookup, "BOT_GLANCE_DATA_DIR")
        .or_else(|| absolute_env(lookup, "XDG_DATA_HOME").map(|base| base.join("bot-glance")))
        .or_else(|| home_dir(lookup).map(|home| home.join(".local/share/bot-glance")))
}

pub fn dsh_managed_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    managed_data_root_with_env(lookup).map(|root| root.join("pet-assets"))
}

pub fn codex_managed_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    managed_data_root_with_env(lookup).map(|root| root.join("pets/codex"))
}

pub fn portraits_managed_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    managed_data_root_with_env(lookup).map(|root| root.join("pets/portraits"))
}

/// 外部 Codex CLI/Desktop 宠物目录（只读发现）：`CODEX_HOME/pets` > `HOME/.codex/pets`。
pub fn codex_external_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    absolute_env(lookup, "CODEX_HOME")
        .map(|home| home.join("pets"))
        .or_else(|| home_dir(lookup).map(|home| home.join(".codex/pets")))
}

/// 外部 Petdex 目录（只读发现）：`PETDEX_PETS_DIR` > `PETDEX_HOME/pets` > `HOME/.petdex/pets`。
pub fn petdex_external_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    absolute_env(lookup, "PETDEX_PETS_DIR")
        .or_else(|| absolute_env(lookup, "PETDEX_HOME").map(|home| home.join("pets")))
        .or_else(|| home_dir(lookup).map(|home| home.join(".petdex/pets")))
}

/// DSH 数据根：`DSH_HOME`（非空）或 `HOME/.dsh`。
pub fn dsh_home_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    lookup("DSH_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home_dir(lookup).map(|home| home.join(".dsh")))
}

/// dsh-pet 用户覆盖根：`DSH_PET_DATA_DIR` > `${dsh.home}/dsh-pet`。
pub fn dsh_pet_user_root_with_env(dsh_home: &Path, lookup: EnvLookup<'_>) -> PathBuf {
    absolute_env(lookup, "DSH_PET_DATA_DIR").unwrap_or_else(|| dsh_home.join("dsh-pet"))
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

fn parse_https_or_loopback_http(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?;
    let ok = match url.scheme() {
        "https" => true,
        "http" => is_loopback_host(host),
        _ => false,
    };
    (ok && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

/// Petdex API 基址：`PETDEX_URL`（https 或本地 loopback http）> 默认 `https://petdex.dev`。
pub fn petdex_api_base_with_env(lookup: EnvLookup<'_>) -> Url {
    lookup("PETDEX_URL")
        .and_then(|value| value.into_string().ok())
        .and_then(|value| parse_https_or_loopback_http(&value))
        .unwrap_or_else(|| Url::parse("https://petdex.dev").expect("static url"))
}

/// Petdex 资产白名单基址：默认 `https://assets.petdex.dev`；
/// 若设置了 `PETDEX_ASSETS_URL`（https/loopback）则使用它；
/// 若未显式设置资产基址但 `PETDEX_URL` 是 loopback，则允许同源 API 基址（本地 mock 测试）。
pub fn petdex_assets_base_with_env(lookup: EnvLookup<'_>) -> Url {
    if let Some(url) = lookup("PETDEX_ASSETS_URL")
        .and_then(|value| value.into_string().ok())
        .and_then(|value| parse_https_or_loopback_http(&value))
    {
        return url;
    }
    let api = petdex_api_base_with_env(lookup);
    if api.host_str().is_some_and(is_loopback_host) {
        return api;
    }
    Url::parse("https://assets.petdex.dev").expect("static url")
}

/// 社区缩略图缓存根：`XDG_CACHE_HOME/bot-glance/petdex-thumbs` > `HOME/.cache/bot-glance/petdex-thumbs`。
pub fn petdex_thumb_cache_root_with_env(lookup: EnvLookup<'_>) -> Option<PathBuf> {
    absolute_env(lookup, "XDG_CACHE_HOME")
        .map(|base| base.join("bot-glance/petdex-thumbs"))
        .or_else(|| home_dir(lookup).map(|home| home.join(".cache/bot-glance/petdex-thumbs")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn lookup<'a>(map: &'a BTreeMap<&str, &str>) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| map.get(key).map(|value| OsString::from(*value))
    }

    #[test]
    fn managed_data_root_prefers_explicit_then_xdg_then_home() {
        let mut env = BTreeMap::new();
        env.insert("HOME", "/home/u");
        env.insert("XDG_DATA_HOME", "/xdg/data");
        env.insert("BOT_GLANCE_DATA_DIR", "/custom/bot-glance");
        assert_eq!(
            managed_data_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/custom/bot-glance"))
        );
        env.remove("BOT_GLANCE_DATA_DIR");
        assert_eq!(
            managed_data_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/xdg/data/bot-glance"))
        );
        env.insert("BOT_GLANCE_DATA_DIR", "relative/not-allowed");
        assert_eq!(
            managed_data_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/xdg/data/bot-glance"))
        );
        env.remove("XDG_DATA_HOME");
        assert_eq!(
            managed_data_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/home/u/.local/share/bot-glance"))
        );
    }

    #[test]
    fn codex_and_petdex_external_roots_follow_env_priority() {
        let mut env = BTreeMap::new();
        env.insert("HOME", "/home/u");
        assert_eq!(
            codex_external_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/home/u/.codex/pets"))
        );
        env.insert("CODEX_HOME", "/opt/codex");
        assert_eq!(
            codex_external_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/opt/codex/pets"))
        );

        assert_eq!(
            petdex_external_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/home/u/.petdex/pets"))
        );
        env.insert("PETDEX_HOME", "/opt/petdex");
        assert_eq!(
            petdex_external_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/opt/petdex/pets"))
        );
        env.insert("PETDEX_PETS_DIR", "/srv/pets");
        assert_eq!(
            petdex_external_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/srv/pets"))
        );
    }

    #[test]
    fn dsh_roots_follow_existing_rules() {
        let mut env = BTreeMap::new();
        env.insert("HOME", "/home/u");
        assert_eq!(
            dsh_home_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/home/u/.dsh"))
        );
        env.insert("DSH_HOME", "/srv/dsh");
        let dsh_home = dsh_home_with_env(&lookup(&env)).unwrap();
        assert_eq!(dsh_home, PathBuf::from("/srv/dsh"));
        assert_eq!(
            dsh_pet_user_root_with_env(&dsh_home, &lookup(&env)),
            PathBuf::from("/srv/dsh/dsh-pet")
        );
        env.insert("DSH_PET_DATA_DIR", "/data/pet");
        assert_eq!(
            dsh_pet_user_root_with_env(&dsh_home, &lookup(&env)),
            PathBuf::from("/data/pet")
        );
    }

    #[test]
    fn petdex_urls_reject_non_loopback_http_and_allow_loopback() {
        let mut env = BTreeMap::new();
        assert_eq!(
            petdex_api_base_with_env(&lookup(&env)).as_str(),
            "https://petdex.dev/"
        );
        env.insert("PETDEX_URL", "http://example.com");
        assert_eq!(
            petdex_api_base_with_env(&lookup(&env)).as_str(),
            "https://petdex.dev/"
        );
        env.insert("PETDEX_URL", "http://127.0.0.1:4310");
        assert_eq!(
            petdex_api_base_with_env(&lookup(&env)).as_str(),
            "http://127.0.0.1:4310/"
        );
        // loopback API 基址时，默认资产也允许同源 mock。
        assert_eq!(
            petdex_assets_base_with_env(&lookup(&env)).as_str(),
            "http://127.0.0.1:4310/"
        );
        env.insert("PETDEX_ASSETS_URL", "https://assets.example.test");
        assert_eq!(
            petdex_assets_base_with_env(&lookup(&env)).as_str(),
            "https://assets.example.test/"
        );
    }

    #[test]
    fn thumb_cache_root_uses_xdg_cache_home() {
        let mut env = BTreeMap::new();
        env.insert("HOME", "/home/u");
        assert_eq!(
            petdex_thumb_cache_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/home/u/.cache/bot-glance/petdex-thumbs"))
        );
        env.insert("XDG_CACHE_HOME", "/cache");
        assert_eq!(
            petdex_thumb_cache_root_with_env(&lookup(&env)).as_deref(),
            Some(Path::new("/cache/bot-glance/petdex-thumbs"))
        );
    }
}
