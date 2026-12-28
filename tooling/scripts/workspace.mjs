// 跨项目共享：读取当前目录所在 Cargo workspace 的全部包（name/version）。
import { execFileSync } from 'node:child_process';

export function workspacePackages() {
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], {
    cwd: process.cwd(),
    encoding: 'utf8',
    timeout: 30_000,
  });
  return JSON.parse(metadata).packages;
}
