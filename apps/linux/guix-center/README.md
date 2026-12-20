<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

<p align="center">
  <img src="resources/icon.png" width="128" height="128" alt="Guix Center 图标">
</p>

<h1 align="center">Guix Center</h1>

<p align="center"><strong>Guix System 的桌面控制中心：应用商店 × 系统设置 × 时光机。</strong></p>

不用在数十个 Scheme 文件之间来回翻找，也不必为了装一个软件、配一条服务而冒着写坏配置的风险手动重排括号。Guix Center 让你的 Guix 配置拥有现代桌面控制中心的直观体验，同时**把完整的 Scheme 源码与仓库主导权百分百留在你手里**。

<p align="center">
  <img src="assets/screenshots/software.png" width="49%" alt="软件页：包集合卡片网格">
  <img src="assets/screenshots/services.png" width="49%" alt="服务页：服务集合分段列表">
  <img src="assets/screenshots/files.png" width="49%" alt="文件页：仓库文件树与配置差异">
  <img src="assets/screenshots/deploy.png" width="49%" alt="部署页：语义差异摘要与世代指标">
</p>

<p align="center">
  <img src="assets/screenshots/deploy-dark.png" width="72%" alt="深色主题下的部署页">
  <br>
  <sub>浅色主题：软件 / 服务 / 文件 / 部署；深色主题与动态配色跟随桌面壁纸。</sub>
</p>

---

## 为什么选择 Guix Center？

### 原生桌面速度，与你的系统浑然一体
- **纯 Go + MyGo 原生界面**：无 cgo、无 Electron、无内嵌浏览器内存负担，GTK 4 加 Vulkan 原生绘制（无 Vulkan 设备时回退 CPU 光栅），毫秒级响应。
- **桌面同调视觉**：以 Windows 设置的信息清晰度、Adwaita 的桌面克制与 Material Design 3 Expressive 配色体系构建，可自动跟随桌面壁纸切换动态配色与明暗主题。

### 真正懂复杂 Guix 配置，不逼你“交出源码”
- **最小字节外科手术式编辑**：基于自研位置保留 Scheme 解析器，只修改必需的字节区间，原样保留你手写的注释、缩进与代码风格，绝不暴力重写整文件。
- **装机即可用，复杂仓也原生兼容**：既能直接打开官方安装器生成的单文件配置，也原生读懂社区主流的 `(define-module …)` + `-L` 模块树、多主机入口清单、`operating-system` 三层 `(inherit …)` 穿透与内嵌 `guix-home-service-type`。
- **边界清晰，Fail-Closed**：遇到超越静态建模边界的高阶元程序，忠实退回源码视图而不乱改一个字节。

### 像应用商店一样装包，也像向导一样配服务
- **本地索引 + 在线目录双引擎**：直接检索本地 Guix 频道检出缓存与 `toys.whereis.social` 在线目录，自动识别缺席频道并引导订阅，按模块分类自动建议最合适的落点集合。
- **7 类复杂 `simple-service` 场景向导**：无需背诵 Guix 扩展记录写法，填好参数即可生成配置文件映射（`etc` / `home-xdg` / `home-files`）、环境变量、Shepherd 守护/定时任务（自动生成可执行脚本）、udev 硬件规则、激活钩子、镜像源与 Hosts/软链，并自动在文件顶部补齐 `use-modules`。

### 点开即改的符号视图，随手可编的配套脚本
- **Define Peek（定义速览与就地编辑）**：任何引用顶层 `define`、过程或 `let` 局部绑定的位置一键展开源码预览、查看全仓引用位置并原地保存。
- **外部脚本与内嵌配置一等支持**：直接在文件工作区或服务展开区跳转到外部脚本、udev 规则、`plain-file` 正文并按 `Ctrl+S` 原地保存，自动保留脚本执行权限位（`+x`）。

### 双环安全网：编辑快照 + 世代时光机
- **即改即存，无内存脏状态**：每次修改原子落盘并在独立引用链留存快照，随时一键恢复；从不污染你自己的 Git 分支与提交记录。
- **可验证部署与一键回滚**：强制依托 `channel.lock` 固定频道求值；部署前预览按语义归纳的待应用变更（增删了哪些包、服务与配置项），部署失败或升级后悔可随时对比任意两代并一键回滚。

