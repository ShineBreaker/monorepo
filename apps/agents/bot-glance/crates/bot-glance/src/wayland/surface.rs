//! 紧贴内容尺寸的原生 Wayland Layer-Shell 表面封装（`wl_surface` + `zwlr_layer_surface_v1`）。
//!
//! 关键内存优势：
//! - 桌宠窗口仅分配 `body_w × body_h`（约 462×260 ≈ 480 KB/槽），而非全屏 2560×1440（14.7 MB/槽）；
//! - 气泡窗口仅在显示期间分配（约 150 KB），隐藏时立即 `hide()` 归还 100% 共享内存；
//! - 移动桌宠/徽章位置只需 `set_margin` + `commit`，零重绘、零帧拷、零抖动。

use super::shm::DoubleShmBuffer;
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_region, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

fn parse_wl_layer(layer: &str) -> zwlr_layer_shell_v1::Layer {
    match layer.trim().to_ascii_lowercase().as_str() {
        "top" => zwlr_layer_shell_v1::Layer::Top,
        "bottom" => zwlr_layer_shell_v1::Layer::Bottom,
        _ => zwlr_layer_shell_v1::Layer::Overlay,
    }
}

/// 层变更是否需要立即提交：层未变化时不必提交；未映射表面在 unmap 后协议会清空缓存的
/// 锚点/尺寸，此时裸提交 `set_layer` 会触发 "width 0 requested without setting left and
/// right anchors" 并断开整个 Wayland 连接，正确做法是把 layer 留在 pending 状态，
/// 等 `prepare_present` 连同完整 layer 状态一起提交。
fn layer_change_needs_commit(
    current: &str,
    next: &str,
    visible: bool,
    configured: bool,
    awaiting_configure: bool,
) -> bool {
    parse_wl_layer(current) != parse_wl_layer(next) && (visible || configured || awaiting_configure)
}

/// 重发 layer surface 的完整请求状态。smithay（niri）在 null commit 取消映射后会丢失锚点、
/// 尺寸与边距等状态：重新映射或改尺寸时只发锚点会得到 width=0 且无左右锚点的协议错误。
fn request_layer_state(
    layer_surface: &ZwlrLayerSurfaceV1,
    width: i32,
    height: i32,
    left: i32,
    top: i32,
) {
    layer_surface.set_anchor(Anchor::Top | Anchor::Left);
    layer_surface.set_exclusive_zone(-1);
    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer_surface.set_size(width.max(1) as u32, height.max(1) as u32);
    layer_surface.set_margin(top, 0, 0, left);
}

/// 由请求尺寸与合成器 `configure` 尺寸得到实际表面缓冲尺寸（0 表示由客户端自选，沿用请求值）。
/// 贴边时 smithay/niri 会把 configure 尺寸夹小到屏幕内剩余空间；它只决定缓冲分配与裁剪，
/// 绝不能覆盖客户端请求的规范尺寸（绘制坐标系与变换枢轴都以规范尺寸为准）。
fn configured_size(logical_w: i32, logical_h: i32, width: u32, height: u32) -> (i32, i32) {
    (
        if width > 0 { width as i32 } else { logical_w },
        if height > 0 { height as i32 } else { logical_h },
    )
}

/// 单个原生层窗口表面。
pub struct LayerSurface {
    pub surface: wl_surface::WlSurface,
    pub layer_surface: ZwlrLayerSurfaceV1,
    pub buffers: DoubleShmBuffer,
    pub logical_w: i32,
    pub logical_h: i32,
    /// 合成器最近一次 `configure` 实际给的表面尺寸：贴边时 smithay/wlroots 的 arrange 会把它
    /// 夹小到剩余可用空间，只影响缓冲分配与裁剪，不能覆盖 `logical_*`（绘制坐标系以请求尺寸为准）。
    pub configured_w: i32,
    pub configured_h: i32,
    pub margin_left: i32,
    pub margin_top: i32,
    pub scale: i32,
    pub configured: bool,
    pub awaiting_configure: bool,
    pub visible: bool,
    pub output_key: String,
    tag: String,
    compositor: wl_compositor::WlCompositor,
    shell: ZwlrLayerShellV1,
    queue: QueueHandle<super::WaylandState>,
    namespace: String,
    layer: String,
    output: Option<wl_output::WlOutput>,
    closed: bool,
    grab: Option<Box<LayerSurface>>,
}

