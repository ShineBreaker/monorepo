# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

#

# SPDX-License-Identifier: MIT

# 需求规格（SPEC）v2 草案

| 项   | 值                                                                                                                                                 |
| ---- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| 状态 | **草案 v2，等待用户确认**。v1 的"Org 块 + tangle"与"应用配置 / 世代 / Git 三页"已按 2026-12-05 的意见收敛为"纯 Scheme 模块 + 两个概念：配置与部署" |
| 词汇 | `CONTEXT.md`；事实依据 `docs/RESEARCH.md`                                                                                                          |

## 0. 产品一句话

Guix Center 是 Guix System 的"应用商店 + 系统设置 + 时光机"：装上就能用图形界面看配置、改配置、像装应用一样添加软件包和服务、一键应用、看两代之间改了什么、出问题回到上一代。

## 1. 两个概念

| 概念               | 回答的问题                                                                 | 包含                                                                                                                                                                                      |
| ------------------ | -------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **配置（Config）** | 我的系统是什么样的？我想改什么？                                           | 包集合、服务、频道、系统字段（主机名 / 时区 / 语言 / 用户 / 引导 / 内核 / 文件系统 / 下载源…）、分组页面（网络 / 桌面 / 电源…）、源码浏览器与编辑器、在线目录（搜索并添加）               |
| **部署（Deploy）** | 现在跑的是哪一代？我改的东西应用了吗？应用后会有什么变化？出问题怎么回去？ | 当前状态、待应用更改（diff）、应用（检查 → 预演 → 构建 → 应用 Home / 重建系统）、历史（世代列表、两代对比、回滚、删除）、Git（保存 / 提交 / 日志 / 丢弃）、维护（GC、更新频道、锁定频道） |

包、服务、频道、存储、系统信息都是"配置"的不同视图；Git 与世代都是"部署"的历史。不再有独立的"应用配置"页、"世代"页、"Git"页。

## 2. 用户与场景

| 用户         | 描述                                               |
| ------------ | -------------------------------------------------- |
| 非技术用户   | 用别人（或社区模板）给的 Guix 配置装机，只会点界面 |
| 配置作者     | 写 Scheme 配置，可能顺手写"说明书"让界面更好用     |
| 两者兼是的人 | 仓库主人本人                                       |

| 编号                    | 场景                                                                                                          | 路径 |
| ----------------------- | ------------------------------------------------------------------------------------------------------------- | ---- |
| S1 装应用               | 配置 → 软件 → 搜 "ripgrep" → 点"添加" → 顶部提示"1 项待应用" → 部署 → "应用更改" → 进度 → "已应用到第 149 代" |
| S2 添加的服务需要新频道 | 配置 → 服务 → 搜 "niri" → 添加 → 弹框"需要添加频道 rosenthal" → 确认 → 服务与频道一起进入待应用               |
| S3 看改了什么           | 部署 → 待应用 → 看配置 diff（哪几行变了，带语法高亮）                                                         |
| S4 保存配置版本         | 部署 → 待应用 → "保存到 Git" → 填说明 → 提交                                                                  |
| S5 回去                 | 部署 → 历史 → 第 148 代 → "回滚" → polkit 密码或指纹                                                          |
| S6 两代之间改了什么     | 部署 → 历史 → 勾选 147 与 148 → 并排 diff                                                                     |
| S7 空间不够             | 部署 → 维护 → 看剩余 → 删除 30 天前的世代 → GC                                                                |
| S8 改主机名 / 时区      | 配置 → 系统 → 主机名卡片 → 改 → 待应用                                                                        |
| S9 配置作者暴露功能     | 在模块目录写 `module.scm`，界面出现分组与卡片                                                                 |
| S10 表单覆盖不到        | 配置 → 文件 → 选文件 → 源码编辑 → 保存 → 待应用                                                               |

## 3. 配置文件的组织（纯 Scheme，不用 Org）

### 3.1 布局约定

```
<repo>/
  config.scm              入口：按依赖顺序 load 模块，定义 %home 与 %system（即现在的 main）
  home.scm                可选：独立的 Home 入口（不内嵌在系统里时）
  channels.scm            频道文件（可手编）；channel.lock 可选，由"锁定频道"生成
  machines.scm            机器档案（可选）
  information.scm         身份与磁盘拓扑（可选）
  modules/
    lib/helpers.scm       服务构造器等公共函数
    packages/home-desktop.scm  home-terminal.scm  home-devtools.scm  home-user.scm  custom.scm
    system/boot.scm  kernel.scm  file-systems.scm  fs-services.scm  networking.scm  hardware.scm  base-services.scm  desktop-services.scm  users.scm  substitutes.scm
    home/services.scm  desktop-services.scm  environment.scm  fonts.scm  default-apps.scm  dotfiles.scm
    iso/common.scm  desktop.scm  minimal.scm
  guix-center/
    modules/<id>/module.scm   说明书（可选，见 §5）
```

规则：

- 每个模块文件 = 顶部 `;;;` 说明注释 + 若干顶层 `(define …)`。紧跟在 define 上方的 `;;;` 段落就是它的帮助文案，界面直接展示。
- 入口文件用 `(load "modules/….scm")` 串起模块；Guile 的相对 `load` 以被加载文件所在目录为基准（已验证），所以从任何目录都能 `guix system build config.scm`。
- 跨模块组合只用 Scheme（变量、`append`、函数），不用 noweb。
- **开关只改入口一处**：模块变量在入口的 `(append …)` 列表里各占一行，注释掉即停用。
- 文件内相对路径（`local-file` 等）以 **打包输出目录** 为基准（见 3.2），沿用现在"相对 `tmp/`"的习惯。
- 不采用这个布局的配置同样可用：工具靠 §4 的约定推断工作。

