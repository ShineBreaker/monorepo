import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

export interface MatrixDocRoot {
  id: string;
  label: string;
  title: string;
  path: string;
}

interface MatrixProject {
  name: string;
  docs?: string;
  title?: string;
}

/** 读取 tooling/project-matrix.toml 的 [[project]] 段（只取 name/docs/title）。 */
function parseProjects(text: string): MatrixProject[] {
  const projects: MatrixProject[] = [];
  let current: MatrixProject | null = null;
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (line === '[[project]]') {
      current = { name: '' };
      projects.push(current);
      continue;
    }
    if (!current) continue;
    const field = /^(name|docs|title)\s*=\s*"([^"]*)"/.exec(line);
    if (field) (current as unknown as Record<string, string>)[field[1]!] = field[2]!;
  }
  return projects;
}

/** 文档站的项目分组：与 tooling/project-matrix.toml 同源，新增项目无需改站点代码。 */
export function matrixDocRoots(): MatrixDocRoot[] {
  const matrix = readFileSync(resolve(process.cwd(), '../tooling/project-matrix.toml'), 'utf8');
  return parseProjects(matrix)
    .filter((project) => project.name && project.docs)
    .map((project) => ({
      id: project.name,
      label: project.name.toUpperCase(),
      title: project.title ?? project.name,
      path: project.docs!.replace(/^docs\//, ''),
    }));
}