impl LayerSurface {
    #[allow(
        clippy::too_many_arguments,
        reason = "Wayland surface construction needs compositor globals, geometry, and target output"
    )]
    pub fn create(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        output: Option<&wl_output::WlOutput>,
        output_key: String,
        layer: &str,
        namespace: &str,
        width: i32,
        height: i32,
        scale: i32,
        tag: &str,
    ) -> Self {
        Self::create_inner(
            compositor,
            layer_shell,
            qh,
            output,
            output_key,
            layer,
            namespace,
            width,
            height,
            scale,
            tag,
            true,
        )
    }

    /// 创建初始未映射（隐藏）的层表面：首次真正显示前不发送初始空提交，避免无意义的 1×1 configure 与 unmap。
    #[allow(
        clippy::too_many_arguments,
        reason = "Wayland surface construction needs compositor globals, geometry, and target output"
    )]
    pub fn create_hidden(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        output: Option<&wl_output::WlOutput>,
        output_key: String,
        layer: &str,
        namespace: &str,
        scale: i32,
        tag: &str,
    ) -> Self {
        Self::create_inner(
            compositor,
            layer_shell,
            qh,
            output,
            output_key,
            layer,
            namespace,
            1,
            1,
            scale,
            tag,
            false,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Internal Wayland surface constructor shares globals, geometry, target output, and initial commit state"
    )]
    fn create_inner(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        output: Option<&wl_output::WlOutput>,
        output_key: String,
        layer: &str,
        namespace: &str,
        width: i32,
        height: i32,
        scale: i32,
        tag: &str,
        initial_commit: bool,
    ) -> Self {
        let surface = compositor.create_surface(qh, ());
        let wl_layer = parse_wl_layer(layer);
        let layer_surface =
            layer_shell.get_layer_surface(&surface, output, wl_layer, namespace.to_owned(), qh, ());
        let w = width.max(1);
        let h = height.max(1);
        request_layer_state(&layer_surface, w, h, 0, 0);
        if surface.version() >= 3 {
            surface.set_buffer_scale(scale.max(1));
        }
        if initial_commit {
            // 首次空提交触发合成器回发 `configure`。
            surface.commit();
        }
        Self {
            surface,
            layer_surface,
            buffers: DoubleShmBuffer::new(),
            logical_w: w,
            logical_h: h,
            configured_w: w,
            configured_h: h,
            margin_left: 0,
            margin_top: 0,
            scale: scale.max(1),
            configured: false,
            awaiting_configure: initial_commit,
            visible: false,
            output_key,
            tag: tag.to_owned(),
            compositor: compositor.clone(),
            shell: layer_shell.clone(),
            queue: qh.clone(),
            namespace: namespace.to_owned(),
            layer: layer.to_owned(),
            output: output.cloned(),
            closed: false,
            grab: None,
        }
    }

    /// Layer-shell 的输出在创建时固定。拖动时保留按下表面的隐式抓取，
    /// 用另一张紧贴内容的表面跟随指针，避免跨屏销毁抓取或累加局部位移。
    pub fn retarget(
        &mut self,
        output: &super::monitors::OutputInfo,
        index: usize,
        input: Option<(i32, i32, i32, i32)>,
        dragging: bool,
    ) -> bool {
        if !self.closed
            && self.output.as_ref() == Some(&output.wl_output)
            && self.scale == output.scale
            && (!dragging || self.grab.is_some())
        {
            // 同一代理也可能延迟收到 connector，或因其它屏拔出改变回退序号。
            if output.connector.is_empty() || self.output_key != output.connector.trim() {
                self.output_key = output.key(index);
            }
            return false;
        }
        let next = Self::create_inner(
            &self.compositor,
            &self.shell,
            &self.queue,
            Some(&output.wl_output),
            output.key(index),
            &self.layer,
            &self.namespace,
            self.logical_w,
            self.logical_h,
            output.scale,
            &self.tag,
            input.is_some(),
        );
        next.set_input_rect(&self.compositor, &self.queue, input);
        let mut old = std::mem::replace(self, next);
        if dragging {
            self.grab = old.grab.take().or_else(|| Some(Box::new(old)));
        }
        true
    }

    pub fn end_grab(&mut self) {
        self.grab = None;
    }

    pub fn mark_closed(&mut self, layer: &ZwlrLayerSurfaceV1) -> bool {
        if self.matches_layer(layer) {
            self.closed = true;
            self.configured = false;
            return true;
        }
        self.grab.as_ref().is_some_and(|g| g.matches_layer(layer))
    }

    pub fn matches_surface(&self, s: &wl_surface::WlSurface) -> bool {
        self.surface.id() == s.id() || self.grab.as_ref().is_some_and(|g| g.surface.id() == s.id())
    }

    pub fn matches_layer(&self, l: &ZwlrLayerSurfaceV1) -> bool {
        self.layer_surface.id() == l.id()
    }

    pub fn on_configure(&mut self, serial: u32, width: u32, height: u32) {
        self.layer_surface.ack_configure(serial);
        // 只记录合成器给的实际表面尺寸（用于分配匹配的缓冲并裁剪）；
        // logical_* 始终代表客户端请求的规范尺寸，不能被贴边时收到的夹小 configure 覆盖，
        // 否则绘制会按被夹小的表面拉伸整帧（角色变扁且变换枢轴错位）。
        let (cw, ch) = configured_size(self.logical_w, self.logical_h, width, height);
        self.configured_w = cw;
        self.configured_h = ch;
        self.configured = true;
        self.awaiting_configure = false;
    }

    pub fn on_buffer_release(&mut self, buffer: &wl_buffer::WlBuffer) {
        self.buffers.mark_released(buffer);
        if let Some(grab) = &mut self.grab {
            grab.buffers.mark_released(buffer);
        }
    }

    /// 移动表面在当前显示器内的逻辑位置（原子提交，零像素重绘）。
    pub fn set_position(&mut self, left: i32, top: i32) {
        if self.margin_left == left && self.margin_top == top {
            return;
        }
        self.margin_left = left;
        self.margin_top = top;
        self.layer_surface.set_margin(top, 0, 0, left);
        if self.visible || self.configured || self.awaiting_configure {
            self.surface.commit();
        }
    }

    /// 调整表面逻辑尺寸并向合成器发起新的 configure 往返，严格遵守 `zwlr_layer_shell_v1` 协议。
    pub fn set_size(&mut self, width: i32, height: i32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.logical_w == w && self.logical_h == h {
            return;
        }
        self.logical_w = w;
        self.logical_h = h;
        self.layer_surface.set_size(w as u32, h as u32);
        self.configured = false;
        self.awaiting_configure = true;
        self.surface.commit();
    }

    /// 为下一次 `present_cairo` 对齐目标逻辑尺寸与位置：
    /// 若表面刚从 `hide()` 恢复、尚未 configure 或目标尺寸变化，则先提交一次状态变更并等待
    /// 合成器回发 `configure`（返回 `false`）；尺寸与 configure 完全一致时返回 `true`。
    pub fn prepare_present(&mut self, width: i32, height: i32, left: i32, top: i32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        let size_changed = self.logical_w != w || self.logical_h != h;
        let pos_changed = self.margin_left != left || self.margin_top != top;

        if size_changed {
            self.logical_w = w;
            self.logical_h = h;
        }
        if pos_changed {
            self.margin_left = left;
            self.margin_top = top;
        }

        if !self.configured || size_changed {
            // `zwlr_layer_shell_v1` 要求在 unmap（attach null）后或尺寸变化时先提交空/状态帧
            // 拿到新 `configure` 并 `ack_configure`，才能附加新尺寸缓冲。
            // 另外 smithay（niri）会在 unmap 时把 layer surface 的 pending 状态整体重置为默认
            // （layer 回到 Background、锚点/尺寸清空），所以重显时还必须连 layer 一起重发，
            // 否则气泡重新显示后会落到底层、被普通窗口盖住。
            if !self.awaiting_configure || size_changed || pos_changed {
                self.configured = false;
                self.awaiting_configure = true;
                if self.layer_surface.version() >= 2 {
                    self.layer_surface.set_layer(parse_wl_layer(&self.layer));
                }
                request_layer_state(&self.layer_surface, w, h, left, top);
                self.surface.commit();
            }
            return false;
        }
        if pos_changed {
            self.layer_surface.set_margin(top, 0, 0, left);
        }
        true
    }

    /// 设置输入命中矩形；`None` 表示整块表面可穿透（不拦截鼠标点击）。
    pub fn set_input_rect<D>(
        &self,
        compositor: &wl_compositor::WlCompositor,
        qh: &QueueHandle<D>,
        rect: Option<(i32, i32, i32, i32)>,
    ) where
        D: Dispatch<wl_region::WlRegion, ()> + 'static,
    {
        let region = compositor.create_region(qh, ());
        if let Some((x, y, w, h)) = rect {
            if w > 0 && h > 0 {
                region.add(x, y, w, h);
            }
        }
        self.surface.set_input_region(Some(&region));
        region.destroy();
    }

    /// 隐藏表面并彻底释放 SHM 像素页（0 字节常驻）；重置 `configured` 以确保下次重显前走完整 configure。
    pub fn hide(&mut self) {
        if !self.visible && !self.configured && !self.awaiting_configure {
            return;
        }
        self.visible = false;
        self.configured = false;
        self.awaiting_configure = false;
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.buffers.clear();
    }

    /// 用 Cairo 直接绘制当前物理分辨率缓冲并提交到合成器。
    pub fn present_cairo<D, F>(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
        draw: F,
    ) -> Result<(), String>
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
        F: FnOnce(&cairo::Context, f64, f64),
    {
        if !self.configured {
            return Ok(());
        }
        self.present_frame(shm, qh, draw)?;
        if let Some(grab) = self.grab.as_mut().filter(|g| g.visible) {
            // SHM 每次绘制前已清零；不能 attach(NULL)，否则会丢失 release。
            grab.present_frame(shm, qh, |_, _, _| {})?;
            grab.visible = false;
        }
        Ok(())
    }

    fn present_frame<D, F>(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
        draw: F,
    ) -> Result<(), String>
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
        F: FnOnce(&cairo::Context, f64, f64),
    {
        let scale = self.scale.max(1);
        // 缓冲按合成器实际 configure 的尺寸分配；绘制回调始终拿到规范逻辑尺寸，
        // 被贴边夹小的表面只会裁剪内容，不会把整帧压进更小的缓冲里造成变形。
        let phys_w = (self.configured_w * scale).max(1);
        let phys_h = (self.configured_h * scale).max(1);
        let logical_w = f64::from(self.logical_w);
        let logical_h = f64::from(self.logical_h);
        if self.surface.version() >= 3 {
            self.surface.set_buffer_scale(scale);
        }
        let slot = self.buffers.acquire(shm, qh, phys_w, phys_h, &self.tag)?;
        slot.draw_cairo(|cr, _, _| {
            cr.scale(f64::from(scale), f64::from(scale));
            draw(cr, logical_w, logical_h);
        })?;
        slot.busy = true;
        self.visible = true;
        self.surface.attach(Some(&slot.buffer), 0, 0);
        if self.surface.version() >= 4 {
            self.surface.damage_buffer(0, 0, phys_w, phys_h);
        } else {
            self.surface.damage(0, 0, self.logical_w, self.logical_h);
        }
        self.surface.commit();
        Ok(())
    }

    pub fn set_layer(&mut self, layer: &str) {
        let next = parse_wl_layer(layer);
        if parse_wl_layer(&self.layer) == next {
            return;
        }
        let commit = layer_change_needs_commit(
            &self.layer,
            layer,
            self.visible,
            self.configured,
            self.awaiting_configure,
        );
        self.layer = layer.to_owned();
        if self.layer_surface.version() >= 2 {
            self.layer_surface.set_layer(next);
            if commit {
                self.surface.commit();
            }
        }
    }
}

