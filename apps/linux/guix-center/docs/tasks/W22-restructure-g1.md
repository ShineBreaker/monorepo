# W22 G1 配置仓库目录重组 — 纯搬迁加路径修正

## 背景

配置仓库 `/home/brokenshine/Projects/dotfiles/guix/Guix-configs`（分支 migration/pure-scheme，**在该分支上直接工作**，这是配置仓库不是代码仓库）按 `docs/design/STRUCTURE.md` 重组。本任务只做 G1：文件移动、load 路径更新、文件间相对路径修正。**不改任何 define 内容、不碰 use-modules**（G2 由协调者另行处理）。

## 验收红线

`guix system build config.scm -d` 的输出必须仍是 `/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv`：

```sh
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine \
  -C source/channel.lock -- system build config.scm -d
```

在仓库根执行。dev-warning 与 channel 更新噪音忽略；看最后输出的 drv 路径。不等价就停下排查，不许手改文件凑数。

## 移动映射

```
modules/machines.scm                        → machines.scm
modules/machines/redmibook-laptop.scm       → machines/redmibook-laptop.scm
modules/system/base.scm                     → lib/system/base.scm
modules/system/boot.scm                     → lib/system/boot.scm
modules/system/kernel.scm                   → lib/system/kernel.scm
modules/system/users.scm                    → lib/system/users.scm
modules/system/substitutes.scm              → lib/system/substitutes.scm
modules/system/networking.scm               → lib/system/networking.scm
modules/system/virtualization.scm           → lib/system/virtualization.scm
modules/system/hardware.scm                 → lib/system/hardware.scm
modules/system/base-services.scm            → lib/system/services.scm
modules/system/fs-services.scm              → lib/system/fs-services.scm
modules/system/file-systems.scm             → lib/system/file-systems.scm
modules/system/desktop-services.scm         → lib/system/desktop.scm
modules/home/default-apps.scm               → lib/home/default-apps.scm
modules/home/desktop-services.scm           → lib/home/desktop.scm
modules/home/services.scm                   → lib/home/services.scm
modules/home/environment.scm                → lib/home/environment.scm
modules/home/fonts.scm                      → lib/home/fonts.scm
modules/home/dotfiles.scm                   → lib/home/dotfiles.scm
modules/packages/system.scm                 → packages/system.scm
modules/packages/home-desktop.scm           → packages/home-desktop.scm
modules/packages/home-terminal.scm          → packages/home-terminal.scm
modules/packages/home-devtools.scm          → packages/home-devtools.scm
modules/packages/home-user.scm              → packages/home-user.scm
source/files/kernel/linux-cachyos.scm       → lib/shared/linux-cachyos.scm
source/files/kernel/machines/redmibook-pro-16-2024.scm → files/kernel/redmibook-pro-16-2024.scm
source/files/kernel/machines/redmibook-trim.kconfig    → files/kernel/redmibook-trim.kconfig
source/files/kernel/defconfig-cachyos       → files/kernel/defconfig-cachyos
source/files/kernel/machines/patches/       → files/kernel/patches/
```

特例：

- `modules/packages/custom.scm` 拆分（不是移动）：`blue-fix`/`steam-fixed` 两个 define 去 `lib/shared/packages.scm`（新建）；`%home-custom-packages` define 去 `packages/home-custom.scm`（新建）。两文件各自带上原文件的 use-modules 块原样复制（G2 再修剪）。
- `source/information.scm` 保留原位不动（它的拆解属于后续步骤）；config.scm 对它的 load 不变。
- `source/machines.scm`（3 行兼容 loader）原位不动。

## 路径修正清单

1. `config.scm` 的全部 `(load "modules/…")` 改为新路径；`(load "home.scm")` 不变。
2. `machines.scm`（原 modules/machines.scm）内部 `(load (string-append (dirname (current-filename)) "/machines/" …))`：搬走后 dirname 语义不变（仍在根），验证路径拼写。
3. `lib/shared/linux-cachyos.scm` 内部 load machines/redmibook-pro-16-2024.scm 的路径——它现在和资产文件分居 lib/shared 与 files/kernel，**改成绝对锚定**：`(load (string-append (dirname (dirname (dirname (current-filename)))) "/files/kernel/redmibook-pro-16-2024.scm"))`（current-filename 是 lib/shared/linux-cachyos.scm，上三级是仓库根）。验证。
4. `redmibook-pro-16-2024.scm` 内部若引用 trim.kconfig/defconfig 相对路径，同步修正。
5. 全仓 grep `modules/`、`source/files/kernel` 残留引用（含注释里的——注释里的也改，保持一致）。
6. 文件头注释里的「由 docs/migration/split 切出」字样的路径标注更新。

## 执行纪律

- 用 `git mv` 保持历史；新建文件正常 add。
- 提交信息：`refactor(migration): G1 目录重组为程序原生布局`。
- 完成后报告：drv 路径输出、残留引用 grep 结果、git log。
