//! 纯 Rust EBML / Matroska / WebM VP9+Alpha 解复用器。
//!
//! 专为桌宠 VP9-alpha 透明动画设计：零外部 crate 依赖，直接从 `.webm` 文件解析视频轨的
//! `BlockGroup`（彩色帧 `Block` + `BlockAdditions` 中的 Alpha 帧 `BlockAdditional`）与
//! `SimpleBlock`，保留精确时间戳、默认帧间隔与总时长，供 `libvpx` 单线程直解。

use std::fs;
use std::path::Path;

// EBML / Matroska 元素 ID（保留高位长度标记位）。
const ID_EBML: u32 = 0x1A45_DFA3;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMECODE_SCALE: u32 = 0x002A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_CODEC_ID: u32 = 0x86;
const ID_DEFAULT_DURATION: u32 = 0x0023_E383;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_ALPHA_MODE: u32 = 0x53C0;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMECODE: u32 = 0xE7;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_ADDITIONS: u32 = 0x75A1;
const ID_BLOCK_MORE: u32 = 0xA6;
const ID_BLOCK_ADD_ID: u32 = 0xEE;
const ID_BLOCK_ADDITIONAL: u32 = 0xA5;

/// 单帧在原始文件缓冲区里的字节切片范围（零拷贝复用原始文件 `Vec<u8>`）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ByteRange {
    pub start: usize,
    pub end: usize,
}

impl ByteRange {
    pub fn slice(self, data: &[u8]) -> &[u8] {
        &data[self.start..self.end]
    }
}

/// 解复用后的单帧索引（彩色 VP9 帧 + 可选 Alpha VP9 帧 + 播放时间戳）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebmPacket {
    /// 展示时间戳（微秒）。
    pub pts_us: u64,
    pub color: ByteRange,
    pub alpha: Option<ByteRange>,
}

/// 整条 WebM 动画的索引：只存一次文件原字节 + 帧切片表（典型文件仅 ~450 KB）。
#[derive(Clone, Debug)]
pub struct WebmTrack {
    data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub alpha_mode: bool,
    /// 单帧默认时长（微秒）；兜底 41_667 us (24 fps)。
    pub default_frame_us: u64,
    /// 动画总时长（微秒）。
    pub duration_us: u64,
    pub packets: Vec<WebmPacket>,
}

impl WebmTrack {
    /// 从磁盘读取并解析 VP9 WebM 动画。
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let data = fs::read(path)
            .map_err(|error| format!("无法读取动画文件 {}：{error}", path.display()))?;
        Self::parse(data)
    }

    /// 解析内存中的 WebM 字节流。
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        let mut state = ParseState::default();
        parse_top(&data, &mut state)?;
        if state.packets.is_empty() {
            return Err("WebM 中没有可解码的视频帧".to_owned());
        }
        let default_frame_us = if state.default_duration_ns > 0 {
            (state.default_duration_ns / 1_000).max(1_000)
        } else if state.packets.len() >= 2 {
            let delta = state.packets[1]
                .pts_us
                .saturating_sub(state.packets[0].pts_us);
            if delta > 0 {
                delta
            } else {
                41_667
            }
        } else {
            41_667
        };
        let duration_us = if state.duration_ticks > 0.0 {
            ((state.duration_ticks * (state.timecode_scale_ns as f64)) / 1_000.0).round() as u64
        } else {
            state
                .packets
                .last()
                .map_or(default_frame_us, |pkt| pkt.pts_us + default_frame_us)
        };
        Ok(Self {
            data,
            width: state.width,
            height: state.height,
            alpha_mode: state.alpha_mode,
            default_frame_us,
            duration_us: duration_us.max(default_frame_us),
            packets: state.packets,
        })
    }

    pub fn color_bytes(&self, packet: &WebmPacket) -> &[u8] {
        packet.color.slice(&self.data)
    }

    pub fn alpha_bytes(&self, packet: &WebmPacket) -> Option<&[u8]> {
        packet.alpha.map(|range| range.slice(&self.data))
    }

    pub fn duration_secs(&self) -> f64 {
        (self.duration_us as f64) / 1_000_000.0
    }
}

struct ParseState {
    timecode_scale_ns: u64,
    duration_ticks: f64,
    video_track: Option<u64>,
    width: u32,
    height: u32,
    alpha_mode: bool,
    default_duration_ns: u64,
    packets: Vec<WebmPacket>,
}

