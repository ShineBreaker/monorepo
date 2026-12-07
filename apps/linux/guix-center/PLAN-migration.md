# MyGo 1.0 迁移手册（不入库，迁移完成后删除）

本文件是 guix-center 从 MyGo 0.11.1 迁移到 1.0.0-beta.4 的工作契约。所有迁移工作（含 Orca worker）必须遵守本手册的模式裁决；手册与 mygo 源码冲突时以源码为准并更新手册。

## 权威资料（本地路径）

- 迁移指南：`/home/brokenshine/.cache/go/mod/github.com/egoist/mygo@v1.0.0-beta.4/docs/ui/migration.md`（1425 行，先通读）
- 范式样本：`…/examples/notes/main.go`（信号架构）、`…/examples/code-editor/main.go`（editor/DiffState 接线、Effect 模式）
- API 源码：`…/ui/`、`…/style/`，签名不确定时直接读

## 引擎语义（一句话版）

视图 `func()` **只跑一次**（挂载时）；之后只有绑定了变化信号的属性重算、重排、重绘。`if`/`for`/`switch` 读状态的代码必须用 `ui.Show`/`ui.For`/`ui.Dynamic` 包起来，否则永远停在挂载那一刻。

## 项目级模式裁决（必须遵守）

### P1 状态信号化

| 原形态 | 迁移形态 |
|---|---|
| 输入草稿 `s.xxx string`（TextInput/Select/Switch 绑定） | `*ui.Signal[string]`/`[bool]`，shell 构造时创建，存 Shell 字段 |
| 对话框开关 `xxxOpen bool` | `*ui.Signal[bool]` |
| 页面数据状态（entries、texts、err、loading 等成簇字段） | 保留结构体字段，加 `rev *ui.Signal[int]` 与 `touch()` 方法（`rev.Update(func(n int) int { return n + 1 })`）；**每个改字段的地方必须紧跟 touch()** |
| 派生只读值（过滤后的列表、计数） | `ui.NewMemo`/`ui.NewMemoFunc`，组件内创建 |
| `editor.State`/`editor.DiffState` 指针 | 保持普通指针存状态结构体；字段改完调 `st.Refresh()`/`d.Refresh()`；`editor.View(st)` 挂载一次即可 |

**写入纪律**：信号写只能发生在 handler（OnClick/OnSubmit/OnChange）、`win.Update`/`c.Post` 回调、`ui.Watch` 的 apply 里。视图体、Effect 计算、binding 里写信号会被 `Tester.OwnedWrites` 抓。后台 goroutine 完成后用 `c.Post(func(){ sig.Set(v) })`（先 `c := ui.Current()` 捕获再启动 goroutine）。

### P2 控制流替换

```go
// if 状态分支 → ui.Show（两分支都有时第三参为 else）
ui.Show(func() bool { return st.rev.Get() >= 0 && len(st.entries) == 0 }, func() {
    ui.Text("空")
}, func() {
    ui.Text("有内容")
})

// 循环 → ui.For（需要稳定 key）；小列表也可在 Dynamic 里直接 for
ui.For(itemsSig, func(it Item) string { return it.ID }, func(it Item) {
    ui.Text(it.Name)
})

// 复杂分支 → ui.Dynamic；函数内第一行先读 rev（或相关信号）建立依赖
ui.Dynamic(func() {
    _ = st.rev.Get()
    if st.err != nil {
        ui.Text(st.err.Error())
        return
    }
    for _, e := range st.entries { … }
})
```

**注意**：`ui.Dynamic` 内读到的每个信号变化都会重挂整棵子树——编辑器、滚动位置、输入焦点会丢。因此 Dynamic 边界要包在**不含有状态控件**的层级；列表行内部件若各自有状态，用 `ui.For`（key 稳定的行不重建）而不是 Dynamic。

### P3 事件处理

```go
// .Clicked() → .OnClick；注意 handler 在构造后跑，不能在同一视图帧里读
// 刚改的状态——本来就不能，所以直接翻译。
ui.Button("x").OnClick(func() { … })

// .Changed() → .OnChange(fn)（用户操作后跑）；跟随程序写入用 ui.Watch/Effect
// .Submitted() → .OnSubmit(fn)
// TextInput/Select/Switch/Checkbox 第一参从 &field 变成 *ui.Signal
```

### P4 样式与主题色

```go
// 主题内置角色（ui.Theme 20 色）：用 style.Palette token，随主题自动变
s.TextColor(style.Palette.TextMuted)
s.Background(style.Palette.Surface)

// 自定义 MD3 角色（paletteOf() 的色）：用包级角色函数，禁止在视图里捕获具体色
s.Background(palSurfaceContainer)     // 对：随主题切换重算
p := paletteOf(); s.Background(p.SurfaceContainer)  // 错：挂载时冻住
```

