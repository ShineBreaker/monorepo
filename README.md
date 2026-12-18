# monorepo

个人项目的单仓库：10 个原本独立的 GitHub 仓库并入 `apps/`，按用途分区，共享 Git LFS 规则、CI、开发期的 Guix 包定义与 agent skills。各项目独立版本、独立发版，许可证也各归各（见各自目录下的 `LICENSE`）。跨项目约定见 [AGENTS.md](AGENTS.md)。

## 项目

| 项目 | 路径 | 简介 | 技术栈 | 获取方式 |
| --- | --- | --- | --- | --- |
| [agenote](apps/agents/agenote/) | `apps/agents/agenote` | 跨 agent 经验平台：一个 Org 知识库供所有 agent 共享 | Python CLI；Emacs Lisp、JS/TS、Python 宿主插件 | PyPI `agenote`、npm `dsh-agenote`、GitHub Releases、Claude / Codex / ZCode 插件市场 |
| [dsh-glance](apps/agents/dsh-glance/) | `apps/agents/dsh-glance` | DeepSeek Harness 的轻量 GTK 桌面伴侣与按需 WebKit 窗口 | Rust（GTK4、WebKitGTK 6）；JS 设置插件 | GitHub Releases（deb / rpm / AppImage）；Guix 包 |
| [pi-ui](apps/agents/pi-ui/) | `apps/agents/pi-ui` | Pi 编码代理的 EVA 风格战术座舱 TUI 扩展 | TypeScript（Bun） | GitHub Release（仅发布说明）；安装见项目 README |
| [crossinbox](apps/android/crossinbox/) | `apps/android/crossinbox` | Android 分享收件盒：经系统分享跨工作资料搬运文件 | Kotlin（Android） | GitHub Releases（APK） |
| [dakala](apps/android/dakala/) | `apps/android/dakala` | Android 打卡提醒：监测应用使用时长并定时通知 | Kotlin（Compose、Hilt、Room） | GitHub Releases（APK） |
| [termux-float-modern](apps/android/termux-float-modern/) | `apps/android/termux-float-modern` | Termux:Float 的 fork：MD3 界面与 tmux 会话共享 | Java（Android） | GitHub Releases（APK） |
| [guix-center](apps/linux/guix-center/) | `apps/linux/guix-center` | Guix System 桌面控制中心：应用商店、系统设置、时光机 | Go（MyGo 原生 GTK4 UI） | Guix 包；GitHub Releases（deb / rpm / tar.gz） |
| [nosd](apps/linux/nosd/) | `apps/linux/nosd` | nosDshell：经典 DDE 15 视觉的 Wayland 桌面外壳，连同 GTK、Kvantum、fcitx5 主题 | QML（Quickshell）；Rust 辅助工具；Python 脚本 | GitHub Releases（按组件发版）；Guix 包 |
| [termania](apps/games/termania/) | `apps/games/termania` | 终端 osu!mania 铺面游玩器，支持真人游玩与 autoplay | Rust（ratatui、cpal） | 仅源码 |
| [LZSync](apps/games/LZSync/) | `apps/games/LZSync` | 让多个 osu! 客户端共用同一套曲库与配置的同步工具 | Go（MyGo 原生 UI、realm-core） | GitHub Releases（Windows / macOS / Linux）；Guix 包 |

## 开发

每个项目目录是自包含的，构建、测试与环境要求以各自的 `README.md`、`AGENTS.md` 为准；agent skill 除外，它们全部集中在仓库根的 `.agents/skills/`（能共用的内容不放进单个项目）。各项目的验证入口：

| 项目 | 验证入口（在项目目录内执行） |
| --- | --- |
| agenote | `cd packages/agenote && uv sync --extra test && uv run pytest -q`；完整清单见 `CONTRIBUTING.md` |
| dsh-glance | `just code-verify && just test-plugin` |
| pi-ui | `bun install && bun run typecheck && bun test` |
| crossinbox | `./gradlew testDebugUnitTest assembleDebug` |
| dakala | `./gradlew ktlintCheck test assembleDebug --no-configuration-cache` |
| termux-float-modern | `./gradlew test assembleDebug`（Gradle 8.9 不支持 JDK 25） |
| guix-center | `just check` |
| nosd | `packages/nosdshell/Scripts/dev/lint.sh`（qmllint 与一致性检查）；`python3 tools/check-tokens.py .` |
| termania | `just gate` |
| LZSync | `just gates`；依赖 realm-core 的测试要先准备 `librealm-ffi.so`（`scripts/fetch-librealm.sh`） |

## Guix 包定义

`modules/monorepo/packages/` 是 dsh-glance、guix-center、lzsync、nosd 的开发期包定义（channel 规范，入口为根目录的 `.guix-channel`），源码取自当前检出。固定版本的正式定义在 jeans channel。

`guix` 的 `-L` 只认绝对路径，在仓库根执行：

```sh
guix build -L "$PWD/modules" guix-center
```

jeans channel 里有同名包时会提示含糊，guix 取的是这里的定义。各项目的 `justfile` 已封装带绝对 `-L` 的调用（`just pkg-build`、`just package`；nosd 是 `packages/nosdshell` 下的 `just build`）。

## 克隆

位图、音视频、字体与安装包走 Git LFS，规则只在根 `.gitattributes`；构建输入留普通 git，所以不带 LFS 的检出也能构建。仓库用 SHA-256 对象格式，Git 2.30 起克隆时自动匹配。

```sh
git lfs install   # 每台机器一次
git clone https://github.com/ShineBreaker/monorepo
```

## 发版

各项目独立版本与 CHANGELOG，发布 tag 为 `<项目名>-vX.Y.Z`（如 `lzsync-v1.7.1`），打在 `main` 的提交上；workflow 在仓库根 `.github/workflows/`，命名 `<项目名>-release.yml`。并入时迁入的历史 tag 只作追溯，不会再触发发版。Releases 页面由全部项目共用，按 tag 前缀区分项目。

nosd 是例外，它沿用自己的约定：按组件前缀发版（`nosdshell-v*`、`nosd-gtk-theme-v*`、`nosd-kvantum-theme-v*`、`fcitx5-theme-nosd-v*`），并入前的裸 `v*` 历史 tag 已改名为 `nosd-v*`。

## 历史

nosd 并入时把 2026-10-04 之前的上游历史拍扁成 3 个基线提交（树与当时的上游完全一致），只保留此后的提交；要追溯更早的 nosd 历史，去 [nosDshell/nosd](https://github.com/nosDshell/nosd)。其余 9 个项目保留完整历史。
