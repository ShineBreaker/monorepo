# nosDshell 100× 性能重构计划：Safe Rust 统一内核 + 极薄 QML 渲染层

状态：**核心迁移已实施，§6 总体验收未通过**（2026-12-31，分支 `feat/nosdshell-rust-core`）。§1–6 保留原目标与取舍；§7 是修复前的历史数据，§8 是本次复核。标题的 100× 是目标，不是整机实测结论。
适用路径：`apps/linux/nosd/packages/nosdshell/`、`modules/monorepo/packages/nosd.scm`、`modules/monorepo/packages/nosd/rust-crates.scm`、`docs/nosd/shell/`。
编写依据：2026-12-29/30 实机常驻进程（PID `2785`，运行 ~4 小时）现场采样与全仓 132,167 行 QML / 1,424 行 JS / 12,354 行 Rust 的静态全量审计。

---

## 1. 已拍板的核心架构决策（`1B + 2A + 3B + 4A`）

| 维度 | 拍板选型 | 核心含义与边界 |
| :--- | :--- | :--- |
| **取舍 1：桥接层** | **`1B` 一步到位原生桥** | 独立常驻 Safe Rust 守护进程 `nosd-daemon`（`#![forbid(unsafe_code)]`）+ 极薄 Qt6 C++ QML 插件 `Nosd.Core 1.0`（位于 `bridge/`，通过 `QML_IMPORT_PATH` 注入，**不修改 `quickshell-nosd` 源码**）。使用长度前缀 RFC 8949 CBOR 经 UDS 通信，直接投影为原生 `QAbstractListModel` + `Q_PROPERTY`，QML 侧零 `JSON.parse`、零 V4 GC 垃圾风暴。 |
| **取舍 2：QML 进程边界** | **`2A` 单进程极致瘦身 + 延迟卸载 + jemalloc** | 保留单 `quickshell` 进程以完整保留 `DESIGN.md §3.5.3` 控制中心首页 → 设置页一体滑入体验；通过真按需 `Loader`、关闭后 15s 惰性卸载 `SettingsModuleView` + `gc()`、GPU FBO 清理以及对 `libjemalloc.so.2` 真实生效的 `MALLOC_CONF`，将常驻总内存从 `662 MB` 压至 `~90–140 MB`（无 Swap）。 |
| **取舍 3：重构彻底度** | **`3B` 彻底大清洗** | 不再保留上游 Noctalia `Services/*.qml` 兼容壳与第三方插件体系（`PluginService`/`PluginRegistry`/`Assets/Plugins/`），QML 视图直接绑定 `Nosd.Core` 原生状态与列表模型；合成器仅保留 **Niri（主力）+ Sway（`verify.sh`/`bench.sh` 必需）**；将 `usb-drive-manager` 与 `niri-overview-launcher` 两个自带插件的实用能力提升为一等内置模块；`nosd-daemon` 确立为硬必需内核，删除全部旧 CLI/Qt 回退路径。 |
| **取舍 4：频谱与剪贴板** | **`4A` 全部原生 Safe Rust 替代** | 剪贴板由 `nosd-daemon` 直接监听 Wayland `ext_data_control_manager_v1` / `zwlr_data_control_manager_v1` 并本地索引存储，彻底移除 2× `wl-paste` + `cliphist` + `wl-copy`；音频频谱由 `nosd-daemon` 直连 `pipewire-pulse` native socket 采集 `@DEFAULT_MONITOR@` PCM + 纯 Rust Radix-2 FFT + Monstercat 平滑（**严格双重门控：可见订阅 > 0 且有音频流播放**），彻底移除 37.8 MB 常驻 `cava`。 |

### 工程与流程硬约束
- **工作流**：全程在独立 Git worktree/分支（`feat/nosdshell-rust-core`）推进，**分批分块原子 commit**，每块独立可构建、可测试、可回滚；全部验证通过后再按授权合并回 `main` 并清理 worktree。
- **提交规范**：遵循全局 git 约定（Conventional Commits、无 AI 署名 trailer、首行 ≤ 100 字符；正文写清根因、影响面、护栏与实测数据）。未经用户明确授权，**绝不执行 `git push` 或发版**。
- **环境隔离**：全部运行验证走 `Scripts/test/verify.sh` / `Scripts/test/bench.sh`（独立 XDG + 无头 Sway）或受控 `Scripts/test/niri/`，**绝不触碰当前正在运行的桌面 `nosdshell` 与用户真实配置**。
- **安全与打包纪律**：Rust workspace 全线 `#![forbid(unsafe_code)]`；新增 crate 必须发布 > 7 天、锁精确版本并同步 `modules/monorepo/packages/nosd/rust-crates.scm`；每涉依赖改动必须实打 `guix build`。

---

## 2. 实机基线与全仓瓶颈取证摘要

### 2.1 实机运行时基线（PID `2785`，运行时长 3h56m，桌面空载）

| 观测维度 | 实测基线 | 对比参照：`nosd-helpers portal run`（Safe Rust） |
| :--- | :--- | :--- |
| 主进程内存 | **662.2 MB**（RSS `486.7 MB` + Swap `175.5 MB`） | **4.2 MB RSS**（0 Swap） |
| 内存结构拆解 | `anon_heap` **469.1 MB** / `qml_js_gc_heap` **60.0 MB**（65 块）/ `mesa+llvm` 36.7 MB / `qt6` 25.5 MB / `fonts` 20.9 MB | 纯常驻堆 < 2 MB |
| 线程与句柄 | **67 线程** / **146 FDs**（含 **42 条 pipe**） | **4 线程** |
| 空载持续 CPU | **4.0% – 5.1%**（4h 累计 `736s`：主线程 `537.6s` 含 **`191.6s` 内核态**；`QSGRenderThread` `100.9s`） | **0.0%** |
| 上下文切换 | **6,113,829 次 / 4h**（~430 次/秒） | 几乎为 0 |
| 常驻子进程 | **7 个**（额外吃 ~68 MB RSS）：`cava`（37.8 MB / 1.0% CPU）、`nmcli monitor`（11.1 MB / 4 线程）、`niri`（9.8 MB）、`sh` `dfShell`（3.5 MB）、`wl-paste` ×2（3.5 MB）、`udevadm`（2.6 MB） | 0 子进程 |
| 静态代码规模 | **132,167 行 QML + 1,424 行 JS**：`131 Process`、`140 execDetached`、`167 Timer`、`46 FileView`、`0 Socket`、`41 layer.enabled`、`27 ShaderEffect`、`20 MultiEffect`、`139 Repeater` vs `4 ListView + 1 GridView` | 12,354 行 Rust 工具 |

### 2.2 四类根因清单（带精确代码定位）

1. **子进程风暴与阻塞 CLI（延迟卡顿 & 191.6s 主线程内核态耗时）**
   - **Wi-Fi 慢加载（3–6s）**：`Modules/Panels/Network/NetworkPanel.qml:53-60` 打开即触发 `NetworkService.scan()` + `refreshActiveWifiDetails()`；`Services/Networking/NetworkService.qml:745-785` 串行执行 `nmcli connection show` → `nmcli device wifi list --rescan yes`（强制阻塞等待硬件全信道扫描，不先返回缓存 AP）；同刻 `deviceStatusProcess`（L501）再 fork 3 进程做第二次 `wifi list`；后台每 15s fork `nmcli connectivity check`（L171）；`Services/Networking/VPNService.qml:50` 每 5s/60s fork `nmcli connection show`。结果回到 `WifiSubTab.qml:51-72` 后再进 3 个 `Repeater`（L175/202/229）全毁重建。
   - **Niri 焦点/标题抖动**：`Services/Compositor/NiriService.qml:202-215` 每次窗口焦点/标题变更 80ms 后 fork `niri msg --json windows`（切工作区双 fork `workspaces` + `windows`），再 `workspaces.clear(); append(...)` 重建并在日志刷出 **281 条 `WARN: name is null`**。
   - **图像缓存进程地狱**：`Services/UI/ImageCacheService.qml:962-1010` 对每张图用 `Qt.createQmlObject(...)` 动态编译 QML 字符串来 fork `stat`/`test`/`identify`（273 张壁纸 → 500+ 动态 QML 与 fork）；L1131 检查 `command -v magick` 失败（Guix 只有 IM v6 `convert`），实机日志已证实全部回退到隐藏 `PanelWindow`（L791）在 GUI/GPU 主线程解码原图 + `grabToImage()`。
   - **剪贴板与零散轮询**：`Services/Keyboard/ClipboardService.qml:101-106` 每 5s fork `cliphist list` 主线程跑 10+ 正则；`AudioService.qml:886`（20s `wpctl`）、`ProgramCheckerService.qml`（启动串行 8+ `command -v`）、`BrightnessService.qml`（`asdbctl`/`sh`/`ddcutil`）、`FontService.qml`（2× `fc-list`）、`Trash.qml`（5s `ls -A`）、`usb-drive-manager`（常驻 `udevadm` + `lsblk`/`df`/`udisksctl`）。

