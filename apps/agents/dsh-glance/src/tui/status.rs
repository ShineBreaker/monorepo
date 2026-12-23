//! OSC 7501 门控与 stdout 写出；只允许主事件循环线程在帧 flush 后调用。

use super::osc7501::{supports_program_status, STATUS_ENV};
use std::io::{self, IsTerminal, Write};

pub struct StatusEmitter {
    enabled: bool,
}

impl StatusEmitter {
    pub fn from_process() -> Self {
        let env_lookup = |key: &str| std::env::var(key).ok();
        Self::new(io::stdout().is_terminal(), &env_lookup)
    }

    pub fn new(stdout_is_tty: bool, env_lookup: &dyn Fn(&str) -> Option<String>) -> Self {
        Self {
            enabled: supports_program_status(stdout_is_tty, env_lookup),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 向给定 writer 写入完整序列并 flush；未启用或写入失败返回 false，不 panic。
    pub fn write_to<W: Write>(&self, writer: &mut W, sequence: &str) -> bool {
        if !self.enabled || sequence.is_empty() {
            return false;
        }
        if writer.write_all(sequence.as_bytes()).is_err() {
            return false;
        }
        writer.flush().is_ok()
    }

    /// 持有 stdout 锁写出并 flush；仅在 `terminal.draw` 完成之后调用。
    pub fn write_sequence(&mut self, sequence: &str) -> bool {
        let stdout = io::stdout();
        let mut lock = stdout.lock();
        self.write_to(&mut lock, sequence)
    }

    pub fn status_env() -> &'static str {
        STATUS_ENV
    }
}

#[cfg(test)]
mod tests {
    use super::StatusEmitter;
    use crate::tui::osc7501::STATUS_ENV;

    struct CountingWriter {
        bytes: Vec<u8>,
        writes: usize,
        flushes: usize,
        fail_write: bool,
    }

    impl CountingWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                writes: 0,
                flushes: 0,
                fail_write: false,
            }
        }
    }

    impl std::io::Write for CountingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.fail_write {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "closed",
                ));
            }
            self.writes += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.flushes += 1;
            Ok(())
        }
    }

    fn lookup(value: Option<&str>) -> impl Fn(&str) -> Option<String> {
        let value = value.map(str::to_owned);
        move |key: &str| (key == STATUS_ENV).then(|| value.clone()).flatten()
    }

    #[test]
    fn disabled_emitter_writes_nothing_even_when_tty_is_true() {
        let emitter = StatusEmitter::new(true, &lookup(Some("0")));
        assert!(!emitter.is_enabled());
        let mut writer = CountingWriter::new();
        assert!(!emitter.write_to(&mut writer, "\x1b]7501;state=idle:app=dsh-glance\x1b\\"));
        assert!(writer.bytes.is_empty());
        assert_eq!(writer.writes, 0);
        assert_eq!(writer.flushes, 0);

        let non_tty = StatusEmitter::new(false, &lookup(None));
        assert!(!non_tty.is_enabled());
    }

    #[test]
    fn enabled_emitter_writes_whole_sequence_and_flushes() {
        for value in [None, Some(""), Some("1"), Some("TRUE")] {
            let emitter = StatusEmitter::new(true, &lookup(value));
            assert!(emitter.is_enabled(), "{value:?}");
            let sequence = "\x1b]7501;state=working:app=dsh-glance\x1b\\";
            let mut writer = CountingWriter::new();
            assert!(emitter.write_to(&mut writer, sequence));
            assert_eq!(writer.bytes, sequence.as_bytes());
            assert_eq!(writer.flushes, 1);
            assert!(!String::from_utf8_lossy(&writer.bytes).contains("state=clear"));
        }
    }

    #[test]
    fn write_failures_return_false_without_panicking() {
        let emitter = StatusEmitter::new(true, &lookup(None));
        let mut writer = CountingWriter::new();
        writer.fail_write = true;
        assert!(!emitter.write_to(&mut writer, "\x1b]7501;state=idle:app=dsh-glance\x1b\\"));
        assert!(writer.bytes.is_empty());
        assert_eq!(StatusEmitter::status_env(), "DSH_GLANCE_PROGRAM_STATUS");
    }

    #[test]
    fn emitter_matches_supports_program_status_semantics() {
        let truthy = StatusEmitter::new(true, &lookup(Some("on")));
        assert!(truthy.is_enabled());
        let whitespace = StatusEmitter::new(true, &lookup(Some(" yes ")));
        assert!(!whitespace.is_enabled());
        let blank = StatusEmitter::new(true, &lookup(Some("   ")));
        assert!(!blank.is_enabled());
    }
}
