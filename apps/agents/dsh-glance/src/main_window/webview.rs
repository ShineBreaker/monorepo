//! 承载 DSH WebUI 的 WebView：透明背景、页面层透明样式、带上保存的会话 cookie、直达指定会话。

use crate::auth::SessionCookie;
use crate::config::MainWindowConfig;
use crate::i18n::LocalizedMessage;
use crate::window_types::PageError;
use base64::Engine as _;
use futures_util::future::{select, Either};
use glib::translate::{from_glib_borrow, from_glib_none};
use gtk4::gdk;
use gtk4::gio::prelude::*;
use gtk4::pango::prelude::FontExt as _;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;
use url::Url;
use webkit6::prelude::*;
use webkit6::{
    NavigationPolicyDecision, NavigationType, NetworkSession, PolicyDecisionType,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime,
    UserStyleLevel, UserStyleSheet, WebContext, WebView,
};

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

/// 页面层透明：让窗口层（GTK 背景与毛玻璃）透出来。DSH WebUI（0.3.0-rc.4 / 0.4.0-alpha.1）的文档根、
/// 应用框架、侧栏与会话视图各自带一层不透明底色，只改 `html, body` 看不到毛玻璃。
///
/// 底色不是直接抹掉，而是换成页面自己的主题底色令牌调成的半透明：亮色主题下深色文字
/// 经不起壁纸上直接阅读，底色留得很厚；暗色主题下浅色文字宽容得多，可以透出更多。
/// 主题靠 `<body data-ds-dark-theme>` 判断，这是 DSH 启动脚本维护的契约属性。
///
/// 主画布（应用框架）用主题的 bg-base 铺一层半透明底色，侧栏列再叠一层只属于侧栏的
/// sidebar-fill：侧栏按「比主画布高出固定净不透明度」反推第二层 alpha，两层合成后侧栏
/// 仍然透出毛玻璃但比主画面更实，保留侧栏与主会话之间的层级对比（DS Bot 页面与 DSH
/// 原生界面用同一套层级）。中心列的 16px 左上圆角缺口露出的仍是框架底色，即主画布色。
/// 中心会话根、侧栏内容根、底栏、输入区底部渐隐与滚动渐隐各自还会再画一层底色，必须一起
/// 抹掉，否则半透明层叠加后会出现深浅不一的色块。以前按 `_root` 后缀贪心匹配，把欢迎标题、
/// 输入卡片、菜单等组件自己的 `_root` 也染上了底色，这是那些「块」和背景颜色不一致的原因，
/// 不要再这样选。
/// DSH 0.4.0 把中心会话根包进 `data-slot="main.conversation"` 的 `display: contents` 槽位
/// 包装层，不再直接挂在 `_centerCol` / `_mainPanel` 下面；旧选择器保留兼容旧版，同时按
/// slot 标记补一条，只命中会话根那一层。
/// 类名是「哈希_原名」的 CSS Modules 形式，只有下划线后的原名稳定，所以按后缀匹配；
/// DSH 改了类名或令牌名时，这些规则要么不再命中、要么回退到写死的主题色，功能不受影响。
///
/// 模板中的 `__LIGHT__` / `__DARK__` 与 `__LIGHT_SIDEBAR__` / `__DARK_SIDEBAR__` 占位由
/// [`transparent_css`] 按用户透明度换算后填入；
/// 外壳只认应用框架本身：DSH 0.4 的聊天视图也用了 `_frame` 后缀（`conversation.view` 内
/// 的 `EvIC1a_frame`），按 `div[class$="_frame"]` 泛选会给会话内容再盖一层不透明底色。
/// 不再用根级 `:has()`，避免 DSH React 的任意 DOM 变更触发整棵子树样式失效与重排。
/// 宿主的官方设置全屏适配留在这里；DS Bot 的界面与设置适配属于独立插件
/// （`bot-glance-dsh-plugin`），不在核心样式里写 `.bt-` 选择器。
const TRANSPARENT_CSS_TEMPLATE: &str = r#"html, body { background-color: transparent !important; }

