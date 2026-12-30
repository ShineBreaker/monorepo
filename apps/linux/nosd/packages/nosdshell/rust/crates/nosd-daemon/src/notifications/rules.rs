//! 通知规则引擎：与 `NotificationRulesService.qml` 行为一致。
//!
//! 匹配优先级：
//! 1. `/pattern/`（长度 >= 3）：正则子集，默认大小写敏感；
//! 2. 含 `*`：通配符，大小写不敏感；
//! 3. 其它：普通子串，大小写不敏感。
//!
//! 正则由本文件内的 Thompson NFA（PikeVM 风格）线性时间执行，不使用任何
//! 回溯，因此对 `(a+)+$` 这类灾难性回溯模式也是 O(n·m) 且有界。

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexError(pub String);

impl RegexError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for RegexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegexError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shorthand {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

#[derive(Debug, Clone)]
enum ClassItem {
    Range(char, char),
    Shorthand(Shorthand),
}

#[derive(Debug, Clone)]
struct CharClass {
    dot: bool,
    negated: bool,
    items: Vec<ClassItem>,
}

impl CharClass {
    fn literal(ch: char) -> Self {
        Self {
            dot: false,
            negated: false,
            items: vec![ClassItem::Range(ch, ch)],
        }
    }

    fn any() -> Self {
        Self {
            dot: true,
            negated: false,
            items: Vec::new(),
        }
    }

    fn shorthand(shorthand: Shorthand) -> Self {
        Self {
            dot: false,
            negated: false,
            items: vec![ClassItem::Shorthand(shorthand)],
        }
    }

    fn custom(negated: bool, items: Vec<ClassItem>) -> Self {
        Self {
            dot: false,
            negated,
            items,
        }
    }

    fn matches(&self, ch: char) -> bool {
        if self.dot {
            return !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}');
        }
        let hit = self
            .items
            .iter()
            .any(|item| match item {
                ClassItem::Range(start, end) => *start <= ch && ch <= *end,
                ClassItem::Shorthand(shorthand) => match_shorthand(*shorthand, ch),
            });
        if self.negated {
            !hit
        } else {
            hit
        }
    }
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t'
            | '\n'
            | '\r'
            | '\u{000b}'
            | '\u{000c}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn match_shorthand(shorthand: Shorthand, ch: char) -> bool {
    match shorthand {
        Shorthand::Digit => ch.is_ascii_digit(),
        Shorthand::NotDigit => !ch.is_ascii_digit(),
        Shorthand::Word => ch.is_ascii_alphanumeric() || ch == '_',
        Shorthand::NotWord => !(ch.is_ascii_alphanumeric() || ch == '_'),
        Shorthand::Space => is_js_space(ch),
        Shorthand::NotSpace => !is_js_space(ch),
    }
}

#[derive(Debug, Clone)]
enum Ast {
    Empty,
    Char(CharClass),
    AssertStart,
    AssertEnd,
    Concat(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat(Box<Ast>, Quant),
}

#[derive(Debug, Clone, Copy)]
enum Quant {
    Star,
    Plus,
    Optional,
}

#[derive(Debug, Clone)]
enum Inst {
    Char(CharClass),
    Split(usize, usize),
    Jump(usize),
    AssertStart,
    AssertEnd,
    Match,
}

const MAX_DEPTH: usize = 128;

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse(&mut self) -> Result<Ast, RegexError> {
        let ast = self.parse_alt(0)?;
        if let Some(ch) = self.peek() {
            return match ch {
                ')' => Err(RegexError::new("unmatched ')'")),
                other => Err(RegexError::new(format!("unexpected character '{other}'"))),
            };
        }
        Ok(ast)
    }

