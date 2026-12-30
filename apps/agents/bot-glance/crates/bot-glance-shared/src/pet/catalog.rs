//! 统一目录按回退优先级排序，运行时只实例化首个能播放的条目。
use super::{
    assets, codex,
    config::{flatten_pets, read_all_config, PetInstanceConfig, PetRoots},
    paths, portrait,
};
use crate::config::Config;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn valid_slug(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && !s.starts_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub fn valid_id(s: &str) -> bool {
    match s.split_once(':') {
        Some(("codex" | "portrait", slug)) => valid_slug(slug),
        Some(_) => false,
        None => bot_glance_core::pet::is_valid_pet_id(s),
    }
}
#[derive(Debug, Clone)]
pub enum Source {
    Video(PetRoots, Box<PetInstanceConfig>, String, PathBuf),
    Sprite(PathBuf),
    Portrait(PathBuf),
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub managed: bool,
}
impl Entry {
    pub fn root(&self) -> &Path {
        match &self.source {
            Source::Video(roots, ..) => &roots.package_root,
            Source::Portrait(path) | Source::Sprite(path) => path,
        }
    }
    pub fn preview(&self) -> io::Result<super::image::DecodedImage> {
        match &self.source {
            Source::Sprite(dir) => codex::Sheet::open(dir)?.frame("idle", 0),
            Source::Portrait(dir) => portrait::Portrait::open(dir)?.image("idle"),
            Source::Video(roots, pet, ..) => video_preview(roots, &pet.asset_root),
        }
    }
    pub fn delete(&self) -> io::Result<()> {
        let (prefix, slug) = self.id.split_once(':').ok_or_else(invalid)?;
        let root = match prefix {
            "codex" => paths::codex_managed_root_with_env(&paths::env),
            "portrait" => paths::portraits_managed_root_with_env(&paths::env),
            _ => None,
        }
        .ok_or_else(invalid)?;
        if !self.managed
            || !valid_slug(slug)
            || self.root() != root.join(slug)
            || !fs::symlink_metadata(self.root())?.is_dir()
        {
            return Err(invalid());
        }
        check_root(&root)?;
        fs::remove_dir_all(self.root())
    }
}

fn video_preview(roots: &PetRoots, asset_root: &str) -> io::Result<super::image::DecodedImage> {
    let candidates: Vec<PathBuf> = if asset_root == "main" {
        vec![
            roots.user_root.join("main-animation").join("logo.png"),
            roots.package_root.join("logo.png"),
            roots
                .user_root
                .join("main-animation")
                .join("main-character.png"),
            roots.package_root.join("main-character.png"),
        ]
    } else if bot_glance_core::pet::is_valid_pet_id(asset_root) {
        let base = roots
            .user_root
            .join("pet")
            .join(format!("{asset_root}-animation"));
        vec![
            base.join("logo.png"),
            base.join("preview.png"),
            base.join("main-character.png"),
        ]
    } else {
        Vec::new()
    };
    let path = candidates
        .into_iter()
        .find(|p| p.is_file() && !p.is_symlink())
        .ok_or_else(|| io::Error::other("video"))?;
    let image = super::image::decode_image_path(&path).map_err(io::Error::other)?;
    // 三视图设定图（如 main-character.png，宽 > 高*1.5）取左侧正面像做缩略图。
    if path.file_name().and_then(|s| s.to_str()) == Some("main-character.png")
        && image.width > image.height.saturating_mul(3) / 2
    {
        let crop_w = (image.width / 3).max(1);
        let mut out = Vec::with_capacity((crop_w * image.height * 4) as usize);
        for y in 0..image.height {
            let start = (y * image.width * 4) as usize;
            out.extend_from_slice(&image.premul_bgra[start..start + (crop_w * 4) as usize]);
        }
        return Ok(super::image::DecodedImage {
            width: crop_w,
            height: image.height,
            premul_bgra: out,
        });
    }
    Ok(image)
}

pub fn discover(cfg: &Config) -> Vec<Entry> {
    let mut out = Vec::new();
    if let Some(roots) = super::asset_roots(cfg) {
        if let Ok(merged) = read_all_config(&roots, true) {
            for pet in flatten_pets(&merged)
                .into_iter()
                .filter(|p| p.display.is_desktop_visible())
            {
                let first = pet.entry.animations.idle.iter().find_map(|n| {
                    assets::resolve_animation_path(&roots, &pet.asset_root, n)
                        .map(|p| (n.clone(), p))
                });
                if let Some((name, path)) = first {
                    out.push(Entry {
                        id: pet.id.clone(),
                        name: pet.name.clone(),
                        source: Source::Video(roots.clone(), Box::new(pet), name, path),
                        managed: false,
                    })
                }
            }
        }
    }
    out.sort_by_key(|x| x.id != "main");
    out.extend(images(&paths::env));
    out
}

pub fn images(env: paths::EnvLookup<'_>) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (root, portrait, managed) in [
        (paths::portraits_managed_root_with_env(env), true, true),
        (paths::codex_managed_root_with_env(env), false, true),
        (paths::petdex_external_root_with_env(env), false, false),
        (paths::codex_external_root_with_env(env), false, false),
    ] {
        let Some(root) = root else { continue };
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        let mut dirs = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect::<Vec<_>>();
        dirs.sort();
        for dir in dirs {
            let Some(slug) = dir
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| valid_slug(s))
            else {
                continue;
            };
            let item = if portrait {
                portrait::Portrait::open(&dir).map(|p| Entry {
                    id: format!("portrait:{slug}"),
                    name: p.name,
                    source: Source::Portrait(dir.clone()),
                    managed,
                })
            } else {
                codex::metadata(&dir).map(|(name, _, _)| Entry {
                    id: format!("codex:{slug}"),
                    name,
                    source: Source::Sprite(dir.clone()),
                    managed,
                })
            };
            match item {
                Ok(item) => {
                    if seen.insert(item.id.clone()) {
                        out.push(item)
                    }
                }
                Err(e) => log::warn!("pet {slug}: {e}"),
            }
        }
    }
    out.sort_by(|a, b| {
        let priority = |item: &Entry| match &item.source {
            Source::Portrait(_) => 0,
            _ if item.id == "codex:boba" => 1,
            _ => 2,
        };
        priority(a)
            .cmp(&priority(b))
            .then(a.name.cmp(&b.name))
            .then(a.id.cmp(&b.id))
    });
    out
}

