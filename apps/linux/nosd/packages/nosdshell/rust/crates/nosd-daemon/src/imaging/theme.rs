//! 进程内壁纸配色提取与 Material/普通主题快照生成。
//!
//! 替代 `nosd-theme` 外部子进程：图像解码由 `image` crate 完成，配色与
//! Material Tonal 亮暗方案复用 `theme_engine` 中从 `tools/nosd-theme` 移植的
//! 纯算法实现。主题快照发布到 topic `theme.state`。

use std::fs;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use nosd_protocol::Value;

use crate::imaging::theme_engine::accent;
use crate::imaging::theme_engine::color::Color;
use crate::imaging::theme_engine::palette as palette_engine;
use crate::imaging::theme_engine::quantizer;
use crate::imaging::theme_engine::renderer::{TemplateRenderer, ThemeData};
use crate::imaging::theme_engine::scheme;
use crate::imaging::theme_engine::terminal;
use crate::imaging::theme_engine::theme as theme_engine;


pub const DEFAULT_SCHEME: &str = "tonal-spot";
pub const VALID_SCHEMES: &[&str] = &[
    "tonal-spot",
    "content",
    "fruit-salad",
    "rainbow",
    "monochrome",
    "vibrant",
    "faithful",
    "dysfunctional",
    "muted",
];

fn validate_scheme(scheme: &str) -> Result<(), String> {
    if VALID_SCHEMES.contains(&scheme) {
        Ok(())
    } else {
        Err(format!(
            "unsupported scheme '{scheme}' (expected one of: {})",
            VALID_SCHEMES.join(", ")
        ))
    }
}

/// 将一份调色板展开成 dark/light 两套完整色板（M3/普通 + terminal + accent + overlay）。
pub fn build_theme_value(
    colors: Vec<Color>,
    source: &str,
    scheme: &str,
    is_dark: bool,
) -> Value {
    let dark = full_scheme(&colors, "dark", scheme);
    let light = full_scheme(&colors, "light", scheme);
    let source_color = colors
        .first()
        .map(|c| c.to_hex())
        .unwrap_or_else(|| "#6750a4".to_owned());
    let dominant: Vec<Value> = colors
        .iter()
        .map(|c| Value::Text(c.to_hex()))
        .collect();
    Value::object([
        ("source", Value::Text(source.to_owned())),
        ("scheme", Value::Text(scheme.to_owned())),
        ("isDark", Value::Bool(is_dark)),
        ("sourceColor", Value::Text(source_color)),
        ("dominantColors", Value::Array(dominant)),
        ("dark", scheme_to_value(&dark)),
        ("light", scheme_to_value(&light)),
    ])
}

fn full_scheme(colors: &[Color], mode: &str, scheme: &str) -> Vec<(String, String)> {
    let mut out = theme_engine::generate_theme(colors, mode, scheme);
    terminal::synthesize_terminal_colors(&mut out);
    accent::inject_accent_family(&mut out);
    accent::inject_overlay_ladder(&mut out);
    out
}

pub fn scheme_to_value(entries: &[(String, String)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(k, v)| (Value::Text(k.clone()), Value::Text(v.clone())))
            .collect(),
    )
}

/// 从图片文件（或预置调色板 JSON）提取配色种子。
fn extract_colors_from_path(path: &Path, scheme: &str) -> Result<Vec<Color>, String> {
    if !path.is_file() {
        return Err(format!("image not found: {}", path.display()));
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read palette {}: {e}", path.display()))?;
        return parse_palette_json(&text);
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("cannot detect image format {}: {e}", path.display()))?;
    let img = reader
        .decode()
        .map_err(|e| format!("cannot decode {}: {e}", path.display()))?;
    let sampled = if img.width() > 128 || img.height() > 128 {
        img.resize(128, 128, FilterType::Triangle)
    } else {
        img
    };
    let rgb = sampled.to_rgb8();
    if rgb.width() == 0 || rgb.height() == 0 {
        return Err(format!("image has no pixels: {}", path.display()));
    }
    let pixels: Vec<(u8, u8, u8)> = rgb.pixels().map(|p| (p[0], p[1], p[2])).collect();
    palette_from_pixels(&pixels, scheme)
}

/// 从图片文件的像素提取主色并生成主题快照。
pub fn extract_theme_from_path(path: &Path, scheme: &str, is_dark: bool) -> Result<Value, String> {
    validate_scheme(scheme)?;
    let colors = extract_colors_from_path(path, scheme)?;
    Ok(build_theme_value(
        colors,
        &path.display().to_string(),
        scheme,
        is_dark,
    ))
}

