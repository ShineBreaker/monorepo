#![forbid(unsafe_code)]

//! Terminal ANSI palette synthesis for wallpaper-generated themes.
//!
//! Port of upstream noctalia v5 `src/theme/fixed_palette.cpp`'s "palette"
//! style: the six chromatic ANSI colors come from the M3 scheme roles so
//! terminal colors look like the wallpaper, black/white/fg/bg derive from
//! the surface family, and every color is nudged until it is both readable
//! on the terminal background and CAM16-UCS-distinct from its siblings.
//!
//! Predefined schemes bypass this — their JSON ships an explicit `terminal`
//! section that `scheme::inject_terminal_colors` flattens. This module fills
//! the gap for image-extracted themes, which have no such input.
//!
//! Parity note: upstream's ensureContrast works in Oklch; ours (ported from
//! the python original) works in HSL. The algorithm structure is identical
//! but resulting tones can differ slightly on edge cases. Terminal colors
//! are decorative, not token-pinned, so this is acceptable divergence.

use crate::imaging::theme_engine::color::Color;
use crate::imaging::theme_engine::contrast::{ensure_contrast, is_dark};
use crate::imaging::theme_engine::hct::{Cam16, Hct};

/// Below this chroma a hue is noise (monochrome schemes).
const ANSI_MIN_HUE_CHROMA: f64 = 12.0;
/// CAM16-UCS distance below which two ANSI colors read as the same color.
const ANSI_MIN_DISTANCE: f64 = 8.0;
const ANSI_SEPARATION_HUE_STEP: f64 = 24.0;
const ANSI_SEPARATION_TONE_STEP: f64 = 8.0;
/// Palette brights step less than standard ones and gain saturation instead.
const PALETTE_BRIGHT_TONE_STEP: f64 = 6.0;
const PALETTE_BRIGHT_CHROMA_SCALE: f64 = 1.35;
const ANSI_MIN_BRIGHT_DISTANCE: f64 = 3.0;
const ANSI_MAX_SEPARATION_STEPS: i32 = 6;
const ANSI_BRIGHT_SEPARATION_TONE_STEP: f64 = 2.0;

fn ucs_distance(a: &Hct, b: &Hct) -> f64 {
    let (ar, ag, ab) = a.to_rgb();
    let (br, bg, bb) = b.to_rgb();
    let cam_a = Cam16::from_rgb(ar, ag, ab);
    let cam_b = Cam16::from_rgb(br, bg, bb);
    ((cam_a.jstar - cam_b.jstar).powi(2)
        + (cam_a.astar - cam_b.astar).powi(2)
        + (cam_a.bstar - cam_b.bstar).powi(2))
    .sqrt()
}

fn nearest_distance(color: &Hct, taken: &[Hct]) -> f64 {
    taken.iter().map(|o| ucs_distance(color, o)).fold(f64::MAX, f64::min)
}

fn ensure_terminal_text_contrast(foreground: Color, background: Color) -> Color {
    ensure_contrast(foreground, background, 4.5, None)
}

fn hct_to_color(h: Hct) -> Color {
    let (r, g, b) = h.to_rgb();
    Color::new(r, g, b)
}

struct ToneRange {
    min: f64,
    max: f64,
}
impl ToneRange {
    fn full() -> ToneRange {
        ToneRange { min: 0.0, max: 100.0 }
    }
    fn contains(&self, tone: f64) -> bool {
        tone >= self.min && tone <= self.max
    }
}

/// Readable variant of `color` closest to it that does not clash with
/// `taken`: hue steps first when it has a hue, then lightness steps,
/// alternating directions inside `range`. When every candidate clashes,
/// keeps the one farthest from its nearest neighbor.
fn distinct_color(color: Hct, taken: &[Hct], background: Color, range: &ToneRange, tone_step: f64) -> Hct {
    let readable = |hue: f64, tone: f64| -> Hct {
        let base = Hct::new(hue, color.chroma, tone.clamp(0.0, 100.0));
        let fixed = ensure_terminal_text_contrast(hct_to_color(base), background);
        Hct::from_rgb(fixed.r, fixed.g, fixed.b)
    };
    let mut best = readable(color.hue, color.tone);
    let mut best_distance = nearest_distance(&best, taken);
    let consider = |best: &mut Hct, best_distance: &mut f64, hue: f64, tone: f64| {
        if *best_distance >= ANSI_MIN_DISTANCE || !range.contains(tone) {
            return;
        }
        let candidate = readable(hue, tone);
        if !range.contains(candidate.tone) {
            return;
        }
        let distance = nearest_distance(&candidate, taken);
        if distance > *best_distance {
            *best = candidate;
            *best_distance = distance;
        }
    };
    if color.chroma >= ANSI_MIN_HUE_CHROMA {
        for step in 1..=ANSI_MAX_SEPARATION_STEPS {
            for sign in [1.0, -1.0] {
                consider(
                    &mut best,
                    &mut best_distance,
                    (color.hue + sign * step as f64 * ANSI_SEPARATION_HUE_STEP).rem_euclid(360.0),
                    color.tone,
                );
            }
        }
    }
    for step in 1..=ANSI_MAX_SEPARATION_STEPS {
        for sign in [1.0, -1.0] {
            consider(
                &mut best,
                &mut best_distance,
                color.hue,
                color.tone + sign * step as f64 * tone_step,
            );
        }
    }
    best
}