    fn parse_alt(&mut self, depth: usize) -> Result<Ast, RegexError> {
        if depth > MAX_DEPTH {
            return Err(RegexError::new("pattern nesting too deep"));
        }
        let mut branches = vec![self.parse_concat(depth)?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat(depth)?);
        }
        if branches.len() == 1 {
            if let Some(ast) = branches.pop() {
                return Ok(ast);
            }
        }
        Ok(Ast::Alt(branches))
    }

    fn parse_concat(&mut self, depth: usize) -> Result<Ast, RegexError> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ')' || ch == '|' {
                break;
            }
            items.push(self.parse_repeat(depth)?);
        }
        if items.is_empty() {
            return Ok(Ast::Empty);
        }
        if items.len() == 1 {
            if let Some(ast) = items.pop() {
                return Ok(ast);
            }
        }
        Ok(Ast::Concat(items))
    }

    fn parse_repeat(&mut self, depth: usize) -> Result<Ast, RegexError> {
        let atom = self.parse_atom(depth)?;
        let quant = match self.peek() {
            Some('*') => Some(Quant::Star),
            Some('+') => Some(Quant::Plus),
            Some('?') => Some(Quant::Optional),
            _ => None,
        };
        if let Some(quant) = quant {
            self.pos += 1;
            // 懒惰量词 `*?` / `+?` / `??` 对存在性匹配等价于贪婪量词。
            if self.peek() == Some('?') {
                self.pos += 1;
            }
            return Ok(Ast::Repeat(Box::new(atom), quant));
        }
        Ok(atom)
    }

    fn parse_atom(&mut self, depth: usize) -> Result<Ast, RegexError> {
        let Some(ch) = self.next() else {
            return Err(RegexError::new("unexpected end of pattern"));
        };
        match ch {
            '(' => {
                if self.peek() == Some('?') {
                    return Err(RegexError::new("unsupported group syntax"));
                }
                let inner = self.parse_alt(depth + 1)?;
                if self.next() != Some(')') {
                    return Err(RegexError::new("unclosed group"));
                }
                Ok(inner)
            }
            '[' => self.parse_class(),
            '.' => Ok(Ast::Char(CharClass::any())),
            '^' => Ok(Ast::AssertStart),
            '$' => Ok(Ast::AssertEnd),
            '*' | '+' | '?' => Err(RegexError::new("nothing to repeat")),
            ')' => Err(RegexError::new("unmatched ')'")),
            '\\' => self.parse_escape(),
            other => Ok(Ast::Char(CharClass::literal(other))),
        }
    }

    fn parse_escape(&mut self) -> Result<Ast, RegexError> {
        let Some(ch) = self.next() else {
            return Err(RegexError::new("trailing backslash"));
        };
        match ch {
            'd' => Ok(Ast::Char(CharClass::shorthand(Shorthand::Digit))),
            'D' => Ok(Ast::Char(CharClass::shorthand(Shorthand::NotDigit))),
            'w' => Ok(Ast::Char(CharClass::shorthand(Shorthand::Word))),
            'W' => Ok(Ast::Char(CharClass::shorthand(Shorthand::NotWord))),
            's' => Ok(Ast::Char(CharClass::shorthand(Shorthand::Space))),
            'S' => Ok(Ast::Char(CharClass::shorthand(Shorthand::NotSpace))),
            'n' => Ok(Ast::Char(CharClass::literal('\n'))),
            'r' => Ok(Ast::Char(CharClass::literal('\r'))),
            't' => Ok(Ast::Char(CharClass::literal('\t'))),
            other => Ok(Ast::Char(CharClass::literal(other))),
        }
    }

    fn parse_class(&mut self) -> Result<Ast, RegexError> {
        let mut negated = false;
        if self.peek() == Some('^') {
            negated = true;
            self.pos += 1;
        }
        let mut items = Vec::new();
        loop {
            let Some(ch) = self.next() else {
                return Err(RegexError::new("unclosed character class"));
            };
            if ch == ']' {
                break;
            }
            let atom = if ch == '\\' {
                let Some(escaped) = self.next() else {
                    return Err(RegexError::new("trailing backslash in character class"));
                };
                match escaped {
                    'd' => {
                        items.push(ClassItem::Shorthand(Shorthand::Digit));
                        continue;
                    }
                    'D' => {
                        items.push(ClassItem::Shorthand(Shorthand::NotDigit));
                        continue;
                    }
                    'w' => {
                        items.push(ClassItem::Shorthand(Shorthand::Word));
                        continue;
                    }
                    'W' => {
                        items.push(ClassItem::Shorthand(Shorthand::NotWord));
                        continue;
                    }
                    's' => {
                        items.push(ClassItem::Shorthand(Shorthand::Space));
                        continue;
                    }
                    'S' => {
                        items.push(ClassItem::Shorthand(Shorthand::NotSpace));
                        continue;
                    }
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                }
            } else {
                ch
            };
            // 范围 `a-z`；`-` 后紧跟 `]` 或不存在时是字面量。
            if self.peek() == Some('-') {
                match self.chars.get(self.pos + 1).copied() {
                    Some(']') => {
                        items.push(ClassItem::Range(atom, atom));
                    }
                    Some(_) => {
                        self.pos += 1; // 跳过 '-'
                        let Some(end_raw) = self.next() else {
                            return Err(RegexError::new("unclosed character class"));
                        };
                        let end = if end_raw == '\\' {
                            let Some(escaped) = self.next() else {
                                return Err(RegexError::new(
                                    "trailing backslash in character class",
                                ));
                            };
                            match escaped {
                                'n' => '\n',
                                'r' => '\r',
                                't' => '\t',
                                other if matches!(
                                    other,
                                    'd' | 'D' | 'w' | 'W' | 's' | 'S'
                                ) =>
                                {
                                    return Err(RegexError::new(
                                        "invalid character class range endpoint",
                                    ));
                                }
                                other => other,
                            }
                        } else {
                            end_raw
                        };
                        if atom > end {
                            return Err(RegexError::new("character class range out of order"));
                        }
                        items.push(ClassItem::Range(atom, end));
                    }
                    None => {
                        return Err(RegexError::new("unclosed character class"));
                    }
                }
            } else {
                items.push(ClassItem::Range(atom, atom));
            }
        }
        Ok(Ast::Char(CharClass::custom(negated, items)))
    }
}

