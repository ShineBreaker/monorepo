//! 桌宠素材的直接下载：从 npm（经 jsDelivr）把 dsh-pet v0.4.14 的 `assets/` 取到
//! `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`，无需安装 dsh-pet 插件。

use bot_glance_core::i18n::LocalizedMessage;
use bot_glance_core::pet_assets as assets;
use futures_util::{stream, StreamExt};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

pub const DSH_PET_VERSION: &str = "0.4.14";
const INDEX_URL: &str = "https://data.jsdelivr.com/v1/package/npm/dsh-pet@0.4.14/flat";
const CDN_BASE: &str = "https://cdn.jsdelivr.net/npm/dsh-pet@0.4.14/";
const CONCURRENCY: usize = 6;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct FlatIndex {
    #[serde(default)]
    files: Vec<FlatFile>,
}

#[derive(Deserialize)]
struct FlatFile {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

/// 只接受 `/assets/` 下不含 `.`、`..`、空段或反斜杠的相对资产路径。
fn asset_relative(name: &str) -> Option<String> {
    let rest = name.strip_prefix("/assets/")?;
    if rest.is_empty() || rest.contains('\\') {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return None;
    }
    Some(parts.join("/"))
}

fn asset_url(base: &Url, relative: &str) -> Result<Url, LocalizedMessage> {
    let mut url = base.clone();
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| LocalizedMessage::new("pb.download.invalid_cdn_base"))?;
        segments.pop_if_empty();
        segments.push("assets");
        for part in relative.split('/') {
            segments.push(part);
        }
    }
    Ok(url)
}

fn http_client(index_url: &str) -> Result<reqwest::Client, LocalizedMessage> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(REQUEST_TIMEOUT)
        .user_agent(concat!("bot-glance/", env!("CARGO_PKG_VERSION")));
    let local = Url::parse(index_url).ok().is_some_and(|url| {
        url.host_str().is_some_and(|host| {
            host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]"
        })
    });
    if local {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|error| {
        LocalizedMessage::new("pb.download.client_init").text("error", error.to_string())
    })
}

async fn download_file(
    client: &reqwest::Client,
    base: &Url,
    staging: &Path,
    relative: &str,
    expected_size: u64,
) -> Result<(), LocalizedMessage> {
    let url = asset_url(base, relative)?;
    let response = client
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|error| {
            LocalizedMessage::new("pb.download.file_request")
                .text("relative", relative)
                .text("error", error.to_string())
        })?;
    if !response.status().is_success() {
        return Err(LocalizedMessage::new("pb.download.file_http")
            .text("relative", relative)
            .text("status", response.status().as_u16().to_string()));
    }
    let bytes = response.bytes().await.map_err(|error| {
        LocalizedMessage::new("pb.download.file_read")
            .text("relative", relative)
            .text("error", error.to_string())
    })?;
    if expected_size > 0 && bytes.len() as u64 != expected_size {
        return Err(LocalizedMessage::new("pb.download.file_incomplete")
            .text("relative", relative)
            .text("actual", bytes.len().to_string())
            .text("expected", expected_size.to_string()));
    }
    let destination = staging.join(relative);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            LocalizedMessage::new("pb.download.create_dir")
                .text("path", parent.display().to_string())
                .text("error", error.to_string())
        })?;
    }
    fs::write(&destination, &bytes).map_err(|error| {
        LocalizedMessage::new("pb.download.write_file")
            .text("path", destination.display().to_string())
            .text("error", error.to_string())
    })?;
    Ok(())
}

// 只清理由本次请求独占创建的目录，异步任务被丢弃时也不残留半包。
struct Staging<'a>(&'a Path);

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(self.0) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("pet-assets: {error}");
            }
        }
    }
}

