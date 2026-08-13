//! .osu 解析（计划 §3.1 解析要点 + §5 M1）。
//!
//! 验收依据：UTF-8 BOM、\n/\r\n、Mode 必须为 3、带行号错误、
//! lane 公式 `x * key_count / 512` 整数除 + clamp、Hold `type & 128`、
//! `endTime:hitSample` 取 `:` 前、真实铺面字段与 osu! 一致。

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use super::model::{Chart, ChartMeta, HitSoundRef, Note, NoteKind, TimingPoint};

/// 解析 .osu（Mode: 3 mania）为 `Chart`；错误带行号。
pub fn parse_chart(path: &Path) -> Result<Chart> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("读取铺面失败: {}", path.display()))?;
    // 去掉 UTF-8 BOM（若存在）
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let lines: Vec<&str> = raw.lines().map(|l| l.trim_end_matches('\r')).collect();

    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let mut meta = ChartMeta::default();
    let mut mode: Option<i64> = None;
    let mut key_count: Option<u8> = None;
    let mut od = 8.0f32; // osu! 缺省 OD=8
    let mut hp = 5.0f32;
    let mut slider_multiplier = 1.4f64;
    let mut timing: Vec<TimingPoint> = Vec::new();
    let mut notes: Vec<Note> = Vec::new();

    let mut section = String::new();
    for (idx, line) in lines.iter().enumerate() {
        let lineno = idx + 1;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.to_string();
            continue;
        }
        match section.as_str() {
            "General" => {
                if let Some(v) = key_value(line, lineno, "Mode")? {
                    mode = Some(v.parse().map_err(|_| parse_err(lineno, "Mode 不是整数"))?);
                } else if let Some(v) = key_value(line, lineno, "AudioFilename")? {
                    // 安全：仅接受纯文件名，拒绝路径分隔符与 `..`（审查 MEDIUM）
                    if v.contains('/') || v.contains('\\') || v == ".." || v == "." {
                        bail!(parse_err(
                            lineno,
                            "AudioFilename 必须是纯文件名（拒绝路径分隔符 / \\ 与 . / ..）"
                        ));
                    }
                    meta.audio_filename = v.to_string();
                }
            }
            "Metadata" => {
                if let Some(v) = key_value(line, lineno, "Title")? {
                    meta.title = v.to_string();
                } else if let Some(v) = key_value(line, lineno, "Artist")? {
                    meta.artist = v.to_string();
                } else if let Some(v) = key_value(line, lineno, "Creator")? {
                    meta.creator = v.to_string();
                } else if let Some(v) = key_value(line, lineno, "Version")? {
                    meta.version = v.to_string();
                }
            }
            "Difficulty" => {
                if let Some(v) = key_value(line, lineno, "HPDrainRate")? {
                    hp = v
                        .parse()
                        .map_err(|_| parse_err(lineno, "HPDrainRate 不是数字"))?;
                } else if let Some(v) = key_value(line, lineno, "CircleSize")? {
                    let cs: f32 = v
                        .parse()
                        .map_err(|_| parse_err(lineno, "CircleSize 不是数字"))?;
                    // 四舍五入为整数，clamp 1..=9（计划 §3.1）
                    key_count = Some((cs.round() as i64).clamp(1, 9) as u8);
                } else if let Some(v) = key_value(line, lineno, "OverallDifficulty")? {
                    od = v
                        .parse()
                        .map_err(|_| parse_err(lineno, "OverallDifficulty 不是数字"))?;
                } else if let Some(v) = key_value(line, lineno, "SliderMultiplier")? {
                    slider_multiplier = v
                        .parse()
                        .map_err(|_| parse_err(lineno, "SliderMultiplier 不是数字"))?;
                }
            }
            "TimingPoints" => {
                timing.push(parse_timing_point(line, lineno)?);
            }
            "HitObjects" => {
                if let Some(note) = parse_hit_object(line, lineno, key_count)? {
                    notes.push(note);
                }
            }
            _ => {}
        }
    }

    // Mode 校验（计划 §3.1：必须为 3）
    match mode {
        Some(3) => {}
        Some(m) => bail!("不支持的模式: Mode={m}（term-mania 仅支持 osu!mania，Mode 必须为 3）"),
        None => bail!("缺少 [General] Mode 字段（Mode 必须为 3）"),
    }

    // 音频路径检查优先于 key_count（计划 §3.1：不存在则报错，不静默）
    let audio_path = dir.join(&meta.audio_filename);
    if !audio_path.exists() {
        bail!(
            "音频文件不存在: {}（铺面声明的 AudioFilename: {}）",
            audio_path.display(),
            meta.audio_filename
        );
    }

    let key_count = key_count.ok_or_else(|| anyhow::anyhow!("缺少 CircleSize（无法确定列数）"))?;

    // 排序：time asc，同 time 按 lane（计划 §3.1）
    notes.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.lane.cmp(&b.lane))
    });
    timing.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(Chart {
        meta,
        key_count,
        od,
        hp,
        slider_multiplier,
        notes,
        timing,
        audio_path,
        dir,
    })
}

