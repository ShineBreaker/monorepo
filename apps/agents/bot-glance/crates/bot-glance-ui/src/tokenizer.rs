//! 零依赖、零堆驻留的轻量化中英文混排分词与分句器（取代 27 MiB 常驻 + zstd 依赖的 `jieba-rs`）。
//!
//! 策略：
//! - URL、文件路径与英文/代码标识符保持整块；
//! - 连续汉字采用双向最大匹配（BiMM：正向最大匹配 + 逆向最大匹配，按总词数最少、单字最少、
//!   逆向优先消歧），静态只读词表零堆分配、零初始化耗时；
//! - 对未登录的连续两字实词保留合理边界，隔离「的/了/在/是/和/与/把/被/对/向/从/给/用」等虚词。

/// 单次最大匹配词长（字符数）。
const MAX_WORD_CHARS: usize = 4;

/// 常见汉语单字虚词/助词：切词回退时不与相邻未登录字硬拼。
fn is_function_char(c: char) -> bool {
    matches!(
        c,
        '的' | '了'
            | '着'
            | '过'
            | '地'
            | '得'
            | '在'
            | '是'
            | '和'
            | '与'
            | '及'
            | '或'
            | '而'
            | '但'
            | '却'
            | '把'
            | '被'
            | '让'
            | '给'
            | '对'
            | '向'
            | '从'
            | '到'
            | '于'
            | '为'
            | '以'
            | '用'
            | '由'
            | '按'
            | '将'
            | '也'
            | '都'
            | '就'
            | '才'
            | '又'
            | '再'
            | '还'
            | '很'
            | '太'
            | '更'
            | '最'
            | '不'
            | '没'
            | '别'
            | '会'
            | '能'
            | '要'
            | '想'
            | '说'
            | '看'
            | '做'
            | '去'
            | '来'
            | '上'
            | '下'
            | '里'
            | '中'
            | '外'
            | '前'
            | '后'
            | '左'
            | '右'
            | '这'
            | '那'
            | '哪'
            | '我'
            | '你'
            | '他'
            | '她'
            | '它'
            | '吗'
            | '呢'
            | '吧'
            | '啊'
            | '呀'
            | '哦'
            | '嘛'
            | '个'
            | '只'
            | '条'
            | '份'
            | '张'
            | '项'
            | '套'
            | '次'
            | '轮'
            | '步'
    )
}

pub fn is_han(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B73F
            | 0x2B740..=0x2B81F
            | 0x2B820..=0x2CEAF
            | 0x2CEB0..=0x2EBEF
            | 0x30000..=0x3134F
    )
}

/// 词块语义类别：区分普通词块与弱化显示的标点窄块。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Word,
    Punct,
}

/// 大爆炸分词/分句产出的单个词块。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WordToken {
    pub text: String,
    pub kind: TokenKind,
}

impl WordToken {
    pub fn word(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: TokenKind::Word,
        }
    }

    pub fn punct(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: TokenKind::Punct,
        }
    }
}

fn is_ascii_token_char(c: char) -> bool {
    c.is_ascii()
        && !c.is_whitespace()
        && !matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|'
        )
}

fn is_ascii_edge_punct(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?')
}

fn split_ascii_token(raw: &str) -> (&str, &str, &str) {
    let lead_end = if raw.starts_with("./") || raw.starts_with("../") {
        0
    } else {
        raw.find(|c: char| !is_ascii_edge_punct(c))
            .unwrap_or(raw.len())
    };
    let rest = &raw[lead_end..];
    let trail_start = rest
        .rfind(|c: char| !is_ascii_edge_punct(c))
        .map(|idx| idx + rest[idx..].chars().next().map_or(0, char::len_utf8))
        .unwrap_or(0);
    (&raw[..lead_end], &rest[..trail_start], &rest[trail_start..])
}

