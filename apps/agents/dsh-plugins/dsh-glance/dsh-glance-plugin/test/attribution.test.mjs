import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

test('设置页桌宠分组包含 dsh-pet 署名、仓库地址与素材许可', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  for (const needle of [
    'dsh-pet v0.4.14',
    'https://github.com/PC2005-cloud/dsh-pet',
    'CC BY-NC-SA 4.0',
    '只读使用用户本机',
    '素材未随本程序分发',
  ]) {
    assert.ok(code.includes(needle), `client.js 缺少署名文案：${needle}`);
  }
  assert.match(code, /function PetAttribution/);
  assert.match(code, /'data-glance-section': 'pet'/);
});
