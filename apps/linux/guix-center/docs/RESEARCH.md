# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: MIT

# 调研记录：MyGo 能力边界、本机可行性、config.org 清单与数据源

本文只记录已核实的事实，供 SPEC 与后续开发引用。核对日期：2026-12-04，现场为本机（Guix System，niri / Wayland，Guix 世代 148）。

## 1. MyGo 框架能力（v0.11.1，`github.com/egoist/mygo`）

来源：模块缓存 `~/.cache/go/mod/github.com/egoist/mygo@v0.11.1/` 的 `README.md`、`AGENTS.md`、`docs/*.md`。

两种窗口形态，可在一个应用里混用：

| 形态 | 渲染 | 依赖 | 适用 |
|---|---|---|---|
| Web 页面 | 系统 webview（Linux 为 WebKitGTK） | GTK 3 + WebKitGTK 4.1/4.0；前端可用任何 Web 工具链，`mygo generate` 从 Go 生成带类型的 TS 客户端 | 富文档、已有 Web 代码、只有浏览器能做的事 |
| Native UI（包 `ui`） | MyGo 自己用 GPU 绘制（Linux 走 OpenGL/Mesa） | 仅 GTK 3 | 工具、设置、检查器、实用程序，要求秒开的程序 |

本项目会用到的能力（两种形态共享）：对话框（`mygo.Dialog`）、通知、剪贴板、`mygo.Shell`（打开外部链接/文件/所在文件夹）、菜单栏与托盘、全局快捷键、深浅色跟随系统与桌面强调色、`mygo.WatchFiles`（带去抖的文件监视，可直接用于 config.org 外部修改检测）、单实例、`mygo.Secrets`（Linux 走 Secret Service）、i18n（ICU 目录，Go/TS 两侧类型化函数）。

Web 形态的 IPC 契约（`docs/bindings.md`）：

- 绑定服务：`mygo.Bind(v)`，`v` 的导出方法可在页面调用；每次调用独占一个 goroutine，可阻塞；可用 `context.Context` 做取消，`mygo.CallerWindow(ctx)` 取调用窗口。
- `*mygo.Channel[T]` 参数：方法向页面流式推送值（适合 `blue` 的实时输出），页端 `Channel` 可 `for await`；页端关闭即取消方法 context。`Send` 在页端积压超过 1 MiB 时阻塞（背压）。
- `*mygo.Source[T]`：页面向 Go 流式推值。
- 事件：`mygo.NewEvent[T]`，`Emit` 单窗、`Broadcast` 全窗；页端 `events.name.on`。
- 类型映射遵循 `encoding/json/v2`；`[]byte` 为 base64 字符串，`time.Duration` 为纳秒整数；`json` 标签决定字段名。
- 中间件 `mygo.Intercept` 可统一包裹所有调用（日志、鉴权）。

Native UI 组件面（`docs/ui/*.md`，共 70 余份）：`Sidebar`、`Router`（页面历史）、`Split`、`Table`、`Tree`、`Tabs`、`Form`/`Field`、`Switch`/`Checkbox`/`Select`/`Combobox`/`SearchField`/`NumberInput`/`TokenField`、`Dialog`/`AlertDialog`/`Popover`/`Toast`、`Progress`/`Spinner`/`Stepper`、`Badge`/`Tooltip`/`Collapsible`/`Accordion`、`CommandPalette`（`ui/command`）、代码编辑器与差异视图（`ui/editor`，Zed 式，按可视行布局，内置 diff 视图）、`ui/chart`、`ui/markdown`。内置语法高亮语言约 60 种，**不含 Scheme**，但 `editor.Language` 是普通结构体，可自行定义。

Native UI 的编程纪律（`.agents/skills/mygo-maintenance/SKILL.md`）：视图函数每帧重建，元素与 parts 不跨帧存活，状态放应用结构体或 `ui.Handle`；慢 I/O 不进 UI 线程，经 `Window.Update` 发布；`go tool mygo vet .` 检查跨帧存储与 goroutine 捕获；`ui.NewTester` 无窗口测试视图。

