//! 纯 Safe Rust 的 SFNT 字体解析：TTF/OTF 单字体与 TTC 字体集合。
//!
//! 只读取 `name`、`post`、`OS/2` 三张表，所有偏移/长度均做边界检查，
//! 遇到截断或损坏文件返回空结果而不是 panic。

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFace {
    pub family: String,
    pub monospace: bool,
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let bytes = data.get(offset..end)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes = data.get(offset..end)?;
    Some(u32::from_be_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3],
    ]))
}

fn table_slice(data: &[u8], offset: usize, length: usize) -> Option<&[u8]> {
    let end = offset.checked_add(length)?;
    data.get(offset..end)
}

/// 解析单个字体或 TTC 集合。
pub fn parse_font_data(data: &[u8]) -> Vec<FontFace> {
    let Some(tag) = read_u32(data, 0) else {
        return Vec::new();
    };
    if tag == 0x7474_6366 {
        return parse_ttc(data);
    }
    parse_face(data, 0).into_iter().collect()
}

/// 按需只读取字体头部、表目录与 `name`/`post`/`OS/2` 所需片段，避免把
/// 数十 MB 字形数据整块读入内存。这是扫描本机字体目录的主入口。
pub fn parse_font_file(path: &Path) -> Vec<FontFace> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    let Ok(file_len) = usize::try_from(meta.len()) else {
        return Vec::new();
    };
    if file_len < 12 {
        return Vec::new();
    }
    let mut head = [0u8; 12];
    if file.read_exact_at(&mut head, 0).is_err() {
        return Vec::new();
    }
    let tag = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    if tag != 0x7474_6366 {
        return parse_face_file(&file, file_len, 0)
            .into_iter()
            .collect();
    }
    let num_fonts = u32::from_be_bytes([head[8], head[9], head[10], head[11]]) as usize;
    if num_fonts == 0 || num_fonts > 4096 {
        return Vec::new();
    }
    let Some(table_end) = 12usize.checked_add(num_fonts.saturating_mul(4)) else {
        return Vec::new();
    };
    if table_end > file_len {
        return Vec::new();
    }
    let mut offsets = vec![0u8; num_fonts * 4];
    if file.read_exact_at(&mut offsets, 12).is_err() {
        return Vec::new();
    }
    let mut faces = Vec::new();
    for chunk in offsets.as_chunks::<4>().0.iter() {
        let face_offset = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
        if let Some(face) = parse_face_file(&file, file_len, face_offset) {
            faces.push(face);
        }
    }
    faces
}

fn parse_face_file(file: &File, file_len: usize, base: usize) -> Option<FontFace> {
    if base.checked_add(12)? > file_len {
        return None;
    }
    let mut header = [0u8; 12];
    file.read_exact_at(&mut header, base as u64).ok()?;
    let num_tables = u16::from_be_bytes([header[4], header[5]]) as usize;
    if num_tables == 0 || num_tables > 512 {
        return None;
    }
    let dir_len = num_tables.checked_mul(16)?;
    let dir_start = base.checked_add(12)?;
    if dir_start.checked_add(dir_len)? > file_len {
        return None;
    }
    let mut directory = vec![0u8; dir_len];
    file.read_exact_at(&mut directory, dir_start as u64).ok()?;
    let mut name_table: Option<(usize, usize)> = None;
    let mut post_table: Option<(usize, usize)> = None;
    let mut os2_table: Option<(usize, usize)> = None;
    for index in 0..num_tables {
        let record = index * 16;
        let tag = u32::from_be_bytes([
            directory[record],
            directory[record + 1],
            directory[record + 2],
            directory[record + 3],
        ]);
        let offset = u32::from_be_bytes([
            directory[record + 8],
            directory[record + 9],
            directory[record + 10],
            directory[record + 11],
        ]) as usize;
        let length = u32::from_be_bytes([
            directory[record + 12],
            directory[record + 13],
            directory[record + 14],
            directory[record + 15],
        ]) as usize;
        match tag {
            0x6E61_6D65 => name_table = Some((offset, length)),
            0x706F_7374 => post_table = Some((offset, length)),
            0x4F53_2F32 => os2_table = Some((offset, length)),
            _ => {}
        }
    }
    let (name_offset, name_length) = name_table?;
    if name_length == 0 || name_length > 4 * 1024 * 1024 {
        return None;
    }
    if name_offset.checked_add(name_length)? > file_len {
        return None;
    }
    let mut name_buffer = vec![0u8; name_length];
    file.read_exact_at(&mut name_buffer, name_offset as u64).ok()?;
    let family = parse_name_table(&name_buffer, 0, name_length)?;
    let is_fixed_pitch = match post_table {
        Some((offset, length))
            if length >= 16 && offset.checked_add(16).is_some_and(|end| end <= file_len) =>
        {
            let mut buffer = [0u8; 16];
            file.read_exact_at(&mut buffer, offset as u64).ok()?;
            u32::from_be_bytes([buffer[12], buffer[13], buffer[14], buffer[15]]) != 0
        }
        _ => false,
    };
    let panose_monospace = match os2_table {
        Some((offset, length))
            if length >= 36 && offset.checked_add(36).is_some_and(|end| end <= file_len) =>
        {
            let mut buffer = [0u8; 36];
            file.read_exact_at(&mut buffer, offset as u64).ok()?;
            buffer[35] == 9
        }
        _ => false,
    };
    Some(FontFace {
        family,
        monospace: is_fixed_pitch || panose_monospace,
    })
}

