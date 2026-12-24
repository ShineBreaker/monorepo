//! 系统剪贴板粘贴：文字、文件路径与图片（图片落到临时文件后返回其路径）。
//! 只通过系统已有的 `wl-paste` / `xclip` 读取，不引入新的 Rust 依赖。

use base64::Engine as _;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

const TOOL_TIMEOUT: Duration = Duration::from_millis(750);
const WRITE_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_CLIPBOARD_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Wayland,
    X11,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardWrite {
    System,
    Osc52(String),
}

/// OSC 52 剪贴板序列（hex/base64 标准载荷），适合没有 wl-copy/xclip 的终端。
pub fn osc52_sequence(text: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    format!("\x1b]52;c;{encoded}\x1b\\")
}

fn write_to_tool(program: &str, arguments: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    };
    if stdin.write_all(text.as_bytes()).is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    drop(stdin);
    let deadline = Instant::now() + WRITE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// 写入系统剪贴板：按当前显示会话优先使用 Wayland / X11 工具，不可用或失败时回退为 OSC 52。
pub fn write_text(text: &str) -> ClipboardWrite {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
    let x11 = std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty());
    if wayland && write_to_tool("wl-copy", &[], text) {
        return ClipboardWrite::System;
    }
    if x11 && write_to_tool("xclip", &["-selection", "clipboard"], text) {
        return ClipboardWrite::System;
    }
    ClipboardWrite::Osc52(osc52_sequence(text))
}

/// 读取当前系统剪贴板；Wayland 优先，X11 作为回退。
pub fn read_clipboard() -> Option<String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
    let x11 = std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty());
    if wayland {
        if let Some(text) = read_from_backend(Backend::Wayland) {
            return Some(text);
        }
    }
    if x11 {
        if let Some(text) = read_from_backend(Backend::X11) {
            return Some(text);
        }
    }
    None
}

/// 终端 drag-and-drop / bracketed paste 常携带 `file://` URI、shell 引号或反斜杠转义的
/// 单个本地路径。仅当整段粘贴都能确认是本地路径时改写，普通文字原样保留。
pub fn normalize_pasted_text(text: &str) -> String {
    normalize_pasted_paths(text).unwrap_or_else(|| text.to_owned())
}

fn normalize_pasted_paths(text: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let mut changed = false;
    let mut paths = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(path) = file_uri_to_path(line) {
            changed = true;
            paths.push(path);
        } else if let Some(path) =
            quoted_existing_path(line).or_else(|| escaped_existing_path(line))
        {
            changed = true;
            paths.push(path);
        } else if file_like_token(line) {
            paths.push(line.to_owned());
        } else {
            return None;
        }
    }
    changed.then(|| paths.join("\n"))
}

fn file_like_token(line: &str) -> bool {
    line.starts_with('/')
        || line.starts_with("~/")
        || line.starts_with("./")
        || line.starts_with("../")
}

fn file_uri_to_path(token: &str) -> Option<String> {
    if !token.starts_with("file:") {
        return None;
    }
    let url = Url::parse(token).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

fn quoted_existing_path(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let quote = bytes[0];
    if !(quote == b'\'' || quote == b'"') || bytes[bytes.len() - 1] != quote {
        return None;
    }
    let inner = &line[1..line.len() - 1];
    Path::new(inner).exists().then(|| inner.to_owned())
}

fn escaped_existing_path(line: &str) -> Option<String> {
    if !line.contains('\\') {
        return None;
    }
    let mut output = String::with_capacity(line.len());
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        if character == '\\' {
            if let Some(next) = characters.next() {
                output.push(next);
            } else {
                output.push(character);
            }
        } else {
            output.push(character);
        }
    }
    if output == line || !Path::new(&output).exists() {
        return None;
    }
    Some(output)
}

