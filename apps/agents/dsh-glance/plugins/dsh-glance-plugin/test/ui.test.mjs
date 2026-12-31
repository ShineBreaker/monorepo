import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { messagesFor } from '../lib/i18n.js';

test('外观项原位扩展 DSH 主题项：保留明暗三开关与 7 个外观字段，旧独立设置页已移除', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  for (const removed of [
    'ui.center_hint',
    'ui.nav.label',
    'ui.page.title',
    'ui.dsbot.managed_go',
    'ui.dsbot.managed_note',
  ]) {
    assert.equal(removed in messagesFor('zh-CN'), false, `${removed} 应随独立设置页一起移除`);
    assert.equal(removed in messagesFor('en'), false, `${removed} 应随独立设置页一起移除`);
  }
  assert.equal(code.includes("t('ui.center_hint')"), false, '不再有旧设置页顶部说明');
  assert.equal(code.includes("'data-glance-center-hint': ''"), false);
  assert.equal(code.includes('ui.dsbot'), false, 'DS Bot 侧适配属于 bot-glance 插件');
  assert.equal(code.includes("ctx.slots.inject('settings.section'"), false, '不再注册独立设置页');
  assert.equal(code.includes('function SettingsSection'), false);
  assert.ok(code.includes("name: 'settings.general.item'"), '注册在通用设置的外观项里');
  assert.ok(code.includes("id: 'appearance'"), '沿用主题项 id 原位扩展');
  assert.ok(code.includes('priority: -1'), '更低 priority 遮蔽 DSH 原主题项');
  assert.ok(code.includes("t('ui.appearance.title')"), '保留主题项的「外观」标题');
  assert.ok(code.includes("t('ui.style.title')"), '界面样式作为内嵌分组标题');
  assert.ok(code.includes("'data-glance-preference'"), '保留浅色/深色/跟随系统三开关');
  assert.ok(code.includes("role: 'group'"));
  for (const [key, zh, en] of [
    ['ui.appearance.title', '外观', 'Appearance'],
    ['ui.appearance.light', '浅色', 'Light'],
    ['ui.appearance.dark', '深色', 'Dark'],
    ['ui.appearance.system', '跟随系统', 'System'],
  ]) {
    assert.equal(messagesFor('zh-CN')[key], zh);
    assert.equal(messagesFor('en')[key], en);
  }

  // 分组只剩外观样式；桌宠、轻量模式、高级折叠与旧分组都不再存在。
  const style = code.indexOf("'data-glance-section': 'style'");
  const themeCard = code.indexOf("'data-glance-theme': ''");
  assert.ok(style > 0 && themeCard > style, '配色卡片位于外观样式分组内');
  assert.ok(code.indexOf('dsh-glance-preview-pane') < themeCard, '模糊预览仍在配色之前');
  for (const removed of [
    "'data-glance-section': 'pet'",
    "'data-glance-section': 'light'",
    "'data-glance-section': 'widget'",
    'dsh-glance-advanced',
    'const VISIBLE_KEYS',
    'const ADVANCED_GROUPS',
    "'data-glance-pet-picker': ''",
    "'data-glance-pet-download': ''",
    "'data-glance-pet-ds-bot': ''",
    'data.pets',
    'data.hiddenPets',
    'data.managedAssets',
    'data.dsBot',
    'dsBotInstalled',
    'petAssetsUrl',
    'dsBotBotsUrl',
    'DS_BOT_UNBOUND_OPTION',
    "setValue('pet.",
    "setValue('widget.",
    "setValue('dsh.",
    "setValue('ui.language'",
    'PetAttribution',
    'AdvancedField',
    'downloadPets',
    'loadDsBotBots',
  ]) {
    assert.equal(code.includes(removed), false, `瘦身后不应再有：${removed}`);
  }

  // 7 个外观字段全部有对应输入与保存入口。
  for (const needle of [
    "entriesByKey.get('main_window.blur')",
    "entriesByKey.get('main_window.blur_radius')",
    "entriesByKey.get('main_window.opacity')",
    "entriesByKey.get('main_window.inject_transparent_css')",
    "entriesByKey.get('theme.palette')",
    "entriesByKey.get('theme.variant')",
    "entriesByKey.get('theme.custom_colors')",
    "setValue('main_window.opacity'",
    "setValue('main_window.blur', next)",
    "setValue('main_window.blur_radius', Math.round(next), 400)",
    "setValue('main_window.inject_transparent_css', next)",
    "setValue('theme.variant', useBase24 ? 'base16' : 'base24')",
    'updateField(paletteEntry, next)',
    'updateField(customColorsEntry, JSON.stringify(next), 400)',
    "schema.main_window.opacity.label",
    "schema.main_window.inject_transparent_css.label",
    "schema.main_window.inject_transparent_css.note",
  ]) {
    assert.ok(code.includes(needle), `设置页缺少：${needle}`);
  }

  for (const token of [
    '--dsw-alias-settings-card-fill',
    '--dsw-radius-xl',
    '--dsw-alias-brand-primary',
    '--dsw-alias-bg-layer-3',
    '--dsw-alias-bg-module-platform',
    '--dsw-alias-appearance-selected-fill',
    '--dsw-alias-appearance-selected-border',
  ]) {
    assert.ok(code.includes(token), `样式应使用 DSH token ${token}`);
  }
  assert.equal(code.includes('.dsh-glance-center-hint'), false);
  assert.match(code, /\.dsh-glance-pref-cube\{[^}]*padding:20px 12px/);
  assert.match(code, /\.dsh-glance-pref-cube\.is-selected\{[^}]*--dsw-alias-appearance-selected-fill/);
  assert.ok(code.includes("role: 'switch'"));
  assert.ok(code.includes("type: 'range'"));
  assert.ok(code.includes('dsh-glance-preview'));
});

