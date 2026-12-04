# G4c org 散文迁移到实体文档位 — 配置仓库（migration/pure-scheme）

## 背景

config.org 的散文是仓库的真正资产：每个块上方写的为什么、失败模式、操作命令。端到端闭环已验证：实体文档位（define 上方紧贴的 `;;` 注释块）会被模型吸收为集合卡片的 Doc，在 UI 显示。两个试点已完成：lib/shared/packages.scm 的 blue-fix/steam-fixed、packages/home-custom.scm 的 %home-custom-packages（参照它们的格式）。

**纪律**：
- 只加注释不碰代码。注释是词法空白，理论不影响 derivation；完成全部文件后**一次**验证 gz9xisfh8…（system build -d），漂移就是事故（理论上不该发生），报告。
- **冲突警戒**：另一个 worker 正在改 lib/home/desktop.scm 与 files/scripts/（G4 批次一）。本任务**跳过 lib/home/desktop.scm**，其余文件随意。
- 提取规则（STRUCTURE.md 零点五节）：操作命令保留原文；推理性散文保留结论、删演进史；导航索引表不迁移；noweb 开关不迁移。压缩比参考试点：一段散文 2-4 行注释。
- 文档位格式：define 上方紧贴（之间只有换行不许空行）的 `;;` 注释块；空行隔开的注释块不算文档位。注释宽度约 76 列内折行。

## 范围

按 docs/design/PROSE-MIGRATION.md 的 77 块清单（骨架），对照 source/config.org 逐节提取。优先级排序：

1. **高价值**：服务相关节（剪切板桥接、flatpak、cpu-dma、logind、kb-backup、winapps-watchdog、adhoc）——这些是用户日常要维护的，失败模式与操作命令都在 org 里。对应 lib/home/services.scm、lib/system/services.scm、lib/system/networking.scm、lib/system/hardware.scm、lib/system/fs-services.scm。
2. **中价值**：sysctl 调优、tuned、udev 规则、虚拟化、mihomo/nftables（网络节散文最长最全）。
3. **低价值**：包列表各节（已经有分组注释风格，散文少）、环境变量（XDG 变量的说明）、font。

每节散文落到**对应 define 上方**；一节散文描述的是整个集合（如网络节总述）就落在集合 define；描述的是单个服务/机制细节就落在那个服务的 define 或紧跟的注释位。拿不准归属的记在报告「存疑清单」，不要硬塞。

机器档案散文（machines/ 节的说明）落在 machines/redmibook-laptop.scm 文件头或 %machine define 上方。

## 不做

- lib/home/desktop.scm（G4 批次一冲突）。
- source/config.org 本身不动（历史档案）。
- 代码改动、结构调整。
- 没散文的 define 不要硬写注释（宁缺毋滥）。

## 交付

- 每文件一个 commit（docs 前缀）或按文件分组几个 commit。
- 最终 derivation 验证证据。
- 报告：提取了多少节、跳过多少、存疑清单。
