//! dsh-pet 素材定位：读取 `assets/config.jsonc`（JSONC）并校验 `webm/` 里的 idle 动画。
//!
//! 搜索顺序（`dsh_home` 已由配置展开 `~`）：
//! 1. 显式配置的 `pet.assets_dir`（无效时直接失败，不再回退）；
//! 2. `dsh-glance` 自己下载并管理的 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets`；
//! 3. `$DSH_HOME/profiles/web/node_modules/dsh-pet/assets`；
//! 4. `$DSH_HOME/profiles/desktop/node_modules/dsh-pet/assets`；
//! 5. `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets`，按目录名排序取第一个有效目录。

pub use super::config::strip_jsonc;
use super::config::{is_valid_pet_id, PetRoots};
use crate::i18n::{active, LocalizedMessage};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// 解析后的 dsh-pet 素材根目录与 idle 动画名。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PetAssets {
    pub root: PathBuf,
    pub webm: PathBuf,
    /// `animations.idle` 里的动画名（不含扩展名，按声明顺序）。
    pub idle: Vec<String>,
}

impl PetAssets {
    /// 动画名对应的 WebM 路径；素材名就是文件名主干。
    pub fn animation_path(&self, name: &str) -> PathBuf {
        self.webm.join(format!("{name}.webm"))
    }
}

