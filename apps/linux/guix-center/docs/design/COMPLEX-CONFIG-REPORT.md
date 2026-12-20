<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 复杂 Guix 配置兼容评估与能力边界

本文总结 Guix Center 对真实复杂配置仓库（`Guix-configs`）与社区 Level 1–Level 4 典型仓库的当前支持度与架构边界；推荐的目录和写法契约见 [STRUCTURE](STRUCTURE.md)，系统设计见 [SPEC](../SPEC.md)。

## 一、核心能力定位与实测基准

### 1.1 真实复杂配置（`Guix-configs`）实测结果

在 `/tmp` 隔离副本上运行真实引擎（`config.Open` + `config.Load` + `app.Open`）的实测覆盖面：

| 维度 | 覆盖结果 | 当前支持能力 |
|---|---|---|
| 包集合与标准 `(service …)` | 7 个包集合；`service` 与 `simple-service` 共 96 条唯一条目 | 增删包、改记录字段、改 `modify-services`、机器档案 `machine-ref`、快照撤销全链路可用 |
| `simple-service` 读写闭环 | 展开区 Unparsed + Missing 降至 **11.5%（11/96）** | 统一 `ServiceFileMap`（含准引用 `` `("path" ,t) ``）、`ServicePairs`/`ServiceStrings`/`ServiceProfilePkgs` 增删、`guix-extension`/`shepherd-timer`/`hosts`/`udev-rules`/`extra-special-file` 建模；拆包 `(let …)`/`(begin …)` 恢复 `flatpak-profile-install`、`auto-update`、`kb-backup` 3 条服务 |
| 写前护栏与精准片段编辑 | `SetServiceField` 非法 `*-configuration` 写入 **8/8（100%）拦截** | 条目级精准片段编辑 `ReplaceServiceEntrySnippet`、缺失 `use-modules` 检测与一键补齐、`AddServiceWithConfigType` 使用 `channeldb` 精确类型 |
| 符号图与 Define Peek | `symbolIndex` 索引全仓顶层变量/过程/语法定义与 `let` 局部绑定 | 复用统一词法遍历器 `symWalker`；字段 `Ref`/`Opaque`、载荷符号、`forkexec` `#$sym` 与 `modify-services` 均支持弹窗速览、反向引用跳转与原地保存（含过程 `define`） |
| 外部脚本与内嵌文件编辑 | 70 处资产引用中 63 处解析（46/49 处 `local-file` 静态解析，0 缺失误报） | 文件工作区收录常规非二进制资产（含脚本/规则/dotfiles，保留未提交文件的 `M` 徽标与隐藏目录开关）；`App.WriteRepoFile` 原子写盘、校验外部修改、保留 `+x` 权限位并随 `RestoreTo` 逐字节还原 |
| 复杂服务向导（M3） | `channeldb` schema v2 收录扩展服务类型；7 类场景真仓副本实测通过 | 7 类 `simple-service` 场景向导（文件映射、环境变量、Shepherd 守护/定时任务、udev、激活钩子、镜像源、Hosts/软链）自动补 `use-modules` 并落盘伴生脚手架 |

### 1.2 社区复杂配置四级兼容矩阵

| 复杂度层级 | 典型结构与社区代表 | 当前兼容度与适配路径 |
|---|---|---|
| **Level 1：单文件平面声明** | 官方 `gnu/system/examples/*.tmpl`、`guix home import` 产物 | **直接可用（95%+）**。 |
| **Level 2：静态模块化拆分** | `ryan4yin/guix-config`、`daviwil/dotfiles`、`engstrand-config/guix-dotfiles`、多频道 `nonguix`/`rosenthal` 桌面 | **原生兼容（85%–90%）**。原生支持 `guix-center/repo.scm` 多主机清单、`system.scm` 回退、仓库内 `-L` 模块路径（特权助手白名单经 `EvalSymlinks` 限定仓库根内）、本地 `(define-module …)` / `#:export` / `define-public` 解析、`(operating-system (inherit …))` 三层穿透与 `gcmigrate expand-transforms` 机械展开 `nonguix-transformation-*`。 |
| **Level 3：多主机 + 脚本资产 + 密钥** | `Guix-configs`、`hako/Testament`（脱 Org 后）、`~simendsjo/dotfiles`、`MorganJamesSmith/dotfiles`、`sops-guix` | **核心工作流可用（80%–85%）**。支持内嵌 `guix-home-service-type` 识别（不误触发独立 Home 部署）、说明书 `scripts`/`secrets` 在位探测与脚本直编；未知自定义 `service-type` 退回条目级片段编辑；可经 `gcmigrate` 机械化迁移收敛。 |
| **Level 4：元编程框架 / 多机集群 / 活体 Org** | `abcdw/rde`、`aurtzy/guix-config`（`mods` DSL）、`kitnil/dotfiles`（`guix deploy`）、`guix/maintenance`、Org-babel 活体双源 | **坚守 Fail-Closed 边界**。不强行拍平元编译器或函数工厂，防止摧毁原有抽象；仅对可静态识别部分协同管理或由 `gcmigrate audit` 显式标出 Org tangle / 动态盲区。 |

## 二、机械化迁移 CLI（`cmd/gcmigrate`）

对应 [STRUCTURE](STRUCTURE.md) 与迁移工作流，仓库内置 `cmd/gcmigrate` 工具链覆盖以下无写入默认（仅 `--apply` 落盘）阶段命令：

| 子命令 | 职责 | 核心安全门禁 |
|---|---|---|
| `gcmigrate audit <repo>` | 基于 `internal/sexp` 全形遍历零写入盘点：入口、模块图、`inherit`/`compose`、全量服务、资产盲区、Org tangle 与 Level 1–4 评分 | 不走有静默丢形风险的 `config.Load`，暴露全部盲区 |
| `gcmigrate flatten-modules <repo>` | 按拓扑序将 `-L` 本地模块展平为 `load` 拓扑（或 `--keep-modules` 保留模块声明），自动按目录差重算字面 `local-file` 相对路径 | 环依赖与非字面动态路径 fail-closed 报错并列出清单，零半成品写入 |
| `gcmigrate gen-imports <repo>` | 引号/准引用/gexp 深度感知的自由符号提取与导出表归因 | 仅重写第 0 列顶层导入；写前强制校验缩进/嵌套 `use-modules` 数量与内容 100% 守恒 |
| `gcmigrate expand-transforms <repo>` | 展开 `nonguix-transformation-*` `compose` 管道，并支持 `--flatten-inherit` 展平单层 `inherit` | 未知变换、自定义参数与多层继承 fail-closed 拒绝 |
| `gcmigrate merge-defines <repo>` | 按单文件单集合收敛零散 define，支持 `--propose` 生成候选规格与 `--normalize-docs` 收敛注释 | 保留计算块，校验合并前后服务多重集严格守恒 |
| `gcmigrate verify` | `--record`/`--check` 基于锁定频道对比 `.drv` 路径与内容摘要；`--datum` 纯 Go 结构等价检查 | 发生漂移时沿 `.drv` 输入集二分下钻至首个分歧 builder 差异 |
