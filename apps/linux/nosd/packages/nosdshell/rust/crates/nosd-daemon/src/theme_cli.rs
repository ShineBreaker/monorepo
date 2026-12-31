#![forbid(unsafe_code)]

//! `nosd-daemon theme`：原 `nosd-theme` CLI 的进程内移植。
//!
//! 复用 `imaging::theme_engine` 的配色与模板渲染实现，零额外 crate；
//! 供 `tools/theme-audit/theme-audit.py` 等离线工具渲染模板与导出调色板。

use std::path::{Path, PathBuf};

use image::imageops::FilterType;

use crate::imaging::theme_engine::color::Color;
use crate::imaging::theme_engine::palette as palette_engine;
use crate::imaging::theme_engine::quantizer;
use crate::imaging::theme_engine::renderer::{TemplateRenderer, ThemeData};
use crate::imaging::theme_engine::{scheme, shell_accent, terminal, theme};

const M3_SCHEMES: &[&str] = &["tonal-spot", "content", "fruit-salad", "rainbow", "monochrome"];

const VALID_SCHEME_TYPES: &[&str] = &[
    "tonal-spot", "content", "fruit-salad", "rainbow", "monochrome", "vibrant", "faithful",
    "dysfunctional", "muted",
];

const USAGE: &str = "Usage: nosd-daemon theme IMAGE_OR_JSON [--scheme-type T] [--dark|--light|--both] [-o OUT] [-r in:out] [-c CONFIG] [--mode M] [--scheme JSON] [--default-mode M] [--accent-override HEX]";

#[derive(Debug)]
struct Args {
    image: Option<String>,
    scheme_type: String,
    modes: Vec<String>,
    output: Option<PathBuf>,
    renders: Vec<String>,
    config: Option<PathBuf>,
    scheme: Option<PathBuf>,
    default_mode: String,
    shell_accent_out: Option<PathBuf>,
    theme_css: Option<PathBuf>,
    accent: Option<String>,
    accent_override: Option<String>,
}

fn usage_error(msg: &str) -> String {
    format!("{msg}\n{USAGE}")
}

fn parse_accent_override_hex(s: &str) -> Option<Color> {
    let raw = s.trim();
    let h = raw.strip_prefix('#').unwrap_or(raw);
    if h.len() == 3 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut exp = String::with_capacity(6);
        for ch in h.chars() {
            exp.push(ch);
            exp.push(ch);
        }
        return Color::from_hex(&exp);
    }
    if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Color::from_hex(h);
    }
    None
}

