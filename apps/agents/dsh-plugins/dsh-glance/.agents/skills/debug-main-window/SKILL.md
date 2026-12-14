---
name: debug-main-window
description: dsh-glance 主窗口、连接桥与 WebKit 的排查手册。窗口不出来、空白、不刷新、WebKit 进程不退、dsh web 连不上时用：调试开关、--status 判读、隔离实例、GTK 4.22 渲染模型、gdb 探针、合成器截图。
---

# dsh-glance 主窗口调试

## 1. 先问常驻进程

```sh
just build && just debug                          # DSH_GLANCE_DEBUG=1：debug 日志、页面 console、主窗口心跳
target/release/dsh-glance --open-main
target/release/dsh-glance --status                # 随时可问，不含任何凭据
DSH_GLANCE_DEBUG=1,eval just debug                # 重开一次后才能在已登录的页面里执行脚本
target/release/dsh-glance --eval 'document.title'
target/release/dsh-glance --quit
```

`DSH_GLANCE_DEBUG` 是逗号分隔的开关名，`1`/`true` 等于 `log,console,heartbeat`：

| 开关 | 作用 |
|---|---|
| `log` | `RUST_LOG` 没设时日志级别用 debug |
| `console` | 页面的 console 消息写到 stdout |
| `heartbeat` | 主窗口可见时每两秒报告一次状态 |
| `wayland` | `WAYLAND_DEBUG=client`，看协议往返 |
| `gdk` | `GDK_DEBUG=events,frames`，看 GDK 的事件与帧时钟 |
| `eval` | 放开 `--eval`：等于在本机已登录的 DSH 会话里执行任意脚本，必须点名 |

同一个 application id 只能有一个实例，起调试实例之前先 `--quit`。`just debug` 与 `just live`
要在普通终端里执行：在 Guix 环境（direnv / `guix shell`）里会被拦下（第 6 节）。

`--status` 的一行：`main window: visible= page= webview= loaded= drawn= connected= frames= idle=`
（`drawn`：页面成为可见页之后窗口又画过两帧，才算真的露面——切过去的那一帧页面进程多半还没交出第一帧；
`frames` 是帧时钟自己的计数，窗口关着也可能走，别拿它当「画过」的证据）。

| 读到的 | 含义 | 往下查什么 |
|---|---|---|
| `visible=true frames=0` | 一帧都没画：可见页上没有内容，或者合成器还没映射窗口 | 可见页是不是状态页（第 3 节）；`gdk` 开关看 render 信号 |
| `visible=true frames` 不动 | 合成器没有发帧回调 | 窗口在视图外？`niri msg --json windows` 看 `is_focused` |
| `page=status webview=true loaded=true drawn=false` | 页面加载完了，在等状态页之后再画的一帧才露面 | `frames` 不动就是上一条；动了还不露面，对照 `reveal_if_due` 的条件（已挂载、已加载、已连接、状态页之后画过一帧） |
| `page=web drawn=false` | 页面刚成为可见页，还没再画满两帧：只该持续一两帧 | 停住就是 bug：`frames` 不动看上一条；动了还不算 drawn，查窗口是否被当成不可见 |
| `page=status webview=true loaded=false` | 页面还在加载 | 心跳等 `page: loaded`；久等不来用 `--eval` 看页面 |
| `page=status webview=false connected=true visible=true` | 该挂载 WebView 却没挂 | `mount_webview()` 读 cookie 失败：看日志里的状态页文案 |
| `bridge: Failed(..)` | 5 次重试都失败了 | 端口有没有人监听；`dsh web` 是否在运行 |
| `idle=true` | 窗口关着，空闲计时器在走 | 到期后 `webview=false`、WebKit 进程退出才算对；进程不退见第 3 节第 6 条。桥已经失败时，页面撤下后状态页仍是错误页、「立即重试」留着，这是预期行为 |

## 2. 隔离

