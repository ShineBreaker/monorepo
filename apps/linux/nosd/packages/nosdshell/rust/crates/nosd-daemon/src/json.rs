//! 零依赖 JSON <-> nosd_protocol::Value 转换器。
//!
//! 用于 ctl 参数解析与 `--trace` 输出。JSON 只覆盖标准值类型：
//! 对象 -> Map、数组 -> Array、字符串 -> Text、整数 -> Unsigned/Negative、
//! 小数/指数 -> Float、布尔/空 -> Bool/Null。

use nosd_protocol::Value;

const MAX_DEPTH: usize = 64;

/// 解析 JSON 文本为协议 Value。
pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser {
        input,
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "unexpected trailing characters at byte {}",
            parser.pos
        ));
    }
    Ok(value)
}

/// 紧凑输出单行 JSON。
pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, None, 0);
    out
}

/// 缩进 2 空格输出可读 JSON。
pub fn to_pretty_string(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, Some(2), 0);
    out
}

struct Parser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(format!("nesting too deep at byte {}", self.pos));
        }
        self.skip_ws();
        let Some(byte) = self.peek() else {
            return Err(format!("unexpected end of JSON at byte {}", self.pos));
        };
        match byte {
            b'{' => self.parse_object(depth),
            b'[' => self.parse_array(depth),
            b'"' => self.parse_string().map(Value::Text),
            b't' => self.parse_literal("true", Value::Bool(true)),
            b'f' => self.parse_literal("false", Value::Bool(false)),
            b'n' => self.parse_literal("null", Value::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!(
                "unexpected character '{}' at byte {}",
                byte as char, self.pos
            )),
        }
    }

    fn parse_literal(&mut self, literal: &str, value: Value) -> Result<Value, String> {
        if self.input[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(value)
        } else {
            Err(format!("invalid literal at byte {}", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        let negative = if self.peek() == Some(b'-') {
            self.pos += 1;
            true
        } else {
            false
        };
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(format!("leading zero in number at byte {start}"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at byte {start}")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid fraction in number at byte {start}"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid exponent in number at byte {start}"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let token = &self.input[start..self.pos];
        if is_float {
            let value: f64 = token
                .parse()
                .map_err(|_| format!("invalid number '{token}' at byte {start}"))?;
            if !value.is_finite() {
                return Err(format!("number out of range '{token}' at byte {start}"));
            }
            return Ok(Value::Float(value));
        }
        if negative {
            let magnitude: u64 = token[1..]
                .parse()
                .map_err(|_| format!("integer out of range '{token}' at byte {start}"))?;
            if magnitude == 0 {
                return Ok(Value::Unsigned(0));
            }
            Ok(Value::Negative(magnitude - 1))
        } else {
            let value: u64 = token
                .parse()
                .map_err(|_| format!("integer out of range '{token}' at byte {start}"))?;
            Ok(Value::Unsigned(value))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected string at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        let mut chunk_start = self.pos;
        loop {
            let Some(byte) = self.peek() else {
                return Err(format!("unterminated string at byte {}", self.pos));
            };
            match byte {
                b'"' => {
                    out.push_str(&self.input[chunk_start..self.pos]);
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    out.push_str(&self.input[chunk_start..self.pos]);
                    self.pos += 1;
                    let Some(escape) = self.peek() else {
                        return Err(format!("unterminated escape at byte {}", self.pos));
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                if self.peek() != Some(b'\\')
                                    || self.bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return Err(format!(
                                        "missing low surrogate at byte {}",
                                        self.pos
                                    ));
                                }
                                self.pos += 2;
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(format!(
                                        "invalid low surrogate at byte {}",
                                        self.pos
                                    ));
                                }
                                0x10000
                                    + ((u32::from(first) - 0xD800) << 10)
                                    + (u32::from(second) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(format!(
                                    "unexpected low surrogate at byte {}",
                                    self.pos
                                ));
                            } else {
                                u32::from(first)
                            };
                            let Some(ch) = char::from_u32(code) else {
                                return Err(format!(
                                    "invalid unicode escape at byte {}",
                                    self.pos
                                ));
                            };
                            out.push(ch);
                        }
                        _ => return Err(format!("invalid escape at byte {}", self.pos - 1)),
                    }
                    chunk_start = self.pos;
                }
                0x00..=0x1f => {
                    return Err(format!(
                        "unescaped control character in string at byte {}",
                        self.pos
                    ));
                }
                _ => self.pos += 1,
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err(format!("truncated unicode escape at byte {}", self.pos));
        }
        let slice = &self.input[self.pos..self.pos + 4];
        let value = u16::from_str_radix(slice, 16)
            .map_err(|_| format!("invalid unicode escape at byte {}", self.pos))?;
        self.pos += 4;
        Ok(value)
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Map(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            entries.push((Value::Text(key), value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Map(entries));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }
}

fn write_value(value: &Value, out: &mut String, indent: Option<usize>, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Unsigned(n) => out.push_str(&n.to_string()),
        Value::Negative(n) => {
            let number = -1i128 - i128::from(*n);
            out.push_str(&number.to_string());
        }
        Value::Float(f) => {
            if f.is_finite() {
                out.push_str(&f.to_string());
            } else {
                // JSON 无法表示 NaN/Inf，降级为 null。
                out.push_str("null");
            }
        }
        Value::Bytes(bytes) => {
            out.push_str("\"0x");
            for byte in bytes {
                use std::fmt::Write;
                let _ = write!(out, "{byte:02x}");
            }
            out.push('"');
        }
        Value::Text(text) => write_escaped_string(text, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_indent(out, (depth + 1) * step);
                }
                write_value(item, out, indent, depth + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_indent(out, depth * step);
            }
            out.push(']');
        }
        Value::Map(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (index, (key, val)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if let Some(step) = indent {
                    out.push('\n');
                    push_indent(out, (depth + 1) * step);
                }
                write_escaped_string(&key_to_string(key), out);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_value(val, out, indent, depth + 1);
            }
            if let Some(step) = indent {
                out.push('\n');
                push_indent(out, depth * step);
            }
            out.push('}');
        }
    }
}

fn key_to_string(key: &Value) -> String {
    match key {
        Value::Text(text) => text.clone(),
        other => to_string(other),
    }
}

fn push_indent(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

fn write_escaped_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scalars_arrays_and_objects() {
        let value = parse(r#"{"a":1,"b":-2,"c":1.5,"d":true,"e":null,"f":[1,"x",[]]}"#)
            .expect("parse");
        assert_eq!(value.get("a"), Some(&Value::Unsigned(1)));
        assert_eq!(value.get("b"), Some(&Value::Negative(1)));
        assert_eq!(value.get("c"), Some(&Value::Float(1.5)));
        assert_eq!(value.get("d"), Some(&Value::Bool(true)));
        assert_eq!(value.get("e"), Some(&Value::Null));
        assert_eq!(
            value.get("f"),
            Some(&Value::Array(vec![
                Value::Unsigned(1),
                Value::Text("x".to_owned()),
                Value::Array(Vec::new()),
            ]))
        );
    }

    #[test]
    fn parses_string_escapes_and_surrogate_pairs() {
        let value = parse(r#""a\"b\\c\n\u4e2d\ud83d\ude00""#).expect("parse");
        assert_eq!(value, Value::Text("a\"b\\c\n中😀".to_owned()));
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(parse("").is_err());
        assert!(parse("01").is_err());
        assert!(parse(r#"{"a":1,}"#).is_err());
        assert!(parse(r#""\ud800""#).is_err());
        assert!(parse("1 2").is_err());
        assert!(parse("1e999").is_err());
    }

    #[test]
    fn serializes_compact_and_pretty() {
        let value = Value::object([
            ("text", Value::Text("a\n\"b\"".to_owned())),
            ("n", Value::Unsigned(7)),
            ("neg", Value::Negative(0)),
            ("arr", Value::Array(vec![Value::Bool(true), Value::Null])),
        ]);
        assert_eq!(
            to_string(&value),
            r#"{"text":"a\n\"b\"","n":7,"neg":-1,"arr":[true,null]}"#
        );
        let pretty = to_pretty_string(&value);
        assert!(pretty.contains("\n  \"text\": \"a\\n\\\"b\\\"\""));
        assert!(parse(&pretty).expect("pretty parse") == value);
    }
}