pub fn candidates<'a>(entries: &'a [Entry], selected: &'a str) -> impl Iterator<Item = &'a Entry> {
    let preferred = entries.iter().find(|e| e.id == selected);
    if preferred.is_none() && !selected.is_empty() {
        log::warn!("pet unavailable: {selected}");
    }
    preferred
        .into_iter()
        .chain(entries.iter().filter(move |e| e.id != selected))
}

pub(super) fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}
pub(super) fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid());
    }
    Ok(bytes)
}
fn check_root(root: &Path) -> io::Result<()> {
    if !root.is_absolute() || root.ancestors().take(2).any(Path::is_symlink) {
        return Err(invalid());
    }
    for dir in [
        paths::codex_external_root_with_env(&paths::env),
        paths::petdex_external_root_with_env(&paths::env),
    ]
    .into_iter()
    .flatten()
    {
        if root.starts_with(&dir) || dir.starts_with(root) {
            return Err(invalid());
        }
        if let (Ok(a), Ok(b)) = (root.canonicalize(), dir.canonicalize()) {
            if a.starts_with(&b) || b.starts_with(a) {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
pub fn new_slug() -> String {
    format!(
        "pet-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}

/// 同一文件系统内准备完整包，检查通过再替换；替换失败保留旧包。
pub(super) fn install(
    root: &Path,
    slug: &str,
    replace: bool,
    prepare: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !valid_slug(slug) {
        return Err(invalid());
    }
    check_root(root)?;
    fs::create_dir_all(root)?;
    let target = root.join(slug);
    if target.is_symlink() {
        return Err(invalid());
    }
    let exists = target.try_exists()?;
    if exists && (!replace || !target.is_dir()) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let staging = root.join(format!(".{}", new_slug()));
    fs::create_dir(&staging)?;
    let result = prepare(&staging).and_then(|()| {
        use std::os::unix::ffi::OsStrExt;
        let path =
            |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| invalid());
        let (a, b) = (path(&staging)?, path(&target)?);
        let flags = if exists {
            libc::RENAME_EXCHANGE
        } else {
            libc::RENAME_NOREPLACE
        };
        // SAFETY: 两个绝对路径均来自存活的 CString，交换目录时不会暴露半成品。
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                flags,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    });
    if result.is_err() || exists {
        if let Err(e) = fs::remove_dir_all(staging) {
            log::warn!("pet staging cleanup: {e}")
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_preview_prefers_logo_and_crops_turnaround_sheet() {
        let root = std::env::temp_dir().join(format!("bot-glance-vprev-{}", new_slug()));
        fs::create_dir_all(&root).unwrap();
        let roots = PetRoots {
            package_root: root.clone(),
            user_root: root.join("user"),
        };
        let sheet = root.join("main-character.png");
        image::RgbaImage::from_pixel(9, 4, image::Rgba([10, 20, 30, 255]))
            .save(&sheet)
            .unwrap();
        let cropped = video_preview(&roots, "main").unwrap();
        assert_eq!((cropped.width, cropped.height), (3, 4));
        let logo = root.join("logo.png");
        image::RgbaImage::from_pixel(5, 5, image::Rgba([40, 50, 60, 255]))
            .save(&logo)
            .unwrap();
        let head = video_preview(&roots, "main").unwrap();
        assert_eq!((head.width, head.height), (5, 5));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn one_active_only_and_safe_ids() {
        for id in ["main", "小猫", "portrait:alice", "codex:boba"] {
            assert!(valid_id(id));
        }
        for id in [
            "codex:",
            "../x",
            "dsh:evil",
            "portrait:../a",
            "codex:/x",
            "codex:-bad",
        ] {
            assert!(!valid_id(id));
        }
        let entries = ["main", "codex:boba"].map(|id| Entry {
            id: id.into(),
            name: id.into(),
            source: Source::Sprite(PathBuf::new()),
            managed: false,
        });
        for s in ["", "missing", "codex:boba"] {
            assert_eq!(
                candidates(&entries, s).next().unwrap().id,
                if s.starts_with("codex:") { s } else { "main" }
            )
        }
    }
}
