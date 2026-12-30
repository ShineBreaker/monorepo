//! 纯 Safe Rust 模糊打分器：ASCII 大小写无关、UTF-8 字符级子串/子序列匹配。
//!
//! 打分使用整数分层模型，保证以下偏序关系稳定：
//! 精确相等 > 前缀 > 词边界连续子串 > 词首缩写 > 普通连续子串 > 分散子序列。
//! 多词查询按空白拆词后做 AND：每个词都必须命中某字段，总分是每词最佳字段加权分之和。
//!
//! 热路径使用字段元数据（掩码/权重）与文本分离的 SoA 布局，并先用 128 位 ASCII
//! 字节位图或 64 位字节布隆位图在 O(1) 内拒绝不可能命中的字段。

/// 默认返回结果上限。
pub const DEFAULT_LIMIT: usize = 50;

/// 主字段权重（1000 = 1.0），用于名称/标题。
pub const WEIGHT_PRIMARY: u32 = 1000;
/// 次字段权重（0.7），用于别名、关键词、分类标签。
pub const WEIGHT_SECONDARY: u32 = 700;
/// 辅助字段权重（0.5），用于描述、命令行、ID。
pub const WEIGHT_TERTIARY: u32 = 500;

const EXACT_SCORE: u32 = 10_000;
const PREFIX_BASE: u32 = 8_500;
const PREFIX_BONUS_MAX: u32 = 300;
const BOUNDARY_SUBSTRING_BASE: u32 = 7_000;
const ACRONYM_BASE: u32 = 6_000;
const ACRONYM_BONUS_MAX: u32 = 300;
const SUBSTRING_BASE: u32 = 5_000;
const SUBSEQUENCE_BASE: u32 = 2_500;
const SUBSEQUENCE_MAX: u32 = 4_500;
const POSITION_BONUS_MAX: u32 = 200;

/// 单个可搜索字段（公开便捷 API）：展示原文 + ASCII 小写副本 + 千分权重。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    ascii_mask: u128,
    byte_bloom: u64,
    weight: u32,
    non_empty: bool,
    raw: String,
    lower: String,
}

impl Field {
    pub fn new(text: impl Into<String>, weight: u32) -> Self {
        let raw: String = text.into();
        let lower = ascii_lower(&raw);
        let (ascii_mask, byte_bloom) = masks_for_lower(&lower);
        Self {
            ascii_mask,
            byte_bloom,
            weight,
            non_empty: !raw.is_empty(),
            lower,
            raw,
        }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn lower(&self) -> &str {
        &self.lower
    }

    pub fn weight(&self) -> u32 {
        self.weight
    }

    pub fn is_empty(&self) -> bool {
        !self.non_empty
    }

    pub(crate) fn ascii_mask(&self) -> u128 {
        self.ascii_mask
    }

    pub(crate) fn bloom(&self) -> u64 {
        self.byte_bloom
    }

    pub(crate) fn into_parts(self) -> (FieldMeta, FieldText) {
        let meta = FieldMeta {
            ascii_mask: self.ascii_mask,
            byte_bloom: self.byte_bloom,
            weight: self.weight,
            non_empty: self.non_empty,
        };
        (meta, FieldText::new(self.raw, self.lower))
    }
}

/// 字段热元数据（32 字节），供 SoA 扫描连续访问。
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldMeta {
    ascii_mask: u128,
    byte_bloom: u64,
    weight: u32,
    non_empty: bool,
}

/// 字段文本（原始大小写与 ASCII 小写副本），只在掩码过滤命中后才读取。
#[derive(Clone, Debug)]
pub(crate) struct FieldText {
    raw: String,
    lower: String,
}

impl FieldText {
    fn new(raw: String, lower: String) -> Self {
        Self { raw, lower }
    }
}

/// 预处理后的查询：空白拆词并逐词 ASCII 小写。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    terms: Vec<String>,
    /// 与 `terms` 对齐；全 ASCII 的词记录其所需 ASCII 字节位图，含非 ASCII 字符时为 `None`。
    term_masks: Vec<Option<u128>>,
    /// 与 `terms` 对齐的 64 位字节出现布隆位图，用于非 ASCII 词的 O(1) 字段拒绝。
    term_blooms: Vec<u64>,
}