/// dsh-glance 自己下载管理的桌宠素材目录；规则与插件 JS 侧一致。
pub fn managed_root() -> Option<PathBuf> {
    fn absolute(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
        value
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    let base = absolute(std::env::var_os("XDG_DATA_HOME"))
        .or_else(|| absolute(std::env::var_os("HOME")).map(|home| home.join(".local/share")))?;
    Some(base.join("dsh-glance/pet-assets"))
}

/// 在候选位置里找出第一份可用的素材；失败时记一条 info 说明原因。
pub fn locate(dsh_home: &Path, assets_dir: &str) -> Option<PetAssets> {
    locate_with_managed(dsh_home, assets_dir, None)
}

/// 与 [`locate`] 相同，但允许显式注入 dsh-glance 管理的素材目录（调用方读环境变量，测试注入临时目录）。
pub fn locate_with_managed(
    dsh_home: &Path,
    assets_dir: &str,
    managed: Option<&Path>,
) -> Option<PetAssets> {
    if !assets_dir.trim().is_empty() {
        let root = PathBuf::from(assets_dir);
        return match load_assets(&root) {
            Ok(assets) => {
                log::info!("pet: using configured assets at {}", assets.root.display());
                Some(assets)
            }
            Err(reason) => {
                let reason = reason.render(active());
                log::info!(
                    "pet: configured assets_dir {:?} is unusable: {reason}",
                    assets_dir
                );
                None
            }
        };
    }

    let mut managed_reason = None;
    if let Some(root) = managed.filter(|root| !root.as_os_str().is_empty()) {
        match load_assets(root) {
            Ok(assets) => {
                log::info!("pet: downloaded assets found at {}", assets.root.display());
                return Some(assets);
            }
            Err(reason) => managed_reason = Some((root.to_path_buf(), reason)),
        }
    }

    let profiles = dsh_home.join("profiles");
    let mut candidates = vec![
        profiles.join("web/node_modules/dsh-pet/assets"),
        profiles.join("desktop/node_modules/dsh-pet/assets"),
    ];
    // 其余 profile 按目录名排序；已经列过的 web / desktop 不重复尝试。
    let mut other_profiles: Vec<String> = fs::read_dir(&profiles)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    other_profiles.sort();
    for profile in other_profiles {
        let candidate = profiles.join(&profile).join("node_modules/dsh-pet/assets");
        if !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }

    let mut reasons = managed_reason.into_iter().collect::<Vec<_>>();
    for candidate in candidates {
        match load_assets(&candidate) {
            Ok(assets) => {
                log::info!("pet: assets found at {}", assets.root.display());
                return Some(assets);
            }
            Err(reason) => reasons.push((candidate, reason)),
        }
    }
    let rendered = reasons
        .iter()
        .map(|(root, reason)| format!("{}: {}", root.display(), reason.render(active())))
        .collect::<Vec<_>>()
        .join("; ");
    log::info!(
        "pet: no usable dsh-pet assets found; keeping the floating badge ({})",
        rendered
    );
    None
}

/// 读取并校验一个素材目录：必须有合法的 `config.jsonc`（非空 idle 列表）和对应的 WebM 文件。
pub(crate) fn load_assets(root: &Path) -> Result<PetAssets, LocalizedMessage> {
    let manifest_path = root.join("config.jsonc");
    let contents = fs::read_to_string(&manifest_path).map_err(|error| {
        LocalizedMessage::new("pb.assets.read_manifest")
            .text("path", manifest_path.display().to_string())
            .text("error", error.to_string())
    })?;
    let idle = parse_idle(&contents).map_err(|reason| {
        LocalizedMessage::new("pb.assets.manifest_invalid")
            .text("path", manifest_path.display().to_string())
            .message("reason", reason)
    })?;
    let webm = root.join("webm");
    if !webm.is_dir() {
        return Err(LocalizedMessage::new("pb.assets.webm_not_directory")
            .text("path", webm.display().to_string()));
    }
    let first = webm.join(format!("{}.webm", idle[0]));
    if !first.is_file() {
        return Err(LocalizedMessage::new("pb.assets.idle_missing")
            .text("path", first.display().to_string()));
    }
    Ok(PetAssets {
        root: root.to_path_buf(),
        webm,
        idle,
    })
}

/// 从 `config.jsonc` 文本里取出 `animations.idle`（非空字符串数组）。
pub fn parse_idle(contents: &str) -> Result<Vec<String>, LocalizedMessage> {
    let cleaned = strip_jsonc(contents).map_err(|reason| {
        LocalizedMessage::new("pb.assets.invalid_jsonc").message("reason", reason)
    })?;
    let value: serde_json::Value = serde_json::from_str(&cleaned).map_err(|error| {
        LocalizedMessage::new("pb.assets.invalid_jsonc").text("reason", error.to_string())
    })?;
    let idle = value
        .get("animations")
        .and_then(|animations| animations.get("idle"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| LocalizedMessage::new("pb.assets.missing_idle_array"))?;
    let mut names = Vec::with_capacity(idle.len());
    for item in idle {
        let name = item
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| LocalizedMessage::new("pb.assets.idle_non_empty"))?;
        names.push(name.to_owned());
    }
    if names.is_empty() {
        return Err(LocalizedMessage::new("pb.assets.idle_empty"));
    }
    Ok(names)
}

/// 动画名必须只占一个文件名段（防路径穿越/绝对路径），不接受 `.`/`..`。
pub fn is_safe_animation_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !Path::new(name).is_absolute()
        && !name.chars().any(|ch| matches!(ch, '/' | '\\' | '\0'))
}

/// 主条目动画候选路径：用户覆盖 `main-animation/webm` 优先于包内 `webm/`。
pub fn main_animation_candidates(roots: &PetRoots, name: &str) -> Vec<PathBuf> {
    if !is_safe_animation_name(name) {
        return Vec::new();
    }
    vec![
        roots
            .user_root
            .join("main-animation")
            .join("webm")
            .join(format!("{name}.webm")),
        roots.package_root.join("webm").join(format!("{name}.webm")),
    ]
}

/// 词法规范化路径（不访问文件系统，`..` 只消掉普通段）。
fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(Component::ParentDir.as_os_str()),
            },
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 候选路径必须词法上位于 `root` 之内（含 `root` 本身）。
fn path_within(root: &Path, candidate: &Path) -> bool {
    let root = lexical_clean(root);
    let candidate = lexical_clean(candidate);
    candidate == root || candidate.starts_with(&root)
}