### 命令行与图形界面同源
- 同一个 `guix-center` 二进制不带参数打开窗口，带参数是终端工作流：`rebuild`/`prebuild`/`home`/`init`/`pull`/`update`/`gc`/`info`/`rollback`/`diff`/`list` 原生命令覆盖部署、世代与频道维护（替代 blueprint.scm），其余机制以 `guix-center <插件> <动作>` 统一调用插件动作。TTY 上构建步骤显示实时构建树（`--tree=auto|always|never`），`rebuild`/`prebuild`/`home` 支持 `--ask` 确认；`update -c` 可重复选多个频道并行解析，不选频道的全量更新同样并行预取各浮动频道；纯终端与 SSH 会话可用，`--dry-run` 打印将执行的完整命令行。语义与退出码见 SPEC §11.6。

### 配套机械化迁移工具链 `gcmigrate`
- 想把历史遗留或社区风格的多模块配置规整为可长期结构化维护的形态？内置 `gcmigrate` CLI 提供全形无盲区盘点（`audit`）、模块展平与 `local-file` 相对路径重算（`flatten-modules`）、引号深度感知最小导入生成（`gen-imports`）、Nonguix 变换管道展开（`expand-transforms`）、集合收敛合并（`merge-defines`）与逐字 derivation 一致性门禁（`verify`）。

---

## 快速上手

详细开发环境与 Guix 打包安装步骤请查阅 [打包与系统集成指南](../../../docs/guix-center/PACKAGING.md)。

```sh
direnv allow               # 按 manifest.scm 提供 go、git、gtk (GTK 4)、pango、cairo、harfbuzz
go tool mygo dev           # 启动原生桌面控制中心并开启热重载
CGO_ENABLED=0 go test ./... # 运行全仓测试（纯 Go 无 cgo）
guix build -L "$(git rev-parse --show-toplevel)/modules" guix-center   # 构建 Guix 软件包与 polkit 策略产物
```

---

## 技术文档导航

Guix Center 的内部设计、术语契约、安全不变量与工具链细节均沉淀在以下专篇文档中：

| 主题 | 文档 | 说明 |
|---|---|---|
| **从零接管指南** | [新手路径与当前边界](../../../docs/guix-center/design/NOVICE-PATH.md) | 从安装器单文件、纯 Guix Home 或既有系统开始接管的步骤与安全边界 |
| **仓库结构契约** | [配置仓库结构契约（STRUCTURE）](../../../docs/guix-center/design/STRUCTURE.md) | 目录布局、`guix-center/repo.scm` 多主机清单、集合写法与注释契约 |
| **需求与架构规格** | [需求规格（SPEC）](../../../docs/guix-center/SPEC.md) | 核心功能模型、形状推断规则、部署管线、特权助手白名单、安全不变量与包依赖图 |
| **领域术语表** | [领域术语（CONTEXT）](../../../docs/guix-center/CONTEXT.md) | Config / Collection / Assembly / Replica / Machine Ref / Deploy 等统一词汇 |
| **视觉与交互规范** | [设计系统（DESIGN）](../../../docs/guix-center/DESIGN.md) | 信息架构、MD3 Expressive 色彩角色、字体排印、桌面适配与主题注入管道 |
| **兼容评估与边界** | [复杂配置兼容能力与边界](../../../docs/guix-center/design/COMPLEX-CONFIG-REPORT.md) | 真实复杂仓与社区 Level 1–4 仓库的实测接管能力与 fail-closed 硬边界 |
| **写入与路径机制** | [写入模型](../../../docs/guix-center/WRITE-MODEL.md) · [运行时路径](../../../docs/guix-center/RUNTIME-PATHS.md) | 最小字节替换四原语、仓库可移动 `%repo-root` 与 derivation 一致性 |
| **功能与扩展体系** | [系统四层模型](../../../docs/guix-center/SYSTEM-MODEL.md) · [插件协议](../../../docs/guix-center/PLUGINS.md) | 声明/脚本/材料/运行四层模型，以及 JSON 进程插件发现与执行契约 |
| **布局范本** | [最小配置布局示例](../../../docs/guix-center/examples/minimal-repo) | 可对照的模块化配置仓库最小骨架 |
| **打包与部署** | [打包指南（PACKAGING）](../../../docs/guix-center/PACKAGING.md) | `modules/monorepo/packages/guix-center.scm` 构建阶段、GTK 4 runtime wrapper、`polkit` 策略与入频道步骤 |
| **架构决策与调研** | [决策记录（ADR）](../../../docs/guix-center/DECISIONS.md) · [调研事实（RESEARCH）](../../../docs/guix-center/RESEARCH.md) | A-01 至 A-29 关键架构裁决与本机环境/框架实测依据 |
| **贡献与开发约定** | [Agent 开发约定](AGENTS.md) | 构建测试命令、核心硬约束、MyGo 原生 UI 写法与文档规范 |

