//! 直调 `libvpx`（单线程 `threads=1`）+ 纯 Rust WebM 解复用器的 VP9-alpha 播放内核。
//!
//! 每个播放实例使用 1 个解码线程和 2 个复用 ARGB 缓冲，解码与显示通过所有权交换交接。
//! Cairo 负责缩放并写入 Wayland SHM；libvpx 的内部参考帧和 SHM 不计算在这两个缓冲内。

use bot_glance_shared::pet::webm::WebmTrack;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 素材画布宽度（dsh-pet 的 640×360）。
pub const FRAME_WIDTH: i32 = 640;
/// 素材画布高度。
pub const FRAME_HEIGHT: i32 = 360;
/// 一帧 ARGB8888 的字节数。
pub const FRAME_SIZE: usize = (FRAME_WIDTH as usize) * (FRAME_HEIGHT as usize) * 4;

extern "C" {
    fn bg_vpx_new(threads: u32) -> *mut c_void;
    fn bg_vpx_free(dec: *mut c_void);
    fn bg_vpx_decode_argb(
        dec: *mut c_void,
        color_data: *const u8,
        color_len: usize,
        alpha_data: *const u8,
        alpha_len: usize,
        out_argb: *mut u8,
        out_cap: usize,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> i32;
}

struct VpxDecoder(*mut c_void);

// SAFETY: `VpxDecoder` 仅在单一解码线程内部独占持有与释放，不存在并发共享访问。
unsafe impl Send for VpxDecoder {}

impl VpxDecoder {
    fn new_single_thread() -> Result<Self, String> {
        // SAFETY: `bg_vpx_new(1)` 分配并初始化单线程 VP9 color+alpha 解码器上下文，失败返回 NULL。
        let ptr = unsafe { bg_vpx_new(1) };
        if ptr.is_null() {
            return Err("无法初始化 libvpx VP9 解码器".to_owned());
        }
        Ok(Self(ptr))
    }

    fn decode_argb(
        &mut self,
        color: &[u8],
        alpha: Option<&[u8]>,
        out: &mut [u8],
    ) -> Result<Option<(u32, u32)>, String> {
        let mut w = 0u32;
        let mut h = 0u32;
        let (a_ptr, a_len) = match alpha {
            Some(bytes) if !bytes.is_empty() => (bytes.as_ptr(), bytes.len()),
            _ => (std::ptr::null(), 0),
        };
        // SAFETY: `self.0` 是有效解码器句柄；`color`/`alpha`/`out` 指针及长度均来自合法 Rust 切片，
        // `out_w`/`out_h` 指向有效栈变量，C 侧只写入 `out.len()` 字节以内。
        let rc = unsafe {
            bg_vpx_decode_argb(
                self.0,
                color.as_ptr(),
                color.len(),
                a_ptr,
                a_len,
                out.as_mut_ptr(),
                out.len(),
                &mut w,
                &mut h,
            )
        };
        if rc < 0 {
            Err("libvpx 解码帧失败".to_owned())
        } else if rc == 0 {
            Ok(None)
        } else {
            Ok(Some((w, h)))
        }
    }
}

impl Drop for VpxDecoder {
    fn drop(&mut self) {
        // SAFETY: `self.0` 由 `bg_vpx_new` 创建，且仅在此处释放一次。
        unsafe { bg_vpx_free(self.0) };
    }
}

/// 播放结束模式：循环或播一遍（播完置 `ended` 并保留末帧）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndMode {
    Loop,
    Once,
}

/// 复用双缓冲帧槽：渲染线程与解码线程通过 `std::mem::swap` 零堆分配交接像素缓冲。
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    pub generation: u64,
    pub argb: Vec<u8>,
}

