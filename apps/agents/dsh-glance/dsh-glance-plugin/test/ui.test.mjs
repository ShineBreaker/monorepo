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
    'pet.default_cwd',
    'pet.auto_new_session_secs',
    'pet.ds_bot_enabled',
    'pet.ds_bot_id',
    'theme.palette',
    'theme.variant',
    'theme.custom_colors',
  ]);

  const style = code.indexOf("'data-glance-section': 'style'");
  const pet = code.indexOf("'data-glance-section': 'pet'");
  const light = code.indexOf("'data-glance-section': 'light'");
  const advanced = code.indexOf("id: 'dsh-glance-advanced'");
  assert.ok(style > 0 && pet > style && light > pet, '分组顺序应为 界面样式 → 桌面伴侣 → 轻量模式');
  assert.ok(code.includes("t('ui.style.title')"), '第一组标题改为界面样式');
  assert.equal(messagesFor('zh-CN')['ui.style.title'], '界面样式');
  assert.equal(messagesFor('en')['ui.style.title'], 'Interface style');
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
    'data.dsBot',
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

test('配色方案并入界面样式分组，经 DSH 官方主题覆盖层下发，不再放进高级组', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  const style = code.indexOf("'data-glance-section': 'style'");
  const themeCard = code.indexOf("'data-glance-theme': ''");
  const pet = code.indexOf("'data-glance-section': 'pet'");
  assert.ok(style > 0 && themeCard > style && pet > themeCard, '配色卡片位于界面样式分组内、桌宠分组之前');
  assert.ok(code.indexOf('dsh-glance-preview-pane') < themeCard, '模糊预览仍在配色之前');

  for (const needle of [
    "inject: ['slots', 'theme']",
    'overrideTokens(THEME_SOURCE, tokens)',
    "'--dsw-static-'",
    'formatAlpha(',
    'formatHex(',
    "'data-glance-scheme': option",
    "'data-glance-theme-custom': ''",
    "setValue('theme.variant'",
  ]) {
    assert.ok(code.includes(needle), `配色实现缺少：${needle}`);
  }
  assert.ok(!code.includes('reapplyThemeStyle'), '不再直接写 body.style 注入主题');
  assert.ok(!code.includes('color-mix(in srgb, var(--base'), '配色映射不再生成运行时 color-mix');
  assert.ok(!code.includes('BASE16_PRESETS'), '旧的自造 base16 预设已移除');

  // 色彩深度不再是标题旁的分段控件，而是选中卡片上的徽标：点一下切换，图标层数跟着深度走。
  assert.ok(!code.includes('dsh-glance-segment'), '分段控件已移除');
  assert.match(code, /role: 'radio',\s+tabIndex: 0,\s+'aria-checked': selected,/, '配色卡片改为可容纳嵌套按钮的容器');
  assert.ok(code.includes("event.key !== 'Enter' && event.key !== ' '"), '卡片容器保留键盘选中');
  for (const needle of [
    "h(DepthBadge, {",
    "name: 'layers'",
    "'data-glance-depth'",
    "colorCount(valueOf('theme.custom_colors')) === 16",
  ]) {
    assert.ok(code.includes(needle), `色彩深度徽标缺少：${needle}`);
  }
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

  const advancedStart = code.indexOf('const ADVANCED_GROUPS');
  const advancedEnd = code.indexOf('const SLIDER_FIELDS');
  const advancedSource = code.slice(advancedStart, advancedEnd);
  for (const key of ['theme.palette', 'theme.variant', 'theme.custom_colors', 'pet.default_cwd', 'pet.auto_new_session_secs']) {
    assert.ok(!advancedSource.includes(`'${key}'`), `${key} 已在主面板，不应留在高级组`);
  }
  assert.ok(!('advanced.group.theme' in messagesFor('zh-CN')), '主题高级组标题已移除');
  assert.equal(messagesFor('zh-CN')['ui.theme.palette_label'], '配色方案');
  assert.equal(messagesFor('en')['ui.theme.palette_label'], 'Color scheme');
});