impl Default for ParseState {
    fn default() -> Self {
        Self {
            timecode_scale_ns: 1_000_000,
            duration_ticks: 0.0,
            video_track: None,
            width: 0,
            height: 0,
            alpha_mode: false,
            default_duration_ns: 0,
            packets: Vec::new(),
        }
    }
}

/// 读取 EBML 变长整数。`keep_marker = true` 用于元素 ID，`false` 用于尺寸/轨号。
fn read_vint(buf: &[u8], pos: usize, keep_marker: bool) -> Option<(u64, usize, bool)> {
    let first = *buf.get(pos)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || pos + len > buf.len() {
        return None;
    }
    let mask = 0x80u8 >> (len - 1);
    let mut val = if keep_marker {
        u64::from(first)
    } else {
        u64::from(first & !mask)
    };
    for &b in &buf[pos + 1..pos + len] {
        val = (val << 8) | u64::from(b);
    }
    // 全部数据位为 1 表示未知长度（流式 Segment / Cluster）。
    let all_ones = if !keep_marker {
        let bits = 7 * len;
        if bits >= 64 {
            val == u64::MAX
        } else {
            val == (1u64 << bits) - 1
        }
    } else {
        false
    };
    Some((val, pos + len, all_ones))
}

fn read_uint(buf: &[u8]) -> u64 {
    let mut val = 0u64;
    for &b in buf.iter().take(8) {
        val = (val << 8) | u64::from(b);
    }
    val
}

fn read_float(buf: &[u8]) -> Option<f64> {
    match buf.len() {
        4 => Some(f64::from(f32::from_be_bytes(buf.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(buf.try_into().ok()?)),
        _ => None,
    }
}

fn parse_top(buf: &[u8], state: &mut ParseState) -> Result<(), String> {
    let mut pos = 0;
    let mut saw_ebml = false;
    while pos < buf.len() {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let end = if unknown {
            buf.len()
        } else {
            data_start.saturating_add(size as usize).min(buf.len())
        };
        match id as u32 {
            ID_EBML => saw_ebml = true,
            ID_SEGMENT => parse_segment(buf, data_start, end, state)?,
            _ => {}
        }
        pos = end;
    }
    if !saw_ebml {
        return Err("不是合法的 EBML/WebM 文件".to_owned());
    }
    Ok(())
}

fn parse_segment(
    buf: &[u8],
    start: usize,
    end: usize,
    state: &mut ParseState,
) -> Result<(), String> {
    let mut pos = start;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        match id as u32 {
            ID_INFO => parse_info(buf, data_start, elem_end, state),
            ID_TRACKS => parse_tracks(buf, data_start, elem_end, state)?,
            ID_CLUSTER => parse_cluster(buf, data_start, elem_end, state),
            _ => {}
        }
        pos = elem_end;
    }
    Ok(())
}

fn parse_info(buf: &[u8], start: usize, end: usize, state: &mut ParseState) {
    let mut pos = start;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        match id as u32 {
            ID_TIMECODE_SCALE => {
                let scale = read_uint(&buf[data_start..elem_end]);
                if scale > 0 {
                    state.timecode_scale_ns = scale;
                }
            }
            ID_DURATION => {
                if let Some(d) = read_float(&buf[data_start..elem_end]) {
                    if d.is_finite() && d > 0.0 {
                        state.duration_ticks = d;
                    }
                }
            }
            _ => {}
        }
        pos = elem_end;
    }
}

fn parse_tracks(
    buf: &[u8],
    start: usize,
    end: usize,
    state: &mut ParseState,
) -> Result<(), String> {
    let mut pos = start;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        if id as u32 == ID_TRACK_ENTRY {
            parse_track_entry(buf, data_start, elem_end, state);
        }
        pos = elem_end;
    }
    if state.video_track.is_none() {
        return Err("WebM 缺少 VP9 视频轨".to_owned());
    }
    Ok(())
}

