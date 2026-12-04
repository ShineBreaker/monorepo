# W11 符号列表与枚举推断 — internal/config

## 背景

系统字段页三个缺口（用户指出）：
1. `(firmware (list linux-firmware))` 是符号列表，目前被推断成普通 string（裸原文 `(list linux-firmware)` 进输入框，编辑即破坏语义）。
2. `(kernel linux)` 是符号，应识别为 enum（选项由界面从频道索引动态给，模型只需把类型判为 enum）。
3. `string-list` 的替换渲染已支持，但 `kernel-arguments` 常见写法 `(append %default-kernel-arguments (list "a"))` 会整体替换丢失 append 语义，需要识别并 fail-closed。

分支：`ShineBreaker/w11-symbol-list`。完成后**务必 git commit**（前两个 worker 都忘了提交，协调者代劳了）。不碰 UI、app、main.go。

## 范围

### 1. `symbol-list` 值类型

`api.go` 的 `ValueType` 新增 `SymbolList ValueType = "symbol-list"`（此项已授权改 api.go）。推断规则：`(list a b c)` 或 `'(a b c)`，元素全是 Symbol 时判定为 symbol-list；`valueText` 与 `splitStringList` 同款按行 join/split；`renderFieldValue` 渲染为 `(list a b c)`（不引号）。

注意混有非 Symbol 的（字符串、数字）不算 symbol-list，回退 string-list 或 string 按现有逻辑。

### 2. kernel 的枚举推断

`inferFields` 对 `kernel`、`firmware` 之外的系统字段不变；`kernel` 字段值是 Symbol 时把 Type 判为 `Enum`（Options 留空，由界面层动态填）。firmware 字段按第 1 项自然成为 symbol-list。检查 `SetField`/`renderFieldValue` 对 enum + Symbol node 的路径已正确（应该已有，验证并补测试）。

### 3. append 形状的 fail-closed

`kernel-arguments`（与一切 string-list/symbol-list 字段）的替换前检查：字段值节点是 `(append …)` 形状（头是 append/cons/cons*）时，`SetField` 返回 `ErrUnsupportedShape` 而不是整体替换。测试。

### 4. 测试

- `(firmware (list linux-firmware some-firmware))` → symbol-list，value 两行，round-trip 编辑渲染 `(list linux-firmware other)`。
- `(kernel linux)` → enum；SetField 合法符号替换 round-trip。
- `(kernel-arguments (append %default-kernel-arguments (list "a")))` → SetField 拒绝 ErrUnsupportedShape。
- 混合列表 `(list "a" b)` 的归类。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式提交>"
```

**最后一条 git commit 是硬性验收项**，报告里附上 `git log --oneline -1` 输出。

## 不做

- 不实现 enum Options 的动态填充（界面层做）。
- 不碰 append 形状的编辑（那是更细的插入语义，后续任务）。
