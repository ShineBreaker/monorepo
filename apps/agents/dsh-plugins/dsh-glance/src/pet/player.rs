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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// 一个正在循环播放的动画；`Drop` 时把管线置回 Null 并停掉所有流线程。
pub struct PetPlayer {
    pipeline: gst::Pipeline,
    latest: Arc<Mutex<Option<Vec<u8>>>>,
}

impl PetPlayer {
    /// 启动一个动画文件并循环播放；失败时返回带原因的中文错误。
    pub fn play(path: &Path) -> Result<Self, String> {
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
        let sample_latest = Arc::clone(&latest);
        let sample_warned = Arc::clone(&warned);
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
                    Ok(gst::FlowSuccess::Ok)
                })
                .eos(move |_sink| {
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
                })
                .build(),
        );

        pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| format!("无法启动播放管线：{error:?}"))?;

        Ok(Self { pipeline, latest })
    }

    /// 取走主线程尚未来得及显示的最新一帧；没有新帧时返回 `None`。
    pub fn latest_frame(&self) -> Option<Vec<u8>> {
        self.latest.lock().ok().and_then(|mut slot| slot.take())
    }

    /// 与 UI 定时器共享的帧槽；定时器自己取帧，不必攥住整个播放器。
    pub(crate) fn frame_slot(&self) -> Arc<Mutex<Option<Vec<u8>>>> {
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

#[cfg(test)]
mod tests {
    use super::{fix_alpha, rgba_caps, vp9_alpha_caps, FRAME_HEIGHT, FRAME_SIZE, FRAME_WIDTH};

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
