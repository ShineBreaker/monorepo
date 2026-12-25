<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 打包（PACKAGING）

Guix 包定义在 monorepo 仓库根的 `modules/monorepo/packages/guix-center.scm`（符合 channel 规范的开发期模块），源码取自当前 git 检出。本文写产物布局、构建期的每个动作、wrapper 注入的原因、polkit 策略如何生效，以及进 `jeans` 频道与系统包清单的步骤。

## 产物

| 路径 | 说明 |
| --- | --- |
| `bin/guix-center` | wrapper 脚本（`wrap-program` 生成），desktop 的 `Exec` 指向它 |
| `bin/.guix-center-real` | 指向 `libexec/guix-center` 的链接，wrapper 用 `exec -a "$0"` 启动它 |
| `bin/guix-center-helper` | 特权助手，不包 wrapper：`pkexec` 要求策略里的 `exec.path` 是真实程序 |
| `share/polkit-1/actions/io.github.shinebreaker.guixcenter.privileged.policy` | 动作 `io.github.shinebreaker.guixcenter.privileged`，`exec.path` 在构建期改写为该产物的助手路径 |
| `share/applications/guix-center.desktop` | `Categories=Settings;System;`、`StartupWMClass=guix-center`，`Exec` 在构建期改写为 wrapper 的绝对路径 |
| `share/icons/hicolor/256x256/apps/guix-center.png` | 由 `resources/icon-256.png` 装出 |
| `share/icons/hicolor/512x512/apps/guix-center.png` | 由 `resources/icon-512.png` 装出 |
| `share/icons/hicolor/scalable/apps/guix-center.svg` | 由 `resources/icon.svg` 装出 |

`packaging/guix-center.desktop` 与 `packaging/io.github.shinebreaker.guixcenter.privileged.policy` 是构建期模板，用 `@HELPER@` 占位助手路径。它们在 `resources/` 之外：`mygo build` 会把 `resources/` 原样复制进安装包，而这两个模板只属于 Guix 打包。

## 构建

```sh
guix build -L modules guix-center                       # 构建当前检出，输出 store 路径
guix shell -D -L modules guix-center                   # 包的开发环境：inputs 与 native-inputs
guix lint -L modules guix-center                       # 静态检查
guix style -L modules -e "(@@ (monorepo packages guix-center) guix-center)"   # 代码格式（会直接改写文件）
```

在 monorepo 仓库根执行。在本项目目录执行时把 `-L modules` 换成 `-L "$(git rev-parse --show-toplevel)/modules"`：guix 只认绝对路径的 `-L`。jeans channel 里有同名的固定版本包，`-L` 的定义优先；要精确指定就用上面 `guix style` 那种 `-e` 写法。

源码是 `(local-file %source-dir "guix-center-checkout" #:recursive? #t #:select? (git-predicate %source-dir))`：`git-predicate` 读 HEAD 的树，只收已提交的文件。新加的资源或改名的文件要 `git commit` 再构建，只 `git add` 不够；已提交但工作树里删掉的文件会自动略过。

包版本和 MyGo 链接元数据取自 `mygo.json`。

## Go 依赖

`go-build-system` 以 GOPATH 模式编译（`GO111MODULE=off`），依赖解包到 `$GOPATH/src/<模块路径>`。包定义的 `%go-modules` 只列编译闭包里的模块，比 `go.mod` 的 require 少：`go.mod` 里的 indirect 条目多数只参与模块解析，不参与编译。

新增依赖时：

```sh
CGO_ENABLED=0 go list -deps ./ ./cmd/guix-center-helper   # 看 Module 集合
go mod download -json <模块>@<版本>                        # 拿模块 zip 的路径
guix hash <zip>                                           # 填第三列 sha256
```

`go.text/typesetting` 的 `go.mod` 要求 go 1.19，`purego` 要求 1.25，`mygo` 与 `go.mod` 要求 1.27.3，所以包定义显式写 `#:go go-1.27`（`go-build-system` 的默认 go 是 1.26.10）。跟着频道升级 go 时，把这个变量名与 `go.mod` 的 go 行一起改。

模块 zip 的顶层目录是 `<模块路径>@<版本>`（不是 basename），`unpack-go-modules` 按这个形状改名。解包出来是真实文件，`go:embed` 才读得到（`setup-go-environment` 做出来的 union 是符号链接，Go 拒绝 embed 软链）。

## 构建期动作

