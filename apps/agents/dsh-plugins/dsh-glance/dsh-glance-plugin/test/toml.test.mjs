import test from 'node:test';
import assert from 'node:assert/strict';
import { LocalizedError } from '../lib/i18n.js';
import { parseToml, serializeToml } from '../lib/toml.js';
import {
  SECTION_ORDER,
  configFromDocument,
  defaultConfig,
  schemaEntries,
} from '../lib/schema.js';

const DEFAULT_TEXT = `[dsh]
url = "http://127.0.0.1:3080"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5

[main_window]
width = 1100
height = 760
opacity = 0.90
blur = true
blur_radius = 20
inject_transparent_css = true
open_on_startup = false
idle_destroy_enabled = true
idle_destroy_secs = 600

[widget]
enabled = true
layer = "top" # "top" or "overlay"
size = 52
opacity = 0.92
long_press_ms = 280
pos_x = -1 # -1 aligns to the lower-right corner on first launch
pos_y = -1
icon_path = ""
done_toast_secs = 6

[ui]
language = "zh-CN"
`;

const KEYS_BY_SECTION = Object.fromEntries(
  SECTION_ORDER.map(section => [
    section,
    schemaEntries()
      .filter(entry => entry.section === section)
      .map(entry => entry.key.slice(section.length + 1)),
  ]),
);
const FLOAT_PATHS = schemaEntries()
  .filter(entry => entry.kind === 'float')
  .map(entry => entry.key);

test('默认配置文本解析后与 Rust 默认值一致，并能写回再读', () => {
  const parsed = parseToml(DEFAULT_TEXT);
  assert.deepEqual(parsed, {
    dsh: {
      url: 'http://127.0.0.1:3080',
      home: '~/.dsh',
      retry_max_attempts: 5,
      retry_step_secs: 5,
    },
    main_window: {
      width: 1100,
      height: 760,
      opacity: 0.9,
      blur: true,
      blur_radius: 20,
      inject_transparent_css: true,
      open_on_startup: false,
      idle_destroy_enabled: true,
      idle_destroy_secs: 600,
    },
    widget: {
      enabled: true,
      layer: 'top',
      size: 52,
      opacity: 0.92,
      long_press_ms: 280,
      pos_x: -1,
      pos_y: -1,
      icon_path: '',
      done_toast_secs: 6,
    },
    ui: {
      language: 'zh-CN',
    },
  });

  const extracted = configFromDocument(parsed);
  assert.deepEqual(extracted.errors, []);
  assert.deepEqual(extracted.config, defaultConfig());

  const text = serializeToml(parsed, {
    preferTables: SECTION_ORDER,
    preferKeys: KEYS_BY_SECTION,
    floatPaths: FLOAT_PATHS,
  });
  assert.deepEqual(parseToml(text), parsed);
  assert.match(text, /opacity = 0\.9\n/);
  assert.match(text, /opacity = 0\.92\n/);
  assert.ok(text.indexOf('[dsh]') < text.indexOf('[main_window]'));
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[widget]'));
  assert.ok(text.indexOf('[widget]') < text.indexOf('[ui]'));
});

test('注释、字符串转义、字面量字符串与带引号的键', () => {
  const source = `# leading comment
[dsh]
url = "http://127.0.0.1:3080/#hash-is-not-comment" # trailing comment
home = 'C:\\Users\\me\\.dsh'
"quoted key" = "line\\n\\t\\"quote\\"\\\\ \\u4e2d"
`;
  const parsed = parseToml(source);
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/#hash-is-not-comment');
  assert.equal(parsed.dsh.home, 'C:\\Users\\me\\.dsh');
  assert.equal(parsed.dsh['quoted key'], 'line\n\t"quote"\\ 中');

  const text = serializeToml(parsed, { preferTables: SECTION_ORDER });
  assert.deepEqual(parseToml(text), parsed);
  assert.match(text, /"quoted key" = "line\\n\\t\\"quote\\"\\\\ 中"/);
});

test('数组支持跨行与注释，浮点按浮点写回', () => {
  const parsed = parseToml(`nums = [1, 2.5, 3.0]
words = [
  "a", # comment
  'b',
]
flags = [true, false]
`);
  assert.deepEqual(parsed.nums, [1, 2.5, 3]);
  assert.deepEqual(parsed.words, ['a', 'b']);
  assert.deepEqual(parsed.flags, [true, false]);

  const text = serializeToml(parsed);
  assert.match(text, /nums = \[1, 2\.5, 3\.0\]/);
  assert.match(text, /words = \["a", "b"\]/);
  assert.match(text, /flags = \[true, false\]/);

  const floats = serializeToml(
    { a: 1, b: 0, c: 0.9, d: -0 },
    { floatPaths: ['a', 'b', 'd'] },
  );
  assert.match(floats, /a = 1\.0\n/);
  assert.match(floats, /b = 0\.0\n/);
  assert.match(floats, /c = 0\.9\n/);
  assert.match(floats, /d = -0\.0\n/);
});