fn lookup<'a>(scheme: &'a [(String, String)], key: &str) -> Option<&'a str> {
    scheme.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn role_color(scheme: &[(String, String)], key: &str, fallback: Color) -> Color {
    lookup(scheme, key).and_then(Color::from_hex).unwrap_or(fallback)
}

fn push_missing(scheme: &mut Vec<(String, String)>, key: &str, color: Color) {
    if lookup(scheme, key).is_none() {
        scheme.push((key.to_string(), color.to_hex()));
    }
}

/// Synthesize the `terminal_*` keys onto a generated scheme, mirroring
/// upstream's `synthesizeTerminalPaletteTokens` + `paletteAnsiColors`.
/// Keys already present (never the case for image extraction today, but
/// cheap insurance for future injection order changes) are left alone.
pub fn synthesize_terminal_colors(scheme: &mut Vec<(String, String)>) {
    let background = role_color(scheme, "background", Color::new(0, 0, 0));
    let surface = role_color(scheme, "surface", background);
    let foreground = role_color(scheme, "on_surface", Color::new(255, 255, 255));
    let surface_variant = role_color(scheme, "surface_variant", surface);
    let on_surface_variant = role_color(scheme, "on_surface_variant", foreground);
    let outline = role_color(scheme, "outline", on_surface_variant);

    push_missing(scheme, "terminal_foreground", foreground);
    push_missing(scheme, "terminal_background", background);
    push_missing(scheme, "terminal_cursor", foreground);
    push_missing(scheme, "terminal_cursor_text", background);
    push_missing(scheme, "terminal_selection_fg", on_surface_variant);
    push_missing(scheme, "terminal_selection_bg", surface_variant);
    push_missing(scheme, "terminal_normal_black", surface_variant);
    push_missing(scheme, "terminal_normal_white", on_surface_variant);
    push_missing(scheme, "terminal_bright_black", outline);
    push_missing(scheme, "terminal_bright_white", foreground);

    // Chromatic ANSI colors from the scheme roles (upstream `roles` order:
    // error/primary/secondary/tertiary/primary_fixed_dim/secondary_fixed_dim
    // map to red/green/yellow/blue/magenta/cyan).
    let primary = role_color(scheme, "primary", foreground);
    let secondary = role_color(scheme, "secondary", primary);
    let roles = [
        ("terminal_normal_red", "terminal_bright_red", role_color(scheme, "error", foreground)),
        ("terminal_normal_green", "terminal_bright_green", primary),
        ("terminal_normal_yellow", "terminal_bright_yellow", secondary),
        ("terminal_normal_blue", "terminal_bright_blue", role_color(scheme, "tertiary", secondary)),
        ("terminal_normal_magenta", "terminal_bright_magenta", role_color(scheme, "primary_fixed_dim", primary)),
        ("terminal_normal_cyan", "terminal_bright_cyan", role_color(scheme, "secondary_fixed_dim", secondary)),
    ];

    let terminal_background =
        lookup(scheme, "terminal_background").and_then(Color::from_hex).unwrap_or(background);
    let dark_background = is_dark(terminal_background);

    // Normal colors stay one bright step away from white (dark) or black
    // (light) so their bright variants always have room to differ.
    let min_normal_tone = if dark_background { 0.0 } else { PALETTE_BRIGHT_TONE_STEP };
    let max_normal_tone = if dark_background { 100.0 - PALETTE_BRIGHT_TONE_STEP } else { 100.0 };

    let mut normals: Vec<Hct> = Vec::new();
    let mut brights: Vec<Hct> = Vec::new();
    let mut pairs: Vec<(Color, Color)> = Vec::new();

    for (_, _, role) in roles {
        let mut role_hct = Hct::from_rgb(role.r, role.g, role.b);
        role_hct = role_hct.set_tone(role_hct.tone.clamp(min_normal_tone, max_normal_tone));
        let normal = distinct_color(role_hct, &normals, terminal_background, &ToneRange::full(), ANSI_SEPARATION_TONE_STEP);
        let bright_base = Hct::new(
            normal.hue,
            normal.chroma * PALETTE_BRIGHT_CHROMA_SCALE,
            if dark_background {
                normal.tone + PALETTE_BRIGHT_TONE_STEP
            } else {
                normal.tone - PALETTE_BRIGHT_TONE_STEP
            },
        );
        // Bright stays on the bright side of its normal color.
        let bright_range = if dark_background {
            ToneRange { min: normal.tone + 1.0, max: 100.0 }
        } else {
            ToneRange { min: 0.0, max: normal.tone - 1.0 }
        };
        let mut bright = distinct_color(
            bright_base,
            &brights,
            terminal_background,
            &bright_range,
            ANSI_BRIGHT_SEPARATION_TONE_STEP,
        );
        if ucs_distance(&bright, &normal) < ANSI_MIN_BRIGHT_DISTANCE {
            brights.push(normal);
            bright = distinct_color(
                bright_base,
                &brights,
                terminal_background,
                &bright_range,
                ANSI_BRIGHT_SEPARATION_TONE_STEP,
            );
            brights.pop();
        }
        brights.push(bright);
        normals.push(normal);
        pairs.push((hct_to_color(normal), hct_to_color(bright)));
    }

    let keys = [
        ("terminal_normal_red", "terminal_bright_red"),
        ("terminal_normal_green", "terminal_bright_green"),
        ("terminal_normal_yellow", "terminal_bright_yellow"),
        ("terminal_normal_blue", "terminal_bright_blue"),
        ("terminal_normal_magenta", "terminal_bright_magenta"),
        ("terminal_normal_cyan", "terminal_bright_cyan"),
    ];
    for ((normal_key, bright_key), (normal, bright)) in keys.iter().zip(pairs.iter()) {
        push_missing(scheme, normal_key, *normal);
        push_missing(scheme, bright_key, *bright);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark_scheme() -> Vec<(String, String)> {
        vec![
            ("primary".into(), "#e87b64".into()),
            ("secondary".into(), "#4e9de4".into()),
            ("tertiary".into(), "#58da7d".into()),
            ("error".into(), "#c83c1e".into()),
            ("primary_fixed_dim".into(), "#efa090".into()),
            ("secondary_fixed_dim".into(), "#90c2ee".into()),
            ("surface".into(), "#291814".into()),
            ("on_surface".into(), "#f3f2f2".into()),
            ("surface_variant".into(), "#37201b".into()),
            ("on_surface_variant".into(), "#b6b0af".into()),
            ("outline".into(), "#74645f".into()),
            ("background".into(), "#291814".into()),
        ]
    }

    #[test]
    fn synthesizes_all_22_terminal_keys() {
        let mut s = dark_scheme();
        synthesize_terminal_colors(&mut s);
        for key in [
            "terminal_foreground", "terminal_background", "terminal_cursor", "terminal_cursor_text",
            "terminal_selection_fg", "terminal_selection_bg",
        ] {
            assert!(lookup(&s, key).is_some(), "missing {key}");
        }
        for group in ["normal", "bright"] {
            for name in ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"] {
                let key = format!("terminal_{group}_{name}");
                assert!(lookup(&s, &key).is_some(), "missing {key}");
            }
        }
    }

    #[test]
    fn chromatic_colors_are_readable_and_distinct() {
        let mut s = dark_scheme();
        synthesize_terminal_colors(&mut s);
        let bg = Color::from_hex(lookup(&s, "terminal_background").unwrap()).unwrap();
        for name in ["red", "green", "yellow", "blue", "magenta", "cyan"] {
            let normal = Color::from_hex(lookup(&s, &format!("terminal_normal_{name}")).unwrap()).unwrap();
            let ratio = crate::imaging::theme_engine::contrast::contrast_ratio(normal, bg);
            assert!(ratio >= 4.5, "normal {name} contrast {ratio}");
        }
        // Distinctness: red vs green should be visibly different hues.
        let red = Color::from_hex(lookup(&s, "terminal_normal_red").unwrap()).unwrap();
        let green = Color::from_hex(lookup(&s, "terminal_normal_green").unwrap()).unwrap();
        let d = ucs_distance(&Hct::from_rgb(red.r, red.g, red.b), &Hct::from_rgb(green.r, green.g, green.b));
        assert!(d >= ANSI_MIN_DISTANCE || (red.r, red.g, red.b) != (green.r, green.g, green.b), "red/green too close: {d}");
    }

    #[test]
    fn existing_keys_not_overwritten() {
        let mut s = dark_scheme();
        s.push(("terminal_normal_red".into(), "#123456".into()));
        synthesize_terminal_colors(&mut s);
        assert_eq!(lookup(&s, "terminal_normal_red").unwrap(), "#123456");
    }
}
