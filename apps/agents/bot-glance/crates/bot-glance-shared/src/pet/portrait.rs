//! 立绘编辑草稿使用绝对路径，写入的 v1 包只包含自身图片的相对路径。
use super::{
    catalog::{self, invalid, read},
    image::{decode_image_bytes, decode_image_path, DecodedImage, MAX_IMAGE_BYTES},
    paths,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub const STATES: [&str; 11] = [
    "idle", "thinking", "working", "waiting", "success", "error", "result", "click", "drag",
    "sleep", "whisper",
];
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Portrait {
    pub version: u32,
    pub name: String,
    pub size: u32,
    pub fade_ms: u64,
    pub fixed: bool,
    pub physics_throw: bool,
    pub allow_flip: bool,
    pub breathing: bool,
    pub click_hold_ms: u64,
    pub states: BTreeMap<String, PathBuf>,
}
impl Default for Portrait {
    fn default() -> Self {
        Self {
            version: 1,
            name: String::new(),
            size: 280,
            fade_ms: 150,
            fixed: false,
            physics_throw: false,
            allow_flip: false,
            breathing: false,
            click_hold_ms: 1200,
            states: BTreeMap::new(),
        }
    }
}
impl Portrait {
    fn validate(&self) -> io::Result<()> {
        if self.version != 1
            || self.name.trim().is_empty()
            || self.name.chars().count() > 80
            || !(120..=640).contains(&self.size)
            || self.fade_ms > 250
            || !(100..=10000).contains(&self.click_hold_ms)
            || !self.states.contains_key("idle")
            || !self.states.keys().all(|k| STATES.contains(&k.as_str()))
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn open(root: &Path) -> io::Result<Self> {
        let mut model: Self =
            serde_json::from_slice(&read(&root.join("portrait.json"), 1024 * 1024)?)?;
        model.validate()?;
        let base = root.canonicalize()?;
        for path in model.states.values_mut() {
            if !path.components().all(|p| matches!(p, Component::Normal(_))) {
                return Err(invalid());
            }
            let full = root.join(&*path).canonicalize()?;
            if !full.starts_with(&base) || !full.is_file() {
                return Err(invalid());
            }
            *path = full;
        }
        Ok(model)
    }
    pub fn resolve<'a>(&self, key: &'a str) -> Option<&'a str> {
        if self.states.contains_key(key) {
            return Some(key);
        }
        match key {
            "working" if self.states.contains_key("thinking") => Some("thinking"),
            "result" if self.states.contains_key("working") => Some("working"),
            "click" | "drag" | "whisper" | "sleep" => None,
            _ => self.states.contains_key("idle").then_some("idle"),
        }
    }
    pub fn image(&self, key: &str) -> io::Result<DecodedImage> {
        let path = self
            .states
            .get(self.resolve(key).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        decode_image_path(path).map_err(io::Error::other)
    }
    pub fn save(&self, id: Option<&str>) -> io::Result<String> {
        let root = paths::portraits_managed_root_with_env(&paths::env).ok_or_else(invalid)?;
        self.save_at(&root, id)
    }
    fn save_at(&self, root: &Path, id: Option<&str>) -> io::Result<String> {
        self.validate()?;
        let slug = match id {
            Some(id) => id.strip_prefix("portrait:").ok_or_else(invalid)?.to_owned(),
            None => catalog::new_slug(),
        };
        catalog::install(root, &slug, id.is_some(), |dir| {
            fs::create_dir(dir.join("images"))?;
            let mut model = self.clone();
            let mut written = BTreeMap::new();
            for (key, path) in &mut model.states {
                if let Some(saved) = written.get(path) {
                    *path = PathBuf::clone(saved);
                    continue;
                }
                let bytes = read(path, MAX_IMAGE_BYTES)?;
                let ext = match image::guess_format(&bytes) {
                    Ok(image::ImageFormat::Png) => "png",
                    Ok(image::ImageFormat::WebP) => "webp",
                    Ok(image::ImageFormat::Jpeg) => "jpg",
                    _ => return Err(invalid()),
                };
                if decode_image_bytes(&bytes)
                    .map_err(io::Error::other)?
                    .bounds()
                    .is_none()
                {
                    return Err(invalid());
                }
                let rel = PathBuf::from(format!("images/{key}.{ext}"));
                fs::write(dir.join(&rel), bytes)?;
                written.insert(path.clone(), rel.clone());
                *path = rel;
            }
            fs::write(
                dir.join("portrait.json"),
                serde_json::to_vec_pretty(&model)?,
            )?;
            Self::open(dir)?;
            Ok(())
        })?;
        Ok(format!("portrait:{slug}"))
    }
}

pub fn match_folder(dir: &Path) -> io::Result<BTreeMap<String, PathBuf>> {
    const ALIASES: &str = include_str!("portrait-aliases.txt");
    let mut files = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect::<Vec<_>>();
    files.sort();
    let mut out = BTreeMap::new();
    for path in files {
        if !path.is_file()
            || path.is_symlink()
            || !path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                matches!(
                    s.to_ascii_lowercase().as_str(),
                    "png" | "webp" | "jpg" | "jpeg"
                )
            })
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        if let Some(key) = lower.rsplit([' ', '-', '_']).find_map(|part| {
            ALIASES
                .lines()
                .take(STATES.len())
                .position(|s| s.split_whitespace().any(|word| word == part))
        }) {
            out.entry(STATES[key].to_owned()).or_insert(path);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_image_covers_work_and_does_not_fake_sleep() {
        let mut p = Portrait::default();
        p.states.insert("idle".into(), "x".into());
        for state in &STATES[..7] {
            assert_eq!(p.resolve(state), Some("idle"))
        }
        for key in &STATES[7..] {
            assert_eq!(p.resolve(key), None)
        }
        p.states.insert("thinking".into(), "y".into());
        assert_eq!(p.resolve("working"), Some("thinking"))
    }
    #[test]
    fn roundtrip_saves_copies_and_rolls_back() {
        let root = std::env::temp_dir().join(catalog::new_slug());
        fs::create_dir(&root).unwrap();
        let src = root.join("小七_待机.png");
        image::RgbaImage::from_pixel(3, 5, image::Rgba([1, 2, 3, 255]))
            .save(&src)
            .unwrap();
        let mut p = Portrait {
            name: "小七".into(),
            states: match_folder(&root).unwrap(),
            ..Default::default()
        };
        let id = p.save_at(&root, None).unwrap();
        let dir = root.join(id.strip_prefix("portrait:").unwrap());
        fs::write(&src, b"bad").unwrap();
        p.name = "新版".into();
        assert!(p.save_at(&root, Some(&id)).is_err());
        let mut saved = Portrait::open(&dir).unwrap();
        assert_eq!(saved.name, "小七");
        assert_eq!(saved.image("idle").unwrap().width, 3);
        saved.size = 400;
        saved.save_at(&root, Some(&id)).unwrap();
        assert_eq!(Portrait::open(&dir).unwrap().size, 400);
        fs::write(
            dir.join("portrait.json"),
            r#"{"version":1,"name":"x","states":{"idle":"../lost.png"}}"#,
        )
        .unwrap();
        assert!(Portrait::open(&dir).is_err());
        fs::remove_dir_all(root).unwrap()
    }
}