调试要连隔离的 dsh web，不要连自己的正式实例：独立的 `XDG_CONFIG_HOME` 里放
`dsh-glance/config.toml` 与 `dsh-glance/launch-url`（`0600`）。模拟「dsh web 停了」：
把启动行里的地址改成没人监听的端口。启动行里的地址优先于配置里的 `dsh.url`，
只改配置是没用的。

## 3. GTK 4.22 的渲染模型

帧不对的时候先读这几条，再决定查哪一层：

1. 每个控件把渲染结果缓存在 `priv->render_node`，带一个 `draw_needed` 标志。
   `gtk_widget_queue_draw` 沿祖先链把 `draw_needed` 置真并清掉缓存；
   `gtk_widget_do_snapshot` 在 `draw_needed` 为假时直接返回，沿用缓存。
2. 根节点为空时 GTK 不调用 `gsk_renderer_render`，也就不提交 buffer，合成器永远不会映射窗口。
   窗口背景全透明时尤其如此：首帧必须有内容，所以 dsh-glance 让状态页承担首帧，
   WebView 加载完成（`load_changed` 的 Finished）、状态页再画过一帧之后才成为可见页；
   窗口关着时没有帧，加载完成的页面要等重开。
3. 窗口不在视图里时合成器不发帧回调，帧时钟停住，GTK 画不出任何新内容；
   niri 只在用户刚有输入时才把新窗口带到面前。
4. 离屏快照（`WidgetPaintable::snapshot`）依赖同一套缓存，渲染完的窗口拿不到内容；
   要看画面就用合成器截图（第 5 节）。
5. WebKit 的「加载完成」不代表页面加载成功：`load_failed` 之后它照样发 `load_changed(Finished)`；
   浏览器封锁的端口（9、21、6000…）连 `load_failed` 都不发，导航被悄悄拦下，页面停在 `about:blank`
   却照常报完成。所以失败只认 `load_failed`、`web-process-terminated`，以及完成时 `WebView::uri()`
   仍是空白页。
6. 窗口用强引用记着焦点控件（`GtkWindow` 的 `focus_widget`）；焦点控件被撤下时 GTK 再留一个引用，
   等下一帧画完才把焦点挪走。窗口关着的时候没有下一帧，所以撤下 WebView 前要先 `set_focus(None)`，
   否则 WebView 永远不释放、WebKit 进程不退出。查「对象为什么没释放」时，用 `LD_PRELOAD` 挂一个
   只对目标 GType 打印 `g_object_ref` / `g_object_unref` 调用栈的小库，比 gdb 条件断点快得多。
7. GTK 自己攥着每个顶层窗口：`GtkWindow` 一构造就被记进全局的顶层窗口表，只有 `window.destroy()`
   才丢掉这个引用。光 `remove_window()` 再丢掉自己这一份，窗口连同里面的控件永远不释放。
   主窗口常驻，不受影响；测试或实验里销毁窗口必须调用 `destroy()`。
8. 应用自己的样式表要自己绑系统偏好（GTK 4.20 起）：每张 `GtkCssProvider` 有自己的 `prefers-color-scheme`
   属性，媒体查询只认它，默认按亮色算；GTK 只把系统偏好绑到主题样式表和用户的 `gtk.css` 上。
   主窗口的 `follow_system_color_scheme` 负责绑；卡片在暗色系统下变成了浅色，先查这里。

## 4. gdb 探针

```sh
guix shell gdb -- gdb -q -batch -p "$(pidof dsh-glance)" -x .agents/skills/debug-main-window/probe.gdb
```

脚本只依赖导出的符号：`dsh-windows` 列出窗口、帧计数与可见页，
`dsh-page "status"` / `dsh-page "web"` 切页做实验。

- GTK 调用一律在 `thread 1` 上。gdb 的 `call` 默认挑任意线程，在别的线程上调 GTK
  会把新的事件源挂到那个线程的主循环上，窗口从此不再刷新。
- 同一时刻只能有一个 tracer：上一个 gdb 退出后再 attach 下一个。
- 没有调试符号时库函数要写成函数指针转换（脚本里都是）；
  `gtk_widget_is_mapped`、`gdk_frame_clock_is_frozen` 这类内部函数没有导出，用 `--status` 代替。
