//! 双缓冲 Wayland `wl_shm` 像素槽（`memfd_create` + `mmap` + `cairo::ImageSurface`）。
//!
//! 零 GPU / 零 Mesa / 零 LLVM 依赖：每个紧贴内容尺寸的小层窗口只需几百 KB 共享内存，
//! 合成器仍在扫描某槽位时自动切到另一槽位，收到 `wl_buffer::Event::Release` 后立即复用。

use std::ffi::CString;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_shm_pool};
use wayland_client::{Dispatch, QueueHandle};

/// 单个可复用 SHM 缓冲槽（ARGB8888 预乘像素，与 Cairo `Format::ARgb32` 逐字节一致）。
pub struct ShmSlot {
    _fd: OwnedFd,
    pool: wl_shm_pool::WlShmPool,
    pub buffer: wl_buffer::WlBuffer,
    ptr: NonNull<u8>,
    len: usize,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub busy: bool,
}

// SAFETY: `ShmSlot` 仅由 Wayland 主线程独占访问与释放，不会跨线程共享。
unsafe impl Send for ShmSlot {}

impl ShmSlot {
    pub fn create<D>(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
        width: i32,
        height: i32,
        tag: &str,
    ) -> Result<Self, String>
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
    {
        let width = width.max(1);
        let height = height.max(1);
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| "SHM stride overflow".to_owned())?;
        let len = (stride as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| "SHM buffer size overflow".to_owned())?;

        let fd = create_shm_fd(tag, len)?;
        // SAFETY: `fd` 是已 `ftruncate` 为 `len` 字节的匿名共享内存文件描述符，`mmap` 返回有效读写页。
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                std::os::fd::AsRawFd::as_raw_fd(&fd),
                0,
            )
        };
        if raw == libc::MAP_FAILED || raw.is_null() {
            return Err(format!(
                "mmap SHM 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let ptr = NonNull::new(raw.cast::<u8>()).ok_or_else(|| "null mmap".to_owned())?;
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, qh, ());
        Ok(Self {
            _fd: fd,
            pool,
            buffer,
            ptr,
            len,
            width,
            height,
            stride,
            busy: false,
        })
    }

    pub fn matches(&self, width: i32, height: i32) -> bool {
        self.width == width.max(1) && self.height == height.max(1)
    }

    /// 用 Cairo 直接在 SHM 像素页上绘制（零中间拷贝）；绘制前自动清透明。
    pub fn draw_cairo<F>(&mut self, draw: F) -> Result<(), String>
    where
        F: FnOnce(&cairo::Context, i32, i32),
    {
        // SAFETY: `self.ptr` 指向 `self.len` 字节可写映射页，且调用方独占 `&mut self`（非 busy）。
        unsafe {
            std::ptr::write_bytes(self.ptr.as_ptr(), 0, self.len);
        }
        // SAFETY: `self.ptr` 对齐且覆盖 `height * stride` 字节 ARGB32；`surface` 在本函数返回前
        // 完整 `flush` 并 `drop`，绝不超出 `self` 生命周期。
        let surface = unsafe {
            cairo::ImageSurface::create_for_data_unsafe(
                self.ptr.as_ptr(),
                cairo::Format::ARgb32,
                self.width,
                self.height,
                self.stride,
            )
        }
        .map_err(|e| format!("无法创建 Cairo SHM Surface：{e}"))?;
        let cr =
            cairo::Context::new(&surface).map_err(|e| format!("无法创建 Cairo Context：{e}"))?;
        draw(&cr, self.width, self.height);
        drop(cr);
        surface.flush();
        drop(surface);
        Ok(())
    }

    /// 直接访问底层像素切片（用于快速拷贝/缩放预乘 ARGB8888 帧）。
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        // SAFETY: `self.ptr` 指向有效可写映射页 `self.len` 字节，且调用方独占 `&mut self`。
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for ShmSlot {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
        // SAFETY: `self.ptr` 与 `self.len` 严格配对自 `mmap`。
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}

/// 简单的双缓冲池：按需重建匹配尺寸的槽位，零额外常驻内存。
#[derive(Default)]
pub struct DoubleShmBuffer {
    slots: [Option<ShmSlot>; 2],
}

impl DoubleShmBuffer {
    pub fn new() -> Self {
        Self {
            slots: [None, None],
        }
    }

    /// 获取一个空闲且匹配 `(width, height)` 的缓冲槽（必要时原地重建）。
    pub fn acquire<D>(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
        width: i32,
        height: i32,
        tag: &str,
    ) -> Result<&mut ShmSlot, String>
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
    {
        let width = width.max(1);
        let height = height.max(1);
        // 优先挑一个空闲槽；如果两槽都忙（合成器极少见情况），挑 0 号槽重建。
        let idx = if self.slots[0].as_ref().is_none_or(|s| !s.busy) {
            0
        } else if self.slots[1].as_ref().is_none_or(|s| !s.busy) {
            1
        } else {
            0
        };
        let needs_alloc = self.slots[idx]
            .as_ref()
            .is_none_or(|s| !s.matches(width, height) || s.busy);
        if needs_alloc {
            self.slots[idx] = Some(ShmSlot::create(shm, qh, width, height, tag)?);
        }
        Ok(self.slots[idx].as_mut().expect("slot just allocated"))
    }

    pub fn mark_released(&mut self, released: &wl_buffer::WlBuffer) {
        for slot in self.slots.iter_mut().flatten() {
            if &slot.buffer == released {
                slot.busy = false;
            }
        }
    }

    /// 隐藏/回收时立刻释放共享内存页（如气泡关闭时 0 字节占用）。
    pub fn clear(&mut self) {
        self.slots[0] = None;
        self.slots[1] = None;
    }
}

fn create_shm_fd(tag: &str, len: usize) -> Result<OwnedFd, String> {
    let cname = CString::new(format!("bot-glance-{tag}")).unwrap_or_else(|_| {
        CString::new("bot-glance-shm").expect("static string has no interior NUL")
    });
    // SAFETY: `SYS_memfd_create` 接收以 NUL 结尾的名称与标志位，返回新 fd 或 -1。
    let raw_fd = unsafe {
        libc::syscall(
            libc::SYS_memfd_create,
            cname.as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    } as libc::c_int;
    if raw_fd < 0 {
        return Err(format!(
            "memfd_create 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `raw_fd` 是刚成功创建且尚未托管的合法文件描述符。
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    // SAFETY: `ftruncate` 设置匿名共享内存文件长度。
    let rc = unsafe { libc::ftruncate(std::os::fd::AsRawFd::as_raw_fd(&fd), len as libc::off_t) };
    if rc != 0 {
        return Err(format!(
            "ftruncate SHM 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(fd)
}