fn parse_ttc(data: &[u8]) -> Vec<FontFace> {
    let Some(num_fonts) = read_u32(data, 8) else {
        return Vec::new();
    };
    let num_fonts = num_fonts as usize;
    if num_fonts == 0 || num_fonts > 4096 {
        return Vec::new();
    }
    let mut faces = Vec::new();
    for index in 0..num_fonts {
        let Some(entry_offset) = 12usize.checked_add(index.saturating_mul(4)) else {
            break;
        };
        let Some(face_offset) = read_u32(data, entry_offset) else {
            break;
        };
        if let Some(face) = parse_face(data, face_offset as usize) {
            faces.push(face);
        }
    }
    faces
}

fn parse_face(data: &[u8], base: usize) -> Option<FontFace> {
    // 最小 SFNT 头：sfntVersion(4) + numTables(2) + searchRange 等(6)。
    if base.checked_add(12)? > data.len() {
        return None;
    }
    let num_tables = read_u16(data, base.checked_add(4)?)? as usize;
    if num_tables == 0 || num_tables > 512 {
        return None;
    }
    let records_start = base.checked_add(12)?;
    let mut name_table: Option<(usize, usize)> = None;
    let mut post_table: Option<(usize, usize)> = None;
    let mut os2_table: Option<(usize, usize)> = None;
    for index in 0..num_tables {
        let record = records_start.checked_add(index.checked_mul(16)?)?;
        let tag = read_u32(data, record)?;
        let offset = read_u32(data, record.checked_add(8)?)? as usize;
        let length = read_u32(data, record.checked_add(12)?)? as usize;
        match tag {
            0x6E61_6D65 => name_table = Some((offset, length)), // 'name'
            0x706F_7374 => post_table = Some((offset, length)), // 'post'
            0x4F53_2F32 => os2_table = Some((offset, length)),  // 'OS/2'
            _ => {}
        }
    }
    let (name_offset, name_length) = name_table?;
    let family = parse_name_table(data, name_offset, name_length)?;
    let is_fixed_pitch = post_table
        .and_then(|(offset, length)| table_slice(data, offset, length))
        .and_then(|table| read_u32(table, 12))
        .map(|value| value != 0)
        .unwrap_or(false);
    // OS/2 表：前 32 字节为版本与度量字段，panose[10] 紧随其后，
    // 因此 panose[3]（等宽判定）位于表内偏移 32 + 3 = 35。
    let panose_monospace = os2_table
        .and_then(|(offset, length)| table_slice(data, offset, length))
        .and_then(|table| table.get(35).copied())
        .map(|value| value == 9)
        .unwrap_or(false);
    Some(FontFace {
        family,
        monospace: is_fixed_pitch || panose_monospace,
    })
}

fn parse_name_table(data: &[u8], table_offset: usize, table_length: usize) -> Option<String> {
    let table = table_slice(data, table_offset, table_length)?;
    if table.len() < 6 {
        return None;
    }
    let count = read_u16(table, 2)? as usize;
    let string_offset = read_u16(table, 4)? as usize;
    let mut best: Option<(u32, String)> = None;
    for index in 0..count {
        let Some(record) = 6usize.checked_add(index.checked_mul(12)?) else {
            break;
        };
        if record.checked_add(12)? > table.len() {
            break;
        }
        let platform = read_u16(table, record)?;
        let encoding = read_u16(table, record.checked_add(2)?)?;
        let language = read_u16(table, record.checked_add(4)?)?;
        let name_id = read_u16(table, record.checked_add(6)?)?;
        let length = read_u16(table, record.checked_add(8)?)? as usize;
        let offset = read_u16(table, record.checked_add(10)?)? as usize;
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let Some(start) = string_offset.checked_add(offset) else {
            continue;
        };
        let Some(end) = start.checked_add(length) else {
            continue;
        };
        let Some(bytes) = table.get(start..end) else {
            continue;
        };
        let decoded = match platform {
            // Windows Unicode BMP / full repertoire 与 Unicode 平台按 UTF-16BE。
            3 if matches!(encoding, 0 | 1 | 10) => decode_utf16be(bytes),
            0 => decode_utf16be(bytes),
            // Macintosh Roman。
            1 if encoding == 0 => Some(decode_macroman(bytes)),
            _ => None,
        };
        let Some(text) = decoded else {
            continue;
        };
        let trimmed = text
            .trim_matches('\0')
            .strip_prefix('\u{feff}')
            .unwrap_or(text.trim_matches('\0'))
            .trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut score: u32 = 0;
        if name_id == 16 {
            score += 100;
        }
        match platform {
            3 => score += 30,
            0 => score += 25,
            1 => score += 10,
            _ => {}
        }
        if language == 0x0409 || language == 0 {
            score += 2;
        }
        if best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, trimmed.to_string()));
        }
    }
    best.map(|(_, family)| family)
}

