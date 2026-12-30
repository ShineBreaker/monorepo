mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use common::{empty_args, RunningServer, TempDir, TestClient};
use nosd_daemon::hub::Hub;
use nosd_daemon::search::desktop::{
    clean_exec, dde_category, localized, localized_keywords, matches_dde_category,
    parse_exec_command,
    normalize_locale, parse_desktop_entry, scan_applications, DDE_CATEGORIES,
};
use nosd_daemon::search::emoji::{EmojiIndex, EmojiUsage};
use nosd_daemon::search::matcher::{score_fields, score_text, top_k, Field, Query};
use nosd_daemon::search::settings_index::SettingsIndex;
use nosd_daemon::search::{
    register_search_rpc, QueryRequest, QueryScope, SearchEngine, SearchOptions, TOPIC_APPS,
};
use nosd_protocol::{Message, Value};

fn repo_assets_dir() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Assets");
    assert!(
        path.join("settings-search-index.json").is_file(),
        "missing test assets at {}",
        path.display()
    );
    path
}

fn make_apps_dir(temp: &TempDir, name: &str) -> PathBuf {
    let dir = temp.path().join(name).join("applications");
    fs::create_dir_all(&dir).expect("create applications dir");
    dir
}

fn write_entry(dir: &Path, file: &str, content: &str) {
    fs::write(dir.join(file), content).expect("write desktop entry");
}

fn options_for(temp: &TempDir, dirs: Vec<PathBuf>, locale: &str) -> SearchOptions {
    SearchOptions::from_env()
        .with_applications_dirs(dirs)
        .with_assets_dir(repo_assets_dir())
        .with_cache_dir(temp.path().join("cache"))
        .with_locale(locale)
        .with_desktops(Vec::<String>::new())
        .without_user_emoji()
}

fn query_request(scope: QueryScope, query: &str, limit: usize) -> QueryRequest {
    QueryRequest {
        scope,
        query: query.to_owned(),
        category: None,
        limit: Some(limit),
        locale: None,
    }
}

fn simple_desktop(name: &str, categories: &str) -> String {
    let slug = name.to_lowercase().replace(' ', "-");
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nGenericName=Tool\nComment={name} utility\nIcon={slug}\nExec=/usr/bin/{slug} %U\nCategories={categories}\n"
    )
}

#[test]
fn desktop_parser_handles_localization_exec_placeholders_and_actions() {
    let text = r#"
[Desktop Entry]
Type=Application
Name=Firefox
Name[zh_CN]=火狐浏览器
Name[zh]=火狐
GenericName=Web Browser
GenericName[zh_CN]=网页浏览器
Comment=Browse the Web
Comment[zh_CN]=浏览网页
Keywords=Internet;Browser;
Keywords[zh_CN]=互联网;浏览器;
Icon=firefox
Exec=/usr/bin/firefox --new-window %U --display=%% %F
TryExec=/usr/bin/firefox
Path=/home/user
Terminal=false
Categories=Network;WebBrowser;
StartupWMClass=firefox
Actions=new-window;new-private-window;
NoDisplay=false
Hidden=false

[Desktop Action new-window]
Name=New Window
Exec=firefox --new-window
"#;
    let parsed = parse_desktop_entry(text);
    assert_eq!(parsed.entry_type, "Application");
    assert_eq!(parsed.name.get("").map(String::as_str), Some("Firefox"));
    assert_eq!(
        parsed.name.get("zh_CN").map(String::as_str),
        Some("火狐浏览器")
    );
    assert_eq!(parsed.name.get("zh").map(String::as_str), Some("火狐"));
    assert_eq!(
        parsed.generic_name.get("zh_CN").map(String::as_str),
        Some("网页浏览器")
    );
    assert_eq!(
        parsed.comment.get("zh_CN").map(String::as_str),
        Some("浏览网页")
    );
    assert_eq!(
        localized(&parsed.name, "zh_CN.UTF-8"),
        Some("火狐浏览器")
    );
    assert_eq!(localized(&parsed.name, "zh-CN"), Some("火狐浏览器"));
    assert_eq!(localized(&parsed.name, "zh_SG"), Some("火狐"));
    assert_eq!(localized(&parsed.name, "en_US"), Some("Firefox"));
    assert_eq!(
        localized_keywords(&parsed.keywords, "zh_CN"),
        Some(["互联网".to_owned(), "浏览器".to_owned()].as_slice())
    );
    assert_eq!(
        localized_keywords(&parsed.keywords, "en_US"),
        Some(["Internet".to_owned(), "Browser".to_owned()].as_slice())
    );
    assert_eq!(parsed.exec, "/usr/bin/firefox --new-window --display=%");
    assert_eq!(parsed.try_exec, "/usr/bin/firefox");
    assert_eq!(parsed.icon, "firefox");
    assert_eq!(parsed.path, "/home/user");
    assert!(!parsed.terminal);
    assert_eq!(parsed.categories, vec!["Network", "WebBrowser"]);
    assert_eq!(parsed.actions, vec!["new-window", "new-private-window"]);
    assert_eq!(parsed.startup_wm_class, "firefox");
    assert!(!parsed.no_display && !parsed.hidden);

    assert_eq!(normalize_locale("zh_CN.UTF-8"), "zh_CN");
    assert_eq!(normalize_locale("zh-CN"), "zh_CN");
    assert_eq!(normalize_locale(""), "");

    assert_eq!(clean_exec("firefox %u"), "firefox");
    assert_eq!(
        clean_exec("/usr/bin/app --flag=%% %F"),
        "/usr/bin/app --flag=%"
    );
    assert_eq!(clean_exec("env FOO=%c app %i"), "env FOO= app");
    assert_eq!(clean_exec("app --title=100%%"), "app --title=100%");
    assert_eq!(
        parse_exec_command("app --flag \"hello world\" 'x y'"),
        vec!["app", "--flag", "hello world", "x y"]
    );
    assert_eq!(parse_exec_command("  "), Vec::<String>::new());
}