fn palette_from_pixels(pixels: &[(u8, u8, u8)], scheme: &str) -> Result<Vec<Color>, String> {
    let colors: Vec<Color> = match scheme {
        "vibrant" => palette_engine::extract_palette(pixels, 5, "chroma"),
        "faithful" => palette_engine::extract_palette(pixels, 5, "count"),
        "dysfunctional" => palette_engine::extract_palette(pixels, 5, "dysfunctional"),
        "muted" => palette_engine::extract_palette(pixels, 5, "muted"),
        _ => {
            let argb = quantizer::extract_source_color(pixels, quantizer::FALLBACK_ARGB);
            let (r, g, b) = quantizer::rgb_from_argb(argb);
            vec![Color::new(r, g, b)]
        }
    };
    if colors.is_empty() {
        return Err("could not extract colors from image".to_owned());
    }
    Ok(colors)
}

/// 解析预置色板 JSON（数组或对象，元素可为 hex 字符串或 `{"hex": ...}`）。
pub fn parse_palette_json(text: &str) -> Result<Vec<Color>, String> {
    let value = crate::json::parse(text)?;
    palette_from_value(&value)
}

/// 从协议 Value 解析预置色板；`Text` 既可为 JSON，也可为单个 hex。
pub fn palette_from_value(value: &Value) -> Result<Vec<Color>, String> {
    let mut colors = Vec::new();
    collect_palette(value, &mut colors)?;
    if colors.is_empty() {
        return Err("palette is empty".to_owned());
    }
    Ok(colors)
}

fn collect_palette(value: &Value, out: &mut Vec<Color>) -> Result<(), String> {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_palette(item, out)?;
            }
        }
        Value::Text(text) => {
            let trimmed = text.trim();
            if trimmed.starts_with('[') || trimmed.starts_with('{') {
                let parsed = crate::json::parse(trimmed)?;
                collect_palette(&parsed, out)?;
            } else if let Some(color) = parse_hex_color(trimmed) {
                out.push(color);
            } else {
                return Err(format!("invalid palette color: {trimmed}"));
            }
        }
        Value::Map(entries) => {
            if let Some(nested) = value.get("palette").or_else(|| value.get("colors")) {
                return collect_palette(nested, out);
            }
            if let Some(hex) = value
                .as_str("hex")
                .or_else(|| value.as_str("sourceColor"))
                .or_else(|| value.as_str("primary"))
            {
                if let Some(color) = parse_hex_color(hex) {
                    out.push(color);
                    return Ok(());
                }
            }
            for (key, item) in entries {
                if let Value::Text(name) = key {
                    if matches!(name.as_str(), "hex" | "source" | "scheme") {
                        continue;
                    }
                }
                match item {
                    Value::Text(hex) => {
                        if let Some(color) = parse_hex_color(hex) {
                            out.push(color);
                        }
                    }
                    Value::Map(_) | Value::Array(_) => collect_palette(item, out)?,
                    _ => {}
                }
            }
        }
        _ => return Err("palette must be an array of colors or a JSON palette object".to_owned()),
    }
    Ok(())
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut expanded = String::with_capacity(6);
        for ch in hex.chars() {
            expanded.push(ch);
            expanded.push(ch);
        }
        return Color::from_hex(&expanded);
    }
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Color::from_hex(hex);
    }
    None
}

/// 解析 `theme.extract_wallpaper` 的 RPC 参数并返回主题快照。
pub fn extract_request(args: &Value) -> Result<Value, String> {
    let scheme = args.as_str("scheme").unwrap_or(DEFAULT_SCHEME);
    validate_scheme(scheme)?;
    let is_dark = args.as_bool("dark").unwrap_or(true);

    if let Some(palette) = args.get("palette") {
        let colors = palette_from_value(palette)?;
        return Ok(build_theme_value(colors, "palette", scheme, is_dark));
    }
    if let Some(palette_path) = args
        .as_str("palettePath")
        .or_else(|| args.as_str("palette_path"))
    {
        let text = std::fs::read_to_string(palette_path)
            .map_err(|e| format!("cannot read palette {palette_path}: {e}"))?;
        let colors = parse_palette_json(&text)?;
        return Ok(build_theme_value(
            colors,
            palette_path,
            scheme,
            is_dark,
        ));
    }
    let path = args
        .as_str("path")
        .ok_or_else(|| "missing argument: path (or palette)".to_owned())?;
    extract_theme_from_path(Path::new(path), scheme, is_dark)
}

fn parse_accent_hex(raw: &str) -> Result<Color, String> {
    let text = raw.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    let expanded = if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::with_capacity(6);
        for ch in hex.chars() {
            out.push(ch);
            out.push(ch);
        }
        out
    } else {
        hex.to_owned()
    };
    if expanded.len() == 6 && expanded.chars().all(|c| c.is_ascii_hexdigit()) {
        Color::from_hex(&expanded).ok_or_else(|| format!("invalid accent color: {raw}"))
    } else {
        Err(format!("invalid accent color: {raw}"))
    }
}

