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

根 justfile 是本地统一入口，tooling/project-matrix.toml 是项目登记的 SSOT。所有项目都登记局部 Justfile，并提供 `build`、`run`、`test`、`ci` 四个标准任务；根级 `just build/run/test/ci <项目>` 只做委派。`just project-task <项目> <配方> [参数…]` 用于运行领域专有配方。`just <项目>-ci` 作为 CI 可读别名保留。新增或迁移的 Justfile 由 `just check` 解析并验证标准配方。`fmt` 是写入式格式化，`fmt-check` 是只读检查；不可用的工具任务不得用空 recipe 冒充支持。

CI 应调用根级任务或同一委派脚本；项目特有的系统依赖、平台构建、签名和注册表发布仍由项目适配步骤定义。多 job 项目按 job 暴露根级 `*-ci` 子任务，整项 `*-ci` 任务顺序聚合这些门禁，避免本地聚合入口与 CI 覆盖不一致。

所有 workflow 顶层设置 GIT_DEFAULT_HASH: sha256。路径过滤至少包含项目目录和 workflow 自身。uses 参数中的仓库路径始终使用仓库根相对路径，不能依赖 defaults.run.working-directory。

## 发布

普通项目使用 <project>-vX.Y.Z tag。nosd 使用组件前缀 tag。发布前在本地完成版本、CHANGELOG、源码包和校验检查，远端 tag、Release、制品和频道 pin 由人工发布流程处理。

## 验证状态

交付报告分为已验证、未验证和受阻三态。已验证给出命令与关键输出，未验证给出未运行原因，受阻给出环境卡点和受影响范围。代码写入与部署生效分开表述。
