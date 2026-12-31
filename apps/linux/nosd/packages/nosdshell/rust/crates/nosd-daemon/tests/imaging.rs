//! 原生成像管线集成测试：壁纸索引与增量、线程池缩略图/预模糊、
//! 通知图标引用计数、主题配色提取，以及完整 RPC 管线。

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{
    empty_args, recv_sink_message, welcomed_direct_client, DaemonProcess, RunningServer,
    TempDir, TestClient,
};
use nosd_daemon::hub::Hub;
use nosd_daemon::imaging::cache::{Fit, ImageCache};
use nosd_daemon::imaging::theme;
use nosd_daemon::imaging::wallpaper::{self, WallpaperIndex};
use nosd_daemon::imaging::ImagingService;
use nosd_protocol::{Call, Event, ListOp, Message, Reply, Topics, Value};

fn write_solid_png(path: &Path, width: u32, height: u32, rgb: [u8; 3]) {
    let img = image::RgbImage::from_pixel(width, height, image::Rgb(rgb));
    img.save(path).expect("save solid png");
}

fn write_gradient_png(path: &Path, width: u32, height: u32) {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        let r = (x * 255 / width.max(1)) as u8;
        let g = (y * 255 / height.max(1)) as u8;
        let b = ((x + y) * 127 / (width + height).max(1)) as u8;
        image::Rgb([r, g, b])
    });
    img.save(path).expect("save gradient png");
}