fn push_punct_run(run: &str, out: &mut Vec<WordToken>) {
    const MULTI_PUNCTS: &[&str] = &[
        "...", "……", "——", "---", "--", "->", "=>", "::", "==", "!=", "<=", ">=", "&&", "||",
    ];
    let mut rest = run;
    while !rest.is_empty() {
        if let Some(atom) = MULTI_PUNCTS.iter().find(|p| rest.starts_with(**p)) {
            out.push(WordToken::punct(*atom));
            rest = &rest[atom.len()..];
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if !ch.is_whitespace() {
            out.push(WordToken::punct(ch.to_string()));
        }
        rest = &rest[ch.len_utf8()..];
    }
}

/// 在静态只读词表里查词（按 UTF-8 字典序二分，O(log N)，零堆分配）。
fn in_lexicon(word: &str) -> bool {
    LEXICON.binary_search(&word).is_ok()
}

fn fmm_cut<'a>(chars: &[char], run: &'a str, offsets: &[usize]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        let max_len = (n - i).min(MAX_WORD_CHARS);
        let mut matched = None;
        for len in (2..=max_len).rev() {
            let slice = &run[offsets[i]..offsets[i + len]];
            if in_lexicon(slice) {
                matched = Some((len, slice));
                break;
            }
        }
        if let Some((len, slice)) = matched {
            out.push(slice);
            i += len;
        } else {
            out.push(&run[offsets[i]..offsets[i + 1]]);
            i += 1;
        }
    }
    out
}

fn rmm_cut<'a>(chars: &[char], run: &'a str, offsets: &[usize]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut end = chars.len();
    while end > 0 {
        let max_len = end.min(MAX_WORD_CHARS);
        let mut matched = None;
        for len in (2..=max_len).rev() {
            let start = end - len;
            let slice = &run[offsets[start]..offsets[end]];
            if in_lexicon(slice) {
                matched = Some((len, slice));
                break;
            }
        }
        if let Some((len, slice)) = matched {
            out.push(slice);
            end -= len;
        } else {
            end -= 1;
            out.push(&run[offsets[end]..offsets[end + 1]]);
        }
    }
    out.reverse();
    out
}

fn single_char_count(tokens: &[&str]) -> usize {
    tokens.iter().filter(|t| t.chars().count() == 1).count()
}

/// 连续汉字段采用 BiMM 分词；对连续两个非虚词单字合并为二字块以贴近桌面选词直觉。
fn chinese_tokens(run: &str) -> Vec<String> {
    let chars: Vec<char> = run.chars().collect();
    if chars.len() <= 1 {
        return chars.into_iter().map(|c| c.to_string()).collect();
    }
    let mut offsets = Vec::with_capacity(chars.len() + 1);
    for (byte_idx, _) in run.char_indices() {
        offsets.push(byte_idx);
    }
    offsets.push(run.len());

    let fmm = fmm_cut(&chars, run, &offsets);
    let rmm = rmm_cut(&chars, run, &offsets);
    let chosen = if fmm.len() != rmm.len() {
        if rmm.len() <= fmm.len() {
            rmm
        } else {
            fmm
        }
    } else if single_char_count(&rmm) <= single_char_count(&fmm) {
        rmm
    } else {
        fmm
    };

    // 轻度粘合未登录的相邻实词单字（如生僻专名/新词），虚词单字保持独立。
    let mut merged: Vec<String> = Vec::with_capacity(chosen.len());
    let mut i = 0;
    while i < chosen.len() {
        if chosen[i].chars().count() == 1
            && i + 1 < chosen.len()
            && chosen[i + 1].chars().count() == 1
        {
            let a = chosen[i].chars().next().unwrap_or(' ');
            let b = chosen[i + 1].chars().next().unwrap_or(' ');
            if !is_function_char(a) && !is_function_char(b) {
                let mut pair = String::with_capacity(chosen[i].len() + chosen[i + 1].len());
                pair.push_str(chosen[i]);
                pair.push_str(chosen[i + 1]);
                merged.push(pair);
                i += 2;
                continue;
            }
        }
        merged.push(chosen[i].to_owned());
        i += 1;
    }
    merged
}