fn read_from_backend(backend: Backend) -> Option<String> {
    let types = list_types(backend).unwrap_or_default();
    if types
        .iter()
        .any(|mime| mime.eq_ignore_ascii_case("text/uri-list"))
    {
        if let Some(bytes) = read_target(backend, "text/uri-list") {
            if let Ok(text) = String::from_utf8(bytes) {
                if let Some(paths) = normalize_pasted_paths(&text) {
                    return Some(paths);
                }
            }
        }
    }
    for image_type in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
        if types
            .iter()
            .any(|mime| mime.eq_ignore_ascii_case(image_type))
        {
            if let Some(bytes) = read_target(backend, image_type) {
                if let Some(path) = save_clipboard_image(image_type, &bytes) {
                    return Some(path);
                }
            }
        }
    }
    for text_type in [
        "text/plain;charset=utf-8",
        "text/plain;charset=UTF-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ] {
        if types
            .iter()
            .any(|mime| mime.eq_ignore_ascii_case(text_type))
        {
            if let Some(bytes) = read_target(backend, text_type) {
                if let Ok(text) = String::from_utf8(bytes) {
                    return Some(text);
                }
            }
        }
    }
    let bytes = read_default_text(backend)?;
    let text = String::from_utf8(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

fn list_types(backend: Backend) -> Option<Vec<String>> {
    let bytes = match backend {
        Backend::Wayland => run_tool("wl-paste", &["--list-types"])?,
        Backend::X11 => run_tool("xclip", &["-selection", "clipboard", "-t", "TARGETS", "-o"])?,
    };
    Some(
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

fn read_target(backend: Backend, mime: &str) -> Option<Vec<u8>> {
    match backend {
        Backend::Wayland => run_tool("wl-paste", &["--no-newline", "--type", mime]),
        Backend::X11 => run_tool("xclip", &["-selection", "clipboard", "-t", mime, "-o"]),
    }
}

fn read_default_text(backend: Backend) -> Option<Vec<u8>> {
    match backend {
        Backend::Wayland => run_tool("wl-paste", &["--no-newline"]),
        Backend::X11 => run_tool("xclip", &["-selection", "clipboard", "-o"]),
    }
}

fn save_clipboard_image(mime: &str, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => return None,
    };
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    let path = directory.join(format!(
        "dsh-glance-paste-{}-{millis}.{extension}",
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).ok()?;
    file.write_all(bytes).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn run_tool(program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout
            .by_ref()
            .take(MAX_CLIPBOARD_BYTES)
            .read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    let deadline = Instant::now() + TOOL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    }?;
    if !status.success() {
        return None;
    }
    receiver.recv_timeout(TOOL_TIMEOUT).ok()
}

#[cfg(test)]
mod tests {
    use super::{normalize_pasted_text, osc52_sequence, quoted_existing_path, write_to_tool};
    use std::time::{Duration, Instant};

    #[test]
    fn file_uri_lists_become_paths_and_plain_text_is_untouched() {
        assert_eq!(
            normalize_pasted_text("file:///tmp/a%20b.txt"),
            "/tmp/a b.txt"
        );
        assert_eq!(
            normalize_pasted_text("file:///tmp/a\nfile:///tmp/b%20c"),
            "/tmp/a\n/tmp/b c"
        );
        assert_eq!(normalize_pasted_text("hello world"), "hello world");
        assert_eq!(normalize_pasted_text("/tmp/plain path"), "/tmp/plain path");
    }

    #[test]
    fn quoted_existing_paths_are_unwrapped_only_when_they_exist() {
        let executable = std::env::current_exe().expect("current executable");
        let quoted = format!("'{}'", executable.display());
        assert_eq!(
            quoted_existing_path(&quoted),
            Some(executable.to_string_lossy().into_owned())
        );
        assert_eq!(quoted_existing_path("'not a real path'"), None);
        assert_eq!(
            normalize_pasted_text("'not a real path'"),
            "'not a real path'"
        );
    }
    #[test]
    fn osc52_sequence_carries_base64_payload_with_terminator() {
        let sequence = osc52_sequence("hello");
        assert!(sequence.starts_with("\x1b]52;c;"));
        assert!(sequence.ends_with("\x1b\\"));
        assert!(sequence.contains("aGVsbG8="));
    }

    #[test]
    fn write_to_tool_times_out_and_kills_hanging_process() {
        let started = Instant::now();
        assert!(!write_to_tool("sh", &["-c", "exec sleep 10"], "x"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
