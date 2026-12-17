import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { messagesFor } from '../lib/i18n.js';

const REPO_URL = 'https://github.com/PC2005-cloud/dsh-pet';

test('设置页桌宠分组包含 dsh-pet 署名、仓库地址与素材许可（双语字典单源）', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  assert.match(code, /function PetAttribution/);
  assert.match(code, /'data-glance-section': 'pet'/);
  assert.match(code, /t\('ui\.attribution\.prefix'\)/);
  assert.match(code, /t\('ui\.attribution\.suffix'\)/);
  assert.ok(code.includes(REPO_URL), '设置页应包含 dsh-pet 仓库地址');

  for (const locale of ['zh-CN', 'en']) {
    const messages = messagesFor(locale);
    const prefix = messages['ui.attribution.prefix'];
    const suffix = messages['ui.attribution.suffix'];
    assert.equal(typeof prefix, 'string');
    assert.equal(typeof suffix, 'string');
    assert.ok(prefix.includes('dsh-pet v0.4.14'), `${locale} 署名缺少版本`);
    assert.ok(suffix.includes('MIT'), `${locale} 署名缺少 MIT 许可`);
    assert.ok(suffix.includes('CC BY-NC-SA 4.0'), `${locale} 署名缺少素材许可`);
  }

  const zh = messagesFor('zh-CN');
  assert.equal(zh['ui.attribution.prefix'], '桌宠形象与动画素材来自 dsh-pet v0.4.14（');
  for (const needle of [
    '仅在运行时读取用户本机已安装的 dsh-pet 素材',
    '本页面下载到 dsh-glance 数据目录的素材',
    '素材未随本程序分发',
  ]) {
    assert.ok(zh['ui.attribution.suffix'].includes(needle), `中文署名缺少：${needle}`);
  }

  const en = messagesFor('en');
  assert.match(en['ui.attribution.prefix'], /dsh-pet v0\.4\.14/);
  for (const needle of [
    'MIT',
    'CC BY-NC-SA 4.0',
    'installed locally at runtime',
    'downloaded to the dsh-glance data directory',
    'not distributed with this program',
  ]) {
    assert.ok(en['ui.attribution.suffix'].includes(needle), `英文署名缺少：${needle}`);
  }
});
