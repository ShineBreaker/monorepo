import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { schemaEntries } from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';

test('设置页按约定顺序展示最关键设置，并使用 DSH 设计 token', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  const visibleMatch = code.match(/const VISIBLE_KEYS = \[([\s\S]*?)\];/);
  assert.ok(visibleMatch, '应当声明主页面上的关键字段');
  const visibleKeys = [...visibleMatch[1].matchAll(/'([^']+)'/g)].map(match => match[1]);
  assert.deepEqual(visibleKeys, [
    'main_window.blur',
    'main_window.blur_radius',
    'pet.enabled',
    'pet.selected',
    'main_window.idle_destroy_enabled',
    'main_window.idle_destroy_secs',
  ]);

  const blur = code.indexOf("'data-glance-section': 'blur'");
  const pet = code.indexOf("'data-glance-section': 'pet'");
  const light = code.indexOf("'data-glance-section': 'light'");
  const advanced = code.indexOf("id: 'dsh-glance-advanced'");
  assert.ok(blur > 0 && pet > blur && light > pet, '分组顺序应为 模糊 → 桌面伴侣 → 轻量模式');
  assert.ok(advanced > light, '高级折叠应位于关键设置之后');
  assert.ok(!code.includes("'data-glance-section': 'widget'"), '悬浮窗不再单独成组');
  assert.ok(code.includes("t('ui.pet.enabled_label')"), '总开关应统一为显示桌面伴侣');
  assert.equal(messagesFor('zh-CN')['ui.pet.enabled_label'], '显示桌面伴侣');
  assert.equal(messagesFor('en')['ui.pet.enabled_label'], 'Show desktop companion');
  assert.ok(code.includes("'dsh-glance-advanced-companion'"), '详细设置应跳到合并后的桌面伴侣分组');

  // 所有未放在主页面的字段都归入“高级”分组（含新增的 ui.language）。
  const advancedStart = code.indexOf('const ADVANCED_GROUPS');
  const advancedEnd = code.indexOf('const SLIDER_FIELDS');
  const advancedSource = code.slice(advancedStart, advancedEnd);
  assert.ok(advancedSource.includes("'ui.language'"));
  assert.ok(advancedSource.includes("t('advanced.group.ui')"));
  for (const entry of schemaEntries()) {
    if (visibleKeys.includes(entry.key)) continue;
    assert.ok(advancedSource.includes(`'${entry.key}'`), `${entry.key} 应出现在高级设置中`);
  }

  for (const token of [
    '--dsw-alias-settings-card-fill',
    '--dsw-alias-settings-card-stroke',
    '--dsw-radius-xl',
    '--dsw-alias-brand-primary',
    '--dsw-alias-bg-layer-3',
  ]) {
    assert.ok(code.includes(token), `样式应使用 DSH token ${token}`);
  }
  for (const needle of [
    "role: 'switch'",
    "type: 'range'",
    "'data-glance-pet-picker': ''",
    'dsh-glance-preview',
    'dsh-glance-flow',
    "t('ui.advanced.title')",
    'data.pets',
    'data.hiddenPets',
    'data-glance-pet-download',
    "t('ui.pet.download_button')",
    "setValue('pet.selected'",
  ]) {
    assert.ok(code.includes(needle), `设置页缺少关键能力：${needle}`);
  }
  assert.equal(messagesFor('zh-CN')['ui.advanced.title'], '高级设置');
  assert.equal(messagesFor('en')['ui.advanced.title'], 'Advanced settings');
  assert.match(messagesFor('zh-CN')['ui.pet.download_button'], /下载桌宠素材/);
  assert.match(messagesFor('en')['ui.pet.download_button'], /Download pet assets/);
});

test('高级字段统一为左文右控件，开关不再被列布局居中', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.match(code, /\.dsh-glance-field\{[^}]*flex-direction:row[^}]*justify-content:space-between/);
  assert.match(code, /\.dsh-glance-field-control\{[^}]*justify-content:flex-end/);
  assert.match(code, /\.dsh-glance-field-slider\{flex-direction:column[^}]*align-items:stretch/);
  assert.ok(!code.includes("dsh-glance-field dsh-glance-row-inline"), '开关字段不叠加列布局的 row-inline 类');
  assert.ok(code.includes("className: 'dsh-glance-field-control'"), '控件应放在右侧控制列');
  assert.ok(code.includes('.dsh-glance-field-control .dsh-glance-input{width:240px'), '右侧输入框宽度统一');
  assert.ok(code.includes('.dsh-glance-field-control .dsh-glance-input.is-short{width:120px'), '数字输入框宽度统一');
});

test('桌宠卡片内直接显示默认工作区与自动新会话秒数，且在详细设置入口之前', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  const petSection = code.indexOf("'data-glance-section': 'pet'");
  const cwd = code.indexOf("'data-glance-pet-cwd': ''");
  const newSession = code.indexOf("'data-glance-pet-new-session': ''");
  const detailLink = code.indexOf("revealAdvanced('dsh-glance-advanced-companion')");
  assert.ok(petSection > 0 && cwd > petSection && newSession > cwd, '两个控件在桌宠卡片内');
  assert.ok(detailLink > newSession, '控件位于详细设置入口之前');

  const advancedStart = code.indexOf('const ADVANCED_GROUPS');
  const advancedEnd = code.indexOf('const SLIDER_FIELDS');
  const advancedSource = code.slice(advancedStart, advancedEnd);
  assert.ok(advancedSource.includes("'pet.default_cwd'"), '默认工作区归入桌面伴侣高级组');
  assert.ok(advancedSource.includes("'pet.auto_new_session_secs'"), '自动新会话秒数归入桌面伴侣高级组');
  assert.ok(advancedSource.includes("'theme.palette'"), '配色方案归入主题高级组');
  assert.ok(advancedSource.includes("'theme.custom_colors'"), '自定义配色归入主题高级组');
  assert.ok(advancedSource.includes("t('advanced.group.theme')"), '主题高级组有本地化标题');
  assert.ok(messagesFor('zh-CN')['advanced.group.theme'] && messagesFor('en')['advanced.group.theme']);
});

