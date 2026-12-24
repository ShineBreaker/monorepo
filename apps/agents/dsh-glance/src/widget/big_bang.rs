//! 大爆炸（Big Bang）弹窗：把一段文本拆成可挑选的词块或句子块，拼装后一键复制或直发 Agent。
//!
//! 分词器零依赖：识别 URL、文件路径、英文/代码标识符为完整词块，中文按虚词边界与 2–4 字自然块切分，
//! 忽略纯空白与孤立标点；分句模式按中英文句末标点与换行切成语义句子块。

use super::prompt_panel::{display_screen_size, place_rect};
use super::Actions;
use crate::i18n;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Entry, EventControllerKey, Label, Orientation};
use gtk4::{PolicyType, PropagationPhase, ScrolledWindow, Window};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 合成器里认出大爆炸弹窗的 layer 名字。
const NAMESPACE: &str = "dsh-glance-bigbang";

/// 大爆炸弹窗的逻辑尺寸；定位计算与窗口默认尺寸共用。
pub(super) const SIZE: (i32, i32) = (500, 380);

/// 面板里可挑选的分块方式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SegmentMode {
    Words,
    Sentences,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BigBangAction {
    Translate,
    Explain,
    Summarize,
    Polish,
}

impl BigBangAction {
    fn label(self) -> String {
        match self {
            Self::Translate => i18n::t("wt.bigbang.action_translate"),
            Self::Explain => i18n::t("wt.bigbang.action_explain"),
            Self::Summarize => i18n::t("wt.bigbang.action_summarize"),
            Self::Polish => i18n::t("wt.bigbang.action_polish"),
        }
    }
}

/// 中文切分时作为边界的虚词；遇到它们就结束当前词块（虚词留在前一块里）。
fn is_function_char(c: char) -> bool {
    matches!(
        c as u32,
        0x7684
            | 0x4E86
            | 0x5728
            | 0x662F
            | 0x548C
            | 0x4E0E
            | 0x6216
            | 0x5C06
            | 0x628A
            | 0x88AB
            | 0x5BF9
            | 0x4E3A
            | 0x7740
            | 0x8FC7
            | 0x5462
            | 0x5417
            | 0x554A
            | 0x5427
    )
}

fn is_han(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B73F
            | 0x2B740..=0x2B81F
            | 0x2B820..=0x2CEAF
            | 0x2CEB0..=0x2EBEF
            | 0x30000..=0x3134F
    )
}

fn is_ascii_token_char(c: char) -> bool {
    c.is_ascii()
        && !c.is_whitespace()
        && !matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|'
        )
}

fn trim_ascii_token(token: &str) -> &str {
    token.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
}

