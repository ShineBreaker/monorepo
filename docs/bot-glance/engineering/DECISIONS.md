# 架构决策记录

| 编号 | 决策 | 状态 | 理由与验证 |
| --- | --- | --- | --- |
| D1 | 在 `/tmp/dsh-glance-architecture` 的 `refactor/glance-architecture` 分支执行治理，主工作区保持不变 | 已执行 | 满足隔离 worktree 要求；主工作区已有的 launch URL 功能完整复制到隔离分支后再开始改动 |
| D2 | 基线包含主工作区未提交的 launch URL 自动同步与凭据变更重连改动 | 已执行 | 这些改动与 DSH 源快照中的 `webserver/entry-url` 契约一致，且基线校验已通过 |
| D3 | 配置规则保持 Rust 与 JavaScript 两侧实现，不抽取跨语言共享代码 | 维持 | 两侧运行环境不同，项目约定纯 JS 无构建；用逐字段契约测试约束，而非引入共享运行时 |
| D4 | 不将 `references/`、真机截图或本地凭据纳入提交 | 维持 | 遵循 `AGENTS.md` 与 `docs/dsh-glance/SPEC.md` 的隐私与构建源边界 |
| D5 | 仅对已由规格定义且可自动验证的偏差做本轮迁移；需要 DSH 实例、真实桌面或产品决定的事项记入任务池 | 维持 | 避免以猜测替代真实契约，保证每批改动都有可复现的验证检查点 |
| D6 | 把 `main.rs` 的配置目录监视迁移到 `file_watch.rs`，两个回调由应用层注入 | 已执行 | 监视器仍只在 UI 线程创建与持有；事件筛选、200ms 合并和失败态重连的原有语义由迁移后的两项测试覆盖。验证：`just code-verify` 通过，345 项 Rust 测试通过、17 项忽略 |
| D7 | 使用 Node 契约测试直接读取 Rust `DEFAULT_CONFIG` 文本，与 JS schema 逐字段比对 | 已执行 | 避免引入跨语言构建步骤；默认值文本按 Rust 加载前形态比较，数值边界由 schema 自身逐字段验证。验证：新增 `config-contract.test.mjs`，2 项通过 |
| D8 | 用文本引用检查脚本执行领域模块边界，并纳入 `just code-verify` | 已执行 | 当前 Rust 项目是单 crate 二进制，先用低误报的依赖引用检查防止 UI 依赖回流；脚本随模块清单显式维护。验证：`just code-arch` 通过，向 `config.rs` 临时注入 `gtk4::` 后脚本按预期失败（exit 1），全量校验随后重新通过 |
| D9 | 把托盘菜单动作分发提取为纯函数，用测试固定规格中的 id 2 和 5 | 已执行 | 直接在测试里构造 `DBusMethodInvocation` 会增加无价值的绑定层复杂度；纯函数由真实 D-Bus 入口和测试共用，契约不变。验证：`just code-verify` 通过，346 项 Rust 测试通过、17 项忽略 |
| D10 | 凭据模块只补文档、不重复增加测试 | 已执行 | `src/auth.rs` 已有覆盖 cookie 名、authority、Set-Cookie、启动行、URL 校验、权限、并发写和日志脱敏的 17 项测试；再加同语义测试会增加维护面而不增加保障 |
| D11 | Guix 插件安装按 `package.json` 白名单安装运行时文件 | 已执行 | `copy-recursively` 会把整个 `test/` 目录带进 `/share`，与已声明的 `files` 白名单冲突；改为显式复制 `cordis.patch.yml`、`package.json` 与 `lib/*.js`。验证：重建成功，产物清单无测试文件 |
| D12 | 只提取 DSH 会话四态折叠器，不机械拆分 `pet/mod.rs` | 已执行 | Deletion Test 显示折叠器有独立状态与测试，删除会把四态规则扩散回网络层；`pet/mod.rs` 是 GTK 生命周期胶水，拆分会增加转发层。验证：迁移后全量测试通过，新模块纳入边界脚本 |
| D13 | 规格只追加“当前工程基线”，不重写原有功能章节 | 已执行 | 原有功能章节的提交与验收证据已经固定；把新增能力放在独立章节可以保留原有事实链。验证：`docs/dsh-glance/SPEC.md` §8 已记录插件同步、凭据重连与当前校验入口 |
| D14 | `dsh.url` 统一保存为带尾斜杠的基址，设置页读出与写回都规范化到这一形态 | 已执行 | Rust 加载时已由 `parse_base_url` 强制该形态，设置页沿用后文件、GET 响应与运行时三处一致；被否决的方案是反过来让 Rust 去掉尾斜杠，那会改变基址拼接语义。验证：契约、handler、config-file 测试固定该形态，`node --test` 45 项通过，`just code-verify` 通过 |
| D15 | 主工作区通过 `--ff-only` 快进接收治理分支 | 已执行 | 主工作区的未提交改动先与 `a58ea5b` 逐文件比对确认等价，再以 stash 移除并快进合并到 `635eb47`；不产生合并提交，历史保持线性 |
| D16 | 真机测试前收敛注入的 `GUIX_LOCPATH`，不改 `justfile` | 已执行 | 用户 shell 注入了含 `…-profile/lib/locale` 符号链接的 `GUIX_LOCPATH`，WebKit 的 bwrap 在该挂载点失败并让测试进程收到 signal 5；只给本次测试进程设 `GUIX_LOCPATH=$HOME/.guix-home/profile/lib/locale` 后成功，不把一次性的环境注入固化进项目脚本。验证：`just test-live` 退出码 0，15 项通过、0 失败 |
| D17 | 私有文件写入的共同语义用契约脚本检查，不合并跨语言实现 | 已执行 | Rust 配置、Rust 凭据与 JS 配置各跑在不同运行时，强行共享原子写会引入跨进程构建或脚本依赖；把独占创建、0600、落盘后 rename、失败清理这四项语义固定为可执行约束，保留各自的局部实现。验证：`scripts/check-private-write-contract.mjs` 接入 `just code-arch`，负向样例把 0600 改成 0644 后 exit 1 |
| D18 | 发版采用 SemVer 2.0.0 与附注 tag（并入 monorepo 后带项目名前缀，`dsh-glance-vX.Y.Z`），Cargo.toml 为唯一版本事实源，由 `scripts/release.mjs` 同步插件 package.json 与 Cargo.lock 并抽取 changelog release notes | 已执行 | 插件随主程序同版本发布，不设独立 semver；被否决的方案是继续依赖 Guix 的 CI 门禁与只发源码 tag，前者会挡住普通发行版构建。CI 在 ubuntu-26.04 的系统依赖上跑 `just code-verify` / `just test-plugin`，tag 流水线用 Ubuntu 26.04 与 Fedora 44 容器产出源码包、.deb、.rpm 与 AppImage。验证：v1.0.0 本地 `just code-verify`（405 passed / 17 ignored）、`just test-plugin`（83 passed）、Ubuntu 26.04 / Fedora 44 / Fedora 43 原生构建，三个包本地生成成功 |
| D19 | AppImage 把非基础依赖闭包放到 AppDir 的 /usr 标准路径，AppRun 调 bundled bwrap 以只读 overlay 叠加到宿主 /usr，不修改宿主文件 | 已执行 | WebKitGTK 把辅助进程、bwrap 与 injected-bundle 路径编译死为绝对路径，直接挂载在 /tmp 无法满足；被否决的方案是依赖宿主安装 WebKitGTK、修改 libwebkit 二进制路径，以及把 OpenGL/DRM/X11/glibc 全部打包引起宿主驱动冲突。验证：提取后的 AppRun 在 vfs 存储的 Ubuntu 26.04 容器 headless cage 中启动并输出 widget/tray 日志；主程序、bwrap、WebKitWebProcess、codecalpha 插件 ldd 无缺失；产物 88MB，objdump 统计最高需 glibc 2.43 |
| D20 | `tooling/release.py` 的 `dsh-glance` 分支补齐 `dsh-glance-dsbot-plugin/package.json` 版本同步，并新增单测覆盖四处版本声明 | 已执行 | 与 `scripts/release.mjs` 的版本清单保持一致，否则 `just release dsh-glance 1.3.3` 会在 `release.mjs check --tag` 阶段因版本不一致而回滚；验证：`python3 -m unittest tooling/test_release.py tooling/test_monorepo_registry.py` 20 项通过，`python3 tooling/release.py dsh-glance 1.3.3 --dry-run` 列出 `Cargo.toml`、两个插件 `package.json`、`Cargo.lock` 与 `CHANGELOG.md` |
| D21 | 后端范围与节奏：阶段 1–3 优先落地 Alma（原生多 Bot + 本地 HTTP/WS + 插件开关一键安装）与 DSH / DS-Bot；MiniMax Code（`mcode` v0.8.5）放后续阶段作为 ACP 准 Bot 代理适配 | 已拍板 | 实勘确认 `mcode` 无对外本地 Bot HTTP/WS 服务，仅暴露 `mcode acp` stdio JSON-RPC 与 Plugin Hooks；被否决的方案是把 `--bunny` 或 ACP 包装成原生多 Bot 后端。架构与验收见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) §1、§6、§8 |
| D22 | 拆包与命名：TUI 拆到独立顶层项目 `apps/agents/dsh-tui/`（零 GTK/WebKit/GStreamer、零 `bot-glance` 依赖、独立 `rust` CI 与 `dsh-tui-v` 发版）；桌面宠物本体改名为 `apps/agents/bot-glance/` Cargo Workspace，含 `crates/bot-glance-core`、`crates/bot-glance` 与瘦身后的 `plugins/` | 已拍板 | 被否决的方案是蓝图中的单 Workspace 内嵌 TUI 包（会让纯终端用户被桌面依赖与发布节奏绑定）；TUI 保持自包含的 DSH/DS-Bot 终端客户端，桌面本体通过 core 统一后端与设置。拆包拓扑见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) §2 |
| D23 | 先完成阶段 0（本文档对齐与 `release.py` 修复）并发布 `dsh-glance-v1.3.3` 基线，再在独立任务分支实施拆包重构 | 已拍板 | 被否决的方案是发布前直接改名拆包，那会把基线修复与破坏性重构混在同一批改动里、失去可回滚的对照基线；阶段 0 只做本地提交，发版由独立验收阶段执行 |
| D24 | `dsh-glance` → `bot-glance` 彻底干净切换：不保留 `~/.config/dsh-glance` 与 `DSH_GLANCE_*` 兼容层，统一改为 `~/.config/bot-glance` / `BOT_GLANCE_*`，并同步更新仓内全部引用（`nosdshell` 主题模板、`.agents/skills/debug-main-window`、Guix 模块、CI/Release、`site/`、`.gitattributes`、`.github/dependabot.yml`） | 已拍板 | 被否决的方案是双读迁移兼容（长期双路径分支与配置歧义，违背简单至上）；当前使用面可控。阶段 1/4 以全仓旧引用检索清零与 CI 全绿作为验收门禁，见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) §2、§8 |

每批改动追加一条决策，说明所选方案、被否决方案以及验证凭据。决策一旦改变，保留原条目并补充新条目，不重写历史。
