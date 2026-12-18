//! 悬浮徽章本体：半透明的圆底、六种状态的视觉、自定义图标位与运行数角标。

use crate::config::WidgetConfig;
use gtk4::prelude::*;
use gtk4::{Align, Box, ContentFit, Label, Overlay, Picture};

/// 徽章此刻的样子，由悬浮窗按连接桥与会话的状态汇总而来；每一种对应一个 CSS 类。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Look {
    #[default]
    Idle,
    Connecting,
    Working,
    NeedsInput,
    Error,
    Done,
}

impl Look {
    const ALL: [Self; 6] = [
        Self::Idle,
        Self::Connecting,
        Self::Working,
        Self::NeedsInput,
        Self::Error,
        Self::Done,
    ];

    fn class(self) -> &'static str {
        match self {
            Self::Idle => "state-idle",
            Self::Connecting => "state-connecting",
            Self::Working => "state-working",
            Self::NeedsInput => "state-needs-input",
            Self::Error => "state-error",
            Self::Done => "state-done",
        }
    }
}

/// 圆形徽章：底色与状态光环画在 [`Self::body`] 上，自定义图标垫在中间，运行数角标叠在角落。
pub struct Pill {
    pub widget: Overlay,
    body: Box,
    counter: Label,
}

impl Pill {
    pub fn new(config: &WidgetConfig) -> Self {
        let body = Box::new(gtk4::Orientation::Vertical, 0);
        body.add_css_class("dsh-pill");
        body.add_css_class(Look::Idle.class());

        let counter = Label::new(None);
        counter.add_css_class("dsh-pill-count");
        counter.set_halign(Align::End);
        counter.set_valign(Align::End);
        counter.set_visible(false);

        let widget = Overlay::new();
        widget.set_child(Some(&body));
        widget.add_overlay(&counter);
        let pill = Self {
            widget,
            body,
            counter,
        };
        // 自定义图标带了图案，底色让位给状态光环。
        pill.set_icon(&config.icon_path);
        pill
    }

    /// 热重载换了自定义图标：撤掉旧图案，按新路径垫一张；状态、拖动与角标都不受影响。
    pub fn set_icon(&self, path: &str) {
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
        self.body.remove_css_class("custom");
        if let Some(icon) = icon(path) {
            self.body.add_css_class("custom");
            self.body.append(&icon);
        }
    }

    /// 换成另一种样子：同一时刻只挂一个状态类。
    pub fn set_look(&self, look: Look) {
        for other in Look::ALL {
            if other != look {
                self.body.remove_css_class(other.class());
            }
        }
        self.body.add_css_class(look.class());
    }

    /// 正在运行的会话数。多于一个才显示角标。
    pub fn set_running(&self, count: usize) {
        self.counter.set_visible(count > 1);
        self.counter.set_label(&count.to_string());
    }

    /// 长按之后正在拖动：换成醒目的描边。
    pub fn set_dragging(&self, dragging: bool) {
        if dragging {
            self.body.add_css_class("dragging");
        } else {
            self.body.remove_css_class("dragging");
        }
    }

    #[cfg(test)]
    pub fn is_dragging(&self) -> bool {
        self.body.has_css_class("dragging")
    }

    /// 徽章此刻的样子。
    #[cfg(test)]
    pub fn look(&self) -> Look {
        Look::ALL
            .into_iter()
            .find(|look| self.body.has_css_class(look.class()))
            .unwrap_or_default()
    }

    /// 徽章里垫着配置的自定义图标。
    #[cfg(test)]
    pub fn has_custom_icon(&self) -> bool {
        self.body.has_css_class("custom")
    }

    /// 截图做颜色断言前停掉呼吸动画：像素不依赖采样那一刻的动画相位。
    #[cfg(test)]
    pub fn freeze(&self) {
        self.body.add_css_class("snapshot");
    }
}

/// 配置了自定义图标就按原图标比例垫进徽章；读不出来时退回默认形态，功能不受影响。
fn icon(path: &str) -> Option<Picture> {
    if path.is_empty() {
        return None;
    }
    let texture = match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => texture,
        Err(error) => {
            log::warn!("widget icon cannot be loaded, keeping the plain badge: {error}");
            return None;
        }
    };
    let picture = Picture::for_paintable(&texture);
    picture.add_css_class("dsh-pill-icon");
    picture.set_content_fit(ContentFit::Contain);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    Some(picture)
}