角色函数清单在 `theme.go`：`palSurface`、`palSurfaceContainer`、`palSurfaceContainerLow`、`palSurfaceContainerLowest`、`palSurfaceContainerHigh`、`palSurfaceContainerHighest`、`palOutline`、`palOutlineVariant`、`palPrimary`、`palOnPrimary`、`palPrimaryContainer`、`palOnPrimaryContainer`、`palSecondary`、`palOnSecondary`、`palSecondaryContainer`、`palOnSecondaryContainer`、`palTertiary`、`palTertiaryContainer`、`palError`、`palOnError`、`palErrorContainer`、`palOnErrorContainer`、`palOnSurface`、`palOnSurfaceVariant`、`palScrim`。

需要一个以上角色的复杂样式用 `s.Dynamic(func() s.Attr { p := paletteOf(); … })`（paletteOf() 内部读 rev 信号，自动跟踪）。**禁止**对 Palette 色用 `.Mix/.Over`（那是 token 陷阱的反向——Palette 色是具体色，Mix 合法但每帧算；可以，但注意成本）。

非样式用途（画线、比对颜色）直接 `paletteOf().X` 无妨。

### P5 对话框

`ui.DialogBase(openSig, func(backdrop, panel ui.Element) { … })`：**只要信号为真就显示**，外面不要再包 `if open`。Escape/点外面把信号置假。需要在"未经确认关闭"时做善后（密码框要回取消答案）：在打开对话框的作用域里加 `ui.Watch`，读 open 信号，从真变假且未回答时执行善后；或者用 handler 内显式回答后自行关。

`ui.AlertDialog(openSig, title, msg, ui.AlertButton{Label, OnClick}, …)`：无返回值，每个按钮自带动作；Escape 直接关不跑任何按钮。

### P6 Router 与导航

- `router` 是 Shell 字段，常驻；`router.Push/Replace` 驱动导航。
- 侧栏选中态用独立 `*ui.Signal[string]`，与 router 双向同步：sidebar `OnChange` 里 `sig` 已被写，调 `router.Push`；`OnEvent`/程序导航时 `sig.Set`+`router.Replace`。
- 页面内容：`router.View(func(r *ui.Route) { … })` 的 Match 分支在 1.0 里的语义——读源码 `ui/router.go` 确认；`r.Title(...)` 接受字符串或函数/信号。
- `router.Transition = ui.PageNone`。

### P7 editor 接线（textview.go 已定稿，照用）

```go
st := &editor.State{Buffer: buf}  // 存进状态结构体，跨挂载存活
st.SoftWrap = true; st.Refresh()  // 字段改完手动 Refresh；SetXxx 方法自刷
editor.View(st).Style(…)          // 挂载
// 文本变化跟随：ui.Effect(func() { v := st.Version(); ui.Untrack(func() struct{} { …; return struct{}{} }) })
```

`DiffState`：`d.Old/d.New = buf1, buf2; d.Refresh()`。`editor.Font` 无 `Lang/LineHeight/Thicken/Antialiased` 字段。语言高亮：`editor.Language{Name, Tokenizer}`，`Highlighter` 字段没了。

### P8 机械残留修正

migrate-ui 已改完大部分 `.Fill()`/`.Padding()`，但下列残留要手工修：
- 元素构造后链上的 `.Width(440).Padding(24).Radius(x).Background(c).Border(w,c)` 等**类型专有方法之后**的样式调用：全部并入 `.Style(...)`
- `box.Fill()` 这类条件赋值：`fill` 参数改成 `s.Grow(1), s.Width(s.Fill)` 属性，用 `s.When(fill, …)` 或调用点两个变体
- `row.Background(x)` 事后调用：并入 Style

### P9 禁止事项

- 禁止在视图体/handler/goroutine 里直接构造元素（`ui.Text(...)` in OnClick 会 panic）——改信号让 Show/For/Dynamic 重建
- 禁止 `ui.NewSignal` 写在 binding/memo/Effect 里（每次求值新建）
- 禁止用 `==` 比较 `ui.Span`
- `s.Padding(0)` 是"设置为 0"不是"不设置"——不想要的属性就别写
- `win.Invalidate()` 不再重建视图，只剩重绘；状态发布一律走信号
- 外部命令输出解析用 `LC_ALL=C`（项目原约束不变）；界面文案走 locales

### P10 验证（每个 worker 必做）

```sh
cd /path/to/repo && CGO_ENABLED=0 go build ./internal/gui/ 2>&1 | head -30
```

整包编译错误难免跨文件——**只修自己负责文件里的错误**，别的文件的错误在报告里列出。完成后报告：已转换的模式计数、残留的 TODO(mygo 1.0) 注释数、编译错误清单。

## 分工表（integration 基线 mygo-1.0 分支）

| 文件 | 负责 | 备注 |
|---|---|---|
| main.go, shell.go, theme.go, widgets.go, textview.go, actions.go | 主线（协调者） | 核心架构 |
| dialogs.go（register/snippet/rename 三个） | worker D | 与 config 状态耦合，随 config.go 一起 |
| deploy.go, vm.go | worker A | |
| git.go, diff.go | worker B | |
| settings.go, source.go, icons.go, debug.go, fake.go | worker C | |
| config.go | worker D（最大头） | |
| prototypes/ui/main.go | worker E（低优先） | |
| *_test.go | 集成后统一处理 | Tester API 变了 |