impl Query {
    pub fn parse(input: &str) -> Self {
        let terms: Vec<String> = input
            .split_whitespace()
            .filter(|term| !term.is_empty())
            .map(ascii_lower)
            .collect();
        let term_masks = terms.iter().map(|term| ascii_required_mask(term)).collect();
        let term_blooms = terms.iter().map(|term| byte_bloom(term.as_bytes())).collect();
        Self {
            terms,
            term_masks,
            term_blooms,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    /// 入口级位图预筛：位图取自条目全部字段的并集，返回该查询是否仍可能命中。
    pub fn allows(&self, ascii_mask: u128, byte_bloom: u64) -> bool {
        for (mask, bloom) in self.term_masks.iter().zip(&self.term_blooms) {
            match mask {
                Some(required) => {
                    if required & !ascii_mask != 0 {
                        return false;
                    }
                }
                None => {
                    if bloom & !byte_bloom != 0 {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// 一组字段及其并集位图，供设置/Emoji 等条目做入口级快速拒绝与 SoA 打分。
#[derive(Clone, Debug, Default)]
pub struct FieldSet {
    metas: Vec<FieldMeta>,
    texts: Vec<FieldText>,
    ascii_mask: u128,
    byte_bloom: u64,
}

impl FieldSet {
    pub fn new(fields: Vec<Field>) -> Self {
        let mut metas = Vec::with_capacity(fields.len());
        let mut texts = Vec::with_capacity(fields.len());
        let mut ascii_mask = 0u128;
        let mut byte_bloom = 0u64;
        for field in fields {
            let (meta, text) = field.into_parts();
            ascii_mask |= meta.ascii_mask;
            byte_bloom |= meta.byte_bloom;
            metas.push(meta);
            texts.push(text);
        }
        Self {
            metas,
            texts,
            ascii_mask,
            byte_bloom,
        }
    }

    pub fn score(&self, query: &Query) -> Option<u64> {
        score_field_slices(
            query,
            &self.metas,
            &self.texts,
            self.ascii_mask,
            self.byte_bloom,
        )
    }
}

/// SoA 字段切片打分：应用、设置与 Emoji 的共用热路径。
pub(crate) fn score_field_slices(
    query: &Query,
    metas: &[FieldMeta],
    texts: &[FieldText],
    entry_ascii_mask: u128,
    entry_byte_bloom: u64,
) -> Option<u64> {
    if query.terms.is_empty() || !query.allows(entry_ascii_mask, entry_byte_bloom) {
        return None;
    }
    let mut total = 0u64;
    for ((term, term_mask), term_bloom) in query
        .terms
        .iter()
        .zip(&query.term_masks)
        .zip(&query.term_blooms)
    {
        let mut best: Option<u64> = None;
        for (meta, text) in metas.iter().zip(texts) {
            if !meta.non_empty {
                continue;
            }
            match term_mask {
                Some(required) => {
                    if required & !meta.ascii_mask != 0 {
                        continue;
                    }
                }
                None => {
                    if term_bloom & !meta.byte_bloom != 0 {
                        continue;
                    }
                }
            }
            let Some(raw_score) = raw_term_score_text(term, &text.raw, &text.lower) else {
                continue;
            };
            let weighted = u64::from(raw_score) * u64::from(meta.weight) / 1000;
            if best.map_or(true, |current| weighted > current) {
                best = Some(weighted);
            }
        }
        total += best?;
    }
    Some(total)
}

/// 多字段多词 AND 打分（公开便捷 API）；任一查询词无命中则返回 `None`。
///
/// 每个词在所有字段中取加权最高分，然后各词分数相加。
pub fn score_fields(query: &Query, fields: &[Field]) -> Option<u64> {
    if query.terms.is_empty() {
        return None;
    }
    let mut total = 0u64;
    for ((term, term_mask), term_bloom) in query
        .terms
        .iter()
        .zip(&query.term_masks)
        .zip(&query.term_blooms)
    {
        let mut best: Option<u64> = None;
        for field in fields {
            if !field.non_empty {
                continue;
            }
            match term_mask {
                Some(required) => {
                    if required & !field.ascii_mask != 0 {
                        continue;
                    }
                }
                None => {
                    if term_bloom & !field.byte_bloom != 0 {
                        continue;
                    }
                }
            }
            let Some(raw_score) = raw_term_score_text(term, &field.raw, &field.lower) else {
                continue;
            };
            let weighted = u64::from(raw_score) * u64::from(field.weight) / 1000;
            if best.map_or(true, |current| weighted > current) {
                best = Some(weighted);
            }
        }
        total += best?;
    }
    Some(total)
}

/// 单字段便捷入口（权重 1.0），供测试与简单调用方使用。
pub fn score_text(query: &str, text: &str) -> Option<u64> {
    let parsed = Query::parse(query);
    if parsed.is_empty() {
        return None;
    }
    score_fields(&parsed, &[Field::new(text, WEIGHT_PRIMARY)])
}

/// 按得分降序取前 `limit` 个候选；同分保持输入顺序（调用方可先做 tie-break 预排序）。
pub fn top_k<T>(mut candidates: Vec<(u64, T)>, limit: usize) -> Vec<(u64, T)> {
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.truncate(limit);
    candidates
}

fn ascii_lower(text: &str) -> String {
    let mut lower = text.to_owned();
    lower.make_ascii_lowercase();
    lower
}

fn masks_for_lower(lower: &str) -> (u128, u64) {
    let mut ascii_mask = 0u128;
    let mut byte_bloom = 0u64;
    for &byte in lower.as_bytes() {
        byte_bloom |= 1u64 << (byte & 63);
        if byte < 0x80 {
            ascii_mask |= 1u128 << byte;
        }
    }
    (ascii_mask, byte_bloom)
}

fn ascii_required_mask(term: &str) -> Option<u128> {
    let mut mask = 0u128;
    for &byte in term.as_bytes() {
        if byte >= 0x80 {
            return None;
        }
        mask |= 1u128 << byte;
    }
    Some(mask)
}

fn byte_bloom(bytes: &[u8]) -> u64 {
    let mut bloom = 0u64;
    for &byte in bytes {
        bloom |= 1u64 << (byte & 63);
    }
    bloom
}

fn raw_term_score_text(term: &str, raw: &str, lower: &str) -> Option<u32> {
    if term.is_empty() || raw.is_empty() {
        return None;
    }
    if term.is_ascii() {
        ascii_term_score(term.as_bytes(), raw, lower)
    } else {
        unicode_term_score(term, raw, lower)
    }
}

/// ASCII 查询的单遍字节打分：精确/前缀/连续子串/词首缩写/分散子序列一次扫描完成。
fn ascii_term_score(term: &[u8], raw_str: &str, lower_str: &str) -> Option<u32> {
    let bytes = lower_str.as_bytes();
    let raw = raw_str.as_bytes();
    let tlen = term.len();
    let total = bytes.len();
    if tlen == 0 || total == 0 || tlen > total {
        return None;
    }
    if bytes == term {
        return Some(EXACT_SCORE);
    }
    if bytes.starts_with(term) {
        let extra_chars = if raw_str.is_ascii() {
            total - tlen
        } else {
            lower_str.chars().count() - tlen
        };
        let bonus = PREFIX_BONUS_MAX.saturating_sub((extra_chars as u32).saturating_mul(10));
        return Some(PREFIX_BASE + bonus);
    }

    let first = term[0];
    let mut plain: Option<u32> = None;
    let mut sub_idx = 0usize;
    let mut ac_idx = 0usize;
    let mut acronym_done = false;
    let mut acronym_first: Option<u32> = None;
    let mut sub_done = false;
    let mut sub_score = SUBSEQUENCE_BASE;
    let mut sub_first: Option<u32> = None;
    let mut prev_match_idx: Option<u32> = None;
    let mut streak = 0u32;
    let mut idx = 0u32;

    for i in 0..total {
        let byte = bytes[i];
        let raw_byte = raw[i];
        let prev_raw = if i == 0 { None } else { Some(raw[i - 1]) };

        if byte == first && i + tlen <= total && &bytes[i..i + tlen] == term {
            let bonus = POSITION_BONUS_MAX.saturating_sub(idx.saturating_mul(4));
            if is_ascii_word_boundary(prev_raw, raw_byte) {
                return Some(BOUNDARY_SUBSTRING_BASE + bonus);
            }
            if plain.is_none() {
                plain = Some(SUBSTRING_BASE + bonus);
            }
        }

        if !acronym_done && byte == term[ac_idx] {
            if raw_byte.is_ascii_alphanumeric() && is_ascii_word_boundary(prev_raw, raw_byte) {
                if acronym_first.is_none() {
                    acronym_first = Some(idx);
                }
                ac_idx += 1;
                if ac_idx == tlen {
                    acronym_done = true;
                }
            }
        }
        if plain.is_none() && !acronym_done && !sub_done && byte == term[sub_idx] {
            if sub_first.is_none() {
                sub_first = Some(idx);
            }
            if is_ascii_word_boundary(prev_raw, raw_byte) {
                sub_score += 150;
            }
            if let Some(prev) = prev_match_idx {
                if prev + 1 == idx {
                    streak += 1;
                    sub_score += (streak * 80).min(400);
                } else {
                    streak = 0;
                }
            }
            prev_match_idx = Some(idx);
            sub_idx += 1;
            if sub_idx == tlen {
                sub_done = true;
            }
        }

        idx += 1;
        let remaining = total - i - 1;
        if plain.is_some() || acronym_done {
            if remaining < tlen {
                break;
            }
        } else if remaining < tlen - sub_idx {
            break;
        }
    }

    if acronym_done {
        let start = acronym_first.unwrap_or(0);
        let bonus = ACRONYM_BONUS_MAX.saturating_sub(start.saturating_mul(10));
        return Some(ACRONYM_BASE + bonus);
    }
    if let Some(score) = plain {
        return Some(score);
    }
    if sub_done {
        let start = sub_first.unwrap_or(0);
        sub_score += POSITION_BONUS_MAX.saturating_sub(start.saturating_mul(4));
        return Some(sub_score.min(SUBSEQUENCE_MAX));
    }
    None
}

/// 非 ASCII（中文/多语言）查询路径：连续子串、词首缩写与子序列走字符级逻辑。
fn unicode_term_score(term: &str, raw: &str, lower: &str) -> Option<u32> {
    if term.len() > lower.len() {
        return None;
    }
    if lower == term {
        return Some(EXACT_SCORE);
    }
    if lower.starts_with(term) {
        let extra_chars = lower.chars().count() - term.chars().count();
        let bonus = PREFIX_BONUS_MAX.saturating_sub((extra_chars as u32).saturating_mul(10));
        return Some(PREFIX_BASE + bonus);
    }
    if let Some(score) = substring_score(term, raw, lower) {
        return Some(score);
    }
    // 首字符快速拒绝：避免对不含首字符的字段做整段字符解码。
    let first_char = term.chars().next()?;
    let mut buffer = [0u8; 4];
    if !lower.contains(&*first_char.encode_utf8(&mut buffer)) {
        return None;
    }
    fuzzy_score_unicode(term, raw, lower)
}

/// 连续子串（非 ASCII 查询）：词边界命中优先于普通内部命中；越靠前分数越高。
fn substring_score(term: &str, raw: &str, lower: &str) -> Option<u32> {
    let mut best_plain: Option<u32> = None;
    for (pos, _) in lower.match_indices(term) {
        let bonus = POSITION_BONUS_MAX.saturating_sub((pos as u32).saturating_mul(4));
        if is_word_start_pos(raw, pos) {
            return Some(BOUNDARY_SUBSTRING_BASE + bonus);
        }
        if best_plain.is_none() {
            best_plain = Some(SUBSTRING_BASE + bonus);
        }
    }
    best_plain
}

/// 单次遍历同时尝试词首缩写与分散子序列，避免对不命中字段做两次扫描。
fn fuzzy_score_unicode(term: &str, raw: &str, lower: &str) -> Option<u32> {
    let mut sub_chars = term.chars();
    let mut sub_want = sub_chars.next()?;
    let mut ac_chars = term.chars();
    let mut ac_want = ac_chars.next()?;
    let mut acronym_done = false;
    let mut acronym_first: Option<u32> = None;
    let mut sub_done = false;
    let mut sub_score = SUBSEQUENCE_BASE;
    let mut sub_first: Option<u32> = None;
    let mut prev_match_idx: Option<u32> = None;
    let mut streak = 0u32;

    let mut prev_raw: Option<char> = None;
    let mut idx = 0u32;
    for (raw_ch, lower_ch) in raw.chars().zip(lower.chars()) {
        let boundary = is_word_boundary(prev_raw, Some(raw_ch));
        if !acronym_done && raw_ch.is_alphanumeric() && boundary {
            if raw_ch.to_ascii_lowercase() == ac_want {
                if acronym_first.is_none() {
                    acronym_first = Some(idx);
                }
                match ac_chars.next() {
                    Some(next) => ac_want = next,
                    None => acronym_done = true,
                }
            }
        }
        if !sub_done && lower_ch == sub_want {
            if sub_first.is_none() {
                sub_first = Some(idx);
            }
            if boundary {
                sub_score += 150;
            }
            if let Some(prev) = prev_match_idx {
                if prev + 1 == idx {
                    streak += 1;
                    sub_score += (streak * 80).min(400);
                } else {
                    streak = 0;
                }
            }
            prev_match_idx = Some(idx);
            match sub_chars.next() {
                Some(next) => sub_want = next,
                None => sub_done = true,
            }
        }
        prev_raw = Some(raw_ch);
        idx += 1;
        if acronym_done {
            break;
        }
    }

    if acronym_done {
        let start = acronym_first.unwrap_or(0);
        let bonus = ACRONYM_BONUS_MAX.saturating_sub(start.saturating_mul(10));
        return Some(ACRONYM_BASE + bonus);
    }
    if sub_done {
        let start = sub_first.unwrap_or(0);
        sub_score += POSITION_BONUS_MAX.saturating_sub(start.saturating_mul(4));
        return Some(sub_score.min(SUBSEQUENCE_MAX));
    }
    None
}

fn is_ascii_word_boundary(prev: Option<u8>, cur: u8) -> bool {
    match prev {
        None => true,
        Some(p) if p < 0x80 => {
            if !p.is_ascii_alphanumeric() {
                return true;
            }
            cur.is_ascii_uppercase() && (p.is_ascii_lowercase() || p.is_ascii_digit())
        }
        Some(_) => false,
    }
}

fn is_word_start_pos(raw: &str, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let prev = raw[..pos].chars().next_back();
    let cur = raw[pos..].chars().next();
    is_word_boundary(prev, cur)
}

fn is_word_boundary(prev: Option<char>, cur: Option<char>) -> bool {
    match prev {
        None => true,
        Some(p) if is_separator(p) => true,
        Some(p) => cur.map_or(false, |c| {
            c.is_uppercase() && (p.is_lowercase() || p.is_ascii_digit())
        }),
    }
}

fn is_separator(c: char) -> bool {
    !c.is_alphanumeric()
}
