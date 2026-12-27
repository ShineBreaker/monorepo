//! 调试开关：`BOT_GLANCE_DEBUG=1` 或逗号分隔的开关名。只放开日志与诊断信息，
//! 不改变程序行为；随时可以用 `bot-glance --status` 让常驻进程交出主窗口的状态。
//!
//! 没开调试模式时日志只输出 warning 及以上；`BOT_GLANCE_DEBUG=1` 打开
//! `log,console,heartbeat`：debug 级日志、页面 console/JS 错误桥接与主窗口心跳。
//! 每个开关都能单独点名（例如只看页面消息用 `console`，只看协议跟踪用 `wayland`）。

use std::sync::OnceLock;

/// 进程启动时读入的开关；[`init_from_env`] 之前全关。
static FLAGS: OnceLock<Debug> = OnceLock::new();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Debug {
    /// `RUST_LOG` 没设时日志级别用 debug，而不是 warn。
    pub log: bool,
    /// 把页面的 console 输出、未捕获异常与未处理的 Promise 拒绝转发到原生日志。
    pub console: bool,
    /// 主窗口可见时每两秒报告一次状态。
    pub heartbeat: bool,
    /// 打印 Wayland 协议跟踪（`WAYLAND_DEBUG=client`）。
    pub wayland: bool,
    /// 打印 GDK 的事件与帧时钟日志（`GDK_DEBUG=events,frames`）。
    pub gdk: bool,
    /// 允许 `bot-glance --eval <脚本>` 在已加载的页面里执行脚本：等于在本机已登录的
    /// DSH 会话里执行任意脚本，所以不在 `1` 的常用组合里，必须点名。
    pub eval: bool,
}

impl Debug {
    /// 当前打开的开关名，写进 debug 启动日志里方便核对。
    pub fn summary(&self) -> String {
        let mut names = Vec::new();
        if self.log {
            names.push("log");
        }
        if self.console {
            names.push("console");
        }
        if self.heartbeat {
            names.push("heartbeat");
        }
        if self.wayland {
            names.push("wayland");
        }
        if self.gdk {
            names.push("gdk");
        }
        if self.eval {
            names.push("eval");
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
        // `1`、`true` 是常用组合；跟踪与页面脚本权限必须点名。
        let usual = has("1") || has("true");
        Self {
            log: usual || has("log"),
            console: usual || has("console"),
            heartbeat: usual || has("heartbeat"),
            wayland: has("wayland"),
            gdk: has("gdk"),
            eval: has("eval"),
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
    fn the_usual_switch_turns_on_logging_but_needs_a_name_for_traces_and_page_scripts() {
        for value in ["1", "true"] {
            let debug = parsed(value);
            assert!(debug.log && debug.console && debug.heartbeat, "{value}");
            assert!(!debug.wayland && !debug.gdk && !debug.eval, "{value}");
        }
        assert!(parsed("eval").eval);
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
                heartbeat: true,
                wayland: true,
                ..Debug::default()
            }
        );
    }
}
