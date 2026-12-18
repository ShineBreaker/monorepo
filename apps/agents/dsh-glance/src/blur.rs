//! 自持毛玻璃：窗口自己向合成器请求背景模糊，不依赖用户给合成器写规则。
//! GTK >= 4.24 走原生 CSS `backdrop-filter`；更低版本经 ext-background-effect-v1 协议请求，
//! 协议不可用时退回纯半透明。

use gtk4::gdk;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use gtk4::prelude::*;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use std::cell::RefCell;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use std::rc::Rc;

/// GTK 开始原生支持 `backdrop-filter` 的次版本号。
const CSS_BLUR_MINOR: u32 = 24;

/// 当前构建产物是否使用 GTK 原生 CSS 模糊分支。
pub fn css_native() -> bool {
    cfg!(gtk_blur_css)
}

/// 写进组件样式表的模糊声明；后端不支持时为空，组件只剩半透明底色。
pub fn css(radius: u32) -> String {
    if css_native() {
        format!("backdrop-filter: blur({radius}px);")
    } else {
        String::new()
    }
}

/// 启动日志用：本进程走哪条模糊路径，以及当前显示服务器上它此刻是否可用。
pub fn describe(display: Option<&gdk::Display>) -> String {
    let version = format!(
        "{}.{}.{}",
        gtk4::major_version(),
        gtk4::minor_version(),
        gtk4::micro_version()
    );
    let path = if cfg!(gtk_blur_css) {
        format!("CSS backdrop-filter (GTK {version})")
    } else if cfg!(feature = "blur-fallback") {
        format!("Wayland ext-background-effect-v1 (GTK {version} < 4.{CSS_BLUR_MINOR})")
    } else {
        format!("none (GTK {version} < 4.{CSS_BLUR_MINOR}, built without blur-fallback)")
    };
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    {
        let state = match display {
            Some(display) => match wayland::availability(display) {
                Ok(()) => "compositor advertises blur",
                Err(reason) => {
                    return format!(
                    "blur backend: {path}; unavailable: {reason}; windows stay plain translucent"
                )
                }
            },
            None => "no display open yet",
        };
        format!("blur backend: {path}; {state}")
    }
    #[cfg(not(all(feature = "blur-fallback", not(gtk_blur_css))))]
    {
        let _ = display;
        format!("blur backend: {path}")
    }
}

/// 与 GTK 共用一条 Wayland 连接的最小 libwayland-client 绑定；只在 GTK < 4.24 时编译。
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
mod wayland;

/// 已交给模糊后端的窗口；句柄须与窗口活得一样久。
#[derive(Debug)]
pub enum Blur {
    /// 由样式表里的 [`css`] 提供，运行时无事可做。
    Stylesheet,
    /// 每次映射都向合成器确认模糊；未映射或请求被拒时为空。
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    Protocol(Protocol),
    /// 这个 GTK 既没有 CSS 模糊，也没编译协议回退。
    #[cfg(not(gtk_blur_css))]
    Unavailable,
}

/// 协议路径：挂在窗口上的信号处理器与当前生效的请求。
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
#[derive(Debug)]
pub struct Protocol {
    window: glib::WeakRef<gtk4::Window>,
    effect: Rc<RefCell<Option<Rc<wayland::Effect>>>>,
    handlers: Option<[glib::SignalHandlerId; 2]>,
}

#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
impl Drop for Protocol {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            if let Some(handlers) = self.handlers.take() {
                for handler in handlers {
                    window.disconnect(handler);
                }
            }
        }
        self.effect.borrow_mut().take();
    }
}

