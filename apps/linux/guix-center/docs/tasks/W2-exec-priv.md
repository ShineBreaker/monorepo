# 任务卡 W2 — `internal/exec` 作业运行器 + `internal/priv` 客户端 + 助手收尾

## 目标

实现 `internal/exec/api.go` 与 `internal/priv/api.go` 的全部契约，让"运行一条命令并把输出流到界面"和"经 polkit 或密码框兜底以 root 运行白名单命令"两条链路可用。白名单与助手 `cmd/guix-center-helper` 已有，你负责客户端与运行器。

## 先读

1. `AGENTS.md`、`CONTEXT.md` 的"部署"与"特权"两节。
2. `docs/SPEC.md` §7.3（应用）、§9（polkit 为主、密码框兜底）、§10（安全不变量）、§12（并发模型）。
3. `internal/exec/api.go`、`internal/priv/api.go`、`internal/priv/whitelist.go`（已实现并有测试）。
4. `docs/RESEARCH.md` §4（polkit 在本机的事实）。
5. MyGo 的线程规则：`.agents/skills/mygo-maintenance/SKILL.md`（作业回调在 goroutine 触发，`app` 层会转成 `Window.Update`；你这一层不碰 mygo）。

## 范围

- `internal/exec`：`Runner.Start/Run/History`；子进程在 `Dir` 启动、环境为最小集合 + `Env`、`LC_ALL=C`；`setpgid` 建进程组，`Cancel` 先 `SIGINT` 整组，10 秒后 `SIGTERM`；行按 `\n` 切分（最后一段无换行也要发出）；`Lines` 通道有界（256），无人读时丢最旧的并计数，日志文件（`~/.cache/guix-center/jobs/<id>.log`）保留全部；`Result.Tail` 保存最后 50 行；`ErrCancelled` 的判定。
- `internal/priv`：`Helper()`（`os.Executable()` 同目录的 `guix-center-helper`，解析符号链接）；`Client.Run`：先 `req.Validate()`；把请求写到 `$XDG_RUNTIME_DIR/guix-center/<随机>.json`（0600）；`Mode Auto/Polkit` 走 `pkexec <helper> run <file>`，捕获 stderr；`polkitUnusable(stderr)` 为真且允许兜底时调用 `Ask`，然后 `sudo -S -p '' -- <helper> run <file>`，密码写 stdin 第一行后关闭 stdin；用户取消 polkit 对话框（stderr 含 "Not authorized"/"dismissed"）返回 `ErrElevationDenied` 不兜底；三次密码错误返回 `ErrElevationDenied`。输出透传到 `out`。删除临时请求文件。
- `cmd/guix-center-helper`：已有；补齐 `ParseRequest` 后对 `PKEXEC_UID`/`SUDO_UID` 与请求文件属主一致性检查（可选但推荐），以及一个 `--version`。

## 约束

- 只用标准库；无 cgo；不改其它包；不改两个 `api.go`（问题写回报）。
- 不在测试里真的 `pkexec`/`sudo`：用假程序脚本（`testdata/fake-pkexec.sh` 之类）测分支；真实链路由协调者人工验证。
- 表驱动测试，无 wall-clock 等待（用 `Context` 与通道同步）。

## 验收

1. `go test ./internal/exec/ ./internal/priv/ ./cmd/...` 全绿；`CGO_ENABLED=0` 同样；vet、gofmt。
2. `exec`：用 `sh -c` 脚本验证流式（1000 行快速输出不丢日志、界面通道有界）、取消（`sleep 30` 的进程组被结束，`Result.Err` 为 `ErrCancelled`）、非零退出码、stderr 分流。
3. `priv`：用假 `pkexec`（返回 "No authentication agent found"）验证切到密码框路径并用假 `sudo` 验证密码经 stdin 传入；假 `pkexec` 返回 "Not authorized" 时不兜底；白名单拒绝在调用任何程序之前发生。
4. 助手：对一个合法请求（`guix gc --free-space`，guix 路径由 `guixstate` 之外的方式取得即可，如 `exec.LookPath` 解析后的绝对路径）在非 root 下直接运行助手，输出与退出码透传；对 `-e` 请求拒绝并以 126 退出。

## 交付物

代码、测试、`testdata/`、验收证据；约定式提交到分支，不 push；回报里写明"真实 pkexec/sudo 链路待协调者人工验证"。
