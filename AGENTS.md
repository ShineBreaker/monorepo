# monorepo 约定

> 10 个原本独立的仓库并入 `apps/`。各项目自带 `AGENTS.md`、`README.md` 与构建约定，进入项目目录后以项目自己的文件为准；本文件只写跨项目约定，保持精简。

## 根目录

项目导航见 [README.md](README.md)。根下只放跨项目的部分：

| 路径                                               | 内容                                                   |
| -------------------------------------------------- | ------------------------------------------------------ |
| `.github/workflows/`                               | 全部 CI 与发版 workflow，命名 `<项目名>-ci.yml`、`<项目名>-release.yml` |
| `.github/scripts/`                                 | 发版共用的脚本：`source-archive.sh` 从 tag 提交切出项目源码包 |
| `.guix-channel`、`modules/monorepo/`               | 开发期 Guix 包定义；固定版本的正式定义在 jeans channel |
| `.claude-plugin/marketplace.json`                  | agenote 插件市场清单，宿主只认仓库根这一份             |
| `.gitattributes`                                   | 全仓库唯一的 Git LFS 规则                              |
| `.agents/skills/`、`skills-lock.json`               | 全部项目的 agent skills；`skills-lock.json` 记录来自上游的那批 |
| `.claude/skills/`                                  | 指向 `.agents/skills/` 的软链，Claude Code 只认这个路径   |

## 约定

- **发版**：各项目独立版本与 CHANGELOG，发布 tag 为 `<项目名>-vX.Y.Z`，打在 `main` 的提交上。并入时迁入的历史 tag（含 agenote 早期的 13 个裸 `v*`）只作追溯：它们指向的提交里 workflow 还在子目录，推上去不会触发发版。nosd 沿用它自己的组件前缀（`nosdshell-v*` 等 4 族，见其 `AGENTS.md`），并入前的裸 `v*` 已改名为 `nosd-v*`。在 jeans 打包的五个项目（`lzsync`、`dsh-glance`、`guix-center`、`agenote`、`nosd`）的 Release 都带源码包，固定版本的 Guix 包从它取源，不要 `git-fetch` 整个仓库。其中 `lzsync`、`guix-center`、`agenote` 的发版 workflow 调用 `.github/scripts/source-archive.sh` 从 tag 提交切出 `<项目>-<版本>-src.tar.gz`：只含项目目录与它依赖的共享目录，保留仓库相对布局；`dsh-glance` 与 nosd 沿用各自原有的源码包（`dsh-glance-<版本>.tar.gz`、`<组件>-<版本>.tar.gz`），不另加副本。
- **历史**：nosd（`apps/linux/nosd`）并入时把 2026-10-04 之前的上游历史拍扁成 3 个基线提交（作者日期沿用被替换的上游提交，早于 10-04），只保留此后的提交；更早的历史在 `nosDshell/nosd`，不要在本仓库里追溯。
- **对象格式**：仓库用 SHA-256，提交哈希是 64 位。客户端要 Git 2.30+、git-lfs 2.12+；它与 SHA-1 仓库不能直接 fetch / push，从旧仓库带改动过来用 `git format-patch` 再 `git am`。脚本里不要按 40 位解析哈希。
- **CI**：仓库是 SHA-256 对象格式，每个 workflow 顶层设 `env: GIT_DEFAULT_HASH: sha256`，否则 `actions/checkout` 建的是 SHA-1 仓库，取源报 `couldn't find remote ref`；对仓库外的 SHA-1 仓库 `git init` 要显式写 `--object-format=sha1`。`defaults.run.working-directory` 只作用于 `run:`；`uses:` 里的路径（`path`、`go-version-file`、`hashFiles` 等）要写带项目前缀的仓库根相对路径。tag 推送不评估 `paths`。
- **Guix**：包定义放 `modules/monorepo/packages/<项目>.scm`，源码目录经 `(monorepo utils)` 的 `project-directory` 取；`guix` 的 `-L` 只认绝对路径：
  ```sh
  guix build -L "$PWD/modules" -e "(@@ (monorepo packages guix-center) guix-center)"
  ```
- **LFS**：位图、音视频、字体、安装包与原生库走 LFS；构建输入（应用图标、`go:embed` 资源、mipmap 等）由根里的目录例外留作普通 git。子目录不要再写 `filter=lfs`，会盖掉这些例外。
- **skill 与共享内容**：所有 agent skill 都放仓库根的 `.agents/skills/`，项目目录内不放 skill；能被多个项目共用的内容一律放仓库根，不放进单个项目。新增 skill 时同时建根 `.claude/skills/` 下的同名软链；绑定某个项目的 skill 在正文开头写明工作目录。`mygo-maintenance`、`mygo-native-modules` 取自 github.com/egoist/mygo 的 `cmd/mygo/skills/` 原版，升级 MyGo 时从新版本重新取，不本地改写。
- **提交**：沿用各项目自己的规范；跨项目的改动 scope 用 `repo`。
