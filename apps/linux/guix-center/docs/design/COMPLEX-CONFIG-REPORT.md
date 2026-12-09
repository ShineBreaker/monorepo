<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: MIT -->

# 复杂 Guix 配置管理能力深度评估报告与改善计划

本报告基于四路并行实证调研汇总而成：

1. **真实复杂配置全量体检**：用当前 `guix-center` 引擎（`config.Open` + `config.Load` + `gui.NewAppSource`）及 8 组公开写入 API 实验，在隔离副本上全量实测真实配置仓库 `Guix-configs`（32 个受管文件、70 个顶层 `define`、93 条物理服务条目、32 处 `local-file`）。
2. **源码与写路径天花板审计**：逐文件核查 `internal/config/`、`internal/sexp/`、`internal/bundle/`、`internal/app/`、`internal/priv/`、`internal/gui/` 与 `cmd/mergedefines/`。
3. **社区高复杂度框架与生态方案调研**：覆盖 `abcdw/rde`、`daviwil/dotfiles`（System Crafters）、`kitnil/dotfiles`（wigust）、`guix/maintenance`、`ambrevar/dotfiles`，以及 `nonguix` + `rosenthal`（`hako/Testament`）+ `guix-gaming-channels` + `sops-guix` 现代桌面组合。
4. **社区多样化仓库与官方范式横向调研**：覆盖 `ryan4yin/guix-config`、`aurtzy/guix-config`、`~simendsjo/dotfiles`、`dustinlyons/guix-config`、`podiki/dot.me`、`MorganJamesSmith/dotfiles` 及 GNU Guix Manual / Cookbook 模块化范式。

---

## 一、核心结论：我们距离目标有多远

用两条轴量度当前距离，避免笼统评价。

### 1.1 轴 A：对已迁移真实复杂配置（`Guix-configs`）的接管度

**当前处于约 60%–65%：结构化主干已打通，但 `simple-service`、符号间接引用、外部/内嵌脚本编辑与复杂服务创建四条毛细血管存在结构性断点。**

| 维度 | `Guix-configs` 实测数据 | 当前真实状态 |
|---|---|---|
| 包集合与标准 `(service …)` | 7 个包集合；38 条 `(service …)` 中 33 条可编辑字段、32 条命中频道 schema | **基本闭环**：增删包、改记录字段、改 `modify-services`、机器档案 `machine-ref`、快照撤销均可用 |
| `simple-service` 机制 | **43 条**（占服务总数 46.2%，多于标准 `service`）+ 3 条被 `let`/`begin` 包裹失联 | **半残**：Config 12 条、Fields 16 条、Unparsed 15 条；quasiquote 文件映射 7 条全只读、`pairs` 无法增删、`udev`/`extra-special-file` 12 条全落 Missing |
| 符号与 `define` 间接引用 | 70 个顶层 `define` 中 **31 个未识别为集合且 100% 被引用**；9 条服务引用 `let`/`let*` 局部绑定；4 条在 gexp 中用 `#$sym` 引用顶层 `define` | **单向死胡同**：全应用仅 2 个包变量 `VarRef` 能跳转定义；所有字段 `Ref`、服务载荷符号、局部绑定均不可展开查看、不可跳转编辑；过程 `define` 片段无法保存 |
| 外部脚本与内嵌文件 | **32 处 `local-file`**、14 处 `plain-file`、3 处 `program-file`、1 处 `computed-file`、60 处 `#~` gexp | **读写脱节**：32 处 `local-file` 中仅 **2 个 `.scm`** 能在文件浏览器看到，其余 30 个不可见；`pageFiles` 硬编码 `ReadOnly: true`，全应用无任意脚本/配置文件编辑保存通道 |
| 添加复杂服务 | 尝试添加 5 类高频 `simple-service`（文件映射、环境变量、Shepherd 守护、udev 规则、activation 脚本） | **第一步即断链**：搜索框查不到任何扩展服务类型；界面无 `(simple-service …)` 生成器；绕过搜索调 API 甚至会写出 Guix 不存在的 `etc-configuration` / `activation-configuration` |

### 1.2 轴 B：对社区真实中高复杂度配置的接管度

按社区配置复杂度分为 4 个层级（Level 1–Level 4），当前位置与目标差距如下：

| 复杂度层级 | 典型结构与社区代表 | 当前直接接管度 | 经机械迁移后（当前） | 完成本改善计划后 |
|---|---|---|---|---|
| **Level 1：单文件平面声明** | 官方 `gnu/system/examples/*.tmpl`、`guix home import` 产物 | 90%+ | 95% | 95%+ |
| **Level 2：静态模块化拆分** | `ryan4yin/guix-config`、`daviwil/dotfiles`、`engstrand-config/guix-dotfiles`、多频道 `nonguix`/`rosenthal` 桌面 | **<15%**（卡在 `define-module` + `-L`、固定入口名、`inherit`、`compose`） | 60%–70%（依赖大量手工迁移） | **85%–90%**（原生兼容 `define-module`/`-L`/`inherit` + 机械展开 `compose`） |
| **Level 3：多主机 + 脚本资产 + 重度 `simple-service` + 密钥** | `Guix-configs`、`hako/Testament`（脱 Org 后）、`~simendsjo/dotfiles`、`MorganJamesSmith/dotfiles`、`sops-guix` | **<10%**（无迁移时）；已迁移仓 **60%–65%** | 60%–65% | **80%–85%**（高频场景全结构化 + 符号跳转 + 脚本直编 + 条目级片段保底） |
| **Level 4：元编程框架 / 多机集群** | `abcdw/rde`、`aurtzy` 的 `mods` DSL、`kitnil/dotfiles`（K8s + `guix deploy`）、`guix/maintenance`、Org-mode 活体双源 | **硬墙**（仅可管 `channels.scm` 与只读浏览） | 不应强行拍平（会摧毁原框架抽象） | **坚守 fail-closed 边界**：源码与部署/世代只读协同，不侵入框架元程序 |