2. **幽灵常驻 UI 与 24/7 空载空转（解释全部 4%–5% 空载 CPU 与 100.9s GPU 线程）**
   - `ControlCenterPanel.qml:34` `keepContentAlive: true` + `SmartPanel.qml:1706` 启动即实例化且永不卸载，致使隐藏的控制中心内：
     - `Modules/Cards/WeatherCard.qml:39-55`：`NAnim { loops: Animation.Infinite }` + `ShaderEffectSource` 无可见性门控，**60Hz 无限重绘全屏 `MainScreen`**；
     - `Modules/Cards/MediaCard.qml:19-33`：无可见/播放门控，启动永久注册 `SpectrumService`，锁死 37.8 MB `cava` 30Hz 往主线程灌 ASCII 跑 JS 循环；
     - `Modules/Cards/AudioCard.qml:75-89`：10Hz 永久 `Timer { running: true; repeat: true }`；
     - `Modules/Cards/ProfileCard.qml:97-106`：60s 永久 `cat /proc/uptime`；
     - `SettingsModuleView.qml:155`：首次打开设置后 `idleFillTimer` 把全部 21,453 行 / 122 个 Settings Tab 实例化进内存且永不释放。
   - `Services/System/SystemStatService.qml:352-650`：1Hz 读 `/proc/stat` + `Qt.callLater` 串行 20 跳读 `hwmon5/temp1..20_input`、3s 全量正则 `/proc/cpuinfo`、5s 读失败的 ZFS `arcstats`、30s 常驻 `dfShell`、每次 `.slice()` 复制历史数组。
   - `LockKeysService.qml:138`（200ms 轮询 sysfs）、`NotificationService.qml:580`（20Hz 改 `ListModel`）。
   - **实机 80Hz 报错风暴**：`Widgets/NImageRounded.qml:68` 对缺失通知缓存 PNG 以 ~12ms 间隔连续报错 **1,253 次**。

3. **QML 单进程巨石、FBO 过载与 jemalloc 调优失效（解释 662 MB 内存与 3s 冷启）**
   - `MainScreen.qml:346-455` 每屏静态实例化全部 16 个 Panel；启动期解析 6,207 行（208 KB）`IconsTabler.qml`、52 个 `Migration*.qml`、双份 ~73 KB I18n JSON、198 KB `emoji.json`、63 个 Singleton Service。
   - 41 处 `layer.enabled: true`（含 `AllBackgrounds.qml` 3 套全屏 FBO、Dock 图标常驻 `MultiEffect`）；139 处无虚拟化 `Repeater`。
   - `quickshell-nosd` 链接 `libjemalloc.so.2`，`nosd.scm` 中的 `MALLOC_ARENA_MAX` 等 glibc 调优完全无效，峰值内存长期滞留 RSS/Swap。

### 2.3 量化验收目标对照表

| 指标 | 当前实测基线 | 终态目标（`1B+2A+3B+4A`） | 提升幅度 |
| :--- | :--- | :--- | :--- |
| Wi-Fi 列表打开→首屏呈现 | 3,000–6,000 ms | **< 2–5 ms**（热快照直出 + 异步流式扫描） | **600× – 3,000×** |
| 空载 CPU 占用（桌面静止） | 4.0% – 5.1% | **< 0.03% – 0.05%**（纯事件驱动，0 空转） | **~100×** |
| 常驻子进程 & 轮询 fork | 7 子进程 + 25–60 forks/min | **1 个 `nosd-daemon` + 0 轮询 fork** | **∞（消除 99%+）** |
| Niri 窗口/工作区切换同步 | ~100–150 ms | **< 1 ms**（直连 `$NIRI_SOCKET` 增量模型） | **~100×** |
| 系统监控单次采样耗时 | ~5–15 ms（20 跳 + 正则 + `df`） | **< 50 μs**（复用 fd + `statvfs`） | **~100×+** |
| 启动器 / 设置 / 剪贴板模糊搜索 | 20–80 ms（阻塞 V4 主线程） | **< 0.3 ms**（Rust `nucleo` 后台 Top-K） | **~100×** |
| 273 张壁纸扫描 & 缩略图管线 | 500+ 动态 QML/fork + 主线程 `grabToImage` | **< 5 ms 索引 + 多线程 Rust 解码缩放** | **~100×+** |
| 常驻总内存（RSS + Swap） | **662 MB**（67 线程） | **~90–140 MB RSS / 0 Swap**（`daemon` ~10–15 MB + 薄 QML） | **5× – 7×** |
| Shell 冷启动 (`startup_ms`) | ~3,000–3,500 ms | **< 400–600 ms** | **6× – 8×** |
| 面板切换延迟 (`panel_toggle_ms`) | ~280–450 ms | **< 20–30 ms**（1–2 帧） | **~15×** |

---

## 3. 目标系统架构设计

```mermaid
flowchart LR
  subgraph OS["Linux / Wayland / D-Bus / Sysfs"]
    DBUS_SYS["System D-Bus\nNetworkManager / BlueZ\nUPower / Login1 / UDisks2 / PowerProfiles"]
    DBUS_SES["Session D-Bus\nPortal / Darkman / MPRIS\nNotifications / EDS"]
    COMP["Compositor Socket\n$NIRI_SOCKET / $SWAYSOCK"]
    KERNEL["Linux Kernel\n/proc /sys statvfs inotify /dev/rfkill"]
    WL_AU["Wayland data-control\nPipeWire-Pulse Monitor"]
  end

  subgraph DAEMON["nosd-daemon (Safe Rust, #![forbid(unsafe_code)], ~10-15MB RSS, 0.0% idle CPU)"]
    BUS["Topic 订阅总线 & 增量 Diff 引擎"]
    NET["network / vpn / bluetooth"]
    WM["compositor (Niri + Sway)"]
    SYS["sysstat / hardware / power / storage"]
    MEDIA["clipboard / spectrum-fft / audio / mpris / notify"]
    ASSET["wallpaper-index / image-cache / nosd-blur / nosd-theme"]
    SEARCH["search-engine (nucleo: apps / settings / emoji / clip)"]
    CFG["config / migrations / portal / i18n"]
  end

  subgraph BRIDGE["libnosd_qml_bridge.so (薄 Qt6 C++ QML 模块 Nosd.Core 1.0, ~1000 行)"]
    SOCK["QLocalSocket + QCborStreamReader/Writer\n零第三方 C++ 依赖 · 有界帧校验 · 自动重连"]
    MODELS["NosdCore 单例 + 域状态 QObject\nNosdListModel (QAbstractListModel 增量角色更新)\nNosdRingSeries / NosdSpectrum"]
  end

  subgraph QML["极薄 QML 纯 UI 渲染层 (单进程 2A + 懒加载 + 15s 惰性卸载 + jemalloc)"]
    CHROME["常驻外壳: Background / Dock / Bar / OSD / Bubble / Lock / Polkit / Keyring"]
    PANELS["真按需 Loader 面板: Network / Bluetooth / Audio / ControlCenter / Settings / Launcher / Wallpaper"]
  end

  OS <-->|原生连接 · 零轮询 fork| DAEMON
  DAEMON <-->|UDS: 4B len + RFC8949 CBOR| SOCK
  SOCK --> MODELS
  MODELS -->|C++ 信号 / dataChanged| CHROME
  MODELS -->|C++ 信号 / dataChanged| PANELS
```