构建与分发（`docs/distribution.md`）：`mygo build` 产出 Linux 可执行文件 + `.desktop` + 图标，并可出 deb/rpm/PKGBUILD 与 `install.sh`；Debian/RPM 包依赖 GTK 3 与 WebKitGTK，纯 native UI 可设 `linux.webview: false` 省掉 WebKitGTK。资源放 `resources/`（可按平台分目录）。所有 Linux 发行格式都不适用 Guix System，本应用需要自备 Guix 包定义。

分发硬约束（MyGo `AGENTS.md`）：无 cgo（桌面端 `CGO_ENABLED=0`）；Bun 仅是开发期工具；后端方法与回调默认在主线程，公开方法须可从任意 goroutine 调用。

## 2. 本机可行性验证

| 验证项 | 结果 | 证据 |
|---|---|---|
| Go 1.27.3 + Bun 1.4.5 | 可用 | `~/.guix-home/profile/bin/{go,bun}` |
| `go build` 当前脚手架 | 成功，产物 14 MB | `apps/linux/Gst/gst` |
| Web 形态窗口（开发构建） | **失败** | `./gst` panic：`cannot load libwebkit2gtk-4.1.so.0`；`mygo doctor` 报 GTK 3 与 WebKitGTK 缺失（它查的是 ldconfig 缓存，不理解 Guix 的 profile）。原因是 purego 以裸 soname `dlopen`，而 `webkitgtk` 不在任何 profile 的 lib 目录，`~/.guix-home/profile/lib` 在 `LD_LIBRARY_PATH` 里但其中只有 GTK 3 |
| Web 形态的既有先例 | **可行，已有打包范式** | 用户的 LZSync（Go + mygo web 模式）已收进 `jeans` 频道并装在本机；其 wrapper 用 `wrap-program` 注入 `LD_LIBRARY_PATH`（glib、gtk+、cairo、gdk-pixbuf、webkitgtk-for-gtk3、libsoup、libsecret）+ `XDG_DATA_DIRS` + `GIO_EXTRA_MODULES` + `GUIX_GTK3_PATH`，再 exec `.lzsync-real`。开发期要让 web 形态跑起来，只需把 `webkitgtk` 加进 Home 包清单并 `blue home` |
| Native UI 窗口 | **成功** | `examples/counter-native` 编译后运行 4 秒仍存活，窗口创建无报错；GTK 3 由 `~/.guix-home/profile/lib` 提供，Mesa 26.2.6 提供 OpenGL |
| WebKitGTK 是否在 store | 在，但不在任何 profile 的 lib 目录 | `nix-ld-services` 的 `webkitgtk`/`webkitgtk-for-gtk3` 与 LZSync 把它们拉进了 store |
| polkit / pkexec / sudo | 都在 | `/run/privileged/bin/{sudo,pkexec,polkit-agent-helper-1}`；`sudo -n true` 需要密码；root 密码锁定 |
| `guix` 的 profile 入口 | 指向单个自包含 store 项 | `~/.config/guix/current/bin/guix` 与 `/run/current-system/profile/bin/guix` 都解析到 `/gnu/store/<hash>-guix-command`，它是一个文件而不是 store 项里的 `bin/guix`；白名单按解析后的路径识别程序，store 根下的 `<hash>-guix-command` 即 guix |
| `herd` 用户级 | 可用 | `herd status` 列出用户 Shepherd 服务 |
| `herd` 系统级 | 需 root | `herd -s /var/run/shepherd/socket status` 报权限不够 |
| Orca CLI | 在线 | `ORCA_CLI_COMMAND` 指向 `~/.config/orca/linux-orca-cli-shim/orca`，`status --json` 返回 runtime ready |

结论：**两种形态在本机都能落地**。native 开箱即用；web 需先加 `webkitgtk` 到 Home 包清单，并有 LZSync 的 Guix 打包范式可照搬。两条路线的取舍在 SPEC 决策 D-02。

