//! 原生桌宠窗口：layer-shell 透明画布 + `Picture` 显示 `PetPlayer` 解码出的 RGBA 帧。
//!
//! M9.1 只负责单只桌宠的 idle 动画循环播放、素材定位、窗口层与输入区裁剪；
//! 找不到素材、禁用或播放器起不来时返回 `None`，由 `main.rs` 回退到 M6 悬浮徽章。

pub mod assets;
pub mod player;
#[cfg(feature = "blur-fallback")]
mod wayland_input;

use crate::config::Config;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// 合成器里认出桌宠窗口的名字；niri 的 layer 规则可按它匹配。
const NAMESPACE: &str = "dsh-glance-pet";

/// 默认窗口尺寸：dsh-pet 的 640×360 画布按 462 宽（`PET_REF_WIDTH`）缩放后的高度 260。
const WINDOW_WIDTH: i32 = 462;
const WINDOW_HEIGHT: i32 = 260;

/// 默认位置离屏幕底边的距离。
const BOTTOM_MARGIN: i32 = 64;

/// dsh-pet 的角色命中框（640×360 画布像素，`HIT_BOX`）。
const CANVAS_HIT_BOX: (i32, i32, i32, i32) = (200, 50, 440, 335);

/// 缩放后的角色包围盒尺寸（画布宽高）。
const HIT_BOX_WIDTH: i32 = CANVAS_HIT_BOX.2 - CANVAS_HIT_BOX.0;
const HIT_BOX_HEIGHT: i32 = CANVAS_HIT_BOX.3 - CANVAS_HIT_BOX.1;

/// 主线程取帧的轮询间隔（约 60–83Hz，足够 24fps 动画）。
const FRAME_POLL_INTERVAL: Duration = Duration::from_millis(12);

/// 窗口层透明；桌宠自己带 alpha 通道。
const PET_STYLE: &str = "window.dsh-pet-window { background-color: transparent; }";

/// 常驻的桌面宠物窗口。
pub struct Pet {
    window: gtk4::Window,
    picture: gtk4::Picture,
    /// 当前动画的播放器；Drop 时显式停掉。
    player: Option<player::PetPlayer>,
    /// 取帧定时器；Drop 时移除。
    timer: Option<glib::SourceId>,
    provider: gtk4::CssProvider,
    assets: assets::PetAssets,
    idle: String,
    layer_name: &'static str,
    /// Wayland 输入区是否已成功限制到角色包围盒；失败时窗口被裁剪。
    input_region_applied: Rc<Cell<bool>>,
}

