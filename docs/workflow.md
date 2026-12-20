# 工作流与交付

适用场景是开始任务、创建分支、提交改动、更新 CI 或准备发布。

## 本地工作流

1. 在仓库根执行 git status --short --branch，确认分支和已有改动。
2. 在主分支上创建任务分支。已有未提交改动先辨认任务边界并保持不变；来源不明、冲突或要提交其内容时，先取得授权再做保护性快照。
3. 读取根 AGENTS.md，再按路径读取应用内的 AGENTS.md 和局部参考文档。
4. 先写可检验的完成标准，按最小独立模块修改。每个可独立验证的模块单独提交。
5. 运行根 just check、项目门禁和受影响的专项测试。失败最多修复三轮，确认是环境限制时记录并继续其他模块。
6. 最后检查 git status --short、提交清单、文档链接和生成物差异。

提交头使用 <type>(<scope>): <subject>，采用祈使句、首字母小写且不以句号结尾。单文件 scope 取文件名，多文件取模块名，跨项目使用 repo。空行后的正文说明 Why，不重复摘要；BREAKING CHANGE 或 issue 引用按需写 Footer。整条消息（header 与正文）不超过 100 字符。项目局部 AGENTS.md 可增加更严格的签名或正文要求。禁止自动 push、发布或改写历史。

## CI 契约

根 `justfile` 是本地唯一任务入口，`tooling/project-matrix.toml` 是项目路径、局部 Justfile 与 CI 环境档案的 SSOT。所有项目都登记局部 Justfile，并提供 `build`、`run`、`test`、`ci` 四个标准任务；根级 `just build/run/test/ci <项目>` 只做委派。`just project-task <项目> <配方> [参数…]` 用于运行领域专有配方。新增项目由 `just check` 解析并验证标准配方。`fmt` 是写入式格式化，`fmt-check` 是只读检查；不可用的工具任务不得用空 recipe 冒充支持。

常规 CI 只有 `.github/workflows/monorepo-ci.yml` 一个触发入口：路径变化解析到矩阵登记的项目，按 `ci_profile` 准备语言与系统环境，再直接调用 `just ci <项目>`。改动项目自身时只跑对应矩阵项；改动根 Justfile、`tooling/`、`.github/actions/`、`.github/scripts/` 或 workflow 时跑全部登记项目。每次运行先由 root job 执行 `just check` 与 `just workflow-check`；后者需要 ruby，校验 workflow YAML、`GIT_DEFAULT_HASH` 与项目工作目录。Agenote 的 Python 3.10/3.11/3.12 兼容性矩阵作为额外专项门禁保留。

新增项目的 CI 接入顺序：以 `tooling/templates/LICENSE-MITNC-1.0` 创建项目根 `LICENSE`（默认 MITNC-1.0 许可证，替换版权行）；新增局部 Justfile 并实现标准四任务；在 `tooling/project-matrix.toml` 登记 `name`、`path`、`taskfile`、`kind` 和已有的 `ci_profile`；Android 项目再登记 `ci_java`，需要特殊 runner 时登记 `ci_runner`。项目之外的路径需要触发该项目门禁时登记 `watch_paths`，并把路径前缀加进总 CI 的触发过滤。profile 已支持时不改 workflow；新技术栈的环境准备只在总 CI 的 profile 适配层增加一次，并在 `tooling/check-docs.py` 的 profile 白名单登记。CI 与本地复用相同的根 Just 委派任务。

项目特有系统依赖与平台构建留在共享 CI 的 profile 适配步骤，项目内完整门禁留在自己的 `ci` 配方。GUI/设备环境不由 CI 启动。

所有 workflow 顶层设置 GIT_DEFAULT_HASH: sha256。常规 CI 的路径过滤由总 workflow 统一管理；uses 参数中的仓库路径始终使用仓库根相对路径，不能依赖 defaults.run.working-directory。发布 profile 仅由中央 Release workflow 调用，不再独立监听 tag。

## 发布

**请务必先将更改用分支合并回到main，并清理掉之后再发版**

普通项目使用 `<project>-vX.Y.Z` tag。nosd 使用组件前缀 tag。

所有登记的项目 tag 与 Termux Float 的 `release.published` 事件只由 `.github/workflows/release.yml` 处理；`tooling/project-matrix.toml` 是 tag 前缀、项目名和发布 profile 的唯一登记表，workflow 内 profile job 负责项目的校验、平台构建与资产组装。
公共 Release 创建/更新、资产覆盖策略集中在 `.github/scripts/publish-release.sh`。平台矩阵、签名、包格式、第三方注册表与特定项目的失败回滚语义仍保留为总 workflow 内的必要分支。Termux Float 继续在 Release published 时补传 APK；LZSync 的手动构建-only 路径不创建 Release。新增 Release 项目需要登记 release 前缀/profile 并在 `release.yml` 增加构建适配；不新建监听 tag 的 workflow。

## 验证状态

交付报告分为已验证、未验证和受阻三态。已验证给出命令与关键输出，未验证给出未运行原因，受阻给出环境卡点和受影响范围。代码写入与部署生效分开表述。
