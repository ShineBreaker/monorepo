# 任务卡 W1 — `internal/sexp`：位置保留的 Scheme 读取器与最小编辑

## 目标

实现 `internal/sexp/api.go` 声明的全部契约（签名已定稿，不要改 `api.go`；不够用在回报里提出）。这是整个工具的地基：所有对配置文件的读写都经过它。

## 先读

1. `AGENTS.md`（硬约束、命令、文风）。
2. `CONTEXT.md` 的"配置"与"工具如何理解配置"两节。
3. `docs/SPEC.md` §3（布局约定）、§4（形状推断）、§11（结构化编辑规则）。
4. `internal/sexp/api.go` 全文，按注释理解每个函数的精确语义。
5. `docs/RESEARCH.md` §3.2 关于 `blue check` 括号平衡的描述（`Balance` 要与之等价：跳过字符串与 `;` 注释，`(`/`[` 同类配对）。

## 范围

- 新建 `internal/sexp/parse.go`（读取器）、`edit.go`（编辑原语）、`balance.go`、`testdata/`。
- 读取器必须保留 trivia（注释、空白）为 `Comment`/`Whitespace` 节点，所有节点的 `Start`/`End` 精确覆盖源字节，根节点覆盖全文。
- 支持的读宏与字面量见 `api.go` 包注释；`#~(…)`、`#$(…)`、`#$@(…)`、`$#(…)` 作为 `Quote` 节点，`Prefix` 记前缀；向量 `#(…)` 与字节向量 `#vu8(…)` 作为 `List`，`Prefix` 记 `#`/`#vu8`；`#;` 跳过一个后续 datum；`#| |#` 可嵌套。
- 字符串转义：`\"` `\\` `\n` `\t` `\r` `\a` `\b` `\0` `\xHH`；`Value()` 解析，`QuoteString()` 只转义 `"` 与 `\`。
- `AppendItem`/`RemoveItem`/`ReplaceItem`/`SetString`/`CommentOut`/`Uncomment` 只做字节区间替换，结果重新 `Parse` 必须成功且语义等价。

## 约束

- 只用标准库；无 cgo；不改其它包；不改 `api.go`。
- 表驱动测试；样本放 `testdata/`；不写 wall-clock 等待。
- 注释与文档中文、直陈机制、不用破折号 `——`。

## 验收（回报里附命令与输出）

1. `go test ./internal/sexp/` 全绿，`go vet`、`gofmt -l` 空，`CGO_ENABLED=0 go test ./internal/sexp/` 全绿。
2. `testdata/tangled-config.scm`（2173 行真实配置）解析成功；`Defines()` 含 `%home`、`%system`、`%mapped-devices-config`；`Define("%system")` 的字节区间重新切片等于源文本对应段落。
3. 对 `testdata/tangled-config.scm` 中 `(specifications->packages '(...))` 形状的每个列表，`Strings()` 成功；对任一 `(service …)` 条目 `CommentOut` 后再 `Uncomment`，字节完全复原。
4. `AppendItem` 在多行列表里换行缩进与上一项一致，在单行列表里只加一个空格；`RemoveItem` 带走随后的注释；两者都有 golden 测试。
5. `Balance` 对 `testdata/balance-*.scm` 的每个样本给出正确行号；对 `tangled-config.scm` 返回空。
6. 一个 `FuzzParse` 保证不 panic（`go test -fuzz` 不在 CI 跑，但 `FuzzParse` 种子用例要跑）。

## 交付物

代码、测试、`testdata/`、本卡片勾选的验收证据。在分支上以约定式提交（`feat(sexp): …`、`test(sexp): …`）提交，不 push。回报：做了什么、验收证据、发现的 `api.go` 问题与建议。