/// 把一个连续中文段按虚词切段，再把每段平衡切成 2–4 字的自然词块（不产生满屏单字，
/// 且避免在「是否 / 因为 / 所以 / 可以」等高频双字词中间切开）。
fn chinese_tokens(run: &str) -> Vec<String> {
    let chars: Vec<char> = run.chars().collect();
    let mut parts: Vec<Vec<char>> = Vec::new();
    let mut current: Vec<char> = Vec::new();
    for (idx, &c) in chars.iter().enumerate() {
        let next = chars.get(idx + 1).copied();
        let prev = idx.checked_sub(1).and_then(|i| chars.get(i).copied());
        // 「是否」「因为」「所以」「可以」等常见固定双字词保持完整，不在首字后切开。
        let keep_with_next = matches!(
            (c as u32, next.map(|n| n as u32)),
            (0x662F, Some(0x5426)) // 是否
                | (0x4E3A, Some(0x4EC0 | 0x4E86 | 0x6B64)) // 什么/为了/为此
                | (0x5728, Some(0x4E8E)) // 在于
        ) || matches!(
            (prev.map(|p| p as u32), c as u32),
            (Some(0x56E0), 0x4E3A) // 因为
                | (Some(0x6240), 0x4EE5) // 所以
                | (Some(0x53EF), 0x4EE5) // 可以
        );
        // 若当前字是「是」且紧跟「否」，先把前面已积攒的词块结算掉，让「是否」另起一块。
        if c as u32 == 0x662F && next.map(|n| n as u32) == Some(0x5426) && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(c);
        if is_function_char(c) && !keep_with_next && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    // 单字片段优先并入后一块，末尾的单字并入前一块，避免孤立单字按钮。
    let mut merged: Vec<Vec<char>> = Vec::new();
    let mut index = 0;
    while index < parts.len() {
        if parts[index].len() == 1 && index + 1 < parts.len() {
            let mut joined = parts[index].clone();
            joined.extend(parts[index + 1].iter().copied());
            parts[index + 1] = joined;
            index += 1;
            continue;
        }
        if parts[index].len() == 1 {
            if let Some(previous) = merged.last_mut() {
                previous.extend(parts[index].iter().copied());
                index += 1;
                continue;
            }
        }
        merged.push(std::mem::take(&mut parts[index]));
        index += 1;
    }
    merged
        .iter()
        .flat_map(|chars| balanced_chunks(chars))
        .collect()
}

/// 把一段字符尽量均匀地切成 2–4 字的块；长度不超过 4 时整段作为一块。
fn balanced_chunks(chars: &[char]) -> Vec<String> {
    let total = chars.len();
    if total == 0 {
        return Vec::new();
    }
    if total <= 4 {
        return vec![chars.iter().collect()];
    }
    let count = total.div_ceil(4).min(total / 2).max(1);
    let base = total / count;
    let extra = total % count;
    let mut out = Vec::with_capacity(count);
    let mut at = 0;
    for index in 0..count {
        let length = base + usize::from(index < extra);
        out.push(chars[at..at + length].iter().collect());
        at += length;
    }
    out
}

/// 分词模式：URL/路径/英文标识符整块，中文按虚词边界与 2–4 字块切分，跳过空白与孤立标点。
pub fn segment_words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c.is_whitespace() {
            index += 1;
            continue;
        }
        if is_han(c) {
            let start = index;
            while index < chars.len() && is_han(chars[index]) {
                index += 1;
            }
            let run: String = chars[start..index].iter().collect();
            tokens.extend(chinese_tokens(&run));
            continue;
        }
        if is_ascii_token_char(c) {
            let start = index;
            while index < chars.len() && is_ascii_token_char(chars[index]) {
                index += 1;
            }
            let raw: String = chars[start..index].iter().collect();
            let token = trim_ascii_token(&raw);
            if token.chars().any(|ch| ch.is_alphanumeric()) {
                tokens.push(token.to_owned());
            }
            continue;
        }
        index += 1;
    }
    tokens
}

fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '；' | '.' | '!' | '?' | ';')
}

fn is_cjk_terminal(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '；')
}

fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '”' | '’' | '」' | '』' | '）' | ')' | ']' | '】' | '》' | '〉' | '…'
    )
}

fn push_sentence(out: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_owned());
    }
    current.clear();
}

/// 分句模式：按中英文句末标点（。！？；.!?;）与换行切成语义句子块。
pub fn segment_sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c == '\n' || c == '\r' {
            push_sentence(&mut out, &mut current);
            index += 1;
            continue;
        }
        current.push(c);
        index += 1;
        if is_sentence_end(c) {
            let mut has_cjk_terminal = is_cjk_terminal(c);
            while index < chars.len() && is_sentence_end(chars[index]) {
                let next = chars[index];
                has_cjk_terminal |= is_cjk_terminal(next);
                current.push(next);
                index += 1;
            }
            let next = chars.get(index).copied();
            let cut = has_cjk_terminal
                || next.is_none()
                || next.is_some_and(|ch| ch.is_whitespace() || is_closing_punct(ch) || is_han(ch));
            if cut {
                push_sentence(&mut out, &mut current);
            }
        }
    }
    push_sentence(&mut out, &mut current);
    out
}

/// 按当前模式把整段文本切成可挑选的块。
pub fn segment_text(text: &str, mode: SegmentMode) -> Vec<String> {
    match mode {
        SegmentMode::Words => segment_words(text),
        SegmentMode::Sentences => segment_sentences(text),
    }
}

fn needs_space(previous: char, next: char) -> bool {
    !is_han(previous) && !is_han(next) && !previous.is_whitespace() && !next.is_whitespace()
}

/// 智能拼装：英文/代码块之间补一个空格，含中文的相邻块直连。
pub fn join_tokens(tokens: &[String]) -> String {
    let mut out = String::new();
    for token in tokens {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        if let (Some(previous), Some(next)) = (out.chars().last(), token.chars().next()) {
            if needs_space(previous, next) {
                out.push(' ');
            }
        }
        out.push_str(token);
    }
    out
}

/// Shift+单击：把上次点击到本次点击的闭区间统一设为 `selected`，支持反向区间与越界钳制。
pub fn toggle_range(selection: &mut [bool], from: usize, to: usize, selected: bool) {
    if selection.is_empty() {
        return;
    }
    let (low, high) = if from <= to { (from, to) } else { (to, from) };
    let last = selection.len() - 1;
    if low > last {
        return;
    }
    let high = high.min(last);
    for slot in &mut selection[low..=high] {
        *slot = selected;
    }
}

