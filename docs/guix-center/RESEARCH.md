<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 调研事实（RESEARCH）

已核实的事实，供 SPEC 与实现引用。现场：本机 Guix System，niri / Wayland。各节的核对日期随条目注明。

## 1. MyGo 框架能力

版本 `github.com/egoist/mygo` v1.0.0-beta.11。来源：模块缓存的 `README.md`、`docs/ui/migration.md` 与 `docs/*.md`。

两种窗口形态，可在同一应用里混用：

| 形态 | 渲染 | 依赖 | 适用 |
| --- | --- | --- | --- |
| Web 页面 | 系统 webview（Linux 为 WebKitGTK 6.0） | GTK 4 加 WebKitGTK 6.0 | 富文档、已有 Web 代码 |
| Native UI（包 `ui`） | MyGo 自己绘制：Linux 原生 UI 走 Vulkan（DMA-BUF 呈现），无 Vulkan 设备时回退 CPU 光栅 | 仅 GTK 4（4.14+）；Vulkan 可选 | 工具、设置、检查器 |

本项目用到的能力：对话框、通知、剪贴板、`mygo.Shell`（打开外部链接与文件）、菜单栏与托盘、全局快捷键、深浅色跟随系统、`mygo.WatchFiles`（带去抖的文件监视）、单实例、`mygo.Secrets`（Linux 走 Secret Service）、i18n（ICU 目录）。

Native UI 的组件面覆盖侧栏、路由、表格、表单、对话框、进度、徽标、命令面板、代码编辑器与 diff 视图等。内置语法高亮约 60 种语言，不含 Scheme；`editor.Language` 是普通结构体，可自行定义。

分发硬约束：无 cgo；Bun 只是开发期工具；后端方法与回调默认在主线程，公开方法须可从任意 goroutine 调用。

## 2. 本机可行性

| 验证项 | 结果 | 证据 |
| --- | --- | --- |
| Go 1.27.3 | 可用 | `~/.guix-home/profile/bin/go` |
| Web 形态窗口 | 失败 | `cannot load libwebkit2gtk-4.1.so.0`；purego 按裸 soname `dlopen`，webkitgtk 不在任何 profile 的 lib 目录 |
| Native UI 窗口 | 成功 | `examples/counter-native` 窗口创建无报错；GTK 4 与 libvulkan 由 `~/.guix-home/profile/lib` 提供，Mesa ICD 齐全 |
| polkit / pkexec / sudo | 都在 | `/run/privileged/bin/{sudo,pkexec,polkit-agent-helper-1}`；root 密码锁定 |
| `guix` 的 profile 入口 | 单个自包含 store 项 | `~/.config/guix/current/bin/guix` 与 `/run/current-system/profile/bin/guix` 都解析到 `/gnu/store/<hash>-guix-command` |
| `herd` 用户级 | 可用 | `herd status` 列出用户 Shepherd 服务 |
| `herd` 系统级 | 需 root | `herd -s /var/run/shepherd/socket status` 报权限不够 |

结论：Native UI 在本机开箱即用；Web 形态要先补 webkitgtk。本项目选 Native UI（决策 A-02）。

### 2.1 mygo 应用在 Guix 上的打包经验

- 包定义在 `jeans` 频道，仓库内另留 hermetic 副本。
- `mygo.App.Name()` 在 Linux 回退到可执行文件 basename，`wrap-program` 改名真二进制后配置目录会跟着变；手工 `go build` 必须用 `-ldflags -X` 注入包名、版本与 identifier。
- Go 二进制即使 `CGO_ENABLED=0` 也带 `PT_INTERP` 与 `NEEDED libdl/libpthread/libc`（purego 所致）。
- native 形态 dlopen 的库比 web 形态少（无 webkitgtk、javascriptcoregtk、libsoup）。

## 3. 配置仓库契约

参考仓库：本机的 Guix 配置仓库。来源：根 `AGENTS.md`、`source/AGENTS.md`、`docs/scripts/repo/` 与 `blue list`。

