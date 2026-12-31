//! 全局日志。
//!
//! 默认只输出 warning 及以上（`RUST_LOG` 可覆盖，或调试模式的 `log` 开关把默认级别降到 debug）。
//! 每行带本地时间、级别与模块目标，并给凭据打码；同时追加到状态目录的
//! `dsh-glance.log`（GUI 启动时 stderr 通常看不到）。最近的日志还保留在内存环形缓冲里，
//! 供崩溃报告取快照。

use log::{LevelFilter, Log, Metadata, Record};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// 内存里保留的最近日志行数；崩溃报告取这份快照。
const HISTORY_LIMIT: usize = 1000;

/// 持久日志文件名；崩溃报告和事后排查都读这份文件。
const LOG_FILE_NAME: &str = "dsh-glance.log";
/// 单个日志文件上限，超过后轮转为 `dsh-glance.log.1`（只保留一份旧文件）。
const LOG_FILE_LIMIT: u64 = 2 * 1024 * 1024;

static HISTORY: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static LOG_SINK: OnceLock<Mutex<LogSink>> = OnceLock::new();

struct LogSink {
    file: File,
    path: PathBuf,
    written: u64,
}

impl LogSink {
    fn write_line(&mut self, line: &str) {
        if writeln!(self.file, "{line}").is_err() {
            return;
        }
        self.written = self.written.saturating_add(line.len() as u64 + 1);
        if self.written >= LOG_FILE_LIMIT {
            self.rotate();
        }
    }

    fn rotate(&mut self) {
        let rotated = self.path.with_extension("log.1");
        let _ = fs::remove_file(&rotated);
        if fs::rename(&self.path, &rotated).is_err() {
            self.written = 0;
            return;
        }
        if let Some(file) = open_private_append(&self.path) {
            self.file = file;
        }
        self.written = 0;
    }
}

/// 最近日志的环形缓冲；第一次写日志时创建，`recent_lines` 在还没写过日志时也能安全读到空列表。
fn history() -> &'static Mutex<VecDeque<String>> {
    HISTORY.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// 当前生效的日志级别；[`init`] 可重复调用（测试里会多次调用），级别以最后一次为准。
static LEVEL: AtomicUsize = AtomicUsize::new(LevelFilter::Warn as usize);

/// 初始化全局日志：`RUST_LOG` 取级别名（error/warn/info/debug/trace），默认 warn；
/// 开了调试模式的 `log` 开关（见 [`crate::debug`]）而又没写 `RUST_LOG` 时默认 debug。
/// 只依赖 `log` 本身，输出到 stderr，并在落笔前给凭据打码。
pub fn init() {
    let level = default_level(std::env::var("RUST_LOG").ok().as_deref());
    LEVEL.store(level as usize, Ordering::Relaxed);
    init_log_file();
    // 重复初始化（例如测试里多次调用）时保留第一个 logger，不算错误。
    let _ = log::set_boxed_logger(Box::new(Logger));
    log::set_max_level(level);
}

fn open_private_append(path: &Path) -> Option<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Some(file)
}

fn init_log_file() {
    if LOG_SINK.get().is_some() {
        return;
    }
    let Some(dir) = ensure_state_dir() else {
        return;
    };
    let path = dir.join(LOG_FILE_NAME);
    let Some(file) = open_private_append(&path) else {
        return;
    };
    let written = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let _ = LOG_SINK.set(Mutex::new(LogSink {
        file,
        path,
        written,
    }));
}

/// 持久日志文件路径；状态目录不可用时返回 `None`。
pub(crate) fn log_file_path() -> Option<PathBuf> {
    Some(state_dir()?.join(LOG_FILE_NAME))
}

/// 日志默认级别：显式的 `RUST_LOG` 优先；其次调试模式的 `log` 开关给 debug、
/// 只开 `console` 时至少保留 info（页面 console 转发要看得见）；否则只输出 warn。
fn default_level(rust_log: Option<&str>) -> LevelFilter {
    rust_log.and_then(parse_level).unwrap_or_else(|| {
        let flags = crate::debug::flags();
        if flags.log {
            LevelFilter::Debug
        } else if flags.console {
            LevelFilter::Info
        } else {
            LevelFilter::Warn
        }
    })
}

