# W9 本地频道索引 — internal/channeldb

## 背景

用户裁决：不做在线目录的搜索缓存，**本地已有每个频道的 git checkout**（`~/.cache/guix/checkouts/<hash>/`），从它们直接建立索引用于快速搜索与读取。在线目录（toys.whereis.social）只保留"发现新频道"用途。

分支：`ShineBreaker/w9-channeldb`。完成后报告。不碰 UI、app、main.go、现有包的 api.go（如发现契约缺口在报告里提出）。

## 范围

### 1. checkout 发现与频道匹配

- 扫 `~/.cache/guix/checkouts/*/`：每个目录是 git checkout；用 `git config --get remote.origin.url` 读 URL，`git rev-parse HEAD` 读提交，`git log -1 --format=%ct` 读时间。git 调用用 `LC_ALL=C`，超时 5 秒。
- 结构 `Checkout{Dir, URL, Commit, Time}`。
- 匹配：给一组频道（name,url），按 URL 归一化（去 `.git` 后缀、去 trailing slash、http/https 视为不同）配对。匹配不上的 checkout 与匹配不上 checkout 的频道都要报告出来，不静默。

### 2. 索引构建

对每个 checkout 扫 `.scm` 文件提取：

**包**（`gnu/packages/*.scm` 及频道自己的模块目录）：
- `(define-public (<name> <version>)` 或 `(define-public <name>` 后跟 `(package` 形状：name、version（若在定义头）、`(synopsis …)`、`(description …)`（Texinfo 原文，不去标记，调用方用 catalog.StripTexinfo）、所在模块名（由文件路径推导：`gnu/packages/games.scm` → `gnu packages games`）。
- 用内部 sexp 包解析文件顶层表单，不要正则扫字节。文件损坏跳过并计数。
- 性能要求：guix master 全量（约 3 万包）构建索引 < 20 秒，增量（mtime 未变跳过文件）< 2 秒。测试里用 time 断言宽松上限（CI 性能波动，给 3 倍余量）。

**服务**（`gnu/services/*.scm`、`gnu/home/services/*.scm` 及频道模块）：
- `(define-public <name>-configuration` 的 `(define-record-type* …)` 形状：提取字段列表（字段名、是否有默认值、默认值文本）。注意 `define-configuration` 宏（新写法）也要识别：字段是 `(field-name (type default) "doc")` 或 `(field-name type "doc")` 形状，尽力而为，形状不符跳过该记录并计数。
- 服务类型推断：`<name>-configuration` ↔ `<name>-service-type`（与 catalog.ConfigurationType 同样约定）。

### 3. 索引存储与查询

- 存 `~/.cache/guix-center/index/` 下，每频道一个文件 `<sanitized-url>-<commit12>.json`。提交变了用新文件，旧的清掉（同频道保留最新 1 份）。
- 格式：JSON，含 commit、构建时间、包数组、服务数组、跳过计数。
- API（internal/channeldb/api.go 先写契约注释）：

```go
type Package struct{ Name, Version, Synopsis, Description, Module, Channel string }
type ServiceField struct{ Name, Default, Type string; HasDefault bool }
type Service struct{ Name, ConfigType, Module, Channel string; Fields []ServiceField }
type Index struct{ /* per-channel data */ }
func Discover() ([]Checkout, error)
func Build(ctx, checkout Checkout, cacheDir string) (*Index, error) // 缓存命中直接读
func Search(idx []*Index, query string, kind string, limit int) []Package|… // 大小写不敏感子串 + 名称前缀优先
func LookupService(idx []*Index, name string) (*Service, bool)
```

- 搜索排序：名称完全相等 > 名称前缀 > 名称子串 > synopsis 子串。分页由调用方切。

### 4. 测试

- testdata 里造一个迷你频道（2 个包文件、1 个服务文件，含 define-record-type* 与 define-configuration 两种形状）。
- 覆盖：checkout 发现（假目录 + 假 git 输出）、索引构建、缓存命中（第二次构建快且结果一致）、提交变化换缓存文件、搜索排序、服务字段提取。
- CGO_ENABLED=0、-race、gofmt、vet、mygo vet 全绿。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/channeldb/ -count=1 -v
go test -race ./internal/channeldb/ -count=1
```

另外跑一遍真实 guix checkout（`~/.cache/guix/checkouts/` 里 AUTHORS+bootstrap 那个是 guix master）的构建，报告：索引包数、服务数、构建耗时、索引文件大小、对 "ripgrep" 的搜索结果前三条。把输出放进报告。

## 不做

- 不改 catalog 包（在线目录客户端保留）。
- 不接 UI 与 app（协调者做）。
- 不解析非 `(define-public` 的形式（define*、define-syntax 生成的包尽力跳过）。
