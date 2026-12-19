//! 承载 DSH WebUI 的 WebView：透明背景、页面层透明样式、带上保存的会话 cookie、直达指定会话。

use crate::auth::SessionCookie;
use crate::config::MainWindowConfig;
use crate::i18n::{Locale, Localizable, LocalizedMessage};
use futures_util::future::{select, Either};
use gtk4::gdk;
use gtk4::pango::prelude::FontExt as _;
use gtk4::prelude::*;
use std::cell::Cell;
use std::future::Future;
use std::pin::pin;
use std::time::Duration;
use url::Url;
use webkit6::prelude::*;
use webkit6::{
    NetworkSession, UserContentInjectedFrames, UserContentManager, UserStyleLevel, UserStyleSheet,
    WebContext, WebView,
};

/// WebView 操作失败：可本地化的原因，或直接来自 WebKit/GLib 的错误。
#[derive(Debug)]
pub enum PageError {
    Localized(LocalizedMessage),
    Glib(glib::Error),
}

impl Localizable for PageError {
    fn localize(&self) -> LocalizedMessage {
        match self {
            Self::Localized(message) => message.clone(),
            Self::Glib(error) => {
                LocalizedMessage::new("mw.webview.dynamic").text("error", error.to_string())
            }
        }
    }
}

impl PageError {
    /// 按 `locale` 渲染展示文本。
    pub fn render(&self, locale: Locale) -> String {
        self.localize().render(locale)
    }
}

/// 等 WebKit 回答的上限：页面进程、网络进程卡住时，不能把调用方连同它攥着的页面一起拖住。
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// 给一次 WebKit 的异步操作加上 [`ANSWER_TIMEOUT`] 的上限。超时后调用方不再等，等待随
/// future 一起取消；WebKit 那边已经发出去的操作未必停得下来。
async fn answered<T>(
    timeout: LocalizedMessage,
    pending: impl Future<Output = Result<T, glib::Error>>,
) -> Result<T, PageError> {
    match select(pin!(pending), pin!(glib::timeout_future(ANSWER_TIMEOUT))).await {
        Either::Left((value, _)) => value.map_err(PageError::Glib),
        Either::Right(((), _)) => Err(PageError::Localized(timeout)),
    }
}

/// 页面层透明：让窗口层（GTK 背景与毛玻璃）透出来。DSH WebUI（0.2.2-rc.3）的文档根、
/// 应用框架、侧栏与会话视图各自带一层不透明底色，只改 `html, body` 看不到毛玻璃。
///
/// 底色不是直接抹掉，而是换成页面自己的主题底色令牌调成的半透明：亮色主题下深色文字
/// 经不起壁纸上直接阅读，底色留得很厚；暗色主题下浅色文字宽容得多，可以透出更多。
/// 主题靠 `<body data-ds-dark-theme>` 判断，这是 DSH 启动脚本维护的契约属性。
///
/// 只给应用框架上色：它直接承载侧栏列的最终底色（原先框架的 bg-base 半透明层叠上侧栏列
/// 的 sidebar-fill 半透明层，扁平化后一次画在框架上）；侧栏列本身设为透明。中心列的 16px
/// 左上圆角缺口露出的正是这层框架底色，与左侧侧栏同色。中心会话根、侧栏内容根、底栏、
/// 输入区底部渐隐与滚动渐隐各自还会再画一层底色，必须一起抹掉，否则半透明层叠加后
/// 会出现深浅不一的色块。以前按 `_root` 后缀贪心匹配，把欢迎标题、输入卡片、菜单等组件
/// 自己的 `_root` 也染上了底色，这是那些「块」和背景颜色不一致的原因，不要再这样选。
/// 类名是「哈希_原名」的 CSS Modules 形式，只有下划线后的原名稳定，所以按后缀匹配；
/// DSH 改了类名或令牌名时，这些规则要么不再命中、要么回退到写死的主题色，功能不受影响。
const TRANSPARENT_CSS: &str = r#"html, body { background-color: transparent !important; }

