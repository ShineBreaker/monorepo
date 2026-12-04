# G5 机器维度数据化 — 仓库侧（先决：G4 批次一完成）

## 背景与设计裁决

S5 的真实违例（协调者盘点，2026-12-04）：

1. **information.scm 整体是伪装的机器数据**：`%esp-uuid`/`%swap-uuid`/`%btrfs-label`/`%btrfs-uuid` 是这台机器的硬件事实，换机必变——它们应该在 machines/redmibook-laptop.scm 的档案表里，消费点走 `(machine-required 'swap-uuid)`。`%btrfs-mount-opts` 与机器无关（是策略选择）留在 lib；`%repo-in-data` 是 G6 的活，本阶段不动。
2. **kernel.scm:16 的 microcode 条件分支**：S5 规定配置体禁止条件分支。数据化方案：档案加 `(initrd-type . microcode)` 或 `(initrd-type . none)`，kernel.scm 变成 `(define %system-initrd (machine-required 'initrd-type))`——值就是符号，`microcode-initrd`/`'()` 的选择进档案。注意 `'()` 是空列表不是符号：档案值写成 `(initrd-type . base)`/`(initrd-type . microcode)`，kernel.scm 用 **case -free 纯查表**：档案值直接存 `(microcode . intel)` 已经有了；设计裁决为：档案加 `(initrd . microcode)` 或 `(initrd . none)`，lib 里 `(define %system-initrd (if ...))` 换成在 **machines.scm 的访问器层**做映射（machine-ref 返回后档案侧 already 数据化）——更简单方案：档案值存 `(initrd-microcode? . #t)`，kernel.scm 用 `(machine-required 'initrd)` 配合档案存 `(initrd . ,(microcode-initrd))` 不可行（档案是纯 Guile 数据，不能调 microcode-initrd）。**最终裁决：消费点保留形状 `(define %system-initrd (machine-required 'initrd-value))`，档案存 `(initrd-value . microcode)`/`none` 符号，machines.scm 的访问器 machine-ref 特判：值是 'microcode 时返回 `(microcode-initrd)` 形式引用（不行——machines.scm 是纯 Guile 不能有 guix 引用）**。

   **真正的裁决**：机器维度的值有两种——纯数据（字符串/数字/布尔/列表，进档案）和求值产物（initrd）。对求值产物，**条件分支搬进 machines.scm 的选择器是合法的**（machines.scm 本身就是机器维度定义层，S5 禁的是 lib/config 的业务文件里的分支）：machines.scm 增加 `(define (machine-initrd) (if (eq? (machine-ref 'microcode) 'none) '() microcode-initrd))`，但 machines.scm 是纯 Guile（在 use-modules 之前 load）也不能引 microcode-initrd。——再退一层：kernel.scm 的 `(if …)` 只有一个分支粒度太小，按 STRUCTURE.md 精神这是机器维度的合法查询：重写为无分支形式 `(define %system-initrd (machine-ref 'initrd microcode-initrd))` 语义：档案提供 initrd 则用之，不提供用默认 microcode-initrd。档案写 `(initrd . #f)` 表示这台机不用 microcode——**machine-ref 的 default 机制天然就是无分支查表**。红米档案加 `(initrd . #f)`；未来无 microcode 的机器同理。machine-ref 返回 #f 时 initrd 字段得到 #f 不合法——operating-system 的 initrd 字段默认 microcode-initrd……**收口：kernel.scm 写成 `(define %system-initrd (or (machine-ref 'initrd) microcode-initrd))`，红米档案 `(initrd . #f)` 不行因为 or 会穿透**。

   算了，最干净的裁决：**档案存显式符号 `(initrd . microcode)` 或 `(initrd . none)`，machines.scm 里定义纯数据映射表 `%initrd-by-kind` 不可能（值是求值产物）。最终拍板：kernel.scm 的 if 保留但改变语义定位——它是「机器查询层」的一部分，把它移进 machines.scm 旁边不可行（纯 Guile 约束）。接受现实：microcode 的 if 是配置体里唯一保留的条件，记入例外清单，在 STRUCTURE.md S5 节注明『initrd 选择是已裁决的例外：求值产物无法数据化，条件保留在 kernel.scm 但注释标明』。换机时改一处档案改一处代码的耦合写入机器档案的注释。**——本任务按此执行：注释标明 + 档案加 `(microcode . intel)` 已有，无需结构变动。

3. **kernel-arguments 的 append 组合**（resume= + machine-required + 字面量 + %default）：这是字段级组合不是服务集合，S1 允许复合字段存在但机器查询应收敛。裁决：`%system-kernel-arguments` 整体保留 append 形状（UI 已有 strings 集合编辑），**机器提供的部分在 UI 只读**（W28 模型任务的呈现语义），本仓库侧不动结构。

## 范围（仓库侧）

- T1：%esp-uuid/%swap-uuid/%btrfs-label/%btrfs-uuid 迁入 machines/redmibook-laptop.scm 档案（键 esp-uuid/swap-uuid/btrfs-label/btrfs-uuid）；information.scm 的消费点（file-systems.scm、kernel.scm、boot.scm 等全部 grep）改 `(machine-required '<key>)`。information.scm 里剩下的非机器数据（%btrfs-mount-opts 等）评估是否移入 lib/system/file-systems.scm，information.scm 变空则删文件并更新装配（config.scm 的 load 列表）。
- T2：kernel.scm microcode 的 if 加例外注释（按上面裁决原文）。
- T3：derivation 第一层验证（gz9xisfh8…）——注意：机器数据搬家不换值，derivation 应该逐字一致；档案值访问顺序若变化可能影响（alist 顺序），保持档案新键插入位置不影响既有键序。
- T4：machines/ 档案的散文（这些是机器硬件事实，注释写明每个 uuid 的物理含义，org 的 information 节有相关散文）。

## 交付

commit + derivation 证据 + 消费点清单。information.scm 删除则附装配更新。
