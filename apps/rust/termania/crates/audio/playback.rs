//! 播放流（计划 §3.7 / M1）：cpal 输出，回调线程为时钟权威。
//! 回调内：从预解码 buffer 拷贝 → 饱和 → 写设备格式 → `AudioClock::add_frames`。
//! 零分配、零锁、无 syscall（除 cpal 自身与 vDSO 的 clock_gettime）。

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::clock::AudioClock;
use super::decode::DecodedAudio;

/// 播放会话：持有 cpal 流防止 drop；暴露时钟与 xrun 计数。
pub struct Playback {
    pub clock: Arc<AudioClock>,
    pub xruns: Arc<AtomicU64>,
    _stream: cpal::Stream,
}
impl Playback {
    /// 查询默认输出设备采样率（解码目标）。
    pub fn device_sample_rate() -> Result<u32> {
        let device = default_device()?;
        let cfg = device
            .default_output_config()
            .context("获取默认输出配置失败")?;
        Ok(cfg.sample_rate().0)
    }

    /// 以 `audio`（已重采样到设备采样率）启动播放。
    pub fn start(audio: Arc<DecodedAudio>, volume: f32) -> Result<Self> {
        let device = default_device()?;
        let out_cfg = device
            .default_output_config()
            .context("获取默认输出配置失败")?;
        let sample_format = out_cfg.sample_format();
        let stream_cfg: cpal::StreamConfig = out_cfg.into();

        if audio.sample_rate != stream_cfg.sample_rate.0 {
            anyhow::bail!(
                "音频采样率 {} 与设备 {} 不一致（应先重采样）",
                audio.sample_rate,
                stream_cfg.sample_rate.0
            );
        }
        if audio.channels != stream_cfg.channels as u16 {
            anyhow::bail!(
                "音频声道 {} 与设备 {} 不一致（应先规整为立体声）",
                audio.channels,
                stream_cfg.channels
            );
        }

        let clock = Arc::new(AudioClock::new(stream_cfg.sample_rate.0));
        let xruns = Arc::new(AtomicU64::new(0));
        let pos = Arc::new(AtomicUsize::new(0)); // 回调独占写

        let err_fn = {
            let xruns = Arc::clone(&xruns);
            move |err| {
                xruns.fetch_add(1, Ordering::Relaxed);
                tracing::error!("音频流错误（xrun）: {err}");
            }
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => build_stream::<f32>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
            )?,
            cpal::SampleFormat::I16 => build_stream::<i16>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
            )?,
            cpal::SampleFormat::U16 => build_stream::<u16>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
            )?,
            other => anyhow::bail!("不支持的设备采样格式: {other}"),
        };
        stream.play().context("启动音频流失败")?;
        tracing::info!(
            rate = stream_cfg.sample_rate.0,
            channels = stream_cfg.channels,
            format = ?sample_format,
            "音频流已启动"
        );
        Ok(Self {
            clock,
            xruns,
            _stream: stream,
        })
    }

    /// 带 hitsound 混音启动：`mixer` 由回调线程独占（voice 池 + 触发队列）。
    pub fn start_with_mixer(
        audio: Arc<DecodedAudio>,
        volume: f32,
        mixer: Arc<std::sync::Mutex<super::mixer::Mixer>>,
    ) -> Result<Self> {
        let device = default_device()?;
        let out_cfg = device
            .default_output_config()
            .context("获取默认输出配置失败")?;
        let sample_format = out_cfg.sample_format();
        let stream_cfg: cpal::StreamConfig = out_cfg.into();

        if audio.sample_rate != stream_cfg.sample_rate.0 {
            anyhow::bail!(
                "音频采样率 {} 与设备 {} 不一致（应先重采样）",
                audio.sample_rate,
                stream_cfg.sample_rate.0
            );
        }
        if audio.channels != stream_cfg.channels as u16 {
            anyhow::bail!(
                "音频声道 {} 与设备 {} 不一致（应先规整为立体声）",
                audio.channels,
                stream_cfg.channels
            );
        }

        let clock = Arc::new(AudioClock::new(stream_cfg.sample_rate.0));
        let xruns = Arc::new(AtomicU64::new(0));
        let pos = Arc::new(AtomicUsize::new(0)); // 回调独占写

        let err_fn = {
            let xruns = Arc::clone(&xruns);
            move |err| {
                xruns.fetch_add(1, Ordering::Relaxed);
                tracing::error!("音频流错误（xrun）: {err}");
            }
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => build_stream_mixed::<f32>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
                mixer,
            )?,
            cpal::SampleFormat::I16 => build_stream_mixed::<i16>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
                mixer,
            )?,
            cpal::SampleFormat::U16 => build_stream_mixed::<u16>(
                &device,
                &stream_cfg,
                audio,
                volume,
                pos,
                clock.clone(),
                err_fn,
                mixer,
            )?,
            other => anyhow::bail!("不支持的设备采样格式: {other}"),
        };
        stream.play().context("启动音频流失败")?;
        tracing::info!(
            rate = stream_cfg.sample_rate.0,
            channels = stream_cfg.channels,
            format = ?sample_format,
            "音频流已启动（含 hitsound 混音）"
        );
        Ok(Self {
            clock,
            xruns,
            _stream: stream,
        })
    }

    /// 暂停（Esc 暂停用；M4 接入 UI）。
    /// 注意：pause/resume 与音频回调并发访问快照（refresh_snapshot 与 publish 同时写
    /// snapshot_a/b）——reader 自愈（REVIEW P1-7：读到发布中间态时以墙钟比较取新者），
    /// 且暂停期间回调不再发布新快照，因此不会产生错误插值；原子访问即足够，无需锁。
    pub fn pause(&self) -> Result<()> {
        self._stream.pause().context("暂停音频流失败")?;
        self.clock.refresh_snapshot();
        Ok(())
    }

    /// 恢复；重刷映射快照避免插值跳变（计划 §2.2）。
    pub fn resume(&self) -> Result<()> {
        self._stream.play().context("恢复音频流失败")?;
        self.clock.refresh_snapshot();
        Ok(())
    }
}