**一句话定性**：`guix-center` 已经跨过了「能安全解析、最小字节编辑、快照撤销、可视化管理常规 Guix 配置」的 0→1 门槛；要成为**真正能日常接管 Level 2–Level 3 复杂配置的主力工具**，还差**四块核心拼图**：

1. **`simple-service` 完整读写模型与创建向导**（补齐从“只管标准 service”到“管住 Guix 真正主力粘合原语”的缺口）。
2. **常驻符号/绑定图（Symbol Graph）与原地跳转编辑**（打破 `Ref`/`Opaque`/局部 `let`/过程 `define` 的只读死胡同）。
3. **资产路径解析器与受管任意脚本/文件编辑器**（闭合 `local-file`/`plain-file`/`program-file` 到真实源码文件的读写闭环）。
4. **模块系统原生适配（`define-module`/`-L`/`inherit`/内嵌 Home）+ 机械化迁移 CLI `cmd/gcmigrate`**（把社区配置的迁移门槛从“资深用户手工排雷两天”降到“机械流水线 + derivation 自动校验”）。

---

## 二、真仓实证诊断：`Guix-configs` 暴露出的具体缺陷

在 `/tmp` 副本上通过 `app.Open` + `gui.NewAppSource` 运行真实引擎并做 8 组写入实验，定位出 13 项可复现的结构性问题，按严重度归为四类。

### 2.1 服务总览与展开态分布（物理服务条目 93 条）

| 服务形态 | Config（alist/filemap/strings） | Fields（记录/schema 字段） | Unparsed（退回只读原文） | Missing（缺 schema） | 合计 |
|---|---|---|---|---|---|
| `(service …)` | 1 | 33 | 3 | 1 | 38 |
| `(simple-service …)` | 12 | 16 | 15 | 0 | 43 |
| `(udev-rules-service …)` | 0 | 0 | 0 | 11 | 11 |
| `(extra-special-file …)` | 0 | 0 | 0 | 1 | 1 |
| **合计** | **13** | **49** | **18** | **13** | **93** |

33.3%（31/93）的物理服务条目前往配置区只能看到只读原文或「schema 不在频道索引里」；另有 3 条真实运行的服务（`lib/home/services.scm:43/170/188` 的 `flatpak-profile-install`、`auto-update`、`kb-backup`）因外层有 `(let () …)` 或 `(begin …)`，被归入 `Expressions`，在界面上完全失去服务条目身份。

### 2.2 `simple-service` 机制的 6 个具体缺陷