### 2.1 mygo 应用在 Guix 上的打包经验（来自 agenote 卡片 20261110-030007）

- 包定义在 `jeans` 频道（`modules/jeans/packages/lzsync.scm`），仓库内另留 hermetic 副本 `lzsync.scm`。
- `mygo.App.Name()` 在 Linux 回退到可执行文件 basename，`wrap-program` 改名真二进制后配置目录会跟着变；手工 `go build` 必须用 `-ldflags -X github.com/egoist/mygo.packageName=… -X …packageVersion=… -X …packageIdentifier=…` 注入（`mygo build` 自动做）。
- Bun 在官方通道不存在，包名是 `bun-bin`（jeans 提供）。
- Go 二进制即使 `CGO_ENABLED=0` 也带 `PT_INTERP` 与 `NEEDED libdl/libpthread/libc`（purego 所致），Guix 构建时解释器指向 store glibc。
- `bun run build`（`mygo build`）会重新生成 `src/mygo.ts` 并剥掉手写 JSDoc；绑定面的行为契约不能只写在生成文件里。
- native 形态需要 dlopen 的库集合比 web 少（无 webkitgtk、javascriptcoregtk、libsoup），具体清单在 W8 用 `strace -e openat` 或 purego 日志核定。

## 3. 配置仓库契约（`~/Projects/dotfiles/guix/Guix-configs`）

来源：根 `AGENTS.md`、`source/AGENTS.md`、`docs/scripts/repo/blueprint.md`、`docs/scripts/repo/org-block-tools.md`、`blue list`。

### 3.1 硬约束（理解仓库现状的背景；按 2026-12-04 裁决，这些规则不约束 Guix Center 本身，只约束代理在仓库里的操作）

1. 就近优先；命令清单以 `blue list` 为准。
2. 改源不改部署位：`~/.config`、`~/.local` 是产物；`dotfiles/immutable/` 须 `blue home` 才生效，`dotfiles/mutable/` 是 stow 直链。
3. sudo 边界：`blue home` 不需 sudo；`blue rebuild`、`blue init` 需 sudo。**guix 命令一律经 `blue`**，否则失去频道锁定。
4. 生成物不手改：`tmp/`、`source/channel.lock`（由 `blue update` 生成）、子模块内部。
5. **不覆盖用户未提交的工作**：`config.org` 可能正被同时编辑；写前留副本与 sha256，写回前重新核对，文件变了就停下报告；禁止 `git checkout` / `stash` / `reset`。
6. 文档只反映当前状态。
7. 系统耦合脚本统一 Guile。
8. `source/config.org` 是唯一的 Org 配置源（`source/AGENTS.md`）。
9. 被注释的 `<<ref>>` 是刻意的开关，不是死代码。
10. 块名只允许字母 / 数字 / `-` / `_`。

### 3.2 `blue` 命令（22 条，`blue list`）

Guix Center **不调用** `blue`；此表只说明现有管线做了什么，以便新工具的公共模块对齐其行为（频道锁定、世代修剪、reconfigure 参数）并做成可配置项。

| 分组 | 命令 | 对本应用的意义 |
|---|---|---|
| 部署 | `rebuild` | 应用 System 配置，内部自行调用 `sudo`（世代修剪、reconfigure、locate --update） |
| 部署 | `prebuild` | 预构建 system 配置，不部署、不需 sudo |
| 部署 | `home` | 应用 Home 配置，不需 sudo |
| 部署 | `init` | 装机到 /mnt（非目标） |
| 部署 | `build-iso` | 30 分钟以上，产物到 `dist/` |
| 编辑 | `block-show <name>` | 抽取块到 `tmp/block-<name>.scm`，前两行 `lang`/`noweb` 标记，第 3 行起 body |
| 编辑 | `block-replace <name> <body-file>` | 原子写回 config.org；scheme 块自动 tangle + 括号校验；dry-run 下报错禁用 |
| 频道 | `pull` / `update` | 频道锁定拉取 / 更新 lock 与子模块并提交 |
| 子模块 | `sub-update` / `sub-push` / `push` | 仓库维护（非目标） |
| 维护 | `gc` | 删旧世代 + `guix gc` + 清 ESP 旧 UKI（需 sudo） |
| 维护 | `clean-artifacts` / `format` / `structor` / `resign` / `reuse` | 仓库维护（非目标） |
| Stow | `stow` / `stow-all` | mutable dotfiles（非目标） |
| 验证 | `secret-scan` | 密钥扫描（可接入"应用前检查"） |
| 框架内建 | `blue check` / `blue build` / `blue --dry-run <cmd>` | 逐块括号平衡（定位到块名）/ 仅 tangle / 预演 |

