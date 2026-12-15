# dsh-glance

本机 DeepSeek Harness（DSH）`dsh web` 的原生桌面伴侣：一个极轻量的 GTK4 常驻悬浮徽章，加上按需加载、空闲自动销毁的 WebKit 主窗口，以及一个装进 DSH 设置页的图形化设置插件。全部用 Guix 构建。

- **悬浮窗**：`gtk4-layer-shell` 透明圆形徽章，按连接桥与会话状态变色（空闲、连接中、运行中、等回答、出错、刚完成），左键短按展开快捷提示词面板，左键长按拖动，右键菜单，支持把本地文件拖进来作为路径附加，会话等回答/出错/完成时弹原生提醒条。
- **主窗口**：延迟创建 `WebKitWebView` 展示完整 DSH WebUI；关闭只是隐藏，空闲 10 分钟（可配）后销毁 WebView 释放内存；自带亮/暗主题状态页与错误页；凭证来自浏览器会话 cookie。
- **原生桌宠（M9 起）**：读取本机 dsh-pet 的素材（VP9-alpha WebM，通过 GStreamer `vp9alphadecodebin` 解码），用独立 layer-shell 透明窗口播放，输入区只覆盖角色包围盒；素材缺失或 `pet.enabled = false` 时退回悬浮徽章。
- **DSH 设置插件**：`dsh-glance-plugin/`，在 DSH WebUI 的设置里出现「dsh-glance」页，读写 `config.toml`，保存后热重载运行中的 dsh-glance。

工程规格（唯一权威）见 [`docs/SPEC.md`](docs/SPEC.md)，排查手册见 [`.agents/skills/debug-main-window/SKILL.md`](.agents/skills/debug-main-window/SKILL.md)。

## 依赖与安装（Guix）

需要 Guix（含 `cargo-inputs-from-lockfile` 的新版）、能跑 Wayland 合成器（开发与验证用 niri）、本机已安装的 DSH。

```sh
just build              # 开发用：编译 release 到 target/release/dsh-glance
just guix-build         # guix build -f guix.scm，打印 $out
just guix-install       # guix package -f guix.scm，装进当前 profile（~/.guix-profile）
```

`guix.scm` 会构建 Rust 二进制，并安装：

- `$out/bin/dsh-glance`（已用 `wrap-program` 加好 GTK/WebKit/locale/gdk-pixbuf 环境）
- `$out/share/applications/dsh-glance.desktop`（`Exec` 指向 `--open-main`）
- `$out/share/dsh-glance/plugin/`（DSH 设置插件，纯 JS）

打包后的二进制可直接在普通环境运行（不需要 `guix shell`）；`guix shell -m manifest.scm` 只用于开发编译。若桌面条目没有图标，可自行添加 `share/icons/hicolor/...` 并在 desktop 文件里写 `Icon=`。

## 首次登录

DSH 的浏览器登录靠 `dsh web` 启动时打印的启动行；dsh-glance 把自己当成又一个浏览器：

1. 启动 `dsh web`，把它的启动行（形如 `dsh web: http://127.0.0.1:3080/?token=…`）整行保存到
   `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/launch-url`，权限 `0600`。
2. 启动 dsh-glance（悬浮窗常驻，或 `dsh-glance --open-main` 打开主窗口）。它用该 URL 做一次登录交换，把 DSH 签发的会话 cookie 以 `0600` 保存到同目录的 `session`。
3. 之后 DSH 重启，cookie 依然有效；cookie 过期或被吊销时，重新粘贴当前启动行即可。

dsh-glance 不读取 `.credentials.yaml`，不抓 `dsh web` 的 stdout/日志，也不在日志里打印 token 原文。`DSH_URL` 环境变量覆盖配置里的 `dsh.url`；`DSH_HOME` 覆盖 `dsh.home`（未设置时回退 `~/.dsh`）。

## 命令行与悬浮窗操作

```sh
dsh-glance                      # 启动常驻进程，显示悬浮徽章
dsh-glance --open-main          # 打开/前置主窗口
dsh-glance --open-session <ID>  # 打开主窗口并直达某个会话
dsh-glance --toggle-prompt      # 展开/收起快捷提示词面板（适合绑定快捷键）
dsh-glance --status             # 打印连接桥、主窗口、悬浮窗状态（不含凭据）
dsh-glance --quit               # 优雅退出
```

同一 application id（`org.dsh.Glance`）只允许一个实例，上面的命令经 GApplication IPC 转给常驻进程。

悬浮窗操作：

- **左键短按**：展开/收起快捷提示词面板。`Enter` 发送、`Shift+Enter` 换行、`Esc` 收起；发送期间输入留在面板里，失败时保留文本并显示原因，成功才清空并收起。
- **左键长按**（`widget.long_press_ms`，默认 280ms）：拖动到任意位置，松手后位置写回 `config.toml`。
- **右键**：菜单（打开主窗口、重置到右下角、立即重连、退出）。
- **拖入文件**：把文件从文件管理器拖到徽章或面板上，绝对路径加入标签条，自动展开面板，补一句提示词回车即新建会话（路径作为文本附在提示词中，不上传文件）。
- **提醒条**：会话等待回答/出错时粘滞显示，完成后按 `widget.done_toast_secs` 自动消失；点提醒条打开主窗口直达该会话。

