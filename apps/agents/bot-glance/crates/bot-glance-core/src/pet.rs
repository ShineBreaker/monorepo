//! dsh-pet 配置链里与 UI 无关的基础类型与文本工具（PetRoots、JSONC 清理、pet id 规则）。

use crate::i18n::LocalizedMessage;
use std::path::{Path, PathBuf};

/// 宠物 id 最大长度（JS UTF-16 码元数）。
pub const MAX_PET_ID_LENGTH: usize = 64;

/// 配置读取的两个根目录。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PetRoots {
    pub package_root: PathBuf,
    pub user_root: PathBuf,
}

/// `user_root` = 非空 `DSH_PET_DATA_DIR`，否则 `${dsh.home}/dsh-pet`。
pub fn user_root(dsh_home: &Path, dsh_pet_data_dir: Option<&str>) -> PathBuf {
    if let Some(dir) = dsh_pet_data_dir.filter(|value| !value.trim().is_empty()) {
        return PathBuf::from(dir);
    }
    dsh_home.join("dsh-pet")
}

/// 用户主配置文件：优先 `main-config.jsonc`，仅当 `.jsonc` 不存在时回落旧名 `.json`。
pub fn effective_user_file(roots: &PetRoots) -> Option<PathBuf> {
    let jsonc = roots.user_root.join("main-config.jsonc");
    if jsonc.exists() {
        return Some(jsonc);
    }
    let legacy = roots.user_root.join("main-config.json");
    if legacy.exists() {
        return Some(legacy);
    }
    None
}

/// 去掉 JSONC 的 `//` 行注释、`/* */` 块注释和尾逗号；字符串里的内容原样保留。
///
/// 上游 dsh-pet 只剥注释、不支持尾逗号；本函数保留 M9.1 已测试的「剥尾逗号」超集行为。
/// 未闭合块注释与非法 JSON 由调用方判定为解析失败。
pub fn strip_jsonc(input: &str) -> Result<String, LocalizedMessage> {
    let bytes = input.as_bytes();
    let mut stripped = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            stripped.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
        } else if byte == b'"' {
            in_string = true;
            stripped.push(byte);
            index += 1;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            // 行注释换一个空格，换行原样保留（与上游 stripJsonc 同口径）。
            stripped.push(b' ');
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                index += 1;
            }
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            let start = index;
            index += 2;
            let mut closed = false;
            while index + 1 < bytes.len() {
                if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                    index += 2;
                    closed = true;
                    break;
                }
                index += 1;
            }
            if !closed {
                return Err(
                    LocalizedMessage::new("pb.config.unterminated_block_comment")
                        .text("start", start.to_string()),
                );
            }
            // 块注释保留 \r\n，其余字符换成空格，避免相邻 token 被粘在一起。
            for &comment_byte in &bytes[start..index] {
                if comment_byte == b'\r' || comment_byte == b'\n' {
                    stripped.push(comment_byte);
                } else {
                    stripped.push(b' ');
                }
            }
        } else {
            stripped.push(byte);
            index += 1;
        }
    }
    let text = String::from_utf8(stripped).expect("JSONC stripping keeps valid UTF-8");
    Ok(remove_trailing_commas(&text))
}