impl Pet {
    /// 按配置尝试启动桌宠：禁用、缺素材或播放器失败时返回 `None`（已记日志）。
    pub fn try_start(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
    ) -> Option<Rc<Self>> {
        if !config.pet.enabled {
            log::debug!("pet: disabled in configuration");
            return None;
        }
        let assets = assets::locate(&config.dsh.home, &config.pet.assets_dir)?;
        let idle = assets.idle.first()?.clone();
        let animation = assets.animation_path(&idle);
        let player = match player::PetPlayer::play(&animation) {
            Ok(player) => player,
            Err(reason) => {
                log::info!("pet: cannot play {}: {reason}", animation.display());
                return None;
            }
        };

        let layer = layer(&config.pet.layer);
        let layer_name = if layer == Layer::Top {
            "top"
        } else {
            "overlay"
        };
        let (position_x, position_y) = default_position(screen, (WINDOW_WIDTH, WINDOW_HEIGHT));

        let provider = gtk4::CssProvider::new();
        provider.load_from_string(PET_STYLE);
        crate::style::install(&provider, "pet style");

        let window = gtk4::Window::new();
        window.set_title(Some("dsh-glance pet"));
        window.set_default_size(WINDOW_WIDTH, WINDOW_HEIGHT);
        window.set_decorated(false);
        window.set_resizable(false);
        window.add_css_class("dsh-pet-window");
        window.init_layer_shell();
        window.set_layer(layer);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        // 绝不抢键盘焦点。
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        window.set_margin(Edge::Left, position_x);
        window.set_margin(Edge::Top, position_y);

        let picture = gtk4::Picture::new();
        picture.set_content_fit(gtk4::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        window.set_child(Some(&picture));

        let crop_mode = Rc::new(Cell::new(false));
        let input_region_applied = Rc::new(Cell::new(false));
        install_input_region(
            &window,
            Rc::clone(&crop_mode),
            Rc::clone(&input_region_applied),
        );

        let frame_slot = player.frame_slot();
        let timer_picture = picture.clone();
        let timer_crop = Rc::clone(&crop_mode);
        let timer = glib::timeout_add_local(FRAME_POLL_INTERVAL, move || {
            let frame = frame_slot.lock().ok().and_then(|mut latest| latest.take());
            if let Some(frame) = frame {
                let texture = if timer_crop.get() {
                    let cropped = crop_frame(&frame);
                    rgba_texture(&cropped, HIT_BOX_WIDTH, HIT_BOX_HEIGHT)
                } else {
                    rgba_texture(&frame, player::FRAME_WIDTH, player::FRAME_HEIGHT)
                };
                timer_picture.set_paintable(Some(&texture));
            }
            glib::ControlFlow::Continue
        });

        let pet = Rc::new(Self {
            window: window.clone(),
            picture,
            player: Some(player),
            timer: Some(timer),
            provider,
            assets,
            idle,
            layer_name,
            input_region_applied,
        });

        application.add_window(&window);
        window.present();
        log::info!(
            "pet: shown at ({}, {}) on the {} layer, {WINDOW_WIDTH}x{WINDOW_HEIGHT}",
            position_x,
            position_y,
            layer_name
        );
        Some(pet)
    }

    /// `--status` 里的桌宠状态摘要。
    pub fn describe(&self) -> String {
        format!(
            "pet: active layer={} idle={} assets={} input={}",
            self.layer_name,
            self.idle,
            self.assets.root.display(),
            if self.input_region_applied.get() {
                "hit-box"
            } else {
                "cropped"
            }
        )
    }
}

impl Drop for Pet {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        // 先让 Picture 放掉最后一帧纹理，再销毁窗口。
        self.picture
            .set_paintable(None::<&gtk4::gdk::MemoryTexture>);
        self.window.destroy();
        self.player.take();
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// 配置里的层名转成 layer-shell 层；非法值退回 overlay 并告警。
fn layer(name: &str) -> Layer {
    match name {
        "top" => Layer::Top,
        "overlay" => Layer::Overlay,
        other => {
            log::warn!("pet.layer = {other:?} is not \"overlay\" or \"top\", using \"overlay\"");
            Layer::Overlay
        }
    }
}

/// 默认位置：水平居中、底边上方留 [`BOTTOM_MARGIN`]，都不小于 0。
fn default_position(screen: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    let x = ((screen.0 - size.0) / 2).max(0);
    let y = (screen.1 - size.1 - BOTTOM_MARGIN).max(0);
    (x, y)
}

/// 把画布上的命中框按窗口宽度（462/640）缩放并四舍五入，返回 `(x, y, width, height)`。
pub fn scaled_hit_box() -> (i32, i32, i32, i32) {
    let scale = WINDOW_WIDTH as f64 / player::FRAME_WIDTH as f64;
    let x0 = (CANVAS_HIT_BOX.0 as f64 * scale).round() as i32;
    let y0 = (CANVAS_HIT_BOX.1 as f64 * scale).round() as i32;
    let x1 = (CANVAS_HIT_BOX.2 as f64 * scale).round() as i32;
    let y1 = (CANVAS_HIT_BOX.3 as f64 * scale).round() as i32;
    (x0, y0, x1 - x0, y1 - y0)
}

/// 窗口映射后设置输入区；Wayland FFI 不可行时退化为裁剪窗口到角色包围盒。
fn install_input_region(
    window: &gtk4::Window,
    crop_mode: Rc<Cell<bool>>,
    input_region_applied: Rc<Cell<bool>>,
) {
    let handled = Rc::new(Cell::new(false));
    window.connect_map(move |window| {
        if handled.replace(true) {
            return;
        }
        let (x, y, width, height) = scaled_hit_box();
        if set_input_region(window, x, y, width, height) {
            input_region_applied.set(true);
            log::info!(
                "pet: input region limited to the hit box ({x}, {y}, {width}x{height})"
            );
        } else {
            crop_mode.set(true);
            crop_window_to_hit_box(window, x, y, width, height);
            log::warn!(
                "pet: Wayland input region unavailable; cropping the window to the hit box {width}x{height}"
            );
        }
    });
}

#[cfg(feature = "blur-fallback")]
fn set_input_region(window: &gtk4::Window, x: i32, y: i32, width: i32, height: i32) -> bool {
    wayland_input::set_input_region(window, x, y, width, height)
}

#[cfg(not(feature = "blur-fallback"))]
fn set_input_region(_window: &gtk4::Window, _x: i32, _y: i32, _width: i32, _height: i32) -> bool {
    false
}

/// 退化裁剪：把窗口缩到命中框大小，位置补偿到角色原来的屏幕位置。
fn crop_window_to_hit_box(window: &gtk4::Window, x: i32, y: i32, width: i32, height: i32) {
    window.set_default_size(width, height);
    window.set_size_request(width, height);
    window.set_margin(Edge::Left, window.margin(Edge::Left) + x);
    window.set_margin(Edge::Top, window.margin(Edge::Top) + y);
}

/// 从完整 RGBA 帧里裁出画布命中框对应的像素块（退化裁剪模式使用）。
fn crop_frame(frame: &[u8]) -> Vec<u8> {
    let stride = player::FRAME_WIDTH as usize * 4;
    let mut cropped = Vec::with_capacity(HIT_BOX_WIDTH as usize * HIT_BOX_HEIGHT as usize * 4);
    for row in CANVAS_HIT_BOX.1 as usize..CANVAS_HIT_BOX.3 as usize {
        let start = row * stride + CANVAS_HIT_BOX.0 as usize * 4;
        let end = start + HIT_BOX_WIDTH as usize * 4;
        if let Some(slice) = frame.get(start..end) {
            cropped.extend_from_slice(slice);
        }
    }
    cropped
}

/// RGBA 字节转 GDK 纹理；调用方保证 `bytes` 长度够 `width * height * 4`。
fn rgba_texture(bytes: &[u8], width: i32, height: i32) -> gtk4::gdk::MemoryTexture {
    let data = glib::Bytes::from(bytes);
    gtk4::gdk::MemoryTexture::new(
        width,
        height,
        gtk4::gdk::MemoryFormat::R8g8b8a8,
        &data,
        width as usize * 4,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        crop_frame, default_position, layer, scaled_hit_box, CANVAS_HIT_BOX, HIT_BOX_HEIGHT,
        HIT_BOX_WIDTH, PET_STYLE, WINDOW_HEIGHT, WINDOW_WIDTH,
    };
    use gtk4::prelude::*;
    use gtk4_layer_shell::Layer;
    use std::time::Duration;

    #[test]
    fn hit_box_scales_to_the_462_window() {
        assert_eq!(scaled_hit_box(), (144, 36, 174, 206));
    }

    #[test]
    fn default_position_centers_horizontally_and_clears_the_bottom() {
        assert_eq!(
            default_position((1755, 1097), (WINDOW_WIDTH, WINDOW_HEIGHT)),
            (646, 773)
        );
        assert_eq!(
            default_position((100, 100), (WINDOW_WIDTH, WINDOW_HEIGHT)),
            (0, 0)
        );
    }

    #[test]
    fn only_the_two_documented_layers_are_accepted() {
        assert_eq!(layer("overlay"), Layer::Overlay);
        assert_eq!(layer("top"), Layer::Top);
        assert_eq!(layer("bottom"), Layer::Overlay);
    }

    #[test]
    fn the_window_stylesheet_is_transparent() {
        assert!(PET_STYLE.contains("window.dsh-pet-window"));
        assert!(PET_STYLE.contains("background-color: transparent"));
    }

    #[test]
    fn crop_frame_extracts_exactly_the_canvas_hit_box() {
        let mut frame = vec![0u8; 640 * 360 * 4];
        let set_pixel = |frame: &mut [u8], x: usize, y: usize, value: [u8; 4]| {
            let offset = (y * 640 + x) * 4;
            frame[offset..offset + 4].copy_from_slice(&value);
        };
        set_pixel(&mut frame, 200, 50, [1, 2, 3, 4]);
        set_pixel(&mut frame, 439, 334, [5, 6, 7, 8]);
        set_pixel(&mut frame, 199, 50, [9, 9, 9, 9]);
        let cropped = crop_frame(&frame);
        assert_eq!(
            cropped.len(),
            HIT_BOX_WIDTH as usize * HIT_BOX_HEIGHT as usize * 4
        );
        assert_eq!(&cropped[..4], &[1, 2, 3, 4]);
        let last = cropped.len() - 4;
        assert_eq!(&cropped[last..], &[5, 6, 7, 8]);
        assert!(!cropped.as_chunks::<4>().0.contains(&[9, 9, 9, 9]));
        assert_eq!((CANVAS_HIT_BOX.2 - CANVAS_HIT_BOX.0), HIT_BOX_WIDTH);
    }

    /// 真机验收（手动）：用真实 dsh-pet 素材启动桌宠，验证层、透明、动画帧变化与销毁。
    /// `DSH_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_playback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_playback() {
        crate::logging::init();
        let assets_dir = match std::env::var("DSH_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set DSH_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M9Test.Live")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let screen = screen();
            if covered_by_full_output_window(screen) {
                eprintln!(
                    "skipped: a window covers the whole output, the pet would be hidden behind it"
                );
                return;
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                live_pet_playback_body(&app, screen, &assets_dir);
            }));
            if let Err(payload) = outcome {
                if covered_by_full_output_window(screen) {
                    eprintln!(
                        "skipped: a window covers the whole output while the check was running"
                    );
                    return;
                }
                std::panic::resume_unwind(payload);
            }
        });
    }

    fn live_pet_playback_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let size = (WINDOW_WIDTH, WINDOW_HEIGHT);
        let position = default_position(screen, size);
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create the screenshot directory");

        let bare = shots.join("pet-desktop-bare.png");
        grab(position, size, &bare);

        let mut config = crate::config::Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let pet = super::Pet::try_start(app, &config, screen)
            .expect("the pet starts with the provided assets");

        // ① 合成器认得它：namespace、Overlay 层、键盘交互关着。
        let mut layer = None;
        wait_until("the compositor maps the pet layer", || {
            layer = niri_json("layers").as_array().and_then(|layers| {
                layers
                    .iter()
                    .find(|layer| layer["namespace"] == super::NAMESPACE)
                    .cloned()
            });
            layer.is_some()
        });
        let layer = layer.unwrap();
        assert_eq!(layer["keyboard_interactivity"], "None");
        assert_eq!(layer["layer"], "Overlay");
        assert_ne!(
            niri_json("focused-window")["app_id"],
            "org.dsh.Glance.M9Test.Live",
            "the pet never takes focus"
        );
        assert!(
            pet.input_region_applied.get(),
            "the Wayland input region is limited to the hit box"
        );

        // ② 等动画跑起来，隔一秒截两张图：帧必须在变。
        pump(Duration::from_secs(1));
        let first = shots.join("pet-playback-1s.png");
        grab(position, size, &first);
        pump(Duration::from_secs(1));
        let second = shots.join("pet-playback-2s.png");
        grab(position, size, &second);

        let (bare_pixels, width, height) = read_pixels(&bare);
        let (first_pixels, first_width, first_height) = read_pixels(&first);
        let (second_pixels, second_width, second_height) = read_pixels(&second);
        assert_eq!((first_width, first_height), (width, height));
        assert_eq!((second_width, second_height), (width, height));

        // 四角与边缘中点（都在角色命中框外）必须和窗口出现前逐像素一致：窗口层透明。
        let scale = width as f64 / f64::from(WINDOW_WIDTH);
        let sample = |logical_x: f64, logical_y: f64| -> (usize, usize) {
            (
                ((logical_x * scale) as usize).min(width - 1),
                ((logical_y * scale) as usize).min(height - 1),
            )
        };
        for (logical_x, logical_y) in [
            (2.0, 2.0),
            (459.0, 2.0),
            (2.0, 257.0),
            (459.0, 257.0),
            (2.0, 130.0),
            (459.0, 130.0),
            (231.0, 2.0),
            (231.0, 257.0),
        ] {
            let (x, y) = sample(logical_x, logical_y);
            assert_eq!(
                pixel_at(&first_pixels, width, x, y),
                pixel_at(&bare_pixels, width, x, y),
                "background at logical ({logical_x}, {logical_y}) stays transparent"
            );
        }

        // 至少有一块角色像素出现（与背景不同），且两帧之间在动。
        let visible = changed_pixels(&bare_pixels, &first_pixels);
        assert!(
            visible > 500,
            "the character is visible: only {visible} pixels differ from the bare desktop"
        );
        let animated = changed_pixels(&first_pixels, &second_pixels);
        assert!(
            animated > 100,
            "the animation is moving: only {animated} pixels changed between two frames"
        );

        // ③ 销毁后 layer 消失，且没有 WebKit 进程。
        drop(pet);
        wait_until("the pet layer disappears", || {
            !niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .any(|layer| layer["namespace"] == super::NAMESPACE)
            })
        });
        pump(Duration::from_millis(300));
        let webkit = crate::test_ui::webkit_processes();
        assert!(
            webkit.is_empty(),
            "the pet never starts WebKit helper processes: {webkit:?}"
        );
    }

    fn niri_available() -> bool {
        std::process::Command::new("niri")
            .args(["msg", "--json", "outputs"])
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn grim_available() -> bool {
        // grim 没有 --version，`-h` 打印用法并以 0 退出。
        std::process::Command::new("grim")
            .arg("-h")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn niri_json(query: &str) -> serde_json::Value {
        let output = std::process::Command::new("niri")
            .args(["msg", "--json", query])
            .output()
            .expect("this check needs niri");
        serde_json::from_slice(&output.stdout).expect("niri answers in JSON")
    }

    fn screen() -> (i32, i32) {
        let outputs = niri_json("outputs");
        let (_, first) = outputs
            .as_object()
            .expect("outputs")
            .into_iter()
            .next()
            .expect("an output");
        let logical = &first["logical"];
        (
            logical["width"].as_i64().unwrap() as i32,
            logical["height"].as_i64().unwrap() as i32,
        )
    }

    fn covered_by_full_output_window(screen: (i32, i32)) -> bool {
        let active = niri_json("workspaces").as_array().and_then(|spaces| {
            spaces
                .iter()
                .find(|space| space["is_active"].as_bool() == Some(true))
                .and_then(|space| space["id"].as_i64())
        });
        let whole: Vec<serde_json::Value> = vec![screen.0.into(), screen.1.into()];
        niri_json("windows").as_array().is_some_and(|windows| {
            windows.iter().any(|window| {
                window["workspace_id"].as_i64() == active
                    && window["layout"]["window_size"].as_array() == Some(&whole)
            })
        })
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let started = std::time::Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("ok: {what}");
    }

    fn pump(duration: Duration) {
        let context = glib::MainContext::default();
        let started = std::time::Instant::now();
        while started.elapsed() < duration {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn grab(at: (i32, i32), size: (i32, i32), path: &std::path::Path) {
        let geometry = format!("{},{} {}x{}", at.0, at.1, size.0, size.1);
        let status = std::process::Command::new("grim")
            .args(["-g", &geometry])
            .arg(path)
            .status();
        eprintln!("screenshot: {} ({geometry})", path.display());
        assert!(
            status.is_ok_and(|status| status.success()),
            "grim failed to capture {geometry}"
        );
    }

    /// 读回截图：每像素 3 字节 RGB。`gdk::Texture::download` 给出的是 BGRA（见
    /// `widget` 模块的 `screenshots_read_back_as_red_green_blue`），这里换回 RGB。
    fn read_pixels(shot: &std::path::Path) -> (Vec<u8>, usize, usize) {
        let texture = gtk4::gdk::Texture::from_filename(shot).expect("read the screenshot back");
        let width = texture.width() as usize;
        let height = texture.height() as usize;
        let mut bgra = vec![0u8; width * 4 * height];
        texture.download(&mut bgra, width * 4);
        let pixels = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect();
        (pixels, width, height)
    }

    fn pixel_at(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
        let offset = (y * width + x) * 3;
        [pixels[offset], pixels[offset + 1], pixels[offset + 2]]
    }

    /// 两张截图里任意通道差超过 8 的像素数（忽略截图压缩/量化噪声）。
    fn changed_pixels(left: &[u8], right: &[u8]) -> usize {
        left.as_chunks::<3>()
            .0
            .iter()
            .zip(right.as_chunks::<3>().0.iter())
            .filter(|(a, b)| (0..3).any(|channel| a[channel].abs_diff(b[channel]) > 8))
            .count()
    }
}