### 3.1 仓库硬约束

这些规则约束在该仓库里操作的 agent，不约束 guix-center 本身：

1. 就近优先；命令清单以 `blue list` 为准。
2. 改源不改部署位：`~/.config`、`~/.local` 是产物；`dotfiles/immutable/` 须 `blue home` 才生效，`dotfiles/mutable/` 是 stow 直链。
3. 部署边界：agent 只做调试与无特权构建，实机 `reconfigure`、`init` 与修剪世代由操作者执行。
4. 生成物不手改：`tmp/`、`source/channel.lock`、子模块内部。
5. 不覆盖用户未提交的工作：写前留副本与 sha256，写回前重新核对；禁止用 `git checkout` / `stash` / `reset` 覆盖。
6. 文档只反映当前状态。
7. 系统耦合脚本统一 Guile。

### 3.2 blue 命令

22 条命令，分部署、编辑、频道、子模块、维护、Stow、验证七组（分组见 `docs/guix-center/SYSTEM-MODEL.md` §5）。与本应用相关的关键事实：

- `blue` 以当前工作目录为仓库根（`%repo-root = (getcwd)`），子进程必须把 cwd 设为仓库根。
- `blue rebuild` 内部经锁定频道调用 `sudo guix time-machine --channels=<lock> -- system reconfigure`；sudo 密码提示需要终端，世代修剪放在最前以覆盖 15 分钟 sudo 宽限期。
- 块协议：`^#+NAME: <name>$` 顶格，`^#+begin_src <lang>` 起，`^#+end_src` 止；round-trip 幂等。
- `%write-file-atomically`：`mkstemp!` 加 `rename`，异常时清理临时文件。
- 括号检查是手写词法扫描（跳过字符串与 `;` 注释，`[`/`(` 严格同类），不处理未闭合字符串。

### 3.3 config.org 结构

4035 行，77 个命名块（核对日期 2026-12-04）。顶层章节：`导览` / `维护操作` / `模块导入` / `全局 define` / `配置文件骨架` / `系统配置` / `用户配置` / `Live ISO`，二级章节带 `CUSTOM_ID`。

`main` 块是唯一总装配表：`%home` 的 packages 与 services、`%system` 的各字段与 services 都以 `<<ref>>` 行挂入叶子块；注释掉一行 `<<ref>>` 即停用该块。块语言有 scheme、conf、js、fish、sh；conf/js/fish 块多带 `:tangle ../tmp/<file>`，被 scheme 块以 `local-file` 引用。

sidecar 文件：`source/machines.scm`（机器档案库）、`source/information.scm`（用户名、主机名来源、UUID、Btrfs 子卷表、channel.lock 的 include）、`source/channel.scm`、`source/channel.lock`、`source/files/`。

### 3.4 运行时数据源

| 数据 | 来源 | 实测耗时 |
| --- | --- | --- |
| 当前频道的提交 | `guix describe` | 0.18 s |
| 系统世代 | `guix system list-generations` | 1.6 s |
| Home 世代 | `guix home list-generations` | 约 1 s |
| 当前部署的系统配置 | `/run/current-system/configuration.scm` | 即时 |
| 当前部署的 Home 配置 | `~/.guix-home/configuration.scm` | 即时 |
| 当前系统参数 | `/run/current-system/parameters` | 即时 |
| 用户 Shepherd 服务 | `herd status` | 即时 |
| 系统 Shepherd 服务 | `herd -s /var/run/shepherd/socket …` | 需 root |
| profile 包清单 | `guix package -p <profile> -I` | 约 0.1 s |
| 包搜索 | `guix search <term>` | 2.9 s |
| store 可用空间 | `guix gc --free-space` / `df` | 即时 |

### 3.5 部署命令与白名单

