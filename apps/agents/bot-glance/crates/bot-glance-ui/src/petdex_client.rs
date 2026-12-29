//! Petdex 社区 API：严格白名单、异步网络、共享 Codex 原子落盘。

use bot_glance_shared::pet::{catalog, codex, paths};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;
use url::Url;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    #[serde(default)]
    pub pets: Vec<SearchPet>,
    #[serde(default)]
    pub next_cursor: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPet {
    pub slug: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub sprite_version_number: Option<u8>,
    #[serde(default)]
    pub metrics: Option<SearchMetrics>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMetrics {
    #[serde(default)]
    pub install_count: u64,
}

#[derive(Clone, Debug, Deserialize)]
struct InstallResponse {
    ok: bool,
    pet: Option<InstallPet>,
    error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallPet {
    slug: String,
    display_name: String,
    pet_json_url: String,
    spritesheet_url: String,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("bot-glance/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())
}

fn is_allowed(url: &Url, expected: &Url) -> bool {
    url.scheme() == expected.scheme()
        && url.host_str() == expected.host_str()
        && url.port() == expected.port()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn api_url(path: &str) -> Url {
    let mut base = paths::petdex_api_base_with_env(&paths::env);
    base.set_path(path);
    base.set_query(None);
    base
}

pub async fn search(query: &str, sort: &str, cursor: u64) -> Result<SearchResponse, String> {
    let client = client()?;
    let base = paths::petdex_api_base_with_env(&paths::env);
    let mut url = api_url("/api/pets/search");
    url.query_pairs_mut()
        .append_pair("q", query.trim())
        .append_pair("sort", sort)
        .append_pair("cursor", &cursor.to_string())
        .append_pair("limit", "24")
        .append_pair("includeMeta", "0");
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if response.status() != StatusCode::OK {
        return Err(bot_glance_core::i18n::t_args(
            "core.petdex.search_http",
            &[("status", &response.status().to_string())],
        ));
    }
    if response.url().host_str() != base.host_str() {
        return Err(bot_glance_core::i18n::t("core.petdex.search_redirect").to_owned());
    }
    response.json::<SearchResponse>().await.map_err(|error| {
        bot_glance_core::i18n::t_args(
            "core.petdex.search_invalid",
            &[("error", &error.to_string())],
        )
    })
}

pub async fn install(slug: &str, managed_root: &Path) -> Result<String, String> {
    if !catalog::valid_slug(slug) {
        return Err(bot_glance_core::i18n::t("core.petdex.slug_invalid").to_owned());
    }
    let client = client()?;
    let api_base = paths::petdex_api_base_with_env(&paths::env);
    let metadata_url = api_url(&format!("/api/install-pet/{slug}"));
    let response = client
        .get(metadata_url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if response.status() != StatusCode::OK || response.url().host_str() != api_base.host_str() {
        return Err(bot_glance_core::i18n::t_args(
            "core.petdex.install_http",
            &[("status", &response.status().to_string())],
        ));
    }
    let metadata = response.json::<InstallResponse>().await.map_err(|error| {
        bot_glance_core::i18n::t_args(
            "core.petdex.install_invalid",
            &[("error", &error.to_string())],
        )
    })?;
    let Some(pet) = metadata.pet.filter(|_| metadata.ok) else {
        return Err(metadata
            .error
            .unwrap_or_else(|| bot_glance_core::i18n::t("core.petdex.not_found").to_owned()));
    };
    if pet.slug != slug {
        return Err(bot_glance_core::i18n::t("core.petdex.slug_mismatch").to_owned());
    }
    let assets_base = paths::petdex_assets_base_with_env(&paths::env);
    let sprite_url = Url::parse(&pet.spritesheet_url).map_err(|error| error.to_string())?;
    let json_url = Url::parse(&pet.pet_json_url).map_err(|error| error.to_string())?;
    if !is_allowed(&sprite_url, &assets_base) || !is_allowed(&json_url, &assets_base) {
        return Err(bot_glance_core::i18n::t("core.petdex.untrusted_asset").to_owned());
    }
    let (sprite, manifest) = tokio::try_join!(
        fetch_bytes(
            &client,
            &sprite_url,
            bot_glance_shared::pet::image::MAX_IMAGE_BYTES
        ),
        fetch_bytes(&client, &json_url, 1024 * 1024),
    )?;
    let mut meta: serde_json::Value = serde_json::from_slice(&manifest).map_err(|error| {
        bot_glance_core::i18n::t_args("core.petdex.json_invalid", &[("error", &error.to_string())])
    })?;
    let name = meta
        .get("displayName")
        .or_else(|| meta.get("name"))
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&pet.display_name)
        .to_owned();
    if let Some(object) = meta.as_object_mut() {
        object.insert("name".to_owned(), serde_json::Value::String(name));
    }
    codex::install_at(managed_root, slug, meta, &sprite, true).map_err(|error| {
        bot_glance_core::i18n::t_args(
            "core.petdex.install_failed",
            &[("error", &error.to_string())],
        )
    })
}

pub async fn thumbnail(slug: &str) -> Result<Vec<u8>, String> {
    if !catalog::valid_slug(slug) {
        return Err(bot_glance_core::i18n::t("core.petdex.slug_invalid").to_owned());
    }
    let root = paths::petdex_thumb_cache_root_with_env(&paths::env)
        .ok_or_else(|| bot_glance_core::i18n::t("core.petdex.root_missing").to_owned())?;
    let cache = root.join(format!("{slug}.webp"));
    if cache.is_file() && !cache.is_symlink() {
        let bytes = std::fs::read(&cache).map_err(|error| error.to_string())?;
        if bytes.len() <= 512 * 1024 {
            return Ok(bytes);
        }
    }
    let base = paths::petdex_assets_base_with_env(&paths::env);
    let url = base
        .join(&format!("pets/{slug}/thumb.webp"))
        .map_err(|error| error.to_string())?;
    if !is_allowed(&url, &base) {
        return Err(bot_glance_core::i18n::t("core.petdex.untrusted_asset").to_owned());
    }
    let client = client()?;
    let bytes = fetch_bytes(&client, &url, 512 * 1024).await?;
    bot_glance_shared::pet::image::decode_image_bytes(&bytes).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let tmp = root.join(format!(".{slug}-{}-{nonce}.tmp", std::process::id()));
    std::fs::write(&tmp, &bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, &cache).map_err(|error| error.to_string())?;
    Ok(bytes)
}

async fn fetch_bytes(client: &Client, url: &Url, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if response.status() != StatusCode::OK || response.url() != url {
        return Err(bot_glance_core::i18n::t_args(
            "core.petdex.asset_failed",
            &[("status", &response.status().to_string())],
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes)
    {
        return Err(bot_glance_core::i18n::t("core.petdex.too_large").to_owned());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err(bot_glance_core::i18n::t("core.petdex.too_large").to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub fn dispatch<F, T, C>(future: F, callback: C)
where
    F: std::future::Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
    C: FnOnce(Result<T, String>) + 'static,
{
    let callback = std::rc::Rc::new(std::cell::RefCell::new(Some(callback)));
    let (tx, rx) = async_channel::bounded(1);
    let spawn = std::thread::Builder::new()
        .name("petdex-http".to_owned())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| runtime.block_on(future));
            let _ = tx.send_blocking(result);
        });
    if let Err(error) = spawn {
        if let Some(callback) = callback.borrow_mut().take() {
            callback(Err(error.to_string()));
        }
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        if let Ok(result) = rx.recv().await {
            if let Some(callback) = callback.borrow_mut().take() {
                callback(result);
            }
        }
    });
}

pub fn managed_root() -> Result<std::path::PathBuf, String> {
    paths::codex_managed_root_with_env(&paths::env)
        .ok_or_else(|| bot_glance_core::i18n::t("core.petdex.root_missing").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn petdex_search_response_uses_public_camel_case_shape() {
        let body = br#"{"pets":[{"slug":"boba","displayName":"Boba","spriteVersionNumber":2,"metrics":{"installCount":123}}],"nextCursor":24}"#;
        let response: SearchResponse = serde_json::from_slice(body).expect("parse Petdex response");
        assert_eq!(response.pets[0].display_name, "Boba");
        assert_eq!(response.pets[0].sprite_version_number, Some(2));
        assert_eq!(
            response.pets[0]
                .metrics
                .as_ref()
                .map(|metrics| metrics.install_count),
            Some(123)
        );
        assert_eq!(response.next_cursor, Some(24));
    }

    #[test]
    fn install_metadata_requires_exact_trusted_origin() {
        let base = Url::parse("https://assets.petdex.dev/").expect("valid test URL");
        assert!(is_allowed(
            &Url::parse("https://assets.petdex.dev/pets/boba/thumb.webp").expect("valid URL"),
            &base
        ));
        for value in [
            "http://assets.petdex.dev/pets/boba/thumb.webp",
            "https://assets.petdex.dev.evil.test/pets/boba/thumb.webp",
            "https://attacker.test/pets/boba/thumb.webp",
            "https://assets.petdex.dev/pets/boba/thumb.webp?redirect=1",
        ] {
            assert!(
                !is_allowed(&Url::parse(value).expect("valid URL"), &base),
                "{value}"
            );
        }
    }
}
