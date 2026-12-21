<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# AGENTS.md : Guix Center

Guix Center 是 Guix System 的桌面控制中心：用 MyGo 原生 UI（纯 Go）看配置、改配置、像应用商店一样从在线目录添加软件包与服务、一键部署、对比任意两代、回滚。本文件是 agent 在本仓库工作的入口；设计意图与全部已裁决的问题在 `docs/guix-center/SPEC.md`，术语在 `docs/guix-center/CONTEXT.md`，事实依据在 `docs/guix-center/RESEARCH.md`，决策记录在 `docs/guix-center/DECISIONS.md`。

界面与交互设计遵循 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 开工前

1. 读 `docs/guix-center/CONTEXT.md`（术语，5 分钟），再读 `docs/guix-center/SPEC.md` 中你要做的任务对应的章节；`docs/guix-center/RESEARCH.md` 只在需要事实时查。
2. `direnv allow` 让环境生效：`.envrc` 的 `use guix` 按 `manifest.scm` 提供 `go`、`git`、`gtk`（GTK 4）、`pango` 等。MyGo 原生 UI 在运行期 `dlopen` GTK 4，所以要在 Guix System 的桌面会话里跑。按包自身的输入进环境用 `guix shell -D -L <仓库根>/modules guix-center`（包定义在 monorepo 仓库根的 `modules/`）。
3. 拿到任务卡再动手。任务卡写明范围、依赖、验收；范围外的改动先回报。

## 命令

```sh
go build ./... && go vet ./...          # 必须全绿
go test ./...                           # 单元测试；改动共享状态时加 -race
CGO_ENABLED=0 go test ./...             # MyGo 要求无 cgo
gofmt -l .                              # 输出必须为空
go tool mygo generate                   # 改 locales/*.json 后重生 locales/catalog_gen.go，并提交生成物
go tool mygo vet .                      # 原生 UI 的跨帧存储与 goroutine 捕获检查
go tool mygo dev                        # 运行并热重载（原生 UI，不需要 Bun）
```

## 硬约束

- **编辑配置文件只做最小字节替换**：用 `internal/sexp` 给出的区间插入、删除、替换；绝不把解析结果重新序列化回文件。写后 round-trip：重新读取必须得到写入的值。
- **fail-closed**：块内容与声明的形状不符就返回 `errs.ErrUnsupportedShape`，不做"尽力而为"的解析后重排；由界面引导到源码编辑。
- **原子写**：同目录临时文件 + `rename`；写前复核加载时的 sha256，不一致返回 `errs.ErrChangedExternally`。只写配置仓库内被说明书或形状推断识别出的文件。
- **添加时自动补 `use-modules`**：向服务集合追加 `(service …)` 时，必须同时在该集合所在文件头部补上目录给出的模块导入（去重，保持现有排序风格）。包不需要导入。
- **特权命令只经助手**：任何需要 root 的命令走 `internal/priv` → `guix-center-helper`，白名单在 `internal/priv/whitelist.go`；不在白名单的命令返回 `errs.ErrNotWhitelisted`。界面上先显示完整命令行再执行。
- **不自动应用、不自动提交、不自动 GC**：这些动作只由用户点击触发。从在线目录添加的东西只进入配置文件。
- **编辑即写入，快照入链**：没有内存暂存层。每次编辑直接原子写工作树，写入后把受管文件集合快照进 `refs/guix-center/history`（经 `commit-tree`，机器身份，用户分支与 hook 零接触）。写入前基线保底：链与工作树不一致先拍基线。快照失败降级为事件，绝不阻断已完成的写入。恢复（`App.RestoreTo`）逐字节写回快照内容并自身入链。详见 `docs/guix-center/DECISIONS.md` A-19。
- **无 cgo，无第三方重依赖**：核心包只依赖标准库；只有 `main.go`、`internal/gui`、`cmd/guix-center-helper` 与 `cmd/gcshot` 依赖 `github.com/egoist/mygo`。
- **多行文本展示与编辑只经 `internal/gui/textview.go`**：代码编辑、git/配置对比、作业日志、原文预览都走里面的构造器（`newCodeEditor`、`newSourcePreview`、`newLogView`、`diffStateFor`）。禁止在调用点用 `ui.Text`+`ui.Scroll` 手拼等宽行、用 `ui.TextArea` 编辑多行源码或自造行号与滚动逻辑；行号、软换行、高亮、字体是 textview 的预设，调用点不调。需要新形态时在 textview 加构造器，而不是开新轮子。单行输入仍用 `ui.TextInput`，不算多行文本。
- **同类机制只留一处实现**：动手前先在仓库里找现成实现（先查 `api.go` 与 `internal/gui/textview.go`、`widgets.go` 这类共享件），有就复用或扩展；发现两份用途相同的实现时，收敛到一处并删掉另一份，不让两份并存。
- **外部命令用 `LC_ALL=C` 运行**以便解析，展示时经 `locales` 本地化。

## 仓库地图