fn parse_track_entry(buf: &[u8], start: usize, end: usize, state: &mut ParseState) {
    let mut pos = start;
    let mut track_num = None;
    let mut is_vp9 = false;
    let mut default_dur = 0u64;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut alpha_mode = false;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        match id as u32 {
            ID_TRACK_NUMBER => track_num = Some(read_uint(&buf[data_start..elem_end])),
            ID_CODEC_ID => {
                is_vp9 = &buf[data_start..elem_end] == b"V_VP9";
            }
            ID_DEFAULT_DURATION => default_dur = read_uint(&buf[data_start..elem_end]),
            ID_VIDEO => {
                let mut vpos = data_start;
                while vpos < elem_end {
                    let Some((vid, vnext, _)) = read_vint(buf, vpos, true) else {
                        break;
                    };
                    let Some((vsize, vstart, vunk)) = read_vint(buf, vnext, false) else {
                        break;
                    };
                    let vend = if vunk {
                        elem_end
                    } else {
                        vstart.saturating_add(vsize as usize).min(elem_end)
                    };
                    match vid as u32 {
                        ID_PIXEL_WIDTH => width = read_uint(&buf[vstart..vend]) as u32,
                        ID_PIXEL_HEIGHT => height = read_uint(&buf[vstart..vend]) as u32,
                        ID_ALPHA_MODE => alpha_mode = read_uint(&buf[vstart..vend]) != 0,
                        _ => {}
                    }
                    vpos = vend;
                }
            }
            _ => {}
        }
        pos = elem_end;
    }
    if is_vp9 && state.video_track.is_none() {
        state.video_track = track_num;
        state.width = width;
        state.height = height;
        state.alpha_mode = alpha_mode;
        state.default_duration_ns = default_dur;
    }
}

fn parse_cluster(buf: &[u8], start: usize, end: usize, state: &mut ParseState) {
    let Some(video_track) = state.video_track else {
        return;
    };
    let mut pos = start;
    let mut cluster_tc = 0u64;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        match id as u32 {
            ID_CLUSTER_TIMECODE => cluster_tc = read_uint(&buf[data_start..elem_end]),
            ID_SIMPLE_BLOCK => {
                if let Some((pts_us, color)) =
                    parse_block_header(buf, data_start, elem_end, video_track, cluster_tc, state)
                {
                    state.packets.push(WebmPacket {
                        pts_us,
                        color,
                        alpha: None,
                    });
                }
            }
            ID_BLOCK_GROUP => {
                if let Some(pkt) =
                    parse_block_group(buf, data_start, elem_end, video_track, cluster_tc, state)
                {
                    state.packets.push(pkt);
                }
            }
            _ => {}
        }
        pos = elem_end;
    }
}

fn parse_block_group(
    buf: &[u8],
    start: usize,
    end: usize,
    video_track: u64,
    cluster_tc: u64,
    state: &ParseState,
) -> Option<WebmPacket> {
    let mut pos = start;
    let mut block: Option<(u64, ByteRange)> = None;
    let mut alpha: Option<ByteRange> = None;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        match id as u32 {
            ID_BLOCK => {
                block =
                    parse_block_header(buf, data_start, elem_end, video_track, cluster_tc, state);
            }
            ID_BLOCK_ADDITIONS => {
                alpha = parse_block_additions(buf, data_start, elem_end);
            }
            _ => {}
        }
        pos = elem_end;
    }
    let (pts_us, color) = block?;
    Some(WebmPacket {
        pts_us,
        color,
        alpha,
    })
}

fn parse_block_additions(buf: &[u8], start: usize, end: usize) -> Option<ByteRange> {
    let mut pos = start;
    while pos < end {
        let Some((id, next, _)) = read_vint(buf, pos, true) else {
            break;
        };
        let Some((size, data_start, unknown)) = read_vint(buf, next, false) else {
            break;
        };
        let elem_end = if unknown {
            end
        } else {
            data_start.saturating_add(size as usize).min(end)
        };
        if id as u32 == ID_BLOCK_MORE {
            let mut mpos = data_start;
            let mut add_id = 1u64;
            let mut payload = None;
            while mpos < elem_end {
                let Some((mid, mnext, _)) = read_vint(buf, mpos, true) else {
                    break;
                };
                let Some((msize, mstart, munk)) = read_vint(buf, mnext, false) else {
                    break;
                };
                let mend = if munk {
                    elem_end
                } else {
                    mstart.saturating_add(msize as usize).min(elem_end)
                };
                match mid as u32 {
                    ID_BLOCK_ADD_ID => add_id = read_uint(&buf[mstart..mend]),
                    ID_BLOCK_ADDITIONAL => {
                        payload = Some(ByteRange {
                            start: mstart,
                            end: mend,
                        });
                    }
                    _ => {}
                }
                mpos = mend;
            }
            if add_id == 1 && payload.is_some() {
                return payload;
            }
        }
        pos = elem_end;
    }
    None
}