test('配色方案经 DSH 官方主题覆盖层下发，保留深度徽标且不再有高级组', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  for (const needle of [
    "inject: ['slots', 'theme']",
    'overrideTokens(THEME_SOURCE, tokens)',
    "'--dsw-static-'",
    'formatAlpha(',
    'formatHex(',
    "'data-glance-scheme': option",
    "'data-glance-theme-custom': ''",
    "setValue('theme.variant'",
    "h(DepthBadge, {",
    "name: 'layers'",
    "'data-glance-depth'",
    "colorCount(valueOf('theme.custom_colors')) === 16",
  ]) {
    assert.ok(code.includes(needle), `配色实现缺少：${needle}`);
  }
  assert.ok(!code.includes('reapplyThemeStyle'), '不再直接写 body.style 注入主题');
  assert.ok(!code.includes('color-mix(in srgb, var(--base'), '配色映射不再生成运行时 color-mix');
  assert.ok(!code.includes('BASE16_PRESETS'), '旧的自造 base16 预设已移除');
  assert.ok(!code.includes('dsh-glance-segment'), '分段控件已移除');
  assert.ok(!code.includes('advanced.group.'), '高级分组已移除');
  assert.match(code, /role: 'radio',\s+tabIndex: 0,\s+'aria-checked': selected,/);
  assert.ok(code.includes("event.key !== 'Enter' && event.key !== ' '"), '卡片容器保留键盘选中');

  for (const [key, zh, en] of [
    ['ui.theme.depth.base24', 'BASE24', 'BASE24'],
    ['ui.theme.depth.base16', 'BASE16', 'BASE16'],
    ['ui.theme.depth.fixed16', '16 色', '16 colors'],
  ]) {
    assert.equal(messagesFor('zh-CN')[key], zh);
    assert.equal(messagesFor('en')[key], en);
  }
  assert.match(messagesFor('zh-CN')['ui.theme.depth.toggle'], /\{current\}.*\{next\}/);
  assert.match(messagesFor('en')['ui.theme.depth.toggle'], /\{current\}.*\{next\}/);
  assert.equal(messagesFor('zh-CN')['ui.theme.palette_label'], '配色方案');
  assert.equal(messagesFor('en')['ui.theme.palette_label'], 'Color scheme');
  for (const removed of [
    'advanced.group.main_window',
    'advanced.group.companion',
    'advanced.group.dsh',
    'advanced.group.ui',
    'ui.advanced.title',
    'ui.pet.group_title',
    'ui.light.title',
    'schema.ui.language.label',
    'schema.pet.enabled.label',
    'schema.widget.size.label',
  ]) {
    assert.equal(removed in messagesFor('zh-CN'), false, `${removed} 应该被清理`);
    assert.equal(removed in messagesFor('en'), false, `${removed} 应该被清理`);
  }
});

test('设置页改动即自动保存：没有保存 / 重新加载按钮与配置路径，保存串行提交', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  for (const removed of [
    "t('ui.action.save')",
    "t('ui.action.reload')",
    "t('ui.page.config_path')",
    'setConfigPath',
  ]) {
    assert.equal(code.includes(removed), false, `不应再有：${removed}`);
  }
  for (const needle of [
    "t('ui.action.saving')",
    "t('ui.notice.saved')",
    'ctl.again = true',
    'ctl.edited === ctl.saved',
    'setValue(\'main_window.opacity\', Math.round(next * 100) / 100, 250)',
    "updateField(customColorsEntry, JSON.stringify(next), 400)",
    'if (entry.key === \'main_window.opacity\') updateShellBgAlpha(value);',
  ]) {
    assert.ok(code.includes(needle), `自动保存缺少：${needle}`);
  }
  for (const removed of ['ui.action.save', 'ui.action.reload', 'ui.page.config_path']) {
    assert.equal(removed in messagesFor('zh-CN'), false, `${removed} 的文案应随按钮一起移除`);
    assert.equal(removed in messagesFor('en'), false, `${removed} 的文案应随按钮一起移除`);
  }
});

test('「立即生效」等状态标签是轻量的着色徽标，不再用滑块轨道那种深色实心底', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.doesNotMatch(code, /\.dsh-glance-tag\.is-hot\{[^}]*--glance-track/);
  assert.match(
    code,
    /\.dsh-glance-tag\.is-hot\{[^}]*color:var\(--glance-accent\)[^}]*background:color-mix\(in srgb,var\(--glance-accent\) 10%,transparent\)/,
  );
});

test('设置页不再包含原生 select、死下拉组件与 DSH UI primitives 依赖', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.equal(code.includes("className: 'dsh-glance-select'"), false, '原生下拉已移除');
  assert.equal(code.includes('function Dropdown'), false, '未使用的下拉组件已移除');
  assert.equal(code.includes('@deepseek-ai/dsh-client-ui-primitives'), false);
  assert.equal(code.includes('IconChevronDownOutlineRegular'), false);
  assert.equal(code.includes('h(Menu, {'), false);
  const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
  assert.equal(
    pkg.peerDependencies['@deepseek-ai/dsh-client-ui-primitives'],
    undefined,
    '不再依赖 DSH UI primitives',
  );
});