`#:phases` 在 `go-build-system` 的标准阶段上做六处改动：

| 阶段 | 动作 |
| --- | --- |
| `writable-home`、`shebang-for-sandbox`（`add-before 'check`） | 测试在可写 `HOME` 下建作业日志与临时仓库；`internal/deploy` 与 `internal/priv` 的夹具脚本 shebang 改成包输入的 `sh`，因为沙箱里没有 `/bin/sh` |
| `unpack-go-modules`（`add-before 'build`） | 把 `%go-modules` 的 zip 解到 `$GOPATH/src` |
| `build`（replace） | `CGO_ENABLED=0 go install -trimpath "-ldflags=<注入>" <import-path> <import-path>/cmd/guix-center-helper` |
| `validate-runpath` | 删除：Go 自决 linkage，产物没有 RUNPATH |
| `install`（replace） | 装 policy、desktop、图标，最后 `wrap-program` |

`-ldflags` 注入 mygo 的三个元数据（`packageName=Guix Center`、`packageVersion=<版本>`、`packageIdentifier=io.github.shinebreaker.guixcenter`）。Linux 可执行文件自身不带元数据，缺这三项时 `App.Name()` 回退到可执行文件 basename，配置目录取决于启动入口。名字带空格，`go` 按 shell 规则切分 `-ldflags`，所以这个值加单引号。

标准 `check` 阶段以 `CGO_ENABLED=0` 测试整个仓库，`git-minimal` 提供临时仓库测试所需命令。夹具 shebang 只改那两份测试源码：其它测试写的脚本不执行，全量替换会连产物里的 shebang 预期值一起改掉。

## wrapper 注入什么

`wrap-program` 生成的 `bin/guix-center` 设两个变量后 `exec -a "$0"` 启动 `.guix-center-real`：

| 变量 | 值 | 原因 |
| --- | --- | --- |
| `LD_LIBRARY_PATH` | `glib`、`gtk`、`pango`、`cairo`、`harfbuzz`、`gdk-pixbuf` 的 `lib` | mygo 1.0 的 Linux 后端用 `purego` 按裸 soname `dlopen`（`libgtk-4.so.1`、`libpango-1.0.so.0`、`libcairo.so.2` 等），Guix 没有全局库路径 |
| `XDG_DATA_DIRS` | `glib`、`gtk`、`gsettings-desktop-schemas` 的 `share` | GSettings schema、GTK 的 `share` 数据只从这里找 |

wrapper 的 shebang 指向 `bash-minimal` 的 `sh`，避免把完整 `bash` 拉进闭包。助手不包 wrapper：`pkexec` 只放行策略里写的真实路径。

GTK 从实际程序 `libexec/guix-center` 的 basename 取得 Wayland app id。`internal/priv` 解析同目录的助手链接，返回策略登记的 `$out/bin/guix-center-helper`。

## 运行期打开的库

最小环境验证需在 GTK 4 依赖集上重跑（`strace -f -e trace=openat` 看裸 soname 命中）；gtk、glib、gdk-pixbuf、cairo、pango、harfbuzz 与它们自己的 RUNPATH 应覆盖运行面。

`libsecret-1`、`libgtk4-layer-shell`、`libwebkitgtk-6.0` 这类 mygo 可选 `dlopen` 目前缺席，缺失只让对应功能退化（秘密存储、层壳面板、网页内容）。需要时把提供它们的包加进 `inputs`，并在 `LD_LIBRARY_PATH` 里补对应 `lib`。

## polkit 策略如何生效

1. 包必须装进系统 profile。Guix 只把系统 profile 里各包的 `share/polkit-1/actions/*.policy` 汇入 `/etc/polkit-1/actions`（该目录是指向 store 的只读目录）。
2. `polkitd` 读动作 `io.github.shinebreaker.guixcenter.privileged`，其中 `org.freedesktop.policykit.exec.path` 就是 `$out/bin/guix-center-helper`。
3. `pkexec <助手> run <请求文件>` 由此得到授权；本机 `/etc/polkit-1/rules.d/wheel.rules` 把 wheel 组设为管理员身份，所以 `auth_admin_keep` 问的是用户自己的密码或指纹，五分钟内不再重复。
4. 鉴权代理由桌面提供（本机是 nosdshell 的 quickshell polkit 模块）。没有认证代理时 `pkexec` 报 “No authentication agent found”，应用走 `internal/priv` 的密码框兜底，仍然调用同一个助手。