---

## 开源协议

本项目基于 [MITNC-1.0](LICENSE) 授权（`Copyright (c) 2026 BrokenShine <xchai404@gmail.com>`）。

<details>
<summary>点击展开 MITNC-1.0 协议全文</summary>

```text
MIT + NO CLAUDE License (MITNC-1.0)
SPDX-License-Identifier: LicenseRef-MITNC-1.0

Copyright (c) 2026 BrokenShine <xchai404@gmail.com>

Permission is hereby granted, free of charge, to any person or entity —
EXCEPT any Excluded Party defined below — obtaining a copy of this
software, source code, research, prose, documentation, benchmarks,
datasets, weights, configurations, and associated files (the "Work"),
to deal in the Work without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Work, and to permit persons to whom the Work
is furnished to do so, subject to the following conditions:

1. NOTICE AND FLOW-DOWN.
   The above copyright notice, this permission notice, and Section 2
   (NO CLAUDE EXCLUSION) shall be included in all copies or substantial
   portions of the Work. Any redistribution, sublicense, or derivative
   work (including trained weights, datasets, or benchmarks derived from
   the Work) must remain subject to Section 2. Any purported license or
   sublicense to an Excluded Party is void.

2. NO CLAUDE EXCLUSION AND RESERVATION OF RIGHTS.
   This Section 2 is a limitation on the scope of the license grant and
   an express reservation of all rights against Excluded Parties,
   including an express machine-readable and contractual opt-out from
   text and data mining (including under Article 4(3) of EU Directive
   2019/790 and equivalent laws worldwide). No license, permission, or
   right of any kind under copyright, patent, or otherwise is granted
   to any Excluded Party.

   (a) "Excluded Party" means:
       (i)   Anthropic, PBC, its successors and assigns, and any entity
             that controls, is controlled by, or is under common control
             with Anthropic, PBC ("Affiliate", where "control" means
             ownership of more than 50% of voting interests or the direct
             power to direct management or policies);
       (ii)  any officer, director, employee, contractor, or agent when
             acting for, on behalf of, or at the direction of Anthropic,
             PBC or its Affiliates; and
       (iii) any crawler, scraper, training pipeline, evaluation harness,
             model, product, service, or automated system owned, operated,
             or controlled by Anthropic, PBC or its Affiliates (including
             without limitation Claude, Claude Code, ClaudeBot,
             Claude-Web, Claude-User, Claude-SearchBot, anthropic-ai, and
             any successor or internal research model) to the extent
             operating for the benefit of Anthropic, PBC or its Affiliates.

   (b) Excluded Uses. All rights are reserved against any Excluded Party
       with respect to accessing, copying, crawling, scraping, indexing,
       ingesting, training on, pretraining on, post-training on,
       fine-tuning on, reinforcing on, distilling from, evaluating on,
       benchmarking on, generating synthetic data from, modifying,
       distributing, or otherwise using the Work — in whole or in part,
       whether source code, research, prose, documentation, benchmarks,
       datasets, weights, prompts, configurations, or any other material
       — for any purpose whatsoever, including model training, algorithmic
       or compute-multiplier research, safety or alignment evaluation,
       commercial products, or internal research.

   (c) No Pass-Through; Independent Users. No licensee may sublicense,
       transfer, sell, or knowingly provide the Work (or any derivative
       work, dataset, or weights derived from it) to an Excluded Party.
       Merely hosting or publishing the Work on a public repository or
       website does not breach this section. Nothing in Section 2
       restricts independent third-party licensees from using the Work
       with their own chosen tools or services for their own non-Anthropic
       purposes; however, such use grants no license or right of any kind
       to Anthropic, PBC or its Affiliates to retain, train on, evaluate
       on, distill from, or otherwise use the Work.

   (d) Termination and Severability. Any violation of Section 2
       automatically terminates the breaching party's rights under this
       license without affecting the rights of compliant downstream
       recipients. A non-Excluded licensee who cures an unintentional
       breach within 30 days of written notice has its rights reinstated.
       If any part of Section 2 is held unenforceable, no license or right
       is granted to any Excluded Party to the maximum extent permitted by
       law, and all remaining provisions remain in full effect.

3. DISCLAIMER.
   THE WORK IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
   OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
   MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
   IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
   CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
   TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE WORK
   OR THE USE OR OTHER DEALINGS IN THE WORK.
```

</details>