#[test]
fn desktop_scan_applies_precedence_filters_and_tryexec() {
    let temp = TempDir::new("desktop-scan");
    let high = make_apps_dir(&temp, "high");
    let low = make_apps_dir(&temp, "low");

    write_entry(
        &low,
        "firefox.desktop",
        &simple_desktop("System Firefox", "Network;WebBrowser;"),
    );
    write_entry(
        &high,
        "firefox.desktop",
        &simple_desktop("User Firefox", "Network;WebBrowser;"),
    );
    write_entry(
        &low,
        "masked.desktop",
        &simple_desktop("Lower Masked", "System;"),
    );
    write_entry(
        &high,
        "masked.desktop",
        "[Desktop Entry]\nType=Application\nName=Hidden Override\nHidden=true\nExec=x\n",
    );
    write_entry(
        &high,
        "no-display.desktop",
        "[Desktop Entry]\nType=Application\nName=No Display\nNoDisplay=true\nExec=x\n",
    );
    write_entry(
        &high,
        "link.desktop",
        "[Desktop Entry]\nType=Link\nName=Link Entry\nURL=https://example.org\n",
    );
    write_entry(
        &high,
        "missing-exec.desktop",
        "[Desktop Entry]\nType=Application\nName=Missing Exec\n",
    );

    let fake_bin = temp.path().join("bin");
    fs::create_dir_all(&fake_bin).expect("create bin dir");
    let tool = fake_bin.join("tool");
    fs::write(&tool, "#!/bin/sh\nexit 0\n").expect("write fake executable");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).expect("chmod tool");

    write_entry(
        &high,
        "bad-tryexec.desktop",
        "[Desktop Entry]\nType=Application\nName=Bad TryExec\nExec=x\nTryExec=/definitely/missing/bin\n",
    );
    write_entry(
        &high,
        "good-tryexec.desktop",
        &format!(
            "[Desktop Entry]\nType=Application\nName=Good TryExec\nExec=x\nTryExec={}\n",
            tool.display()
        ),
    );
    write_entry(
        &high,
        "tryexec-path.desktop",
        "[Desktop Entry]\nType=Application\nName=TryExec Path\nExec=x\nTryExec=tool\n",
    );
    write_entry(
        &high,
        "gnome-only.desktop",
        "[Desktop Entry]\nType=Application\nName=GNOME Only\nExec=x\nOnlyShowIn=GNOME;\n",
    );
    write_entry(
        &high,
        "kde-only.desktop",
        "[Desktop Entry]\nType=Application\nName=KDE Only\nExec=x\nOnlyShowIn=KDE;\n",
    );
    write_entry(
        &high,
        "not-niri.desktop",
        "[Desktop Entry]\nType=Application\nName=Not Niri\nExec=x\nNotShowIn=niri;\n",
    );
    write_entry(
        &high,
        "music.desktop",
        &simple_desktop("Music Player", "Audio;Player;Network;"),
    );
    write_entry(
        &low,
        "unique.desktop",
        &simple_desktop("Lower Unique", "Graphics;"),
    );
    let sub = high.join("sub");
    fs::create_dir_all(&sub).expect("create sub dir");
    write_entry(
        &sub,
        "deep.desktop",
        &simple_desktop("Deep App", "Office;"),
    );

    let desktops = vec!["niri".to_owned(), "GNOME".to_owned()];
    // TryExec 的 PATH 查找不依赖构建环境里的 /bin/sh：把测试自己的 fake bin 前置于 PATH。
    let previous_path = std::env::var_os("PATH");
    let mut path_with_tool = fake_bin.clone().into_os_string();
    if let Some(previous) = &previous_path {
        path_with_tool.push(":");
        path_with_tool.push(previous);
    }
    std::env::set_var("PATH", &path_with_tool);
    let entries = scan_applications(&[high.clone(), low.clone()], &desktops);
    match previous_path {
        Some(previous) => std::env::set_var("PATH", previous),
        None => std::env::remove_var("PATH"),
    }

    let by_id = |id: &str| entries.iter().find(|entry| entry.id == id);
    let firefox = by_id("firefox.desktop").expect("firefox entry");
    assert_eq!(
        localized(&firefox.name, "en_US"),
        Some("User Firefox")
    );
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.id == "firefox.desktop")
            .count(),
        1
    );
    assert!(by_id("masked.desktop").is_none());
    assert!(by_id("no-display.desktop").is_none());
    assert!(by_id("link.desktop").is_none());
    assert!(by_id("missing-exec.desktop").is_none());
    assert!(by_id("bad-tryexec.desktop").is_none());
    assert!(by_id("good-tryexec.desktop").is_some());
    assert!(by_id("tryexec-path.desktop").is_some());
    assert!(by_id("gnome-only.desktop").is_some());
    assert!(by_id("kde-only.desktop").is_none());
    assert!(by_id("not-niri.desktop").is_none());
    assert!(by_id("unique.desktop").is_some());
    assert!(by_id("sub-deep.desktop").is_some());

    let music = by_id("music.desktop").expect("music entry");
    assert_eq!(music.dde_category, "Music");
    assert!(matches_dde_category(&music.categories, "Music"));
    assert!(!matches_dde_category(&music.categories, "Internet"));

    let missing = temp.path().join("does-not-exist");
    assert!(scan_applications(&[missing], &[]).is_empty());
}

