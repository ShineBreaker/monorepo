// 仅在页面含 Mermaid 源码块时按需加载 mermaid 渲染器。
// 站点优先离线可用：CDN 不可达时保留源码块，不阻塞页面。
export function mountMermaid(): void {
  const blocks = Array.from(document.querySelectorAll<HTMLElement>('[data-mermaid]'));
  if (blocks.length === 0) return;

  const source = blocks.map((block) => block.textContent ?? '').join('\n');
  if (!source.trim()) return;

  // 动态说明符：类型系统不认远程 URL，这里刻意用变量绕开静态解析。
  const url = 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';
  void import(/* @vite-ignore */ url)
    .then((module) => {
      const mermaid = (module as { default: { initialize(options: Record<string, unknown>): void; run(options: Record<string, unknown>): Promise<void> } }).default;
      const dark = document.documentElement.getAttribute('data-palette') !== 'default-light'
        && document.documentElement.getAttribute('data-palette') !== 'gruvbox-light';
      mermaid.initialize({ startOnLoad: false, theme: dark ? 'dark' : 'default', securityLevel: 'strict' });
      return mermaid.run({ nodes: blocks });
    })
    .catch(() => { /* 离线或 CDN 不可用时保留源码块 */ });
}