调试开关 `DSH_GLANCE_DEBUG`（逗号分隔）：`1`/`true` 等价 `log,console,heartbeat`；另有 `wayland`、`gdk`、`eval`（放开 `--eval <SCRIPT>`）。`--eval` 等于在本机已登录的 DSH 页面里执行任意脚本，必须点名才启用。

## 配置

配置文件：`${XDG_CONFIG_HOME:-~/.config}/dsh-glance/config.toml`（首次启动自动生成带注释的默认值）。字段与合法范围见 `docs/SPEC.md` §4.6/§5。要点：

| 分组 | 字段 | 说明 |
| --- | --- | --- |
| `[dsh]` | `url`、`home`、`retry_max_attempts`、`retry_step_secs` | DSH 基址、数据目录；重试固定 5 次、步进 5 秒（只读） |
| `[main_window]` | `width`、`height`、`opacity`、`blur`、`blur_radius`、`inject_transparent_css`、`open_on_startup`、`idle_destroy_enabled`、`idle_destroy_secs` | 主窗口外观与空闲销毁 |
| `[widget]` | `enabled`、`layer`（`top`/`overlay`）、`size`、`opacity`、`long_press_ms`、`pos_x`、`pos_y`、`icon_path`、`done_toast_secs` | 悬浮窗大小/位置/图标/提醒时长；`pos_x/pos_y = -1` 表示首次对齐右下角 |
| `[pet]` | `enabled`、`assets_dir`、`layer`（`overlay`/`top`） | 原生桌宠（M9.1 起）；`assets_dir` 留空时按 `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets` 查找；三个字段重启生效 |

配置改动会被运行中的进程监视并热重载（日志 `configuration reloaded`）；读入非法值时只报错并保留当前设置。**立即生效**：`main_window.opacity`、`main_window.blur_radius`，以及 `widget.size/opacity/long_press_ms/icon_path/done_toast_secs/pos_x/pos_y`；其余字段（`dsh.*`、`main_window` 其余项、`widget.enabled`、`widget.layer`）保存后需重启 dsh-glance。`widget.icon_path` 支持 PNG/SVG 与 `~` 展开。

## DSH 设置插件

插件在 `dsh-glance-plugin/`（纯 JS，无构建步骤、无第三方依赖）。装进某个 DSH profile：

```sh
# 直接指仓库目录，或指 Guix 包里的副本：
dsh plugin --profile <profile> add file:<仓库绝对路径>/dsh-glance-plugin
dsh plugin --profile <profile> add file:$(guix build -f guix.scm)/share/dsh-glance/plugin
# 已安装到 profile 后：
dsh plugin --profile <profile> add file:$HOME/.guix-profile/share/dsh-glance/plugin
```

装完要**重启 `dsh web`**，然后 DSH WebUI 的 账号菜单 → 设置 里会多出「dsh-glance」页。它列出全部 25 个配置项并标「立即生效/重启后生效」，保存经 DSH 的 `/api/dsh-glance/config`（`connection.fetch.register` 精确路由，受 Host/Origin 栅栏与会话 cookie 鉴权，只放行 owner），校验在插件侧与 Rust 侧各做一次，写盘走同目录临时文件 + rename，未知键保留（注释与排版不保留）。插件安装是 pnpm 复制；改完插件代码要重新 `add` 或 `pnpm install --force`。卸载：`dsh plugin --profile <profile> remove dsh-glance-plugin`。

## niri 快捷键示例

在 niri 配置（`~/.config/niri/config.kdl`）里加：

```kdl
binds {
    Mod+Shift+P { spawn "dsh-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "dsh-glance" "--open-main"; }
}
```

dsh-glance 不修改 niri 配置，也不依赖任何 niri 全局规则。

## 开发与验证

```sh
direnv allow                  # 或 just shell：进入 manifest.scm 的 Guix 环境
just verify                   # fmt-check + clippy + test + check
just test                     # 单元测试
just live                     # 真机测试（在 Guix 环境外运行；需要 niri、grim、可登录的 dsh web）
```

`just live` 的其余要求：把可用的 DSH 启动行放在一个 0600 文件里，导出 `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<该文件>`；测试使用隔离的 `XDG_CONFIG_HOME`，不读用户真实配置。`live_widget` 不需要登录；**当前活动工作区**有窗口正好占满输出时它会如实打印 `skipped`（换到有普通窗口的工作区再跑）。`just live live_widget`、`just debug` 要脱离 `guix shell`（WebKit 的 bwrap 沙箱在 Guix profile 里会因 `GUIX_LOCPATH` 符号链接起不来，打包后的二进制已由 wrapper 修好）。

插件测试：`node --test dsh-glance-plugin/test`。

## 已知限制

- 悬浮窗坐标按启动时显示器列表的第一个输出计算；多显示器与跨输出拖动尚未支持。
- 当前活动工作区有窗口正好占满整个输出时，niri 走直接扫描出，Top 层悬浮窗会被盖住（合成器行为）；这时真机测试会跳过。
- 快捷输入面板的键盘焦点由合成器按 `KeyboardMode::OnDemand` 分配；真机测试覆盖了面板的映射、键盘模式、提交失败保留输入等状态机，真实键盘输入（含输入法组词）需人工使用确认。
- 二进制名与 desktop 文件没有配套图标资源，启动器显示默认图标。
- 环境变量 `DSH_URL`/`DSH_HOME` 的覆盖不在设置页显示，以重启后实际生效为准。

## 许可证

[MIT](LICENSE)。