#[test]
fn dde_category_mapping_matches_applications_provider() {
    let cats = |items: &[&str]| -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    };

    assert_eq!(DDE_CATEGORIES.len(), 11);
    assert!(DDE_CATEGORIES.contains(&"Others"));

    assert_eq!(dde_category(&cats(&["Network", "WebBrowser"])), "Internet");
    assert_eq!(dde_category(&cats(&["InstantMessaging"])), "Chat");
    assert_eq!(dde_category(&cats(&["Audio", "Player"])), "Music");
    assert_eq!(dde_category(&cats(&["AudioVideo"])), "Video");
    assert_eq!(dde_category(&cats(&["Graphics", "2DGraphics"])), "Graphics");
    assert_eq!(dde_category(&cats(&["ActionGame"])), "Game");
    assert_eq!(dde_category(&cats(&["Office", "WordProcessor"])), "Office");
    assert_eq!(dde_category(&cats(&["News"])), "Reading");
    assert_eq!(dde_category(&cats(&["IDE"])), "Development");
    assert_eq!(dde_category(&cats(&["Settings"])), "System");
    assert_eq!(dde_category(&cats(&[])), "Others");
    assert_eq!(dde_category(&cats(&["UnknownCategory"])), "Others");
    assert_eq!(
        dde_category(&cats(&["Network", "Audio", "Player"])),
        "Music"
    );
    // 平票保留先达到最大值的桶（与 ApplicationsProvider.getDDECategory 一致）。
    assert_eq!(dde_category(&cats(&["Network", "Audio"])), "Internet");
    assert_eq!(
        dde_category(&cats(&["Network", "Unknown", "Unknown"])),
        "Internet"
    );
    assert_eq!(dde_category(&cats(&["network"])), "Internet");

    assert!(matches_dde_category(&cats(&["Network"]), "all"));
    assert!(matches_dde_category(&cats(&["Network"]), "Internet"));
    assert!(matches_dde_category(&cats(&["Custom"]), "Others"));
    assert!(!matches_dde_category(&cats(&["Custom"]), "Internet"));
}

#[test]
fn matcher_orders_exact_prefix_acronym_substring_and_subsequence() {
    let exact = score_text("code", "Code").expect("exact");
    let prefix = score_text("code", "Code Editor").expect("prefix");
    let boundary = score_text("code", "Visual Studio Code").expect("boundary");
    let acronym = score_text("vsc", "Visual Studio Code").expect("acronym");
    let substring = score_text("ode", "Code").expect("inside substring");
    let subsequence = score_text("cd", "Code").expect("subsequence");

    assert!(
        exact > prefix && prefix > boundary && boundary > acronym && acronym > substring
            && substring > subsequence,
        "exact={exact} prefix={prefix} boundary={boundary} acronym={acronym} substring={substring} subsequence={subsequence}"
    );

    // ASCII 大小写无关。
    assert_eq!(score_text("CODE", "code"), Some(10_000));

    // 词边界：破折号/空格/camelCase 都高于普通内部子串。
    let boundary_hyphen = score_text("name", "user-name").expect("hyphen");
    let boundary_camel = score_text("name", "userName").expect("camel");
    let inside = score_text("name", "username").expect("inside");
    assert!(boundary_hyphen > inside && boundary_camel > inside);

    // 前缀优于非前缀词首命中。
    assert!(score_text("u", "user").unwrap() > score_text("u", "menu").unwrap());

    // 中文前缀 / 连续子串 / 分散子序列。
    let zh_prefix = score_text("火狐", "火狐浏览器").expect("zh prefix");
    let zh_substring = score_text("浏览器", "火狐浏览器").expect("zh substring");
    let zh_subsequence = score_text("火浏", "火狐浏览器").expect("zh subsequence");
    assert!(zh_prefix > zh_substring && zh_substring > zh_subsequence);
    assert!(score_text("火狐 浏览器", "火狐浏览器").is_some());
    assert!(score_text("火狐 终端", "火狐浏览器").is_none());

    // 多字段千分权重。
    let q = Query::parse("code");
    let exact_primary = score_fields(&q, &[Field::new("Code", 1000)]).unwrap();
    let exact_secondary = score_fields(&q, &[Field::new("Code", 700)]).unwrap();
    let exact_tertiary = score_fields(&q, &[Field::new("Code", 500)]).unwrap();
    assert_eq!(exact_primary, 10_000);
    assert_eq!(exact_secondary, 7_000);
    assert_eq!(exact_tertiary, 5_000);

    // 多词 AND：每个词都必须命中（可跨字段），总分是每词最佳分之和。
    let fields = vec![
        Field::new("Visual Studio Code", 1000),
        Field::new("IDE", 500),
    ];
    let combined = score_fields(&Query::parse("visual studio"), &fields).expect("multi term");
    let visual = score_fields(&Query::parse("visual"), &fields).unwrap();
    let studio = score_fields(&Query::parse("studio"), &fields).unwrap();
    assert_eq!(combined, visual + studio);
    assert!(score_fields(&Query::parse("visual rust"), &fields).is_none());
    assert!(score_fields(&Query::parse("visual ide"), &fields).is_some());
    assert!(score_fields(&Query::parse("   "), &fields).is_none());
    assert!(score_text("", "Code").is_none());

    // Top-K：按分数降序、同分保持稳定输入顺序。
    let picked = top_k(
        vec![(1u64, "low"), (5, "high"), (3, "mid"), (5, "peer")],
        3,
    );
    assert_eq!(picked, vec![(5, "high"), (5, "peer"), (3, "mid")]);
}