/// `Key: Value` 行取值；key 不匹配返回 None。
fn key_value<'a>(line: &'a str, lineno: usize, key: &str) -> Result<Option<&'a str>> {
    let Some((k, v)) = line.split_once(':') else {
        return Ok(None);
    };
    if k.trim() == key {
        let v = v.trim();
        if v.is_empty() {
            bail!(parse_err(lineno, &format!("{key} 缺少值")));
        }
        Ok(Some(v))
    } else {
        Ok(None)
    }
}

/// `time,beatLength,meter,sampleSet,sampleIndex,volume,uninherited,effects`
fn parse_timing_point(line: &str, lineno: usize) -> Result<TimingPoint> {
    let f: Vec<&str> = line.split(',').collect();
    if f.len() < 7 {
        return Err(parse_err(lineno, "TimingPoint 字段不足（至少 7 个）"));
    }
    let time: f64 = f[0]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "time 不是数字"))?;
    let beat_length: f64 = f[1]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "beatLength 不是数字"))?;
    // 审查 MEDIUM：NaN/inf 会绕过比较并传播进 ScrollMap；beatLength==0 → 除零 inf
    if !time.is_finite() {
        return Err(parse_err(lineno, "time 不是有限数（NaN/inf）"));
    }
    if !beat_length.is_finite() {
        return Err(parse_err(lineno, "beatLength 不是有限数（NaN/inf）"));
    }
    if beat_length == 0.0 {
        return Err(parse_err(
            lineno,
            "beatLength 不能为 0（红线→BPM inf，绿线→SV inf）",
        ));
    }
    let meter: u8 = f[2]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "meter 不是整数"))?;
    let uninherited = match f[6].trim() {
        "1" => true,
        "0" => false,
        _ => return Err(parse_err(lineno, "uninherited 必须为 0 或 1")),
    };
    Ok(TimingPoint {
        time,
        beat_length,
        uninherited,
        meter,
    })
}