body > div[class$="_frame"],
body > #root > div[class$="_frame"],
[data-slot="root"] > div[class$="_frame"] {
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #ffffff))) __LIGHT__%, transparent) !important;
}
div[class$="_sidebarCol"] {
  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--dsw-alias-bg-base, var(--base01, #f9fafb))) __LIGHT_SIDEBAR__%, transparent) !important;
}

body[data-ds-dark-theme] > div[class$="_frame"],
body[data-ds-dark-theme] > #root > div[class$="_frame"],
body[data-ds-dark-theme] [data-slot="root"] > div[class$="_frame"] {
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #151517))) __DARK__%, transparent) !important;
}
body[data-ds-dark-theme] div[class$="_sidebarCol"] {
  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--dsw-alias-bg-base, var(--base01, #1b1b1c))) __DARK_SIDEBAR__%, transparent) !important;
}

html[data-dsh-glance-fullpanel="1"] div[class$="_frame"],
html[data-dsh-glance-fullpanel="1"] body > :not([data-dsh-glance-fullpanel-host="1"]):not([role="menu"]):not([role="listbox"]):not([role="tooltip"]):not([role="dialog"]):not([role="alertdialog"]):not([role="presentation"]):not([role="status"]):not([role="alert"]):not([data-floating-ui-portal]):not(script):not(style) {
  visibility: hidden !important;
  opacity: 0 !important;
  content-visibility: hidden !important;
  pointer-events: none !important;
}
[data-dsh-glance-fullpanel-host="1"] {
  padding: 0 !important;
  background: transparent !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
}
[data-dsh-glance-fullpanel-host="1"] > [class$="_mask"] {
  background: transparent !important;
}
[data-dsh-glance-fullpanel-host="1"] > [class$="_panel"],
[data-shortcut-modal="settings"][class$="_panel"] {
  box-sizing: border-box !important;
  margin: 0 !important;
  top: 0 !important;
  right: 0 !important;
  bottom: 0 !important;
  left: 0 !important;
  transform: none !important;
  width: 100% !important;
  max-width: 100% !important;
  height: 100% !important;
  max-height: 100% !important;
  border-width: 0 !important;
  border-radius: 0 !important;
  box-shadow: none !important;
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #ffffff))) __LIGHT__%, transparent) !important;
}
body[data-ds-dark-theme] [data-dsh-glance-fullpanel-host="1"] > [class$="_panel"],
body[data-ds-dark-theme] [data-shortcut-modal="settings"][class$="_panel"] {
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #151517))) __DARK__%, transparent) !important;
}

div[class$="_centerCol"] > div[class$="_root"],
div[class$="_centerCol"] div[class$="_mainPanel"] > div[class$="_root"],
[data-slot="main.conversation"] > div[class$="_root"],
div[class$="_sidebarCol"] div[class$="_root"],
div[class$="_sidebarCol"] div[class$="_quietBars"],
div[class$="_bottomRow"],
div[class$="_composerSeat"] {
  background: none !important;
}
/* 粘性页头在实色主题里用 bg-base 盖住滚动内容，透明外壳下会露出一条不透明黑块：
   插件管理器页头与展开的思考行直接去掉底色；dsh-market 的吸顶条走它公开的
   --dshm-sticky-bg（未吸顶）与 --dshm-stuck-bg（吸顶时）变量契约。 */
[data-plugin-bar],
[data-variant="think"][data-expanded] [data-disclosure-header] {
  background: transparent !important;
}
body {
  --dshm-sticky-bg: transparent !important;
  --dshm-stuck-bg: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #ffffff))) __LIGHT__%, transparent) !important;
}
body[data-ds-dark-theme] {
  --dshm-stuck-bg: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #151517))) __DARK__%, transparent) !important;
}
span[class*="_scrollFade"] { background: none !important; }"#;

/// 用户配置的透明度映射为页面外壳背景不透明度：亮色留得更厚保障深色文字对比度，
/// 暗色更通透。默认 0.90 对应亮色 86%、暗色 56%（单层直接 alpha，避免嵌套 color-mix 虚高）。
/// 侧栏列叠在框架底色上，第二层按「净不透明度比主画布高 8%（亮）/14%（暗）」反推，
/// 默认对应 59% / 32%。
fn transparent_css(opacity: f64) -> String {
    let light = (opacity * 0.96).clamp(0.35, 0.98);
    let dark = (opacity * 0.62).clamp(0.25, 0.92);
    let light_percent = (light * 100.0).round() as u32;
    let dark_percent = (dark * 100.0).round() as u32;
    let light_sidebar = sidebar_layer_percent(light, 0.08);
    let dark_sidebar = sidebar_layer_percent(dark, 0.14);
    TRANSPARENT_CSS_TEMPLATE
        .replace("__LIGHT__", &light_percent.to_string())
        .replace("__DARK__", &dark_percent.to_string())
        .replace("__LIGHT_SIDEBAR__", &light_sidebar.to_string())
        .replace("__DARK_SIDEBAR__", &dark_sidebar.to_string())
}

/// 侧栏的目标净不透明度比框架底色高 `boost`；两层叠加后为
/// `1 - (1 - base) * (1 - layer)`，反解出第二层自己的 alpha，避免直接叠加成实心。
fn sidebar_layer_percent(base: f64, boost: f64) -> u32 {
    if base >= 1.0 {
        return 0;
    }
    let target = (base + boost).min(1.0);
    let layer = ((target - base) / (1.0 - base)).clamp(0.0, 1.0);
    (layer * 100.0).round() as u32
}

/// 壳层握手脚本（文档开始加载时注入）：告诉 DSH 官方插件当前有原生壳层及其透明度/
/// 透明 CSS 状态，插件据此启用自己的壳层优化；普通浏览器访问 dsh web 时这些标记不存在。
pub(super) fn shell_marker_script(opacity: f64, transparent: bool) -> String {
    let safe_opacity = if opacity.is_finite() {
        opacity.clamp(0.1, 1.0)
    } else {
        0.9
    };
    // 保留简洁数值字符串（如 0.9 / 0.85），避免无意义的尾部 0。
    let opacity = format!("{safe_opacity}");
    let transparent = if transparent { "true" } else { "false" };
    format!(
        "document.documentElement.dataset.dshGlanceShell='1'; \
         window.__dshGlanceShell={{opacity:{opacity},transparent:{transparent}}}; \
         document.documentElement.style.setProperty('--dsh-glance-bg-alpha','{opacity}');"
    )
}

/// WebKitGTK 2.50.3 的 CSS anchor positioning 兼容修正：
/// - DSH 的更多/右键菜单用 0×0 的 `position: fixed` 锚点定位；WebKitGTK 对零尺寸锚点上的
///   `position-anchor` 菜单只参与布局与命中测试却完全不落笔（画面空白，点菜单项无从下手）。
///   给这类锚点 1×1 像素即可恢复绘制，同时让它不截获指针。
/// - 菜单行的标签在 `width: max-content` 的锚定面板里同时用 `overflow: hidden` 与
///   `text-overflow: ellipsis` 时，WebKitGTK 会把标签文字整段漏画；改回可见溢出并取消省略。
///
/// 这两条只改 WebKit 下 DSH 菜单的绘制缺陷，不覆盖页面自身的主题样式。
/// 另关掉 WebKitGTK 的 `text-autospace`：DSH 在 `body` 上开启它，Chromium 会在汉字与
/// 拉丁/数字两侧对称插空，WebKitGTK 2.50.3 只在汉字前插空，运行计时
/// 「2分38秒」于是被画成「2 分38 秒」；整页关闭后恢复紧排。写在 body 上由继承传给
/// 后代，别加 `body *`：多会话并发的流式 DOM 更新会因此反复让整棵子树重算样式。
const WEBKIT_COMPAT_CSS: &str = r#":root, body {
  --dsw-menu-backdrop-filter: none !important;
  --dsw-mask-blur: none !important;
}
body {
  text-autospace: no-autospace !important;
}
[style*="anchor-name"][style*="width: 0px"][style*="height: 0px"] {
  width: 1px !important;
  height: 1px !important;
  pointer-events: none !important;
}
[role="menu"] [class$="_itemLabel"],
[role="menuitem"] [class$="_itemLabel"] {
  overflow: visible !important;
  text-overflow: clip !important;
}
html[data-dsh-glance-fullpanel="1"] div[class$="_frame"],
html[data-dsh-glance-fullpanel="1"] body > :not([data-dsh-glance-fullpanel-host="1"]):not([role="menu"]):not([role="listbox"]):not([role="tooltip"]):not([role="dialog"]):not([role="alertdialog"]):not([role="presentation"]):not([role="status"]):not([role="alert"]):not([data-floating-ui-portal]):not(script):not(style) {
  visibility: hidden !important;
  opacity: 0 !important;
  content-visibility: hidden !important;
  pointer-events: none !important;
}"#;

/// WebKitGTK 2.50.3 的 CSS 锚点定位缺陷修正（脚本）。DSH 的菜单浮层 portal 到 `<body>`、
/// `position: fixed`，靠「上下 inset 同时给定 + `align-self` 自对齐」摆放，靠
/// `position-try-fallbacks` 在下方放不下时翻到上方。这个内核里 `anchor()` 本身解得对，
/// 但自对齐与回退链的求解会随锚点所在行的位置算错（实测偏移 477px），空间充足时也会被
/// 误判成放不下，于是下拉浮层跑到上面几个板块去。
///
/// 模型选择浮层（`[data-model-menu]`）换了一套写法：`position-area: top span-left` +
/// `@position-try` 回退链（含 `--dsh-model-tall` / `--dsh-model-viewport`），触发器还把
/// 它的 `anchor-name` 写在样式表里而不是内联样式上。这个内核在同一套求解里会算出离谱的
/// inset（实测视口 700px 时 top 是几千像素），回退链被选中时直接把它摆到视口之外，WebKit
/// 页面进程随之崩溃。这里把它一并接管：关掉 `position-area` 与回退链，按锚点坐标写 inset，
/// 横向沿用原来的对齐边（`span-left` / `justify-self: end` 右对齐，其余左对齐）。
///
/// 这里只接管 portal 出来的菜单浮层：关掉回退链与纵向自对齐，按上下空间直接写 inset。
/// inset 仍用 `anchor()` 表达，滚动时由内核跟着锚点走；就地渲染的浮层、从右侧展开的子菜单
/// 不在此列。浮层靠 DSH 的 `data-*` 属性识别，不依赖带哈希的类名；DSH 改了这些约定时脚本
/// 静默失效，退回内核自己的定位。
const WEBKIT_MENU_SCRIPT: &str = r##";(() => {
  'use strict';
  // WebKitGTK 2.50.3 的 AT-SPI 无障碍桥在 aria-activedescendant 变化时发出的
  // ActiveDescendantChanged 信号会解引用空的 AT-SPI 对象并 SIGSEGV（模型菜单展开后鼠标
  // 划过选项、React 把高亮同步到搜索框的 aria-activedescendant 即可触发）。
  // 高亮和键盘导航走 React 状态，不依赖这个 DOM 属性，直接拦掉写入避开内核缺陷。
  const setAttribute = Element.prototype.setAttribute;
  if (!setAttribute || !setAttribute.__dshGlanceAriaGuard) {
    const guardedSetAttribute = function (name, value) {
      if (String(name).toLowerCase() === 'aria-activedescendant') return undefined;
      return setAttribute ? setAttribute.call(this, name, value) : undefined;
    };
    guardedSetAttribute.__dshGlanceAriaGuard = true;
    Element.prototype.setAttribute = guardedSetAttribute;
  }
  if (typeof MutationObserver !== 'function' || typeof ResizeObserver !== 'function') return;

  const MENU = '[data-menu-material]';
  const GAP = 4;
  const EDGE = 12;
  // 调试模式（页面诊断桥注入 __dshGlanceDebug）下把接管决策转发到原生日志。
  const trace = (...args) => {
    if (!window.__dshGlanceDebug) return;
    try {
      console.debug('[dsh-glance/menu]', ...args);
    } catch {}
  };
  // 只认宿主官方设置面板（带 data-shortcut-modal="settings" 的 _panel）；DS Bot 的设置意图
  // 对话框也复用了这个属性，但类名是 bt-intent / bt-settings，属于独立插件的适配范围。
  const FULL_PANEL_OFFICIAL = "[data-shortcut-modal='settings'][class$='_panel']";
  const FULL_PANEL = `${FULL_PANEL_OFFICIAL}, div[role="presentation"]`;
  const isElementVisible = element => {
    if (!element) return false;
    if (element.hidden === true) return false;
    if (typeof element.hasAttribute === 'function' && element.hasAttribute('hidden')) return false;
    if (typeof getComputedStyle === 'function') {
      try {
        const cs = getComputedStyle(element);
        if (cs && cs.display === 'none') return false;
      } catch {}
    }
    return true;
  };
  const resolveFullPanelHost = element => {
    if (!(element instanceof Element) || !isElementVisible(element)) return null;
    if (element.matches(FULL_PANEL_OFFICIAL)) {
      const overlay =
        typeof element.closest === 'function'
          ? element.closest('[role="presentation"]')
          : null;
      const host = overlay || element.parentElement || element;
      return isElementVisible(host) ? host : null;
    }
    if (
      element.matches('div[role="presentation"]') &&
      ((element.querySelector(FULL_PANEL_OFFICIAL) !== null) ||
        (element.querySelector('[class$="_panel"]') !== null &&
          element.querySelector('[class$="_nav"]') !== null))
    ) {
      return element;
    }
    return null;
  };
  const syncFullPanel = records => {
    if (records !== null) {
      const touchesFullPanel = node => {
        if (!node) return false;
        if (typeof node.hasAttribute === 'function' && node.hasAttribute('data-dsh-glance-fullpanel-host')) return true;
        if (typeof node.matches !== 'function') return false;
        if (node.matches(FULL_PANEL)) return true;
        return typeof node.querySelector === 'function' && node.querySelector(FULL_PANEL) !== null;
      };
      let touched = false;
      for (const record of records) {
        if (record.type === 'attributes') {
          if (touchesFullPanel(record.target)) touched = true;
        }
        for (const node of record.addedNodes || []) {
          if (touchesFullPanel(node)) touched = true;
        }
        for (const node of record.removedNodes || []) {
          if (
            node &&
            typeof node.removeAttribute === 'function' &&
            typeof node.hasAttribute === 'function' &&
            node.hasAttribute('data-dsh-glance-fullpanel-host')
          ) {
            node.removeAttribute('data-dsh-glance-fullpanel-host');
            touched = true;
          }
          if (touchesFullPanel(node)) touched = true;
        }
        if (touched) break;
      }
      if (!touched) return;
    }
    const candidates = document.querySelectorAll(FULL_PANEL);
    const activeHosts = new Set();
    for (let index = 0; index < candidates.length; index += 1) {
      const host = resolveFullPanelHost(candidates[index]);
      if (!host) continue;
      host.setAttribute('data-dsh-glance-fullpanel-host', '1');
      activeHosts.add(host);
    }
    const marked = document.querySelectorAll('[data-dsh-glance-fullpanel-host="1"]');
    for (let index = 0; index < marked.length; index += 1) {
      const host = marked[index];
      if (!activeHosts.has(host)) host.removeAttribute('data-dsh-glance-fullpanel-host');
    }
    if (document.documentElement) {
      if (activeHosts.size > 0) document.documentElement.setAttribute('data-dsh-glance-fullpanel', '1');
      else document.documentElement.removeAttribute('data-dsh-glance-fullpanel');
    }
  };
  const managed = new Set();
  const anchors = new WeakMap();
  // 被接管的浮层状态：优先方向、是否由 position-area 摆放、横向是否靠右对齐。
  const placements = new WeakMap();
  let queued = null;

  const topLimit = popup => {
    const overlay = parseFloat(getComputedStyle(popup).getPropertyValue('--dsh-frame-overlay-top'));
    return Number.isFinite(overlay) && overlay > EDGE ? overlay : EDGE;
  };

  const positionAreaOf = element => {
    const area = getComputedStyle(element).positionArea;
    return typeof area === 'string' && area !== '' && area !== 'none' ? area : '';
  };

  const anchorNameOf = element => {
    const inline = element.style ? element.style.getPropertyValue('anchor-name').trim() : '';
    if (inline !== '') return inline;
    const computed = getComputedStyle(element);
    return computed && typeof computed.anchorName === 'string' ? computed.anchorName.trim() : '';
  };

  const anchorOf = popup => {
    const name = getComputedStyle(popup).positionAnchor;
    if (!name || name === 'auto') return null;
    const cached = anchors.get(popup);
    if (
      cached &&
      cached.isConnected !== false &&
      cached.style &&
      anchorNameOf(cached) === name
    ) {
      return cached;
    }
    anchors.delete(popup);
    const elements = document.querySelectorAll('[style*="anchor-name"]');
    for (let index = 0; index < elements.length; index += 1) {
      if (anchorNameOf(elements[index]) === name) {
        anchors.set(popup, elements[index]);
        return elements[index];
      }
    }
    // 模型选择器的触发器把 anchor-name 写在样式表里（类名 + 内联 --dsh-model-anchor），
    // 内联样式上看不到，只能按计算值在可聚焦控件里再找一遍。
    const candidates = document.querySelectorAll('button, a, input, textarea, select, [role="button"], [style*="--dsh-model-anchor"]');
    for (let index = 0; index < candidates.length; index += 1) {
      if (anchorNameOf(candidates[index]) === name) {
        anchors.set(popup, candidates[index]);
        return candidates[index];
      }
    }
    return null;
  };

  const releasePopup = popup => {
    if (!managed.has(popup)) return;
    resizeObserver.unobserve(popup);
    managed.delete(popup);
    anchors.delete(popup);
    placements.delete(popup);
  };

  const place = popup => {
    if (!popup.isConnected) {
      releasePopup(popup);
      return;
    }
    const state = placements.get(popup);
    if (!state) {
      releasePopup(popup);
      return;
    }
    const anchor = anchorOf(popup);
    if (!anchor) {
      trace('anchor not found for', getComputedStyle(popup).positionAnchor);
      return;
    }
    const style = popup.style;
    const rect = anchor.getBoundingClientRect();
    const height = popup.offsetHeight;
    const top = topLimit(popup);
    const computed = getComputedStyle(popup);
    // position-area 菜单的间距写在 margin 里（上方 8px、下方 12px），不再另加 GAP。
    const gap = state.usesArea ? 0 : GAP;
    const marginTop = parseFloat(computed.marginTop) || 0;
    const marginBottom = parseFloat(computed.marginBottom) || 0;
    const fitsBelow = rect.bottom + gap + marginTop + height <= window.innerHeight - EDGE;
    const fitsAbove = rect.top - gap - marginBottom - height >= top;
    const below = () => {
      style.setProperty('top', `max(${top}px, calc(anchor(bottom) + ${gap}px))`, 'important');
      style.setProperty('bottom', 'auto', 'important');
    };
    const above = () => {
      // anchor() 用在 bottom 上时量的是「到包含块底边的距离」，要离锚点多远就加多少。
      style.setProperty('top', 'auto', 'important');
      style.setProperty('bottom', `calc(anchor(top) + ${gap}px)`, 'important');
    };
    // 纵向自对齐同样交给脚本：内核的 align-self 与回退链在锚点行变化时会算错。
    style.setProperty('align-self', 'auto', 'important');
    style.setProperty('position-try-fallbacks', 'none', 'important');
    // 先按 DSH 声明的方向摆，放不下再翻到另一侧。
    const candidates = state.side === 'top' ? [above, below] : [below, above];
    const room = state.side === 'top' ? [fitsAbove, fitsBelow] : [fitsBelow, fitsAbove];
    const choice = room.indexOf(true);
    if (choice !== -1) {
      candidates[choice]();
    } else {
      // 上下都放不下：贴着窗口顶部，余下高度交给菜单自己的滚动条。
      style.setProperty('top', `${top}px`, 'important');
      style.setProperty('bottom', 'auto', 'important');
    }
    trace('placed', {
      side: state.side,
      area: state.usesArea,
      anchor: { top: Math.round(rect.top), bottom: Math.round(rect.bottom) },
      height,
      fitsBelow,
      fitsAbove,
      direction: choice === -1 ? 'pin-top' : state.side === 'top' ? (choice === 0 ? 'above' : 'below') : (choice === 0 ? 'below' : 'above'),
    });
  };

  const flush = () => {
    queued = null;
    managed.forEach(place);
  };

  const schedule = () => {
    if (queued === null) queued = requestAnimationFrame(flush);
  };

  const resizeObserver = new ResizeObserver(entries => {
    if (window.__dshGlanceDebug) {
      trace('resize', entries.map(entry => ({
        width: Math.round(entry.contentRect.width),
        height: Math.round(entry.contentRect.height),
      })));
    }
    schedule();
  });

  const adopt = popup => {
    if (managed.has(popup)) return;
    const computed = getComputedStyle(popup);
    if (computed.position !== 'fixed') return;
    const explicit = popup.getAttribute('data-anchor-side');
    const area = positionAreaOf(popup);
    const usesArea = area !== '';
    // 只接管上下方向的主菜单（子菜单从右侧展开，走另一套锚点）；带 position-area 的菜单
    // 没有 data-anchor-side，方向从 position-area 里读。
    if (!usesArea && explicit !== 'bottom' && explicit !== 'top') return;
    let side = explicit;
    if (side !== 'bottom' && side !== 'top') {
      side = /(^|\s)top(\s|$)/.test(area) ? 'top' : 'bottom';
    }
    const justify = typeof computed.justifySelf === 'string' ? computed.justifySelf.trim() : '';
    const state = {
      side,
      usesArea,
      alignEnd: /end$/i.test(justify) || /(^|\s)span-left(\s|$)/.test(area),
    };
    trace('adopt', {
      side,
      area,
      alignEnd: state.alignEnd,
      anchor: computed.positionAnchor,
      position: computed.position,
      tag: popup.tagName,
      attrs: ['data-model-menu', 'data-menu-material', 'data-anchor-side', 'role']
        .map(name => [name, popup.getAttribute(name)])
        .filter(([, value]) => value !== null),
    });
    managed.add(popup);
    placements.set(popup, state);
    // 接管后立即关掉内核的回退链与纵向自对齐，避免在第一次 place() 之前还走有缺陷的求解。
    popup.style.setProperty('align-self', 'auto', 'important');
    popup.style.setProperty('position-try-fallbacks', 'none', 'important');
    if (usesArea) {
      // position-area 的菜单（模型选择）先在原地读方向，再关掉 position-area；
      // 横向用 anchor() 保住原来的对齐边，纵向由 place() 按上下空间摆放。
      popup.style.setProperty('position-area', 'none', 'important');
      popup.style.setProperty('justify-self', 'auto', 'important');
      if (state.alignEnd) {
        popup.style.setProperty('left', 'auto', 'important');
        popup.style.setProperty('right', 'anchor(right)', 'important');
      } else {
        popup.style.setProperty('left', 'anchor(left)', 'important');
        popup.style.setProperty('right', 'auto', 'important');
      }
    }
    // 打开动画期间内容高度还可能变，尺寸一变就重新摆一次；共用一个观察器，撤下时解绑。
    resizeObserver.observe(popup);
    place(popup);
  };

  const scan = node => {
    if (!(node instanceof Element)) return;
    if (node.matches(MENU)) adopt(node);
    const inner = node.querySelector(MENU);
    if (inner) adopt(inner);
  };

  const releaseSubtree = node => {
    if (!(node instanceof Element)) return;
    releasePopup(node);
    if (typeof node.querySelectorAll === 'function') {
      const inner = node.querySelectorAll(MENU);
      for (let index = 0; index < inner.length; index += 1) releasePopup(inner[index]);
    }
  };

  const observer = new MutationObserver(records => {
    for (const record of records) {
      for (const node of record.addedNodes || []) scan(node);
      for (const node of record.removedNodes || []) releaseSubtree(node);
    }
    syncFullPanel(records);
  });
  const startObserving = () => {
    if (!document.body) return;
    observer.observe(document.body, {
      childList: true,
      subtree: false,
      attributes: false,
    });
    syncFullPanel(null);
  };
  if (document.body) startObserving();
  else document.addEventListener('DOMContentLoaded', startObserving, { once: true });
  const onViewportChange = () => {
    if (managed.size === 0) return;
    schedule();
  };
  window.addEventListener('scroll', onViewportChange, { capture: true, passive: true });
  window.addEventListener('resize', onViewportChange);
})();
"##;