/* 亮色：sidebar-fill 86% 叠在 bg-base 86% 上的最终结果 */
div[class$="_frame"]:has([class$="_sidebarCol"]) {
  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--base01, #f9fafb)) 86%, color-mix(in srgb, var(--dsw-alias-bg-base, var(--base00, #ffffff)) 86%, transparent) 14%) !important;
}
div[class$="_sidebarCol"] {
  background-color: transparent !important;
}

/* 暗色：sidebar-fill 50% 叠在 bg-base 50% 上的最终结果 */
body[data-ds-dark-theme] div[class$="_frame"]:has([class$="_sidebarCol"]) {
  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--base01, #1b1b1c)) 50%, color-mix(in srgb, var(--dsw-alias-bg-base, var(--base00, #151517)) 50%, transparent) 50%) !important;
}
body[data-ds-dark-theme] div[class$="_sidebarCol"] {
  background-color: transparent !important;
}

/* 去掉下面这些与外壳重复的底色层；侧栏内容根的类名以 _quietBars 结尾，不在 _root 里 */
div[class$="_centerCol"] div[class$="_root"]:has(> div[class$="_body"]),
div[class$="_sidebarCol"] div[class$="_root"],
div[class$="_sidebarCol"] div[class$="_quietBars"],
div[class$="_bottomRow"],
div[class$="_composerSeat"] {
  background: none !important;
}
span[class*="_scrollFade"] { background: none !important; }"#;

/// WebKitGTK 2.50.3 的 CSS anchor positioning 兼容修正：
/// - DSH 的更多/右键菜单用 0×0 的 `position: fixed` 锚点定位；WebKitGTK 对零尺寸锚点上的
///   `position-anchor` 菜单只参与布局与命中测试却完全不落笔（画面空白，点菜单项无从下手）。
///   给这类锚点 1×1 像素即可恢复绘制，同时让它不截获指针。
/// - 菜单行的标签在 `width: max-content` 的锚定面板里同时用 `overflow: hidden` 与
///   `text-overflow: ellipsis` 时，WebKitGTK 会把标签文字整段漏画；改回可见溢出并取消省略。
///
/// 这两条只改 WebKit 下 DSH 菜单的绘制缺陷，不覆盖页面自身的主题样式。
const WEBKIT_COMPAT_CSS: &str = r#"[style*="anchor-name"][style*="width: 0px"][style*="height: 0px"] {
  width: 1px !important;
  height: 1px !important;
  pointer-events: none !important;
}
[role="menu"] [class$="_itemLabel"],
[role="menuitem"] [class$="_itemLabel"] {
  overflow: visible !important;
  text-overflow: clip !important;
}"#;

/// DSH WebUI 记录「当前会话」的 localStorage 键；它自己的端到端测试也靠预置这个键打开会话。
const CURRENT_SESSION_KEY: &str = "dsh.sessions.current";

/// 从页面内部读出它此刻的状态；真机验收用。返回对象，[`Shell::evaluate`] 会把它序列化成 JSON。
#[cfg(test)]
pub(super) const PAGE_STATE: &str = r#"({
    href: location.href,
    title: document.title,
    readyState: document.readyState,
    booting: document.querySelector('[data-dsh-boot]') !== null,
    // DSH WebUI 的应用框架：登录失败的纯文本页、浏览器自带的错误页上都没有它。
    frame: document.querySelector('div[class$="_frame"]') !== null,
    // 主会话区不带 variant 属性；带 `embedded` 的是侧栏里嵌入的会话。
    current: document.querySelector('[data-conversation-content]:not([data-conversation-variant="embedded"])')
        ?.getAttribute('data-conversation-session') ?? null,
    text: (document.body?.innerText ?? '').replace(/\s+/g, ' ').slice(0, 160),
    keys: Object.keys(localStorage),
})"#;

