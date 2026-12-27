# ADR 0002：单一 CI 与 Release 触发入口

适用于新增项目、修改 CI / Release 路由、或评估是否新增 GitHub Actions workflow。

## 状态

已接受

## 背景

合仓前的项目 workflow 各自维护 checkout、工具安装、缓存、任务入口与发版事件。大多数 CI 步骤只因项目路径、语言 profile 或系统依赖不同而复制；发版 workflow 也重复实现 tag 触发、Release 元数据和资产上传。项目数量增长会放大重复维护和行为漂移。

## 裁决

- 旧版根级约定要求按项目分别命名 CI / Release workflow；它与本 ADR 的单一入口目标冲突，现以本 ADR 替代。项目自身的构建与制品差异保留为 profile，不再复制触发入口。
- 常规检查只保留 `.github/workflows/monorepo-ci.yml` 一个直接触发入口；它按变更路径读取 `tooling/project-matrix.toml`，生成项目矩阵，准备必要环境，再执行根 Just 契约 `just ci <project>`。仓库配置变更扩展为全部登记项目门禁。
- 所有已登记的项目发布只保留 `.github/workflows/release.yml` 一个直接触发入口；tag、`release.published` 和手动重跑先由 `tooling/route-release.py` 路由到矩阵登记的 `release_profile`。新增项目不新建项目级 Release workflow。
- `tooling/project-matrix.toml` 是项目名、目录、Justfile、CI profile、Release profile、tag 前缀与特殊事件策略的唯一登记表。当前已覆盖的 CI 环境 profile 新项目只需登记并实现标准 Just 任务；新环境类型只扩展总 CI 的 profile 适配一次。
- Release profile 的产物、权限、平台和发布渠道仍可不同，但全部在唯一总 workflow 内实现。新增发布 profile 需在矩阵登记路由，并在 `release.yml` 增加该 profile 的构建/校验适配；工作流数量不随项目数增长。
- GitHub Release 的创建、更新、上传与覆盖策略统一使用 `.github/scripts/publish-release.sh`；可共用的 monorepo 源码归档仍用 `.github/scripts/source-archive.sh`。格式已被消费方依赖的 dsh-glance / nosd 压缩包保持其既有布局。
- 带 `contents: write` 的发布 job 不运行 tag 内项目代码；构建与发布通过 Actions artifact 跨 job / runner 传递，发布脚本只取自默认分支的 `.monorepo-tools`。publisher 可以另行 checkout tag，但只用于读取 CHANGELOG 与切源码包。写权限 token 只注入发布步骤，checkout 禁止持久化凭据。Termux Float 的 PR CI 不注入 Emacs 签名密钥；可信 `main` CI 与已路由的 Release build 仍为双签名产物使用该密钥。
- `.github/workflows/docs-pages.yml` 是唯一的 GitHub Pages 站点部署（内容源 `docs/`、由 `site/` 构建），不负责项目 CI 或软件 Release，故不并入检查/发布 workflow。
- `termania` 目前只有本地 / CI 构建门禁，没有既有 tag、CHANGELOG 或制品发布契约；因此不凭空创造新产品 Release 格式，保留 CI-only，后续有发布需求再注册 profile。

## 差异保留与功能迁移

发布工作流数量减少不等于抹平项目行为，以下 profile 继续保留原来的发布边界：

| Profile               | 保留的专属行为                                                                                                                                           | 原因 / 校验点                                                                    |
| --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `agenote`             | 多组件 tag 到各包产物；PyPI / npm OIDC；Release 附源包                                                                                                   | 发布渠道和仓库布局不同；PyPI Trusted Publisher 外部配置需改为 `release.yml`。    |
| `android`             | CrossInbox / Dakala 共用 Gradle 打包与可选签名；按项目抽取 changelog                                                                                     | 两个项目同平台且任务形态相同，仅密钥变量与 tag 前缀不同。                        |
| `bot-glance`          | SemVer / manifest preflight、复用 CI 门禁、Ubuntu `.deb` / AppImage 与 Fedora `.rpm`、源码包和 checksum                                                  | 多平台系统依赖与既有源码归档格式具有项目特性。                                   |
| `dsh-tui`             | SemVer / manifest preflight、复用 CI 门禁、源码包、checksum 与 Release notes                                                                            | 终端 UI 只分发源码，无系统包构建与平台依赖差异。                                 |
| `guix-center`         | MyGo 检查、双架构助手、Linux 包与 monorepo-layout 源码包                                                                                                 | 保持包格式、安装说明和源码消费者不变。                                           |
| `lzsync`              | Linux / Windows / macOS 构建、Realm 原生库、手动 branch build-only                                                                                       | 该项目需要多 OS runner；手动分支构建不发布，tag 才发版。                         |
| `nosd`                | 组件 tag、可选系统包、幂等 Release 更新、nosdshell 成功后以 GitHub Contents API reopen                                                                   | 历史组件前缀、未完成的 RPM 物料边界与签名提交要求必须保留。                      |
| `pi-ui`               | Bun 校验、版本 / changelog 校验、更新 GitHub Release metadata                                                                                            | 保持既有只发布自动生成源码资产与 notes 的行为。                                  |
| `termux-float-modern` | 只在 `release.published` 自动补 APK；testkey / Emacs 双签名、checksum、构建、产物传递或上传失败时清理（环境准备失败或运行被取消时保留）；PR 仅产 testkey | Release 必须已存在；第二签名依赖外部密钥，继续保持可降级行为且不暴露给 PR 代码。 |

## 取舍理由

触发和共用策略是跨项目共同点，应该合并；包构建步骤、密钥和第三方发布渠道不是可互换实现，不应伪装成一个没有边界的“通用构建命令”。将项目触发器集中后，新增发布不能再复制 workflow 基础设施；profile 仍有显式实现，让项目特性可审查且避免被共享抽象吞掉。

## 验证要求

- `just check` 覆盖矩阵、任务契约、文档路径与共用 Release helper 策略测试；`just all-ci` 验证全项目本地门禁。
- `just workflow-check` 解析 workflow YAML、校验顶层 `GIT_DEFAULT_HASH`，并检查 `run` 步骤裸引用的项目专有路径是否存在于步骤的工作目录；带 `apps/` 前缀的路径、以 `/` 结尾的目标、无扩展名的裸目录名、`$(...)` 子 shell 内的 `cd` 与 pwsh 步骤不在检查范围。CI 的 root job 必跑，本地需要 ruby；修改 workflow 时另在本地运行 `actionlint`。
- Release router 对已登记、未知、重叠前缀及特殊触发事件需有测试。
- 发版只能在受控 GitHub 事件上执行；本地重构验证不得调用真实 `gh release`、写入外部仓库或触发发布。

## 影响

移除旧的项目级 CI / Release 入口文件；README、发布指南、CI badge 和外部 OIDC 配置说明统一指向总入口。新增项目首先新增标准 Justfile 和矩阵记录；已有 CI profile 立即复用，Release 仅在需要发布时登记 tag/profile 并增加可审查的适配任务。