fn parse_args(input: &[String]) -> Result<Args, String> {
    let mut a = Args {
        image: None,
        scheme_type: "tonal-spot".to_string(),
        modes: Vec::new(),
        output: None,
        renders: Vec::new(),
        config: None,
        scheme: None,
        default_mode: "dark".to_string(),
        shell_accent_out: None,
        theme_css: None,
        accent: None,
        accent_override: None,
    };
    let mut mode_flag: Option<String> = None;
    let mut dark = false;
    let mut light = false;
    // Expand --opt=val.
    let mut argv = Vec::new();
    for r in input.iter() {
        if r.starts_with("--") && r.contains('=') {
            let (k, v) = r.split_once('=').unwrap();
            argv.push(k.to_string());
            argv.push(v.to_string());
        } else {
            argv.push(r.clone());
        }
    }
    let mut i = 0;
    while i < argv.len() {
        let s = argv[i].as_str();
        let next = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            if *i >= argv.len() {
                return Err(usage_error("option requires a value"));
            }
            Ok(argv[*i].clone())
        };
        match s {
            "--shell-accent-out" => a.shell_accent_out = Some(PathBuf::from(next(&mut i)?)),
            "--theme-css" => a.theme_css = Some(PathBuf::from(next(&mut i)?)),
            "--accent" => a.accent = Some(next(&mut i)?),
            "--accent-override" => a.accent_override = Some(next(&mut i)?),
            "--scheme-type" => {
                let v = next(&mut i)?;
                if !VALID_SCHEME_TYPES.contains(&v.as_str()) {
                    return Err(usage_error(&format!("invalid scheme type '{v}'")));
                }
                a.scheme_type = v;
            }
            "--dark" => dark = true,
            "--light" => light = true,
            "--both" => {}
            "-o" | "--output" => a.output = Some(PathBuf::from(next(&mut i)?)),
            "-r" | "--render" => a.renders.push(next(&mut i)?),
            "-c" | "--config" => a.config = Some(PathBuf::from(next(&mut i)?)),
            "--mode" => {
                let v = next(&mut i)?;
                if v != "dark" && v != "light" {
                    return Err(usage_error(&format!("invalid mode '{v}'")));
                }
                mode_flag = Some(v);
            }
            "--scheme" => a.scheme = Some(PathBuf::from(next(&mut i)?)),
            "--default-mode" => {
                let v = next(&mut i)?;
                if v != "dark" && v != "light" {
                    return Err(usage_error(&format!("invalid default mode '{v}'")));
                }
                a.default_mode = v;
            }
            s if s.starts_with('-') => return Err(usage_error(&format!("unknown option '{s}'"))),
            pos => {
                if a.image.is_some() {
                    return Err(usage_error("too many positional arguments"));
                }
                a.image = Some(pos.to_string());
            }
        }
        i += 1;
    }
    a.modes = match mode_flag {
        Some(m) => vec![m],
        None if dark => vec!["dark".to_string()],
        None if light => vec!["light".to_string()],
        None => vec!["dark".to_string(), "light".to_string()],
    };
    Ok(a)
}

/// Python str() for a JSON value (best-effort palette flatten fallback).
fn json_py_repr(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "None".to_string(),
        serde_json::Value::Bool(true) => "True".to_string(),
        serde_json::Value::Bool(false) => "False".to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => format!("'{s}'"),
        serde_json::Value::Array(items) => {
            format!("[{}]", items.iter().map(json_py_repr).collect::<Vec<_>>().join(", "))
        }
        serde_json::Value::Object(map) => {
            format!(
                "{{{}}}",
                map.iter().map(|(k, vv)| format!("'{k}': {}", json_py_repr(vv))).collect::<Vec<_>>().join(", ")
            )
        }
    }
}

fn theme_to_json(data: &ThemeData) -> serde_json::Value {
    let mut top = serde_json::Map::new();
    for (mode, scheme) in data {
        let mut m = serde_json::Map::new();
        for (k, v) in scheme {
            m.insert(k.clone(), serde_json::Value::String(v.clone()));
        }
        top.insert(mode.clone(), serde_json::Value::Object(m));
    }
    serde_json::Value::Object(top)
}

fn read_pixels(path: &Path, filter: &str) -> Result<Vec<(u8, u8, u8)>, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("Unexpected error reading image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Unexpected error reading image: {e}"))?;
    let img = reader
        .decode()
        .map_err(|e| format!("Error reading image: {e}"))?;
    let ft = if filter == "Triangle" { FilterType::Triangle } else { FilterType::Nearest };
    let rgb = img.resize_exact(112, 112, ft).to_rgb8();
    Ok(rgb.pixels().map(|p| (p[0], p[1], p[2])).collect())
}

fn run_shell_accent(out: &Path, theme_css: &Path, accent: &str) -> i32 {
    let Some(color) = Color::from_hex(accent) else {
        eprintln!("Error: invalid accent color: {accent}");
        return 2;
    };
    let css = match std::fs::read_to_string(theme_css) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error reading theme css: {e}");
            return 1;
        }
    };
    let body = shell_accent::generate(&css, color);
    if let Some(dir) = out.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("Error creating output dir: {e}");
            return 1;
        }
    }
    match std::fs::write(out, body) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error writing shell accent: {e}");
            1
        }
    }
}