### 3.1 Safe Rust Workspace 结构（`tools/` 演进整合）

将现有 3 个独立工具 crate 统一为一个 Cargo Workspace（`apps/linux/nosd/packages/nosdshell/rust/Cargo.toml`，旧 `tools/*` 目录在 Phase 5 迁移完毕后整体移除，避免两套代码并存）：

```text
apps/linux/nosd/packages/nosdshell/
├── rust/
│   ├── Cargo.toml                 # Workspace root, resolver = "2", lto = "fat", strip = true
│   ├── Cargo.lock                 # 唯一锁定文件，与 modules/monorepo/packages/nosd/rust-crates.scm 严格同步
│   ├── crates/
│   │   ├── nosd-protocol/         # #![forbid(unsafe_code)] 零依赖 RFC 8949 CBOR 编解码 + 帧/Topic/Delta 协议
│   │   ├── nosd-theme/            # 迁入原 tools/nosd-theme，库化为 lib（保留薄 CLI 兼容入口）
│   │   ├── nosd-blur/             # 迁入原 tools/nosd-blur，扩展通用高质量缩放/缩略图/通知图标处理 lib
│   │   └── nosd-daemon/           # #![forbid(unsafe_code)] 单二进制：daemon + nosdctl + 原 nosd-helpers 子命令
│   │       └── src/
│   │           ├── main.rs        # 子命令分发: daemon | ctl | portal | vinput | wl-probe | apply | ...
│   │           ├── server/        # UDS 监听、多客户端连接、Topic 引用计数、Patch/Delta 扇出
│   │           ├── network/       # zbus NetworkManager (Wi-Fi/Ethernet/VPN/Connectivity) + /dev/rfkill
│   │           ├── bluetooth/     # zbus BlueZ ObjectManager + Agent1 配对 + RSSI 事件
│   │           ├── compositor/    # Niri ($NIRI_SOCKET) & Sway ($SWAYSOCK) 增量状态机
│   │           ├── sysstat/       # 复用 /proc & hwmon fd + rustix::fs::statvfs + 环形缓冲
│   │           ├── hardware/      # backlight inotify/login1 + DDC 异步线程 + lockkeys + UPower + PowerProfiles + UDisks2
│   │           ├── clipboard/     # wayland-client ext_data_control / zwlr_data_control + 持久化与分类
│   │           ├── spectrum/      # 纯 Rust PipeWire-Pulse native socket monitor + Radix-2 FFT + Monstercat 平滑
│   │           ├── media/         # MPRIS D-Bus + wpctl/PipeWire 音量状态同步 + Notification 历史持久化
│   │           ├── imaging/       # 壁纸 inotify 索引 + 并发缩略图/预模糊/通知图缓存（原子 temp+rename）
│   │           ├── search/        # .desktop / settings / emoji / clipboard 索引 + nucleo-matcher Top-K
│   │           ├── config/        # settings.json 强类型 schema + 52 个历史迁移幂等执行 + 原子写盘 + i18n
│   │           ├── location/      # 天气异步拉取 + EDS / iCal 日历 + 字体枚举 + 太阳调度 portal
│   │           └── helpers/       # 保留原 nosd-helpers 独立辅助命令 (vinput/wl-probe/apply/gtk-refresh/kde-apply/vscode)
└── bridge/                        # 1B: 极薄 Qt6 C++ QML 模块 Nosd.Core 1.0 (~1000 行 C++20)
    ├── CMakeLists.txt             # 仅依赖 Qt6::Core, Qt6::Network, Qt6::Qml，零额外第三方库
    ├── qmldir                     # module Nosd.Core / plugin nosd_core_plugin
    └── src/
        ├── plugin.{hpp,cpp}       # QQmlExtensionPlugin 注册 Nosd.Core 1.0
        ├── transport.{hpp,cpp}    # QLocalSocket + 4B LE 帧 + max 16MiB 校验 + 指数退避重连 + 版本握手
        ├── cbor_codec.{hpp,cpp}   # QCborStreamReader/Writer <-> QVariant / ListDelta
        ├── nosd_core.{hpp,cpp}    # NosdCore 单例：subscribe/unsubscribe 引用计数、call/reply、各域子对象挂载
        ├── domain_object.{hpp,cpp}# QQmlPropertyMap / 动态或静态强类型 QObject 域投影（只 emit 变更字段信号）
        ├── list_model.{hpp,cpp}   # NosdListModel (QAbstractListModel)：按 key O(1) 定位，精确 insert/remove/move/dataChanged
        └── ring_series.{hpp,cpp}  # NosdRingSeries & NosdSpectrum：零分配固定缓冲，供 NGraph / 频谱直接绑定
```

### 3.2 UDS 通信协议（Length-prefixed RFC 8949 CBOR）

- **套接字路径**：`$XDG_RUNTIME_DIR/nosdshell/daemon.sock`（测试隔离环境自动随 `XDG_RUNTIME_DIR` 隔离，互不干扰）。
- **帧封装**：`[u32_le payload_len][cbor_bytes]`，单帧上限 `16 MiB`（防止异常帧 OOM）。
- **为什么选 RFC 8949 CBOR**：
  1. `Qt6Core`（本机 Guix `qtbase-6.12.0` 已验证含 `QCborStreamReader` / `QCborStreamWriter` / `QCborValue`）原生内置 CBOR 支持，C++ 桥接层**零第三方序列化库**；
  2. Rust `nosd-protocol` 只需 ~250 行零依赖 `#![forbid(unsafe_code)]` RFC 8949 编解码器（支持 `Null/Bool/Int/Float/Bytes/Text/Array/Map`），**零额外 Guix crate 引入**；
  3. 原生支持二进制字节（如频谱浮点数组、图像缩略图字节）且无需 JSON 字符串转义，解析速度较 `JSON.parse` 提升 5–10×；`nosdctl --trace` 可实时转为可读 JSON 便于排障。
- **消息类型**：
  - `hello { proto: 1, client: "shell" | "ctl", pid }` ↔ `welcome { proto: 1, version, capabilities }`
  - `sub { topics: [...] }` / `unsub { topics: [...] }`（daemon 侧按 `topic` 维护全局订阅者引用计数，归零即停采集器）
  - `snapshot { topic, rev, state }`（首次订阅或重连瞬间下发一次热快照）
  - `patch { topic, rev, fields: { ... } }`（仅含真正发生变化的标量字段）
  - `list_delta { topic, rev, ops: [ { op: "reset"|"upsert"|"remove"|"move"|"patch", key, index?, row? } ] }`
  - `call { id, method, args }` ↔ `reply { id, ok, result?, error? }`（如 `network.connect`, `launcher.search`, `clipboard.copy`, `compositor.action`）
  - `event { topic, name, payload }`（一次性瞬态事件，如 toast 提示、通知动画触发、锁屏信号）

### 3.3 原生 Qt6 C++ 桥接层（`Nosd.Core 1.0`）设计红线

- **加载方式**：`nosd.scm` wrapper 将 `nosd-qml-bridge` 的 `lib/qt6/qml` 注入 `QML_IMPORT_PATH`；`verify.sh` / `bench.sh` 在开发态优先指向本地 `bridge/build/qml`。**无需对 `quickshell-nosd` 做任何 C++ fork 修改**，与上游 `quickshell` 天然解耦。
- **严格红线**：
  1. `bridge/` **禁止包含任何业务逻辑、系统调用、D-Bus 或文件扫描**，代码总量严格控制在 ~800–1,200 行 C++20；
  2. 每个 QML 面板通过声明式 `NosdSubscription { topics: ["network.wifi_list"]; active: root.effectivelyVisible }` 自动管理订阅与退订（组件销毁或不可见即自动 `unsub`，杜绝“忘退订导致后台空转”）；
  3. 列表模型 `NosdListModel` 内部维护 `QVector<Row>` + `QHash<QString, int>`（key → index）：收到 `patch(key, {signal: 78})` 时只发 `dataChanged(idx, idx, {SignalRole})`，**绝不触发 `modelReset`**，彻底消灭 `Repeater` 全毁重建。

### 3.4 `4A` 原生 Safe Rust 剪贴板与音频频谱要点

