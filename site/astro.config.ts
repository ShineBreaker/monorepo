import { defineConfig } from 'astro/config';
import sitemap from '@astrojs/sitemap';

// 文档站与 blog 共用同一套 ASCII Orbit 设计语言，但内容源是仓库根 docs/。
// 站点部署在本仓库的 GitHub Pages 根路径下（仓库名 monorepo），
// 因此这里不设 base；本地预览用默认 4321 端口。
export default defineConfig({
  site: 'https://shinebreaker.github.io',
  integrations: [sitemap()],
});