/// 调试模式（`DSH_GLANCE_DEBUG` 含 `console`）的页面诊断桥：把页面的 console 输出、
/// 未捕获异常与未处理的 Promise 拒绝转发到原生日志，带时间戳与模块目标落盘。
/// 同时在页面里声明 `window.__dshGlanceDebug = true`，菜单定位脚本据此输出 adopt/place 轨迹。
/// 只挂在调试模式：普通运行不注册、不注入，页面的 console 不会进入日志。
const PAGE_CONSOLE_SCRIPT: &str = r##";(() => {
  'use strict';
  window.__dshGlanceDebug = true;
  const handler = window.webkit?.messageHandlers?.dshGlanceConsole;
  if (!handler) return;
  const describe = value => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.stack || `${value.name}: ${value.message}`;
    try {
      const json = JSON.stringify(value);
      return json === undefined ? String(value) : json;
    } catch {
      return String(value);
    }
  };
  const send = (level, args) => {
    try {
      handler.postMessage(JSON.stringify({ level, text: args.map(describe).join(' ') }));
    } catch {}
  };
  for (const level of ['debug', 'log', 'info', 'warn', 'error']) {
    const original = console[level];
    console[level] = function (...args) {
      send(level, args);
      if (typeof original === 'function') return original.apply(this, args);
    };
  }
  window.addEventListener('error', event => {
    if (event.message) {
      send('error', [`Uncaught ${event.message} @ ${event.filename || '?'}:${event.lineno || 0}:${event.colno || 0}`]);
    }
  }, true);
  window.addEventListener('unhandledrejection', event => {
    send('error', [`Unhandled rejection: ${describe(event.reason)}`]);
  });
  const describeTarget = target => {
    if (!(target instanceof Element)) return String(target);
    const hit = target.closest('button, [role="menuitem"], [role="menuitemradio"], input, textarea, [role="menu"], [data-model-menu]') || target;
    const role = hit.getAttribute('role');
    const interactive = hit.tagName === 'BUTTON' || hit.tagName === 'INPUT' || hit.tagName === 'TEXTAREA' ||
      role === 'menuitem' || role === 'menuitemradio' || role === 'option' || role === 'searchbox' || role === 'button';
    const label = interactive
      ? (hit.getAttribute('aria-label') || hit.getAttribute('title') || (hit.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 40))
      : '';
    return `${hit.tagName.toLowerCase()}${role ? `[${role}]` : ''}${label ? ` "${label}"` : ''}`;
  };
  for (const type of ['pointerdown', 'click']) {
    document.addEventListener(type, event => {
      send('debug', [`${type} (${Math.round(event.clientX)},${Math.round(event.clientY)}) ${describeTarget(event.target)}`]);
    }, true);
  }
})();
"##;

/// WebKitGTK 2.50.3 的 `paste` 事件对图片剪贴板不暴露任何类型或文件（`types` 为空），
/// 页面拿不到图片；这里在捕获阶段接管这类粘贴，经 script message 请原生侧读取
/// GTK 剪贴板里的图片，再以带 `DataTransfer` 的合成 `paste` 事件交给页面原有处理。
/// 合成事件带标记，避免再次进入本脚本；文本、文件剪贴板仍由页面自己处理。
const PASTE_BRIDGE_SCRIPT: &str = r##";(() => {
  'use strict';
  const pasteHandler = () => window.webkit?.messageHandlers?.dshGlancePaste;
  if (!pasteHandler() || typeof DataTransfer !== 'function' || typeof ClipboardEvent !== 'function') return;

  let nextRequest = 1;

  const hasFileItem = data => {
    if (!data) return false;
    for (const item of data.items || []) {
      if (item.kind === 'file') return true;
    }
    return false;
  };

  const needsClipboardImage = data => {
    if (!data || hasFileItem(data)) return false;
    const types = [...data.types];
    if (types.length === 0) return true;
    if (data.getData('text/plain') !== '') return false;
    return /<img\b/i.test(data.getData('text/html'));
  };

  window.addEventListener('paste', event => {
    if (event.__dshGlanceSynthetic || !event.isTrusted) return;
    const data = event.clipboardData;
    if (!needsClipboardImage(data)) return;
    event.preventDefault();
    event.stopPropagation();
    pasteHandler().postMessage(nextRequest++);
  }, true);

  const extension = mime => ({ 'image/png': 'png', 'image/jpeg': 'jpg', 'image/webp': 'webp', 'image/gif': 'gif' }[mime] ?? 'png');

  window.__dshGlancePasteDeliver = (request, mime, base64) => {
    if (typeof base64 !== 'string' || base64 === '') return;
    let bytes;
    try {
      const binary = atob(base64);
      bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
    } catch {
      return;
    }
    const type = typeof mime === 'string' && mime !== '' ? mime : 'image/png';
    const file = new File([bytes], `pasted-image.${extension(type)}`, { type });
    const transfer = new DataTransfer();
    transfer.items.add(file);
    const event = new ClipboardEvent('paste', { clipboardData: transfer, bubbles: true, cancelable: true });
    event.__dshGlanceSynthetic = true;
    document.dispatchEvent(event);
  };
})();
"##;