/// 状态描边的宽度；画在徽章占位以内。
const RING: i32 = 2;

/// 徽章的最小边长：两条描边加上一点能看见的面积，样式表里的长度才不会算成负数。
const MIN_SIZE: i32 = 8;

/// 徽章实际用的边长：配置值，太小就按下限。窗口占位与样式表共用这一个数。
pub(super) fn size(config: &WidgetConfig) -> i32 {
    config.size.max(MIN_SIZE)
}

/// 悬浮窗的样式：窗口层透明，徽章是一枚半透明的圆，不施加毛玻璃；底色跟着系统主题走，
/// 亮色主题下是厚底色的浅徽章，暗色主题下是深徽章。
///
/// 徽章占位就是配置的 `size`：描边的 2px 画在里面（`border` 算在占位内），所以内容的下限减 4。
/// 带状态的圆是「描边 + 从中心向外淡染」：描边用 `border`、淡染用 `radial-gradient`，两者画圆角
/// 都没有接缝；GTK 的 inset 阴影是按四块拼出来的，在这么小的圆里会留下十字缝。
pub(super) fn style(config: &WidgetConfig) -> String {
    let size = size(config);
    let inner = size - 2 * RING;
    // 淡染到描边内侧为止；圆形渐变的圆心就是徽章圆心。
    let reach = size / 2 - RING;
    let opacity = config.opacity.clamp(0.0, 1.0);
    // 真机颜色断言用的底：撑一块固定深灰当背景、停掉呼吸动画，像素就不随壁纸和相位变。
    let probe = if cfg!(test) {
        "window.dsh-widget.color-probe { background-color: #333333; }
         .dsh-pill.snapshot { animation: none; }"
    } else {
        ""
    };
    format!(
        "window.dsh-widget {{ background-color: transparent; }}
        {probe}
        .dsh-pill {{
            min-width: {inner}px; min-height: {inner}px; border-radius: 999px;
            border: {RING}px solid alpha(#000000, 0.10);
            background-color: alpha(#ffffff, {opacity}); color: #1f2329;
            transition: border-color 400ms ease, background-color 400ms ease;
        }}
        @media (prefers-color-scheme: dark) {{
            .dsh-pill {{
                border-color: alpha(#ffffff, 0.10);
                background-color: alpha(#1c1c24, {opacity}); color: #ececf1;
            }}
        }}
        .dsh-pill.custom {{ background-color: alpha(#ffffff, 0.35); }}
        @media (prefers-color-scheme: dark) {{
            .dsh-pill.custom {{ background-color: alpha(#1c1c24, 0.45); }}
        }}
        .dsh-pill-icon {{ margin: 9px; }}
        .dsh-pill-count {{
            min-width: 18px; min-height: 18px; border-radius: 9px; padding: 0 5px; margin: 2px;
            font-size: 11px; font-weight: 700; background-color: #0ea5e9; color: #ffffff;
        }}
        .dsh-pill.state-connecting {{ animation: dsh-breathe 2.4s ease-in-out infinite; }}
        .dsh-pill.state-working {{
            border-color: #0ea5e9;
            background-image: radial-gradient(circle, alpha(#0ea5e9, 0) 30%, alpha(#0ea5e9, 0.45) {reach}px);
            animation: dsh-breathe 2s ease-in-out infinite;
        }}
        .dsh-pill.state-needs-input {{
            border-color: #f59e0b;
            background-image: radial-gradient(circle, alpha(#f59e0b, 0) 30%, alpha(#f59e0b, 0.5) {reach}px);
            animation: dsh-breathe 1.1s ease-in-out infinite;
        }}
        .dsh-pill.state-error {{
            border-color: #ef4444;
            background-image: radial-gradient(circle, alpha(#ef4444, 0) 30%, alpha(#ef4444, 0.5) {reach}px);
        }}
        .dsh-pill.state-done {{
            border-color: #10b981;
            background-image: radial-gradient(circle, alpha(#10b981, 0) 30%, alpha(#10b981, 0.55) {reach}px);
        }}
        /* 自定义图标带着图案：状态只留一圈描边，淡染会衬得图案发灰。 */
        .dsh-pill.custom.state-idle, .dsh-pill.custom.state-connecting,
        .dsh-pill.custom.state-working, .dsh-pill.custom.state-needs-input,
        .dsh-pill.custom.state-error, .dsh-pill.custom.state-done {{ background-image: none; }}
        .dsh-pill.dragging {{ animation: none; border-color: #1f2329; }}
        @media (prefers-color-scheme: dark) {{
            .dsh-pill.dragging {{ border-color: #ffffff; }}
        }}
        .drag-over .dsh-pill {{ border-color: #0ea5e9; }}
        @keyframes dsh-breathe {{ 50% {{ opacity: 0.5; }} }}"
    )
}

#[cfg(test)]
mod tests {
    use super::{icon, style, Look, Pill};
    use crate::config::WidgetConfig;
    use gtk4::prelude::*;

    /// 闭包在进程唯一的 GTK 线程上运行；没有显示服务器时整个测试跳过。
    fn on_gtk_thread(job: impl FnOnce() + Send + 'static) {
        let _ = crate::test_ui::on_gtk_thread(job);
    }

    #[test]
    fn only_one_state_class_is_on_the_badge_at_a_time() {
        on_gtk_thread(|| {
            let pill = Pill::new(&WidgetConfig::default());
            let states = [
                "state-idle",
                "state-connecting",
                "state-working",
                "state-needs-input",
                "state-error",
                "state-done",
            ];
            let hung = |pill: &Pill| -> Vec<&str> {
                states
                    .iter()
                    .copied()
                    .filter(|state| pill.body.has_css_class(state))
                    .collect()
            };
            assert_eq!(hung(&pill), ["state-idle"]);

            // 六种样子轮一遍，再回头：徽章上永远只有当前这一个。
            for look in [
                Look::Done,
                Look::Error,
                Look::NeedsInput,
                Look::Working,
                Look::Connecting,
                Look::Idle,
                Look::Working,
            ] {
                pill.set_look(look);
                assert_eq!(hung(&pill), [look_class(look)], "{look:?}");
            }
        });
    }

    fn look_class(look: Look) -> &'static str {
        match look {
            Look::Idle => "state-idle",
            Look::Connecting => "state-connecting",
            Look::Working => "state-working",
            Look::NeedsInput => "state-needs-input",
            Look::Error => "state-error",
            Look::Done => "state-done",
        }
    }

    /// 角标只在同时跑着多个会话时出现。
    #[test]
    fn the_badge_count_only_shows_several_running_sessions() {
        on_gtk_thread(|| {
            let pill = Pill::new(&WidgetConfig::default());
            for (count, shown) in [(0, false), (1, false), (2, true), (7, true), (1, false)] {
                pill.set_running(count);
                assert_eq!(pill.counter.get_visible(), shown, "{count} running");
                assert_eq!(pill.counter.label(), count.to_string());
            }
        });
    }

    #[test]
    fn dragging_swaps_the_outline_and_back() {
        on_gtk_thread(|| {
            let pill = Pill::new(&WidgetConfig::default());
            pill.set_dragging(true);
            assert!(pill.body.has_css_class("dragging"));
            pill.set_dragging(false);
            assert!(!pill.body.has_css_class("dragging"));
        });
    }

    fn config_with_icon(path: std::path::PathBuf) -> WidgetConfig {
        WidgetConfig {
            icon_path: path.to_string_lossy().into_owned(),
            ..WidgetConfig::default()
        }
    }

    fn temporary_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "dsh-glance-pill-{tag}-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    /// 配置了一张 PNG：垫进徽章，底色让位给状态光环。
    #[test]
    fn a_configured_image_sits_in_the_badge() {
        on_gtk_thread(|| {
            let path = temporary_path("icon");
            let pixels = glib::Bytes::from_owned(vec![255u8; 8 * 8 * 4]);
            let texture = gtk4::gdk::MemoryTexture::new(
                8,
                8,
                gtk4::gdk::MemoryFormat::R8g8b8a8,
                &pixels,
                8 * 4,
            );
            texture.save_to_png(&path).expect("write a test image");
            let pill = Pill::new(&config_with_icon(path.clone()));
            let _ = std::fs::remove_file(&path);

            assert!(pill.body.has_css_class("custom"));
            let icon = pill.body.first_child().expect("the image is in the badge");
            assert!(icon.has_css_class("dsh-pill-icon"));
        });
    }

    /// 图标读不出来：退回默认形态，徽章照常可用。
    #[test]
    fn an_unreadable_image_keeps_the_plain_badge() {
        on_gtk_thread(|| {
            let missing = temporary_path("missing");
            let plain = Pill::new(&WidgetConfig::default());
            let broken = Pill::new(&config_with_icon(missing));
            assert!(!broken.body.has_css_class("custom"));
            assert!(broken.body.first_child().is_none());
            assert!(plain.body.first_child().is_none());
        });
    }

    #[test]
    fn an_empty_icon_path_loads_nothing() {
        on_gtk_thread(|| {
            assert!(icon("").is_none());
        });
    }

    /// 运行中换图标：旧图案撤掉、新图案垫进来，徽章的状态类还在。
    #[test]
    fn replacing_the_icon_swaps_the_picture_and_keeps_the_badge_state() {
        on_gtk_thread(|| {
            let path = temporary_path("swap");
            let pixels = glib::Bytes::from_owned(vec![255u8; 8 * 8 * 4]);
            let texture = gtk4::gdk::MemoryTexture::new(
                8,
                8,
                gtk4::gdk::MemoryFormat::R8g8b8a8,
                &pixels,
                8 * 4,
            );
            texture.save_to_png(&path).expect("write a test image");
            let pill = Pill::new(&WidgetConfig::default());
            pill.set_look(Look::Error);

            pill.set_icon(&path.to_string_lossy());
            assert!(pill.body.has_css_class("custom"));
            assert_eq!(pill.look(), Look::Error);
            let first = pill
                .body
                .first_child()
                .expect("the new image is in the badge");
            assert!(first.has_css_class("dsh-pill-icon"));
            assert!(first.next_sibling().is_none(), "the old image left");

            pill.set_icon("");
            assert!(!pill.body.has_css_class("custom"));
            assert!(pill.body.first_child().is_none());
            assert_eq!(pill.look(), Look::Error);
            let _ = std::fs::remove_file(&path);
        });
    }

    /// 尺寸与不透明度进了样式表：边长决定描边内的最小尺寸与淡染半径，半透明底色用配置值。
    #[test]
    fn the_style_sheet_follows_the_configured_size_and_opacity() {
        let config = WidgetConfig {
            size: 64,
            opacity: 0.5,
            ..WidgetConfig::default()
        };
        let sheet = style(&config);
        assert!(
            sheet.contains("min-width: 60px; min-height: 60px;"),
            "{sheet}"
        );
        assert!(sheet.contains("alpha(#ffffff, 0.5)"), "{sheet}");
        assert!(
            sheet.contains(
                "radial-gradient(circle, alpha(#0ea5e9, 0) 30%, alpha(#0ea5e9, 0.45) 30px)"
            ),
            "{sheet}"
        );
    }

    /// 样式表给五种非空闲的样子和拖动描边写了修饰类，角标与图标各有一类；空闲是基态，
    /// 不需要专门的规则。
    #[test]
    fn the_style_sheet_covers_every_look() {
        let sheet = style(&WidgetConfig::default());
        for class in [
            "state-connecting",
            "state-working",
            "state-needs-input",
            "state-error",
            "state-done",
            "dragging",
        ] {
            assert!(sheet.contains(&format!(".dsh-pill.{class}")), "{class}");
        }
        for class in ["dsh-pill-count", "dsh-pill-icon"] {
            assert!(sheet.contains(&format!(".{class} ")), "{class}");
        }
        assert!(
            sheet.contains("prefers-color-scheme: dark"),
            "the badge follows the theme"
        );
        assert!(
            sheet.contains(".drag-over .dsh-pill"),
            "hovering a dragged file highlights the badge"
        );
    }

    /// 太小的尺寸与越界的透明度都不能拼出非法的 CSS：边长有下限，透明度夹到 0..1。
    #[test]
    fn tiny_sizes_and_odd_opacities_still_make_valid_css() {
        let tiny = WidgetConfig {
            size: 1,
            opacity: 3.5,
            ..WidgetConfig::default()
        };
        assert_eq!(super::size(&tiny), super::MIN_SIZE);
        let sheet = style(&tiny);
        assert!(sheet.contains("min-width: 4px"), "{sheet}");
        assert!(sheet
            .contains("radial-gradient(circle, alpha(#0ea5e9, 0) 30%, alpha(#0ea5e9, 0.45) 2px)"));
        assert!(sheet.contains("alpha(#ffffff, 1)"), "{sheet}");

        let negative = WidgetConfig {
            opacity: -1.0,
            ..WidgetConfig::default()
        };
        assert!(style(&negative).contains("alpha(#ffffff, 0)"));
    }
}
