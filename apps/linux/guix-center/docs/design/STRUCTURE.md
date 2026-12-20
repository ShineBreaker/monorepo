<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 配置仓库结构契约（STRUCTURE）

本文规定 Guix Center 原生管理的配置仓库结构与读写边界，作为日常维护、`guix-config-migration` 与 `cmd/gcmigrate` 的单一真相源。核心立论：配置仓库在迁移完成后成为 Guix Center 的序列化格式，一切形状以程序可精确最小字节编辑且 fail-closed 为准。

## 1. 目录布局

```text
<config-repo>/
  config.scm                  # System 入口：按拓扑序 load 模块并定义 %system
  home.scm                    # 可选 Home 入口：定义 %home（独立 Home 模式）
  channels.scm                # 频道声明清单
  channel.lock                # 锁定频道提交（部署管线强制校验）
  machines.scm                # 机器选择器（按 %machine-id 路由到单机档案）
  machines/<host>.scm         # 每台机器一份纯数据 alist 档案 (define %machine '((k . v) …))
  lib/
    system/*.scm              # 系统域模块（kernel、hardware、networking、desktop、services 等）
    home/*.scm                # Home 域模块（packages、services、desktop、env 等）
    shared/*.scm              # 跨层共享常量、辅助过程与通用片段
  packages/*.scm              # 仓库自定义包 define（与规格清单分离）
  files/
    scripts/*                 # 外置可执行脚本（保持 +x，供 local-file / %repo-file 引用）
    rules/*                   # 静态配置文件、udev 规则、nftables/tuned 等外置材料
    secrets/*.age             # 密文材料（私钥绝不入库）
  guix-center/
    repo.scm                  # 可选仓库清单（自定义入口、多主机入口、仓库内 -L 模块根）
    modules/<id>/module.scm   # 可选私有说明书（collections / settings / actions / status / scripts / secrets）
  tmp/                        # 运行期展开产物（.gitignore 忽略，不入文件浏览清单）
```

采用标准 `(define-module …)` + `-L` 布局的社区仓库（Level 2–3）无需强制展平：在 `guix-center/repo.scm` 声明自定义入口与仓库内 `-L` 目录后，Guix Center 与特权助手的白名单（`internal/priv/whitelist.go`）直接兼容；需要收敛为单入口 `load` 布局时使用 `gcmigrate flatten-modules`。

### 1.1 可选仓库清单 `guix-center/repo.scm`

顶层必须是单个 `(键 . 值)` 或 `(键 值 …)` 关联表；未知键、重复键、越界路径与指向仓库外的符号链接均返回 `errs.ErrValidation`：

```scheme
((entry . "systems/thinkpad.scm")            ; 可选默认 System 入口
 (home-entry . "home/thinkpad.scm")          ; 可选默认 Home 入口；空串表示无独立 Home
 (load-paths "." "modules")                  ; 可选仓库内 -L 模块根目录（必须存在）
 (channels . "channels.scm")                 ; 可选频道文件覆写
 (lock . "channel.lock")                     ; 可选频道锁覆写
 (hosts                                      ; 可选多主机入口清单
   ((name . "thinkpad")
    (title . "ThinkPad X1")
    (entry . "systems/thinkpad.scm")
    (home-entry . "home/thinkpad.scm")
    (load-paths "." "modules"))
   ((name . "desktop")
    (entry . "systems/desktop.scm"))))
```

未提供 `guix-center/repo.scm` 时，依次探测 `config.scm` 与 `system.scm` 作为 System 入口、`home.scm` 作为 Home 入口。选中 `hosts` 中的某台主机且该主机未声明 `home-entry` 时，不会回退到根目录 `home.scm` 或清单级 `home-entry`，防止将其他主机的 Home 错配部署。

## 2. 集合与条目形状契约

### 2.1 包集合（Packages）

- 唯一推荐锚点：`(specifications->packages '("pkg-a" "pkg-b"))`；仓库自定义包变量与频道包变量通过 `(append (list my-pkg) (specifications->packages '(…)))` 并列组合。
- `define` 只用于按功能或频道分组；单文件尽量收敛为一份包集合。
- 固件（`firmware`）与内核参数（`kernel-arguments`）是字符串/符号集合，不归入包集合。

### 2.2 服务集合（Services）