- **剪贴板（`nosd-daemon::clipboard`）**：
  - 独立 Wayland 事件线程，按优先级绑定 `ext_data_control_manager_v1` → `zwlr_data_control_manager_v1`（niri 与 sway 均支持）。
  - 监听 `data_offer` / `selection`：按 MIME 优先级过滤浏览器垃圾（跳过 UTF-16 空字节流与 HTML 包装壳），文本直接内容哈希去重 + 规则分类（`text`/`link`/`color`/`code`/`file`），图片异步经 `nosd-blur` 缩放生成缩略图并落盘到 `$XDG_CACHE_HOME/nosdshell/clipboard/`。
  - 元数据存入轻量二进制/JSON 索引文件（上限可配，LRU 淘汰时自动删孤立图片）；写入剪贴板直接通过 `create_data_source` + `set_selection` 提供数据（**零 `wl-paste`、`wl-copy`、`cliphist` 进程**）。
- **音频频谱（`nosd-daemon::spectrum`）**：
  - 严格双重门控：`subscriber_count("audio.spectrum") > 0` **且** 存在至少一个 RUNNING 的音频输出流（来自音频模块事件，不轮询）。
  - 满足条件后在独立线程直连 `$XDG_RUNTIME_DIR/pulse/native`（本机运行 `pipewire-pulse`），读取 `~/.config/pulse/cookie` 认证后建立 44.1 kHz mono `f32le` 录音流（目标 `@DEFAULT_MONITOR@`，latency ~16–33ms），执行纯 Safe Rust Radix-2 Cooley-Tukey FFT（1024/2048 点 + Hann 窗 + 对数分频到 32/64 柱 + Monstercat 平滑 + 自动增益）。
  - 连续静音 500ms 推送一帧全零后暂停发送并释放采集流（回到 **0.00% CPU**）；无 `pulse/native` 套接字（如无头最小测试环境）静默进入不可用态，零错误日志。

### 3.5 `3B` 彻底大清洗边界（删旧 vs 内置承接）

- **彻底删除**：
  - 第三方插件框架：`Services/Plugins/PluginService.qml`（2,052 行）、`PluginRegistry.qml`（635 行）、`Modules/Panels/Plugins/`、`Modules/Panels/Settings/Tabs/Plugins/`、`Widgets/NPluginSettingsPopup.qml`、`Assets/Plugins/`、`MainScreen` 的 `PluginPanelSlot` ×2；
  - 4 套未维护合成器：`HyprlandService.qml`、`LabwcService.qml`、`MangoService.qml`、`ExtWorkspaceService.qml`（共 1,825 行）；
  - 52 个 QML 历史迁移文件：`Commons/Migrations/Migration*.qml`（全部逻辑迁入 `nosd-daemon::config::migrations` 并附单元测试）；
  - 6,207 行（208 KB）`Commons/IconsTabler.qml`：由构建期脚本从 QML 源码扫描真实引用的图标集合生成极简表（~200 行）+ 未命中时按需查 daemon；
  - 旧业务 `Services/*.qml`（网络、VPN、蓝牙、Niri/Sway、SysStat、Brightness、Battery、PowerProfile、Idle/Inhibitor、Clipboard、Emoji、LockKeys、KeyboardLayout、Calendar/EDS/Khal、DarkMode、Location、NightLight、Audio/Media/Spectrum、Font、Host、ProgramChecker、ImageCache、Wallpaper、SettingsSearch、TemplateRegistry/Processor、ColorScheme/AppTheme）及全部 CLI/Qt 回退路径。
- **内置承接原 2 个自带插件**：
  - `usb-drive-manager` → `nosd-daemon::hardware::storage`（`zbus` 直连 `org.freedesktop.UDisks2` `ObjectManager` + `Mount`/`Unmount`/`Drive.PowerOff` + `statvfs`，消灭 `udevadm`/`lsblk`/`df`/`udisksctl`）+ 内置 `Modules/Bar/Widgets/UsbDrive.qml` 与弹出面板；
  - `niri-overview-launcher` → 内置 `Modules/Panels/Launcher/OverviewTypeToSearch.qml`（~80 行，直调 `NosdCore.compositor.action(...)`，消灭 6 处 `execDetached(["niri", ...])`）。
- **保留极薄 UI 状态协调器**（仅管窗口几何、层焦点、动效与排版，零系统 I/O）：
  - `Commons/Style.qml`、`Commons/Colors.qml`、`Commons/I18n.qml`（翻译数据改由 `NosdCore.i18n` 提供）、`Commons/NSurfaceRegion.qml`、`Commons/NStateMachine.qml`、`Commons/ThemeIcons.qml`；
  - `Services/UI/PanelService.qml`、`BarService.qml`、`LauncherState.qml`、`TooltipService.qml`、`ToastService.qml`、`Services/Debug/DebugService.qml`；
  - 保留 `Quickshell.Services.Polkit` / `Quickshell.Services.Keyring`（`gcr4` 密码框与系统认证属于 Qt/Wayland 交互原语，直接精简挂载，不重复造轮子）。

### 3.6 `2A` 单进程瘦身 + 延迟卸载 + GPU/jemalloc 优化

1. **`MainScreen.qml` 真按需 `Loader`**：16 个 Panel 外壳改为 `Loader { active: PanelService.isPanelLoaded(id) }`，未打开前连外层 `SmartPanel` 都不实例化；打开某面板时只实例化该面板。
2. **重型面板关闭后惰性释放**：`ControlCenterPanel` 去掉永久 `keepContentAlive: true`；关闭控制中心时保留轻壳 15 秒（应对连续误关秒开），15 秒后卸载 `SettingsModuleView` 重型子树（释放 21.5K 行 Settings 对象树）并触发单次 `gc()`；`WallpaperPanel` 关闭动画结束后立即卸载 273 图网格与缩略图纹理。
3. **jemalloc 真正生效调优**：在 `nosd.scm` wrapper 与 `bench.sh` 中写入 `MALLOC_CONF="background_thread:true,dirty_decay_ms:1000,muzzy_decay_ms:0,narenas:2,oversize_threshold:4194304"`（替换对 `libjemalloc.so.2` 无效的 `MALLOC_ARENA_MAX`），并用 `gdb` `malloc_stats_print` 实证 dirty/muzzy 页快速归还 OS。
4. **GPU FBO 与 `Repeater` 瘦身**：
   - `AllBackgrounds.qml`：合并/关闭未启用模式的冗余全屏 `layer.enabled: true`（当前未使用的分支仍常驻 GPU FBO）；
   - `DockContent.qml` / `Taskbar.qml`：仅在真正需要着色/阴影的图标上按需启用 `MultiEffect`，消除每个静态 Dock 图标常驻独立 FBO；
   - 将长列表/动态列表（Wi-Fi、蓝牙、通知历史、壁纸、剪贴板、应用结果、设置搜索结果）统一改为虚拟化 `ListView` / `GridView` 绑定 `NosdListModel`；
   - 审计全仓 `Image` 补齐 `sourceSize`，根治超大纹理常驻。

### 3.7 `nosd.scm` 外部依赖裁剪清单

| 类别 | 外部依赖 | 处置说明 |
| :--- | :--- | :--- |
| **彻底移除（约 18 项）** | `nmcli` (`network-manager`)、`bluetoothctl` (`bluez`)、`rfkill` (保留仅作编译/无)、`cava`、`cliphist`、`wl-clipboard` (`wl-paste`/`wl-copy`)、`imagemagick` (`convert`/`identify`)、`fastfetch`、`fontconfig` CLI (`fc-list`)、`findutils`、`grep`、`dbus-send`、`procps` (`pgrep`/`pkill`)、`python-minimal`、`which`、`lsblk`/`udevadm`/`udisksctl` | 全部被 `nosd-daemon` 原生 D-Bus / Wayland / Linux 内核接口 / Rust 库取代 |
| **新增核心产物（2 项）** | `nosd-daemon`（取代原 `nosd-helpers` + `nosd-theme` + `nosd-blur` 三包）、`nosd-qml-bridge`（`libnosd_qml_bridge.so` + `qmldir`） | `nosdshell` 核心运行依赖 |
| **保留（系统/用户交互必需）** | `quickshell-nosd-git`、`qtbase`/`qtdeclarative`/`qtwayland`/`qtmultimedia`、`wlsunset`（夜间色温伽马协议，或后期评估 Rust 原生）、`ddcutil`（外部显示器 I2C 亮度，仅外部显示器异步调用）、`wtype`（表情注入）、`khal`（如使用本地日历文件，否则内置 iCal 已覆盖）、`bash-minimal`/`coreutils-minimal`（仅用户自定义 hooks/命令与 wrapper） | 仅在用户主动触发对应功能时按需使用，0 后台轮询 |