### 3.2 打包（bundle）

部署时工具把入口文件展开成**一个** `tmp/config.scm`：遇到 `(load "x.scm")` 就把那个文件的内容原样嵌在那一行，递归展开，其它字节不动。`use-modules` 出现在任何顶层位置都是合法 Guile，所以纯文本嵌入就是正确的。

为什么要打包：Guix 把传给 `reconfigure` 的那一个文件存为该代的 `configuration.scm`，`load` 的模块不会被存。打包后每一代的配置都是完整、自包含的，于是"两代对比"与"待应用 diff"都是对两份 store 文件的纯文本 diff，不需要任何额外记账；`/run/current-system/configuration.scm` 也能单独重建系统。

首次用 Guix Center 部署之前的那一代，其 `configuration.scm` 是 Emacs tangle 的格式，与打包格式不同，第一次 diff 会显得很多；第一次应用之后恢复正常，界面上说明一次。

### 3.3 对当前仓库的拆分

把 `config.org` 的 77 个块按 §3.1 搬进 `.scm` 文件，正文改为 `;;;` 注释。验收：旧 `tmp/config.scm`（Emacs tangle）与新 `tmp/config.scm`（打包）分别 `guix system build --derivations` 与 `guix home build --derivations`，derivation 哈希一致。这是独立工作流，不碰软件本身。

## 4. 工具如何理解一份配置（无需说明书的默认能力）

工具用自带的位置保留 Scheme 读取器把整个配置读成模型，按**形状**识别：

| 形状 | 识别为 | 默认标签 | 可做的编辑 |
|---|---|---|---|
| `(specifications->packages '("a" …))` / `(specifications->manifest '(...))`，无论写成顶层 define 的值、`operating-system` 的 `packages` 字段，还是 `(append …)` 的一个参数 | **包集合** | 变量名去 `%` 与 `-packages` 后缀 | 增删 Package Spec（新规格插进引号列表末尾）；保留 `;; 分类` 注释分组 |
| `(list pkg …)` 或 `(append (list "a" …) …)` 里裸字符串与未解析符号，且 define 名以 `-packages` 结尾（或字段就是 `packages`），字符串还得是规格形态：无空格、无 `=`、无 `/`、无 `:` | **包集合** | 变量名去 `%` 与 `-packages` 后缀 | 增删 Package Spec；保留 `;; 分类` 注释分组 |
| `(list (service …) …)`，或 `(append (list (service …)) …)` 里字面 `(list …)` 元素为 `(service …)` / `(simple-service …)` | **服务集合** | 变量名 | 整条启停（整段注释）；向字面列表追加新服务 |
| 顶层 define 值为 `(map (lambda (x) (service …)) '("a" …))`：lambda 体是 `(service …)` 或 `(file-system …)`，清单是字面 `(list …)` 或 `'(…)` | **循环生成集合** | 变量名 | 模板字段一次改全部实例；实例清单增删；循环变量位只读 |
| 顶层 define 值为 `(list "a" …)` / `'("a" …)`，或 `(list a b)` 这类全符号列表而变量名不以 `-packages` 结尾，或 `(append …)` 里既不是服务也不是包规格的字符串与符号（`%system-kernel-arguments`、`%system-firmware`） | **字符串清单** | 变量名 | 增删 |
| `(("k" . "v") …)`、`((key . value) …)` 或 `(list …)` 包起来的点对 | **键值表** | 变量名 | 标量值按原类型改；嵌套列表与引用值只读、跳源码片段 |
| `(operating-system (host-name …) (timezone …) (locale …) (kernel …) (kernel-arguments …) (firmware …) (bootloader …) …)` 的直接字段 | **系统字段** | 字段名 | 标量或清单编辑 |
| 系统字段里 `(kernel linux)` 这类单符号值 | **枚举** | 字段名 | 选一个符号；选项由界面从频道索引填 |
| 系统字段里 `(list a b …)` / `'(a b …)` 且元素全是符号，如 `(firmware (list linux-firmware))` | **符号清单** | 字段名 | 按行编辑每个符号，渲染回 `(list a b …)` |
| 字段值是 `(append …)`、`(cons …)` 或 `(cons* …)` | **复合值** | 字段名 | 拒绝整体替换（`ErrUnsupportedShape`）；每个 `(list …)` 参数是一个锚定列表，可插入、删除条目；`%default-x` 这类引用只读 |
| `(users (cons* (user-account …) …))` | **用户账户** | 用户名 | 补充组多选、shell |
| `(channel (name …) (url …) …)` 列表（频道文件） | **频道** | 频道名 | 增（用目录给的片段）删 |
| `(use-modules …)` | **导入** | 无 | 添加服务时自动补齐、去重 |
| `(service <type>-service-type (<type>-configuration (field …) …))` | **服务的字段** | 字段名 | 替换已有值；缺失字段插入记录；记录缺失时创建 |
| 服务条目的配置值是引号 alist `'(("K" . "V") …)`，或 `(append '(alist1) '(alist2) …)` | **服务配置键值对** | 服务条目 | 逐对编辑，值按原类型写回；跨所有分片查重复键；计算值只读 |
| 服务条目的配置值是引号字符串列表 `'("a" "b")`，或 `(append '("a") '("b"))` | **服务配置字符串清单** | 服务条目 | 逐项编辑，字符串保持带引号；计算值只读 |
| 其它 | 原始代码 | 文件名 | 源码编辑 |


