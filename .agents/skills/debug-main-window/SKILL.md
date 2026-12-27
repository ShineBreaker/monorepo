---
name: debug-main-window
description: bot-glance 主窗口、连接桥、WebKit 与原生悬浮窗的排查手册。窗口不出来、空白、不刷新、WebKit 进程不退、dsh web 连不上、悬浮窗看不见/拖不动/样子不对时用：调试开关、--status 判读、隔离实例、GTK 4.22 渲染模型、gdb 探针、合成器截图。
---

# bot-glance 主窗口调试

命令与相对路径以 bot-glance 项目目录（仓库根下的 `apps/agents/bot-glance`）为工作目录。

## 1. 先问常驻进程

```sh
just run --debug           # 停掉现有实例，以 BOT_GLANCE_DEBUG=1 --open-main 运行 debug 版（最省事）
just app-build && just app-debug                          # BOT_GLANCE_DEBUG=1：debug 日志、页面 console、主窗口心跳
target/release/bot-glance --open-main
target/release/bot-glance --status                # 随时可问，不含任何凭据
BOT_GLANCE_DEBUG=1,eval just app-debug                # 重开一次后才能在已登录的页面里执行脚本
target/release/bot-glance --eval 'document.title'
target/release/bot-glance --quit
```

常规运行（`just run` / `just app-run`）只输出 warning 及以上；每行带本地时间、级别与模块目标。
`BOT_GLANCE_DEBUG` 是逗号分隔的开关名，`1`/`true` 等于 `log,console,heartbeat`：

| 开关 | 作用 |
|---|---|
| `log` | `RUST_LOG` 没设时日志级别用 debug；WebKit 页面进程终止时写 `~/.local/state/bot-glance/crash-*.log`（原因、URI、窗口状态、环境、最近 1000 行日志） |
| `console` | 页面的 console、未捕获异常与未处理 Promise 拒绝转发到日志（带时间戳）；同时打开菜单定位脚本的 adopt/place trace |
| `heartbeat` | 主窗口可见时每两秒报告一次状态 |
| `wayland` | `WAYLAND_DEBUG=client`，看协议往返 |
| `gdk` | `GDK_DEBUG=events,frames`，看 GDK 的事件与帧时钟 |
| `eval` | 放开 `--eval`：等于在本机已登录的 DSH 会话里执行任意脚本，必须点名 |

同一个 application id 只能有一个实例，起调试实例之前先 `--quit`。`just app-debug` 与 `just test-live`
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

桌面伴侣统一报告为 `companion: badge; widget: position=(x, y) running=n sessions=m` 或 `companion: pet; pet: instances=...`（没创建时是 `companion: not created`）：
徽章的位置是窗口左上角在输出上的逻辑坐标，`running` 是正在跑的会话数（多于一个才在徽章上显示角标）；桌宠摘要包含各实例的位置、动画与输入区。

## 2. 隔离

调试要连隔离的 dsh web，不要连自己的正式实例：独立的 `XDG_CONFIG_HOME` 里放
`bot-glance/config.toml` 与 `bot-glance/launch-url`（`0600`）。模拟「dsh web 停了」：
把启动行里的地址改成没人监听的端口。启动行里的地址优先于配置里的 `dsh.url`，
只改配置是没用的。

## 3. GTK 4.22 的渲染模型

帧不对的时候先读这几条，再决定查哪一层：

1. 每个控件把渲染结果缓存在 `priv->render_node`，带一个 `draw_needed` 标志。
   `gtk_widget_queue_draw` 沿祖先链把 `draw_needed` 置真并清掉缓存；
   `gtk_widget_do_snapshot` 在 `draw_needed` 为假时直接返回，沿用缓存。
2. 根节点为空时 GTK 不调用 `gsk_renderer_render`，也就不提交 buffer，合成器永远不会映射窗口。
   窗口背景全透明时尤其如此：首帧必须有内容，所以 bot-glance 让状态页承担首帧，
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
   主窗口和悬浮窗都走 `src/style.rs` 的 `style::install`；暗色系统下卡片变成了浅色，先查这里。
9. 帧时钟的 `update` 信号只在窗口有持续动画（帧时钟处于 updating）时才每拍发；`queue_draw()` 只请求「画」
   这一拍，静止的窗口不开 `update`。要在「有东西要画的那一拍」做事，挂 `before-paint` 或 `paint`。
   悬浮窗空闲时拖不动、有动画时却能拖，就是挂错了信号。
