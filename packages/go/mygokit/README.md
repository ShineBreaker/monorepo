# mygokit

共享 Go/mygo UI 组件库：从 `guix-center` 的 UI 层抽离，供多个 Go 原生应用共用。

内容：

- `theme.go` — MD3 `Palette` 角色表、亮/暗基线、`ThemeManager`、主题信号与角色访问器
- `tokens.go` — 间距 / 字号 / 圆角 / 描边 / 阴影 / Z 轴 token 与 `textStyle*` 文本样式
- `motion.go` — 动效词表与 `ui.Transition` 实例
- `widgets.go` — 按钮、输入、选择器、对话框、横幅、卡片等通用组件
- `icons.go` — Lucide 图标集（`Lucide` 解析器 + `Icon*` 变量）

## 使用

应用侧在 `go.mod` 加本地依赖：

```go
require github.com/shinebreaker/monorepo/packages/go/mygokit v0.0.0

replace github.com/shinebreaker/monorepo/packages/go/mygokit => ../../../packages/go/mygokit
```

`guix-center` 通过 `internal/gui/kit_aliases.go` 把导出标识符映射回原有的小写名称，视图代码不需要改；
`lzsync` 的 `internal/nativeui/theme.go` 把共享角色映射成自己的层级 token。

## 验证

```sh
go build ./...
go vet ./...
```

调用方的门禁（`just ci guix-center` / `just ci lzsync`）会覆盖本包的编译与使用。