/// WebKit 的 WebProcess 跑在 bwrap 沙箱里，看不到用户 `fontconfig` 里的通用族别名
/// （`sans-serif` / `serif` / `monospace` 会全部落到同一个等宽兜底字体，字形像等宽且基线偏高）。
/// 先在 UI 进程里用 Pango 按系统 fontconfig 解析出真实字体族，再写进 `WebSettings`。
fn resolve_generic_family(context: &gtk4::pango::Context, generic: &str) -> Option<String> {
    let desc = gtk4::pango::FontDescription::from_string(&format!("{generic} 10"));
    let font = context.load_font(&desc)?;
    let family = font.describe().family()?.to_string();
    if family.is_empty() || family.eq_ignore_ascii_case(generic) {
        return None;
    }
    Some(family)
}

fn apply_system_fonts(view: &WebView, settings: &webkit6::Settings) {
    let context = view.pango_context();
    if let Some(sans) = resolve_generic_family(&context, "sans-serif") {
        settings.set_default_font_family(&sans);
        settings.set_sans_serif_font_family(&sans);
    }
    if let Some(serif) = resolve_generic_family(&context, "serif") {
        settings.set_serif_font_family(&serif);
    }
    if let Some(mono) = resolve_generic_family(&context, "monospace") {
        settings.set_monospace_font_family(&mono);
    }
    log::debug!(
        "webview: system fonts default={:?} sans={:?} serif={:?} monospace={:?}",
        settings.default_font_family().as_deref(),
        settings.sans_serif_font_family().as_deref(),
        settings.serif_font_family().as_deref(),
        settings.monospace_font_family().as_deref()
    );
}

/// 一个透明 WebView、它独占的进程池（`WebContext`）和它的临时网络会话。会话凭据只保存在
/// dsh-glance 自己的 session 文件里，WebKit 不往磁盘落任何数据。
pub struct Shell {
    pub view: WebView,
    _context: WebContext,
    session: NetworkSession,
    /// 最近一次加载失败过。失败之后 WebKit 照样会发出加载完成的信号，靠它把那次完成拦下。
    failed: Cell<bool>,
}

impl Shell {
    /// 创建后尚未导航：先用 [`Self::load`] 装入 cookie。
    pub fn new(config: &MainWindowConfig) -> Self {
        let content = UserContentManager::new();
        // 兼容样式与透明样式分两张：菜单绘制修正不随 `inject_transparent_css` 开关。
        content.add_style_sheet(&UserStyleSheet::new(
            WEBKIT_COMPAT_CSS,
            UserContentInjectedFrames::AllFrames,
            UserStyleLevel::User,
            &[],
            &[],
        ));
        if config.inject_transparent_css {
            content.add_style_sheet(&UserStyleSheet::new(
                TRANSPARENT_CSS,
                UserContentInjectedFrames::AllFrames,
                UserStyleLevel::User,
                &[],
                &[],
            ));
        }
        // 每个窗口实例独占一个 WebContext，也就是独占一个进程池：默认 WebContext 的池活到
        // 进程结束，网络进程会一直留着；独占的池随 Shell 一起销毁，页面进程和网络进程才都会退出。
        let context = WebContext::new();
        let session = NetworkSession::new_ephemeral();
        let view = WebView::builder()
            .web_context(&context)
            .network_session(&session)
            .user_content_manager(&content)
            .build();
        view.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        view.set_hexpand(true);
        view.set_vexpand(true);
        if let Some(settings) = WebViewExt::settings(&view) {
            apply_system_fonts(&view, &settings);
            if crate::debug::flags().console {
                settings.set_enable_write_console_messages_to_stdout(true);
            }
        }
        Self {
            view,
            _context: context,
            session,
            failed: Cell::new(false),
        }
    }