struct SharedState {
    frame: Mutex<FrameBuffer>,
    wake_lock: Mutex<()>,
    wake_cv: Condvar,
    end_mode: AtomicU8,
    ended: AtomicBool,
    paused: AtomicBool,
    ready: AtomicBool,
    stop: AtomicBool,
    position_us: AtomicU64,
    duration_us: u64,
    on_frame: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl SharedState {
    fn end_mode(&self) -> EndMode {
        if self.end_mode.load(Ordering::Acquire) == 1 {
            EndMode::Once
        } else {
            EndMode::Loop
        }
    }

    fn wake(&self) {
        let _guard = self.wake_lock.lock();
        self.wake_cv.notify_all();
    }
}

/// 单线程 `libvpx` 桌宠播放器；`Drop` 时立刻唤醒并回收解码线程。
pub struct PetPlayer {
    shared: Arc<SharedState>,
    worker: Option<JoinHandle<()>>,
}

impl PetPlayer {
    /// 启动一个 WebM VP9-alpha 动画并按原帧率单线程解码；`on_frame` 在每帧就绪时通知主循环重绘。
    pub fn play(
        path: &Path,
        end_mode: EndMode,
        on_frame: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("动画文件不存在：{}", path.display()));
        }
        let track = WebmTrack::from_file(path)?;
        // 启动前验证解码器可用，失败直接返回错误而不起死线程。
        let decoder = VpxDecoder::new_single_thread()?;
        let shared = Arc::new(SharedState {
            frame: Mutex::new(FrameBuffer {
                width: 0,
                height: 0,
                generation: 0,
                argb: vec![0u8; FRAME_SIZE],
            }),
            wake_lock: Mutex::new(()),
            wake_cv: Condvar::new(),
            end_mode: AtomicU8::new(u8::from(end_mode == EndMode::Once)),
            ended: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            position_us: AtomicU64::new(0),
            duration_us: track.duration_us,
            on_frame,
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("vpx-pet".to_owned())
            .stack_size(512 * 1024)
            .spawn(move || decode_loop(track, decoder, worker_shared))
            .map_err(|error| format!("无法启动解码线程：{error}"))?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    pub fn set_end_mode(&self, mode: EndMode) {
        self.shared
            .end_mode
            .store(u8::from(mode == EndMode::Once), Ordering::Release);
        self.shared.wake();
    }

    pub fn take_ended(&self) -> bool {
        self.shared.ended.swap(false, Ordering::AcqRel)
    }

    pub fn set_paused(&self, paused: bool) {
        if self.shared.paused.swap(paused, Ordering::AcqRel) != paused {
            self.shared.wake();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Acquire)
    }

    pub fn frame_ready(&self) -> bool {
        self.shared.ready.load(Ordering::Acquire)
    }

    pub fn duration_secs(&self) -> Option<f64> {
        let secs = (self.shared.duration_us as f64) / 1_000_000.0;
        (secs.is_finite() && secs > 0.0).then_some(secs)
    }

    pub fn position_secs(&self) -> Option<f64> {
        Some((self.shared.position_us.load(Ordering::Acquire) as f64) / 1_000_000.0)
    }

    /// 解码中不阻塞主循环；复用渲染端交回的上一帧，不复制整张图片。
    pub fn take_latest_frame(
        &self,
        last: u64,
        previous: &mut Vec<u8>,
    ) -> Option<(u64, (u32, u32))> {
        self.shared.frame.try_lock().ok()?.exchange(last, previous)
    }
}

impl FrameBuffer {
    fn exchange(&mut self, last: u64, previous: &mut Vec<u8>) -> Option<(u64, (u32, u32))> {
        if self.generation == last || self.width == 0 || self.height == 0 {
            return None;
        }
        previous.resize(self.argb.len(), 0);
        std::mem::swap(previous, &mut self.argb);
        let size = (self.width, self.height);
        self.width = 0;
        Some((self.generation, size))
    }
}

impl Drop for PetPlayer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn decode_loop(track: WebmTrack, mut decoder: VpxDecoder, shared: Arc<SharedState>) {
    let need = (track.width as usize)
        .saturating_mul(track.height as usize)
        .saturating_mul(4);
    let capacity = if (1..=1920 * 1080 * 4).contains(&need) {
        need
    } else {
        FRAME_SIZE
    };
    let mut generation = 0u64;

    loop {
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let mut loop_start = Instant::now();
        let mut idx = 0usize;

        while idx < track.packets.len() {
            if shared.stop.load(Ordering::Acquire) {
                return;
            }
            if shared.paused.load(Ordering::Acquire) {
                let paused_at = Instant::now();
                let mut guard = shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
                while shared.paused.load(Ordering::Acquire) && !shared.stop.load(Ordering::Acquire)
                {
                    guard = shared
                        .wake_cv
                        .wait(guard)
                        .unwrap_or_else(|e| e.into_inner());
                }
                drop(guard);
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                // 恢复播放时平移起播基准，不快进跳帧。
                loop_start += paused_at.elapsed();
            }

            let pkt = track.packets[idx];
            let target = loop_start + Duration::from_micros(pkt.pts_us);
            let now = Instant::now();
            if target > now {
                let wait = target - now;
                let guard = shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
                let _ = shared.wake_cv.wait_timeout_while(guard, wait, |_| {
                    !shared.stop.load(Ordering::Acquire) && !shared.paused.load(Ordering::Acquire)
                });
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                if shared.paused.load(Ordering::Acquire) {
                    continue;
                }
            }

            let color = track.color_bytes(&pkt);
            let alpha = track.alpha_bytes(&pkt);
            let Ok(mut slot) = shared.frame.lock() else {
                return;
            };
            slot.argb.resize(capacity, 0);
            match decoder.decode_argb(color, alpha, &mut slot.argb) {
                Ok(Some((w, h))) => {
                    generation = generation.wrapping_add(1);
                    slot.width = w;
                    slot.height = h;
                    slot.generation = generation;
                    drop(slot);
                    shared.position_us.store(pkt.pts_us, Ordering::Release);
                    shared.ready.store(true, Ordering::Release);
                    if let Some(cb) = &shared.on_frame {
                        cb();
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    log::debug!("vpx: frame decode skipped: {error}");
                }
            }
            idx += 1;
        }

        // 等最后一帧按自身时长播完再结束/循环。
        let tail_wait = Duration::from_micros(track.default_frame_us);
        let guard = shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = shared
            .wake_cv
            .wait_timeout_while(guard, tail_wait, |_| !shared.stop.load(Ordering::Acquire));
        if shared.stop.load(Ordering::Acquire) {
            return;
        }

        match shared.end_mode() {
            EndMode::Loop => {
                // 重新初始化解码器保证循环首帧干净无参考帧残留。
                if let Ok(fresh) = VpxDecoder::new_single_thread() {
                    decoder = fresh;
                }
            }
            EndMode::Once => {
                shared.ended.store(true, Ordering::Release);
                if let Some(cb) = &shared.on_frame {
                    cb();
                }
                // 保持末帧画面并休眠等待切换或停止。
                let mut guard = shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
                while !shared.stop.load(Ordering::Acquire) {
                    if shared.end_mode() == EndMode::Loop {
                        shared.ended.store(false, Ordering::Release);
                        break;
                    }
                    guard = shared
                        .wake_cv
                        .wait(guard)
                        .unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }
}

/// 点击音效（dsh-pet 素材包自带 `sound/click-duck.wav`）。
const CLICK_SOUND_REL: &str = "sound/click-duck.wav";
const CLICK_SOUND_THROTTLE: Duration = Duration::from_millis(100);
static LAST_CLICK_SOUND: Mutex<Option<Instant>> = Mutex::new(None);
static ACTIVE_SOUNDS: AtomicU8 = AtomicU8::new(0);

struct SoundSlot;

impl Drop for SoundSlot {
    fn drop(&mut self) {
        ACTIVE_SOUNDS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn player_finished(mut child: std::process::Child, deadline: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            _ => {
                if let Err(err) = child.kill() {
                    log::debug!("click: cannot stop player: {err}");
                }
                if let Err(err) = child.wait() {
                    log::warn!("click: cannot reap player: {err}");
                }
                return false;
            }
        }
    }
}

pub fn click_sound_path(roots: &bot_glance_core::pet::PetRoots) -> Option<std::path::PathBuf> {
    [
        roots.user_root.join(CLICK_SOUND_REL),
        roots.package_root.join(CLICK_SOUND_REL),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

pub fn click_sound_allowed(enabled: bool, last: Option<Instant>, now: Instant) -> bool {
    enabled && last.is_none_or(|prev| now.saturating_duration_since(prev) >= CLICK_SOUND_THROTTLE)
}

/// 轻量非阻塞播放点击短音效：优先 `pw-play` / `paplay` / `aplay`，缺失时静默跳过，不拉 GStreamer。
pub fn play_click_sound(enabled: bool, roots: &bot_glance_core::pet::PetRoots) {
    if !enabled {
        return;
    }
    let now = Instant::now();
    {
        let Ok(mut last) = LAST_CLICK_SOUND.lock() else {
            return;
        };
        if !click_sound_allowed(enabled, *last, now) {
            return;
        }
        *last = Some(now);
    }
    let Some(path) = click_sound_path(roots) else {
        return;
    };
    // 允许短音效自然重叠，但音频服务卡住时也不能无限积累线程或子进程。
    // 用 compare_exchange 自旋而不是 `fetch_update`：后者在新版 Rust 已改名
    // `try_update`，而本地 Guix Rust 1.98 还没有该名字，跨版本保持可用。
    let mut active = ACTIVE_SOUNDS.load(Ordering::Relaxed);
    loop {
        if active >= 3 {
            return;
        }
        match ACTIVE_SOUNDS.compare_exchange_weak(
            active,
            active + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(actual) => active = actual,
        }
    }
    let slot = SoundSlot;
    if let Err(err) = thread::Builder::new()
        .name("click-sound".to_owned())
        .stack_size(256 * 1024)
        .spawn(move || {
            let _slot = slot;
            let deadline = Instant::now() + Duration::from_secs(3);
            for (bin, args) in [
                ("pw-play", vec!["--volume".to_owned(), "0.5".to_owned()]),
                ("paplay", vec!["--volume=32768".to_owned()]),
                ("aplay", vec!["-q".to_owned()]),
            ] {
                if Instant::now() >= deadline {
                    break;
                }
                let player = std::process::Command::new(bin)
                    .args(&args)
                    .arg(&path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                if player.is_ok_and(|child| player_finished(child, deadline)) {
                    return;
                }
            }
        })
    {
        log::warn!("click: cannot start playback worker: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_real_dsh_pet_webm_with_alpha_if_installed() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let webm_dir =
            std::path::PathBuf::from(home).join(".local/share/bot-glance/pet-assets/webm");
        let Ok(entries) = std::fs::read_dir(&webm_dir) else {
            return;
        };
        let Some(path) = entries
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "webm"))
        else {
            return;
        };
        let track = WebmTrack::from_file(&path).expect("parse real dsh-pet webm");
        assert_eq!((track.width, track.height), (640, 360));
        assert!(track.alpha_mode);
        assert!(!track.packets.is_empty());

        let mut dec = VpxDecoder::new_single_thread().expect("init libvpx");
        let mut buf = vec![0u8; FRAME_SIZE];
        let mut decoded = None;
        for pkt in track.packets.iter().take(10) {
            if let Some(dims) = dec
                .decode_argb(track.color_bytes(pkt), track.alpha_bytes(pkt), &mut buf)
                .expect("decode packet")
            {
                decoded = Some(dims);
                break;
            }
        }
        assert_eq!(decoded, Some((640, 360)));
        // 透明角点应为 0（alpha < 8 已清零），且角色区域应存在不透明像素。
        assert_eq!(buf[3], 0, "corner pixel should be transparent");
        let opaque_pixels = buf
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 200)
            .count();
        assert!(
            opaque_pixels > 1000,
            "character should have visible opaque pixels, got {opaque_pixels}"
        );
    }

    #[test]
    fn latest_frame_exchanges_two_allocations_without_a_third_copy() {
        let mut frame = FrameBuffer {
            width: 1,
            height: 1,
            generation: 1,
            argb: vec![1; 4],
        };
        let mut prev = vec![2; 4];
        let (a, b) = (frame.argb.as_ptr(), prev.as_ptr());
        assert_eq!(frame.exchange(0, &mut prev), Some((1, (1, 1))));
        assert_eq!((frame.argb.as_ptr(), prev.as_ptr()), (b, a));
        assert_eq!(prev, [1; 4]);
        assert_eq!(frame.exchange(1, &mut prev), None);
        frame.generation += 1;
        frame.width = 1;
        assert_eq!(frame.exchange(1, &mut prev), Some((2, (1, 1))));
        assert_eq!((frame.argb.as_ptr(), prev.as_ptr()), (a, b));
    }

    #[test]
    fn stalled_click_player_is_stopped_and_reaped() {
        let child = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(!player_finished(child, Instant::now()));
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn nonexistent_file_fails_before_spawning_worker() {
        assert!(PetPlayer::play(
            Path::new("/nonexistent/bot-glance-vpx-test.webm"),
            EndMode::Once,
            None,
        )
        .is_err());
    }
}