fn parse_block_header(
    buf: &[u8],
    start: usize,
    end: usize,
    video_track: u64,
    cluster_tc: u64,
    state: &ParseState,
) -> Option<(u64, ByteRange)> {
    let (track, pos, _) = read_vint(buf, start, false)?;
    if track != video_track || pos + 3 > end {
        return None;
    }
    let rel_tc = i16::from_be_bytes([buf[pos], buf[pos + 1]]);
    let flags = buf[pos + 2];
    let lacing = (flags >> 1) & 0x03;
    // VP9 视频帧不使用 lacing；仅取常规单帧载荷。
    if lacing != 0 {
        return None;
    }
    let payload_start = pos + 3;
    if payload_start >= end {
        return None;
    }
    let tc_ticks = (cluster_tc as i64).saturating_add(i64::from(rel_tc)).max(0) as u64;
    let pts_us = tc_ticks.saturating_mul(state.timecode_scale_ns) / 1_000;
    Some((
        pts_us,
        ByteRange {
            start: payload_start,
            end,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        let len = payload.len();
        if len < 0x7F {
            out.push((len as u8) | 0x80);
        } else if len < 0x3FFF {
            out.push(((len >> 8) as u8) | 0x40);
            out.push((len & 0xFF) as u8);
        } else {
            panic!("test helper supports payloads < 16383 bytes");
        }
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_synthetic_vp9_alpha_webm_track() {
        let ebml = elem(&[0x1A, 0x45, 0xDF, 0xA3], &[]);
        let info = elem(
            &[0x15, 0x49, 0xA9, 0x66],
            &[
                elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()[1..]),
                elem(&[0x44, 0x89], &84.0f32.to_be_bytes()),
            ]
            .concat(),
        );
        let video = elem(
            &[0xE0],
            &[
                elem(&[0xB0], &640u16.to_be_bytes()),
                elem(&[0xBA], &360u16.to_be_bytes()),
                elem(&[0x53, 0xC0], &[1]),
            ]
            .concat(),
        );
        let track = elem(
            &[0xAE],
            &[
                elem(&[0xD7], &[1]),
                elem(&[0x86], b"V_VP9"),
                elem(&[0x23, 0xE3, 0x83], &41_666_666u32.to_be_bytes()),
                video,
            ]
            .concat(),
        );
        let tracks = elem(&[0x16, 0x54, 0xAE, 0x6B], &track);
        let mut block1 = vec![0x81, 0x00, 0x00, 0x00];
        block1.extend_from_slice(b"COLOR1");
        let add1 = elem(
            &[0x75, 0xA1],
            &elem(
                &[0xA6],
                &[elem(&[0xEE], &[1]), elem(&[0xA5], b"ALPHA1")].concat(),
            ),
        );
        let bg1 = elem(&[0xA0], &[elem(&[0xA1], &block1), add1].concat());
        let mut sb2 = vec![0x81, 0x00, 0x2A, 0x00];
        sb2.extend_from_slice(b"COLOR2");
        let cluster = elem(
            &[0x1F, 0x43, 0xB6, 0x75],
            &[elem(&[0xE7], &[0]), bg1, elem(&[0xA3], &sb2)].concat(),
        );
        let segment = elem(&[0x18, 0x53, 0x80, 0x67], &[info, tracks, cluster].concat());
        let bytes = [ebml, segment].concat();

        let parsed = WebmTrack::parse(bytes).expect("parse synthetic webm");
        assert_eq!((parsed.width, parsed.height), (640, 360));
        assert!(parsed.alpha_mode);
        assert_eq!(parsed.default_frame_us, 41_666);
        assert_eq!(parsed.packets.len(), 2);
        assert_eq!(parsed.packets[0].pts_us, 0);
        assert_eq!(parsed.color_bytes(&parsed.packets[0]), b"COLOR1");
        assert_eq!(parsed.alpha_bytes(&parsed.packets[0]), Some(&b"ALPHA1"[..]));
        assert_eq!(parsed.packets[1].pts_us, 42_000);
        assert_eq!(parsed.color_bytes(&parsed.packets[1]), b"COLOR2");
        assert_eq!(parsed.alpha_bytes(&parsed.packets[1]), None);
    }

    #[test]
    fn rejects_non_ebml_input() {
        assert!(WebmTrack::parse(b"not a webm".to_vec()).is_err());
    }
}