test('桌宠卡片：DS-Bot 开关在选宠之后，开启后隐藏默认工作区与自动新会话', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  const petSection = code.indexOf("'data-glance-section': 'pet'");
  const picker = code.indexOf("'data-glance-pet-picker': ''");
  const dsBotSwitch = code.indexOf('dsBotInstalled && dsBotEnabledEntry');
  const dsBotId = code.indexOf("'data-glance-pet-ds-bot': ''");
  const cwd = code.indexOf("'data-glance-pet-cwd': ''");
  const newSession = code.indexOf("'data-glance-pet-new-session': ''");
  const detailLink = code.indexOf("revealAdvanced('dsh-glance-advanced-companion')");
  assert.ok(petSection > 0 && picker > petSection && dsBotSwitch > picker, 'DS-Bot 开关紧跟选择桌宠');
  assert.ok(dsBotId > dsBotSwitch && cwd > dsBotId && newSession > cwd, '开关 → 绑定项 → 默认工作区 → 自动新会话');
  assert.ok(detailLink > newSession, '控件位于详细设置入口之前');
  assert.ok(code.includes("const dsBotOn = dsBotInstalled && valueOf('pet.ds_bot_enabled') === true;"));
  assert.ok(code.includes('petCwdEntry && !dsBotOn'), '开启 DS-Bot 后隐藏默认工作目录');
  assert.ok(code.includes('petNewSessionEntry && !dsBotOn'), '开启 DS-Bot 后隐藏自动新会话秒数');
  assert.ok(code.includes('setDsBotInstalled(Boolean(data.dsBot && data.dsBot.installed));'), '开关是否出现取决于服务端安装检测');
  assert.ok(code.includes("dsBotKeys.concat(['pet.ds_bot_endpoint', 'pet.ds_bot_token'])"), '未装 DS-Bot 时高级组也不显示其连接字段');
});

test('设置页改动即自动保存：没有保存 / 重新加载按钮与配置路径，保存串行提交', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

  for (const removed of ["t('ui.action.save')", "t('ui.action.reload')", "t('ui.page.config_path')", 'setConfigPath']) {
    assert.equal(code.includes(removed), false, `不应再有：${removed}`);
  }
  for (const needle of ["t('ui.action.saving')", "t('ui.notice.saved')", 'ctl.again = true', 'ctl.edited === ctl.saved']) {
    assert.ok(code.includes(needle), `自动保存缺少：${needle}`);
  }
  // 滑块与文本输入等用户停手再提交，开关与选择立刻提交。
  assert.ok(code.includes("setValue('main_window.blur_radius', Math.round(next), 400)"));
  assert.ok(code.includes("setValue('pet.default_cwd', event.target.value, 500)"));
  assert.ok(code.includes("onChange: next => setValue('pet.enabled', next)"), '开关立即提交');
  assert.ok(code.includes("updateField(customColorsEntry, JSON.stringify(next), 400)"));
  for (const removed of ['ui.action.save', 'ui.action.reload', 'ui.page.config_path']) {
    assert.equal(removed in messagesFor('zh-CN'), false, `${removed} 的文案应随按钮一起移除`);
    assert.equal(removed in messagesFor('en'), false, `${removed} 的文案应随按钮一起移除`);
  }
});

test('「立即生效」等状态标签是轻量的着色徽标，不再用滑块轨道那种深色实心底', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.doesNotMatch(code, /\.dsh-glance-tag\.is-hot\{[^}]*--glance-track/);
  assert.match(code, /\.dsh-glance-tag\.is-hot\{[^}]*color:var\(--glance-accent\)[^}]*background:color-mix\(in srgb,var\(--glance-accent\) 10%,transparent\)/);
});

test('枚举字段用 DSH 自带的 Menu 胶囊下拉，不再用原生 select', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.equal(code.includes("className: 'dsh-glance-select'"), false, '原生下拉已移除');
  for (const needle of [
    "require('@deepseek-ai/dsh-client-ui-primitives')",
    'h(Menu, {',
    "'aria-haspopup': 'menu'",
    'minWidthFromAnchor: true',
    "className: 'dsh-glance-dropdown'",
    'h(IconChevronDownOutlineRegular,',
  ]) {
    assert.ok(code.includes(needle), `DSH 下拉缺少：${needle}`);
  }
  const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
  assert.ok(pkg.peerDependencies['@deepseek-ai/dsh-client-ui-primitives'], '依赖 DSH 界面组件包应声明为 peer');
});