关键事实：

- `blue` 以**当前工作目录**为仓库根（`%repo-root = (getcwd)`），应用必须把子进程 cwd 设为仓库根。
- `blue --dry-run rebuild` 真跑 tangle 与括号检查，但 `guix build` 被短路为打印；真验证用 `blue prebuild` 或手工 `guix time-machine --channels=source/channel.lock -- system build tmp/config.scm --dry-run`。
- `blue rebuild` 内部经 `%guix` 调 `sudo guix time-machine --channels=<lock> -- system reconfigure ...`；sudo 密码提示需要终端，世代修剪放最前以让 15 分钟 sudo 宽限期覆盖全程。
- 块协议：`^#+NAME: <name>$` 顶格 → `^#+begin_src <lang>` → body → `^#+end_src`；`block-extract` 输出 `lang\nnoweb|plain\n<body>`；`block-list` 输出 `>>>name=...\tlang=...\tnoweb=...` / body / `<<<` 记录；round-trip 幂等（body trim 首尾换行，写回补一个换行）。
- `%write-file-atomically`：`mkstemp!` + `rename`，异常清理临时文件。本应用写 config.org 应采用同样的原子策略。
- 括号检查是手写词法扫描（跳过字符串与 `;` 注释，`[`/`(` 严格同类），不处理未闭合字符串。

### 3.3 `config.org` 结构（4035 行，77 个命名块）

顶层章节：`导览` / `维护操作` / `模块导入` / `全局 define` / `配置文件骨架` / `系统配置` / `用户配置` / `Live ISO`。二级章节带 `CUSTOM_ID`。

`main` 块是唯一总装配表：`%home` 的 `packages` 与 `services`、`%system` 的各字段与 `services`，均以 `<<ref>>` 行挂入叶子块；注释掉一行 `<<ref>>` 即停用该块。块间还有二级 noweb 引用（如 `custom-defines` 引 6 个块、`cpu-dma-latency-service` 引 2 个脚本块、`fish-services` 引 `fish-cfg`、`emacs-services` 引 `emacs-packages`、`kb-backup-services` 引 `kb-backup-script`、`environment-variable-services` 引两张变量表、Live ISO 引 `live-common` 与 `guix-substitutes`）。

块语言：`scheme`（主体）、`conf`（`v4l2loopback.conf`、`smartd.conf`、`nftables.conf`、`mount_options.conf`、`kanata-laptop.kbd`）、`js`（`50-hibernate.rules`）、`fish`（`fish-cfg`）、`sh`（维护操作，3 个，带 `:results output`）。多数 `conf`/`js`/`fish` 块带 `:tangle ../tmp/<file>`，被 scheme 块以 `local-file` 引用。

sidecar 文件：`source/machines.scm`（机器档案库，`%machine-profiles` + `%machine-id` 选择器 + `machine-ref`/`machine-required`，纯 Guile，在 `use-modules` 之前 load）、`source/information.scm`（用户名、主机名来源、UUID、Btrfs 子卷表、`%data-dirs`、`guix-channels` 以 `include` 读 `channel.lock`；拓扑字段被 `rescue-chroot.sh` 以正则解析，必须保持字面 `define`）、`source/channel.scm`（可手编）、`source/channel.lock`（禁手编）、`source/files/flatpak/apps.list`、`source/files/tuned/`、`source/files/kernel/linux-cachyos.scm`。

