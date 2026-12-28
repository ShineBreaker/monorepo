//! 本地表情包素材：上游 `memes` 描述表（名称 → 描述）与本地 `memes/<名称>.png` 图片。
//!
//! 上游把图片挂在自带 HTTP 服务（`/pic/memes/<素材根>/<名称>.png`）上；原生桌宠直接读本地
//! 素材根，并按 `asset_root` 隔离（与 [`bot_glance_core::pet_assets::animation_candidates`] 同一条
//! 规则）：
//! - main：用户覆盖 `{user_root}/memes/<名称>.png` → 素材包 `{package_root}/memes/<名称>.png`；
//! - pet pack：只查 `{user_root}/pet/<asset_root>-memes/<名称>.png`，不回落主素材链。
//!
//! 名称必须是单段文件名；目录与文件都必须解析到素材根之内（越界软链接一律跳过）。

use super::status::WorkState;
use bot_glance_core::pet::PetRoots;
use std::path::{Path, PathBuf};

/// 一个可用的本地表情包：名称、提示词描述与已校验的本地图片路径。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemeEntry {
    pub name: String,
    /// 上游描述表里的提示词说明（只作菜单悬浮提示，不进气泡台词）。
    pub desc: String,
    pub path: PathBuf,
}

impl MemeEntry {
    /// 点播时的气泡台词：只报表情包名称，不把提示词描述读给用户听。
    pub fn say_text(&self) -> String {
        self.name.clone()
    }
}

/// `asset_root` 对应的表情包目录（用户覆盖在前、素材包在后）；非法/越界名返回空。
pub fn meme_dirs(roots: &PetRoots, asset_root: &str) -> Vec<PathBuf> {
    if asset_root == "main" {
        return vec![
            roots.user_root.join("memes"),
            roots.package_root.join("memes"),
        ];
    }
    if !bot_glance_core::pet::is_valid_pet_id(asset_root) {
        return Vec::new();
    }
    vec![roots
        .user_root
        .join("pet")
        .join(format!("{asset_root}-memes"))]
}

/// 表情包图片的候选路径：按 `asset_root` 的目录顺序拼 `<名称>.png`。
pub fn meme_candidates(roots: &PetRoots, asset_root: &str, name: &str) -> Vec<PathBuf> {
    if !bot_glance_core::pet_assets::is_safe_animation_name(name) {
        return Vec::new();
    }
    meme_dirs(roots, asset_root)
        .into_iter()
        .map(|dir| dir.join(format!("{name}.png")))
        .collect()
}

/// 解析本地表情包图片路径：缺文件、目录越界（软链接指到素材根外）或文件越界都返回 `None`。
pub fn meme_path(roots: &PetRoots, asset_root: &str, name: &str) -> Option<PathBuf> {
    let bases: Vec<PathBuf> = if asset_root == "main" {
        vec![roots.user_root.clone(), roots.package_root.clone()]
    } else if bot_glance_core::pet::is_valid_pet_id(asset_root) {
        vec![roots.user_root.clone()]
    } else {
        Vec::new()
    };
    meme_candidates(roots, asset_root, name)
        .into_iter()
        .enumerate()
        .find_map(|(index, candidate)| confined_file(&bases[index], &candidate))
}

/// 校验候选文件存在，且其所在目录与文件本身解析后都仍在素材根之内。
fn confined_file(root: &Path, candidate: &Path) -> Option<PathBuf> {
    if !candidate.is_file() {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let dir = candidate.parent()?.canonicalize().ok()?;
    // 目录本身是越界软链接时直接跳过（不跟随到素材根外）。
    if !dir.starts_with(&root) {
        return None;
    }
    let resolved = candidate.canonicalize().ok()?;
    // 文件本身是软链接且指到别处时跳过（同目录内互链无害，但只在确指同目录时放行）。
    (resolved.parent() == Some(dir.as_path())).then(|| candidate.to_path_buf())
}

/// 按描述表生成本条目的可用表情包列表：缺图、名称不安全或越界的条目直接跳过。
pub fn catalog(roots: &PetRoots, asset_root: &str, table: &[(String, String)]) -> Vec<MemeEntry> {
    table
        .iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .filter_map(|(name, desc)| {
            let path = meme_path(roots, asset_root, name)?;
            Some(MemeEntry {
                name: name.clone(),
                desc: desc.clone(),
                path,
            })
        })
        .collect()
}

/// 按名称在已解析的目录里查条目。
pub fn lookup<'a>(entries: &'a [MemeEntry], name: &str) -> Option<&'a MemeEntry> {
    entries.iter().find(|entry| entry.name == name)
}