/// 页面脚本向原生侧请求读取剪贴板图片的 script message 名称。
const PASTE_HANDLER: &str = "dshGlancePaste";

/// 调试模式页面 console 桥的 script message 名。
const CONSOLE_HANDLER: &str = "dshGlanceConsole";

/// DSH WebUI 记录「当前会话」的 localStorage 键；它自己的端到端测试也靠预置这个键打开会话。
const CURRENT_SESSION_KEY: &str = "dsh.sessions.current";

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

/// 读取系统剪贴板里的图片并以 PNG 交回页面。WebKitGTK 的 `paste` 事件不把图片剪贴板
/// 交给页面，页面脚本只能请这里代读；读不到图片就什么也不做。
fn deliver_clipboard_image(view: &WebView, request: i32) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let clipboard = display.clipboard();
    let view = view.clone();
    clipboard.read_texture_async(None::<&gio::Cancellable>, move |result| {
        let Ok(Some(texture)) = result else {
            return;
        };
        let bytes = texture.save_to_png_bytes();
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.as_ref());
        let script = paste_delivery_script(request, "image/png", &encoded);
        view.evaluate_javascript(&script, None, None, None::<&gio::Cancellable>, |_| {});
    });
}

/// 跨源 / 非 http(s) 导航的归类结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavigationTarget {
    /// 同源 http(s)：留在应用内的当前 WebView 打开。
    InApp,
    /// 跨源 http(s)：交给系统默认浏览器。
    External,
    /// 新窗口请求但不是 http(s)（`about:blank`、`javascript:` 等）：忽略，不弹窗。
    Ignore,
    /// 同窗口的非 http(s) 或无法解析目标：保持 WebKit 默认处理。
    Other,
}

fn same_origin(first: &Url, second: &Url) -> bool {
    let (Some(first_host), Some(second_host)) = (first.host_str(), second.host_str()) else {
        return false;
    };
    first.scheme().eq_ignore_ascii_case(second.scheme())
        && first_host.eq_ignore_ascii_case(second_host)
        && first.port_or_known_default() == second.port_or_known_default()
}

/// 按 DSH origin、目标 URL 与是否新窗口请求，决定导航去向。
fn classify_navigation(
    dsh_origin: &Url,
    target_uri: &str,
    is_new_window: bool,
) -> NavigationTarget {
    let Ok(target) = Url::parse(target_uri) else {
        return if is_new_window {
            NavigationTarget::Ignore
        } else {
            NavigationTarget::Other
        };
    };
    if !matches!(target.scheme(), "http" | "https") {
        return if is_new_window {
            NavigationTarget::Ignore
        } else {
            NavigationTarget::Other
        };
    }
    if same_origin(dsh_origin, &target) {
        NavigationTarget::InApp
    } else {
        NavigationTarget::External
    }
}

/// 脱敏 URI（去掉 userinfo、query 与 fragment），防止凭据或 OAuth token 写入日志。
pub(super) fn redact_uri_for_log(uri: &str) -> String {
    match Url::parse(uri) {
        Ok(parsed) => match parsed.host_str() {
            Some(host) => match parsed.port() {
                Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
                None => format!("{}://{host}", parsed.scheme()),
            },
            None => format!("{}:<redacted>", parsed.scheme()),
        },
        Err(_) => "<invalid-uri>".to_owned(),
    }
}

/// 日志行截断：页面 console 可能一次打出很大的对象，只保留前 `limit` 个字符并加省略号。
fn truncate_log_line(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(limit).collect();
    cut.push('…');
    cut
}

fn launch_external(view: &WebView, uri: &str) {
    let safe_uri = redact_uri_for_log(uri);
    let context = view.display().app_launch_context();
    // GIO + GDK 启动上下文：Wayland 上由 GDK 从最近一次输入取 xdg-activation token，
    // 浏览器窗口能正常聚焦。GtkUriLauncher 在 niri 上走 portal 后点击链接没有反应。
    let fallback_uri = uri.to_owned();
    gtk4::gio::AppInfo::launch_default_for_uri_async(
        uri,
        Some(&context),
        None::<&gtk4::gio::Cancellable>,
        move |result| match result {
            Ok(()) => log::debug!("handed {safe_uri} to the default browser"),
            Err(error) => {
                log::warn!(
                        "cannot hand {safe_uri} to the default browser ({error}); falling back to xdg-open"
                    );
                spawn_xdg_open(&fallback_uri, &safe_uri);
            }
        },
    );
}

/// GIO 找不到默认处理器时的兜底：`xdg-open` 走桌面环境自己的分派。
fn spawn_xdg_open(uri: &str, safe_uri: &str) {
    match std::process::Command::new("xdg-open")
        .arg(uri)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => log::warn!("cannot run xdg-open for {safe_uri}: {error}"),
    }
}

/// 页面里是否有可用的会话输入框（对话框）：可见且未被模态弹窗或全屏面板遮住。
/// `[data-composer-card]` 是 DSH 输入框（DS Bot 复用同一组件）。
const COMPOSER_PROBE_SCRIPT: &str = r#";(() => {
  const card = document.querySelector('[data-composer-card]');
  if (!(card instanceof Element)) return false;
  const rect = card.getBoundingClientRect();
  if (rect.width < 1 || rect.height < 1) return false;
  const style = getComputedStyle(card);
  if (style.display === 'none' || style.visibility === 'hidden') return false;
  if (document.querySelector('[role="dialog"][aria-modal="true"]') !== null) return false;
  const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + Math.min(rect.height / 2, 24));
  return hit instanceof Node && (hit === card || card.contains(hit));
})();"#;

/// 文件内容经 base64 跨进页面时的体积上限。
/// ponytail: 单文件 32 MiB、总 64 MiB；再大就走主机侧流式附件接口，不再用字符串桥。
const DROP_FILE_LIMIT: u64 = 32 * 1024 * 1024;
const DROP_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;

fn mime_type_for_path(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("md") => "text/markdown",
        Some("json") => "application/json",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// 把任意长度的输入按限额编码进输出；实际读取超过 `limit` 时截回原长并拒绝整件。
fn encode_base64_limited(
    reader: impl std::io::Read,
    limit: u64,
    output: &mut String,
) -> std::io::Result<Option<u64>> {
    let start = output.len();
    let mut encoder = base64::write::EncoderStringWriter::from_consumer(
        &mut *output,
        &base64::engine::general_purpose::STANDARD,
    );
    let read = std::io::copy(&mut reader.take(limit.saturating_add(1)), &mut encoder);
    let output = encoder.into_inner();
    match read {
        Ok(count) if count <= limit => Ok(Some(count)),
        Ok(_) => {
            output.truncate(start);
            Ok(None)
        }
        Err(error) => {
            output.truncate(start);
            Err(error)
        }
    }
}

fn json_string_for_script(value: &str) -> Option<String> {
    serde_json::to_string(value).ok().map(|json| {
        json.replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
    })
}

/// 在后台直接构造最终脚本，避免先得到整批 JSON、再替换转义并拼一次脚本。
fn dropped_files_script(paths: &[PathBuf]) -> Option<String> {
    let mut script = String::from(
        r#";(() => {
  const files = [
"#,
    );
    let mut total = 0u64;
    let mut count = 0usize;
    for path in paths {
        let Ok(metadata) = std::fs::metadata(path) else {
            log::warn!("drop: cannot stat {}", path.display());
            continue;
        };
        if !metadata.is_file() {
            log::debug!("drop: skipped non-file {}", path.display());
            continue;
        }
        let remaining = DROP_TOTAL_LIMIT.saturating_sub(total);
        let limit = remaining.min(DROP_FILE_LIMIT);
        if metadata.len() > limit {
            log::warn!(
                "drop: skipped {} ({} bytes; limit {DROP_FILE_LIMIT}/{DROP_TOTAL_LIMIT})",
                path.display(),
                metadata.len()
            );
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Ok(file) = std::fs::File::open(path) else {
            log::warn!("drop: cannot open {}", path.display());
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            log::warn!("drop: cannot stat {}", path.display());
            continue;
        };
        if !metadata.is_file() || metadata.len() > limit {
            log::warn!("drop: skipped {} (changed while opening)", path.display());
            continue;
        }
        let (Some(name), Some(mime)) = (
            json_string_for_script(name),
            json_string_for_script(mime_type_for_path(path)),
        ) else {
            continue;
        };
        let entry_start = script.len();
        if count > 0 {
            script.push(',');
        }
        script.push_str("{\"name\":");
        script.push_str(&name);
        script.push_str(",\"type\":");
        script.push_str(&mime);
        script.push_str(",\"data\":\"");
        match encode_base64_limited(file, limit, &mut script) {
            Ok(Some(read)) => {
                script.push_str("\"}");
                total += read;
                count += 1;
            }
            Ok(None) => {
                script.truncate(entry_start);
                log::warn!("drop: skipped {} (grew past {limit} bytes)", path.display());
            }
            Err(error) => {
                script.truncate(entry_start);
                log::warn!("drop: cannot read {}: {error}", path.display());
            }
        }
    }
    if count == 0 {
        return None;
    }
    script.push_str(
        r#"];
  if (!Array.isArray(files) || files.length === 0) return false;
  const card = document.querySelector('[data-composer-card]');
  if (!(card instanceof Element)) return false;
  const transfer = new DataTransfer();
  for (const file of files) {
    const binary = atob(file.data);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
    transfer.items.add(new File([bytes], file.name, { type: file.type }));
  }
  const event = new Event('drop', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: transfer });
  card.dispatchEvent(event);
  return true;
})();"#,
    );
    Some(script)
}