装进系统 profile 之后的验证：

```sh
ls /etc/polkit-1/actions | grep guixcenter
pkexec /run/current-system/profile/bin/guix-center-helper --help
```

没装进系统 profile 时 `pkexec` 会因为策略不存在而拒绝，这是预期行为。

## 进 jeans 频道与系统包清单

1. 把本包定义（`modules/monorepo/packages/guix-center.scm`）搬进 jeans 的 `modules/jeans/packages/desktop.scm`，`source` 从 `local-file` 换成 `git-fetch`（`(file-name (git-file-name name version))` 加 `sha256`，hash 用 `guix hash -rx <检出目录>`）。
2. 该文件加进 `modules/jeans.scm` 的 `%public-modules`，否则 `guix package -L modules -A` 与 `blue gen-docs` 看不到。
3. `blue gen-docs` 重生 `docs/packages.md`，与包定义同一次提交。
4. 在配置仓库把 `guix-center` 加进 `%system` 的包集合，再 `blue rebuild`。Home 包清单不行：策略只从系统 profile 收集。
5. 升版本：改 `mygo.json` 的 `version`（频道包同步版本）；`go.mod` 构建闭包依赖变化时同步改 `%go-modules` 的模块版本与 zip sha256，并跑 `guix build -L modules guix-center`。

## GitHub Release

仓库根 `.github/workflows/release.yml` 将 `guix-center-v*` tag 路由到 Guix Center 发布任务：先运行 Go / MyGo 检查，再构建 Linux 安装包并创建 GitHub Release。版本号与 tag 必须一致，发布任务首先核对。

```sh
vim mygo.json                     # "version" 改成要发的版本
git commit -am "chore: 升版本号到 1.1.0" && git push
git tag guix-center-v1.1.0 && git push origin guix-center-v1.1.0
```

Tag 一经发布就不要再重建：删掉同名 tag 再推，GitHub 会把已发布的 Release 变成未关联的 draft，得再手动发布一次。要补提交就发新版本号。

产物（`mygo build -platform linux/amd64,linux/arm64 -version <tag>`）：

| 文件 | 说明 |
| --- | --- |
| `guix-center-<版本>-linux-<arch>.tar.gz` | 主程序、特权助手、图标与 desktop 入口 |
| `install.sh` | 用户级安装，装进 `~/.local/guix-center.app` 并登记菜单入口；`--uninstall` 卸载。两个架构共用同一份 |
| `guix-center_<版本>_<arch>.deb`、`guix-center-<版本>-1.<rpm 架构>.rpm` | 系统包，装到 `/opt/guix-center`，desktop 的 `Exec` 指向绝对路径 |
| `PKGBUILD-x86_64`、`PKGBUILD-aarch64` | Arch 的 `makepkg -si` 输入 |
| `SHA256SUMS` | `sha256sum -c` 校验 |

`install.sh` 与 `PKGBUILD` 在两个架构下同名：前者只留一份，后者按 RPM 架构名加后缀。

助手由工作流的「现编两个架构的特权助手」一步编进 `resources/linux-<arch>/`（不入库，`.gitignore` 挡住），`mygo build` 按平台目录只把它放进对应架构的包，位置与主程序同级，正是 `internal/priv.helperPath()` 找的位置。

这些包不装 polkit 策略：`pkexec` 因策略缺失被拒，应用退回密码框加 `sudo` 运行同一个助手。要 polkit 授权，把 `packaging/io.github.shinebreaker.guixcenter.privileged.policy` 的 `@HELPER@` 换成助手绝对路径，装进 `/usr/share/polkit-1/actions/`。Guix 包做的是同一件事，只是全自动。

运行期仍需要系统里有 GTK 4 与 glib、pango、cairo、harfbuzz、gdk-pixbuf；这些库不随包提供。

## 与 `manifest.scm` 的关系

本机 Guix 的 `guix shell` 自动检测顺序是 `manifest.scm` 先于 `guix.scm`（`guix/scripts/shell.scm` 的 `find-file-in-parent-directories` 按 `'("manifest.scm" "guix.scm")` 顺序取第一个命中）。direnv 的 `use guix` 因此仍按 `manifest.scm` 给环境；要按包输入进环境就显式写 `guix shell -D -L <仓库根>/modules guix-center`（包定义不在本项目目录）。

自动加载还要求目录列在 `~/.config/guix/shell-authorized-directories` 里，worktree 目录需要单独加一行。
