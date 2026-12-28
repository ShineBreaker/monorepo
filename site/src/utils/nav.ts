import { getCollection } from 'astro:content';
import { DOC_ROOTS } from '../consts';

const GROUP_TITLES: Record<string, string> = {
  adr: '架构决策（ADR）',
  shell: 'nosdshell',
  'gtk-theme': 'GTK 主题',
  research: '调研记录',
  engineering: '工程文档',
  design: '设计文档',
  legacy: '上游存档（legacy）',
  plans: '计划',
  packages: '组件',
  examples: '示例',
  assets: '资源',
};

export interface DocNode {
  title: string;
  route: string;
  children: DocNode[];
}

export interface DocGroup extends DocNode {
  isRepo: boolean;
  label: string;
}

export async function docNav(): Promise<DocGroup[]> {
  const entries = await getCollection('docs');
  const byProject = new Map<string, typeof entries>();
  for (const entry of entries) {
    const list = byProject.get(entry.data.project) ?? [];
    list.push(entry);
    byProject.set(entry.data.project, list);
  }

  const groups: DocGroup[] = [];
  for (const root of DOC_ROOTS) {
    const list = byProject.get(root.id);
    if (!list || list.length === 0) continue;

    const children: DocNode[] = [];
    const grouped = new Map<string, typeof entries>();
    for (const entry of [...list].sort((a, b) => a.data.order - b.data.order || a.data.route.localeCompare(b.data.route))) {
      const segments = entry.data.route.replace(/^\//, '').replace(/\/$/, '').split('/');
      const leaf = segments[segments.length - 1]!;
      if (leaf === 'index') continue;
      if (segments.length <= 2) {
        children.push({ title: entry.data.label, route: entry.data.route, children: [] });
        continue;
      }
      const bucket = grouped.get(segments[1]!) ?? [];
      bucket.push(entry);
      grouped.set(segments[1]!, bucket);
    }
    for (const [key, items] of [...grouped.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
      children.push({
        title: GROUP_TITLES[key] ?? key,
        route: items[0]!.data.route,
        children: items.map((item) => ({ title: item.data.label, route: item.data.route, children: [] })),
      });
    }

    const indexEntry = list.find((entry) => entry.data.isIndex && entry.data.route === `/${root.id === 'repo' ? '' : root.id}/`);
    groups.push({
      title: root.title,
      label: root.label,
      route: indexEntry?.data.route ?? list[0]!.data.route,
      isRepo: root.id === 'repo',
      children,
    });
  }
  return groups;
}