1. **同一文件映射语义，写法不同导致一侧可编一侧只读**：
   - `internal/config/service_config.go` 的 `fileMapPairOf` 只认 `(list (list "path" target))` 形态（仅命中 3 条：`default-applications`、`system-special-files`、`home-files`）。
   - 社区与真仓更常用的 quasiquote 写法 ``(list `("udisks2/mount_options.conf" ,(local-file …)))`` 被 `serviceFragmentKind` 错判成 `ServiceStrings`（只读计算项），导致 `waydroid-gbinder`、`modprobe-configs`、`beesd-conf`、`smartd-conf`、`udisks-ntfs3`、`fish-configs` 等 7 条文件映射连路径键都无法编辑。
2. **`ServicePairs` 与 `ServiceStrings` 缺少增删能力**：
   - `extend-sysctl`（30 对）与 `environment-variables`（55 对）可修改现有值，但界面无「新增 / 删除」按钮，底层 `AddServiceConfigPair` / `RemoveServiceConfigPair` 对 `pairs` 直接报错「不是文件映射表」；`extend-kernel-module-loader`（12 项字符串）同样不能增删。
3. **高频载荷类型缺结构化模型**：
   - `guix-extension`（3 条 substitute 镜像源与公钥）、`shepherd-timer`（`root-services` 2 条定时任务）、`hosts-service-type`（`block-qq-update`）、`udev-service-type` 包列表（`backlight`、`fingerprint-udev`）、`udev-rules-service`（11 条）与 `extra-special-file`（1 条）全部落入 Unparsed 或 Missing。
   - Config 态 13 条中有 12 条在可编辑的键值表上方误显示「这个服务类型的字段 schema 不在频道索引里」（这些扩展服务本来就不是 `<type>-configuration` 记录）。
4. **shepherd-service 仅支持白名单字段且不支持追加多记录**：
   - `internal/config/shepherd.go` 硬编码 15 个字段白名单，白名单外字段静默跳过；`SetServiceField` 不支持向已有 `shepherd-root-service-type` 条目追加第二个 `(shepherd-service …)` 记录。
5. **Unparsed 的片段编辑粒度过粗且缺少写前护栏**：
   - 点 Unparsed 条目的「编辑片段」打开的是整个集合 `define`（如几百行的 `%system-base-daemons`），而非该条目区间。
   - 片段保存时不自动补 `use-modules`（往 `lib/home/fonts.scm` 写入 `shepherd-service` 后未补 `(gnu services shepherd)` 与 `(guix gexp)`），也不校验 `local-file` 目标路径是否存在。
6. **写路径允许构造 Guix 不存在的无效记录**：
   - 实验证实：`SetServiceField` 不校验 `configType` 合法性，对 `etc-service-type` 与 `activation-service-type` 可成功写出 `(service etc-service-type (etc-configuration (foo bar)))` 与 `(service activation-service-type (activation-configuration (script …)))` 等部署必败代码；`serviceExpression` 对非 `-service-type` 名称（如 `udev-rules-service`）仍盲目拼后缀生成 `udev-rules-service-service-type`。

### 2.3 符号与 `define` 间接引用的 4 个断点

1. **符号跳转几乎空白**：`internal/config/symbols.go` 已有 `indexDefines` 与 `resolveSite`，但 GUI 中只有包集合的 `VarRef`（2 个包）接入了 `locateDefine`。字段 `Ref`（如 `%system/kernel = linux-cachyos`）、`simple-service` 载荷符号引用、gexp 内 4 处 `#$username` / `#$%luks-mapper` 插值均无「查看定义 / 跳转编辑」入口；服务字段的 `Ref` 点「代码片段」打开的是整个服务集合，而非被引用的 `define`。
2. **局部绑定完全黑盒**：9 条 `simple-service` 引用了同 `define` 内的 `let`/`let*` 局部绑定（如 `nft-reconcile-script`、`mihomo-run-script`、`dispatcher-script`、`switch-script`、`bees-uuid`、`defaults`），`symbols.go` 不建局部作用域索引（尽管 `rename.go` 已经写过一套完整的 `let`/`lambda` 作用域遍历）。
3. **过程 `define` 不可编辑**：`SnippetDefineName`（`internal/config/snippet.go:140`）要求 `VariableDefinition`，导致 `(define (%system-guix-configuration …) …)`、`machine-ref`、`machine-required` 在文件页下拉可见、片段可打开，但点「应用」必报错拒收。
4. **缺少反向引用视图**：`m.defines` 只是解析期前向表，界面和迁移工具都无法回答「有哪些服务/字段引用了这个 `define`」。

### 2.4 外部脚本、配置文件与 `pageFiles` 的 4 个断链

1. **文件清单过滤过严**：`internal/app/files.go` 的 `RefreshFiles` 只收录 `.scm` 和 `.lock` 且跳过所有 `.` 开头目录。真仓 32 处 `local-file` 目标（15 个无扩展名 `files/scripts/*` 脚本、6 个 `files/rules/*` 配置、4 个 `files/tuned/*`、内核 defconfig/patch、`files/flatpak/apps.list`、8 个 `.age` 密文、`dotfiles/` 脚本）中有 **30 处对文件浏览器完全不可见**。
2. **文件页只读，无任意文件保存通道**：`pageFiles` 使用 `newFileViewer`（`ReadOnly: true`），唯一写入口是受管 `.scm` 里的变量 `define` 片段编辑；`App` 层没有面向任意仓库文本/脚本文件的原子写与快照入链接口。
3. **无资产路径解析器**：代码库未实现将 `(local-file "../../files/scripts/foo")` 或 `%repo-file` 按源文件目录解析回仓库相对路径的逻辑（`%repo-file` 在 Go 源码中零出现，尽管迁移规范 G6 要求使用它）。
4. **文件页左栏隐藏未提交改动文件且混入 `tmp/`**：`browsableFiles` 排除 `GitState().Entries` 导致当前正在改的 5 个 `.scm` 无法从浏览清单直接打开；`app.Open` 写入的 `tmp/config.scm`、`tmp/home.scm` 反而出现在清单里。

### 2.5 「添加复杂服务」体验的断链实证

在副本仓库上实测 5 种常见复杂服务添加场景（映射配置文件、加环境变量、加 Shepherd 守护、加 udev 规则、加 activation 脚本）：

- **第一步就失败**：`AppSource.Search("services", q)` 只检索 `channeldb` 中带 `<type>-configuration` 记录 schema 的服务类型。实测 11 个常用扩展类型中只有 3 个（`polkit`、`home-shepherd`、`openssh`）搜得到，其余 8 个（`etc`、`special-files`、`home-xdg-configuration-files`、`home-files`、`home-environment-variables`、`shepherd-root`、`udev-rules-service`、`activation`）全部 **0 命中**。
- **写入器只支持一种形状**：`internal/config/edit.go` 的 `serviceExpression` 只能生成 `(service TYPE)` 或 `(service TYPE (CONFIGTYPE))`，且 `CONFIGTYPE` 未直接取用 `channeldb` 里现成的精确 `Service.ConfigType`，而是依赖 140 行硬编码表加后缀启发式。

---

## 三、社区复杂配置调研结论与兼容矩阵

### 3.1 社区高复杂度配置的五大共性特征

跨 11+ 个真实社区仓库（`abcdw/rde`、`daviwil/dotfiles`、`kitnil/dotfiles`、`guix/maintenance`、`ambrevar/dotfiles`、`hako/Testament`、`ryan4yin/guix-config`、`aurtzy/guix-config`、`~simendsjo/dotfiles`、`dustinlyons/guix-config`、`podiki/dot.me`、`MorganJamesSmith/dotfiles`、`sops-guix`）呈现极高的一致性：

1. **90%+ 中大型仓库采用 `(define-module …)` + `-L` / `GUIX_LOAD_PATH`**：这是 GNU Guix 官方手册和 Channel 布局的标准范式，也是与 `guix-center` 当前「根目录 `config.scm` + 顶层 `(load "…")`」假设之间**最大的第一道鸿沟**。当前 `internal/config/load.go` 不解析 `define-module`，`internal/priv/whitelist.go` 亦未放行 `-L`。
2. **多机复用的主流范式是 `(operating-system (inherit %base-os) …)`，桌面新趋势是 `nonguix-transformation-*` `compose` 管道**：
   - `daviwil/dotfiles`、`guix/maintenance` 等广泛使用 `inherit`，但 `guix-center` 的 `inferFields` 不读取 `inherit`，导致子机系统在界面上「字段归零、静默丢失基类服务与包」。
   - `nonguix` 官方现主推 `((compose (nonguix-transformation-nvidia …) (nonguix-transformation-linux) (nonguix-transformation-guix …)) %my-os)`，被包裹后顶层不再是字面 `(operating-system …)`。
3. **`guix-home-service-type` 内嵌系统配置成为常见写法**：通过 `(service guix-home-service-type `(("user" ,%home)))` 实现单次 `guix system reconfigure` 原子更新系统与 Home。当前 `findEnvironments` 只扫顶层 form，内嵌 Home 会退化成不可管理的黑盒服务。
4. **`simple-service` 载荷高度收敛**：跨社区统计，90%+ 的 `simple-service` 集中在 8 个目标 `service-type`：
   - `home-files-service-type` / `home-xdg-configuration-files-service-type` / `etc-service-type`（文件映射，常用 quasiquote + `local-file`/`plain-file`/`mixed-text-file`）
   - `home-environment-variables-service-type`（键值对 alist）
   - `shepherd-root-service-type` / `home-shepherd-service-type`（`<shepherd-service>` 与 `shepherd-timer` 列表）
   - `profile-service-type` / `home-profile-service-type`（按功能随服务注入的包列表）
   - `udev-service-type` / `udev-rules-service`（硬件规则与规则包）
   - `activation-service-type` / `mcron-service-type`（G-exp 脚本与定时任务）
5. **外部脚本、资产与密钥管理成为刚需**：
   - `local-file` 是宏：字面量相对路径按**当前源文件所在目录**解析，非字面量退化为 CWD。任何文件搬移或合并若不重算相对路径，会直接破坏构建。
   - 社区越来越多仓库采用 `sops-guix`（`sops-secret` + `tmpfs` 解密）或 `age` 密文 + GNU Stow 混合管理可变配置文件。

### 3.2 社区代表方案兼容度与迁移可行性矩阵

| 社区代表方案 | 复杂度层级 | 不迁移直接打开 | 机械迁移可行性 | 核心迁移摩擦与硬墙 |
|---|---|---|---|---|
| `ryan4yin/guix-config` | Level 2 | 失败（入口叫 `system.scm`） | **极高（近全自动）** | 入口改名/配置 + 少量 `-L` 展平 |
| `daviwil/dotfiles` / `engstrand-config` | Level 2 | 失败（`define-module` + `-L` + `inherit`） | **高（85%+ 可机械化）** | `define-module` 映射、`inherit` 穿透或展平、重算 `local-file` 相对路径、补 `channel.lock` |
| 多频道现代桌面（`nonguix` + `rosenthal` + `sops-guix`） | Level 2–3 | 部分失败（`compose` 变换、内嵌 Home） | **高（75%–85% 可机械化）** | 机械展开 `nonguix-transformation-*` `compose`、支持内嵌 `guix-home-service-type`、`sops-secret` 走嵌套记录或片段 |
| `hako/Testament` / `podiki/dot.me` / `dustinlyons` | Level 3 | 冲突（Org tangle 双源） | **中（须脱离 Org 真相源）** | 一次性导出纯 Scheme 后切 `guix-center` 为真相源；ZFS/LiveCD/Stow 经脚本与插件协同 |
| `~simendsjo/dotfiles` / `MorganJamesSmith/dotfiles` | Level 3 | 失败（自定义命名空间与 `service-type`） | **中（静态集合可迁，自造 `service-type` 走片段）** | 保留私有 `service-type` 为不透明服务条目与脚本直编 |
| `kitnil/dotfiles` / `guix/maintenance` | Level 3–4 | 硬墙 | **仅单机子集可迁** | `guix deploy` 多机集群、函数工厂生成 OS 与重型 `computed-file`/`program-file` 属 fail-closed 硬墙 |
| `abcdw/rde` / `aurtzy/guix-config` (`mods`) | Level 4 | 硬墙 | **不建议强迁** | 元编译器与自定义 DSL，拍平即摧毁抽象价值 |

### 3.3 现有迁移工具链缺口（G0–G8 实盘盘点）

对照 `.agents/skills/guix-config-migration/SKILL.md` 的 G0–G8 流程：

- 目前全仓**只有 G8** 有半自动工具 `cmd/mergedefines`（476 行，仍需人工手写 JSON spec）。
- **G0（盘点）、G1（目录重组与 `local-file` 路径重算）、G2（导出表转储 + 引号深度感知的最小化导入生成）、G3（字段归位）、G4（shepherd 标准化）、G5（机器条件数据化）、G6（`%repo-file`）全部没有 CLI 工具**。
- **结构性悖论**：当前用 `config.Load` 做 G0 盘点会「盲区自掩」（不认识的 `load`、`define-module`、`inherit`、过程工厂静默丢弃），必须基于保留全部字节的 `internal/sexp` 独立构建全形盘点器；另外 `SKILL.md` 三次引用的 `docs/design/STRUCTURE.md` 目前不存在，权威结构契约悬空。

---

## 四、整体改善架构与五阶段实施计划

```mermaid
flowchart TD
    M1["M1: simple-service 读写闭环与条目级编辑<br/>(消除真仓 33% 退化与写入陷阱)"] --> M2["M2: 常驻符号图 + 外部脚本/资产直编<br/>(打通 define 跳转与 32 处 local-file 编辑)"]
    M2 --> M3["M3: 复杂服务场景化添加向导<br/>(7 类 simple-service 模板 + 精准导入)"]
    M3 --> M4["M4: 社区 Level 2-3 原生兼容层<br/>(define-module / -L / inherit / 内嵌 Home)"]
    M4 --> M5["M5: 机械化迁移 CLI (cmd/gcmigrate)<br/>(全形盘点 + 路径重算 + 导入生成 + drv 校验)"]
