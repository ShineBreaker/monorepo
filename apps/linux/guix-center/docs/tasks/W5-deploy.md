# 任务卡 W5 — `internal/deploy`：管线、两代 diff、待应用、Git

## 目标

实现 `internal/deploy/api.go` 的全部契约：部署页的引擎。管线把配置变成新一代（检查 → 预演 → 构建 → 应用 Home → 重建系统），两代 diff 与待应用 diff 是纯文本 diff，Git 操作保存配置的版本。命令通过 `Runner` 接口执行（`app` 层会提供基于 `internal/exec` 与 `internal/priv` 的实现；这两个包正在由另一位同事实现，你只依赖 `deploy/api.go` 里的 `Runner` 接口与 `exec`/`priv` 的 `api.go` 契约写一个适配器，测试用假 Runner）。

## 先读

1. `AGENTS.md`、`CONTEXT.md` 的"部署"一节。
2. `docs/SPEC.md` §7（部署页：当前、待应用、应用、历史、频道）、§10（安全不变量：不自动应用、特权经助手）、§12（数据源速查）、§13（并发模型）。
3. `internal/deploy/api.go`、`internal/exec/api.go`、`internal/priv/api.go`、`internal/priv/whitelist.go`（你构造的 `guix system …` 命令必须能通过白名单校验：程序为绝对路径、锁文件与配置文件为绝对路径、flag 只用白名单内的）。
4. `internal/guixstate/api.go`（已实现：`GuixPath`、`Generations`、`SystemConfig`/`HomeConfig` 路径）。
5. `docs/RESEARCH.md` §3.2（`blue` 管线做了什么：`--no-kexec`、`--allow-downgrades --fallback`、世代修剪放最前、`locate --update` 后置）、§5（打包等价性）。

## 范围

- `Plan.Timemachine`、`Plan.Command`：有锁时 `guix time-machine -C LOCK -- …`。`Check` 返回 nil；`DryRun` 为 `system build --dry-run`；`Build` 为 `system build`；`Home` 为 `home reconfigure`（仓库有独立 Home 入口时）；`System` 为修剪（`system delete-generations` 超出 `KeepGenerations` 的部分，仅当 >0 且超出）→ `system reconfigure ENTRY SystemFlags…` → `Post`。
- `Pipeline`：按顺序执行，首个失败即停；每步结束通过 `done` 回调；`check` 用调用方给的函数（模型层的解析与括号检查）。
- `Diff`/`DiffFiles`：行级 unified diff（自带 Myers 或 LCS 实现，n 行上下文，输出 `-`/`+`/` 空格前缀与 `@@` 块头），不依赖外部 `diff`。
- `PendingOf`：打包文件与当前代 `configuration.scm` 的 diff（空路径表示全部待应用）。
- `Git`：`status --porcelain=v2 --branch`、`diff`/`diff --cached`、`add`/`restore --staged`、`commit -m`（信息经 stdin，避免转义问题；`-q`）、`log --format=%H%x00%at%x00%s -n`、`show`、`restore`（丢弃）；`Head`。全部在 `Dir` 下运行，`LC_ALL=C`。
- `Summary`。
- 适配器 `runner.go`：`NewRunner(exec *exec.Runner, priv *priv.Client)` 返回 `Runner`；`Run` 走 `exec.Runner.Start` 并把行写入 `out`；`RunPrivileged` 构造 `priv.Request`（先 `Validate`）并调用 `priv.Client.Run`。exec/priv 现为桩，适配器只需类型正确、可编译，并有基于假 Runner 的测试。

## 约束

- 只用标准库 + 本仓库包；无 cgo；不改其它包与 `api.go`（问题写回报）。
- 表驱动测试；diff 用 golden；Git 用 `t.TempDir()` 里 `git init` 的临时仓库；无 wall-clock 等待。
- 不在测试里运行 guix。

## 验收

1. `go test ./internal/deploy/`、`CGO_ENABLED=0`、`-race`、vet、gofmt 全绿。
2. `Plan.Command` 对每一步生成的 argv 通过 `priv.Request.Validate()`（用本机真实 guix 路径与临时锁文件，测试里设置 `priv.SetStoreRoot` 之类的测试钩子若不存在则用 `os.Executable` 可解析到的 store 路径；不可行时在回报说明）。
3. `Diff` golden 覆盖：空对非空、块头行号、多块、末行无换行；`PendingOf` 的 Same 判定正确。
4. `Pipeline` 用假 Runner 验证顺序、首败即停、`done` 回调次数、ctx 取消返回 `ErrCancelled`。
5. Git 临时仓库覆盖全部 9 个操作与 `Head` 无提交时的空串。

## 交付物

代码、测试、`testdata/`、验收证据；约定式提交到分支，不 push。
