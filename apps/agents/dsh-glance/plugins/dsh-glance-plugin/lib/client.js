;(() => {
  window.__ModuleLoader__.load({
    id: 'dsh-glance-plugin',
    factory: makeFactory(),
  });

  function makeFactory() {
    return (require) => {
      const React = require('react');
      const h = React.createElement;
      const { useState, useEffect, useCallback, useRef } = React;

      // 配色方案（base16 / base24，槽位语义遵循 tinted-theming 规范）：base00..07 是由背景到前景的灰阶，
      // base08..0F 是强调色；base24 追加 base10/11（比 base00 更靠背景的两级）与 base12..17（亮色强调变体）。
      // 色值取自 https://github.com/tinted-theming/schemes 的同名方案；dsh 由 DSH 自带调色板整理，
      // 只用于预览和作为自定义起点——选它等于不换肤。variant 标记方案自身的明暗。
      const SCHEMES = {
        dsh: {
          variant: 'dark',
          colors: ['#151517', '#1b1b1c', '#2c2c2e', '#61666b', '#81858c', '#adb2b8', '#e1e5ee', '#f9fafb', '#ef4444', '#f59e0b', '#d79921', '#22c55e', '#60a5fa', '#4176e6', '#a78bfa', '#dc2626', '#111112', '#0c0c0d', '#f25a5a', '#fbbf24', '#4ed17e', '#93c5fd', '#7aaaff', '#c4b5fd'],
        },
        onedark: {
          variant: 'dark',
          colors: ['#282c34', '#3f4451', '#4f5666', '#545862', '#9196a1', '#abb2bf', '#e6e6e6', '#ffffff', '#e05561', '#d18f52', '#e6b965', '#8cc265', '#42b3c2', '#4aa5f0', '#c162de', '#bf4034', '#21252b', '#181a1f', '#ff616e', '#f0a45d', '#a5e075', '#4cd1e0', '#4dc4ff', '#de73ff'],
        },
        nord: {
          variant: 'dark',
          colors: ['#2E3440', '#3B4252', '#434C5E', '#4C566A', '#D8DEE9', '#E5E9F0', '#ECEFF4', '#8FBCBB', '#BF616A', '#D08770', '#EBCB8B', '#A3BE8C', '#88C0D0', '#81A1C1', '#B48EAD', '#5E81AC'],
        },
        'solarized-dark': {
          variant: 'dark',
          colors: ['#002b36', '#073642', '#586e75', '#657b83', '#839496', '#93a1a1', '#eee8d5', '#fdf6e3', '#dc322f', '#cb4b16', '#b58900', '#859900', '#2aa198', '#268bd2', '#6c71c4', '#d33682'],
        },
        'solarized-light': {
          variant: 'light',
          colors: ['#fdf6e3', '#eee8d5', '#93a1a1', '#839496', '#657b83', '#586e75', '#073642', '#002b36', '#dc322f', '#cb4b16', '#b58900', '#859900', '#2aa198', '#268bd2', '#6c71c4', '#d33682'],
        },
        'gruvbox-dark': {
          variant: 'dark',
          colors: ['#282828', '#3c3836', '#504945', '#665c54', '#928374', '#ebdbb2', '#fbf1c7', '#f9f5d7', '#cc241d', '#d65d0e', '#d79921', '#98971a', '#689d6a', '#458588', '#b16286', '#9d0006', '#2a2520', '#1d1d1d', '#fb4934', '#fabd2f', '#b8bb26', '#8ec07c', '#83a598', '#d3869b'],
        },
        'gruvbox-light': {
          variant: 'light',
          colors: ['#fbf1c7', '#ebdbb2', '#d5c4a1', '#bdae93', '#7c6f64', '#3c3836', '#282828', '#1d2021', '#cc241d', '#d65d0e', '#d79921', '#98971a', '#689d6a', '#458588', '#b16286', '#9d0006', '#f9f6d7', '#fbf9e4', '#9d0006', '#b57614', '#79740e', '#427b58', '#076678', '#8f3f71'],
        },
        github: {
          variant: 'light',
          colors: ['#ffffff', '#f6f8fa', '#d1d9e0', '#818b98', '#59636e', '#454c54', '#25292e', '#1f2328', '#cf222e', '#953800', '#9a6700', '#116329', '#1b7c83', '#0969da', '#8250df', '#a40e26', '#1f2328', '#000000', '#a40e26', '#633c01', '#1a7f37', '#3192aa', '#218bff', '#a475f9'],
        },
        'default-dark': {
          variant: 'dark',
          colors: ['#181818', '#282828', '#383838', '#585858', '#b8b8b8', '#d8d8d8', '#e8e8e8', '#f8f8f8', '#ab4642', '#dc9656', '#f7ca88', '#a1b56c', '#86c1b9', '#7cafc2', '#ba8baf', '#a16946'],
        },
        'default-light': {
          variant: 'light',
          colors: ['#f8f8f8', '#e8e8e8', '#d8d8d8', '#b8b8b8', '#585858', '#383838', '#282828', '#181818', '#ab4642', '#dc9656', '#f7ca88', '#a1b56c', '#86c1b9', '#7cafc2', '#ba8baf', '#a16946'],
        },
      };

      function baseName(slot) {
        return `--base${slot.toString(16).toUpperCase().padStart(2, '0')}`;
      }

      // 16 色输入按 base24 官方回退表补足后 8 色（base10/11 → base00，base12..17 → base08、base0A..base0E）。
      function schemeColors(colors) {
        if (!Array.isArray(colors) || (colors.length !== 16 && colors.length !== 24)) return null;
        if (colors.length === 24) return colors.slice();
        if (colors.some(color => parseColor(color) === null)) return null;
        return colors.concat([colors[0], colors[0], colors[8], colors[10], colors[11], colors[12], colors[13], colors[14]]);
      }

      // 色卡里展示的槽位：一段灰阶加三个强调色。
      const SWATCH_SLOTS = [0, 1, 2, 3, 4, 5, 7, 13, 8, 11];

      // <input type="color"> 只接受 #rrggbb。
      function hexColor(color) {
        const rgb = parseColor(color);
        return rgb === null ? '#000000' : `#${rgb.map(channel => channel.toString(16).padStart(2, '0')).join('')}`;
      }

      function parseCustomColors(text) {
        if (typeof text !== 'string' || text === '') return null;
        try {
          return schemeColors(JSON.parse(text));
        } catch {
          return null;
        }
      }

      // 自定义配色实际填了几个色（16 或 24）；parseCustomColors 会把 16 色补齐成 24 个，问它分不出来。
      function colorCount(text) {
        if (typeof text !== 'string' || text === '') return 0;
        try {
          const colors = JSON.parse(text);
          return Array.isArray(colors) && (colors.length === 16 || colors.length === 24)
            ? colors.length
            : 0;
        } catch {
          return 0;
        }
      }

      function parseColor(value) {
        const match = /^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(String(value).trim());
        if (!match) return null;
        const hex = match[1].length <= 4 ? [...match[1]].map(char => char + char).join('') : match[1];
        const num = Number.parseInt(hex, 16);
        return [(num >> 16) & 255, (num >> 8) & 255, num & 255];
      }

      // WCAG 相对亮度；保留 4 位小数，避免相邻色阶的浮点噪声。
      function luminance(rgb) {
        const channel = value => {
          const scaled = value / 255;
          return scaled <= 0.04045 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
        };
        return Number((0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])).toFixed(4));
      }

      // 方案的灰阶坡道：由暗到亮排序的槽位。回退补足的 base10/11 与 base00 同色，去掉重复的亮度点。
      function grayRamp(colors, useBase24) {
        const slots = useBase24 ? [0, 1, 2, 3, 4, 5, 6, 7, 16, 17] : [0, 1, 2, 3, 4, 5, 6, 7];
        const ramp = [];
        for (const slot of slots) {
          const rgb = parseColor(colors[slot]);
          if (rgb !== null) ramp.push({ name: baseName(slot), lum: luminance(rgb), rgb });
        }
        ramp.sort((first, second) => first.lum - second.lum);
        return ramp.filter((entry, index) => index === 0 || entry.lum - ramp[index - 1].lum > 1e-4);
      }

      // sRGB 逐通道线性混合并取整；输出静态色值，避免 WebKit 每帧重算 color-mix。
      function mixRgb(primary, secondary, weight) {
        const ratio = Math.min(100, Math.max(0, weight)) / 100;
        return [0, 1, 2].map(channel =>
          Math.round(primary[channel] * ratio + secondary[channel] * (1 - ratio)),
        );
      }

      function formatHex(rgb) {
        return `#${rgb.map(channel => channel.toString(16).padStart(2, '0')).join('')}`;
      }

      function formatAlpha(rgb, alpha) {
        return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${alpha})`;
      }

      // 坡道上亮度 lum 对应的静态色：两端夹紧，中间按相邻两档线性混合。
      function rampValue(lum, ramp) {
        if (lum <= ramp[0].lum) return formatHex(ramp[0].rgb);
        const top = ramp[ramp.length - 1];
        if (lum >= top.lum) return formatHex(top.rgb);
        let index = 0;
        while (ramp[index + 1].lum < lum) index += 1;
        const lower = ramp[index];
        const upper = ramp[index + 1];
        const weight = Math.round(((lum - lower.lum) / (upper.lum - lower.lum)) * 100);
        return formatHex(mixRgb(upper.rgb, lower.rgb, weight));
      }

      // DSH 彩色系列对应的 base 强调色槽位，以及每个系列里充当主色的色阶。
      const ACCENT_SLOTS = { deepseek: 13, blue: 12, red: 8, green: 11, amber: 10, violet: 14 };
      // base24 的亮色变体槽位（base09 没有亮变体，所以不是整段平移）。
      const BRIGHT_SLOTS = { 8: 18, 10: 19, 11: 20, 12: 21, 13: 22, 14: 23 };
      const ACCENT_MAIN_STEP = { deepseek: 500, blue: 500, red: 500, green: 500, amber: 500, violet: 400 };
      const STATIC_PATTERN = /^(neutral|neutral-bluish|deepseek|blue|red|green|amber|violet)-(\d+)([a-z0-9-]*)$/;

      // 原色相对主色的混合比例：比主色亮就与坡道亮端混，比主色暗就与暗端混。
      // 比例取「主色 × 比例 + 端点 × 余量 ≈ 原色」的最小二乘解，对主色某个通道偏暗的情况更稳。
      function blendValue(rgb, main, ramp, accentRgb) {
        const lighter = luminance(rgb) > luminance(main);
        const anchor = lighter ? ramp[ramp.length - 1] : ramp[0];
        let dot = 0;
        let length = 0;
        for (let channel = 0; channel < 3; channel += 1) {
          const mainOffset = lighter ? main[channel] - 255 : main[channel];
          dot += (lighter ? rgb[channel] - 255 : rgb[channel]) * mainOffset;
          length += mainOffset * mainOffset;
        }
        const weight = length === 0 ? 100 : Math.round(Math.min(1, Math.max(0, dot / length)) * 100);
        if (weight >= 100) return formatHex(accentRgb);
        return formatHex(mixRgb(accentRgb, anchor.rgb, weight));
      }

      // 把方案映射为 DSH 调色板（--dsw-static-*）的覆盖值：灰阶按亮度对位到方案坡道，
      // 彩色系列保持原值相对主色的淡/深程度并换成对应强调色；所有 --dsw-static-* 值都
      // 直接算成静态 #rrggbb / rgba(...)，同时继续发布 --base00..--base17 给用户样式。
      function mapPalette(dsw, colors, useBase24, isDark, schemeIsDark) {
        const ramp = grayRamp(colors, useBase24);
        const overrides = {};
        for (let slot = 0; slot < colors.length; slot += 1) overrides[baseName(slot)] = colors[slot];
        const bright = isDark && useBase24 && schemeIsDark;
        const accentSlot = slot => (bright ? BRIGHT_SLOTS[slot] : slot);
        const accentOf = slot => {
          const rgb = parseColor(colors[accentSlot(slot)]);
          return rgb === null ? parseColor(colors[slot]) : rgb;
        };
        const mains = {};
        for (const [name, value] of Object.entries(dsw)) {
          const match = STATIC_PATTERN.exec(name.slice('--dsw-static-'.length));
          if (match === null) continue;
          const rgb = parseColor(value);
          if (rgb === null) continue;
          const [, series, stepText, suffix] = match;
          if (series === 'neutral' || series === 'neutral-bluish') {
            overrides[name] = rampValue(luminance(rgb), ramp);
            continue;
          }
          const slot = ACCENT_SLOTS[series];
          if (slot === undefined) continue;
          const accent = accentOf(slot);
          if (accent === null) continue;
          if (/^-[a-z]\d+$/.test(suffix)) {
            const alpha = Number(suffix.slice(2)) / 100;
            overrides[name] = formatAlpha(accent, alpha);
            continue;
          }
          if (!(series in mains)) mains[series] = parseColor(dsw[`--dsw-static-${series}-${ACCENT_MAIN_STEP[series]}`]);
          if (mains[series] === null) continue;
          overrides[name] = Number(stepText) === ACCENT_MAIN_STEP[series]
            ? formatHex(accent)
            : blendValue(rgb, mains[series], ramp, accent);
        }
        return overrides;
      }

      // 供 ctx.theme.overrideTokens 使用的覆盖层：每个变量给浅色、暗色各一个值，明暗切换由 DSH presenter 负责。
      function buildThemeOverrides(colors, useBase24, schemeIsDark, dsw) {
        const normalized = schemeColors(colors);
        if (normalized === null) return {};
        const light = mapPalette(dsw, normalized, useBase24, false, schemeIsDark);
        const dark = mapPalette(dsw, normalized, useBase24, true, schemeIsDark);
        const tokens = {};
        for (const name of Object.keys(light)) tokens[name] = { light: light[name], dark: dark[name] };
        return tokens;
      }

      function hasShellMarker() {
        return typeof window !== 'undefined' && window.__dshGlanceShell !== undefined && window.__dshGlanceShell !== null;
      }

      // 仅原生壳层里实时同步背景透明度变量；普通浏览器不受影响。
      function updateShellBgAlpha(opacity) {
        if (!hasShellMarker()) return;
        const value = Number(opacity);
        if (!Number.isFinite(value)) return;
        if (typeof document === 'undefined' || !document.documentElement) return;
        if (
          document.documentElement.style &&
          typeof document.documentElement.style.setProperty === 'function'
        ) {
          document.documentElement.style.setProperty('--dsh-glance-bg-alpha', String(value));
        }
        if (window.__dshGlanceShell) window.__dshGlanceShell.opacity = value;
      }

      const SHELL_TOKENS = {
        '--dsw-mask-blur': { light: 'none', dark: 'none' },
        '--dsw-menu-backdrop-filter': { light: 'none', dark: 'none' },
        '--dsw-menu-surface-fill': {
          light: 'rgba(252,253,254,0.96)',
          dark: 'rgba(42,44,50,0.96)',
        },
        '--ds-transition-duration': { light: '0.14s', dark: '0.14s' },
        '--ds-transition-duration-slow': { light: '0.14s', dark: '0.14s' },
      };

      const SHELL_CSS = `
html[data-dsh-glance-shell='1'] div[class$='_frame'][data-animating]{transition:none!important}
html[data-dsh-glance-shell='1'] [class*='DropOverlay'],html[data-dsh-glance-shell='1'] [class*='dropOverlay'],html[data-dsh-glance-shell='1'] [class*='DropZone'],html[data-dsh-glance-shell='1'] [class*='dropZone']{backdrop-filter:none!important;-webkit-backdrop-filter:none!important}
html[data-dsh-glance-shell='1'][data-dsh-glance-fullpanel='1'] div[class$='_frame'],html[data-dsh-glance-shell='1'][data-dsh-glance-fullpanel='1'] body>:not([data-dsh-glance-fullpanel-host='1']):not([role='menu']):not([role='listbox']):not([role='tooltip']):not([role='dialog']):not([role='alertdialog']):not([role='presentation']):not([role='status']):not([role='alert']):not([data-floating-ui-portal]):not(script):not(style){visibility:hidden!important;opacity:0!important;content-visibility:hidden!important;pointer-events:none!important}
html[data-dsh-glance-shell='1'] [data-dsh-glance-fullpanel-host='1']{padding:0!important;background:transparent!important;backdrop-filter:none!important;-webkit-backdrop-filter:none!important}
html[data-dsh-glance-shell='1'] [data-shortcut-modal='settings'][class$='_panel']{box-sizing:border-box!important;margin:0!important;top:0!important;right:0!important;bottom:0!important;left:0!important;transform:none!important;width:100%!important;max-width:100%!important;height:100%!important;max-height:100%!important;border-width:0!important;border-radius:0!important;box-shadow:none!important}
`;

      // 壳层协调器：禁用布局抖动动画、暂停隐藏态动画、同步全屏设置页官方标记，
      // 并返回卸载清理函数（仅在检测到 window.__dshGlanceShell 时安装）。
      function installShellCoordinator() {
        if (typeof document === 'undefined' || typeof window === 'undefined') return () => {};
        const root = document.documentElement || null;
        let style = null;
        if (
          document.head &&
          typeof document.head.appendChild === 'function' &&
          typeof document.createElement === 'function'
        ) {
          if (typeof document.head.querySelector === 'function') {
            const existing = document.head.querySelector('style[data-plugin-css="dsh-glance-shell"]');
            if (existing && typeof existing.remove === 'function') existing.remove();
          }
          style = document.createElement('style');
          style.setAttribute('data-plugin-css', 'dsh-glance-shell');
          style.textContent = SHELL_CSS;
          document.head.appendChild(style);
        }

        let manualPaused = false;
        let pauseStyle = null;
        const setPauseStyle = paused => {
          if (!document.head) return;
          if (paused) {
            if (!pauseStyle) {
              if (typeof document.createElement !== 'function') return;
              pauseStyle = document.createElement('style');
              pauseStyle.setAttribute('data-plugin-css', 'dsh-glance-paused');
              pauseStyle.textContent =
                '*,*::before,*::after{animation-play-state:paused!important}';
            }
            if (pauseStyle.parentNode !== document.head) document.head.appendChild(pauseStyle);
          } else if (pauseStyle && typeof pauseStyle.remove === 'function') {
            pauseStyle.remove();
          } else if (pauseStyle && pauseStyle.parentNode && typeof pauseStyle.parentNode.removeChild === 'function') {
            pauseStyle.parentNode.removeChild(pauseStyle);
          }
        };
        const applyPaused = () => {
          if (!root) return;
          const hidden = document.hidden === true || document.visibilityState === 'hidden';
          const paused = manualPaused || hidden;
          if (paused) root.setAttribute('data-dsh-glance-paused', '1');
          else root.removeAttribute('data-dsh-glance-paused');
          setPauseStyle(paused);
        };
        const setPaused = paused => {
          manualPaused = Boolean(paused);
          applyPaused();
        };
        window.__dshGlanceSetPaused = setPaused;
        if (typeof document.addEventListener === 'function') {
          document.addEventListener('visibilitychange', applyPaused);
        }
        applyPaused();

        // 只认宿主官方设置面板；其他带 data-shortcut-modal 的意图对话框不以 _panel 结尾，
        // 它们的宿主适配不归本插件。
        const FULL_PANEL_SELECTOR = "[data-shortcut-modal='settings'][class$='_panel']";
        const resolveFullPanelHost = node => {
          if (!node) return null;
          if (
            typeof node.matches === 'function' &&
            node.matches(FULL_PANEL_SELECTOR)
          ) {
            if (typeof node.closest === 'function') {
              const overlay = node.closest('[role="presentation"]');
              if (overlay) return overlay;
            }
            return node.parentElement || node;
          }
          return node;
        };
        const syncFullPanel = () => {
          if (!root || typeof document.querySelectorAll !== 'function') return;
          const panels = document.querySelectorAll(FULL_PANEL_SELECTOR);
          const activeHosts = new Set();
          for (let index = 0; index < panels.length; index += 1) {
            const host = resolveFullPanelHost(panels[index]);
            if (host && typeof host.setAttribute === 'function') {
              host.setAttribute('data-dsh-glance-fullpanel-host', '1');
              activeHosts.add(host);
            }
          }
          const marked = document.querySelectorAll('[data-dsh-glance-fullpanel-host="1"]');
          for (let index = 0; index < marked.length; index += 1) {
            const host = marked[index];
            if (!activeHosts.has(host) && typeof host.removeAttribute === 'function') {
              host.removeAttribute('data-dsh-glance-fullpanel-host');
            }
          }
          if (activeHosts.size > 0) root.setAttribute('data-dsh-glance-fullpanel', '1');
          else root.removeAttribute('data-dsh-glance-fullpanel');
        };
        let observer = null;
        if (
          typeof MutationObserver === 'function' &&
          document.body &&
          typeof document.body === 'object'
        ) {
          const touches = node => {
            if (!node) return false;
            if (typeof node.hasAttribute === 'function' && node.hasAttribute('data-dsh-glance-fullpanel-host')) {
              return true;
            }
            if (typeof node.matches !== 'function') return false;
            if (node.matches(FULL_PANEL_SELECTOR)) return true;
            return typeof node.querySelector === 'function' && node.querySelector(FULL_PANEL_SELECTOR) !== null;
          };
          observer = new MutationObserver(records => {
            let changed = false;
            for (const record of records) {
              for (const node of record.addedNodes) if (touches(node)) changed = true;
              for (const node of record.removedNodes) {
                if (node && typeof node.removeAttribute === 'function') {
                  node.removeAttribute('data-dsh-glance-fullpanel-host');
                }
                if (touches(node)) changed = true;
              }
              if (changed) break;
            }
            if (changed) syncFullPanel();
          });
          observer.observe(document.body, { childList: true });
        }
        syncFullPanel();
        if (window.__dshGlanceShell) updateShellBgAlpha(window.__dshGlanceShell.opacity);
        return () => {
          if (observer) observer.disconnect();
          if (typeof document.removeEventListener === 'function') {
            document.removeEventListener('visibilitychange', applyPaused);
          }
          if (window.__dshGlanceSetPaused === setPaused) delete window.__dshGlanceSetPaused;
          if (root) root.removeAttribute('data-dsh-glance-paused');
          if (root) root.removeAttribute('data-dsh-glance-fullpanel');
          setPauseStyle(false);
          if (typeof document.querySelectorAll === 'function') {
            const marked = document.querySelectorAll('[data-dsh-glance-fullpanel-host="1"]');
            for (let index = 0; index < marked.length; index += 1) {
              if (typeof marked[index].removeAttribute === 'function') {
                marked[index].removeAttribute('data-dsh-glance-fullpanel-host');
              }
            }
          }
          if (style) {
            if (typeof style.remove === 'function') style.remove();
            else if (style.parentNode && typeof style.parentNode.removeChild === 'function') {
              style.parentNode.removeChild(style);
            }
          }
        };
      }


      const CSS_TEXT = `
.dsh-glance-appearance{
  --glance-accent:var(--dsw-alias-brand-primary,var(--dsw-alias-state-business-primary,var(--base0D,#4176e6)));
  --glance-label:var(--dsw-alias-label-primary,var(--base05,inherit));
  --glance-secondary:var(--dsw-alias-label-secondary,var(--dsw-alias-label-tertiary,var(--base04,#6b7280)));
  --glance-tertiary:var(--dsw-alias-label-tertiary,var(--base04,#6b7280));
  --glance-card-bg:var(--dsw-alias-settings-card-fill,var(--dsw-alias-bg-layer-2,var(--base02,transparent)));
  --glance-border:var(--dsw-alias-border-l2,var(--base03,rgba(127,127,127,.24)));
  --glance-field-border:var(--dsw-alias-border-l4,var(--base03,rgba(127,127,127,.4)));
  --glance-field-bg:var(--dsw-alias-bg-layer-3,var(--dsw-alias-bg-layer-1,var(--base01,transparent)));
  --glance-track:var(--dsw-alias-bg-layer-4,var(--base02,rgba(127,127,127,.24)));
  --glance-hover:var(--dsw-alias-interactive-bg-hover,var(--base02,rgba(127,127,127,.1)));
  --glance-radius-md:var(--dsw-radius-md,12px);
  --glance-radius-sm:var(--dsw-radius-sm,8px);
  display:flex;flex-direction:column;gap:8px;width:100%;min-width:0;padding:16px 0;
  color:var(--glance-label);font-size:13px;line-height:20px;
}
.dsh-glance-appearance-head{display:flex;align-items:center;justify-content:space-between;gap:12px;min-height:22px;flex-wrap:wrap}
.dsh-glance-appearance-title{margin:0;font-size:14px;line-height:22px;font-weight:400;color:var(--glance-label)}
.dsh-glance-pref{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
.dsh-glance-pref-cube{box-sizing:border-box;min-width:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:4px;padding:20px 12px;border:0.5px solid transparent;border-radius:var(--dsw-radius-xl);background:var(--dsw-alias-bg-module-platform);font:inherit;font-size:14px;line-height:22px;color:var(--dsw-alias-label-primary,var(--glance-label));cursor:pointer}
@media (hover:hover){.dsh-glance-pref-cube:hover:not(.is-selected){background:var(--dsw-alias-interactive-bg-hover)}}
.dsh-glance-pref-cube.is-selected{background:var(--dsw-alias-appearance-selected-fill);border-color:var(--dsw-alias-appearance-selected-border)}
.dsh-glance-pref-cube:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 60%,transparent);outline-offset:2px}
.dsh-glance-section-title{margin:0;font-size:13px;line-height:22px;font-weight:500;color:var(--glance-label)}
.dsh-glance-path{color:var(--glance-secondary);font-size:12px;line-height:18px;overflow-wrap:anywhere}
.dsh-glance-loading{display:flex;align-items:center;padding:4px 0;color:var(--glance-tertiary)}
.dsh-glance-spinner{display:inline-block;width:14px;height:14px;border:2px solid var(--glance-border);border-top-color:var(--glance-accent);border-radius:50%;animation:dsh-glance-spin .8s linear infinite}
@keyframes dsh-glance-spin{to{transform:rotate(360deg)}}
.dsh-glance-body{display:flex;flex-direction:column;min-width:0}
.dsh-glance-card{min-width:0}
.dsh-glance-card + .dsh-glance-card{border-top:0.5px solid var(--glance-border)}
.dsh-glance-row{padding:14px 0}
.dsh-glance-row + .dsh-glance-row{border-top:0.5px solid var(--glance-border)}
.dsh-glance-row-inline{display:flex;align-items:center;gap:14px;justify-content:space-between}
.dsh-glance-row-copy{display:flex;flex-direction:column;gap:3px;min-width:0;flex:1}
.dsh-glance-label-line{display:flex;align-items:center;gap:6px;flex-wrap:wrap;min-width:0}
.dsh-glance-label{font-size:13px;line-height:20px;font-weight:500;color:var(--glance-label)}
.dsh-glance-desc{margin:0;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-tag{flex:none;padding:1px 8px;border:0.5px solid var(--glance-field-border);border-radius:999px;corner-shape:round;font-size:11px;line-height:17px;font-weight:400;color:var(--glance-tertiary);background:transparent;white-space:nowrap}
.dsh-glance-tag.is-hot{border-color:transparent;color:var(--glance-accent);background:color-mix(in srgb,var(--glance-accent) 10%,transparent)}
.dsh-glance-switch{position:relative;flex:0 0 auto;box-sizing:border-box;width:36px;height:20px;padding:2px;border:0;border-radius:999px;corner-shape:round;background:var(--dsw-alias-border-l3,rgba(127,127,127,.4));cursor:pointer;transition:background .15s ease}
.dsh-glance-switch[aria-checked="true"]{background:var(--glance-accent)}
.dsh-glance-switch:disabled{cursor:default;opacity:.5}
.dsh-glance-switch:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 60%,transparent);outline-offset:2px}
.dsh-glance-switch-thumb{display:block;width:16px;height:16px;border-radius:50%;corner-shape:round;background:var(--dsw-alias-label-primary-foreground,#fff);transition:transform 120ms ease}
.dsh-glance-switch[aria-checked="false"] .dsh-glance-switch-thumb{background:var(--dsw-alias-switch-thumb,var(--glance-card-bg))}
.dsh-glance-switch[aria-checked="true"] .dsh-glance-switch-thumb{transform:translateX(16px)}
.dsh-glance-preview{position:relative;height:92px;margin:2px 0 4px;border:0.5px solid var(--glance-border);border-radius:var(--glance-radius-md);overflow:hidden;background:linear-gradient(130deg,#21325c 0%,#4b3b7c 54%,#1f6873 100%);isolation:isolate}
.dsh-glance-preview-orb{position:absolute;border-radius:50%;filter:saturate(1.1)}
.dsh-glance-preview-orb.is-a{left:16px;top:12px;width:48px;height:48px;background:#ffb454}
.dsh-glance-preview-orb.is-b{right:22px;bottom:8px;width:64px;height:64px;background:#ff6b8b}
.dsh-glance-preview-orb.is-c{left:42%;bottom:-14px;width:86px;height:86px;background:#5ed6ff}
.dsh-glance-preview-stripe{position:absolute;right:0;top:0;width:44%;height:38%;background:linear-gradient(115deg,rgba(255,255,255,.85),rgba(255,255,255,0) 72%);opacity:.85}
.dsh-glance-preview-pane{position:absolute;inset:12px 16px;display:flex;flex-direction:column;justify-content:space-between;padding:10px 12px;border:1px solid rgba(255,255,255,.32);border-radius:10px;background:rgba(15,23,42,.56);color:#fff;font-size:12px;line-height:16px;text-shadow:0 1px 2px rgba(0,0,0,.35);box-shadow:0 4px 16px rgba(0,0,0,.16)}
.dsh-glance-preview-pane.is-off{background:rgba(20,24,34,.72);border-color:rgba(255,255,255,.22)}
.dsh-glance-preview-title{font-size:12px;font-weight:600;line-height:16px}
.dsh-glance-preview-bar{height:5px;border-radius:999px;background:rgba(255,255,255,.55)}
.dsh-glance-preview-bar.is-short{width:58%}
.dsh-glance-preview-caption{margin:0;font-size:11px;line-height:16px;color:var(--glance-secondary)}
.dsh-glance-slider{display:flex;flex-direction:column;gap:2px}
.dsh-glance-slider-head{display:flex;align-items:baseline;justify-content:space-between;gap:10px}
.dsh-glance-value{flex:none;font-size:13px;line-height:20px;font-weight:600;font-variant-numeric:tabular-nums;color:var(--glance-accent)}
.dsh-glance-range{display:block;box-sizing:border-box;width:100%;height:18px;margin:8px 0 2px;padding:0;border:0;appearance:none;-webkit-appearance:none;background:transparent;cursor:pointer;outline:none}
.dsh-glance-range::-webkit-slider-runnable-track{height:4px;border-radius:999px;background:linear-gradient(to right,var(--glance-accent) 0 var(--glance-fill,0%),var(--glance-track) var(--glance-fill,0%) 100%)}
.dsh-glance-range::-webkit-slider-thumb{-webkit-appearance:none;box-sizing:border-box;width:16px;height:16px;margin-top:-6px;border:2px solid var(--glance-accent);border-radius:50%;corner-shape:round;background:var(--glance-card-bg);box-shadow:0 1px 3px rgba(0,0,0,.18)}
.dsh-glance-range::-moz-range-track{height:4px;border-radius:999px;background:var(--glance-track)}
.dsh-glance-range::-moz-range-progress{height:4px;border-radius:999px;background:var(--glance-accent)}
.dsh-glance-range::-moz-range-thumb{box-sizing:border-box;width:16px;height:16px;border:2px solid var(--glance-accent);border-radius:50%;background:var(--glance-card-bg)}
.dsh-glance-range:focus-visible::-webkit-slider-thumb{box-shadow:0 0 0 3px color-mix(in srgb,var(--glance-accent) 28%,transparent)}
.dsh-glance-range:disabled{opacity:.45;cursor:default}
.dsh-glance-ticks{position:relative;height:16px;font-size:11px;line-height:16px;color:var(--glance-secondary);font-variant-numeric:tabular-nums}
.dsh-glance-ticks span{position:absolute;top:0;white-space:nowrap}
.dsh-glance-presets{display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin-top:8px}
.dsh-glance-chip{box-sizing:border-box;height:24px;padding:0 9px;border:0.5px solid var(--glance-field-border);border-radius:999px;corner-shape:round;background:transparent;color:var(--glance-secondary);font:inherit;font-size:12px;line-height:18px;cursor:pointer}
.dsh-glance-chip:hover:not(:disabled){background:var(--glance-hover);color:var(--glance-label)}
.dsh-glance-chip.is-active{border-color:var(--glance-accent);color:var(--glance-accent);background:color-mix(in srgb,var(--glance-accent) 10%,transparent)}
.dsh-glance-chip:disabled{opacity:.45;cursor:default}
.dsh-glance-schemes{display:grid;grid-template-columns:repeat(auto-fill,minmax(176px,1fr));gap:8px;padding:2px 0 4px}
.dsh-glance-scheme{box-sizing:border-box;display:flex;flex-direction:column;gap:8px;min-width:0;padding:10px;border:0.5px solid var(--glance-field-border);border-radius:var(--glance-radius-md);background:var(--glance-field-bg);color:var(--glance-label);font:inherit;text-align:left;cursor:pointer;-webkit-user-select:none;user-select:none}
.dsh-glance-scheme:hover{background:var(--glance-hover)}
.dsh-glance-scheme.is-selected{border-color:var(--glance-accent);box-shadow:inset 0 0 0 1px var(--glance-accent);background:color-mix(in srgb,var(--glance-accent) 7%,var(--glance-field-bg))}
.dsh-glance-scheme:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-swatch{display:flex;height:16px;border-radius:5px;corner-shape:round;overflow:hidden;box-shadow:inset 0 0 0 0.5px var(--glance-field-border)}
.dsh-glance-swatch span{flex:1;min-width:0}
.dsh-glance-scheme-foot{display:flex;align-items:center;justify-content:space-between;gap:6px;min-width:0}
.dsh-glance-scheme-name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:13px;line-height:18px;font-weight:500}
.dsh-glance-scheme-check{display:inline-flex;flex:none;color:var(--glance-accent);opacity:0}
.dsh-glance-scheme.is-selected .dsh-glance-scheme-check{opacity:1}
.dsh-glance-depth{display:inline-flex;align-items:center;gap:5px;flex:none;height:22px;padding:0 8px;border:0;border-radius:7px;background:color-mix(in srgb,var(--glance-accent) 14%,transparent);color:var(--glance-accent);font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:10.5px;line-height:1;font-weight:600;letter-spacing:.06em;white-space:nowrap;cursor:pointer;transition:background 120ms ease}
.dsh-glance-depth:hover:not(:disabled){background:color-mix(in srgb,var(--glance-accent) 21%,transparent)}
.dsh-glance-depth.is-base16,.dsh-glance-depth:disabled{background:transparent;box-shadow:inset 0 0 0 0.5px currentColor}
.dsh-glance-depth.is-base16:hover{background:color-mix(in srgb,var(--glance-accent) 9%,transparent)}
.dsh-glance-depth:disabled{color:var(--glance-tertiary);font-family:inherit;font-size:11px;font-weight:400;letter-spacing:0;cursor:default}
.dsh-glance-depth:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-custom{margin-top:14px;padding-top:14px;border-top:0.5px solid var(--glance-border)}
.dsh-glance-slot-group{margin:10px 0 0}
.dsh-glance-slot-group-title{margin:0 0 6px;font-size:11px;line-height:16px;color:var(--glance-tertiary)}
.dsh-glance-slots{display:grid;grid-template-columns:repeat(auto-fill,minmax(72px,1fr));gap:8px}
.dsh-glance-slot{display:flex;flex-direction:column;gap:4px;min-width:0;cursor:pointer}
.dsh-glance-slot input{box-sizing:border-box;width:100%;height:30px;padding:0;border:0.5px solid var(--glance-field-border);border-radius:var(--glance-radius-sm);background:none;cursor:pointer}
.dsh-glance-slot input:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-slot-name{font-size:11px;line-height:16px;color:var(--glance-secondary);font-variant-numeric:tabular-nums}
.dsh-glance-field{display:flex;flex-direction:row;align-items:center;justify-content:space-between;gap:16px;min-width:0;padding:12px 0}
.dsh-glance-field + .dsh-glance-field{border-top:0.5px solid var(--glance-border)}
.dsh-glance-field-copy{display:flex;flex-direction:column;gap:2px;min-width:0;flex:1}
.dsh-glance-field-head-top{display:flex;align-items:center;gap:6px;flex-wrap:wrap;min-width:0}
.dsh-glance-field-control{display:flex;align-items:center;justify-content:flex-end;flex:0 0 auto;max-width:45%;min-width:0}
.dsh-glance-field-label{font-size:13px;line-height:20px;font-weight:500;color:var(--glance-label)}
.dsh-glance-field-note{margin:0;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-dropdown{display:inline-flex;align-items:center;gap:12px;height:36px;padding:0 14px;border:0;border-radius:var(--dsw-radius-md,var(--glance-radius-md));background:var(--dsw-alias-bg-module-platform,var(--glance-field-bg));color:var(--dsw-alias-label-primary,var(--glance-label));font:inherit;font-size:14px;line-height:22px;cursor:pointer;white-space:nowrap}
.dsh-glance-dropdown:hover:not(:disabled){background:var(--dsw-alias-interactive-bg-hover,var(--glance-hover))}
.dsh-glance-dropdown:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:2px}
.dsh-glance-dropdown:disabled{color:var(--dsw-alias-label-tertiary,var(--glance-tertiary));cursor:default}
.dsh-glance-dropdown-value{min-width:0;overflow:hidden;text-overflow:ellipsis}
.dsh-glance-dropdown-chevron{display:inline-flex;flex:none;color:var(--dsw-alias-label-tertiary,var(--glance-tertiary))}
.dsh-glance-field-error{font-size:12px;line-height:18px;color:var(--dsw-alias-state-error-primary,#dc2626)}
.dsh-glance-note{font-size:11px;line-height:16px;color:var(--glance-secondary)}
.dsh-glance-alert{display:flex;flex-direction:column;gap:4px;padding:9px 11px;border:0.5px solid transparent;border-radius:var(--glance-radius-md);font-size:12px;line-height:18px}
.dsh-glance-alert.is-error{border-color:var(--dsw-alias-state-error-primary,#dc2626);color:var(--dsw-alias-state-error-primary,#dc2626);background:color-mix(in srgb,var(--dsw-alias-state-error-primary,#dc2626) 7%,transparent)}
.dsh-glance-actions{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.dsh-glance-btn{box-sizing:border-box;display:inline-flex;align-items:center;justify-content:center;gap:4px;height:32px;padding:0 14px;border:0.5px solid transparent;border-radius:var(--glance-radius-md);background:transparent;color:var(--glance-label);font:inherit;font-size:13px;line-height:20px;cursor:pointer}
.dsh-glance-btn:hover:not(:disabled){background:var(--glance-hover)}
.dsh-glance-btn:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-btn:disabled{opacity:.4;cursor:default}
.dsh-glance-btn.is-primary{border-color:transparent;background:var(--dsw-alias-button-primary-fill,var(--glance-label));color:var(--dsw-alias-label-primary-foreground,var(--dsw-alias-bg-layer-3,#fff))}
.dsh-glance-btn.is-primary:hover:not(:disabled){background:var(--dsw-alias-button-primary-hover,var(--glance-label));filter:brightness(1.04)}
.dsh-glance-btn.is-outline{border-color:var(--glance-field-border);box-shadow:inset 0 0 0 0.5px var(--glance-field-border)}
.dsh-glance-save-state{display:inline-flex;align-items:center;gap:5px;font-size:12px;line-height:18px;color:var(--glance-tertiary)}
.dsh-glance-save-state.is-error{color:var(--dsw-alias-state-error-primary,#dc2626)}
.dsh-glance-save-error{font-size:12px;line-height:18px;color:var(--dsw-alias-state-error-primary,#dc2626)}
@media (max-width:520px){
  .dsh-glance-row-inline{align-items:flex-start}
  .dsh-glance-field{flex-direction:column;align-items:stretch;gap:8px}
  .dsh-glance-field-control{max-width:100%;justify-content:flex-start}
  .dsh-glance-schemes{grid-template-columns:repeat(2,minmax(0,1fr))}
}
`;

      // 字典与加载状态：宿主经 GET /api/dsh-glance/i18n 下发当前语言的完整消息表。
      let currentMessages = null;
      let currentLocale = null;
      let messagesState = 'idle';
      let i18nInflight = null;
      let i18nRequestSeq = 0;

      function hasBrowserRuntime() {
        return typeof fetch === 'function' && typeof document !== 'undefined';
      }

      function browserLanguageTags() {
        if (typeof navigator === 'undefined') return [];
        const list =
          Array.isArray(navigator.languages)
            ? navigator.languages.filter(tag => typeof tag === 'string' && tag.trim() !== '')
            : [];
        if (list.length > 0) return list.map(tag => tag.trim());
        const single =
          typeof navigator.language === 'string' ? navigator.language.trim() : '';
        return single !== '' ? [single] : [];
      }

      function localeHeaders() {
        const tags = browserLanguageTags();
        return tags.length > 0 ? { 'X-Dsh-Glance-Locale': tags.join(',') } : {};
      }
      function interpolate(template, params) {
        if (typeof template !== 'string') return template;
        if (params === null || typeof params !== 'object') return template;
        return template.replace(/\{([a-z0-9_]+)\}/g, (match, name) => {
          if (!Object.prototype.hasOwnProperty.call(params, name)) return match;
          const value = params[name];
          if (value === undefined) return match;
          return String(value);
        });
      }

      function t(key, params) {
        const template =
          currentMessages && Object.prototype.hasOwnProperty.call(currentMessages, key)
            ? currentMessages[key]
            : key;
        return interpolate(template, params);
      }

      function ensureI18n({ force = false } = {}) {
        if (!force && currentMessages !== null) {
          return Promise.resolve({ ok: true, locale: currentLocale, messages: currentMessages });
        }
        if (!force && i18nInflight) return i18nInflight;
        messagesState = 'loading';
        const sequence = ++i18nRequestSeq;
        const request = (async () => {
          try {
            const response = await fetch(i18nUrl(), {
              method: 'GET',
              headers: localeHeaders(),
            });
            if (!response.ok) {
              const error = new Error(String(response.status));
              error.status = Number.isInteger(response.status) ? response.status : null;
              throw error;
            }
            const data = await readJson(response);
            if (
              !data ||
              data.ok !== true ||
              data.messages === null ||
              typeof data.messages !== 'object' ||
              Array.isArray(data.messages)
            ) {
              const error = new Error();
              error.status = null;
              throw error;
            }
            if (sequence === i18nRequestSeq) {
              currentMessages = data.messages;
              currentLocale = typeof data.locale === 'string' ? data.locale : null;
              messagesState = 'ready';
              // 字典是异步到的，界面语言也可能中途切换：对外发布的外观主题名要跟着重来一遍。
              refreshAppearance();
            }
            return {
              ok: true,
              locale: typeof data.locale === 'string' ? data.locale : null,
              messages: data.messages,
            };
          } catch (error) {
            if (sequence === i18nRequestSeq) {
              messagesState = currentMessages !== null ? 'ready' : 'error';
            }
            if (currentMessages !== null) return { ok: false, error, kept: true };
            return { ok: false, error };
          } finally {
            if (i18nInflight === request) i18nInflight = null;
          }
        })();
        i18nInflight = request;
        return request;
      }

      // 主面板直接承载的字段；条件显示的也列在这里，免得落进「其他」高级组。
      const SLIDER_FIELDS = {
        'main_window.opacity': {
          step: 0.01,
          format: value => t('ui.unit.percent', { value: Math.round(value * 100) }),
        },
      };

      const BLUR_PRESETS = [
        { label: () => t('ui.blur.preset.light'), value: 8 },
        { label: () => t('ui.blur.preset.standard'), value: 20 },
        { label: () => t('ui.blur.preset.strong'), value: 48 },
        { label: () => t('ui.blur.preset.extra_strong'), value: 96 },
      ];

      // DSH 自带外观行的三个明暗开关，沿用其顺序与图标。
      const PREFERENCE_CUBES = [
        { id: 'light', label: () => t('ui.appearance.light') },
        { id: 'dark', label: () => t('ui.appearance.dark') },
        { id: 'system', label: () => t('ui.appearance.system') },
      ];

      function ensureStyle() {
        if (typeof document === 'undefined' || !document.head) return;
        if (document.head.querySelector('style[data-plugin-css="dsh-glance"]')) return;
        const style = document.createElement('style');
        style.setAttribute('data-plugin-css', 'dsh-glance');
        style.textContent = CSS_TEXT;
        document.head.appendChild(style);
      }

      // 主题覆盖层走 DSH 官方的 ctx.theme.overrideTokens：presenter 负责把 token 写成内联变量，
      // 并在明暗切换时自动换成对应的那一个值，这里不碰 DOM。
      const THEME_SOURCE = 'dsh-glance';
      let themeRuntime = null;
      let themeDisposer = null;
      let dswPalette = null;
      // 最近一次从服务端读到或保存成功的配色；设置页卸载时把未保存的预览还原成它。
      let savedTheme = null;

      // DSH 调色板原值（--dsw-static-*）。必须在本插件写入任何覆盖之前读，读过就复用。
      function readDswPalette() {
        if (dswPalette) return dswPalette;
        const palette = {};
        if (typeof document !== 'undefined' && document.body) {
          const computed = getComputedStyle(document.body);
          for (let index = 0; index < computed.length; index += 1) {
            const name = computed.item(index);
            if (name.startsWith('--dsw-static-')) palette[name] = computed.getPropertyValue(name).trim();
          }
        }
        // 一条都没读到说明主题样式表还没装上，留到下次再读。
        dswPalette = Object.keys(palette).length === 0 ? null : palette;
        return dswPalette || palette;
      }

      // 当前配置该用的 24 色；dsh 与无法解析的自定义配色都返回 null（即不换肤）。
      function activeSchemeColors(theme) {
        if (!theme) return null;
        if (theme.palette === 'custom') return parseCustomColors(theme.custom_colors);
        const scheme = Object.prototype.hasOwnProperty.call(SCHEMES, theme.palette) ? SCHEMES[theme.palette] : null;
        return scheme && theme.palette !== 'dsh' ? schemeColors(scheme.colors) : null;
      }

      // 最近一次套用的配色与 schema：配色还没套用过时是 undefined，null 表示配置读不到。
      let appliedTheme;
      let appliedSchema = null;

      // 对外发布当前外观快照：主题名、由暗到亮的灰阶坡道与浅、深两个强调色；拿不到有效配色
      // 时只发 defaultLook。DS Bot 等 bot 侧适配由 bot-glance 的插件消费这份快照，本插件不认识它们。
      // 强调色的取法与上面 DSH 调色板的映射一致：深色界面下，base24 的暗色方案改用亮色变体。
      const APPEARANCE_EVENT = 'dsh-glance:appearance';

      function appearanceSnapshot(theme, colors) {
        if (!colors) return { defaultLook: true };
        const useBase24 = theme.variant !== 'base16';
        const schemeIsDark = theme.palette === 'custom' || SCHEMES[theme.palette].variant === 'dark';
        const paletteEntry = appliedSchema && appliedSchema.find(entry => entry.key === 'theme.palette');
        const optionKeys = paletteEntry ? paletteEntry.optionKeys : null;
        return {
          defaultLook: false,
          name: optionKeys && currentMessages !== null ? t(optionKeys[theme.palette]) : theme.palette,
          ramp: grayRamp(colors, useBase24).map(entry => colors[Number.parseInt(entry.name.slice(6), 16)]),
          accentLight: colors[13],
          accentDark: colors[useBase24 && schemeIsDark ? BRIGHT_SLOTS[13] : 13],
        };
      }

      function publishAppearance(theme, colors) {
        if (typeof window === 'undefined') return;
        const snapshot = appearanceSnapshot(theme, colors);
        window.__dshGlanceAppearance = snapshot;
        if (typeof window.dispatchEvent === 'function' && typeof CustomEvent === 'function') {
          window.dispatchEvent(new CustomEvent(APPEARANCE_EVENT, { detail: snapshot }));
        }
      }

      function clearAppearance() {
        if (typeof window === 'undefined') return;
        delete window.__dshGlanceAppearance;
        if (typeof window.dispatchEvent === 'function' && typeof CustomEvent === 'function') {
          window.dispatchEvent(new CustomEvent(APPEARANCE_EVENT, { detail: null }));
        }
      }

      function applyTheme(theme, schema) {
        if (schema) appliedSchema = schema;
        appliedTheme = theme;
        const colors = activeSchemeColors(theme);
        const dsw = colors ? readDswPalette() : null;
        const tokens = colors && dsw
          ? buildThemeOverrides(
              colors,
              theme.variant !== 'base16',
              // 自定义配色按 base16 惯例以 base00 为最深背景，即视为暗色方案。
              theme.palette === 'custom' || SCHEMES[theme.palette].variant === 'dark',
              dsw,
            )
          : null;
        // 同一 source 再次覆盖就是整层替换；只有退回「DSH 默认」时才撤掉这一层。
        if (themeRuntime) {
          if (tokens) {
            themeDisposer = themeRuntime.overrideTokens(THEME_SOURCE, tokens);
          } else if (themeDisposer) {
            themeDisposer();
            themeDisposer = null;
          }
        }
        // 拿不到有效配色（含「DSH 默认」）时也发布 defaultLook，消费方据此恢复默认观感。
        publishAppearance(theme, colors);
      }

      // 拿最近一次套用的配色重新发布一遍：字典到达后主题名跟着本地化。
      function refreshAppearance() {
        if (appliedTheme === undefined) return;
        publishAppearance(appliedTheme, activeSchemeColors(appliedTheme));
      }

      // DSH 的主题样式表可能比插件晚装上：读不到调色板原值就稍后重试，免得配色要等设置页打开才生效。
      function applyThemeWhenReady(theme, schema, attempt = 0) {
        if (!theme || !themeRuntime) return;
        readDswPalette();
        if (dswPalette !== null || attempt >= 20) {
          applyTheme(theme, schema);
          return;
        }
        setTimeout(() => applyThemeWhenReady(theme, schema, attempt + 1), 200);
      }

      // 插件启动时读一次配置，让已保存的配色不等用户打开设置页就生效。
      function loadThemeFromServer() {
        if (typeof fetch !== 'function') return Promise.resolve(null);
        return fetch(configUrl(), { method: 'GET' })
          .then(readJson)
          .then(data => (data && data.ok === true ? data : null));
      }

      function readJson(response) {
        return response.json().then(data => data, () => null);
      }

      function formatErrors(errors) {
        if (!Array.isArray(errors)) return '';
        return errors
          .map(error => {
            if (!error || typeof error.message !== 'string') return '';
            return error.field
              ? t('ui.error.field_format', { field: error.field, message: error.message })
              : error.message;
          })
          .filter(Boolean)
          .join(t('ui.error.separator'));
      }

      function keyName(entry) {
        const prefix = `${entry.section}.`;
        return entry.key.startsWith(prefix) ? entry.key.slice(prefix.length) : entry.key;
      }

      function prepareConfigForSubmit(config, schema) {
        const result = {};
        for (const entry of schema) {
          if (!entry || typeof entry.key !== 'string') continue;
          if (!result[entry.section]) result[entry.section] = {};
          const name = keyName(entry);
          const section = config && config[entry.section];
          let value = section ? section[name] : undefined;
          if ((entry.kind === 'int' || entry.kind === 'float') && typeof value === 'string') {
            const trimmed = value.trim();
            if (trimmed !== '' && Number.isFinite(Number(trimmed))) value = Number(trimmed);
          }
          result[entry.section][name] = value;
        }
        return result;
      }

      function configUrl() {
        return new URL('api/dsh-glance/config', document.baseURI).toString();
      }

      function i18nUrl() {
        return new URL('api/dsh-glance/i18n', document.baseURI).toString();
      }

      function Icon(props) {
        const name = props.name;
        const size = props.size || 16;
        const common = {
          width: size,
          height: size,
          viewBox: '0 0 16 16',
          fill: 'none',
          stroke: 'currentColor',
          strokeWidth: 1.3,
          strokeLinecap: 'round',
          strokeLinejoin: 'round',
          'aria-hidden': 'true',
        };
        if (name === 'palette') {
          return h(
            'svg',
            common,
            h('path', {
              d: 'M8 1.8a6.2 6.2 0 0 0 0 12.4c.9 0 1.4-.6 1.4-1.3 0-.4-.2-.7-.4-1-.2-.2-.4-.5-.4-.9 0-.7.6-1.3 1.4-1.3h1.6a3.3 3.3 0 0 0 3.3-3.3c0-2.6-2.9-4.6-6.9-4.6Z',
            }),
            h('circle', { cx: 5, cy: 6.2, r: 0.9, fill: 'currentColor', stroke: 'none' }),
            h('circle', { cx: 8, cy: 4.6, r: 0.9, fill: 'currentColor', stroke: 'none' }),
            h('circle', { cx: 11, cy: 6.2, r: 0.9, fill: 'currentColor', stroke: 'none' }),
          );
        }
        if (name === 'layers') {
          // 叠放的扁菱形：base24 比 base16 多一层色，层数即色彩深度（两层时空出中间一层）。
          const rows = props.layers === 2 ? [0, 2] : [0, 1, 2];
          return h(
            'svg',
            { ...common, width: 13, height: 13, strokeWidth: 0, fill: 'currentColor' },
            rows.map(row =>
              h('path', {
                key: row,
                d: `M8 ${1.2 + row * 4.2} 14 ${3.6 + row * 4.2} 8 ${6 + row * 4.2} 2 ${3.6 + row * 4.2}Z`,
              }),
            ),
          );
        }
        if (name === 'check') {
          return h('svg', { ...common, width: 14, height: 14 }, h('path', { d: 'M3.2 8.4 6.4 11.4 12.8 4.8' }));
        }
        if (name === 'retry') {
          return h(
            'svg',
            { ...common, width: 14, height: 14 },
            h('path', { d: 'M12.6 8a4.6 4.6 0 1 1-1.3-3.2' }),
            h('path', { d: 'M11.1 2.4v2.6H8.5' }),
          );
        }
        // 外观三开关的图标（太阳 / 月亮 / 显示器），沿用 DSH 主题项同一套线稿。
        if (name === 'light') {
          return h(
            'svg',
            common,
            h('path', { d: 'M8.0001 11.8117C10.1052 11.8117 11.8117 10.1052 11.8117 8.0001C11.8117 5.895 10.1052 4.1885 8.0001 4.1885C5.895 4.1885 4.1885 5.895 4.1885 8.0001C4.1885 10.1052 5.895 11.8117 8.0001 11.8117Z' }),
            h('path', { d: 'M13.3899 8H15.1499' }),
            h('path', { d: 'M11.8115 11.8115L13.0556 13.0556' }),
            h('path', { d: 'M8 13.3901V15.1501' }),
            h('path', { d: 'M4.1887 11.8115L2.9446 13.0556' }),
            h('path', { d: 'M2.6101 8H0.8501' }),
            h('path', { d: 'M4.1887 4.1886L2.9446 2.9445' }),
            h('path', { d: 'M8 2.6101V0.8501' }),
            h('path', { d: 'M11.8115 4.1886L13.0556 2.9445' }),
          );
        }
        if (name === 'dark') {
          return h('svg', common, h('path', {
            d: 'M14.1127 8.7066C14.2576 8.606 14.4627 8.7136 14.4386 8.8883C14.2901 9.9657 13.8731 10.9912 13.2229 11.8692C12.479 12.8735 11.4613 13.6421 10.2917 14.0829C9.1222 14.5236 7.8504 14.6179 6.6287 14.3543C5.4069 14.0907 4.2871 13.4805 3.4033 12.5967C2.5196 11.7129 1.9093 10.5931 1.6457 9.3714C1.3821 8.1496 1.4764 6.8778 1.9171 5.7083C2.3579 4.5387 3.1265 3.521 4.1308 2.7771C5.0088 2.1269 6.0343 1.7099 7.1117 1.5614C7.2865 1.5373 7.394 1.7424 7.2934 1.8873C6.687 2.761 6.3789 3.8124 6.4231 4.8835C6.4739 6.1119 6.9847 7.2765 7.8541 8.1459C8.7236 9.0153 9.8881 9.5261 11.1166 9.5769C12.1876 9.6211 13.239 9.313 14.1127 8.7066Z',
          }));
        }
        if (name === 'system') {
          return h(
            'svg',
            common,
            h('path', {
              d: 'M13.5 2.5H2.5C1.9477 2.5 1.5 2.9477 1.5 3.5V11.5C1.5 12.0523 1.9477 12.5 2.5 12.5H13.5C14.0523 12.5 14.5 12.0523 14.5 11.5V3.5C14.5 2.9477 14.0523 2.5 13.5 2.5Z',
            }),
            h('path', { d: 'M5 14.5H11' }),
          );
        }
        return null;
      }

      function StatusTag(props) {
        const text = props.readOnly
          ? t('ui.tag.read_only')
          : props.hot
            ? t('ui.tag.hot')
            : t('ui.tag.restart');
        return h(
          'span',
          { className: `dsh-glance-tag${props.hot && !props.readOnly ? ' is-hot' : ''}`, title: text },
          text,
        );
      }

      function Switch(props) {
        return h(
          'button',
          {
            type: 'button',
            role: 'switch',
            'aria-checked': props.checked === true,
            'aria-label': props.label,
            'data-glance-switch': props.name || undefined,
            disabled: props.disabled === true,
            className: 'dsh-glance-switch',
            onClick: () => props.onChange(!(props.checked === true)),
          },
          h('span', { className: 'dsh-glance-switch-thumb' }),
        );
      }

      function FieldErrors(props) {
        if (!props.errors || props.errors.length === 0) return null;
        return h(
          'div',
          { className: 'dsh-glance-field-error' },
          props.errors.map((error, index) =>
            h('div', { key: index }, error && error.message ? error.message : String(error)),
          ),
        );
      }

      // 色彩深度徽标：挂在选中的配色卡片上，标明当前按 Base24 还是 Base16 取色，点一下切换。
      // 方案本身只有 16 色时两种深度取色结果相同，徽标转为只读的「16 色」。
      function DepthBadge(props) {
        const text = props.locked
          ? t('ui.theme.depth.fixed16')
          : props.base24
            ? t('ui.theme.depth.base24')
            : t('ui.theme.depth.base16');
        return h(
          'button',
          {
            type: 'button',
            className: `dsh-glance-depth${props.base24 ? '' : ' is-base16'}`,
            'data-glance-depth': props.locked ? 'fixed16' : props.base24 ? 'base24' : 'base16',
            disabled: props.locked,
            'aria-label': props.locked
              ? text
              : t('ui.theme.depth.toggle', {
                  current: text,
                  next: props.base24 ? t('ui.theme.depth.base16') : t('ui.theme.depth.base24'),
                }),
            title: props.locked ? text : t('schema.theme.variant.note'),
            onClick: event => {
              // 卡片自己也是可点的（选中该方案）；点徽标只切换深度。
              event.stopPropagation();
              props.onToggle();
            },
          },
          h(Icon, { name: 'layers', layers: props.locked || !props.base24 ? 2 : 3 }),
          text,
        );
      }

      function RangeField(props) {
        const min = Number.isFinite(Number(props.min)) ? Number(props.min) : 0;
        const max = Number.isFinite(Number(props.max)) ? Number(props.max) : 100;
        const value = Number.isFinite(Number(props.value)) ? Number(props.value) : min;
        const percent = max === min ? 0 : Math.max(0, Math.min(100, ((value - min) / (max - min)) * 100));
        const labelId = `${props.id}-label`;
        const display = typeof props.display === 'string' ? props.display : String(value);
        return h(
          'div',
          { className: `dsh-glance-slider${props.embedded ? ' is-embedded' : ''}` },
          h(
            'div',
            { className: 'dsh-glance-slider-head' },
            h(
              'div',
              { className: 'dsh-glance-label-line' },
              h('label', { id: labelId, className: 'dsh-glance-label', htmlFor: props.id }, props.label),
              props.badge ? h(StatusTag, { hot: props.badge.hot, readOnly: props.badge.readOnly }) : null,
            ),
            h('output', { className: 'dsh-glance-value', htmlFor: props.id }, display),
          ),
          h('input', {
            id: props.id,
            className: 'dsh-glance-range',
            type: 'range',
            min,
            max,
            step: props.step === undefined ? 1 : props.step,
            value,
            disabled: props.disabled === true,
            style: { '--glance-fill': `${percent}%` },
            'aria-valuetext': props.ariaValueText || display,
            onChange: event => props.onChange(Number(event.target.value)),
          }),
          props.ticks && props.ticks.length > 0
            ? h(
                'div',
                { className: 'dsh-glance-ticks', 'aria-hidden': 'true' },
                props.ticks.map((tick, index) => {
                  const last = props.ticks.length - 1;
                  const at = last === 0 ? 0 : (index / last) * 100;
                  return h(
                    'span',
                    {
                      key: index,
                      style: {
                        left: `${at}%`,
                        transform: index === 0 ? 'none' : index === last ? 'translateX(-100%)' : 'translateX(-50%)',
                      },
                    },
                    tick,
                  );
                }),
              )
            : null,
          props.presets && props.presets.length > 0
            ? h(
                'div',
                { className: 'dsh-glance-presets' },
                props.presets.map(preset =>
                  h(
                    'button',
                    {
                      key: preset.label,
                      type: 'button',
                      className: `dsh-glance-chip${preset.active ? ' is-active' : ''}`,
                      disabled: props.disabled === true,
                      onClick: preset.onClick,
                    },
                    preset.label,
                  ),
                ),
              )
            : null,
          props.note ? h('div', { className: 'dsh-glance-note' }, props.note) : null,
          h(FieldErrors, { errors: props.errors }),
        );
      }

      function AppearanceSettings(props) {
        const { usePreference, setThemePreference } = props || {};
        const preference =
          typeof usePreference === 'function' ? usePreference(value => value) : 'system';
        const [phase, setPhase] = useState('boot');
        const [i18nErrorStatus, setI18nErrorStatus] = useState(null);
        const [loadError, setLoadError] = useState('');
        const [config, setConfig] = useState(null);
        const [schema, setSchema] = useState([]);
        const [errors, setErrors] = useState([]);
        // 自动保存对外只暴露三种状态：保存中、已保存（片刻后隐去）、保存失败。
        const [saveState, setSaveState] = useState({ status: 'idle' });

        useEffect(() => {
          ensureStyle();
        }, []);

        // 配色即时预览：草稿一变就下发；离开设置页时把没保存的预览还原成已保存的配色。
        const draftTheme = config ? config.theme : null;
        useEffect(() => {
          // 配置还没读到（或读失败）时不动主题，免得打开设置页的瞬间闪回 DSH 默认配色。
          if (draftTheme) applyTheme(draftTheme);
        }, [draftTheme]);
        useEffect(
          () => () => {
            applyTheme(savedTheme);
          },
          [],
        );

        const load = useCallback(async () => {
          setPhase('loading');
          setLoadError('');
          setErrors([]);
          try {
            const response = await fetch(configUrl(), {
              method: 'GET',
              headers: { ...localeHeaders() },
            });
            const data = await readJson(response);
            if (!response.ok) {
              throw new Error(
                formatErrors(data && data.errors) ||
                  t('ui.error.request_failed', { status: response.status }),
              );
            }
            if (!data || data.ok !== true) {
              throw new Error(formatErrors(data && data.errors) || t('ui.error.invalid_response'));
            }
            latest.current.config = data.config;
            setConfig(data.config);
            savedTheme = data.config.theme;
            setSchema(Array.isArray(data.schema) ? data.schema : []);
            setPhase('ready');
          } catch (error) {
            setLoadError(error && error.message ? error.message : String(error));
            setPhase('error');
          }
        }, []);

        useEffect(() => {
          let cancelled = false;
          (async () => {
            const result = await ensureI18n();
            if (cancelled) return;
            if (!result.ok) {
              const status =
                result.error && Number.isInteger(result.error.status) ? result.error.status : null;
              setI18nErrorStatus(status);
              setPhase('i18n_error');
              return;
            }
            await load();
          })();
          return () => {
            cancelled = true;
          };
        }, [load]);

        const retryI18n = useCallback(async () => {
          setI18nErrorStatus(null);
          setPhase('boot');
          const result = await ensureI18n({ force: true });
          if (!result.ok) {
            const status =
              result.error && Number.isInteger(result.error.status) ? result.error.status : null;
            setI18nErrorStatus(status);
            setPhase('i18n_error');
            return;
          }
          await load();
        }, [load]);

        // 自动保存：每次改动给 edited 加一，保存成功的应答回来时把 saved 记到提交时的版本。
        const latest = useRef({ config: null, schema: [] });
        const saveCtl = useRef({
          timer: null,
          inflight: false,
          again: false,
          edited: 0,
          saved: 0,
        });
        const mounted = useRef(true);
        latest.current = { config, schema };

        // 同一时刻只放一个保存请求在途：两个请求并发写同一个配置文件，后发的可能先落盘。
        // silent 用于离开设置页时的收尾提交——那时已经没有人看保存状态了。
        const persist = useCallback(async silent => {
          const ctl = saveCtl.current;
          if (ctl.inflight) {
            ctl.again = true;
            return;
          }
          const current = latest.current;
          if (!current.config || ctl.edited === ctl.saved) return;
          const announce = next => {
            if (!silent && mounted.current) setSaveState(next);
          };
          const submitted = ctl.edited;
          ctl.inflight = true;
          announce({ status: 'saving' });
          try {
            const response = await fetch(configUrl(), {
              method: 'POST',
              headers: {
                'content-type': 'application/json',
                ...localeHeaders(),
              },
              body: JSON.stringify({
                config: prepareConfigForSubmit(current.config, current.schema),
              }),
            });
            const data = await readJson(response);
            if (!response.ok) {
              announce({
                status: 'error',
                text:
                  formatErrors(data && data.errors) ||
                  t('ui.error.save_http_failed', { status: response.status }),
              });
              return;
            }
            if (!data || data.ok !== true) {
              if (!silent) {
                setErrors(
                  data && Array.isArray(data.errors) && data.errors.length > 0
                    ? data.errors
                    : [{ field: '', message: t('ui.error.save_failed') }],
                );
              }
              announce({ status: 'error', text: t('ui.error.save_failed') });
              return;
            }
            ctl.saved = submitted;
            savedTheme = data.config.theme;
            // 保存期间用户又改了别的字段：不能拿服务端结果盖掉那些改动，它们由下一轮保存带上。
            if (ctl.edited === submitted) {
              latest.current.config = data.config;
              if (!silent) setConfig(data.config);
            }
            if (!silent) setErrors([]);
            announce({ status: 'saved' });
          } catch (error) {
            announce({
              status: 'error',
              text: t('ui.error.save_exception', {
                error: error && error.message ? error.message : String(error),
              }),
            });
          } finally {
            ctl.inflight = false;
            if (ctl.again) {
              ctl.again = false;
              persist(silent);
            }
          }
        }, []);

        // 「已保存」只在标题旁停一小会儿。
        useEffect(() => {
          if (saveState.status !== 'saved') return undefined;
          const timer = setTimeout(() => setSaveState({ status: 'idle' }), 1600);
          return () => clearTimeout(timer);
        }, [saveState]);

        // 离开设置页时把还挂在定时器上的改动立刻写掉。
        useEffect(() => {
          mounted.current = true;
          return () => {
            mounted.current = false;
            const ctl = saveCtl.current;
            if (ctl.timer) {
              clearTimeout(ctl.timer);
              ctl.timer = null;
              if (!ctl.inflight) persist(true);
            }
          };
        }, [persist]);

        // delay：滑块、文本这类连续输入等用户停手再存；开关、选择立刻存。
        const updateField = useCallback(
          (entry, value, delay = 0) => {
            const name = keyName(entry);
            if (entry.key === 'main_window.opacity') updateShellBgAlpha(value);
            const ctl = saveCtl.current;
            setConfig(previous => {
              if (!previous) return previous;
              return {
                ...previous,
                [entry.section]: { ...(previous[entry.section] || {}), [name]: value },
              };
            });
            setErrors(previous => previous.filter(error => !error || error.field !== entry.key));
            ctl.edited += 1;
            if (ctl.timer) clearTimeout(ctl.timer);
            ctl.timer = setTimeout(() => {
              ctl.timer = null;
              persist();
            }, delay);
          },
          [persist],
        );

        // 外观项的第一个子节点是标题，放在首位可供宿主壳层按需隐藏。
        const appearanceTitle = currentMessages !== null ? t('ui.appearance.title') : '';
        const rootTitle = h('h3', { className: 'dsh-glance-appearance-title' }, appearanceTitle);
        const cubeRow = h(
          'div',
          {
            className: 'dsh-glance-pref',
            role: 'group',
            'aria-label': appearanceTitle === '' ? undefined : appearanceTitle,
          },
          PREFERENCE_CUBES.map(cube =>
            h(
              'button',
              {
                key: cube.id,
                type: 'button',
                className: `dsh-glance-pref-cube${preference === cube.id ? ' is-selected' : ''}`,
                'aria-pressed': preference === cube.id,
                'data-glance-preference': cube.id,
                onClick: () => {
                  if (typeof setThemePreference === 'function') setThemePreference(cube.id);
                },
              },
              h(Icon, { name: cube.id }),
              currentMessages !== null ? cube.label() : '',
            ),
          ),
        );
        const shell = (...children) =>
          h('div', { className: 'dsh-glance-appearance' }, rootTitle, cubeRow, ...children);

        if (phase === 'i18n_error') {
          return shell(
            h(
              'div',
              { className: 'dsh-glance-actions' },
              h('span', { className: 'dsh-glance-path' }, 'dsh-glance'),
              i18nErrorStatus !== null
                ? h('span', { className: 'dsh-glance-path' }, `HTTP ${i18nErrorStatus}`)
                : null,
              h(
                'button',
                {
                  type: 'button',
                  className: 'dsh-glance-btn is-outline',
                  'aria-label': 'dsh-glance',
                  onClick: retryI18n,
                },
                h(Icon, { name: 'retry' }),
              ),
            ),
          );
        }

        if (phase === 'boot' || currentMessages === null) {
          return shell(
            h(
              'div',
              { className: 'dsh-glance-loading', role: 'status', 'aria-busy': 'true' },
              h('span', { className: 'dsh-glance-spinner', 'aria-hidden': 'true' }),
            ),
          );
        }

        // 改动落盘的回执：保存中转圈、成功打勾并片刻后隐去、失败常驻直到下一次保存成功。
        let saveIndicator = null;
        if (saveState.status === 'saving') {
          saveIndicator = h(
            'span',
            { className: 'dsh-glance-save-state', role: 'status' },
            h('span', { className: 'dsh-glance-spinner', 'aria-hidden': 'true' }),
            t('ui.action.saving'),
          );
        } else if (saveState.status === 'saved') {
          saveIndicator = h(
            'span',
            { className: 'dsh-glance-save-state', role: 'status' },
            h(Icon, { name: 'check' }),
            t('ui.notice.saved'),
          );
        } else if (saveState.status === 'error') {
          saveIndicator = h(
            'span',
            { className: 'dsh-glance-save-state is-error', role: 'alert' },
            saveState.text,
          );
        }

        const header = h(
          'div',
          { className: 'dsh-glance-appearance-head' },
          h('h3', { className: 'dsh-glance-section-title' }, t('ui.style.title')),
          saveIndicator,
        );

        if (phase === 'loading') {
          return shell(
            header,
            h('div', { className: 'dsh-glance-loading' }, t('ui.loading.config')),
          );
        }

        if (phase === 'error') {
          return shell(
            header,
            h(
              'div',
              { className: 'dsh-glance-alert is-error' },
              h('strong', {}, t('ui.error.load_title')),
              h('div', {}, loadError),
            ),
            h(
              'div',
              { className: 'dsh-glance-actions' },
              h(
                'button',
                { type: 'button', className: 'dsh-glance-btn is-primary', onClick: load },
                t('ui.action.retry'),
              ),
            ),
          );
        }

        const entries = Array.isArray(schema) ? schema : [];
        const entriesByKey = new Map();
        for (const entry of entries) {
          if (entry && typeof entry.key === 'string') entriesByKey.set(entry.key, entry);
        }
        const valueOf = key => {
          const entry = entriesByKey.get(key);
          if (!entry || !config) return undefined;
          const name = keyName(entry);
          return config[entry.section] ? config[entry.section][name] : undefined;
        };
        const setValue = (key, value, delay) => {
          const entry = entriesByKey.get(key);
          if (entry) updateField(entry, value, delay);
        };
        const errorsByField = new Map();
        const topErrors = [];
        const knownKeys = new Set(entries.map(entry => entry.key));
        for (const error of errors) {
          if (!error || typeof error.message !== 'string') continue;
          if (typeof error.field === 'string' && knownKeys.has(error.field)) {
            if (!errorsByField.has(error.field)) errorsByField.set(error.field, []);
            errorsByField.get(error.field).push(error);
          } else {
            topErrors.push(error);
          }
        }

        const blurEntry = entriesByKey.get('main_window.blur');
        const radiusEntry = entriesByKey.get('main_window.blur_radius');
        const opacityEntry = entriesByKey.get('main_window.opacity');
        const transparentEntry = entriesByKey.get('main_window.inject_transparent_css');
        const blurOn = valueOf('main_window.blur') === true;
        const blurRadius = Number.isFinite(Number(valueOf('main_window.blur_radius')))
          ? Number(valueOf('main_window.blur_radius'))
          : 20;
        const opacityValue = Number(valueOf('main_window.opacity'));
        const opacity = Number.isFinite(opacityValue) ? opacityValue : 0.9;
        const previewBlur = blurOn ? Math.min(blurRadius, 48) * 0.7 : 0;

        const paletteEntry = entriesByKey.get('theme.palette');
        const variantEntry = entriesByKey.get('theme.variant');
        const customColorsEntry = entriesByKey.get('theme.custom_colors');
        const paletteId = typeof valueOf('theme.palette') === 'string' ? valueOf('theme.palette') : 'dsh';
        const useBase24 = valueOf('theme.variant') !== 'base16';
        const customColors = parseCustomColors(valueOf('theme.custom_colors'));
        // 只有 16 色的方案按哪种深度取色结果都一样，深度徽标对它只读。
        const depthLocked =
          paletteId === 'custom'
            ? customColors !== null && colorCount(valueOf('theme.custom_colors')) === 16
            : Boolean(SCHEMES[paletteId]) && SCHEMES[paletteId].colors.length === 16;
        // 色卡与编辑器用的 24 色：预设取方案本身，自定义取已填的色，没填时以 DSH 默认为起点。
        const schemeFor = id =>
          id === 'custom' && customColors !== null
            ? customColors
            : schemeColors(SCHEMES[id] ? SCHEMES[id].colors : SCHEMES.dsh.colors);
        const choosePalette = next => {
          // 切到自定义时带上当前配色的副本，用户只需微调。
          if (next === 'custom' && customColors === null && customColorsEntry) {
            updateField(customColorsEntry, JSON.stringify(schemeFor(paletteId)));
          }
          updateField(paletteEntry, next);
        };
        const updateSlot = (slot, color) => {
          const next = schemeFor('custom').slice();
          next[slot] = color;
          updateField(customColorsEntry, JSON.stringify(next), 400);
        };

        const renderSwitchRow = opts =>
          h(
            'div',
            { className: 'dsh-glance-row dsh-glance-row-inline' },
            h(
              'div',
              { className: 'dsh-glance-row-copy' },
              h(
                'div',
                { className: 'dsh-glance-label-line' },
                h('span', { className: 'dsh-glance-label' }, opts.label),
                opts.tag !== false
                  ? h(StatusTag, { hot: opts.hot === true, readOnly: opts.readOnly === true })
                  : null,
              ),
              opts.description ? h('div', { className: 'dsh-glance-desc' }, opts.description) : null,
              h(FieldErrors, { errors: opts.errors || [] }),
            ),
            h(Switch, {
              checked: opts.checked === true,
              disabled: opts.disabled === true,
              label: opts.label,
              name: opts.name,
              onChange: opts.onChange,
            }),
          );

        return shell(
          header,
          topErrors.length > 0
            ? h(
                'div',
                { className: 'dsh-glance-alert is-error' },
                h('strong', {}, t('ui.error.validation_summary')),
                topErrors.map((error, index) => h('div', { key: index }, error.message)),
              )
            : null,
          h(
            'div',
            { className: 'dsh-glance-body', 'data-glance-section': 'style' },
            h(
              'div',
              { className: 'dsh-glance-card' },
              blurEntry
                ? renderSwitchRow({
                    label: t('ui.blur.enable_label'),
                    description: t('ui.blur.enable_description'),
                    checked: blurOn,
                    disabled: blurEntry.readOnly === true,
                    hot: false,
                    name: 'main_window.blur',
                    errors: errorsByField.get('main_window.blur') || [],
                    onChange: next => setValue('main_window.blur', next),
                  })
                : null,
              h(
                'div',
                { className: 'dsh-glance-row' },
                h(
                  'div',
                  { className: `dsh-glance-preview${blurOn ? '' : ' is-off'}` },
                  h('span', { className: 'dsh-glance-preview-orb is-a' }),
                  h('span', { className: 'dsh-glance-preview-orb is-b' }),
                  h('span', { className: 'dsh-glance-preview-orb is-c' }),
                  h('span', { className: 'dsh-glance-preview-stripe' }),
                  h(
                    'div',
                    {
                      className: `dsh-glance-preview-pane${blurOn ? '' : ' is-off'}`,
                      style: {
                        backdropFilter: `blur(${previewBlur}px)`,
                        WebkitBackdropFilter: `blur(${previewBlur}px)`,
                      },
                    },
                    h(
                      'span',
                      { className: 'dsh-glance-preview-title' },
                      blurOn
                        ? t('ui.blur.preview_on', { radius: blurRadius })
                        : t('ui.blur.preview_off'),
                    ),
                    h('span', { className: 'dsh-glance-preview-bar' }),
                    h('span', { className: 'dsh-glance-preview-bar is-short' }),
                  ),
                ),
                h(
                  'div',
                  { className: 'dsh-glance-preview-caption' },
                  t('ui.blur.preview_caption'),
                ),
              ),
              radiusEntry
                ? h(
                    'div',
                    { className: 'dsh-glance-row' },
                    h(RangeField, {
                      id: 'dsh-glance-main_window-blur_radius',
                      label: t('ui.blur.radius_label'),
                      badge: { hot: radiusEntry.hot === true },
                      value: blurRadius,
                      min: radiusEntry.min === undefined ? 0 : radiusEntry.min,
                      max: radiusEntry.max === undefined ? 128 : radiusEntry.max,
                      step: 1,
                      display: t('ui.unit.px', { value: blurRadius }),
                      ticks: ['0', '32', '64', '96', '128'],
                      disabled: radiusEntry.readOnly === true,
                      presets: BLUR_PRESETS.map(preset => ({
                        label: t('ui.blur.preset_button', {
                          label: preset.label(),
                          value: preset.value,
                        }),
                        active: blurRadius === preset.value,
                        onClick: () => setValue('main_window.blur_radius', preset.value),
                      })),
                      note: t('ui.blur.radius_note'),
                      errors: errorsByField.get('main_window.blur_radius') || [],
                      onChange: next => setValue('main_window.blur_radius', Math.round(next), 400),
                    }),
                  )
                : null,
              opacityEntry
                ? h(
                    'div',
                    { className: 'dsh-glance-row', 'data-glance-opacity': '' },
                    h(RangeField, {
                      id: 'dsh-glance-main_window-opacity',
                      label: t('schema.main_window.opacity.label'),
                      badge: { hot: opacityEntry.hot === true },
                      value: opacity,
                      min: opacityEntry.min === undefined ? 0 : opacityEntry.min,
                      max: opacityEntry.max === undefined ? 1 : opacityEntry.max,
                      step: 0.01,
                      display: t('ui.unit.percent', { value: Math.round(opacity * 100) }),
                      disabled: opacityEntry.readOnly === true,
                      errors: errorsByField.get('main_window.opacity') || [],
                      onChange: next =>
                        setValue('main_window.opacity', Math.round(next * 100) / 100, 250),
                    }),
                  )
                : null,
              transparentEntry
                ? renderSwitchRow({
                    label: t('schema.main_window.inject_transparent_css.label'),
                    description: t('schema.main_window.inject_transparent_css.note'),
                    checked: valueOf('main_window.inject_transparent_css') === true,
                    disabled: transparentEntry.readOnly === true,
                    hot: false,
                    name: 'main_window.inject_transparent_css',
                    errors: errorsByField.get('main_window.inject_transparent_css') || [],
                    onChange: next => setValue('main_window.inject_transparent_css', next),
                  })
                : null,
            ),
            paletteEntry
              ? h(
                  'div',
                  { className: 'dsh-glance-card', 'data-glance-theme': '' },
                  h(
                    'div',
                    { className: 'dsh-glance-row' },
                    h(
                      'div',
                      { className: 'dsh-glance-row-copy' },
                      h(
                        'div',
                        { className: 'dsh-glance-label-line' },
                        h('span', { className: 'dsh-glance-label' }, t('ui.theme.palette_label')),
                        h(StatusTag, { hot: true }),
                      ),
                      h('div', { className: 'dsh-glance-desc' }, t('ui.theme.palette_note')),
                    ),
                  ),
                  h(
                    'div',
                    {
                      className: 'dsh-glance-schemes',
                      role: 'radiogroup',
                      'aria-label': t('ui.theme.palette_label'),
                    },
                    paletteEntry.options.map(option => {
                      const { optionKeys } = paletteEntry;
                      const colors = schemeFor(option);
                      const selected = paletteId === option;
                      const name = t(optionKeys[option]);
                      return h(
                        // 卡片里嵌着可点的深度徽标，容器不能是 button（button 里不能再放交互元素）。
                        'div',
                        {
                          key: option,
                          role: 'radio',
                          tabIndex: 0,
                          'aria-checked': selected,
                          className: `dsh-glance-scheme${selected ? ' is-selected' : ''}`,
                          'data-glance-scheme': option,
                          onClick: () => choosePalette(option),
                          onKeyDown: event => {
                            if (event.target !== event.currentTarget) return;
                            if (event.key !== 'Enter' && event.key !== ' ') return;
                            event.preventDefault();
                            choosePalette(option);
                          },
                        },
                        h(
                          'span',
                          { className: 'dsh-glance-swatch', 'aria-hidden': 'true' },
                          SWATCH_SLOTS.map(slot =>
                            h('span', { key: slot, style: { background: colors[slot] } }),
                          ),
                        ),
                        h(
                          'span',
                          { className: 'dsh-glance-scheme-foot' },
                          h('span', { className: 'dsh-glance-scheme-name', title: name }, name),
                          selected && variantEntry
                            ? h(DepthBadge, {
                                base24: useBase24,
                                locked: depthLocked,
                                onToggle: () =>
                                  setValue('theme.variant', useBase24 ? 'base16' : 'base24'),
                              })
                            : h(
                                'span',
                                { className: 'dsh-glance-scheme-check' },
                                h(Icon, { name: 'check' }),
                              ),
                        ),
                      );
                    }),
                  ),
                  h(FieldErrors, { errors: errorsByField.get('theme.palette') || [] }),
                  variantEntry
                    ? h(FieldErrors, { errors: errorsByField.get('theme.variant') || [] })
                    : null,
                  paletteId === 'custom' && customColorsEntry
                    ? h(
                        'div',
                        { className: 'dsh-glance-custom', 'data-glance-theme-custom': '' },
                        h(
                          'div',
                          { className: 'dsh-glance-label-line' },
                          h('span', { className: 'dsh-glance-label' }, t('ui.theme.custom_label')),
                        ),
                        h('div', { className: 'dsh-glance-desc' }, t('ui.theme.custom_note')),
                        [
                          [
                            t('ui.theme.slot_group.gray'),
                            useBase24
                              ? [16, 17, 0, 1, 2, 3, 4, 5, 6, 7]
                              : [0, 1, 2, 3, 4, 5, 6, 7],
                          ],
                          [
                            t('ui.theme.slot_group.accent'),
                            useBase24
                              ? [8, 9, 10, 11, 12, 13, 14, 15, 18, 19, 20, 21, 22, 23]
                              : [8, 9, 10, 11, 12, 13, 14, 15],
                          ],
                        ].map(([groupTitle, slots]) =>
                          h(
                            'div',
                            { key: groupTitle, className: 'dsh-glance-slot-group' },
                            h('div', { className: 'dsh-glance-slot-group-title' }, groupTitle),
                            h(
                              'div',
                              { className: 'dsh-glance-slots' },
                              slots.map(slot =>
                                h(
                                  'label',
                                  { key: slot, className: 'dsh-glance-slot' },
                                  h('input', {
                                    type: 'color',
                                    value: hexColor(schemeFor('custom')[slot]),
                                    'aria-label': baseName(slot),
                                    onChange: event => updateSlot(slot, event.target.value),
                                  }),
                                  h('span', { className: 'dsh-glance-slot-name' }, baseName(slot)),
                                ),
                              ),
                            ),
                          ),
                        ),
                        h(FieldErrors, {
                          errors: errorsByField.get('theme.custom_colors') || [],
                        }),
                      )
                    : null,
                )
              : null,
          ),
        );
      }

      // 上游 dsh:// 协议目前只定义 dsh://open（前置主窗口）；本插件在 DSH WebUI 内扩展
      // dsh://session/<id> 深链，把会话切换接到 ctx.uiWorkspace.openSession，同时保留
      // window.__dshGlanceOpenSession 供旧版壳层直接调用。旧版 DSH 没有 uiWorkspace 服务时
      // 不注入，不抛错。
      function parseDshLink(raw) {
        if (typeof raw !== 'string') return null;
        const trimmed = raw.trim();
        if (trimmed === '') return null;
        let url;
        try {
          url = new URL(trimmed);
        } catch {
          return null;
        }
        if (url.protocol.toLowerCase() !== 'dsh:') return null;
        const host = (url.hostname || '').toLowerCase();
        if (host === 'open') {
          if (url.pathname.replace(/\/+$/, '') === '' && url.search === '') return { kind: 'open' };
          const session = url.searchParams.get('session');
          return session ? { kind: 'session', id: session } : null;
        }
        if (host === 'session') {
          const encoded = url.pathname.replace(/^\/+|\/+$/g, '');
          if (encoded === '') return null;
          let id;
          try {
            id = decodeURIComponent(encoded);
          } catch {
            id = encoded;
          }
          return id === '' ? null : { kind: 'session', id };
        }
        return null;
      }

      function installSessionOpener(ctx) {
        if (typeof ctx.inject !== 'function') return;
        ctx.inject(['uiWorkspace'], scope => {
          scope.effect(() => {
            const openSession = sessionId => {
              scope.uiWorkspace.openSession(sessionId);
            };
            const openUrl = rawUrl => {
              const link = parseDshLink(rawUrl);
              if (link === null) return false;
              if (link.kind === 'session') openSession(link.id);
              return true;
            };
            const onClick = event => {
              if (
                event.defaultPrevented ||
                event.button !== 0 ||
                event.metaKey ||
                event.ctrlKey ||
                event.shiftKey ||
                event.altKey
              ) {
                return;
              }
              const target = event.target;
              const anchor =
                target && typeof target.closest === 'function' ? target.closest('a[href]') : null;
              if (anchor === null) return;
              const link = parseDshLink(anchor.getAttribute('href'));
              if (link === null || link.kind !== 'session') return;
              event.preventDefault();
              openSession(link.id);
            };
            const doc = typeof document !== 'undefined' ? document : null;
            window.__dshGlanceOpenSession = openSession;
            window.__dshGlanceOpenUrl = openUrl;
            if (doc) doc.addEventListener('click', onClick, true);
            return () => {
              if (window.__dshGlanceOpenSession === openSession) delete window.__dshGlanceOpenSession;
              if (window.__dshGlanceOpenUrl === openUrl) delete window.__dshGlanceOpenUrl;
              if (doc) doc.removeEventListener('click', onClick, true);
            };
          }, 'dsh-glance: session opener');
        });
      }

      function apply(ctx) {
        if (typeof window !== 'undefined') installSessionOpener(ctx);
        const shellMode = hasShellMarker();
        if (hasBrowserRuntime()) {
          ensureI18n().catch(() => {});
          // 启动即套用已保存的配色；读不到配置时留到设置页加载再套。
          loadThemeFromServer()
            .then(data =>
              applyThemeWhenReady(
                data && data.config && data.config.theme,
                data && Array.isArray(data.schema) ? data.schema : null,
              ),
            )
            .catch(() => {});
        }
        themeRuntime = ctx.theme || null;
        if (themeRuntime) {
          ctx.effect(
            () => () => {
              if (themeDisposer) themeDisposer();
              themeDisposer = null;
              themeRuntime = null;
              clearAppearance();
            },
            'dsh-glance: theme layer',
          );
        }
        if (shellMode) {
          const theme = ctx.theme || null;
          if (
            theme &&
            typeof theme.overrideTokens === 'function' &&
            typeof ctx.effect === 'function'
          ) {
            ctx.effect(
              () => {
                const dispose = theme.overrideTokens('dsh-glance:shell', SHELL_TOKENS);
                return () => {
                  if (typeof dispose === 'function') dispose();
                };
              },
              'dsh-glance: shell tokens',
            );
          }
          if (typeof ctx.effect === 'function') {
            ctx.effect(() => installShellCoordinator(), 'dsh-glance: shell coordinator');
          }
        }
        // 扩展 DSH 自带的「外观」项（id: appearance）：以更低的 priority 遮蔽原注册，
        // 保留浅色/深色/跟随系统三开关，并在其后接上 dsh-glance 的界面样式与配色方案。
        // 这样 DSH 通用设置页（以及其他只渲染 appearance 项的宿主设置页）都会带上它。
        // 另用 preference 源把 DSH 主题偏好同步到三个开关；停用本插件时遮蔽自动解除。
        const preferenceSource = {
          getSnapshot: () => {
            const snapshot =
              themeRuntime && typeof themeRuntime.getTheme === 'function'
                ? themeRuntime.getTheme()
                : null;
            const preference = snapshot ? snapshot.preference : null;
            return preference === 'light' || preference === 'dark' || preference === 'system'
              ? preference
              : 'system';
          },
          subscribe: listener => {
            if (typeof ctx.on !== 'function') return () => {};
            const off = ctx.on('theme/change', () => listener());
            return typeof off === 'function' ? off : () => {};
          },
        };
        ctx.slots.inject('settings.general.item', function* () {
          yield ctx.slots.register(
            {
              name: 'settings.general.item',
              id: 'appearance',
              order: 10,
              priority: -1,
              inject: () => ({
                setThemePreference: preference => {
                  if (themeRuntime && typeof themeRuntime.setTheme === 'function') {
                    themeRuntime.setTheme(preference);
                  }
                },
                hooks: { preference: preferenceSource },
              }),
            },
            AppearanceSettings,
          );
        });
      }

      // 附加属性仅供单测直接校验主题映射；DSH 只消费 name/inject/apply，不影响契约。
      return {
        name: 'dsh-glance-plugin',
        inject: ['slots', 'theme'],
        apply,
        parseDshLink,
        SCHEMES,
        schemeColors,
        mapPalette,
        buildThemeOverrides,
        applyTheme,
      };
    };
  }
})();
