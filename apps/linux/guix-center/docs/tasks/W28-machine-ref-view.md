# W28 machine-ref 字段的透明机器档案视图 — internal/config + GUI

## 背景

机器板块的主机名字段显示原文 `(machine-required 'host-name)` 且看似可编辑（ITERATION.md I-18）——直接编辑会用字面值覆盖机器引用，是逆 G5 方向。机器的编辑应该发生在机器档案一处，传播到全部消费点。这正是 machine-ref 存在的意义，UI 应该把这个语义做透：**machine-ref/machine-required 字段是机器档案键的透明视图**。

分支：`ShineBreaker/w28-machine-ref`。**完成后 git commit 并附 git log**。

## 范围

### T1 machine-ref 字段识别

config 层：扫描字段值时识别 `(machine-ref '<key>)` 与 `(machine-required '<key>)` 两种形式（单符号 key、两形式参数个数固定）。Field 加标记（如 `MachineKey string` 非空即是，api.go 注释更新——本任务允许改 internal/config/api.go）。识别不了的形态（key 不是引号符号、参数个数不对）不算，落回 Opaque 现状。

### T2 值解析与展示

- machines/<id>.scm 的档案 alist 已在模型里（W26）。machine-ref 字段的展示值 = 档案里该键的当前值（字符串去引号显示，布尔/数字/符号按原样，列表/嵌套显示「（N 项列表）」占位）。
- 键在档案里不存在：machine-required 显示「档案缺少必填键」警告样式（issue 级别不用升到 Issues，字段行内提示即可）；machine-ref 显示默认值或「未设置」。
- 字段行标注「机器档案」徽标或链接样式（locales 加键），点击跳机器板块（/section/machines）。

### T3 编辑重定向

- 编辑 machine-ref 字段 = 编辑档案里该键的值：复用 W26 的 alist 值编辑（类型保持：字符串写回字符串、布尔 #t/#f、符号裸写）。Staging 的 change 落在 machines/<id>.scm 文件上（不是字段所在文件），diff 视图里要看得出。
- 档案里不存在该键时禁止编辑（提示先补键，不自动加键——结构性变更走源码）。
- machine-ref 带 default 参数的（`(machine-ref 'x default)`）：编辑仍写档案；default 在 UI 显示为「未设置时的默认值」只读信息。

### T4 嵌在复合值里的 machine-ref

`(string-append "resume=" %swap-uuid)` 这类：%swap-uuid 是 define 不是 machine-ref，G5 仓库侧会把它改成 machine-required——本任务只处理**字段值整体**是 machine-ref 调用的情形，复合值内的不拆（保持 Opaque 只读现状）。kernel-arguments 集合里 `(machine-required 'kernel-hardware-arguments)` 作为 append 的一个参数：它展开成列表项的一部分——这个呈现语义复杂，本任务**不做**，记在报告里。

### T5 测试

testdata：machines/redmi.scm 档案 + 两个字段（host-name 用 machine-required、guix-http-proxy 用 machine-ref）。断言：识别、解析展示、编辑落档案文件、类型保持、缺键拒绝。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ ./internal/app/ ./internal/gui/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l . && go tool mygo vet .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- 档案加键/删键 UI。
- kernel-arguments 复合 append 里的机器查询呈现。
- G5 仓库侧搬家（另一个任务）。
