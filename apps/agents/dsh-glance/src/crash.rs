//! 进程级崩溃报告：Rust panic 与致命 Unix 信号。
//!
//! 信号处理路径不分配、不加锁：只用栈缓冲与 libc 系统调用，把信号、故障地址、
//! 原始回溯地址、`/proc/self/maps` 与持久日志尾部写入状态目录；随后保留默认处置
//! 重新投递信号，不改变原本的退出方式（包括 core dump）。Rust panic 走普通报告
//! 写入路径，带线程、位置、消息、符号化回溯与环境摘要。所有报告落盘前给凭据打码。

use std::cell::{Cell, UnsafeCell};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Once;

use crate::logging;

const ALT_STACK_SIZE: usize = 64 * 1024;
const LOG_TAIL_LIMIT: usize = 16 * 1024;

#[repr(align(16))]
struct AltStack(UnsafeCell<[u8; ALT_STACK_SIZE]>);
// SAFETY: 这块内存只作为替代信号栈交给内核写入信号帧；Rust 侧从不通过引用读写它。
unsafe impl Sync for AltStack {}
static ALT_STACK: AltStack = AltStack(UnsafeCell::new([0; ALT_STACK_SIZE]));

struct SignalState {
    dir_fd: libc::c_int,
    report_name: CString,
    context: Box<[u8]>,
    log_path: Option<CString>,
}

static SIGNAL_STATE: AtomicPtr<SignalState> = AtomicPtr::new(std::ptr::null_mut());
static IN_SIGNAL_REPORT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PANIC_REPORTING: Cell<bool> = const { Cell::new(false) };
}

/// 安装 panic hook 与致命信号处理器；重复调用无副作用。
pub fn init() {
    install_panic_hook();
    install_signal_handlers();
}

fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                write_panic_report(info);
            }));
            previous(info);
        }));
    });
}

fn write_panic_report(info: &std::panic::PanicHookInfo<'_>) {
    if PANIC_REPORTING.with(|flag| flag.replace(true)) {
        return;
    }
    let details = panic_details(info);
    let _ = logging::write_crash_report("rust panic", &details);
    PANIC_REPORTING.with(|flag| flag.set(false));
}

fn panic_details(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(message) = info.payload().downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = info.payload().downcast_ref::<String>() {
        message.clone()
    } else {
        "<non-string panic payload>".to_owned()
    };
    let thread = std::thread::current();
    let thread = thread.name().unwrap_or("<unnamed>");
    let location = info
        .location()
        .map(|location| {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        })
        .unwrap_or_else(|| "<unknown>".to_owned());
    let backtrace = std::backtrace::Backtrace::force_capture();
    format!(
        "thread: {thread}\nlocation: {location}\nmessage: {payload}\n--- backtrace ---\n{backtrace}"
    )
}

fn install_signal_handlers() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(error) = install_signal_state() {
            log::warn!("cannot install crash signal handlers: {error}");
            return;
        }
        // SAFETY: ALT_STACK 是进程寿命内一直有效的内存，交给内核作替代信号栈；
        // sigaction 的 handler 与 sigemptyset/SA_* 标志均为合法值。
        unsafe {
            let stack = libc::stack_t {
                ss_sp: ALT_STACK.0.get() as *mut libc::c_void,
                ss_flags: 0,
                ss_size: ALT_STACK_SIZE,
            };
            libc::sigaltstack(&stack, std::ptr::null_mut());
            for signal in [
                libc::SIGSEGV,
                libc::SIGBUS,
                libc::SIGILL,
                libc::SIGFPE,
                libc::SIGABRT,
            ] {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = signal_handler as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    });
}