test('未知键里的浮点保持浮点类型，未知空表不丢', () => {
  const source = `[extra]
ratio = 1.0
sci = 1e5
tiny = -0.0
nested = [[1.0, 2], [3.0]]

[empty]

[outer]
[outer.inner]
value = 2.0
`;
  const parsed = parseToml(source);
  const text = serializeToml(parsed);
  assert.match(text, /ratio = 1\.0\n/);
  assert.match(text, /sci = 100000\.0\n/);
  assert.match(text, /tiny = -0\.0\n/);
  assert.match(text, /nested = \[\[1\.0, 2\], \[3\.0\]\]/);
  assert.match(text, /\[empty\]/);
  assert.match(text, /\[outer\.inner\]\nvalue = 2\.0\n/);
  assert.deepEqual(parseToml(text), parsed);
});

test('未知键与未知表的值和顺序都被保留，已知表按固定顺序输出', () => {
  const source = `top = "root"
[zeta]
a = 1
[dsh]
url = "http://127.0.0.1:3080"
custom = "keep me"
[widget]
size = 52
custom_widget = true
[alpha]
[alpha.beta]
k = "v"
[main_window]
width = 1100
`;
  const parsed = parseToml(source);
  const text = serializeToml(parsed, {
    preferTables: SECTION_ORDER,
    preferKeys: KEYS_BY_SECTION,
    floatPaths: FLOAT_PATHS,
  });
  const reparsed = parseToml(text);
  assert.deepEqual(reparsed, parsed);
  assert.equal(reparsed.dsh.custom, 'keep me');
  assert.equal(reparsed.widget.custom_widget, true);
  assert.equal(reparsed.alpha.beta.k, 'v');
  assert.equal(reparsed.zeta.a, 1);
  assert.equal(reparsed.top, 'root');
  assert.ok(text.indexOf('top = "root"') < text.indexOf('[dsh]'));
  assert.ok(text.indexOf('[dsh]') < text.indexOf('[main_window]'));
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[widget]'));
  assert.ok(text.indexOf('[widget]') < text.indexOf('[zeta]'));
  assert.ok(text.indexOf('[zeta]') < text.indexOf('[alpha.beta]'));
});

test('CRLF 与 BOM 可以解析', () => {
  const parsed = parseToml('\uFEFF[a]\r\nk = 1\r\n');
  assert.deepEqual(parsed, { a: { k: 1 } });
});

test('不支持的 TOML 语法安全抛错', () => {
  const invalid = [
    'x = { a = 1 }',
    'x = """hi"""',
    "x = '''hi'''",
    'x = 1979-05-27',
    'x = 1979-05-27T07:32:00Z',
    'x = "bad\\q"',
    'x = "unterminated',
    'x = [1, 2',
    'x = 1 2',
    'x = 0x10',
    'x = 1_000',
    'x = truex',
    '[[products]]',
    'a = 1\na = 2',
    '[a]\nk = 1\n[a]\nk = 2',
    'x =',
    'a b = 1',
    'x = "line\nbreak"',
  ];
  for (const source of invalid) {
    assert.throws(
      () => parseToml(source),
      /line \d+, column \d+:/,
      `应当拒绝：${JSON.stringify(source)}`,
    );
  }
});

test('TOML 解析诊断保持英文 detail 格式与行列信息，不随 locale 变化', () => {
  for (const source of ['x = { a = 1 }', 'a = 1\na = 2', '[[products]]']) {
    assert.throws(() => parseToml(source), error => {
      assert.ok(!(error instanceof LocalizedError));
      assert.match(error.message, /^line \d+, column \d+: /);
      assert.match(error.message, /inline tables are not supported|duplicate key "a"|array of tables is not supported/);
      return true;
    });
  }
});

test('TOML 序列化/类型守卫使用 LocalizedError 且支持双语', () => {
  const cases = [
    {
      run: () => parseToml(42),
      key: 'toml.content_must_be_string',
      zh: 'TOML 内容必须是字符串',
      en: 'TOML content must be a string',
    },
    {
      run: () => serializeToml(null),
      key: 'toml.document_root_table',
      zh: 'TOML 文档顶层必须是表',
      en: 'TOML document root must be a table',
    },
    {
      run: () => serializeToml({ bad: Number.NaN }),
      key: 'toml.non_finite_number',
      zh: 'TOML 不支持 NaN 或无穷大',
      en: 'TOML does not support NaN or infinity',
    },
    {
      run: () => serializeToml({ huge: Number.MAX_SAFE_INTEGER + 1 }),
      key: 'toml.integer_out_of_range',
      zh: '整数超出可安全表示的范围',
      en: 'Integer is outside the safely representable range',
    },
    {
      run: () => serializeToml({ bad: () => 1 }),
      key: 'toml.unsupported_value_type',
      zh: '无法序列化的值类型：function',
      en: 'Unsupported value type for serialization: function',
    },
  ];
  for (const item of cases) {
    assert.throws(item.run, error => {
      assert.ok(error instanceof LocalizedError);
      assert.equal(error.key, item.key);
      assert.equal(error.message, item.zh);
      assert.equal(error.format('en'), item.en);
      return true;
    });
  }
  assert.throws(
    () => serializeToml({ bad: null }),
    error => {
      assert.equal(error.key, 'toml.unsupported_value_type');
      assert.equal(error.message, '无法序列化的值类型：null');
      assert.equal(error.format('en'), 'Unsupported value type for serialization: null');
      return true;
    },
  );
});