impl Drop for LayerSurface {
    fn drop(&mut self) {
        self.buffers.clear();
        self.layer_surface.destroy();
        self.surface.destroy();
    }
}

/// 把 Wayland 常量指针的按钮码映射成高层按键语义。
pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// 辅助函数：把 `zwlr_layer_surface_v1::Event` 过滤提取为 configure 或 closed。
pub enum LayerSurfaceEvent {
    Configure {
        serial: u32,
        width: u32,
        height: u32,
    },
    Closed,
}

impl LayerSurfaceEvent {
    pub fn from_wl(event: zwlr_layer_surface_v1::Event) -> Self {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => Self::Configure {
                serial,
                width,
                height,
            },
            zwlr_layer_surface_v1::Event::Closed => Self::Closed,
            _ => Self::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{configured_size, layer_change_needs_commit};

    #[test]
    fn clamped_configure_only_shrinks_buffer_extent_not_requested_size() {
        // niri(smithay) 在贴边时把 configure 尺寸夹小到屏幕内剩余空间：
        // 只更新实际缓冲尺寸，不能改写客户端请求的规范尺寸。
        assert_eq!(configured_size(462, 260, 168, 260), (168, 260));
        assert_eq!(configured_size(462, 260, 462, 40), (462, 40));
        // 0 表示由客户端自选尺寸：沿用请求值，与旧行为一致。
        assert_eq!(configured_size(462, 260, 0, 0), (462, 260));
        assert_eq!(configured_size(120, 120, 0, 80), (120, 80));
    }

    #[test]
    fn layer_change_only_commits_for_mapped_or_pending_surfaces() {
        // 层未变化：配置热重载不应产生额外 commit。
        assert!(!layer_change_needs_commit("top", "top", true, true, true));
        // 隐藏中的未映射气泡：留待 prepare_present 与完整 layer 状态一起提交。
        assert!(!layer_change_needs_commit(
            "top", "overlay", false, false, false
        ));
        // 已显示、已 configure 或等待首次 configure 的表面可以立即提交。
        assert!(layer_change_needs_commit(
            "top", "overlay", true, false, false
        ));
        assert!(layer_change_needs_commit(
            "top", "overlay", false, true, false
        ));
        assert!(layer_change_needs_commit(
            "top", "overlay", false, false, true
        ));
    }
}