fn install_signal_state() -> Result<(), String> {
    let dir = logging::ensure_state_dir().ok_or("state directory unavailable")?;
    let dir_path = CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| "state directory path contains NUL")?;
    // SAFETY: dir_path 是有效的 NUL 结尾路径；open 只读它，不保存该指针。
    let dir_fd = unsafe {
        libc::open(
            dir_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if dir_fd < 0 {
        return Err("cannot open state directory".to_owned());
    }
    let stamp = logging::timestamp().replace([':', ' '], "-");
    let report_name = CString::new(format!("crash-signal-{stamp}-{}.log", std::process::id()))
        .map_err(|_| "report name contains NUL")?;
    let context = format!(
        "started: {}\n{}\n",
        logging::timestamp(),
        logging::environment_summary()
    )
    .into_bytes()
    .into_boxed_slice();
    let log_path =
        logging::log_file_path().and_then(|path| CString::new(path.as_os_str().as_bytes()).ok());
    let state = Box::new(SignalState {
        dir_fd,
        report_name,
        context,
        log_path,
    });
    // 生成的报告文件名包含启动时间与 pid，信号处理器只读这份不可变状态；进程寿命内不释放。
    SIGNAL_STATE.store(Box::into_raw(state), Ordering::Release);
    Ok(())
}

extern "C" fn signal_handler(
    signal: libc::c_int,
    info: *mut libc::siginfo_t,
    _context: *mut libc::c_void,
) {
    if IN_SIGNAL_REPORT.swap(true, Ordering::SeqCst) {
        reraise(signal);
        return;
    }
    let state = SIGNAL_STATE.load(Ordering::Acquire);
    if !state.is_null() {
        // SAFETY: SIGNAL_STATE 指向只初始化一次、进程寿命内不释放的 SignalState。
        let state = unsafe { &*state };
        // SAFETY: report_name 是 NUL 结尾的 C 字符串；openat 只读它并创建 0600 报告文件。
        let fd = unsafe {
            libc::openat(
                state.dir_fd,
                state.report_name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd >= 0 {
            write_all(fd, b"dsh-glance crash report\n");
            write_signal_header(fd, signal, info);
            write_all(fd, &state.context);
            write_all(fd, b"--- backtrace (raw addresses) ---\n");
            write_backtrace(fd);
            write_all(fd, b"--- /proc/self/maps ---\n");
            copy_file(fd, b"/proc/self/maps\0");
            write_all(fd, b"--- log tail ---\n");
            if let Some(log_path) = state.log_path.as_ref() {
                copy_file_tail(fd, log_path.as_bytes_with_nul(), LOG_TAIL_LIMIT);
            }
            // SAFETY: fd 由上面 openat 成功返回；fsync/close 只使用该 fd。
            unsafe {
                libc::fsync(fd);
                libc::close(fd);
            }
        }
    }
    IN_SIGNAL_REPORT.store(false, Ordering::SeqCst);
    reraise(signal);
}

fn reraise(signal: libc::c_int) {
    // 进入 handler 时 SA_RESETHAND 已把处置恢复为默认；重新投递并返回，等内核按原语义终止。
    // SAFETY: kill 与 _exit 都是异步信号安全调用；getpid 返回当前进程 pid。
    unsafe {
        if libc::kill(libc::getpid(), signal) == 0 {
            return;
        }
        libc::_exit(128 + signal);
    }
}

fn write_signal_header(fd: libc::c_int, signal: libc::c_int, info: *const libc::siginfo_t) {
    write_all(fd, b"fatal signal: ");
    write_all(fd, signal_name(signal).as_bytes());
    write_all(fd, b" (");
    write_u64(fd, signal as u64);
    write_all(fd, b")\n");
    if !info.is_null() {
        // SAFETY: info 是内核传给 SA_SIGINFO handler 的有效 siginfo_t 指针。
        let (code, address) = unsafe { ((*info).si_code, (*info).si_addr()) };
        if code > 0 {
            write_all(fd, b"fault address: ");
            write_hex(fd, address as usize);
        }
        write_all(fd, b"si_code: ");
        write_i64(fd, code as i64);
        write_all(fd, b"\n");
    }
    write_all(fd, b"pid: ");
    // SAFETY: getpid 无参数、总是成功。
    write_u64(fd, unsafe { libc::getpid() } as u64);
    write_all(fd, b"\n");
}

fn signal_name(signal: libc::c_int) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGBUS => "SIGBUS",
        libc::SIGILL => "SIGILL",
        libc::SIGFPE => "SIGFPE",
        libc::SIGABRT => "SIGABRT",
        _ => "UNKNOWN",
    }
}

fn write_all(fd: libc::c_int, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: bytes 的有效区域在循环内保持不变，write 只读取它。
        let written =
            unsafe { libc::write(fd, bytes.as_ptr() as *const libc::c_void, bytes.len()) };
        if written > 0 {
            bytes = &bytes[written as usize..];
        } else if written < 0 && errno() == libc::EINTR {
            continue;
        } else {
            break;
        }
    }
}

fn errno() -> libc::c_int {
    // SAFETY: __errno_location 返回当前线程的 errno 地址，始终有效。
    unsafe { *libc::__errno_location() }
}

fn hex_line(value: usize) -> [u8; 19] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut line = [b'0'; 19];
    line[0] = b'0';
    line[1] = b'x';
    let value = value as u64;
    for index in 0..16 {
        let shift = (15 - index) * 4;
        line[2 + index] = HEX[((value >> shift) & 0xf) as usize];
    }
    line[18] = b'\n';
    line
}

