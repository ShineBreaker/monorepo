import { defineCollection } from 'astro:content';
import { docsLoader } from './loaders/docs-loader';

// 文档内容是仓库根的 docs/；站点不复制文档，只渲染。
const docs = defineCollection({
  loader: docsLoader({ base: '../docs' }),
});

export const collections = { docs };