- `guix system delete-generations` 接受显式世代号（逗号分隔）、时长（如 `30d`）或省略；省略时删除除当前代与第 0 代以外的全部。
- `guix home reconfigure` 不需要 root。本仓库的白名单没有 home 条目，部署页的 Home 步骤走非特权作业。
- 本机 guix 入口解析后都叫 `guix-command`：`priv.Request.Validate` 先解析符号链接再按 basename 认程序，`/gnu/store/<hash>-guix-command` 因此被当作 guix。
- `git log --format` 里用 `%x00` 写字段分隔符；命令行参数不能含 NUL。`git commit -F -` 配 `--cleanup=verbatim` 原样保存标准输入。

### 3.6 用户 shepherd、后置动作与 guix locate

- **用户 shepherd 不需要 root**：用户自己的 shepherd 监听 `$XDG_RUNTIME_DIR/shepherd/socket`，`herd status` 与 `herd -s … start|stop|restart` 以用户身份执行；系统 shepherd 的 socket 是 `/var/run/shepherd/socket`，只读也要 root。白名单只收系统 socket，用户服务操作走非特权运行器。
- **后置动作由调用方决定是否锁频道**：`deploy.Plan.Post` 的每条命令原样执行，管线不自己加 `time-machine` 前缀；需要锁定的由 app 层用 `plan.Timemachine` 包好。
- **`guix locate --update` 写两份数据库**：以 root 运行写 `/var/cache/guix/locate/db.sqlite`，以用户运行写 `$XDG_CACHE_HOME/guix/locate/db.sqlite`。白名单只收 `--update` 与 `--stats`。

## 4. polkit 提权

| 事实 | 证据 |
| --- | --- |
| 管理员身份是 `unix-group:wheel` | `/etc/polkit-1/rules.d/wheel.rules`，来自 `polkit-wheel` 包 |
| 策略文件来自系统 profile 里的包 | `/etc/polkit-1/actions` 是指向 store 的只读目录 |
| `pkexec` 可用 | `/run/privileged/bin/pkexec`，版本 121 |
| 认证代理 | nosdshell 的 quickshell polkit 模块 |
| `sudo` 可用 | `/run/privileged/bin/sudo`，wheel 组；`sudo -n true` 需要密码 |
| PAM `polkit-1` 指纹在前 | `fingerprint-pam` 把 `pam_fprintd.so` 以 `sufficient` 插到 auth 链首位 |

结论：`.policy` 用 `auth_admin_keep`，wheel 用户用自己的密码或指纹即可；兜底是应用内密码框加 `sudo -S`，两条路径走同一个助手。

## 5. 设计依据的三个事实

- **Guile 的相对 `load` 以被加载文件所在目录为基准**：实测子目录里的 `(load "../other/b.scm")` 从 `/` 执行仍正常。入口因此可以用相对路径引用模块，与 guix 命令的工作目录无关。
- **Guix 只把传给 `reconfigure` 的那一个文件存为该代的 `configuration.scm`**：`/run/current-system/configuration.scm` 与 `~/.guix-home/configuration.scm` 都是单文件。多文件配置直接 `(load …)` 部署会让世代里的配置不完整、路径失效，所以部署前要把入口展开成单文件（打包）。
- **在线目录可用**：`https://toys.whereis.social/api/{packages,services,channels}` 返回完整字段（见 SPEC §6）；从 Go 侧请求无 CORS 问题。

## 6. 可借鉴的既有实现

`~/Projects/apps/rust/Guix-conf-rs` 是面向新用户的配置生成器（表单到模板到 `.scm`，Leptos 加 actix-web 加 tree-sitter-scheme），与本应用（现有配置的控制中心）定位不同。可借鉴的设计：

- `CONTEXT.md` 的领域术语表写法。
- 导入现有 `.scm` 采用 fail-closed 的严格解析，不能无损表达就整体拒绝。
- lint 规则清单可作为「应用前检查」的参考。

不复用其代码（Rust 转 Go），只借鉴设计。

## 7. 文档风格

本仓库文档正文直陈机制与数字，一句话一事；中文不用破折号，只写当前状态。
