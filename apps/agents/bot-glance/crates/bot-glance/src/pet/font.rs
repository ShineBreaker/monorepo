//! 字体预设、字体栈映射与气泡字号/布局度量（dsh-pet `shared/fonts.ts` 移植）。
//!
//! `FontConfig` 与 `validate_font` 直接复用配置模块的整段校验口径（`Number` 强转、
//! 4..=200、family 白名单）；上游 CSS 字体栈原样保留，Pango 侧仅去掉 CSS 引号并规范分隔符。

pub use super::config::{validate_font, FontConfig, FONT_SIZE_MAX, FONT_SIZE_MIN};

/// 一个字体预设：配置里存的 id 与渲染层共用的 CSS 字体栈。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontPreset {
    pub id: &'static str,
    /// CSS 字体栈（不含尾部分号）；末位必须是通用族。
    pub stack: &'static str,
}

/// 字体预设清单：顺序即设置页顺序，首项为默认（非法 id 回退到它）。
pub const FONT_PRESETS: [FontPreset; 7] = [
    FontPreset {
        id: "candy",
        stack: "\"ShangshouSoftCandy\",\"Yuanti SC\",\"YouYuan\",\"幼圆\",\"Comic Sans MS\",\"PingFang SC\",\"Microsoft YaHei\",sans-serif",
    },
    FontPreset {
        id: "yahei",
        stack: "\"Microsoft YaHei\",\"PingFang SC\",sans-serif",
    },
    FontPreset {
        id: "youyuan",
        stack: "\"YouYuan\",\"Yuanti SC\",sans-serif",
    },
    FontPreset {
        id: "kaiti",
        stack: "\"KaiTi\",\"STKaiti\",serif",
    },
    FontPreset {
        id: "simsun",
        stack: "\"SimSun\",\"Songti SC\",serif",
    },
    FontPreset {
        id: "comic",
        stack: "\"Comic Sans MS\",\"Comic Sans\",cursive",
    },
    FontPreset {
        id: "system",
        stack: "system-ui,sans-serif",
    },
];

/// `font` 段默认值：462 宽宠物的气泡 21px，且随宠物大小缩放。
pub fn default_font() -> FontConfig {
    FontConfig {
        family: "candy".to_owned(),
        size: 21.0,
        follow_pet: true,
    }
}

fn find_preset(id: &str) -> &'static FontPreset {
    FONT_PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .unwrap_or(&FONT_PRESETS[0])
}

/// 按 id 取 CSS 字体栈；非法或缺失回退首项（candy）。
pub fn font_stack_css(id: &str) -> &'static str {
    find_preset(id).stack
}

/// 按 id 生成 Pango 家族列表：去掉 CSS 引号，保留主字体与系统回退顺序。
pub fn font_family_pango(id: &str) -> String {
    font_stack_css(id)
        .split(',')
        .map(|family| family.trim().trim_matches('"'))
        .collect::<Vec<_>>()
        .join(", ")
}

/// 基准宠物宽度（px）：字号换算的锚点。
pub const FONT_REF_SIZE: f64 = 462.0;

/// 基准宽度下的气泡正文字号（px）。
pub const BUBBLE_FONT_BASE_PX: f64 = 0.0455 * FONT_REF_SIZE;

/// 基准宽度下的悬浮提示字号（px）。
pub const TIP_FONT_BASE_PX: f64 = 0.026 * FONT_REF_SIZE;

/// 气泡底边探出宠物盒顶边的比例。
pub const BUBBLE_OVERLAP_RATIO: f64 = 0.108;

/// 气泡布局度量（em，基准 = 气泡正文最终字号）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BubbleMetrics {
    pub line_height: f64,
    pub pad_y: f64,
    pub sub_scale: f64,
    pub img_width: f64,
    pub img_margin: f64,
    pub img_max_ratio: f64,
}

/// 气泡布局度量常量（与上游 `BUBBLE_METRICS` 一致）。
pub const BUBBLE_METRICS: BubbleMetrics = BubbleMetrics {
    line_height: 1.6,
    pad_y: 0.4835,
    sub_scale: 0.7692,
    img_width: 7.4725,
    img_margin: 0.3736,
    img_max_ratio: 1.0,
};