fn decode_utf16be(bytes: &[u8]) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

fn decode_macroman(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| {
            if byte < 0x80 {
                byte as char
            } else {
                mac_roman_high(byte)
            }
        })
        .collect()
}

fn mac_roman_high(byte: u8) -> char {
    match byte {
        0x80 => 'Ä',
        0x81 => 'Å',
        0x82 => 'Ç',
        0x83 => 'É',
        0x84 => 'Ñ',
        0x85 => 'Ö',
        0x86 => 'Ü',
        0x87 => 'á',
        0x88 => 'à',
        0x89 => 'â',
        0x8A => 'ä',
        0x8B => 'ã',
        0x8C => 'å',
        0x8D => 'ç',
        0x8E => 'é',
        0x8F => 'è',
        0x90 => 'ê',
        0x91 => 'ë',
        0x92 => 'í',
        0x93 => 'ì',
        0x94 => 'î',
        0x95 => 'ï',
        0x96 => 'ñ',
        0x97 => 'ó',
        0x98 => 'ò',
        0x99 => 'ô',
        0x9A => 'ö',
        0x9B => 'õ',
        0x9C => 'ú',
        0x9D => 'ù',
        0x9E => 'û',
        0x9F => 'ü',
        0xA0 => '†',
        0xA1 => '°',
        0xA2 => '¢',
        0xA3 => '£',
        0xA4 => '§',
        0xA5 => '•',
        0xA6 => '¶',
        0xA7 => 'ß',
        0xA8 => '®',
        0xA9 => '©',
        0xAA => '™',
        0xAB => '´',
        0xAC => '¨',
        0xAD => '≠',
        0xAE => 'Æ',
        0xAF => 'Ø',
        0xB0 => '∞',
        0xB1 => '±',
        0xB2 => '≤',
        0xB3 => '≥',
        0xB4 => '¥',
        0xB5 => 'µ',
        0xB6 => '∂',
        0xB7 => '∑',
        0xB8 => '∏',
        0xB9 => 'π',
        0xBA => '∫',
        0xBB => 'ª',
        0xBC => 'º',
        0xBD => 'Ω',
        0xBE => 'æ',
        0xBF => 'ø',
        0xC0 => '¿',
        0xC1 => '¡',
        0xC2 => '¬',
        0xC3 => '√',
        0xC4 => 'ƒ',
        0xC5 => '≈',
        0xC6 => '∆',
        0xC7 => '«',
        0xC8 => '»',
        0xC9 => '…',
        0xCA => '\u{00a0}',
        0xCB => 'À',
        0xCC => 'Ã',
        0xCD => 'Õ',
        0xCE => 'Œ',
        0xCF => 'œ',
        0xD0 => '–',
        0xD1 => '—',
        0xD2 => '“',
        0xD3 => '”',
        0xD4 => '‘',
        0xD5 => '’',
        0xD6 => '÷',
        0xD7 => '◊',
        0xD8 => 'ÿ',
        0xD9 => 'Ÿ',
        0xDA => '⁄',
        0xDB => '€',
        0xDC => '‹',
        0xDD => '›',
        0xDE => 'ﬁ',
        0xDF => 'ﬂ',
        0xE0 => '‡',
        0xE1 => '·',
        0xE2 => '‚',
        0xE3 => '„',
        0xE4 => '‰',
        0xE5 => 'Â',
        0xE6 => 'Ê',
        0xE7 => 'Á',
        0xE8 => 'Ë',
        0xE9 => 'È',
        0xEA => 'Í',
        0xEB => 'Î',
        0xEC => 'Ï',
        0xED => 'Ì',
        0xEE => 'Ó',
        0xEF => 'Ô',
        0xF0 => '\u{f8ff}',
        0xF1 => 'Ò',
        0xF2 => 'Ú',
        0xF3 => 'Û',
        0xF4 => 'Ù',
        0xF5 => 'ı',
        0xF6 => 'ˆ',
        0xF7 => '˜',
        0xF8 => '¯',
        0xF9 => '˘',
        0xFA => '˙',
        0xFB => '˚',
        0xFC => '¸',
        0xFD => '˝',
        0xFE => '˛',
        0xFF => 'ˇ',
        _ => '?',
    }
}
