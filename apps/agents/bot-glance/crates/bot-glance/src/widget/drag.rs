//! 长按之后拖动悬浮窗。Wayland 合成器在指针抓取（按住左键）期间给的局部坐标始终以按下时的
//! 窗口位置为原点：窗口被移动后坐标不会跟着重算（niri 与 sway 实测；niri 还会在窗口移动后
//! 重发同一坐标的 motion 事件）。所以拖动以按下时的窗口位置为固定锚点：
//! 目标位置 = 按下时位置 + (当前局部坐标 − 按下点)，不追踪窗口已经画到哪里。

use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::{gdk, DropTarget, EventControllerMotion, GestureLongPress};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// 短按允许的最大位移；超过就不是点，是拖或误触。
const CLICK_SLACK: f64 = 6.0;

/// GTK 的长按时间（毫秒）；读不到用户设置时按它算。
const DEFAULT_LONG_PRESS_MS: u64 = 500;

pub type Position = (i32, i32);

/// 窗口左上角可以待的范围，两头都含。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bounds {
    pub min: Position,
    pub max: Position,
}

/// 带小数的位置落成整数像素，并留在范围内。
#[cfg(test)]
pub fn clamp(position: (f64, f64), bounds: Bounds) -> Position {
    let axis = |value: f64, (min, max): (i32, i32)| -> i32 {
        value.round().clamp(min as f64, max as f64) as i32
    };
    (
        axis(position.0, (bounds.min.0, bounds.max.0)),
        axis(position.1, (bounds.min.1, bounds.max.1)),
    )
}

/// 一次拖动的状态。
#[derive(Debug, Default, PartialEq)]
pub struct Drag {
    /// 按下时的窗口左上角；抓取期间指针局部坐标以它为原点。
    origin: Option<Position>,
    /// 按下点，相对窗口。
    grab: Option<(f64, f64)>,
    /// 上一次指针局部坐标；合成器会重发相同坐标，重复的不再换算。
    last: Option<(f64, f64)>,
    /// 我们最近请求的位置。
    requested: Position,
    /// 自上一帧以来指针的最后一个落点，已经换算成窗口该去的位置。
    target: Option<Position>,
}

impl Drag {
    pub fn begin(&mut self, grab: (f64, f64), at: Position) {
        self.origin = Some(at);
        self.grab = Some(grab);
        self.last = Some(grab);
        self.requested = at;
        self.target = None;
    }

    pub fn active(&self) -> bool {
        self.origin.is_some()
    }

    /// 指针停在窗口内的 `point`。返回是否产生了新的待处理目标。
    pub fn moved_to(&mut self, point: (f64, f64)) -> bool {
        let (Some(origin), Some(grab)) = (self.origin, self.grab) else {
            return false;
        };
        if self.last == Some(point) {
            return false;
        }
        self.last = Some(point);
        let drift = (point.0 - grab.0, point.1 - grab.1);
        self.target = Some((
            origin.0 + drift.0.round() as i32,
            origin.1 + drift.1.round() as i32,
        ));
        true
    }

    /// 每帧一次：这一帧要不要动窗口。
    pub fn settle(&mut self, bounds: Bounds) -> Option<Position> {
        if !self.active() {
            return None;
        }
        let (x, y) = self.target.take()?;
        let target = (
            x.clamp(bounds.min.0, bounds.max.0),
            y.clamp(bounds.min.1, bounds.max.1),
        );
        if target == self.requested {
            return None;
        }
        self.requested = target;
        Some(target)
    }

    /// 松手：还没到帧的最后一个落点也算数，钳制后定稿；窗口就停在这里。
    pub fn end(&mut self, bounds: Bounds) -> Position {
        if let Some((x, y)) = self.target.take() {
            self.requested = (
                x.clamp(bounds.min.0, bounds.max.0),
                y.clamp(bounds.min.1, bounds.max.1),
            );
        }
        self.origin = None;
        self.grab = None;
        self.last = None;
        self.requested
    }
}

