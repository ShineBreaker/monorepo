//! 长按之后拖动悬浮窗。Wayland 的指针坐标是相对窗口的，窗口一动，之后的事件就按新位置换算；
//! 合成器应用新位置有一帧延迟，这之前到达的事件还按旧位置算。所以账本里记着两个位置：
//! 合成器已经画上去的，和我们请求的。每次移动记下它所在的帧，查那一帧是否已经画完
//! （`FrameTimings::is_complete`），就知道指针事件该按哪个位置换算。

use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::{gdk, DropTarget, EventControllerMotion, GestureLongPress};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 短按允许的最大位移；超过就不是点，是拖或误触。
const CLICK_SLACK: f64 = 6.0;

/// GTK 的长按时间（毫秒）；读不到用户设置时按它算。
const DEFAULT_LONG_PRESS_MS: u64 = 500;

/// 合成器迟迟不确认某一帧画完时，等这么久就当它画完了。
const PAINT_TIMEOUT: Duration = Duration::from_millis(250);

pub type Position = (i32, i32);

/// 窗口左上角可以待的范围，两头都含。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bounds {
    pub min: Position,
    pub max: Position,
}

/// 带小数的位置落成整数像素，并留在范围内。
pub fn clamp(position: (f64, f64), bounds: Bounds) -> Position {
    let axis = |value: f64, (min, max): (i32, i32)| -> i32 {
        value.round().clamp(min as f64, max as f64) as i32
    };
    (
        axis(position.0, (bounds.min.0, bounds.max.0)),
        axis(position.1, (bounds.min.1, bounds.max.1)),
    )
}

/// 一次拖动的账本。
#[derive(Debug, Default, PartialEq)]
pub struct Drag {
    /// 按下点，相对窗口。
    grab: Option<(f64, f64)>,
    /// 合成器最后一次画进去的位置。
    shown: Position,
    /// 我们最近请求的位置。
    requested: Position,
    /// 最近一次移动所在的帧；合成器画完这一帧，`shown` 才追上 `requested`。
    pending: Option<i64>,
    /// 自上一帧以来指针的最后一个落点，已经换算成窗口该去的位置。
    target: Option<Position>,
}

impl Drag {
    pub fn begin(&mut self, grab: (f64, f64), at: Position) {
        self.grab = Some(grab);
        self.shown = at;
        self.requested = at;
        self.pending = None;
        self.target = None;
    }

    pub fn active(&self) -> bool {
        self.grab.is_some()
    }

    /// 指针停在窗口内的 `point`。`painted` 回答某一帧合成器是否已经画完。
    pub fn moved_to(&mut self, point: (f64, f64), painted: impl FnOnce(i64) -> bool) {
        let Some(grab) = self.grab else {
            return;
        };
        if let Some(frame) = self.pending {
            if painted(frame) {
                self.shown = self.requested;
                self.pending = None;
            }
        }
        let drift = (point.0 - grab.0, point.1 - grab.1);
        // 事件按合成器最后一次画上去的位置换算：那之后请求的移动，这个事件里还看不到。
        self.target = Some((
            self.shown.0 + drift.0.round() as i32,
            self.shown.1 + drift.1.round() as i32,
        ));
    }

