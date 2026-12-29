//! 精灵表元数据、帧位置和时序。显式布局无效时拒绝载入，不能悄悄错切。
use super::{
    catalog::{self, invalid, read},
    image::{decode_image_path, DecodedImage, MAX_IMAGE_BYTES},
    paths,
};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const ACTIONS: [&str; 9] = [
    "idle",
    "running-right",
    "running-left",
    "waving",
    "jumping",
    "failed",
    "waiting",
    "running",
    "review",
];
const DEFAULTS: [(u32, u32, u32); 9] = [
    (6, 0, 0),
    (8, 120, 220),
    (8, 120, 220),
    (4, 140, 280),
    (5, 140, 280),
    (8, 140, 240),
    (6, 150, 260),
    (6, 120, 220),
    (6, 150, 280),
];
#[derive(Debug, Clone, Copy)]
pub struct Clip {
    pub row: u32,
    pub count: u32,
    ms: Option<u32>,
}
impl Clip {
    pub fn duration(&self, name: &str, col: u32) -> u32 {
        if let Some(ms) = self.ms {
            return ms;
        }
        let i = ACTIONS.iter().position(|s| *s == name).unwrap_or(0);
        if i == 0 {
            return [280, 110, 110, 140, 140, 320]
                .get(col as usize)
                .copied()
                .unwrap_or(140);
        }
        if col + 1 == self.count {
            DEFAULTS[i].2
        } else {
            DEFAULTS[i].1
        }
    }
}
#[derive(Debug)]
pub struct Atlas {
    pub w: u32,
    pub h: u32,
    pub clips: std::collections::BTreeMap<&'static str, Clip>,
    pub hit: Option<super::geometry::HitRect>,
}
fn n(v: &Value) -> io::Result<u32> {
    v.as_u64()
        .and_then(|a| a.try_into().ok())
        .ok_or_else(invalid)
}
impl Atlas {
    pub fn parse(m: &Value, width: u32, height: u32) -> io::Result<Self> {
        let v3 = m["schemaVersion"] == 3;
        let a = if v3 { &m["atlas"] } else { m };
        if width == 0
            || height == 0
            || (v3 && (n(&a["width"])? != width || n(&a["height"])? != height))
        {
            return Err(invalid());
        }
        let (w, h) = if v3 || a.get("frameWidth").is_some() {
            (n(&a["frameWidth"])?, n(&a["frameHeight"])?)
        } else if let Some(s) = a.get("frameSize") {
            (n(&s["width"])?, n(&s["height"])?)
        } else if let Some(g) = a.get("grid") {
            let (c, r) = (n(&g["cols"])?, n(&g["rows"])?);
            if c == 0 || r == 0 || !width.is_multiple_of(c) || !height.is_multiple_of(r) {
                return Err(invalid());
            }
            (width / c, height / r)
        } else {
            let w = width / 8;
            let h = (u64::from(w) * 208 / 192) as u32;
            if !width.is_multiple_of(8) {
                return Err(invalid());
            }
            if h > 0 && height.is_multiple_of(h) && matches!(height / h, 9..=11) {
                (w, h)
            } else if height.is_multiple_of(9) {
                (w, height / 9)
            } else {
                return Err(invalid());
            }
        };
        if w == 0 || h == 0 || !width.is_multiple_of(w) || !height.is_multiple_of(h) {
            return Err(invalid());
        }
        let mut clips = std::collections::BTreeMap::new();
        for (i, name) in ACTIONS.into_iter().enumerate() {
            let clip = if v3 {
                let Some(spec) = a["states"].get(name) else {
                    continue;
                };
                Clip {
                    row: n(&spec["row"])?,
                    count: n(&spec["frames"])?,
                    ms: spec.get("frameDurationMs").map(n).transpose()?,
                }
            } else {
                if i as u32 >= height / h {
                    continue;
                }
                Clip {
                    row: i as u32,
                    count: DEFAULTS[i].0.min(width / w),
                    ms: None,
                }
            };
            if clip.row >= height / h
                || clip.count == 0
                || clip.count > width / w
                || clip.ms == Some(0)
            {
                return Err(invalid());
            }
            clips.insert(name, clip);
        }
        if !clips.contains_key("idle") {
            return Err(invalid());
        }
        let hit = if let Some(b) = m["game"].get("hitbox") {
            let get = |k: &str| b[k].as_f64().ok_or_else(invalid);
            let hit = super::geometry::HitRect {
                x: get("x")?,
                y: get("y")?,
                width: get("width")?,
                height: get("height")?,
            };
            if hit.x < 0.
                || hit.y < 0.
                || hit.width <= 0.
                || hit.height <= 0.
                || hit.x + hit.width > w as f64
                || hit.y + hit.height > h as f64
            {
                return Err(invalid());
            }
            Some(hit)
        } else {
            None
        };
        Ok(Self { w, h, clips, hit })
    }
    pub fn resolve(&self, name: &str) -> &'static str {
        if let Some((key, _)) = self.clips.get_key_value(name) {
            key
        } else if name == "review" && self.clips.contains_key("running") {
            "running"
        } else {
            "idle"
        }
    }
}
fn manifest(root: &Path) -> io::Result<Value> {
    for name in ["pet.json", "metadata.json"] {
        let path = root.join(name);
        if path.try_exists()? {
            return serde_json::from_slice(&read(&path, 1024 * 1024)?).map_err(io::Error::other);
        }
    }
    Ok(serde_json::json!({}))
}
pub fn metadata(root: &Path) -> io::Result<(String, Value, PathBuf)> {
    let m = manifest(root)?;
    let file = m
        .get("spritesheetPath")
        .and_then(Value::as_str)
        .filter(|p| !p.contains(['/', '\\']) && *p != ".." && *p != ".");
    let sheet = file
        .into_iter()
        .chain(["spritesheet.webp", "spritesheet.png"])
        .map(|s| root.join(s))
        .find(|p| p.is_file() && !p.is_symlink())
        .ok_or_else(invalid)?;
    let name = ["displayName", "name"]
        .iter()
        .find_map(|k| m[*k].as_str().map(str::trim).filter(|s| !s.is_empty()))
        .or_else(|| root.file_name()?.to_str())
        .ok_or_else(invalid)?
        .to_owned();
    Ok((name, m, sheet))
}
pub struct Sheet {
    pub atlas: Atlas,
    raw: DecodedImage,
}
impl Sheet {
    pub fn open(root: &Path) -> io::Result<Self> {
        let (_, m, path) = metadata(root)?;
        let raw = decode_image_path(&path).map_err(io::Error::other)?;
        let atlas = Atlas::parse(&m, raw.width, raw.height)?;
        Ok(Self { atlas, raw })
    }
    pub fn frame(&self, name: &str, col: u32) -> io::Result<DecodedImage> {
        let a = &self.atlas;
        let clip = a.clips.get(name).ok_or_else(invalid)?;
        if col >= clip.count {
            return Err(invalid());
        }
        let mut data = Vec::with_capacity((a.w * a.h * 4) as usize);
        for y in 0..a.h {
            let p = ((clip.row * a.h + y) * self.raw.width + col * a.w) * 4;
            data.extend_from_slice(&self.raw.premul_bgra[p as usize..(p + a.w * 4) as usize])
        }
        Ok(DecodedImage {
            width: a.w,
            height: a.h,
            premul_bgra: data,
        })
    }
}