/// 拖动过程中悬浮窗要做的事。
pub trait Host {
    /// 窗口此刻的位置和可以待的范围。
    fn bounds(&self) -> (Position, Bounds);
    /// 拖动中每移动一步。
    fn moved(&self, to: Position);
    /// 松手或被打断：位置定了。
    fn settled(&self, at: Position);
    /// 左键短按，没拖起来。
    fn clicked(&self);
    /// 画在徽章上的拖动提示。
    fn set_dragging(&self, dragging: bool);
}

/// 一次长按拖动的接线状态：手势、帧时钟与拖动状态。悬浮窗攥着它，它只弱引用窗口。
pub(super) struct State {
    window: glib::WeakRef<gtk4::Window>,
    host: Rc<dyn Host>,
    drag: RefCell<Drag>,
    /// 这一回左键按在哪里，相对窗口；区分「短按」和「按下后拖了一下」。
    press_origin: Cell<Option<(f64, f64)>>,
    /// 长按手势本身。弱引用：手势的回调攥着 `State`，存强引用会成环。
    press: glib::WeakRef<GestureLongPress>,
}

impl State {
    /// 长按阈值改了：手势的延迟系数跟着换（见 [`delay_factor`]）。
    pub(super) fn set_long_press_ms(&self, ms: u64) {
        if let Some(press) = self.press.upgrade() {
            press.set_delay_factor(delay_factor(ms));
        }
    }

    /// 不经手势，直接当作长按刚触发：按下点相对窗口。真机验收用。
    #[cfg(test)]
    pub(super) fn press(&self, at: (f64, f64)) {
        pressed(self, at);
    }

    /// 不经手势，直接当作指针停在了 `point`。真机验收用。
    #[cfg(test)]
    pub(super) fn pointer(&self, point: (f64, f64)) {
        moved(self, point);
    }

    /// 不经手势，直接当作松开了左键。真机验收用。
    #[cfg(test)]
    pub(super) fn release(&self) {
        released(self);
    }

    /// 拖动状态此刻记着什么；真机验收排错用。
    #[cfg(test)]
    pub(super) fn describe(&self) -> String {
        let drag = self.drag.borrow();
        format!(
            "origin={:?} grab={:?} requested={:?} target={:?}",
            drag.origin, drag.grab, drag.requested, drag.target
        )
    }
}

/// 把长按拖动装到徽章上：按住 `long_press_ms` 之后跟着指针走，松手即定；没按够时间的
/// 左键按下算短按。返回接线状态。
pub fn install(
    window: &gtk4::Window,
    badge: &impl IsA<gtk4::Widget>,
    long_press_ms: u64,
    host: Rc<dyn Host>,
) -> Rc<State> {
    let press = GestureLongPress::new();
    press.set_button(1);
    press.set_delay_factor(delay_factor(long_press_ms));
    let state = Rc::new(State {
        window: window.downgrade(),
        host,
        drag: RefCell::new(Drag::default()),
        press_origin: Cell::new(None),
        press: press.downgrade(),
    });
    // 帧时钟的每一拍最多移动一次：两次移动之间合成器一定画过一帧，窗口不会一帧内被拉好几步。
    // 挂在 before-paint 上：它只要有一拍就发。update 不行，它只在窗口有持续动画、帧时钟
    // 处于 updating 时才每拍都发；悬浮窗空闲、完成、出错时是静止的，指针移动请求的那一拍
    // 只带「画」，挂在那儿就没人消费待处理的移动。
    // 帧时钟属于窗口的 surface，realize 之后才有。每一拍只有第一个回调拿得到待处理的移动，
    // 所以哪怕窗口反复 realize、多挂了几次，结果也一样。
    let owner = Rc::clone(&state);
    window.connect_realize(move |window| {
        if let Some(clock) = window.frame_clock() {
            let state = Rc::clone(&owner);
            clock.connect_before_paint(move |_| step(&state));
        }
    });
    {
        let state = Rc::clone(&state);
        press.connect_begin(move |gesture, sequence| {
            state.press_origin.set(gesture.point(sequence));
        });
    }
    {
        let state = Rc::clone(&state);
        press.connect_pressed(move |_, x, y| pressed(&state, (x, y)));
    }
    {
        let state = Rc::clone(&state);
        press.connect_cancelled(move |gesture| {
            // 计时到期之前就松了，或者动了：只有原地松开才算短按。
            let now = gesture.point(gesture.current_sequence().as_ref());
            let moved = match (state.press_origin.get(), now) {
                (Some((ox, oy)), Some((nx, ny))) => (nx - ox).hypot(ny - oy) >= CLICK_SLACK,
                _ => true,
            };
            if !moved {
                state.host.clicked();
            }
        });
    }
    {
        let state = Rc::clone(&state);
        press.connect_end(move |_, _| released(&state));
    }
    {
        let state = Rc::clone(&state);
        press.connect_cancel(move |_, _| released(&state));
    }
    badge.add_controller(press);

    let motion = EventControllerMotion::new();
    {
        let state = Rc::clone(&state);
        motion.connect_motion(move |_, x, y| moved(&state, (x, y)));
    }
    badge.add_controller(motion);
    state
}