async fn download_async(
    index_url: &str,
    cdn_base: &str,
    target: &Path,
    progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<usize, LocalizedMessage> {
    let client = http_client(index_url)?;
    let index_bytes = client
        .get(index_url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|error| {
            LocalizedMessage::new("pb.download.fetch_index").text("error", error.to_string())
        })?
        .error_for_status()
        .map_err(|error| {
            LocalizedMessage::new("pb.download.fetch_index").text("error", error.to_string())
        })?
        .bytes()
        .await
        .map_err(|error| {
            LocalizedMessage::new("pb.download.read_index").text("error", error.to_string())
        })?;
    let index: FlatIndex = serde_json::from_slice(&index_bytes).map_err(|error| {
        LocalizedMessage::new("pb.download.index_json").text("error", error.to_string())
    })?;

    let mut files = BTreeMap::new();
    for file in index.files {
        let Some(name) = file.name.as_deref() else {
            continue;
        };
        let Some(relative) = asset_relative(name) else {
            continue;
        };
        files.insert(relative, file.size.unwrap_or(0));
    }
    if !files.contains_key("config.jsonc") {
        return Err(LocalizedMessage::new("pb.download.missing_config"));
    }
    let entries: Vec<(String, u64)> = files.into_iter().collect();
    let total = entries.len();
    if total == 0 {
        return Err(LocalizedMessage::new("pb.download.empty_index"));
    }

    let parent = target
        .parent()
        .ok_or_else(|| LocalizedMessage::new("pb.download.no_parent"))?;
    fs::create_dir_all(parent).map_err(|error| {
        LocalizedMessage::new("pb.download.create_dir")
            .text("path", parent.display().to_string())
            .text("error", error.to_string())
    })?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let suffix = format!("{}-{nanos}", std::process::id());
    let staging = parent.join(format!(".pet-assets.tmp-{suffix}"));
    let backup = parent.join(format!(".pet-assets.old-{suffix}"));
    let base = Url::parse(cdn_base).map_err(|error| {
        LocalizedMessage::new("pb.download.invalid_cdn_url").text("error", error.to_string())
    })?;

    fs::create_dir(&staging).map_err(|error| {
        LocalizedMessage::new("pb.download.create_staging")
            .text("path", staging.display().to_string())
            .text("error", error.to_string())
    })?;
    let _cleanup = Staging(&staging);
    {
        let mut downloads = stream::iter(entries.into_iter().map(|(relative, size)| {
            let client = client.clone();
            let base = base.clone();
            let staging = staging.clone();
            async move {
                download_file(&client, &base, &staging, &relative, size).await?;
                Ok::<(), LocalizedMessage>(())
            }
        }))
        .buffer_unordered(CONCURRENCY);
        let mut done = 0;
        while let Some(result) = downloads.next().await {
            result?;
            done += 1;
            progress(done, total);
        }
        assets::load_assets(&staging).map_err(|reason| {
            LocalizedMessage::new("pb.download.verify_failed").message("reason", reason)
        })?;
    }

    let had_old = target.exists();
    if had_old {
        fs::rename(target, &backup).map_err(|error| {
            LocalizedMessage::new("pb.download.replace_old")
                .text("path", target.display().to_string())
                .text("error", error.to_string())
        })?;
    }
    if let Err(error) = fs::rename(&staging, target) {
        if had_old {
            let _ = fs::rename(&backup, target);
        }
        return Err(LocalizedMessage::new("pb.download.enable_new")
            .text("path", target.display().to_string())
            .text("error", error.to_string()));
    }
    if had_old {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(total)
}

/// 下载素材到 `target`（调用方给出 `pet::assets::managed_root()`）。必须在后台线程调用。
pub fn download_blocking(
    target: &Path,
    progress: impl Fn(usize, usize) + Send + Sync,
) -> Result<usize, LocalizedMessage> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            LocalizedMessage::new("pb.download.runtime_init").text("error", error.to_string())
        })?;
    runtime.block_on(download_async(INDEX_URL, CDN_BASE, target, &progress))
}

