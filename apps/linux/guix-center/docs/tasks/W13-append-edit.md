# W13 append 锚定插入/删除 — internal/config

## 背景

真机配置的 services/packages/kernel-arguments 全是 `(append …)` 形态。W11 已把 append 复合值的整体替换 fail-closed。现在需要正确的编辑语义：**条目级插入与删除**，插进目标列表节点内部，不碰 append 的其他部分。

分支：`ShineBreaker/w13-append-edit`。**完成后务必 git commit 并在报告附 `git log --oneline -1`**。不碰 UI/app/main.go，不碰 api.go 以外的公开签名；可以新增导出函数（此项授权改 api.go）。

## 范围

### 1. 模型识别：append 形状的字段值

`Field` 增加导出信息（新字段，不动已有字段语义）：当字段值节点是 `(append A B …)` 形状时，`Field.Append` 为 true 且模型记住各列表子节点位置。`(append (list ...) %default-x)` 的每个 `(list …)` 子节点是一个「锚定列表」；`%default-x` 这类符号引用是只读部分。

检测规则：头是 append/cons/cons* 的 List。cons/cons* 单参数前置也认（`(cons* a b rest)` 的逐项元素也是可删的）。getElem 按现有 helper 递归下降一个 Quote 层。

### 2. ListInsert / ListRemove

```go
// ListInsert inserts item (a Scheme form in source text, e.g. "\"quiet\"" or
// "(service x …)") into the listNode-th anchored list of the field whose value
// is an append/compound form. listNode 0 is the first plain (list …) child in
// document order. The edit goes before the closing paren, following the
// indentation of existing items; a one-line (list "a") grows as (list "a" "b").
// ListInsert(collOrFieldID …) — 签名按既有 SetField/SetServiceField 的风格设计。
func (m *Model) ListInsert(fieldID string, anchor int, item string) ([]Change, error)

// ListRemove removes the item-th element of the anchor-th anchored list.
// Removing the last item leaves (list). Removing an element of a cons* chain
// rewrites just that element's bytes.
func (m *Model) ListRemove(fieldID string, anchor int, item int) ([]Change, error)
```

- 最小字节编辑、sha256 复核、写后重解析验证 round-trip（新值能按路径读回）。
- anchor 越界/目标不是纯 `(list …)`（比如又是 append 嵌套或符号引用）→ ErrUnsupportedShape。
- item 文本做括号平衡校验，不平衡 → ErrValidation。
- 同样支持 Collection 层：packages/services 集合本身是 append 形状时，既有 AddItem/RemoveItem 走锚定插入而不是失败。检查现有行为，若已支持则只补测试。

### 3. 测试（表驱动 + testdata）

testdata 放一个真实形状的片段：

```scheme
(kernel-arguments
 (append (list (string-append "resume=" %swap-uuid))
         (list "quiet" "loglevel=0")
         %default-kernel-arguments))
```

- 向第二个 list 插入 "nowatchdog" → 结果 `(list "quiet" "loglevel=0" "nowatchdog")`，缩进跟随（多行则每行对齐）。
- 从第二个 list 删除 "quiet"。
- 向含 `(string-append …)` 计算元素的 list 插入字符串 → 允许（元素可以是任意形式）。
- anchor 指向 %default-kernel-arguments（符号）→ ErrUnsupportedShape。
- 单行 `(list "a")` 插入变 `(list "a" "b")`。
- services 集合 `(append (list (service a …)) %base-services)` 的 AddItem 落进第一个 list。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/sexp/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- `(map (lambda …) …)` 生成器内部的编辑。
- 跨文件的 append（同一字段引用别文件定义的列表）编辑——只读。
