# 任务卡 W8 — Guix 打包：`guix.scm`、wrapper、polkit 策略、desktop、图标

## 目标

让 Guix Center 能以 Guix 包的形式构建（`guix build -f guix.scm`），产物包含应用二进制、特权助手、polkit 策略、`.desktop` 与图标，装进系统 profile 后策略能被 `/etc/polkit-1/actions` 收录。本卡片只做包定义与验证，不改 Go 代码（除非打包需要 `-ldflags -X` 注入，那在 `guix.scm` 里做）。

## 先读

1. `AGENTS.md`、`CONTEXT.md`。
2. `docs/SPEC.md` §9（polkit）、§13（打包与分发）；`docs/DECISIONS.md` A-07、A-08、A-13。
3. `docs/RESEARCH.md` §2.1（LZSync 的 mygo Guix 打包经验，以及 agenote 卡片 `20261110-030007`：`agenote get 20261110-030007`）、§4（polkit 事实）。
4. `mygo.json`（名称、slug、identifier、license、icon）。
5. 参考实现：`~/Projects/games/osu/LZSync/lzsync.scm` 与 jeans 频道里的 `modules/jeans/packages/lzsync.scm`（wrapper 注入 `LD_LIBRARY_PATH` 的写法）。

## 范围

- `guix.scm`：`go-build-system` 包定义，`#:import-path "github.com/shinebreaker/guix-center"`，`CGO_ENABLED=0`；输入 `gtk+`、`glib`、`cairo`、`gdk-pixbuf`（以运行期 dlopen 实测为准：用 `strace -f -e trace=openat` 跑构建出的二进制，记录它打开的 `.so`，把缺的加进输入）；`-ldflags "-X github.com/egoist/mygo.packageName=Guix Center -X …packageVersion=<版本> -X …packageIdentifier=io.github.shinebreaker.guixcenter"`；go 依赖离线问题按 LZSync 卡片的 `go.work` replace 方案或 `go-build-system` 的 vendor 方案择一可行者。
- 阶段：生成 `share/polkit-1/actions/io.github.shinebreaker.guixcenter.privileged.policy`（`exec.path` 用 `$out/bin/guix-center-helper` 写入）；安装 `share/applications/guix-center.desktop`（`Categories=Settings;System;`，`StartupWMClass=guix-center`）、`share/icons/hicolor/256x256/apps/guix-center.png`（从 `resources/icon.png` 缩放）与 `512x512`；`bin/guix-center` 为 `wrap-program` 的 wrapper（注入 `LD_LIBRARY_PATH`、`XDG_DATA_DIRS`、`GUIX_GTK3_PATH`、`GSETTINGS_SCHEMA_DIR` 视需要），真二进制为 `bin/.guix-center-real`；`bin/guix-center-helper` 不包 wrapper（pkexec 需要真实路径）。
- 校验 `priv.Helper()` 在 wrapper 形态下仍能找到助手（同目录 `bin/`）。

## 约束

- 不在本机把包加入系统 profile（那需要重建系统，由用户决定）；只验证 `guix build` 成功并手工运行产物。
- 不改 `manifest.scm`（`use guix` 有了 `guix.scm` 后会自动切到包输入；若这会破坏开发环境，在回报里说明并给出 `manifest.scm` 的保留方案，不要私自删文件）。
- 包定义中文注释，SPDX 头。

## 验收

1. `guix build -f guix.scm` 成功，贴出 store 路径。
2. `ls` 产物里 `bin/`、`share/polkit-1/actions/`、`share/applications/`、`share/icons/` 齐全；`.policy` 里的 `exec.path` 指向该产物的助手。
3. 在桌面会话里运行 `bin/guix-center` 能开窗（窗口标题 Guix Center）；`bin/guix-center-helper --help` 输出用法。
4. `guix style -f guix.scm`（若可用）或手工 `guix lint` 无新警告。

## 交付物

`guix.scm`、`resources/` 下的 desktop 文件与图标尺寸、`docs/PACKAGING.md`（如何构建、如何加入频道与系统包清单、polkit 策略如何生效）；验收证据；约定式提交到分支，不 push。
