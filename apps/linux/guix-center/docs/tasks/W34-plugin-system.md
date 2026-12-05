# W34 进程式插件系统 + mutable-stow 首实例 — internal/plugin + app + gui + 配置仓库

## 背景

读 docs/design/PLUGIN.md 全文——协议细节都在里面，按它实现不要发明新格式。依赖：W33 完成后（dotfiles 页已腾空），若 W33 未合并，GUI 部分以「新增插件页不影响现有页」的方式并行。

## 范围

### T1 internal/plugin 核心包（stdlib only）

- 发现：扫描两级目录（`<repo>/guix-center/plugins/` 与 `$XDG_DATA_HOME/guix-center/plugins/`），仓库级遮蔽用户级同 id。
- 声明解析：plugin.scm 用 internal/sexp 读取（允许依赖 internal/sexp——它是核心包）；校验必需字段，版本未知/缺字段 fail-closed 产出「插件失效」状态而非崩溃。
- scan 调用：10 秒超时、1 MiB 输出上限、exec 相对插件目录、GUI_CENTER_REPO 环境变量；JSON 解码成内部类型。
- action 调用：stdin JSON、合并输出流捕获、退出码判定、同插件串行。
- 表驱动测试：testdata 里做几个假插件（shell 脚本），覆盖正常/超时/坏 JSON/缺字段/动作失败五种。

### T2 app/gui 接入

- app：插件扫描纳入 Open/Refresh 流程（goroutine 异步），状态快照暴露。
- gui：每个声明了 page 的插件一个侧栏条目（icon 取声明，缺省 files）；页面渲染 scan 输出的 rows——状态徽标、title/subtitle、detail 展开、动作按钮点击触发 action（走作业流式输出体系，与部署作业同等待界面）。
- 插件失效（scan 失败/声明坏）：页面显示失败原因与 stderr 尾部，符合「宁可是准确空白」精神——但这里不是空白，是明确的错误呈现。

### T3 mutable-stow 插件实例（配置仓库）

- 在配置仓库建 `guix-center/plugins/mutable-stow/`：plugin.scm + scan/deploy/retract 三个可执行文件（shell 或 python3 stdlib， portable优先 shell+python 混合时选 python3 单文件）。逻辑搬自 internal/dotfiles 的 Scan/Stow/Unstow：`.stow-package` 识别、stow --no-folding 语义、链接状态判定（deployed/partial/retracted）。
- 搬迁后 internal/dotfiles 包删除（W33 已断开 UI），其测试中有价值的用例移植到插件目录的测试脚本（test.sh 或 python unittest，文档说明怎么跑）。
- 验证：真实仓库上插件 scan 输出与迁移前 internal/dotfiles 扫描结果一致（包清单与状态）；deploy/retract 在一个 disposable 测试包上验证（不要动 emacs 等真实部署）。

### T4 文档

docs/PLUGINS.md 用户向插件编写指南（怎么写最小插件、协议示例、调试方法）；SPEC.md 补一节；CONTEXT.md 加术语。

## 验收

同前命令组。分支 ShineBreaker/w34-plugin-system，child worktree。配置仓库的改动单独 commit 在 migration/pure-scheme（注意配置仓库另有 worker 可能在做杂项，git add 精确到文件）。

## 不做

- wasm/沙箱。
- 插件间依赖或通信。
- key-value/tree 等 rows 之外的 section kind（协议预留，实现不做）。