/// `x,y,time,type,hitSound,endTime:hitSample...`；非 mania 类型（slider/spinner）返回 None 忽略。
fn parse_hit_object(line: &str, lineno: usize, key_count: Option<u8>) -> Result<Option<Note>> {
    let f: Vec<&str> = line.split(',').collect();
    if f.len() < 5 {
        return Err(parse_err(lineno, "HitObject 字段不足（至少 5 个）"));
    }
    let x: u32 = f[0]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "x 不是整数"))?;
    let time: f64 = f[2]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "time 不是数字"))?;
    if !time.is_finite() {
        return Err(parse_err(lineno, "time 不是有限数（NaN/inf）"));
    }
    let obj_type: u32 = f[3]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "type 不是整数"))?;
    let _hit_sound: u32 = f[4]
        .trim()
        .parse()
        .map_err(|_| parse_err(lineno, "hitSound 不是整数"))?;

    let key_count = key_count.ok_or_else(|| parse_err(lineno, "HitObject 早于 CircleSize 出现"))?;
    // 列公式（官方）：x * key_count / 512 整数除，再 clamp 到 0..key_count-1。
    // 先 clamp 后 as u8：避免 u32 大值先截断成 u8 导致 lane 错（审查 should-fix）。
    let lane = ((x as u64 * key_count as u64 / 512).min(key_count as u64 - 1)) as u8;

    // hitsound 最小引用：normalSet + 自定义文件名（计划 0.3 Non-Goals）
    let hit_sample = f.get(5).copied().unwrap_or("");
    let hit_sample = hit_sample.trim();
    let mut sample_set = 0u8;
    let mut custom_sample = None;
    if !hit_sample.is_empty() {
        let parts: Vec<&str> = hit_sample.split(':').collect();
        if !parts.is_empty() {
            sample_set = parts[0].trim().parse().unwrap_or(0);
        }
        if parts.len() >= 5 && !parts[4].trim().is_empty() {
            custom_sample = Some(parts[4].trim().to_string());
        }
    }

    let kind = if obj_type & 128 != 0 {
        // Hold：endTime 取第 6 字段（endTime:hitSample...）`:` 前的整数部分
        let end_field = f.get(5).copied().unwrap_or("");
        let end_str = end_field.split(':').next().unwrap_or("");
        let end_time: f64 = end_str
            .trim()
            .parse()
            .map_err(|_| parse_err(lineno, "Hold endTime 不是数字"))?;
        if !end_time.is_finite() {
            return Err(parse_err(lineno, "Hold endTime 不是有限数（NaN/inf）"));
        }
        if end_time <= time {
            return Err(parse_err(lineno, "Hold endTime 必须大于 time"));
        }
        NoteKind::Hold { end_time }
    } else if obj_type & 1 != 0 {
        NoteKind::Tap
    } else {
        // mania 中不出现的类型（slider/spinner 等）：忽略并记录
        tracing::warn!(lineno, time, obj_type, "忽略非 mania 音符类型");
        return Ok(None);
    };

    Ok(Some(Note {
        lane,
        time,
        kind,
        hitsound: HitSoundRef {
            custom_sample,
            sample_set,
        },
    }))
}