#[cfg(test)]
mod tests {
    use super::{asset_relative, asset_url, download_async};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use url::Url;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "bot-glance-download-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create scratch");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn asset_relative_only_accepts_safe_paths_under_assets() {
        assert_eq!(
            asset_relative("/assets/config.jsonc").as_deref(),
            Some("config.jsonc")
        );
        assert_eq!(
            asset_relative("/assets/webm/待机.webm").as_deref(),
            Some("webm/待机.webm")
        );
        for bad in [
            "/package/package.json",
            "/assets/",
            "/assets/../secret",
            "/assets/webm/../../x",
            "/assets/./x",
            "/assets/webm\\x",
            "/assets//x",
        ] {
            assert_eq!(asset_relative(bad), None, "{bad}");
        }
    }

    #[test]
    fn asset_url_encodes_non_ascii_segments() {
        let base = Url::parse("https://cdn.example/npm/dsh-pet/").unwrap();
        let url = asset_url(&base, "webm/待机.webm").unwrap();
        assert_eq!(
            url.as_str(),
            "https://cdn.example/npm/dsh-pet/assets/webm/%E5%BE%85%E6%9C%BA.webm"
        );
    }

    #[test]
    fn downloads_assets_into_staging_and_swaps_them_atomically() {
        let scratch = Scratch::new();
        let target = scratch.0.join("data/bot-glance/pet-assets");
        let index = r#"{"files":[
            {"name":"/assets/config.jsonc","size":35},
            {"name":"/assets/webm/待机.webm","size":8},
            {"name":"/package/package.json","size":2}
        ]}"#;
        let config = r#"{"animations":{"idle":["待机"]}}"#;
        // config 的准确字节数用于让 mock 的 size 校验保持真实。
        let config_len = config.len();
        let index = index.replace("\"size\":35", &format!("\"size\":{config_len}"));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let served = Arc::clone(&requests);
        let server = std::thread::spawn(move || {
            // index + config.jsonc + webm/待机.webm
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept request");
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).expect("read request");
                let head = String::from_utf8_lossy(&buffer[..read]);
                let target_line = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("");
                let body: &[u8] = if target_line.ends_with("/flat") {
                    index.as_bytes()
                } else if target_line.ends_with("/assets/config.jsonc") {
                    config.as_bytes()
                } else if target_line.contains("/assets/webm/") {
                    b"fakewebm"
                } else {
                    b""
                };
                let status = if body.is_empty() {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                served.fetch_add(1, Ordering::SeqCst);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(response.as_bytes()).expect("write head");
                stream.write_all(body).expect("write body");
            }
        });

        let progress = std::sync::Mutex::new(Vec::new());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let result = runtime.block_on(download_async(
            &format!("http://{address}/flat"),
            &format!("http://{address}/cdn/"),
            &target,
            &|done, total| progress.lock().unwrap().push((done, total)),
        ));
        let total = result.expect("download succeeds");
        server.join().expect("mock server joined");
        assert_eq!(total, 2);
        assert_eq!(
            std::fs::read_to_string(target.join("config.jsonc")).unwrap(),
            config
        );
        assert_eq!(
            std::fs::read(target.join("webm/待机.webm")).unwrap(),
            b"fakewebm"
        );
        assert_eq!(*progress.lock().unwrap(), vec![(1, 2), (2, 2)]);
        let parent_names: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(parent_names, vec!["pet-assets".to_owned()]);
        assert_eq!(requests.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn asset_url_errors_render_in_both_locales() {
        use crate::i18n::Locale;

        let base = Url::parse("mailto:bot-glance@example.com").unwrap();
        let err = asset_url(&base, "config.jsonc").expect_err("cannot build path on non-base URL");
        assert_eq!(err.render(Locale::ZhCn), "CDN 基址不是可用于拼路径的 URL");
        assert_eq!(
            err.render(Locale::En),
            "CDN base is not a URL that can be used to build paths"
        );
    }

    #[test]
    fn download_verify_failure_nests_asset_and_jsonc_errors_bilingually() {
        use crate::i18n::Locale;

        let scratch = Scratch::new();
        let target = scratch.0.join("data/bot-glance/pet-assets");
        let config = r#"{"animations":{"idle":["idle1"]}} /*"#;
        let start = config.find("/*").expect("unterminated comment marker");
        let index = format!(
            r#"{{"files":[{{"name":"/assets/config.jsonc","size":{}}}]}}"#,
            config.len()
        );
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().unwrap();
        let server_index = Arc::new(index);
        let server_config = Arc::new(config.to_owned());
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept request");
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).expect("read request");
                let head = String::from_utf8_lossy(&buffer[..read]);
                let target_line = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("");
                let body: &str = if target_line.ends_with("/flat") {
                    server_index.as_str()
                } else {
                    server_config.as_str()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(response.as_bytes()).expect("write head");
                stream.write_all(body.as_bytes()).expect("write body");
            }
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let err = runtime
            .block_on(download_async(
                &format!("http://{address}/flat"),
                &format!("http://{address}/cdn/"),
                &target,
                &|_, _| {},
            ))
            .expect_err("invalid config.jsonc fails validation");
        server.join().expect("mock server joined");
        let zh = err.render(Locale::ZhCn);
        assert!(zh.starts_with("下载的素材校验失败："), "{zh}");
        assert!(
            zh.ends_with(&format!(
                "config.jsonc：无效的 JSONC：JSONC 块注释未闭合（起始字节 {start}）"
            )),
            "{zh}"
        );
        let en = err.render(Locale::En);
        assert!(
            en.starts_with("downloaded assets failed validation: "),
            "{en}"
        );
        assert!(
            en.ends_with(&format!(
                "config.jsonc: invalid JSONC: unterminated JSONC block comment at byte {start}"
            )),
            "{en}"
        );
        let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
}
