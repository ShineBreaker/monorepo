# W21 map 循环生成的副本集合识别与编辑 — internal/config

## 背景

真机审计发现：`(define %system-console-services (map (lambda (tty) (service kmscon-service-type (kmscon-configuration (virtual-terminal tty) (font-engine "pango") (font-size 24)))) '("tty2" "tty3" "tty4" "tty5" "tty6")))` 这类 **map 循环生成**的集合在模型里完全不可见（collectionFromValue 只认 list/append/specifications->packages）。同类三处：kmscon tty2-6、`%persist-filesystem`、`%bind-mounts`（file-system 记录的循环生成）。

分支：`ShineBreaker/w21-replica-collections`。**完成后 git commit 并附 `git log --oneline -1`**。授权修改 api.go（新增导出，不改既有语义）。不碰 UI。

## 范围

### 1. 识别

`define` 的值是 `(map (lambda (X) BODY) LIST)` 且 LIST 是字面 list/quote 时，识别为集合：

- `Kind` 按 BODY 推断：`(service …)` → services；`(file-system …)` → file-systems（已有 kind）。
- 集合新增导出字段（api.go 写注释）：

```go
// Replica 描述循环生成集合：Items 是实例名（tty2 等），Template 是
// lambda 的体，Var 是 lambda 的形参。编辑模板字段作用于全部实例；
// 实例清单按普通列表语义增删。非循环生成的集合为零值。
type ReplicaSpec struct {
    Var      string     // lambda 的形参名（tty）
    Template *sexp.Node // lambda 的体（service/file-system 形式）
    List     *sexp.Node // 实例清单节点（编辑落点）
}
```

`Collection.Replica *ReplicaSpec`（nil 表示非循环生成）。

### 2. 模板字段推断

模板 `(service kmscon-service-type (kmscon-configuration …))` 的配置记录字段按现有 service 字段推断逻辑提取，但 Path 用 `replica/<define>/<configtype>/<field>` 区分（避免与真实服务条目混）。`virtual-terminal` 字段是形参引用 `(virtual-terminal tty)`——识别为**循环变量位**，不提取为可编辑字段，但 UI 需要知道哪个字段被循环了：Field 上加 `LoopVar bool`（或单独导出 `ReplicaSpec.LoopField string` 记字段名，二选一，写进 api.go 注释）。

### 3. 编辑

- 模板里非循环字段（font-size/font-engine 等原子值）：`SetReplicaField(collID, configType, field, value)` 走最小替换（复用 SetServiceField 的替换语义但落点是模板）。
- 实例清单：复用现有集合的 ListInsert/ListRemove 语义（清单是 `(quote (…))` 或 `(list …)` 的 symbol-list）。

### 4. 实例名提取

`Items`（或单独的导出方法）给出实例名清单的字符串（`tty2`…`tty6`），UI 显示用。

### 5. 测试

testdata 复刻 kmscon 形状与 bind-mounts 形状：
- 识别为集合、Kind 正确、Replica 非 nil、实例名正确。
- font-size 编辑 round-trip（写后 lambda 体变了）。
- virtual-terminal 不在可编辑字段里，LoopField/LoopVar 正确。
- 实例清单增删 round-trip。
- 非循环 map（lambda 体不是 service/file-system）不识别。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- file-system 记录的通用字段编辑（fstab 编辑器是另一个大主题）。
- UI 渲染（协调者收尾）。