    /// 每帧一次：这一帧要不要动窗口。`frame` 是当前帧号。
    pub fn settle(&mut self, bounds: Bounds, frame: i64) -> Option<Position> {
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
        self.pending = Some(frame);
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
        self.grab = None;
        self.pending = None;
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

/// 一次长按拖动的接线状态：手势、帧时钟与账本。悬浮窗攥着它，它只弱引用窗口。
pub(super) struct State {
    window: glib::WeakRef<gtk4::Window>,
    host: Rc<dyn Host>,
    drag: RefCell<Drag>,
    /// 最近一次移动是在什么时候请求的，合成器不确认时拿来兜底。
    requested_at: Cell<Option<Instant>>,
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

    /// 账本此刻记着什么；真机验收排错用。
    #[cfg(test)]
    pub(super) fn describe(&self) -> String {
        let drag = self.drag.borrow();
        format!(
            "grab={:?} shown={:?} requested={:?} target={:?} pending={:?} requested_ago_ms={}",
            drag.grab,
            drag.shown,
            drag.requested,
            drag.target,
            drag.pending,
            self.requested_at
                .get()
                .map_or(-1, |at| at.elapsed().as_millis() as i64)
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
        requested_at: Cell::new(None),
        press_origin: Cell::new(None),
        press: press.downgrade(),
    });
    // 帧时钟的每一拍最多移动一次：两次移动之间合成器一定画过一帧，账本才对得上。
    // 挂在 before-paint 上：它只要有一拍就发。update 不行，它只在窗口有持续动画、帧时钟
    // 处于 updating 时才每拍都发；悬浮窗空闲、完成、出错时是静止的，指针移动请求的那一拍
    // 只带「画」，挂在那儿就没人消费待处理的移动。
    // 帧时钟属于窗口的 surface，realize 之后才有。每一拍只有第一个回调拿得到待处理的移动，
    // 所以哪怕窗口反复 realize、多挂了几次，结果也一样。
    let owner = Rc::clone(&state);
    window.connect_realize(move |window| {
        if let Some(clock) = window.frame_clock() {
            let state = Rc::clone(&owner);
            clock.connect_before_paint(move |clock| step(&state, clock));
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

/// `text/uri-list` 里的本地文件路径：每行一个 URI，`#` 开头是注释；非本地 file URI 忽略。
pub(super) fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| url::Url::parse(line).ok())
        .filter(|url| url.scheme() == "file")
        .filter_map(|url| url.to_file_path().ok())
        .collect()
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
    state.requested_at.set(None);
    state.host.set_dragging(true);
    window.queue_draw();
}

fn step(state: &State, clock: &gdk::FrameClock) {
    if !state.drag.borrow().active() {
        return;
    }
    let (_, bounds) = state.host.bounds();
    let moved = state
        .drag
        .borrow_mut()
        .settle(bounds, clock.frame_counter());
    if let Some(to) = moved {
        state.requested_at.set(Some(Instant::now()));
        state.host.moved(to);
        // 这一帧要真的画出来并提交，移动才会随帧交给合成器。
        if let Some(window) = state.window.upgrade() {
            window.queue_draw();
        }
    }
}

fn moved(state: &State, point: (f64, f64)) {
    if !state.drag.borrow().active() {
        return;
    }
    let clock = state
        .window
        .upgrade()
        .and_then(|window| window.frame_clock());
    let requested_at = state.requested_at.get();
    let painted = |frame: i64| -> bool {
        // 帧计时只在最近几帧里留着；查不到，或者合成器迟迟不确认，就按时间兜底。
        let confirmed = clock
            .as_ref()
            .is_some_and(|clock| clock.timings(frame).is_some_and(|t| t.is_complete()));
        confirmed || requested_at.is_none_or(|at| at.elapsed() > PAINT_TIMEOUT)
    };
    state.drag.borrow_mut().moved_to(point, painted);
    if let Some(window) = state.window.upgrade() {
        window.queue_draw();
    }
}

fn released(state: &State) {
    let mut drag = state.drag.borrow_mut();
    if !drag.active() {
        return;
    }
    let (_, bounds) = state.host.bounds();
    let at = drag.end(bounds);
    state.requested_at.set(None);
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

    /// 假合成器：指针坐标按它「已经画上去」的位置换算，请求的移动要晚一帧才画上去。
    struct Compositor {
        shown: Position,
        requested: Position,
        pending: Option<i64>,
        painted: Vec<i64>,
    }

    /// 按 `trace` 走一遍拖动。按下点相对窗口是 `grab`，窗口从 `start` 出发。
    /// 返回（窗口最后停下的位置，拖动过程中窗口每一帧的位置）。
    fn drag(
        trace: &[Step],
        grab: (f64, f64),
        start: Position,
        bounds: Bounds,
    ) -> (Position, Vec<Position>) {
        let mut drag = Drag::default();
        drag.begin(grab, start);
        let mut compositor = Compositor {
            shown: start,
            requested: start,
            pending: None,
            painted: Vec::new(),
        };
        let mut frame = 0;
        let mut frames = Vec::new();

        for step in trace {
            match *step {
                Step::Pointer(x, y) => {
                    let pointer = (x as f64, y as f64);
                    let (sx, sy) = compositor.shown;
                    let painted = compositor.painted.clone();
                    drag.moved_to((pointer.0 - sx as f64, pointer.1 - sy as f64), |frame| {
                        painted.contains(&frame)
                    });
                }
                Step::Frame => {
                    frame += 1;
                    // 这一帧开头，合成器把上一帧请求的移动画上去。
                    if let Some(pending) = compositor.pending.take() {
                        compositor.painted.push(pending);
                        compositor.shown = compositor.requested;
                    }
                    // 然后窗口按这一拍的账决定要不要动。
                    if let Some(to) = drag.settle(bounds, frame) {
                        compositor.requested = to;
                        compositor.pending = Some(frame);
                    }
                    frames.push(compositor.requested);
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

    /// 一帧之内来了好几个事件：合成器还没来得及画上一步，后面的事件按旧位置换算。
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

    #[test]
    fn nothing_moves_before_the_press() {
        let mut drag = Drag::default();
        drag.moved_to((80.0, 80.0), |_| true);
        assert_eq!(drag.settle(SCREEN, 1), None);
        assert!(!drag.active());
    }

    /// 一帧只消费最后一个事件：没有新事件时窗口不动。
    #[test]
    fn a_frame_without_a_new_event_leaves_the_window_alone() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0), |_| true);
        assert_eq!(drag.settle(SCREEN, 1), Some((110, 100)));
        assert_eq!(drag.settle(SCREEN, 2), None);
    }

    #[test]
    fn after_letting_go_the_ledger_is_idle() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0), |_| true);
        assert_eq!(drag.settle(SCREEN, 1), Some((110, 100)));
        assert_eq!(drag.end(SCREEN), (110, 100));
        assert!(!drag.active());
        drag.moved_to((96.0, 26.0), |_| true);
        assert_eq!(drag.settle(SCREEN, 2), None);
    }

    /// 松手时还没来得及画的那一步也算数：窗口停在指针最后指向的位置，丢掉的目标不会写进配置。
    #[test]
    fn letting_go_before_the_next_frame_keeps_the_last_target() {
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((36.0, 26.0), |_| true);
        assert_eq!(drag.settle(SCREEN, 1), Some((110, 100)));
        // 窗口画到 110 之后指针又移了一步，还没来得及等下一帧就松手。
        drag.moved_to((10.0, 26.0), |_| true);
        assert_eq!(drag.end(SCREEN), (94, 100));

        // 一步都没画过就松手：目标同样要钳制后定稿。
        let mut drag = Drag::default();
        drag.begin((26.0, 26.0), (100, 100));
        drag.moved_to((-1000.0, 26.0), |_| true);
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
}
