import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Loader, LoaderContext } from 'astro/loaders';
import { unified } from 'unified';
import remarkParse from 'remark-parse';
import remarkGfm from 'remark-gfm';
import remarkRehype from 'remark-rehype';
import rehypeRaw from 'rehype-raw';
import rehypeSlug from 'rehype-slug';
import rehypeAutolinkHeadings from 'rehype-autolink-headings';
import rehypeHighlight from 'rehype-highlight';
import rehypeStringify from 'rehype-stringify';
import { z } from 'astro/zod';
import { DOC_ROOTS } from '../consts';

const GITHUB_BLOB = 'https://github.com/ShineBreaker/monorepo/tree/main';

/** 目录里是否有可站内路由的 Markdown（递归一层足够判断常见形态）。 */
function hasMarkdown(dir: string): boolean {
  if (!existsSync(dir)) return false;
  try {
    return readdirSync(dir, { withFileTypes: true }).some((entry) =>
      entry.isFile() ? entry.name.endsWith('.md') : entry.isDirectory() && hasMarkdown(join(dir, entry.name)),
    );
  } catch {
    return false;
  }
}

export interface DocsLoaderOptions {
  /** 仓库根 docs/ 目录，相对项目根（site/）解析。 */
  base?: string;
}

/** docs/ 内的仓库相对路径 → 站点路由。 */
export function docRoute(repoPath: string): string {
  const cleaned = repoPath.replace(/^docs\//, '').replace(/\.md$/i, '');
  const parts = cleaned.split('/').filter(Boolean);
  if (parts[0] === 'nosd-monorepo') parts[0] = 'nosd';
  // index.md 是所在目录的落地页：路由就是目录本身。
  if (parts[parts.length - 1] === 'index') parts.pop();
  if (parts.length === 0) return '/';
  return `/${parts.map((part) => encodeURIComponent(part)).join('/')}/`;
}

/** 文件名 → 可读标题：0001-sqlite-hub → `0001 sqlite-hub`。 */
function humanizeTitle(stem: string): string {
  return stem.replace(/-/g, ' ').replace(/_/g, ' ').trim();
}

const HUMAN_TITLES: Record<string, string> = {
  AGENTS: 'Agent 入口',
  BUILD: '构建指南',
  CHANGELOG: '变更日志',
  CODING_STANDARDS: '编码规范',
  CONTEXT: '领域术语',
  CONTRIBUTING: '贡献指南',
  CREDITS: '致谢',
  DEBUGGING: '调试与取证',
  DECISIONS: '决策记录',
  DESIGN: '设计规范',
  DEVELOPMENT: '开发与验证',
  GLOSSARY: '术语表',
  PACKAGING: '打包说明',
  PLUGINS: '插件契约',
  PLUGIN_CAPABILITIES: '插件功能基线',
  RELEASE: '发版流程',
  RESEARCH: '事实依据',
  SPEC: '需求规格',
  TOOLS: '工具链',
  index: '总览',
  architecture: '架构',
  workflow: '工作流',
  'engineering-principles': '工程准则',
  'user-preferences': '用户偏好',
  design: '施工蓝图',
  'dev-native': '原生库构建',
  performance: '性能记录',
  technical: '技术说明',
  'technical.zh-CN': '技术说明（中文）',
  'ui-spec': '界面规范',
  'implementation-log': '实施记录',
  'kvantum-convergence-map': 'Kvantum 收敛图谱',
  'packaging-release-checklist': '打包发版清单',
  'radius-notes': '圆角与半径笔记',
  'shell-accent-decision': '强调色裁决',
  'shell-accent-scheme': '强调色方案',
  SETUP_PLAN: '实施清单',
  SETUP_AND_PLUGIN_CHANNELS: '宿主安装通道',
  'PI-API': 'Pi 接口边界',
  GUIX_ANDROID_BUILD: '在 Guix 上构建 Android',
  IMPROVEMENTS: '改进记录',
  CONFIGURATION: '配置参考',
  DESKTOP_PET: '桌宠',
  GUIDE: '使用指南',
  'minimal-repo': '最小配置骨架',
};

/** 侧栏与索引用的显示名：特定文件名映射 → `编号 · 标题` → 文档标题。 */
function docLabel(repoPath: string, title: string): string {
  const segments = repoPath.replace(/^docs\//, '').replace(/\.md$/i, '').split('/');
  const stem = segments[segments.length - 1] ?? '';
  const custom = HUMAN_TITLES[stem] ?? HUMAN_TITLES[stem.toUpperCase()];
  if (custom) return custom;
  // ADR / 决策文档以 0001- 开头：保留编号，便于按序号定位。
    const numberMatch = /^(\d{4})-(.+)$/.exec(stem);
  if (numberMatch) return `${numberMatch[1]} · ${title}`;
  return title;
}

function firstHeading(text: string): string | undefined {
  let inFence = false;
  for (const line of text.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    const match = /^#\s+(.+?)\s*$/.exec(line);
    if (match?.[1]) return match[1].replace(/[*`_]/g, '').trim();
  }
  return undefined;
}

function firstParagraph(text: string, limit = 220): string {
  const blocks = text.split(/\n{2,}/).map((block) => block.trim()).filter(Boolean);
  for (const block of blocks) {
    if (/^(#|```|\||!\[|<|---)/.test(block)) continue;
    const flat = block
      .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/[*`_>#]/g, '')
      .replace(/\s+/g, ' ')
      .trim();
    if (flat) return flat.length > limit ? `${flat.slice(0, limit).trimEnd()} …` : flat;
  }
  return '';
}

/** 读取 Jekyll 时代的 frontmatter；正文渲染前剥掉。 */
function frontmatter(text: string): { meta: Record<string, string>; rawBody: string } {
  const match = /^---\n([\s\S]*?)\n---\n/.exec(text);
  if (!match) return { meta: {}, rawBody: text };
  const meta: Record<string, string> = {};
  for (const line of match[1]!.split('\n')) {
    const pair = /^(\w+):\s*(.+)$/.exec(line.trim());
    if (pair?.[1] && pair[2]) meta[pair[1]] = pair[2].replace(/^["']|["']$/g, '').trim();
  }
  return { meta, rawBody: text.slice(match[0].length) };
}

/** 文档间相对链接 → 站点路由；docs 内的图片 → 站点静态资产。 */
function rewriteLinks(html: string, repoPath: string, root: string): string {
  const docDir = dirname(repoPath);
  const fix = (target: string): string => {
    if (/^(https?:|mailto:|data:|#|\/)/.test(target)) return target;
    const [pathPart, fragment] = target.split('#') as [string, string | undefined];
    if (!pathPart) return target;
    const abs = resolve('/', docDir, pathPart).replace(/\\/g, '/').replace(/^\//, '');
    if (!abs.startsWith('docs/')) return target;
    const suffix = fragment ? `#${fragment}` : '';
    if (/\.md$/i.test(abs)) return `${docRoute(abs)}${suffix}`;
    if (/\.(png|jpe?g|gif|svg|webp|woff2?|ico)$/i.test(abs)) {
      return `/assets/${abs.replace(/^docs\//, '')}`;
    }
    // 目录链接：有 index.md 的目录落到站点页；其余（如示例配置目录）指回仓库源码。
    const folder = join(root, abs);
    if (existsSync(join(folder, 'index.md')) || hasMarkdown(folder)) {
      return `${docRoute(`${abs}/index.md`)}${suffix}`;
    }
    return `${GITHUB_BLOB}/${abs}${suffix}`;
  };
  const attr = (name: string) =>
    new RegExp(`(<(?:a|img)\\b[^>]*?\\b${name}=")([^"]+)(")`, 'gi');
  return html
    .replace(attr('href'), (_m, pre: string, href: string, post: string) => `${pre}${fix(href)}${post}`)
    .replace(attr('src'), (_m, pre: string, src: string, post: string) => `${pre}${fix(src)}${post}`);
}

/**
 * 正文开头若就是文档标题，去掉它：页面 h1 已展示同一标题。
 * 只比对纯文本，避免把「## 0. 产品行为模型」这类真实章节误删。
 */
function dropDuplicateTitle(body: string, title: string): string {
  const lines = body.split('\n');
  let inFence = false;
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!;
    if (/^\s*(```|~~~)/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence || line.trim() === '') continue;
    const heading = /^#\s+(.+?)\s*$/.exec(line);
    if (!heading?.[1]) return body;
    const plain = heading[1].replace(/[*`_]/g, '').trim();
    if (plain === title.trim()) {
      lines.splice(0, index + 1);
      return lines.join('\n');
    }
    return body;
  }
  return body;
}

function shiftHeadings(html: string): string {
  return html.replace(/<(\/?)h([1-6])(\b[^>]*)>/gi, (_m, closing: string, level: string, attributes: string) => {
    const depth = Math.min(Number(level) + 1, 6);
    return `<${closing}h${depth}${attributes}>`;
  });
}

function headings(html: string): Array<{ depth: number; slug: string; text: string }> {
  const result: Array<{ depth: number; slug: string; text: string }> = [];
  for (const match of html.matchAll(/<h([2-4])\s[^>]*?\bid="([^"]+)"[^>]*>([\s\S]*?)<\/h\1>/g)) {
    const [, depth, slug, text] = match;
    if (!depth || !slug || text === undefined) continue;
    result.push({ depth: Number(depth), slug, text: text.replace(/<[^>]+>/g, '').replace(/#$/, '').trim() });
  }
  return result;
}

/**
 * 内容加载器：把仓库 docs/ 下的 Markdown 变成 docs 集合条目。
 * 每个 `.md` 是一个文档，`index.md` 是所在目录的落地页。
 */
export function docsLoader(options: DocsLoaderOptions = {}): Loader {
  const repoRoot = resolve(process.cwd(), '..');
  const docsDir = resolve(process.cwd(), options.base ?? '../docs');

  const findFiles = (): string[] => {
    const files: string[] = [];
    const walk = (dir: string): void => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = resolve(dir, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.isFile() && entry.name.endsWith('.md')) files.push(full);
      }
    };
    walk(docsDir);
    return files;
  };

  const repoPathOf = (file: string): string => relative(repoRoot, file).split(sep).join('/');

  const projectOf = (repoPath: string): string => {
    const root = repoPath.replace(/^docs\//, '').split('/')[0] ?? '';
    const known = DOC_ROOTS.find((item) => item.path === root && root !== '');
    return known ? known.id : 'repo';
  };

  // 目录落地页（index.md）的条目 id 取「目录名」，路由仍指向目录本身。
  const entryId = (repoPath: string): string => {
    const route = docRoute(repoPath).replace(/^\/|\/$/g, '');
    if (!route) return 'index';
    return route.replace(/\/index$/, '') || 'index';
  };

  const processFile = async (file: string, context: LoaderContext) => {
    const repoPath = repoPathOf(file);
    const { meta, rawBody } = frontmatter(readFileSync(file, 'utf8'));
    // 标题优先级：frontmatter → 首个 `#` 标题 → 文件名。
    // ADR 这类文档没有 `#` 标题，用文件名比拿正文首句更像标题。
    const title = meta.title || firstHeading(rawBody) || humanizeTitle(basename(repoPath, '.md'));
    const body = dropDuplicateTitle(rawBody, title);

    const rendered = await unified()
      .use(remarkParse)
      .use(remarkGfm)
      .use(remarkRehype, { allowDangerousHtml: true })
      .use(rehypeRaw)
      .use(rehypeSlug)
      .use(rehypeAutolinkHeadings, {
        behavior: 'append',
        properties: { class: 'headerlink', ariaHidden: 'true', tabIndex: -1 },
        content: { type: 'text', value: '#' },
      })
      .use(rehypeHighlight, { detect: false })
      .use(rehypeStringify)
      .process(body);

    // 页面自带一个 h1；正文标题整体下沉一级，避免一页两个 h1。
    let html = rewriteLinks(shiftHeadings(String(rendered)), repoPath, repoRoot);
    // Mermaid 图交给浏览器渲染；这里标出语言并标记容器，避免被当作普通代码高亮。
    html = html.replace(
      /<pre><code class="([^"]*language-mermaid[^"]*)"([^>]*)>/g,
      '<pre class="mermaid-source"><code class="$1" data-mermaid$2>',
    );

    const data = await context.parseData({
      id: entryId(repoPath),
      filePath: repoPath,
      data: {
        title,
        label: docLabel(repoPath, title),
        project: projectOf(repoPath),
        description: meta.description ?? firstParagraph(body),
        isIndex: basename(repoPath) === 'index.md',
        route: docRoute(repoPath).replace(/\/index$/, '/'),
        repoPath,
        order: meta.nav_order ? Number.parseInt(meta.nav_order, 10) : 999,
      },
    });

    return {
      id: entryId(repoPath),
      data,
      filePath: repoPath,
      rendered: { html, metadata: { headings: headings(html) } },
    };
  };

  let watched = false;

  const load = async (context: LoaderContext): Promise<void> => {
    context.store.clear();
    for (const file of findFiles()) {
      try {
        context.store.set(await processFile(file, context));
      } catch (error) {
        context.logger.error(`[docs-loader] 解析失败 ${file}: ${String(error)}`);
      }
    }

    const watcher = context.watcher;
    if (watcher && !watched) {
      watched = true;
      for (const event of ['add', 'change', 'unlink'] as const) {
        watcher.on(event, (changed: string | URL) => {
          const changedPath = typeof changed === 'string' ? changed : fileURLToPath(changed);
          if (!changedPath.endsWith('.md')) return;
          if (relative(docsDir, changedPath).startsWith('..')) return;
          if (basename(changedPath).startsWith('.#')) return;
          if (event === 'unlink') {
            context.store.delete(entryId(repoPathOf(changedPath)));
            return;
          }
          void processFile(changedPath, context)
            .then((entry) => context.store.set(entry))
            .catch((error: unknown) => context.logger.error(`[docs-loader] 解析失败 ${changedPath}: ${String(error)}`));
        });
      }
    }
  };

  return {
    name: 'docs-loader',
    load,
    schema: z.object({
      title: z.string(),
      label: z.string(),
      project: z.string(),
      description: z.string(),
      isIndex: z.boolean(),
      route: z.string(),
      repoPath: z.string(),
      order: z.number(),
    }),
  };
}