/// 分词模式：URL/路径/英文标识符整块保留，连续中文由轻量 BiMM 语义切词，
/// 同时把标点符号保留为独立 [`TokenKind::Punct`] 窄块（对齐大爆炸流式阅读与局部连选体验）。
pub fn segment_word_tokens(text: &str) -> Vec<WordToken> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c.is_whitespace() {
            index += 1;
            continue;
        }
        if is_han(c) {
            let start = index;
            while index < chars.len() && is_han(chars[index]) {
                index += 1;
            }
            let run: String = chars[start..index].iter().collect();
            tokens.extend(chinese_tokens(&run).into_iter().map(WordToken::word));
            continue;
        }
        if is_ascii_token_char(c) {
            let start = index;
            while index < chars.len() && is_ascii_token_char(chars[index]) {
                index += 1;
            }
            let raw: String = chars[start..index].iter().collect();
            let (leading, core, trailing) = split_ascii_token(&raw);
            if core.chars().any(|ch| ch.is_alphanumeric()) {
                push_punct_run(leading, &mut tokens);
                tokens.push(WordToken::word(core));
                push_punct_run(trailing, &mut tokens);
            } else {
                push_punct_run(&raw, &mut tokens);
            }
            continue;
        }
        if c.is_alphanumeric() {
            let start = index;
            while index < chars.len() && !is_han(chars[index]) && chars[index].is_alphanumeric() {
                index += 1;
            }
            let run: String = chars[start..index].iter().collect();
            tokens.push(WordToken::word(run));
            continue;
        }
        let start = index;
        while index < chars.len()
            && !chars[index].is_whitespace()
            && !is_han(chars[index])
            && !is_ascii_token_char(chars[index])
            && !chars[index].is_alphanumeric()
        {
            index += 1;
        }
        let run: String = chars[start..index].iter().collect();
        push_punct_run(&run, &mut tokens);
    }
    tokens
}

/// 分词模式（文本切片便捷封装）。
pub fn segment_words(text: &str) -> Vec<String> {
    segment_word_tokens(text)
        .into_iter()
        .map(|t| t.text)
        .collect()
}

fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '；' | '.' | '!' | '?' | ';')
}

fn is_cjk_terminal(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '；')
}

fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '”' | '’' | '」' | '』' | '）' | ')' | ']' | '】' | '》' | '〉' | '…'
    )
}

fn push_sentence(out: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_owned());
    }
    current.clear();
}

/// 分句模式：按中英文句末标点与换行切成语义句子块。
pub fn segment_sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c == '\n' || c == '\r' {
            push_sentence(&mut out, &mut current);
            index += 1;
            continue;
        }
        current.push(c);
        index += 1;
        if is_sentence_end(c) {
            let mut has_cjk_terminal = is_cjk_terminal(c);
            while index < chars.len() && is_sentence_end(chars[index]) {
                let next = chars[index];
                has_cjk_terminal |= is_cjk_terminal(next);
                current.push(next);
                index += 1;
            }
            let next = chars.get(index).copied();
            let cut = has_cjk_terminal
                || next.is_none()
                || next.is_some_and(|ch| ch.is_whitespace() || is_closing_punct(ch) || is_han(ch));
            if cut {
                push_sentence(&mut out, &mut current);
            }
        }
    }
    push_sentence(&mut out, &mut current);
    out
}

/// 分句模式（带词块类型封装）。
pub fn segment_sentence_tokens(text: &str) -> Vec<WordToken> {
    segment_sentences(text)
        .into_iter()
        .map(WordToken::word)
        .collect()
}

fn is_cjk_or_fullwidth(c: char) -> bool {
    is_han(c)
        || matches!(
            c as u32,
            0x3000..=0x30FF | 0xFF00..=0xFFEF
        )
        || matches!(c, '…' | '—' | '‘' | '’' | '“' | '”' | '·')
}

fn needs_space_between(
    prev_text: &str,
    prev_kind: TokenKind,
    next_text: &str,
    next_kind: TokenKind,
) -> bool {
    let (Some(prev), Some(next)) = (prev_text.chars().last(), next_text.chars().next()) else {
        return false;
    };
    if prev.is_whitespace() || next.is_whitespace() {
        return false;
    }
    if is_cjk_or_fullwidth(prev) || is_cjk_or_fullwidth(next) {
        return false;
    }
    if next_kind == TokenKind::Punct {
        return !matches!(
            next,
            ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '(' | '[' | '{' | '\'' | '"'
        );
    }
    if prev_kind == TokenKind::Punct {
        return !matches!(prev, '(' | '[' | '{' | '`' | '\'' | '"');
    }
    true
}

