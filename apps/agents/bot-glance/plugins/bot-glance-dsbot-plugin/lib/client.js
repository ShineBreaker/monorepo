;(() => {
  // bot-glance 的 DS Bot 界面适配。只在原生壳层里生效（壳层启动脚本会挂上
  // window.__botGlanceShell 与 html[data-bot-glance-shell]）；普通浏览器访问 dsh web 时什么都不做。
  //
  // DS Bot 0.4.16 把「设置」改成意图搜索：点设置先出现 .bt-intent 搜索框，点「全部设置」
  // 才展开真正的 .bt-intent-sheet.bt-settings 设置面板。两者都带着 data-shortcut-modal="settings"，
  // 但搜索阶段应当保留窗口原有内容，只有完整设置面板才铺满整个窗口。这层适配放在这里，
  // 宿主（bot-glance 与 bot-glance-dsh-plugin）只处理官方设置面板，不再写任何 .bt- 选择器。
  const PANEL_ATTR = 'data-bot-glance-dsbot-fullpanel';
  const VEIL_ATTR = 'data-bot-glance-dsbot-veil';
  const KEEP_ATTR = 'data-bot-glance-dsbot-keep';
  const SKIN_ATTR = 'data-bot-glance-dsbot-skin';
  const SHEET_SELECTOR = '.bt-intent-sheet.bt-settings';
  const ALPHA_VARS = [
    '--bot-glance-dsbot-light-alpha',
    '--bot-glance-dsbot-dark-alpha',
    '--bot-glance-dsbot-sidebar-light-alpha',
    '--bot-glance-dsbot-sidebar-dark-alpha',
  ];

  // 透明度与 bot-glance 主窗口保持一致：亮色更厚、暗色更透；没有壳层标记时退回默认 0.9。
  // 侧栏列叠在 DSH 框架底色之上，第二层按「净不透明度比主画布高 8%（亮）/ 14%（暗）」
  // 反解，与宿主 webview.rs 的侧栏层公式保持同一份层级（DS Bot 页面与 DSH 原生界面一致）。
  function alphas(shell) {
    const raw = shell && Number(shell.opacity);
    const opacity = Number.isFinite(raw) ? Math.min(Math.max(raw, 0.1), 1) : 0.9;
    const baseLight = Math.min(Math.max(opacity * 0.96, 0.35), 0.98);
    const baseDark = Math.min(Math.max(opacity * 0.62, 0.25), 0.92);
    const layer = (base, boost) => {
      const target = Math.min(1, base + boost);
      return Math.round(((target - base) / (1 - base)) * 100);
    };
    return {
      light: Math.round(baseLight * 100),
      dark: Math.round(baseDark * 100),
      lightSidebar: layer(baseLight, 0.08),
      darkSidebar: layer(baseDark, 0.14),
    };
  }

  const CSS = `
html[data-bot-glance-shell='1'][${SKIN_ATTR}='1'] .bt-leftcol {
  background-color: color-mix(in srgb, var(--bt-leftcol-fill, var(--bt-sidebar)) var(--bot-glance-dsbot-sidebar-light-alpha, 59%), transparent) !important;
}
html[data-bot-glance-shell='1'][${SKIN_ATTR}='1'] body[data-ds-dark-theme] .bt-leftcol {
  background-color: color-mix(in srgb, var(--bt-leftcol-fill, var(--bt-sidebar)) var(--bot-glance-dsbot-sidebar-dark-alpha, 32%), transparent) !important;
}
html[${PANEL_ATTR}="1"] body > :not([${KEEP_ATTR}="1"]):not(script):not(style):not(svg) {
  visibility: hidden !important;
  opacity: 0 !important;
  content-visibility: hidden !important;
  pointer-events: none !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog-mask {
  background: transparent !important;
  animation: none !important;
  transition: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent {
  background: transparent !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane {
  position: absolute !important;
  left: 0 !important;
  top: 0 !important;
  translate: none !important;
  transform: none !important;
  scale: 1 !important;
  width: 100vw !important;
  height: 100vh !important;
  min-width: 0 !important;
  max-width: none !important;
  max-height: none !important;
  margin: 0 !important;
  border-radius: 0 !important;
  box-shadow: none !important;
  animation: none !important;
  transition: none !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane > .bt-liquid-glass,
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane > .bt-liquid-rim {
  display: none !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane > .bt-liquid-clip {
  border-radius: 0 !important;
}
html[${PANEL_ATTR}="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane .bt-liquid-in {
  width: 100% !important;
  height: 100% !important;
  left: 0 !important;
  top: 0 !important;
  margin-left: 0 !important;
  will-change: auto !important;
}
html[${PANEL_ATTR}="1"] .bt-intent-sheet.bt-settings {
  box-sizing: border-box !important;
  width: 100% !important;
  height: 100% !important;
  max-width: none !important;
  max-height: none !important;
  border: 0 !important;
  border-radius: 0 !important;
  box-shadow: none !important;
}
html[${PANEL_ATTR}="1"][${VEIL_ATTR}="1"] .bt-intent-sheet.bt-settings {
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--bt-main, var(--base00, #f9fafb)))) var(--bot-glance-dsbot-light-alpha, 86%), transparent) !important;
}
html[${PANEL_ATTR}="1"][${VEIL_ATTR}="1"] body[data-ds-dark-theme] .bt-intent-sheet.bt-settings {
  background-color: color-mix(in srgb, var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--bt-main, var(--base00, #1b1b1c)))) var(--bot-glance-dsbot-dark-alpha, 56%), transparent) !important;
}
`;

  function shellOf() {
    if (typeof window === 'undefined') return null;
    return window.__botGlanceShell || null;
  }

  function install(doc) {
    doc = doc || document;
    const root = doc.documentElement;
    const style = doc.createElement('style');
    style.setAttribute('data-bot-glance', 'dsbot-adapter');
    style.textContent = CSS;
    if (doc.head) doc.head.appendChild(style);

    let keep = null;
    let queued = false;
    let observer = null;
    let rootObserver = null;

    const setRootVar = (name, value) => {
      if (!root.style || typeof root.style.setProperty !== 'function') return;
      if (typeof root.style.getPropertyValue === 'function' && root.style.getPropertyValue(name) === value) {
        return;
      }
      root.style.setProperty(name, value);
    };

    const removeRootVar = name => {
      if (root.style && typeof root.style.removeProperty === 'function') {
        root.style.removeProperty(name);
      }
    };

    const clearPanel = () => {
      if (keep) {
        if (typeof keep.removeAttribute === 'function') keep.removeAttribute(KEEP_ATTR);
        keep = null;
      }
      if (typeof root.removeAttribute === 'function') {
        root.removeAttribute(PANEL_ATTR);
        root.removeAttribute(VEIL_ATTR);
      }
    };

    const sync = () => {
      const shell = shellOf();
      // 永久侧栏表面：透明样式开启时才把侧栏换成半透明主题侧栏色，关闭时恢复 DS Bot 原样。
      if (shell && shell.transparent === true) {
        const look = alphas(shell);
        setRootVar(ALPHA_VARS[0], `${look.light}%`);
        setRootVar(ALPHA_VARS[1], `${look.dark}%`);
        setRootVar(ALPHA_VARS[2], `${look.lightSidebar}%`);
        setRootVar(ALPHA_VARS[3], `${look.darkSidebar}%`);
        if (typeof root.setAttribute === 'function') root.setAttribute(SKIN_ATTR, '1');
      } else {
        if (typeof root.removeAttribute === 'function') root.removeAttribute(SKIN_ATTR);
        for (const name of ALPHA_VARS) removeRootVar(name);
      }
      // 完整设置面板：只认 .bt-intent-sheet.bt-settings，搜索阶段不触发。
      const sheet = shell && typeof doc.querySelector === 'function'
        ? doc.querySelector(SHEET_SELECTOR)
        : null;
      if (!sheet) {
        clearPanel();
        return;
      }
      // DS Bot 把对话框 portal 到 body；把遮罩所在的 body 顶层分支标记为保留，
      // 其余页面内容全部隐藏。找不到遮罩时退回保留 sheet 的顶层祖先。
      const mask = typeof sheet.closest === 'function'
        ? sheet.closest('.bt-ui-dialog-mask')
        : null;
      let top = mask || sheet;
      while (top && top.parentElement && top.parentElement !== doc.body) top = top.parentElement;
      if (keep && keep !== top && typeof keep.removeAttribute === 'function') keep.removeAttribute(KEEP_ATTR);
      keep = top;
      if (keep && typeof keep.setAttribute === 'function') keep.setAttribute(KEEP_ATTR, '1');

      if (typeof root.setAttribute === 'function') root.setAttribute(PANEL_ATTR, '1');
      if (shell && shell.transparent === true) {
        if (typeof root.setAttribute === 'function') root.setAttribute(VEIL_ATTR, '1');
      } else if (typeof root.removeAttribute === 'function') {
        root.removeAttribute(VEIL_ATTR);
      }
    };

    const schedule = () => {
      if (queued) return;
      queued = true;
      Promise.resolve().then(() => {
        queued = false;
        sync();
      });
    };

    if (typeof MutationObserver === 'function' && doc.body) {
      observer = new MutationObserver(schedule);
      observer.observe(doc.body, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ['class'],
      });
    }
    if (typeof MutationObserver === 'function' && root) {
      rootObserver = new MutationObserver(schedule);
      rootObserver.observe(root, {
        attributes: true,
        attributeFilter: ['data-bot-glance-shell', 'style'],
      });
    }
    sync();

    return () => {
      if (observer) observer.disconnect();
      if (rootObserver) rootObserver.disconnect();
      clearPanel();
      if (typeof root.removeAttribute === 'function') root.removeAttribute(SKIN_ATTR);
      for (const name of ALPHA_VARS) removeRootVar(name);
      if (style && typeof style.remove === 'function') style.remove();
      else if (style && style.parentNode && typeof style.parentNode.removeChild === 'function') {
        style.parentNode.removeChild(style);
      }
    };
  }

  window.__ModuleLoader__.load({
    id: 'bot-glance-dsbot-plugin',
    factory: () => {
      // 附加属性仅供单测与壳层排查；DSH 只消费 name / inject / apply。
      return {
        name: 'bot-glance-dsbot-plugin',
        inject: [],
        apply(ctx) {
          if (typeof document === 'undefined' || typeof window === 'undefined') return;
          if (!shellOf()) return;
          const dispose = install(document);
          if (ctx && typeof ctx.effect === 'function') {
            ctx.effect(() => dispose, 'bot-glance-dsbot: full-bleed settings');
          }
        },
        install,
        CSS,
        PANEL_ATTR,
        VEIL_ATTR,
        KEEP_ATTR,
        SKIN_ATTR,
        SHEET_SELECTOR,
      };
    },
  });
})();