fn parse_err(lineno: usize, msg: &str) -> anyhow::Error {
    anyhow::anyhow!("第 {lineno} 行: {msg}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// 临时 .osu 路径：计数器保证并行测试不互相覆盖。
    fn tmp_osu_path() -> PathBuf {
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!("tm-test-{}-{n}.osu", std::process::id()));
        p
    }

    fn write_tmp(content: &str) -> PathBuf {
        let p = tmp_osu_path();
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        p
    }

    fn audio_file() -> PathBuf {
        let p = std::env::temp_dir().join("tm-test-audio.mp3");
        std::fs::write(&p, b"x").unwrap();
        p
    }

    const MINI: &str = "\
osu file format v13

[General]
AudioFilename: audio.mp3
Mode: 3

[Metadata]
Title:Test
Artist:T
Creator:C
Version:4K

[Difficulty]
HPDrainRate:5
CircleSize:4
OverallDifficulty:8
SliderMultiplier:1.4

[TimingPoints]
0,500,4,1,0,30,1,0
1000,-100,4,1,0,30,0,0

[HitObjects]
64,192,100,1,0,0:0:0:0:
192,192,200,128,0,400:0:0:0:0:
";

    #[test]
    fn parse_minimal_chart() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu =
            write_tmp(&MINI.replace("audio.mp3", &audio.file_name().unwrap().to_string_lossy()));
        let chart = parse_chart(&osu).expect("最小铺面应可解析");
        assert_eq!(chart.key_count, 4);
        assert_eq!(chart.od, 8.0);
        assert_eq!(chart.hp, 5.0);
        assert_eq!(chart.slider_multiplier, 1.4);
        assert_eq!(chart.meta.title, "Test");
        assert_eq!(chart.notes.len(), 2);
        // lane 公式：x=64 → 64*4/512=0；x=192 → 1
        assert_eq!(chart.notes[0].lane, 0);
        assert!(matches!(chart.notes[0].kind, NoteKind::Tap));
        assert_eq!(chart.notes[1].lane, 1);
        match chart.notes[1].kind {
            NoteKind::Hold { end_time } => assert_eq!(end_time, 400.0),
            _ => panic!("应为 Hold"),
        }
        assert_eq!(chart.timing.len(), 2);
        assert!(chart.timing[0].uninherited);
        assert!(!chart.timing[1].uninherited);
        // 排序：time asc
        assert!(chart.notes[0].time <= chart.notes[1].time);
    }

    #[test]
    fn bom_and_crlf_ok() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "\u{feff}osu file format v13\r\n\r\n[General]\r\nAudioFilename: {}\r\nMode: 3\r\n[Difficulty]\r\nCircleSize:4\r\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let chart = parse_chart(&osu).expect("BOM + CRLF 应可解析");
        assert_eq!(
            chart.meta.audio_filename,
            audio.file_name().unwrap().to_string_lossy()
        );
        assert_eq!(chart.key_count, 4);
    }

    #[test]
    fn mode_not_3_rejected() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 0\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let err = parse_chart(&osu).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("不支持的模式"), "got: {msg}");
    }

    #[test]
    fn missing_audio_rejected() {
        let osu = write_tmp("[General]\nAudioFilename: nope.mp3\nMode: 3\n");
        let err = parse_chart(&osu).unwrap_err();
        assert!(format!("{err:#}").contains("音频文件不存在"));
    }

    #[test]
    fn malformed_line_has_number() {
        let osu =
            write_tmp("[General]\nAudioFilename: a.mp3\nMode: 3\n[TimingPoints]\nnot-a-timing\n");
        let err = parse_chart(&osu).unwrap_err();
        assert!(
            format!("{err:#}").contains("第 5 行"),
            "错误应带行号，got: {err:#}"
        );
    }

    #[test]
    fn lane_clamped() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[Difficulty]\nCircleSize:4\n[HitObjects]\n511,192,0,1,0,0:0:0:0:\n512,192,0,1,0,0:0:0:0:\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let chart = parse_chart(&osu).unwrap();
        // 511*4/512=3；512*4/512=4 → clamp 到 3
        assert_eq!(chart.notes[0].lane, 3);
        assert_eq!(chart.notes[1].lane, 3);
    }

    #[test]
    fn slider_multiplier_default_1_4() {
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[Difficulty]\nCircleSize:4\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let chart = parse_chart(&osu).unwrap();
        assert_eq!(chart.slider_multiplier, 1.4);
    }

    #[test]
    fn lane_clamped_before_truncation() {
        // 审查 should-fix：x=2^25 时先 as u8 会截断为 0，必须先 clamp 再截断
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[Difficulty]\nCircleSize:4\n[HitObjects]\n33554432,192,0,1,0,0:0:0:0:\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let chart = parse_chart(&osu).unwrap();
        // 2^25 * 4 / 512 = 262144 → clamp 到 3，而不是截断成 0
        assert_eq!(chart.notes[0].lane, 3);
    }

    #[test]
    fn beat_length_zero_rejected() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[TimingPoints]\n0,0,4,1,0,30,1,0\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let err = parse_chart(&osu).unwrap_err();
        assert!(
            format!("{err:#}").contains("beatLength 不能为 0"),
            "got: {err:#}"
        );
    }

    #[test]
    fn non_finite_values_rejected() {
        let _dir = std::env::temp_dir();
        let audio = audio_file();
        // time=NaN
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[Difficulty]\nCircleSize:4\n[HitObjects]\n64,192,NaN,1,0,0:0:0:0:\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let err = parse_chart(&osu).unwrap_err();
        assert!(format!("{err:#}").contains("不是有限数"), "got: {err:#}");
        // Hold endTime=inf
        let osu = write_tmp(&format!(
            "[General]\nAudioFilename: {}\nMode: 3\n[Difficulty]\nCircleSize:4\n[HitObjects]\n64,192,100,128,0,inf:0:0:0:\n",
            audio.file_name().unwrap().to_string_lossy()
        ));
        let err = parse_chart(&osu).unwrap_err();
        assert!(format!("{err:#}").contains("不是有限数"), "got: {err:#}");
    }

    #[test]
    fn audio_filename_path_traversal_rejected() {
        let _dir = std::env::temp_dir();
        for evil in ["../secret.mp3", "/etc/passwd", "a\\b.mp3", ".."] {
            let osu = write_tmp(&format!("[General]\nAudioFilename: {evil}\nMode: 3\n",));
            let err = parse_chart(&osu).unwrap_err();
            assert!(
                format!("{err:#}").contains("纯文件名"),
                "{evil:?} 应被拒绝，got: {err:#}"
            );
        }
    }
}
