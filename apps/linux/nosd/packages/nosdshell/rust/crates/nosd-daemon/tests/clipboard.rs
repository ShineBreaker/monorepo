#![forbid(unsafe_code)]

mod common;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use common::{recv_sink_message, welcomed_direct_client};
use nosd_daemon::clipboard::store::{
    classify_text, content_hash, normalize_color, ClipboardStore, ContentKind, IngestOutcome,
    SkipReason, INDEX_FILE, MAX_ITEM_BYTES, THUMBNAIL_MAX,
};
use nosd_daemon::clipboard::{
    pick_mime, start, ClipboardOptions, ITEMS_TOPIC, STATE_TOPIC,
};
use nosd_daemon::hub::Hub;
use nosd_daemon::state::apply_list_ops;
use nosd_protocol::{Call, ListOp, Message, Value};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "nosd-clipboard-test-{}-{}-{}",
            std::process::id(),
            name,
            seq
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn make_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

fn rows_from_ops(ops: &[ListOp], initial: Vec<Value>) -> Vec<Value> {
    let mut state = Value::object([("rows", Value::Array(initial))]);
    apply_list_ops(&mut state, ops).expect("apply list ops");
    match state.get("rows") {
        Some(Value::Array(rows)) => rows.clone(),
        other => panic!("rows must be array, got {other:?}"),
    }
}

#[test]
fn classifies_text_kinds_and_normalizes_colors() {
    assert_eq!(classify_text("just some prose"), ContentKind::Text);
    assert_eq!(classify_text("  hello\nworld "), ContentKind::Text);
    assert_eq!(classify_text("https://example.com/a?b=1"), ContentKind::Link);
    assert_eq!(classify_text("HTTP://EXAMPLE.COM"), ContentKind::Link);
    assert_eq!(classify_text("#abc"), ContentKind::Color);
    assert_eq!(classify_text("#AABBCC"), ContentKind::Color);
    assert_eq!(classify_text("#aabbccdd"), ContentKind::Color);
    assert_eq!(classify_text("rgb(255, 0, 128)"), ContentKind::Color);
    assert_eq!(classify_text("hsl(120, 100%, 50%)"), ContentKind::Color);
    assert_eq!(classify_text("file:///tmp/photo.png"), ContentKind::File);
    assert_eq!(classify_text("/home/user/file.txt"), ContentKind::File);
    assert_eq!(classify_text("~/.config/foo"), ContentKind::File);
    assert_eq!(classify_text("fn main() {\n    println!(\"hi\");\n}"), ContentKind::Code);
    assert_eq!(classify_text("const answer = 42;"), ContentKind::Code);
    assert_eq!(classify_text("<html><body>hi</body></html>"), ContentKind::Code);

    assert_eq!(normalize_color("  #AbC "), Some("#aabbcc".to_owned()));
    assert_eq!(normalize_color("#AABBCC"), Some("#aabbcc".to_owned()));
    assert_eq!(normalize_color("#11223344"), Some("#11223344".to_owned()));
    assert_eq!(normalize_color("rgb(255, 0, 128)"), Some("#ff0080".to_owned()));
    assert_eq!(normalize_color("rgb(100%, 0%, 50%)"), Some("#ff0080".to_owned()));
    assert_eq!(normalize_color("hsl(120, 100%, 50%)"), Some("#00ff00".to_owned()));
    assert_eq!(normalize_color("hsl(0, 0%, 50%)"), Some("#808080".to_owned()));
    assert_eq!(normalize_color("#12345"), None);
    assert_eq!(normalize_color("rgb(300,0,0)"), None);
    assert_eq!(normalize_color("not a color"), None);
}

