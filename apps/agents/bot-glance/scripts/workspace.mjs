import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export function workspacePackages() {
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], {
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    encoding: 'utf8',
    timeout: 30_000,
  });
  return JSON.parse(metadata).packages;
}