fn default_device() -> Result<cpal::Device> {
    let host = cpal::default_host();
    host.default_output_device()
        .ok_or_else(|| anyhow::anyhow!("无默认音频输出设备（ALSA）。若环境无声卡，可用 `clock-test --no-audio` 仅验证解码与时钟推进"))
}

/// 纯音乐回调（无 hitsound）。
#[allow(clippy::too_many_arguments)]
fn build_stream<T>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    audio: Arc<DecodedAudio>,
    volume: f32,
    pos: Arc<AtomicUsize>,
    clock: Arc<AudioClock>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = cfg.channels as usize;
    let stream = device
        .build_output_stream(
            cfg,
            move |data: &mut [T], _| {
                let frames = data.len() / channels;
                let start = pos.load(Ordering::Relaxed);
                let avail = audio.samples.len();
                for f in 0..frames {
                    for c in 0..channels {
                        let idx = (start + f) * channels + c;
                        let sample = if idx < avail {
                            audio.samples[idx] * volume
                        } else {
                            0.0 // 曲终静音
                        };
                        // 饱和到 [-1, 1]（计划 §3.7）
                        let clamped = sample.clamp(-1.0, 1.0);
                        data[f * channels + c] = T::from_sample(clamped);
                    }
                }
                let written = start.saturating_add(frames);
                pos.store(written, Ordering::Relaxed);
                clock.add_frames(frames as u32);
            },
            err_fn,
            None,
        )
        .context("创建输出流失败")?;
    Ok(stream)
}

/// 带 hitsound 混音的回调：音乐写入预分配 f32 缓冲 → `Mixer::mix` 加法混音
/// → 饱和 → 转换写设备。回调内零分配（`frame_buf` 首次分配后复用）。
/// `mixer` 用 Mutex 保护：回调持锁时间极短（无锁 SPSC pop + 加法），
/// 主线程只读统计原子量，不会与回调争锁——锁仅为「回调可重建」兜底。
#[allow(clippy::too_many_arguments)]
fn build_stream_mixed<T>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    audio: Arc<DecodedAudio>,
    volume: f32,
    pos: Arc<AtomicUsize>,
    clock: Arc<AudioClock>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
    mixer: Arc<std::sync::Mutex<super::mixer::Mixer>>,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = cfg.channels as usize;
    // 预分配帧缓冲（回调内零分配：闭包外一次性分配，运行期复用）
    let mut frame_buf = vec![0.0f32; 8192 * 2];
    let stream = device
        .build_output_stream(
            cfg,
            move |data: &mut [T], _| {
                let frames = data.len() / channels;
                let start = pos.load(Ordering::Relaxed);
                let avail = audio.samples.len();
                if frame_buf.len() < frames * channels {
                    frame_buf.resize(frames * channels, 0.0); // 超大 buffer 兜底（罕见）
                }
                let buf = &mut frame_buf[..frames * channels];
                for f in 0..frames {
                    for c in 0..channels {
                        let idx = (start + f) * channels + c;
                        buf[f * channels + c] = if idx < avail {
                            audio.samples[idx] * volume
                        } else {
                            0.0 // 曲终静音
                        };
                    }
                }
                if let Ok(mut m) = mixer.lock() {
                    m.mix(buf, frames);
                }
                for f in 0..frames {
                    for c in 0..channels {
                        data[f * channels + c] = T::from_sample(buf[f * channels + c]);
                    }
                }
                let written = start.saturating_add(frames);
                pos.store(written, Ordering::Relaxed);
                clock.add_frames(frames as u32);
            },
            err_fn,
            None,
        )
        .context("创建输出流失败")?;
    Ok(stream)
}
