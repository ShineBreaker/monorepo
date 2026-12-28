# 规范化任务池

## 状态说明

- `待确认` 需要产品决定、真实桌面或外部服务，不能在当前自动校验中闭环。
- `待处理` 可安全实施，但尚未完成迁移与验证。
- `部分完成` 已落地其中的独立子项；剩余工作仍可单独追踪。
- `已完成` 已有提交与验证凭据。
- `真机受限` 已有实现和测试，本环境无法完成规格要求的实机验收。

## 任务

| 编号 | 状态 | 发现 | 处理方向 |
| --- | --- | --- | --- |
| B01 | 已完成 | 主工作区有一组未提交的 launch URL 同步/凭据重连改动；隔离分支已完整带入并通过基线校验 | 用户指示回写后，逐文件比对确认主工作区改动已包含在 `a58ea5b`，以 stash 移除并 `git merge --ff-only` 快进到 `635eb47`，主工作区干净 |
| B02 | 已完成 | `src/main.rs` 将凭据监视、配置重载、桥状态、CLI 和 GTK 应用生命周期放在一起，职责过宽 | 已提取到 `src/file_watch.rs`，保留 200ms 合并、路径匹配和失败态重连语义；`just code-verify` 通过 |
| B03 | 已完成 | `dsh-glance/plugins/dsh-glance-plugin/lib/config-file.js` 的 `atomicWrite` 与 `bot-glance` 的 Rust 私有文件原子写重复实现 | 保持跨语言各自实现；新增 `apps/agents/bot-glance/scripts/check-private-write-contract.mjs` 把 3 处写入的独占创建、0600、落盘、rename 与失败清理固定为机器约束，并接入 `just code-arch`/`code-verify`；DSH 配置文件变化也触发 bot-glance 门禁 |
| B04 | 已完成 | 规格 §4.7 定义托盘 `Event(2, clicked)` 展开快捷输入、`Event(5, clicked)` 退出；`src/tray.rs` 的菜单 id 需要核对是否一致 | 已核对 id 一致，提取动作分发纯函数并新增测试固定 id 2/5 的语义；D-Bus 方法入口仍调用同一分发函数 |
| B05 | 待处理 | 桌宠子系统分项验收记录较多，而 git 历史合并为单条 `feat(pet)` 提交 | 仅记录不一致；如后续需要拆分子提交，另立迁移任务 |
| B06 | 已完成 | 仓库代码已覆盖全部核心功能，原有文档未记录 launch URL 插件同步与凭据重连行为 | 追加「当前工程基线」记录插件同步、凭据重连与治理入口 |
| B07 | 部分完成 | 毛玻璃、主窗口、悬浮窗与桌宠的真机截图、内存、CPU、WebGL/WebKit 沙箱与 niri 层行为需要真实 Wayland 与 DSH 服务 | 已在真实 niri + `dsh web` 上执行 `just test-live`：15 项通过（主窗口 5 项与悬浮窗 `live_widget`），19 张截图落 `target/live-shots/`；9 项 `live_pet_*` 因本机无 `BOT_GLANCE_TEST_PET_ASSETS` 素材目录如实跳过，内存/CPU 与手工指针输入未做新测量。运行前需把注入的 `GUIX_LOCPATH` 收敛为 `~/.guix-home/profile/lib/locale`，否则 bwrap 会在符号链接挂载点失败 |
| B08 | 已完成 | Guix 打包与脱离 shell 运行未在本轮验证 | `just pkg-build` 成功，产物路径为 `/gnu/store/85miw065d9xzxcj83gd0577hzr2w1r7r-bot-glance-0.1.0`；在普通环境 `--status` 有输出；包内插件只含运行时文件 |
| B09 | 已完成首轮 | `src/pet/mod.rs`（约 6350 行）、`src/dsh_client.rs`（约 4150 行）与 `src/pet/watch.rs`（约 3300 行）超过单一模块的可读尺度 | Deletion Test 后只迁移可独立封装的会话四态折叠器到 `src/session_tracker.rs`（213 行并纳入边界检查）；其余大文件主要是 GTK 胶水与已解耦观察者，不机械拆分 |
| B10 | 已完成 | 缺少机器可执行的模块边界检查；当前只有 clippy lint 和单元测试 | 新增 `just code-arch` 与边界检查脚本，约束 11 个领域模块（含后续加入的 `session_tracker.rs`）不反向依赖 GTK、WebKit、主窗口、悬浮组件或托盘；已接入 `just code-verify` |
| B11 | 已完成 | 配置字段校验分散在 Rust `config.rs` 与 JS `schema.js` | 新增契约测试比对 Rust 默认配置文本与 JS schema，并覆盖 26 个字段的默认值、边界与关键字符串校验；热生效标记仍由浏览器 UI 测试覆盖 |
| B12 | 已完成 | `src/auth.rs` 的 cookie 名 authority 规则与 launch URL 校验是凭据核心，但部分私有辅助函数通过模块内测试覆盖 | 逐项核对已有 17 项 auth 测试，已覆盖命名、authority 绑定、Set-Cookie、启动行、URL 拒绝、文件权限、并发写与脱敏；未增加重复测试，后续拆分时原样迁移这些测试 |
| B13 | 已完成 | Rust 默认配置文本写 `dsh.url = "http://127.0.0.1:3080"`，加载后补尾斜杠；插件默认值保持不带斜杠，设置页保存不补斜杠 | 用户决定统一为带尾斜杠形态：Rust `DEFAULT_CONFIG` 与 JS 默认值加 `/`，新增 `normalizeDshUrl` 在 `configFromDocument`/`mergeSubmittedConfig` 出口规范化，与 `parse_base_url` 运行时形态一致；契约、handler、config-file 测试固定该形态 |
| B14 | 已完成 | `tooling/release.py` 的 `bot-glance` 分支漏同步 `plugins/bot-glance-dsbot-plugin/package.json`，发版校验会失败回滚 | 补齐四处版本文件同步并加单测；`python3 tooling/release.py bot-glance 1.3.3 --dry-run` 现覆盖 `Cargo.toml`、两个插件 `package.json`、`Cargo.lock` 与 `CHANGELOG.md` |
| B15 | 已完成 | `bot-glance` 单体二进制同时承载桌宠、GTK 设置中心、WebKit 主窗与 TUI，且旧命名混用 | 阶段 1 已落地：`apps/agents/bot-glance/` Cargo Workspace（`bot-glance-core` + `bot-glance` + 三个 `plugins/`），TUI 拆为独立顶层项目 `apps/agents/dsh-tui/`，干净改名与全仓引用同步（CI/Release、Guix、`nosdshell`、skills、`site/`、`.gitattributes`、dependabot、skills-lock）完成；见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) 与 D24/D29 |
| B16 | 部分完成 | 后端能力（Alma、DSH/DS-Bot）未接入统一 Trait 抽象，设置 UI 依赖 DSH 插件的全量配置字段 | 阶段 2 已落地：`bot-glance-core` 的 `BackendAdapter`/`BotClient`/`PluginInstaller` 与 `BackendManager`/`DshBackend`/`AlmaBackend`；原生 GTK4 四页设置中心（后端与插件 / 宠物与形象 / 助手与交互 / 通用）；DSH 插件瘦身为 7 个外观字段 + `launch-url` 同步；Alma 插件零第三方依赖；离线测试与版本检查通过，图形键盘/IME/对比度/热区/截图验收待在虚拟桌面补做 |
| B17 | 部分完成 | Alma 的多 Bot 对话、实时流与插件自动安装尚未接入，取消/审批/聚焦窗口端点待实机核实 | 阶段 3 已落地：`AlmaBackend`（HTTP 控制 + WS `/ws/threads` + Unix Socket 宠物桥）、`bot-glance-alma-plugin`（安装/启停/热刷新 + `pet_notify`/`pet_express` → `PetAction::{Say,Emote,Remind}`）、Quick Prompt 多 Bot 切换；Alma 无 approvals/questions、取消走 WS `stop_generation`、打开 Alma 会话走 `alma://thread/<id>` 桌面深链（D26、D30）；mock HTTP/WS/Unix Socket 单测通过；实机 Alma 服务开关闭环与抓包证据待真机验证 |
| B18 | 部分完成 | TUI 仍与 GTK/WebKit 主程序共用 crate 与 CI 环境，无法独立安装与发版 | 阶段 4 已落地：`apps/agents/dsh-tui/` 独立自包含、零 GUI 依赖，保留 DSH Workspace 与 DS-Bot 能力，独立 `rust` CI 与 `dsh-tui-v` 源码发布 profile；`just ci dsh-tui` 与 dry-run 见集成验收；PTY 冒烟与 `ldd` 依赖树核验待补 |
| B19 | 待处理 | MiniMax Code（`mcode` v0.8.5）无对外本地 Bot HTTP/WS 服务，仅暴露 ACP stdio 与 Plugin Hooks | 阶段 5（后续阶段）：实现 `mcode acp` stdio JSON-RPC 适配与 `~/.minimax/plugins/bot-glance/` Hooks 插件一键安装，作为 ACP 准 Bot 代理；见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) |
| B20 | 已完成 | `bot-glance` 与 `dsh-tui` 尚未在 monorepo 根级矩阵/发布/站点/skills 锁中登记 | 已登记并同步：`project-matrix.toml`（`bot-glance` 为 `rust-desktop` / `dsh-tui` 为 `rust`）、`release.py`（Cargo.toml、Alma manifest、Cargo.lock 六项版本声明、CHANGELOG 共四个更新文件；dsh-tui 两个版本源文件）、`monorepo-ci.yml`、`release.yml`（bot-glance 6 jobs + dsh-tui 4 jobs）、dependabot、`site/`、`skills-lock.json`、根 docs 与 CHANGELOG（D29）；本分支经验证后快进合并回 `main` |
| B21 | 部分完成 | DSH/Alma adapters 已拆为独立 crate，契约抽到 API crate；但 DSH bridge / DS-Bot 服务仍在 core，且应用运行时仍持有 DSH bridge（用于单一 bridge 事件投递） | 本批保持 core 不依赖 adapter；后续只在迁移真实应用调用方时才移动 DSH bridge / DS-Bot 服务，避免只搬文件导致新增转发层或协议行为回归 |
| B22 | 已完成 | 共享黑盒 conformance suite 已从 core 移到 `bot-glance-backend-testkit` | 两个 adapter 的集成测试均复用仅依赖 API 的 Port testkit，固定 Bot backend ID 归属、输入错误保持领域类型、不支持动作的领域错误与重复 shutdown 后事件流关闭；重复 id 注册及 manager subscribe/shutdown 由 core manager 单测覆盖 |
| B23 | 部分完成 | API crate 已定义 adapter-owned schema 字段类型、必填/默认值、未知字段策略与 URL / 非空 / 整数范围约束；Alma 设置 URL 与启动组合均使用共享校验器；扩展设置表单仍未自动生成 | 继续复用现有 schema 校验契约；只有出现真实扩展 adapter 和对应 UI 需求时，再实现不泄漏后端类型的配置展示入口，不新增空壳动态表单框架 |
| B24 | 部分完成 | Quick Prompt、Toast、桌宠会话打开已通过通用 `BackendWindowTarget` / `BackendWindowRouter` 选择 launcher；DSH 前端启动、设置控件和部分运行时重连仍有内置语义，adapter 注册仍静态发生在应用组合入口 | 后续让有桌面目标的 adapter 独立注册 launcher，并保留 DSH frontend / Alma 深链在适配器边界；只有出现动态加载真实需求时才考虑 ABI，不为假想场景建工厂 |