所有编辑都是对字节区间的最小替换，不重新序列化；写后括号平衡与 round-trip 校验；形状不符就拒绝并引导到源码编辑。

包集合的规格锚点是 `specifications->packages` / `specifications->manifest` 的引号数据列表；收敛后的写法把替换包变量并列在同一 `(append …)` 里，如 `(append (specifications->packages '("a")) (list my-fix))`。`AddPackage` 总是把带引号的规格插进规格锚点的引号列表末尾，没有规格锚点才落 `(list …)` 变量锚点；替换包变量在界面里带「定制包变量」徽标，详情跳到集合的源码片段。`(append …)` 里的裸字符串与未解析符号只在集合的 define 名以 `-packages` 结尾（字段级集合看 `packages` 这个头）且字符串是规格形态时才算包；其余落字符串清单，不进包集合，也不渲染成包卡片。变量引用的判定不依赖频道索引：符号不以 `%` 开头、符合规格形态且本仓库没有同名 define 时按频道包名处理，否则是包变量。

复合值的模型：`Field.Append` 为真，`Field.Anchors` 按文档顺序给出每个参数；`Editable` 标出可编辑的纯 `(list …)` 与 `specifications->packages` 的引号列表，变量引用与嵌套的 `(append …)` 只读。`ListInsert(fieldID, anchor, item)` 在锚定列表的右括号前插入一个条目，缩进跟随现有元素；`ListRemove(fieldID, anchor, item)` 删除第 `item` 项。`(cons …)` / `(cons* …)` 只有一个锚点，即尾部之前的逐项元素；删掉唯一一项时整条链折叠为尾部表达式。集合本身是 `(append …)` 时，`AddPackage` 落进规格锚点、`AddService` 落进最后一个可编辑的 `(list …)`，`RemoveItem` 从条目所在的列表删除。

shepherd start 是 `#~(make-forkexec-constructor (list 程序 参数…) #:关键字 …)` 时，模型把程序与参数序列拆成 forkexec argv：程序可以是 file-append、local-file、脚本符号或 `#$` 插值，显示可读形式并标引用类型，始终只读；参数里只有字符串字面量可编辑，`#$`/`#$@` 插值、符号和 file-append/local-file 引用只读。编辑用最小字节替换，节点在 gexp 内但仍是同一文件上的绝对字节区间；不提供增删参数，结构调整走代码片段。程序是 `string-append` 等计算式时整段 fail-closed，保持 Opaque。编辑启动参数的界面附一行「启动参数改动在下次部署后生效」。

服务字段的 id 是 `<文件>#service/<类型>[<n>]/<配置类型>/<字段>`：`n` 是同一文件里该服务条目的序号，从 0 起，第一个省略 `[n]`。两个同类服务条目因此各有独立的字段。

服务条目展开只有四种状态，每态都说清来源：裸条目（`(service <type>-service-type)`）把频道 schema 的全部字段按默认值列出，标「默认」，顶部写明「未配置，正在用默认值运行；改任意字段会生成配置记录」；配置是引号 alist 或字符串清单时按对/按项编辑，跨 `(append …)` 分片定位到实际节点，重复键在所有分片间检查，频道索引没有该类型 schema 时在编辑器上方说明；配置形状读不懂（gexp、计算式、异形记录）时显示「配置形状无法解析」加配置原文与「编辑片段」；既无 schema 也无配置时显示「这个服务类型的字段 schema 不在频道索引里」。界面上不再出现让用户去文件页自己想办法的提示。

代码片段对话框读写集合 define 的完整源码（含紧邻的 `;;;` 注释块）。应用时整段替换原 define 的字节区间，校验恰好一个顶层 define 且名字不变，失败留在对话框里显示；写入走与其它编辑相同的直写与快照链路。频道索引里的服务 schema 只有字段名、类型与默认值，没有文档字符串，这是索引的固有上限，界面不显示空的文档位。

循环生成集合：`Collection.Replica` 非 nil，`Var` 是 lambda 的形参名，`Template` 是 lambda 体，`List` 是实例清单；集合的 `Node` 就是实例清单，`Items` 给出实例名（`tty2` …），`RemoveItem` 与 `AddString` 直接按普通列表语义增删实例。模板字段的 id 是 `<文件>#replica/<define>/<配置类型>/<字段>`，`SetReplicaField(collID, configType, field, value)` 只改模板一处，全部实例随之改变。值里引用形参的字段是循环变量位（`Field.LoopVar`，同时 `Opaque`）：它每个实例不同，`SetField` 与 `SetReplicaField` 都拒绝。清单不是字面列表（`(map … %变量)`）或 lambda 体不是 service/file-system 记录（`match-lambda`、`string-append` 等）时不识别。

文件系统集合：`Collection.Kind` 为 `file-systems` 时 `FileSystems` 按记录列出挂载点、设备、类型与选项。字面 `(file-system …)` 记录（含经符号引用到 define 的记录）的每个 `(字段 值)` 是普通 `Field`，沿用类型推断、机器键标注与既有编辑规则；列表里的 `string-append` 设备/选项按已知字面量读出可读形式，读不出的保留源文本。`(map …)` 的 lambda 参数表与引号/档案列表字面时静态展开成只读记录（如 `%persist-filesystem` 的 subvol 与 `%bind-mounts`），模板和列表仍只在源码里改；不能静态展开的 map、外部符号和 LUKS/mapped-devices 不猜。系统页在标量字段下方渲染这些集合。