10. 画在节点外面的东西会被窗口边界裁掉：窗口尺寸就是内容尺寸时，节点外侧的 `box-shadow` 一概看不见。
   描边用 `border` 画在占位以内；圆形的「描边 + 向内淡染」用 `border` + `radial-gradient`
   （inset `box-shadow` 在圆形节点上会留十字接缝）。

## 4. gdb 探针

```sh
guix shell gdb -- gdb -q -batch -p "$(pidof bot-glance)" -x "$(git rev-parse --show-toplevel)/.agents/skills/debug-main-window/probe.gdb"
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
  先在 `guix shell` 里编译，再在普通环境直接运行二进制。`just test-live` 与 `just app-debug` 见到
  `GUIX_ENVIRONMENT` 就直接报错退出，不会把二进制落在 Guix 环境里跑。
  根因是 Guix 的 webkitgtk 补丁把 `GUIX_LOCPATH` 的每一项用 `--ro-bind-try` 挂进 bwrap，
  而 `guix shell` / profile 的首项 `…-profile/lib/locale` 是符号链接，bwrap 0.13.0 报
  `Can't mount on symlink destination`，`xdg-dbus-proxy` 起不来。把 `GUIX_LOCPATH` 覆盖为
  `glibc-utf8-locales` 的真实 `lib/locale` 目录即可（M8 打包在 `wrap-program` 里做）；不要设
  `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS` 绕过。
- gtk-rs 要求 GTK 永远只在首次初始化它的那个线程上使用；测试把闭包交给
  `crate::test_ui::on_gtk_thread`，等待用 `crate::test_ui::spin_until` 或泵主循环的 `wait_until`。
- 用户样式表（`UserStyleLevel::User`）的 `!important` 高于页内 `<style>` 的 `!important`，
  所以 `--eval` 注入的样式盖不住它：验证透明样式只能改代码重建。
- 测试二进制直接运行时参数不带 `--`：`target/debug/deps/bot_glance-<hash> live_ --ignored --nocapture`。

## 7. 真机验收

```sh
BOT_GLANCE_TEST_LAUNCH_URL_FILE=<含 dsh web 启动行的 0600 文件> just test-live
```

五个主窗口测试都用隔离的配置目录（`XDG_CONFIG_HOME` 指到临时目录，启动行复制进去并在那里登录），主窗口走的都是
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

`live_widget` 不需要登录，逻辑上也不读 `BOT_GLANCE_TEST_LAUNCH_URL_FILE`（只是 `just test-live` 与其他真机测试
共用一个入口）。**当前活动工作区**里有窗口正好占满整个输出时（见第 8 节「帧不动」）它会打印
`skipped: a window covers the whole output` 直接跳过——那时悬浮窗被盖在下面，屏幕上的一切都验证不了；
别的工组区里的满屏窗口不算，跑之前切到有普通窗口的工作区就行（`niri msg action focus-workspace <id>`）。
跑到一半才被占满时，任何断言失败都会先复查活动工作区，确实被盖住同样按跳过处理。它把悬浮窗的关键行为都
做成了断言，而不只是截图：

- 悬浮窗出现**之前**先把它要占的那块屏幕截下来，出现后比较四角的像素——窗口层必须透明；
- 状态色从截图里读回来：沿徽章边缘取上半圈的像素求平均，按状态色两两分量的大小排序判断
  （done 绿>蓝，working 蓝>绿，needs-input 红>绿，error 红且绿蓝相近；
  `gdk::Texture::download` 给的是 BGRA，读取时已换回 RGB）。拍颜色断言时测试给窗口垫一块固定的深灰底
  （`.color-probe`）并停掉呼吸动画（`.snapshot`），像素不随壁纸与动画相位漂移；
- 暗色主题下再截两张（只切本进程的 GTK 设置，结束时改回去）；
- 拖动前先等窗口**安静下来**（`wait_still`：半秒里一帧都不画）再动指针——主题过渡、完成高亮的动画会替拖动
  把帧送出去，掩盖掉「指针动了却没请求重绘」的毛病。抓取期间指针局部坐标以按下时的窗口位置为原点，
  不随窗口移动重算：窗口画到 +10 之后，指针再往右 10 对应局部坐标 `(46, 26)`。

