//! 终端生命周期、统一恢复（含 Show 光标）、panic 兜底与信号退出码。

use ratatui::DefaultTerminal;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 统一恢复步骤的抽象，便于用 Fake 记录 disable_raw_mode / LeaveAlternateScreen / Show / flush。
pub trait TerminalRestore {
    fn disable_raw_mode(&mut self);
    fn disable_bracketed_paste(&mut self);
    fn disable_mouse_capture(&mut self);
    fn pop_keyboard_enhancement(&mut self);
    fn reset_background_color(&mut self);
    fn leave_alternate_screen(&mut self);
    fn show_cursor(&mut self);
    fn flush(&mut self);
}

/// 对真实 stdout 逐项尝试恢复并忽略单项错误；必须尝试全部步骤，不能中途返回。
pub fn restore_terminal_commands(restorer: &mut impl TerminalRestore) {
    restorer.disable_raw_mode();
    restorer.disable_bracketed_paste();
    restorer.disable_mouse_capture();
    restorer.pop_keyboard_enhancement();
    restorer.reset_background_color();
    restorer.leave_alternate_screen();
    restorer.show_cursor();
    restorer.flush();
}

struct ProcessTerminalRestorer;

impl TerminalRestore for ProcessTerminalRestorer {
    fn disable_raw_mode(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }

    fn disable_bracketed_paste(&mut self) {
        let _ = crossterm::execute!(io::stdout(), crossterm::event::DisableBracketedPaste);
    }

    fn disable_mouse_capture(&mut self) {
        let _ = crossterm::execute!(io::stdout(), crossterm::event::DisableMouseCapture);
    }

    fn pop_keyboard_enhancement(&mut self) {
        let _ = crossterm::execute!(io::stdout(), crossterm::event::PopKeyboardEnhancementFlags);
    }

    fn reset_background_color(&mut self) {
        // OSC 111：恢复终端原本的默认背景色，与进入/切主题时发的 OSC 11 成对。
        let _ = io::stdout().write_all(b"\x1b]111\x1b\\");
    }

    fn leave_alternate_screen(&mut self) {
        let _ = crossterm::execute!(io::stdout(), crossterm::terminal::LeaveAlternateScreen);
    }

    fn show_cursor(&mut self) {
        let _ = crossterm::execute!(io::stdout(), crossterm::cursor::Show);
    }

    fn flush(&mut self) {
        let _ = io::stdout().flush();
    }
}

/// 单次恢复闸门：并发/重复调用时只有第一次执行恢复闭包。
pub struct RestoreOnce {
    fired: AtomicBool,
}

impl RestoreOnce {
    pub const fn new() -> Self {
        Self {
            fired: AtomicBool::new(false),
        }
    }

