//! VP9-alpha WebM 播放内核。
//!
//! 管线（程序化构建，不用 `parse_launch` 拼字符串，动画名里可能有中文与标点）：
//! `filesrc → matroskademux → capsfilter(video/x-vp9, codec-alpha=true, alignment=super-frame)
//!  → vp9alphadecodebin → videoconvert → capsfilter(video/x-raw, format=RGBA) → appsink`。
//!
//! 普通 `vp9dec` / `avdec_vp9` 会丢掉 alpha（背景不透明黑），必须走 gst-plugins-bad 的
//! `codecalpha` 插件；`alignment=super-frame` 是它协商 caps 的前提。

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 素材画布宽度（dsh-pet 的 640×360）。
pub const FRAME_WIDTH: i32 = 640;
/// 素材画布高度。
pub const FRAME_HEIGHT: i32 = 360;
/// 一帧 RGBA 的字节数。
pub const FRAME_SIZE: usize = (FRAME_WIDTH as usize) * (FRAME_HEIGHT as usize) * 4;

/// 素材透明区残留 alpha=1/255；低于该阈值的 alpha 直接清零，避免亮背景被轻微暗化。
const ALPHA_CUTOFF: u8 = 8;

/// 把 RGBA 帧里 `alpha < 8` 的像素清零（只需改 alpha 字节）。
pub fn fix_alpha(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        if pixel[3] < ALPHA_CUTOFF {
            pixel[3] = 0;
        }
    }
}

/// matroskademux 与 vp9alphadecodebin 之间必须协商的 caps。
pub fn vp9_alpha_caps() -> gst::Caps {
    gst::Caps::builder("video/x-vp9")
        .field("codec-alpha", true)
        .field("alignment", "super-frame")
        .build()
}

/// videoconvert 之后的 RGBA 输出 caps。
pub fn rgba_caps() -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .build()
}

/// 播放结束模式：循环（EOS 后 seek 回起点）或播一遍（EOS 置 ended 并保留末帧）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndMode {
    Loop,
    Once,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EosAction {
    Seek,
    Stop,
}

/// 播放器线程与主线程共享的控制状态（纯逻辑，可单测）。
#[derive(Debug)]
struct PlayerControl {
    /// 0 = Loop，1 = Once。
    end_mode: AtomicU8,
    ended: AtomicBool,
    paused: AtomicBool,
    ready: AtomicBool,
}

impl PlayerControl {
    fn new(mode: EndMode) -> Self {
        Self {
            end_mode: AtomicU8::new(Self::encode(mode)),
            ended: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            ready: AtomicBool::new(false),
        }
    }

    fn encode(mode: EndMode) -> u8 {
        match mode {
            EndMode::Loop => 0,
            EndMode::Once => 1,
        }
    }

    fn end_mode(&self) -> EndMode {
        match self.end_mode.load(Ordering::Acquire) {
            1 => EndMode::Once,
            _ => EndMode::Loop,
        }
    }

    fn set_end_mode(&self, mode: EndMode) {
        self.end_mode.store(Self::encode(mode), Ordering::Release);
    }

    /// 流线程收到 EOS 时调用：Loop 返回 Seek（异步 seek 回起点），Once 置 ended 并停止。
    fn on_eos(&self) -> EosAction {
        match self.end_mode() {
            EndMode::Loop => EosAction::Seek,
            EndMode::Once => {
                self.ended.store(true, Ordering::Release);
                EosAction::Stop
            }
        }
    }

    fn take_ended(&self) -> bool {
        self.ended.swap(false, Ordering::AcqRel)
    }

