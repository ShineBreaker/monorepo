# W10 服务字段编辑 — internal/config 插入语义

## 背景

用户核心诉求：服务条目展开区显示全部可配置项（schema 来自 channeldb），没配置的字段显示默认值；**编辑一个未配置的字段时，要把字段插入配置记录，记录不存在时先创建记录**。当前 `config.SetField` 只能替换已有节点的值。

分支：`ShineBreaker/w10-service-edit`。完成后报告。不碰 UI、app、main.go。

## 范围

实现并导出（`api.go` 由你增加方法声明与注释，此项已获授权）：

```go
// SetServiceField sets one field of one service entry: when the entry
// already has the field its value is replaced; when the configuration
// record exists but lacks the field the (name value) pair is inserted
// with the record's indentation; when the entry is (service X-type)
// without a record, the record (X-configuration (name value)) is added
// as the entry's last element. value is checked like SetField.
func (m *Model) SetServiceField(collID string, index int, configType, field, value string) ([]Change, error)
```

细节：

1. 定位：集合 `collID` 的第 index 个服务条目（跨分组的全局索引，与 RemoveItem 一致）。条目形状 `(service <type>` 或 `(service <type> (<config-type> …))`。
2. configType 参数是记录类型名（如 `openssh-configuration`），调用方从 channeldb schema 拿；用它校验现有记录的形状，形状不符（不是 list、头不是 configType）返回 `ErrUnsupportedShape`，fail-closed。
3. value 是 Scheme 原文（`#t`、`22`、`"xyz"`、符号）。校验：与现有字段类型一致（参照 SetField 的规则）；schema 类型未知时接受原子与引用。空串拒绝。
4. 插入位置：记录里最后一个 `(field …)` 之后、闭括号之前，用记录内现有字段的缩进（取第一个字段行的缩进；无字段时用条目的缩进+2）。注释行（`;` 与 `#|`）之后不插——插在注释前还是后，取缩进风格一致的位置，自行裁决并写进注释。
5. 创建记录时：`(configType\n    (field value))` 作为 service 条目最后一个元素插入，缩进跟随条目。
6. 原子写语义不变：返回整个文件的 Change，模型不动磁盘。
7. round-trip 必须成立：写完重新 Load，字段能被 inferFields 找到且值正确。

## 顺带修复：同类型服务条目的字段消歧

当前 `inferFields` 的字段 id 是 `<file>#service/<type>/<configtype>/<field>`，同一文件里两个同类型服务条目会串。把 id 与 path 扩展为含条目序号：`<file>#service/<type>[<n>]/<configtype>/<field>`（n 是该类型在文件中的第几次出现，从 0 起；第 0 次省略 `[0]` 保持向后兼容）。`SetServiceField` 的路径生成遵守同一规则。在报告里说明这个 id 变化（UI 协调者需要适配）。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
```

测试覆盖：替换已有字段、插入缺失字段、创建记录、缩进跟随、形状不符拒绝、round-trip、同类型两条目消歧、注释行的位置处理。

## 不做

- 不碰 schema/channeldb（调用方负责匹配字段名与类型）。
- 不做删除字段（还原默认）——那是 W11 候选，报告里可以提。