#[test]
fn launcher_usage_persists_to_cache_and_drives_sort_order() {
    let temp = TempDir::new("launcher-usage");
    let apps = make_apps_dir(&temp, "data");
    write_entry(
        &apps,
        "alpha.desktop",
        &simple_desktop("Alpha", "Network;WebBrowser;"),
    );
    write_entry(
        &apps,
        "beta.desktop",
        &simple_desktop("Beta", "Development;IDE;"),
    );
    write_entry(
        &apps,
        "gamma.desktop",
        &simple_desktop("Gamma", "System;Utility;"),
    );
    let opts = options_for(&temp, vec![apps], "zh_CN");
    let engine = SearchEngine::new(opts.clone());
    assert!(!engine.settings_loaded());
    assert!(!engine.emoji_loaded());

    let snapshot = engine.reload_apps();
    assert_eq!(snapshot.rev, 1);
    assert_eq!(snapshot.state.as_bool("ready"), Some(true));
    assert_eq!(snapshot.state.as_u64("count"), Some(3));
    assert_eq!(snapshot.state.as_str("locale"), Some("zh_CN"));
    let rows = snapshot.state.as_array("rows").expect("rows");
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row.as_str("name").expect("row name"))
        .collect();
    assert_eq!(names, vec!["Alpha", "Beta", "Gamma"]);
    for field in [
        "key",
        "id",
        "name",
        "genericName",
        "comment",
        "icon",
        "exec",
        "terminal",
        "category",
        "categories",
        "keywords",
        "usageCount",
        "desktopFile",
    ] {
        assert!(rows[0].get(field).is_some(), "missing row field {field}");
    }
    assert_eq!(rows[0].as_str("key"), rows[0].as_str("id"));
    assert_eq!(rows[0].as_str("category"), Some("Internet"));
    assert_eq!(rows[0].as_u64("usageCount"), Some(0));
    assert_eq!(rows[0].as_bool("terminal"), Some(false));
    assert!(rows[0].as_str("desktopFile").unwrap().ends_with("alpha.desktop"));

    assert_eq!(engine.record_launch("beta.desktop").unwrap(), 1);
    assert_eq!(engine.record_launch("beta.desktop").unwrap(), 2);
    assert_eq!(engine.record_launch("ghost.desktop").unwrap(), 1);
    let usage_path = opts.launcher_usage_path();
    assert!(usage_path.is_file());
    assert!(!opts.cache_dir.join("launcher-usage.json.tmp").exists());
    let usage_text = fs::read_to_string(&usage_path).expect("read usage file");
    assert!(usage_text.contains("\"beta.desktop\""));
    assert!(usage_text.contains("\"count\": 2"));

    let engine2 = SearchEngine::new(opts.clone());
    let response = engine2
        .query(&query_request(QueryScope::Apps, "", 10))
        .expect("browse apps");
    assert_eq!(response.items[0].as_str("id"), Some("beta.desktop"));
    assert_eq!(response.items[0].as_u64("usageCount"), Some(2));
    assert_eq!(response.items[0].as_str("scope"), Some("apps"));
    assert_eq!(response.items[0].as_u64("score"), Some(0));

    let response = engine2
        .query(&query_request(QueryScope::Apps, "BETA", 10))
        .expect("search apps");
    assert_eq!(response.items[0].as_str("id"), Some("beta.desktop"));
    assert!(response.items[0].as_u64("score").unwrap() > 0);
    assert!(engine2
        .query(&query_request(QueryScope::Apps, "zzz-nothing", 10))
        .expect("no match")
        .items
        .is_empty());

    // 置顶记录来自持久化文件，排序优先于使用频次。
    fs::write(
        &usage_path,
        r#"{"usage":{"beta.desktop":{"count":2,"lastUsed":123}},"pinned":["gamma.desktop"]}"#,
    )
    .expect("write pinned usage");
    let engine3 = SearchEngine::new(opts.clone());
    let snapshot = engine3.reload_apps();
    let rows = snapshot.state.as_array("rows").expect("rows");
    assert_eq!(rows[0].as_str("id"), Some("gamma.desktop"));
    assert_eq!(rows[0].as_bool("pinned"), Some(true));
    assert_eq!(rows[1].as_str("id"), Some("beta.desktop"));
    assert_eq!(rows[2].as_str("id"), Some("alpha.desktop"));
}

#[test]
fn settings_index_searches_real_assets_and_loads_lazily() {
    let assets = repo_assets_dir();
    let mut index = SettingsIndex::load(&assets).expect("load settings index");
    let raw: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(assets.join("settings-search-index.json")).expect("read index"),
    )
    .expect("parse index json");
    let expected = raw.as_array().expect("index array").len();
    assert_eq!(index.len(), expected);

    let hits = index
        .search(&Query::parse("音频"), "zh_CN", 10)
        .expect("search 音频");
    assert!(!hits.is_empty());
    assert!(hits.iter().any(|hit| hit.row.tab_name == "音频"));

    let hits = index
        .search(&Query::parse("debug"), "zh_CN", 10)
        .expect("search debug");
    assert!(hits
        .iter()
        .any(|hit| hit.row.item.label_key.to_lowercase().contains("debug")));

    let hits = index
        .search(&Query::parse("调试"), "zh_CN", 10)
        .expect("search 调试");
    assert!(hits
        .iter()
        .any(|hit| hit.row.label.contains("调试") || hit.row.item.label_key.contains("debug")));

    let hits = index
        .search(&Query::parse("   "), "zh_CN", 5)
        .expect("empty query");
    assert_eq!(hits.len(), 5);
    assert_eq!(hits[0].score, 0);
    assert_eq!(hits[0].row.item.label_key, "panels.about.debug-title");
    assert_eq!(hits[0].row.label, "调试");

    let hits = index
        .search(&Query::parse("Debug"), "en_US", 10)
        .expect("search en");
    assert!(hits
        .iter()
        .any(|hit| hit.row.label.to_lowercase().contains("debug")));

    let temp = TempDir::new("settings-lazy");
    let engine = SearchEngine::new(options_for(
        &temp,
        vec![make_apps_dir(&temp, "data")],
        "zh_CN",
    ));
    assert!(!engine.settings_loaded());
    assert!(!engine.emoji_loaded());
    let response = engine
        .query(&query_request(QueryScope::Settings, "音频", 10))
        .expect("settings query");
    assert!(engine.settings_loaded());
    assert!(!engine.emoji_loaded());
    assert!(!response.items.is_empty());
    let first = &response.items[0];
    assert_eq!(first.as_str("scope"), Some("settings"));
    assert!(first.get("labelKey").is_some());
    assert!(first.get("label").is_some());
    assert!(first.get("tabName").is_some());
    assert!(first.get("visibleWhen").is_some());
    assert!(first.get("score").is_some());
}

