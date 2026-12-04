# W27 列表形配置解析扩展 + 代码片段可写 — internal/config + GUI

## 背景

用户两条指令（截图 Screenshot-2026-12-04-193719.png 为证）：

1. **「这种实际上里面就是个大 list，这个可以解析的你就需要尽量都支持解析，不能解析也要把代码片段显示出来方便编辑」**——`home-environment-variables-service-type` 的配置是 `(append '(("A" . "x") …) '(("B" . "y") …))` 两个引号 alist 的 append，模型当前完全不认识，服务条目显示「这个服务条目没有填配置」。实测仓库里这个服务有几十个环境变量对。
2. **「你的代码片段框也需要可以读写，而不只是只读」**——snippetDialog（internal/gui/dialogs.go:202）现在是只读 Text。

分支：`ShineBreaker/w27-list-config`。**完成后 git commit 并附 git log**。

## 范围

### T1 服务配置的列表/alist 形状解析

服务配置值不是记录时的分类（在 service config 扫描链路里，找到 simple-service 第三个参数与 `(service type config)` 第二个参数的处理处）：

- 引号字符串对的 alist `'(("K" . "V") …)` → 逐对可编辑（复用 W26 的 Pair 编辑与类型保持纪律：值是字符串写回字符串）。
- `(append '(alist1) '(alist2) …)` 多个引号 alist 的组合 → **拼接起来逐对编辑**：每对定位到它实际所在的引号列表节点，编辑是精确字节替换。重复键检测跨所有分片。
- 引号字符串列表 `'("a" "b")`、多引号列表的 append → 字符串列表编辑（复用现有 strings 集合的编辑语义）。
- 以上形状在服务条目展开里渲染为键值对/字符串行编辑，不再是「没有填配置」。
- 形状不认识时：什么都不猜，落到 T3 的可写代码片段。

注意：service_edit.go 的写回链路已支持记录字段；本任务是给「配置不是记录」的服务类型加一条并行的配对/列表编辑路径。home-environment-variables-service-type 是真机验证样本（ANDROID_HOME、BROWSER、EDITOR 等约 40 对）。

### T2 不解析时的兜底展示

服务条目展开遇到不认识的配置形状时，不显示「没有填配置」，而是显示该配置的原文片段（等宽字体、截断到合理行数）加「编辑片段」按钮跳 T3。

### T3 代码片段对话框可写

- snippetDialog 改为 `ui.TextArea`（mygo 有，api_gen.go:2817）多行编辑，monospace。
- 「应用」按钮：把编辑后的文本**整段替换**原 define（含吸收的文档注释块）的字节区间。写前校验：
  1. 编辑后的文本经 sexp 解析必须是**恰好一个顶层 define**（括号平衡、单一 form、头是 define）——不满足拒绝并提示。
  2. define 的名字必须与原 define 相同——改名走源码，防引用断裂。
  3. sha256 复核与原子写走 app 层现有的 stage/change 链路（看 AddString/SetField 怎么写的，复用同一个变更管道，别自己开旁路）。
- 写后模型重载，界面反映新状态。编辑失败（形状坏了）的错误在对话框里显示，不静默。
- locales 加键（应用/取消/校验失败的提示）。

### T4 测试

- testdata：双 alist append 的环境变量服务（照抄真机形状几对）；引号字符串列表配置的服务；嵌套 gexp 的不可解析配置。
- 断言：配对解析数、跨分片编辑落点正确、重复键拒绝、snippet 替换的三种校验（括号不平衡拒、define 名变了拒、正常替换 round-trip）。
- 真机探针（可选加分）：environment-variables 服务条目展开的可见配对数。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/app/ ./internal/gui/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l . && go tool mygo vet .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- 服务类型的 schema 推导（环境变量这类无记录类型的服务，没有「字段schema」可导，配对编辑就是全部）。
- 新增/删除配对/列表项的 UI（只编辑既有条目的值；增删走 T3 片段编辑，后续迭代再补按钮）。