    pub fn fire(&self, restore: impl FnOnce()) -> bool {
        if self
            .fired
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            restore();
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub fn has_fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Default for RestoreOnce {
    fn default() -> Self {
        Self::new()
    }
}

/// 终端接入抽象：测试用 FakeTerminalBackend 注入 `enter` 失败与恢复记录。
pub trait TerminalBackend {
    type Terminal;

    fn enter(&mut self, once: Arc<RestoreOnce>) -> io::Result<Self::Terminal>;
    fn restore_commands(&mut self);
}

pub struct RealTerminalBackend;

impl TerminalBackend for RealTerminalBackend {
    type Terminal = DefaultTerminal;

    fn enter(&mut self, once: Arc<RestoreOnce>) -> io::Result<Self::Terminal> {
        let terminal = ratatui::try_init()?;
        // 请求 kitty 键盘协议消歧义（支持 Shift/Ctrl+Enter 与 Ctrl+T/Ctrl+M），并开启
        // bracketed paste 与鼠标上报：多行粘贴以单个 Paste 事件到达，鼠标点击/滚轮由 TUI 解析。
        crossterm::execute!(
            io::stdout(),
            crossterm::event::PushKeyboardEnhancementFlags(
                crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            ),
            crossterm::event::EnableBracketedPaste,
            crossterm::event::EnableMouseCapture
        )?;
        install_panic_hook(once);
        Ok(terminal)
    }

    fn restore_commands(&mut self) {
        let mut restorer = ProcessTerminalRestorer;
        restore_terminal_commands(&mut restorer);
    }
}

pub struct TerminalSession<B: TerminalBackend> {
    backend: B,
    terminal: Option<B::Terminal>,
    once: Arc<RestoreOnce>,
}

impl<B: TerminalBackend> TerminalSession<B> {
    /// 进入终端；若底层 enter 失败，必须先调用恰好一次 leave（含 Show 光标）再返回错误。
    pub fn enter(mut backend: B) -> io::Result<Self> {
        let once = Arc::new(RestoreOnce::new());
        match backend.enter(Arc::clone(&once)) {
            Ok(terminal) => Ok(Self {
                backend,
                terminal: Some(terminal),
                once,
            }),
            Err(error) => {
                let mut session = Self {
                    backend,
                    terminal: None,
                    once,
                };
                session.leave();
                Err(error)
            }
        }
    }

    pub fn terminal_mut(&mut self) -> Option<&mut B::Terminal> {
        self.terminal.as_mut()
    }

    /// 临时挂起终端（如外部 `$EDITOR`）：恢复 raw 模式与光标，但不消耗最终退出闸门。
    pub fn suspend(&mut self) {
        self.leave();
        self.once = Arc::new(RestoreOnce::new());
    }

    /// 从挂起状态重新进入终端，供外部编辑器返回后的 TUI 继续绘制。
    pub fn resume(&mut self) -> io::Result<()> {
        let once = Arc::new(RestoreOnce::new());
        match self.backend.enter(Arc::clone(&once)) {
            Ok(terminal) => {
                self.terminal = Some(terminal);
                self.once = once;
                Ok(())
            }
            Err(error) => {
                self.once = once;
                self.leave();
                Err(error)
            }
        }
    }

    /// 幂等恢复；任何退出路径（显式 leave、Drop、panic）都经由 RestoreOnce。
    pub fn leave(&mut self) {
        let once = Arc::clone(&self.once);
        let backend = &mut self.backend;
        let _ = once.fire(|| backend.restore_commands());
        self.terminal = None;
    }
}

impl<B: TerminalBackend> Drop for TerminalSession<B> {
    fn drop(&mut self) {
        self.leave();
    }
}

/// 包装 ratatui 内置 panic hook：仅在主线程 panic 时先执行含 Show 的恢复，再调用原 hook。
/// 后台 `tui-bridge` 线程或 Tokio task 的 panic 由 `catch_unwind` 转成桥事件，既不消耗
/// `RestoreOnce` 也不向 stderr 输出，避免破坏仍在运行的主线程 TUI 画面与 raw 状态。
fn install_panic_hook(once: Arc<RestoreOnce>) {
    let previous = std::panic::take_hook();
    let main_thread = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        let on_main_thread = std::thread::current().id() == main_thread;
        run_panic_hook_for_thread(
            on_main_thread,
            || {
                let mut restorer = ProcessTerminalRestorer;
                let _ = once.fire(|| restore_terminal_commands(&mut restorer));
            },
            || previous(info),
        );
    }));
}

fn run_panic_hook_body<R: FnOnce(), H: FnOnce()>(restore: R, previous: H) {
    restore();
    previous();
}

