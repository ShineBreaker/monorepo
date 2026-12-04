# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

#

# SPDX-License-Identifier: MIT

# 打包（PACKAGING）

`guix.scm` 是本仓库的 Guix 包定义，源码取自当前 git 检出。本文写清了产物布局、构建期的每个动作、wrapper 注入的原因、polkit 策略如何生效，以及进 `jeans` 频道与系统包清单的步骤。

## 产物

| 路径                                                                         | 说明                                                                                                  |
| ---------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `bin/guix-center`                                                            | wrapper 脚本（`wrap-program` 生成），desktop 的 `Exec` 指向它                                         |
| `bin/.guix-center-real`                                                      | 真正的应用二进制，wrapper 用 `exec -a "$0"` 启动它                                                    |
| `bin/guix-center-helper`                                                     | 特权助手，**不包** wrapper：`pkexec` 要求策略里的 `exec.path` 是真实程序                              |
| `share/polkit-1/actions/io.github.shinebreaker.guixcenter.privileged.policy` | 动作 `io.github.shinebreaker.guixcenter.privileged`，`exec.path` 在构建期改写为该产物的助手路径       |
| `share/applications/guix-center.desktop`                                     | `Categories=Settings;System;`、`StartupWMClass=guix-center`，`Exec` 在构建期改写为 wrapper 的绝对路径 |
| `share/icons/hicolor/256x256/apps/guix-center.png`                           | 由 `resources/icon-256.png` 装出                                                                      |
| `share/icons/hicolor/512x512/apps/guix-center.png`                           | 由 `resources/icon-512.png` 装出                                                                      |

`resources/guix-center.desktop` 与 `resources/io.github.shinebreaker.guixcenter.privileged.policy` 是构建期模板，里面用 `@HELPER@` 占位助手路径。

## 构建

```sh
guix build -f guix.scm            # 构建当前检出，输出 store 路径
guix shell -D -f guix.scm         # 包的开发环境：inputs 与 native-inputs
guix lint -f guix.scm             # 静态检查
guix style -f guix.scm            # 代码格式（会直接改写文件）
```

源码是 `(local-file "." ... #:select? (git-predicate ...))`：只收 git 已跟踪的文件。新加的资源或改名的文件先 `git add`/提交再构建，否则不在 store 里。

`%version` 与 `mygo.json` 的 `version` 必须一致，升版本时两处同改。

## Go 依赖

`go-build-system` 以 GOPATH 模式编译（`GO111MODULE=off`），依赖解包到 `$GOPATH/src/<模块路径>`。`guix.scm` 的 `%go-modules` 只列编译闭包里的模块，比 `go.mod` 的 require 少：`go.mod` 里的 indirect 条目多数只出现在模块解析里，不参与编译。

新增依赖时：

```sh
CGO_ENABLED=0 go list -deps ./ ./cmd/guix-center-helper | ...   # 看 Module 集合
go mod download -json <模块>@<版本>                              # 拿模块 zip 的路径
guix hash <zip>                                                 # 填第三列 sha256
```

`go.text/typesetting` 的 `go.mod` 要求 go 1.19，`purego` 要求 1.25，`mygo` 与 `go.mod` 要求 1.27.3，所以包定义显式写 `#:go go-1.27`（`go-build-system` 的默认 `go` 是 1.26.10）。跟着频道升级 `go` 时，把这个变量名与 `go.mod` 的 `go` 行一起改。

模块 zip 的顶层目录是 `<模块路径>@<版本>`（不是 basename），`unpack-go-modules` 按这个形状改名。解包出来是真实文件，`go:embed` 才读得到（`setup-go-environment` 做出来的 union 是符号链接，Go 拒绝 embed 软链）。

## 构建期动作

`#:phases` 在 `go-build-system` 的标准阶段上做四处改动：

| 阶段                                       | 动作                                                                                                      |
| ------------------------------------------ | --------------------------------------------------------------------------------------------------------- |
| `unpack-go-modules`（`add-before 'build`） | 把 `%go-modules` 的 zip 解到 `$GOPATH/src`                                                                |
| `build`（replace）                         | `CGO_ENABLED=0 go install -trimpath "-ldflags=<注入>" <import-path> <import-path>/cmd/guix-center-helper` |
| `validate-runpath`                         | 删除：Go 自决 linkage，产物没有 RUNPATH                                                                   |
| `install`（replace）                       | 装 policy、desktop、图标，最后 `wrap-program`                                                             |