---

## 4. 分批分块原子 Commit 执行计划（共 6 阶段 / 26 个 Commit）

> **工作原则**：
> - 先建独立工作树：`git worktree add ../monorepo-nosd-rust-core -b feat/nosdshell-rust-core`。
> - **每个 Commit 都是一个完整、独立可编译、独立通过门禁的语义块**；绝不做“半途坏掉 10 个提交最后一起修”的巨型变更。
> - 每个 Phase 结束必须跑一轮 `Scripts/dev/lint.sh` + 相关 `Scripts/test/verify.sh` 场景 + `Scripts/test/bench.sh`（3 轮中位数），把实测数字记入 commit body 与交付表。

### Phase 0：基准建设 + 立即止血（4 Commits，先砍 90%+ 空载 CPU）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **0.1** | `test(nosdshell): extend bench.sh with idle cpu, pss, child proc and warn metrics` | `Scripts/test/bench.sh` 增加 `idle_cpu_pct`、`idle_pss_mb`、`idle_rss_mb`、`child_proc_count`、`qml_warn_count`，输出可机读多指标基线 | 跑 3 轮 `bench.sh` 记录 `P0-baseline` 中位数 |
| **0.2** | `perf(nosdshell): gate hidden control-center shaders, cava spectrum and card timers` | 修复 `WeatherCard.qml` 后台无限 `ShaderEffect`、`MediaCard.qml`/`MediaMini.qml` 永久注册 `SpectrumService`、`AudioCard.qml` 10Hz 永久定时器、`ProfileCard.qml` 60s `cat /proc/uptime` | `lint.sh --changed` + `verify.sh --scenes idle,control-center` + `bench.sh` 验证空载 CPU 暴降、`cava` 不常驻 |
| **0.3** | `fix(nosdshell): stop 80Hz NImageRounded reload storm and Niri ListModel null warnings` | 根治 `NImageRounded.qml` + `NotificationService.qml` 缺失缓存图 80Hz 重载死循环；修 `NiriService.qml:326` `name: ws.name \|\| ""` 消 281 条警告；修 `ImageCacheService.qml:1131` 兼容 `convert` | `lint.sh --changed` + `verify.sh --scenes notification,control-center` 日志 0 刷屏 |
| **0.4** | `perf(nosd): tune jemalloc MALLOC_CONF in nosdshell wrapper` | `modules/monorepo/packages/nosd.scm` wrapper 与 `bench.sh` 注入有效 jemalloc `MALLOC_CONF`，替换空转的 glibc `MALLOC_*` 注释说明 | `guix build -L modules` 构建成功 + `bench.sh` 验证 RSS/PSS 下降 |

---

### Phase 1：Safe Rust Workspace + CBOR 协议 + 1B 原生 Qt6 桥接底座（5 Commits）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **1.1** | `feat(nosdshell): create rust workspace and zero-dep RFC8949 CBOR nosd-protocol` | 创建 `rust/Cargo.toml`、`crates/nosd-protocol/`（`#![forbid(unsafe_code)]`，长度前缀 CBOR 编解码、Topic/Patch/ListDelta/RPC 协议类型）；迁入 `nosd-theme` 与 `nosd-blur` 为 workspace lib 成员 | `cargo test --workspace`（含 CBOR 边界/大数组/UTF-8/截断帧 fuzz 单测）全绿 |
| **1.2** | `feat(nosd-daemon): build core UDS daemon with topic refcount, portal and nosdctl` | 创建 `crates/nosd-daemon/`（`#![forbid(unsafe_code)]`）：单 UDS 多客户端服务器、Topic 订阅引用计数与归零休眠、整合原 `nosd-helpers` 全部子命令（含 `portal run`）、新增 `nosdctl` 毫秒级 CLI | `cargo test -p nosd-daemon`（多客户端订阅/退订/重连/背压测试）+ 空载实测 `< 8 MB RSS / 0.0% CPU` |
| **1.3** | `feat(nosdshell): add thin Qt6 C++ QML bridge plugin Nosd.Core 1.0` | 新增 `bridge/`（`CMakeLists.txt`、`qmldir`、`transport`、`cbor_codec`、`nosd_core`、`domain_object`、`list_model`、`ring_series`），仅依赖 `Qt6::{Core,Network,Qml}`；附 Qt Test C++ 单元测试验证 CBOR 互通与 `NosdListModel` 精准 `dataChanged` | `cmake --build` + `ctest`（与 `nosd-daemon` 真实 UDS 联调测试：insert/remove/move/patch 角色级更新） |
| **1.4** | `build(nosd): wire nosd-daemon and nosd-qml-bridge into justfile, verify and Guix` | 更新 `nosdshell/justfile`（`just tools` 构建 daemon + bridge）、`Scripts/test/lib/pkgenv.sh`（注入 `QML_IMPORT_PATH` 与拉起测试期 `nosd-daemon`）、`modules/monorepo/packages/nosd.scm` + `rust-crates.scm` | `just tools` + `guix build -L modules` 构建 `nosd-daemon`、`nosd-qml-bridge`、`nosdshell` 全绿 |
| **1.5** | `feat(nosdshell): connect shell.qml to Nosd.Core daemon lifecycle and NosdSubscription` | 在 `shell.qml` 建立 `NosdCore` 握手与就绪门控，新增声明式 `NosdSubscription` 组件；验证现有 `verify.sh` 全场景在 daemon 并行运行时零回归 | `lint.sh` + `verify.sh --scenes idle,control-center,launcher` 全绿 |

---

### Phase 2：核心高频与慢加载域迁入 Rust 并切换 QML 直连 `Nosd.Core`（5 Commits）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **2.1** | `feat(nosd-daemon): replace nmcli Wi-Fi/Ethernet/VPN with native NetworkManager D-Bus` | 实现 `nosd-daemon::network`（`zbus` 直连 NM + `/dev/rfkill`，内存热缓存 AP 表 + 异步 `RequestScan` 增量流 + VPN/连接状态信号）；重写 `NetworkPanel.qml`、`WifiSubTab.qml`（虚拟化 `ListView` 直绑 `NosdCore.network.wifiList`）与任务栏网络组件；删除旧 `NetworkService.qml` 与 `VPNService.qml` | Rust 单元/mock D-Bus 测试 + 隔离验证 0 `nmcli` 进程 + Wi-Fi 面板首屏 `< 5 ms` + `verify.sh` 网络截图 |
| **2.2** | `feat(nosd-daemon): replace BlueZ/bluetoothctl wrapper with native D-Bus bluetooth module` | 实现 `nosd-daemon::bluetooth`（`zbus` `org.bluez` `ObjectManager` + `Agent1` 配对 + RSSI + `/dev/rfkill` + auto-connect）；切换 `BluetoothPanel`/`BluetoothSubTab`/Bar 蓝牙组件直绑 `NosdCore.bluetooth`；删除旧 `BluetoothService.qml` 与 `BluetoothRssi.qml` | `cargo test` + `lint.sh` + `verify.sh` 蓝牙面板与设置页截图 |
| **2.3** | `feat(nosd-daemon): native Niri/Sway socket state machine and drop legacy compositors` | 实现 `nosd-daemon::compositor`（直连 `$NIRI_SOCKET` / `$SWAYSOCK` 增量维护 `workspaces`/`windows`/`outputs`/`keyboardLayouts`/`overviewActive`）；将 `Dock`、`Taskbar`、`Workspace`、`ActiveWindow`、`Overview`、`Background` 直连 `NosdCore.compositor`；删除旧 `CompositorService` 及 4 套废弃合成器（Hyprland/Labwc/Mango/ExtWorkspace） | `cargo test`（事件流重放单测）+ 无头 Sway `verify.sh` 全绿 + 嵌套 Niri 实测 0 `niri msg` fork、窗口同步 `< 1 ms` |
| **2.4** | `feat(nosd-daemon): native /proc, hwmon and statvfs sysstat replacing SystemStatService` | 实现 `nosd-daemon::sysstat`（复用 fd + 缓存精确 `hwmon` 路径 + `rustix::fs::statvfs` + 环形历史推送到 `NosdRingSeries`）；切换 `SystemMonitor`、`SystemMonitorCard`、`SystemStatsPanel`、`NGraph` 直绑 `NosdCore.sysstat`；删除 1,506 行 `SystemStatService.qml` 与 `dfShell` | `cargo test` + benchmark 单次采样 `< 50 μs` + 0 `df`/`sh` 子进程 + `verify.sh` 系统监控截图 |
| **2.5** | `feat(nosd-daemon): migrate brightness, lockkeys, battery, power, host and built-in UDisks2 storage` | 实现 `nosd-daemon::hardware`（backlight `inotify`/`login1` + 异步 DDC、LockKeys、UPower 电池、PowerProfiles、Login1 电源会话、HostInfo、以及承接 `usb-drive-manager` 的原生 `UDisks2` D-Bus）；新增内置 `UsbDrive` 挂件；删除对应旧 QML Service | `cargo test` + `lint.sh` + 0 `udevadm`/`lsblk`/`brightnessctl`/`loginctl` 子进程 + `verify.sh` 亮度/电源/OSD 截图 |