/// 删除对象/数组闭合符前的尾逗号；只处理字符串之外的位置。
fn remove_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            output.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            output.push(byte);
            index += 1;
            continue;
        }
        if byte == b',' {
            let mut lookahead = index + 1;
            while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                lookahead += 1;
            }
            if matches!(bytes.get(lookahead), Some(b'}' | b']')) {
                index += 1;
                continue;
            }
        }
        output.push(byte);
        index += 1;
    }
    String::from_utf8(output).expect("trailing comma removal keeps valid UTF-8")
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// dsh-pet 的 pet id 规则：非空、UTF-16 长度 ≤64、不含 `/ \ :` 与控制字符、不是 `.`/`..`。
pub fn is_valid_pet_id(id: &str) -> bool {
    if id == "." || id == ".." {
        return false;
    }
    if id.is_empty() || utf16_len(id) > MAX_PET_ID_LENGTH {
        return false;
    }
    !id.chars()
        .any(|ch| matches!(ch, '/' | '\\' | ':' | '\u{0}'..='\u{1f}'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use serde_json::json;

    fn temp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "bot-glance-core-pet-test-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn strip_jsonc_cleans_comments_and_trailing_commas_without_touching_strings() {
        let source = "{\n  // 行注释\n  \"url\": \"http://example.test/a//b\",\n  \"escaped\": \"quote \\\" /* still a string */ // also\",\n  /* 块注释\n     跨行 */\n  \"animations\": {\n    \"idle\": [\"待机呼吸休闲\", \"第二段\",],\n  },\n}\n";
        let cleaned = strip_jsonc(source).expect("cleaned JSONC parses");
        let value: serde_json::Value = serde_json::from_str(&cleaned).expect("valid JSON");
        assert_eq!(value["url"], "http://example.test/a//b");
        assert_eq!(value["escaped"], "quote \" /* still a string */ // also");
        assert_eq!(
            value["animations"]["idle"],
            json!(["待机呼吸休闲", "第二段"])
        );
        // CRLF / CR / 文件尾行注释
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(
                &strip_jsonc("// a\r\n{\"a\": 1} // tail").unwrap()
            )
            .unwrap()["a"],
            1
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&strip_jsonc("// a\r{\"a\": 2}").unwrap())
                .unwrap()["a"],
            2
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&strip_jsonc("{\"a\": 3} // eof").unwrap())
                .unwrap()["a"],
            3
        );
        // 未闭合块注释报错
        assert!(strip_jsonc("{ \"a\": 1 /* never closed").is_err());
        // 块注释替换成空格，不会把相邻 token 粘成新数字
        assert!(
            serde_json::from_str::<serde_json::Value>(&strip_jsonc("1/*x*/2").unwrap()).is_err()
        );
    }

    #[test]
    fn strip_jsonc_error_renders_bilingually() {
        let source = "{ \"a\": 1 /* never closed";
        let start = source.find("/*").unwrap();
        let err = strip_jsonc(source).expect_err("unterminated block comment");
        assert_eq!(
            err.render(Locale::ZhCn),
            format!("JSONC 块注释未闭合（起始字节 {start}）")
        );
        assert_eq!(
            err.render(Locale::En),
            format!("unterminated JSONC block comment at byte {start}")
        );
    }

    #[test]
    fn user_root_prefers_non_empty_data_dir_and_effective_user_file_falls_back() {
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), None),
            PathBuf::from("/home/x/.dsh/dsh-pet")
        );
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), Some("")),
            PathBuf::from("/home/x/.dsh/dsh-pet")
        );
        assert_eq!(
            user_root(Path::new("/home/x/.dsh"), Some("/tmp/data")),
            PathBuf::from("/tmp/data")
        );

        let base = temp_dir();
        let roots = PetRoots {
            package_root: base.join("pkg"),
            user_root: base.join("user"),
        };
        assert_eq!(effective_user_file(&roots), None);
        std::fs::create_dir_all(&roots.user_root).unwrap();
        std::fs::write(roots.user_root.join("main-config.json"), "{}").unwrap();
        assert_eq!(
            effective_user_file(&roots),
            Some(roots.user_root.join("main-config.json"))
        );
        std::fs::write(roots.user_root.join("main-config.jsonc"), "{}").unwrap();
        assert_eq!(
            effective_user_file(&roots),
            Some(roots.user_root.join("main-config.jsonc"))
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pet_id_rules_match_upstream() {
        assert!(is_valid_pet_id("main"));
        assert!(is_valid_pet_id("蓝毛小女仆"));
        assert!(is_valid_pet_id(&"a".repeat(64)));
        assert!(is_valid_pet_id("a.b"));
        assert!(is_valid_pet_id("a\u{7f}"));
        let emoji_boundary = "😀".repeat(32); // 64 UTF-16 码元
        assert!(is_valid_pet_id(&emoji_boundary));
        for invalid in [
            "",
            &"a".repeat(65),
            ".",
            "..",
            "a/b",
            "a\\b",
            "a:b",
            "a\0b",
            "a\nb",
            &"😀".repeat(33),
        ] {
            assert!(!is_valid_pet_id(invalid), "{invalid:?}");
        }
    }
}