改了悬浮窗的实现后，把 SPEC M6 验收里列的变异逐个做一遍（每一个都必须让测试失败）。做法：先把源文件
备份并记下校验和，用脚本改一处（替换必须恰好命中一次，否则停下来），跑 `just test-live live_widget`，
核对失败信息确实是预期的那个，再从备份恢复并核对校验和——不要靠记忆改回去。

## 8. 悬浮窗

```sh
target/release/bot-glance --status                                   # 看 companion 那一行
niri msg --json layers | jq '.[] | select(.namespace == "bot-glance-widget")'
WAYLAND_DEBUG=1 just app-debug 2>&1 | grep 'wl_surface#[0-9]*\.\(set_opaque_region\|frame\|commit\)'
```

- `niri msg --json layers` 里找不到 `bot-glance-widget`：窗口没映射。看日志里有没有 `widget: shown at …`；
  配置里 `pet.enabled` 是不是 false（桌面伴侣总开关）。找到的话，`keyboard_interactivity` 应为 `None`、`layer` 为 `Top`
  （niri 按协议枚举的原名报，首字母大写），否则是 layer-shell 的属性没赶在 `present()` 之前设。
- 四角有方块，或者背后的东西透不出来：窗口层不透明。窗口节点要挂 `dsh-widget` 这个 CSS 类，样式表靠它
  找到窗口；协议跟踪里出现 `set_opaque_region` 就说明 GTK 认为窗口不透明。
- 徽章上看不到状态色：描边画到了窗口外面（第 3 节第 10 条），或者窗口占位不等于配置的 `widget.size`。
- 拖不动：有动画的状态（连接中、运行中、等输入）能拖、静止的状态（空闲、完成、出错）不能，
  是消费移动的那一步挂到了 `update` 上（第 3 节第 9 条）。
- 拖动时抖动、漂移、越拖越偏：Wayland 合成器在指针抓取期间给的局部坐标始终以按下时的窗口位置为
  原点，窗口移动后不会重算（niri 还会在窗口移动后重发同一坐标的 motion 事件）。拖动必须以按下时
  位置为固定锚点：目标 = 按下时位置 + (当前局部坐标 − 按下点)，不能拿「合成器已画到的位置」再加
  局部位移——旧账本会把窗口已经走的位移重复加进去，连续拖动/甩圈后会离指针几百像素。相同局部坐标
  的重发事件要忽略。`drag.describe()` 会打印 `origin`、`grab`、`requested`、`target`。
- 帧不动：悬浮窗被一个**正好占满整个输出**的窗口盖住时（niri 对这样的窗口走直接扫描出，哪怕是普通平铺
  窗口、`is_fullscreen` 为 false），Top 层的它根本不显示，niri 只每秒给它回一次帧回调，而 GDK 在上一拍的
  回调没回来之前不开新拍。屏幕上是全屏的 Waydroid、游戏或视频时就是这样。
  `niri msg --json windows` 里看 `layout.window_size` 是否等于输出的逻辑尺寸（只看活动工作区里的窗口；
  别的工组区里的满屏窗口不在屏幕上，不算）。
  想看帧率，在动画状态下数 `frame_clock().frame_counter()` 一秒走了几拍。
- 贴着屏幕底边时合成器发来的 `configure` 高度比请求的小（底部有 dock 等保留了独占区）：GTK 按最小尺寸
  照常提交，niri 照常显示，不影响功能。想避开就把悬浮窗拖上去，或配置 `widget.pos_y`。
- 面板与提醒条是另外两个 layer：`bot-glance-prompt`（展开时 `keyboard_interactivity` 为 `OnDemand`，
  收起后从 `niri msg --json layers` 消失）与 `bot-glance-toast`（`None`，优先在徽章上方 36px 处）。
  它们由 `Widget` 持有，`Widget` 销毁时一并 `destroy()`；`apply_config` 重装样式表后三者的样式一起刷新。
- 热重载：运行中的进程监视配置目录（`reload_configuration` / `watch_configuration`），
  改 `config.toml`（或设置插件保存）后日志出现 `configuration reloaded`；读不出来时是
  `配置无法重新加载，保留当前设置：…`，旧设置继续用。`just test-live live_widget` 的 ⑥–⑧ 段覆盖
  配置热应用、面板显隐与提醒条显隐。

## 9. 设置插件（M7）