#[test]
fn deduplicates_content_and_moves_to_top() {
    let dir = TempDir::new("dedup");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    let first_id = match store.push_text("same content").expect("push") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    assert!(matches!(
        store.push_text("other").expect("push"),
        IngestOutcome::Inserted(_)
    ));
    let ts_before = store.get(first_id).expect("item").timestamp;
    let dedup = store.push_text("same content").expect("dedup");
    assert_eq!(dedup, IngestOutcome::Deduped(first_id));
    assert_eq!(store.len(), 2);
    assert_eq!(store.items()[0].id, first_id);
    assert!(store.get(first_id).expect("item").timestamp > ts_before);

    drop(store);
    let reopened = ClipboardStore::open(dir.path.clone(), 10);
    assert_eq!(reopened.len(), 2);
    assert_eq!(reopened.items()[0].id, first_id);
    assert_eq!(reopened.items()[0].text, "same content");
}

#[test]
fn pin_protection_and_lru_eviction_delete_image_files() {
    let dir = TempDir::new("lru");
    let mut store = ClipboardStore::open(dir.path.clone(), 2);
    let png = make_png(640, 480, [200, 10, 10, 255]);
    let img_id = match store.push_image(&png).expect("push image") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted image, got {other:?}"),
    };
    let img = store.get(img_id).expect("image item").clone();
    let image_path = PathBuf::from(&img.image_path);
    let thumb_path = PathBuf::from(&img.thumbnail_path);
    assert!(image_path.exists());
    assert!(thumb_path.exists());
    assert!(image_path.starts_with(&dir.path));
    assert!(thumb_path.starts_with(&dir.path));
    assert_eq!(image::image_dimensions(&image_path).expect("dims"), (640, 480));
    let thumb_dims = image::image_dimensions(&thumb_path).expect("thumb dims");
    assert!(thumb_dims.0 <= THUMBNAIL_MAX && thumb_dims.1 <= THUMBNAIL_MAX);

    store.push_text("one").expect("push");
    store.push_text("two").expect("push");
    assert_eq!(store.len(), 2);
    assert!(store.get(img_id).is_none());
    assert!(!image_path.exists());
    assert!(!thumb_path.exists());

    let pinned_id = match store.push_text("pinned").expect("push") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    assert!(store.set_pinned(pinned_id, true).expect("pin"));
    store.push_text("three").expect("push");
    assert_eq!(store.len(), 2);
    assert!(store.get(pinned_id).expect("pinned kept").pinned);

    store.set_max_items(1).expect("set max");
    assert_eq!(store.len(), 1);
    assert_eq!(store.items()[0].id, pinned_id);
    assert_eq!(store.max_items(), 1);

    // 解除置顶后再次新增会淘汰旧条目。
    assert!(store.set_pinned(pinned_id, false).expect("unpin"));
    let new_id = match store.push_text("newest").expect("push") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    assert_eq!(store.len(), 1);
    assert_eq!(store.items()[0].id, new_id);
    assert!(store.get(pinned_id).is_none());
}

#[test]
fn ingests_image_with_thumbnail_and_filters_bad_input() {
    let dir = TempDir::new("image");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    let png = make_png(300, 200, [10, 200, 30, 255]);
    let id = match store.push_image(&png).expect("push image") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    let item = store.get(id).expect("item").clone();
    assert_eq!(item.kind, ContentKind::Image);
    assert_eq!(item.mime, "image/png");
    assert_eq!((item.image_width, item.image_height), (300, 200));
    assert_eq!(item.byte_len, png.len() as u64);
    assert!(Path::new(&item.image_path).exists());
    assert!(Path::new(&item.thumbnail_path).exists());
    assert!(item.text.is_empty());
    assert!(item.color.is_empty());
    assert!(!item.preview.is_empty());
    assert!(matches!(
        store.push_image(&png).expect("dedup image"),
        IngestOutcome::Deduped(existing) if existing == id
    ));
    assert_eq!(store.len(), 1);

    assert_eq!(
        store.push_image(b"not an image").expect("bad image"),
        IngestOutcome::Skipped(SkipReason::InvalidImage)
    );
    assert_eq!(
        store.push_text("   \n\t").expect("empty"),
        IngestOutcome::Skipped(SkipReason::Empty)
    );
    assert_eq!(
        store.push_text("h\0e\0l\0l\0o\0").expect("utf16 junk"),
        IngestOutcome::Skipped(SkipReason::NullBytes)
    );
    assert_eq!(
        store
            .push_text("<meta http-equiv=\"Content-Type\" content=\"text/html\">")
            .expect("html wrapper"),
        IngestOutcome::Skipped(SkipReason::HtmlWrapper)
    );
    let huge = "a".repeat(MAX_ITEM_BYTES + 1);
    assert_eq!(
        store.push_text(&huge).expect("too large"),
        IngestOutcome::Skipped(SkipReason::TooLarge)
    );
    assert_eq!(store.len(), 1);
}