## 完成记录

| 批次 | 内容 | 验证凭据 | 提交 |
| --- | --- | --- | --- |
| 基线 | 从 `4105b41` 建立隔离分支，复制未提交 launch URL 同步与凭据重连改动 | `just code-verify` 通过，345 个 Rust 测试通过、17 个忽略，`node --test plugins/bot-glance-dsh-plugin/test` 9 项通过 | 随首批一起提交 |
| B02 | 提取配置目录文件变化监视为独立模块 | `just code-verify` 通过，迁移后两项监视测试仍在 `file_watch::tests` 下通过 | `a58ea5b` |
| B11 | 固化 Rust 默认配置与 JS schema 的默认值/边界契约 | `node --test plugins/bot-glance-dsh-plugin/test` 44 项通过；`just code-verify` 通过 | `03bc7c8` |
| B10 | 增加机器可执行的领域模块边界检查 | `just code-verify` 通过，现 `code-arch` 报告 11 个领域模块全部符合约束（原批次 10 个，B09 后补入会话折叠器） | `6863ec7` |
| B04 | 固化托盘菜单 id 的动作契约 | `just code-verify` 通过；新增测试后 346 项 Rust 测试通过、17 项忽略 | `abc9fca` |
| B12 | 核实凭据模块契约覆盖完整 | `src/auth.rs` 已有 17 项针对性测试，`just code-verify` 全量通过；本次未增加重复测试 | `abc9fca` 之后无需代码改动，随文档批次记录 |
| B08 | 收窄 Guix 插件安装并验证打包产物 | `just pkg-build` 两次构建，最终成功；产物清单确认插件无 `test/`；普通环境 `--status` 有输出 | `91bd2b3` |
| B09 | 提取会话四态折叠器 | `just code-verify` 通过；迁移后 346 项 Rust 测试通过、17 项忽略，wire 格式变化由现有事件测试检出并修正 | `4d073da` |
| B06 | 追加当前工程基线 | `docs/bot-glance/SPEC.md` 新增 §8，只记录新增能力与校验入口 | `635eb47` |
| B01 | 主工作区回写治理分支 | 主工作区原始改动与 `a58ea5b` 逐文件一致后以 stash 移除；`git merge --ff-only refactor/glance-architecture` 快进到 `635eb47`，`git status --short` 为空 | `635eb47` |
| B13 | 统一 `dsh.url` 保存形态为带尾斜杠基址 | `node --test plugins/bot-glance-dsh-plugin/test` 45 项通过；`just code-verify` 通过（346 项 Rust 测试通过、17 项忽略） | `6f8a676` |
| B07 | 真实 niri + dsh web 上执行主窗口与悬浮窗真机验收 | `just test-live` 退出码 0，15 项通过、0 失败，19 张截图落 `target/live-shots/`；9 项 pet 因无素材目录打印 `skipped` | `a305cb4` |
| B03 | 把私有文件写入契约转为机器检查 | `just code-arch` 通过；把 `config.rs` 的 `mode(0o600)` 改成 `0o644` 时脚本 exit 1，恢复后重新通过；`node --test plugins/bot-glance-dsh-plugin/test` 45 项通过 | 已合入历史 |
| 阶段 0 | 修复 `release.py` 插件版本同步阻塞；对齐 `v1.3.3` 文档并刷新 `debug-main-window` 的 skills 锁哈希；落盘 `bot-glance` 目标架构与分阶段任务（D20–D24） | 单测 20 项通过；`just check`、`just ci bot-glance`、`release.mjs check` 与 `release.py --dry-run` 均通过；仅本地提交，尚未发版 | 随 Phase 0 本地提交 |
| 阶段 1–3 与根级集成 | 拆分后工作区、原生设置中心、Alma 后端与 `dsh-tui` 独立项目及 monorepo 根级注册 | `just check`、workflow 校验（ruby 经 `guix shell`）、`just ci bot-glance`、`just ci dsh-tui`、两份 `tooling/release.py ... --dry-run` 见本分支集成验收；图形验收、Alma 真机闭环、dsh-tui PTY 冒烟与 `ldd` 待补 | 随 `feat/bot-glance-integration` 本地提交 |
