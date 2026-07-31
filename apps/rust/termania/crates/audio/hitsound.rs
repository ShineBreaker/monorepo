//! hitsound 触发（计划 §3.7）：游戏线程 → 音频回调的 SPSC 命令。
//! 样本表 `Vec<Arc<[f32]>>` 在回调启动前填好、运行期只读（REVIEW P1-8）。
//! v1.0 最小可用：样本存在则播，否则静默（Non-Goals：无 keysound 继承链）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;

use crate::audio::decode::decode_file;
use crate::chart::model::HitSoundRef;

/// 触发命令：由游戏线程入队，音频回调线程非阻塞 pop。
/// `wall_ns`：触发时刻（单调时钟纳秒），回调用于统计触发延迟（F3 显示）。
#[derive(Debug, Clone, Copy)]
pub struct Trigger {
    pub sample_id: u32,
    pub volume: f32,
    pub wall_ns: u64,
}

/// 样本表：文件名（小写、无扩展名）→ 样本 id。
/// 样本已重采样到音乐采样率，回调内直接按帧混音。
#[derive(Debug)]
pub struct HitsoundBank {
    samples: Vec<Arc<[f32]>>,
    ids: HashMap<String, u32>,
    /// 铺面目录里预置的三套默认 hitsound（sample_set 1/2/3）
    normal_hitnormal: Option<u32>,
    soft_hitnormal: Option<u32>,
    drum_hitnormal: Option<u32>,
}

/// 常见 hitsound 扩展名
const AUDIO_EXTS: [&str; 4] = ["wav", "ogg", "mp3", "flac"];

impl HitsoundBank {
    pub fn empty() -> Self {
        Self {
            samples: Vec::new(),
            ids: HashMap::new(),
            normal_hitnormal: None,
            soft_hitnormal: None,
            drum_hitnormal: None,
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn samples(&self) -> &[Arc<[f32]>] {
        &self.samples
    }

    /// note 的 hitsound 引用 → 样本 id（无匹配 → None = 静默）。
    /// 优先级：自定义文件名 > sample_set 对应默认 > None。
    pub fn id_for(&self, hs: &HitSoundRef) -> Option<u32> {
        if let Some(name) = &hs.custom_sample {
            let key = name.to_lowercase();
            let stem = key.rsplit_once('.').map(|(s, _)| s).unwrap_or(&key);
            if let Some(id) = self.ids.get(stem) {
                return Some(*id);
            }
        }
        match hs.sample_set {
            2 => self.soft_hitnormal,
            3 => self.drum_hitnormal,
            _ => self.normal_hitnormal,
        }
    }
}

/// 从铺面目录加载样本表（重采样到 `target_rate`）。
/// 加载目录中所有音频文件（跳过音乐文件本体，避免整曲二次载入）；
/// 上限 64 个样本、单个 ≤ 10s，超出跳过并警告。
pub fn load_bank(
    chart_dir: &Path,
    music_filename: &str,
    target_rate: u32,
) -> Result<HitsoundBank> {
    let mut entries: Vec<_> = match std::fs::read_dir(chart_dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| AUDIO_EXTS.contains(&e.to_lowercase().as_str()))
                    .unwrap_or(false)
            })
            .collect(),
        Err(e) => {
            tracing::warn!(err = %e, path = %chart_dir.display(), "铺面目录不可读，hitsound 静默");
            return Ok(HitsoundBank {
                samples: Vec::new(),
                ids: HashMap::new(),
                normal_hitnormal: None,
                soft_hitnormal: None,
                drum_hitnormal: None,
            });
        }
    };
    // 稳定顺序（按文件名），跳过音乐本体
    entries.sort();
    entries.retain(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| !n.eq_ignore_ascii_case(music_filename))
            .unwrap_or(false)
    });

    let mut samples: Vec<Arc<[f32]>> = Vec::new();
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut normal_hitnormal = None;
    let mut soft_hitnormal = None;
    let mut drum_hitnormal = None;

    for path in entries {
        if samples.len() >= 64 {
            tracing::warn!("hitsound 样本超过 64 个上限，跳过其余");
            break;
        }
        let name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name.is_empty() {
            continue;
        }
        let decoded = match decode_file(&path, target_rate) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(path = %path.display(), err = %e, "hitsound 解码失败，跳过");
                continue;
            }
        };
        if decoded.duration_ms() > 10_000.0 {
            tracing::warn!(path = %path.display(), "hitsound 超过 10s，跳过");
            continue;
        }
        let id = samples.len() as u32;
        samples.push(Arc::from(decoded.samples));
        ids.insert(name.clone(), id);
        match name.as_str() {
            "normal-hitnormal" => normal_hitnormal = Some(id),
            "soft-hitnormal" => soft_hitnormal = Some(id),
            "drum-hitnormal" => drum_hitnormal = Some(id),
            _ => {}
        }
    }

    tracing::info!(
        count = samples.len(),
        normal = ?normal_hitnormal.is_some(),
        soft = ?soft_hitnormal.is_some(),
        drum = ?drum_hitnormal.is_some(),
        "hitsound 样本加载完成"
    );
    Ok(HitsoundBank {
        samples,
        ids,
        normal_hitnormal,
        soft_hitnormal,
        drum_hitnormal,
    })
}