/// 解析某个条目的动画候选路径。
///
/// - main：用户覆盖 `{user_root}/main-animation/webm/{name}.webm` → 包内 `{package_root}/webm/{name}.webm`；
/// - pet pack：只查 `{user_root}/pet/{asset_root}-animation/{name}.webm`（平铺，无子目录，
///   严格隔离不回落主素材链）。
pub fn animation_candidates(roots: &PetRoots, asset_root: &str, name: &str) -> Vec<PathBuf> {
    if !is_safe_animation_name(name) {
        return Vec::new();
    }
    if asset_root == "main" {
        let user_base = roots.user_root.join("main-animation").join("webm");
        let package_base = roots.package_root.join("webm");
        return main_animation_candidates(roots, name)
            .into_iter()
            .filter(|path| path_within(&user_base, path) || path_within(&package_base, path))
            .collect();
    }
    if !is_valid_pet_id(asset_root) {
        return Vec::new();
    }
    let pet_root = roots.user_root.join("pet");
    let candidate = pet_root
        .join(format!("{asset_root}-animation"))
        .join(format!("{name}.webm"));
    if !path_within(&pet_root, &candidate) {
        return Vec::new();
    }
    vec![candidate]
}

/// 解析某个条目的动画文件路径（取首个实际存在的文件）。
pub fn resolve_animation_path(roots: &PetRoots, asset_root: &str, name: &str) -> Option<PathBuf> {
    animation_candidates(roots, asset_root, name)
        .into_iter()
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::{locate, locate_with_managed, parse_idle, strip_jsonc, PetAssets, PetRoots};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("dsh-glance-pet-assets-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temporary directory");
        dir
    }

    /// 在给定目录写一份最小素材：config.jsonc 里声明一个 idle，webm/ 里放对应文件。
    fn write_assets(root: &Path, idle: &[&str], with_file: bool) {
        fs::create_dir_all(root.join("webm")).expect("create webm directory");
        let names = idle
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        fs::write(
            root.join("config.jsonc"),
            format!(
                "// test fixture\n{{\n  // idle pool\n  \"animations\": {{\n    \"idle\": [{names},],\n  }},\n}}\n"
            ),
        )
        .expect("write config.jsonc");
        if with_file {
            if let Some(first) = idle.first() {
                fs::write(root.join("webm").join(format!("{first}.webm")), b"webm")
                    .expect("write idle animation");
            }
        }
    }

    #[test]
    fn jsonc_strips_comments_and_trailing_commas_without_touching_strings() {
        let source = r#"{
            // 行注释
            "url": "http://example.test/a//b",
            "escaped": "quote \" /* still a string */ // also",
            /* 块注释
               跨行 */
            "animations": {
                "idle": ["待机呼吸休闲", "第二段",],
            },
        }"#;
        let value: serde_json::Value =
            serde_json::from_str(&strip_jsonc(source).expect("JSONC cleans"))
                .expect("cleaned JSONC parses");
        assert_eq!(value["url"], "http://example.test/a//b");
        assert_eq!(value["escaped"], "quote \" /* still a string */ // also");
        assert_eq!(
            value["animations"]["idle"],
            serde_json::json!(["待机呼吸休闲", "第二段"])
        );
    }

    #[test]
    fn parse_idle_requires_a_non_empty_string_array() {
        assert_eq!(
            parse_idle(r#"{"animations":{"idle":["待机呼吸休闲"]}}"#).unwrap(),
            vec!["待机呼吸休闲".to_owned()]
        );
        assert!(parse_idle("{}").is_err());
        assert!(parse_idle(r#"{"animations":{"idle":[]}}"#).is_err());
        assert!(parse_idle(r#"{"animations":{"idle":[1]}}"#).is_err());
        assert!(parse_idle(r#"{"animations":{"idle":[""]}}"#).is_err());
        assert!(parse_idle("{ not json").is_err());
    }

    #[test]
    fn asset_errors_render_bilingually_with_nested_jsonc_chain() {
        use crate::i18n::Locale;

        let err = parse_idle("/*").unwrap_err();
        assert_eq!(
            err.render(Locale::ZhCn),
            "无效的 JSONC：JSONC 块注释未闭合（起始字节 0）"
        );
        assert_eq!(
            err.render(Locale::En),
            "invalid JSONC: unterminated JSONC block comment at byte 0"
        );
        let err = parse_idle("{}").unwrap_err();
        assert_eq!(err.render(Locale::ZhCn), "缺少 animations.idle 数组");
        assert_eq!(err.render(Locale::En), "missing animations.idle array");
        let err = parse_idle(r#"{"animations":{"idle":[1]}}"#).unwrap_err();
        assert_eq!(
            err.render(Locale::ZhCn),
            "animations.idle 必须是非空字符串数组"
        );
        assert_eq!(
            err.render(Locale::En),
            "animations.idle must contain non-empty strings"
        );
        let err = parse_idle(r#"{"animations":{"idle":[]}}"#).unwrap_err();
        assert_eq!(err.render(Locale::ZhCn), "animations.idle 为空");
        assert_eq!(err.render(Locale::En), "animations.idle is empty");
        let err = parse_idle("{ not json").unwrap_err();
        assert!(err.render(Locale::ZhCn).starts_with("无效的 JSONC："));
        assert!(err.render(Locale::En).starts_with("invalid JSONC: "));

        let root = temp_dir();
        fs::write(root.join("config.jsonc"), "/*").expect("write broken config");
        let manifest = root.join("config.jsonc");
        let err = super::load_assets(&root).expect_err("nested jsonc failure");
        assert_eq!(
            err.render(Locale::ZhCn),
            format!(
                "{}：无效的 JSONC：JSONC 块注释未闭合（起始字节 0）",
                manifest.display()
            )
        );
        assert_eq!(
            err.render(Locale::En),
            format!(
                "{}: invalid JSONC: unterminated JSONC block comment at byte 0",
                manifest.display()
            )
        );

        let missing_dir = temp_dir();
        let manifest = missing_dir.join("config.jsonc");
        let err = super::load_assets(&missing_dir).expect_err("missing manifest");
        let zh = err.render(Locale::ZhCn);
        assert!(
            zh.starts_with(&format!("无法读取 {}：", manifest.display())),
            "{zh}"
        );
        let en = err.render(Locale::En);
        assert!(
            en.starts_with(&format!("cannot read {}: ", manifest.display())),
            "{en}"
        );

        let missing_file = temp_dir();
        write_assets(&missing_file, &["idle1"], false);
        let first = missing_file.join("webm/idle1.webm");
        let err = super::load_assets(&missing_file).expect_err("missing webm file");
        assert_eq!(
            err.render(Locale::ZhCn),
            format!("缺少待机动画 {}", first.display())
        );
        assert_eq!(
            err.render(Locale::En),
            format!("idle animation {} is missing", first.display())
        );

        let empty_dir = temp_dir();
        write_assets(&empty_dir, &["idle1"], true);
        fs::remove_dir_all(empty_dir.join("webm")).expect("remove webm dir");
        fs::write(empty_dir.join("webm"), b"not a dir").expect("replace webm with file");
        let err = super::load_assets(&empty_dir).expect_err("webm is not a directory");
        assert_eq!(
            err.render(Locale::ZhCn),
            format!("{} 不是目录", empty_dir.join("webm").display())
        );
        assert_eq!(
            err.render(Locale::En),
            format!("{} is not a directory", empty_dir.join("webm").display())
        );
        fs::remove_dir_all(&root).expect("remove temporary directory");
        fs::remove_dir_all(&missing_dir).expect("remove temporary directory");
        fs::remove_dir_all(&missing_file).expect("remove temporary directory");
        fs::remove_dir_all(&empty_dir).expect("remove temporary directory");
    }

    #[test]
    fn configured_assets_dir_is_used_directly_and_bad_config_does_not_fall_back() {
        let base = temp_dir();
        let dsh_home = base.join("home");
        let web = dsh_home.join("profiles/web/node_modules/dsh-pet/assets");
        write_assets(&web, &["web-idle"], true);

        let explicit = base.join("explicit");
        write_assets(&explicit, &["explicit-idle"], true);
        let found = locate(&dsh_home, explicit.to_str().unwrap()).expect("explicit assets");
        assert_eq!(found.root, explicit);
        assert_eq!(found.idle, vec!["explicit-idle".to_owned()]);
        assert_eq!(
            found.animation_path("explicit-idle"),
            explicit.join("webm/explicit-idle.webm")
        );

        // 显式目录缺少动画文件：算失败，不回退到 profile 里的素材。
        let missing = base.join("missing-file");
        write_assets(&missing, &["broken"], false);
        assert!(locate(&dsh_home, missing.to_str().unwrap()).is_none());

        // 显式目录根本不存在：同样失败。
        let absent = base.join("absent");
        assert!(locate(&dsh_home, absent.to_str().unwrap()).is_none());

        fs::remove_dir_all(&base).expect("remove temporary directory");
    }

    #[test]
    fn search_prefers_web_then_desktop_then_sorted_profiles() {
        let base = temp_dir();
        let dsh_home = base.join("home");
        let assets = |profile: &str| {
            dsh_home
                .join("profiles")
                .join(profile)
                .join("node_modules/dsh-pet/assets")
        };

        // 只有两个其他 profile 时按目录名排序取第一个。
        write_assets(&assets("zeta"), &["zeta-idle"], true);
        write_assets(&assets("alpha"), &["alpha-idle"], true);
        let found = locate(&dsh_home, "").expect("profile assets");
        assert_eq!(found.root, assets("alpha"));

        // desktop 优先于排序更靠前的其他 profile。
        write_assets(&assets("desktop"), &["desktop-idle"], true);
        let found = locate(&dsh_home, "").expect("desktop assets");
        assert_eq!(found.root, assets("desktop"));

        // web 最优先。
        write_assets(&assets("web"), &["web-idle"], true);
        let found = locate(&dsh_home, "").expect("web assets");
        assert_eq!(found.root, assets("web"));

        // 无效的较早候选会被跳过：web 缺动画文件时回退到 desktop。
        fs::remove_file(assets("web").join("webm/web-idle.webm")).expect("break web assets");
        let found = locate(&dsh_home, "").expect("fallback to desktop");
        assert_eq!(found.root, assets("desktop"));

        fs::remove_dir_all(&base).expect("remove temporary directory");
    }

    #[test]
    fn managed_downloaded_assets_are_preferred_over_profile_install() {
        let base = temp_dir();
        let dsh_home = base.join("home");
        let web = dsh_home.join("profiles/web/node_modules/dsh-pet/assets");
        write_assets(&web, &["web-idle"], true);
        let managed = base.join("data/dsh-glance/pet-assets");
        write_assets(&managed, &["managed-idle"], true);

        let found = locate_with_managed(&dsh_home, "", Some(&managed)).expect("managed assets");
        assert_eq!(found.root, managed);
        assert_eq!(found.idle, vec!["managed-idle".to_owned()]);

        // 显式配置的 assets_dir 仍是最高优先级。
        let explicit = base.join("explicit");
        write_assets(&explicit, &["explicit-idle"], true);
        let found = locate_with_managed(&dsh_home, explicit.to_str().unwrap(), Some(&managed))
            .expect("explicit assets");
        assert_eq!(found.root, explicit);

        fs::remove_dir_all(&base).expect("remove temporary directory");
    }

    #[test]
    fn missing_assets_return_none() {
        let base = temp_dir();
        let dsh_home = base.join("no-dsh");
        assert!(locate(&dsh_home, "").is_none());
        fs::remove_dir_all(&base).expect("remove temporary directory");
    }

    #[test]
    fn animation_path_is_inside_the_webm_directory() {
        let assets = PetAssets {
            root: PathBuf::from("/assets"),
            webm: PathBuf::from("/assets/webm"),
            idle: vec!["待机呼吸休闲".to_owned()],
        };
        assert_eq!(
            assets.animation_path("待机呼吸休闲"),
            PathBuf::from("/assets/webm/待机呼吸休闲.webm")
        );
    }

    #[test]
    fn animation_path_resolution_is_safe_and_prefers_user_override() {
        let base = temp_dir();
        let package = base.join("package");
        fs::create_dir_all(package.join("webm")).unwrap();
        fs::write(package.join("webm").join("idle.webm"), b"pkg").unwrap();
        let roots = PetRoots {
            package_root: package.clone(),
            user_root: base.join("user"),
        };
        assert_eq!(
            super::resolve_animation_path(&roots, "main", "idle"),
            Some(package.join("webm/idle.webm"))
        );
        let override_file = roots
            .user_root
            .join("main-animation")
            .join("webm")
            .join("idle.webm");
        fs::create_dir_all(override_file.parent().unwrap()).unwrap();
        fs::write(&override_file, b"user").unwrap();
        assert_eq!(
            super::resolve_animation_path(&roots, "main", "idle"),
            Some(override_file)
        );
        assert_eq!(
            super::resolve_animation_path(&roots, "main", "missing"),
            None
        );
        for bad in ["", ".", "..", "../idle", "a/b", "a\\b", "/abs", "a\0b"] {
            assert!(!super::is_safe_animation_name(bad), "{bad:?}");
            assert!(super::main_animation_candidates(&roots, bad).is_empty());
            assert_eq!(
                super::resolve_animation_path(&roots, "main", bad),
                None,
                "{bad:?}"
            );
        }
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pack_animation_root_is_flat_isolated_and_rejects_escapes() {
        let base = temp_dir();
        let package = base.join("package");
        fs::create_dir_all(package.join("webm")).unwrap();
        fs::write(package.join("webm").join("idle.webm"), b"pkg").unwrap();
        let user_root = base.join("user");
        let roots = PetRoots {
            package_root: package.clone(),
            user_root: user_root.clone(),
        };
        let pig_dir = user_root.join("pet/pig-animation");
        fs::create_dir_all(&pig_dir).unwrap();
        fs::write(pig_dir.join("idle.webm"), b"pig").unwrap();
        fs::create_dir_all(pig_dir.join("webm")).unwrap();
        fs::write(pig_dir.join("webm/nested.webm"), b"nested").unwrap();
        let cow_dir = user_root.join("pet/cow-animation");
        fs::create_dir_all(&cow_dir).unwrap();
        fs::write(cow_dir.join("cow-idle.webm"), b"cow").unwrap();

        // 专属动画根是平铺目录：找到自己的文件，不认 webm/ 子目录。
        assert_eq!(
            super::resolve_animation_path(&roots, "pig", "idle"),
            Some(pig_dir.join("idle.webm"))
        );
        assert_eq!(
            super::resolve_animation_path(&roots, "cow", "cow-idle"),
            Some(cow_dir.join("cow-idle.webm"))
        );
        assert_eq!(super::resolve_animation_path(&roots, "pig", "nested"), None);
        // 跨条目与主素材严格隔离：缺失时绝不回落包内或其它 pack 的素材。
        assert_eq!(
            super::resolve_animation_path(&roots, "pig", "cow-idle"),
            None
        );
        assert_eq!(super::resolve_animation_path(&roots, "cow", "idle"), None);
        assert_eq!(
            super::resolve_animation_path(&roots, "absent", "idle"),
            None
        );
        // 前缀或动画名的路径逃逸被拒绝。
        for bad_root in [
            "", ".", "..", "../evil", "a/b", "a\\b", "a:b", "/abs", "a\0b",
        ] {
            assert!(super::animation_candidates(&roots, bad_root, "idle").is_empty());
            assert_eq!(
                super::resolve_animation_path(&roots, bad_root, "idle"),
                None,
                "{bad_root:?}"
            );
        }
        assert_eq!(
            super::resolve_animation_path(&roots, "pig", "../idle"),
            None
        );
        fs::remove_dir_all(&base).unwrap();
    }
}