/// 智能拼装选中词块：全选无损回原（保留原始换行与缩进），局部选择时正确处理中英文与标点空格。
pub fn join_selected_tokens(tokens: &[WordToken], selected: &[bool], source: &str) -> String {
    if !tokens.is_empty() && tokens.len() == selected.len() && selected.iter().all(|&s| s) {
        return source.to_owned();
    }
    let mut out = String::new();
    let mut prev: Option<(&str, TokenKind)> = None;
    for (tok, &is_sel) in tokens.iter().zip(selected.iter()) {
        if !is_sel {
            continue;
        }
        let text = tok.text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some((prev_text, prev_kind)) = prev {
            if needs_space_between(prev_text, prev_kind, text, tok.kind) {
                out.push(' ');
            }
        }
        out.push_str(text);
        prev = Some((text, tok.kind));
    }
    out
}

/// 智能拼装：英文/代码块之间补一个空格，含中文的相邻块直连。
pub fn join_tokens(tokens: &[String]) -> String {
    let wrapped: Vec<WordToken> = tokens.iter().cloned().map(WordToken::word).collect();
    let selected = vec![true; wrapped.len()];
    let mut out = String::new();
    let mut prev: Option<(&str, TokenKind)> = None;
    for (tok, _) in wrapped.iter().zip(selected.iter()) {
        let text = tok.text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some((prev_text, prev_kind)) = prev {
            if needs_space_between(prev_text, prev_kind, text, tok.kind) {
                out.push(' ');
            }
        }
        out.push_str(text);
        prev = Some((text, tok.kind));
    }
    out
}

