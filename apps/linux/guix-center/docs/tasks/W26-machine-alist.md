# W26 机器档案 alist 模型 — internal/config + GUI 机器页

## 背景

真机 machines/redmibook-laptop.scm 的 `(define %machine '(…))` 当前完全不进入 Collections（协调者探针实测）。两个原因叠加：

1. `Pairs()`（internal/sexp/parse.go）只接受 `("key" . "value")` 字符串键值对，机器档案是**符号键** `(id . "…")`、**混合类型值**（字符串/数字/符号/布尔/嵌套列表）。
2. machines/<id>.scm 是 `machines.scm` 经 `(load (string-append (dirname …) "/machines/" %machine-id ".scm"))` 动态加载的——load.go 已有对非字面 load 的处理注释，确认机器档案文件是否真的进了扫描集，没进要补。

S5 方向（docs/design/STRUCTURE.md）：机器档案是纯数据表，是 guix-center「机器」板块的核心编辑对象。本任务做模型与编辑，不做机器维度数据化的仓库改造（G5）。

分支：`ShineBreaker/w26-machine-alist`。**完成后 git commit 并附 git log**。

## 范围

### T1 符号键混合值 alist 的解析

- sexp 层：`Pairs()` 放宽或新增变体——键接受 String 或 Symbol，值接受任意数据节点（String/数字 atom/Symbol/#t/#f/嵌套列表）。Pair 结构需要能承载非字符串值（加 Node 字段或类型枚举，选侵入最小的；api 注释更新）。
- config 层：alistCollection 用新解析；值的呈现分类——
  - 字符串/数字/布尔/符号标量：**可编辑**（编辑时写回同类型：字符串加引号、符号裸写、#t/#f 布尔、数字 atom；类型切换不做，用户改类型走源码编辑）。
  - 嵌套列表/嵌套 alist（kernel-hardware-arguments、tuned-profiles、ppd-ac）：**只读**，文本片段式展示。
- SetPair/SetAlistValue 编辑链路适配新类型。

### T2 机器档案文件进扫描集

- 确认 `(load (string-append …))` 的动态加载是否让 machines/redmibook-laptop.scm 进入模型扫描。没进的话：加载图对 `%machine-id` 求值（它是字面字符串 define，可以常量折叠）后把档案文件加入扫描。常量折叠失败则不猜、不扫。
- 注意档案文件不在 define 扫描的常规路径里时，机器的集合也要出现在 Collections 供机器页渲染。

### T3 GUI 机器页

- 机器板块（已有页面雏形）渲染档案 alist：键名列、值列（标量行内编辑框、嵌套值只读文本+「代码片段」按钮跳源）。
- locales 补键。

### T4 测试

- testdata 复刻红米档案形状（符号键、五类值）；断言解析、编辑回写类型正确（字符串值编辑后仍带引号、布尔仍 #t/#f）、嵌套值只读。
- 真机探针：`GC_REAL_REPO` 下 %machine 集合出现且 pairs 数 == 22。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/app/ ./internal/gui/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l . && go tool mygo vet .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- G5 机器维度数据化（把配置体里的 machine-ref 换成数据消费，是仓库侧任务）。
- 新增/删除机器档案对的 UI（只编辑值，结构变更走源码）。