/// 气泡与悬浮提示的最终字号（px）：`(bubble, tip)`。
///
/// 字号 = 基准 px × (font.size ÷ 默认字号) × (followPet ? 宠物宽 ÷ 462 : 1)；
/// 字号或宠物宽非法时对应倍率退化为 1，绝不产出 NaN 或 0。
pub fn resolve_font_px(font: Option<&FontConfig>, size: f64) -> (f64, f64) {
    let own = font.map(|font| font.size).unwrap_or(f64::NAN);
    let ratio = if own.is_finite() && own > 0.0 {
        own / 21.0
    } else {
        1.0
    };
    let follow = font.map(|font| font.follow_pet).unwrap_or(true);
    let scale = if follow && size.is_finite() && size > 0.0 {
        size / FONT_REF_SIZE
    } else {
        1.0
    };
    (
        BUBBLE_FONT_BASE_PX * ratio * scale,
        TIP_FONT_BASE_PX * ratio * scale,
    )
}

/// 气泡最大高度（px）：两行文本加一张配图。
pub fn bubble_max_height_px(font: Option<&FontConfig>, size: f64) -> f64 {
    let f = resolve_font_px(font, size).0;
    let m = &BUBBLE_METRICS;
    f * (m.pad_y * 2.0
        + m.line_height
        + m.line_height * m.sub_scale
        + m.img_width * m.img_max_ratio
        + m.img_margin)
}

