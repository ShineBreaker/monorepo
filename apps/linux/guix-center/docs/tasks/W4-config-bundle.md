# 任务卡 W4 — `internal/config` 配置模型 + `internal/bundle` 打包

## 目标

实现 `internal/config/api.go` 与 `internal/bundle/api.go` 的全部契约。这是"工具如何理解一份配置"的核心：形状推断、集合、字段、开关、基础集合保障、两级聚类建议、说明书、以及把入口展开为单文件的打包。`internal/sexp` 已完成并在 main 上，是你唯一的解析与编辑原语。

## 先读

1. `AGENTS.md`（硬约束：最小字节替换、fail-closed、原子写、添加服务自动补 `use-modules`）、`CONTEXT.md`。
2. `docs/SPEC.md` §3（布局约定与打包）、§4（形状推断表）、§5（说明书）、§6.4（落点与两级聚类：频道 → 频道内分类；基础集合永远存在）、§11（结构化编辑规则）、§10（安全不变量）。
3. `docs/DECISIONS.md` A-03、A-04、A-09、A-10。
4. `internal/sexp/api.go` 全文（注意三条已定稿语义：`Strings`/`Pairs`/`AppendItem`/`RemoveItem`/`ReplaceItem` 的"元素"跳过 `list` 构造头；`CommentOut` 对独占整行的形式逐行加 `;; `，否则包成 `#| … |#`；`Uncomment(src, start, end)` 按区间去注释）。
5. `internal/catalog/api.go` 的 `ChannelOf`、`CategoryOf`、`IsHomeModule`、`ServiceType`、`ConfigurationType`（已实现，聚类建议直接用）。
6. 布局示例 `docs/examples/minimal-repo/`。

## 范围

### config

- `Open`：检测 `config.scm`、`home.scm`、`channels.scm`/`channel.scm`、`channel.lock`、`modules/`、`guix-center/modules/`。
- `Load`：用 sexp 解析入口，沿入口里的 `(load "…")`（相对路径以被加载文件目录为基准）递归读出 `LoadOrder`；解析频道文件；读说明书；按 §4 推断集合、字段、开关、导入。解析失败的文件记 `Issues`，不中断。
- 集合识别：`(specifications->packages '(...))`、`(specifications->manifest '(...))`、值为包变量列表的 `(list a b)` 为 Packages；`(list (service …) (simple-service …) …)` 与 `(append …)` 元素为服务为 Services；`(list "a")`/`'("a")` 为 Strings；`(("k" . "v") …)` 为 Alist；`(user-account …)` 为 Users；频道文件的 `(channel …)` 为 Channels。`;; 分类` 注释成为 `Groups`。`Doc` 取 define 上方紧邻的 `;;;` 注释段；`Title` 优先说明书，其次注释首行，其次变量名。
- 字段：`(define %system (operating-system (host-name "…") (timezone …) (locale …) (kernel …) (kernel-arguments …) (firmware …) (bootloader …)))` 的直接字段；`(service <type>-service-type (<type>-configuration (field …) …))` 的字段按路径定位；说明书可声明任意路径的字段。枚举类型只在说明书给出时才有 `Options`。
- 开关：入口 `(append …)` 列表里的变量引用（独占一行）与服务集合里的条目是开；被注释的对应物是关：单行 `;; <形式>` 且去注释后恰好解析为一个形式；`#| … |#` 块注释内部恰好一个形式；连续多行 `;;` 注释从底部向上取最长能解析为一个形式的后缀（排除上方的说明注释）。`SetToggle` 用 `CommentOut`/`Uncomment`。
- `EnsureBaseCollections`：系统软件包、系统服务（以及存在 `home-environment` 时的 Home 软件包、Home 服务）四个基础集合不存在则创建：新文件 `modules/packages/<channel>/<category>.scm` 或 `modules/services/<channel>/<category>.scm`（基础集合用 `guix/system.scm` 与 `guix/home.scm`），含 `;;;` 标题注释、`use-modules` 头（服务集合）、`(define %<name>-packages (specifications->packages '()))` / `(define %<name>-services (list))`，并在入口 `(packages …)`/`(services …)` 字段里接上：值是 `(append X %base-…)` 就追加一行引用；值是裸变量就改成 `(append %<name>-… <原值>)`。
- `AddService`：按 A-10 在**该集合所在文件头部**补 `(use-modules (MODULE…))`（文件无 `use-modules` 就在首个 define 之前创建；有就追加模块项，去重，保持现有缩进风格），再向集合追加 `(service NAME-service-type)` 或带 `(NAME-configuration)` 空壳的骨架。
- `SuggestLanding`：按 §6.4。`Landing.Options` 按 Layer 与频道分组顺序给出（Home 优先于系统当仓库有 Home 且是包；服务按 `IsHomeModule`），`Suggested` 预选：说明书 default → 现有集合中 Category/Title/Groups 标签/文件名与 `CategoryOf(module)` 或其内置中文类别名匹配 → 无匹配则 `Suggested = -1` 且 `NewTitle` 为类别中文名并提议新建。内置类别表放 `internal/config/categories.table`（Guix 包模块与服务模块末段 → 中文），至少覆盖 `docs/RESEARCH.md` §5 与 `guix` 常见的 60 个。
- `CreateCollection`：如上创建文件与入口引用，返回 Change 与集合 id。
- `Write`：复核 sha256（`expected`）、对每个 `.scm` 跑 `sexp.Balance`、同目录临时文件 0600 + `rename`，新建文件直接原子创建。
- `LoadDescriptors`：解析 `module.scm`，支持 SPEC §5 的词汇（`id`、`title` 多语言、`group`、`order`、`icon`、`help`、`attach-to`、`collections`（含 `default`）、`settings`、`actions`、`status`）；无法识别的键记 Issue 不报错。说明书的类型暂以结构体承载，`actions`/`status` 只需解析完整。