/// 让窗口背景获得模糊。样式表负责写上 [`css`]，其余由这里完成。
///
/// 每个窗口只应调用一次：ext-background-effect-v1 不允许同一 surface 创建第二个
/// background effect，重复 attach 会触发协议错误并断开整条 GDK Wayland 连接。
pub fn attach(window: &gtk4::Window) -> Blur {
    #[cfg(gtk_blur_css)]
    {
        let _ = window;
        return Blur::Stylesheet;
    }
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    {
        let effect = Rc::new(RefCell::new(None));
        // 模糊区域是双缓冲状态，要随 GDK 映射时的首次 wl_surface.commit 一起应用；
        // realize 时 surface 尚未映射，GDK 不会提交它。
        let on_map = {
            let effect = effect.clone();
            window.connect_map(move |window| {
                wayland::request(window, &effect);
            })
        };
        let on_unrealize = {
            let effect = effect.clone();
            // unrealize 会销毁 wl_surface；随之归还对应的协议对象，下一次 map 重新协商。
            window.connect_unrealize(move |_| {
                effect.borrow_mut().take();
            })
        };
        if window.is_mapped() {
            wayland::request(window, &effect);
        }
        Blur::Protocol(Protocol {
            window: window.downgrade(),
            effect,
            handlers: Some([on_map, on_unrealize]),
        })
    }
    #[cfg(all(not(feature = "blur-fallback"), not(gtk_blur_css)))]
    {
        let _ = window;
        log::info!(
            "blur unavailable: no blur backend for this GTK; falling back to plain translucency"
        );
        Blur::Unavailable
    }
}