struct Compiler {
    program: Vec<Inst>,
}

impl Compiler {
    fn push(&mut self, inst: Inst) -> usize {
        let index = self.program.len();
        self.program.push(inst);
        index
    }

    fn emit(&mut self, ast: &Ast) -> Result<(), RegexError> {
        match ast {
            Ast::Empty => {}
            Ast::Char(class) => {
                self.push(Inst::Char(class.clone()));
            }
            Ast::AssertStart => {
                self.push(Inst::AssertStart);
            }
            Ast::AssertEnd => {
                self.push(Inst::AssertEnd);
            }
            Ast::Concat(items) => {
                for item in items {
                    self.emit(item)?;
                }
            }
            Ast::Alt(branches) => {
                if branches.is_empty() {
                    return Ok(());
                }
                let mut end_jumps = Vec::new();
                self.emit_alt(branches, 0, &mut end_jumps)?;
            }
            Ast::Repeat(inner, quant) => match quant {
                Quant::Star => {
                    let split = self.push(Inst::Split(0, 0));
                    let body = self.program.len();
                    self.emit(inner)?;
                    self.push(Inst::Jump(split));
                    let after = self.program.len();
                    if let Some(inst) = self.program.get_mut(split) {
                        *inst = Inst::Split(body, after);
                    }
                }
                Quant::Plus => {
                    let body = self.program.len();
                    self.emit(inner)?;
                    let split = self.push(Inst::Split(body, 0));
                    let after = self.program.len();
                    if let Some(inst) = self.program.get_mut(split) {
                        *inst = Inst::Split(body, after);
                    }
                }
                Quant::Optional => {
                    let split = self.push(Inst::Split(0, 0));
                    let body = self.program.len();
                    self.emit(inner)?;
                    let after = self.program.len();
                    if let Some(inst) = self.program.get_mut(split) {
                        *inst = Inst::Split(body, after);
                    }
                }
            },
        }
        Ok(())
    }

    fn emit_alt(
        &mut self,
        branches: &[Ast],
        index: usize,
        end_jumps: &mut Vec<usize>,
    ) -> Result<(), RegexError> {
        let Some(branch) = branches.get(index) else {
            return Ok(());
        };
        if index + 1 >= branches.len() {
            self.emit(branch)?;
            let end = self.program.len();
            for jump in end_jumps.iter() {
                if let Some(inst) = self.program.get_mut(*jump) {
                    *inst = Inst::Jump(end);
                }
            }
            return Ok(());
        }
        let split = self.push(Inst::Split(0, 0));
        let branch_start = self.program.len();
        self.emit(branch)?;
        let jump = self.push(Inst::Jump(0));
        end_jumps.push(jump);
        let next_start = self.program.len();
        if let Some(inst) = self.program.get_mut(split) {
            *inst = Inst::Split(branch_start, next_start);
        }
        self.emit_alt(branches, index + 1, end_jumps)
    }
}

/// 线性时间安全正则（Thompson NFA）。
#[derive(Debug, Clone)]
pub struct Regex {
    program: Vec<Inst>,
}

impl Regex {
    /// 编译正则；非法语法返回 `Err`，不会 panic。
    pub fn compile(pattern: &str) -> Result<Self, RegexError> {
        let mut parser = Parser {
            chars: pattern.chars().collect(),
            pos: 0,
        };
        let ast = parser.parse()?;
        let mut compiler = Compiler {
            program: Vec::new(),
        };
        compiler.emit(&ast)?;
        compiler.push(Inst::Match);
        Ok(Self {
            program: compiler.program,
        })
    }