块的语义类型盘点见附录 A（`SPEC.md`）。

### 3.4 外部数据源（应用运行时读取的机器状态）

| 数据 | 来源 | 实测耗时 | 说明 |
|---|---|---|---|
| 当前频道的提交 | `guix describe` | 0.18 s | 输出每频道的仓库 URL、分支、提交 |
| 系统世代 | `guix system list-generations` | 1.6 s | 每代含频道清单与 `配置文件：/gnu/store/...-configuration.scm` |
| Home 世代 | `guix home list-generations` | 约 1 s | 同上 |
| 当前部署的系统配置 | `/run/current-system/configuration.scm` | 即时 | 与 `tmp/config.scm` 同形（以 `%system` 结尾），可直接 diff 得到"未应用的更改" |
| 当前部署的 Home 配置 | `~/.guix-home/configuration.scm`（指向 store） | 即时 | 同上 |
| 当前系统参数 | `/run/current-system/parameters` | 即时 | 内核、内核参数、root 设备、initrd 等 |
| 系统频道的来源提交 | `/run/current-system/provenance` | 即时 | 本机为 guix `5cea8de…`，而当前 `guix describe` 为 `ee51a3f…`，说明系统世代落后于频道锁，需要 rebuild 对齐 |
| 用户 Shepherd 服务 | `herd status` / `herd status <svc>` | 即时 | 可 start/stop/restart |
| 系统 Shepherd 服务 | `herd -s /var/run/shepherd/socket …` | 需 root | 只读也需提权 |
| profile 包清单 | `guix package -p ~/.guix-home/profile -I` | 约 0.1 s | 本应用须显式传 `-p`，不能依赖 `GUIX_PROFILE` |
| 包搜索 | `guix search <term>` | 2.9 s | 慢，需异步 + 去抖；备选 `search.guix.moe` API（见 Guix-conf-rs `docs/api-search-guix-moe.md`） |
| store 可用空间 | `guix gc --free-space` / `df` | 即时 | |
| 电源档位 | `powerprofilesctl get` | 即时 | tuned-ppd 提供 D-Bus 接口 |
| 网络 | `nmcli` | 即时 | 可信 WiFi 名单在 `wifi-trust.age`，需 age 私钥 |

### 3.5 部署命令与特权白名单（2026-12-04 实测）

- `guix system delete-generations` 的参数接受显式世代号（逗号分隔）、时长（如 `30d`）或省略；省略时删除除当前代以外的全部，当前代与第 0 代永不删除（本机 `guix.texi`，`guix-6670d25`）。`blue rebuild` 先算出超出保留数的世代号，再用显式列表调用一次。
- `guix home reconfigure` 不需要 root：`blue home` 直接调用；`blue rebuild` 里 Home 层内嵌在系统配置中，由 `system reconfigure` 一并生效。本仓库的特权白名单没有 `home` 条目，部署页的 Home 步骤走非特权作业。
- 本机 guix 入口解析后都叫 `guix-command`：`~/.config/guix/current/bin/guix` 与 `/run/current-system/profile/bin/guix` 都是符号链接，`filepath.EvalSymlinks` 之后得到 `/gnu/store/<hash>-guix-command`；guix 包输出里的 `…/bin/guix` 是普通文件。`priv.Request.Validate` 先解析符号链接再按 basename 认程序，因此前两种路径被判为不在白名单内。
- `git log --format` 里要用 `%x00` 写字段分隔符；命令行参数不能含 NUL 字节，`fork/exec` 会报 `invalid argument`。`git commit -F -` 配 `--cleanup=verbatim` 原样保存标准输入的内容，含引号、反引号与以 `-` 开头的行。

### 3.6 用户 shepherd、后置动作与 `guix locate` 的三条裁决