pub fn install_at(
    root: &Path,
    slug: &str,
    mut meta: Value,
    bytes: &[u8],
    replace: bool,
) -> io::Result<String> {
    let ext = match image::guess_format(bytes) {
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Png) => "png",
        _ => return Err(invalid()),
    };
    let sheet = format!("spritesheet.{ext}");
    meta.as_object_mut()
        .ok_or_else(invalid)?
        .insert("spritesheetPath".into(), Value::String(sheet.clone()));
    catalog::install(root, slug, replace, |dir| {
        fs::write(dir.join(&sheet), bytes)?;
        fs::write(dir.join("pet.json"), serde_json::to_vec_pretty(&meta)?)?;
        if Sheet::open(dir)?.frame("idle", 0)?.bounds().is_none() {
            return Err(invalid());
        }
        Ok(())
    })?;
    Ok(format!("codex:{slug}"))
}
pub fn import(path: &Path) -> io::Result<String> {
    let root = paths::codex_managed_root_with_env(&paths::env).ok_or_else(invalid)?;
    let (name, m, sheet) = if path.is_dir() {
        metadata(path)?
    } else {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?
            .to_owned();
        (
            name.clone(),
            serde_json::json!({"name":name}),
            path.to_owned(),
        )
    };
    let id = m["slug"]
        .as_str()
        .or_else(|| m["id"].as_str())
        .unwrap_or(&name)
        .to_ascii_lowercase();
    let slug = if catalog::valid_slug(&id) {
        id
    } else {
        catalog::new_slug()
    };
    install_at(&root, &slug, m, &read(&sheet, MAX_IMAGE_BYTES)?, false)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn standard_rows_and_timings() {
        for rows in 9..=11 {
            let a = Atlas::parse(&json!({}), 1536, 208 * rows).unwrap();
            assert_eq!((a.w, a.h), (192, 208));
            for (key, total) in ACTIONS
                .into_iter()
                .zip([1100, 1060, 1060, 700, 840, 1220, 1010, 820, 1030])
            {
                let c = a.clips[key];
                assert_eq!((0..c.count).map(|i| c.duration(key, i)).sum::<u32>(), total)
            }
        }
    }
    #[test]
    fn explicit_overrides_and_missing_rows() {
        let mut meta = json!({"schemaVersion":3,"atlas":{"width":40,"height":20,"frameWidth":10,"frameHeight":10,"states":{"idle":{"row":1,"frames":3,"frameDurationMs":100}}}});
        let a = Atlas::parse(&meta, 40, 20).unwrap();
        assert_eq!(a.resolve("running"), "idle");
        assert_eq!(a.clips["idle"].duration("idle", 2), 100);
        meta["atlas"]["states"]["idle"]["frames"] = json!(5);
        assert!(Atlas::parse(&meta, 40, 20).is_err());
        assert!(Atlas::parse(&json!({"grid":{"cols":0,"rows":1}}), 20, 20).is_err())
    }
}