fn finalize_scheme(entries: &mut Vec<(String, String)>, accent: Option<Color>, mode: &str) {
    if let Some(color) = accent {
        scheme::apply_accent_override(entries, color, mode);
    }
    accent::inject_accent_family(entries);
    accent::inject_overlay_ladder(entries);
}

fn expand_user_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("~/").or_else(|| (text == "~").then_some("")) {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    path.to_path_buf()
}

fn write_file_create_parents(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

fn apply_undo_hooks(path: &Path, entries: Option<&Value>) -> Result<u64, String> {
    let mut current = serde_json::Map::new();
    if let Some(Value::Map(list)) = entries {
        for (key, value) in list {
            if let (Value::Text(key), Value::Text(cmd)) = (key, value) {
                current.insert(key.clone(), serde_json::Value::String(cmd.clone()));
            }
        }
    }
    let prev: serde_json::Map<String, serde_json::Value> = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut next = current.clone();
    let mut failed = 0u64;
    for (key, value) in prev.iter() {
        if current.contains_key(key) {
            continue;
        }
        let ran = value
            .as_str()
            .map(|cmd| {
                std::process::Command::new("sh")
                    .arg("-c")
                    .arg(cmd)
                    .status()
                    .map(|status| status.success())
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !ran {
            next.insert(key.clone(), value.clone());
            failed += 1;
        }
    }
    let body = serde_json::to_string_pretty(&next)
        .map_err(|e| format!("serialize undo state: {e}"))?;
    write_file_create_parents(path, &body)?;
    Ok(failed)
}

/// 执行 `theme.render_templates`：在进程内生成配色并渲染 Matugen 风格模板。
pub fn render_templates_request(args: &Value) -> Result<Value, String> {
    let scheme_type = args.as_str("schemeType").unwrap_or(DEFAULT_SCHEME);
    validate_scheme(scheme_type)?;
    let default_mode = args.as_str("defaultMode").unwrap_or("dark");
    if default_mode != "dark" && default_mode != "light" {
        return Err(format!("invalid defaultMode '{default_mode}'"));
    }
    let accent = match args.as_str("accentOverride") {
        Some(raw) if !raw.trim().is_empty() => Some(parse_accent_hex(raw)?),
        _ => None,
    };
    let mut modes: Vec<String> = Vec::new();
    if let Some(list) = args.as_array("modes") {
        for item in list {
            if let Value::Text(mode) = item {
                if mode != "dark" && mode != "light" {
                    return Err(format!("invalid mode '{mode}'"));
                }
                modes.push(mode.clone());
            }
        }
    }
    if modes.is_empty() {
        if let Some(mode) = args.as_str("mode") {
            if mode != "dark" && mode != "light" {
                return Err(format!("invalid mode '{mode}'"));
            }
            modes.push(mode.to_owned());
        } else {
            modes.push("dark".to_owned());
            modes.push("light".to_owned());
        }
    }
    let image = args
        .as_str("image")
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned);
    let theme_data: ThemeData = if let Some(raw) = args.as_str("schemeJson") {
        if raw.trim().is_empty() {
            return Err("schemeJson must not be empty".to_owned());
        }
        let data: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| format!("parse scheme JSON: {e}"))?;
        let Some(top) = data.as_object() else {
            return Err("scheme JSON must be an object".to_owned());
        };
        let mut out: ThemeData = Vec::new();
        for mode in &modes {
            let obj = match data.get(mode) {
                Some(serde_json::Value::Object(map)) => map,
                _ if top.get("mPrimary").is_some() => top,
                _ => {
                    return Err(format!("invalid scheme format: missing '{mode}' or 'mPrimary'"));
                }
            };
            let mut expanded = scheme::expand_predefined_scheme(obj, mode)
                .ok_or_else(|| format!("missing required color in scheme '{mode}'"))?;
            scheme::inject_terminal_colors(&mut expanded, obj);
            finalize_scheme(&mut expanded, accent, mode);
            out.push((mode.clone(), expanded));
        }
        out
    } else {
        let image_path = image
            .as_deref()
            .ok_or_else(|| "missing argument: image (or schemeJson)".to_owned())?;
        let colors = extract_colors_from_path(Path::new(image_path), scheme_type)?;
        let mut out: ThemeData = Vec::new();
        for mode in &modes {
            let mut generated = theme_engine::generate_theme(&colors, mode, scheme_type);
            terminal::synthesize_terminal_colors(&mut generated);
            finalize_scheme(&mut generated, accent, mode);
            out.push((mode.clone(), generated));
        }
        out
    };

    let config = args.as_str("config").unwrap_or("");
    let mut config_path: Option<PathBuf> = None;
    if !config.trim().is_empty() {
        let raw_path = args
            .as_str("configPath")
            .ok_or_else(|| "missing argument: configPath".to_owned())?;
        let path = expand_user_path(Path::new(raw_path));
        write_file_create_parents(&path, config)?;
        config_path = Some(path);
    }

    let mut renderer = TemplateRenderer::with_options(
        theme_data,
        true,
        default_mode,
        image.clone(),
        scheme_type,
    );
    if let Some(path) = &config_path {
        renderer.process_config_file(path);
    }
    if let Some(user_raw) = args
        .as_str("userConfigPath")
        .filter(|value| !value.trim().is_empty())
    {
        let user_path = expand_user_path(Path::new(user_raw));
        if user_path.is_file() {
            renderer.process_config_file(&user_path);
        }
    }
    let error_count = renderer.error_count() as u64;
    let undo_failed = if let Some(raw_path) = args.as_str("undoStatePath") {
        apply_undo_hooks(
            &expand_user_path(Path::new(raw_path)),
            args.get("undoEntries"),
        )?
    } else {
        0
    };
    Ok(Value::object([
        ("errorCount", Value::Unsigned(error_count)),
        ("undoFailed", Value::Unsigned(undo_failed)),
    ]))
}

/// 首次启用用户模板时写入 `user-templates.toml` 模板文件。
pub fn ensure_user_templates_request(args: &Value) -> Result<Value, String> {
    let path = args
        .as_str("path")
        .ok_or_else(|| "missing argument: path".to_owned())?;
    let content = args.as_str("content").unwrap_or("");
    let path = expand_user_path(Path::new(path));
    let needs_write = match fs::metadata(&path) {
        Ok(meta) => meta.len() == 0,
        Err(_) => true,
    };
    if needs_write {
        write_file_create_parents(&path, content)?;
    }
    Ok(Value::object([
        ("written", Value::Bool(needs_write)),
        ("path", Value::Text(path.to_string_lossy().into_owned())),
    ]))
}

/// 探测 PATH 可执行文件与 `$HOME` 相对路径，返回 id -> bool 映射。
pub fn detect_installed_request(args: &Value) -> Result<Value, String> {
    let probes = args
        .as_array("probes")
        .ok_or_else(|| "missing argument: probes".to_owned())?;
    let home = std::env::var("HOME").unwrap_or_default();
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let mut out: Vec<(Value, Value)> = Vec::new();
    for probe in probes {
        let Some(id) = probe.as_str("id") else {
            return Err("probe requires text id".to_owned());
        };
        let mut found = false;
        if let Some(bins) = probe.as_array("bins") {
            for bin in bins {
                let Value::Text(name) = bin else { continue };
                if path_dirs.iter().any(|dir| dir.join(name).is_file()) {
                    found = true;
                    break;
                }
            }
        }
        if !found {
            if let Some(paths) = probe.as_array("paths") {
                for rel in paths {
                    let Value::Text(rel) = rel else { continue };
                    if !home.is_empty() && PathBuf::from(&home).join(rel).exists() {
                        found = true;
                        break;
                    }
                }
            }
        }
        out.push((Value::Text(id.to_owned()), Value::Bool(found)));
    }
    Ok(Value::Map(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_palette_formats() {
        assert_eq!(
            parse_palette_json(r##"["#112233", "#abc"]"##)
                .expect("array palette")
                .iter()
                .map(|color| color.to_hex())
                .collect::<Vec<_>>(),
            vec!["#112233", "#aabbcc"]
        );
        assert_eq!(
            parse_palette_json(r##"{"colors":[{"hex":"#ff5500"}]}"##)
                .expect("object palette")[0]
                .to_hex(),
            "#ff5500"
        );
        assert_eq!(
            parse_palette_json(r##"{"palette":{"default":{"hex":"#00ff00"}}}"##)
                .expect("nested palette")[0]
                .to_hex(),
            "#00ff00"
        );
    }

    #[test]
    fn builds_full_dark_and_light_schemes() {
        let colors = vec![Color::from_hex("#ff5500").unwrap()];
        let value = build_theme_value(colors, "test", "tonal-spot", true);
        assert_eq!(value.as_str("scheme"), Some("tonal-spot"));
        assert_eq!(value.as_bool("isDark"), Some(true));
        let dark = value.get("dark").expect("dark scheme");
        let light = value.get("light").expect("light scheme");
        let required = [
            "primary",
            "on_primary",
            "surface",
            "on_surface",
            "surface_container_highest",
            "error",
            "terminal_foreground",
            "terminal_background",
            "accent_hover_color",
            "overlay_hover",
        ];
        for key in required {
            assert!(dark.get(key).is_some(), "dark missing {key}");
            assert!(light.get(key).is_some(), "light missing {key}");
        }
        assert_ne!(dark.as_str("surface"), light.as_str("surface"));
    }
}