```

全部设计严格遵守 `AGENTS.md` 硬约束：最小字节区间替换（绝不重序列化整文件）、fail-closed、原子写 + sha256 冲突复核 + `refs/guix-center/history` 快照入链、无 cgo、多行编辑只经 `internal/gui/textview.go`、同类机制只留一处实现。

---

### M1：补齐 `simple-service` 读写闭环与安全护栏（P0 · 1–2 周）

**目标**：先把当前真仓 `Guix-configs` 里 43 条 `simple-service` 与 12 条 `udev`/`extra-special-file` 的可用度从 65% 拉升到 90%+，堵住无效写入缺陷。

1. **统一 `ServiceFileMap` 识别 quasiquote 写法**（`internal/config/service_config.go`、`service_edit.go`）：
   - `fileMapPairOf` 同时支持 `(list "path" target)`、`("path" target)` 与 `` `("path" ,target) ``（准引用二元组，识别内部 `unquote` 节点），新增条目按原列表现有风格（`list` 或 quasiquote）自动对齐插入。
   - **立竿见影收益**：真仓 `waydroid-gbinder`、`modprobe-configs`、`smartd-conf`、`udisks-ntfs3`、`fish-configs` 等 7 条立即从只读 `strings` 升级为结构化 `filemap`。
2. **补齐 `ServicePairs` 与 `ServiceStrings` 的增删操作**（`internal/config/service_edit.go`、`internal/gui/config.go`）：
   - 开放 `AddServiceConfigPair` / `RemoveServiceConfigPair` 对 `ServicePairs`（`home-environment-variables-service-type`、`sysctl-service-type`）的支持（支持跨 `append` 碎片插入与重键检测），以及 `AddServiceConfigString` / `RemoveServiceConfigString`（`kernel-module-loader-service-type`）。
   - 界面 `serviceConfigEditor` 补上「新增键值 / 新增字符串」与逐行移除按钮（接入 `recordUndoable` 快照撤销），并移除 Config 态下无意义的「schema 不在频道索引里」误导文案。
