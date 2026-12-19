;(() => {
  window.__ModuleLoader__.load({ id: 'dsh-glance-plugin', factory: makeFactory() });

  function makeFactory() {
    return (require) => {
      const React = require('react');
      const h = React.createElement;
      const { useState, useEffect, useCallback } = React;

      // base16 预设（16 色，base00..base0F）。dark/light 各一套，按 body[data-ds-dark-theme] 选。
      // 颜色取自公开 base16 方案，作为 dsh-glance 自身配色模型，不来自 DSH 核心。
      const BASE16_PRESETS = {
        default: {
          dark: ['#151517', '#1b1b1c', '#2c2c2e', '#3b3b3f', '#adb2b8', '#f9fafb', '#7aaaff', '#b58aff', '#ff8a8a', '#ffb454', '#a5d6a7', '#5ed6ff', '#2e3440', '#6b7280', '#4b3b7c', '#8bcea0'],
          light: ['#ffffff', '#f9fafb', '#f1f3f5', '#e5e7eb', '#61666b', '#0f1115', '#4176e6', '#8b5cf6', '#dc2626', '#d97706', '#059669', '#0891b2', '#374151', '#9ca3af', '#0f766e', '#65a30d'],
        },
        nord: {
          dark: ['#2e3440', '#343c4a', '#434c5e', '#4c566a', '#b8c5d6', '#eceff4', '#88c0d0', '#81a1c1', '#bf616a', '#d08770', '#a3be8c', '#8fbcbb', '#5e81ac', '#7b88a1', '#3b4252', '#616e88'],
          light: ['#eceff4', '#e5e9f0', '#d8dee9', '#cbd5e1', '#4c566a', '#2e3440', '#375f85', '#5e81ac', '#bf616a', '#d08770', '#a3be8c', '#88c0d0', '#3b4252', '#7b88a1', '#434c5e', '#616e88'],
        },
        solarized: {
          dark: ['#002b36', '#073642', '#164450', '#586e75', '#a4b4b3', '#eee8d5', '#64b5c5', '#6c71c4', '#dc322f', '#cb4b16', '#859900', '#2aa198', '#268bd2', '#93a1a1', '#b58900', '#d33682'],
          light: ['#fdf6e3', '#eee8d5', '#e3dcc8', '#d3cbb4', '#4a5d62', '#073642', '#006c82', '#6c71c4', '#dc322f', '#cb4b16', '#859900', '#2aa198', '#268bd2', '#93a1a1', '#b58900', '#d33682'],
        },
        gruvbox: {
          dark: ['#282828', '#3c3836', '#504945', '#665c54', '#bdae93', '#ebdbb2', '#fabd2f', '#fe8019', '#fb4934', '#d79921', '#b8bb26', '#8ec07c', '#83a598', '#a89984', '#928374', '#d3869b'],
          light: ['#fbf1c7', '#ebdbb2', '#d5c4a1', '#bdae93', '#7c6f64', '#282828', '#b57614', '#af3a03', '#cc241d', '#d79921', '#98971a', '#458588', '#076678', '#665c54', '#928374', '#8f3f71'],
        },
        onedark: {
          dark: ['#282c34', '#31363f', '#3f4451', '#4f5666', '#abb2bf', '#abb2bf', '#61afef', '#c678dd', '#e06c75', '#d19a66', '#98c379', '#56b6c2', '#61afef', '#5c6370', '#353b45', '#e5c07b'],
          light: ['#fafafa', '#f0f0f0', '#e6e6e6', '#dcdcdc', '#7f848e', '#383a42', '#4078f2', '#a626a4', '#e45649', '#b75124', '#50a14f', '#0184bc', '#4078f2', '#7f848e', '#e5e5e6', '#986801'],
        },
        github: {
          dark: ['#0d1117', '#010409', '#151b23', '#3d444d', '#9198a1', '#f0f6fc', '#4493f8', '#d2a8ff', '#f85149', '#d29922', '#3fb950', '#58a6ff', '#4493f8', '#9198a1', '#212830', '#bc8cff'],
          light: ['#ffffff', '#f6f8fa', '#f6f8fa', '#d1d9e0', '#59636e', '#1f2328', '#0969da', '#8250df', '#cf222e', '#9a6700', '#1a7f37', '#0969da', '#0969da', '#59636e', '#f6f8fa', '#8250df'],
        },
      };

      // base16(base00..base0F) → DSH 真实 alias token，蓝本为上游 appearanceTokens。
      // 每套 optional border 取 base03，对应 border-l1..l4。
      const THEME_ALIAS_TOKENS = [
        ['--dsw-specific-sidebar-fill', 1],
        ['--dsw-alias-bg-layer-1', 1],
        ['--dsw-alias-bg-layer-2', 2],
        ['--dsw-alias-bg-layer-3', 2],
        ['--dsw-alias-bg-module-platform', 2],
        ['--dsw-alias-bg-overlay', 1],
        ['--dsw-alias-label-primary', 5],
        ['--dsw-alias-label-secondary', 4],
        ['--dsw-alias-label-tertiary', 4],
        ['--dsw-alias-label-caption', 4],
        ['--dsw-alias-state-business-primary', 6],
        ['--dsw-alias-link', 6],
        ['--dsw-alias-border-l1', 3],
        ['--dsw-alias-border-l2', 3],
        ['--dsw-alias-border-l3', 3],
        ['--dsw-alias-border-l4', 3],
      ];

      function colorsForTheme(theme) {
        if (!theme) return null;
        if (theme.palette === 'custom') {
          if (typeof theme.custom_colors !== 'string' || theme.custom_colors === '') return null;
          try {
            const colors = JSON.parse(theme.custom_colors);
            return Array.isArray(colors) && colors.length === 16 ? colors : null;
          } catch {
            return null;
          }
        }
        const preset = BASE16_PRESETS[theme.palette] || BASE16_PRESETS.default;
        const dark = typeof document !== 'undefined' && document.body && document.body.hasAttribute('data-ds-dark-theme');
        return preset[dark ? 'dark' : 'light'];
      }

      // 纯函数：把一组 16 色映射为 body.style 上的 --dsw-alias-* 与 --base00..--base0F 声明。
      // 抽成可测接口挂在 plugin 返回对象上，供 client.test.mjs 直接校验颜色值与 CSS 输出。
      function buildThemeStyleCss(colors) {
        if (!Array.isArray(colors) || colors.length !== 16) return '';
        const declarations = [`--base00: ${colors[0]}`];
        for (let index = 1; index < 16; index += 1) {
          declarations.push(`--base${index.toString(16).toUpperCase().padStart(2, '0')}: ${colors[index]}`);
        }
        for (const [token, slot] of THEME_ALIAS_TOKENS) {
          declarations.push(`${token}: ${colors[slot]}`);
        }
        // canvas（base00）不写 --dsw-specific-canvas：透明页由原生 CSS 控制，避免盖住毛玻璃。
        return declarations.join('; ');
      }

      const CSS_TEXT = `
.dsh-glance-settings{
  --glance-accent:var(--dsw-alias-brand-primary,var(--dsw-alias-state-business-primary,var(--base0D,#4176e6)));
  --glance-label:var(--dsw-alias-label-primary,var(--base05,inherit));
  --glance-secondary:var(--dsw-alias-label-secondary,var(--dsw-alias-label-tertiary,var(--base04,#6b7280)));
  --glance-tertiary:var(--dsw-alias-label-tertiary,var(--base04,#6b7280));
  --glance-card-bg:var(--dsw-alias-settings-card-fill,var(--dsw-alias-bg-layer-2,var(--base02,transparent)));
  --glance-card-stroke:var(--dsw-alias-settings-card-stroke,var(--dsw-alias-border-l4,var(--base03,rgba(127,127,127,.28))));
  --glance-border:var(--dsw-alias-border-l2,var(--base03,rgba(127,127,127,.24)));
  --glance-field-border:var(--dsw-alias-border-l4,var(--base03,rgba(127,127,127,.4)));
  --glance-field-bg:var(--dsw-alias-bg-layer-3,var(--dsw-alias-bg-layer-1,var(--base01,transparent)));
  --glance-track:var(--dsw-alias-bg-layer-4,var(--base02,rgba(127,127,127,.24)));
  --glance-hover:var(--dsw-alias-interactive-bg-hover,var(--base02,rgba(127,127,127,.1)));
  --glance-radius-card:var(--dsw-radius-xl,20px);
  --glance-radius-md:var(--dsw-radius-md,12px);
  --glance-radius-sm:var(--dsw-radius-sm,8px);
  display:flex;flex-direction:column;gap:20px;width:100%;min-width:0;padding:8px 0 24px;
  color:var(--glance-label);font-size:13px;line-height:20px;
}
.dsh-glance-header{display:flex;align-items:flex-start;justify-content:space-between;gap:12px;flex-wrap:wrap}
.dsh-glance-heading{display:flex;flex-direction:column;gap:3px;min-width:0}
.dsh-glance-title{margin:0;font-size:18px;line-height:28px;font-weight:500;color:var(--glance-label)}
.dsh-glance-path{color:var(--glance-secondary);font-size:12px;line-height:18px;overflow-wrap:anywhere}
.dsh-glance-loading{display:flex;align-items:center;padding:16px 0;color:var(--glance-tertiary)}
.dsh-glance-spinner{display:inline-block;width:14px;height:14px;border:2px solid var(--glance-border);border-top-color:var(--glance-accent);border-radius:50%;animation:dsh-glance-spin .8s linear infinite}
@keyframes dsh-glance-spin{to{transform:rotate(360deg)}}
.dsh-glance-group{display:flex;flex-direction:column;gap:10px;min-width:0}
.dsh-glance-group-head{display:flex;align-items:center;gap:6px;min-height:22px}
.dsh-glance-group-icon{display:inline-flex;align-items:center;justify-content:center;width:18px;height:18px;color:var(--glance-secondary)}
.dsh-glance-group-title{margin:0;font-size:13px;line-height:22px;font-weight:500;color:var(--glance-label)}
.dsh-glance-group-hint{margin-left:4px;font-size:12px;line-height:18px;color:var(--glance-tertiary)}
.dsh-glance-card{min-width:0;padding:0 16px;border:0.5px solid var(--glance-card-stroke);border-radius:var(--glance-radius-card);background:var(--glance-card-bg)}
.dsh-glance-row{padding:14px 0}
.dsh-glance-row + .dsh-glance-row{border-top:0.5px solid var(--glance-border)}
.dsh-glance-row-inline{display:flex;align-items:center;gap:14px;justify-content:space-between}
.dsh-glance-row-copy{display:flex;flex-direction:column;gap:3px;min-width:0;flex:1}
.dsh-glance-label-line{display:flex;align-items:center;gap:6px;flex-wrap:wrap;min-width:0}
.dsh-glance-label{font-size:13px;line-height:20px;font-weight:500;color:var(--glance-label)}
.dsh-glance-desc{margin:0;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-tag{flex:none;padding:0 6px;border:0.5px solid var(--glance-border);border-radius:999px;font-size:11px;line-height:16px;font-weight:400;color:var(--glance-secondary);background:transparent}
.dsh-glance-tag.is-hot{border-color:var(--glance-field-border);color:var(--glance-label);background:var(--glance-track)}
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
.dsh-glance-preview-caption{margin:0 0 14px;font-size:11px;line-height:16px;color:var(--glance-secondary)}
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
.dsh-glance-pets{display:grid;grid-template-columns:repeat(auto-fill,minmax(170px,1fr));gap:8px;padding:2px 0 4px}
.dsh-glance-pet{box-sizing:border-box;display:flex;align-items:center;gap:10px;min-width:0;padding:9px 10px;border:0.5px solid var(--glance-field-border);border-radius:var(--glance-radius-md);background:var(--glance-field-bg);color:var(--glance-label);font:inherit;text-align:left;cursor:pointer}
.dsh-glance-pet:hover{background:var(--glance-hover)}
.dsh-glance-pet.is-selected{border-color:var(--glance-accent);box-shadow:inset 0 0 0 1px var(--glance-accent);background:color-mix(in srgb,var(--glance-accent) 7%,var(--glance-field-bg))}
.dsh-glance-pet:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-pet-mark{display:inline-flex;align-items:center;justify-content:center;flex:none;width:30px;height:30px;border-radius:50%;corner-shape:round;background:color-mix(in srgb,var(--glance-accent) 12%,transparent);color:var(--glance-accent)}
.dsh-glance-pet-mark.is-initial{font-size:14px;font-weight:600;line-height:18px}
.dsh-glance-pet-copy{display:flex;flex-direction:column;gap:1px;min-width:0;flex:1}
.dsh-glance-pet-name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:13px;line-height:18px;font-weight:500}
.dsh-glance-pet-meta{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:11px;line-height:16px;color:var(--glance-secondary)}
.dsh-glance-pet-check{display:inline-flex;flex:none;color:var(--glance-accent);opacity:0}
.dsh-glance-pet.is-selected .dsh-glance-pet-check{opacity:1}
.dsh-glance-empty{margin:2px 0 6px;padding:10px 12px;border:0.5px dashed var(--glance-border);border-radius:var(--glance-radius-md);color:var(--glance-tertiary);font-size:12px;line-height:18px}
.dsh-glance-detail-link{display:inline-flex;align-items:center;gap:5px;margin:4px 0 2px;padding:4px 0;border:0;background:none;color:var(--glance-accent);font:inherit;font-size:12px;line-height:18px;cursor:pointer}
.dsh-glance-detail-link:hover{text-decoration:underline}
.dsh-glance-detail-link:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:2px;border-radius:4px}
.dsh-glance-flow{padding:2px 0 6px}
.dsh-glance-flow-steps{display:flex;align-items:center;gap:10px}
.dsh-glance-flow-node{display:inline-flex;align-items:center;gap:6px;flex:none;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-flow-node.is-end{color:var(--glance-label)}
.dsh-glance-flow-rail{position:relative;flex:1;height:6px;min-width:24px;border-radius:999px;background:var(--glance-track);overflow:hidden}
.dsh-glance-flow-rail-fill{position:absolute;inset:0;border-radius:999px;background:linear-gradient(90deg,var(--glance-accent),color-mix(in srgb,var(--glance-accent) 45%,transparent));opacity:1;transition:opacity .15s ease}
.dsh-glance-flow.is-off .dsh-glance-flow-rail-fill{opacity:.25}
.dsh-glance-flow-caption{margin-top:7px;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-attribution{margin-top:2px;padding:10px 0 12px;border-top:0.5px solid var(--glance-border);font-size:11px;line-height:16px;color:var(--glance-secondary)}
.dsh-glance-link{color:var(--glance-accent);text-decoration:none}
.dsh-glance-link:hover{text-decoration:underline}
.dsh-glance-advanced{display:flex;flex-direction:column;gap:10px;min-width:0}
.dsh-glance-advanced-toggle{box-sizing:border-box;display:flex;align-items:center;gap:10px;width:100%;padding:11px 14px;border:0.5px solid var(--glance-card-stroke);border-radius:var(--glance-radius-md);background:var(--glance-card-bg);color:var(--glance-label);font:inherit;text-align:left;cursor:pointer}
.dsh-glance-advanced-toggle:hover{background:var(--glance-hover)}
.dsh-glance-advanced-toggle:focus-visible{outline:2px solid color-mix(in srgb,var(--glance-accent) 55%,transparent);outline-offset:1px}
.dsh-glance-advanced-chevron{display:inline-flex;flex:none;color:var(--glance-secondary);transition:transform 120ms ease}
.dsh-glance-advanced-toggle[aria-expanded="true"] .dsh-glance-advanced-chevron{transform:rotate(90deg)}
.dsh-glance-advanced-copy{display:flex;flex-direction:column;gap:2px;min-width:0;flex:1}
.dsh-glance-advanced-title{font-size:13px;line-height:20px;font-weight:500}
.dsh-glance-advanced-sub{font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-advanced-count{flex:none;font-size:11px;line-height:16px;color:var(--glance-secondary)}
.dsh-glance-advanced-body{display:flex;flex-direction:column;gap:18px;padding:2px 0 2px}
.dsh-glance-adv-group{display:flex;flex-direction:column;gap:7px;min-width:0}
.dsh-glance-adv-title{margin:0;font-size:12px;line-height:18px;font-weight:500;color:var(--glance-secondary)}
.dsh-glance-adv-card{min-width:0;padding:0 16px;border:0.5px solid var(--glance-card-stroke);border-radius:var(--glance-radius-card);background:var(--glance-card-bg)}
.dsh-glance-field{display:flex;flex-direction:row;align-items:center;justify-content:space-between;gap:16px;min-width:0;padding:12px 0}
.dsh-glance-field + .dsh-glance-field{border-top:0.5px solid var(--glance-border)}
.dsh-glance-field-copy{display:flex;flex-direction:column;gap:2px;min-width:0;flex:1}
.dsh-glance-field-head-top{display:flex;align-items:center;gap:6px;flex-wrap:wrap;min-width:0}
.dsh-glance-field-control{display:flex;align-items:center;justify-content:flex-end;flex:0 0 auto;max-width:45%;min-width:0}
.dsh-glance-field-label{font-size:13px;line-height:20px;font-weight:500;color:var(--glance-label)}
.dsh-glance-key{font-size:11px;line-height:16px;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-weight:400;color:var(--glance-secondary)}
.dsh-glance-field-note{margin:0;font-size:12px;line-height:18px;color:var(--glance-secondary)}
.dsh-glance-input{box-sizing:border-box;width:100%;max-width:420px;height:34px;padding:0 10px;border:0.5px solid var(--glance-field-border);border-radius:var(--glance-radius-md);background:var(--glance-field-bg);color:var(--glance-label);font:inherit;font-size:13px;line-height:20px;outline:none}
.dsh-glance-input.is-short{max-width:160px}
.dsh-glance-input:focus{border-color:var(--glance-accent)}
.dsh-glance-input:disabled{color:var(--glance-tertiary);opacity:.7;cursor:default}
.dsh-glance-select{box-sizing:border-box;width:100%;max-width:240px;height:34px;padding:0 28px 0 10px;border:0.5px solid var(--glance-field-border);border-radius:var(--glance-radius-md);background:var(--glance-field-bg);color:var(--glance-label);font:inherit;font-size:13px;line-height:20px;outline:none;appearance:none;-webkit-appearance:none;cursor:pointer}
.dsh-glance-select:focus{border-color:var(--glance-accent)}
.dsh-glance-select:disabled{opacity:.6;cursor:default}
.dsh-glance-field-control .dsh-glance-input{width:240px;max-width:100%}
.dsh-glance-field-control .dsh-glance-input.is-short{width:120px}
.dsh-glance-field-control .dsh-glance-select{width:200px;max-width:100%}
.dsh-glance-field-slider{flex-direction:column;align-items:stretch;gap:5px;padding-top:2px}
.dsh-glance-field-slider .dsh-glance-slider{padding-top:0;border-top:0}
.dsh-glance-field-slider-head{display:flex;align-items:baseline;justify-content:space-between;gap:8px}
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
.dsh-glance-saved{font-size:12px;line-height:18px;font-weight:500;color:var(--glance-label)}
.dsh-glance-save-error{font-size:12px;line-height:18px;color:var(--dsw-alias-state-error-primary,#dc2626)}
@media (max-width:520px){
  .dsh-glance-row-inline{align-items:flex-start}
  .dsh-glance-field{flex-direction:column;align-items:stretch;gap:8px}
  .dsh-glance-field-control{max-width:100%;justify-content:flex-start}
  .dsh-glance-pets{grid-template-columns:minmax(0,1fr)}
  .dsh-glance-advanced-toggle{align-items:flex-start}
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
        return tags.length > 0 ? { 'X-DSH-Glance-Locale': tags.join(',') } : {};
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

      const VISIBLE_KEYS = [
        'main_window.blur',
        'main_window.blur_radius',
        'pet.enabled',
        'pet.selected',
        'main_window.idle_destroy_enabled',
        'main_window.idle_destroy_secs',
      ];

      const ADVANCED_GROUPS = [
        {
          id: 'main_window',
          title: () => t('advanced.group.main_window'),
          keys: [
            'main_window.width',
            'main_window.height',
            'main_window.opacity',
            'main_window.inject_transparent_css',
            'main_window.open_on_startup',
          ],
        },
        {
          id: 'companion',
          title: () => t('advanced.group.companion'),
          keys: [
            'widget.layer',
            'widget.size',
            'widget.opacity',
            'widget.long_press_ms',
            'widget.pos_x',
            'widget.pos_y',
            'widget.icon_path',
            'widget.done_toast_secs',
            'pet.assets_dir',
            'pet.layer',
            'pet.default_cwd',
            'pet.auto_new_session_secs',
            'pet.ds_bot_enabled',
            'pet.ds_bot_id',
            'pet.ds_bot_endpoint',
            'pet.ds_bot_token',
          ],
        },
        {
          id: 'dsh',
          title: () => t('advanced.group.dsh'),
          keys: ['dsh.url', 'dsh.home', 'dsh.retry_max_attempts', 'dsh.retry_step_secs'],
        },
        {
          id: 'theme',
          title: () => t('advanced.group.theme'),
          keys: ['theme.palette', 'theme.custom_colors'],
        },
        {
          id: 'ui',
          title: () => t('advanced.group.ui'),
          keys: ['ui.language'],
        },
      ];

      const SLIDER_FIELDS = {
        'main_window.opacity': {
          step: 0.01,
          format: value => t('ui.unit.percent', { value: Math.round(value * 100) }),
        },
        'widget.size': { step: 1, format: value => t('ui.unit.px', { value }) },
        'widget.opacity': {
          step: 0.01,
          format: value => t('ui.unit.percent', { value: Math.round(value * 100) }),
        },
        'widget.long_press_ms': { step: 10, format: value => t('ui.unit.ms', { value }) },
        'widget.done_toast_secs': {
          step: 1,
          format: value => t('ui.duration.seconds', { value }),
        },
      };

      const BLUR_PRESETS = [
        { label: () => t('ui.blur.preset.light'), value: 8 },
        { label: () => t('ui.blur.preset.standard'), value: 20 },
        { label: () => t('ui.blur.preset.strong'), value: 48 },
        { label: () => t('ui.blur.preset.extra_strong'), value: 96 },
      ];

      const TIME_PRESETS = [60, 300, 600, 1800, 3600];

      function ensureStyle() {
        if (typeof document === 'undefined' || !document.head) return;
        if (document.head.querySelector('style[data-plugin-css="dsh-glance"]')) return;
        const style = document.createElement('style');
        style.setAttribute('data-plugin-css', 'dsh-glance');
        style.textContent = CSS_TEXT;
        document.head.appendChild(style);
      }

      // 把配置里的主题以 important 优先级写到 body.style，压过 DSH presenter 的普通内联值。
      // MutationObserver 负责在核心 theme/change 删掉同名变量后重注；去抖靠逐个比对目标值
      // （含 priority），已是目标值就跳过，杜绝自己写 style 触发的观察循环。
      let themeObserver = null;
      let lastTheme = null;

      function clearThemeStyle() {
        if (typeof document === 'undefined' || !document.body) return;
        // 移除本插件注入的 token（与 buildThemeStyleCss 写入集合一致），避免 custom 空值/无效值残留旧主题。
        for (let index = 0; index < 16; index += 1) {
          const name = index === 0 ? '--base00' : `--base${index.toString(16).toUpperCase().padStart(2, '0')}`;
          document.body.style.removeProperty(name);
        }
        for (const [token] of THEME_ALIAS_TOKENS) {
          document.body.style.removeProperty(token);
        }
      }

      function reapplyThemeStyle(theme) {
        if (typeof document === 'undefined' || !document.body) return;
        lastTheme = theme || null;
        const colors = colorsForTheme(lastTheme);
        if (!colors) {
          clearThemeStyle();
          return;
        }
        const declarations = buildThemeStyleCss(colors)
          .split('; ')
          .map(pair => pair.split(': '))
          .filter(parts => parts.length === 2);
        for (const [name, value] of declarations) {
          // 优先级的字符串比较：getPropertyPriority 只有 'important' 或空串。
          if (document.body.style.getPropertyValue(name) !== value
            || document.body.style.getPropertyPriority(name) !== 'important') {
            document.body.style['set' + 'Property'](name, value, 'important');
          }
        }
        if (!themeObserver && typeof MutationObserver !== 'undefined') {
          themeObserver = new MutationObserver(() => {
            if (lastTheme) reapplyThemeStyle(lastTheme);
          });
          // body.style 变化用于检测核心删变量后重注；data-ds-dark-theme 变化用于系统明暗切换时选对 dark/light 两套。
          themeObserver.observe(document.body, {
            attributes: true,
            attributeFilter: ['style', 'data-ds-dark-theme'],
          });
        }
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

      function petAssetsUrl() {
        return new URL('api/dsh-glance/pet-assets', document.baseURI).toString();
      }

      function i18nUrl() {
        return new URL('api/dsh-glance/i18n', document.baseURI).toString();
      }

      function formatDuration(seconds) {
        const total = Math.max(1, Math.min(86400, Math.round(Number(seconds) || 1)));
        if (total < 60) return t('ui.duration.seconds', { value: total });
        const hours = Math.floor(total / 3600);
        const minutes = Math.floor((total % 3600) / 60);
        const rest = total % 60;
        const parts = [];
        if (hours > 0) parts.push(t('ui.duration.hours', { value: hours }));
        if (minutes > 0) parts.push(t('ui.duration.minutes', { value: minutes }));
        if (rest > 0 && hours === 0) parts.push(t('ui.duration.seconds', { value: rest }));
        return parts.join(' ') || t('ui.duration.seconds', { value: total });
      }

      function secondsToSlider(seconds) {
        const clamped = Math.max(1, Math.min(86400, Number(seconds) || 1));
        return Math.round((Math.log(clamped) / Math.log(86400)) * 100);
      }

      function sliderToSeconds(value) {
        const ratio = Math.max(0, Math.min(100, Number(value) || 0)) / 100;
        return Math.max(1, Math.min(86400, Math.round(Math.exp(Math.log(86400) * ratio))));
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
        if (name === 'blur') {
          return h(
            'svg',
            common,
            h('path', { d: 'M8 1.8C5.5 5 3.5 7.2 3.5 9.4a4.5 4.5 0 0 0 9 0C12.5 7.2 10.5 5 8 1.8Z' }),
            h('path', { d: 'M6.2 10.1a1.9 1.9 0 0 0 1.8 1.5' }),
          );
        }
        if (name === 'pet') {
          return h(
            'svg',
            common,
            h('circle', { cx: 5.2, cy: 5.2, r: 1.3 }),
            h('circle', { cx: 10.8, cy: 5.2, r: 1.3 }),
            h('circle', { cx: 2.9, cy: 8.7, r: 1.1 }),
            h('circle', { cx: 13.1, cy: 8.7, r: 1.1 }),
            h('path', { d: 'M8 8.2c-2.2 0-3.8 1.7-3.8 3.2 0 1 .9 1.7 2.1 1.7.8 0 1.2-.3 1.7-.3s.9.3 1.7.3c1.2 0 2.1-.7 2.1-1.7 0-1.5-1.6-3.2-3.8-3.2Z' }),
          );
        }
        if (name === 'light') {
          return h(
            'svg',
            common,
            h('path', { d: 'M12.8 10.2A5.5 5.5 0 0 1 5.8 3.2a5.5 5.5 0 1 0 7 7Z' }),
            h('path', { d: 'M11.4 3.1v2.2M10.3 4.2h2.2' }),
          );
        }
        if (name === 'widget') {
          return h(
            'svg',
            common,
            h('circle', { cx: 8, cy: 8, r: 5.6 }),
            h('circle', { cx: 8, cy: 8, r: 1.5, fill: 'currentColor', stroke: 'none' }),
          );
        }
        if (name === 'check') {
          return h('svg', { ...common, width: 14, height: 14 }, h('path', { d: 'M3.2 8.4 6.4 11.4 12.8 4.8' }));
        }
        if (name === 'chevron') {
          return h('svg', { ...common, width: 14, height: 14 }, h('path', { d: 'M6 3.2 10.8 8 6 12.8' }));
        }
        if (name === 'sliders') {
          return h(
            'svg',
            common,
            h('path', { d: 'M2.2 4.8h6.2M11.4 4.8h2.4M2.2 11.2h2.4M7.6 11.2h6.2' }),
            h('circle', { cx: 10, cy: 4.8, r: 1.4 }),
            h('circle', { cx: 6, cy: 11.2, r: 1.4 }),
          );
        }
        if (name === 'arrow') {
          return h('svg', { ...common, width: 13, height: 13 }, h('path', { d: 'M3 8h9.5M9 4.5 12.5 8 9 11.5' }));
        }
        if (name === 'retry') {
          return h(
            'svg',
            { ...common, width: 14, height: 14 },
            h('path', { d: 'M12.6 8a4.6 4.6 0 1 1-1.3-3.2' }),
            h('path', { d: 'M11.1 2.4v2.6H8.5' }),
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

      function AdvancedField(props) {
        const entry = props.entry;
        const readOnly = entry.readOnly === true;
        const inputId = `dsh-glance-${entry.key.replace(/[^a-zA-Z0-9_-]/g, '-')}`;
        const value = props.value;
        const label = t(entry.labelKey);
        const note = entry.noteKey ? t(entry.noteKey) : null;
        const placeholder = entry.placeholderKey ? t(entry.placeholderKey) : undefined;
        const commonHead = h(
          'div',
          { className: 'dsh-glance-field-head-top' },
          h('label', { className: 'dsh-glance-field-label', htmlFor: inputId }, label),
          h(StatusTag, { hot: entry.hot === true, readOnly }),
          h('code', { className: 'dsh-glance-key' }, entry.key),
        );

        if (entry.kind === 'bool') {
          return h(
            'div',
            { className: 'dsh-glance-field' },
            h(
              'div',
              { className: 'dsh-glance-field-copy' },
              commonHead,
              note ? h('div', { className: 'dsh-glance-field-note' }, note) : null,
              h(FieldErrors, { errors: props.errors }),
            ),
            h(
              'div',
              { className: 'dsh-glance-field-control' },
              h(Switch, {
                checked: value === true,
                disabled: readOnly,
                label,
                name: entry.key,
                onChange: next => props.onChange(entry, next),
              }),
            ),
          );
        }

        let control;
        const sliderMeta = SLIDER_FIELDS[entry.key];
        if (sliderMeta) {
          const min = entry.min === undefined ? 0 : entry.min;
          const max = entry.max === undefined ? 100 : entry.max;
          const numeric = Number.isFinite(Number(value)) ? Number(value) : min;
          const display = sliderMeta.format(numeric);
          control = h(RangeField, {
            id: inputId,
            label,
            badge: { hot: entry.hot === true, readOnly },
            value: numeric,
            min,
            max,
            step: sliderMeta.step,
            display,
            disabled: readOnly,
            note,
            errors: props.errors,
            onChange: next => props.onChange(entry, next),
          });
          return h('div', { className: 'dsh-glance-field dsh-glance-field-slider' }, control);
        }

        if (entry.kind === 'enum') {
          const options = Array.isArray(entry.options) ? entry.options : [];
          const optionLabel = option => {
            if (entry.optionKeys && entry.optionKeys[option]) {
              return t(entry.optionKeys[option]);
            }
            return option;
          };
          control = h(
            'select',
            {
              id: inputId,
              className: 'dsh-glance-select',
              value: value === undefined || value === null ? '' : String(value),
              disabled: readOnly,
              onChange: event => props.onChange(entry, event.target.value),
            },
            options.map(option => h('option', { key: option, value: option }, optionLabel(option))),
          );
        } else if (entry.kind === 'int' || entry.kind === 'float') {
          const step = entry.kind === 'float' ? 'any' : 1;
          control = h('input', {
            id: inputId,
            className: 'dsh-glance-input is-short',
            type: 'number',
            value: value === undefined || value === null ? '' : String(value),
            min: entry.min,
            max: entry.max,
            step,
            disabled: readOnly,
            onChange: event => props.onChange(entry, event.target.value),
          });
        } else {
          control = h('input', {
            id: inputId,
            className: 'dsh-glance-input',
            type: 'text',
            value: value === undefined || value === null ? '' : String(value),
            placeholder,
            disabled: readOnly,
            onChange: event => props.onChange(entry, event.target.value),
          });
        }

        return h(
          'div',
          { className: 'dsh-glance-field' },
          h(
            'div',
            { className: 'dsh-glance-field-copy' },
            commonHead,
            note ? h('div', { className: 'dsh-glance-field-note' }, note) : null,
            h(FieldErrors, { errors: props.errors }),
          ),
          h('div', { className: 'dsh-glance-field-control' }, control),
        );
      }

      function PetAttribution() {
        return h(
          'div',
          { className: 'dsh-glance-attribution' },
          t('ui.attribution.prefix'),
          h(
            'a',
            {
              className: 'dsh-glance-link',
              href: 'https://github.com/PC2005-cloud/dsh-pet',
              target: '_blank',
              rel: 'noopener noreferrer',
            },
            'https://github.com/PC2005-cloud/dsh-pet',
          ),
          t('ui.attribution.suffix'),
        );
      }

      function SettingsSection() {
        const [phase, setPhase] = useState('boot');
        const [i18nErrorStatus, setI18nErrorStatus] = useState(null);
        const [loadError, setLoadError] = useState('');
        const [config, setConfig] = useState(null);
        const [schema, setSchema] = useState([]);
        const [configPath, setConfigPath] = useState('');
        const [pets, setPets] = useState([]);
        const [hiddenPets, setHiddenPets] = useState([]);
        const [managedAssets, setManagedAssets] = useState(false);
        const [petDownload, setPetDownload] = useState({ status: 'idle', done: 0, total: 0, error: '' });
        const [errors, setErrors] = useState([]);
        const [notice, setNotice] = useState(null);
        const [saving, setSaving] = useState(false);
        const [advancedOpen, setAdvancedOpen] = useState(false);

        useEffect(() => {
          ensureStyle();
        }, []);

        const load = useCallback(async () => {
          setPhase('loading');
          setLoadError('');
          setErrors([]);
          setNotice(null);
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
            setConfig(data.config);
            reapplyThemeStyle(data.config && data.config.theme);
            setSchema(Array.isArray(data.schema) ? data.schema : []);
            setConfigPath(typeof data.path === 'string' ? data.path : '');
            setPets(Array.isArray(data.pets) ? data.pets : []);
            setHiddenPets(Array.isArray(data.hiddenPets) ? data.hiddenPets : []);
            setManagedAssets(data.managedAssets === true);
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

        const downloadPets = useCallback(async () => {
          setPetDownload({ status: 'downloading', done: 0, total: 0, error: '' });
          try {
            const startResponse = await fetch(petAssetsUrl(), {
              method: 'POST',
              headers: { ...localeHeaders() },
            });
            const startData = await readJson(startResponse);
            if (!startResponse.ok || !startData || startData.ok !== true) {
              throw new Error(
                formatErrors(startData && startData.errors) ||
                  t('ui.error.download_start_failed', { status: startResponse.status }),
              );
            }
            let status = startData;
            while (status.status === 'downloading') {
              await new Promise(resolve => setTimeout(resolve, 1000));
              const response = await fetch(petAssetsUrl(), {
                method: 'GET',
                headers: { ...localeHeaders() },
              });
              const data = await readJson(response);
              if (!response.ok || !data || data.ok !== true) {
                throw new Error(
                  formatErrors(data && data.errors) ||
                    t('ui.error.download_status_failed', { status: response.status }),
                );
              }
              status = data;
              setPetDownload({
                status: status.status,
                done: Number(status.done) || 0,
                total: Number(status.total) || 0,
                error: typeof status.error === 'string' ? status.error : '',
              });
            }
            if (status.status === 'ready') {
              setPetDownload({
                status: 'ready',
                done: Number(status.total) || 0,
                total: Number(status.total) || 0,
                error: '',
              });
              await load();
            } else if (status.status === 'error') {
              throw new Error(status.error || t('ui.error.download_failed'));
            }
          } catch (error) {
            setPetDownload({
              status: 'error',
              done: 0,
              total: 0,
              error: error && error.message ? error.message : String(error),
            });
          }
        }, [load]);

        const updateField = useCallback((entry, value) => {
          const name = keyName(entry);
          setConfig(previous => {
            if (!previous) return previous;
            return {
              ...previous,
              [entry.section]: { ...(previous[entry.section] || {}), [name]: value },
            };
          });
          setErrors(previous => previous.filter(error => !error || error.field !== entry.key));
          setNotice(null);
        }, []);

        const save = useCallback(async () => {
          if (!config) return;
          const previousLanguage =
            config && config.ui && typeof config.ui.language === 'string'
              ? config.ui.language
              : undefined;
          setSaving(true);
          setNotice(null);
          setErrors([]);
          try {
            const response = await fetch(configUrl(), {
              method: 'POST',
              headers: {
                'content-type': 'application/json',
                ...localeHeaders(),
              },
              body: JSON.stringify({ config: prepareConfigForSubmit(config, schema) }),
            });
            const data = await readJson(response);
            if (!response.ok) {
              setNotice({
                kind: 'error',
                text:
                  formatErrors(data && data.errors) ||
                  t('ui.error.save_http_failed', { status: response.status }),
              });
              return;
            }
            if (!data || data.ok !== true) {
              const fieldErrors =
                data && Array.isArray(data.errors) && data.errors.length > 0
                  ? data.errors
                  : [{ field: '', message: t('ui.error.save_failed') }];
              setErrors(fieldErrors);
              setNotice(null);
              return;
            }
            const nextLanguage =
              data.config && data.config.ui && typeof data.config.ui.language === 'string'
                ? data.config.ui.language
                : undefined;
            if (nextLanguage !== undefined && nextLanguage !== previousLanguage) {
              await ensureI18n({ force: true });
            }
            setConfig(data.config);
            reapplyThemeStyle(data.config && data.config.theme);
            setErrors([]);
            setNotice({ kind: 'ok', text: t('ui.notice.saved') });
          } catch (error) {
            setNotice({
              kind: 'error',
              text: t('ui.error.save_exception', {
                error: error && error.message ? error.message : String(error),
              }),
            });
          } finally {
            setSaving(false);
          }
        }, [config, schema]);

        if (phase === 'i18n_error') {
          return h(
            'div',
            { className: 'dsh-glance-settings' },
            h(
              'div',
              { className: 'dsh-glance-header' },
              h(
                'div',
                { className: 'dsh-glance-heading' },
                h('h2', { className: 'dsh-glance-title' }, 'dsh-glance'),
              ),
            ),
            h(
              'div',
              { className: 'dsh-glance-actions' },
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
          return h(
            'div',
            { className: 'dsh-glance-settings' },
            h(
              'div',
              { className: 'dsh-glance-header' },
              h(
                'div',
                { className: 'dsh-glance-heading' },
                h('h2', { className: 'dsh-glance-title' }, 'dsh-glance'),
              ),
            ),
            h(
              'div',
              { className: 'dsh-glance-loading', role: 'status', 'aria-busy': 'true' },
              h('span', { className: 'dsh-glance-spinner', 'aria-hidden': 'true' }),
            ),
          );
        }

        const header = h(
          'div',
          { className: 'dsh-glance-header' },
          h(
            'div',
            { className: 'dsh-glance-heading' },
            h('h2', { className: 'dsh-glance-title' }, t('ui.page.title')),
            configPath
              ? h('div', { className: 'dsh-glance-path' }, t('ui.page.config_path', { path: configPath }))
              : null,
          ),
        );

        if (phase === 'loading') {
          return h(
            'div',
            { className: 'dsh-glance-settings' },
            header,
            h('div', { className: 'dsh-glance-loading' }, t('ui.loading.config')),
          );
        }

        if (phase === 'error') {
          return h(
            'div',
            { className: 'dsh-glance-settings' },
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
        const setValue = (key, value) => {
          const entry = entriesByKey.get(key);
          if (entry) updateField(entry, value);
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

        const visibleSet = new Set(VISIBLE_KEYS);
        const covered = new Set(VISIBLE_KEYS);
        for (const group of ADVANCED_GROUPS) for (const key of group.keys) covered.add(key);
        const extraEntries = entries.filter(entry => entry && !covered.has(entry.key));
        const advancedGroups = extraEntries.length > 0
          ? [
              ...ADVANCED_GROUPS,
              {
                id: 'other',
                title: () => t('advanced.group.other'),
                entries: extraEntries,
              },
            ]
          : ADVANCED_GROUPS;
        const advancedCount = entries.filter(entry => entry && !visibleSet.has(entry.key)).length;

        const revealAdvanced = (sectionId) => {
          setAdvancedOpen(true);
          if (typeof window !== 'undefined' && window.setTimeout) {
            window.setTimeout(() => {
              const target =
                (typeof document !== 'undefined' && document.getElementById(sectionId)) ||
                (typeof document !== 'undefined' && document.getElementById('dsh-glance-advanced'));
              if (target && target.scrollIntoView) {
                target.scrollIntoView({ behavior: 'smooth', block: 'center' });
              }
            }, 30);
          }
        };

        const blurEntry = entriesByKey.get('main_window.blur');
        const radiusEntry = entriesByKey.get('main_window.blur_radius');
        const blurOn = valueOf('main_window.blur') === true;
        const blurRadius = Number.isFinite(Number(valueOf('main_window.blur_radius')))
          ? Number(valueOf('main_window.blur_radius'))
          : 20;
        const previewBlur = blurOn ? Math.min(blurRadius, 48) * 0.7 : 0;

        const petEnabledEntry = entriesByKey.get('pet.enabled');
        const petSelectedEntry = entriesByKey.get('pet.selected');
        const petCwdEntry = entriesByKey.get('pet.default_cwd');
        const petNewSessionEntry = entriesByKey.get('pet.auto_new_session_secs');
        const petEnabled = valueOf('pet.enabled') === true;
        const selectedPet = typeof valueOf('pet.selected') === 'string' ? valueOf('pet.selected') : '';
        const petChoices = [];
        if (pets.length > 0) {
          petChoices.push({
            id: '',
            name: t('ui.pet.choice.all_name'),
            meta: t('ui.pet.choice.all_meta'),
            all: true,
          });
          for (const pet of pets) {
            if (!pet || typeof pet.id !== 'string' || pet.id === '') continue;
            petChoices.push({
              id: pet.id,
              name: typeof pet.name === 'string' && pet.name.trim() ? pet.name : pet.id,
              meta: t('ui.pet.choice.meta', {
                id: pet.id,
                source:
                  pet.source && pet.source !== 'main'
                    ? t('ui.pet.choice.source_pack', { source: pet.source })
                    : t('ui.pet.choice.source_main'),
              }),
            });
          }
        }
        if (selectedPet && !petChoices.some(choice => choice.id === selectedPet)) {
          petChoices.push({
            id: selectedPet,
            name: selectedPet,
            meta: t('ui.pet.choice.missing_meta'),
          });
        }
        const petEmptyNotice =
          petChoices.length > 0
            ? ''
            : hiddenPets.length > 0
              ? t('ui.pet.empty.hidden', {
                  hidden: hiddenPets
                    .map(pet =>
                      t('ui.pet.empty.hidden_item', {
                        name: pet.name || pet.id,
                        display: pet.display,
                      }),
                    )
                    .join(t('ui.pet.empty.hidden_separator')),
                })
              : managedAssets
                ? t('ui.pet.empty.managed')
                : t('ui.pet.empty.none');
        const showPetDownload = !managedAssets && petChoices.length === 0;

        const idleEntry = entriesByKey.get('main_window.idle_destroy_enabled');
        const idleSecsEntry = entriesByKey.get('main_window.idle_destroy_secs');
        const idleOn = valueOf('main_window.idle_destroy_enabled') === true;
        const idleSecsValue = Number(valueOf('main_window.idle_destroy_secs'));
        const idleSecs = Number.isFinite(idleSecsValue) && idleSecsValue >= 1 ? idleSecsValue : 600;

        const renderSwitchRow = (opts) =>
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
                opts.tag !== false ? h(StatusTag, { hot: opts.hot === true, readOnly: opts.readOnly === true }) : null,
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

        const headerWithActions = h(
          'div',
          { className: 'dsh-glance-header' },
          h(
            'div',
            { className: 'dsh-glance-heading' },
            h('h2', { className: 'dsh-glance-title' }, t('ui.page.title')),
            configPath
              ? h('div', { className: 'dsh-glance-path' }, t('ui.page.config_path', { path: configPath }))
              : null,
          ),
          h(
            'div',
            { className: 'dsh-glance-actions' },
            h(
              'button',
              {
                type: 'button',
                className: 'dsh-glance-btn is-primary',
                disabled: saving,
                onClick: save,
              },
              saving ? t('ui.action.saving') : t('ui.action.save'),
            ),
            h(
              'button',
              {
                type: 'button',
                className: 'dsh-glance-btn is-outline',
                disabled: saving || !config,
                onClick: load,
              },
              t('ui.action.reload'),
            ),
            notice && notice.kind === 'ok'
              ? h('span', { className: 'dsh-glance-saved' }, notice.text)
              : null,
            notice && notice.kind === 'error'
              ? h('span', { className: 'dsh-glance-save-error' }, notice.text)
              : null,
          ),
        );

        return h(
          'div',
          { className: 'dsh-glance-settings' },
          headerWithActions,
          topErrors.length > 0
            ? h(
                'div',
                { className: 'dsh-glance-alert is-error' },
                h('strong', {}, t('ui.error.validation_summary')),
                topErrors.map((error, index) => h('div', { key: index }, error.message)),
              )
            : null,

          h(
            'section',
            { className: 'dsh-glance-group', 'data-glance-section': 'blur' },
            h(
              'div',
              { className: 'dsh-glance-group-head' },
              h('span', { className: 'dsh-glance-group-icon' }, h(Icon, { name: 'blur' })),
              h('h3', { className: 'dsh-glance-group-title' }, t('ui.blur.title')),
            ),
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
                      onChange: next => setValue('main_window.blur_radius', Math.round(next)),
                    }),
                  )
                : null,
            ),
          ),

          h(
            'section',
            { className: 'dsh-glance-group', 'data-glance-section': 'pet' },
            h(
              'div',
              { className: 'dsh-glance-group-head' },
              h('span', { className: 'dsh-glance-group-icon' }, h(Icon, { name: 'pet' })),
              h('h3', { className: 'dsh-glance-group-title' }, t('ui.pet.group_title')),
              h('span', { className: 'dsh-glance-group-hint' }, t('ui.pet.group_hint')),
            ),
            h(
              'div',
              { className: 'dsh-glance-card' },
              petEnabledEntry
                ? renderSwitchRow({
                    label: t('ui.pet.enabled_label'),
                    description: t('ui.pet.enabled_description'),
                    checked: petEnabled,
                    disabled: petEnabledEntry.readOnly === true,
                    hot: false,
                    name: 'pet.enabled',
                    errors: errorsByField.get('pet.enabled') || [],
                    onChange: next => setValue('pet.enabled', next),
                  })
                : null,
              petSelectedEntry
                ? h(
                    'div',
                    { className: 'dsh-glance-row', 'data-glance-pet-picker': '' },
                    h(
                      'div',
                      { className: 'dsh-glance-label-line', style: { marginBottom: '8px' } },
                      h('span', { className: 'dsh-glance-label' }, t('ui.pet.picker_label')),
                      h(StatusTag, { hot: false }),
                    ),
                    petChoices.length > 0
                      ? h(
                          'div',
                          {
                            className: 'dsh-glance-pets',
                            role: 'radiogroup',
                            'aria-label': t('ui.pet.picker_aria'),
                          },
                          petChoices.map(choice =>
                            h(
                              'button',
                              {
                                key: choice.id || 'all',
                                type: 'button',
                                role: 'radio',
                                'aria-checked': selectedPet === choice.id,
                                className: `dsh-glance-pet${selectedPet === choice.id ? ' is-selected' : ''}`,
                                onClick: () => setValue('pet.selected', choice.id),
                              },
                              h(
                                'span',
                                { className: `dsh-glance-pet-mark${choice.all ? '' : ' is-initial'}` },
                                choice.all ? h(Icon, { name: 'widget', size: 15 }) : choice.name.trim().slice(0, 1) || '?',
                              ),
                              h(
                                'span',
                                { className: 'dsh-glance-pet-copy' },
                                h('span', { className: 'dsh-glance-pet-name' }, choice.name),
                                h('span', { className: 'dsh-glance-pet-meta' }, choice.meta),
                              ),
                              h('span', { className: 'dsh-glance-pet-check' }, h(Icon, { name: 'check' })),
                            ),
                          ),
                        )
                      : h('div', { className: 'dsh-glance-empty' }, petEmptyNotice),
                    showPetDownload
                      ? h(
                          'div',
                          { 'data-glance-pet-download': '' },
                          h(
                            'div',
                            { className: 'dsh-glance-actions' },
                            h(
                              'button',
                              {
                                type: 'button',
                                className: 'dsh-glance-btn is-outline',
                                disabled: petDownload.status === 'downloading',
                                onClick: downloadPets,
                              },
                              petDownload.status === 'downloading'
                                ? petDownload.total > 0
                                  ? t('ui.pet.downloading_progress', {
                                      done: petDownload.done,
                                      total: petDownload.total,
                                    })
                                  : t('ui.pet.downloading')
                                : t('ui.pet.download_button'),
                            ),
                            petDownload.status === 'error' && petDownload.error
                              ? h(
                                  'span',
                                  { className: 'dsh-glance-save-error' },
                                  petDownload.error,
                                )
                              : null,
                          ),
                        )
                      : null,
                    h(FieldErrors, { errors: errorsByField.get('pet.selected') || [] }),
                    petCwdEntry
                      ? h(
                          'div',
                          { className: 'dsh-glance-row', 'data-glance-pet-cwd': '' },
                          h(
                            'label',
                            { className: 'dsh-glance-field', htmlFor: 'dsh-glance-pet-cwd' },
                            h(
                              'div',
                              { className: 'dsh-glance-field-copy' },
                              h('span', { className: 'dsh-glance-label' }, t('schema.pet.default_cwd.label')),
                              h('div', { className: 'dsh-glance-field-note' }, t('schema.pet.default_cwd.note')),
                            ),
                            h(
                              'div',
                              { className: 'dsh-glance-field-control' },
                              h('input', {
                                id: 'dsh-glance-pet-cwd',
                                className: 'dsh-glance-input',
                                type: 'text',
                                value: valueOf('pet.default_cwd') === undefined ? '' : String(valueOf('pet.default_cwd')),
                                placeholder: t('schema.pet.default_cwd.placeholder'),
                                onChange: event => setValue('pet.default_cwd', event.target.value),
                              }),
                            ),
                          ),
                          h(FieldErrors, { errors: errorsByField.get('pet.default_cwd') || [] }),
                        )
                      : null,
                    petNewSessionEntry
                      ? h(
                          'div',
                          { className: 'dsh-glance-row', 'data-glance-pet-new-session': '' },
                          h(
                            'label',
                            { className: 'dsh-glance-field', htmlFor: 'dsh-glance-pet-new-session' },
                            h(
                              'div',
                              { className: 'dsh-glance-field-copy' },
                              h('span', { className: 'dsh-glance-label' }, t('schema.pet.auto_new_session_secs.label')),
                              h('div', { className: 'dsh-glance-field-note' }, t('schema.pet.auto_new_session_secs.note')),
                            ),
                            h(
                              'div',
                              { className: 'dsh-glance-field-control' },
                              h('input', {
                                id: 'dsh-glance-pet-new-session',
                                className: 'dsh-glance-input is-short',
                                type: 'number',
                                min: petNewSessionEntry.min,
                                max: petNewSessionEntry.max,
                                step: 1,
                                value: valueOf('pet.auto_new_session_secs') === undefined ? '' : String(valueOf('pet.auto_new_session_secs')),
                                onChange: event => setValue('pet.auto_new_session_secs', event.target.value),
                              }),
                            ),
                          ),
                          h(FieldErrors, { errors: errorsByField.get('pet.auto_new_session_secs') || [] }),
                        )
                      : null,
                    h(
                      'button',
                      {
                        type: 'button',
                        className: 'dsh-glance-detail-link',
                        onClick: () => revealAdvanced('dsh-glance-advanced-companion'),
                      },
                      h(Icon, { name: 'sliders' }),
                      t('ui.pet.details_link'),
                      h(Icon, { name: 'arrow' }),
                    ),
                  )
                : null,
              h(PetAttribution),
            ),
          ),

          h(
            'section',
            { className: 'dsh-glance-group', 'data-glance-section': 'light' },
            h(
              'div',
              { className: 'dsh-glance-group-head' },
              h('span', { className: 'dsh-glance-group-icon' }, h(Icon, { name: 'light' })),
              h('h3', { className: 'dsh-glance-group-title' }, t('ui.light.title')),
              h('span', { className: 'dsh-glance-group-hint' }, t('ui.light.group_hint')),
            ),
            h(
              'div',
              { className: 'dsh-glance-card' },
              idleEntry
                ? renderSwitchRow({
                    label: t('ui.light.enabled_label'),
                    description: t('ui.light.enabled_description'),
                    checked: idleOn,
                    disabled: idleEntry.readOnly === true,
                    hot: false,
                    name: 'main_window.idle_destroy_enabled',
                    errors: errorsByField.get('main_window.idle_destroy_enabled') || [],
                    onChange: next => setValue('main_window.idle_destroy_enabled', next),
                  })
                : null,
              h(
                'div',
                { className: 'dsh-glance-row' },
                h(
                  'div',
                  { className: `dsh-glance-flow${idleOn ? '' : ' is-off'}` },
                  h(
                    'div',
                    { className: 'dsh-glance-flow-steps' },
                    h(
                      'span',
                      { className: 'dsh-glance-flow-node' },
                      h(Icon, { name: 'widget', size: 14 }),
                      t('ui.light.flow_close'),
                    ),
                    h(
                      'span',
                      { className: 'dsh-glance-flow-rail' },
                      h('span', { className: 'dsh-glance-flow-rail-fill' }),
                    ),
                    h(
                      'span',
                      { className: 'dsh-glance-flow-node is-end' },
                      h(Icon, { name: 'light', size: 14 }),
                      t('ui.light.flow_release'),
                    ),
                  ),
                  h(
                    'div',
                    { className: 'dsh-glance-flow-caption' },
                    idleOn
                      ? t('ui.light.flow_wait', { duration: formatDuration(idleSecs) })
                      : t('ui.light.flow_off'),
                  ),
                ),
              ),
              idleSecsEntry
                ? h(
                    'div',
                    { className: 'dsh-glance-row' },
                    h(RangeField, {
                      id: 'dsh-glance-main_window-idle_destroy_secs',
                      label: t('ui.light.trigger_label'),
                      badge: { hot: idleSecsEntry.hot === true },
                      value: secondsToSlider(idleSecs),
                      min: 0,
                      max: 100,
                      step: 1,
                      display: formatDuration(idleSecs),
                      ariaValueText: formatDuration(idleSecs),
                      ticks: [
                        t('ui.duration.seconds', { value: 1 }),
                        t('ui.duration.hours', { value: 24 }),
                      ],
                      presets: TIME_PRESETS.map(value => ({
                        label: formatDuration(value),
                        active: idleSecs === value,
                        onClick: () => setValue('main_window.idle_destroy_secs', value),
                      })),
                      note: t('ui.light.slider_note'),
                      disabled: idleSecsEntry.readOnly === true,
                      errors: errorsByField.get('main_window.idle_destroy_secs') || [],
                      onChange: next =>
                        setValue('main_window.idle_destroy_secs', sliderToSeconds(next)),
                    }),
                  )
                : null,
            ),
          ),

          h(
            'div',
            { className: 'dsh-glance-advanced', id: 'dsh-glance-advanced' },
            h(
              'button',
              {
                type: 'button',
                className: 'dsh-glance-advanced-toggle',
                'aria-expanded': advancedOpen,
                'aria-controls': 'dsh-glance-advanced-body',
                onClick: () => setAdvancedOpen(open => !open),
              },
              h('span', { className: 'dsh-glance-advanced-chevron' }, h(Icon, { name: 'chevron' })),
              h(
                'span',
                { className: 'dsh-glance-advanced-copy' },
                h('span', { className: 'dsh-glance-advanced-title' }, t('ui.advanced.title')),
                h('span', { className: 'dsh-glance-advanced-sub' }, t('ui.advanced.subtitle')),
              ),
              h(
                'span',
                { className: 'dsh-glance-advanced-count' },
                t('ui.advanced.count', { count: advancedCount }),
              ),
            ),
            advancedOpen
              ? h(
                  'div',
                  { className: 'dsh-glance-advanced-body', id: 'dsh-glance-advanced-body' },
                  advancedGroups.map(group => {
                    const groupEntries = group.entries
                      ? group.entries
                      : group.keys
                          .map(key => entriesByKey.get(key))
                          .filter(entry => entry !== undefined);
                    return h(
                      'div',
                      {
                        key: group.id,
                        className: 'dsh-glance-adv-group',
                        id: `dsh-glance-advanced-${group.id}`,
                      },
                      h('h4', { className: 'dsh-glance-adv-title' }, group.title()),
                      h(
                        'div',
                        { className: 'dsh-glance-adv-card' },
                        groupEntries.map(entry => {
                          const name = keyName(entry);
                          const value = config && config[entry.section] ? config[entry.section][name] : undefined;
                          return h(AdvancedField, {
                            key: entry.key,
                            entry,
                            value,
                            errors: errorsByField.get(entry.key) || [],
                            onChange: updateField,
                          });
                        }),
                      ),
                    );
                  }),
                )
              : null,
          ),

        );
      }

      function apply(ctx) {
        if (hasBrowserRuntime()) ensureI18n().catch(() => {});
        ctx.slots.inject('settings.section', function* () {
          yield ctx.slots.register(
            {
              name: 'settings.section',
              id: 'dsh-glance',
              order: 40,
              label: () => (currentMessages !== null ? t('ui.nav.label') : 'dsh-glance'),
              inject: () => ({}),
            },
            SettingsSection,
          );
        });
      }

      // 附加属性仅供单测直接校验主题映射；DSH 只消费 name/inject/apply，不影响契约。
      return {
        name: 'dsh-glance-plugin',
        inject: ['slots'],
        apply,
        BASE16_PRESETS,
        buildThemeStyleCss,
        reapplyThemeStyle,
      };
    };
  }
})();