/// 桌面窗口的最小上边距（px）：`max(0, ceil(气泡最大高度 - size * 0.108))`。
pub fn bubble_top_margin_px(font: Option<&FontConfig>, size: f64) -> f64 {
    // 对齐上游 `(Number(size) || 0)`：NaN 与 0 取 0，其余（含无穷）按原值。
    let overlap_size = if size.is_nan() || size == 0.0 {
        0.0
    } else {
        size
    };
    let overlap = overlap_size * BUBBLE_OVERLAP_RATIO;
    let margin = bubble_max_height_px(font, size) - overlap;
    if margin > 0.0 {
        margin.ceil()
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn default_font_and_constants() {
        assert_eq!(
            default_font(),
            FontConfig {
                family: "candy".to_owned(),
                size: 21.0,
                follow_pet: true,
            }
        );
        assert_eq!(default_font(), FontConfig::default());
        assert_eq!(FONT_SIZE_MIN, 4.0);
        assert_eq!(FONT_SIZE_MAX, 200.0);
    }

    #[test]
    fn preset_ids_align_with_config_whitelist() {
        assert_eq!(FONT_PRESETS.len(), 7);
        for (preset, id) in FONT_PRESETS
            .iter()
            .zip(crate::pet::config::FONT_FAMILY_PRESETS)
        {
            assert_eq!(preset.id, id);
        }
        assert_eq!(FONT_PRESETS[0].id, "candy");
    }

    #[test]
    fn font_stack_mapping_and_fallback() {
        assert_eq!(
            font_stack_css("candy"),
            "\"ShangshouSoftCandy\",\"Yuanti SC\",\"YouYuan\",\"幼圆\",\"Comic Sans MS\",\"PingFang SC\",\"Microsoft YaHei\",sans-serif"
        );
        assert_eq!(
            font_stack_css("yahei"),
            "\"Microsoft YaHei\",\"PingFang SC\",sans-serif"
        );
        assert_eq!(
            font_stack_css("youyuan"),
            "\"YouYuan\",\"Yuanti SC\",sans-serif"
        );
        assert_eq!(font_stack_css("kaiti"), "\"KaiTi\",\"STKaiti\",serif");
        assert_eq!(font_stack_css("simsun"), "\"SimSun\",\"Songti SC\",serif");
        assert_eq!(
            font_stack_css("comic"),
            "\"Comic Sans MS\",\"Comic Sans\",cursive"
        );
        assert_eq!(font_stack_css("system"), "system-ui,sans-serif");
        assert_eq!(font_stack_css("nope"), font_stack_css("candy"));
        assert_eq!(font_stack_css(""), font_stack_css("candy"));

        let pango = font_family_pango("candy");
        assert_eq!(
            pango,
            "ShangshouSoftCandy, Yuanti SC, YouYuan, 幼圆, Comic Sans MS, PingFang SC, Microsoft YaHei, sans-serif"
        );
        assert!(!pango.contains('"'));
        assert_eq!(font_family_pango("bad"), pango);
        assert_eq!(font_family_pango("system"), "system-ui, sans-serif");
    }

    #[test]
    fn resolve_font_px_ratios_and_invalid_inputs() {
        let (bubble, tip) = resolve_font_px(None, 462.0);
        approx(bubble, 21.021);
        approx(tip, 12.012);

        let default = default_font();
        let (bubble, tip) = resolve_font_px(Some(&default), 462.0);
        approx(bubble, 21.021);
        approx(tip, 12.012);

        // 字号 42 / followPet=false：字号倍率生效，但不随宠物宽度缩放。
        let half_fixed = FontConfig {
            family: "system".to_owned(),
            size: 42.0,
            follow_pet: false,
        };
        let (bubble, tip) = resolve_font_px(Some(&half_fixed), 462.0);
        approx(bubble, 21.021 * 2.0);
        approx(tip, 12.012 * 2.0);
        let (bubble_wide, tip_wide) = resolve_font_px(Some(&half_fixed), 924.0);
        approx(bubble_wide, bubble);
        approx(tip_wide, tip);

        // followPet=false 且默认字号：宠物宽度翻倍也不变。
        let fixed = FontConfig {
            family: "candy".to_owned(),
            size: 21.0,
            follow_pet: false,
        };
        let (bubble, tip) = resolve_font_px(Some(&fixed), 924.0);
        approx(bubble, 21.021);
        approx(tip, 12.012);

        // followPet=true 且宠物宽度 924：整体翻倍。
        let (bubble, tip) = resolve_font_px(Some(&default), 924.0);
        approx(bubble, 21.021 * 2.0);
        approx(tip, 12.012 * 2.0);

        // 字号 0/负/NaN/无穷：比值按 1。
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let font = FontConfig {
                family: "candy".to_owned(),
                size: bad,
                follow_pet: false,
            };
            let (bubble, tip) = resolve_font_px(Some(&font), 462.0);
            approx(bubble, 21.021);
            approx(tip, 12.012);
        }

        // 宠物宽度非法：缩放按 1（即使 followPet=true）。
        for bad in [0.0, -100.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let (bubble, tip) = resolve_font_px(Some(&default), bad);
            approx(bubble, 21.021);
            approx(tip, 12.012);
        }
    }

    #[test]
    fn bubble_metrics_and_top_margin() {
        let default = default_font();
        approx(bubble_max_height_px(None, 462.0), 244.76474022);
        approx(bubble_max_height_px(Some(&default), 462.0), 244.76474022);
        assert_eq!(bubble_top_margin_px(None, 462.0), 195.0);
        assert_eq!(bubble_top_margin_px(Some(&default), 462.0), 195.0);

        // 尺寸 0 / NaN 等价于 overlap 0，向上取整。
        assert_eq!(bubble_top_margin_px(None, 0.0), 245.0);
        assert_eq!(bubble_top_margin_px(None, f64::NAN), 245.0);

        // 固定字号 + 很大的宠物：气泡高度不足抵扣重叠，夹到 0。
        let fixed = FontConfig {
            family: "candy".to_owned(),
            size: 21.0,
            follow_pet: false,
        };
        assert_eq!(bubble_top_margin_px(Some(&fixed), 10_000.0), 0.0);
    }

    #[test]
    fn validate_font_number_coercion_and_bounds() {
        assert!(validate_font(
            &json!({"family": "candy", "size": 21, "followPet": true})
        ));
        assert!(validate_font(
            &json!({"family": "system", "size": "21", "followPet": false})
        ));
        assert!(validate_font(
            &json!({"family": "candy", "size": "21.5", "followPet": true})
        ));
        assert!(validate_font(
            &json!({"family": "comic", "size": 4, "followPet": true})
        ));
        assert!(validate_font(
            &json!({"family": "simsun", "size": 200, "followPet": false})
        ));
        assert!(!validate_font(
            &json!({"family": "nope", "size": 21, "followPet": true})
        ));
        assert!(!validate_font(
            &json!({"family": "candy", "size": 3, "followPet": true})
        ));
        assert!(!validate_font(
            &json!({"family": "candy", "size": 201, "followPet": true})
        ));
        assert!(!validate_font(
            &json!({"family": "candy", "size": "bad", "followPet": true})
        ));
        assert!(!validate_font(&json!({"family": "candy", "size": 21})));
        assert!(!validate_font(
            &json!({"family": "candy", "size": 21, "followPet": 1})
        ));
        assert!(!validate_font(&json!([])));
        assert!(!validate_font(&json!(null)));
    }
}