#[test]
fn persists_index_atomically_and_recovers_from_bad_json() {
    let dir = TempDir::new("persist");
    {
        let mut store = ClipboardStore::open(dir.path.clone(), 50);
        assert!(matches!(
            store.push_text("#fff").expect("push"),
            IngestOutcome::Inserted(1)
        ));
        store.push_text("https://example.com").expect("push");
        assert!(store.set_pinned(2, true).expect("pin"));
        let png = make_png(80, 60, [1, 2, 3, 255]);
        let img_id = match store.push_image(&png).expect("push image") {
            IngestOutcome::Inserted(id) => id,
            other => panic!("expected inserted, got {other:?}"),
        };
        assert_eq!(img_id, 3);
        store.set_max_items(7).expect("set max");
    }
    let index_path = dir.path.join(INDEX_FILE);
    assert!(index_path.exists());
    let raw = fs::read_to_string(&index_path).expect("read index");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("index json");
    assert_eq!(parsed["version"], 1);
    for entry in fs::read_dir(&dir.path).expect("read dir") {
        let name = entry.expect("entry").file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".tmp-"), "leftover temp file: {name}");
    }
    {
        let reopened = ClipboardStore::open(dir.path.clone(), 100);
        assert_eq!(reopened.len(), 3);
        assert_eq!(reopened.max_items(), 7);
        assert!(reopened.get(2).expect("link").pinned);
        let image = reopened.get(3).expect("image");
        assert_eq!(image.kind, ContentKind::Image);
        assert!(Path::new(&image.image_path).exists());
        assert!(Path::new(&image.thumbnail_path).exists());
        assert_eq!(reopened.get(1).expect("color").color, "#ffffff");
    }
    fs::write(&index_path, b"{ not valid json").expect("corrupt index");
    let mut rebuilt = ClipboardStore::open(dir.path.clone(), 12);
    assert_eq!(rebuilt.len(), 0);
    assert_eq!(rebuilt.max_items(), 12);
    let rebuilt_text = fs::read_to_string(&index_path).expect("rebuilt index");
    let rebuilt_json: serde_json::Value =
        serde_json::from_str(&rebuilt_text).expect("rebuilt json");
    assert_eq!(rebuilt_json["items"].as_array().expect("items").len(), 0);
    assert!(matches!(
        rebuilt.push_text("after rebuild").expect("push"),
        IngestOutcome::Inserted(_)
    ));
    drop(rebuilt);
    let final_store = ClipboardStore::open(dir.path.clone(), 12);
    assert_eq!(final_store.len(), 1);
    assert_eq!(final_store.items()[0].text, "after rebuild");
}