3. **扩展高频 `simple-service` 载荷建模**（`internal/config/`）：
   - 新增 5 种轻量结构化解析器（均基于 `sexp` 最小字节替换）：
     - `guix-extension`（`substitute-urls` 字符串清单 + `authorized-keys` 列表）
     - `shepherd-timer`（`provision`、`schedule`、`action`、`documentation`）
     - `hosts-service-type`（`(host ip canonical aliases…)` 行列表）
     - `profile-service-type` / `home-profile-service-type`（识别为包扩展清单，支持增删包与跳包详情）
     - `udev-rules-service` / `extra-special-file`（专用两段摘要与行内编辑，不再显示误导的「缺 schema」）
   - 解包集合内的 `(let (…) … (list (simple-service …)))` 与 `(begin … (list (simple-service …)))`，恢复 `flatpak-profile-install`、`auto-update`、`kb-backup` 的服务条目身份，同时将其外层 `let` 绑定关联为该条目的局部作用域元数据。
4. **条目级精准片段编辑 + 写前校验护栏**：
   - 新增 `ReplaceServiceEntrySnippet(collID, index, text)`（仅替换该服务条目自身字节区间，而不是打开几百行的整个集合 define）。
   - 修复 `SetServiceField`：写入前必须核验目标服务类型确有对应记录 schema（或本身是 `shepherd-service`），拒绝向 `etc-service-type` / `activation-service-type` 写出不存在的 `*-configuration` 记录；修复 `AddService` 优先使用 `channeldb` 精确 `Service.ConfigType`，并对非 `-service-type` 名称拒绝盲拼后缀。
   - 片段应用时可选运行「自由符号检查」，若检测到已知模块符号缺失对应导入，提供一键补齐 `use-modules`（或提示预览）。

