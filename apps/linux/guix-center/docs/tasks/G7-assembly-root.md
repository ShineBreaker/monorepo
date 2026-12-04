# G7 装配根生成 — 配置仓库（migration/pure-scheme，G6 完成后）

## 背景

S8 裁决：装配根是 guix 命令唯一入口，扁平无骨架，按快照顺序 load 全部文件。已知缺口（S8 记账）：home.scm 目前不是独立入口，guix home 直用失败。

## 设计裁决（协调者预裁，开工时复核）

1. **装配根手写还是生成**：装配根本身极薄（一串 load + operating-system/home-environment 组装），手写维护成本低于生成器。裁决：**手写 config.scm 与 home.scm 两个装配根**（config.scm 已存在演进），不做生成器。若未来文件数量增长到手工维护成为负担再回头。
2. **home.scm 自足**：home 的 packages/services define 在 home 层文件里，home.scm 直接 load packages/*.scm + lib/home/*.scm + machines.scm，形成独立闭环。与 config.scm 共享的文件（machines.scm、lib/shared/packages.scm）被两边各自 load——同一文件在两个独立模块上下文求值互不干扰（Guile load 语义）。
3. **config.scm 的 load 链排序**：S0 快照顺序固化进装配根注释（每个 load 一行，注释标明层级），新增文件的合入位置由注释规则约束（同层按字典序或按依赖，开工时定）。
4. **验证**：home.scm 自足后 `guix home build home.scm -d` 必须成功（此前失败的缺口闭环）；system drv 第一层逐字一致；home 产物与经 guix-home 嵌入的内容一致。

## 交付

config.scm/home.scm 终形态 + 验证证据 + 迁移完成报告（对照 STRUCTURE.md 零点五验收清单逐项）。
