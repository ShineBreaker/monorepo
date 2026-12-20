import { getCollection } from 'astro:content';
import { DOC_ROOTS } from '../consts';

export interface ProjectSummary {
  id: string;
  label: string;
  title: string;
  route: string;
  docs: Array<{ title: string; route: string; description: string }>;
}

/** 每个项目分组的落地信息，供首页与项目索引页共用。 */
export async function projectSummaries(): Promise<ProjectSummary[]> {
  const entries = await getCollection('docs');
  return DOC_ROOTS.filter((root) => root.id !== 'repo').map((root) => {
    const list = entries
      .filter((entry) => entry.data.project === root.id)
      .sort((a, b) => a.data.route.localeCompare(b.data.route));
    const index = list.find((entry) => entry.data.route === `/${root.id}/` || entry.data.route === `/${root.path}/`);
    return {
      id: root.id,
      label: root.label,
      title: root.title,
      route: index?.data.route ?? list[0]?.data.route ?? '/',
      docs: list
        .filter((entry) => !entry.data.isIndex)
        .map((entry) => ({ title: entry.data.label, route: entry.data.route, description: entry.data.description })),
    };
  });
}
