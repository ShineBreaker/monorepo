import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

test('设置页桌宠分组包含 dsh-pet 署名、仓库地址与素材许可', async () => {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  for (const needle of [
    'dsh-pet v0.4.14',
    'https://github.com/PC2005-cloud/dsh-pet',
    'dsh-pet 的代码采用 MIT 许可',
    'CC BY-NC-SA 4.0',
    '仅在运行时读取用户本机已安装的 dsh-pet 素材',
    '本页面下载到 dsh-glance 数据目录的素材',
    '素材未随本程序分发',
  ]) {
    assert.ok(code.includes(needle), `client.js 缺少署名文案：${needle}`);
  }
  assert.match(code, /function PetAttribution/);
  assert.match(code, /'data-glance-section': 'pet'/);
});
