# MILESTONE M2 — 接管真机配置

## 目标

guix-center 接管本机的系统 + Home 配置：迁移 config.org 到纯 Scheme 模块布局（derivation 哈希一致验收），日常编辑、部署、回滚全部经 guix-center，blue 退休。首次安装系统的体验由一个 Guile 向导脚本承担。

## 已裁决（2026-12-04）

1. 板块扩展机制：声明式说明书（既有 `guix-center/modules/*/module.scm` Scheme 格式），内置板块与用户板块同机制。机器抽象（machines.scm 的 alist）是用户板块的第一个实例。
2. blue 全量接管，含 dotfiles/stow 部署能力；保留初次安装的 Guile 交互式向导脚本。
3. System + Home 一起接管。
4. 迁移路径：全力推进（org tangle → 拆分 → derivation 一致 → org 退休）。

## 工作分解

### A. 板块扩展机制补全

模型层已存在：`guix-center/modules/*/module.scm`（id/group/order/title/icon/attach-to/collections/settings/actions）。缺口：

- **A1** UI 动态板块渲染：说明书 attach-to 新板块时侧栏出现对应条目；字段标题/说明/分组按说明书而不是硬编码 fieldGroup；actions 渲染为按钮（经 exec 执行）。
- **A2** alist 编辑器：键值对增删改（机器抽象的主编辑形态）。编辑语义同 string-list：条目级插入/删除。
- **A3** 说明书 schema 校验与错误展示：坏说明书进 Issues，不炸整个加载。

### B. 编辑语义补全（config 层）

- **B1 append 锚定插入/删除**：services/packages/kernel-arguments 在真机全是 `(append …)` 形态；添加条目插进目标列表节点内部，缩进跟随；删除对称。W11 已把整体替换 fail-closed，这是唯一出路。
- **B2 字段删除**（恢复默认）：现在只能改不能删。
- **B3 符号引用解析**：`(file-systems %file-systems-config)` 显示被引用变量的值，可跳转到定义处编辑。

### C. 部署安全链（接管前硬性验收）

- **C1** build-verify gate：`guix system build` 成功才允许 reconfigure（SPEC §8 已有设计，验证落地）。
- **C2** polkit/sudo 真实链路端到端测试（真机点一次真部署）。
- **C3** 回滚/GC/删除世代真机实测。
- **C4** 外部改动检测：仓库文件被其他程序修改时界面提示冲突（sha256 复核已有，缺主动监听）。
- **C5** 世代对比 UI 验收。

### D. 迁移工程（一次性）

- **D1** 迁移工具 `guix-center migrate`（或内部一次性命令）：读 tmp/config.scm（2172 行），按 blueprint.md 既定计划拆分到模块布局；38 种服务、5 处 specifications->packages、机器抽象 alist 化。
- **D2** derivation 一致性验收：`guix system build` 前后 derivation 哈希相同。
- **D3** home-environment 从 guix-home-service-type 提取为独立模块。
- **D4** machines alist → 机器板块说明书 + 每机模块文件。

### E. dotfiles 板块

- **E1** `internal/dotfiles`：扫描 dotfiles 仓库 stow 包结构（分组容器/标记文件/split-pkg 规则按 blueprint.md），列出包与链接状态（读 $HOME 符号链接判定）。
- **E2** UI 板块：包列表、stow/unstow 按钮（不需要 root）、冲突提示。
- **E3** 配置文件关联：dotfiles 包与系统配置服务的关系展示（后期）。

### F. 初次安装向导（Guile 脚本）

- **F1** 交互式向导：主机名/用户/磁盘/密码 → 生成 guix-center 布局的初始配置仓库 → guix system init。脚本随仓库分发，Live ISO 环境可用。

### G. 日常体验

- **G1** Issues 上界面（gitignore 建议、坏说明书、形状不支持）。
- **G2** job 详情打磨（步骤状态、日志查看）。
- **G3** 配置文件编辑器的 IME/撤销等基础体验。

## 不做（本里程碑）

- file-systems/users/mapped-devices 的结构化编辑（只读展示+文件页编辑；tmpfs+LUKS 布局误编辑代价过大）。
- 多机器并行管理界面（机器板块先服务单机）。
- append 内 `(map (lambda …))` 服务生成器的结构化编辑（只读）。

## 验收

1. 真机迁移后 `guix system build` derivation 与原 config.org 构建一致。
2. 在 guix-center 里加一个包、改一个服务字段、写回、部署、回滚，全链路真机跑通。
3. 机器板块可编辑 host-name 等键值。
4. dotfiles 板块能 stow/unstow 一个包。