    /// 是否存在匹配（等价 JS `RegExp.test`，搜索语义）。
    pub fn is_match(&self, haystack: &str) -> bool {
        let chars: Vec<char> = haystack.chars().collect();
        let len = chars.len();
        let size = self.program.len();
        if size == 0 {
            return false;
        }
        let mut visited = vec![0u32; size];
        let mut generation: u32 = 0;
        let mut raw: Vec<usize> = vec![0];
        for pos in 0..=len {
            generation = generation.wrapping_add(1);
            if generation == 0 {
                visited.fill(0);
                generation = 1;
            }
            let mut current: Vec<usize> = Vec::new();
            let mut matched = false;
            for candidate in raw.iter().copied().chain(std::iter::once(0)) {
                if add_thread(
                    &self.program,
                    candidate,
                    pos,
                    len,
                    &mut current,
                    &mut visited,
                    generation,
                ) {
                    matched = true;
                }
            }
            if matched {
                return true;
            }
            if pos == len {
                break;
            }
            let ch = chars[pos];
            raw.clear();
            for &pc in &current {
                if let Some(Inst::Char(class)) = self.program.get(pc) {
                    if class.matches(ch) {
                        raw.push(pc + 1);
                    }
                }
            }
        }
        false
    }
}

fn add_thread(
    program: &[Inst],
    start_pc: usize,
    pos: usize,
    len: usize,
    out: &mut Vec<usize>,
    visited: &mut [u32],
    generation: u32,
) -> bool {
    let mut stack = vec![start_pc];
    let mut matched = false;
    while let Some(pc) = stack.pop() {
        let Some(inst) = program.get(pc) else {
            continue;
        };
        if let Some(slot) = visited.get_mut(pc) {
            if *slot == generation {
                continue;
            }
            *slot = generation;
        } else {
            continue;
        }
        match inst {
            Inst::Jump(target) => stack.push(*target),
            Inst::Split(first, second) => {
                stack.push(*second);
                stack.push(*first);
            }
            Inst::AssertStart => {
                if pos == 0 {
                    stack.push(pc + 1);
                }
            }
            Inst::AssertEnd => {
                if pos == len {
                    stack.push(pc + 1);
                }
            }
            Inst::Match => {
                matched = true;
            }
            Inst::Char(_) => out.push(pc),
        }
    }
    matched
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleAction {
    Mute,
    Hide,
    Block,
}

impl RuleAction {
    pub fn as_str(self) -> &'static str {
        match self {
            RuleAction::Mute => "mute",
            RuleAction::Hide => "hide",
            RuleAction::Block => "block",
        }
    }

    fn from_raw(action: Option<&str>) -> Self {
        let lower = action.unwrap_or("block").to_lowercase();
        match lower.as_str() {
            "mute" => RuleAction::Mute,
            "hide" | "silence" => RuleAction::Hide,
            _ => RuleAction::Block,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub pattern: String,
    pub action: Option<String>,
}

impl Rule {
    pub fn new(pattern: impl Into<String>, action: Option<&str>) -> Self {
        Self {
            pattern: pattern.into(),
            action: action.map(str::to_owned),
        }
    }

    /// 从规则 JSON 对象提取；pattern 为空（trim 后）时返回 None。
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        let pattern = object
            .get("pattern")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if pattern.trim().is_empty() {
            return None;
        }
        let action = object
            .get("action")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        Some(Self {
            pattern: pattern.to_owned(),
            action,
        })
    }
}

/// 单条 pattern 的匹配语义。
pub fn pattern_matches(pattern: &str, haystack: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    if pattern.len() >= 3 && pattern.starts_with('/') && pattern.ends_with('/') {
        let inner = &pattern[1..pattern.len() - 1];
        match Regex::compile(inner) {
            Ok(regex) => regex.is_match(haystack),
            Err(_) => false,
        }
    } else if pattern.contains('*') {
        wildcard_match(pattern, haystack)
    } else {
        haystack.to_lowercase().contains(&pattern.to_lowercase())
    }
}

fn wildcard_match(pattern: &str, haystack: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let haystack = haystack.to_lowercase();
    let mut pos = 0usize;
    for segment in pattern.split('*') {
        if segment.is_empty() {
            continue;
        }
        let Some(found) = haystack[pos..].find(segment) else {
            return false;
        };
        pos += found + segment.len();
    }
    true
}

/// 按顺序评估规则列表，返回第一条匹配规则的动作。
pub fn evaluate(
    rules: &[Rule],
    app_name: &str,
    summary: &str,
    body: &str,
) -> Option<RuleAction> {
    let haystack = format!("{app_name} {summary} {body}");
    for rule in rules {
        if pattern_matches(&rule.pattern, &haystack) {
            return Some(RuleAction::from_raw(rule.action.as_deref()));
        }
    }
    None
}