fn expand_user(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/").or_else(|| (s == "~").then_some("")) {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    p.to_path_buf()
}

/// `nosd-daemon theme` 子命令入口，返回进程退出码。
pub fn run(args: &[String]) -> i32 {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        println!("{USAGE}");
        return 0;
    }
    let args = match parse_args(args) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("Error: {msg}");
            return 2;
        }
    };
    if let Some(out) = &args.shell_accent_out {
        let (Some(css), Some(accent)) = (&args.theme_css, &args.accent) else {
            eprintln!("Error: --shell-accent-out requires --theme-css and --accent");
            return 2;
        };
        return run_shell_accent(out, css, accent);
    }
    let mut result: ThemeData = Vec::new();

    if let Some(scheme_path) = &args.scheme {
        if !scheme_path.exists() {
            eprintln!("Error: Scheme file not found: {}", scheme_path.display());
            return 1;
        }
        let text = match std::fs::read_to_string(scheme_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Error processing scheme: {e}");
                return 1;
            }
        };
        let data: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Error parsing scheme JSON: {e}");
                return 1;
            }
        };
        for mode in &args.modes {
            let mode_data = if let Some(m) = data.get(mode) {
                m
            } else if data.get("mPrimary").is_some() {
                &data
            } else {
                eprintln!("Error: Invalid scheme format - missing '{mode}' or 'mPrimary'");
                return 1;
            };
            let Some(obj) = mode_data.as_object() else {
                eprintln!("Error: Missing required color in scheme: '{mode}' is not an object");
                return 1;
            };
            match scheme::expand_predefined_scheme(obj, mode) {
                Some(mut expanded) => {
                    scheme::inject_terminal_colors(&mut expanded, obj);
                    result.push((mode.clone(), expanded));
                }
                None => {
                    eprintln!("Error: Missing required color in scheme");
                    return 1;
                }
            }
        }
    } else {
        let Some(image_str) = &args.image else {
            eprintln!("Error: Image path is required (unless --scheme is used)");
            return 1;
        };
        let image_path = Path::new(image_str);
        if !image_path.exists() {
            eprintln!("Error: Image not found: {}", image_path.display());
            return 1;
        }
        if image_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            let text = match std::fs::read_to_string(image_path) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("Error reading JSON palette: {e}");
                    return 1;
                }
            };
            let data: serde_json::Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Error reading JSON palette: {e}");
                    return 1;
                }
            };
            let colors_data = data.get("colors").unwrap_or(&data);
            let Some(obj) = colors_data.as_object() else {
                eprintln!("Error reading JSON palette: palette is not an object");
                return 1;
            };
            let mut flat: Vec<(String, String)> = Vec::new();
            for (k, v) in obj {
                if let Some(hex) = v.get("default").and_then(|d| d.get("hex")).and_then(|h| h.as_str()) {
                    flat.push((k.clone(), hex.to_string()));
                } else if let Some(s) = v.as_str() {
                    flat.push((k.clone(), s.to_string()));
                } else {
                    flat.push((k.clone(), json_py_repr(v)));
                }
            }
            for mode in &args.modes {
                result.push((mode.clone(), flat.clone()));
            }
        } else {
            if !image_path.is_file() {
                eprintln!("Error: Not a file: {}", image_path.display());
                return 1;
            }
            let filter = if M3_SCHEMES.contains(&args.scheme_type.as_str()) { "Triangle" } else { "Box" };
            let pixels = match read_pixels(image_path, filter) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Error reading image: {e}");
                    return 1;
                }
            };
            let palette: Vec<Color> = match args.scheme_type.as_str() {
                "vibrant" => palette_engine::extract_palette(&pixels, 5, "chroma"),
                "faithful" => palette_engine::extract_palette(&pixels, 5, "count"),
                "dysfunctional" => palette_engine::extract_palette(&pixels, 5, "dysfunctional"),
                "muted" => palette_engine::extract_palette(&pixels, 5, "muted"),
                _ => {
                    let argb = quantizer::extract_source_color(&pixels, quantizer::FALLBACK_ARGB);
                    let (r, g, b) = quantizer::rgb_from_argb(argb);
                    vec![Color::new(r, g, b)]
                }
            };
            if palette.is_empty() {
                eprintln!("Error: Could not extract colors from image");
                return 1;
            }
            for mode in &args.modes {
                let mut generated = theme::generate_theme(&palette, mode, &args.scheme_type);
                // Image extraction yields M3 roles only; community terminal
                // templates need the terminal_* ANSI slots, synthesized from
                // the roles the way upstream v5 does it.
                terminal::synthesize_terminal_colors(&mut generated);
                result.push((mode.clone(), generated));
            }
        }
    }

    let accent_override_color = match &args.accent_override {
        Some(raw) => match parse_accent_override_hex(raw) {
            Some(c) => Some(c),
            None => {
                eprintln!("Error: invalid --accent-override color (expected #RGB or #RRGGBB): {raw}");
                return 2;
            }
        },
        None => None,
    };

    // 若指定 --accent-override，先覆盖 primary/secondary/tertiary 等强调色角色，
    // 再统一派生 accent 阴影族与叠加梯。
    for (mode, scheme) in result.iter_mut() {
        if let Some(accent) = accent_override_color {
            scheme::apply_accent_override(scheme, accent, mode);
        }
        scheme::inject_accent_family(scheme);
        scheme::inject_overlay_ladder(scheme);
    }

    let json_output = serde_json::to_string_pretty(&theme_to_json(&result)).unwrap_or_default();
    if let Some(out) = &args.output {
        match std::fs::write(out, &json_output) {
            Ok(()) => eprintln!("Theme written to: {}", out.display()),
            Err(e) => {
                eprintln!("Error writing output: {e}");
                return 1;
            }
        }
    } else if args.renders.is_empty() && args.config.is_none() {
        println!("{json_output}");
    }

    if !args.renders.is_empty() || args.config.is_some() {
        let mut renderer = TemplateRenderer::with_options(
            result,
            true,
            &args.default_mode,
            args.image.clone(),
            &args.scheme_type,
        );
        for spec in &args.renders {
            if !spec.contains(':') {
                eprintln!("Error: Invalid render spec (must be input:output): {spec}");
                continue;
            }
            let (inp, outp) = spec.split_once(':').unwrap();
            let input_path = expand_user(Path::new(inp));
            let output_path = expand_user(Path::new(outp));
            if !input_path.exists() {
                eprintln!("Error: Template not found: {}", input_path.display());
                continue;
            }
            renderer.render_file(&input_path, &output_path);
        }
        if let Some(cfg) = &args.config {
            if !cfg.exists() {
                eprintln!("Error: Config file not found: {}", cfg.display());
            } else {
                renderer.process_config_file(cfg);
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults_to_dark_and_light() {
        let a = parse_args(&["wall.png".to_string()]).unwrap();
        assert_eq!(a.image.as_deref(), Some("wall.png"));
        assert_eq!(a.modes, vec!["dark", "light"]);
        assert_eq!(a.scheme_type, "tonal-spot");
        assert_eq!(a.default_mode, "dark");
    }

    #[test]
    fn parse_theme_audit_invocation() {
        let argv: Vec<String> = [
            "--scheme",
            "kanagawa.json",
            "--mode",
            "dark",
            "-o",
            "/tmp/palette.json",
            "-r",
            "in.svg:out.svg",
            "--accent-override=#abc",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let a = parse_args(&argv).unwrap();
        assert_eq!(a.scheme.as_deref(), Some(Path::new("kanagawa.json")));
        assert_eq!(a.modes, vec!["dark"]);
        assert_eq!(a.output.as_deref(), Some(Path::new("/tmp/palette.json")));
        assert_eq!(a.renders, vec!["in.svg:out.svg"]);
        assert_eq!(a.accent_override.as_deref(), Some("#abc"));
    }

    #[test]
    fn parse_rejects_invalid_options() {
        let err = parse_args(&["--scheme-type".to_string(), "bogus".to_string()]).unwrap_err();
        assert!(err.contains("invalid scheme type 'bogus'"), "{err}");
        let err = parse_args(&["--mode".to_string(), "night".to_string()]).unwrap_err();
        assert!(err.contains("invalid mode 'night'"), "{err}");
        let err = parse_args(&["--nope".to_string()]).unwrap_err();
        assert!(err.contains("unknown option '--nope'"), "{err}");
        let err = parse_args(&["a.png".to_string(), "b.png".to_string()]).unwrap_err();
        assert!(err.contains("too many positional arguments"), "{err}");
    }

    fn scheme_json() -> &'static str {
        r##"{
            "mPrimary": "#112233",
            "mOnPrimary": "#ffffff",
            "mSecondary": "#224466",
            "mOnSecondary": "#ffffff",
            "mTertiary": "#336699",
            "mOnTertiary": "#ffffff",
            "mError": "#aa2020",
            "mOnError": "#ffffff",
            "mSurface": "#101418",
            "mOnSurface": "#e0e4e8",
            "mSurfaceVariant": "#303840",
            "mOnSurfaceVariant": "#c0c4c8",
            "mOutline": "#808890"
        }"##
    }

    #[test]
    fn run_renders_scheme_to_palette_and_template() {
        let dir = tempfile::tempdir().unwrap();
        let scheme = dir.path().join("scheme.json");
        std::fs::write(&scheme, scheme_json()).unwrap();
        let palette = dir.path().join("palette.json");
        let tpl = dir.path().join("tpl.txt");
        std::fs::write(&tpl, "primary={{colors.primary.dark.hex}}\n").unwrap();
        let out = dir.path().join("rendered.txt");
        let argv = vec![
            "--scheme".to_string(),
            scheme.display().to_string(),
            "--mode".to_string(),
            "dark".to_string(),
            "-o".to_string(),
            palette.display().to_string(),
            "-r".to_string(),
            format!("{}:{}", tpl.display(), out.display()),
        ];
        assert_eq!(run(&argv), 0);
        let data: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&palette).unwrap()).unwrap();
        assert_eq!(data["dark"]["primary"], "#112233");
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "primary=#112233");
    }

    #[test]
    fn run_reports_missing_scheme_and_invalid_accent_override() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.json");
        let argv = vec![
            "--scheme".to_string(),
            missing.display().to_string(),
            "--mode".to_string(),
            "dark".to_string(),
        ];
        assert_eq!(run(&argv), 1);

        let scheme = dir.path().join("scheme.json");
        std::fs::write(&scheme, scheme_json()).unwrap();
        let argv = vec![
            "--scheme".to_string(),
            scheme.display().to_string(),
            "--mode".to_string(),
            "dark".to_string(),
            "--accent-override".to_string(),
            "not-a-color".to_string(),
        ];
        assert_eq!(run(&argv), 2);
    }

    #[test]
    fn shell_accent_out_writes_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let css = dir.path().join("theme.css");
        std::fs::write(&css, ":root { color: #112233; }\n").unwrap();
        let out = dir.path().join("nosd-accent.css");
        let argv = vec![
            "--shell-accent-out".to_string(),
            out.display().to_string(),
            "--theme-css".to_string(),
            css.display().to_string(),
            "--accent".to_string(),
            "#445566".to_string(),
        ];
        assert_eq!(run(&argv), 0);
        let body = std::fs::read_to_string(&out).unwrap();
        assert!(body.contains("nosd-accent.css"), "{body}");
    }
}