```sh
# 隔离 profile 里安装/卸载（插件是纯 JS，无构建步骤）：
dsh plugin --profile <profile> add file:<仓库绝对路径>/plugins/bot-glance-dsh-plugin
dsh plugin --profile <profile> remove plugins/bot-glance-dsh-plugin
```

- 本机的 `~/.local/bin/dsh` 是 Desktop 生成的 shim，它会 `export DSH_HOME=~/.local/share/dsh`，并优先
  `exec` PATH 上别的 `dsh`；要操作隔离 home，得直接调底层 Node 命令（`--require asar-native.cjs` 那条，
  `DSH_HOME`、`HOME`、`XDG_CONFIG_HOME` 设好），不要用 shim。`dsh plugin ... add` 转发给 pnpm，
  `file:` 安装是**复制**（改完插件代码要重新 add 或 `pnpm install --force`），装进 profile 后要重启
  `dsh web` 才会进启动清单。
- 路由鉴权：`GET http://127.0.0.1:<port>/api/bot-glance/config` 不带 cookie → 401；带别的 `Origin` → 403；
  带 `~/.config/bot-glance/session` 里的 cookie → 200 JSON。它注册在 `connection.fetch.register`
  （`/api` 精确路由），所以本机 DSH 0.2.2-rc.3 上也有鉴权（`ctx.webServer.register` 路由在那里完全不鉴权）。
- 设置页看不到「bot-glance」分组：先看首页 `__DSH_BOOT__.entries` 里有没有 `plugins/bot-glance-dsh-plugin`，
  以及客户端 `__ModuleLoader__.load({ id: ... })` 的 id 是否**等于包名**（写成 `bot-glance` 就会静默不生效），
  再看浏览器资源里有没有拉到 `plugins/??plugins/bot-glance-dsh-plugin/client.js`。
- 保存后 bot-glance 没变：看日志有没有 `configuration reloaded`；插件写的 `config.toml` 路径按
  `XDG_CONFIG_HOME`/`HOME` 解析，必须与运行中的 bot-glance 一致；字段是否热生效见 SPEC §4.6 的标注
  （`pet.enabled`、`widget.layer`、`dsh.*` 与大部分 `main_window` 字段要重启）。
- 设置页布局：主页面只保留四组（顺序：背景模糊 → 桌宠 → 轻量模式 → 悬浮窗），“高级设置”折叠装其余字段
  （当前共 19 项）；桌宠选择来自 `GET` 响应的 `pets`，`pet.selected` 为空=全部桌面可见桌宠。样式对齐 DSH
  自身设置页（`--dsw-alias-settings-card-fill` / `settings-card-stroke` / `--dsw-radius-xl` 等 token）。
  改动界面后可用本地 Chromium 预览（真实 React 18 + DSH theme CSS + mock fetch）检查排序/溢出与交互，
  不要把预览产物提交进仓库。
- 通知栏图标（`src/tray.rs`）：`tray: icon active as org.kde.StatusNotifierItem-<pid>-1` 表示已向
  `org.kde.StatusNotifierWatcher` 注册。调试：`gdbus call --session --dest org.kde.StatusNotifierItem-<pid>-1
  --object-path /StatusNotifierItem --method org.freedesktop.DBus.Properties.GetAll org.kde.StatusNotifierItem`；
  `gdbus call ... /MenuBar com.canonical.dbusmenu.GetLayout -- 0 -1 "[]"`（注意 `-1` 前加 `--`）。
  没有 watcher 时只记 debug 日志、不报错；`IconName` 必须留空，只给 `IconPixmap`（quickshell 对非空
  IconName 不会回退到 pixmap）。

## 10. 原生桌宠（M9）

- 默认 `pet.enabled = true`（桌面伴侣总开关）：启动时先找素材（`pet.assets_dir`，否则 `$DSH_HOME/profiles/web|desktop/node_modules/dsh-pet/assets`
  与按名排序的 `profiles/*/node_modules/dsh-pet/assets`），找到就显示桌宠窗口（namespace `bot-glance-pet`，
  `Layer::Overlay` 可配 `top`，`keyboard_interactivity` 为 `None`，透明窗口覆盖主输出整屏、原点 (0,0)），这时不创建 M6 徽章；
  找不到或解析失败时退回默认悬浮徽章（日志 `companion: no usable pet assets; showing the default floating badge`）；`pet.enabled = false` 则关闭整个桌面伴侣。
  `--status` 用 `companion: pet; pet: ...` / `companion: badge; widget: ...` / `companion: not created` 一行报告形态。`[pet]` 的 `enabled/selected/assets_dir/layer` 都是重启生效（桌宠右键「重载配置」会重建并应用 `selected`；找不到已选 id 时告警并退回全部桌面可见宠物）。