/// 生成 0.5s 的合成命中音（无样本文件的 fallback，便于无声卡/无素材环境验证混音路径）。
pub fn synth_hit(target_rate: u32) -> Arc<[f32]> {
    let frames = (target_rate as usize) / 2; // 0.5s
    let mut v = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / target_rate as f32;
        let env = (1.0 - t / 0.5).max(0.0);
        let s = (t * 880.0 * std::f32::consts::TAU).sin() * 0.4 * env;
        v.push(s);
        v.push(s);
    }
    Arc::from(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_for_prioritizes_custom_then_set() {
        let bank = HitsoundBank {
            samples: vec![
                Arc::from(vec![0.0f32; 4]),
                Arc::from(vec![0.0f32; 4]),
                Arc::from(vec![0.0f32; 4]),
            ],
            ids: HashMap::from([("customkick".into(), 2u32)]),
            normal_hitnormal: Some(0),
            soft_hitnormal: Some(1),
            drum_hitnormal: Some(2),
        };
        // 自定义文件名优先
        let hs = HitSoundRef {
            custom_sample: Some("customkick.wav".into()),
            sample_set: 1,
        };
        assert_eq!(bank.id_for(&hs), Some(2));
        // 无自定义 → sample_set 映射
        let hs2 = HitSoundRef {
            custom_sample: None,
            sample_set: 2,
        };
        assert_eq!(bank.id_for(&hs2), Some(1));
        // 未知自定义 → 回退 sample_set
        let hs3 = HitSoundRef {
            custom_sample: Some("nope.wav".into()),
            sample_set: 3,
        };
        assert_eq!(bank.id_for(&hs3), Some(2));
        // 无任何匹配 → None（静默）
        let hs4 = HitSoundRef {
            custom_sample: None,
            sample_set: 0,
        };
        assert_eq!(bank.id_for(&hs4), Some(0)); // set 0 → normal
        let bank_empty = HitsoundBank {
            samples: vec![],
            ids: HashMap::new(),
            normal_hitnormal: None,
            soft_hitnormal: None,
            drum_hitnormal: None,
        };
        assert_eq!(bank_empty.id_for(&hs4), None);
    }

    #[test]
    fn synth_hit_has_stereo_length() {
        let s = synth_hit(48_000);
        assert_eq!(s.len(), 48_000); // 0.5s × 48000 × 2ch
    }

    #[test]
    fn load_bank_from_dir() {
        let dir = std::env::temp_dir().join(format!("tm-hs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 最小 wav：normal-hitnormal + 自定义 kick + 音乐本体（应被跳过）
        let wav = |name: &str| {
            let mut buf = Vec::new();
            buf.extend(b"RIFF");
            buf.extend(&(36u32 + 8).to_le_bytes());
            buf.extend(b"WAVE");
            buf.extend(b"fmt ");
            buf.extend(&16u32.to_le_bytes());
            buf.extend(&1u16.to_le_bytes());
            buf.extend(&1u16.to_le_bytes());
            buf.extend(&8000u32.to_le_bytes());
            buf.extend(&16000u32.to_le_bytes());
            buf.extend(&2u16.to_le_bytes());
            buf.extend(&16u16.to_le_bytes());
            buf.extend(b"data");
            buf.extend(&8u32.to_le_bytes());
            buf.extend(&[0i16, 100, -100, 0].map(|s| s.to_le_bytes()).concat());
            std::fs::write(dir.join(name), buf).unwrap();
        };
        wav("normal-hitnormal.wav");
        wav("kick.wav");
        wav("music.mp3"); // 非 wav 也会被扫描，但解码失败跳过；模拟音乐本体跳过
        let bank = load_bank(&dir, "music.mp3", 8000).unwrap();
        assert_eq!(bank.len(), 2, "应加载 2 个 wav 样本");
        // 按文件名排序：kick.wav → id 0；normal-hitnormal.wav → id 1
        assert_eq!(bank.id_for(&HitSoundRef::default()), Some(1)); // set 0 → normal
        let custom = HitSoundRef {
            custom_sample: Some("kick.wav".into()),
            sample_set: 1,
        };
        assert_eq!(bank.id_for(&custom), Some(0));
        std::fs::remove_dir_all(&dir).ok();
    }
}