---

### Phase 3：图像管线 / 搜索 / `4A` 剪贴板与频谱 / 配置迁移 / `3B` 彻底大清洗（6 Commits）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **3.1** | `feat(nosd-daemon): native wallpaper inotify index, multithread image cache and theme pipeline` | 实现 `nosd-daemon::imaging`（壁纸目录 `inotify` 索引 + 多线程 Rust 缩略图/预模糊/通知图标缓存原子落盘 + 内嵌 `nosd-theme` 配色模板渲染）；切换 `WallpaperPanel`、`Background`、`Overview`、`LockScreen`、`ColorScheme` 直连 `NosdCore.wallpaper/theme`；彻底删除 `ImageCacheService.qml`（含 31 处子进程、`Qt.createQmlObject` 与隐藏 `PanelWindow`）、`WallpaperService.qml`、`TemplateRegistry/Processor.qml` | `cargo test` + 273 图索引 `< 10 ms` + 0 ImageMagick 依赖 + `verify.sh` 壁纸/锁屏/明暗主题切换截图 |
| **3.2** | `feat(nosd-daemon): native nucleo search engine for launcher apps, settings and emoji` | 实现 `nosd-daemon::search`（XDG `.desktop` 并行索引 + `settings-search-index.json` + `emoji.json` + `nucleo-matcher` Top-K）；切换 `LauncherModel`、`ApplicationsProvider`、`SettingsProvider`、`EmojiProvider`、`WindowsProvider` 直绑 `NosdCore.search`；内置 `OverviewTypeToSearch.qml` 承接原 `niri-overview-launcher`；删除 `FuzzySort.qml`、`EmojiService.qml`、`SettingsSearchService.qml`、`LauncherProviderRegistry.qml` | `cargo test` + 搜索延迟 `< 0.5 ms` + `verify.sh --scenes launcher,launcher-search` 全绿 |
| **3.3** | `feat(nosd-daemon): native Wayland data-control clipboard replacing wl-paste and cliphist` | 实现 `nosd-daemon::clipboard`（`ext_data_control` / `zwlr_data_control` 事件驱动采集、去重、智能类型分类、图片异步缩略图、持久化与写入）；切换 `ClipboardProvider` 与 `ClipboardPreview` 直绑 `NosdCore.clipboard`；全仓替换 `wl-copy` `execDetached` 为 `NosdCore.clipboard.copyText(...)`；删除旧 `ClipboardService.qml` | `cargo test` + 隔离 Wayland 实测复制/粘贴文本与图片 + 0 `wl-paste`/`cliphist`/`wl-copy` 进程 |
| **3.4** | `feat(nosd-daemon): native PipeWire-Pulse FFT spectrum plus media, notifications, calendar and weather` | 实现 `nosd-daemon::spectrum`（纯 Safe Rust直连 `pulse/native` + Radix-2 FFT + Monstercat + 严格双重门控，干掉 `cava`）；同时收口 MPRIS/Audio 同步、Notification 历史持久化与规则引擎、天气异步拉取（消灭 QML `XMLHttpRequest`）、内嵌 EDS/iCal 日历与字体枚举；删除对应旧 QML Services | `cargo test`（含纯 Rust FFT 与静默休眠单测）+ 0 `cava`/`fc-list`/`wpctl` 轮询 + `verify.sh` 媒体/通知/日历截图 |
| **3.5** | `feat(nosd-daemon): migrate all 52 settings migrations, config I/O and trimmed icon table to Rust` | 将 `Commons/Migrations/Migration27..85.qml` 全部迁入 `nosd-daemon::config::migrations`（带完整旧配置升级单测）+ 原子配置写盘与 `inotify` 热重载；删除 52 个 `Migration*.qml`；构建期精简 6,207 行 `IconsTabler.qml`；翻译字典由 `NosdCore.i18n` 统一供给 | `cargo test`（覆盖多版本旧 `settings.json` 迁移）+ `check-settings-keys.py` 全绿 |
| **3.6** | `refactor(nosdshell): remove Noctalia plugin framework, legacy Services and dead fallbacks` | 按 `3B` 彻底清理：`PluginService.qml`、`PluginRegistry.qml`、`Assets/Plugins/`、`Modules/Panels/Plugins/`、`Tabs/Plugins/`、`PluginPanelSlot`、`ProgramCheckerService.qml`、残余旧回退分支与设置死键（配合 Rust 迁移删除废弃键） | `Scripts/dev/lint.sh` 全仓 0 错误 + `verify.sh` 全场景无回归 |

---

### Phase 4：`2A` QML 纯渲染层极致瘦身与内存/GPU 破界（3 Commits）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **4.1** | `perf(nosdshell): lazy-load all 16 MainScreen panels and unload SettingsModuleView after idle` | `MainScreen.qml` 16 个 Panel 全改真按需 `Loader`；`ControlCenterPanel.qml` 移除永久 `keepContentAlive: true`，改关闭后 15s 惰性卸载 `SettingsModuleView` + 触发 `gc()`；`WallpaperPanel` 关闭即卸载 | `verify.sh` 全面板开合 + `bench.sh` 验证 `startup_ms` 降至 `< 600 ms`、开关设置后内存回落 |
| **4.2** | `perf(nosdshell): virtualize dynamic lists with ListView/GridView over NosdListModel` | 将蓝牙设备列表、通知历史、壁纸网格、剪贴板列表、设置长列表中的 `Repeater` 替换为虚拟化 `ListView` / `GridView` 直绑 `NosdListModel` | `lint.sh` + `verify.sh` 截图与滚动/布局逐项对照 `DESIGN.md` |
| **4.3** | `perf(nosdshell): eliminate redundant fullscreen FBO layers and audit Image sourceSize` | 清理 `AllBackgrounds.qml` 未激活分支全屏 `layer.enabled: true`；优化 `DockContent.qml`/`Taskbar.qml` 静态图标常驻 `MultiEffect`；全仓 `Image` 审计补齐 `sourceSize` | `verify.sh` + `motion.sh` 动效曲线无回归 + `bench.sh` 实测 `idle_pss_mb` 达标 |

---

### Phase 5：Guix 打包瘦身 + 全量基准验收 + 文档同步收口（3 Commits）

