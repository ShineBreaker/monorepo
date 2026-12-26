;(function () {
  // bot-glance-dsh-plugin 的包内分块：把 bot-glance 的配色方案注册成 DS Bot 的主题，并隐藏 DS Bot 自带的主题设置。
  // 主题经 window.dshBot 公开注册口（ds-bot 0.4.13+）；设置壳的 settings-theme 样式表在 0.4.15 不随注册表
  // 更新，这里按同一份变量表同步它。DS Bot 不在场时什么都不做。
  // 文案一律由主入口传进来：i18n 静态检查只把 client.js 当客户端形式。

  // DS Bot 的 5 个内置主题 id。接管 = 把同一个主题注册到这些 id 上：无论它的偏好指向哪个内置主题，
  // 显示的都是 bot-glance 的配色方案。不改它的任何偏好，本插件停用后自动恢复。
  const BUILT_IN_THEME_IDS = ['deepseek', 'mono', 'paper', 'moonlight', 'fei'];
  // ds-bot 0.4.13 内置 DeepSeek 主题的原值：bot-glance 选「DSH 默认」时原样注册，等于不换肤。
  const DS_BOT_DEFAULT = {
    label: 'DeepSeek',
    light: { bg: '#fcfcfc', sidebar: '#f7f7f7', bubble: '#eeeeee', card: '#ffffff', text: '#141414', user: '#070707', userText: '#fcfcfc', accent: '#4d6bfe' },
    dark: { bg: '#141414', sidebar: '#1b1b1b', bubble: '#262626', card: '#1f1f1f', text: '#f2f2f2', user: '#f2f2f2', userText: '#141414', accent: '#4d6bfe' },
  };
  // DS Bot 给强调色配文字色时用的墨色，公式照抄它的 accentInk。
  const DARK_INK = '#141414';
  const NOTE_ATTR = 'data-bot-glance-dsbot-note';
  const NOTE_CLASS = 'bot-glance-dsbot-note';
  // 隐藏规则带 !important：DS Bot 每次重挂外壳都会把自己的样式重新追加到 head 末尾，不能靠出现先后分胜负。
  // 「颜色」区块按只出现在它里面的强调色行来认：「窗口背景」选纯色时用的也是同一个颜色输入组件。
  const HIDE_CSS = `
[data-tour="theme-grid"],[data-setting="accent"],.bt-set-section:has([data-setting="color-accent"]){display:none!important}
.${NOTE_CLASS}{display:flex;align-items:center;gap:12px;margin:0 0 12px;padding:10px 14px;border:0.5px solid var(--bt-line-2);border-radius:12px;background:var(--bt-card);color:var(--bt-ink-2);font-size:13px;line-height:20px}
.${NOTE_CLASS}>span{flex:1;min-width:0}
.${NOTE_CLASS}>button{flex:none;padding:4px 12px;border:0;border-radius:8px;background:var(--bt-accent);color:var(--bt-accent-ink);font:inherit;font-size:12px;line-height:18px;cursor:pointer}
.${NOTE_CLASS}>button:focus-visible{outline:2px solid var(--bt-accent);outline-offset:2px}
`;

  let hub = null;
  let queued = false;
  let pending = null;
  let applied = '';
  let releases = [];
  let style = null;
  let bodyObserver = null;
  let dialogObserver = null;
  let watchedDialog = null;
  let headObserver = null;
  let currentTheme = null;

  function channels(hex) {
    if (typeof hex !== 'string' || !/^#[0-9a-f]{6}$/i.test(hex)) {
      throw new TypeError(`#rrggbb ${JSON.stringify(hex)}`);
    }
    return [1, 3, 5].map(index => Number.parseInt(hex.slice(index, index + 2), 16));
  }

  // WCAG 相对亮度，与主入口的 luminance 同式。
  function luminance(hex) {
    const scaled = channels(hex).map(value => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * scaled[0] + 0.7152 * scaled[1] + 0.0722 * scaled[2];
  }

  // 强调色上的文字该用白还是墨，沿用 DS Bot 的判定，保证接管前后按钮文字色一致。
  function accentInk(accent) {
    if (1.05 / (luminance(accent) + 0.05) >= 4.2) return '#ffffff';
    return (luminance(accent) + 0.05) ** 2 > 1.05 * (luminance(DARK_INK) + 0.05) ? DARK_INK : '#ffffff';
  }

  function mix(from, to, weight) {
    const a = channels(from);
    const b = channels(to);
    return `#${a.map((value, index) => Math.round(value + (b[index] - value) * weight).toString(16).padStart(2, '0')).join('')}`;
  }

  // DS Bot 在手选过强调色时会用它盖掉主题的强调色。兜底规则放进主题的 css 字段：DS Bot 把它拼在
  // 自己那份主题声明的最后，所以总能压过手选值，又排在用户样式表之前，用户仍可以用样式表覆盖。
  function accentCss(light, dark) {
    return [
      `html body{--bt-accent:${light};--bt-accent-ink:${accentInk(light)}}`,
      `html body[data-ds-dark-theme]{--bt-accent:${dark};--bt-accent-ink:${accentInk(dark)}}`,
    ].join('');
  }

  function rgba(hex, alpha) {
    return `rgba(${channels(hex).join(',')},${alpha})`;
  }

  // 与 DS Bot 0.4.15 的 derivePaletteTokens/themeVars 同式：设置壳的 settings-theme 样式用同一份变量表。
  function themeVars(mode, dark) {
    const ink = mode.text;
    return {
      '--bt-ink': ink,
      '--bt-ink-2': rgba(ink, 0.6),
      '--bt-ink-3': rgba(ink, 0.36),
      '--bt-bubble': mode.bubble,
      '--bt-sidebar': `var(--bt-skin-sidebar, ${mode.sidebar})`,
      '--bt-main': `var(--bt-skin-main, ${mode.bg})`,
      '--bt-solid-main': mode.bg,
      '--bt-card': `var(--bt-skin-card, ${mode.card})`,
      '--bt-line': rgba(ink, 0.08),
      '--bt-line-2': rgba(ink, 0.15),
      '--bt-hover': dark ? 'rgba(160,160,160,.12)' : 'rgba(119,119,119,.09)',
      '--bt-active': dark ? 'rgba(160,160,160,.2)' : 'rgba(119,119,119,.17)',
      '--bt-accent': mode.accent,
      '--bt-accent-ink': accentInk(mode.accent),
      '--bt-user': mode.user,
      '--bt-user-ink': mode.userText,
      '--bt-tag-bg': rgba(ink, dark ? 0.09 : 0.06),
      '--bt-tag-ink': rgba(ink, 0.58),
      '--bt-warn': dark ? '#f0b84a' : '#8a5a00',
    };
  }

  function declarations(vars) {
    return Object.entries(vars).map(([name, value]) => `${name}:${value}`).join(';');
  }

  // DS Bot 的 themeCss(theme, accent) 等价输出：设置弹窗壳的变量覆盖。
  function dsBotThemeCss(theme) {
    return [
      `html body{${declarations(themeVars(theme.light, false))}}`,
      `html body[data-ds-dark-theme]{${declarations(themeVars(theme.dark, true))}}`,
      theme.css ?? '',
    ].join('\n');
  }

  // 坡道是方案灰阶由暗到亮的 hex 数组。深色界面把暗端铺在背景、亮端留给文字，浅色界面反过来；
  // 卡片在两种界面下都比画布略浮起，自己的气泡用墨色，和 DS Bot 内置主题的层次一致。
  function toDsBotTheme(input) {
    if (!input || input.defaultLook) {
      return { ...DS_BOT_DEFAULT, css: accentCss(DS_BOT_DEFAULT.light.accent, DS_BOT_DEFAULT.dark.accent) };
    }
    const ramp = input.ramp;
    if (!Array.isArray(ramp) || ramp.length === 0) throw new TypeError('ramp');
    const top = ramp.length - 1;
    const at = index => ramp[Math.min(Math.max(index, 0), top)];
    const light = { bg: mix(at(top), at(top - 1), 0.25), sidebar: mix(at(top), at(top - 1), 0.5), bubble: at(top - 1), card: at(top) };
    const dark = { bg: at(0), sidebar: at(1), bubble: at(2), card: mix(at(1), at(2), 0.5) };
    return {
      label: String(input.name),
      light: { ...light, text: at(0), user: at(0), userText: at(top), accent: input.accentLight },
      dark: { ...dark, text: at(top), user: at(top), userText: at(0), accent: input.accentDark },
      css: accentCss(input.accentLight, input.accentDark),
    };
  }

  // DS Bot 可能比本插件晚加载：hub 已在就直接用，否则挂进它的注册队列，等它来认领。
  function onHub(callback) {
    if (window.dshBot) {
      callback(window.dshBot);
      return;
    }
    if (!window.dshBotQueue) window.dshBotQueue = [];
    window.dshBotQueue.push(callback);
  }

  function setTheme(input) {
    pending = input;
    if (hub) {
      applyPending();
    } else if (!queued) {
      queued = true;
      onHub(found => {
        hub = found;
        applyPending();
      });
    }
  }

  function applyPending() {
    if (!hub || !pending) return;
    // 拖动色块时主入口会连续下发；相同的输入不重复注册，免得 DS Bot 反复重算整张主题样式。
    const key = JSON.stringify(pending);
    if (key === applied) {
      syncSettingsTheme();
      return;
    }
    applied = key;
    const theme = toDsBotTheme(pending);
    currentTheme = theme;
    for (const release of releases) release();
    releases = [];
    for (const id of BUILT_IN_THEME_IDS) releases.push(hub.registerTheme(id, theme));
    if (typeof document !== 'undefined') {
      ensureStyle();
      watchSettings();
      syncSettingsTheme();
      // 弹窗已经开着时（比如只是换了界面语言）没有 DOM 变化来触发，得自己补一次。
      if (dialogObserver) placeNote();
    }
  }

  // 指引紧跟在「主题」区块后面：它和被整块藏掉的「颜色」区块相邻，一条就把两处都说到了。
  function placeNote() {
    const note = pending && pending.note;
    if (!note || !note.text) return;
    const grid = document.querySelector('[data-tour="theme-grid"]');
    const section = grid ? grid.closest('section') : null;
    if (!section) return;
    const existing = document.querySelector(`[${NOTE_ATTR}]`);
    if (existing && existing.previousElementSibling === section) {
      updateNote(existing, note);
      return;
    }
    if (existing) existing.remove();
    section.after(buildNote(note));
  }

  // 指引还在原位时只换文字：界面语言一变文案就得跟着变，重建节点会丢掉按钮上的焦点。
  function updateNote(node, note) {
    const text = node.firstElementChild;
    if (text.textContent !== note.text) text.textContent = note.text;
    const button = text.nextElementSibling;
    if (!note.action) {
      if (button) button.remove();
      return;
    }
    if (button) {
      if (button.textContent !== note.action) button.textContent = note.action;
    } else {
      node.appendChild(buildGoButton());
    }
  }

  function buildNote(note) {
    const node = document.createElement('div');
    node.className = NOTE_CLASS;
    node.setAttribute(NOTE_ATTR, '');
    const text = document.createElement('span');
    text.textContent = note.text;
    node.appendChild(text);
    if (note.action) node.appendChild(buildGoButton());
    return node;
  }

  // 点的时候才读导航名：界面语言切了以后本插件那一行会跟着改名，构建按钮时记下的名字就过期了。
  function buildGoButton() {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = pending.note.action;
    button.addEventListener('click', () => jumpToCompanion(pending && pending.note && pending.note.navLabels));
    return button;
  }

  // DS Bot 的导航行不会跟着本插件的字典刷新，那一项可能仍显示注册名，所以两个名字都认。
  function jumpToCompanion(labels) {
    const wanted = Array.isArray(labels) ? labels.map(label => String(label).trim()) : [];
    const item = [...document.querySelectorAll('.bt-settings-nav .bt-settings-item')].find(element => {
      const label = element.querySelector('.bt-settings-label');
      return label !== null && wanted.includes(label.textContent.trim());
    });
    if (item) item.click();
  }

  // 设置弹窗是 body 的直接子节点：先只看 body 的增删，弹窗出现后再观察它的内部，
  // 免得聊天区的流式输出每一帧都触发查询。
  function watchSettings() {
    if (bodyObserver || typeof MutationObserver !== 'function') return;
    const sync = () => {
      syncSettingsTheme();
      const dialog = document.querySelector('.bt-settings');
      if (dialog === watchedDialog) return;
      if (dialogObserver) dialogObserver.disconnect();
      watchedDialog = dialog;
      if (!dialog) return;
      dialogObserver = new MutationObserver(() => {
        placeNote();
        syncSettingsTheme();
      });
      dialogObserver.observe(dialog, { childList: true, subtree: true });
      placeNote();
    };
    bodyObserver = new MutationObserver(sync);
    bodyObserver.observe(document.body, { childList: true });
    if (document.head) {
      headObserver = new MutationObserver(syncSettingsTheme);
      headObserver.observe(document.head, { childList: true });
    }
    sync();
  }

  // DS Bot 0.4.15 的 settings shell 只在设置弹窗显示时按当时主题安装一次 settings-theme 样式，
  // 注册表变化不会重算它（主界面的 theme 样式则订阅了注册表）。这里把已存在的 settings-theme
  // 同步为当前主题，主题切换或弹窗早于主题注册打开时设置界面都能即时刷新。
  function settingsThemeSheets() {
    if (typeof document === 'undefined' || typeof document.querySelectorAll !== 'function') return [];
    return [...document.querySelectorAll('style[data-dsh-bot="settings-theme"]')];
  }

  function writeSettingsTheme(css) {
    for (const sheet of settingsThemeSheets()) {
      if (sheet.textContent !== css) sheet.textContent = css;
    }
  }

  function syncSettingsTheme() {
    if (!currentTheme) return;
    writeSettingsTheme(dsBotThemeCss(currentTheme));
  }

  function ensureStyle() {
    if (style) return;
    style = document.createElement('style');
    style.setAttribute('data-plugin-css', 'bot-glance-dsbot');
    style.textContent = HIDE_CSS;
    document.head.appendChild(style);
  }

  // 停用本插件时调用：主题注销后 DS Bot 的内置主题原样回来，隐藏与指引一并撤掉。可重复调用。
  function clearTheme() {
    if (headObserver) headObserver.disconnect();
    headObserver = null;
    if (bodyObserver) bodyObserver.disconnect();
    bodyObserver = null;
    if (dialogObserver) dialogObserver.disconnect();
    dialogObserver = null;
    watchedDialog = null;
    writeSettingsTheme(dsBotThemeCss(toDsBotTheme({ defaultLook: true })));
    pending = null;
    currentTheme = null;
    applied = '';
    for (const release of releases) release();
    releases = [];
    if (style) style.remove();
    style = null;
    if (typeof document !== 'undefined') {
      for (const node of document.querySelectorAll(`[${NOTE_ATTR}]`)) node.remove();
    }
  }

  window.__ModuleLoader__.load({
    id: 'bot-glance-dsh-plugin',
    chunk: 'client.dsbot.js',
    // 附加属性仅供单测直接校验映射与选择器；主入口只消费 setTheme 与 clearTheme。
    factory: () => ({ setTheme, clearTheme, toDsBotTheme, dsBotThemeCss, accentInk, BUILT_IN_THEME_IDS, HIDE_CSS }),
  });
})();