/// 哪些工作档位在进入时随机配一张表情包：完成、出错与等待（决策 2026-12-28 #1）。
pub fn random_pick_state(state: WorkState) -> bool {
    matches!(
        state,
        WorkState::Waiting | WorkState::Success | WorkState::Error
    )
}

/// 给指定工作档位随机抽一张表情包名称；不在配图档位或目录为空时返回 `None`。
pub fn random_for_state(
    entries: &[MemeEntry],
    state: WorkState,
    rng: &mut dyn FnMut() -> f64,
) -> Option<String> {
    if !random_pick_state(state) || entries.is_empty() {
        return None;
    }
    let index = random_index(entries.len(), rng);
    Some(entries[index].name.clone())
}

/// 与 [`random_for_state`] 相同，但输入是可用表情包名称列表（工作态流只需名称）。
pub fn random_name_for_state(
    names: &[String],
    state: WorkState,
    rng: &mut dyn FnMut() -> f64,
) -> Option<String> {
    if !random_pick_state(state) || names.is_empty() {
        return None;
    }
    let index = random_index(names.len(), rng);
    Some(names[index].clone())
}

/// 抽一个 `[0, len)` 下标；越界/非有限随机值夹到端点，与上游 `pick` 口径一致。
fn random_index(len: usize, rng: &mut dyn FnMut() -> f64) -> usize {
    let roll = rng();
    if roll.is_finite() && roll > 0.0 {
        ((roll * len as f64).floor() as usize).min(len - 1)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_roots() -> (PathBuf, PetRoots) {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("bot-glance-pet-memes-{}-{id}", std::process::id()));
        let roots = PetRoots {
            package_root: base.join("package"),
            user_root: base.join("user"),
        };
        fs::create_dir_all(roots.package_root.join("memes")).unwrap();
        fs::create_dir_all(roots.user_root.join("memes")).unwrap();
        (base, roots)
    }

    #[test]
    fn catalog_skips_missing_files_and_unsafe_names() {
        let (base, roots) = temp_roots();
        fs::write(roots.package_root.join("memes/可爱.png"), b"png").unwrap();
        fs::write(roots.package_root.join("memes/深度睡眠.png"), b"png").unwrap();
        // 用户根同名文件优先。
        fs::write(roots.user_root.join("memes/可爱.png"), b"user").unwrap();
        // 越界名字即使文件存在也不认。
        fs::write(base.join("outer.png"), b"png").unwrap();

        let table = vec![
            ("可爱".to_owned(), "标准卖萌".to_owned()),
            ("不存在".to_owned(), "缺图".to_owned()),
            ("../outer".to_owned(), "越界".to_owned()),
            ("深度睡眠".to_owned(), "趴着呼呼大睡".to_owned()),
        ];
        let entries = catalog(&roots, "main", &table);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["可爱", "深度睡眠"]
        );
        assert_eq!(
            entries[0].path,
            roots.user_root.join("memes/可爱.png"),
            "用户覆盖优先于素材包"
        );
        // 气泡台词只说表情名，不把描述表里的提示词读出去。
        assert_eq!(entries[0].say_text(), "可爱");
        assert_eq!(entries[0].desc, "标准卖萌");
    }

    #[test]
    fn pet_pack_memes_are_isolated_from_the_main_chain() {
        let (_base, roots) = temp_roots();
        fs::write(roots.package_root.join("memes/共享.png"), b"png").unwrap();
        let pack_dir = roots.user_root.join("pet/packy-memes");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::write(pack_dir.join("包内.png"), b"png").unwrap();

        // pack 只认自己的目录：主素材链里的同名图不给 pack 用。
        assert_eq!(
            meme_path(&roots, "packy", "包内"),
            Some(pack_dir.join("包内.png"))
        );
        assert_eq!(meme_path(&roots, "packy", "共享"), None);
        // main 也不看 pack 目录。
        assert_eq!(
            meme_path(&roots, "main", "共享"),
            Some(roots.package_root.join("memes/共享.png"))
        );
        assert_eq!(meme_path(&roots, "main", "包内"), None);
        // 非法 asset_root 直接没有候选路径。
        assert!(meme_candidates(&roots, "../evil", "共享").is_empty());
        assert_eq!(meme_path(&roots, "../evil", "共享"), None);
    }

    #[test]
    fn meme_path_rejects_traversal_absolute_and_escaping_symlinks() {
        let (base, roots) = temp_roots();
        for name in ["../outer", "a/b", "/etc/passwd", "", ".", ".."] {
            assert_eq!(
                meme_path(&roots, "main", name),
                None,
                "unsafe name {name:?} must not resolve"
            );
            assert!(meme_candidates(&roots, "main", name).is_empty());
        }
        assert_eq!(meme_path(&roots, "main", "可爱"), None, "缺图返回 None");

        // 目录本身是越界软链接：整个目录都不可用。
        let (base2, roots2) = temp_roots();
        fs::remove_dir(roots2.user_root.join("memes")).unwrap();
        let outside2 = base2.join("outside");
        fs::create_dir_all(&outside2).unwrap();
        fs::write(outside2.join("越界.png"), b"png").unwrap();
        std::os::unix::fs::symlink(&outside2, roots2.user_root.join("memes")).unwrap();
        assert_eq!(
            meme_path(&roots2, "main", "越界"),
            None,
            "越界的 memes 目录软链接被跳过"
        );

        // 文件本身是指到素材根外的软链接：跳过。
        let (base3, roots3) = temp_roots();
        let outside3 = base3.join("outside-file");
        fs::create_dir_all(&outside3).unwrap();
        fs::write(outside3.join("越界文件.png"), b"png").unwrap();
        std::os::unix::fs::symlink(
            outside3.join("越界文件.png"),
            roots3.user_root.join("memes/越界文件.png"),
        )
        .unwrap();
        assert_eq!(meme_path(&roots3, "main", "越界文件"), None);
        let _ = base;
    }

    #[test]
    fn random_pick_only_for_waiting_success_error_and_is_stable() {
        let entries = vec![
            MemeEntry {
                name: "a".to_owned(),
                desc: "甲".to_owned(),
                path: PathBuf::from("/x/a.png"),
            },
            MemeEntry {
                name: "b".to_owned(),
                desc: "乙".to_owned(),
                path: PathBuf::from("/x/b.png"),
            },
        ];
        let mut zero = || 0.0;
        assert_eq!(
            random_for_state(&entries, WorkState::Success, &mut zero),
            Some("a".to_owned())
        );
        let mut half = || 0.5;
        assert_eq!(
            random_for_state(&entries, WorkState::Error, &mut half),
            Some("b".to_owned())
        );
        let mut one = || 1.0;
        assert_eq!(
            random_for_state(&entries, WorkState::Waiting, &mut one),
            Some("b".to_owned()),
            "越界随机值夹到最后一项"
        );
        // 进行中的档位不配图，也不消耗随机数。
        let mut none_calls = 0;
        let mut counted = || {
            none_calls += 1;
            0.5
        };
        for state in [WorkState::Thinking, WorkState::Working, WorkState::Result] {
            assert_eq!(random_for_state(&entries, state, &mut counted), None);
        }
        assert_eq!(none_calls, 0);
        assert_eq!(random_for_state(&[], WorkState::Success, &mut half), None);

        // 名称列表版本（工作态流用）与目录版本同口径。
        let names = vec!["a".to_owned(), "b".to_owned()];
        let mut half = || 0.5;
        assert_eq!(
            random_name_for_state(&names, WorkState::Success, &mut half),
            Some("b".to_owned())
        );
        assert_eq!(
            random_name_for_state(&names, WorkState::Working, &mut half),
            None
        );
        assert_eq!(
            random_name_for_state(&[], WorkState::Error, &mut half),
            None
        );
    }
}