- 服务条目扁平排列在 `(list …)` 或 `(append …)` 中，每条 `(service …)`、`(simple-service …)`、`(udev-rules-service …)` 或 `(extra-special-file …)` 为独立兄弟节点。
- 高频 `simple-service` 载荷采用以下可结构化读写形态：
  - **文件映射**（`etc-service-type`、`special-files-service-type`、`home-files-service-type`、`home-xdg-configuration-files-service-type`）：`(list (list "path" target))` 或准引用 ``(list `("path" ,target))``。
  - **环境变量与键值表**（`home-environment-variables-service-type`、`sysctl-service-type`）：`'((key . value) …)` 或 `(append …)` 分片。
  - **字符串与包扩展清单**（`kernel-module-loader-service-type`、`profile-service-type`、`home-profile-service-type`、`udev-service-type`）：`'("…" …)`、`(list pkg …)` 或 `(specifications->packages '(…))`。
  - **镜像源扩展**（`guix-service-type`）：`(guix-extension (substitute-urls '(…)) (authorized-keys …))`。
  - **主机映射与特殊软链**：`(list (host "ip" "canonical" '("alias")))`、`(extra-special-file "/path" target)`。
  - **硬件规则**：`(udev-rules-service 'name rules [#:groups '("g")])`。
  - **Shepherd 守护与定时任务**：字面 `(shepherd-service …)` 与 `(shepherd-timer …)` 列表；`start` 收敛为 `#~(make-forkexec-constructor …)`，`stop` 收敛为 `#~(make-kill-destructor)`，复杂业务逻辑外置至 `files/scripts/`。
- 被 `(let …)` / `(let* …)` / `(begin …)` 包裹的服务列表可被引擎拆包恢复条目身份，局部绑定支持原地速览与编辑；但新建配置优先使用顶层扁平写法，避免多层嵌套计算块。

### 2.3 机器差异与路径参数化

- 配置体中避免条件分支与工厂宏；机器特定标量与列表切片放入 `machines/<host>.scm` 的 `%machine` 纯数据 alist，业务模块通过 `(machine-ref 'key)` 或 `(machine-required 'key)` 透明读写。
- 外部文件与脚本优先放在 `files/` 下，通过相对路径 `(local-file "…")` 或仓库根锚定表单 `(%repo-file "files/…")` 引用。注意 `local-file` 是宏，字面量相对路径按当前源文件所在目录解析；搬移文件必须同步重算相对路径（`gcmigrate flatten-modules` 自动处理，遇动态路径 fail-closed）。
- 内嵌短配置使用 `(plain-file "name" "content")`，可在界面直接编辑正文并保持 Scheme 字符串安全转义。

## 3. 词法自足与导入契约

- 每个模块文件词法自足，文件顶部第 0 列 `(use-modules …)` 恰好覆盖本文件自由符号，不依赖前序被 `load` 文件的隐式导出，也不依赖宽泛的 `(gnu)` 聚合导入。
- 导入重写器严格只修改第 0 列顶层 `use-modules`，绝不触碰 gexp（`#~`）或局部缩进块内的 `(use-modules …)`。
- 自由符号分析必须采用引号深度感知的 sexp 遍历（`'` / `` ` `` / `#~` 深度加 1，`,` / `#$` 深度减 1），仅对深度为 0 的宿主代码符号归因。

## 4. 注释契约

Guix Center 直接把源码注释解析为界面文案，遵循四条确定规则：

1. **文件头注释**：文件顶部 `;;;` 块用于 SPDX 许可与文件说明，不作为单个 define 文档（仅当全文件只有一个集合且该 define 自身无文档时回退采用）。
2. **define 文档**：紧邻顶层 `(define …)` 上方连续的 `;;` 行（无空行间隔），推荐两行格式：首行短标题，次行单段正文。
3. **条目文档**：紧邻集合条目（包、服务、键值对）上方连续的 `;;` 行，展示在行尾文档指示器中并可双击编辑。
4. **分组横幅**：带装饰分隔符的单行注释（如 `;; --- 分类名 ---`）作为集合内分组标签与排序边界；普通文字注释一律视作条目文档。空行终结注释与后续节点的归属关系。

## 5. 单文件单集合与合并原则（G8）

- 按功能域划分模块文件，每个模块文件收敛为一份同类型集合（例如 `lib/system/hardware.scm` 仅导出 `%system-hardware-services`），减少装配文件噪音。
- 仅把字面 `(define %x (list …))` 包装块折入目标集合；包含独立局部逻辑的 `(let* …)`、`(map …)`（Replica 集合）与 `modify-services` 保持独立 define，不强行拍平。
- 合并操作经 `gcmigrate merge-defines`（支持 `--propose` 自动生成候选 spec）按入口装配出现顺序执行，并在前后校验 datum 等价与服务多重集一致。

## 6. Fail-Closed 边界（不强行接管）

以下元编程与多机编排形态属于架构边界，Guix Center 与 `gcmigrate` 保持只读协同与 fail-closed，不破坏原有抽象：

- 元编译器与高阶配置框架（如 `abcdw/rde`、`aurtzy` 的 `mods` DSL）。
- 多机部署集群（`guix deploy` 机器列表与动态函数工厂生成 OS）。
- Org-mode 活体双真相源（`gcmigrate audit` 检出 `.org` tangle 关系并提示先一次性导出纯 Scheme 后再由 Guix Center 接管）。

## 7. 迁移验收门禁

任何结构迁移阶段完成后，必须以锁定频道验证语义零漂移：

```sh
gcmigrate verify --record baseline.json --repo <repo> --lock channel.lock
# 执行单个变换阶段后
gcmigrate verify --check baseline.json --repo <repo> --lock channel.lock
```

纯注释或空白变换可使用 `gcmigrate verify --datum <old.scm> <new.scm>` 做结构等价快检；若 derivation 出现漂移，`gcmigrate verify` 自动沿 `.drv` 输入图二分下钻至首个分歧 builder 文本。