/// 从剪贴板读到的内容：优先图片、其次文件列表、其次纯文本。
pub(super) enum ClipboardContent {
    Image(PathBuf),
    Files(Vec<PathBuf>),
    Text(String),
}

/// 把剪贴板里的图片落成 0600 临时 PNG，返回其路径。
pub(super) fn save_clipboard_image(texture: &gtk4::gdk::Texture) -> Result<PathBuf, String> {
    let bytes = texture.save_to_png_bytes();
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let path = directory.join(format!(
        "dsh-glance-clipboard-{}-{stamp}.png",
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|error| error.to_string())?;
    if let Err(error) = std::io::Write::write_all(&mut file, bytes.as_ref()) {
        let _ = std::fs::remove_file(&path);
        return Err(error.to_string());
    }
    Ok(path)
}

/// 读取系统剪贴板：优先图片（落临时 0600 PNG），其次文件列表，其次纯文本。
pub(super) fn read_clipboard(on_content: impl Fn(Option<ClipboardContent>) + 'static) {
    let deliver: Rc<dyn Fn(Option<ClipboardContent>)> = Rc::new(on_content);
    let Some(display) = gtk4::gdk::Display::default() else {
        deliver(None);
        return;
    };
    let clipboard = display.clipboard();
    let after_texture = Rc::clone(&deliver);
    clipboard.read_texture_async(None::<&gio::Cancellable>, move |result| {
        if let Ok(Some(texture)) = result {
            if let Ok(path) = save_clipboard_image(&texture) {
                after_texture(Some(ClipboardContent::Image(path)));
                return;
            }
        }
        let after_files = Rc::clone(&after_texture);
        let clipboard = display.clipboard();
        clipboard.read_value_async(
            gtk4::gdk::FileList::static_type(),
            glib::Priority::DEFAULT_IDLE,
            None::<&gio::Cancellable>,
            move |result| {
                let paths: Vec<PathBuf> = result
                    .ok()
                    .and_then(|value| value.get::<gtk4::gdk::FileList>().ok())
                    .map(|list| list.files().iter().filter_map(gio::File::path).collect())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    after_files(Some(ClipboardContent::Files(paths)));
                    return;
                }
                let after_text = Rc::clone(&after_files);
                let clipboard = display.clipboard();
                clipboard.read_text_async(None::<&gio::Cancellable>, move |result| {
                    let text = result
                        .ok()
                        .flatten()
                        .map(|value| value.to_string())
                        .unwrap_or_default();
                    if text.trim().is_empty() {
                        after_text(None);
                        return;
                    }
                    let paths = super::drag::parse_uri_list(&text);
                    if paths.is_empty() {
                        after_text(Some(ClipboardContent::Text(text)));
                    } else {
                        after_text(Some(ClipboardContent::Files(paths)));
                    }
                });
            },
        );
    });
}

/// 读取当前选区/剪贴板文本：优先 Wayland primary 选中区，其次普通剪贴板，最后尝试 wl-paste。
pub(crate) fn read_selection(on_text: impl Fn(String) + 'static) {
    let on_text: Rc<dyn Fn(String)> = Rc::new(on_text);
    let Some(display) = gtk4::gdk::Display::default() else {
        spawn_wl_paste(on_text);
        return;
    };
    let primary = display.primary_clipboard();
    let first = Rc::clone(&on_text);
    primary.read_text_async(None::<&gio::Cancellable>, move |result| {
        let text = result
            .ok()
            .flatten()
            .map(|value| value.to_string())
            .unwrap_or_default();
        if !text.trim().is_empty() {
            first(text);
            return;
        }
        let clipboard = display.clipboard();
        let second = Rc::clone(&first);
        clipboard.read_text_async(None::<&gio::Cancellable>, move |result| {
            let text = result
                .ok()
                .flatten()
                .map(|value| value.to_string())
                .unwrap_or_default();
            if !text.trim().is_empty() {
                second(text);
            } else {
                spawn_wl_paste(second);
            }
        });
    });
}

fn spawn_wl_paste(on_text: Rc<dyn Fn(String)>) {
    let (sender, receiver) = async_channel::bounded::<String>(1);
    std::thread::spawn(move || {
        let _ = sender.send_blocking(run_wl_paste());
    });
    glib::spawn_future_local(async move {
        let text = receiver.recv().await.unwrap_or_default();
        on_text(text);
    });
}