modify-services 集合：define 值是 `(modify-services BASE CLAUSE…)` 时 `Collection.Kind` 为 `modify-services`，`Modify` 给出基准变量与子句。`(delete TYPE)` 子句的行内操作是「恢复」：从源码删掉这行 delete（最小字节删除），类型回到隐式基准集合。`(TYPE config => VALUE)` 子句的普通记录构造器按服务条目的字段规则内联编辑（含引号符号的引号保留），非记录形状只读走代码片段；子句形状不在词表内整个 define 拒收。`Modify.ImplicitServices` 是基准的只读折叠枚举：内容从 lock commit 匹配的频道 checkout（`~/.cache/guix/checkouts/*`，`.git` refs 手工 walk）静态解析——`%base-services` 的 list 与 `desktop-services-for-system` 的 cons* 主体逐参数读取，架构条件项标注「条件分支」不求值，simple-service 与模块级变量如实标注身份，未解析形状如实标注；无 lock 或无匹配 checkout 时枚举为空并在折叠里写明原因。无条目的集合按文件名事实域归入领域页（与条目级分类同一优先级，不猜类型名）。

## 5. 说明书（配置作者用，可选）

`guix-center/modules/<id>/module.scm`，只描述不写代码：把 §4 识别出的东西分组、起名、写帮助、指定"添加"的默认落点，并声明动作按钮与状态卡片。

```scheme
(guix-center-module
 (id 'software) (group 'config) (order 10)
 (title (zh-CN "软件") (en "Software")) (icon "package")
 (collections
  (list (packages (file "modules/packages/home-user.scm") (define '%home-user-packages)
                  (title (zh-CN "日常应用")) (default #t))))   ; "添加"的默认落点
 (settings
  (list (scalar (file "config.scm") (define '%system) (field 'host-name) (title (zh-CN "主机名")))
        (alist (file "modules/system/kernel.scm") (define '%sysctl) (title (zh-CN "内核参数 sysctl")))
        (toggle (file "config.scm") (ref '%networking-services) (title (zh-CN "网络服务")))))
 (actions (list (action (id 'restart-mihomo) (title (zh-CN "重启 mihomo"))
                        (command "herd" "-s" "/var/run/shepherd/socket" "restart" "mihomo-daemon")
                        (privileged? #t) (confirm (zh-CN "会短暂中断代理")))))
 (status (list (status (id 'trusted-ifaces) (title (zh-CN "可信接口"))
                       (command "nft" "-j" "list" "set" "inet" "filter" "trusted_ifaces")
                       (privileged? #t) (parse json "$.nftables[0].set.elem")))))
```

没有说明书时，分组按文件名推断、标签按变量名推断、帮助取 `;;;` 注释、默认落点取第一个包集合。

### 5.1 板块扩展机制（attach-to）

说明书是**板块**的载体。`(attach-to '<目标>)` 决定板块内容渲染在哪里：

- `config`（默认）：并入内置的配置页体系——collections 进软件/服务页（按 kind），settings 的 scalar 进系统/网络/桌面页（按 §8 分组规则），它们与内置条目同等待遇。
- `section`：自成一个侧栏板块。侧栏「配置」分组下出现以 `(title …)` 命名、`(icon …)` 为图标、按 `(order …)` 排序的一项；页面按序渲染说明书标注的字段卡片、集合（含键值表）、动作按钮与状态卡片。

内置板块与用户板块同机制：软件/系统页的说明书与用户的机器板块都是 `guix-center/modules/<id>/module.scm`，只是仓库自带的 `software` 说明书标了 `(attach-to 'config)` 且其侧栏项由代码内置，不重复出现。

机器抽象是该机制的第一个用户实例：`machines` 板块（`section` 挂载）+ 每台机器一个档案文件（`machines/<id>.scm` 或 `modules/machines/<host>.scm`）里的 `(define %machine '((key . value) …))` 键值表集合。档案路径由 `machines.scm` 的选择器拼出：模型对 `(load (string-append (dirname (current-filename)) "/machines/" %machine-id ".scm"))` 做常量折叠，`%machine-id` 必须是字面字符串 define；折叠失败就不猜路径。机器板块的 id 是 `machines`，加载到的 `%machine` 集合自动归到该板块，卡片标题取档案的 `id` 值。config.scm 以 `(machine-ref 'host-name)` 这类访问器消费：访问器本身由配置仓库的 `modules/machines.scm` 定义，guix-center 只识别字段值是哪种访问器调用，编辑落回键值表。

机器引用的字段是档案键的透明视图：值是 `(machine-ref 'key)`（带可选默认参数）或 `(machine-required 'key)`，键必须是引号符号、参数个数固定，其余形态照旧按计算值只读。模型在字段上记下键、是否必填、默认值、档案文件与键是否存在，展示值取档案里的当前值（字符串去引号，数字、布尔与符号原样，列表与嵌套 alist 显示项数）。字段行标「机器档案」并可跳到机器板块；必填键缺失时行内告警且只读，缺键不自动补。编辑这样的字段写的是档案里那个键的点对，`Change.File` 是档案文件，所以 diff 落在档案上、引用所在文件不变，所有消费点跟着一处改动走；列表与嵌套值不整段替换，引导到源码。

复合值里的机器引用只做呈现：递归扫描字段值内的 `(machine-ref 'key)` / `(machine-required 'key)`，把键按文档顺序去重挂到字段，行尾显示「引用机器键：…」并可跳机器板块，值本身仍按计算形式只读或按 append 锚点编辑，不把键拆成可编辑控件。append 集合（如 `%system-kernel-arguments`）里以 `(machine-required 'key)` 提供的列表切片不算集合条目：模型在集合上记下键、档案文件、是否存在与项数，界面显示为「机器档案提供，N 项」只读段，逐条增删与排序只作用于其余字面切片。

