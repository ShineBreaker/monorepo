//! 调试开关：`BOT_GLANCE_DEBUG=1` 或逗号分隔的开关名。只放开日志与诊断信息，
//! 不改变程序行为；随时可以用 `bot-glance --status` 让常驻进程交出连接与桌面伴侣状态。
//!
//! 没开调试模式时日志只输出 warning 及以上；`BOT_GLANCE_DEBUG=1` 打开
//! `log`：debug 级日志；`wayland` / `gdk` 分别启用底层协议与事件跟踪。

use std::sync::OnceLock;

/// 进程启动时读入的开关；[`init_from_env`] 之前全关。
static FLAGS: OnceLock<Debug> = OnceLock::new();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Debug {
    /// `RUST_LOG` 没设时日志级别用 debug，而不是 warn。
    pub log: bool,
    /// 打印 Wayland 协议跟踪（`WAYLAND_DEBUG=client`）。
    pub wayland: bool,
    /// 打印 GDK 的事件与帧时钟日志（`GDK_DEBUG=events,frames`）。
    pub gdk: bool,
}

impl Debug {
    /// 当前打开的开关名，写进 debug 启动日志里方便核对。
    pub fn summary(&self) -> String {
        let mut names = Vec::new();
        if self.log {
            names.push("log");
        }
        if self.wayland {
            names.push("wayland");
        }
        if self.gdk {
            names.push("gdk");
        }
        if names.is_empty() {
            "off".to_owned()
        } else {
            names.join(",")
        }
    }

    fn parse(value: &str) -> Self {
        let names: Vec<&str> = value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect();
        let has = |name: &str| names.contains(&name);
        // `1`、`true` 只打开常规日志；底层跟踪选项必须点名。
        let usual = has("1") || has("true");
        Self {
            log: usual || has("log"),
            wayland: has("wayland"),
            gdk: has("gdk"),
        }
    }
}

/// 读入开关。必须最先调用：跟踪靠环境变量传给 GDK、libwayland 和 Mesa，
/// 而设置环境变量只能在进程还只有这一个线程的时候做。
pub fn init_from_env() -> Debug {
    let debug = std::env::var("BOT_GLANCE_DEBUG")
        .map(|value| Debug::parse(&value))
        .unwrap_or_default();
    if debug.wayland {
        std::env::set_var("WAYLAND_DEBUG", "client");
    }
    if debug.gdk {
        std::env::set_var("GDK_DEBUG", "events,frames");
    }
    *FLAGS.get_or_init(|| debug)
}

pub fn flags() -> Debug {
    FLAGS.get().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::Debug;

    fn parsed(value: &str) -> Debug {
        Debug::parse(value)
    }

    #[test]
    fn the_usual_switch_turns_on_logging_but_not_diagnostic_traces() {
        for value in ["1", "true"] {
            let debug = parsed(value);
            assert!(debug.log, "{value}");
            assert!(!debug.wayland && !debug.gdk, "{value}");
        }
    }

    #[test]
    fn named_switches_are_independent_and_traces_need_their_own_name() {
        assert_eq!(parsed(""), Debug::default());
        assert_eq!(
            parsed("log"),
            Debug {
                log: true,
                ..Debug::default()
            }
        );
        assert_eq!(
            parsed(" heartbeat, wayland ,"),
            Debug {
                wayland: true,
                ..Debug::default()
            }
        );
    }
}