/// 在 `target` 上接受文件拖放：优先 `gdk::FileList`，再退回 `text/uri-list` 字符串。
/// 拖到上面时给 `target` 挂 `drag-over` 类，松手后把本地绝对路径交给 `on_paths`。
#[allow(
    dead_code,
    reason = "保留给现有文件拖放调用方的兼容 API；当前调用点改用 install_smart_drop"
)]
pub(super) fn install_file_drop(
    target: &impl IsA<gtk4::Widget>,
    on_paths: impl Fn(Vec<PathBuf>) + 'static,
) {
    let on_paths: Rc<dyn Fn(Vec<PathBuf>)> = Rc::new(on_paths);
    add_file_drop(
        target,
        gdk::FileList::static_type(),
        |value| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return Vec::new();
            };
            list.files().iter().filter_map(gio::File::path).collect()
        },
        Rc::clone(&on_paths),
    );
    add_file_drop(
        target,
        String::static_type(),
        |value| {
            let Ok(text) = value.get::<String>() else {
                return Vec::new();
            };
            parse_uri_list(&text)
        },
        on_paths,
    );
}

/// 同时接受文件与纯文本的拖放：本地文件或 `text/uri-list` 走 `on_files`，
/// 其余非空文本走 `on_text`。
pub(super) fn install_smart_drop(
    target: &impl IsA<gtk4::Widget>,
    on_files: impl Fn(Vec<PathBuf>) + 'static,
    on_text: impl Fn(String) + 'static,
) {
    let on_files: Rc<dyn Fn(Vec<PathBuf>)> = Rc::new(on_files);
    let on_text: Rc<dyn Fn(String)> = Rc::new(on_text);
    add_file_drop(
        target,
        gdk::FileList::static_type(),
        |value| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return Vec::new();
            };
            list.files().iter().filter_map(gio::File::path).collect()
        },
        Rc::clone(&on_files),
    );
    let drop = DropTarget::new(String::static_type(), gdk::DragAction::COPY);
    drop.connect_enter(|target, _, _| {
        if let Some(widget) = target.widget() {
            widget.add_css_class("drag-over");
        }
        gdk::DragAction::COPY
    });
    drop.connect_leave(|target| {
        if let Some(widget) = target.widget() {
            widget.remove_css_class("drag-over");
        }
    });
    drop.connect_drop(move |target, value, _, _| {
        if let Some(widget) = target.widget() {
            widget.remove_css_class("drag-over");
        }
        let Ok(text) = value.get::<String>() else {
            return false;
        };
        let paths = parse_uri_list(&text);
        if !paths.is_empty() {
            on_files(paths);
            return true;
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        on_text(trimmed.to_owned());
        true
    });
    target.add_controller(drop);
}

fn is_pure_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let candidate =
        lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.");
    candidate && !text.chars().any(char::is_whitespace)
}

/// 拖入的纯文本是否应该直接唤起大爆炸：多词/较长/含换行且不是纯 URL。
pub(super) fn text_prefers_big_bang(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || is_pure_url(trimmed) {
        return false;
    }
    let has_space = trimmed.chars().any(char::is_whitespace);
    let long = trimmed.chars().count() > 12;
    has_space || long
}