`-ldflags` 注入 mygo 的三个元数据（`packageName=Guix Center`、`packageVersion=<版本>`、`packageIdentifier=io.github.shinebreaker.guixcenter`）。Linux 可执行文件自身不带元数据，缺这三项时 `App.Name()` 回退到可执行文件 basename，wrapper 下配置目录会变成 `~/.config/.guix-center-real`。名字带空格，`go` 按 shell 规则切分 `-ldflags`，所以这个值加单引号。

`#:tests? #f`：仓库当前的测试要各包的夹具（W1 到 W3 才补上），CI 用 `go test ./...` 跑。

## wrapper 注入什么

`wrap-program` 生成的 `bin/guix-center` 设三个变量后 `exec -a "$0"` 启动 `.guix-center-real`：

| 变量              | 值                                                | 原因                                                                                                                            |
| ----------------- | ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `LD_LIBRARY_PATH` | `glib`、`gtk+`、`cairo`、`gdk-pixbuf` 的 `lib`    | mygo 的 Linux 后端用 `purego` 按裸 soname `dlopen`（`libgtk-3.so.0`、`libgdk-3.so.0`、`libcairo.so.2` 等），Guix 没有全局库路径 |
| `XDG_DATA_DIRS`   | 上面三个加 `gsettings-desktop-schemas` 的 `share` | GSettings schema、GTK 的 `share` 数据只从这里找                                                                                 |
| `GUIX_GTK3_PATH`  | `gtk+` 的 `lib/gtk-3.0`                           | GTK 3 模块目录（输入法 immodule 等）                                                                                            |

wrapper 的 shebang 指向 `bash-minimal` 的 `sh`，避免把完整 `bash` 拉进闭包。助手不包 wrapper：`pkexec` 只放行策略里写的真实路径。

`internal/priv.Helper()` 的契约是「`os.Executable()` 同目录的 `guix-center-helper`」。wrapper 形态下 `os.Executable()` 解析到 `$out/bin/.guix-center-real`，助手的落点在同一目录，实测见下。

## 运行期打开的库

在最小环境（`env -i HOME=… XDG_RUNTIME_DIR=… WAYLAND_DISPLAY=… DISPLAY=… XDG_SESSION_TYPE=…`）下用 `strace -f -e trace=openat` 跑包装产物，成功的 `.so` 打开覆盖了 gtk+、glib、gdk-pixbuf、cairo、pango、fontconfig、harfbuzz、libepoxy、mesa、wayland 等，没有因裸 soname 找不到而失败的记录。也就是说三个输入加它们自己的 RUNPATH 已经够用。

`libsecret-1`、`libayatana-appindicator3`、`libdbusmenu-gtk3` 这类 mygo 可选 `dlopen` 目前缺席，缺失只让对应功能退化。将来必需时把提供它们的包加进 `inputs`，并在 `LD_LIBRARY_PATH` 里补对应 `lib`。

## polkit 策略如何生效

1. 包必须装进**系统** profile。Guix 只把系统 profile 里各包的 `share/polkit-1/actions/*.policy` 汇入 `/etc/polkit-1/actions`（该目录是指向 store 的只读目录）。
2. `polkitd` 读动作 `io.github.shinebreaker.guixcenter.privileged`，其中 `org.freedesktop.policykit.exec.path` 就是 `$out/bin/guix-center-helper`。
3. `pkexec <助手> run <请求文件>` 由此得到授权；本机 `/etc/polkit-1/rules.d/wheel.rules` 把 `wheel` 组设为管理员身份，所以 `auth_admin_keep` 问的是用户自己的密码或指纹，五分钟内不再重复。
4. 鉴权代理由桌面提供（本机是 nosdshell 的 quickshell polkit 模块）。没有认证代理时 `pkexec` 报 "No authentication agent found"，应用走 `internal/priv` 的密码框兜底，仍然调用同一个助手。

验证（装进系统 profile 之后）：

```sh
ls /etc/polkit-1/actions | grep guixcenter
pkexec /run/current-system/profile/bin/guix-center-helper --help       # 授权后应打印用法
```

没装进系统 profile 时 `pkexec` 会因为策略不存在而拒绝，这是预期行为。

## 进 jeans 频道与系统包清单