键值表编辑语义：键是字符串或符号，值可以是字符串、数字、符号、布尔、嵌套列表或嵌套 alist。标量值可编辑，写回保持原类型（字符串带引号、符号与数字裸写、布尔 `#t`/`#f`）；类型不切换，改了类型或结构与引用的对只读展示，编辑引导到可写代码片段。机器档案的键不增删，结构变更走源码。


## 6. 在线目录：像应用商店一样添加

搜索与读取来自本机频道索引：`internal/channeldb` 扫 `~/.cache/guix/checkouts/<hash>/` 的 git checkout，解析包、服务与配置字段，每个频道每提交一份索引存在 `~/.cache/guix-center/index/`。在线目录 `https://toys.whereis.social/api/{packages|services|channels}?search=&page=&limit=`（包：`name` `version` `synopsis` `description` `channel` `module` `file` `url` `homepage` `licenses` `inputs`；服务：`name` `channel` `module` `file` `url` `description`；频道：`name` `url` `branch` `commit` `packagesCount` `servicesCount` `subscriptionSnippet`）只用于发现新频道。描述保留 Texinfo 原文，展示前用 `catalog.StripTexinfo`。

### 6.1 添加软件包

搜索 → 结果卡片（名称、版本、简介、来源频道角标、"已在配置中"/"已安装"状态）→ 点"添加" → 弹出**落点选择框**（预选自动建议，见 6.4）→ 写入选中的包集合 → "1 项待应用"。若包的 `channel` 不在频道文件里 → 弹框"需要添加频道 X" → 确认后把频道加入。

### 6.2 添加服务

搜索 → 结果卡片（名称、来源频道、模块、说明、"需要配置"标记）→ 点"添加"：

1. 落点选择框（Home 服务还是系统服务按目录的 `module` 判断：`gnu home services …` 为 Home，`gnu services …` 为系统；再在此范围内选具体集合，见 6.4）；
2. 频道不在 → 弹框确认，加入频道；
3. 在入口或该服务所属集合所在文件补 `(use-modules (<module>))`，去重；
4. 在选中的服务集合末尾追加 `(service <name>-service-type)`；目录标为"需要配置"的，追加带 `(<name>-configuration)` 空壳的骨架并自动打开源码编辑定位到那一行，提示"请填写必要字段"；
5. "1 项待应用"。

### 6.3 添加频道

搜索 → 卡片（名称、地址、分支、包数、服务数）→ "添加" → 把 `subscriptionSnippet` 插入频道文件 → 待应用（下次部署的频道锁随之变化，界面提示）。

### 6.4 落点与聚类

包集合与服务集合的本质是"把功能或类型相近的东西聚在一起"，所以"添加"的落点规则是：

1. **默认集合一定存在**。工具保证每个配置都有四个基础集合：**系统软件包**（`operating-system` 的 `packages`）、**系统服务**（`services`）、**Home 软件包**、**Home 服务**（配置里有 `home-environment` 时）。配置里没有显式集合时，工具创建一个新模块文件（如 `modules/packages/system.scm`，内含 `(define %system-packages (specifications->packages '()))`）并在入口里接上；没有说明书时，"添加"就落到这四个之一。
2. **Home 还是系统**：目录里的包默认落 Home 软件包（配置里有 Home 的话），服务按 `module` 判断。
3. **自动建议**：点"添加"时弹出的选择框里，预选项由建议算法给出，一键确认即可：
   - 先在现有集合里找匹配：集合的 `;; 分类` 注释、标题或文件名与目录的 `module` 末段相符（如 `gnu packages games` → 含"游戏"的集合）；
   - 没有匹配的集合时，按内置分类表给出类别名（Guix 模块路径本身就是一套分类：`rust-apps`、`emacs-xyz`、`gnome`、`games`、`video`、`window-management`；服务侧 `networking`、`desktop`、`sound`、`xorg`、`ssh`、`virtualization`、`databases`、`pm`），并提议"新建集合：游戏"；
   - 建议只预选，不改。选择框里始终列出全部集合与"新建集合"。
4. **说明书可以覆盖**：配置作者标记某个集合为 `default`，或为某个类别指定落点，建议算法优先用它。
5. **设置项**："添加时直接用建议、不询问"，默认关闭。

新建集合时工具做的事：在 `modules/packages/`（或 `modules/<area>/`）下建文件，写入 `;;;` 说明注释与 `(define %<name>-packages (specifications->packages '()))`，在入口的 `(append …)` 列表中加一行引用，然后把这一项放进去。

### 6.5 安装状态

"已安装"来自各 profile 的 `guix package -p <profile> -I`（Home profile、系统 profile、用户 profile）。不提供命令式 `guix install`：所有添加都落到配置，保持一个真相。

## 7. 部署页

### 7.1 当前状态

系统第 N 代（时间、标签、内核）、Home 第 M 代、频道（当前 `guix describe` 与频道锁的提交对比，落后则标出）、store 剩余空间、提权方式是否可用（polkit 失败时自动切到密码框，不需要事先检测）。

### 7.2 待应用

- 配置 diff：`tmp/config.scm`（现打包）与 `/run/current-system/configuration.scm`；Home 同理与 `~/.guix-home/configuration.scm`。并排或上下，Scheme 高亮，可跳到对应源文件。
- Git 面板：改动文件列表（未暂存 / 已暂存 / 未跟踪）、每个文件的 diff、暂存与取消暂存、提交（说明输入框，签名跟随仓库设置）、丢弃（二次确认）。提交只针对配置仓库。
- 两个按钮：**"保存到 Git"**、**"应用更改"**（大按钮）。