- 要在信号上下文里看现场，给 `g_signal_emit` 下条件断点
  `break g_signal_emit if $rdi == <surface> && $rsi == <signal id>`，signal id 用 `g_signal_lookup` 查。

## 5. 截图

```sh
command grim -o eDP-1 /tmp/shot.png
niri msg action focus-window --id <id>     # id 来自 niri msg --json windows，按 app_id 找
```

- 截图前把窗口聚焦进视图，并且 GTK 主循环不能被阻塞：在 GTK 线程里 `sleep` 会截到旧画面。
- 页面 DOM 就绪不等于像素已经交给合成器：`[data-dsh-boot]` 没了、应用框架也在，截出来仍可能是启动画面，
  或者是只剩图标没有字的侧栏（文字要等字体）。测试辅助 `screenshot()` 先聚焦、让页面等字体就绪并走两帧
  `requestAnimationFrame`、再等窗口的帧计数前进，才截图。
- 画面坐标：grim 原图 3072×1920，输出逻辑尺寸 1755×1097（scale 1.75），主窗口逻辑尺寸 1208×1019；
  模型看到的截图被缩放到 2000×1250。

## 6. 构建与运行的坑

- WebKit 的沙箱（bwrap）在 `guix shell` 里起不来：要真正加载页面的测试与调试实例，
  先在 `guix shell` 里编译，再在普通环境直接运行二进制。`just live` 与 `just debug` 见到
  `GUIX_ENVIRONMENT` 就直接报错退出，不会把二进制落在 Guix 环境里跑。
- gtk-rs 要求 GTK 永远只在首次初始化它的那个线程上使用；测试把闭包交给
  `crate::test_ui::on_gtk_thread`，等待用 `crate::test_ui::spin_until` 或泵主循环的 `wait_until`。
- 用户样式表（`UserStyleLevel::User`）的 `!important` 高于页内 `<style>` 的 `!important`，
  所以 `--eval` 注入的样式盖不住它：验证透明样式只能改代码重建。
- 测试二进制直接运行时参数不带 `--`：`target/debug/deps/dsh_glance-<hash> live_ --ignored --nocapture`。

## 7. 真机验收

```sh
DSH_GLANCE_TEST_LAUNCH_URL_FILE=<含 dsh web 启动行的 0600 文件> just live
```

五个测试都用隔离的配置目录（`XDG_CONFIG_HOME` 指到临时目录，启动行复制进去并在那里登录），主窗口走的都是
真实的挂载路径，读不到你自己的配置目录；桥的状态只有 `live_retry_then_error_page` 走真实的桥，其余四个直接设置。
每个测试结束时都销毁主窗口（`destroy()`，见第 3 节第 7 条），等 WebKit 的进程跟着退出才交给下一个测试。

- `live_light_theme`：把 GTK 切到亮色主题（结束时改回去）→ 错误页是浅卡片 → DSH 页面进亮色模式。
- `live_main_window`：首帧 → 加载中关窗再重开 → 露面后关窗再重开（同一个 WebView 原样恢复）→ 直达会话 →
  空闲销毁 → WebKit 进程退出 → 重开，报告内存（匿名页与文件页分报）。
- `live_page_failure`：页面地址没人监听（`load-failed`）与浏览器封锁的端口（没有 `load-failed`，页面停在
  空白页）→ 都是「无法打开 DSH 页面」→ 等着的会话没被失败吞掉 → 立即重试 → 重新挂载并直达那个会话。
- `live_page_crash`：页面起来之后杀掉它的进程 → 「无法打开 DSH 页面」→ 立即重试恢复。
- `live_retry_then_error_page`：dsh web 不在 → 5 次重试期间只显示连接中 → 错误页 → 立即重试恢复。

截图落在 `target/live-shots/`（每次运行覆盖）。需要 niri、grim 与可登录的 dsh web。