**M1 验收标准**：
- 真仓 `Guix-configs` 服务展开态中，Unparsed + Missing 占比从 **33.3%（31/93）降至 <12%**；`let`/`begin` 包裹的 3 条服务全部恢复为正常服务条目；`environment-variables` 与 `extend-sysctl` 支持行内增删并可 `Ctrl+Z` 撤销；`SetServiceField` 无效记录写入回归测试 100% 拦截。

---

### M2：常驻符号/定义图 + 外部脚本与内嵌文件一等编辑闭环（P0 · 2 周）

**目标**：彻底解决用户提出的两大痛点：当配置指向某个 `define`/符号时能直接查看并修改其定义；当服务引用外部脚本/配置文件或内嵌脚本时能直接跳转打开并编辑保存。

1. **升级常驻符号与绑定图（`internal/config/symbols.go`）**：
   - 将 `symbols.go` 扩展为统一的 `SymbolGraph`：
     - 索引全部顶层 **变量 `define`** 与 **过程 `define`/`define*`**（统一供 `Model.Resolve`、`CodeLocator`、`RenameDefine` 复用，消除 `symbols.go` 与 `rename.go` 两套作用域实现）。
     - 对包含 `let`/`let*` 包装的集合与服务，记录**局部绑定表**（名字、文件、起止行号、字节区间、值形态）。
     - 构建**反向引用表**（`RefCount` 与引用点列表），点击任意定义可查看「被 N 处引用」。
   - 放宽 `SnippetDefineName` 与 `ReplaceSnippet`：合法支持过程定义 `(define (name args…) body)` 的原地片段编辑与校验。
2. **UI 符号「查看定义 / 原地编辑」交互（`internal/gui/`）**：
   - 在以下全部引用位增加可点击符号胶囊（带 `iconCode` 图标与 Tooltip）：
     - 配置字段 `Ref` / `Opaque` 中的仓库符号（如 `%system/kernel = linux-cachyos`）
     - `simple-service` 载荷符号引用与 `let`/`let*` 局部绑定（如 `nft-reconcile-script`、`switch-script`）
     - `forkexec` argv 中的 `#$sym` 插值与 `file-append` 变量
     - `modify-services` 替换子句调用的局部过程（如 `%system-guix-configuration`）
   - 点击符号胶囊打开 **「定义速览与编辑抽屉/弹窗（Define Peek）」**：
     - 展示目标 `define`（或 `let` 绑定）的源码片段、所在文件与行号、全仓被引用点清单（可点击反向跳转）；
     - 点击「就地编辑」直接走 `ReplaceSnippet`（或局部绑定区间替换）保存并入快照链，无需离开当前服务页；也可点击「在文件页定位」跳转全文件上下文。
3. **统一资产路径解析器（`internal/config/assets.go`）**：
   - 新增单一路径解析器，支持识别并解析：
     - 字面 `(local-file "rel/path")`（严格按所在源文件目录解析为仓库相对路径）
     - `(assume-source-relative-file-name (string-append …))`（结合机器档案已知标量做尽力静态折叠，解析不出时标记动态路径并展示原文）
     - `(%repo-file "rel/path")`（正式对齐迁移契约 G6）
     - 内嵌 `(plain-file name "content")` 与 `(program-file name #~(…))`（定位其正文字符串或 gexp 字节区间）
   - 在片段编辑校验与 `Model.Issues()` 中增加 `local-file` 目标文件存在性告警（不存在时标黄提示「目标文件缺失，可点击创建」）。
4. **任意仓库文件/脚本编辑闭环（`internal/app/files.go`、`internal/gui/textview.go`、`internal/gui/config.go`）**：
   - **`App.WriteRepoFile(relPath, content, expectedSHA256)`**：同目录原子写 + sha256 外部修改冲突检测 + 写入 `refs/guix-center/history` 快照链（确保改脚本同样支持 `Ctrl+Z` 撤销与历史恢复；同时保留原文件执行权限位 `mode & 0o111`，避免脚本保存后丢 `+x`！）。
   - **`RefreshFiles` 放开资产可见性**：收录仓库内受跟踪及工作树下的常规文本文件（`files/scripts/*`、`files/rules/*`、`files/tuned/*`、`dotfiles/` 等，排除 `.git/`、`tmp/` 与二进制文件）；新增「显示隐藏目录（`.local`/`.config`）」过滤开关；**左栏不再隐藏有未提交修改的文件**（改为在文件名旁显示 `M` 徽标，点击默认看源码、一键切 Git Diff）。
   - **`textview.go` 新增 `newRepoFileEditor(path, text)`**：文件页支持「只读预览 / 编辑模式」切换（`Ctrl+S` 保存入链、自动检测外部变更）；在服务展开区、`fileMapEditor`、`forkexecArgvEditor`、`plain-file` 中，为每个识别出的外部文件/脚本提供 **「打开并编辑文件」** 按钮，点击直接跳入文件页编辑该脚本（并经顶栏 `Alt+←` 一键返回原服务！）；为 `plain-file` 提供直接编辑内嵌文本正文的轻量弹窗，写回时自动处理 Scheme 字符串转义。