fn run_panic_hook_for_thread<R: FnOnce(), H: FnOnce()>(
    on_main_thread: bool,
    restore: R,
    previous: H,
) {
    if on_main_thread {
        run_panic_hook_body(restore, previous);
    }
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static TERMINATED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(signal: libc::c_int) {
    if signal == libc::SIGINT {
        INTERRUPTED.store(true, Ordering::SeqCst);
    } else if signal == libc::SIGTERM {
        TERMINATED.store(true, Ordering::SeqCst);
    }
}

/// 安装 SIGINT/SIGTERM 原子标志处理；raw mode 下外部信号也走同一条恢复路径。
pub fn install_signal_handlers() {
    let handler = handle_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: handle_signal 只向静态 AtomicBool 写入，满足异步信号安全；在进入 raw mode 前安装。
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

/// SIGINT → 130，SIGTERM → 143，其它信号 → 1。
pub fn signal_exit_code(signal: libc::c_int) -> u8 {
    match signal {
        libc::SIGINT => 130,
        libc::SIGTERM => 143,
        _ => 1,
    }
}

/// 主事件循环每轮检查信号；返回需要采用的退出码。
pub fn take_signal_exit() -> Option<u8> {
    if TERMINATED.swap(false, Ordering::SeqCst) {
        return Some(signal_exit_code(libc::SIGTERM));
    }
    if INTERRUPTED.swap(false, Ordering::SeqCst) {
        return Some(signal_exit_code(libc::SIGINT));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        restore_terminal_commands, run_panic_hook_body, run_panic_hook_for_thread,
        signal_exit_code, RestoreOnce, TerminalBackend, TerminalRestore, TerminalSession,
    };
    use std::cell::RefCell;
    use std::io;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<&'static str>>>);

    impl Log {
        fn push(&self, item: &'static str) {
            self.0.lock().expect("lock").push(item);
        }

        fn entries(&self) -> Vec<&'static str> {
            self.0.lock().expect("lock").clone()
        }
    }

    struct FakeBackend {
        log: Log,
        fail_enter: bool,
    }

    impl TerminalRestore for FakeBackend {
        fn disable_raw_mode(&mut self) {
            self.log.push("disable_raw_mode");
        }

        fn disable_bracketed_paste(&mut self) {
            self.log.push("disable_bracketed_paste");
        }

        fn disable_mouse_capture(&mut self) {
            self.log.push("disable_mouse_capture");
        }

        fn pop_keyboard_enhancement(&mut self) {
            self.log.push("pop_keyboard_enhancement");
        }

        fn reset_background_color(&mut self) {
            self.log.push("reset_background_color");
        }

        fn leave_alternate_screen(&mut self) {
            self.log.push("leave_alternate_screen");
        }

        fn show_cursor(&mut self) {
            self.log.push("show_cursor");
        }

        fn flush(&mut self) {
            self.log.push("flush");
        }
    }

    impl TerminalBackend for FakeBackend {
        type Terminal = ();

        fn enter(&mut self, _once: Arc<RestoreOnce>) -> io::Result<Self::Terminal> {
            self.log.push("enter");
            if self.fail_enter {
                Err(io::Error::other("enter failed"))
            } else {
                Ok(())
            }
        }

        fn restore_commands(&mut self) {
            restore_terminal_commands(self);
        }
    }

    #[test]
    fn restore_commands_run_all_steps_including_show_cursor() {
        let mut fake = FakeBackend {
            log: Log::default(),
            fail_enter: false,
        };
        restore_terminal_commands(&mut fake);
        assert_eq!(
            fake.log.entries(),
            vec![
                "disable_raw_mode",
                "disable_bracketed_paste",
                "disable_mouse_capture",
                "pop_keyboard_enhancement",
                "reset_background_color",
                "leave_alternate_screen",
                "show_cursor",
                "flush"
            ]
        );
    }

    #[test]
    fn restore_once_fires_only_once_even_when_called_repeatedly() {
        let once = RestoreOnce::new();
        let calls = RefCell::new(Vec::new());
        assert!(once.fire(|| calls.borrow_mut().push("first")));
        assert!(!once.fire(|| calls.borrow_mut().push("second")));
        assert!(!once.fire(|| calls.borrow_mut().push("third")));
        assert_eq!(*calls.borrow(), vec!["first"]);
        assert!(once.has_fired());
    }

    #[test]
    fn enter_failure_still_restores_exactly_once() {
        let log = Log::default();
        let backend = FakeBackend {
            log: log.clone(),
            fail_enter: true,
        };
        let result = TerminalSession::enter(backend);
        assert!(result.is_err());
        assert_eq!(
            log.entries(),
            vec![
                "enter",
                "disable_raw_mode",
                "disable_bracketed_paste",
                "disable_mouse_capture",
                "pop_keyboard_enhancement",
                "reset_background_color",
                "leave_alternate_screen",
                "show_cursor",
                "flush"
            ]
        );
    }

    #[test]
    fn drop_and_explicit_leave_restore_only_once() {
        let log = Log::default();
        let backend = FakeBackend {
            log: log.clone(),
            fail_enter: false,
        };
        let mut session = TerminalSession::enter(backend).expect("enter");
        session.leave();
        session.leave();
        assert_eq!(
            log.entries(),
            vec![
                "enter",
                "disable_raw_mode",
                "disable_bracketed_paste",
                "disable_mouse_capture",
                "pop_keyboard_enhancement",
                "reset_background_color",
                "leave_alternate_screen",
                "show_cursor",
                "flush"
            ]
        );
        drop(session);
        assert_eq!(log.entries().len(), 9);
    }

    #[test]
    fn unwind_and_drop_restore_commands() {
        let log = Log::default();
        let backend = FakeBackend {
            log: log.clone(),
            fail_enter: false,
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _session = TerminalSession::enter(backend).expect("enter");
            panic!("simulated panic");
        }));
        assert!(result.is_err());
        assert_eq!(
            log.entries(),
            vec![
                "enter",
                "disable_raw_mode",
                "disable_bracketed_paste",
                "disable_mouse_capture",
                "pop_keyboard_enhancement",
                "reset_background_color",
                "leave_alternate_screen",
                "show_cursor",
                "flush"
            ]
        );
    }

    #[test]
    fn panic_hook_body_runs_restore_before_previous_hook() {
        let order = RefCell::new(Vec::new());
        run_panic_hook_body(
            || order.borrow_mut().push("restore"),
            || order.borrow_mut().push("previous"),
        );
        assert_eq!(*order.borrow(), vec!["restore", "previous"]);
    }

    #[test]
    fn panic_hook_ignores_background_threads_without_restoring_or_printing() {
        let order = RefCell::new(Vec::new());
        run_panic_hook_for_thread(
            false,
            || order.borrow_mut().push("restore"),
            || order.borrow_mut().push("previous"),
        );
        assert!(
            order.borrow().is_empty(),
            "background panic must touch neither restore nor previous hook"
        );
        run_panic_hook_for_thread(
            true,
            || order.borrow_mut().push("restore"),
            || order.borrow_mut().push("previous"),
        );
        assert_eq!(*order.borrow(), vec!["restore", "previous"]);
    }

    #[test]
    fn signal_exit_codes_match_shell_conventions() {
        assert_eq!(signal_exit_code(libc::SIGINT), 130);
        assert_eq!(signal_exit_code(libc::SIGTERM), 143);
        assert_eq!(signal_exit_code(libc::SIGHUP), 1);
    }

    #[test]
    fn session_exposes_terminal_after_enter() {
        let log = Log::default();
        let backend = FakeBackend {
            log,
            fail_enter: false,
        };
        let mut session = TerminalSession::enter(backend).expect("enter");
        assert!(session.terminal_mut().is_some());
        session.leave();
        assert!(session.terminal_mut().is_none());
    }
    #[test]
    fn suspend_restores_terminal_and_resume_reenters_without_losing_final_restore() {
        let log = Log::default();
        let backend = FakeBackend {
            log: log.clone(),
            fail_enter: false,
        };
        let mut session = TerminalSession::enter(backend).expect("enter");
        assert!(session.terminal_mut().is_some());
        session.suspend();
        assert!(session.terminal_mut().is_none());
        assert!(log.entries().contains(&"show_cursor"));
        session.resume().expect("resume");
        assert!(session.terminal_mut().is_some());
        assert_eq!(
            log.entries()
                .iter()
                .filter(|entry| **entry == "enter")
                .count(),
            2
        );
        session.leave();
        assert_eq!(
            log.entries()
                .iter()
                .filter(|entry| **entry == "show_cursor")
                .count(),
            2
        );
    }
}