    /// 最近一次加载是不是以失败告终。失败之后 WebKit 照样会发出加载完成的信号，
    /// 主窗口靠这个把那一次「完成」拦下。
    pub(super) fn failed(&self) -> bool {
        self.failed.get()
    }

    pub(super) fn mark_failed(&self) {
        self.failed.set(true);
    }

    /// 加载完成的时候页面是不是还停在空白页。WebKit 对浏览器封锁的端口（9、21、6000…）不发
    /// load-failed：导航被悄悄拦下，页面留在 about:blank，却照样报「加载完成」。
    pub(super) fn is_blank(&self) -> bool {
        self.view
            .uri()
            .is_none_or(|uri| uri.trim().is_empty() || uri.trim() == "about:blank")
    }

    /// 装入会话 cookie 后导航到服务基址。cookie 没装上就不导航，免得第一帧是 DSH 的 401 页面。
    pub async fn load(&self, base: &Url, cookie: &SessionCookie) -> Result<(), PageError> {
        let rejected = || PageError::Localized(LocalizedMessage::new("mw.webview.cookie_rejected"));
        let cookie = webkit6::soup::Cookie::parse(
            &cookie.set_cookie_header(base),
            Some(&glib::Uri::parse(base.as_str(), glib::UriFlags::NONE).map_err(PageError::Glib)?),
        )
        .ok_or_else(rejected)?;
        let manager = self.session.cookie_manager().ok_or_else(rejected)?;
        // 这一步要经网络进程：它不回答，这个页面就一直挂着，连带它攥着的 WebView。
        answered(
            LocalizedMessage::new("mw.webview.cookie_store_timeout"),
            manager.add_cookie_future(&cookie),
        )
        .await?;
        self.view.load_uri(base.as_str());
        Ok(())
    }

    /// 在页面的主世界里执行一段脚本并等它的 JSON 值，最多等 [`ANSWER_TIMEOUT`]。
    async fn run_script(&self, script: &str) -> Result<String, PageError> {
        let value = answered(
            LocalizedMessage::new("mw.webview.page_timeout"),
            self.view.evaluate_javascript_future(script, None, None),
        )
        .await?;
        Ok(value
            .to_json(0)
            .map(|json| json.to_string())
            .unwrap_or_else(|| "null".to_owned()))
    }

    /// 在页面的主世界里执行一段脚本，返回它的 JSON 值。等待回答期间嵌套跑主循环，
    /// 所以只给调试与验收用，正式路径上不要在 GTK 回调里调用。
    pub(super) fn evaluate(&self, script: &str) -> Result<String, PageError> {
        glib::MainContext::default().block_on(self.run_script(script))
    }

    /// 让已加载的 DSH WebUI 打开指定会话。页面尚未加载过时失败。
    pub async fn open_session(&self, session_id: &str) -> Result<(), PageError> {
        self.run_script(&open_session_script(session_id))
            .await
            .map(|_| ())
    }
}

/// DSH WebUI 没有会话 URL（服务端只渲染根路径这一份 SPA），`ctx.uiWorkspace.openSession`
/// 也没有暴露到页面上；它只在启动时读一次 `dsh.sessions.current`。所以直达 = 写入这个键
/// 再重新加载。只影响接下来的一次加载，之后用户切到别的会话再刷新不会被拉回来。
pub fn open_session_script(session_id: &str) -> String {
    // 会话 id 经 JSON 编码后才是合法的 JS 字符串字面量，夹带不进任何脚本。
    let encoded = serde_json::to_string(session_id).expect("a str always encodes as JSON");
    format!(
        "localStorage.setItem({CURRENT_SESSION_KEY:?}, JSON.stringify({{ sessionId: {encoded} }})); \
         location.reload();"
    )
}

#[cfg(test)]
mod tests {
    use super::{open_session_script, PageError};
    use crate::i18n::{Locale, Localizable, LocalizedMessage};