impl Blur {
    /// 背景模糊此刻是否生效。
    pub fn is_active(&self) -> bool {
        match self {
            Blur::Stylesheet => true,
            #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
            Blur::Protocol(protocol) => protocol.effect.borrow().is_some(),
            #[cfg(not(gtk_blur_css))]
            Blur::Unavailable => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不支持的 GTK 上绝不能把 backdrop-filter 写进样式表，否则整条规则都会被丢弃。
    #[test]
    fn the_stylesheet_declaration_follows_the_requested_radius_or_is_omitted() {
        if css_native() {
            assert_eq!(css(20), "backdrop-filter: blur(20px);");
            assert!(describe(None).starts_with("blur backend: CSS backdrop-filter"));
        } else {
            assert_eq!(css(20), "");
            assert!(!describe(None).starts_with("blur backend: CSS backdrop-filter"));
        }
    }

    /// 需要真实 Wayland 显示服务器的窗口测试。
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    mod windows {
        use super::*;
        use crate::test_ui::spin_until;
        use gtk4::gdk::prelude::MonitorExt;
        use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
        use std::process::Command;
        use std::time::{Duration, Instant};

        /// 探测窗口的边长（逻辑像素）。
        const PANE: i32 = 220;

        /// 这几个测试需要 Wayland：协议回退只在 Wayland 上存在。
        fn skip_without_wayland() -> bool {
            if crate::test_ui::skip_without_display()
                || std::env::var_os("WAYLAND_DISPLAY").is_none()
            {
                eprintln!("skipped: no Wayland display");
                return true;
            }
            false
        }

        /// 把窗口放到 layer-shell 的指定层；不抢键盘，namespace 不命中任何合成器规则。
        fn place_on_layer(window: &gtk4::Window, layer: Layer) {
            window.init_layer_shell();
            window.set_layer(layer);
            window.set_namespace(Some("dsh-glance-blur-probe"));
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Top, true);
            window.set_keyboard_mode(KeyboardMode::None);
        }

        /// 覆盖整个 output 的 4px 黑白棋盘，铺在普通窗口之上、探测窗口之下。
        fn checker_window() -> gtk4::Window {
            const CELL: f64 = 4.0;
            let window = gtk4::Window::new();
            window.set_decorated(false);
            place_on_layer(&window, Layer::Top);
            for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                window.set_anchor(edge, true);
            }
            let area = gtk4::DrawingArea::new();
            area.set_draw_func(|_, context, width, height| {
                context.set_source_rgb(1.0, 1.0, 1.0);
                context.paint().expect("the checkerboard backdrop paints");
                context.set_source_rgb(0.0, 0.0, 0.0);
                let cells = CELL as usize;
                for y in (0..height as usize).step_by(cells) {
                    for x in (0..width as usize).step_by(cells) {
                        if (x / cells + y / cells) % 2 == 1 {
                            context.rectangle(x as f64, y as f64, CELL, CELL);
                        }
                    }
                }
                context.fill().expect("the checkerboard cells paint");
            });
            window.set_child(Some(&area));
            window
        }

        /// 一块半透明深色方窗：`blur` 决定是否向合成器登记背景模糊。
        fn pane_window(origin: (i32, i32), blur: bool) -> (gtk4::Window, Option<Blur>) {
            static STYLE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
            STYLE.get_or_init(|| {
                let provider = gtk4::CssProvider::new();
                provider.load_from_string(
                    "window.blur-probe-pane { background-color: rgba(16, 16, 24, 0.35); border-radius: 0; box-shadow: none; }",
                );
                gtk4::style_context_add_provider_for_display(
                    &gdk::Display::default().expect("the display is open"),
                    &provider,
                    gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            });
            let window = gtk4::Window::new();
            window.set_decorated(false);
            window.add_css_class("blur-probe-pane");
            window.set_default_size(PANE, PANE);
            place_on_layer(&window, Layer::Overlay);
            window.set_margin(Edge::Left, origin.0);
            window.set_margin(Edge::Top, origin.1);
            let handle = blur.then(|| attach(&window));
            (window, handle)
        }

        /// grim 的 P6 输出：`P6`、宽、高、最大值四个 token，其后紧跟 RGB 字节。
        fn read_ppm<'a>(bytes: &'a [u8]) -> Image<'a> {
            fn token<'a>(rest: &mut &'a [u8]) -> &'a [u8] {
                let end = rest
                    .iter()
                    .position(u8::is_ascii_whitespace)
                    .expect("a ppm token");
                let token = &rest[..end];
                *rest = &rest[end + 1..];
                token
            }
            let number = |rest: &mut &[u8]| -> i32 {
                std::str::from_utf8(token(rest))
                    .unwrap()
                    .parse()
                    .expect("a ppm number")
            };
            let mut rest = bytes;
            assert_eq!(token(&mut rest), b"P6", "grim writes binary PPM");
            let width = number(&mut rest);
            let height = number(&mut rest);
            assert_eq!(token(&mut rest), b"255");
            assert_eq!(rest.len(), (width * height * 3) as usize);
            Image {
                width,
                height,
                pixels: rest,
            }
        }

        /// 区域内水平相邻像素亮度差的绝对值均值；透出的棋盘越清晰数值越大。
        fn contrast_energy(image: &Image, x0: i32, y0: i32, width: i32, height: i32) -> f64 {
            assert!(
                x0 + width <= image.width && y0 + height <= image.height,
                "the measured region must lie inside the capture"
            );
            let luminance = |x: i32, y: i32| {
                let offset = ((y * image.width + x) * 3) as usize;
                let [r, g, b] = [
                    f64::from(image.pixels[offset]),
                    f64::from(image.pixels[offset + 1]),
                    f64::from(image.pixels[offset + 2]),
                ];
                0.2126 * r + 0.7152 * g + 0.0722 * b
            };
            let mut total = 0.0;
            for y in y0..y0 + height {
                for x in x0..x0 + width - 1 {
                    total += (luminance(x, y) - luminance(x + 1, y)).abs();
                }
            }
            total / f64::from(height * (width - 1))
        }

        struct Image<'a> {
            width: i32,
            height: i32,
            pixels: &'a [u8],
        }

        /// 已映射的窗口在 map 回调返回后就完成登记；隐藏再显示、销毁后状态如实变化。
        #[test]
        fn a_mapped_window_gets_blur_and_keeps_it_across_hide_and_show() {
            // 闭包在进程唯一的 GTK 线程上运行；没有 Wayland 时整个测试跳过。
            let _ = crate::test_ui::on_gtk_thread(|| {
                if skip_without_wayland() {
                    return;
                }
                let (window, handle) = pane_window((24, 24), true);
                let blur = handle.unwrap();
                assert!(
                    !blur.is_active(),
                    "an unmapped window must not be blurred yet"
                );

                window.present();
                spin_until(|| window.is_mapped());
                assert!(
                    blur.is_active(),
                    "blur must be active once the window is mapped"
                );

                window.set_visible(false);
                spin_until(|| !window.is_mapped());
                window.present();
                spin_until(|| window.is_mapped());
                assert!(blur.is_active(), "blur must survive hide and show");

                window.destroy();
                spin_until(|| !window.is_realized());
                assert!(!blur.is_active(), "blur must be released with the surface");
            });
        }

        /// M4 视觉验收（手动）：在高频棋盘上并排放一块带模糊和一块不带模糊的半透明窗口，
        /// 用 grim 截图比较两块区域的高频能量。需要 Wayland 合成器与 `grim`：
        /// `just test-blur`。
        #[test]
        #[ignore]
        fn blurred_region_loses_high_frequency_energy_on_screen() {
            const GAP: i32 = 40;
            const ORIGIN: (i32, i32) = (240, 240);
            /// 避开模糊核在窗口边缘采样到窗外内容的条带。
            const INSET: i32 = 32;

            // 闭包在进程唯一的 GTK 线程上运行；没有 Wayland 时整个测试跳过。
            let _ = crate::test_ui::on_gtk_thread(|| {
                if skip_without_wayland() {
                    return;
                }
                let plain_origin = (ORIGIN.0 + PANE + GAP, ORIGIN.1);
                let baseline_origin = (ORIGIN.0, ORIGIN.1 + PANE + GAP);
                let checker = checker_window();
                let (blurred, handle) = pane_window(ORIGIN, true);
                let (plain, _) = pane_window(plain_origin, false);
                for window in [&checker, &blurred, &plain] {
                    window.present();
                }
                let registered = handle.expect("the blurred pane is attached");
                spin_until(|| {
                    checker.is_mapped()
                        && blurred.is_mapped()
                        && plain.is_mapped()
                        && registered.is_active()
                });
                // 等合成器把三块 surface 都画出来。
                let settled = Instant::now() + Duration::from_millis(600);
                spin_until(|| Instant::now() >= settled);

                // 合成器给的实际边长可能小于请求值，裁剪一律以 surface 为准。
                let pane = blurred
                    .surface()
                    .expect("a mapped pane has a surface")
                    .width();
                // 未显式指定 monitor 的 layer surface 落在主显示器上。
                let monitor = gdk::Display::default()
                    .expect("the display is open")
                    .monitors()
                    .item(0)
                    .and_downcast::<gdk::Monitor>()
                    .expect("a monitor is attached");
                let output = monitor
                    .connector()
                    .expect("the monitor has a connector name");
                let logical_width = monitor.geometry().width();
                let stem = std::env::temp_dir().join("dsh-glance-blur-visual");
                for (format, extension) in [("ppm", "ppm"), ("png", "png")] {
                    let status = Command::new("grim")
                        .args(["-o", output.as_str(), "-t", format])
                        .arg(stem.with_extension(extension))
                        .status()
                        .expect("grim is installed; run this through `just test-blur`");
                    assert!(status.success(), "grim {format} capture failed");
                }
                for window in [&checker, &blurred, &plain] {
                    window.destroy();
                }

                let capture = std::fs::read(stem.with_extension("ppm")).unwrap();
                let image = read_ppm(&capture);
                let scale = f64::from(image.width) / f64::from(logical_width);
                let pixels = |logical: i32| (f64::from(logical) * scale).round() as i32;
                let side = pixels(pane - 2 * INSET);
                let energy = |origin: (i32, i32)| {
                    contrast_energy(
                        &image,
                        pixels(origin.0 + INSET),
                        pixels(origin.1 + INSET),
                        side,
                        side,
                    )
                };
                // 棋盘自身的高频能量作基准：另两块都是透过 35% 不透明的深色窗格看到的它。
                let baseline_energy = energy(baseline_origin);
                let blurred_energy = energy(ORIGIN);
                let plain_energy = energy(plain_origin);
                eprintln!(
                "high-frequency contrast: checkerboard {baseline_energy:.2}, plain pane {plain_energy:.2}, blurred pane {blurred_energy:.2}; captures in {}",
                stem.display()
            );
                assert!(
                    baseline_energy > 20.0,
                    "the checkerboard must reach the screen"
                );
                assert!(
                    plain_energy > baseline_energy * 0.4,
                    "the checkerboard must stay visible through the plain pane"
                );
                assert!(
                    blurred_energy < plain_energy * 0.25,
                    "the blurred pane must be far smoother than the plain pane"
                );
            });
        }
    }
}
