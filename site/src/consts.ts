export const SITE = {
  title: 'DOCS',
  subtitle: '仓库所有文档的统一入口',
  description: 'Monorepo 的架构、工作流、工程准则，以及各项目的设计、规格与实现文档。',
  author: 'BrokenShine',
  url: 'https://shinebreaker.github.io',
} as const;

/** 站点不设 base：GitHub Pages 仓库站直接发布在根路径下。 */
export const BASE = import.meta.env.BASE_URL;

// BASE 在根路径下是 "/"（带尾斜杠），拼接时不能重复斜杠。
export const withBase = (path: string): string => `${BASE.replace(/\/$/, '')}${path}`;

export const MENU = [
  { label: 'Home', href: withBase('/') },
  { label: 'Repo', href: withBase('/architecture/') },
  { label: 'Projects', href: withBase('/projects/') },
  { label: 'Search', href: withBase('/search/') },
  { label: 'Blog', href: 'https://shinebreaker.github.io/blogs' },
  { label: 'GitHub', href: 'https://github.com/ShineBreaker/monorepo' },
] as const;

/** docs/ 顶层目录与侧栏分组；path 为空表示仓库级文档。 */
export const DOC_ROOTS = [
  { id: 'repo', label: 'REPO', title: '仓库级', path: '' },
  { id: 'agenote', label: 'AGENOTE', title: 'agenote', path: 'agenote' },
  { id: 'bot-glance', label: 'BOT-GLANCE', title: 'bot-glance', path: 'bot-glance' },
  { id: 'crossinbox', label: 'CROSSINBOX', title: 'crossinbox', path: 'crossinbox' },
  { id: 'dakala', label: 'DAKALA', title: 'dakala', path: 'dakala' },
  { id: 'dsh-glance', label: 'DSH-GLANCE', title: 'dsh-glance', path: 'dsh-glance' },
  { id: 'dsh-tui', label: 'DSH-TUI', title: 'dsh-tui', path: 'dsh-tui' },
  { id: 'guix-center', label: 'GUIX-CENTER', title: 'guix-center', path: 'guix-center' },
  { id: 'lzsync', label: 'LZSYNC', title: 'LZSync', path: 'lzsync' },
  { id: 'nosd', label: 'NOSD', title: 'nosd', path: 'nosd-monorepo' },
  { id: 'nosdshell', label: 'NOSDSHELL', title: 'nosdshell', path: 'nosdshell' },
  { id: 'nosd-gtk-theme', label: 'NOSD-GTK', title: 'nosd-gtk-theme', path: 'nosd-gtk-theme' },
  { id: 'pi-ui', label: 'PI-UI', title: 'pi-ui', path: 'pi-ui' },
  { id: 'termux-float-modern', label: 'TERMUX', title: 'termux-float-modern', path: 'termux-float-modern' },
] as const;

export const EXCERPT_LENGTH = 220;

export const PALETTE = {
  default: 'gruvbox-dark-hard',
  schemes: [
    { id: 'gruvbox-dark-hard', name: 'Gruvbox Dark Hard', signature: '#fe8019', variant: 'dark' },
    { id: 'nord', name: 'Nord', signature: '#88c0d0', variant: 'dark' },
    { id: 'solarized-dark', name: 'Solarized Dark', signature: '#2aa198', variant: 'dark' },
    { id: 'dracula', name: 'Dracula', signature: '#ea51b2', variant: 'dark' },
    { id: 'one-dark', name: 'One Dark', signature: '#61afef', variant: 'dark' },
    { id: 'default-light', name: 'Default Light', signature: '#7cafc2', variant: 'light' },
    { id: 'gruvbox-light', name: 'Gruvbox Light', signature: '#af3a03', variant: 'light' },
  ],
} as const;

export const GLOBE = { enabled: true } as const;

/** 文档内容授权：与仓库文档一致使用 CC BY 4.0。 */
export const CONTENT_LICENSE = {
  name: 'CC BY 4.0',
  url: 'https://creativecommons.org/licenses/by/4.0/deed.zh-hans',
} as const;