/// 高频现代汉语 + 桌面/开发/AI 常用词静态只读表（严格按 UTF-8 字节序排列，由单测校验有序性）。
static LEXICON: &[&str] = &[
    "一下",
    "一个",
    "一些",
    "一切",
    "一半",
    "一句",
    "一定",
    "一样",
    "一点",
    "一直",
    "一起",
    "一键",
    "七点",
    "三点",
    "上下文",
    "上传",
    "上午",
    "上课",
    "下午",
    "下拉框",
    "下课",
    "下载",
    "下降",
    "不仅",
    "不会",
    "不再",
    "不可用",
    "不是",
    "不能",
    "不要",
    "不过",
    "不透明度",
    "不错",
    "专业",
    "世界",
    "东西",
    "两个",
    "两点",
    "中午",
    "中心",
    "中文",
    "中键",
    "为什么",
    "主题",
    "之前",
    "之后",
    "之间",
    "九点",
    "事件",
    "事情",
    "二十一点",
    "二十三点",
    "二十二点",
    "二十四点",
    "二十点",
    "二点",
    "五点",
    "产品",
    "亮色",
    "人工智能",
    "什么",
    "今天",
    "介绍",
    "仓库",
    "他们",
    "代码",
    "代码审查",
    "令牌",
    "以前",
    "以后",
    "任何",
    "任务",
    "优化",
    "优雅",
    "会议",
    "但是",
    "位置",
    "体积",
    "体验",
    "余额",
    "你们",
    "你好",
    "使用",
    "例如",
    "依赖",
    "保存",
    "保留",
    "信号",
    "信息",
    "修复",
    "修改",
    "偏大",
    "偏小",
    "停用",
    "傍晚",
    "像素",
    "允许",
    "兆字节",
    "克制",
    "全局",
    "全屏",
    "全选",
    "全部",
    "八点",
    "六点",
    "关于",
    "关闭",
    "其中",
    "其他",
    "其他应用",
    "其实",
    "兼容",
    "内存",
    "内存占用",
    "内容",
    "内置",
    "再试",
    "冗余",
    "写死",
    "决定",
    "准备",
    "凌晨",
    "减少",
    "几个",
    "凭据",
    "函数",
    "分区",
    "分发",
    "分句",
    "分支",
    "分析",
    "分离",
    "分类",
    "分组",
    "分词",
    "分词器",
    "分辨率",
    "分钟",
    "切换",
    "列表",
    "刚刚",
    "创建",
    "删掉",
    "删除",
    "判断",
    "刷新",
    "前天",
    "前端",
    "剪切",
    "剪贴板",
    "副本",
    "办法",
    "功能",
    "加密",
    "加载",
    "动效",
    "动画",
    "包括",
    "区域",
    "十一点",
    "十七点",
    "十三点",
    "十九点",
    "十二点",
    "十五点",
    "十倍",
    "十八点",
    "十六点",
    "十分",
    "十四点",
    "十点",
    "半点",
    "协议",
    "单击",
    "单线程",
    "单选",
    "占用",
    "卡片",
    "卡顿",
    "即时",
    "卸载",
    "压缩",
    "原则",
    "原因",
    "原始",
    "原生",
    "参数",
    "参考",
    "及时",
    "双击",
    "双进程",
    "反馈",
    "发布",
    "发现",
    "发生",
    "发送",
    "取消",
    "变得",
    "变成",
    "变更",
    "变量",
    "句子",
    "另外",
    "只能",
    "可以",
    "可用",
    "可能",
    "可读",
    "可选",
    "台词",
    "台词包",
    "右侧",
    "右键",
    "合并",
    "合成",
    "合法",
    "同学",
    "同时",
    "同步",
    "名称",
    "后天",
    "后端",
    "后续",
    "向右",
    "向左",
    "启动",
    "启用",
    "周一",
    "周三",
    "周二",
    "周五",
    "周六",
    "周四",
    "周日",
    "周末",
    "命令",
    "命令行",
    "响应",
    "哪些",
    "哪里",
    "四点",
    "回调",
    "因为",
    "固定",
    "图层",
    "图标",
    "图片",
    "圆角",
    "在线",
    "地址",
    "地方",
    "坐标",
    "基准",
    "基础",
    "增加",
    "处理",
    "复制",
    "复杂",
    "外部",
    "多少",
    "多屏",
    "多线程",
    "多语言",
    "夜里",
    "大家",
    "大小",
    "大幅",
    "大模型",
    "大爆炸",
    "大语言模型",
    "失败",
    "套件",
    "套餐",
    "她们",
    "如果",
    "子进程",
    "字体",
    "字号",
    "字段",
    "字符",
    "字节",
    "字重",
    "存在",
    "孤立",
    "学习",
    "学校",
    "它们",
    "守护进程",
    "安全",
    "安排",
    "安装",
    "完成",
    "完整",
    "定时器",
    "实心",
    "实测",
    "实现",
    "实用",
    "审查",
    "密码",
    "密钥",
    "对比",
    "对比度",
    "对话框",
    "对齐",
    "导入",
    "导出",
    "将要",
    "小时",
    "尝试",
    "尺寸",
    "层次",
    "层级",
    "展开",
    "展示",
    "属性",
    "崩溃",
    "工作",
    "工作区",
    "工作目录",
    "工具",
    "左键",
    "已经",
    "布局",
    "帧率",
    "常量",
    "常驻",
    "干净",
    "平台",
    "平时",
    "并发",
    "并行",
    "应用",
    "应用程序",
    "应该",
    "延迟",
    "建议",
    "开会",
    "开关",
    "开发",
    "开启",
    "异常",
    "异步",
    "弹出",
    "弹窗",
    "归档",
    "当前",
    "当然",
    "形态",
    "影响",
    "彻底",
    "很快",
    "很慢",
    "得到",
    "微软",
    "徽章",
    "必须",
    "忙碌",
    "快捷",
    "快捷输入",
    "快捷键",
    "快速",
    "忽略",
    "怎么",
    "怎样",
    "思维",
    "性能",
    "总结",
    "总计",
    "恢复",
    "悬停",
    "悬浮窗",
    "情况",
    "想看",
    "意见",
    "感谢",
    "成功",
    "我们",
    "或者",
    "截图",
    "所以",
    "所有",
    "手动",
    "打包",
    "打开",
    "打磨",
    "执行",
    "扩展",
    "批量",
    "折叠",
    "报告",
    "报错",
    "抽屉",
    "拆分",
    "拖动",
    "拖拽",
    "指南",
    "指针",
    "按住",
    "按钮",
    "按键",
    "按需",
    "挑选",
    "排序",
    "排查",
    "探测",
    "接口",
    "接管",
    "控制",
    "描边",
    "描述",
    "提交",
    "提升",
    "提示",
    "提醒",
    "插件",
    "搜索",
    "撤销",
    "操作",
    "操作系统",
    "支持",
    "收起",
    "改写",
    "改善",
    "改进",
    "放弃",
    "效果",
    "教程",
    "数字逻辑",
    "数据",
    "数据库",
    "数据结构",
    "整点",
    "文件",
    "文件夹",
    "文字",
    "文本",
    "文档",
    "断开",
    "方向",
    "方式",
    "方案",
    "方法",
    "无效",
    "日志",
    "日程",
    "早上",
    "早晨",
    "时候",
    "时间",
    "明天",
    "明显",
    "明暗",
    "昨天",
    "显存",
    "显示",
    "显示器",
    "晚上",
    "普通",
    "暂停",
    "暂无",
    "暗色",
    "更大",
    "更好",
    "更小",
    "更少",
    "更快",
    "更新",
    "最大",
    "最小",
    "最新",
    "最近",
    "有效",
    "有点",
    "朋友",
    "服务",
    "服务器",
    "本地",
    "本机",
    "机会",
    "机器学习",
    "权限",
    "条件",
    "来源",
    "来自",
    "极简",
    "构建",
    "架构",
    "标准",
    "标点",
    "标题",
    "校验",
    "核心",
    "桌面宠物",
    "检查",
    "检测",
    "模块",
    "模型",
    "模式",
    "模板",
    "模糊",
    "正在",
    "正常",
    "步骤",
    "每个",
    "比较",
    "毛玻璃",
    "气泡",
    "没有",
    "没有任何",
    "注册",
    "注销",
    "活跃",
    "流畅",
    "浅色",
    "测试",
    "浏览器",
    "浮层",
    "润色",
    "深度学习",
    "深色",
    "混乱",
    "清晨",
    "清晰",
    "清理",
    "清空",
    "渲染",
    "源代码",
    "滑块",
    "滚轮",
    "满额",
    "点击",
    "热区",
    "热生效",
    "焦点",
    "然后",
    "版本",
    "特别",
    "状态",
    "状态栏",
    "独立",
    "环境",
    "环境变量",
    "现在",
    "理解",
    "生成",
    "生效",
    "生活",
    "用于",
    "用户",
    "界面",
    "留白",
    "瘦身",
    "登录",
    "百分比",
    "目前",
    "目录",
    "目标",
    "直接",
    "直觉",
    "相关",
    "相同",
    "相对",
    "看到",
    "看看",
    "真实",
    "睡觉",
    "短句",
    "短按",
    "硬盘",
    "确定",
    "确实",
    "确认",
    "磁盘",
    "神经网络",
    "移出",
    "稍微",
    "空白",
    "空闲",
    "空间",
    "窗口",
    "立即",
    "端口",
    "等待",
    "筛选",
    "简介",
    "简体中文",
    "简洁",
    "类似",
    "类型",
    "粗糙",
    "粘贴",
    "精简",
    "精致",
    "系统",
    "素材",
    "约束",
    "组件",
    "组织",
    "细节",
    "结巴",
    "结构",
    "结果",
    "绘制",
    "绝对",
    "统计",
    "继续",
    "维护",
    "缓冲",
    "缓冲区",
    "缓存",
    "编码",
    "编译",
    "编辑",
    "缩放",
    "缩略图",
    "缺失",
    "网络",
    "置顶",
    "置顶层",
    "翻倍",
    "翻译",
    "老师",
    "考试",
    "而且",
    "耗尽",
    "聚焦",
    "脚本",
    "自动",
    "自定义",
    "自己",
    "自然",
    "自然语言",
    "舒适",
    "菜单",
    "虽然",
    "表情",
    "表情包",
    "裁剪",
    "覆盖",
    "覆盖层",
    "规范",
    "视觉",
    "角色",
    "解决",
    "解压",
    "解析",
    "解码",
    "解释",
    "触发",
    "警告",
    "计划",
    "计算",
    "认证",
    "讨论",
    "训练",
    "记录",
    "记忆",
    "设备",
    "设置",
    "设置中心",
    "设置页",
    "设计",
    "证书",
    "识别",
    "诊断",
    "词典",
    "词块",
    "详情",
    "说明",
    "请求",
    "读取",
    "调度",
    "调整",
    "调研",
    "调试",
    "账号",
    "账户",
    "质量",
    "资源",
    "跟随",
    "路径",
    "跳动",
    "轻松",
    "轻量",
    "输入",
    "输入框",
    "输入法",
    "输出",
    "边框",
    "边界",
    "迁移",
    "过滤",
    "运行",
    "还是",
    "还要",
    "这是",
    "进度",
    "进度条",
    "进程",
    "进行",
    "进行中",
    "远程",
    "连接",
    "连续",
    "退出",
    "适配",
    "选择",
    "选项",
    "透明度",
    "通用",
    "通知",
    "通知栏",
    "通过",
    "逻辑",
    "遗留",
    "部署",
    "配置",
    "配置文件",
    "配色",
    "醒来",
    "采用",
    "里程碑",
    "重做",
    "重启",
    "重复",
    "重新",
    "重构",
    "重置",
    "重要",
    "重试",
    "重连",
    "错误",
    "键盘",
    "长句子",
    "长按",
    "问题",
    "间距",
    "阈值",
    "队列",
    "阴影",
    "阶段",
    "阻塞",
    "限制",
    "随时",
    "隐藏",
    "隔离",
    "零点",
    "需要",
    "静默",
    "非常",
    "非法",
    "非阻塞",
    "面板",
    "页面",
    "顶部",
    "项目",
    "预约",
    "预览",
    "颜色",
    "额度",
    "风格",
    "飙升",
    "验收",
    "验证",
    "黑话",
    "默认",
    "鼠标",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexicon_is_strictly_sorted_for_binary_search() {
        for pair in LEXICON.windows(2) {
            assert!(
                pair[0] < pair[1],
                "LEXICON out of order or duplicate: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn segments_mixed_chinese_english_and_urls() {
        let words = segment_words(
            "请帮我测试大爆炸弹窗的内存占用 https://example.com/a/b 以及 Cargo.toml 配置",
        );
        assert!(words.contains(&"大爆炸".to_owned()), "{words:?}");
        assert!(words.contains(&"弹窗".to_owned()), "{words:?}");
        assert!(words.contains(&"内存占用".to_owned()), "{words:?}");
        assert!(
            words.contains(&"https://example.com/a/b".to_owned()),
            "{words:?}"
        );
        assert!(words.contains(&"Cargo.toml".to_owned()), "{words:?}");
    }

    #[test]
    fn separates_clock_phrases_and_keeps_non_ascii_words() {
        assert_eq!(
            segment_words("今天下午三点开会"),
            ["今天", "下午", "三点", "开会"]
        );
        assert_eq!(
            segment_words("明天上午十一点上课"),
            ["明天", "上午", "十一点", "上课"]
        );
        assert_eq!(
            segment_words("こんにちは 世界 Привет"),
            ["こんにちは", "世界", "Привет"]
        );
    }

    #[test]
    fn segments_sentences_and_joins_intelligently() {
        let sentences = segment_sentences("第一句。第二句！\nHello world. Next one.");
        assert_eq!(
            sentences,
            vec!["第一句。", "第二句！", "Hello world.", "Next one."]
        );
        assert_eq!(
            join_tokens(&["Hello".into(), "world".into(), "你好".into(), "世界".into()]),
            "Hello world你好世界"
        );
    }

    #[test]
    fn preserves_punctuation_tokens_and_joins_subsets_naturally() {
        let tokens = segment_word_tokens("1. 气泡错乱 (07c965d4)，Hello, world!");
        assert!(tokens.contains(&WordToken::word("1")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct(".")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct("(")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::word("07c965d4")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct(")")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct("，")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct(",")), "{tokens:?}");
        assert!(tokens.contains(&WordToken::punct("!")), "{tokens:?}");

        let sample = vec![
            WordToken::word("Hello"),
            WordToken::punct(","),
            WordToken::word("world"),
            WordToken::punct("!"),
        ];
        assert_eq!(
            join_selected_tokens(&sample, &[true, true, true, false], "src"),
            "Hello, world"
        );

        let parens = vec![
            WordToken::punct("("),
            WordToken::word("07c965d4"),
            WordToken::punct(")"),
        ];
        assert_eq!(
            join_selected_tokens(&parens, &[true, true, true], "src"),
            "src"
        );
        assert_eq!(
            join_selected_tokens(
                &[
                    WordToken::word("prefix"),
                    WordToken::punct("("),
                    WordToken::word("07c965d4"),
                    WordToken::punct(")"),
                ],
                &[false, true, true, true],
                "src"
            ),
            "(07c965d4)"
        );

        let rel_path = segment_word_tokens("运行 ./scripts/check.sh 和 v1.2.3.");
        assert!(
            rel_path.contains(&WordToken::word("./scripts/check.sh")),
            "{rel_path:?}"
        );
        assert!(
            rel_path.contains(&WordToken::word("v1.2.3")),
            "{rel_path:?}"
        );
        assert_eq!(rel_path.last(), Some(&WordToken::punct(".")));
    }
}