1. 把 `guix.scm` 的包定义搬进 jeans 的 `modules/jeans/packages/desktop.scm`，`source` 从 `local-file` 换成 `git-fetch`（`(file-name (git-file-name name version))` 加 `sha256`，hash 用 `guix hash -rx <检出目录>`）。
2. 该文件加进 `modules/jeans.scm` 的 `%public-modules`，否则 `guix package -L modules -A` 与 `blue gen-docs` 看不到。
3. `blue gen-docs` 重生 `docs/packages.md`，与包定义同一次提交。
4. 在配置仓库把 `guix-center` 加进 `%system` 的包集合，再 `blue rebuild`。Home 包清单不行：策略只从系统 profile 收集。
5. 升版本：改 `%version`（频道里是包定义的 `version`）、必要时重算 `%go-modules` 的 sha256。

## 与 `manifest.scm` 的关系

本机 Guix（`ee51a3f`）的 `guix shell` 自动检测顺序是 `manifest.scm` 先于 `guix.scm`（`guix/scripts/shell.scm` 的 `find-file-in-parent-directories` 按 `'("manifest.scm" "guix.scm")` 顺序取第一个命中）。因此 direnv 的 `use guix` 仍然按 `manifest.scm` 给环境，`guix.scm` 存在不会改变它；要按包输入进环境就显式写 `guix shell -D -f guix.scm`。

自动加载还要求目录列在 `~/.config/guix/shell-authorized-directories` 里，worktree 目录需要单独加一行。

## 已知缺口

- **Wayland app id 与 `StartupWMClass` 不一致**：mygo 在 `gtk_init_check` 之前用 `os.Executable()` 的 basename 调 `g_set_prgname`，wrapper 下那是 `.guix-center-real`，所以 `niri msg windows` 显示 `App ID: ".guix-center-real"`，而 desktop 文件按卡片约定写 `StartupWMClass=guix-center`。要一致只有两条路：mygo 侧按 `packageName` 命名程序（或 Go 代码在 `Run` 前设定），或把真二进制放到 `libexec/guix-center` 让 basename 保持 `guix-center`。两者都超出打包卡范围，暂记为缺口。
- **测试没在沙箱里跑**：`#:tests? #f`，靠 CI。
- **仓库没有 LICENSE 文件**：构建日志出现 `installing 0 license files`；各文件只有 SPDX 头。补一个 `LICENSE` 就会被自动装进 `share/doc`。
- **闭包约 1.5 GiB**：GTK 3 带 mesa 与 llvm，属于原生 UI 形态的固定成本。

## 验收记录（2026-12-04，本机 Guix `ee51a3f`）

```console
$ guix build -f guix.scm
/gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0

$ ls /gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0/bin
guix-center  guix-center-helper  .guix-center-real

$ find $out/share -maxdepth 3
share/applications/guix-center.desktop
share/icons/hicolor/256x256/apps/guix-center.png
share/icons/hicolor/512x512/apps/guix-center.png
share/polkit-1/actions/io.github.shinebreaker.guixcenter.privileged.policy

$ grep exec.path $out/share/polkit-1/actions/*.policy
    <annotate key="org.freedesktop.policykit.exec.path">/gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0/bin/guix-center-helper</annotate>

$ $out/bin/guix-center-helper --help
用法: guix-center-helper <request.json>

$ guix shell -D -f guix.scm --search-paths     # 输出含 LIBRARY_PATH、GUIX_GTK3_PATH 等

$ guix lint -f guix.scm                        # 无输出，退出码 0
$ guix style -f guix.scm                       # 首次改写了排版；再跑无改动
```

在桌面会话里以最小环境启动包装产物（`env -i` 只留 `HOME`、`XDG_RUNTIME_DIR`、`WAYLAND_DISPLAY`、`DISPLAY`、`XDG_SESSION_TYPE`），窗口出现：

```console
$ niri msg --json windows | ...
Guix Center | .guix-center-real | pid 21610

$ readlink -f /proc/21610/exe
/gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0/bin/.guix-center-real
$ tr '\0' ' ' < /proc/21610/cmdline
/gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0/bin/guix-center
$ ls $(dirname $(readlink -f /proc/21610/exe))/guix-center-helper
/gnu/store/yri6kpnwrkds6w0yypiva7ppyvfyxmkf-guix-center-0.1.0/bin/guix-center-helper
```

运行日志只有一条 AT-SPI 警告（`env -i` 下没有 a11y bus），界面正常渲染，标题 `Guix Center`。

`-X` 注入也验证到了：首次运行生成了 `~/.config/Guix Center/window-state.json` 与 `logs/`。若注入缺失，目录会是 `~/.config/.guix-center-real`。