- **用户 shepherd 不需要 root**：用户自己的 shepherd 监听 `$XDG_RUNTIME_DIR/shepherd/socket`（本机实测存在），`herd status` 与 `herd -s $XDG_RUNTIME_DIR/shepherd/socket start|stop|restart` 都以用户身份直接执行；系统 shepherd 的 socket 是 `/var/run/shepherd/socket`，只读也要 root。因此特权白名单只收系统 socket 那一种调用，用户服务操作走非特权运行器，不进白名单。herd 客户端靠 Unix socket 的属主与权限做访问控制，白名单不是这一层的防线。
- **后置动作由调用方决定是否锁频道**：`deploy.Plan.Post` 的每条命令原样执行，运行器是非特权的 `Runner.Run`，管线不自己加 `time-machine` 前缀。需要与频道锁一致的后置动作，由 app 层先用 `plan.Timemachine(args…)` 包好再放进 `Post`。
- **`guix locate --update` 写两份数据库**：以 root 运行写 `/var/cache/guix/locate/db.sqlite`（`guix.texi` 的 `--update` 条目），以用户运行写 `$XDG_CACHE_HOME/guix/locate/db.sqlite`（本机 `~/.cache/guix/locate/db.sqlite` 222 MB）。维护页的"更新文件名数据库"需要系统库时走助手，白名单收 `guix locate --update`，可选 `--stats`；`--database=FILE`（文件可能尚不存在，`fileArg` 无法校验）、`--clear`、搜索模式都不收。

## 4. polkit 提权在本机的可行性

| 事实 | 证据 |
|---|---|
| 管理员身份是 `unix-group:wheel` | `/etc/polkit-1/rules.d/wheel.rules`：`polkit.addAdminRule(... return ["unix-group:wheel"])`；来自 `polkit-wheel` 包 |
| 策略文件来自系统 profile 里的包 | `/run/current-system/profile/share/polkit-1/actions/` 有 `com.redhat.tuned.policy`、`power-profiles-daemon.policy` 等；`/etc/polkit-1/actions` 是指向 store 的只读目录 |
| 规则文件同样来自系统 profile 的包 | `/etc/polkit-1/rules.d/` 下 `50-libvirt.rules`、`gamemode.rules` 指向 store；用户自己的 `50-hibernate.rules` 经 `file-union` 装入 |
| `pkexec` 可用 | `/run/privileged/bin/pkexec`，版本 121 |
| 认证代理 | 由 nosdshell（quickshell 的 Polkit 模块）提供；`ps` 按进程名查不到，用户已确认 | 应用不预先判断代理，`pkexec` 失败时切到密码框兜底 |
| `sudo` 可用 | `/run/privileged/bin/sudo`，wheel 组；`sudo -n true` 需要密码 | 兜底路径用 `sudo -S` 从标准输入读密码 |
| PAM `polkit-1` 指纹在前 | `config.org` 的 `fingerprint-pam` 把 `pam_fprintd.so` 以 `sufficient` 插到 `polkit-1` 的 auth 链首位 |

结论：`.policy` 用 `auth_admin_keep`，wheel 用户用自己的密码或指纹即可；助手二进制需与 `.policy` 同在一个 store 输出，策略里用 `$out` 写入 `exec.path`；polkit 不可用时的兜底是应用内密码框 + `sudo -S`，两条路径走同一个助手。

### 4.1 pkexec 121 的失败消息

`pkexec` 没有运行程序时以 126 或 127 退出，stderr 的句子区分两种情况：polkit 本身不可用时切到密码框；用户取消或授权被拒是最终结果。证据是 `/run/privileged/bin/pkexec`（版本 121）里的字符串。

| 消息 | 分类 |
|---|---|
| `Error executing command as another user: No authentication agent found.` | polkit 不可用 |
| `Error getting authority: …` | polkit 不可用 |
| `Error checking for authorization …` | polkit 不可用 |
| `Error creating textual authentication agent` / `Error registering local authentication agent` | polkit 不可用 |
| `The value for the SHELL variable was not found in the /etc/shells file` | polkit 不可用 |
| `pkexec must be setuid root` | polkit 不可用 |
| `Error executing command as another user: Request dismissed` | 用户取消 |
| `Error executing command as another user: Not authorized` | 授权被拒 |