/// WebKitGTK 把外部文件拖放只暴露成 `text/uri-list`（`dataTransfer.files` 为空，`getData` 也读不到），
/// DSH 前端的附件拖放只认 `Files` 类型与 `File` 对象，所以浏览器里可用的“拖文件进会话”在这里完全不触发。
/// 在 GTK 捕获阶段接管文件拖放：有会话输入框就读取文件并合成 drop 交回页面（附加给当前会话的 agent）；
/// 没有输入框就不做任何事。GTK 原生文件拖拽和只提供 `text/uri-list` 的来源都走同一入口。
fn watch_file_drops(view: &WebView) {
    let formats = gdk::ContentFormatsBuilder::new()
        .add_type(gdk::FileList::static_type())
        .add_mime_type("text/uri-list")
        .build();
    let target = gtk4::DropTargetAsync::new(Some(formats), gdk::DragAction::COPY);
    target.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let weak = view.downgrade();
    target.connect_drop(move |_, drop, _, _| {
        let Some(view) = weak.upgrade() else {
            return false;
        };
        let drop = drop.clone();
        let delivery_view = view.clone();
        let read_drop = drop.clone();
        let mimes = ["text/uri-list"];
        drop.read_async(
            &mimes,
            glib::Priority::DEFAULT,
            None::<&gtk4::gio::Cancellable>,
            move |result| {
                let Ok((stream, _mime)) = result else {
                    log::warn!("drop: cannot read text/uri-list");
                    read_drop.finish(gdk::DragAction::COPY);
                    return;
                };
                let finished_drop = read_drop.clone();
                stream.read_bytes_async(
                    64 * 1024,
                    glib::Priority::DEFAULT,
                    None::<&gtk4::gio::Cancellable>,
                    move |bytes| {
                        finished_drop.finish(gdk::DragAction::COPY);
                        let Ok(bytes) = bytes else {
                            log::warn!("drop: cannot read the dropped URI list");
                            return;
                        };
                        let Ok(raw) = std::str::from_utf8(bytes.as_ref()) else {
                            log::warn!("drop: ignored non-UTF-8 URI list");
                            return;
                        };
                        let paths = parse_dropped_uri_list(raw);
                        if paths.is_empty() {
                            log::debug!("drop ignored: no local files in the URI list");
                            return;
                        }
                        deliver_dropped_files(&delivery_view, paths);
                    },
                );
            },
        );
        true
    });
    view.add_controller(target);
}

/// 解析拖放提供的 `text/uri-list`：只取本地 `file://` URI，解码百分号转义。
fn parse_dropped_uri_list(raw: &str) -> Vec<PathBuf> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(decode_file_uri)
        .collect()
}

fn decode_file_uri(line: &str) -> Option<PathBuf> {
    let rest = line.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let src = path_part.as_bytes();
    let mut bytes = Vec::with_capacity(src.len());
    let mut index = 0;
    while index < src.len() {
        if src[index] == b'%' && index + 2 < src.len() {
            let hi = (src[index + 1] as char).to_digit(16);
            let lo = (src[index + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                bytes.push((hi * 16 + lo) as u8);
                index += 3;
                continue;
            }
        }
        bytes.push(src[index]);
        index += 1;
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

fn deliver_dropped_files(view: &WebView, paths: Vec<PathBuf>) {
    let callback_view = view.downgrade();
    view.evaluate_javascript(
        COMPOSER_PROBE_SCRIPT,
        None,
        None,
        None::<&gtk4::gio::Cancellable>,
        move |result| {
            let has_composer =
                matches!(&result, Ok(value) if value.is_boolean() && value.to_boolean());
            if !has_composer {
                log::debug!("drop ignored: no visible session composer");
                return;
            }
            let (sender, receiver) = async_channel::bounded::<Option<String>>(1);
            if let Err(error) = std::thread::Builder::new()
                .name("dsh-glance-drop-encode".to_owned())
                .spawn(move || {
                    let _ = sender.send_blocking(dropped_files_script(&paths));
                })
            {
                log::warn!("cannot start dropped-file encoding: {error}");
                return;
            }
            let view = callback_view.clone();
            glib::MainContext::default().spawn_local(async move {
                let Ok(Some(script)) = receiver.recv().await else {
                    return;
                };
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.evaluate_javascript(
                    &script,
                    None,
                    None,
                    None::<&gtk4::gio::Cancellable>,
                    |result| {
                        if let Err(error) = result {
                            log::warn!("cannot deliver dropped files to the page: {error}");
                        }
                    },
                );
            });
        },
    );
}

unsafe extern "C" fn create_destroy_notify(
    user_data: glib::ffi::gpointer,
    _closure: *mut glib::gobject_ffi::GClosure,
) {
    if !user_data.is_null() {
        // SAFETY: user_data 由 watch_navigation 经 Box::into_raw 分配，仅在信号断开/对象销毁时释放一次。
        unsafe {
            drop(Box::from_raw(user_data.cast::<Rc<RefCell<Option<Url>>>>()));
        }
    }
}

extern "C" fn create_trampoline(
    web_view: *mut webkit6::ffi::WebKitWebView,
    navigation_action: *mut webkit6::ffi::WebKitNavigationAction,
    user_data: glib::ffi::gpointer,
) -> *mut gtk4::ffi::GtkWidget {
    // SAFETY: WebKit 只在信号回调期间传入有效指针；user_data 来自 `watch_navigation` 的 Box::into_raw。
    unsafe {
        let origin = Rc::clone(&*(user_data as *const Rc<RefCell<Option<Url>>>));
        let view = from_glib_borrow::<_, WebView>(web_view);
        let action: webkit6::NavigationAction = from_glib_none(navigation_action);
        let clicked =
            action.is_user_gesture() || action.navigation_type() == NavigationType::LinkClicked;
        let uri = action
            .request()
            .and_then(|request| request.uri())
            .map(|uri| uri.to_string());
        if let Some(uri) = uri {
            let target = match origin.borrow().as_ref() {
                Some(origin) => classify_navigation(origin, &uri, true),
                None => NavigationTarget::Ignore,
            };
            match target {
                NavigationTarget::InApp => view.load_uri(&uri),
                NavigationTarget::External if clicked => launch_external(&view, &uri),
                NavigationTarget::External | NavigationTarget::Ignore | NavigationTarget::Other => {
                }
            }
        }
    }
    std::ptr::null_mut()
}

fn watch_navigation(view: &WebView, origin: &Rc<RefCell<Option<Url>>>) {
    let policy_origin = Rc::clone(origin);
    view.connect_decide_policy(move |view, decision, decision_type| {
        if !matches!(
            decision_type,
            PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction
        ) {
            return false;
        }
        let Some(navigation) = decision.downcast_ref::<NavigationPolicyDecision>() else {
            return false;
        };
        let Some(action) = navigation.navigation_action() else {
            return false;
        };
        let is_new_window = decision_type == PolicyDecisionType::NewWindowAction;
        let clicked =
            action.is_user_gesture() || action.navigation_type() == NavigationType::LinkClicked;
        let Some(uri) = action
            .request()
            .and_then(|request| request.uri())
            .map(|uri| uri.to_string())
        else {
            return false;
        };
        let origin = policy_origin.borrow();
        let Some(origin) = origin.as_ref() else {
            return false;
        };
        log::debug!(
            "navigation policy: uri={} new_window={is_new_window} clicked={clicked}",
            redact_uri_for_log(&uri)
        );
        if classify_navigation(origin, &uri, is_new_window) == NavigationTarget::External {
            // 仅用户主动点击才唤起系统浏览器；脚本程序化跨源跳转一律拦截，避免接管可信壳层。
            if clicked {
                launch_external(view, &uri);
            } else {
                log::warn!(
                    "blocked non-gesture cross-origin navigation to {}",
                    redact_uri_for_log(&uri)
                );
            }
            decision.ignore();
            true
        } else {
            false
        }
    });

    // webkit6 的生成绑定把 `create` 返回值标成非空 `gtk::Widget`，无法表达 NULL
    // （不创建新窗口）；用 g_signal_connect_data 挂原始信号并绑定 destroy_notify，避免泄漏。
    let create_origin = Rc::clone(origin);
    // SAFETY: receiver 是当前存活的 WebView GObject；回调签名与 WebKitWebView::create 一致；
    // 闭包数据是 Box<Rc<...>>，由 create_destroy_notify 在 view 销毁或断开信号时精确释放一次。
    unsafe {
        let callback: glib::gobject_ffi::GCallback = Some(std::mem::transmute::<
            *const (),
            unsafe extern "C" fn(),
        >(create_trampoline as *const ()));
        let _ = glib::gobject_ffi::g_signal_connect_data(
            view.as_ptr().cast(),
            c"create".as_ptr(),
            callback,
            Box::into_raw(Box::new(create_origin)).cast(),
            Some(create_destroy_notify),
            0,
        );
    }
}

fn download_directory() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Downloads)
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(glib::home_dir)
}

fn sanitize_download_name(suggested: &str) -> String {
    let name = suggested
        .rsplit(['/', '\\'])
        .next()
        .map(str::trim)
        .unwrap_or("");
    let cleaned: String = name.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim_start_matches('.');
    if trimmed.is_empty() || cleaned == "." || cleaned == ".." {
        "download".to_owned()
    } else {
        cleaned
    }
}

/// 建议文件名只取基名并防目录穿越；使用 `symlink_metadata` 识别悬空符号链接，重名时追加 `(1)`。
fn unique_download_path(dir: &Path, suggested: &str) -> PathBuf {
    let occupied = |path: &Path| path.symlink_metadata().is_ok();
    let name = sanitize_download_name(suggested);
    let candidate = dir.join(&name);
    if !occupied(&candidate) {
        return candidate;
    }
    let (stem, extension) = match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name.as_str(), ""),
    };
    let mut suffix = 1u32;
    loop {
        let candidate = dir.join(format!("{stem} ({suffix}){extension}"));
        if !occupied(&candidate) {
            return candidate;
        }
        suffix += 1;
    }
}
/// 一个透明 WebView、它独占的进程池（`WebContext`）和它的临时网络会话。会话凭据只保存在
/// dsh-glance 自己的 session 文件里，WebKit 不往磁盘落任何数据。
pub struct Shell {
    pub view: WebView,
    _context: WebContext,
    session: NetworkSession,
    content: UserContentManager,
    transparent_sheet: RefCell<Option<UserStyleSheet>>,
    shell_marker_script: RefCell<UserScript>,
    origin: Rc<RefCell<Option<Url>>>,
    /// 每个 load-failed 都紧跟一次 Finished，包括取消和下载分流。
    skip_finished: Cell<bool>,
}