| Commit | 拟定 Commit 标题 | 精确改动范围 | 独立验证门禁 |
| :--- | :--- | :--- | :--- |
| **5.1** | `build(nosd): drop obsolete CLI dependencies and sync Guix packages and rust-crates` | 精简 `modules/monorepo/packages/nosd.scm`（移除约 18 个废弃 CLI 输入、下线旧三工具包并切换至 `nosd-daemon` + `nosd-qml-bridge`）；完整同步 `rust-crates.scm`；清理旧 `tools/` 目录 | `guix build -L modules` 实打 `nosd-daemon`、`nosd-qml-bridge`、`nosdshell` 全绿 + 闭包体积对比记录 |
| **5.2** | `test(nosdshell): run full verify, nested-niri and 3-round bench acceptance suite` | 跑全仓 `lint.sh`、全场景 `verify.sh`（明/暗、时尚/高效、四向停靠、模糊开/关）、`Scripts/test/niri/` 嵌套 Niri 验证、3 轮 `bench.sh` 中位数对比基线；修正验收中发现的任何回归 | 全绿，产出完整实测数据对比表 |
| **5.3** | `docs(nosd): update DESIGN.md, AGENTS.md, TOOLS.md and CHANGELOG for Rust core architecture` | 同步 `docs/nosd/shell/DESIGN.md`（§4 工具与守护进程、§6.1 移除清单）、`packages/nosdshell/AGENTS.md`、`docs/nosd/shell/TOOLS.md`、`CHANGELOG.md`；将本计划文档标记为已实施并附上最终实测数字 | `python3 tooling/check-docs.py` + 根 `just check` 全绿 |

---

## 5. 风险矩阵与防控措施

| 风险项 | 潜在影响 | 预防与兜底方案 |
| :--- | :--- | :--- |
| **Qt6 6.12 插件 ABI 与 Guix 环境匹配** | `libnosd_qml_bridge.so` 与 `quickshell-nosd` 若链接不同版本 `qtdeclarative` 会加载失败 | `nosd-qml-bridge` 在 `nosd.scm` 中与 `quickshell-nosd-git` 共享同一 `qtbase`/`qtdeclarative` 输入；开发期 `just tools` 走与 `just build` 相同的 `GUIX_CHANNEL_LOCK` |
| **CBOR 跨语言编解码细节差异** | `int64` / `double` / `null` / 空 map 在 Rust ↔ `QCborStreamReader` 间映射错位 | 在 `bridge/` C++ 单元测试中直接内嵌与 `nosd-protocol` 共享的 golden CBOR 测试向量，双向往返断言 100% 字节级一致 |
| **隔离验证环境缺少真实系统服务** | 无头 Sway 中无 NetworkManager / BlueZ / UDisks2 / `pulse/native`，若未优雅降级会导致 daemon 退出或刷屏 | `nosd-daemon` 每个系统模块启动时探测总线/套接字可用性，缺失即进入 `available = false` 静默待机态（仅输出 1 条 info 日志），保证 `verify.sh`/`bench.sh` 零报错 |
| **3B 删除插件与旧合成器触发设置键 lint** | `check-settings-keys.py` 会报 `no reader` 错误 | 在 Commit 3.5/3.6 同步通过 Rust 迁移移除废弃设置键，并按 `AGENTS.md` 规则更新 `Settings` schema 与 `DESIGN.md §6.1`，确保每步 `lint.sh` 零错 |
| **PipeWire-Pulse native 协议复杂度** | 自行手写完整 Pulse 协议容易遗漏认证/版本兼容边界 | `spectrum` 模块仅实现最小子集（`AUTH` + `SET_CLIENT_NAME` + `CREATE_RECORD_STREAM` + `DELETE_STREAM`，约 350–450 行 Safe Rust），并在本机实跑 `pipewire-pulse 1.6.8` 抓包验证；同时内置防重连风暴退避 |
| **QML 懒加载引发的瞬时首帧闪烁或焦点丢失** | 首次打开面板或关闭重开时尺寸/blur 区域错位 | 严格遵循 `quickshell-qml-development` 技能与 `NSurfaceRegion` 契约，每个 UI Phase 后用 `verify.sh` + `motion.sh` 逐帧视觉验收 |

---

## 6. 总体验收标准（Definition of Done）

1. **性能硬指标全部达标**：
   - 空载 CPU `< 0.05%`（实机 `bench.sh` 与隔离 Niri 均达标）；
   - Wi-Fi 列表打开→首屏 `< 5 ms`，Niri 窗口同步 `< 1 ms`，启动器搜索 `< 0.5 ms`，SysStat 单次采样 `< 50 μs`；
   - 常驻子进程只剩 **1 个 `nosd-daemon`**，0 轮询 fork，0 `cava`/`nmcli`/`bluetoothctl`/`wl-paste`/`cliphist`/`udevadm`/`dfShell`；
   - 常驻总内存 `~90–140 MB RSS`（0 Swap），`startup_ms < 600 ms`，`panel_toggle_ms < 30 ms`。
2. **代码与安全底线**：
   - Rust workspace 全线 `#![forbid(unsafe_code)]`，`cargo test` / `cargo clippy -- -D warnings` 全绿；
   - C++ `bridge/` 零业务逻辑、有界帧校验、`ctest` 全绿；
   - 全仓 `Scripts/dev/lint.sh` 0 错误、`verify.sh` 全场景截图通过、根 `just check` 全绿、`guix build -L modules` 全绿。
3. **提交与文档交付**：
   - 26 个原子 commit 历史清晰，每条可独立回滚；文档（`DESIGN.md` / `AGENTS.md` / `TOOLS.md` / `CHANGELOG.md`）与代码现状 100% 一致；本地合并前保持不 push、不发版、不触碰宿主正在运行的桌面。

---

## 7. 历史测量（修复前，`3c740b38`）

以下保留当时报告的数值与检查结果，不代表修复后的重新验收。该版的 RSS、PSS 和 Swap 只覆盖 shell 主进程，不包括守护进程。

> **口径说明**：除注明外，本表所有 Phase 0 / Phase 5.2 对比数字均来自**隔离无头 Sway + Mesa llvmpipe 软件渲染**的 `Scripts/test/bench.sh`（3 轮中位数，空闲窗口默认 5 s）或同环境的独立测量，不是宿主 Niri + 真实 GPU 的读数。llvmpipe 下绝对启动与渲染值偏悲观，相对变化用于回归对比；§2.1 / §2.3 的宿主机 Niri 基线来自不同采样环境，不可与本表混比。Phase 5.2 三轮 `bench.sh` 逐轮读数：`idle_cpu_pct` 0.15 / 0.15 / 0.16，`startup_ms` 1323 / 1297 / 1520，`panel_toggle_ms` 231 / 216 / 194，`idle_rss_mb` 242.7 / 246.5 / 245.2，`idle_pss_mb` 179.8 / 183.6 / 181.8，`idle_tree_cpu_pct` 0.39 / 0.45 / 0.46。

### 7.1 隔离无头 Sway `bench.sh`（3 轮中位数）

| 指标 | Phase 0 基线 | Phase 5.2 实测 | 变化 |
|---|---|---|---|
| `idle_cpu_pct` | 1.64% | **0.15%** | -90.9%（约 10.9× 下降） |
| `idle_tree_cpu_pct` | — | **0.45%** | — |
| `idle_rss_mb` | 628.8–659.6 MB | **245.2 MB** | -384 至 -414 MB（-61% 至 -63%） |
| `idle_pss_mb` | 522.0–552.8 MB | **181.8 MB** | -340 至 -371 MB（-65% 至 -67%；软件 llvmpipe 渲染器下） |
| `idle_swap_mb` | — | **0.0 MB** | — |
| `startup_ms` | 1637 ms | **1323 ms** | -19.2%（llvmpipe 环境；启动静止态常驻面板实例 0/15） |
| `panel_toggle_ms` | 234 ms | **216 ms** | — |
| `child_proc_count` | 3+（`nmcli` / `sh` / `udevadm` / `cava` / `dfShell`） | **1**（采样看见 `nosd-daemon`，不构成零 fork 证明） | — |
| `qml_warn_count` | — | **0** | — |

### 7.2 `nosd-daemon` 独立资源与延迟（隔离实测）

| 项目 | 实测值 |
|---|---|
| 空载 `VmRSS` | **14.7 MiB**（`VmSwap=0`） |
| 活跃查询后 `VmRSS` | **15.8 MiB** |
| `nosdctl` 端到端中位数延迟（含 1.23 ms CLI 进程启动） | `core.ping` **1.58 ms**；`search.query` **1.67 ms**（净查询+IPC ~0.44 ms）；`sysstat` 首条快照 **1.65 ms** |