**M2 验收标准**：
- 真仓 `Guix-configs` 32 处 `local-file` 中至少 **29 处以上（全部静态路径 + 常见机器键折叠路径）** 可从服务条目一键打开并原地编辑保存、保留执行权限位且入快照链；
- 点击 `linux-cachyos`、`#$username`、`nft-reconcile-script` 等顶层与局部符号均可速览并就地修改；过程 `define` 可正常保存。

---

### M3：复杂服务场景化添加向导（P1 · 1–1.5 周）

**目标**：让添加 `simple-service` 与自定义服务像从商店添加普通软件一样自解释、零记忆负担、不写错模块导入。

1. **服务页双轨添加入口**：
   - 保留现有「搜索频道服务」快速搜索（并把 `AddService` 切换为直接读取 `channeldb` 精确 `ConfigType`）。
   - 在搜索栏旁新增 **「添加自定义 / 扩展服务」** 按钮（同时接入 `Ctrl+K` 命令面板），打开场景化向导对话框，按用户意图提供 7 类模板：
     1. **映射配置文件**（`home-xdg-configuration-files-service-type` / `home-files-service-type` / `etc-service-type`）：输入目标路径，选择「在仓库 `files/rules/` 创建新文件并生成 `local-file`」或「内联 `plain-file`」，勾选后直接跳转打开新建文件编辑。
     2. **添加环境变量**（`home-environment-variables-service-type`）：自动探测仓库已有环境变量集合，优先向其追加键值对，没有则新建 `simple-service`。
     3. **添加后台守护 / 定时任务**（`shepherd-root-service-type` / `home-shepherd-service-type`）：填服务名、依赖、执行命令（或勾选「在 `files/scripts/` 生成可执行脚本模板并关联 `local-file`」），选择常驻守护或 `shepherd-timer`。
     4. **添加硬件 udev 规则**（`udev-rules-service` / `udev-service-type`）：选规则名、规则文件或包变量。
     5. **添加激活钩子脚本**（`activation-service-type` / `home-activation-service-type`）：生成规范 `(with-imported-modules '((guix build utils)) #~(begin …))` 骨架并打开编辑器。
     6. **添加镜像源 / Substitute 公钥**（`guix-extension`）：填镜像 URL 与公钥文本。
     7. **添加 Hosts 映射 / 特殊软链**（`hosts-service-type` / `extra-special-file`）。
2. **确定性模板生成 + 自动导入**：
   - 每类模板都由 `internal/config` 层构造合法 S-exp（带条目说明注释）、自动通过 `SuggestLanding` 选择目标集合、并按模板所需的精确模块列表（如 `(gnu services)`、`(gnu services shepherd)`、`(guix gexp)`）自动补齐 `use-modules`，写入后立即可在服务展开区继续结构化编辑，并支持 `Ctrl+Z` 撤销。

**M3 验收标准**：
- 用户无需手写任何 Scheme 语法即可在 30 秒内通过 UI 完成 7 类复杂服务的新增、自动补齐导入、自动落盘配套脚本文件，且生成结果通过 `guix system build -d` / `guix home build -d` 求值。

---

### M4：社区 Level 2–3 配置原生兼容层（P1 · 2–3 周）

**目标**：打通与社区主流仓库（`daviwil/dotfiles`、多频道 `nonguix`/`rosenthal`、`sops-guix`、内嵌 Home）的三道核心架构鸿沟，显著降低迁移门槛。

1. **可配置入口与 `-L` 模块加载路径**：
   - 允许在仓库级清单（`guix-center/repo.scm` 或应用设置）指定 System 入口、Home 入口、多主机入口切换与仓库内 `-L` 模块目录列表（缺失时回退探测根目录 `config.scm` / `system.scm` / `home.scm`）。
   - 在 `internal/priv/whitelist.go` 中为 `guix system` / `guix home` 安全放行 `-L <path>`，硬校验 `<path>` 经 `filepath.EvalSymlinks` 必须严格落在已打开配置仓库根目录内，不扩大特权攻击面。
2. **本地 `(define-module …)` 模块发现与符号解析**（`internal/config/load.go`、`symbols.go`）：
   - 当入口或子文件包含 `(use-modules (my-ns …))` 或 `(define-module … #:use-module ((my-ns …)))` 时，按配置的 `-L` 根目录把 `(my-ns a b)` 映射为 `<load-path>/my-ns/a/b.scm`，纳入 `Model.Files` 与符号表；同时尊重 `#:export` / `define-public`，并在 `RenameDefine` 改名时同步更新 `#:export` 列表。
   - 与现有 `(load "…")` 并行共存，零破坏既有仓库。
