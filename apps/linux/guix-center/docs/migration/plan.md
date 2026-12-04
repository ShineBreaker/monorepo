# W15 迁移依赖图谱与拆分方案

对象：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm`（2172 行，org tangle 产物）。
目标：拆成 guix-center 的纯 Scheme 模块布局（`docs/SPEC.md` §3.1），验收是 `guix system build --derivations` 与 `guix home build --derivations` 的哈希与拆分前逐字相同。

## 0. 事实（可复核）

| 项 | 值 |
| --- | --- |
| `grep -c '^(define' tmp/config.scm` | 16 |
| map.json `define_count` | 16（两者一致） |
| `%home` | 323 到 1198 行，876 行，`home-environment` |
| `%system` | 1200 到 2170 行，971 行，`operating-system` |
| `%system` 的 services 顶层 `(append …)` 参数 | 20 块 |
| `%home` 的 packages 顶层 `(append …)` 参数 | 5 块 |
| `%home` 的 services 顶层 `(append …)` 参数 | 17 块 |
| 顶层导入形式 | `use-modules` 67 条，`use-package-modules` 31 项，`use-service-modules` 16 项，去重后 109 个模块 |
| 被捕获的外部符号 | 407 个（它的局限见 §2.3 与 §5） |
| 非 modules 的 `load` / `include` | 3 个 `load` 加 information.scm 内的 1 个 `include` |
| 机器档案键 | 18 个，分布在 4 个目标模块 |
| 建议目标位置 | 27 个：入口 `config.scm` 加 `modules/` 下 26 个文件 |
| 建议新增 define | 74 个（把 `%system` 与 `%home` 的字段、服务块切片具名；每个连续服务块各自一个，不跨块合并） |

工具：`docs/migration/analyze/`（Go，直接引用仓库内 `internal/sexp`，无正则、无第三方依赖）。

```sh
direnv allow
go run ./docs/migration/analyze        # 重写 docs/migration/map.json 并打印切块清单
go vet ./docs/migration/... && gofmt -l docs/
```

`clusters.json` 手写，程序合并时做两件事：把每个簇现有 define 的外部符号并成 `external_refs`，并校验 16 个 define 每个恰好落进一个簇（不成立就直接非零退出）。所以 `map.json` 可以被重新生成，拆分建议不会丢。

## 1. map.json 的形状

- `defines`：16 条，每条给 `name` `line` `end_line` `kind`（值形式的 head，过程记为 `procedure`）`refs`（本文件 define 之间的引用）`refs_external`（非本文件 define 的符号）`machine_keys` 与 `value_fields`（只对 `%home` `%system` 填）。
- `topo_order`：被引用者在前。`%system` 在最后，`%home` 在它前面；文件系统的 9 个 define 排在最前。
- `clusters`：27 条，每条给目标文件路径、现有 define、新增 define（带源行区间与一句说明）、理由、该簇现有 define 的外部符号并集。
- `external_packages`：9 个包对象，按位置启发式取（`kernel` `firmware` `kernel-loadable-modules` `packages` 列表与 `inputs` `file-append` 参数）。已排除本文件自己的 define。
- `external_modules` 与 `module_refs`：109 个去重模块名；`use-package-modules` 展开成 `(gnu packages X)`，`use-service-modules` 展开成 `(gnu services X)`，`form` 字段标来源形式。
- `machine_refs` 与 `machine_key_consumers`：前者按 define 聚合键，后者给出每个键在源文件的行号与将来所属模块。
- `homed`：`guix-home-service-type` 在 2167 行，`%home` 作为它的配置值被消费。
- `loads`：1、2、279 行的三个 `load`。
- `structure`：`%system` 16 个字段、20 个服务块、52 个服务条目；`%home` 2 个字段、5 个包块、17 个服务块、22 个服务条目，全部带行区间。

`refs_external` 里混着记录字段名（`mount-point`、`adaptive?`）、gexp 内绑定（`OPEN_WRITE`）和频道符号。这是“出现在求值位置的非本文件符号”的字面集合，不是“需要补的 import 清单”；§2.3 与 §5 给出裁剪办法。

## 2. 模块清单

入口 `config.scm` 加 26 个模块文件，共 27 个目标位置。16 个 define 各落进一个文件，无遗漏无重复（程序校验 `clusters_cover_all_defines_once: true`）。

### 2.1 现有 16 个 define 的落点

| define | 行 | 落点 |
| --- | --- | --- |
| `%mapped-devices-config` `%tmpfs` `%persist-filesystem` `%data-filesystem` `%bind-mounts` `%efi-filesystem` `%v1-freezer-filesystem` `%file-systems-config` `%swap-devices` | 132-216 | `modules/system/file-systems.scm` |
| `home-daemon-service` `root-daemon-service` `root-one-shot-service` | 218-278 | `modules/lib/helpers.scm` |
| `blue-fix` `steam-fixed` | 282-321 | `modules/packages/custom.scm` |
| `%home` `%system` | 323、1200 | 入口 `config.scm` |

### 2.2 从 `%home` 与 `%system` 切出的新 define（74 个）

源行区间即切块边界，全部来自 `map.json` 的 `structure`。

| 目标文件 | 新增 define（源行） |
| --- | --- |
| `modules/system/base.scm` | `%host-name`(1227) `%timezone`(1226) `%locale`(1228) `%name-service-switch`(2170) |
| `modules/system/kernel.scm` | `%system-initrd`(1202-1204) `%system-firmware`(1205) `%system-kernel`(1206) `%system-kernel-arguments`(1208-1222) `%system-kernel-loadable-modules`(1224-1225) `%system-sysctl-services`(1844-1877) |
| `modules/system/boot.scm` | `%system-bootloader`(1252-1254) |
| `modules/system/users.scm` | `%system-users`(1229-1251) `%system-pam-limits`(1878-1888) `%system-oo7-pam`(2103-2129) |
| `modules/system/substitutes.scm` | `%system-substitute-services`(1480-1498) `%system-guix-configuration`(2019-2045，提成函数) |
| `modules/system/networking.scm` | `%system-networking-services`(1631-1735) `%system-dnsmasq-service`(1736-1743) `%system-static-networking`(1762-1772) |
| `modules/system/virtualization.scm` | `%system-virtualization-services`(1744-1761) `%system-virtlog-service`(1773-1774) `%system-waydroid-services`(1775-1801) |
| `modules/system/hardware.scm` | `%system-udev-services`(1499-1539) `%system-tuned-service`(1540-1560) `%system-ppd-switch-service`(1561-1620) `%system-usb-autosuspend-udev`(1621-1630) `%system-kernel-modules-services`(1802-1843) `%system-kanata-service`(2010-2012) `%system-bluetooth-service`(2062-2066) `%system-earlyoom-service`(2067-2074) `%system-fingerprint-udev`(2093-2095) `%system-fprintd-service`(2096-2098) `%system-opentabletdriver-service`(2150-2151) `%system-rtkit-service`(2152-2153) `%system-thermald-service`(2159-2163) |
| `modules/system/base-services.scm` | `%system-console-services`(1319-1324) `%system-base-daemons`(1325-1444) `%system-nix-ld-service`(1445-1479) `%system-machine-id-service`(1889-1923) `%system-xdg-dirs-service`(1942-1962) `%system-mysql-service`(2148-2149) |
| `modules/system/fs-services.scm` | `%system-fs-services`(1924-1941) `%system-trash-utab-service`(1963-2009) `%system-udisks-service`(2164-2166) |
| `modules/system/desktop-services.scm` | `%system-desktop-modifications`(2013-2058) `%system-block-qq-hosts`(2059-2061) `%system-fingerprint-pam`(2075-2092) `%system-gamemode-service`(2099-2100) `%system-gvfs-service`(2101-2102) `%system-greetd-service`(2130-2141) `%system-hibernate-polkit`(2142-2147) `%system-sunshine-service`(2154-2158) |
| `modules/packages/system.scm` | `%system-packages`(1260-1315) |
| `modules/packages/custom.scm` | `%home-custom-packages`(546-548) |
| `modules/packages/home-desktop.scm` | `%home-desktop-packages`(326-370) |
| `modules/packages/home-terminal.scm` | `%home-terminal-packages`(371-390) |
| `modules/packages/home-devtools.scm` | `%home-devtools-packages`(391-484) |
| `modules/packages/home-user.scm` | `%home-user-packages`(485-545) |
| `modules/home/default-apps.scm` | `%home-default-apps-services`(551-635) |
| `modules/home/desktop-services.scm` | `%home-desktop-services`(636-666) `%home-essential-services`(667-700) |
| `modules/home/services.scm` | `%home-tool-services`(702-711、712-774、775-786、787-852、853-861、862-895、896-961) `%home-neomacs-service`(962-1043) `%home-telemetry-service`(1184) |
| `modules/home/environment.scm` | `%home-environment-variables`(1111-1183) `%home-file-extras`(1101-1110) |
| `modules/home/fonts.scm` | `%home-font-services`(1185-1197) |
| `modules/home/dotfiles.scm` | `%home-dotfiles-services`(1044-1074) `%home-dotfiles-links`(1075-1100) |
| `config.scm` | `%system-home-service`(2167-2168) |

`modules/system/virtualization.scm` 不在 `docs/SPEC.md` §3.1 的清单里。加它的理由：libvirt、rootless-podman、virtlog、waydroid 共 8 个条目在逻辑上与网络、基础服务都不同族；若不加，这 8 条只能塞进 base-services.scm 与 networking.scm。落地时同步改 SPEC §3.1 一行。

### 2.3 导入

事实（`gnu.scm` 的 `%public-modules`）：`(gnu)` 是一个复合模块，公开接口包含 `(gnu system)`、`(gnu system mapped-devices)`、`(gnu system file-systems)`、`(gnu bootloader)`、`(gnu bootloader grub)`、`(gnu system keyboard)`、`(gnu system pam)`、`(gnu system shadow)`、`(gnu system linux-initrd)`、`(gnu system nss)`、`(gnu services)`、`(gnu services base)`、`(gnu packages)`、`(gnu packages base)`、`(guix gexp)`。`use-package-modules` 与 `use-service-modules` 也是 `(gnu)` 导出的 `syntax-rules`，展开成 `(gnu packages X)` 与 `(gnu services X)`。

| 文件 | 导入 |
| --- | --- |
| `config.scm`（入口） | 原样保留现有三块，追加各 `(load "modules/…")` |
| `modules/system/file-systems.scm` | `(gnu)`：`file-system` `file-system-label` `mapped-device` `luks-device-mapping` `swap-space` `uuid` `%base-file-systems` |
| `modules/lib/helpers.scm` | `(gnu)`（`service` `simple-service` `shepherd-service` `shepherd-root-service-type`）加 `(gnu services shepherd)` |
| `modules/packages/custom.scm` | `(guix packages)`、`(gnu packages guile)`、`(bluebox packages blue)`、`((nongnu packages game-client) #:select (steam))` |
| `modules/system/base.scm` | `(gnu)` |
| `modules/system/kernel.scm` | `(gnu)`、`(nongnu system linux-initrd)`、`((gnu packages video) #:select (kvmfr-linux-module))`、`(jeans packages hardware)`（`v4l2loopback-linux-module`）、`use-service-modules sysctl` |
| `modules/system/boot.scm` | `(gnu)`、`(rosenthal bootloader limine)` |
| `modules/system/users.scm` | `(gnu)`（含 `%root-account` `pam-limits-service-type` `pam-root-service-type`）、`use-package-modules shells`（`fish`） |
| `modules/system/substitutes.scm` | `(gnu)`（`guix-service-type` `guix-configuration` `guix-extension`）、`(gnu packages package-management)`（`guix-for-channels`）、`(guix channels)` |
| `modules/system/networking.scm` | `(gnu)`、`(guix gexp)`、`use-service-modules networking`、`(jeans services tools)` 一类频道模块（nftables 之外的脚本服务来自频道侧，按 §5 的回路补齐） |
| `modules/system/virtualization.scm` | `(gnu)`、`use-service-modules virtualization` |
| `modules/system/hardware.scm` | `(gnu)`、`(guix gexp)`、`use-package-modules hardware`（`ddcutil` `light` `fprintd`）、`use-service-modules pm desktop linux` |
| `modules/system/base-services.scm` | `(gnu)`、`(guix gexp)`、`(guix packages)`、`use-service-modules linux containers` |
| `modules/system/fs-services.scm` | `(gnu)`、`(guix gexp)`、`(guix modules)`（`source-module-closure`） |
| `modules/system/desktop-services.scm` | `(gnu)`、`(guix gexp)`、`use-service-modules desktop xorg pam-mount` |
| `modules/packages/system.scm` | `(gnu)`（`specifications->packages` `%base-packages`） |
| `modules/packages/home-*.scm` | `(gnu)`；`home-user.scm` 还要 `(guix packages)`（`fprintd-next` 等频道包） |
| `modules/home/*.scm` | `(gnu home)`、`(gnu home services)`、`(guix gexp)`，以及原文件对应的 `(gnu home services …)`、`(jeans home services …)`、`(rosenthal home services …)`、`(nosd home services desktop)` |
| `modules/machines.scm` 与 `modules/machines/<host>.scm` | 纯 Guile，不允许任何 `(gnu …)` / `(guix …)` 绑定 |

裁剪规程：先每个文件放上表里列出的导入，再靠构建回路收敛。`guix system build --derivations` 报的 `unbound variable` 就是缺的导入，逐条补到该模块文件头，不补到入口。`#:select` / `#:hide` 那四条必须保持原样与原有相对顺序（见 §5 R3）。

### 2.4 load 顺序

入口第 0 步是 `(load "modules/machines.scm")`，位置在任何 `use-modules` 之前，因为它必须纯 Guile（访问器与选择器）。之后按下列顺序 `load` 模块；所有被 load 的值都是纯数据或纯过程，除下列硬约束外顺序可换，但为 diff 稳定建议固定成这个顺序。

1. `modules/system/file-systems.scm`
2. `modules/lib/helpers.scm`（3 个服务构造器）
3. `modules/packages/custom.scm`
4. `modules/system/base.scm`
5. `modules/packages/system.scm`
6. `modules/system/kernel.scm`
7. `modules/system/boot.scm`
8. `modules/system/users.scm`
9. `modules/system/substitutes.scm`
10. `modules/system/networking.scm`
11. `modules/system/virtualization.scm`
12. `modules/system/hardware.scm`
13. `modules/system/base-services.scm`
14. `modules/system/fs-services.scm`
15. `modules/system/desktop-services.scm`
16. `modules/packages/home-desktop.scm`
17. `modules/packages/home-terminal.scm`
18. `modules/packages/home-devtools.scm`
19. `modules/packages/home-user.scm`
20. `modules/home/default-apps.scm`
21. `modules/home/desktop-services.scm`
22. `modules/home/services.scm`
23. `modules/home/environment.scm`
24. `modules/home/fonts.scm`
25. `modules/home/dotfiles.scm`
26. 入口定义 `%home`，再定义 `%system`，文件最后一行仍是 `%system`

硬约束：`modules/system/file-systems.scm` 用到 information.scm 的 `%luks-uuid` 等，必须在入口的两个 `load` 之后；`modules/lib/helpers.scm` 必须在任何调用 `root-daemon-service` / `root-one-shot-service` 的服务模块之前；`modules/packages/custom.scm` 必须在引用 `blue-fix` / `steam-fixed` 的 home 包清单之前。

入口 `%system` 的字段改成引用，形状如下（服务块的顺序必须与今天的 `(append …)` 逐块对应）：

```scheme
(define %system
  (operating-system
   (initrd %system-initrd)
   (firmware %system-firmware)
   (kernel %system-kernel)
   (kernel-arguments %system-kernel-arguments)
   (kernel-loadable-modules %system-kernel-loadable-modules)
   (timezone %timezone)
   (host-name %host-name)
   (locale %locale)
   (users %system-users)
   (bootloader %system-bootloader)
   (mapped-devices %mapped-devices-config)
   (file-systems %file-systems-config)
   (swap-devices %swap-devices)
   (packages %system-packages)
   (services
    (append %system-console-services
            %system-base-daemons
            %system-nix-ld-service
            %system-substitute-services
            %system-udev-services
            %system-tuned-service
            %system-ppd-switch-service
            %system-usb-autosuspend-udev
            %system-networking-services
            %system-dnsmasq-service
            %system-virtualization-services
            %system-static-networking
            %system-virtlog-service
            %system-waydroid-services
            %system-kernel-modules-services
            %system-sysctl-services
            %system-pam-limits
            %system-machine-id-service
            %system-fs-services
            %system-xdg-dirs-service
            %system-trash-utab-service
            %system-kanata-service
            %system-desktop-modifications
            %system-block-qq-hosts
            %system-bluetooth-service
            %system-earlyoom-service
            %system-fingerprint-pam
            %system-fingerprint-udev
            %system-fprintd-service
            %system-gamemode-service
            %system-gvfs-service
            %system-oo7-pam
            %system-greetd-service
            %system-hibernate-polkit
            %system-mysql-service
            %system-opentabletdriver-service
            %system-rtkit-service
            %system-sunshine-service
            %system-thermald-service
            %system-udisks-service
            %system-home-service))
   (name-service-switch %name-service-switch)))
```

上面 41 项的先后就是源文件里服务块首次出现的行号顺序。簇不等于连续的 append 段：`%system-static-networking`（1762）夹在 virtualization 的两个 define 之间，`%system-oo7-pam`（2103）夹在 desktop-services 的块中间，所以 append 必须按源行号交错，不能按簇排。

`%system-desktop-modifications` 内部仍是 `(modify-services %desktop-services …)`，只把 `(guix-service-type config => …)` 那一支换成 `(guix-service-type config => (%system-guix-configuration config))`。`modify-services` 的子句不能跨文件单独存在，所以只能提成函数，不能提成值。

## 3. D3：把 `%home` 从 `guix-home-service-type` 里拿出来

现状：`%home` 在 323 行定义，只在 2167 行被 `(service guix-home-service-type (list (list username %home)))` 消费。依赖方向是 `%system → %home`，拓扑序已反映（`%home` 在 `%system` 前）。

代价与步骤：

1. 先把 `%home` 的体切成 §2.2 里的 5 个 home 包 define 与 11 个 home 服务 define。这一步与 D3 无关，是 D3 的前提。切完 `%home` 只剩 packages 与 services 两个 `(append …)`。
2. 起步阶段**不要**建 `home.scm`：`(define %home (home-environment …))` 留在入口。SPEC §3.1 把 `home.scm` 标为可选，理由正是这种“Home 嵌在系统里”的形状。
3. 需要独立入口时再搬：把 `(define %home …)` 整块移到 `home.scm`，入口在 `%system` 之前 `(load "home.scm")`，并删掉入口里的同名 define。因为打包器把 `(load …)` 原样内联，产物与今天逐字等价，derivation 不变。
4. 独立 `home.scm` 的两个额外代价：一是它不能只是 `load` 一堆模块，必须自带导入块（`(gnu home)` 一族）并在末尾写 `%home`，导入与入口重复；二是它要靠 machines.scm 与 information.scm（`username`、`%data-dirs`），裸跑 `guix home build home.scm` 时这两个 `load` 的路径见 §5 R1。
5. 代价里没有“Home 与系统 split 会影响 derivation”：`guix-home-service-type` 的配置值就是 `%home` 这个记录，define 放在哪个文件不进入 store 路径。验证：`guix home build --derivations` 与 `guix system build --derivations` 各跑一次拆分前后对照。

## 4. D4：机器抽象迁移

现状（`source/machines.scm`，100 行）：`%machine-profiles` 是一个“档案列表”，每份档案是 `(cons 'key value)` 组成的关联表；`%machine-id` 是选择器；`%machine` 用 `let loop` 找到当前档案（不能用 srfi-1 的 `find`，因为本文件在 `use-modules` 之前 load）；`machine-ref` 缺字段返回默认值，`machine-required` 缺字段直接 `error`。

目标形状（SPEC §5.1）：`machines` 板块说明书加每机一个 `modules/machines/<host>.scm` 的 `(define %machine '((key . value) …))` 键值表。

具体映射：

1. `source/machines.scm` 搬到 `modules/machines.scm`，只留选择器与访问器；档案搬成 `modules/machines/redmibook-laptop.scm`，内容是 `(define %machine '((id . "redmibook-laptop") (host-name . "BrokenShine-Laptop") …))`。选择器变成
   `(load (string-append (dirname (current-filename)) "/machines/" %machine-id ".scm"))`。
   这样做的两个好处：机器文件按自己的目录解析，不依赖 cwd；`modules/machines.scm` 无论被内联还是被裸 load 都自洽。这一搬与 SPEC §5.1“访问器由配置仓库的 modules/machines.scm 定义”一致。现有档案共 20 个键（`grep -c "^    (cons '" source/machines.scm`）。
2. 必须保持“纯 Guile、在任何 `use-modules` 之前被 load”这条约束：机器文件里不能出现包对象、`local-file`、`(gnu …)` 绑定，否则 `modules/machines.scm` 会在导入之前求值失败。现有档案里的 `tuned-dir` 是字符串（`"../source/files/tuned"`），符合约束。
3. 换机流程（复制档案、改 `%machine-id`、改字段）不变，只是档案从“列表里的一段”变成“一个文件”。选不到档案的 `error` 提示要改成列出 `modules/machines/*.scm` 的文件名。`source/information.scm` 第 17 行有一处兜底 `(load (string-append (dirname (current-filename)) "/machines.scm"))`，这条路径必须改成 `../modules/machines.scm`，否则单独 load information.scm 时会找不到文件。
4. machines 板块说明书（`guix-center/modules/machines/module.scm`）以一个 `(alist (file "modules/machines/redmibook-laptop.scm") (define '%machine))` 集合呈现整张键值表，加一个 `(scalar (file "modules/machines.scm") (define '%machine-id))` 供切换机器。机器文件里的值是字符串的对可编辑（SPEC §5.1 的 A2），`kernel-hardware-arguments`、`tuned-profiles`、`ppd-ac`、`ppd-battery` 是引用或嵌套列表的对，只读展示。
5. 信息文件（`source/information.scm`）**不迁入 `modules/`**：`tools/rescue-chroot.sh`、`tools/linux-setup/scripts/subvol-setup.sh`、`tools/emergency-blue.sh`、`tools/provision-check.sh` 都以 `source/information.scm` 的字面路径正则解析 `%btrfs-subvolumes`、`%luks-uuid` 等字段，`README.org` 的换机流程也写死该路径。移动它会同时打破四个脚本，收益为零。`source/machines.scm` 搬走后，`README.org` 第 78 行的换机说明要跟着改成 `modules/machines.scm`，`machines.scm` 头部注释里对 `information.scm` 路径的描述也要改；除 README 的这处，没有脚本按字面路径读 `machines.scm`。

18 个机器键与消费点（`map.json` 的 `machine_key_consumers`，行号是当前 `tmp/config.scm`）：

| 键 | 行 | 迁移后所在模块 |
| --- | --- | --- |
| `microcode` | 1202 | `modules/system/kernel.scm` |
| `kernel-hardware-arguments` | 1210 | `modules/system/kernel.scm` |
| `host-name` | 1227 | `modules/system/base.scm` |
| `controller-vid` `controller-pid` | 1508、1510 | `modules/system/hardware.scm` |
| `sayodevice-vid` | 1525 | `modules/system/hardware.scm` |
| `ichip-vid` `ichip-pid` | 1532、1534 | `modules/system/hardware.scm` |
| `tuned-dir` `tuned-profiles` | 1552、1555 | `modules/system/hardware.scm` |
| `ppd-ac` `ppd-battery` | 1558、1559 | `modules/system/hardware.scm` |
| `ac-supply-name` | 1572 | `modules/system/hardware.scm` |
| `thermald-adaptive?` `thermald-ignore-cpuid?` | 2161、2162 | `modules/system/hardware.scm` |
| `cpu-cores` `guix-max-jobs` `guix-http-proxy` | 2032、2035、2039 | `modules/system/substitutes.scm` |

档案 20 个键里有 18 个进入上表。剩下两个：`id` 供选择器使用；`cpu-vendor` 在 `tmp/config.scm` 里没有任何引用（`grep cpu-vendor` 无命中，KVM 参数已直接写进 `kernel-hardware-arguments`），迁移时原样保留、不要删，它是换机时选微码与 KVM 参数名的档案字段，未来机器板块要用它做说明。另有一条现状事实：`thermald-adaptive?` / `thermald-ignore-cpuid?` 用 `machine-required` 读取，而它遇 `#f` 会 `error`，所以这两个键当前只能写 `#t`；迁移不改这条语义，但机器板块的键值表编辑器要挡住 `#f`。

## 5. 风险点与验证

每条给“为什么会漂”和“怎么证明没漂”。基线命令：

```sh
cd /home/brokenshine/Projects/dotfiles/guix/Guix-configs
guix system build --derivations tmp/config.scm   > /tmp/before.txt   # 拆分前，从当前 tangle 产物
guix home   build --derivations tmp/config.scm   >> /tmp/before.txt
# 拆分后，对打包器产出的 tmp/config.scm 重跑同两条
diff /tmp/before.txt /tmp/after.txt
```

R1 非 modules 的 `load` 与 `include`。当前 `tmp/config.scm` 第 1、2 行是 `(load "../source/machines.scm")` 与 `(load "../source/information.scm")`，第 279 行是 `(load "../source/files/kernel/linux-cachyos.scm")`（迁移后第 1 行换成 `(load "modules/machines.scm")` 这一条 modules 内的 load，另两条不变）；`information.scm` 内部还有 `(include "./channel.lock")`，`linux-cachyos.scm` 内部有 `(load (string-append (dirname (current-filename)) "/machines/…"))`。这三条 `load` 与那一条 `include` 都在文件被**读取**时解析：`load` 相对“含有该 load 形式的文件”所在目录，`include` 同理。因此打包器只允许内联 `modules/` 下的 `load`，这几条必须原样留在产物里，并且继续写成相对 `tmp/` 的 `../source/...`。若把它们也内联，`include "./channel.lock"` 会变成读 `tmp/channel.lock`，`(dirname (current-filename))` 会变成 `tmp/`，两处都会立刻失败或读到别的文件。验证：拆分后 `grep -n 'load\|include' tmp/config.scm` 的这几行与拆分前逐字相同；`guix system build --derivations` 哈希相同。

R2 `local-file` / `plain-file` / `program-file` 的相对路径基准。Guix 的 `local-file` 按“该形式所在的源文件”解析相对名，所以同一段代码在 `tmp/config.scm` 里是相对 `tmp/`，在 `modules/system/hardware.scm` 里就是相对 `modules/system/`。打包内联后基准仍是 `tmp/`（与今天一致），裸跑入口则基准变成模块目录（**会失败**，不会静默漂）。因此：模块文件里所有相对路径沿用“相对 `tmp/`”的写法，与 SPEC §3.1 的约定一致；验收只对打包产物做。另外 `local-file` 的 store 文件名只取 basename，路径目录不进哈希，所以日后把 `tmp/*.conf` 搬进 `modules/system/assets/` 只要内容逐字相同，derivation 不变，但仍要按 R2 的方式复核。验证：`grep -c local-file tmp/config.scm` 前后都是 17，且逐行 `diff` 产物的 `local-file` 参数相同。

R3 `use-modules` 的顺序与冲突修饰。当前有 4 条带修饰的导入：`((gnu packages power) #:hide (tuned))`、`((gnu packages video) #:select (kvmfr-linux-module))`、`((gnu services desktop) #:select (kanata-service-type kanata-configuration))`、`((nongnu packages game-client) #:select (steam))`。`#:hide (tuned)` 说明存在同名绑定冲突，谁后导入谁生效；把这条挪到别的相对位置就可能换掉 `tuned` 的来源，从而改变 `tuned-configuration` 的 derivation。做法：三条主导入块在每个模块文件里保持原有相对顺序，`#:hide` / `#:select` 原样复制，不做合并与去重。验证：`diff` 两次 `guix system build --derivations` 的输出；另外 `guix system build` 若报 record 谓词不匹配，多半就是这条。

R4 服务清单顺序。`%system` 的 services 是 20 个 `(append …)` 参数，`%home` 是 17 个。Guix 把服务清单 fold 成系统 derivation，某些服务（`file-union`、activation、`etc-service`）的先后会影响产物内容。切片时保留块内条目顺序与块间顺序，`%system` 的 `(append …)` 参数顺序照抄今天。验证：哈希对照即判定；若不一致，先二分 `(append …)` 的块顺序。

R5 包清单顺序。profile 按包名排序，顺序通常无关，但同名不同输出的包（`kitty` 与 `kitty:terminfo`）与 `(list nss "lib/nss")` 这类带输出的条目依赖条目形状而不是顺序。切片时按块整体搬运，不改块内顺序。验证：同上哈希对照。

R6 `define*` 的默认参数在模块环境求值。`root-one-shot-service` 的默认值里有 `%default-modules`，`home-daemon-service` 的默认值里有 `#~(environ)`。搬到 `modules/lib/helpers.scm` 后，默认值在**该模块**的环境里求值，`%default-modules` 必须在那里可见（它来自 `(gnu services shepherd)` 一侧）。写成调用时求值的默认参数，缺导入会在调用时才炸，属延迟失败。验证：`guix system build` 会走到这些调用点；另跑 `guile -c '(use-modules (gnu)) (load "modules/lib/helpers.scm")'` 做一次装载冒烟。

R7 频道符号必须自带导入。`blue-fix` 用 `(bluebox packages blue)` 的 `blue`；`steam-fixed` 用 `(nongnu packages game-client)` 的 `steam`；`v4l2loopback-linux-module` 来自 `jeans` 频道；`limine-efi-removable-bootloader` 来自 `(rosenthal bootloader limine)`；`nix-ld`、`%default-nix-ld-libraries`、`home-fcitx5-*`、`home-msime-*`、`home-neomacs-*`、`home-nosdshell-*`、`home-telemetry-*` 来自 jeans/nosd/rosenthal 频道。这些在 `(gnu)` 里都没有，切片时必须随块带走对应 `use-modules` 行，否则报 `unbound variable`。验证：构建报错驱动，再加 `grep -c` 统计各文件的 `use-modules` 行数不减少。

R8 `use-package-modules` / `use-service-modules` 是 `(gnu)` 导出的宏。模块文件若只用这两个宏而不 `(use-modules (gnu))`，单文件装载会失败；打包后由于入口的导入在前面，反而能过。验证：对每个模块文件做一次 `guile -c '(use-modules (gnu)) (load "…")'` 冒烟，保证不靠入口的导入“搭便车”。

R9 `include "./channel.lock"` 与 `(guix channels)` 的绑定。`guix-channels` 定义在 information.scm，被 `%system` 的 `guix-service-type` 分支消费（2043 行）。切片后 `guix-channels` 由 information.scm 提供，`substitutes.scm` 不能自己定义同名变量。验证：`guix system build` 若报 `unbound-variable: guix-channels` 就是漏了这次引用。

R10 `modify-services` 的子句不能拆。见 §2.4 最后一段：`delete` 子句与 `elogind` / `ntp` 的 `config =>` 子句必须留在同一个 `(modify-services …)` 形式里，只有 `guix-service-type` 那一支可以提成函数。验证：哈希对照；若把子句拆成变量，Guile 会直接报语法错误。

R11 打包器语义。打包必须是“纯文本内联 `modules/` 下的 `(load "…")`，其它字节不动”，否则 R1、R2 两条会同时踩。验证：`bash tools/emergency-blue.sh` 的 `config_is_fresh` 与 tangle 路径需要跟着改成“入口是 config.scm，产物是 tmp/config.scm”，并在拆分前后各跑一次 `guix system build --derivations`。

R12 预期内的文本差异。`/run/current-system/configuration.scm` 与历史代的 `configuration.scm` 是文本 diff，拆分后文件的注释与缩进变了，第一次部署的 diff 会很大。这不是漂移，derivation 相同即可。SPEC §3.2 已说明首次部署的 diff 会“显得很多”。

## 6. 特殊形状

1. `(map (lambda …))` 与 `(let …)` 生成的服务块。`%system` 有 20 个服务块，其中 4 个是表达式而不是 `(list …)`：`(map (lambda (tty) (service kmscon-service-type …)) '("tty2" …))`（1319）、`(let ([bees-uuid …] [user-password-script …]) (list …))`（1325）、两个 `let*`（1561 的 ppd 切换脚本、1631 的 secrets 与 render-script）。切片时整个表达式是一个新 define 的值，不能把 `map` 展开成 5 个 `(service …)`：展开会改变服务清单长度与顺序，derivation 可能变。同理 `%persist-filesystem`（157，`match-lambda`）、`%bind-mounts`（179）、tuned profiles 的 `map`（1544）、jdk 的 `map`（1103）、默认应用的 `append-map` + `match-lambda`（552）都整块搬。
2. `simple-service` 激活脚本。全文出现 38 次 `simple-service`，另有 7 处 `(with-imported-modules …)` 构建期包装，逐个记在下面，切片时随宿主表达式整块搬：`root-daemon-service 'beesd` 里的 `(program-file "beesd-run" …)`（1388）、1631 行 `let*` 里 `render-script` 闭包的 `computed-file`（1648，nm-dispatcher、nftables-reconcile、mihomo-run 三个脚本都走它）、`simple-service 'nm-networkmanager-files`（1711）、`'persistent-machine-id`（1890）、`root-one-shot 'cleanup-/tmp`（1925）、`'create-xdg-dirs`（1943）、`root-one-shot 'trash-utab`（1965）。这些 `#~` 里的 `#$username`、`#$%data-dirs` 是**宿主侧**引用，切片后仍要能解析到 information.scm 的绑定：`username`、`%data-dirs` 在打包产物里已经由入口的两个 `load` 提供，所以切片只要保持文本不变即可，不要把这些引用改成字面量。`#~` 内嵌的 `(use-modules …)` 是构建期模块，与宿主侧导入无关（analyzer 已跳过这些符号）。
3. tangle 产物的相对引用。`tmp/` 目录里除 `config.scm` 还有 `50-hibernate.rules`、`clipsync.scm`、`logind-lock-bridge.scm`、`mount_options.conf`、`nftables.conf`、`nftables-reconcile`、`mihomo-run`、`nm-dispatcher-trusted-connection`、`smartd.conf`、`v4l2loopback.conf`、`kanata-laptop.kbd`。引用点共 17 处 `local-file`，全部按“相对 `tmp/`”书写。拆分后这些 `local-file` 形式落在 `modules/**` 的文本里，但打包内联到 `tmp/config.scm` 后基准仍是 `tmp/`，所以**路径字符串不改**。唯一例外是 `(local-file "../dotfiles/immutable/utilities/.local/bin/winapps-watchdog")`（708）与 `(local-file "../dotfiles/mutable/tools/adhoc-services/…")`（780）这两条跨仓库相对路径，同样不动。
4. `assume-source-relative-file-name`。两处：`tuned-dir` 拼接（1551）与 secrets 密文路径拼接（1633）。它的作用正是把“运行时拼接出来的相对路径”重新锚到源文件目录，绕开按 cwd 解析。逐字保留，不要因为搬文件而删掉这层包装。验证：`guix system build` 报 `canonicalize-path` 失败就是这层丢了。
5. `(include "./channel.lock")`。在 information.scm 内，属 R1。拆分不碰它。
6. `(define* (home-daemon-service …))` 里的 `#$(if log-file …)` 与 `#$(symbol->string name)`。gexp 内的宿主侧表达式，随过程整体搬进 `modules/lib/helpers.scm` 即可。
7. 文件末尾的裸 `%system`（2172 行）。tangle 把入口的值当最后一行输出，`guix system build config.scm` 取最后的值。迁移后入口仍以 `%system` 结尾；若改成 `home.scm` 独立入口，它必须以 `%home` 结尾。

## 7. 验收自检

```sh
# 1. define 数量对得上
grep -c '^(define' /home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm   # 16
go run ./docs/migration/analyze                                                          # define_count 16
# 2. 覆盖性（程序内校验，不通过则非零退出）
python3 -c "import json;m=json.load(open('docs/migration/map.json'));print(m['source']['clusters_cover_all_defines_once'], m['source']['clustered_defines'])"
# 3. plan.md 的模块表覆盖所有 define：表 2.1 与表 2.2 的 define 名并集 = map.json 的 16 个 name
# 4. derivation 对照（拆分前后各一次）
guix system build --derivations tmp/config.scm
guix home   build --derivations tmp/config.scm
```

本任务只做分析，未改 `tmp/config.scm`、`source/*.scm` 与任何配置仓库文件。

```sh
# 产物
docs/migration/map.json               # 机器可读图谱
docs/migration/plan.md                # 本文件
docs/migration/analyze/main.go        # 生成器
docs/migration/analyze/clusters.json  # 手写拆分建议
```