fn add_file_drop(
    target: &impl IsA<gtk4::Widget>,
    value_type: glib::Type,
    extract: impl Fn(&glib::Value) -> Vec<PathBuf> + 'static,
    on_paths: Rc<dyn Fn(Vec<PathBuf>)>,
) {
    let drop = DropTarget::new(value_type, gdk::DragAction::COPY);
    drop.connect_enter(|target, _, _| {
        if let Some(widget) = target.widget() {
            widget.add_css_class("drag-over");
        }
        gdk::DragAction::COPY
    });
    drop.connect_leave(|target| {
        if let Some(widget) = target.widget() {
            widget.remove_css_class("drag-over");
        }
    });
    drop.connect_drop(move |target, value, _, _| {
        if let Some(widget) = target.widget() {
            widget.remove_css_class("drag-over");
        }
        let paths = extract(value);
        if paths.is_empty() {
            return false;
        }
        on_paths(paths);
        true
    });
    target.add_controller(drop);
}

/// 拖入的本地文件路径：每行一项，`#` 开头是注释；非本地 URI 忽略。
///
/// 标准 `text/uri-list` 每行是 `file://` URI；部分拖放源的 `text/plain` 只给
/// URL 编码后的绝对路径（`/home/a/%E4%B8%AD.txt`），这里一并解码。
pub(super) fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(parse_dropped_path)
        .collect()
}

fn parse_dropped_path(line: &str) -> Option<PathBuf> {
    if let Ok(url) = url::Url::parse(line) {
        if url.scheme() != "file" {
            return None;
        }
        return url.to_file_path().ok();
    }
    // 无 scheme：只认已存在的绝对路径（可能被 URL 编码）。
    if !line.starts_with('/') {
        return None;
    }
    let raw = PathBuf::from(line);
    if raw.exists() {
        return Some(raw);
    }
    let decoded = url::Url::parse(&format!("file://{line}"))
        .ok()?
        .to_file_path()
        .ok()?;
    decoded.exists().then_some(decoded)
}

/// 长按手势的延迟是 GTK 的长按时间乘一个系数，系数只认 0.5 到 2 倍。
fn delay_factor(long_press_ms: u64) -> f64 {
    let base = gtk4::Settings::default()
        .and_then(|settings| {
            settings
                .property_value("gtk-long-press-time")
                .get::<u32>()
                .ok()
        })
        .unwrap_or(DEFAULT_LONG_PRESS_MS as u32);
    (long_press_ms as f64 / base as f64).clamp(0.5, 2.0)
}

fn pressed(state: &State, at: (f64, f64)) {
    let Some(window) = state.window.upgrade() else {
        return;
    };
    let (position, _) = state.host.bounds();
    state.drag.borrow_mut().begin(at, position);
    state.host.set_dragging(true);
    window.queue_draw();
}

fn step(state: &State) {
    if !state.drag.borrow().active() {
        return;
    }
    let (_, bounds) = state.host.bounds();
    let moved = state.drag.borrow_mut().settle(bounds);
    if let Some(to) = moved {
        state.host.moved(to);
        // 这一帧要真的画出来并提交，移动才会随帧交给合成器。
        if let Some(window) = state.window.upgrade() {
            window.queue_draw();
        }
    }
}

fn moved(state: &State, point: (f64, f64)) {
    let pending = state.drag.borrow_mut().moved_to(point);
    if pending {
        if let Some(window) = state.window.upgrade() {
            window.queue_draw();
        }
    }
}

fn released(state: &State) {
    let mut drag = state.drag.borrow_mut();
    if !drag.active() {
        return;
    }
    let (_, bounds) = state.host.bounds();
    let at = drag.end(bounds);
    drop(drag);
    state.host.set_dragging(false);
    state.host.settled(at);
}

#[cfg(test)]
mod tests {
    use super::{clamp, delay_factor, Bounds, Drag, Position};
    use gtk4::prelude::*;
    use std::rc::Rc;

    const SCREEN: Bounds = Bounds {
        min: (0, 0),
        max: (1703, 1045),
    };