#[test]
fn diff_items_is_incremental_and_matches_state_engine() {
    let dir = TempDir::new("diff");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    store.push_text("alpha").expect("push"); // id 1
    store.push_text("beta").expect("push"); // id 2
    store.push_text("gamma").expect("push"); // id 3
    let ops = store.diff_items();
    assert_eq!(ops.len(), 3);
    let mut rows = rows_from_ops(&ops, Vec::new());
    assert_eq!(rows, store.rows());
    assert!(store.diff_items().is_empty());

    store.push_text("alpha").expect("dedup");
    let ops = store.diff_items();
    assert!(!ops.is_empty());
    assert!(ops.len() <= 2, "expected incremental ops, got {ops:?}");
    rows = rows_from_ops(&ops, rows);
    assert_eq!(rows, store.rows());
    assert_eq!(rows[0].as_str("key"), Some("1"));

    store.set_pinned(2, true).expect("pin");
    let ops = store.diff_items();
    assert!(!ops.is_empty());
    rows = rows_from_ops(&ops, rows);
    assert_eq!(rows, store.rows());
    let pinned_row = rows
        .iter()
        .find(|row| row.as_str("key") == Some("2"))
        .expect("pinned row");
    assert_eq!(pinned_row.as_bool("pinned"), Some(true));

    assert!(store.delete(3).expect("delete"));
    let ops = store.diff_items();
    assert!(matches!(ops.as_slice(), [ListOp::Remove { key }] if key == "3"));
    rows = rows_from_ops(&ops, rows);
    assert_eq!(rows, store.rows());

    assert_eq!(store.clear(true).expect("clear"), 1);
    let ops = store.diff_items();
    assert_eq!(ops.len(), 1);
    rows = rows_from_ops(&ops, rows);
    assert_eq!(rows, store.rows());
    assert_eq!(rows.len(), 1);
}

#[test]
fn mime_priority_matches_contract() {
    let mimes = |list: &[&str]| {
        list.iter()
            .map(|value| (*value).to_owned())
            .collect::<Vec<String>>()
    };
    assert_eq!(
        pick_mime(&mimes(&["text/plain", "text/plain;charset=utf-8", "UTF8_STRING"])).as_deref(),
        Some("text/plain;charset=utf-8")
    );
    assert_eq!(
        pick_mime(&mimes(&["UTF8_STRING", "text/plain"])).as_deref(),
        Some("text/plain")
    );
    assert_eq!(
        pick_mime(&mimes(&["UTF8_STRING"])).as_deref(),
        Some("UTF8_STRING")
    );
    assert_eq!(
        pick_mime(&mimes(&["text/plain;charset=utf-8", "text/uri-list"])).as_deref(),
        Some("text/uri-list")
    );
    assert_eq!(
        pick_mime(&mimes(&["image/jpeg", "text/plain", "image/webp", "image/png"])).as_deref(),
        Some("image/png")
    );
    assert_eq!(
        pick_mime(&mimes(&["image/jpeg", "image/webp"])).as_deref(),
        Some("image/webp")
    );
    assert_eq!(
        pick_mime(&mimes(&["image/jpeg"])).as_deref(),
        Some("image/jpeg")
    );
    assert_eq!(
        pick_mime(&mimes(&["text/plain; charset=UTF-8", "text/plain"])).as_deref(),
        Some("text/plain; charset=UTF-8")
    );
    assert_eq!(pick_mime(&mimes(&["text/html", "application/octet-stream"])), None);
    assert_eq!(pick_mime(&[]), None);
}

#[test]
fn search_filters_case_insensitively_with_limit() {
    let dir = TempDir::new("search");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    store.push_text("Hello World").expect("push");
    store.push_text("https://example.com/path").expect("push");
    store.push_text("#ff8800").expect("push");
    store.push_text("fn main() {}").expect("push");

    assert_eq!(store.search_rows("", 10).len(), 4);
    let hit = store.search_rows("EXAMPLE.com", 10);
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].as_str("kind"), Some("link"));
    let color_hits = store.search_rows("ff8800", 10);
    assert_eq!(color_hits.len(), 1);
    assert_eq!(color_hits[0].as_str("color"), Some("#ff8800"));
    assert_eq!(store.search_rows("", 2).len(), 2);
    assert!(store.search_rows("no-such-term", 10).is_empty());
    assert!(store.search_rows("", 0).is_empty());
    let code = store.search_rows("code", 10);
    assert_eq!(code.len(), 1);
}