    #[test]
    fn page_errors_localize_and_render_in_both_languages() {
        let rejected = PageError::Localized(LocalizedMessage::new("mw.webview.cookie_rejected"));
        assert_eq!(rejected.localize().key, "mw.webview.cookie_rejected");
        assert_eq!(rejected.render(Locale::ZhCn), "无法写入已保存的会话凭据");
        assert_eq!(
            rejected.render(Locale::En),
            "The cookie store rejected the saved session cookie"
        );

        let timeout = PageError::Localized(LocalizedMessage::new("mw.webview.page_timeout"));
        assert_eq!(timeout.render(Locale::ZhCn), "页面响应超时");
        assert_eq!(timeout.render(Locale::En), "The page timed out");

        let no_webview = PageError::Localized(LocalizedMessage::new("mw.webview.no_webview"));
        assert_eq!(no_webview.render(Locale::ZhCn), "主窗口尚未加载 WebView");
        assert_eq!(
            no_webview.render(Locale::En),
            "The main window has no WebView yet"
        );

        let dynamic = PageError::Glib(glib::Error::new(gtk4::gio::IOErrorEnum::Failed, "boom"));
        assert_eq!(dynamic.localize().key, "mw.webview.dynamic");
        assert_eq!(dynamic.render(Locale::ZhCn), "boom");
        assert_eq!(dynamic.render(Locale::En), "boom");
    }

    #[test]
    fn the_script_writes_the_session_key_and_reloads() {
        let script = open_session_script("session-8226b108");
        assert_eq!(
            script,
            r#"localStorage.setItem("dsh.sessions.current", JSON.stringify({ sessionId: "session-8226b108" })); location.reload();"#
        );
    }

    /// 会话 id 来自命令行，任何本机进程都能传；它在脚本里只能是一个字符串值。
    #[test]
    fn a_hostile_session_id_stays_a_string_literal() {
        let hostile = r#"x" }); alert(1); localStorage.setItem("dsh.sessions.current", "{}); "//"#;
        let script = open_session_script(hostile);
        let literal = script
            .strip_prefix(
                r#"localStorage.setItem("dsh.sessions.current", JSON.stringify({ sessionId: "#,
            )
            .and_then(|rest| rest.strip_suffix(" })); location.reload();"))
            .expect("the script is exactly one setItem followed by a reload");
        // 那一段是一个 JSON 字符串字面量，而且解码回来就是原样输入：没有任何字符被当成脚本。
        assert_eq!(literal, serde_json::to_string(hostile).unwrap());
        assert_eq!(serde_json::from_str::<String>(literal).unwrap(), hostile);
    }

    /// 用户样式表是盖在 DSH 自己的样式之上的：每条声明都必须 `!important`，
    /// 否则带哈希的作者类名优先级更高，页面还是不透明。
    #[test]
    fn the_transparent_style_sheet_outweighs_the_page_on_every_declaration() {
        let declarations: Vec<&str> = super::TRANSPARENT_CSS
            .split('{')
            .skip(1)
            .filter_map(|block| block.split('}').next())
            .flat_map(|block| block.split(';'))
            .map(str::trim)
            .filter(|declaration| !declaration.is_empty())
            .collect();
        assert!(declarations.len() >= 6, "every rule takes part");
        for declaration in declarations {
            assert!(declaration.ends_with("!important"), "{declaration}");
        }
    }