| 路径 | 职责 |
|---|---|
| `main.go` | 入口：窗口、菜单、单实例 |
| `internal/gui/` | 页面与组件（薄）：业务状态与用例经 `internal/app`，模型与状态的读取类型直接来自 config、deploy、plugin 等包 |
| `internal/app/` | 用例与状态机：打开、加载、直写、快照历史、恢复、部署、刷新、冲突 |
| `internal/sexp/` | 位置保留的 Scheme 读取器、路径选择、最小文本编辑、括号平衡 |
| `internal/config/` | 配置模型：形状推断、集合、字段、开关、基础集合保障、聚类建议、说明书 |
| `internal/bundle/` | 入口文件展开为单文件 |
| `internal/catalog/` | 在线目录客户端（`toys.whereis.social`）、缓存、Texinfo 去标记 |
| `internal/channeldb/` | 本地频道 checkout 索引：发现、URL 匹配、包/服务/字段解析、JSON 缓存与搜索 |
| `internal/guixstate/` | 世代、频道、已装包、服务、空间、系统参数的采集与解析 |
| `internal/guixdoc/` | 离线 GNU Info 手册引擎：发现与解析、Markdown 渲染、索引与符号查询、中英节点等价映射、全文搜索 |
| `internal/plugin/` | 插件发现、声明解析、scan 与动作调用 |
| `internal/deploy/` | 管线、两代 diff、Git 操作、git 对象库快照历史（`refs/guix-center/history`） |
| `internal/exec/` | 作业运行器：流式输出、取消、日志落盘 |
| `internal/priv/` | polkit 客户端、密码框兜底、白名单（与助手共用） |
| `cli/` | 命令行前端：分流、命令表、终端交互、update 编排（SPEC §11.6） |
| `internal/cmdline/` | 共享子命令参数解析器 |
| `internal/testenv/` | 端到端测试的受控假机器：假 guix/sudo/pkexec/helper 与夹具仓库，见 SPEC §14 |
| `cmd/guix-center-helper/` | 特权助手：校验请求、执行、回流 |
| `cmd/gcmigrate/` | 机械化迁移 CLI：`audit`、`verify`、`flatten-modules`、`gen-imports`、`expand-transforms`、`merge-defines` |
| `internal/errs/` | 跨包的哨兵错误 |
| `locales/` | ICU 目录；`catalog_gen.go` 是生成物，提交它 |
| `docs/guix-center/`（仓库根） | SPEC、RESEARCH、DECISIONS、PLUGINS、PACKAGING、SYSTEM-MODEL、WRITE-MODEL、RUNTIME-PATHS、design/STRUCTURE、design/NOVICE-PATH、design/COMPLEX-CONFIG-REPORT |

每个包的 `api.go` 是它的公开契约，带完整注释。**并行开发期间只有协调者改 `api.go`**：发现签名不够用，在回报里提出，不要私自改。

## 并行开发约定

- 任务在独立 worktree 与分支进行；每个任务交付：代码、测试（表驱动，样本放各包 `testdata/`）、对应文档更新、一段"验收证据"（命令与输出）。
- 接口文件（`api.go`）先于实现：读你要依赖的包的 `api.go`，按注释理解契约，用它的桩（返回 `errs.ErrNotImplemented`）写测试。
- 不写 wall-clock 等待的测试；等待条件或事件，不在测试里 `sleep`。
- 提交信息用约定式前缀：`feat` `fix` `refactor` `perf` `style` `chore` `build` `ci` `docs` `test` `revert`，一行中文说明。

## 原生 UI 的写法

视图函数只跑一次（挂载时），之后靠信号与绑定驱动；状态放 Shell 各 state 簇（`rev` 信号 + `touch()` 发布）、控件草稿用 `*ui.Signal`，编辑器/diff 状态常驻指针、改字段后 `Refresh()`。写信号只能在 handler、`ui.Watch` 的 apply、`win.Update`/`c.Post` 回调里；`if/for/switch` 依赖状态必须进 `ui.Show`/`ui.For`/`ui.Dynamic`（Dynamic 重建整棵子树，别包有状态控件）。多行文本仍只经 `textview.go` 的构造器。细节与验证方法见 monorepo 仓库根的 `.agents/skills/mygo-maintenance/SKILL.md`；MyGo 源码与文档在 `go list -m -f '{{.Dir}}' github.com/egoist/mygo`，迁移模式裁决在仓库历史里（`git log` 的迁移提交链）。

## 文风

文档与注释直陈机制与数字，一句话一事；中文不用破折号 `——`；只写当前状态，不写演进史（历史留给 git 与 `docs/guix-center/DECISIONS.md`）。

文档只增当下事实，不增多余的篇：

- 新内容先找现有文档的对应章节写进去；一个文档能说清就不开第二篇。
- 计划、进度、任务拆解、验证流水不进仓库；未完成事项写不入库的 `PLAN.md`。
- 被取代的章节直接删掉重写，不留「旧方案」「已废弃」段落，历史由 git 与 `docs/guix-center/DECISIONS.md` 承担。
- 删文档前先改掉引用它的链接与代码注释；根 `just docs-check` 通过才算改完。
- 同一事实只写在一处，其他位置用链接指向它。