fn run_wl_paste() -> String {
    for args in [&["--primary", "--no-newline"][..], &["--no-newline"][..]] {
        if let Some(text) = paste_command(args) {
            if !text.trim().is_empty() {
                return text;
            }
        }
    }
    String::new()
}

fn paste_command(args: &[&str]) -> Option<String> {
    use std::io::Read as _;
    let mut child = std::process::Command::new("wl-paste")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + Duration::from_millis(750);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut stdout = child.stdout.take()?;
                let mut bytes = Vec::new();
                stdout.read_to_end(&mut bytes).ok()?;
                return String::from_utf8(bytes).ok();
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// 共享大爆炸宿主：徽章、桌宠与命令行共用同一套弹窗与选区读取逻辑。
pub(crate) struct BigBangHost {
    application: gtk4::Application,
    actions: Actions,
    anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
    ask_agent: Rc<dyn Fn(String)>,
    popup: RefCell<Option<Rc<BigBangPopup>>>,
}

impl BigBangHost {
    pub(crate) fn new(
        application: &gtk4::Application,
        actions: Actions,
        anchor: Rc<dyn Fn() -> (i32, i32, i32, i32)>,
        ask_agent: Rc<dyn Fn(String)>,
    ) -> Rc<Self> {
        Rc::new(Self {
            application: application.clone(),
            actions,
            anchor,
            ask_agent,
            popup: RefCell::new(None),
        })
    }

    fn popup(&self) -> Rc<BigBangPopup> {
        if let Some(popup) = self.popup.borrow().as_ref() {
            return Rc::clone(popup);
        }
        let popup = BigBangPopup::new(
            &self.application,
            self.actions.clone(),
            Rc::clone(&self.ask_agent),
        );
        *self.popup.borrow_mut() = Some(Rc::clone(&popup));
        popup
    }

    /// 带着给定的文本展开大爆炸弹窗。
    pub(crate) fn open_with(self: &Rc<Self>, text: &str) {
        let popup = self.popup();
        let at = place_rect((self.anchor)(), display_screen_size(), SIZE);
        popup.show_at(text, at);
    }

    /// 读取当前选区（或剪贴板）文本并展开大爆炸弹窗。
    pub(crate) fn open_from_selection(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        read_selection(move |text| {
            if let Some(host) = weak.upgrade() {
                host.open_with(&text);
            }
        });
    }
}

struct State {
    mode: SegmentMode,
    base_text: String,
    blocks: Vec<String>,
    selected: Vec<bool>,
    last_clicked: Option<usize>,
}

/// 大爆炸弹窗本体：模式切换、词块选择、预览编辑、复制与 Agent 动作条。
pub(crate) struct BigBangPopup {
    window: Window,
    tokens_box: GtkBox,
    preview: Entry,
    status: Label,
    words_button: Button,
    sentences_button: Button,
    buttons: RefCell<Vec<Button>>,
    state: RefCell<State>,
    actions: Actions,
    ask_agent: Rc<dyn Fn(String)>,
    generating: Cell<bool>,
}

impl BigBangPopup {
    pub(super) fn new(
        application: &gtk4::Application,
        actions: Actions,
        ask_agent: Rc<dyn Fn(String)>,
    ) -> Rc<Self> {
        crate::style::install_shared();
        let window = Window::new();
        window.set_title(Some(&i18n::t("wt.bigbang.window_title")));
        window.set_default_size(SIZE.0, SIZE.1);
        window.set_decorated(false);
        window.set_resizable(false);
        window.add_css_class("dsh-bigbang-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("dsh-bigbang-card");

        let title = Label::new(Some(&i18n::t("wt.bigbang.title")));
        title.add_css_class("dsh-popup-title");
        title.set_xalign(0.0);
        let segmented = GtkBox::new(Orientation::Horizontal, 2);
        segmented.add_css_class("dsh-segmented");
        let words_button = Button::with_label(&i18n::t("wt.bigbang.mode_words"));
        let sentences_button = Button::with_label(&i18n::t("wt.bigbang.mode_sentences"));
        words_button.add_css_class("is-active");
        segmented.append(&words_button);
        segmented.append(&sentences_button);

        let header = GtkBox::new(Orientation::Horizontal, 8);
        header.append(&title);
        header.append(&segmented);
        let header_spacer = GtkBox::new(Orientation::Horizontal, 0);
        header_spacer.set_hexpand(true);
        header.append(&header_spacer);
        let select_all = Button::with_label(&i18n::t("wt.bigbang.select_all"));
        select_all.add_css_class("dsh-btn-ghost");
        let clear = Button::with_label(&i18n::t("wt.bigbang.clear"));
        clear.add_css_class("dsh-btn-ghost");
        let close = Button::with_label("×");
        close.add_css_class("dsh-btn-icon");
        close.set_tooltip_text(Some(&i18n::t("wt.bigbang.close_tooltip")));
        header.append(&select_all);
        header.append(&clear);
        header.append(&close);

        let scroller = ScrolledWindow::new();
        scroller.set_policy(PolicyType::Never, PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_hexpand(true);
        scroller.set_min_content_height(172);
        let tokens_box = GtkBox::new(Orientation::Vertical, 6);
        tokens_box.set_hexpand(true);
        tokens_box.set_halign(Align::Fill);
        tokens_box.set_valign(Align::Start);
        scroller.set_child(Some(&tokens_box));

        let preview = Entry::new();
        preview.add_css_class("dsh-bigbang-preview");
        preview.set_placeholder_text(Some(&i18n::t("wt.bigbang.preview_placeholder")));
        preview.set_hexpand(true);

        let status = Label::new(None);
        status.add_css_class("dsh-popup-muted");
        status.set_xalign(0.0);
        status.set_visible(false);

        let copy = Button::with_label(&i18n::t("wt.bigbang.copy"));
        copy.add_css_class("dsh-btn-ghost");
        let ask_agent_button = Button::with_label(&i18n::t("wt.bigbang.ask_agent"));
        ask_agent_button.add_css_class("dsh-btn-ghost");
        let bottom = GtkBox::new(Orientation::Horizontal, 6);
        bottom.append(&copy);
        bottom.append(&ask_agent_button);
        let bottom_spacer = GtkBox::new(Orientation::Horizontal, 0);
        bottom_spacer.set_hexpand(true);
        bottom.append(&bottom_spacer);
        let translate = Button::with_label(&i18n::t("wt.bigbang.action_translate"));
        let explain = Button::with_label(&i18n::t("wt.bigbang.action_explain"));
        let summarize = Button::with_label(&i18n::t("wt.bigbang.action_summarize"));
        let polish = Button::with_label(&i18n::t("wt.bigbang.action_polish"));
        for action_button in [&translate, &explain, &summarize, &polish] {
            action_button.add_css_class("dsh-chip-action");
            bottom.append(action_button);
        }

        card.append(&header);
        card.append(&scroller);
        card.append(&preview);
        card.append(&status);
        card.append(&bottom);
        window.set_child(Some(&card));
        application.add_window(&window);

        Rc::new_cyclic(|weak: &Weak<BigBangPopup>| {
            {
                let weak = weak.clone();
                words_button.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.set_mode(SegmentMode::Words);
                    }
                });
            }
            {
                let weak = weak.clone();
                sentences_button.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.set_mode(SegmentMode::Sentences);
                    }
                });
            }
            {
                let weak = weak.clone();
                select_all.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.select_all();
                    }
                });
            }
            {
                let weak = weak.clone();
                clear.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.clear_selection();
                    }
                });
            }
            {
                let weak = weak.clone();
                close.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.hide();
                    }
                });
            }
            {
                let weak = weak.clone();
                preview.connect_activate(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.send_preview_direct();
                    }
                });
            }
            {
                let weak = weak.clone();
                copy.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.copy_selected();
                    }
                });
            }
            {
                let weak = weak.clone();
                ask_agent_button.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.ask_agent_action();
                    }
                });
            }
            for (button, action) in [
                (&translate, BigBangAction::Translate),
                (&explain, BigBangAction::Explain),
                (&summarize, BigBangAction::Summarize),
                (&polish, BigBangAction::Polish),
            ] {
                let weak = weak.clone();
                button.connect_clicked(move |_| {
                    if let Some(popup) = weak.upgrade() {
                        popup.send_action(action);
                    }
                });
            }
            {
                let keys = EventControllerKey::new();
                keys.set_propagation_phase(PropagationPhase::Capture);
                let weak = weak.clone();
                keys.connect_key_pressed(move |_, key, _, state| {
                    let Some(popup) = weak.upgrade() else {
                        return glib::Propagation::Proceed;
                    };
                    let ctrl = state.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
                    match key {
                        gtk4::gdk::Key::Escape => {
                            popup.hide();
                            glib::Propagation::Stop
                        }
                        gtk4::gdk::Key::a | gtk4::gdk::Key::A if ctrl => {
                            if popup.preview.has_focus() && !popup.preview.text().is_empty() {
                                return glib::Propagation::Proceed;
                            }
                            popup.select_all();
                            glib::Propagation::Stop
                        }
                        gtk4::gdk::Key::c | gtk4::gdk::Key::C if ctrl => {
                            if popup.preview.has_focus()
                                && popup.preview.selection_bounds().is_some()
                            {
                                return glib::Propagation::Proceed;
                            }
                            popup.copy_selected();
                            glib::Propagation::Stop
                        }
                        _ => glib::Propagation::Proceed,
                    }
                });
                window.add_controller(keys);
            }
            {
                let weak = weak.clone();
                window.connect_notify_local(Some("is-active"), move |window, _| {
                    if window.is_active() {
                        return;
                    }
                    if let Some(popup) = weak.upgrade() {
                        if popup.is_visible() {
                            popup.hide();
                        }
                    }
                });
            }
            Self {
                window,
                tokens_box,
                preview,
                status,
                words_button,
                sentences_button,
                buttons: RefCell::new(Vec::new()),
                state: RefCell::new(State {
                    mode: SegmentMode::Words,
                    base_text: String::new(),
                    blocks: Vec::new(),
                    selected: Vec::new(),
                    last_clicked: None,
                }),
                actions,
                ask_agent,
                generating: Cell::new(false),
            }
        })
    }

    fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// 展开弹窗并载入文本；每次展开都从分词模式、未选中状态开始。
    pub(super) fn show_at(self: &Rc<Self>, text: &str, at: (i32, i32)) {
        {
            let mut state = self.state.borrow_mut();
            state.mode = SegmentMode::Words;
            state.base_text = text.trim().to_owned();
            state.blocks = segment_text(&state.base_text, state.mode);
            state.selected = vec![false; state.blocks.len()];
            state.last_clicked = None;
        }
        self.rebuild_tokens();
        self.sync_mode_buttons();
        self.refresh_preview();
        self.set_status("", false);
        self.window.set_margin(Edge::Left, at.0);
        self.window.set_margin(Edge::Top, at.1);
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.window.present();
        if let Some(first_button) = self.buttons.borrow().first() {
            first_button.grab_focus();
        } else {
            self.preview.grab_focus();
        }
    }

    /// 收起弹窗并恢复不抢键盘的模式。
    pub(super) fn hide(&self) {
        self.window.set_visible(false);
        self.window.set_keyboard_mode(KeyboardMode::None);
    }

    fn set_status(&self, text: &str, error: bool) {
        self.status.set_label(text);
        self.status.set_visible(!text.is_empty());
        if error {
            self.status.add_css_class("dsh-prompt-error");
        } else {
            self.status.remove_css_class("dsh-prompt-error");
        }
    }

    fn single_line(text: &str) -> String {
        text.replace(['\r', '\n'], " ")
    }

    /// 估算单个词块按钮在 13px 字体下的逻辑宽度（px），用于在 468px 卡片内自然流式换行排布。
    fn estimated_chip_width(text: &str) -> i32 {
        let cols: i32 = text
            .chars()
            .map(|ch| if ch.is_ascii() { 8 } else { 14 })
            .sum();
        (cols + 26).clamp(44, 440)
    }

    fn rebuild_tokens(self: &Rc<Self>) {
        while let Some(child) = self.tokens_box.first_child() {
            self.tokens_box.remove(&child);
        }
        self.buttons.borrow_mut().clear();
        let (mode, blocks) = {
            let state = self.state.borrow();
            (state.mode, state.blocks.clone())
        };
        let row_budget = SIZE.0 - 40;
        let mut current_row: Option<GtkBox> = None;
        let mut current_width = 0i32;

        for (index, block) in blocks.into_iter().enumerate() {
            let label = Label::new(Some(&block));
            let button = Button::new();
            button.add_css_class("dsh-chip-token");
            button.set_tooltip_text(Some(&block));
            if mode == SegmentMode::Sentences {
                label.set_wrap(true);
                label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                label.set_xalign(0.0);
                button.set_hexpand(true);
                button.set_halign(Align::Fill);
            } else {
                label.set_max_width_chars(32);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                button.set_hexpand(false);
                button.set_halign(Align::Start);
            }
            button.set_child(Some(&label));

            // 仅在 Capture 阶段记录 Shift 键态而不抢占手势，真正触发走 Button::connect_clicked，
            // 这样鼠标单击、Shift 连选以及键盘 Space/Enter 都能稳定工作。
            let shift_held = Rc::new(Cell::new(false));
            let gesture = gtk4::GestureClick::new();
            gesture.set_button(1);
            gesture.set_propagation_phase(PropagationPhase::Capture);
            {
                let shift_held = Rc::clone(&shift_held);
                gesture.connect_pressed(move |gesture, _, _, _| {
                    shift_held.set(
                        gesture
                            .current_event_state()
                            .contains(gtk4::gdk::ModifierType::SHIFT_MASK),
                    );
                });
            }
            button.add_controller(gesture);
            {
                let weak = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    let shift = shift_held.replace(false);
                    if let Some(popup) = weak.upgrade() {
                        popup.click_token(index, shift);
                    }
                });
            }

            if mode == SegmentMode::Sentences {
                self.tokens_box.append(&button);
            } else {
                let width = Self::estimated_chip_width(&block);
                let fits = current_row.is_some() && current_width + 6 + width <= row_budget;
                if !fits {
                    let row = GtkBox::new(Orientation::Horizontal, 6);
                    row.set_halign(Align::Start);
                    self.tokens_box.append(&row);
                    current_row = Some(row);
                    current_width = width;
                } else {
                    current_width += 6 + width;
                }
                if let Some(row) = &current_row {
                    row.append(&button);
                }
            }
            self.buttons.borrow_mut().push(button);
        }
        self.sync_token_classes();
    }

    fn sync_token_classes(&self) {
        let selected = self.state.borrow().selected.clone();
        for (index, button) in self.buttons.borrow().iter().enumerate() {
            let active = selected.get(index).copied().unwrap_or(false);
            if active {
                button.add_css_class("is-selected");
            } else {
                button.remove_css_class("is-selected");
            }
        }
    }

    fn sync_mode_buttons(&self) {
        let mode = self.state.borrow().mode;
        match mode {
            SegmentMode::Words => {
                self.words_button.add_css_class("is-active");
                self.sentences_button.remove_css_class("is-active");
            }
            SegmentMode::Sentences => {
                self.sentences_button.add_css_class("is-active");
                self.words_button.remove_css_class("is-active");
            }
        }
    }

    fn refresh_preview(&self) {
        let state = self.state.borrow();
        let text = if state.selected.iter().any(|selected| *selected) {
            let chosen: Vec<String> = state
                .blocks
                .iter()
                .zip(state.selected.iter())
                .filter(|(_, selected)| **selected)
                .map(|(block, _)| block.clone())
                .collect();
            join_tokens(&chosen)
        } else {
            state.base_text.clone()
        };
        drop(state);
        self.generating.set(true);
        self.preview.set_text(&Self::single_line(&text));
        self.generating.set(false);
    }

    fn set_mode(self: &Rc<Self>, mode: SegmentMode) {
        {
            let mut state = self.state.borrow_mut();
            if state.mode == mode {
                return;
            }
            state.mode = mode;
            state.blocks = segment_text(&state.base_text, mode);
            state.selected = vec![false; state.blocks.len()];
            state.last_clicked = None;
        }
        self.rebuild_tokens();
        self.sync_mode_buttons();
        self.refresh_preview();
    }

    fn click_token(self: &Rc<Self>, index: usize, shift: bool) {
        {
            let mut state = self.state.borrow_mut();
            if index >= state.selected.len() {
                return;
            }
            let value = !state.selected[index];
            if shift {
                if let Some(anchor) = state.last_clicked {
                    toggle_range(&mut state.selected, anchor, index, value);
                } else {
                    state.selected[index] = value;
                }
            } else {
                state.selected[index] = value;
            }
            state.last_clicked = Some(index);
        }
        self.sync_token_classes();
        self.refresh_preview();
    }

    fn select_all(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            state.selected.fill(true);
            state.last_clicked = None;
        }
        self.sync_token_classes();
        self.refresh_preview();
    }

    fn clear_selection(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            state.selected.fill(false);
            state.last_clicked = None;
        }
        self.sync_token_classes();
        self.refresh_preview();
    }

    fn target_text(&self) -> String {
        self.preview.text().trim().to_owned()
    }

    fn copy_selected(&self) {
        let target = self.target_text();
        if target.is_empty() {
            self.set_status(&i18n::t("wt.bigbang.empty"), false);
            return;
        }
        if let Some(display) = gtk4::gdk::Display::default() {
            display.clipboard().set_text(&target);
        }
        self.set_status(&i18n::t("wt.bigbang.copied"), false);
    }

    fn ask_agent_action(self: &Rc<Self>) {
        let target = self.target_text();
        if target.is_empty() {
            self.set_status(&i18n::t("wt.bigbang.empty"), false);
            return;
        }
        (self.ask_agent)(target);
        self.hide();
    }

    fn send_action(self: &Rc<Self>, action: BigBangAction) {
        let target = self.target_text();
        if target.is_empty() {
            self.set_status(&i18n::t("wt.bigbang.empty"), false);
            return;
        }
        let action_label = action.label();
        let prompt = i18n::t_args(
            "wt.bigbang.action_prompt",
            &[("action", action_label.as_str()), ("text", target.as_str())],
        );
        match (self.actions.submit_prompt)(prompt, Vec::new()) {
            Ok(()) => self.hide(),
            Err(reason) => self.set_status(&reason, true),
        }
    }

    fn send_preview_direct(self: &Rc<Self>) {
        let target = self.target_text();
        if target.is_empty() {
            self.set_status(&i18n::t("wt.bigbang.empty"), false);
            return;
        }
        match (self.actions.submit_prompt)(target, Vec::new()) {
            Ok(()) => self.hide(),
            Err(reason) => self.set_status(&reason, true),
        }
    }
}