    /// 亮色主题的底色明显比暗色厚：深色文字直接压在壁纸上读不了；
    /// 且圆角缺口处露出的框架底色必须与左侧侧栏一致（侧栏列不再叠第二层）。
    #[test]
    fn the_light_theme_keeps_much_more_of_its_base_color_than_the_dark_one() {
        let sheet = super::TRANSPARENT_CSS;
        let (light, dark) = sheet
            .split_once("body[data-ds-dark-theme]")
            .expect("the dark rules");
        let light = light
            .split_once("div[class$=\"_frame\"]")
            .expect("light frame")
            .1
            .split('}')
            .next()
            .expect("a light frame block");
        let dark = dark
            .split_once("div[class$=\"_frame\"]")
            .expect("dark frame")
            .1
            .split('}')
            .next()
            .expect("a dark frame block");
        assert!(
            light.contains("var(--dsw-specific-sidebar-fill, var(--base01, #f9fafb)) 86%"),
            "{light}"
        );
        assert!(
            light.contains("var(--dsw-alias-bg-base, var(--base00, #ffffff)) 86%"),
            "{light}"
        );
        assert!(
            dark.contains("var(--dsw-specific-sidebar-fill, var(--base01, #1b1b1c)) 50%"),
            "{dark}"
        );
        assert!(
            dark.contains("var(--dsw-alias-bg-base, var(--base00, #151517)) 50%"),
            "{dark}"
        );
        assert!(sheet.contains(
            "div[class$=\"_sidebarCol\"] {\n  background-color: transparent !important;\n}"
        ));
        assert!(sheet.contains(
            "body[data-ds-dark-theme] div[class$=\"_sidebarCol\"] {\n  background-color: transparent !important;\n}"
        ));
    }

    /// 只允许应用框架带底色（扁平化后的侧栏最终色）；中心会话根、输入卡、标题等嵌套 `_root`
    /// 不能再被染色，侧栏列本身不再叠加第二层。
    #[test]
    fn only_the_window_shell_containers_get_a_tint() {
        for block in super::TRANSPARENT_CSS.split('}') {
            if !block.contains("color-mix(") {
                continue;
            }
            let frame = block.contains(r#"div[class$="_frame"]:has([class$="_sidebarCol"])"#);
            assert!(frame, "unexpected tinted block: {block}");
            assert!(
                block.contains("--dsw-specific-sidebar-fill")
                    && block.contains("--dsw-alias-bg-base"),
                "the frame carries the flattened sidebar tint: {block}"
            );
        }
    }

    /// 透明底色以 base16 变量为 fallback 末端（U1 主题注入）；选择器仍只匹配属性/后缀，
    /// 不引入全局 `*`、不改 z-index / overflow / position，避免影响 DSH 弹层定位。
    #[test]
    fn the_transparent_sheet_uses_base16_fallback_without_global_overrides() {
        let sheet = super::TRANSPARENT_CSS;
        assert!(sheet.contains("var(--base00, #ffffff)"));
        assert!(sheet.contains("var(--base00, #151517)"));
        assert!(sheet.contains("var(--base01, #f9fafb)"));
        assert!(sheet.contains("var(--base01, #1b1b1c)"));
        // `*` 只作为 `class*=` 属性子串匹配出现，不得有独立的全局选择器规则。
        for block in sheet.split('}') {
            let selector = block.split('{').next().unwrap_or("");
            assert!(
                !selector.trim_start().starts_with('*'),
                "透明样式不得引入全局选择器：{selector}"
            );
        }
        for property in ["z-index", "overflow", "position"] {
            assert!(
                !sheet.contains(property),
                "透明样式不得覆盖布局属性：{property}"
            );
        }
    }

    /// WebKit 兼容样式必须覆盖零尺寸锚点与菜单标签漏画两处；它的规则同样是用户样式，
    /// 必须 `!important` 才压得住页面自己的模块类名。
    #[test]
    fn the_webkit_compat_sheet_restores_zero_size_anchored_menus() {
        let sheet = super::WEBKIT_COMPAT_CSS;
        assert!(
            sheet.contains(r#"[style*="anchor-name"][style*="width: 0px"][style*="height: 0px"]"#)
        );
        assert!(sheet.contains("width: 1px !important"));
        assert!(sheet.contains("pointer-events: none !important"));
        assert!(sheet.contains(r#"[role="menu"] [class$="_itemLabel"]"#));
        assert!(sheet.contains("text-overflow: clip !important"));
    }
}
