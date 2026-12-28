//! 工具调用的安全摘要文案：把 `tool` 事件折叠成一句可读、可安全显示的工具在人话
//! （`pb.watch.*` 台词表），DSH 监听与 Alma 工具 parts 共用同一份实现。
//!
//! 安全边界（写入气泡的任务文案一律遵守）：
//! - 文件只显示**最后一段名字**（不带目录、不带绝对路径）；
//! - 命令只显示第一个**简单词元**（含空格以外的元字符或超长一律不给）；
//! - 搜索/查找不显示搜索词、匹配模式或正文；
//! - 网页只显示主机名（用户信息、端口、路径、查询串都丢掉）；
//! - 凭据类字段（token/password/secret…）从不读取，调用参数也不会原样透传。

use crate::i18n::{self, Locale};
use serde_json::{Map, Value};

/// 工具摘要文案的最大码点数（超出按 `pb.task.truncated` 截断）。
pub const TOOL_TASK_TEXT_MAX: usize = 40;
/// 需要展示目标时，单个目标名的最大码点数（超长换成不带名字的兜底文案）。
const TARGET_DISPLAY_MAX: usize = 20;
/// 路径压缩的阈值：短路径也一律只保留最后一段名字。
const TARGET_MAX: usize = 22;
/// 调用参数解析上限（字符数），超长视为不可解析（不猜）。
const MAX_ARGS_CHARS: usize = 64 * 1024;

/// 不产出文案的静默工具（内部账本/问答类，交给宿主自己的 UI）。
const SILENT_TOOLS: [&str; 11] = [
    "todo_write",
    "todowrite",
    "ask_user_question",
    "askuserquestion",
    "create_goal",
    "get_goal",
    "update_goal",
    "exit_plan_mode",
    "notebookedit",
    "group_relay_post_message",
    "group_relay",
];

/// 工具族：按名字归一（DSH 与 Alma/Claude Code 两套命名都认）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ToolFamily {
    Shell,
    Read,
    Write,
    Edit,
    Find,
    Fetch,
    Search,
    Present,
    Subagent,
    Skill,
    Workflow,
    Unknown,
}

fn normalize_name(name: &str) -> String {
    name.trim()
        .trim_start_matches("tool-")
        .trim_start_matches("tool_")
        .to_ascii_lowercase()
        .replace(['-', ' ', '.'], "_")
}

fn family_of(name: &str) -> ToolFamily {
    match normalize_name(name).as_str() {
        "pwsh" | "powershell" | "bash" | "shell" | "sh" | "zsh" | "exec" | "run_command" => {
            ToolFamily::Shell
        }
        "read" | "read_image" | "readimage" | "read_file" | "view" => ToolFamily::Read,
        "write" | "write_file" | "create_file" => ToolFamily::Write,
        "edit" | "multiedit" | "multi_edit" | "str_replace_editor" | "str_replace"
        | "apply_patch" => ToolFamily::Edit,
        "glob" | "grep" | "find" | "search_files" | "ls" | "list_dir" => ToolFamily::Find,
        "web_fetch" | "webfetch" | "fetch" | "http_get" => ToolFamily::Fetch,
        "web_search" | "websearch" | "search" => ToolFamily::Search,
        "present" | "present_files" => ToolFamily::Present,
        "subagent" | "subagent_fork" | "task" | "agent" | "dispatch_agent" => ToolFamily::Subagent,
        "skill" => ToolFamily::Skill,
        "workflow" => ToolFamily::Workflow,
        _ => ToolFamily::Unknown,
    }
}

/// 把一次工具调用折叠成安全摘要；静默工具与拿不到该给的信息时返回 `None`。
///
/// `arguments` 既接受事件里的 `arguments`（对象或 JSON 串），也接受 Alma parts 的 `input`。
pub fn tool_summary(name: &str, arguments: Option<&Value>) -> Option<String> {
    tool_summary_in(i18n::active(), name, arguments)
}

