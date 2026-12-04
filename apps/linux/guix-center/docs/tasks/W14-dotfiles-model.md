# W14 dotfiles 模型 — internal/dotfiles

## 背景

guix-center 接管 blue 的 dotfiles/stow 部署能力。本任务实现扫描与状态模型，UI 由协调者接。参考资料：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs/docs/scripts/repo/blueprint.md` 的 stow 规则（分组容器、标记文件、%stow-split-pkg），但**以现场实际结构为准**：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs/dotfiles/` 目录。

分支：`ShineBreaker/w14-dotfiles`。**完成后务必 git commit 并在报告附 `git log --oneline -1`**。新建 `internal/dotfiles/`，含 api.go（公开契约带完整注释）。不碰其他包；internal/errs 如需新哨兵可以提但先用现有的。

## 范围

### 1. 扫描

```go
// Scan walks a dotfiles root and reports every stow package with its
// deployment state against home.
func Scan(root, home string) (*State, error)

type State struct {
    Root     string
    Packages []Package
}

type Package struct {
    Name     string   // stow package name (possibly group-prefixed per split rules)
    Group    string   // grouping container or ""
    Path     string   // absolute path of the package dir
    Markers  []string // marker files found (e.g. .stow, stowrc) — 以现场实际为准
    Links    []Link   // every symlink in home that points into this package
    Complete bool     // every file of the package is linked correctly
    Partial  bool     // some but not all linked
    Conflicts []string // home paths that block stow (exist but not our symlinks)
}

type Link struct {
    HomePath string // absolute path in home
    RelTarget string // target as stored in the symlink
    Broken   bool
}
```

- 先读 blueprint.md 规则，再 `find` 现场结构验证，二者冲突以现场为准并在 api.go 注释里写清实际规则。
- 链接状态判定：遍历包内文件清单，对每个应在 $HOME 出现的路径 lstat：是我们的符号链接（指向包内）→ linked；存在但不是我们的链接 → conflict；不存在 → missing。
- 性能：不要遍历整个 $HOME，按包内文件清单推导目标路径。

### 2. stow/unstow 执行

```go
// Stow links pkg into home (runs GNU stow as a subprocess, LC_ALL=C).
// Dry-run first: conflicts abort with the list before touching anything.
func Stow(root string, pkg Package, home string) error
// Unstow removes the links.
func Unstow(root string, pkg Package, home string) error
```

- 用 `stow --dir=<parent> --target=<home> <name>` / `-D`，split-pkg 分组前缀规则按 blueprint。
- 先 `--no --verbose` 干跑解析冲突输出，有冲突返回带清单的错误，不动文件系统。
- stow 不在 PATH → ErrNotFound。

### 3. 测试

testdata 造迷你 dotfiles 仓库 + 迷你 home：手工建符号链接验证 Complete/Partial/Conflicts/Broken 各态；Stow/Unstow 在临时目录端到端（需要系统有 stow；没有则 t.Skip，但 CI 形态要在报告里说明）。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/dotfiles/ -count=1 -v
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- UI、editor、adopt（--adopt 语义后续再议）。
- 与系统配置服务的关联展示。
