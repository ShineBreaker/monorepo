import { readdirSync, readFileSync } from 'node:fs';
import { basename, relative, resolve, sep } from 'node:path';
import type { APIRoute, GetStaticPaths } from 'astro';

// docs/ 里的图片资源随文档一起发布：构建时把它们作为静态资产输出到
// /assets/<docs 内路径>，与 docs-loader 里改写后的 <img src> 对齐。
const docsDir = resolve(process.cwd(), '../docs');
const MIME: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  svg: 'image/svg+xml',
  webp: 'image/webp',
  ico: 'image/x-icon',
};

function imageFiles(): string[] {
  const files: string[] = [];
  const walk = (dir: string): void => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = resolve(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && MIME[entry.name.split('.').pop()?.toLowerCase() ?? '']) files.push(full);
    }
  };
  walk(docsDir);
  return files;
}

export const getStaticPaths: GetStaticPaths = () =>
  imageFiles().map((file) => ({
    params: { path: relative(docsDir, file).split(sep).join('/') },
  }));

export const GET: APIRoute = ({ params }) => {
  const rel = params.path ?? '';
  // 目标必须落在 docs/ 内，避免 ../ 逃逸
  const target = resolve(docsDir, rel);
  if (!target.startsWith(docsDir + sep) || !MIME[target.split('.').pop()?.toLowerCase() ?? '']) {
    return new Response('Not found', { status: 404 });
  }
  const type = MIME[basename(target).split('.').pop()?.toLowerCase() ?? ''] ?? 'application/octet-stream';
  return new Response(readFileSync(target), { headers: { 'Content-Type': type } });
};