3. **`(operating-system (inherit %base-os) …)` 穿透视图**：
   - `inferFields` 识别 `(inherit <sym>)` 并沿符号图追溯最多 3 层父记录：界面合并展示继承字段与服务，以轻量徽标标明「继承自 `%base-os`」；编辑时提供显式选择：「仅在当前主机覆写」或「修改基类 `%base-os`」。
4. **内嵌 `guix-home-service-type` 与密钥/功能视角衔接**：
   - `findEnvironments` 支持向下识别 `(service guix-home-service-type `(("user" ,%home)))` 中引用的 `home-environment` 定义，将其接入 Home 视图（保留原始部署归属，避免重复独立激活 Home）。
   - 按 `docs/SYSTEM-MODEL.md` 落地说明书 `scripts` 与 `secrets` 声明位，使「可信 WiFi」「`sops-guix` 密钥」等功能页面能把服务、脚本文件、密文在位状态与运行态探针收拢在同一视图内。

---

### M5：真正机械化的迁移工具链 `cmd/gcmigrate`（P2 · 2 周）

**目标**：把 `.agents/skills/guix-config-migration/SKILL.md` 里依赖人肉经验的 G0–G8 迁移流程沉淀为可重复、可校验的机械化工具链，并补齐权威结构契约文档。

| 子命令 | 覆盖阶段 | 机械化职责 | 验证与安全机制 |
|---|---|---|---|
| `gcmigrate audit <repo>` | **G0** | 基于 `internal/sexp` **全形遍历**（不走会静默丢形的 `config.Load`），输出完整盘点 JSON/Markdown：入口、模块图、`inherit`/`compose`、全量 `simple-service`、全部 `local-file` 资产与动态表达式、复杂度分级（Level 1–4）与可自动迁移比例 | 零写入；暴露所有盲区，绝不自掩 |
| `gcmigrate verify` | **全阶段门禁** | 封装基线记录与验证：`guix time-machine -C <lock> -- system/home build -d` 对比、失败时自动沿 drv 输入集二分下钻到具体 builder 文本 diff，并提供快速 datum 等价检查 | 任何阶段漂移即中止，拒绝手改掩盖 |
| `gcmigrate flatten-modules` | **G1 / G7** | 将指定 `-L` 模块树机械转为规整目录与拓扑排序的入口 `load`（或保持 `define-module` 仅规范布局），**自动按新旧目录差重算所有字面 `(local-file "…")` 相对路径**；遇非字面路径 fail-closed 报错并列出人工清单 | 逐文件校验，不碰 gexp 体内非路径文本 |
| `gcmigrate gen-imports` | **G2** | 把导出表采集与引号深度感知（`'` / `` ` `` / `#~` 深度 +1，`,` / `#$` 深度 -1）的自由符号归因引擎内置进 Go，仅重写第 0 列顶层 `use-modules`、保留遮蔽顺序与多提供者 `eq?` 归属 | 重写前后强制校验缩进 `use-modules` 计数一致 + drv 逐字一致 |
| `gcmigrate expand-transforms` | **Nonguix / 继承适配** | 机械展开 `nonguix-transformation-*` `compose` 管道为显式 `kernel`/`initrd`/`firmware`/`modify-services`，以及按需展平单层 `inherit` | 展开前后 drv 对比验证 |
| `gcmigrate merge-defines` | **G8** | 整合现有 `cmd/mergedefines`，新增 `--propose` 自动按「单文件单集合 + 装配出现序」生成候选合并 spec 供用户确认后执行，并自动收敛 `;;` 文档注释契约 | 沿用现有 fail-closed 校验 + 服务多重集比对 |

同步收尾项：
- 补写 `docs/design/STRUCTURE.md`（消除 `SKILL.md` 三处悬空引用），作为 `guix-center` 推荐结构契约与 `gcmigrate` 的单一真相源。
- 对 Org-mode 仓库在 `gcmigrate audit` 中显式检出 `.org` tangle 源与产物关系，在迁移前发出明确切换提示，防止双真相源互相覆写。

---

## 五、优先级排序与投入产出建议

如果只按「**最快显著提升你日常管理 `Guix-configs` 的真实体验**」排序：

1. **立刻先做 M1 + M2**（直接消除当前真仓 90% 的摩擦）：
   - 7 条 quasiquote 文件映射变可编辑、`environment-variables` / `extend-sysctl` 可增删、3 条 `let`/`begin` 服务重获身份、条目级片段编辑、符号一键看定义/改定义、30 处隐藏脚本与规则文件一键跳转编辑并入快照撤销链。
2. **紧接着做 M3**（补齐“添加体验”）：
   - 7 类 `simple-service` 场景化添加向导 + 自动建脚本 + 自动补导入，让新增自定义服务不再退回手敲 Scheme。
3. **最后推进 M4 + M5**（面向更广泛社区复杂配置）：
   - 先用 M4 让 `guix-center` 原生读懂 `define-module` / `-L` / `inherit` / 内嵌 Home（把需要迁移的工作量直接砍掉一半），再用 M5 把剩余结构转换做成一键可验证的 `gcmigrate` CLI。
