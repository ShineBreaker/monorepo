//! dsh-pet 素材定位：读取 `assets/config.jsonc`（JSONC）并校验 `webm/` 里的 idle 动画。
//!
//! 搜索顺序（`dsh_home` 已由配置展开 `~`）：
//! 1. 显式配置的 `pet.assets_dir`（无效时直接失败，不再回退）；
//! 2. `$DSH_HOME/profiles/web/node_modules/dsh-pet/assets`；
//! 3. `$DSH_HOME/profiles/desktop/node_modules/dsh-pet/assets`；
//! 4. `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets`，按目录名排序取第一个有效目录。

use std::fs;
use std::path::{Path, PathBuf};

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

/// 在候选位置里找出第一份可用的素材；失败时记一条 info 说明原因。
pub fn locate(dsh_home: &Path, assets_dir: &str) -> Option<PetAssets> {
    if !assets_dir.trim().is_empty() {
        let root = PathBuf::from(assets_dir);
        return match load_assets(&root) {
            Ok(assets) => {
                log::info!("pet: using configured assets at {}", assets.root.display());
                Some(assets)
            }
            Err(reason) => {
                log::info!(
                    "pet: configured assets_dir {:?} is unusable: {reason}",
                    assets_dir
                );
                None
            }
        };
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

    let mut reasons = Vec::new();
    for candidate in candidates {
        match load_assets(&candidate) {
            Ok(assets) => {
                log::info!("pet: assets found at {}", assets.root.display());
                return Some(assets);
            }
            Err(reason) => reasons.push(format!("{}: {reason}", candidate.display())),
        }
    }
    log::info!(
        "pet: no usable dsh-pet assets found; keeping the floating badge ({})",
        reasons.join("; ")
    );
    None
}

/// 读取并校验一个素材目录：必须有合法的 `config.jsonc`（非空 idle 列表）和对应的 WebM 文件。
fn load_assets(root: &Path) -> Result<PetAssets, String> {
    let manifest_path = root.join("config.jsonc");
    let contents = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?;
    let idle =
        parse_idle(&contents).map_err(|reason| format!("{}: {reason}", manifest_path.display()))?;
    let webm = root.join("webm");
    if !webm.is_dir() {
        return Err(format!("{} is not a directory", webm.display()));
    }
    let first = webm.join(format!("{}.webm", idle[0]));
    if !first.is_file() {
        return Err(format!("idle animation {} is missing", first.display()));
    }
    Ok(PetAssets {
        root: root.to_path_buf(),
        webm,
        idle,
    })
}

/// 从 `config.jsonc` 文本里取出 `animations.idle`（非空字符串数组）。
pub fn parse_idle(contents: &str) -> Result<Vec<String>, String> {
    let cleaned = strip_jsonc(contents);
    let value: serde_json::Value =
        serde_json::from_str(&cleaned).map_err(|error| format!("invalid JSONC: {error}"))?;
    let idle = value
        .get("animations")
        .and_then(|animations| animations.get("idle"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "missing animations.idle array".to_owned())?;
    let mut names = Vec::with_capacity(idle.len());
    for item in idle {
        let name = item
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| "animations.idle must contain non-empty strings".to_owned())?;
        names.push(name.to_owned());
    }
    if names.is_empty() {
        return Err("animations.idle is empty".to_owned());
    }
    Ok(names)
}

/// 去掉 JSONC 的 `//` 行注释、`/* */` 块注释和尾逗号；字符串里的内容原样保留。
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut stripped = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            stripped.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
        } else if byte == b'"' {
            in_string = true;
            stripped.push(byte);
            index += 1;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
        } else {
            stripped.push(byte);
            index += 1;
        }
    }
    // 输入是 UTF-8，且这里只删除了完整的 ASCII 注释/逗号，去掉的字节不会劈开多字节字符。
    let text = String::from_utf8(stripped).expect("JSONC stripping keeps valid UTF-8");
    remove_trailing_commas(&text)
}

/// 删除对象/数组闭合符前的尾逗号；只处理字符串之外的位置。
fn remove_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            output.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            output.push(byte);
            index += 1;
            continue;
        }
        if byte == b',' {
            let mut lookahead = index + 1;
            while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                lookahead += 1;
            }
            if matches!(bytes.get(lookahead), Some(b'}' | b']')) {
                index += 1;
                continue;
            }
        }
        output.push(byte);
        index += 1;
    }
    String::from_utf8(output).expect("trailing comma removal keeps valid UTF-8")
}

#[cfg(test)]
mod tests {
    use super::{locate, parse_idle, strip_jsonc, PetAssets};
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
            serde_json::from_str(&strip_jsonc(source)).expect("cleaned JSONC parses");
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
}