助手自己拒绝请求时也以 126 退出，消息以 `guix-center-helper:` 开头；客户端只把 pkexec 的 126/127 当提权失败，其余退出码是命令的结果。

兜底的 sudo 用 `-S -p ''` 从标准输入第一行读密码，三次错误后停止；`sudo: a password is required` 表示免密凭证已过期，`Sorry, try again.` 与 `sudo: N incorrect password attempt` 表示密码错误，`… is not in the sudoers file` 表示用户不能用 sudo。sudo 经终端运行命令，输出里的换行可能带 `\r`。

## 5. v2 的三个事实（纯 Scheme 模块、打包、在线目录）

- **Guile 的相对 `load` 以被加载文件所在目录为基准**：实测 `/tmp/loadtest/sub/a.scm` 内 `(load "../other/b.scm")`，从 `/` 目录执行 `guile -c '(load "/tmp/loadtest/sub/a.scm")'` 正常。因此入口文件可以用相对路径引用模块，与 `guix` 命令的工作目录无关。
- **Guix 只把传给 `reconfigure` 的那一个文件存为该代的 `configuration.scm`**：`/run/current-system/configuration.scm` 与 `~/.guix-home/configuration.scm` 都是单文件。多文件配置若直接 `(load …)` 部署，世代里的配置不完整、路径可能失效。所以部署前要把入口展开成单文件（打包），世代才能自包含、两代才能直接 diff。
- **在线目录可用**：`https://toys.whereis.social/api/packages?search=ripgrep&limit=1` 返回 `name` `version` `synopsis` `description`（Texinfo 标记）`channel` `module`（空格分隔）`file` `url` `homepage` `licenses`（Markdown）`inputs` `buildSystem` `origin`；`/api/services` 返回 `name` `channel` `module` `file` `url` `description`（同名服务可能在多个频道各有一份，如 `home-niri` 同时在 guix 与 rosenthal）；`/api/channels` 返回 `name` `url` `branch` `commit` `packagesCount` `servicesCount` `subscriptionSnippet`（现成的频道定义）。旧域 `search.guix.moe` 也仍在线（200）。应用从 Go 侧请求，不受 CORS 限制。
- 当前 `config.org` 的 noweb 用法（纯 `<<name>>`，10 处 `:noweb yes`）仅作为拆分时的对照：拆分后这些展开全部由 Scheme 的 `load` 与变量组合替代。

## 6. 可借鉴的既有实现（`~/Projects/apps/rust/Guix-conf-rs`）

Guix-conf-rs 是面向新用户的**配置生成器**（表单 → 模板 → `.scm`），Leptos 0.8 + actix-web + tree-sitter-scheme，与本应用（**现有 literate 配置的控制中心**）定位不同。可借鉴的设计：

- `CONTEXT.md` 的领域术语表写法（Configured Service / Shepherd Service / Service Modification 等），本应用沿用同一词汇。
- `docs/api-search-guix-moe.md`：search.guix.moe 三类实体（packages / services / channels）的字段、无 CORS、无分页头、Texinfo 标记需 strip、`subscriptionSnippet` 可直接用作频道定义。
- `docs/decisions.md` D6：导入现有 `.scm` 采用 fail-closed 的 `parse_strict`，不能无损表达就整体拒绝。本应用对 scheme 块的"结构化编辑"采用同样的 fail-closed 原则。
- `crates/core/src/lints.rs`：14 条 lint 规则（L001–L014）的清单可作为本应用"应用前检查"的参考。
- 不复用其代码（Rust → Go），只借鉴设计。

## 7. 文档风格约束

配置仓库要求正文直陈机制、禁用破折号 `——`、少用冒号连接、只写当前状态。本文档与 SPEC 遵守同一风格。