fn assert_no_tmp_files(dir: &Path) {
    if !dir.exists() {
        return;
    }
    for entry in fs::read_dir(dir).expect("read cache dir") {
        let name = entry
            .expect("dir entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(!name.contains(".tmp."), "leftover temp file in cache: {name}");
    }
}

fn map_keys(value: &Value) -> BTreeSet<String> {
    match value {
        Value::Map(entries) => entries
            .iter()
            .map(|(key, _)| match key {
                Value::Text(name) => name.clone(),
                other => panic!("non-text map key: {other:?}"),
            })
            .collect(),
        other => panic!("expected map, got {other:?}"),
    }
}

/// 第 1 项：300 张壁纸索引 + 增量 diff（Spike/基准）。
#[test]
fn wallpaper_scan_300_entries_under_20ms_and_publishes_delta() {
    let tmp = TempDir::new("wallpaper-scan");
    let wallpapers = tmp.path().join("wallpapers");
    fs::create_dir_all(&wallpapers).unwrap();
    for i in 0..300u32 {
        write_solid_png(
            &wallpapers.join(format!("wall-{i:03}.png")),
            8,
            8,
            [(i % 256) as u8, 100, 150],
        );
    }
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let service = WallpaperIndex::new();
    let dir_string = wallpapers.to_string_lossy().into_owned();

    let mut best = Duration::from_secs(10);
    let mut result = Value::Map(Vec::new());
    for _ in 0..3 {
        let start = Instant::now();
        result = service
            .scan(&dir_string, false, &hub)
            .expect("scan 300 wallpapers");
        let elapsed = start.elapsed();
        println!(
            "[bench] wallpaper.scan 300 entries: {:.3} ms",
            elapsed.as_secs_f64() * 1000.0
        );
        if elapsed < best {
            best = elapsed;
        }
    }
    assert!(
        best < Duration::from_millis(20),
        "300-entry scan took {:?} (limit 20 ms)",
        best
    );
    assert_eq!(result.as_u64("count"), Some(300));
    let rows = result.as_array("rows").expect("rows array").to_vec();
    assert_eq!(rows.len(), 300);
    assert_eq!(rows[0].as_str("name"), Some("wall-000.png"));
    assert_eq!(rows[299].as_str("name"), Some("wall-299.png"));
    let canonical_dir = fs::canonicalize(&wallpapers)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(rows[0].as_str("dir"), Some(canonical_dir.as_str()));
    assert_eq!(rows[0].as_str("key"), rows[0].as_str("path"));

    // 订阅增量列表并验证首轮 Reset 与第二轮增量操作。
    let (client_id, rx) = welcomed_direct_client(&hub, 64);
    hub.handle(
        client_id,
        Message::Sub(Topics {
            topics: vec![wallpaper::TOPIC_LIST.to_owned()],
        }),
    )
    .expect("subscribe list");
    match recv_sink_message(&rx) {
        Message::Snapshot(snapshot) => {
            assert_eq!(snapshot.topic, wallpaper::TOPIC_LIST);
            assert_eq!(
                snapshot.state.as_array("rows").expect("snapshot rows").len(),
                300
            );
        }
        other => panic!("expected initial snapshot, got {other:?}"),
    }

    // 第二轮：删除 1 个，新增 2 个（其中一个排到最前触发 Move），修改 1 个。
    fs::remove_file(wallpapers.join("wall-010.png")).unwrap();
    write_solid_png(&wallpapers.join("aaa-first.png"), 8, 8, [1, 2, 3]);
    write_solid_png(&wallpapers.join("zzz-last.png"), 8, 8, [4, 5, 6]);
    write_solid_png(&wallpapers.join("wall-100.png"), 24, 24, [9, 9, 9]);

    let start = Instant::now();
    let result2 = service
        .scan(&dir_string, false, &hub)
        .expect("incremental scan");
    println!(
        "[bench] wallpaper.scan incremental (300 entries): {:.3} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(result2.as_u64("count"), Some(301));

    let delta = match recv_sink_message(&rx) {
        Message::ListDelta(delta) => delta,
        other => panic!("expected list delta, got {other:?}"),
    };
    assert_eq!(delta.topic, wallpaper::TOPIC_LIST);
    assert!(
        delta.ops.iter().all(|op| !matches!(op, ListOp::Reset { .. })),
        "incremental delta must not reset: {:?}",
        delta.ops
    );
    let removed_key = fs::canonicalize(wallpapers.join("wall-010.png")).ok();
    assert!(removed_key.is_none());
    let expected_removed = format!("{canonical_dir}/wall-010.png");
    let expected_added_first = format!("{canonical_dir}/aaa-first.png");
    let expected_added_last = format!("{canonical_dir}/zzz-last.png");
    let expected_modified = format!("{canonical_dir}/wall-100.png");
    assert!(
        delta
            .ops
            .iter()
            .any(|op| matches!(op, ListOp::Remove { key } if key == &expected_removed)),
        "missing Remove op: {:?}",
        delta.ops
    );
    assert!(
        delta
            .ops
            .iter()
            .any(|op| matches!(op, ListOp::Upsert { key, .. } if key == &expected_added_first)),
        "missing Upsert for aaa-first: {:?}",
        delta.ops
    );
    assert!(
        delta
            .ops
            .iter()
            .any(|op| matches!(op, ListOp::Upsert { key, .. } if key == &expected_added_last)),
        "missing Upsert for zzz-last: {:?}",
        delta.ops
    );
    assert!(
        delta
            .ops
            .iter()
            .any(|op| matches!(op, ListOp::Upsert { key, .. } if key == &expected_modified)),
        "missing Upsert for modified wall-100: {:?}",
        delta.ops
    );
    assert!(
        delta
            .ops
            .iter()
            .any(|op| matches!(op, ListOp::Move { key, .. } if key == &expected_added_first)),
        "missing Move op for aaa-first: {:?}",
        delta.ops
    );

    let (_, list_state) = hub
        .cached_state(wallpaper::TOPIC_LIST)
        .expect("cached list state");
    let state_rows = list_state.as_array("rows").expect("state rows");
    assert_eq!(state_rows.len(), 301);
    assert_eq!(state_rows[0].as_str("name"), Some("aaa-first.png"));
    assert_eq!(state_rows[300].as_str("name"), Some("zzz-last.png"));
    assert!(!state_rows.iter().any(|row| row.as_str("name") == Some("wall-010.png")));
    let (_, wallpaper_state) = hub
        .cached_state(wallpaper::TOPIC_STATE)
        .expect("cached state");
    assert_eq!(wallpaper_state.as_u64("count"), Some(301));
    assert_eq!(service.rows().len(), 301);
    assert!(service.current_by_output().is_empty());
}

/// 第 2 项：多线程缩略图、缓存命中、原子写盘与损坏图片优雅报错。
#[test]
fn thumbnail_multithread_cache_hit_atomic_and_corrupt_error() {
    let tmp = TempDir::new("imaging-thumb");
    let cache_root = tmp.path().join("cache");
    let src_dir = tmp.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let cache = ImageCache::new(cache_root.clone());
    let workers = cache.worker_count();
    println!("[bench] imaging worker threads: {workers}");
    assert!((1..=4).contains(&workers), "worker count out of range: {workers}");

    let photo = src_dir.join("photo.png");
    write_gradient_png(&photo, 640, 360);

    let start = Instant::now();
    let first = cache.thumbnail(&photo, 384, 216, Fit::Cover).expect("cover thumb");
    println!(
        "[bench] first 384x216 cover thumbnail: {:.3} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert!(!first.hit);
    assert_eq!((first.width, first.height), (384, 216));
    assert!(first.cache_path.starts_with(cache.thumbs_dir()));
    let decoded = image::open(&first.cache_path).expect("decode cached thumb");
    assert_eq!((decoded.width(), decoded.height()), (384, 216));
    assert_no_tmp_files(&cache.thumbs_dir());

    let second = cache.thumbnail(&photo, 384, 216, Fit::Cover).expect("cache hit");
    assert!(second.hit, "second thumbnail request should hit cache");
    assert_eq!(second.cache_path, first.cache_path);

    // contain 缩放保持比例且不超出目标框。
    let contain = cache.thumbnail(&photo, 100, 100, Fit::Contain).expect("contain thumb");
    assert!(!contain.hit);
    let contain_img = image::open(&contain.cache_path).expect("decode contain thumb");
    assert!(contain_img.width() <= 100 && contain_img.height() <= 100);
    assert_eq!(contain_img.width(), 100);
    assert!((55..=58).contains(&contain_img.height()), "contain height {}", contain_img.height());

    // 8 张源图并发生成缩略图，验证线程池并发与原子写盘无残留。
    let mut sources = Vec::new();
    for i in 0..8u32 {
        let path = src_dir.join(format!("multi-{i}.png"));
        write_gradient_png(&path, 320, 180);
        sources.push(path);
    }
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(idx, path)| {
                let cache_ref = &cache;
                let width = 64 + (idx as u32 % 2) * 32;
                let path = path.clone();
                scope.spawn(move || {
                    cache_ref
                        .thumbnail(&path, width, 36, Fit::Cover)
                        .unwrap_or_else(|err| panic!("parallel thumb {} failed: {err}", path.display()))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("join thumb worker")).collect()
    });
    assert_eq!(results.len(), 8);
    for entry in &results {
        assert!(entry.cache_path.is_file());
        let img = image::open(&entry.cache_path).expect("decode parallel thumb");
        assert_eq!((img.width(), img.height()), (entry.width, entry.height));
    }
    assert_no_tmp_files(&cache.thumbs_dir());

    // 损坏图片优雅报错，不写缓存、不残留临时文件。
    let broken = src_dir.join("broken.png");
    fs::write(&broken, b"this is definitely not a png").unwrap();
    let err = cache
        .thumbnail(&broken, 64, 64, Fit::Cover)
        .expect_err("corrupt image must error");
    assert!(err.contains("decode"), "unexpected error: {err}");
    assert_no_tmp_files(&cache.thumbs_dir());
    let missing = src_dir.join("missing.png");
    let err = cache
        .thumbnail(&missing, 64, 64, Fit::Cover)
        .expect_err("missing image must error");
    assert!(err.contains("stat"), "unexpected error: {err}");
}

/// 第 3 项：预模糊尺寸精确、像素有效且复用 nosd-blur 算法路径。
#[test]
fn blur_matches_target_size_and_has_valid_pixels() {
    let tmp = TempDir::new("imaging-blur");
    let cache = ImageCache::new(tmp.path().join("cache"));
    let src = tmp.path().join("split.png");
    let split = image::RgbImage::from_fn(400, 200, |x, _| {
        if x < 200 {
            image::Rgb([220, 30, 20])
        } else {
            image::Rgb([20, 40, 220])
        }
    });
    split.save(&src).unwrap();

    let start = Instant::now();
    let blurred = cache.blur(&src, 192, 108, None).expect("blur");
    println!(
        "[bench] blur 192x108: {:.3} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert!(!blurred.hit);
    assert_eq!((blurred.width, blurred.height), (192, 108));
    assert!(blurred.cache_path.starts_with(cache.blur_dir()));
    let out = image::open(&blurred.cache_path).expect("decode blurred png");
    assert_eq!((out.width(), out.height()), (192, 108));
    let rgba = out.to_rgba8();
    let mut blended = false;
    let mut max_alpha = 0u8;
    for pixel in rgba.pixels() {
        max_alpha = max_alpha.max(pixel[3]);
        if pixel[0] > 20 && pixel[2] > 20 {
            blended = true;
        }
    }
    assert_eq!(max_alpha, 255, "blurred image must remain opaque");
    assert!(blended, "blur should mix the red/blue boundary");
    assert_no_tmp_files(&cache.blur_dir());

    // 显式 sigma >= 8 走降采样再放大的算法路径，输出尺寸必须仍精确匹配。
    let big = cache.blur(&src, 128, 128, Some(8.0)).expect("blur sigma");
    let big_img = image::open(&big.cache_path).expect("decode big blur");
    assert_eq!((big_img.width(), big_img.height()), (128, 128));
    let big_hit = cache.blur(&src, 128, 128, Some(8.0)).expect("blur hit");
    assert!(big_hit.hit);
    assert_eq!(big_hit.cache_path, big.cache_path);
    assert_no_tmp_files(&cache.blur_dir());

    let broken = tmp.path().join("broken.png");
    fs::write(&broken, b"not an image").unwrap();
    let err = cache.blur(&broken, 64, 64, None).expect_err("corrupt blur must fail");
    assert!(err.contains("decode"), "unexpected error: {err}");
}

/// 第 4 项：通知图标内容寻址共享与严格引用计数。
#[test]
fn notification_icons_refcount_share_and_delete_last_reference() {
    let tmp = TempDir::new("imaging-notify");
    let cache = ImageCache::new(tmp.path().join("cache"));
    let icons = tmp.path().join("icons");
    fs::create_dir_all(&icons).unwrap();
    let icon_a = icons.join("a.png");
    let icon_b = icons.join("b.png");
    write_solid_png(&icon_a, 24, 24, [200, 100, 40]);
    fs::copy(&icon_a, &icon_b).unwrap();

    let first = cache
        .cache_notification_icon(&icon_a, "row-1")
        .expect("cache icon A");
    assert_eq!(first.ref_count, 1);
    assert!(!first.shared);
    assert!(first.cache_path.is_file());
    let cached_bytes = fs::read(&first.cache_path).unwrap();

    let second = cache
        .cache_notification_icon(&icon_b, "row-2")
        .expect("cache icon B");
    assert_eq!(second.cache_path, first.cache_path, "same content must share one PNG");
    assert_eq!(second.hash, first.hash);
    assert_eq!(second.ref_count, 2);
    assert!(second.shared);
    assert_eq!(fs::read(&second.cache_path).unwrap(), cached_bytes);

    // 同一 owner 重复缓存是幂等的。
    let duplicate = cache
        .cache_notification_icon(&icon_a, "row-1")
        .expect("duplicate owner");
    assert_eq!(duplicate.ref_count, 2);
    assert_eq!(duplicate.hash, first.hash);

    // 释放第一份引用：文件必须保留。
    let path_string = first.cache_path.to_string_lossy().into_owned();
    let release1 = cache
        .release_notification_icon("row-1", Some(&path_string))
        .expect("release row-1");
    assert_eq!(release1.released, 1);
    assert_eq!(release1.removed, 0);
    assert_eq!(release1.ref_count, 1);
    assert!(first.cache_path.is_file(), "file must survive while another owner holds it");

    // 释放最后一份引用：文件删除。
    let release2 = cache
        .release_notification_icon("row-2", Some(&first.hash))
        .expect("release row-2");
    assert_eq!(release2.released, 1);
    assert_eq!(release2.removed, 1);
    assert_eq!(release2.ref_count, 0);
    assert!(!first.cache_path.exists(), "last release must delete shared PNG");
    assert_no_tmp_files(&cache.notifications_dir());

    // 重复释放幂等。
    let release3 = cache
        .release_notification_icon("row-2", Some(&first.hash))
        .expect("release missing");
    assert_eq!((release3.released, release3.removed), (0, 0));

    // 并发 8 个 owner 共享同一内容：引用计数必须准确收敛。
    let entry = cache
        .cache_notification_icon(&icon_a, "seed")
        .expect("cache seed");
    let shared_path = entry.cache_path.clone();
    let shared_hash = entry.hash.clone();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8u32)
            .map(|i| {
                let cache_ref = &cache;
                let path = icon_b.clone();
                let owner = format!("owner-{i}");
                scope.spawn(move || {
                    cache_ref
                        .cache_notification_icon(&path, &owner)
                        .expect("parallel notification cache")
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("join notify worker")).collect()
    });
    for result in &results {
        assert_eq!(result.cache_path, shared_path);
        assert_eq!(result.hash, shared_hash);
    }
    let refreshed = cache
        .cache_notification_icon(&icon_a, "seed")
        .expect("refresh seed");
    assert_eq!(refreshed.ref_count, 9);
    assert!(refreshed.shared);

    let owners: Vec<String> = std::iter::once("seed".to_owned())
        .chain((0..8u32).map(|i| format!("owner-{i}")))
        .collect();
    for (index, owner) in owners.iter().enumerate() {
        let release = cache
            .release_notification_icon(owner, Some(&shared_hash))
            .expect("concurrent owner release");
        assert_eq!(release.released, 1);
        if index + 1 == owners.len() {
            assert_eq!(release.removed, 1);
            assert!(!shared_path.exists());
        } else {
            assert_eq!(release.removed, 0);
            assert!(shared_path.is_file(), "file vanished after release of {owner}");
        }
    }

    // 损坏图片必须优雅报错且不产生缓存文件。
    let bad = icons.join("bad.png");
    fs::write(&bad, b"broken icon bytes").unwrap();
    let err = cache
        .cache_notification_icon(&bad, "bad-owner")
        .expect_err("corrupt icon must error");
    assert!(err.contains("decode"), "unexpected error: {err}");
    assert_no_tmp_files(&cache.notifications_dir());
}

/// 第 5 项：壁纸主题提取生成完整亮/暗色板，并支持预置色板输入。
#[test]
fn theme_extraction_has_complete_dark_and_light_palettes() {
    let tmp = TempDir::new("imaging-theme");
    let wallpaper = tmp.path().join("wallpaper.png");
    let img = image::RgbImage::from_fn(320, 180, |x, _| {
        if x < 240 {
            image::Rgb([200, 60, 30])
        } else {
            image::Rgb([30, 120, 200])
        }
    });
    img.save(&wallpaper).unwrap();

    let start = Instant::now();
    let state = theme::extract_theme_from_path(&wallpaper, "tonal-spot", true).expect("extract theme");
    println!(
        "[bench] theme extract 320x180: {:.3} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(state.as_str("scheme"), Some("tonal-spot"));
    assert_eq!(state.as_bool("isDark"), Some(true));
    assert_eq!(
        state.as_str("source"),
        Some(wallpaper.to_string_lossy().as_ref())
    );
    let source_hex = state.as_str("sourceColor").expect("sourceColor").to_owned();
    assert_eq!(source_hex.len(), 7, "source hex: {source_hex}");
    let r = u8::from_str_radix(&source_hex[1..3], 16).unwrap();
    let g = u8::from_str_radix(&source_hex[3..5], 16).unwrap();
    let b = u8::from_str_radix(&source_hex[5..7], 16).unwrap();
    assert!(r > g && r > b, "expected red-dominant source color, got {source_hex}");
    let dominant = state.as_array("dominantColors").expect("dominantColors");
    assert!(!dominant.is_empty());

    let dark = state.get("dark").expect("dark palette");
    let light = state.get("light").expect("light palette");
    let dark_keys = map_keys(dark);
    let light_keys = map_keys(light);
    assert_eq!(dark_keys, light_keys, "dark/light palette key sets differ");
    assert!(
        dark_keys.len() >= 88,
        "expected complete M3 + terminal + accent + overlay fields, got {} keys",
        dark_keys.len()
    );
    for key in [
        "primary",
        "on_primary",
        "primary_container",
        "on_primary_container",
        "surface_tint",
        "secondary",
        "on_secondary",
        "tertiary",
        "error",
        "surface",
        "on_surface",
        "surface_dim",
        "surface_bright",
        "surface_container_lowest",
        "surface_container_highest",
        "outline",
        "outline_variant",
        "shadow",
        "scrim",
        "inverse_surface",
        "inverse_on_surface",
        "inverse_primary",
        "background",
        "on_background",
        "primary_fixed",
        "primary_fixed_dim",
        "on_primary_fixed",
        "on_primary_fixed_variant",
        "terminal_foreground",
        "terminal_background",
        "terminal_normal_red",
        "terminal_bright_red",
        "accent_hover_color",
        "accent_light_color",
        "overlay_idle",
        "overlay_hover",
        "overlay_indicator",
    ] {
        assert!(dark.get(key).is_some(), "dark palette missing {key}");
        assert!(light.get(key).is_some(), "light palette missing {key}");
    }
    assert_ne!(dark.as_str("surface"), light.as_str("surface"));

    // 所有受支持的 scheme 必须给出相同完整字段集。
    for scheme in theme::VALID_SCHEMES {
        let value = theme::extract_theme_from_path(&wallpaper, scheme, false)
            .unwrap_or_else(|err| panic!("scheme {scheme} failed: {err}"));
        let dark = value.get("dark").expect("scheme dark");
        let light = value.get("light").expect("scheme light");
        let dark_keys = map_keys(dark);
        let light_keys = map_keys(light);
        assert!(dark_keys.len() >= 88, "scheme {scheme} dark keys {}", dark_keys.len());
        assert_eq!(dark_keys, light_keys, "scheme {scheme} key mismatch");
        assert_eq!(value.as_bool("isDark"), Some(false));
    }

    // 预置色板 JSON 参数输入。
    let palette_state = theme::extract_request(&Value::object([
        (
            "palette",
            Value::Array(vec![
                Value::Text("#ff5500".to_owned()),
                Value::Text("#1a73e8".to_owned()),
            ]),
        ),
        ("scheme", Value::Text("tonal-spot".to_owned())),
        ("dark", Value::Bool(false)),
    ]))
    .expect("palette request");
    assert_eq!(palette_state.as_str("source"), Some("palette"));
    assert_eq!(palette_state.as_bool("isDark"), Some(false));
    assert!(palette_state
        .get("dark")
        .and_then(|d| d.get("primary"))
        .is_some());
    assert!(palette_state
        .get("light")
        .and_then(|l| l.get("primary"))
        .is_some());

    let palette_file = tmp.path().join("palette.json");
    fs::write(&palette_file, r##"{"colors":["#112233","#445566"]}"##).unwrap();
    let json_state = theme::extract_request(&Value::object([(
        "path",
        Value::Text(palette_file.to_string_lossy().into_owned()),
    )]))
    .expect("json palette");
    assert!(json_state.get("light").and_then(|l| l.get("primary")).is_some());

    let bad = tmp.path().join("bad.png");
    fs::write(&bad, b"not an image").unwrap();
    let err = theme::extract_theme_from_path(&bad, "tonal-spot", true).unwrap_err();
    assert!(err.contains("decode"), "unexpected error: {err}");
    let err = theme::extract_theme_from_path(&wallpaper, "bogus", true).unwrap_err();
    assert!(err.contains("unsupported scheme"), "unexpected error: {err}");
}

/// 第 6 项：扫描过滤扩展名、隐藏文件，支持递归与确定性排序。
#[test]
fn wallpaper_scan_filters_extensions_hidden_and_recursive() {
    let tmp = TempDir::new("wallpaper-filter");
    let root = tmp.path().join("walls");
    let nested = root.join("nested");
    let deep = nested.join("deep");
    fs::create_dir_all(&deep).unwrap();
    for name in [
        "top.png",
        "top.jpg",
        "top.jpeg",
        "top.webp",
        "top.bmp",
        "top.PNG",
        "top.txt",
        ".hidden.png",
        "nested/one.png",
        "nested/.hidden.jpg",
        "nested/deep/two.jpg",
    ] {
        let path = root.join(name);
        fs::write(&path, b"placeholder").unwrap();
    }

    assert!(wallpaper::is_supported_image("x.PNG"));
    assert!(wallpaper::is_supported_image("x.jpeg"));
    assert!(!wallpaper::is_supported_image("x.txt"));
    assert!(!wallpaper::is_supported_image("noext"));

    let top = wallpaper::scan_directory(&root, false).expect("non-recursive scan");
    let top_names: Vec<&str> = top.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        top_names,
        vec!["top.bmp", "top.jpeg", "top.jpg", "top.PNG", "top.png", "top.webp"]
    );
    let canonical_root = fs::canonicalize(&root)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    for entry in &top {
        assert_eq!(entry.dir, canonical_root);
        assert_eq!(entry.path, format!("{}/{}", entry.dir, entry.name));
        assert_eq!(entry.key, entry.path);
        assert_eq!(entry.size, 11);
        assert!(entry.mtime > 0);
    }

    let recursive = wallpaper::scan_directory(&root, true).expect("recursive scan");
    let names: Vec<&str> = recursive.iter().map(|entry| entry.name.as_str()).collect();
    assert!(names.contains(&"one.png"));
    assert!(names.contains(&"two.jpg"));
    assert!(!names.iter().any(|name| name.starts_with('.')));
    assert!(!names.iter().any(|name| name.ends_with(".txt")));
    assert_eq!(recursive.len(), 8);
    // 确定性排序：同样输入重复扫描结果完全一致。
    assert_eq!(recursive, wallpaper::scan_directory(&root, true).expect("repeat scan"));

    let err = wallpaper::scan_directory(&root.join("missing"), false).unwrap_err();
    assert!(!err.is_empty());
}

struct RpcClient {
    client: TestClient,
    next_id: u64,
}

impl RpcClient {
    fn new(path: &Path) -> Self {
        let mut client = TestClient::connect(path);
        client.handshake();
        Self { client, next_id: 1 }
    }

    fn subscribe(&mut self, topics: &[&str]) {
        self.client.sub(topics);
    }

    fn call(&mut self, method: &str, args: Value) -> (Reply, Vec<Message>) {
        let id = self.next_id;
        self.next_id += 1;
        self.client.send(&Message::Call(Call {
            id,
            method: method.to_owned(),
            args,
        }));
        let mut observed = Vec::new();
        loop {
            let message = self.client.read();
            match message {
                Message::Reply(reply) if reply.id == id => return (reply, observed),
                other => observed.push(other),
            }
        }
    }

    fn call_ok(&mut self, method: &str, args: Value) -> (Value, Vec<Message>) {
        let (reply, observed) = self.call(method, args);
        assert!(
            reply.ok,
            "RPC {method} failed: {:?}",
            reply.error
        );
        (reply.result.expect("RPC result"), observed)
    }
}

/// 第 7 项：服务端完整 RPC 管线（壁纸、缩略图/模糊、预热事件、通知图标、清理、主题）。
#[test]
fn rpc_pipeline_end_to_end_imaging() {
    let tmp = TempDir::new("rpc-imaging");
    let cache_root = tmp.path().join("cache");
    let wallpapers = tmp.path().join("wallpapers");
    fs::create_dir_all(&wallpapers).unwrap();
    for i in 0..4u32 {
        write_solid_png(
            &wallpapers.join(format!("wp-{i}.png")),
            64,
            36,
            [(i * 50) as u8, 80, 160],
        );
    }
    let photo = tmp.path().join("photo.png");
    write_gradient_png(&photo, 320, 180);
    let icon = tmp.path().join("icon.png");
    write_solid_png(&icon, 16, 16, [10, 200, 100]);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let service = ImagingService::attach_with_cache_root(&hub, cache_root.clone());
    let mut server = RunningServer::start(Arc::clone(&hub), false, 256);
    let mut client = RpcClient::new(server.socket_path());
    client.subscribe(&["wallpaper.state", "wallpaper.list", "theme.state", "imaging"]);

    // 1. wallpaper.scan 首轮发布 Reset 列表与状态快照。
    let dir_string = wallpapers.to_string_lossy().into_owned();
    let (scan, observed) = client.call_ok(
        "wallpaper.scan",
        Value::object([("directory", Value::Text(dir_string.clone()))]),
    );
    assert_eq!(scan.as_u64("count"), Some(4));
    let rows = scan.as_array("rows").expect("scan rows").to_vec();
    assert_eq!(rows.len(), 4);
    assert!(
        observed
            .iter()
            .any(|m| matches!(m, Message::ListDelta(delta) if delta.topic == wallpaper::TOPIC_LIST)),
        "missing list delta during scan: {observed:?}"
    );
    assert!(
        observed
            .iter()
            .any(|m| matches!(m, Message::Snapshot(s) if s.topic == wallpaper::TOPIC_STATE)),
        "missing wallpaper.state snapshot: {observed:?}"
    );

    // 2. wallpaper.set + wallpaper.random 维护 currentByOutput 并推送 patch。
    let first_path = rows[0].as_str("path").expect("row path").to_owned();
    let (set_result, observed) = client.call_ok(
        "wallpaper.set",
        Value::object([
            ("path", Value::Text(first_path.clone())),
            ("output", Value::Text("DP-1".to_owned())),
        ]),
    );
    assert_eq!(set_result.as_str("output"), Some("DP-1"));
    assert_eq!(set_result.as_str("path"), Some(first_path.as_str()));
    assert!(
        observed
            .iter()
            .any(|m| matches!(m, Message::Patch(p) if p.topic == wallpaper::TOPIC_STATE)),
        "missing state patch after set: {observed:?}"
    );

    let (random_result, observed) = client.call_ok(
        "wallpaper.random",
        Value::object([("output", Value::Text("DP-1".to_owned()))]),
    );
    let random_path = random_result.as_str("path").expect("random path").to_owned();
    assert_ne!(random_path, first_path, "random should avoid current for output");
    assert!(rows.iter().any(|row| row.as_str("path") == Some(random_path.as_str())));
    assert!(observed
        .iter()
        .any(|m| matches!(m, Message::Patch(p) if p.topic == wallpaper::TOPIC_STATE)));
    let current = service.wallpaper.current_by_output();
    assert_eq!(current.get("DP-1").map(String::as_str), Some(random_path.as_str()));
    assert!(!current.contains_key("DP-2"));

    // 3. imaging.thumbnail：首次生成 + 命中。
    let photo_string = photo.to_string_lossy().into_owned();
    let (thumb1, _) = client.call_ok(
        "imaging.thumbnail",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("width", Value::Unsigned(64)),
            ("height", Value::Unsigned(36)),
        ]),
    );
    assert_eq!(thumb1.as_bool("hit"), Some(false));
    let thumb_path = thumb1.as_str("cachePath").expect("thumb path").to_owned();
    let thumb_img = image::open(&thumb_path).expect("decode RPC thumb");
    assert_eq!((thumb_img.width(), thumb_img.height()), (64, 36));
    let (thumb2, _) = client.call_ok(
        "imaging.thumbnail",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("width", Value::Unsigned(64)),
            ("height", Value::Unsigned(36)),
        ]),
    );
    assert_eq!(thumb2.as_bool("hit"), Some(true));
    assert_eq!(thumb2.as_str("cachePath"), Some(thumb_path.as_str()));

    // 4. imaging.blur。
    let (blur, _) = client.call_ok(
        "imaging.blur",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("width", Value::Unsigned(80)),
            ("height", Value::Unsigned(45)),
        ]),
    );
    let blur_path = blur.as_str("cachePath").expect("blur path").to_owned();
    let blur_img = image::open(&blur_path).expect("decode RPC blur");
    assert_eq!((blur_img.width(), blur_img.height()), (80, 45));

    // 5. imaging.warm_thumbnails 后台预热并实时推送 thumbnail_ready 事件。
    let warm_paths: Vec<Value> = rows
        .iter()
        .take(3)
        .map(|row| Value::Text(row.as_str("path").unwrap().to_owned()))
        .collect();
    let (warm_result, observed) = client.call_ok(
        "imaging.warm_thumbnails",
        Value::object([
            ("paths", Value::Array(warm_paths)),
            ("width", Value::Unsigned(96)),
            ("height", Value::Unsigned(54)),
        ]),
    );
    assert_eq!(warm_result.as_u64("queued"), Some(3));
    let mut ready_events: Vec<Event> = observed
        .into_iter()
        .filter_map(|message| match message {
            Message::Event(event) if event.topic == "imaging" && event.name == "thumbnail_ready" => {
                Some(event)
            }
            _ => None,
        })
        .collect();
    while ready_events.len() < 3 {
        if let Message::Event(event) = client.client.read() {
            if event.topic == "imaging" && event.name == "thumbnail_ready" {
                ready_events.push(event);
            }
        }
    }
    assert_eq!(ready_events.len(), 3);
    for event in &ready_events {
        let payload = &event.payload;
        assert_eq!(payload.as_u64("width"), Some(96));
        assert_eq!(payload.as_u64("height"), Some(54));
        let source = payload.as_str("source").expect("event source");
        let cache_path = payload.as_str("cachePath").expect("event cachePath");
        assert!(source.starts_with(&dir_string), "event source {source}");
        let img = image::open(cache_path).expect("decode warmed thumbnail");
        assert_eq!((img.width(), img.height()), (96, 54));
    }

    // 6. 通知图标引用计数：共享、保留、最后释放删除。
    let (n1, _) = client.call_ok(
        "imaging.cache_notification_icon",
        Value::object([
            ("path", Value::Text(icon.to_string_lossy().into_owned())),
            ("owner", Value::Text("row-1".to_owned())),
        ]),
    );
    assert_eq!(n1.as_u64("refCount"), Some(1));
    let icon_cache_path = n1.as_str("cachePath").expect("icon cache path").to_owned();
    let icon_hash = n1.as_str("hash").expect("icon hash").to_owned();
    let (n2, _) = client.call_ok(
        "imaging.cache_notification_icon",
        Value::object([
            ("path", Value::Text(icon.to_string_lossy().into_owned())),
            ("owner", Value::Text("row-2".to_owned())),
        ]),
    );
    assert_eq!(n2.as_str("cachePath"), Some(icon_cache_path.as_str()));
    assert_eq!(n2.as_u64("refCount"), Some(2));
    assert_eq!(n2.as_bool("shared"), Some(true));

    // 7. imaging.prune_cache 清理缩略图/模糊，但不删除受引用保护的通知图标。
    let (pruned, _) = client.call_ok(
        "imaging.prune_cache",
        Value::object([("maxBytes", Value::Unsigned(0))]),
    );
    assert!(
        pruned.as_u64("removed").unwrap_or(0) >= 2,
        "expected at least thumbnail+blur removed: {pruned:?}"
    );
    assert!(Path::new(&icon_cache_path).is_file(), "prune must not remove notification icons");

    let (release1, _) = client.call_ok(
        "imaging.release_notification_icon",
        Value::object([
            ("owner", Value::Text("row-1".to_owned())),
            ("cachePath", Value::Text(icon_cache_path.clone())),
        ]),
    );
    assert_eq!(release1.as_u64("released"), Some(1));
    assert_eq!(release1.as_u64("removed"), Some(0));
    assert!(Path::new(&icon_cache_path).is_file());
    let (release2, _) = client.call_ok(
        "imaging.release_notification_icon",
        Value::object([
            ("owner", Value::Text("row-2".to_owned())),
            ("hash", Value::Text(icon_hash)),
        ]),
    );
    assert_eq!(release2.as_u64("removed"), Some(1));
    assert!(!Path::new(&icon_cache_path).exists());

    // 8. theme.extract_wallpaper 发布 theme.state 快照；theme.get_palette 返回同一快照。
    let (theme_state, observed) = client.call_ok(
        "theme.extract_wallpaper",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("scheme", Value::Text("tonal-spot".to_owned())),
            ("dark", Value::Bool(true)),
        ]),
    );
    assert!(
        observed
            .iter()
            .any(|m| matches!(m, Message::Snapshot(s) if s.topic == "theme.state")),
        "missing theme.state snapshot: {observed:?}"
    );
    assert!(theme_state.get("dark").and_then(|d| d.get("primary")).is_some());
    assert!(theme_state.get("light").and_then(|l| l.get("surface")).is_some());
    assert_eq!(theme_state.as_str("scheme"), Some("tonal-spot"));
    assert_eq!(theme_state.as_bool("isDark"), Some(true));
    let (palette, _) = client.call_ok("theme.get_palette", empty_args());
    assert_eq!(palette, theme_state);

    // 9. 错误路径返回 ok=false 与错误信息，不崩溃。
    let (bad_scan, _) = client.call(
        "wallpaper.scan",
        Value::object([(
            "directory",
            Value::Text(tmp.path().join("missing-dir").to_string_lossy().into_owned()),
        )]),
    );
    assert!(!bad_scan.ok);
    assert!(bad_scan.error.unwrap_or_default().contains("cannot access"));

    let (bad_thumb, _) = client.call(
        "imaging.thumbnail",
        Value::object([("path", Value::Text(photo_string))]),
    );
    assert!(!bad_thumb.ok);
    assert!(bad_thumb.error.unwrap_or_default().contains("missing argument"));

    drop(client);
    server.stop().expect("stop server");
    drop(service);
    drop(hub);
}