    /// 一步操作：指针移到屏幕上的某一点，或者过一帧。
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Pointer(i32, i32),
        Frame,
    }

    /// 按 `trace` 走一遍拖动。按下点相对窗口是 `grab`，窗口从 `start` 出发。
    /// 指针坐标是屏幕全局位置；抓取期间合成器给的局部坐标始终以按下时的位置为原点。
    /// 返回（窗口最后停下的位置，拖动过程中窗口每一帧的位置）。
    fn drag(
        trace: &[Step],
        grab: (f64, f64),
        start: Position,
        bounds: Bounds,
    ) -> (Position, Vec<Position>) {
        let mut drag = Drag::default();
        drag.begin(grab, start);
        let origin = (start.0 as f64, start.1 as f64);
        let mut position = start;
        let mut frames = Vec::new();

        for step in trace {
            match *step {
                Step::Pointer(x, y) => {
                    drag.moved_to((x as f64 - origin.0, y as f64 - origin.1));
                }
                Step::Frame => {
                    // 窗口按这一拍的待处理目标决定要不要动。
                    if let Some(to) = drag.settle(bounds) {
                        position = to;
                    }
                    frames.push(position);
                }
            }
        }
        let rest = drag.end(bounds);
        (rest, frames)
    }

    /// 一条轨迹走完后，指针应该还落在按下时抓住的那个点上（范围允许的话）。
    fn pointer_stays_on_the_grab_point(trace: &[Step]) {
        let grab = (26.0, 26.0);
        let start = (100, 100);
        let (rest, frames) = drag(trace, grab, start, SCREEN);
        let last = trace
            .iter()
            .rev()
            .find_map(|step| match *step {
                Step::Pointer(x, y) => Some((x as f64, y as f64)),
                Step::Frame => None,
            })
            .expect("the trace moves the pointer");
        let expected = (last.0 as i32 - 26, last.1 as i32 - 26);
        assert_eq!(rest, expected, "the pointer ends up back on the grab point");
        for (index, frame) in frames.iter().enumerate() {
            let distance = (frame.0 - expected.0).abs() + (frame.1 - expected.1).abs();
            assert!(
                distance <= 400,
                "frame {index}: the window is {distance}px away from where it should be"
            );
        }
    }

    use Step::{Frame, Pointer};

    #[test]
    fn a_slow_drag_keeps_the_pointer_on_the_grab_point() {
        pointer_stays_on_the_grab_point(&[
            Pointer(126, 126),
            Frame,
            Pointer(136, 126),
            Frame,
            Pointer(146, 131),
            Frame,
            Frame,
        ]);
    }

    /// 一帧之内来了好几个事件：只消费最后一个落点。
    #[test]
    fn a_fast_drag_does_not_overshoot_when_events_arrive_within_a_frame() {
        let (_, frames) = drag(
            &[
                Pointer(136, 126),
                Pointer(166, 126),
                Pointer(206, 126),
                Frame,
                Pointer(246, 126),
                Frame,
                Frame,
                Frame,
            ],
            (26.0, 26.0),
            (100, 100),
            SCREEN,
        );
        // 第一帧取帧内最后一个事件；之后没有新事件，窗口不再动。
        assert_eq!(frames, [(180, 100), (220, 100), (220, 100), (220, 100)]);
    }

    /// 指针停下之后窗口不能被拉回去，不管停下时合成器画没画上刚才那一步。
    #[test]
    fn standing_still_after_a_move_does_not_pull_the_window_back() {
        let (rest, frames) = drag(
            &[
                Pointer(136, 126),
                Frame,
                Pointer(136, 126),
                Frame,
                Frame,
                Pointer(136, 126),
                Frame,
            ],
            (26.0, 26.0),
            (100, 100),
            SCREEN,
        );
        assert_eq!(frames, [(110, 100), (110, 100), (110, 100), (110, 100)]);
        assert_eq!(rest, (110, 100));
    }

    #[test]
    fn a_drag_back_and_forth_ends_where_the_pointer_is() {
        pointer_stays_on_the_grab_point(&[
            Pointer(226, 176),
            Frame,
            Pointer(60, 30),
            Frame,
            Pointer(226, 176),
            Pointer(300, 80),
            Frame,
            Pointer(150, 150),
            Pointer(120, 140),
            Frame,
            Frame,
            Pointer(122, 141),
            Frame,
        ]);
    }

    /// 拖到屏幕边上就停在边上；合成器画上去之后也不能被拉回来或者抖动。
    #[test]
    fn the_window_stops_at_the_edge_of_the_screen() {
        let (rest, frames) = drag(
            &[
                Pointer(3000, 3000),
                Frame,
                Pointer(3000, 3000),
                Frame,
                Pointer(3000, 3000),
                Frame,
            ],
            (26.0, 26.0),
            (100, 100),
            SCREEN,
        );
        assert_eq!(frames, [SCREEN.max, SCREEN.max, SCREEN.max]);
        assert_eq!(rest, SCREEN.max);
    }

    /// 抓取期间合成器不按窗口移动重算局部坐标：窗口挪了以后，下一条 motion 的局部坐标
    /// 仍相对按下时的位置，重发同一坐标也不能让窗口继续往前走。
    #[test]
    fn moving_the_window_does_not_double_count_the_pointer_offset() {
        let mut drag = Drag::default();
        drag.begin((26.0, 27.0), (500, 300));
        assert!(drag.moved_to((46.0, 27.0)));
        assert_eq!(drag.settle(SCREEN), Some((520, 300)));
        // 窗口已到 520，合成器重发同一坐标（niri 会在窗口移动后补发）。
        assert!(!drag.moved_to((46.0, 27.0)));
        assert_eq!(drag.settle(SCREEN), None);
        // 指针再向右 20：局部坐标仍是相对按下时的 500，不是相对当前窗口的 520。
        assert!(drag.moved_to((66.0, 27.0)));
        assert_eq!(drag.settle(SCREEN), Some((540, 300)));
        assert_eq!(drag.end(SCREEN), (540, 300));
    }

    /// 甩几圈再停下：中途不累积偏移，停下时指针还落在按下抓住的那个点上。
    #[test]
    fn swirling_around_and_stopping_leaves_the_pointer_on_the_grab_point() {
        let start = (300, 200);
        let grab = (26.0, 27.0);
        let mut trace = Vec::new();
        for lap in 0..4 {
            for step in 0..16 {
                let angle = f64::from(lap * 16 + step) * std::f64::consts::TAU / 16.0;
                let x = (520.0 + 140.0 * angle.cos()).round() as i32;
                let y = (360.0 + 90.0 * angle.sin()).round() as i32;
                trace.push(Pointer(x, y));
                trace.push(Frame);
            }
        }
        trace.push(Pointer(420, 330));
        trace.push(Frame);
        let (rest, _) = drag(&trace, grab, start, SCREEN);
        assert_eq!(rest, (394, 303));
    }

    #[test]
    fn nothing_moves_before_the_press() {
        let mut drag = Drag::default();
        drag.moved_to((80.0, 80.0));
        assert_eq!(drag.settle(SCREEN), None);
        assert!(!drag.active());
    }

    /// 一帧只消费最后一个事件：没有新事件时窗口不动。
    #[test]
    fn a_frame_without_a_new_event_leaves_the_window_alone() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0));
        assert_eq!(drag.settle(SCREEN), Some((110, 100)));
        assert_eq!(drag.settle(SCREEN), None);
    }

    #[test]
    fn after_letting_go_the_drag_is_idle() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0));
        assert_eq!(drag.settle(SCREEN), Some((110, 100)));
        assert_eq!(drag.end(SCREEN), (110, 100));
        assert!(!drag.active());
        drag.moved_to((96.0, 26.0));
        assert_eq!(drag.settle(SCREEN), None);
    }

    /// 松手时还没来得及画的那一步也算数：窗口停在指针最后指向的位置，丢掉的目标不会写进配置。
    #[test]
    fn letting_go_before_the_next_frame_keeps_the_last_target() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0));
        assert_eq!(drag.settle(SCREEN), Some((110, 100)));
        // 窗口画到 110 之后指针又往左移了一步，还没来得及等下一帧就松手。
        drag.moved_to((20.0, 26.0));
        assert_eq!(drag.end(SCREEN), (94, 100));

        // 一步都没画过就松手：目标同样要钳制后定稿。
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((-1000.0, 26.0));
        assert_eq!(drag.end(SCREEN), (0, 100));
    }

    #[test]
    fn positions_round_and_stay_in_bounds() {
        let bounds = Bounds {
            min: (0, 10),
            max: (800, 600),
        };
        assert_eq!(clamp((10.4, 10.5), bounds), (10, 11));
        assert_eq!(clamp((-5.0, 900.0), bounds), (0, 600));
    }

    /// 长按延迟按 GTK 的长按时间折算，只认 0.5 到 2 倍。读 GTK 的设置得在它初始化之后，
    /// 所以在进程唯一的 GTK 线程上跑。
    #[test]
    fn the_long_press_delay_follows_the_gtk_setting_within_its_limits() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let factor = delay_factor(280);
            assert!((0.5..=2.0).contains(&factor), "{factor}");
            assert_eq!(delay_factor(1), 0.5);
            assert_eq!(delay_factor(u64::MAX), 2.0);
        });
    }

    /// 热重载改长按时长：手势的延迟系数立刻跟着换。
    #[test]
    fn changing_the_long_press_time_updates_the_gesture() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            struct Idle;
            impl super::Host for Idle {
                fn bounds(&self) -> (Position, Bounds) {
                    ((0, 0), SCREEN)
                }
                fn moved(&self, _: Position) {}
                fn settled(&self, _: Position) {}
                fn clicked(&self) {}
                fn set_dragging(&self, _: bool) {}
            }
            let window = gtk4::Window::new();
            let badge = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            window.set_child(Some(&badge));
            let state = super::install(&window, &badge, 280, Rc::new(Idle));
            state.set_long_press_ms(1200);
            let factor = state
                .press
                .upgrade()
                .expect("the gesture lives as long as the badge")
                .delay_factor();
            assert!((factor - delay_factor(1200)).abs() < 1e-9, "{factor}");
        });
    }

    #[test]
    fn uri_lists_yield_the_local_paths_in_order() {
        let list = "# 文件管理器注释行\n\
                    file:///tmp/%E4%B8%AD%E6%96%87%20a.txt\n\
                    \n\
                    https://example.test/not-local\n\
                    file:///tmp/plain.md\r\n";
        assert_eq!(
            super::parse_uri_list(list),
            vec![
                std::path::PathBuf::from("/tmp/中文 a.txt"),
                std::path::PathBuf::from("/tmp/plain.md"),
            ]
        );
        assert!(super::parse_uri_list("  \n# only a comment\n").is_empty());
    }

    #[test]
    fn url_encoded_absolute_paths_without_scheme_are_local_files() {
        let dir = std::env::temp_dir().join(format!("bot-glance-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("数据库处理.zip");
        std::fs::write(&file, b"x").unwrap();
        let encoded = format!(
            "{}/%E6%95%B0%E6%8D%AE%E5%BA%93%E5%A4%84%E7%90%86.zip",
            dir.display()
        );
        assert_eq!(super::parse_uri_list(&encoded), vec![file.clone()]);
        assert_eq!(
            super::parse_uri_list(file.to_str().unwrap()),
            vec![file.clone()]
        );
        // 不存在的路径不当文件，仍留给文本分支处理。
        assert!(super::parse_uri_list("/nonexistent/%E4%B8%AD.txt").is_empty());
        assert!(super::parse_uri_list("hello world").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dropped_text_routes_to_big_bang_only_when_it_is_long_or_multi_word() {
        assert!(!super::text_prefers_big_bang(""));
        assert!(!super::text_prefers_big_bang("   "));
        assert!(!super::text_prefers_big_bang("https://example.test/a/b"));
        assert!(!super::text_prefers_big_bang("总结"));
        assert!(super::text_prefers_big_bang("hello world"));
        assert!(super::text_prefers_big_bang("第一行\n第二行"));
        assert!(super::text_prefers_big_bang(
            "这是一段超过十二个字符的长文本"
        ));
    }
}
