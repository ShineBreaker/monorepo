# BACKLOG — 欠债总账（2026-12-05 盘点）

每项标注：类别（建模/交互/架构/验证）、现状证据、建议粒度。
按优先级排序，P0 是产品级断裂或安全隐患。

## P0 产品级断裂

### B1 编辑动作的错误吞没与零反馈
证据：`internal/gui/config_actions.go` 的 `removeItem`/`setField`/`addToCollection` 全部 `_ = a.Xxx(...)`；
用户点「移除」看不到任何反应（改动进暂存但条目无视觉变化，顶栏计数变化太微弱）。
修法：错误上界面（每条动作配错误展示位）；移除后条目立即标灰加「待移除」徽章；
写入失败要回滚徽章。同步盘点 `internal/gui/actions.go` 的 `_ =` 家族。
粒度：一个任务，GUI 层为主。

### B2 频道维护三桩是空实现
证据：`internal/gui/source.go` `Pull`/`LockChannels`/`LocateUpdate` 全返回 `ErrNotImplemented`，
但部署页频道卡片上的按钮是活的（`deploy.go:263-313`）——点击必报错或静默失败。
修法：实现三个动作（pull = time-machine 后的 channel fetch；lock = 写 channel.lock；
locate-update = `guix describe` 对比），或按「不自动应用」裁决先禁用按钮并标注。
粒度：一个任务，app+deploy 层。

### B3 服务条目移除后的界面一致性
证据：移除进暂存但条目仍在列表里原样显示，再点一次会怎样？staged 替换语义
（同文件同 source 覆盖）意味着第二次移除操作的是**旧模型的索引**——索引已漂移。
修法：staged 后模型重读或条目标记「待移除」禁止重复操作；写代数层面对同集合
多操作需要合并或序列化语义。这与 B1 的徽章是同一任务的两面。

## P1 建模欠债

### B4 文件映射表（special-files）建模
证据：`(service special-files-service-type (list (list "/usr/bin/env" (file-append ...))))`
现在落「配置形状无法解析」兜底。语义是「路径→目标文件」的链接映射表。
修法：建模为两列映射编辑器（路径列字符串、目标列 file-append 结构），
与 alist 集合同族但值是 file-append 而非字面量。真机实例：`/usr/bin/env`。
粒度：config 建模 + GUI 编辑器，一个任务。

### B5 混合形状 define 的服务集合化
证据：`lib/system/virtualization.scm` 里 `extra-special-file` 与 service 混在一个 define，
hardware.scm 的 `udev-rules-service` 同。这些条目现在是否可见、在哪编辑未验证。
修法：扩展集合识别覆盖 `simple-service`/`udev-rules-service`/`extra-special-file` 形状，
或登记为「只读展示+片段编辑」的显式支持形状。先盘点真机有多少这类条目。
粒度：config 层一个任务。

### B6 字段级片段编辑
证据：`config.go:1193` 注释自承：符号/gexp 值的「代码片段」按钮开的是**集合级**编辑器，
不是该字段值的区间。用户改 `start` 的 gexp 会看到整个 define 的源码。
修法：config 层增加值区间的 ReplaceFieldSnippet（字段值节点有自己的 byte range），
GUI 路由到字段级编辑器。粒度：config+GUI 一个任务。

### B7 file-systems 与 argv 的增删 UI
证据：file-systems 的记录、forkexec argv 的参数目前只读或只改不增删。
修法：写代数的 add-item/remove-item 已通用化，UI 上加「添加记录」「删除参数」按钮。
粒度：GUI 一个任务。

### B8 LUKS/mapped-devices 建模
证据：`%luks-uuid`/`%luks-mapper` 在 machines 档案里但 mapped-devices 的完整模型未建。
粒度：config 一个任务。优先级低于上面的，因为真机该配置稳定。

## P2 交互与呈现欠债

### B9 fake 演示数据的裸标题 `service`
证据：服务页 W37 标题派生的边缘案例，演示数据里有个 define 名派生不出人话标题。
粒度：小修。

### B10 「新建领域」输入框占位符过长撑宽行
证据：批量条里选「新建领域…」后出现的输入框 placeholder 是一整句说明。
修法：placeholder 改短示例（`%system-audio-services`），说明放副标题。

### B11 隐式默认服务呈现（I-14）
证据：`%base-services`/`%desktop-services` 隐式带的服务（dbus 等）在界面上没有呈现位，
用户对「系统在跑什么」的图景不完整。
修法：聚合视图加「基础服务（隐式）」只读组。需要先盘点 schema 事实。
粒度：config+GUI 一个任务。

### B12 GUI 投影冒烟测试
证据：缺少遍历所有路由、构造所有 VM 的端到端渲染测试；现在的测试是逐页手写的。
修法：一个测试走遍 `/deploy` `/config/*` `/section/*` `/debug` `/settings` 每路由
渲染并断言无 panic、关键文本存在。粒度：纯测试任务。

## P3 架构与验证欠债

### B13 真机编辑验收全链路
证据：机器字段编辑、forkexec argv 编辑、snippet 应用、多选分类——这些路径
代码完成但从未在真机上端到端验证过写入结果的正确性。
修法：每条路径在真实仓库副本（worktree 或 copy）上执行一次写入，
验证 diff 落在正确文件的正确区间、round-trip 重读得到写入值。
粒度：验证任务，不写新代码除非发现 bug。

### B14 部署链路真机验证
证据：apply/rollback/GC 从未真跑过（需要 polkit/sudo 在场）。
粒度：用户手动任务，代码侧已无已知阻塞。

### B15 `%tmpfs` 噪音
证据：file-systems 里 tmpfs 条目的呈现（`lib/system/file-systems.scm:16`）
粒度：小修，顺手做。

### B16 replica 识别覆盖面
证据：循环生成集合的识别目前覆盖部分形状。
粒度：config 一个任务，先盘点真机有多少未识别的循环形状。

## 已关闭（不再追踪）

- 注释开关语义骗局 → 已退役为移除+多选（2026-12-05）
- 仓库路径不持久化/openRepo 空函数/UpdateSettings 丢 Appearance → 已修
- 图标 currentColor 绑 accent → 已烘焙灰色
- 多选框 nil map panic → 已修
