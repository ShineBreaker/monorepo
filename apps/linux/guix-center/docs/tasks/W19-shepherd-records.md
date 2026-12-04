# W19 shepherd-service 记录的字段识别与编辑 — internal/config

## 背景

实测发现（`docs/ITERATION.md` 将记录）：`(simple-service 'adhoc-services home-shepherd-service-type (list (shepherd-service (provision '(x)) …)))` 这类 shepherd 服务，配置是**shepherd-service 记录本身**而不是 `-configuration` 记录，现有 ServiceFields 完全不认识，UI 显示误导性的"没有填配置"。同仓库正在推进把 `home-daemon-service` 等化简 define 展开回字面 `(shepherd-service …)`（另一个任务），展开后这种记录形状会大量出现，识别它是主要受益路径。

分支：`ShineBreaker/w19-shepherd-records`。**完成后 git commit 并附 `git log --oneline -1`**。授权修改 api.go（新增导出，不改既有语义）。不碰 UI/main.go。

## 范围

### 1. 记录识别

`simple-service` 条目的扩展数据里出现 `(shepherd-service (field value) …)` 记录时：

- 把它当服务条目的**字段集合**提取：每个 `(field value)` 一个 Field，类型推断复用现有 inferValueType（atom/provision 的 quote list/requirement 的 quote list/布尔/文档字符串）。
- `(start #~(…))`、`(stop #~(…))`、`(modules …)` 里的 gexp/复杂形式标 Opaque 只读（复用 isComputedForm 的口径，注意 `#~(…)` 是 unquote/gexp 节点，检查 sexp 包怎么表示——如果是特殊 Kind 直接 opaque，如果是 list 走 isComputedForm）。
- shepherd-service 是 `define-record-type*` 不是 define-configuration，channeldb 索引里**没有**它的 schema。字段清单硬编码白名单（这是 Guix 核心记录的固定形状）：`provision requirement documentation start stop auto-start? one-shot? respawn? respawn-limit respawn-delay termination-actions modules environment-variables default-environment-variables`——只读多无所谓，编辑语义只覆盖原子值字段。

### 2. 编辑

`SetServiceField` 复用现有插入/替换语义，落到 shepherd-service 记录的字段上。provision/requirement 是 quote list——按 SymbolList 编辑（已有类型）。

### 3. 呈现归属

`Field.Path` 用 `service/<instance>/<configtype>/<field>` 的现有口径，configtype 位置放 `shepherd-service`；多实例按现有 ordinal 规则。

### 4. simple-service 的多记录形状

`(list (shepherd-service …) (shepherd-service …))`（simple-service 一次注册多个 daemon）——每条记录独立成字段组。模型怎么表达由你定（可在 Field.Path 加记录序号段），写进 api.go 注释。

### 5. 测试

testdata 构造：dbus、adhoc-services、cpu-dma-latency 三种真实形状（从 docs/migration/execution-log.md 提到的真实仓库可知形状，自行复刻精简版）：
- provision/requirement/one-shot?/auto-start?/respawn?/documentation 识别为可编辑字段且类型正确。
- start/stop 是 opaque。
- SetField 写入 round-trip。
- 多记录形状序号正确。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- system shepherd（shepherd-root-service-type）的额外语义——识别逻辑相同，不特殊处理。
- UI 渲染改动（协调者收尾）。