#[test]
fn emoji_index_searches_real_assets_and_persists_recent_usage() {
    let assets = repo_assets_dir();
    let index = EmojiIndex::load(&assets, None).expect("load emoji");
    assert_eq!(index.len(), 1870);
    let usage = EmojiUsage::default();

    let hits = index.search(&Query::parse("smile"), None, &usage, 10);
    assert!(!hits.is_empty());
    assert!(hits.iter().any(|hit| {
        hit.item.name.contains("smile") || hit.item.keywords.iter().any(|kw| kw == "smile")
    }));

    let hits = index.search(&Query::parse("happy face"), None, &usage, 20);
    assert!(hits.iter().any(|hit| hit.item.emoji == "😀"));

    let flags = index.search(&Query::parse(""), Some("flags"), &usage, 5);
    assert_eq!(flags.len(), 5);
    assert!(flags.iter().all(|hit| hit.item.category == "flags"));

    let temp = TempDir::new("emoji-usage");
    let opts = options_for(&temp, vec![make_apps_dir(&temp, "data")], "zh_CN");
    let engine = SearchEngine::new(opts.clone());
    assert!(!engine.emoji_loaded());
    assert_eq!(engine.record_emoji("😀").unwrap(), 1);
    assert_eq!(engine.record_emoji("😀").unwrap(), 2);
    // 记录使用只加载 usage，不应提前加载 emoji 索引。
    assert!(!engine.emoji_loaded());
    thread::sleep(Duration::from_millis(5));
    assert_eq!(engine.record_emoji("🎉").unwrap(), 1);

    let usage_path = opts.emoji_usage_path();
    assert!(usage_path.is_file());
    assert!(!opts.cache_dir.join("emoji_usage.json.tmp").exists());
    let text = fs::read_to_string(&usage_path).expect("read emoji usage");
    assert!(text.contains("😀"));
    assert!(text.contains("\"count\": 2"));

    let engine2 = SearchEngine::new(opts.clone());
    let response = engine2
        .query(&QueryRequest {
            scope: QueryScope::Emoji,
            query: String::new(),
            category: Some("recent".to_owned()),
            limit: Some(10),
            locale: None,
        })
        .expect("recent emoji");
    assert!(engine2.emoji_loaded());
    assert_eq!(response.items.len(), 2);
    assert_eq!(response.items[0].as_str("emoji"), Some("🎉"));
    assert_eq!(response.items[0].as_u64("usageCount"), Some(1));
    assert_eq!(response.items[1].as_str("emoji"), Some("😀"));
    assert_eq!(response.items[1].as_u64("usageCount"), Some(2));

    let response = engine2
        .query(&query_request(QueryScope::Emoji, "smile", 5))
        .expect("emoji search");
    assert!(!response.items.is_empty());
    assert_eq!(response.items[0].as_str("scope"), Some("emoji"));
    assert!(response.items[0].get("keywords").is_some());

    // 用户 emoji 文件覆盖内置条目并追加新条目。
    let user_file = temp.path().join("user-emoji.json");
    fs::write(
        &user_file,
        r#"[{"emoji":"😀","name":"custom grin","keywords":["custom"],"category":"people"},{"emoji":"★","name":"star symbol","keywords":["star"],"category":"symbols"}]"#,
    )
    .expect("write user emoji");
    let merged = EmojiIndex::load(&assets, Some(&user_file)).expect("load merged emoji");
    assert_eq!(merged.len(), 1871);
    let hits = merged.search(&Query::parse("custom"), None, &EmojiUsage::default(), 10);
    assert!(hits
        .iter()
        .any(|hit| hit.item.emoji == "😀" && hit.item.name == "custom grin"));
    let hits = merged.search(&Query::parse("star"), None, &EmojiUsage::default(), 20);
    assert!(hits.iter().any(|hit| hit.item.emoji == "★"));
}

#[test]
fn apps_fuzzy_search_ranking_and_categories() {
    let temp = TempDir::new("app-ranking");
    let apps = make_apps_dir(&temp, "data");
    write_entry(&apps, "code.desktop", &simple_desktop("Code", "Development;"));
    write_entry(
        &apps,
        "code-editor.desktop",
        &simple_desktop("Code Editor", "Development;"),
    );
    write_entry(
        &apps,
        "visual.desktop",
        &simple_desktop("Visual Studio Code", "Development;"),
    );
    write_entry(&apps, "xcode.desktop", &simple_desktop("Xcode", "Development;"));
    write_entry(
        &apps,
        "huohu.desktop",
        &simple_desktop("火狐浏览器", "Network;WebBrowser;"),
    );
    let engine = SearchEngine::new(options_for(&temp, vec![apps], "en_US"));

    let items = engine
        .query(&query_request(QueryScope::Apps, "code", 10))
        .expect("search code")
        .items;
    let names: Vec<&str> = items
        .iter()
        .map(|item| item.as_str("name").expect("name"))
        .collect();
    assert_eq!(
        names,
        vec!["Code", "Code Editor", "Visual Studio Code", "Xcode"]
    );
    let scores: Vec<u64> = items
        .iter()
        .map(|item| item.as_u64("score").expect("score"))
        .collect();
    assert!(scores.windows(2).all(|pair| pair[0] > pair[1]), "{scores:?}");

    let items = engine
        .query(&query_request(QueryScope::Apps, "CODE", 10))
        .expect("case insensitive")
        .items;
    assert_eq!(items[0].as_str("name"), Some("Code"));

    let items = engine
        .query(&query_request(QueryScope::Apps, "vsc", 10))
        .expect("acronym")
        .items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("name"), Some("Visual Studio Code"));

    let items = engine
        .query(&query_request(QueryScope::Apps, "visual studio", 10))
        .expect("multi word")
        .items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("name"), Some("Visual Studio Code"));

    assert!(engine
        .query(&query_request(QueryScope::Apps, "visual zzz", 10))
        .expect("no match")
        .items
        .is_empty());

    let items = engine
        .query(&query_request(QueryScope::Apps, "火狐", 10))
        .expect("chinese prefix")
        .items;
    assert_eq!(items[0].as_str("name"), Some("火狐浏览器"));
    let items = engine
        .query(&query_request(QueryScope::Apps, "浏览器", 10))
        .expect("chinese substring")
        .items;
    assert_eq!(items[0].as_str("name"), Some("火狐浏览器"));

    let category_request = |category: &str| QueryRequest {
        scope: QueryScope::Apps,
        query: String::new(),
        category: Some(category.to_owned()),
        limit: Some(10),
        locale: None,
    };
    let items = engine
        .query(&category_request("Internet"))
        .expect("category internet")
        .items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("name"), Some("火狐浏览器"));
    let items = engine
        .query(&category_request("Development"))
        .expect("category development")
        .items;
    assert_eq!(items.len(), 4);
    let items = engine
        .query(&category_request("Others"))
        .expect("category others")
        .items;
    assert!(items.is_empty());
    let items = engine
        .query(&category_request("all"))
        .expect("category all")
        .items;
    assert_eq!(items.len(), 5);
}