#[test]
fn uri_list_mime_is_file_kind() {
    let dir = TempDir::new("uri");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    let outcome = store
        .push_text_with_mime(
            "file:///home/u/a.pdf\nfile:///home/u/b.pdf",
            "text/uri-list",
        )
        .expect("push uri list");
    assert!(matches!(outcome, IngestOutcome::Inserted(_)));
    let item = &store.items()[0];
    assert_eq!(item.kind, ContentKind::File);
    assert_eq!(item.mime, "text/uri-list");
    assert_eq!(item.color, "");
    assert!(!item.preview.is_empty());
}

#[test]
fn clear_removes_files_except_pinned() {
    let dir = TempDir::new("clear");
    let mut store = ClipboardStore::open(dir.path.clone(), 10);
    let png_one = make_png(20, 20, [255, 0, 0, 255]);
    let png_two = make_png(30, 30, [0, 255, 0, 255]);
    let id_one = match store.push_image(&png_one).expect("push one") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    let id_two = match store.push_image(&png_two).expect("push two") {
        IngestOutcome::Inserted(id) => id,
        other => panic!("expected inserted, got {other:?}"),
    };
    let item_one = store.get(id_one).expect("one").clone();
    let item_two = store.get(id_two).expect("two").clone();
    store.set_pinned(id_two, true).expect("pin");

    assert_eq!(store.clear(true).expect("clear keep pinned"), 1);
    assert_eq!(store.len(), 1);
    assert!(!Path::new(&item_one.image_path).exists());
    assert!(!Path::new(&item_one.thumbnail_path).exists());
    assert!(Path::new(&item_two.image_path).exists());
    assert!(Path::new(&item_two.thumbnail_path).exists());

    assert_eq!(store.clear(false).expect("clear all"), 1);
    assert!(store.is_empty());
    assert!(!Path::new(&item_two.image_path).exists());
    assert!(!Path::new(&item_two.thumbnail_path).exists());
}

struct WaylandEnvGuard {
    display: Option<OsString>,
    socket: Option<OsString>,
}

impl WaylandEnvGuard {
    fn clear() -> Self {
        let display = env::var_os("WAYLAND_DISPLAY");
        let socket = env::var_os("WAYLAND_SOCKET");
        env::remove_var("WAYLAND_DISPLAY");
        env::remove_var("WAYLAND_SOCKET");
        Self { display, socket }
    }
}

impl Drop for WaylandEnvGuard {
    fn drop(&mut self) {
        match &self.display {
            Some(value) => env::set_var("WAYLAND_DISPLAY", value),
            None => env::remove_var("WAYLAND_DISPLAY"),
        }
        match &self.socket {
            Some(value) => env::set_var("WAYLAND_SOCKET", value),
            None => env::remove_var("WAYLAND_SOCKET"),
        }
    }
}