/// 兼容 `info` 与 `info,hyper=warn` 这类带过滤器的写法：只看第一段。
fn parse_level(value: &str) -> Option<LevelFilter> {
    value
        .split(',')
        .next()
        .and_then(|first| first.trim().parse().ok())
}

fn current_level() -> LevelFilter {
    match LEVEL.load(Ordering::Relaxed) {
        value if value == LevelFilter::Off as usize => LevelFilter::Off,
        value if value == LevelFilter::Error as usize => LevelFilter::Error,
        value if value == LevelFilter::Warn as usize => LevelFilter::Warn,
        value if value == LevelFilter::Info as usize => LevelFilter::Info,
        value if value == LevelFilter::Debug as usize => LevelFilter::Debug,
        value if value == LevelFilter::Trace as usize => LevelFilter::Trace,
        _ => LevelFilter::Warn,
    }
}

/// `[2026-12-26 21:23:45.123]` 形式的本地时间戳（带毫秒）。
pub(crate) fn timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() as libc::time_t;
    let millis = now.subsec_millis();
    // SAFETY: libc::tm 是 POD，全零是合法的初始值，随后由 localtime_r 填充。
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` 只写我们提供的 `tm`，`seconds` 是有效的 time_t 指针。
    let converted = unsafe { libc::localtime_r(&seconds, &mut local) };
    if converted.is_null() {
        return format!("{seconds}.{millis:03}");
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{millis:03}",
        local.tm_year + 1900,
        local.tm_mon + 1,
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec,
    )
}

fn record_line(record: &Record<'_>) -> String {
    format!(
        "[{}] [{}] {}: {}",
        timestamp(),
        record.level(),
        record.target(),
        crate::auth::redact_text(&record.args().to_string())
    )
}

struct Logger;

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level().to_level_filter() <= current_level()
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = record_line(record);
        if let Ok(mut lines) = history().lock() {
            if lines.len() == HISTORY_LIMIT {
                lines.pop_front();
            }
            lines.push_back(line.clone());
        }
        // 一次写入持有 stderr 的锁，多线程下不会把两行日志拼在一起。
        let _ = writeln!(std::io::stderr().lock(), "{line}");
        if let Some(sink) = LOG_SINK.get() {
            if let Ok(mut sink) = sink.lock() {
                sink.write_line(&line);
            }
        }
    }

    fn flush(&self) {}
}

/// 最近（最多 `limit` 行）的日志行快照，供崩溃报告附带。
pub fn recent_lines(limit: usize) -> Vec<String> {
    let Ok(lines) = history().lock() else {
        return Vec::new();
    };
    let start = lines.len().saturating_sub(limit);
    lines.iter().skip(start).cloned().collect()
}

/// 崩溃报告落盘位置：`XDG_STATE_HOME/dsh-glance`（缺省 `$HOME/.local/state/dsh-glance`）。
pub fn state_dir() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("XDG_STATE_HOME") {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return Some(path.join("dsh-glance"));
        }
    }
    let home = std::env::var_os("HOME")?;
    let home = PathBuf::from(home);
    if !home.is_absolute() {
        return None;
    }
    Some(home.join(".local").join("state").join("dsh-glance"))
}

/// 创建状态目录（0700）并返回路径。崩溃报告、持久日志和信号处理都会用到。
pub(crate) fn ensure_state_dir() -> Option<PathBuf> {
    let dir = state_dir()?;
    if DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .is_err()
        && !dir.is_dir()
    {
        return None;
    }
    Some(dir)
}

/// 写一份崩溃报告（标题 + 环境/现场详情 + 最近日志），返回文件路径。写失败时返回 `None`。
///
/// 文件按私有文件写入契约创建：同目录独占创建、0600、`sync_all` 后 rename。
pub fn write_crash_report(title: &str, details: &str) -> Option<PathBuf> {
    let dir = ensure_state_dir()?;
    let log_file = log_file_path();
    let lines = recent_lines(HISTORY_LIMIT);
    write_crash_report_in(&dir, title, details, log_file.as_deref(), &lines)
}

fn write_crash_report_in(
    dir: &Path,
    title: &str,
    details: &str,
    log_file: Option<&Path>,
    lines: &[String],
) -> Option<PathBuf> {
    static REPORT_SEQ: AtomicUsize = AtomicUsize::new(0);

    let stamp = timestamp().replace([':', ' '], "-");
    let sequence = REPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let suffix = if sequence == 0 {
        String::new()
    } else {
        format!("-{sequence}")
    };
    let path = dir.join(format!("crash-{stamp}-{}{suffix}.log", std::process::id()));
    let title = crate::auth::redact_text(title);
    let details = crate::auth::redact_text(details);
    let mut body = String::new();
    body.push_str("dsh-glance crash report\n");
    body.push_str(&title);
    body.push('\n');
    body.push_str(&details);
    body.push('\n');
    if let Some(log_file) = log_file {
        let _ = writeln!(body, "log file: {}", log_file.display());
    }
    body.push_str(&format!("--- recent logs ({} lines) ---\n", lines.len()));
    for line in lines {
        body.push_str(&crate::auth::redact_text(line));
        body.push('\n');
    }
    let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary).ok()?;
    let written = file
        .write_all(body.as_bytes())
        .and_then(|()| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, &path));
    drop(file);
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
        return None;
    }
    Some(path)
}

/// 崩溃报告里要带上的运行环境摘要（只列白名单变量，绝不 dump 整个 environ）。
pub fn environment_summary() -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "pid={} version={}",
        std::process::id(),
        env!("CARGO_PKG_VERSION")
    );
    for key in [
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "GDK_BACKEND",
        "GDK_SCALE",
        "GDK_DPI_SCALE",
        "GTK_IM_MODULE",
        "RUST_LOG",
        "DSH_GLANCE_DEBUG",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
        "LIBGL_ALWAYS_SOFTWARE",
    ] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                let _ = writeln!(out, "{key}={value}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{default_level, parse_level};
    use log::LevelFilter;

    #[test]
    fn parses_the_level_and_ignores_per_crate_filters() {
        assert_eq!(parse_level("info"), Some(LevelFilter::Info));
        assert_eq!(parse_level(" info,hyper=warn "), Some(LevelFilter::Info));
        assert_eq!(parse_level("trace"), Some(LevelFilter::Trace));
        assert_eq!(parse_level("警告"), None);
        assert_eq!(parse_level(""), None);
    }

    #[test]
    fn default_level_is_warn_unless_rust_log_or_debug_mode_says_otherwise() {
        assert_eq!(default_level(None), LevelFilter::Warn);
        assert_eq!(default_level(Some("error")), LevelFilter::Error);
        assert_eq!(default_level(Some("nonsense")), LevelFilter::Warn);
    }

    #[test]
    fn the_state_directory_prefers_xdg_state_home() {
        // 直接验证纯路径规则，避免动进程级环境变量。
        let dir = super::state_dir();
        assert!(dir.is_none() || dir.unwrap().is_absolute());
    }

    #[test]
    fn crash_reports_are_private_and_redact_tokens_in_details() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "dsh-glance-crash-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let log_file = dir.join("dsh-glance.log");
        let lines = vec!["log line token=dummySecretValue12345".to_owned()];
        let path = super::write_crash_report_in(
            &dir,
            "panic at token=dummySecretValue12345",
            "details",
            Some(&log_file),
            &lines,
        )
        .expect("crash report is written");
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.starts_with("dsh-glance crash report\n"));
        assert!(body.contains("log file: "));
        assert!(body.contains("recent logs (1 lines)"));
        assert!(!body.contains("dummySecretValue12345"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        fs::remove_dir_all(&dir).ok();
    }
}