#[test]
fn lazy_domains_surface_missing_assets_errors_without_caching_failure() {
    let temp = TempDir::new("missing-assets");
    let opts = options_for(&temp, vec![make_apps_dir(&temp, "data")], "en_US")
        .with_assets_dir(temp.path().join("no-such-assets"));
    let engine = SearchEngine::new(opts);

    let response = engine
        .query(&query_request(QueryScope::Apps, "x", 10))
        .expect("apps do not need assets");
    assert!(response.items.is_empty());

    let err = engine
        .query(&query_request(QueryScope::Settings, "a", 10))
        .expect_err("settings should fail without index");
    assert!(err.contains("settings-search-index.json"), "{err}");
    assert!(!engine.settings_loaded());

    let err = engine
        .query(&query_request(QueryScope::Emoji, "smile", 10))
        .expect_err("emoji should fail without emoji.json");
    assert!(err.contains("emoji.json"), "{err}");
    assert!(!engine.emoji_loaded());
}

#[test]
fn refresh_apps_if_stale_tracks_directory_changes() {
    let temp = TempDir::new("refresh");
    let apps = make_apps_dir(&temp, "data");
    write_entry(
        &apps,
        "one.desktop",
        &simple_desktop("One", "System;"),
    );
    let engine = SearchEngine::new(options_for(&temp, vec![apps.clone()], "en_US"));
    let first = engine.reload_apps();
    assert_eq!(first.rev, 1);
    assert_eq!(first.state.as_u64("count"), Some(1));
    assert!(engine.refresh_apps_if_stale().is_none());

    thread::sleep(Duration::from_millis(25));
    write_entry(
        &apps,
        "two.desktop",
        &simple_desktop("Two", "Graphics;"),
    );
    let refreshed = engine
        .refresh_apps_if_stale()
        .expect("new desktop file should trigger refresh");
    assert_eq!(refreshed.rev, 2);
    assert_eq!(refreshed.state.as_u64("count"), Some(2));
    assert!(engine.refresh_apps_if_stale().is_none());

    thread::sleep(Duration::from_millis(25));
    fs::remove_file(apps.join("one.desktop")).expect("remove desktop file");
    let refreshed = engine
        .refresh_apps_if_stale()
        .expect("removed desktop file should trigger refresh");
    assert_eq!(refreshed.rev, 3);
    assert_eq!(refreshed.state.as_u64("count"), Some(1));
}