- 解码：GStreamer 管线 `filesrc ! matroskademux ! capsfilter(video/x-vp9,codec-alpha=true,alignment=super-frame) !
  vp9alphadecodebin ! videoconvert ! capsfilter(RGBA) ! appsink`。缺 `vp9alphadecodebin` 是没装 `gst-plugins-bad`
  的 `codecalpha` 插件；`just code-test` 在 `guix shell -m manifest.scm` 里能跑（manifest 已含 gstreamer 四件套），
  打包后的二进制要等 M9.5 在 `guix.scm` 里加 GStreamer 输入与 `GST_PLUGIN_SYSTEM_PATH`。
- 输入区：`build.rs` 的 C shim 始终编译并调用 `wl_surface.set_input_region`，把可点区限制到缩放后的
  `HIT_BOX`（(144,36) 174x206），在窗口 `map` 时设置并 `gdk_wayland_surface_force_next_commit`；非 Wayland
  或拿不到底层指针时退化为裁剪窗口并记日志。不要动 `build.rs` 里 `gtk4-layer-shell` 排在 `wayland-client`
  之前的链接顺序。
- 真机测试：`BOT_GLANCE_TEST_PET_ASSETS=<含 config.jsonc 与 webm/ 的目录> just test-live live_pet_playback`
  （不设环境变量会 skipped；活动工作区被满屏窗口占满时也 skipped）。截图在 `target/live-shots/pet-*.png`；
  断言透明（背景与 bare 逐像素相同）、角色可见、1s/2s 两帧有变化、销毁后 layer 消失、无 WebKit 进程。
- 拖动跑偏/闪烁、可见位置与命中区错位：桌宠窗口固定覆盖主输出整屏（原点 (0,0)、不随角色移动），
  指针局部坐标即屏幕坐标；角色位置由窗口内 `body_offset` 表达。`GtkFixed` 的子变换只有一个槽：
  位置偏移与镜像/倾斜/挤压必须合成同一个 2D 变换（`gsk::Transform::matrix_2d`，gtk4 需开 `v4_20`）；
  分开用 `move_` 和 `set_child_transform` 会让朝向变化时图片跳回窗口左上角。也不要用
  `Transform::matrix` 的 4x4 矩阵：GTK 4.22 的 Cairo 渲染器会画成纯粉色块。改完跑
  `just test-live live_pet_pointer_coords`，它断言整屏窗口原点、变换随 body_offset 更新、镜像后偏移保持、
  指针局部坐标即全局坐标。
- 右键菜单跑远：`fixed` 是整屏 `Fixed`，`PopoverMenu::set_pointing_to` 必须设成点击落在 `fixed` 里的局部坐标（即屏幕坐标）；`just test-live live_pet_menu_position` 在空工作区用前后截图差分测菜单位置，有动态内容的工作区里差分会被背景变化污染。
- 真机测试可在虚拟桌面里嵌套跑，不碰真实桌面：Xvfb → `sway`（`WLR_BACKENDS=x11`，提供 X11 窗口给 cua）→ `niri`（在 sway 里作嵌套窗口，`NIRI_SOCKET` 与 `WAYLAND_DISPLAY` 指向嵌套实例）→ 用 `GSK_RENDERER=cairo GDK_BACKEND=wayland NIRI_SOCKET=... WAYLAND_DISPLAY=... just test-live ...`。嵌套 niri 的默认输出是 1020×740，测试按 `niri msg outputs` 取逻辑尺寸。
- 主窗口页面字体全变等宽且偏上：WebKit WebProcess 在 bwrap 沙箱里读不到用户 `fontconfig` 的通用族别名，`sans-serif`/`serif`/`monospace` 全落到同一个等宽兜底字体。UI 进程用 Pango 解析真实族名写进 `WebSettings`；隔离 `XDG_CONFIG_HOME` 调试时记得把用户 `fontconfig/` 软链进去，否则 UI 进程同样解析不到别名。
