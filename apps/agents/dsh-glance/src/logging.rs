use log::{LevelFilter, Log, Metadata, Record};
use std::io::Write;

/// 初始化全局日志：`RUST_LOG` 取级别名（error/warn/info/debug/trace），默认 warn；
/// 开了调试模式的 `log` 开关（见 [`crate::debug`]）而又没写 `RUST_LOG` 时默认 debug。
/// 只依赖 `log` 本身，输出到 stderr，并在落笔前给凭据打码。
pub fn init() {
    let level = std::env::var_os("RUST_LOG")
        .and_then(|value| value.into_string().ok())
        .and_then(|value| parse_level(&value))
        .unwrap_or(if crate::debug::flags().log {
            LevelFilter::Debug
        } else {
            LevelFilter::Warn
        });
    // 重复初始化（例如测试里多次调用）时保留第一个 logger，不算错误。
    let _ = log::set_boxed_logger(Box::new(Logger { level }));
    log::set_max_level(level);
}

/// 兼容 `info` 与 `info,hyper=warn` 这类带过滤器的写法：只看第一段。
fn parse_level(value: &str) -> Option<LevelFilter> {
    value
        .split(',')
        .next()
        .and_then(|first| first.trim().parse().ok())
}

struct Logger {
    level: LevelFilter,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{}] {}\n",
            record.level(),
            crate::auth::redact_text(&record.args().to_string())
        );
        // 一次写入持有 stderr 的锁，多线程下不会把两行日志拼在一起。
        let _ = std::io::stderr().write_all(line.as_bytes());
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::parse_level;

    #[test]
    fn parses_the_level_and_ignores_per_crate_filters() {
        assert_eq!(parse_level("info"), Some(log::LevelFilter::Info));
        assert_eq!(
            parse_level(" info,hyper=warn "),
            Some(log::LevelFilter::Info)
        );
        assert_eq!(parse_level("trace"), Some(log::LevelFilter::Trace));
        assert_eq!(parse_level("警告"), None);
        assert_eq!(parse_level(""), None);
    }
}