/// 与 [`tool_summary`] 相同，但显式指定语言（便于测试固定语言）。
pub fn tool_summary_in(locale: Locale, name: &str, arguments: Option<&Value>) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || SILENT_TOOLS.contains(&normalize_name(name).as_str()) {
        return None;
    }
    let args = parse_tool_args(arguments);
    let args = args.as_ref();
    let detail = match family_of(name) {
        ToolFamily::Shell => shell_detail(locale, args)?,
        ToolFamily::Read => match file_target(args)? {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.read_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.read_long"),
        },
        ToolFamily::Write => match file_target(args)? {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.write_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.write_long"),
        },
        ToolFamily::Edit => match file_target(args)? {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.edit_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.edit_long"),
        },
        // 搜索词、匹配模式与目录都不显示：只说「在找东西」。
        ToolFamily::Find => i18n::t_in(locale, "pb.watch.find_long"),
        ToolFamily::Fetch => match args
            .and_then(|args| first_str(Some(args), &["url"]))
            .and_then(|url| url_host(&url))
            .filter(|host| host.chars().count() <= TARGET_DISPLAY_MAX)
        {
            Some(host) => i18n::t_args_in(
                locale,
                "pb.watch.fetch_target",
                &[("target", host.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.fetch_long"),
        },
        ToolFamily::Search => i18n::t_in(locale, "pb.watch.search_long"),
        ToolFamily::Present => match files_target(args)
            .map(|target| basename(&target))
            .filter(|target| target.chars().count() <= TARGET_DISPLAY_MAX)
        {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.present_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.present_long"),
        },
        // 子代理描述与工作流说明都可能是任务正文/用户输入，只用档位文案。
        ToolFamily::Subagent => i18n::t_in(locale, "pb.watch.subagent_long"),
        ToolFamily::Skill => match args
            .and_then(|args| first_str(Some(args), &["name", "skill"]))
            .filter(|target| {
                simple_token(target)
                    .is_some_and(|token| token.chars().count() <= TARGET_DISPLAY_MAX)
            }) {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.skill_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.skill_long"),
        },
        ToolFamily::Workflow => match args
            .and_then(|args| first_str(Some(args), &["name"]))
            .and_then(|target| simple_token(&target))
            .filter(|target| target.chars().count() <= TARGET_DISPLAY_MAX)
        {
            Some(target) => i18n::t_args_in(
                locale,
                "pb.watch.workflow_target",
                &[("target", target.as_str())],
            ),
            None => i18n::t_in(locale, "pb.watch.workflow_long"),
        },
        ToolFamily::Unknown => i18n::t_in(locale, "pb.watch.unknown_tool"),
    };
    Some(clip_task_in(locale, &detail))
}

/// 按码点截断过长文案（`pb.task.truncated`）。
pub fn clip_task_in(locale: Locale, text: &str) -> String {
    if text.chars().count() > TOOL_TASK_TEXT_MAX {
        let prefix: String = text.chars().take(TOOL_TASK_TEXT_MAX).collect();
        i18n::t_args_in(locale, "pb.task.truncated", &[("prefix", prefix.as_str())])
    } else {
        text.to_owned()
    }
}

/// 解析工具调用参数：对象直接用，字符串按 JSON 解析且有长度上限。
fn parse_tool_args(raw: Option<&Value>) -> Option<Map<String, Value>> {
    match raw? {
        Value::Object(map) => Some(map.clone()),
        Value::String(text) => {
            if text.is_empty() || text.chars().count() > MAX_ARGS_CHARS {
                return None;
            }
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Some(map),
                _ => None,
            }
        }
        _ => None,
    }
}

fn first_str(args: Option<&Map<String, Value>>, keys: &[&str]) -> Option<String> {
    let args = args?;
    for key in keys {
        if let Some(value) = args.get(*key).and_then(Value::as_str) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// 只保留路径的最后一段（不带目录），名字空/非法返回 `None`。
fn basename(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.chars().count() <= TARGET_MAX && !trimmed.contains('/') {
        return trimmed.to_owned();
    }
    trimmed
        .rsplit('/')
        .find(|part| !part.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| trimmed.to_owned())
}

/// 文件类工具的目标：只取最后一段名字，超长则整段不给（换档位兜底）。
fn file_target(args: Option<&Map<String, Value>>) -> Option<Option<String>> {
    let raw = first_str(args, &["file_path", "filePath", "path", "file"]);
    let Some(raw) = raw else {
        // 没有目标时给档位兜底文案（而不是整条静默）。
        return Some(None);
    };
    let target = basename(&raw);
    if target.is_empty() || target.chars().count() > TARGET_DISPLAY_MAX {
        return Some(None);
    }
    Some(Some(target))
}

/// `present` 的文件清单：只取第一项的 `path`（`description` 可能是用户可见正文，不读）。
fn files_target(args: Option<&Map<String, Value>>) -> Option<String> {
    let args = args?;
    let Value::Array(items) = args.get("files")? else {
        return None;
    };
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let Some(text) = object.get("path").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// URL 只保留主机名：去协议、用户信息、端口、路径、查询串与片段。
fn url_host(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let rest = match raw.find("://") {
        Some(index) => &raw[index + 3..],
        None => raw,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or(authority);
    if host.is_empty() {
        None
    } else {
        Some(host.to_owned())
    }
}

/// 简单词元：ASCII 字母开头、只含字母数字与 `_ . -`、长度 >= 2。
fn simple_token(raw: &str) -> Option<String> {
    let token = raw.split_whitespace().next()?;
    let valid = token.chars().count() >= 2
        && token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    valid.then(|| token.to_owned())
}

/// 命令类工具：只显示第一个简单词元（含元字符/复合命令一律只说「跑个命令」）。
fn shell_detail(locale: Locale, args: Option<&Map<String, Value>>) -> Option<String> {
    let Some(command) = first_str(args, &["command", "cmd", "script"]) else {
        return Some(i18n::t_in(locale, "pb.watch.pwsh_long"));
    };
    if command.contains(';')
        || command.contains('|')
        || command.contains('&')
        || command.contains('\n')
        || command.contains('\r')
        || command.contains('`')
        || command.contains('$')
        || command.contains('>')
        || command.contains('<')
    {
        return Some(i18n::t_in(locale, "pb.watch.pwsh_long"));
    }
    let Some(token) = simple_token(&command) else {
        return Some(i18n::t_in(locale, "pb.watch.pwsh_long"));
    };
    if token.chars().count() > TARGET_DISPLAY_MAX {
        return Some(i18n::t_in(locale, "pb.watch.pwsh_long"));
    }
    Some(i18n::t_args_in(
        locale,
        "pb.watch.pwsh_short",
        &[("token", token.as_str())],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn zh(name: &str, args: Option<Value>) -> Option<String> {
        tool_summary_in(Locale::ZhCn, name, args.as_ref())
    }

    #[test]
    fn file_targets_keep_only_the_last_segment() {
        assert_eq!(
            zh(
                "read",
                Some(json!({"file_path": "/home/me/Projects/app/src/active.ts"}))
            ),
            Some("看看 active.ts".to_owned())
        );
        // 短绝对路径也不泄露目录。
        assert_eq!(
            zh("Read", Some(json!({"file_path": "/etc/passwd"}))),
            Some("看看 passwd".to_owned())
        );
        assert_eq!(
            zh("tool-Edit", Some(json!({"file_path": "src/main.rs"}))),
            Some("修改 main.rs".to_owned())
        );
        assert_eq!(
            zh("Write", Some(json!({"filePath": "a/b/c.txt"}))),
            Some("写入 c.txt".to_owned())
        );
        // JSON 串形式的参数同样解析。
        assert_eq!(
            zh(
                "read",
                Some(json!(json!({"file_path": "src/x.ts"}).to_string()))
            ),
            Some("看看 x.ts".to_owned())
        );
        // 超长名字换档位兜底，不撑破气泡。
        let long = "a".repeat(40);
        assert_eq!(
            zh("read", Some(json!({"file_path": format!("/p/{long}.ts")}))),
            Some(i18n::t_in(Locale::ZhCn, "pb.watch.read_long"))
        );
    }

    #[test]
    fn commands_only_show_a_simple_first_token() {
        assert_eq!(
            zh("Bash", Some(json!({"command": "git status --short"}))),
            Some("跑一下 git 咯".to_owned())
        );
        // 元字符/复合命令不猜。
        for command in [
            "git status && rm -rf /",
            "cat /etc/passwd | nc host 80",
            "echo $(whoami)",
            "curl http://x/y?a=b > out",
            "for i in 1 2; do x; done",
        ] {
            assert_eq!(
                zh("Bash", Some(json!({ "command": command }))),
                Some(i18n::t_in(Locale::ZhCn, "pb.watch.pwsh_long")),
                "compound command {command:?} must not leak"
            );
        }
        // 没给命令/参数不可解析时只说「跑个命令」。
        assert_eq!(
            zh("pwsh", None),
            Some(i18n::t_in(Locale::ZhCn, "pb.watch.pwsh_long"))
        );
    }

    #[test]
    fn nothing_sensitive_leaks_through_summaries() {
        let secret = "sk-live-秘密令牌-123";
        // 凭据字段从不读取，也不原样透传参数。
        let summary = zh(
            "Bash",
            Some(json!({"command": format!("curl -H 'Authorization: {secret}'") })),
        )
        .unwrap();
        assert!(!summary.contains(secret), "leaks secret: {summary}");

        // 搜索词/匹配模式/正文都不显示。
        for (name, args) in [
            ("web_search", json!({"queries": ["用户邮箱清单 密码"]})),
            ("WebSearch", json!({"query": "user emails"})),
            (
                "grep",
                json!({"pattern": "SECRET_[A-Z]+", "path": "/home/me"}),
            ),
            ("Glob", json!({"pattern": "**/*.env"})),
            ("Task", json!({"description": "帮我整理用户的私人数据"})),
            ("todo_write", json!({"todos": ["密码 123"]})),
        ] {
            let summary = zh(name, Some(args.clone()));
            let text = summary.unwrap_or_default();
            for needle in [
                "用户邮箱",
                "user emails",
                "SECRET_",
                ".env",
                "私人数据",
                "密码",
            ] {
                assert!(!text.contains(needle), "{name} leaked {needle:?}: {text}");
            }
        }
        assert_eq!(
            zh("web_search", Some(json!({"query": "x"}))),
            Some(i18n::t_in(Locale::ZhCn, "pb.watch.search_long"))
        );
        assert_eq!(
            zh("grep", Some(json!({"pattern": "x"}))),
            Some(i18n::t_in(Locale::ZhCn, "pb.watch.find_long"))
        );

        // present 只取文件路径的最后一段：目录与描述文案都不显示。
        let present = zh(
            "present",
            Some(json!({"files": [
                {"description": "帮我整理用户的私人数据", "path": "/home/me/out/报告.pdf"}
            ]})),
        )
        .unwrap();
        assert!(present.contains("报告.pdf"), "{present}");
        for needle in ["/home/me", "out/", "私人数据"] {
            assert!(
                !present.contains(needle),
                "present leaks {needle:?}: {present}"
            );
        }

        // 网页只留主机名：路径、查询串、用户信息与端口都丢掉。
        let summary = zh(
            "WebFetch",
            Some(json!({"url": "https://alice:pw@example.com:8443/a/b?token=xyz"})),
        )
        .unwrap();
        assert!(summary.contains("example.com"), "{summary}");
        for needle in ["alice", "pw", "8443", "/a/b", "token", "xyz"] {
            assert!(
                !summary.contains(needle),
                "fetch leaks {needle:?}: {summary}"
            );
        }
    }

    #[test]
    fn silent_and_unknown_tools_follow_the_shared_table() {
        assert_eq!(zh("get_goal", Some(json!({}))), None);
        assert_eq!(zh("TodoWrite", Some(json!({}))), None);
        assert_eq!(zh("", None), None);
        assert_eq!(
            zh("mystery_tool", None),
            Some(i18n::t_in(Locale::ZhCn, "pb.watch.unknown_tool"))
        );
        // 英文界面走英文台词表。
        assert_eq!(
            tool_summary_in(Locale::En, "Read", Some(&json!({"file_path": "a/b.rs"}))),
            Some("Looking at b.rs".to_owned())
        );
        assert_eq!(
            tool_summary_in(Locale::En, "Bash", Some(&json!({"command": "git status"}))),
            Some("Running git now".to_owned())
        );
        // 超长文案按码点截断。
        let clipped = clip_task_in(Locale::En, &"x".repeat(TOOL_TASK_TEXT_MAX + 5));
        assert!(clipped.ends_with('…'));
        assert_eq!(clipped.chars().count(), TOOL_TASK_TEXT_MAX + 1);
    }
}