impl Shell {
    /// 创建后尚未导航：先用 [`Self::load`] 装入 cookie。
    pub fn new(config: &MainWindowConfig) -> Self {
        let content = UserContentManager::new();
        let debug = crate::debug::flags();
        // 调试模式的页面诊断桥：先于其他脚本注入，才能连页面启动阶段的 console/error 一起接住。
        if debug.console {
            content.register_script_message_handler(CONSOLE_HANDLER, None);
            content.add_script(&UserScript::new(
                PAGE_CONSOLE_SCRIPT,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            ));
            content.connect_script_message_received(Some(CONSOLE_HANDLER), |_, value| {
                if !value.is_string() {
                    return;
                }
                let raw = value.to_str();
                let Ok(payload) = serde_json::from_str::<serde_json::Value>(raw.as_str()) else {
                    return;
                };
                let level = payload
                    .get("level")
                    .and_then(|value| value.as_str())
                    .unwrap_or("log");
                let text = payload
                    .get("text")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                log::info!("page console [{level}] {}", truncate_log_line(text, 2000));
            });
        }
        // 兼容样式、菜单定位脚本与透明样式互相独立：前两者不随 `inject_transparent_css` 开关。
        content.add_style_sheet(&UserStyleSheet::new(
            WEBKIT_COMPAT_CSS,
            UserContentInjectedFrames::AllFrames,
            UserStyleLevel::User,
            &[],
            &[],
        ));
        // 要在 DSH 挂出第一个菜单之前就位，所以从文档开始加载时注入。
        content.add_script(&UserScript::new(
            WEBKIT_MENU_SCRIPT,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        // WebKitGTK 的 paste 事件不把图片剪贴板交给页面，由脚本问原生侧要图片再合成 paste。
        content.register_script_message_handler(PASTE_HANDLER, None);
        content.add_script(&UserScript::new(
            PASTE_BRIDGE_SCRIPT,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        // 壳层握手：文档开始时先于页面脚本声明原生壳层，供 DSH 官方插件接管性能优化。
        let shell_marker_script = UserScript::new(
            &shell_marker_script(config.opacity, config.inject_transparent_css),
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        );
        content.add_script(&shell_marker_script);
        let transparent_sheet = if config.inject_transparent_css {
            let sheet = UserStyleSheet::new(
                &transparent_css(config.opacity),
                UserContentInjectedFrames::AllFrames,
                UserStyleLevel::User,
                &[],
                &[],
            );
            content.add_style_sheet(&sheet);
            Some(sheet)
        } else {
            None
        };
        // 每个窗口实例独占一个 WebContext，也就是独占一个进程池：默认 WebContext 的池活到
        // 进程结束，网络进程会一直留着；独占的池随 Shell 一起销毁，页面进程和网络进程才都会退出。
        let context = WebContext::new();
        let session = NetworkSession::new_ephemeral();
        session.connect_download_started(|_, download| {
            download.connect_decide_destination(|download, suggested_filename| {
                let dir = download_directory();
                if let Err(error) = std::fs::create_dir_all(&dir) {
                    log::warn!(
                        "cannot create download directory {}: {error}",
                        dir.display()
                    );
                    return false;
                }
                let path = unique_download_path(&dir, suggested_filename);
                download.set_destination(path.to_string_lossy().as_ref());
                log::info!("download: saving to {}", path.display());
                true
            });
        });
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
            settings.set_hardware_acceleration_policy(webkit6::HardwareAccelerationPolicy::Always);
            settings.set_enable_smooth_scrolling(true);
            settings.set_enable_webgl(true);
            settings.set_enable_back_forward_navigation_gestures(true);
            settings.set_enable_developer_extras(debug.eval || debug.console);
        }
        let origin = Rc::new(RefCell::new(None));
        watch_navigation(&view, &origin);
        watch_file_drops(&view);
        // 闭包挂在 `content` 上、而 `content` 又是 `view` 的 UserContentManager：强捕获 view
        // 就是引用环，撤下页面后 WebView 与它的 WebKitWebProcess 永远释放不掉。只留弱引用。
        content.connect_script_message_received(Some(PASTE_HANDLER), {
            let view = view.downgrade();
            move |_, value| {
                if !value.is_number() {
                    return;
                }
                let Some(view) = view.upgrade() else {
                    return;
                };
                deliver_clipboard_image(&view, value.to_int32());
            }
        });
        Self {
            view,
            _context: context,
            session,
            content,
            transparent_sheet: RefCell::new(transparent_sheet),
            shell_marker_script: RefCell::new(shell_marker_script),
            origin,
            skip_finished: Cell::new(false),
        }
    }

    /// 热替换透明样式表；兼容样式表与脚本保持不动。
    pub(super) fn update_transparent_css(&self, opacity: f64) {
        let sheet = UserStyleSheet::new(
            &transparent_css(opacity),
            UserContentInjectedFrames::AllFrames,
            UserStyleLevel::User,
            &[],
            &[],
        );
        let mut current = self.transparent_sheet.borrow_mut();
        if let Some(previous) = current.as_ref() {
            self.content.remove_style_sheet(previous);
        }
        self.content.add_style_sheet(&sheet);
        *current = Some(sheet);
    }

    /// 关闭透明样式注入（热重载切回 `inject_transparent_css = false` 时）。
    pub(super) fn clear_transparent_css(&self) {
        let mut current = self.transparent_sheet.borrow_mut();
        if let Some(previous) = current.take() {
            self.content.remove_style_sheet(&previous);
        }
    }

    /// 配置热重载时同步更新文档开始脚本与当前页面里的壳层握手变量（透明度 / 透明开关）。
    pub(super) fn update_shell_marker(&self, opacity: f64, transparent: bool) {
        let script_source = shell_marker_script(opacity, transparent);
        let next = UserScript::new(
            &script_source,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        );
        {
            let mut current = self.shell_marker_script.borrow_mut();
            self.content.remove_script(&current);
            self.content.add_script(&next);
            *current = next;
        }
        self.view.evaluate_javascript(
            &script_source,
            None,
            None,
            None::<&gtk4::gio::Cancellable>,
            |_| {},
        );
    }

    pub(super) fn take_failed_load(&self) -> bool {
        self.skip_finished.take()
    }

    pub(super) fn mark_failed(&self) {
        self.skip_finished.set(true);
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
        *self.origin.borrow_mut() = Some(base.clone());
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

/// 把字符串转义成安全的 JS 字符串字面量（永不 panic，替代 `.expect`）。
fn js_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// DSH WebUI 没有会话 URL（服务端只渲染根路径这一份 SPA）。dsh-glance 插件扩展了上游
/// `dsh://` 协议：`dsh://session/<id>` 打开对应会话；同时把旧的直接入口
/// `window.__dshGlanceOpenSession` 保留为回退。两者都不可用时退回旧版 `dsh.sessions.current`
/// 存储再重新加载（只影响接下来的一次加载）。
pub fn open_session_script(session_id: &str) -> String {
    let encoded = js_string_literal(session_id);
    format!(
        "(() => {{ const id = {encoded}; const url = \"dsh://session/\" + encodeURIComponent(id); \
         const openUrl = window.__dshGlanceOpenUrl; \
         if (typeof openUrl === 'function') {{ try {{ if (openUrl(url) !== false) return; }} catch {{}} }} \
         const open = window.__dshGlanceOpenSession; \
         if (typeof open === 'function') {{ try {{ open(id); return; }} catch {{}} }} \
         localStorage.setItem({CURRENT_SESSION_KEY:?}, JSON.stringify({{ sessionId: id }})); \
         location.reload(); }})();"
    )
}

/// 把剪贴板图片交给页面脚本：mime 与 base64 都经转义，不会拼进可执行片段。
fn paste_delivery_script(request: i32, mime: &str, encoded: &str) -> String {
    let mime = js_string_literal(mime);
    let encoded = js_string_literal(encoded);
    format!("window.__dshGlancePasteDeliver?.({request}, {mime}, {encoded});")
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
    fn the_script_prefers_the_dsh_url_extension_and_falls_back_to_reload() {
        let script = open_session_script("session-8226b108");
        assert!(script.contains("window.__dshGlanceOpenUrl"));
        assert!(script.contains(r#"const url = "dsh://session/" + encodeURIComponent(id);"#));
        assert!(script.contains("window.__dshGlanceOpenSession"));
        assert!(script.contains(
            r#"localStorage.setItem("dsh.sessions.current", JSON.stringify({ sessionId: id }));"#
        ));
    }

    /// 会话 id 来自命令行，任何本机进程都能传；它在脚本里只能是一个字符串值。
    #[test]
    fn a_hostile_session_id_stays_a_string_literal() {
        let hostile = r#"x" }); alert(1); localStorage.setItem("dsh.sessions.current", "{}); "//"#;
        let script = open_session_script(hostile);
        let rest = script
            .strip_prefix("(() => { const id = ")
            .expect("the script starts with the id binding");
        let (literal, tail) = rest
            .split_once("; const url = ")
            .expect("the id binding is followed by the url builder");
        // 那一段是一个 JSON 字符串字面量，而且解码回来就是原样输入：没有任何字符被当成脚本。
        assert_eq!(literal, serde_json::to_string(hostile).unwrap());
        assert_eq!(serde_json::from_str::<String>(literal).unwrap(), hostile);
        assert!(tail.contains("encodeURIComponent(id)"));
        assert!(tail.contains("window.__dshGlanceOpenUrl"));
        assert!(tail.contains("window.__dshGlanceOpenSession"));
        assert!(tail.contains(
            "localStorage.setItem(\"dsh.sessions.current\", JSON.stringify({ sessionId: id }));"
        ));
    }

    /// 用户样式表是盖在 DSH 自己的样式之上的：每条声明都必须 `!important`，
    /// 否则带哈希的作者类名优先级更高，页面还是不透明。
    #[test]
    fn the_transparent_style_sheet_outweighs_the_page_on_every_declaration() {
        let sheet = super::transparent_css(0.9);
        let declarations: Vec<&str> = sheet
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

    /// 透明外壳下粘性页头不能保留实色底：插件管理器页头、展开的思考行与
    /// dsh-market 的吸顶条（走 --dshm-sticky-bg / --dshm-stuck-bg 契约）。
    #[test]
    fn the_transparent_sheet_clears_sticky_header_backgrounds() {
        let sheet = super::transparent_css(0.9);
        assert!(sheet.contains("[data-plugin-bar],"));
        assert!(sheet.contains(r#"[data-variant="think"][data-expanded] [data-disclosure-header]"#));
        assert!(sheet.contains("--dshm-sticky-bg: transparent !important;"));
        assert!(sheet.contains("var(--base00, #151517))) 56%, transparent) !important;"));
        assert!(sheet.contains("var(--base00, #ffffff))) 86%, transparent) !important;"));
    }

    /// 壳层握手脚本固定声明 shell 标记、透明度/透明开关对象与背景透明度变量。
    #[test]
    fn the_shell_marker_script_announces_opacity_and_transparency() {
        let script = super::shell_marker_script(0.75, true);
        for needle in [
            "document.documentElement.dataset.dshGlanceShell='1'",
            "window.__dshGlanceShell={opacity:0.75,transparent:true}",
            "document.documentElement.style.setProperty('--dsh-glance-bg-alpha','0.75')",
        ] {
            assert!(script.contains(needle), "{needle}: {script}");
        }
        assert!(super::shell_marker_script(0.9, false).contains("opacity:0.9,transparent:false"));
    }

    /// 亮色主题的底色明显比暗色厚：深色文字直接压在壁纸上读不了；
    /// 主画布（框架）用 bg-base，侧栏列叠一层 sidebar-fill 半透明层，亮/暗分别比主画布
    /// 高出 8% / 14% 净不透明度，保留侧栏与主会话的层级对比。
    #[test]
    fn the_sidebar_layer_keeps_contrast_over_the_main_canvas() {
        let sheet = super::transparent_css(0.9);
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
            light.contains(
                "var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #ffffff))) 86%, transparent"
            ),
            "{light}"
        );
        assert!(
            dark.contains(
                "var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #151517))) 56%, transparent"
            ),
            "{dark}"
        );
        assert!(sheet.contains(
            "div[class$=\"_sidebarCol\"] {\n  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--dsw-alias-bg-base, var(--base01, #f9fafb))) 59%, transparent) !important;\n}"
        ));
        assert!(sheet.contains(
            "body[data-ds-dark-theme] div[class$=\"_sidebarCol\"] {\n  background-color: color-mix(in srgb, var(--dsw-specific-sidebar-fill, var(--dsw-alias-bg-base, var(--base01, #1b1b1c))) 32%, transparent) !important;\n}"
        ));
        // 两层叠加后的净不透明度高于主画布且不会变成实心：亮 94.4%、暗 70.1%。
        for (base, layer) in [(0.86_f64, 0.59_f64), (0.56_f64, 0.32_f64)] {
            let net = 1.0 - (1.0 - base) * (1.0 - layer);
            assert!(
                net > base + 0.05 && net < 0.99,
                "sidebar net opacity {net} must sit above main base {base} and below solid"
            );
        }
    }

    /// 透明样式表随配置的透明度动态换算，默认亮色 86% / 暗色 56%，极端值夹在可读范围内。
    #[test]
    fn the_transparent_sheet_follows_opacity_and_clamps_to_readable_bounds() {
        let default = super::transparent_css(0.9);
        assert!(default.contains("var(--base00, #ffffff))) 86%, transparent"));
        assert!(default.contains("var(--base00, #151517))) 56%, transparent"));
        assert!(default.contains("var(--base01, #f9fafb))) 59%, transparent"));
        assert!(default.contains("var(--base01, #1b1b1c))) 32%, transparent"));
        let transparent = super::transparent_css(0.0);
        assert!(
            transparent.contains("var(--base00, #ffffff))) 35%, transparent"),
            "{transparent}"
        );
        assert!(
            transparent.contains("var(--base00, #151517))) 25%, transparent"),
            "{transparent}"
        );
        assert!(
            transparent.contains("var(--base01, #f9fafb))) 12%, transparent"),
            "{transparent}"
        );
        assert!(
            transparent.contains("var(--base01, #1b1b1c))) 19%, transparent"),
            "{transparent}"
        );
        let opaque = super::transparent_css(2.0);
        assert!(
            opaque.contains("var(--base00, #ffffff))) 98%, transparent"),
            "{opaque}"
        );
        assert!(
            opaque.contains("var(--base00, #151517))) 92%, transparent"),
            "{opaque}"
        );
        assert!(
            opaque.contains("var(--base01, #f9fafb))) 100%, transparent"),
            "{opaque}"
        );
        assert!(
            opaque.contains("var(--base01, #1b1b1c))) 100%, transparent"),
            "{opaque}"
        );
    }

    /// 全页设置浮层铺满主窗：隐藏底层框架却保活状态，遮罩透明，面板复用同款半透明主题底色且重置定位偏移。
    #[test]
    fn the_fullpanel_overlay_reuses_the_translucent_shell_backdrop() {
        let sheet = super::transparent_css(0.9);
        assert!(sheet.contains(r#"html[data-dsh-glance-fullpanel="1"] div[class$="_frame"],"#));
        assert!(sheet.contains(
            r#"html[data-dsh-glance-fullpanel="1"] body > :not([data-dsh-glance-fullpanel-host="1"])"#
        ));
        assert!(sheet.contains("visibility: hidden !important;"));
        assert!(sheet.contains("opacity: 0 !important;"));
        assert!(sheet.contains("content-visibility: hidden !important;"));
        assert!(sheet.contains(r#"[data-dsh-glance-fullpanel-host="1"] {"#));
        assert!(sheet.contains("padding: 0 !important;"));
        assert!(sheet.contains(r#"[data-dsh-glance-fullpanel-host="1"] > [class$="_mask"] {"#));
        assert!(sheet.contains("background: transparent !important;"));
        assert!(sheet.contains(r#"[data-dsh-glance-fullpanel-host="1"] > [class$="_panel"],"#));
        assert!(sheet.contains(r#"[data-shortcut-modal="settings"][class$="_panel"] {"#));
        assert!(
            !sheet.contains(".bt-settings"),
            "DS Bot 设置适配在 bot-glance-dsh-plugin，核心样式不得再写 DS Bot 选择器"
        );
        assert!(
            !sheet.contains(".bt-intent"),
            "DS Bot 设置意图对话框不应被宿主全屏适配命中"
        );
        for needle in [
            "box-sizing: border-box !important;",
            "margin: 0 !important;",
            "top: 0 !important;",
            "right: 0 !important;",
            "bottom: 0 !important;",
            "left: 0 !important;",
            "transform: none !important;",
            "width: 100% !important;",
            "max-width: 100% !important;",
            "height: 100% !important;",
            "border-radius: 0 !important;",
            "box-shadow: none !important;",
            "var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #ffffff))) 86%, transparent",
            "var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--base00, #151517))) 56%, transparent",
        ] {
            assert!(
                sheet.contains(needle),
                "missing fullpanel rule: {needle}\n{sheet}"
            );
        }
        for property in ["z-index", "overflow", "position"] {
            assert!(
                !sheet.contains(property),
                "fullpanel style must not use {property}"
            );
        }
    }

    /// 只允许应用框架、侧栏列与全屏设置页带底色，且整张透明样式表严禁出现任何 `:has(` 选择器。
    #[test]
    fn only_the_window_shell_containers_get_a_tint() {
        let sheet = super::transparent_css(0.9);
        assert!(
            !sheet.contains(":has("),
            "transparent_css must not contain any :has() selector:\n{sheet}"
        );
        for block in sheet.split('}') {
            if !block.contains("color-mix(") {
                continue;
            }
            let selector = block.split('{').next().unwrap_or("");
            let frame = selector.contains(r#"div[class$="_frame"]"#);
            let panel = selector.contains(r#"data-dsh-glance-fullpanel-host="1""#)
                && selector.contains(r#"[class$="_panel"]"#);
            let sidebar = selector.contains(r#"div[class$="_sidebarCol"]"#);
            let market_sticky = matches!(selector.trim(), "body" | "body[data-ds-dark-theme]")
                && block.contains("--dshm-stuck-bg");
            assert!(
                frame || panel || sidebar || market_sticky,
                "unexpected tinted block: {block}"
            );
            assert!(
                block.contains("--dsw-specific-sidebar-fill")
                    && block.contains("--dsw-alias-bg-base"),
                "the shell and sidebar layers carry both theme fill tokens: {block}"
            );
        }
    }

    /// DSH 0.4 的会话视图也带 `_frame` 后缀；外壳底色选择器必须限定在应用根槽位，
    /// 否则聊天气泡所在的内层 frame 会被再次涂上 86% 底色，聊天区重新变成实心。
    #[test]
    fn the_frame_tint_only_targets_the_app_shell() {
        let sheet = super::transparent_css(0.9);
        assert!(sheet.contains(
            "body > div[class$=\"_frame\"],\nbody > #root > div[class$=\"_frame\"],\n[data-slot=\"root\"] > div[class$=\"_frame\"] {"
        ));
        assert!(
            !sheet.contains("\ndiv[class$=\"_frame\"] {"),
            "不得泛选所有 _frame，会话内的 frame 会被误染：\n{sheet}"
        );
    }

    /// 透明底色以 base16 变量为 fallback 末端（U1 主题注入）；选择器仍只匹配属性/后缀，
    /// 不引入全局 `*`、不改 z-index / overflow / position，避免影响 DSH 弹层定位。
    #[test]
    fn the_transparent_sheet_uses_base16_fallback_without_global_overrides() {
        let sheet = super::transparent_css(0.9);
        assert!(sheet.contains("var(--base01, #f9fafb)"));
        assert!(sheet.contains("var(--base01, #1b1b1c)"));
        assert!(
            !sheet.contains("bt-"),
            "核心透明样式不得包含 DS Bot 的 bt- 适配选择器：\n{sheet}"
        );
        // 外部链接失败日志脱敏：去掉 userinfo、query token 与 fragment。
        assert_eq!(
            super::redact_uri_for_log("https://user:pass@example.com:8443/cb?token=secret#frag"),
            "https://example.com:8443"
        );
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

    /// DSH 0.4.0 把会话根包进 `data-slot="main.conversation"` 的槽位包装层，旧的
    /// `_centerCol` / `_mainPanel` 直接子选择器在 0.4.0-alpha.1 上不再命中；保留旧选择器的
    /// 同时按 slot 标记再补一条，只清会话根，不按 `_root` 后缀做整树贪心匹配。
    #[test]
    fn the_transparent_sheet_clears_the_slot_wrapped_dsh_0_4_conversation_root() {
        let sheet = super::transparent_css(0.9);
        assert!(
            sheet.contains(r#"[data-slot="main.conversation"] > div[class$="_root"],"#),
            "missing the DSH 0.4 conversation root rule:\n{sheet}"
        );
        for legacy in [
            r#"div[class$="_centerCol"] > div[class$="_root"],"#,
            r#"div[class$="_centerCol"] div[class$="_mainPanel"] > div[class$="_root"],"#,
        ] {
            assert!(sheet.contains(legacy), "legacy selector dropped: {legacy}");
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
        assert!(sheet.contains(":root, body {"));
        assert!(sheet.contains("--dsw-menu-backdrop-filter: none !important;"));
        assert!(sheet.contains("--dsw-mask-blur: none !important;"));
        assert!(sheet.contains("\nbody {\n  text-autospace: no-autospace !important;\n}"));
        assert!(!sheet.contains("body *"));
        assert!(sheet.contains("content-visibility: hidden !important;"));
        assert!(!sheet.contains(".bt-"));
    }

    /// 菜单定位脚本只认 DSH 的 data-* 约定，不写死带哈希的类名；定位仍写成 anchor()，
    /// 这样滚动时内核会继续让浮层跟着锚点，脚本不必自己追滚动。
    #[test]
    fn the_webkit_menu_script_repositions_portaled_menus_by_data_attributes() {
        let script = super::WEBKIT_MENU_SCRIPT;
        for needle in [
            "const MENU = '[data-menu-material]';",
            "calc(anchor(bottom) + ${gap}px)",
            "calc(anchor(top) + ${gap}px)",
            "'position-try-fallbacks', 'none', 'important'",
            "'align-self', 'auto', 'important'",
            "popup.getAttribute('data-anchor-side')",
        ] {
            assert!(script.contains(needle), "{needle}");
        }
        assert_eq!(
            script.matches("new ResizeObserver(").count(),
            1,
            "共用一个尺寸观察器"
        );
        assert!(script.contains("new WeakMap()"));
        assert!(script.contains("if (managed.size === 0) return;"));
        assert!(script.contains("resizeObserver.unobserve(popup);"));
        assert!(script.contains("data-dsh-glance-fullpanel"));
        assert!(script.contains("data-dsh-glance-fullpanel-host"));
        assert!(!script.contains(".bt-settings"));
        assert!(script.contains("[data-shortcut-modal='settings'][class$='_panel']"));
        assert!(script.contains("[class$=\"_panel\"]"));
        assert!(script.contains("[class$=\"_nav\"]"));
        // CSS Modules 的类名形如「哈希_原名」，带下划线前缀的类名一段都不能出现。
        assert!(!script.contains("_portal"), "不得依赖带哈希的类名");
        assert!(!script.contains("_list"), "不得依赖带哈希的类名");
    }

    /// DSH 0.4 的模型选择浮层（`[data-model-menu]`）用 `position-area` + `@position-try`
    /// 定位，没有 `data-anchor-side`，触发器的 `anchor-name` 还写在样式表里而不是内联样式上。
    /// 脚本必须也接管它：关掉 `position-area`、回退链与自对齐，按锚点写 inset，并补上按
    /// 计算值查找锚点。
    #[test]
    fn the_webkit_menu_script_takes_over_position_area_menus() {
        let script = super::WEBKIT_MENU_SCRIPT;
        for needle in [
            "positionAreaOf(popup)",
            "positionArea",
            "span-left",
            "'position-area', 'none', 'important'",
            "'justify-self', 'auto', 'important'",
            "'right', 'anchor(right)'",
            "'left', 'anchor(left)'",
            "computed.anchorName",
            "button, a, input, textarea, select, [role=\"button\"], [style*=\"--dsh-model-anchor\"]",
        ] {
            assert!(script.contains(needle), "{needle}");
        }
    }

    /// WebKitGTK 2.50.3 在 aria-activedescendant 变化时发出 AT-SPI 信号会解引用空对象崩溃；
    /// 脚本必须在 React 挂载前拦下该属性的写入（模型菜单的搜索框会随悬停高亮改写它）。
    #[test]
    fn the_webkit_menu_script_blocks_active_descendant_writes() {
        let script = super::WEBKIT_MENU_SCRIPT;
        assert!(script.contains("'aria-activedescendant'"));
        assert!(script.contains("Element.prototype.setAttribute = guardedSetAttribute"));
        assert!(script.contains("__dshGlanceAriaGuard"));
    }

    /// 调试模式的页面诊断桥只在调试模式注入：它把 console 与未捕获错误转给原生，
    /// 并在页面里声明 `__dshGlanceDebug` 供菜单脚本输出 trace。
    #[test]
    fn the_page_console_script_bridges_console_and_errors_for_debug_mode() {
        let script = super::PAGE_CONSOLE_SCRIPT;
        for needle in [
            "window.__dshGlanceDebug = true",
            "window.webkit?.messageHandlers?.dshGlanceConsole",
            "console[level] = function",
            "window.addEventListener('error'",
            "unhandledrejection",
            "handler.postMessage(JSON.stringify",
            "for (const type of ['pointerdown', 'click'])",
            "describeTarget(event.target)",
        ] {
            assert!(script.contains(needle), "{needle}");
        }
        let menu = super::WEBKIT_MENU_SCRIPT;
        assert!(menu.contains("window.__dshGlanceDebug"));
        assert!(menu.contains("trace('adopt'"));
        assert!(menu.contains("trace('placed'"));
    }

    /// 粘贴桥脚本只在页面自己拿不到图片文件时接管，合成 paste 必须带 DataTransfer
    /// 里的图片文件，并标记事件避免再次触发原生读取。
    #[test]
    fn the_paste_bridge_script_hands_webkit_image_pastes_to_the_page() {
        let script = super::PASTE_BRIDGE_SCRIPT;
        for needle in [
            "dshGlancePaste",
            "window.addEventListener('paste'",
            "event.__dshGlanceSynthetic",
            "new DataTransfer()",
            "new ClipboardEvent('paste'",
            "document.dispatchEvent(event)",
        ] {
            assert!(script.contains(needle), "{needle}");
        }
        assert!(!script.contains("_portal"), "不得依赖带哈希的类名");
        assert!(!script.contains("_list"), "不得依赖带哈希的类名");
    }

    /// 交付脚本只传数据；mime 与 base64 经 JSON 编码，不能破坏函数调用。
    #[test]
    fn the_paste_delivery_script_quotes_its_payload() {
        let script = super::paste_delivery_script(7, "image/png", "A\"B");
        assert_eq!(
            script,
            r#"window.__dshGlancePasteDeliver?.(7, "image/png", "A\"B");"#
        );
    }

    #[test]
    fn the_dropped_files_script_embeds_json_and_builds_a_synthetic_drop() {
        use super::dropped_files_script;
        use base64::Engine as _;
        let directory =
            std::env::temp_dir().join(format!("dsh-glance-drop-encode-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("a\u{2028}b.png");
        std::fs::write(&path, b"hello").expect("fixture file");
        let script = dropped_files_script(std::slice::from_ref(&path)).expect("script");
        assert!(script.contains("new DataTransfer()"), "{script}");
        assert!(script.contains("new File([bytes]"), "{script}");
        assert!(script.contains("'[data-composer-card]'"), "{script}");
        assert!(script.contains("new Event('drop'"), "{script}");
        assert!(
            !script.contains('\u{2028}'),
            "line separator must be escaped for older JS parsers"
        );
        assert!(script.contains("a\\u2028b.png"), "{script}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"hello");
        assert!(script.contains(&format!(r#""type":"image/png","data":"{encoded}""#)));
        std::fs::remove_file(path).expect("remove fixture");
        std::fs::remove_dir(directory).expect("remove temp dir");
        assert!(dropped_files_script(&[]).is_none());
    }

    #[test]
    fn dropped_file_encoding_does_not_grow_past_its_byte_limit() {
        use base64::Engine as _;
        let mut output = String::from("keep");
        assert_eq!(
            super::encode_base64_limited(std::io::repeat(b'x'), 1024, &mut output).unwrap(),
            None
        );
        assert_eq!(output, "keep");
        assert_eq!(
            super::encode_base64_limited(&b"hello"[..], 5, &mut output).unwrap(),
            Some(5)
        );
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"hello");
        assert_eq!(output, format!("keep{encoded}"));
    }

    #[test]
    fn the_composer_probe_requires_a_visible_unoccluded_composer() {
        use super::COMPOSER_PROBE_SCRIPT;
        for needle in [
            "[data-composer-card]",
            "getBoundingClientRect",
            "aria-modal",
            "elementFromPoint",
        ] {
            assert!(COMPOSER_PROBE_SCRIPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn dropped_image_extensions_keep_their_image_media_types() {
        use super::mime_type_for_path;
        use std::path::Path;
        for (path, expected) in [
            ("shot.PNG", "image/png"),
            ("photo.jpeg", "image/jpeg"),
            ("anim.webp", "image/webp"),
            ("notes.md", "text/markdown"),
            ("blob.bin", "application/octet-stream"),
            ("no-extension", "application/octet-stream"),
        ] {
            assert_eq!(mime_type_for_path(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn dropped_uri_lists_resolve_percent_encoded_local_paths() {
        use super::parse_dropped_uri_list;
        use std::path::PathBuf;
        let paths = parse_dropped_uri_list(
            "# comment\r\nexample\r\nfile:///home/me/a%20b.txt\r\nhttps://example.com/x\r\nfile://localhost/tmp/%E4%B8%AD.md\r\n",
        );
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/home/me/a b.txt"),
                PathBuf::from("/tmp/中.md")
            ]
        );
    }

    #[test]
    fn classify_navigation_separates_same_origin_external_and_popup_targets() {
        use super::{classify_navigation, NavigationTarget};
        use url::Url;
        let origin = Url::parse("http://127.0.0.1:3080/").expect("origin");
        let cases = [
            (
                "http://127.0.0.1:3080/session/abc?tab=1#msg",
                false,
                NavigationTarget::InApp,
            ),
            (
                "http://127.0.0.1:3080/settings",
                true,
                NavigationTarget::InApp,
            ),
            (
                "https://docs.example.com/guide",
                false,
                NavigationTarget::External,
            ),
            (
                "https://docs.example.com/guide",
                true,
                NavigationTarget::External,
            ),
            ("http://127.0.0.1:3081/", false, NavigationTarget::External),
            ("https://127.0.0.1:3080/", false, NavigationTarget::External),
            ("http://localhost:3080/", false, NavigationTarget::External),
            ("mailto:someone@example.com", false, NavigationTarget::Other),
            ("mailto:someone@example.com", true, NavigationTarget::Ignore),
            ("about:blank", false, NavigationTarget::Other),
            ("about:blank", true, NavigationTarget::Ignore),
            ("javascript:void(0)", true, NavigationTarget::Ignore),
            ("not a url", false, NavigationTarget::Other),
            ("not a url", true, NavigationTarget::Ignore),
        ];
        for (uri, is_new_window, expected) in cases {
            assert_eq!(
                classify_navigation(&origin, uri, is_new_window),
                expected,
                "{uri} new_window={is_new_window}"
            );
        }
        let default_ports = Url::parse("https://example.com/").expect("origin");
        assert_eq!(
            classify_navigation(&default_ports, "https://example.com:443/a", false),
            NavigationTarget::InApp,
            "default https port is the same origin"
        );
        assert_eq!(
            classify_navigation(&default_ports, "https://example.com:8443/a", false),
            NavigationTarget::External,
            "a different port is cross-origin"
        );
    }

    #[test]
    fn download_paths_stay_inside_the_target_directory_and_never_overwrite() {
        use super::unique_download_path;
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};
        let dir = std::env::temp_dir().join(format!(
            "dsh-glance-download-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        assert_eq!(
            unique_download_path(&dir, "report.pdf"),
            dir.join("report.pdf")
        );
        fs::write(dir.join("report.pdf"), b"old").expect("fixture");
        assert_eq!(
            unique_download_path(&dir, "report.pdf"),
            dir.join("report (1).pdf")
        );
        fs::write(dir.join("report (1).pdf"), b"old").expect("fixture");
        assert_eq!(
            unique_download_path(&dir, "report.pdf"),
            dir.join("report (2).pdf")
        );

        for (suggested, expected) in [
            ("../evil.txt", "evil.txt"),
            ("nested/folder/other.txt", "other.txt"),
            ("nested\\dir\\escape.txt", "escape.txt"),
        ] {
            let resolved = unique_download_path(&dir, suggested);
            assert_eq!(resolved.parent(), Some(dir.as_path()), "{suggested}");
            assert_eq!(
                resolved.file_name().and_then(|name| name.to_str()),
                Some(expected),
                "{suggested}"
            );
        }
        fs::write(dir.join("evil.txt"), b"old").expect("fixture");
        assert_eq!(
            unique_download_path(&dir, "../evil.txt"),
            dir.join("evil (1).txt")
        );
        assert_eq!(unique_download_path(&dir, ""), dir.join("download"));
        assert_eq!(unique_download_path(&dir, ".."), dir.join("download"));
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