### 7.3 应用

"应用更改"一次跑完：检查（读取 + 打包 + 括号平衡）→ 预演（`guix … build --dry-run`）→ 构建（`guix … build`）→ 应用 Home（`guix home reconfigure`）→ 重建系统（修剪世代 → `guix system reconfigure` → 后置动作）。每步一行状态，输出在底部作业面板，可取消。重建系统经 polkit（§9）。"高级"展开可单步运行、编辑额外参数。

频道锁：存在 `channel.lock` 则所有 `guix` 调用前缀 `guix time-machine -C channel.lock --`；不存在则直接调用。额外参数（如 `--allow-downgrades --fallback --no-kexec`）、保留世代数（默认 20）、后置动作（如 `guix locate --update`）是说明书里的管线设置；没有说明书用安全默认值。

### 7.4 历史

编辑历史卡在最上：快照链按时间倒序列出每次编辑（时间、摘要），每条有"恢复"。恢复把该快照的受管文件逐字节写回工作树，快照没有而当前有的文件删除；恢复本身也入链，因此永远可以再恢复回来，确认框把这层可逆性写进文案。链尾是"初始状态"基线，程序外的改动在写入前自动拍成"外部改动"基线。恢复是覆盖性操作：基线补不进链就整个中止，盘上不动一个字节——编辑的基线失败可以降级，恢复的不行。快照链含秘密材料，配置仓库永不推送；mirror 推送或显式推送 refs/guix-center/* 等于公开全部历史（决策 A-20）。

世代列表（系统 / Home 切换）：代号、时间、标签、频道提交、配置文件路径。勾选两代 → 配置 diff。单代操作：回滚、删除。"维护"：删除 N 天前的世代、`guix gc`、`guix gc --free-space`。

### 7.5 频道

`guix describe` 的频道与提交；"更新频道"（`guix pull -C channels.scm`）；"锁定当前频道"（`guix describe -f channels` 写入 `channel.lock`）；频道文件编辑。

## 8. 配置页

分组来自说明书或文件名推断。每个分组下是卡片，每张卡片对应一个包集合 / 服务集合 / 键值表 / 系统字段 / 开关 / 原始代码。编辑即写入：没有内存暂存层，每次编辑直接原子写工作树，写前复核 sha256 与括号平衡，写入后快照进编辑历史链（决策 A-19）。写前 sha256 不一致即外部修改冲突，编辑不生效，重新加载模型并上报事件，程序从不覆盖界面外写入的字节。服务行的批量勾选在每次写入后清空：勾选键是位置索引，增删会让它漂移，匿名条目没有稳定身份可重映射。配置目录不是 git 仓库时编辑照常可用，打开后弹一次对话框提供 git init（只 init 不提交），"暂不"本会话内不再问。

"文件"分组：文件树 + 源码编辑器（Scheme 高亮、括号匹配、跳转到 define），保存即写入工作树。

服务条目、服务字段与开关进系统 / 网络 / 桌面哪一页按以下优先级判定，高到低：a. 说明书集合注解的 `(domain 'network)` 显式标注；b. 频道索引里该服务类型的 schema 模块查内置的模块到域表（`channeldb.DomainRules`，按路径前缀匹配，最长前缀优先，空格、点、斜线等价，`gnu home services …` 同样认）；c. 条目字节所在文件的领域词（`networking.scm` → 网络，`desktop.scm` → 桌面；经符号引用并进环境集合的条目取来源文件，不取环境入口文件），这是目录即领域树、用户手动分类后的结果；d. 都不命中就不分类，留在服务总览，不参与领域页。没有关键词猜测表：自定义服务类型的关键词认不出来是常态，猜名字是程序越权。

分类动作是用户对配置文件的编辑：服务总览进入多选模式后勾选条目，选择网络或桌面，程序把条目字节从源 define 的列表移到目标领域 define（目标不存在时在对应文件末尾新建 `(define %system-network-services (append (list)))` 风格的空集合）。源 define 被环境 `(services …)` 引用时，目标 define 同步加入该引用链，否则条目会从环境消失；已在引用链上则不重复。条目内部格式逐字保留，增删参数等结构调整仍走源码。无 define 来源的条目和经符号引用来的条目不可移动。

纯装配集合（内容是 `(append %a %b …)` 或 `(list %a %b …)`、每个符号都解析到另一个集合 define 的集合）按**逐条目**处理，不再整卡隐藏或整卡展示：`ServiceCovered` 标出每个条目的字节来源 define 是否已是同 kind 集合。有自己集合的条目在自己的页面出现，装配视图里过滤掉；没有集合的条目（混合 define 或字面内联）留在装配残余视图，标题为「未归类的服务」，说明「这些条目没有自己的集合 define」。全部条目都有归属时残余为空，装配完全消失；`%system-firmware` 这类由包变量组成的列表不是装配。判定按符号解析结果而不是名字猜测。

define 重命名由 `config.RenameDefine(file, old, new)` 完成：重写列 0 的 define 名，并扫描全仓库 `.scm`，按符号解析结果改写所有引用（包括 config.scm/home.scm 装配层、未加载文件与说明书 `(define 'sym)` 条目）；`let`/`lambda` 的同名局部绑定、引号数据、quasiquote 数据与 gexp 内非 `#$` 的裸符号不动，注释只统计不改。无法读取或解析的其他 `.scm` 记入 `RenameReport.Skipped` 并跳过，目标文件本身必须可解析。app 层的 rename 与 MoveServices 同样经直写链路写入并拍快照。

## 9. 特权：polkit 为主，密码框兜底

### 9.1 主路径：polkit

- 包里带 `guix-center-helper` 与 `io.github.shinebreaker.guixcenter.privileged.policy`（`auth_admin_keep`，`exec.path` 指向助手）。应用执行特权命令时 `pkexec <助手> run <请求文件>`，请求是一个 JSON 临时文件（放在用户的运行时目录，内容只是命令与路径，不含密码）。
- 本机 `wheel.rules` 把 wheel 组设为管理员身份，所以密码框要的是用户自己的密码，PAM `polkit-1` 指纹在前。认证代理由 nosdshell 提供（quickshell 的 Polkit 模块）。
- 包必须装进**系统** profile，策略才会被收进 `/etc/polkit-1/actions`。

### 9.2 兜底：应用内密码框 + sudo

`pkexec` 失败且原因是 polkit 不可用（没有认证代理、`polkitd` 未运行、策略未装）时，界面提示"polkit 不可用，改用密码"并弹出应用自己的密码对话框（遮蔽输入，三次机会，说明文字写明将执行的命令）。确认后运行 `sudo -S -p '' -- <助手> run <请求文件>`，密码写在标准输入第一行，用完即清。两条路径走**同一个助手、同一份白名单**，差别只在谁来问密码。**用户取消 polkit 对话框不是兜底触发条件**：取消即 `ErrElevationDenied`，动作就此结束，不再弹密码框。设置项"提权方式"：自动（先 polkit，失败再密码框）/ 仅 polkit / 仅密码框。

### 9.3 助手白名单`guix system reconfigure|build|init|roll-back|delete-generations`、`guix gc`、`guix home reconfigure`、`herd -s /var/run/shepherd/socket status|start|stop|restart`、`nft list …`、`guix pull`。路径限定在 `/gnu/store/`、`/run/current-system/profile/`、`~/.config/guix/current/`。

## 10. 安全不变量

1. 只写配置仓库内说明书或约定识别出的文件；原子写；写前复核 sha256；写前括号平衡。
2. 结构化编辑 fail-closed；绝不整体重新序列化。
3. 特权命令只经助手白名单；执行前界面显示完整命令行。
4. 不自动应用、不自动提交、不自动 GC；被注释的开关行不得被任何自动化清理。
5. 在线目录只读；添加进配置的片段一律先进入"待应用"，由人决定是否部署。

## 11. 信息架构

侧栏：**部署**（当前 / 待应用 / 历史 / 频道）、**配置**（软件、服务、系统、网络、桌面、硬件与电源、虚拟化、文件……分组由配置决定）、顶部搜索框（同时搜本机配置与在线目录，结果分"配置中"与"可添加"两栏）。底部可折叠作业面板。

## 11.5 插件

核心只支持 Guix 原生机制；用户自制机制（dotfiles 的 stow 部署、同步脚本、第三方工具包装）走插件。插件是独立可执行程序，协议与编写方法见 `docs/PLUGINS.md`，设计裁决见 `docs/design/PLUGIN.md`。

- 发现：`<仓库>/guix-center/plugins/<id>/` 与 `$XDG_DATA_HOME/guix-center/plugins/<id>/`，仓库级遮蔽用户级；缺 `plugin.scm` 的目录忽略。
- 声明：`(guix-center-plugin (id …) (version 1) (title …) (icon …) (page (order N)) (scan (exec "…")) (actions …))`，未知版本与缺字段 fail-closed。
- 页面：声明了 `page` 的插件在侧栏「配置」分组里有一个条目；页面渲染 `scan` 报告的 `rows`（状态徽标、标题/副标题、详情、动作按钮），失败时显示失败原因与 stderr 尾部。
- 动作：stdin 收 JSON，输出进作业面板，退出码判成败，完成后自动重新 scan；同插件动作串行。
- 内置的 dotfiles 页已退役：immutable 的部署是 `home-dotfiles-service-type` 的服务配置，在服务页编辑；mutable 的 stow 部署是 `mutable-stow` 插件。

## 12. 架构

```
UI（mygo ui，薄） → app（用例与状态机）
                    ├─ sexp        位置保留读取器、路径选择器、最小文本编辑
                    ├─ config      配置模型：文件、集合、字段、开关；形状推断；说明书应用
                    ├─ bundle      入口展开为单文件
                    ├─ catalog     在线目录客户端（去抖、缓存、Texinfo 去标记）
                    ├─ channeldb   本地频道 checkout 索引（包、服务、字段、搜索）
                    ├─ deploy      管线、世代、两代 diff、Git 操作
                    ├─ priv        polkit 客户端 + cmd/guix-center-helper
                    ├─ exec        作业运行器（流式、取消、日志）
                    ├─ plugin      插件发现、声明解析、scan/action 调用
                    └─ guixstate   世代、频道、已装包、服务、空间、系统参数采集
```

只有 `main.go`、`helper`、`ui` 依赖 mygo；其余只依赖标准库。公开接口签名在 W0 定稿。并发遵循 MyGo：慢 I/O 在 goroutine，经 `Window.Update` 发布；每个采集函数独立超时；作业输出有界通道 + 日志落盘。外部命令 `LC_ALL=C`，展示时本地化。

## 13. 打包与分发

Guix 包（`go-build-system`，`CGO_ENABLED=0`，输入 `gtk+3` 与运行期 dlopen 所需库），wrapper 注入 `LD_LIBRARY_PATH`，`-ldflags -X` 注入 mygo 的包名 / 版本 / identifier；产物含 `bin/guix-center`、`bin/guix-center-helper`、`share/polkit-1/actions/*.policy`、desktop 文件与图标。包定义先进本仓库 `guix.scm` 验证，再进 `jeans` 频道并加入**系统**包清单。

## 14. 测试

| 层              | 方式                                                                                                             |
| --------------- | ---------------------------------------------------------------------------------------------------------------- |
| `sexp`          | 位置、注释、字符串中的括号、读宏；增删改后 round-trip                                                            |
| `config`        | 对当前仓库拆分后的真实文件：识别出全部包集合、服务集合、字段；每类编辑 golden 测试；形状不符拒绝                 |
| `bundle`        | 展开结果字节稳定；与 `guix system build --derivations` 对当前配置的哈希一致                                      |
| `catalog`       | 录制样本测解析、Texinfo 去标记、缓存；频道缺失判定                                                               |
| `channeldb`     | 迷你频道测 checkout 发现与匹配、包/服务字段提取、缓存命中与换提交、搜索排序；真实 guix checkout 测全量与增量耗时 |
| `deploy`        | 临时 git 仓库测全部 Git 操作；两代 diff 样本                                                                     |
| `exec` / `priv` | 假命令测流式与取消；助手白名单拒绝用例；`pkexec` 集成人工                                                        |
| UI              | `ui.NewTester` 测导航、添加流程、直写与快照、对比页；人工检查中文与输入法                                        |

## 15. 工作分解与里程碑

| 任务                        | 范围                                                                                 | 依赖            |
| --------------------------- | ------------------------------------------------------------------------------------ | --------------- |
| W0 骨架                     | 改名 `apps/linux/guix-center`、包目录、接口文件、`AGENTS.md`、CI、i18n 脚手架        | 无              |
| W1 `sexp`                   | 读取器、路径选择器、最小编辑                                                         | W0              |
| W2 `exec` + `priv` + helper | 运行器、polkit 客户端、助手                                                          | W0              |
| W3 `catalog` + `guixstate`  | 在线目录、实况采集                                                                   | W0              |
| W4 `config` + `bundle`      | 模型、推断、默认集合保障与新建集合、说明书、聚类建议、打包                           | W1              |
| W5 `deploy`                 | 管线、世代、diff、Git                                                                | W2、W3          |
| W6 UI 外壳与部署页          | 侧栏、路由、作业面板、当前 / 待应用 / 历史 / 频道                                    | W0（假数据）    |
| W7 UI 配置页                | 卡片、在线目录、添加流程（落点选择框、频道提示框）、密码对话框、写入与冲突、源码编辑 | W4、W6          |
| W8 打包                     | `guix.scm`、wrapper、policy、图标、desktop                                           | W6 可运行       |
| W9 仓库拆分                 | `config.org` → `.scm` 模块 + 说明书；derivation 哈希验收                             | W1、W4 接口稳定 |
| W10 文档                    | 用户手册、配置作者手册、ADR、README                                                  | 全部            |

W1、W2、W3 三路并行；W6 用假数据同步起步。

| 里程碑        | 过门条件                                                          |
| ------------- | ----------------------------------------------------------------- |
| M0 对齐       | 本 SPEC 签字                                                      |
| M1 骨架       | CI 绿，空壳启动                                                   |
| M2 只读       | 部署页可看当前 / 历史 / 两代 diff；配置页能浏览识别出的集合与字段 |
| M3 编辑与添加 | 卡片编辑、在线添加（含频道弹框）、写入与冲突通过                  |
| M4 应用闭环   | 真实完成"添加包 → 应用更改 → 第 N+1 代"；polkit 可用              |
| M5 仓库拆分   | derivation 哈希一致；说明书生效                                   |
| M6 发布       | Guix 包进入系统包清单；文档齐                                     |

## 16. 原型验证（M0 后，1 天）

| 原型              | 验证内容                                                                                                            | 通过标准                           |
| ----------------- | ------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| P-A native 界面   | 侧栏 + 卡片骨架；两份 `configuration.scm` 的 `editor.DiffView`；fcitx5 中文输入；CJK 字体；冷启动                   | 输入法与字体可用；diff 打开不卡    |
| P-B sexp + bundle | 读取当前 `tmp/config.scm`，识别包集合与服务集合；对一份手写的小型多文件样例打包并用 `guix build --derivations` 比对 | 识别正确；哈希一致                 |
| P-C polkit        | 最小助手 + 临时策略；手动起认证代理后 `pkexec`                                                                      | 密码或指纹框弹出，命令以 root 执行 |

## 17. 待确认

| 编号 | 问题                     | 推荐                                                                                                                                                                            |
| ---- | ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Q-1  | 布局约定与打包方式（§3） | 纯 Scheme 模块 + `load` + 部署时打包成单文件                                                                                                                                    |
| Q-2  | "添加"的落点             | 没有说明书时落四个基础集合（系统软件包 / 系统服务 / Home 软件包 / Home 服务），不存在则自动创建；有集合时弹选择框并预选自动建议（按目录的 `module` 与现有分类匹配，可新建集合） |
| Q-3  | 需要配置的服务           | 插入带空壳的骨架并打开源码编辑定位                                                                                                                                              |
| Q-4  | 提权                     | polkit 为主，失败时应用内密码框 + sudo 兜底，同一助手同一白名单                                                                                                                 |
| Q-5  | 在线目录数据源           | `toys.whereis.social`，24 小时缓存，失败时提示                                                                                                                                  |
| Q-6  | 命令式 `guix install`    | 不提供，一切经配置                                                                                                                                                              |
| Q-7  | 命名                     | Guix Center / `guix-center` / `io.github.shinebreaker.guixcenter`，目录改名                                                                                                     |
