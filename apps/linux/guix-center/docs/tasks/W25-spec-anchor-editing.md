# W25 specifications 锚点可编辑化与替换包呈现 — internal/config + GUI

## 背景

S2 包集合收敛后的形状（G3 仓库侧在做）：包集合 = `(specifications->packages '(…))` 规格锚点 + 可选 `(list 变量…)` 替换包锚点，经 append 或单独 define 组合。模型必须跟上：

1. `insertCollectionItem`（internal/config/append.go）目前只认 `list`/`cons*` 锚点，specifications->packages 锚点插入直接报「没有可插入的锚定列表」——「添加包」在收敛后的仓库会全部失败。
2. 替换包变量（`blue-fix`/`steam-fixed` 这类 in-repo define 的 package 值）在界面里现在和规格字符串无差别渲染，用户分不清。

分支：`ShineBreaker/w25-spec-anchor`。**完成后 git commit 并附 git log**。先读 docs/tasks/G3-field-convergence.md 的 T4/T5 节（本卡是它的模型侧执行版）。

## 范围

### T1 specifications->packages / specifications->manifest 锚点可插入

- compoundOf 或插入链路给这两个头标记 editable（注意它们不是「列表」而是 `(specifications->packages '(…))`——插入目标是引号数据列表内部）。
- `appendElement` 到引号列表末尾，条目渲染 `"spec"` 带引号字符串，与现有条目的空白风格一致（观察 testdata 里现有书写风格，跟随它）。
- 多锚点 append 的插入选择：包集合优先插 specifications 锚点；没有规格锚点才落 list 锚点。`validatePackageSpec` 收紧：拒绝空格/控制字符，允许 `name`、`name@version`、`name:output` 组合。
- RemoveItem 对规格锚点内条目的删除已经走节点定位，确认不需改动（写测试验证）。

### T2 替换包变量的区分呈现

- config 层：Packages 集合的 Items 区分两种——规格字符串（sexp.String 或规格形态符号）与包变量引用（非规格形态符号，在 in-repo define 或频道导出里有定义）。给 Item 或 Collection 加一个只读标记位（如 `VarRef bool` 或独立 Items 字段，选侵入最小的），api.go 注释更新。
  - **协调者改 api.go 的纪律**：本任务允许你改 internal/config/api.go（加字段与注释），其他包的 api.go 不动。
- GUI：包网格里变量引用条目渲染「定制包变量」徽标或副标题（locales 加键），详情按钮跳「代码片段」（snippetColl 指向该集合即可，已有机制）；不移除在线目录按钮，移除允许。
- 判定「变量引用」的最简实现：item.Kind == sexp.Symbol 且（不符合规格形态，或本仓库 define 表里有同名 define）。不要因为频道索引缺失而错判——频道索引不可用时按形态判定即可。

### T3 测试

- testdata 复刻双锚点 append 集合：`(append (specifications->packages '("a" "b:doc")) (list my-fix))`。
- 断言：AddPackage 插进规格锚点内部末尾、保序；RemoveItem 对两种条目都准；VarRef 判定三种形态正确。
- 既有 golden 测试全绿。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/app/ ./internal/gui/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
go tool mygo vet .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- 仓库侧的形状收敛（G3 另一个工人做）。
- kernel-arguments 的机器查询层（G5）。
