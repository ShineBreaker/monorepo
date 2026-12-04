# W17 跨文件符号解析与服务/包集合识别 — internal/config

## 背景

实测真机配置（`docs/ITERATION.md` I-01）：`(services (append %system-console-services %system-base-daemons …))` 的服务块是**符号引用**，实体在其他模块文件的 define 里；现在的 `collectionFromAppend` 遇到全是符号锚点的 append 直接放弃（editable==0）。home packages 是 `(append (specifications->packages '(…)) …)` 混合形状，也只识别出 3 个条目。file-systems 误识别为 packages（I-02）。

真机测试fixture：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm`（2172 行，**只读**）；W16 正在把它拆成模块布局，两种形态都要支持。测试用 testdata 复刻形状，不依赖真机仓库。

分支：`ShineBreaker/w17-symbol-resolution`。**完成后 git commit 并附 `git log --oneline -1`**。授权修改 api.go（新增导出字段/函数，不改既有签名语义）。不碰 UI/app/main.go。

## 范围

### 1. 符号解析基础设施

模型加载时建立「符号 → define 值节点」的文件级索引（同一仓库 LoadOrder 内全部文件）。解析规则：

- `%x` 在文件 F 引用时，先在 F 内找 define，再找所有 LoadOrder 文件的顶层 define（Guile 的 load 语义是同一环境顺序求值，后定义覆盖先定义——取**最后一个**定义）。
- `use-modules` 引入的外部符号不解析（不是我们仓库的内容）。
- 循环引用（%a 引用 %a）中断于首次重复，不算错误。

```go
// Resolve looks up a symbol's defining value node across the repository.
// 返回 nil 表示本仓库内无定义（外部符号或未定义）。
func (m *Model) Resolve(file, symbol string) *sexp.Node
```

### 2. 集合识别扩展

`collectionFromAppend`（与 environment 级 services/packages 字段的集合识别）改为：

- append 的符号参数经 Resolve 解析到 define 值节点后**递归**按同样规则识别（深度限制 8 防循环）。
- `(specifications->packages '(…))` 作为 append 的直接参数时下降展开其 spec 字符串条目。
- 解析不到的符号锚点记为只读部分（已有机制），不再导致 editable==0 整体放弃——只要有一个可解析/字面锚点就识别。
- `(map (lambda …) …)`、`(simple-service …)` 直接出现在 append 参数里时：map 整块为只读锚点；simple-service 视为服务条目（可删，编辑语义同 service）。

### 3. 环境级集合的归属与呈现

`(services …)`/`(packages …)` 字段识别出的环境级集合与模块文件里的 define 集合会重复（同一批条目两处出现）。处理：

- 环境级集合保留为**视图入口**（layer 归属正确：%system→system，%home→home）。
- 模块文件中被环境级集合经符号引用包含的 define 集合，标记 `Collection.Inline`（新导出字段）= true；UI 以此去重（本任务的测试只需断言标记正确，UI 侧协调者处理）。
- `Collection` 增加 `Layer` 的正确推断：被 %system 引用的模块集合标 system，被 %home 引用的标 home（经引用链传递一层）。

### 4. file-systems 防误识别（I-02）

`(file-system (device …) …)` 记录列表不再归为 packages：为它们新增 `Kind = "file-systems"`（只读，v1 无编辑），或至少识别为"非集合"（返回 false）而不是错标。选一个实现并在 api.go 注释里写清语义。

### 5. 测试

testdata 复刻真机形状：

```
modules/system/base-services.scm: (define %system-console-services (list (service a) (service b)))
config.scm: (services (append %system-console-services %base-services))
```

- 符号解析跨文件命中。
- 环境级集合条目数正确（含解析展开的）。
- Inline 标记正确。
- `(append (specifications->packages '("a" "b")) (list "c"))` 识别为 packages 且条目 3 个。
- file-systems 列表不标成 packages。
- 真机形状冒烟（用 tmp/config.scm 的节选复刻进 testdata）：services append 多块的条目数。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- 符号引用的**编辑**（向 %system-console-services 添加服务依然落进其 define 文件，已有逻辑不变；本任务只解决识别与归属）。
- `(map (lambda …))` 内部的结构化编辑。