### 7.3 规模与打包瘦身

| 项目 | 之前 | 之后 | 变化 |
|---|---|---|---|
| `lint.sh` 覆盖文件（QML/JS） | 489+ | **414** | — |
| `IconsTabler.qml` | 6,206 行（209 KB） | **615 行（19 KB）** | -90.8% |
| 清理项 | — | 52 个 QML 迁移文件 + 整个插件框架 + `tools/` 三个旧包 | — |
| Guix 闭包（`guix size nosdshell`） | 3294.3 MiB / 562 项 | **3177.8 MiB / 535 项** | -116.5 MiB，-27 项 |
| Guix 输入 / wrapper `PATH` | — | 移除 16 项废弃输入/wrapper `PATH`（含 `nmcli`、`bluetoothctl`、`brightnessctl`、`cava`、`cliphist`、`wl-clipboard`、`convert`、`fc-list`、`elogind-inhibit`、`python3`、`which` 等） | — |

### 7.4 代码质量与全量门禁

| 检查项 | 结果 |
|---|---|
| Rust workspace | 全线 `#![forbid(unsafe_code)]` |
| `cargo test --offline --locked --workspace` | **346 passed / 0 failed / 1 ignored**（3 连跑全绿） |
| `cargo clippy --workspace --all-targets -- -D warnings` | **0 error / 0 warning**（0 新增 `#[allow]`） |
| Qt6 C++ 桥 `Nosd.Core 1.0` CTest | **4/4 passed** |
| 全仓 `Scripts/dev/lint.sh` | **414 files / 0 errors** |
| 隔离无头 Sway `verify.sh` 全矩阵 | 深色全场景、浅色、高效/时尚四向停靠、关闭模糊、`notification-cache`、`dark-mode-system` 全部 **0 FAIL** |
| 隔离 `motion.sh` | **19/19** `monotonic:true` |
| 隔离嵌套 Niri 协议链验证 | 通过（`compositor.state backend="niri"`，隔离 `niri msg` fork = **0**） |
| `guix build -L modules nosd-daemon nosd-qml-bridge nosdshell` | 全绿 |

### 7.5 诚实备注

- 宿主机真实 GPU + 宿主 Niri 的空载 CPU/内存本次未在不触碰宿主桌面的约束下复测；合入并切换宿主会话后可再补充实机复测数。
- 本表对比均为隔离无头 Sway（llvmpipe）口径；与 §2.1 的宿主 Niri 基线不可直接相减或混比。

## 8. 复核与修订记录（2026-12-31）

**结论：有实际改善，但不能签收 100×。** 最初审查范围是 `ab4d1ced..3c740b38`（32 个提交、529 个文件）。以下对照使用 `ab4d1ced` 与修复后 `90a49879`，不改动 §6 的目标。32 个原提交均有签名，其中 19 个缺少正文；不通过改写历史补造测量记录。

### 8.1 同条件重测

两个检出各构建对应工具，使用同一份含 `7c549267` 的 `Scripts/test/bench.sh`，以 `NOSD_BENCH_REPO` 指定各自的 shell 目录。运行环境为 1920×1080 隔离无头 Sway、pixman + llvmpipe、私有会话总线、无系统总线。`NOSD_BENCH_IDLE_WINDOW=25`，每版各预热一次后按旧新、新旧、旧新交错计量，每项取三轮中位数。RSS 为进程求和，可能重复计算共享页，PSS 按使用者分摊；采样器按 KiB 除以 1024，单位为 MiB。

| 指标 | 原版三轮 | 修复后三轮 | 中位数变化 |
|---|---|---|---|
| 整树空闲 CPU（%） | 82.52 / 91.36 / 89.11 | 0.14 / 0.13 / 0.18 | 89.11 → 0.14，仍高于 0.05 |
| 整树 RSS（MiB） | 928.3 / 1003.0 / 972.6 | 440.6 / 450.1 / 450.6 | 972.6 → 450.1，下降 53.7%，未达标 |
| 整树 PSS（MiB） | 789.1 / 860.2 / 826.5 | 336.4 / 341.5 / 341.4 | 826.5 → 341.4，下降 58.7% |
| 启动（ms） | 2072 / 2079 / 1904 | 2010 / 1661 / 1858 | 2072 → 1858，下降 10.3%，未达标 |
| 启动器切换（ms） | 394 / 441 / 530 | 449 / 377 / 294 | 441 → 377，下降 14.5%，未达标 |
| 采样到的最大存活子进程数 | 2 / 2 / 2 | 1 / 1 / 1 | 修复后只看见 `nosd-daemon` |
| 空闲窗口 QML 警告 | 39 / 39 / 39 | 0 / 0 / 0 | 非启动全过程日志 |

- 两侧整树 Swap 均为 0。原版在缺少 NetworkManager 的情况下每轮日志出现 17–18 次 `nmcli monitor` 重启；软件渲染也放大持续重绘的成本。这是降级环境结果，不能外推到正常桌面或将比值当作整体性能倍数。
- `startup_ms` 截止第二条就绪日志，`panel_toggle_ms` 从调用 `qs ipc` 到首次抓到画面变化，包含客户端与截图开销，不等同于纯绘制延迟。两次测量的面板区间有重叠。单次子进程快照不能证明零短时 fork。
- 单独启动 release 守护进程，隔离合成器中无订阅时各观察 8 秒，CPU 从 0.231% 降至 0.006%。配置监听的调度次数从 828 次降至 0 次；合成器、频谱和天气等监听不再为检查退出标志而周期唤醒。此项不含 QML 进程。

### 8.2 按原验收对象核对

| 计划 | 核验结果 |
|---|---|
| 0、1：基准、协议与桥 | 守护进程和 Qt 桥已接入；重连同版本快照与同步信号读旧数据已修，CTest 4/4。`bridge/src` 约 2200 行，超过原 1200 行预算。jemalloc 参数在前期对照中未显示稳定收益，未写入 wrapper。 |
| 2：系统状态 | 合成器与网络走原生通道。`Sampler::sample_all` 使用真实 `/proc`、`/sys`，预热 20 次后 1000 次中位数 **292.54 μs**、P95 **336.46 μs**，未达到 `<50 μs`。无真实 AP 首屏和 Niri 事件到界面耗时，不能用 CLI 往返或模拟事件替代。 |
| 3：搜索、成像 | release `release_benchmark_query_latency_under_budget` 的 9 组热查询每组 100 次，最慢中位数 280 μs、最高 P95 353 μs，满足内核热查询目标，不含 UI。实际是自有匹配器，非 `nucleo-matcher`。273 个 PNG 文件、每轮新建 `WallpaperIndex`，扫描 2.957 / 2.833 / 1.769 ms；不含解码与纹理上传。 |
| 3：配置、剪贴板、媒体 | 默认及禁用时不记录外部或显式复制，启用时文本和图片均可入库。延后连接保留 v85 原文件，恢复后升至 v87；v99 原样只读。断连修改经 IPC 读回磁盘并重启确认。v36/44/46/47/49 不重放旧缓存删除和 PAM 文件操作，只报告跳过。MPRIS、音量控制及部分主题编排仍在 QML；移除了空闲时固定间隔的 `wpctl`、播放器和回收站轮询，不等于所有服务都已迁完。 |
| 4、5：界面、打包和验收 | 按需加载与列表虚拟化已落地，不是所有列表都直绑 `NosdListModel`。实际 Guix 包保留了 `find`、`fastfetch`、`dbus-send` 和 `procps` 等有调用方的依赖。三个开发包已构建；本轮未对宿主 Niri、真实 GPU、蓝牙配对和存储挂载作现场验收。 |

内核采样与索引测量使用 `7c549267` 对应的 release 源码，本轮未改动这两处算法。`cargo test --locked --offline --workspace -- --test-threads=22` 为 360 通过、0 失败、1 忽略；在私有 PipeWire-Pulse 追加运行该握手用例，实收 882 个静音样本。Clippy `-D warnings`、根 `just check`、`just check nosd` 和 QML 全量 lint 通过。宿主真实工作负载及完整体验目标仍需另行验证。
