//! 整曲解码（计划 §3.7 decode.rs）：symphonia → 交错 f32 立体声 + rubato 重采样。
//! 回调内禁止解码/重采样/分配；加载期一次完成。

use std::path::Path;

use anyhow::{bail, Context, Result};
use symphonia::core::audio::Signal;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// 解码结果：交错立体声 f32 PCM，已重采样到目标采样率。
#[derive(Debug, Clone)]
pub struct DecodedAudio {
    /// 交错 samples（channels 声道交织）
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl DecodedAudio {
    pub fn duration_ms(&self) -> f64 {
        self.samples.len() as f64 / self.channels as f64 / self.sample_rate as f64 * 1000.0
    }
}

/// 解码 mp3/ogg/flac/wav 整曲；若源采样率 ≠ target_rate 用 rubato 重采样。
// interleave 写入按帧×声道双重索引，迭代器形式可读性更差，允许该 lint。
#[allow(clippy::needless_range_loop)]
pub fn decode_file(path: &Path, target_rate: u32) -> Result<DecodedAudio> {
    let file =
        std::fs::File::open(path).with_context(|| format!("打开音频失败: {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .with_context(|| format!("无法识别音频格式: {}", path.display()))?;
    let mut format = probed.format;

    let track = format
        .default_track()
        .ok_or_else(|| anyhow::anyhow!("音频无默认音轨"))?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let src_rate = codec_params
        .sample_rate
        .ok_or_else(|| anyhow::anyhow!("音频采样率未知"))?;

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow::anyhow!("创建解码器失败: {e}"))?;

    // 解码循环 → 平面转交错（以**首次实际解码声道数**为准，审查 should-fix：
    // codec_params.channels 可能缺省/错误（如声明 2 实为 mono），按它算帧数会错一半）
    let mut pcm: Vec<f32> = Vec::new();
    let mut actual_channels: Option<usize> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break
            }
            Err(e) => return Err(anyhow::anyhow!("读取音频包失败: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let n_frames = decoded.frames();
                let n_ch = decoded.spec().channels.count();
                if actual_channels.is_none() {
                    actual_channels = Some(n_ch);
                }
                // 统一转 f32：make_equivalent 只分配同规格空 buffer，需 convert 复制数据
                let mut f32_buf = decoded.make_equivalent::<f32>();
                decoded.convert(&mut f32_buf);
                for i in 0..n_frames {
                    for c in 0..n_ch {
                        pcm.push(f32_buf.chan(c)[i]);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue, // 单包解码失败：跳过
            Err(e) => return Err(anyhow::anyhow!("解码失败: {e}")),
        }
    }

    // 声道数优先取首次实际解码值；回退 codec_params（过滤 0，审查 MEDIUM：防除零）
    let src_channels = actual_channels
        .or_else(|| codec_params.channels.map(|c| c.count()).filter(|&n| n > 0))
        .unwrap_or(2);
    let src_frames = pcm.len() / src_channels;
    if src_frames == 0 {
        bail!("音频解码结果为空: {}", path.display());
    }
    tracing::info!(
        path = %path.display(),
        src_rate, src_channels, src_frames,
        "解码完成"
    );

    // 重采样到目标采样率（若不同）
    let samples = if src_rate == target_rate {
        pcm
    } else {
        resample_interleaved(&pcm, src_channels, src_rate, target_rate)
            .context("rubato 重采样失败")?
    };

    // 声道规整为立体声：1 → 复制；>2 → 取前 2
    let (samples, channels) = to_stereo(&samples, src_channels);
    if src_channels > 2 {
        tracing::warn!(src_channels, "多声道音频，已取前 2 声道");
    }

    Ok(DecodedAudio {
        samples,
        sample_rate: target_rate,
        channels,
    })
}

/// 交错 → 平面 → rubato FFT 重采样（O(n log n)，加载期一次完成）→ 交错。
/// FFT 预置比 Sinc 快 ~20 倍（269s 音频 debug 构建 < 3s），块间重叠消除接缝。
#[allow(clippy::needless_range_loop)]
fn resample_interleaved(
    pcm: &[f32],
    channels: usize,
    src_rate: u32,
    target_rate: u32,
) -> Result<Vec<f32>> {
    use rubato::{FftFixedIn, Resampler};

    let mut resampler =
        FftFixedIn::<f32>::new(src_rate as usize, target_rate as usize, 4096, 1, channels)
            .map_err(|e| anyhow::anyhow!("创建重采样器失败: {e}"))?;

    // 平面化
    let src_frames = pcm.len() / channels;
    let mut planes: Vec<Vec<f32>> = vec![Vec::with_capacity(src_frames); channels];
    for f in 0..src_frames {
        for c in 0..channels {
            planes[c].push(pcm[f * channels + c]);
        }
    }

    let ratio = target_rate as f64 / src_rate as f64;
    let mut out: Vec<f32> = Vec::with_capacity((src_frames as f64 * ratio) as usize * channels);
    let mut consumed = 0usize;
    while consumed < src_frames {
        let ifn = resampler.input_frames_next();
        if ifn == 0 {
            break; // 审查 should-fix：ifn==0 时继续会死循环（尾部已无输入需求）
        }
        if consumed + ifn > src_frames {
            break; // 尾部不足一块：丢弃（< 1 块时长，可忽略）
        }
        let chunk: Vec<Vec<f32>> = planes
            .iter()
            .map(|p| p[consumed..consumed + ifn].to_vec())
            .collect();
        let out_chunk = resampler
            .process(&chunk, None)
            .map_err(|e| anyhow::anyhow!("重采样失败: {e}"))?;
        let out_frames = out_chunk[0].len();
        for f in 0..out_frames {
            for c in 0..channels {
                out.push(out_chunk[c][f]);
            }
        }
        consumed += ifn;
    }
    Ok(out)
}

/// 规整为立体声交错：1 声道复制、>2 取前 2。
#[allow(clippy::needless_range_loop)]
fn to_stereo(samples: &[f32], channels: usize) -> (Vec<f32>, u16) {
    match channels {
        1 => {
            let mut out = Vec::with_capacity(samples.len() * 2);
            for s in samples {
                out.push(*s);
                out.push(*s);
            }
            (out, 2)
        }
        2 => (samples.to_vec(), 2),
        n => {
            let mut out = Vec::with_capacity(samples.len() / n * 2);
            for f in 0..samples.len() / n {
                out.push(samples[f * n]);
                out.push(samples[f * n + 1]);
            }
            (out, 2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_passthrough() {
        let samples = vec![0.1, -0.2, 0.3, -0.4];
        let (out, ch) = to_stereo(&samples, 2);
        assert_eq!(ch, 2);
        assert_eq!(out, samples);
    }

    #[test]
    fn mono_duplicated() {
        let (out, ch) = to_stereo(&[0.5, -0.5], 1);
        assert_eq!(ch, 2);
        assert_eq!(out, vec![0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn quad_takes_first_two() {
        // 4 声道：每帧取前 2
        let samples = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let (out, ch) = to_stereo(&samples, 4);
        assert_eq!(ch, 2);
        assert_eq!(out, vec![1.0, 2.0, 5.0, 6.0]);
    }

    #[test]
    fn resample_doubles_rate() {
        // 4kHz → 8kHz：长度约翻倍（输入帧数取 4096 的整数倍，避免尾部丢弃）
        let frames = 4096 * 24;
        let src: Vec<f32> = (0..frames * 2)
            .map(|i| ((i as f32) / 8000.0 * std::f32::consts::TAU).sin())
            .collect();
        let out = resample_interleaved(&src, 2, 4000, 8000).unwrap();
        let ratio = out.len() as f64 / src.len() as f64;
        assert!(
            (ratio - 2.0).abs() < 0.01,
            "重采样长度比应为 ~2.0，实际 {ratio}"
        );
    }

    /// 写最小 PCM WAV（16-bit），用于端到端解码测试。
    fn write_wav(path: &std::path::Path, channels: u16, rate: u32, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut buf = Vec::new();
        buf.extend(b"RIFF");
        buf.extend(&(36 + data_len).to_le_bytes());
        buf.extend(b"WAVE");
        buf.extend(b"fmt ");
        buf.extend(&16u32.to_le_bytes());
        buf.extend(&1u16.to_le_bytes()); // PCM
        buf.extend(&channels.to_le_bytes());
        buf.extend(&rate.to_le_bytes());
        buf.extend(&(rate * channels as u32 * 2).to_le_bytes()); // byte rate
        buf.extend(&(channels * 2).to_le_bytes()); // block align
        buf.extend(&16u16.to_le_bytes()); // bits per sample
        buf.extend(b"data");
        buf.extend(&data_len.to_le_bytes());
        for s in samples {
            buf.extend(&s.to_le_bytes());
        }
        std::fs::write(path, buf).unwrap();
    }

    #[test]
    fn decode_mono_wav_duplicates_to_stereo() {
        // 审查 should-fix 回归：mono 解码端到端正确（时长/声道/样本数）
        let path = std::env::temp_dir().join(format!("tm-decode-mono-{}.wav", std::process::id()));
        write_wav(
            &path,
            1,
            8000,
            &[100, -100, 200, -200, 300, -300, 400, -400],
        );
        let dec = decode_file(&path, 8000).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(dec.channels, 2);
        assert_eq!(dec.sample_rate, 8000);
        // 8 mono 帧 → 8 立体声帧 = 16 交错样本；时长 = 1ms
        assert_eq!(dec.samples.len(), 16);
        assert!(
            (dec.duration_ms() - 1.0).abs() < 1e-6,
            "实际 {}",
            dec.duration_ms()
        );
        // mono 复制：每帧两声道相等
        assert_eq!(dec.samples[0], dec.samples[1]);
        assert_eq!(dec.samples[2], dec.samples[3]);
    }

    #[test]
    fn decode_mono_wav_resamples_correctly() {
        // mono 8kHz → 16kHz：时长不变（审查 #2 的帧数基准回归）
        let path = std::env::temp_dir().join(format!("tm-decode-mono2-{}.wav", std::process::id()));
        // 32768 帧（4096 的整数倍，避免尾部丢弃）@8kHz = 4.096s
        let samples: Vec<i16> = (0..4096 * 8)
            .map(|i| ((i as f32) / 8000.0 * std::f32::consts::TAU).sin() as i16)
            .collect();
        write_wav(&path, 1, 8000, &samples);
        let dec = decode_file(&path, 16000).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(dec.sample_rate, 16000);
        assert_eq!(dec.channels, 2);
        // 32768 帧 @8kHz = 4.096s；@16kHz 应 ≈ 65536 立体声帧（允许少量误差）
        let frames = dec.samples.len() / 2;
        let expected = 32768.0 * 2.0;
        assert!(
            (frames as f64 - expected).abs() / expected < 0.02,
            "16kHz 帧数应 ≈ {expected}，实际 {frames}"
        );
        assert!(
            (dec.duration_ms() - 4096.0).abs() < 100.0,
            "实际 {}",
            dec.duration_ms()
        );
    }
}