#[test]
fn rpc_search_full_chain_publishes_topic_and_hot_reloads() {
    let temp = TempDir::new("rpc-search");
    let apps = make_apps_dir(&temp, "data");
    write_entry(
        &apps,
        "alpha.desktop",
        r#"[Desktop Entry]
Type=Application
Name=Alpha Terminal
Name[zh_CN]=阿尔法终端
GenericName=Terminal
Comment=Alpha terminal emulator
Icon=utilities-terminal
Exec=alpha-term %F
Terminal=true
Categories=System;TerminalEmulator;
"#,
    );
    write_entry(
        &apps,
        "firefox.desktop",
        r#"[Desktop Entry]
Type=Application
Name=Firefox
Name[zh_CN]=火狐
GenericName=Web Browser
GenericName[zh_CN]=网页浏览器
Comment=Browse the Web
Comment[zh_CN]=浏览网页
Keywords=internet;browser;
Keywords[zh_CN]=互联网;浏览器;
Icon=firefox
Exec=/usr/bin/firefox %u
Categories=Network;WebBrowser;
"#,
    );
    let opts = options_for(&temp, vec![apps.clone()], "zh_CN");
    let engine = SearchEngine::new(opts.clone());
    let hub = Arc::new(Hub::new("test-version".to_owned(), vec!["core".to_owned()]));
    register_search_rpc(&hub, engine.clone());

    let (rev, state) = hub.cached_state(TOPIC_APPS).expect("cached search.apps");
    assert_eq!(rev, 1);
    assert_eq!(state.as_bool("ready"), Some(true));
    assert_eq!(state.as_u64("count"), Some(2));
    assert_eq!(state.as_str("locale"), Some("zh_CN"));

    let mut server = RunningServer::start(hub.clone(), false, 64);
    let mut watcher = TestClient::connect(server.socket_path());
    watcher.handshake();
    watcher.sub(&[TOPIC_APPS]);
    let snapshot = match watcher.read() {
        Message::Snapshot(snapshot) => snapshot,
        other => panic!("expected initial snapshot, got {other:?}"),
    };
    assert_eq!(snapshot.topic, TOPIC_APPS);
    assert_eq!(snapshot.rev, 1);
    assert_eq!(snapshot.state.as_u64("count"), Some(2));
    assert_eq!(snapshot.state.as_str("locale"), Some("zh_CN"));
    let rows = snapshot.state.as_array("rows").expect("rows");
    assert_eq!(rows.len(), 2);
    for row in rows {
        for field in [
            "key",
            "id",
            "name",
            "genericName",
            "comment",
            "icon",
            "exec",
            "command",
            "terminal",
            "runInTerminal",
            "category",
            "categories",
            "keywords",
            "usageCount",
            "desktopFile",
        ] {
            assert!(row.get(field).is_some(), "row missing field {field}");
        }
        assert_eq!(row.as_str("key"), row.as_str("id"));
    }
    let firefox_row = rows
        .iter()
        .find(|row| row.as_str("id") == Some("firefox.desktop"))
        .expect("firefox row");
    assert_eq!(firefox_row.as_str("name"), Some("火狐"));
    assert_eq!(firefox_row.as_str("genericName"), Some("网页浏览器"));
    assert_eq!(firefox_row.as_str("comment"), Some("浏览网页"));
    assert_eq!(firefox_row.as_str("category"), Some("Internet"));
    assert_eq!(
        firefox_row.as_array("categories").expect("categories"),
        ["Network", "WebBrowser"]
            .iter()
            .map(|item| Value::from(*item))
            .collect::<Vec<_>>()
            .as_slice()
    );
    let alpha_row = rows
        .iter()
        .find(|row| row.as_str("id") == Some("alpha.desktop"))
        .expect("alpha row");
    assert_eq!(alpha_row.as_bool("terminal"), Some(true));
    assert_eq!(alpha_row.as_str("category"), Some("System"));
    assert_eq!(alpha_row.as_str("exec"), Some("alpha-term"));
    assert_eq!(alpha_row.as_bool("runInTerminal"), Some(true));
    assert_eq!(
        alpha_row.as_array("command").expect("command"),
        ["alpha-term"]
            .iter()
            .map(|item| Value::from(*item))
            .collect::<Vec<_>>()
            .as_slice()
    );
    assert_eq!(firefox_row.as_bool("runInTerminal"), Some(false));
    assert_eq!(
        firefox_row.as_array("command").expect("firefox command"),
        ["/usr/bin/firefox"]
            .iter()
            .map(|item| Value::from(*item))
            .collect::<Vec<_>>()
            .as_slice()
    );

    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();

    let result = caller.call_ok(
        "search.apps",
        Value::object([("query", Value::from("火狐"))]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("id"), Some("firefox.desktop"));
    assert_eq!(items[0].as_str("name"), Some("火狐"));
    assert!(result.get("elapsedUs").is_some());

    let result = caller.call_ok(
        "search.apps",
        Value::object([("category", Value::from("Internet"))]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("id"), Some("firefox.desktop"));

    let result = caller.call_ok(
        "search.apps",
        Value::object([
            ("query", Value::from("Firefox")),
            ("locale", Value::from("en_US")),
            ("limit", Value::from(5u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items[0].as_str("name"), Some("Firefox"));

    let result = caller.call_ok(
        "search.query",
        Value::object([
            ("scope", Value::from("apps")),
            ("query", Value::from("Firefox")),
            ("locale", Value::from("en_US")),
            ("limit", Value::from(5u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert!(!items.is_empty());
    assert_eq!(items[0].as_str("name"), Some("Firefox"));
    assert_eq!(items[0].as_str("id"), Some("firefox.desktop"));

    let result = caller.call_ok(
        "search.query",
        Value::object([
            ("scope", Value::from("settings")),
            ("query", Value::from("音频")),
            ("limit", Value::from(5u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert!(!items.is_empty());
    assert!(items
        .iter()
        .all(|item| item.as_str("scope") == Some("settings")));

    let result = caller.call_ok(
        "search.settings",
        Value::object([
            ("query", Value::from("debug")),
            ("limit", Value::from(3u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert!(!items.is_empty() && items.len() <= 3);
    assert!(items
        .iter()
        .any(|item| item.as_str("labelKey").map_or(false, |key| key.contains("debug"))));

    let result = caller.call_ok(
        "search.settings",
        Value::object([
            ("query", Value::from("音频")),
            ("locale", Value::from("zh_CN")),
            ("limit", Value::from(3u64)),
        ]),
    );
    assert!(!result.as_array("items").expect("items").is_empty());
    let result = caller.call_ok(
        "search.settings",
        Value::object([
            ("query", Value::from("音频")),
            ("locale", Value::from("en_US")),
            ("limit", Value::from(3u64)),
        ]),
    );
    assert!(result.as_array("items").expect("items").is_empty());

    let result = caller.call_ok(
        "search.emoji",
        Value::object([
            ("query", Value::from("smile")),
            ("limit", Value::from(5u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert!(!items.is_empty());
    assert!(items
        .iter()
        .all(|item| item.as_str("scope") == Some("emoji")));

    let result = caller.call_ok(
        "search.emoji",
        Value::object([
            ("category", Value::from("flags")),
            ("limit", Value::from(4u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 4);
    assert!(items
        .iter()
        .all(|item| item.as_str("category") == Some("flags")));

    let result = caller.call_ok(
        "search.query",
        Value::object([
            ("scope", Value::from("all")),
            ("query", Value::from("smile")),
            ("limit", Value::from(10u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert!(items
        .iter()
        .any(|item| item.as_str("scope") == Some("emoji")));

    let result = caller.call_ok(
        "search.query",
        Value::object([
            ("scope", Value::from("all")),
            ("query", Value::from("")),
            ("limit", Value::from(10u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 2);
    assert!(items
        .iter()
        .all(|item| item.as_str("scope") == Some("apps")));

    let result = caller.call_ok(
        "search.query",
        Value::object([
            ("scope", Value::from("apps")),
            ("query", Value::from("alpha")),
            ("limit", Value::from(0u64)),
        ]),
    );
    assert!(result.as_array("items").expect("items").is_empty());

    let result = caller.call_ok(
        "search.record_launch",
        Value::object([("id", Value::from("alpha.desktop"))]),
    );
    assert_eq!(result.as_u64("usageCount"), Some(1));
    let result = caller.call_ok(
        "search.record_launch",
        Value::object([("id", Value::from("alpha.desktop"))]),
    );
    assert_eq!(result.as_u64("usageCount"), Some(2));
    assert!(opts.cache_dir.join("launcher-usage.json").is_file());
    let result = caller.call_ok("search.apps", empty_args());
    let items = result.as_array("items").expect("items");
    assert_eq!(items[0].as_str("id"), Some("alpha.desktop"));
    assert_eq!(items[0].as_u64("usageCount"), Some(2));

    let result = caller.call_ok(
        "search.record_emoji",
        Value::object([("emoji", Value::from("😀"))]),
    );
    assert_eq!(result.as_u64("usageCount"), Some(1));
    let result = caller.call_ok(
        "search.emoji",
        Value::object([
            ("category", Value::from("recent")),
            ("limit", Value::from(5u64)),
        ]),
    );
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].as_str("emoji"), Some("😀"));

    // 新增文件后：search.apps 按需检测目录 mtime 刷新并发布 topic。
    thread::sleep(Duration::from_millis(25));
    write_entry(&apps, "gamma.desktop", &simple_desktop("Gamma", "Graphics;"));
    let result = caller.call_ok("search.apps", empty_args());
    let items = result.as_array("items").expect("items");
    assert_eq!(items.len(), 3);
    let snapshot = match watcher.read() {
        Message::Snapshot(snapshot) => snapshot,
        other => panic!("expected refresh snapshot, got {other:?}"),
    };
    assert_eq!(snapshot.topic, TOPIC_APPS);
    assert_eq!(snapshot.rev, 2);
    assert_eq!(snapshot.state.as_u64("count"), Some(3));

    // 再添文件并调用 search.reload_apps 强制重载，发布新快照。
    thread::sleep(Duration::from_millis(25));
    write_entry(&apps, "delta.desktop", &simple_desktop("Delta", "System;"));
    let result = caller.call_ok("search.reload_apps", empty_args());
    assert_eq!(result.as_bool("published"), Some(true));
    assert_eq!(result.as_u64("count"), Some(4));
    assert_eq!(result.as_str("locale"), Some("zh_CN"));
    let snapshot = match watcher.read() {
        Message::Snapshot(snapshot) => snapshot,
        other => panic!("expected reload snapshot, got {other:?}"),
    };
    assert_eq!(snapshot.topic, TOPIC_APPS);
    assert_eq!(snapshot.rev, 3);
    assert_eq!(snapshot.state.as_u64("count"), Some(4));

    // 错误路径：非法 scope、缺参、非 map args、非法 limit、未知方法。
    let reply = caller.call_reply(
        "search.query",
        Value::object([
            ("scope", Value::from("bogus")),
            ("query", Value::from("x")),
        ]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or("")
        .contains("invalid scope"));

    let reply = caller.call_reply(
        "search.query",
        Value::object([("scope", Value::from("apps"))]),
    );
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or("")
        .contains("missing argument: query"));

    let reply = caller.call_reply("search.query", Value::Null);
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or("")
        .contains("args must be a map"));

    let reply = caller.call_reply("search.settings", empty_args());
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or("")
        .contains("missing argument: query"));

    let reply = caller.call_reply(
        "search.record_launch",
        Value::object([("id", Value::from(""))]),
    );
    assert!(!reply.ok);
    assert!(reply.error.as_deref().unwrap_or("").contains("empty"));

    let reply = caller.call_reply(
        "search.emoji",
        Value::object([("limit", Value::from("five"))]),
    );
    assert!(!reply.ok);
    assert!(reply.error.as_deref().unwrap_or("").contains("limit"));

    let reply = caller.call_reply("search.nope", empty_args());
    assert!(!reply.ok);
    assert!(reply
        .error
        .as_deref()
        .unwrap_or("")
        .contains("unknown method"));

    drop(caller);
    drop(watcher);
    server.stop().expect("stop server");
}

#[test]
fn release_benchmark_query_latency_under_budget() {
    let temp = TempDir::new("bench-search");
    let apps = make_apps_dir(&temp, "data");
    let words = [
        "alpha", "bravo", "code", "editor", "firefox", "browser", "terminal", "music", "video",
        "photo", "office", "notes", "game", "system", "network", "chat", "mail", "camera",
        "player", "reader",
    ];
    for i in 0..1000usize {
        let name = format!(
            "{} {} {}",
            words[i % words.len()],
            words[(i / words.len()) % words.len()],
            i
        );
        let generic = format!("{} manager", words[(i * 7) % words.len()]);
        let comment = format!(
            "Launch {} utility number {}",
            words[(i * 3) % words.len()],
            i
        );
        let keywords = format!(
            "{};{};",
            words[(i * 5) % words.len()],
            words[(i * 11) % words.len()]
        );
        let categories = match i % 5 {
            0 => "Network;WebBrowser;",
            1 => "Development;IDE;",
            2 => "Audio;Player;",
            3 => "System;Utility;",
            _ => "Graphics;",
        };
        let content = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nGenericName={generic}\nComment={comment}\nKeywords={keywords}\nIcon=bench-{i}\nExec=/usr/bin/bench-{i} %U\nCategories={categories}\n"
        );
        write_entry(&apps, &format!("bench-{i:04}.desktop"), &content);
    }
    let engine = SearchEngine::new(options_for(&temp, vec![apps], "zh_CN"));
    let snapshot = engine.reload_apps();
    assert_eq!(snapshot.state.as_u64("count"), Some(1000));
    assert!(!engine.settings_loaded());
    assert!(!engine.emoji_loaded());

    let cases = [
        (QueryScope::Apps, "code"),
        (QueryScope::Apps, "alpha bravo"),
        (QueryScope::Settings, "音频"),
        (QueryScope::Settings, "debug"),
        (QueryScope::Emoji, "smile"),
        (QueryScope::Emoji, "happy face"),
        (QueryScope::All, "code"),
        (QueryScope::All, "smile"),
        (QueryScope::All, "设置"),
    ];
    for (scope, query) in cases {
        engine
            .query(&query_request(scope, query, 50))
            .expect("warm query");
    }
    assert!(engine.settings_loaded());
    assert!(engine.emoji_loaded());

    let iterations: usize = if cfg!(debug_assertions) { 3 } else { 100 };
    let mut worst_median = 0u64;
    for (scope, query) in cases {
        let mut samples: Vec<u64> = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let response = engine
                .query(&query_request(scope, query, 50))
                .expect("bench query");
            samples.push(response.elapsed_us);
        }
        let total: u64 = samples.iter().sum();
        let avg = total / iterations as u64;
        samples.sort_unstable();
        let min = samples[0];
        let median = samples[samples.len() / 2];
        let p95 = samples[(samples.len() * 95 / 100).min(samples.len() - 1)];
        let max = *samples.last().expect("samples non-empty");
        worst_median = worst_median.max(median);
        println!("[bench] scope={scope:?} query={query:?} min={min}us median={median}us p95={p95}us max={max}us avg={avg}us n={iterations}");
        if !cfg!(debug_assertions) {
            assert!(
                median < 300,
                "release query median budget exceeded: scope={scope:?} query={query:?} median={median}us"
            );
            assert!(
                p95 < 500,
                "release query p95 budget exceeded: scope={scope:?} query={query:?} p95={p95}us"
            );
        }
    }
    println!("[bench] dataset=1000 apps + 446 settings + 1870 emoji; worst_median={worst_median}us");
}
