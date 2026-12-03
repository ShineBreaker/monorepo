# W7 集成打磨 — internal/config + internal/deploy + internal/guixstate 收尾

## 背景

前五个任务（W1/W2/W3/W4/W5）已合并进 main，全部测试通过。协调者已接线 app 层。本任务是验收复核中发现的**集成缺口**收尾，全部在 backend 层（internal/），不碰 UI。

分支：`ShineBreaker/w7-integration`。完成后报告。

## 范围

### 1. 枚举字段的固定选项（internal/config）

config 模型推断字段时，`enum` 类型的 `Options` 目前为空。要求：

- `kernel-arguments` 下 `keyboard-layout` 之外的枚举不适用；本项专指众所周知的固定值字段：
  - `(keyboard-layout …)` 的 layout 不做枚举（太多）；
  - `power-profiles-daemon` 类服务不适用。
  - 真正要做的：`Modify-services` 里 shepherd 的 `%elogind` 之类不做。聚焦一个：**`bootloader` 字段**（`grub-bootloader`、`grub-efi-bootloader`、`extlinux-bootloader` 等，来自 `(gnu bootloader)` 的导出名），以及 **`keyboard-layout` 的 `(keyboard-layout "us" …)` 第一参数从目录装包数据不可知，跳过**。
- 简化裁决：只做 `bootloader` 的 enum 选项（硬编码 6 个常见值 + 注释说明来源），其余保持空。写测试。

### 2. 说明书生成器 `guix-center scaffold`（internal/config + cmd）

SPEC §6.7 要求"说明书生成器"：给一个目录里的模块生成骨架说明书。实现：

- 函数 `config.ScaffoldDescriptors(repo *Repo) ([]Change, error)`：扫描 `ModulesDir` 下的 `.scm` 文件，为每个没有对应说明书的集合生成 `guix-center/modules/<channel>/<category>/module.scm` 骨架：`(title …)` 用 doc 注释第一行，`actions` 空、`status` 空。已存在的不覆盖。
- 不接 CLI 子命令，app 层以后调用。测试：临时仓库骨架 round-trip。

### 3. tmp/ 的 gitignore（internal/app 或 internal/config）

bundle 产物写在 `<repo>/tmp/config.scm`。要求：

- `config.Open` 后如果仓库是 git 仓库且 `.gitignore` 不含 `tmp/`，`app.Open` 自动追加一行 `tmp/`（走 `config.Write` 原子写，一次性的 staged change 直接写入不进入暂存——这是 SPEC 允许的"应用代用户做的唯一自动编辑"吗？**不是**。裁决：不自动改，而是让 `Issues` 里出现一条建议；界面以后显示）。
- 实现：`Model.Issues` 增加一条 `gitignore 建议` issue（File=".gitignore", Message="建议把 tmp/ 加入 .gitignore：bundle 产物写在这里"），当且仅当：是 git 仓库、.gitignore 存在或不存在、且现有内容不含 `^tmp/`。
- 测试。

### 4. 修剪独立步骤（internal/deploy）

W5 报告缺口：`pruneCommand` 无处暴露，"高级"面板需要单步修剪。要求：

- `Plan` 新增方法 `PruneCommand() []string`（或导出函数），返回按 `KeepGenerations` 修剪的 argv；`KeepGenerations=0` 或无世代数据时返回 nil。
- 注意修剪需要世代列表输入；检查 pipeline.go 里 systemCommands 怎么拿世代（d deps）。暴露的形式自行裁决并在报告说明。
- 测试。

### 5. herd 用户服务校验（internal/priv 白名单）

白名单 `herd` 目前只允许 `-s /var/run/shepherd/socket`（系统 shepherd）。Home 世代的用户 shepherd socket 在 `$XDG_RUNTIME_DIR/shepherd/socket`，herd 操作用户服务**不需要 root**（用户自己的 shepherd）。裁决：**不加白名单**，因为用户服务操作走非特权 runner。本项只做一件事：在 `docs/RESEARCH.md` 补一条事实记录这个裁决与理由（用户 shepherd 属于用户，herd 客户端 Unix socket 权限已是访问控制），不改代码。

### 6. Post 动作的 time-machine 包装约定（internal/deploy）

W5 报告：`Plan.Post` 原样执行。裁决：调用方（app 层）负责用 `plan.Timemachine` 包装需要锁定的后置动作。本项：在 `Plan.Post` 的文档注释里写明这个约定（只改注释），并在 `docs/RESEARCH.md` 记录。

### 7. `guix locate` 白名单（internal/priv）

维护页的"更新文件名数据库"是 `guix locate --update`（SPEC §7.4 若有；若无则跳过并在报告说明）。检查白名单是否接受，不接受则按现有形态补充并测试。**先读 SPEC §7 与 whitelist.go 再决定，拿不准在报告里提出不要硬加。**

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/deploy/ ./internal/priv/ -count=1
go test -race ./internal/config/ ./internal/deploy/ -count=1
gofmt -l .
```

全部绿。报告列出每项的"做了/没做+原因"，发现的契约缺口照旧报告不私改 api.go（第 4 项的 Plan 方法新增除外，已授权）。

## 不做

- 不碰 UI、app 层、main.go。
- 不改白名单的 herd 部分。
- 不 push。