impl Drop for BigBangPopup {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        join_tokens, segment_sentences, segment_text, segment_words, toggle_range, SegmentMode,
    };

    #[test]
    fn urls_paths_and_code_identifiers_stay_whole() {
        let tokens = segment_words(
            "看看 https://example.com/a?q=1 和 /home/user/main.rs 还有 ~/notes.txt，snake_case 与 camelCase 和 v1.2.3",
        );
        for expected in [
            "https://example.com/a?q=1",
            "/home/user/main.rs",
            "~/notes.txt",
            "snake_case",
            "camelCase",
            "v1.2.3",
        ] {
            assert!(
                tokens.contains(&expected.to_owned()),
                "missing {expected}: {tokens:?}"
            );
        }
    }

    #[test]
    fn chinese_splits_on_function_words_without_single_char_confetti() {
        let tokens = segment_words("我的文档，这是一个测试");
        assert_eq!(tokens, ["我的", "文档", "这是", "一个测试"]);
        for token in &tokens {
            assert!(!(token.chars().count() == 1 && token.chars().all(super::is_han)));
        }
        // 长中文段按 2–4 字块均匀切开，不切碎成单字。
        let longer = segment_words("请帮我总结这份文档");
        assert_eq!(longer.join(""), "请帮我总结这份文档");
        assert!(longer
            .iter()
            .all(|token| (2..=4).contains(&token.chars().count())));
    }

    #[test]
    fn whitespace_and_isolated_punctuation_are_dropped() {
        assert_eq!(
            segment_words("  你好，世界！  ...  ok  "),
            ["你好", "世界", "ok"]
        );
        assert!(segment_words("   ...！？  ").is_empty());
    }

    #[test]
    fn words_and_sentences_modes_pick_the_right_segmenter() {
        let text = "第一句。第二句！\nThird one? Fourth";
        assert_eq!(
            segment_text(text, SegmentMode::Sentences),
            ["第一句。", "第二句！", "Third one?", "Fourth"]
        );
        assert!(segment_text("这是一个测试。", SegmentMode::Words).len() > 1);
        assert_eq!(
            segment_sentences("访问 https://a.example/x 看看再决定。结束"),
            ["访问 https://a.example/x 看看再决定。", "结束"]
        );
    }

    #[test]
    fn sentences_keep_chinese_and_english_terminators() {
        assert_eq!(
            segment_sentences("真的吗？！好。Done. Next line\n尾句；继续"),
            ["真的吗？！", "好。", "Done.", "Next line", "尾句；", "继续"]
        );
        assert_eq!(
            segment_sentences("版本 v1.2.3 很好; 见 https://a.example/b.c"),
            ["版本 v1.2.3 很好;", "见 https://a.example/b.c"]
        );
    }

    #[test]
    fn join_tokens_spaces_english_and_glues_chinese() {
        let tokens: Vec<String> = ["hello", "world", "你好", "世界", "cargo"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(join_tokens(&tokens), "hello world你好世界cargo");
        assert_eq!(
            join_tokens(&["/a/b.rs".to_owned(), "code".to_owned()]),
            "/a/b.rs code"
        );
        assert_eq!(join_tokens(&[]), "");
    }

    #[test]
    fn toggle_range_selects_both_directions_and_clamps() {
        let mut selection = [false; 5];
        toggle_range(&mut selection, 1, 3, true);
        assert_eq!(selection, [false, true, true, true, false]);
        toggle_range(&mut selection, 4, 2, false);
        assert_eq!(selection, [false, true, false, false, false]);
        toggle_range(&mut selection, 3, 99, true);
        assert_eq!(selection, [false, true, false, true, true]);
        toggle_range(&mut [], 0, 1, true);
    }
}