    fn set_paused_flag(&self, paused: bool) -> bool {
        self.paused.swap(paused, Ordering::AcqRel) != paused
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
    }

    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

/// 一个正在播放的动画；`Drop` 时把管线置回 Null 并停掉所有流线程。
pub struct PetPlayer {
    pipeline: gst::Pipeline,
    latest: Arc<Mutex<Option<Vec<u8>>>>,
    control: Arc<PlayerControl>,
}

impl PetPlayer {
    /// 启动一个动画文件并按 `end_mode` 播放；失败时返回带原因的中文错误。
    pub fn play(path: &Path, end_mode: EndMode) -> Result<Self, String> {
        gst::init().map_err(|error| format!("GStreamer 初始化失败：{error}"))?;
        let location = path
            .to_str()
            .ok_or_else(|| format!("动画路径不是合法的 UTF-8：{}", path.display()))?;
        if !path.is_file() {
            return Err(format!("动画文件不存在：{}", path.display()));
        }

        let filesrc = element("filesrc")?;
        filesrc.set_property("location", location);
        let demux = element("matroskademux")?;
        let vp9_filter = element("capsfilter")?;
        vp9_filter.set_property("caps", vp9_alpha_caps());
        let decoder = gst::ElementFactory::make("vp9alphadecodebin")
            .build()
            .map_err(|error| {
                format!(
                    "缺少 VP9 透明通道解码器 vp9alphadecodebin（需要 gst-plugins-bad 的 codecalpha 插件）：{error}"
                )
            })?;
        let convert = element("videoconvert")?;
        let raw_filter = element("capsfilter")?;
        raw_filter.set_property("caps", rgba_caps());
        let appsink_element = element("appsink")?;
        appsink_element.set_property("sync", true);
        appsink_element.set_property("max-buffers", 2u32);
        appsink_element.set_property("drop", true);

        let pipeline = gst::Pipeline::new();
        let elements = [
            &filesrc,
            &demux,
            &vp9_filter,
            &decoder,
            &convert,
            &raw_filter,
            &appsink_element,
        ];
        pipeline
            .add_many(elements)
            .map_err(|error| format!("无法把元素加入播放管线：{error}"))?;
        filesrc
            .link(&demux)
            .map_err(|error| format!("无法连接 filesrc 与 matroskademux：{error}"))?;
        // matroskademux 的视频源 pad 是 Sometimes 类型，启动流之后才出现；在 NULL 状态无法
        // 直接 link，必须等 pad-added 再接到 capsfilter。其余元素都是静态 pad。
        let vp9_sink = vp9_filter
            .static_pad("sink")
            .ok_or_else(|| "capsfilter 没有 sink pad".to_owned())?;
        demux.connect_pad_added(move |_demux, pad| {
            if !pad.name().starts_with("video_") || vp9_sink.is_linked() {
                return;
            }
            if let Err(error) = pad.link(&vp9_sink) {
                log::warn!("pet: cannot link the demuxed video pad: {error}");
            }
        });
        gst::Element::link_many([
            &vp9_filter,
            &decoder,
            &convert,
            &raw_filter,
            &appsink_element,
        ])
        .map_err(|error| format!("无法连接播放管线：{error}"))?;

        let appsink = appsink_element
            .clone()
            .downcast::<gst_app::AppSink>()
            .map_err(|_| "appsink 元素类型不符合预期".to_owned())?;

        let latest = Arc::new(Mutex::new(None::<Vec<u8>>));
        let warned = Arc::new(AtomicBool::new(false));
        let control = Arc::new(PlayerControl::new(end_mode));
        let sample_latest = Arc::clone(&latest);
        let sample_warned = Arc::clone(&warned);
        let sample_control = Arc::clone(&control);
        let eos_control = Arc::clone(&control);
        let weak_pipeline = pipeline.downgrade();
        appsink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let Ok(sample) = sink.pull_sample() else {
                        return Ok(gst::FlowSuccess::Ok);
                    };
                    let caps = sample.caps();
                    let dimensions = caps.and_then(|caps| {
                        let structure = caps.structure(0)?;
                        Some((
                            structure.get::<i32>("width").ok()?,
                            structure.get::<i32>("height").ok()?,
                        ))
                    });
                    if dimensions != Some((FRAME_WIDTH, FRAME_HEIGHT)) {
                        if !sample_warned.swap(true, Ordering::Relaxed) {
                            log::warn!(
                                "pet: ignoring a frame with unexpected size {:?} (expected {}x{})",
                                dimensions,
                                FRAME_WIDTH,
                                FRAME_HEIGHT
                            );
                        }
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let Some(buffer) = sample.buffer() else {
                        return Ok(gst::FlowSuccess::Ok);
                    };
                    let Ok(mapped) = buffer.map_readable() else {
                        if !sample_warned.swap(true, Ordering::Relaxed) {
                            log::warn!("pet: cannot map the decoded buffer readably");
                        }
                        return Ok(gst::FlowSuccess::Ok);
                    };
                    if mapped.len() != FRAME_SIZE {
                        if !sample_warned.swap(true, Ordering::Relaxed) {
                            log::warn!(
                                "pet: ignoring a frame with {} bytes (expected {FRAME_SIZE})",
                                mapped.len()
                            );
                        }
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let mut bytes = mapped.to_vec();
                    fix_alpha(&mut bytes);
                    if let Ok(mut slot) = sample_latest.lock() {
                        // 只保留最新一帧；主线程来不及取就覆盖旧帧，不阻塞流线程。
                        *slot = Some(bytes);
                    }
                    sample_control.mark_ready();
                    Ok(gst::FlowSuccess::Ok)
                })
                .eos(move |_sink| {
                    if let EosAction::Seek = eos_control.on_eos() {
                        // 在 appsink 的流线程里直接 FLUSH seek 会和当前线程互等；交给元素的异步队列。
                        if let Some(pipeline) = weak_pipeline.upgrade() {
                            pipeline.call_async(|pipeline| {
                                if let Err(error) = pipeline.seek_simple(
                                    gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                                    gst::ClockTime::ZERO,
                                ) {
                                    log::warn!("pet: could not loop the animation: {error}");
                                }
                            });
                        }
                    }
                })
                .build(),
        );

        pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| format!("无法启动播放管线：{error:?}"))?;

        Ok(Self {
            pipeline,
            latest,
            control,
        })
    }

    /// 修改结束模式（`stopLoopingFront` 用：当前循环段播完即停）。
    pub fn set_end_mode(&self, mode: EndMode) {
        self.control.set_end_mode(mode);
    }

    /// 消费 Once 模式的 ended 标志。
    pub fn take_ended(&self) -> bool {
        self.control.take_ended()
    }

    /// 冻结暂停 / 解冻恢复。
    pub fn set_paused(&self, paused: bool) {
        if !self.control.set_paused_flag(paused) {
            return;
        }
        let state = if paused {
            gst::State::Paused
        } else {
            gst::State::Playing
        };
        if let Err(error) = self.pipeline.set_state(state) {
            log::warn!("pet: could not change playback state to {state:?}: {error}");
        }
    }

    /// 当前是否暂停。
    pub fn is_paused(&self) -> bool {
        self.control.is_paused()
    }

    /// 首帧是否已解码出来（换源后由实例调用 `on_front_ready`）。
    pub fn frame_ready(&self) -> bool {
        self.control.is_ready()
    }

    /// 素材时长（秒）；拿不到时返回 `None`。
    pub fn duration_secs(&self) -> Option<f64> {
        self.pipeline
            .query_duration::<gst::ClockTime>()
            .map(|time| time.seconds_f64())
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
    }

    /// 当前播放位置（秒）；拿不到时返回 `None`，由调用方墙钟兜底。
    pub fn position_secs(&self) -> Option<f64> {
        self.pipeline
            .query_position::<gst::ClockTime>()
            .map(|time| time.seconds_f64())
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
    }

    /// 取走主线程尚未来得及显示的最新一帧；没有新帧时返回 `None`。
    pub fn latest_frame(&self) -> Option<Vec<u8>> {
        self.latest.lock().ok().and_then(|mut slot| slot.take())
    }

    /// 与 UI 定时器共享的帧槽；定时器自己取帧，不必攥住整个播放器。
    pub fn frame_slot(&self) -> Arc<Mutex<Option<Vec<u8>>>> {
        Arc::clone(&self.latest)
    }
}

