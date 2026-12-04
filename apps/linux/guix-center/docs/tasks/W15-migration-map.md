# W15 迁移依赖图谱（纯分析，不改任何文件）

## 背景

要把 `/home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm`（2172 行，org tangle 产物）拆分成 guix-center 的纯 Scheme 模块布局，验收是 `guix system build` derivation 哈希与拆分前完全一致。本任务只做**分析**，产出一份机器可读的依赖图谱与人类可读的拆分建议，**不改任何文件**。

分支：`ShineBreaker/w15-migration-map`。产物放在本仓库 `docs/migration/` 下（两个文件，见下），**完成后 git commit 并附 `git log --oneline -1`**。

## 输入

- `/home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm`（只读）
- `/home/brokenshine/Projects/dotfiles/guix/Guix-configs/source/machines.scm`（机器抽象）
- 本仓库 `docs/SYSTEM-MODEL.md`、`docs/SPEC.md` §3（布局约定）、`internal/config/testdata/repo/`（目标布局实例）

## 产出 1：`docs/migration/map.json`

机器可读，结构：

```json
{
  "defines": [
    {"name": "%system", "line": 1201, "kind": "operating-system",
     "refs": ["%file-systems-config", "%mapped-devices-config", "..."],
     "refs_external": ["linux-cachyos", "limine-efi-removable-bootloader", "..."]}
  ],
  "topo_order": ["%swap-uuid", "...", "%system"],
  "clusters": [
    {"suggestion": "modules/system/file-systems.scm",
     "defines": ["%mapped-devices-config", "%tmpfs", "..."],
     "rationale": "文件系统/LUKS/挂载全家桶"}
  ],
  "external_packages": ["linux-cachyos", "bluez-firmware", "..."],
  "external_modules": ["(gnu)", "(nongnu packages linux)", "..."],
  "machine_refs": [{"define": "%system", "keys": ["host-name", "kernel-hardware-arguments", "microcode"]}],
  "homed": {"line": 323, "note": "home-environment 嵌在 guix-home-service-type"}
}
```

- `refs` 是本文件内 define 之间的引用（`%x` 符号出现在另一 define 体内）。
- `refs_external` 是引用但非本文件 define 的符号（来自 use-modules 的包/服务/变量）。
- `topo_order` 是 define 的拓扑序（被引用者在前）。
- `clusters` 是你建议的模块拆分：按内聚度分组，每组给出目标模块文件路径（遵循 SPEC §3 布局）、包含的 define、一句理由。机器相关参数（`machine-required`/`machine-ref` 消费的键）单独成组。
- 用 sexp 解析而不是正则：可以用本仓库 `internal/sexp`（写个小 Go 程序）或者 Guile 自己读。如果借 internal/sexp，注意它是 internal 包，把分析程序放在 `docs/migration/analyze/` 下用 go.work 联编或者直接在仓库里跑 `go run`。

## 产出 2：`docs/migration/plan.md`

人类可读的拆分方案：

1. 模块清单：每个文件包含哪些 define、use-modules 需要什么、之间的 load 顺序。
2. home-environment 提取方案（D3）：从 guix-home-service-type 里拿出来独立成 home.scm 的代价与步骤。
3. 机器抽象迁移方案（D4）：machines.scm alist → 机器板块说明书+每机模块的具体映射。
4. 风险点清单：哪些地方拆分后 derivation 可能漂移（use-modules 顺序、local-file 相对路径、字符串内嵌路径），每点给验证方法。
5. 特殊形状处理：`(map (lambda …))` 服务生成器、simple-service 激活脚本、tangle 产物（`../tmp/nftables.conf` 的 local-file 相对引用在拆分后的路径修正）。

## 验收

- map.json 覆盖 config.scm 全部 define（数量与 `grep -c '^(define' tmp/config.scm` 一致，报告里给出两个数字）。
- plan.md 的模块清单完整覆盖所有 define，无遗漏无重复。
- `git log --oneline -1` 附在报告。

## 不做

- 不改 config.scm、不写迁移工具、不做实际拆分。