/// 第 8 项：真实 nosd-daemon 二进制接线生效，默认缓存根遵循 XDG_CACHE_HOME。
#[test]
fn daemon_binary_serves_imaging_rpc_and_uses_xdg_cache_root() {
    let tmp = TempDir::new("daemon-imaging");
    let xdg_cache = tmp.path().join("xdg-cache");
    let wallpapers = tmp.path().join("walls");
    fs::create_dir_all(&wallpapers).unwrap();
    write_solid_png(&wallpapers.join("a.png"), 32, 18, [180, 40, 20]);
    write_solid_png(&wallpapers.join("b.png"), 32, 18, [20, 40, 180]);
    let photo = tmp.path().join("photo.png");
    write_gradient_png(&photo, 160, 90);
    let socket = tmp.path().join("nosd.sock");
    let cache_str = xdg_cache.to_string_lossy().into_owned();
    let _daemon = DaemonProcess::spawn(&socket, &[], &[("XDG_CACHE_HOME", cache_str.as_str())]);
    let mut client = RpcClient::new(&socket);

    let (scan, _) = client.call_ok(
        "wallpaper.scan",
        Value::object([(
            "directory",
            Value::Text(wallpapers.to_string_lossy().into_owned()),
        )]),
    );
    assert_eq!(scan.as_u64("count"), Some(2));

    let photo_string = photo.to_string_lossy().into_owned();
    let (thumb, _) = client.call_ok(
        "imaging.thumbnail",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("width", Value::Unsigned(32)),
            ("height", Value::Unsigned(18)),
        ]),
    );
    let thumb_path = Path::new(thumb.as_str("cachePath").expect("cachePath")).to_path_buf();
    assert!(
        thumb_path.starts_with(
            xdg_cache
                .join("nosdshell")
                .join("images")
                .join("wallpapers")
                .join("thumbnails"),
        ),
        "thumbnail cache path {} is not under XDG cache root",
        thumb_path.display()
    );
    let thumb_img = image::open(&thumb_path).expect("decode daemon thumb");
    assert_eq!((thumb_img.width(), thumb_img.height()), (32, 18));

    let (blur, _) = client.call_ok(
        "imaging.blur",
        Value::object([
            ("path", Value::Text(photo_string.clone())),
            ("width", Value::Unsigned(32)),
            ("height", Value::Unsigned(18)),
        ]),
    );
    let blur_path = Path::new(blur.as_str("cachePath").expect("cachePath"));
    assert!(blur_path.starts_with(
        xdg_cache
            .join("nosdshell")
            .join("images")
            .join("wallpapers")
            .join("blurred")
    ));
    assert!(blur_path.is_file());

    let (theme_state, _) = client.call_ok(
        "theme.extract_wallpaper",
        Value::object([
            ("path", Value::Text(photo_string)),
            ("scheme", Value::Text("tonal-spot".to_owned())),
            ("dark", Value::Bool(true)),
        ]),
    );
    assert!(theme_state
        .get("dark")
        .and_then(|dark| dark.get("primary"))
        .is_some());
    assert!(theme_state
        .get("light")
        .and_then(|light| light.get("surface"))
        .is_some());
}
