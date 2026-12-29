//! 原生 Wayland 多显示器拓扑跟踪（`wl_output` + `zxdg_output_v1`）。

use bot_glance_shared::pet::geometry::Rect;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::ZxdgOutputV1;

/// 单个 Wayland 输出的当前状态。
#[derive(Clone)]
pub struct OutputInfo {
    pub global_name: u32,
    pub wl_output: WlOutput,
    pub xdg_output: Option<ZxdgOutputV1>,
    pub connector: String,
    pub logical_x: i32,
    pub logical_y: i32,
    pub logical_w: i32,
    pub logical_h: i32,
    pub mode_w: i32,
    pub mode_h: i32,
    pub scale: i32,
    pub has_logical_pos: bool,
    pub has_logical_size: bool,
}

impl OutputInfo {
    pub fn new(global_name: u32, wl_output: WlOutput) -> Self {
        Self {
            global_name,
            wl_output,
            xdg_output: None,
            connector: String::new(),
            logical_x: 0,
            logical_y: 0,
            logical_w: 0,
            logical_h: 0,
            mode_w: 1920,
            mode_h: 1080,
            scale: 1,
            has_logical_pos: false,
            has_logical_size: false,
        }
    }

    pub fn effective_width(&self) -> i32 {
        if self.has_logical_size && self.logical_w > 0 {
            self.logical_w
        } else {
            (self.mode_w / self.scale.max(1)).max(1)
        }
    }

    pub fn effective_height(&self) -> i32 {
        if self.has_logical_size && self.logical_h > 0 {
            self.logical_h
        } else {
            (self.mode_h / self.scale.max(1)).max(1)
        }
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: f64::from(self.logical_x),
            y: f64::from(self.logical_y),
            width: f64::from(self.effective_width()),
            height: f64::from(self.effective_height()),
        }
    }

    pub fn key(&self, fallback_index: usize) -> String {
        if !self.connector.trim().is_empty() {
            self.connector.trim().to_owned()
        } else {
            format!("output-{fallback_index}")
        }
    }
}

/// 全部在线输出集合。
#[derive(Default)]
pub struct OutputSet {
    pub outputs: Vec<OutputInfo>,
}

impl OutputSet {
    pub fn areas(&self) -> Vec<bot_glance_shared::pet::geometry::displays::MonitorArea> {
        self.outputs
            .iter()
            .enumerate()
            .map(
                |(index, output)| bot_glance_shared::pet::geometry::displays::MonitorArea {
                    key: output.key(index),
                    area: output.rect(),
                },
            )
            .collect()
    }

    pub fn rects(&self) -> Vec<Rect> {
        self.outputs.iter().map(OutputInfo::rect).collect()
    }

    pub fn primary_size(&self) -> (i32, i32) {
        self.outputs
            .first()
            .map(|o| (o.effective_width(), o.effective_height()))
            .unwrap_or((1920, 1080))
    }

    pub fn by_key(&self, key: &str) -> Option<&OutputInfo> {
        self.outputs
            .iter()
            .enumerate()
            .find(|(i, o)| o.key(*i) == key)
            .map(|(_, o)| o)
    }

    pub fn find_containing(&self, gx: f64, gy: f64) -> Option<(usize, &OutputInfo)> {
        self.outputs.iter().enumerate().find(|(_, o)| {
            let r = o.rect();
            gx >= r.x && gx < r.x + r.width && gy >= r.y && gy < r.y + r.height
        })
    }

    pub fn nearest_or_first(&self, gx: f64, gy: f64) -> Option<(usize, &OutputInfo)> {
        if let Some(hit) = self.find_containing(gx, gy) {
            return Some(hit);
        }
        self.outputs.iter().enumerate().min_by(|(_, a), (_, b)| {
            let da = dist_sq_to_rect(gx, gy, a.rect());
            let db = dist_sq_to_rect(gx, gy, b.rect());
            da.total_cmp(&db)
        })
    }
}

fn dist_sq_to_rect(x: f64, y: f64, r: Rect) -> f64 {
    let cx = x.clamp(r.x, r.x + r.width);
    let cy = y.clamp(r.y, r.y + r.height);
    (x - cx).powi(2) + (y - cy).powi(2)
}