impl Drop for PetPlayer {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

fn element(name: &str) -> Result<gst::Element, String> {
    gst::ElementFactory::make(name).build().map_err(|error| {
        format!(
            "无法创建 GStreamer 元素 {name}：{error}（请确认已安装 gstreamer 以及 gst-plugins-base/good/bad）"
        )
    })
}

/// 点击音效（dsh-pet 素材包自带 `sound/click-duck.wav`）。
const CLICK_SOUND_REL: &str = "sound/click-duck.wav";
/// 连点节流：100ms 内只响一次，避免连点变成噪音。
const CLICK_SOUND_THROTTLE: Duration = Duration::from_millis(100);
/// 点击音效音量（与 dsh-pet 一致）。
const CLICK_SOUND_VOLUME: f64 = 0.5;
/// 音效很短，超时兜底释放管线。
const CLICK_SOUND_MAX_WAIT: Duration = Duration::from_secs(3);

/// 全局节流时间戳：多实例同时点击也只响一次。
static LAST_CLICK_SOUND: Mutex<Option<Instant>> = Mutex::new(None);

/// 点击音效素材路径：用户覆盖优先，其次素材包内。
pub fn click_sound_path(roots: &bot_glance_core::pet::PetRoots) -> Option<std::path::PathBuf> {
    [
        roots.user_root.join(CLICK_SOUND_REL),
        roots.package_root.join(CLICK_SOUND_REL),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// 节流判定（纯函数，便于单测）。
pub fn click_sound_allowed(enabled: bool, last: Option<Instant>, now: Instant) -> bool {
    enabled && last.is_none_or(|prev| now.saturating_duration_since(prev) >= CLICK_SOUND_THROTTLE)
}

/// 播放一次点击音效；开关关闭、节流中、素材缺失或播放失败都静默。
pub fn play_click_sound(enabled: bool, roots: &bot_glance_core::pet::PetRoots) {
    if !enabled {
        return;
    }
    let now = Instant::now();
    {
        let Ok(mut last) = LAST_CLICK_SOUND.lock() else {
            return;
        };
        if !click_sound_allowed(enabled, *last, now) {
            return;
        }
        *last = Some(now);
    }
    let Some(path) = click_sound_path(roots) else {
        return;
    };
    let Ok(uri) = gst::glib::filename_to_uri(&path, None) else {
        return;
    };
    let Ok(playbin) = gst::ElementFactory::make("playbin").build() else {
        return;
    };
    playbin.set_property("uri", uri.as_str());
    playbin.set_property("volume", CLICK_SOUND_VOLUME);
    if playbin.set_state(gst::State::Playing).is_err() {
        return;
    }
    // 在后台线程等播完再释放管线，避免阻塞 GTK 主线程。
    std::thread::spawn(move || {
        let Some(bus) = playbin.bus() else {
            let _ = playbin.set_state(gst::State::Null);
            return;
        };
        let deadline = Instant::now() + CLICK_SOUND_MAX_WAIT;
        while Instant::now() < deadline {
            let message = bus.timed_pop_filtered(
                gst::ClockTime::from_mseconds(100),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            );
            match message.as_ref().map(|message| message.view()) {
                Some(gst::MessageView::Eos(_)) | Some(gst::MessageView::Error(_)) => break,
                _ => {}
            }
        }
        let _ = playbin.set_state(gst::State::Null);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        click_sound_allowed, click_sound_path, fix_alpha, rgba_caps, vp9_alpha_caps, FRAME_HEIGHT,
        FRAME_SIZE, FRAME_WIDTH,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn click_sound_path_prefers_user_override_and_requires_the_asset() {
        let base = std::env::temp_dir().join(format!(
            "bot-glance-click-sound-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ));
        let package = base.join("package");
        let user = base.join("user");
        let roots = bot_glance_core::pet::PetRoots {
            package_root: package.clone(),
            user_root: user.clone(),
        };
        assert_eq!(click_sound_path(&roots), None);

        let package_sound = package.join("sound/click-duck.wav");
        std::fs::create_dir_all(package_sound.parent().unwrap()).expect("create package sound dir");
        std::fs::write(&package_sound, b"wav").expect("write package sound");
        assert_eq!(click_sound_path(&roots), Some(package_sound.clone()));

        let user_sound = user.join("sound/click-duck.wav");
        std::fs::create_dir_all(user_sound.parent().unwrap()).expect("create user sound dir");
        std::fs::write(&user_sound, b"wav").expect("write user sound");
        assert_eq!(click_sound_path(&roots), Some(user_sound));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn click_sound_throttles_repeated_clicks_and_respects_the_switch() {
        let now = Instant::now();
        assert!(click_sound_allowed(true, None, now));
        assert!(!click_sound_allowed(
            true,
            Some(now - Duration::from_millis(50)),
            now
        ));
        assert!(click_sound_allowed(
            true,
            Some(now - Duration::from_millis(100)),
            now
        ));
        assert!(!click_sound_allowed(false, None, now));
    }

    #[test]
    fn frame_constants_match_the_640x360_canvas() {
        assert_eq!((FRAME_WIDTH, FRAME_HEIGHT), (640, 360));
        assert_eq!(FRAME_SIZE, 640 * 360 * 4);
    }

    #[test]
    fn low_alpha_pixels_are_cleared_but_visible_ones_are_kept() {
        let mut bytes = vec![
            10, 20, 30, 0, // alpha 0
            10, 20, 30, 1, // 素材背景的残留
            10, 20, 30, 7, // 阈值以下
            10, 20, 30, 8, // 阈值（保留）
            10, 20, 30, 255, // 角色本体
        ];
        fix_alpha(&mut bytes);
        assert_eq!(
            bytes,
            vec![10, 20, 30, 0, 10, 20, 30, 0, 10, 20, 30, 0, 10, 20, 30, 8, 10, 20, 30, 255,]
        );
    }

    #[test]
    fn player_control_handles_loop_once_ended_pause_and_ready() {
        let control = super::PlayerControl::new(super::EndMode::Loop);
        assert_eq!(control.end_mode(), super::EndMode::Loop);
        assert_eq!(control.on_eos(), super::EosAction::Seek);
        assert!(!control.take_ended());
        control.set_end_mode(super::EndMode::Once);
        assert_eq!(control.on_eos(), super::EosAction::Stop);
        assert!(control.take_ended());
        assert!(!control.take_ended());
        control.set_end_mode(super::EndMode::Loop);
        assert_eq!(control.on_eos(), super::EosAction::Seek);
        assert!(!control.take_ended());
        assert!(!control.is_paused());
        assert!(control.set_paused_flag(true));
        assert!(control.is_paused());
        assert!(!control.set_paused_flag(true));
        assert!(control.set_paused_flag(false));
        assert!(!control.is_paused());
        assert!(!control.is_ready());
        control.mark_ready();
        assert!(control.is_ready());
    }

    #[test]
    fn public_player_methods_wire_control_and_pipeline_state() {
        use gstreamer as gst;
        use gstreamer::prelude::*;
        gstreamer::init().expect("GStreamer initializes");
        let pipeline = gst::Pipeline::new();
        let src = gst::ElementFactory::make("fakesrc")
            .build()
            .expect("fakesrc exists");
        let sink = gst::ElementFactory::make("fakesink")
            .build()
            .expect("fakesink exists");
        pipeline.add_many([&src, &sink]).expect("add elements");
        gst::Element::link_many([&src, &sink]).expect("link elements");
        pipeline
            .set_state(gst::State::Playing)
            .expect("start fakesrc pipeline");
        let player = super::PetPlayer {
            pipeline,
            latest: std::sync::Arc::new(std::sync::Mutex::new(None)),
            control: std::sync::Arc::new(super::PlayerControl::new(super::EndMode::Loop)),
        };

        // set_end_mode / take_ended 公开接线
        assert_eq!(player.control.end_mode(), super::EndMode::Loop);
        player.set_end_mode(super::EndMode::Once);
        assert_eq!(player.control.on_eos(), super::EosAction::Stop);
        assert!(player.take_ended());
        assert!(!player.take_ended());
        player.set_end_mode(super::EndMode::Loop);
        assert_eq!(player.control.on_eos(), super::EosAction::Seek);
        assert!(!player.take_ended());

        // set_paused / is_paused 公开接线
        assert!(!player.is_paused());
        player.set_paused(true);
        assert!(player.is_paused());
        player.set_paused(false);
        assert!(!player.is_paused());

        // 首帧标记与帧槽公开接线
        assert!(!player.frame_ready());
        player.control.mark_ready();
        assert!(player.frame_ready());
        assert_eq!(player.latest_frame(), None);
        let slot = player.frame_slot();
        *slot.lock().unwrap() = Some(vec![1, 2, 3]);
        assert_eq!(player.latest_frame(), Some(vec![1, 2, 3]));

        // 不存在的文件在启动前返回错误
        assert!(super::PetPlayer::play(
            std::path::Path::new("/nonexistent/bot-glance-pet.webm"),
            super::EndMode::Once
        )
        .is_err());
    }

    #[test]
    fn caps_carry_the_alpha_and_rgba_contract() {
        gstreamer::init().expect("GStreamer initializes");
        let vp9 = vp9_alpha_caps().to_string();
        assert!(vp9.contains("video/x-vp9"), "{vp9}");
        assert!(vp9.contains("codec-alpha=(boolean)true"), "{vp9}");
        assert!(vp9.contains("alignment=(string)super-frame"), "{vp9}");
        let rgba = rgba_caps().to_string();
        assert!(rgba.contains("video/x-raw"), "{rgba}");
        assert!(rgba.contains("format=(string)RGBA"), "{rgba}");
    }
}