fn write_hex(fd: libc::c_int, value: usize) {
    write_all(fd, &hex_line(value));
}

fn write_u64(fd: libc::c_int, mut value: u64) {
    let mut buffer = [0u8; 21];
    let mut index = buffer.len();
    loop {
        index -= 1;
        buffer[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write_all(fd, &buffer[index..]);
}

fn write_i64(fd: libc::c_int, value: i64) {
    if value < 0 {
        write_all(fd, b"-");
        write_u64(fd, value.unsigned_abs());
    } else {
        write_u64(fd, value as u64);
    }
}

fn copy_file(fd: libc::c_int, path: &[u8]) {
    // SAFETY: path 由调用方保证 NUL 结尾且在本函数期间有效。
    let source = unsafe {
        libc::open(
            path.as_ptr() as *const libc::c_char,
            libc::O_RDONLY | libc::O_CLOEXEC,
        )
    };
    if source < 0 {
        write_all(fd, b"(unavailable)\n");
        return;
    }
    let mut buffer = [0u8; 4096];
    loop {
        // SAFETY: buffer 可写，read 只写其长度范围内的字节。
        let count = unsafe {
            libc::read(
                source,
                buffer.as_mut_ptr() as *mut libc::c_void,
                buffer.len(),
            )
        };
        if count > 0 {
            write_all(fd, &buffer[..count as usize]);
        } else if count < 0 && errno() == libc::EINTR {
            continue;
        } else {
            break;
        }
    }
    // SAFETY: source 是 open 成功返回的 fd，只关闭一次。
    unsafe { libc::close(source) };
    write_all(fd, b"\n");
}

fn copy_file_tail(fd: libc::c_int, path: &[u8], limit: usize) {
    // SAFETY: path 由调用方保证 NUL 结尾且在本函数期间有效。
    let source = unsafe {
        libc::open(
            path.as_ptr() as *const libc::c_char,
            libc::O_RDONLY | libc::O_CLOEXEC,
        )
    };
    if source < 0 {
        write_all(fd, b"(log file unavailable)\n");
        return;
    }
    // SAFETY: lseek 只读取/修改该 fd 的偏移，返回文件长度。
    let end = unsafe { libc::lseek(source, 0, libc::SEEK_END) };
    if end < 0 {
        // SAFETY: source 是有效的 fd。
        unsafe { libc::close(source) };
        write_all(fd, b"(log file unavailable)\n");
        return;
    }
    let start = (end as u64).saturating_sub(limit as u64);
    // SAFETY: SEEK_SET 的偏移不超过文件长度。
    unsafe { libc::lseek(source, start as libc::off_t, libc::SEEK_SET) };
    let mut buffer = [0u8; 4096];
    loop {
        // SAFETY: buffer 可写，read 只写其长度范围内的字节。
        let count = unsafe {
            libc::read(
                source,
                buffer.as_mut_ptr() as *mut libc::c_void,
                buffer.len(),
            )
        };
        if count > 0 {
            write_all(fd, &buffer[..count as usize]);
        } else if count < 0 && errno() == libc::EINTR {
            continue;
        } else {
            break;
        }
    }
    // SAFETY: source 是 open 成功返回的 fd，只关闭一次。
    unsafe { libc::close(source) };
    write_all(fd, b"\n");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn write_backtrace(fd: libc::c_int) {
    unsafe extern "C" {
        fn backtrace(buffer: *mut *mut libc::c_void, size: libc::c_int) -> libc::c_int;
    }
    let mut frames = [std::ptr::null_mut::<libc::c_void>(); 64];
    // SAFETY: frames 有 64 个可写槽位，size 不超过该数量。
    let count = unsafe { backtrace(frames.as_mut_ptr(), frames.len() as libc::c_int) };
    let count = count.clamp(0, frames.len() as libc::c_int) as usize;
    for frame in &frames[..count] {
        write_hex(fd, *frame as usize);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn write_backtrace(fd: libc::c_int) {
    write_all(fd, b"(backtrace unavailable on this platform)\n");
}

#[cfg(test)]
mod tests {
    use super::{hex_line, signal_name};

    #[test]
    fn signal_names_and_hex_lines_are_stable() {
        assert_eq!(signal_name(libc::SIGSEGV), "SIGSEGV");
        assert_eq!(signal_name(libc::SIGABRT), "SIGABRT");
        assert_eq!(signal_name(12345), "UNKNOWN");
        assert_eq!(&hex_line(0x1a2b)[..], b"0x0000000000001a2b\n");
    }
}