#[test]
fn degrades_gracefully_without_wayland_display() {
    let dir = TempDir::new("degrade");
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let guard = WaylandEnvGuard::clear();
    let handle = start(
        &hub,
        ClipboardOptions {
            max_items: 7,
            cache_dir: Some(dir.path.clone()),
            enabled: true,
            ..ClipboardOptions::default()
        },
    );
    drop(guard);

    assert!(!handle.available());
    assert_eq!(handle.protocol(), "none");
    let state = handle.state();
    assert_eq!(state.as_bool("available"), Some(false));
    assert_eq!(state.as_bool("active"), Some(false));
    assert_eq!(state.as_u64("count"), Some(0));
    assert_eq!(state.as_u64("maxItems"), Some(7));
    assert_eq!(state.as_str("protocol"), Some("none"));
    assert_eq!(state.as_str("lastError"), Some(""));

    let (_, cached_state) = hub.cached_state(STATE_TOPIC).expect("state published");
    assert_eq!(cached_state.as_bool("available"), Some(false));
    assert_eq!(cached_state.as_str("protocol"), Some("none"));
    let (_, cached_items) = hub.cached_state(ITEMS_TOPIC).expect("items published");
    assert!(cached_items
        .as_array("rows")
        .expect("rows array")
        .is_empty());
    assert!(!dir.path.join(INDEX_FILE).exists());

    let (client_id, rx) = welcomed_direct_client(&hub, 8);
    let configure = Call {
        id: 10,
        method: "clipboard.configure".to_owned(),
        args: Value::object([
            ("maxItems", Value::from(5u64)),
            ("enabled", Value::Bool(false)),
        ]),
    };
    hub.handle(client_id, Message::Call(configure))
        .expect("dispatch configure");
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(reply.ok, "configure failed: {:?}", reply.error);
            let result = reply.result.expect("configure result");
            assert_eq!(result.as_u64("maxItems"), Some(5));
            assert_eq!(result.as_bool("active"), Some(false));
        }
        other => panic!("expected reply, got {other:?}"),
    }
    assert_eq!(handle.state().as_u64("maxItems"), Some(5));
    assert_eq!(
        hub.cached_state(STATE_TOPIC).expect("state").1.as_u64("maxItems"),
        Some(5)
    );

    let copy = Call {
        id: 11,
        method: "clipboard.copy_text".to_owned(),
        args: Value::object([("text", Value::from("hello"))]),
    };
    hub.handle(client_id, Message::Call(copy))
        .expect("dispatch copy_text");
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(!reply.ok);
            assert!(reply
                .error
                .unwrap_or_default()
                .contains("not available"));
        }
        other => panic!("expected reply, got {other:?}"),
    }

    let search = Call {
        id: 12,
        method: "clipboard.search".to_owned(),
        args: Value::object([("query", Value::from(""))]),
    };
    hub.handle(client_id, Message::Call(search))
        .expect("dispatch search");
    match recv_sink_message(&rx) {
        Message::Reply(reply) => {
            assert!(reply.ok, "search failed: {:?}", reply.error);
            let result = reply.result.expect("search result");
            assert_eq!(result.as_u64("count"), Some(0));
            assert!(result.as_array("rows").expect("rows").is_empty());
        }
        other => panic!("expected reply, got {other:?}"),
    }

    let pin = handle.call(
        "clipboard.pin",
        Value::object([("id", Value::from(999u64)), ("pinned", Value::Bool(true))]),
    );
    assert!(!pin.ok);
    let delete = handle.call(
        "clipboard.delete",
        Value::object([("id", Value::from(999u64))]),
    );
    assert!(!delete.ok);
    let clear = handle.call(
        "clipboard.clear",
        Value::object([("keepPinned", Value::Bool(true))]),
    );
    assert!(clear.ok);
    assert_eq!(clear.result.expect("clear").as_u64("cleared"), Some(0));
    let wipe = handle.call(
        "clipboard.wipe",
        Value::object([("keepPinned", Value::Bool(false))]),
    );
    assert!(wipe.ok);
    assert_eq!(wipe.result.expect("wipe").as_u64("cleared"), Some(0));
    let get_missing = handle.call(
        "clipboard.get_item",
        Value::object([("id", Value::from(999u64))]),
    );
    assert!(!get_missing.ok);
    assert!(get_missing
        .error
        .unwrap_or_default()
        .contains("unknown item"));
    let bad_configure = handle.call(
        "clipboard.configure",
        Value::object([("maxItems", Value::from(0u64))]),
    );
    assert!(!bad_configure.ok);
    handle.stop();
}

#[test]
fn content_hash_is_stable_and_distinct() {
    let hash_a = content_hash(b"hello");
    assert_eq!(hash_a, content_hash(b"hello"));
    assert_ne!(hash_a, content_hash(b"hello!"));
    assert_eq!(hash_a.len(), 32);
}