### bundle

- `Expand`：沿 `(load "…")` 递归内联（仅整个顶层形式为 `(load "字面量")` 时；被注释的不动），相对路径以被加载文件目录为基准，`MaxDepth`、循环检测、缺失文件 `ErrNotFound`。
- `DefaultDestination`、`Write`（原子）。

## 约束

- 只用标准库 + 本仓库的 `internal/sexp`、`internal/catalog`；无 cgo；不改其它包与两个 `api.go`（问题写回报）。
- 所有编辑经 `sexp` 的字节区间原语；写后 round-trip 断言；形状不符返回 `ErrUnsupportedShape`。
- 表驱动测试；样本放 `internal/config/testdata/`（把 `docs/examples/minimal-repo` 复制进去并扩充：带分类注释的包集合、被注释的开关、`#| |#` 开关、多行服务、频道文件、一份说明书）；不写 wall-clock 等待。

## 验收

1. `go test ./internal/config/ ./internal/bundle/`、`CGO_ENABLED=0` 同、`-race`、vet、gofmt 全绿。
2. `Load` 对 testdata 仓库识别出全部集合（含四个基础集合缺失的情形）、字段、开关（含注释态）、导入、频道；golden 测试覆盖 `AddPackage`、`AddService`（含 `use-modules` 补齐与去重）、`RemoveItem`、`SetToggle` 正反、`SetField`（字符串/布尔/枚举）、`AddPair`/`SetPair`、`AddChannel`、`EnsureBaseCollections`（创建文件 + 入口改写）、`CreateCollection`。
3. `SuggestLanding` 对 `(kind=packages, module="gnu packages games")` 在没有游戏集合时给出 `Suggested=-1` 与 `NewTitle="游戏"`，有集合时预选它；对服务 `gnu home services ssh` 落到 Home 服务集合。
4. `bundle.Expand` 对 testdata 仓库的输出与手写内联结果 golden 一致；循环与缺失文件报错正确。
5. 集成（`//go:build integration`）：对 testdata 仓库，`guix system build -d` 的 derivation 路径在 load 形式与打包形式下相同（参考 `docs/RESEARCH.md` §5 的做法）；把输出贴进回报。
6. `Write` 在 sha 不符时返回 `ErrChangedExternally` 且不落盘；括号不平衡时拒绝。

## 交付物

代码、测试、`testdata/`、`categories.table`、验收证据；约定式提交到分支，不 push；回报里列出 `api.go` 需要调整之处。
