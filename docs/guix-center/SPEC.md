<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 需求规格（SPEC）

| 项 | 值 |
| --- | --- |
| 词汇 | `CONTEXT.md` |
| 事实依据 | `docs/guix-center/RESEARCH.md` |
| 决策 | `docs/guix-center/DECISIONS.md` |

## 0. 产品一句话

Guix Center 是 Guix System 的「应用商店 + 系统设置 + 时光机」：用图形界面看配置、改配置、像装应用一样添加软件包和服务、一键应用、看两代之间改了什么、出问题回到上一代。

## 1. 两个概念

| 概念 | 回答的问题 | 包含 |
| --- | --- | --- |
| **配置（Config）** | 我的系统是什么样的？我想改什么？ | 包集合、服务、频道、系统字段（主机名、时区、语言、用户、引导、内核、文件系统、下载源等）、分组页面（网络、桌面、电源等）、源码浏览器与编辑器、在线目录 |
| **部署（Deploy）** | 现在跑的是哪一代？我改的东西应用了吗？应用后会有什么变化？出问题怎么回去？ | 当前状态、应用（检查、预演、构建、应用 Home、重建系统；确认框给语义化变更摘要）、历史（世代列表、两代对比、回滚、删除）、编辑历史、维护（GC、更新频道、锁定频道） |

包、服务、频道、存储与系统信息都是「配置」的不同视图；世代与编辑历史都是「部署」的历史。

## 2. 用户与场景

| 用户 | 描述 |
| --- | --- |
| 非技术用户 | 用别人或社区模板给的 Guix 配置装机，只会点界面 |
| 配置作者 | 写 Scheme 配置，可能顺手写说明书让界面更好用 |
| 两者兼是的人 | 仓库主人本人 |

| 编号 | 场景 | 路径 |
| --- | --- | --- |
| S1 装应用 | 配置 → 软件 → 搜 ripgrep → 添加 → 顶部提示「1 项待应用」 → 部署 → 应用更改 → 进度 → 已应用到第 149 代 |
| S2 添加的服务需要新频道 | 配置 → 服务 → 搜 niri → 添加 → 弹框「需要添加频道 rosenthal」 → 确认 → 服务与频道一起进入待应用 |
| S3 看改了什么 | 配置 → 文件 → 变更清单里选文件 → 看差异（带语法高亮）与语义摘要（哪些服务/包增删改） |
| S4 保存配置版本 | 配置 → 文件 → 暂存要提交的文件 → 保存到 Git → 确认框里检查变更摘要、填说明 → 提交 |
| S5 回去 | 部署 → 历史 → 第 148 代 → 回滚 → polkit 密码或指纹 |
| S6 两代之间改了什么 | 部署 → 历史 → 勾选 147 与 148 → 并排 diff |
| S7 空间不够 | 部署 → 维护 → 看剩余 → 删除 30 天前的世代 → GC |
| S8 改主机名或时区 | 配置 → 系统 → 主机名卡片 → 改 → 待应用 |
| S9 配置作者暴露功能 | 在模块目录写 `module.scm`，界面出现分组与卡片 |
| S10 表单覆盖不到 | 配置 → 文件 → 选文件 → 源码编辑 → 保存 → 待应用 |

## 3. 配置文件的组织

### 3.1 布局约定

推荐的仓库布局：

```
<repo>/
  config.scm              入口：按依赖顺序 load 模块，定义 %home 与 %system
  home.scm                可选：独立的 Home 入口（不内嵌在系统里时）
  channels.scm            频道文件（可手编）；channel.lock 可选，由「锁定频道」生成
  machines.scm            机器档案（可选）
  information.scm         身份与磁盘拓扑（可选）
  modules/
    lib/helpers.scm       服务构造器等公共函数
    packages/…            包集合
    system/…  home/…      系统与 Home 的服务、字段、环境
    iso/…                 安装镜像的声明（可选）
  guix-center/
    modules/<id>/module.scm   说明书（可选，见 §5）
    plugins/<id>/             插件（见 §11.5）
  apply.scm               可选：不依赖图形界面的部署入口
```

规则：

- 每个模块文件以 `;;;` 说明注释开头，后接若干顶层 `(define …)`；集合内条目注释遵循 [STRUCTURE §4](design/STRUCTURE.md#4-注释契约)。
- 入口用 `(load "modules/….scm")` 串起模块；Guile 的相对 `load` 以被加载文件所在目录为基准（已验证），所以从任何目录都能 `guix system build config.scm`。
- 社区标准的 `(define-module …)` + `-L` 多模块布局、自定义与多主机入口清单 `guix-center/repo.scm`、`system.scm` 入口回退、`(operating-system (inherit …))` 三层穿透及内嵌 `guix-home-service-type` 同样受原生支持，规范细节见 [STRUCTURE](design/STRUCTURE.md)。
- 跨模块组合只用 Scheme（变量、`append`、函数）。
- 模块开关绑定到入口 `(append …)` 里独占一行的变量，注释该行即停用。
- 不采用这个布局的配置同样可用：工具靠 §4 的形状推断工作。
- 所有仓库内路径由仓库根推导：部署管线在运行 guix 前设置 `GUIX_CONFIG_ROOT=<仓库根>`，配置侧写 `(or (getenv "GUIX_CONFIG_ROOT") (词法推导))`，路径因此不依赖词法位置，仓库可移动。`GUIX_CONFIG_ROOT` 是白名单里唯一允许穿过特权边界的环境变量。

### 3.2 打包（bundle）

检查递归展开入口中的字面 `(load "x.scm")`，其他字节保持原样，System 与可选的 Home 分别写入 `tmp/config.scm` 和 `tmp/home.scm`。待应用对比是展开对展开：新侧是工作树入口的内存展开，旧侧按世代形态三选一——世代保存的 `configuration.scm` 本身是单文件（早期扁平部署）时它就是旧侧；世代是模块化入口时从 git 对象库解析部署时的树（`deploy.ResolveBaseline`）并展开，候选按时间序取早于世代创建时间且入口字节匹配的最近快照链 commit 或用户提交，部署成功的快照链记录（`部署基线: <层>` 标记）是唯一精确来源；解析不到基线退回入口级对比。两侧必须同一形态，混比会产生数百条假新增。Home 内嵌在系统配置里（`EmbeddedHome`）时没有独立的 Home 层对比：内嵌的 Home 随系统 reconfigure 一起激活，没有自己的世代配置文件，改动已经算在系统层的展开里，与管线跳过独立 `Home` 步是同一条规则。

部署管线向 Guix 传入仓库中的原始入口。`load`、`include` 和 `local-file` 因此沿用配置声明的相对路径。Guix 在世代中保存传入的入口；历史对比以该代实际保存的文件为准。

## 4. 工具如何理解一份配置（无需说明书的默认能力）

工具用自带的位置保留 Scheme 读取器把整个配置读成模型，按形状识别：

| 形状 | 识别为 | 默认标签 | 可做的编辑 |
|---|---|---|---|
| `(specifications->packages '("a" …))` / `(specifications->manifest '(...))`，无论写成顶层 define 的值、`operating-system` 的 `packages` 字段，还是 `(append …)` 的一个参数 | **包集合** | 变量名去 `%` 与 `-packages` 后缀 | 增删包规格（新规格插进引号列表末尾）；保留 `;; 分类` 注释分组 |
| `(list (specification->package "a") …)`，可作为 `append` 参数 | **包集合** | 变量名去 `%` 与 `-packages` 后缀 | 在同一列表中追加单数规格调用，支持包名与版本 |
| `(list pkg …)` 或 `(append (list "a" …) …)` 里裸字符串与未解析符号，且 define 名以 `-packages` 结尾（或字段就是 `packages`），字符串还得是规格形态：无空格、无 `=`、无 `/`、无 `:` | **包集合** | 变量名去 `%` 与 `-packages` 后缀 | 增删包规格；保留 `;; 分类` 注释分组 |
| `(list (service …) …)`，或 `(append (list (service …)) …)` 里字面 `(list …)` 元素为 `(service …)` / `(simple-service …)` | **服务集合** | 变量名 | 整条启停（整段注释）；向字面列表追加新服务 |
| 顶层 define 值为 `(map (lambda (x) (service …)) '("a" …))`：lambda 体是 `(service …)` 或 `(file-system …)`，清单是字面 `(list …)` 或 `'(…)` | **循环生成集合** | 变量名 | 模板字段一次改全部实例；实例清单增删；循环变量位只读 |
| 顶层 define 值为 `(list "a" …)` / `'("a" …)`，或 `(list a b)` 这类全符号列表而变量名不以 `-packages` 结尾，或 `(append …)` 里既不是服务也不是包规格的字符串与符号 | **字符串清单** | 变量名 | 增删 |
| `(("k" . "v") …)`、`((key . value) …)` 或 `(list …)` 包起来的点对 | **键值表** | 变量名 | 标量值按原类型改；嵌套列表与引用值只读、跳源码片段 |
| `(operating-system (host-name …) (timezone …) (locale …) (kernel …) (kernel-arguments …) (firmware …) (bootloader …) …)` 的直接字段 | **系统字段** | 字段名 | 标量或清单编辑 |
| 系统字段里 `(kernel linux)` 这类单符号值 | **枚举** | 字段名 | 选一个符号；选项由界面从频道索引填 |
| 系统字段里 `(list a b …)` / `'(a b …)` 且元素全是符号，如 `(firmware (list linux-firmware))` | **符号清单** | 字段名 | 按行编辑每个符号，渲染回 `(list a b …)` |
| 字段值是 `(append …)`、`(cons …)` 或 `(cons* …)` | **复合值** | 字段名 | 拒绝整体替换（`ErrUnsupportedShape`）；每个 `(list …)` 参数是一个锚定列表，可插入、删除条目；`%default-x` 这类引用只读 |
| `(users (cons* (user-account …) …))` | **用户账户** | 用户名 | 补充组多选、shell |
| `(channel (name …) (url …) …)` 列表（频道文件；`(cons* (channel …) … %default-channels)` 这类 `%` 符号尾巴的形状同样认） | **频道** | 频道名 | 增（用目录给的片段）删（按频道名删除声明） |
| `(use-modules …)` | **导入** | 无 | 添加服务时自动补齐、去重 |
| `(service <type>-service-type (<type>-configuration (field …) …))` | **服务的字段** | 字段名 | 替换已有值；缺失字段插入记录；记录缺失时创建 |
| 服务条目的配置值是引号 alist `'(("K" . "V") …)`，或 `(append '(alist1) '(alist2) …)` | **服务配置键值对** | 服务条目 | 逐对编辑、行内增删，值按原类型写回；跨所有分片查重复键；计算值只读 |
| 服务条目的配置值是引号字符串列表 `'("a" "b")`，或 `(append '("a") '("b"))` | **服务配置字符串清单** | 服务条目 | 逐项编辑与增删，字符串保持带引号；计算值只读 |
| 文件映射扩展（`etc`/`special-files`/`home-files`/`home-xdg-configuration-files`），写法为 `(list (list "p" t))` 或准引用 `` `("p" ,t) `` | **文件映射配置** | 服务条目 | 编辑路径键、查看或编辑 `local-file`/`plain-file` 目标、按原风格增删 |
| 高频 `simple-service` 载荷（`guix-extension`、`shepherd-timer`、`hosts`、`profile`/`udev` 包清单、`udev-rules-service`、`extra-special-file`）与 `(let …)`/`(begin …)` 包裹条目 | **特化服务载荷** | 服务条目 | 镜像源与密钥、定时任务、hosts、规则/软链结构化编辑；拆包 `let`/`begin` 恢复条目身份 |
| 其他 | 原始代码 | 文件名 | 条目级或顶层源码编辑 |

所有编辑都是对字节区间的最小替换，不重新序列化；写后括号平衡与 round-trip 校验；形状不符就拒绝并引导到源码编辑。常驻符号与局部绑定图（`internal/config/symbols.go`）索引全部顶层变量、过程、语法定义及局部 `let` 绑定，界面在字段 `Ref`/`Opaque`、载荷符号、`forkexec` `#$sym` 与 `modify-services` 处提供 Define Peek（源码速览、被引用点跳转与原地修改）；统一资产解析器（`internal/config/assets.go`）解析 `local-file`、`assume-source-relative-file-name`、`%repo-file`、`plain-file`、`program-file` 与 `computed-file` 并预警缺失目标。`(operating-system (inherit …))` 支持至多 3 层字段与集合穿透，编辑继承字段时提供「修改基类」或「仅在当前主机覆写」（`OverrideInheritedField`）。

包集合的规格锚点是 `specifications->packages` / `specifications->manifest` 的引号数据列表；收敛后的写法把替换包变量并列在同一 `(append …)` 里，如 `(append (specifications->packages '("a")) (list my-fix))`。`AddPackage` 优先插入复数规格清单的引号列表。没有复数锚点时按实际落点的表示追加，单数查找列表保留 `specification->package` 调用，包变量列表追加变量；替换包变量在界面里带「定制包变量」徽标，详情跳到集合的源码片段。`(append …)` 里的裸字符串与未解析符号只在集合的 define 名以 `-packages` 结尾（字段级集合看 `packages` 这个头）且字符串是规格形态时才算包；其余落字符串清单，不进包集合，也不渲染成包卡片。变量引用的判定不依赖频道索引：符号不以 `%` 开头、符合规格形态且本仓库没有同名 define 时按频道包名处理，否则是包变量。

复合值的模型：`Field.Append` 为真，`Field.Anchors` 按文档顺序给出每个参数；`Editable` 标出可编辑的纯 `(list …)` 与 `specifications->packages` 的引号列表，变量引用与嵌套的 `(append …)` 只读。`ListInsert(fieldID, anchor, item)` 在锚定列表的右括号前插入一个条目，缩进跟随现有元素；`ListRemove(fieldID, anchor, item)` 删除第 `item` 项。`(cons …)` / `(cons* …)` 只有一个锚点，即尾部之前的逐项元素；删掉唯一一项时整条链折叠为尾部表达式。集合本身是 `(append …)` 时，`AddPackage` 落进规格锚点、`AddService` 落进最后一个可编辑的 `(list …)`，`RemoveItem` 从条目所在的列表删除。

shepherd start 是 `#~(make-forkexec-constructor (list 程序 参数…) #:关键字 …)` 时，模型把程序与参数序列拆成 forkexec argv：程序可以是 file-append、local-file、脚本符号或 `#$` 插值，显示可读形式并标引用类型，始终只读；参数里只有字符串字面量可编辑，`#$`/`#$@` 插值、符号和 file-append/local-file 引用只读。编辑用最小字节替换，节点在 gexp 内但仍是同一文件上的绝对字节区间。`AddForkexecArg` 在最后参数（或程序）之后插入字符串参数，`RemoveForkexecArg` 按容器（含 `#$@` splice 内层 list）字节删除，引用参数可删不可改；结构调整仍走代码片段。程序是 `string-append` 等计算式时整段 fail-closed，保持 Opaque。编辑启动参数的界面附一行「启动参数改动在下次部署后生效」。

服务字段的 id 是 `<文件>#service/<类型>[<n>]/<配置类型>/<字段>`：`n` 是同一文件里该服务条目的序号，从 0 起，第一个省略 `[n]`。集合行以条目的源节点关联字段与开关。经装配引用的条目读写其所属文件中的同一实例。频道 schema 的默认字段只补到普通服务配置记录中。

服务集合中的计算表达式保留来源文件、行号和原文。装配视图只补充所属集合未展示的表达式。它们没有服务索引，排序遇到跨过计算表达式的区间会拒绝写入。

服务条目展开只有四种状态，每态都说清来源：裸条目（`(service <type>-service-type)`）把频道 schema 的全部字段按默认值列出，标「默认」，顶部写明「未配置，正在用默认值运行；改任意字段会生成配置记录」；结构化扩展配置（键值对、字符串清单、文件映射与六类特化载荷）按对应编辑器展示并可增删（仅缺少字段 schema 且无结构化配置时在编辑器上方说明，Config 态不误报缺少 schema）；配置形状读不懂（gexp、计算式、异形记录）时显示「配置形状无法解析」加配置原文与「编辑片段」（支持仅编辑该条目自身区间，并检验自由符号缺失的 `use-modules` 提供一键补齐）；既无 schema 也无配置时显示「这个服务类型的字段 schema 不在频道索引里」。`SetServiceField` 写前校验目标服务确有记录 schema（或属于 `shepherd-service`），拒绝为无配置记录的扩展服务生成非法的 `*-configuration`。

代码片段对话框读写集合与过程 define 的源码（含紧邻文档注释）。应用时整段替换原 define 的字节区间，校验恰好一个顶层 define 且名字不变（变量 define 不允许被过程或语法 define 覆盖），失败留在对话框里显示；写入走与其他编辑相同的直写与快照链路。条目级片段编辑（`ReplaceServiceEntrySnippet`）仅替换单个服务条目自身字节区间，局部绑定编辑（`ReplaceLocalBinding`）仅替换 `let` 绑定对，字段级片段编辑（`ReplaceFieldSnippet`）替换字段的值区间，文本必须恰好一个 form，标量类型不变，Opaque 接受任意单 form，append/cons/cons* 复合值与机器引用拒绝。频道索引里的服务 schema 只有字段名、类型与默认值，没有文档字符串，这是索引的固有上限，界面不显示空的文档位。

循环生成集合：`Collection.Replica` 非 nil，`Var` 是 lambda 的形参名，`Template` 是 lambda 体，`List` 是实例清单；集合的 `Node` 就是实例清单，`Items` 给出实例名（`tty2` 等），`RemoveItem` 与 `AddString` 直接按普通列表语义增删实例。模板字段的 id 是 `<文件>#replica/<define>/<配置类型>/<字段>`，`SetReplicaField(collID, configType, field, value)` 只改模板一处，全部实例随之改变。值里引用形参的字段是循环变量位（`Field.LoopVar`，同时 `Opaque`）：它每个实例不同，`SetField` 与 `SetReplicaField` 都拒绝。清单不是字面列表（`(map … %变量)`）或 lambda 体不是 service/file-system 记录（`match-lambda`、`string-append` 等）时不识别。

文件系统集合：`Collection.Kind` 为 `file-systems` 时 `FileSystems` 按记录列出挂载点、设备、类型与选项。字面 `(file-system …)` 记录（含经符号引用到 define 的记录）的每个 `(字段 值)` 是普通 `Field`，沿用类型推断、机器键标注与既有编辑规则；列表里的 `string-append` 设备或选项按已知字面量读出可读形式，读不出的保留源文本。`(map …)` 的 lambda 参数表与引号/档案列表字面时静态展开成只读记录，模板和列表仍只在源码里改；不能静态展开的 map、外部符号和 LUKS/mapped-devices 不猜。`AddFileSystem` 在末尾可编辑锚点插入骨架记录，`RemoveItem` 支持删除记录（静态展开的只读记录没有删除操作）。系统页在标量字段下方渲染这些集合。

modify-services 集合：define 值是 `(modify-services BASE CLAUSE…)` 时 `Collection.Kind` 为 `modify-services`，`Modify` 给出基准变量与子句。`(delete TYPE)` 子句的行内操作是「恢复」：从源码删掉这行 delete（最小字节删除），类型回到隐式基准集合。`(TYPE config => VALUE)` 子句的普通记录构造器按服务条目的字段规则内联编辑（含引号符号的引号保留），非记录形状只读走代码片段；子句形状不在词表内整个 define 拒收。`Modify.ImplicitServices` 是基准的只读折叠枚举：内容从 lock commit 匹配的频道 checkout（见 [A-21](DECISIONS.md#a-21-modify-services-的呈现模型)）静态解析，条件分支、变量和未解析项保留标注；无 lock 或无匹配 checkout 时枚举为空并在折叠里写明原因。无条目的集合按文件名事实域归入领域页（与条目级分类同一优先级，不猜类型名）。

## 5. 说明书（配置作者用，可选）

`guix-center/modules/<id>/module.scm` 只描述不写代码：把 §4 识别出的东西分组、起名、写帮助、指定「添加」的默认落点，并声明动作按钮、状态卡片、关联脚本（`scripts`）与密钥/密文在位探测项（`secrets`，只探测存在性，不读取密文正文，见 `docs/guix-center/SYSTEM-MODEL.md`）。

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

说明书是板块的载体。`(attach-to '<目标>)` 决定板块内容渲染在哪里：

- `config`（默认）：并入内置的配置页体系。collections 进软件或服务页（按 kind），settings 的 scalar 进系统、网络、桌面页（按 §8 分组规则），与内置条目同等待遇。
- `section`：自成一个侧栏板块。侧栏「配置」分组下出现以 `(title …)` 命名、`(icon …)` 为图标、按 `(order …)` 排序的一项；页面按序渲染说明书标注的字段卡片、集合（含键值表）、动作按钮与状态卡片。

内置板块与用户板块同机制：软件、系统页的说明书与用户的机器板块都是 `guix-center/modules/<id>/module.scm`，只是仓库自带的 `software` 说明书标了 `(attach-to 'config)` 且其侧栏项由代码内置，不重复出现。

机器抽象是该机制的第一个用户实例：`machines` 板块（`section` 挂载）加每台机器一个档案文件（`machines/<id>.scm` 或 `modules/machines/<host>.scm`）里的 `(define %machine '((key . value) …))` 键值表集合。档案路径由 `machines.scm` 的选择器拼出：模型对 `(load (string-append (dirname (current-filename)) "/machines/" %machine-id ".scm"))` 做常量折叠，`%machine-id` 取当前入口加载到此处时已绑定的字面字符串。后续定义、未知表达式和其他入口的绑定均不能提供该值。机器板块的 id 是 `machines`，加载到的 `%machine` 集合自动归到该板块，卡片标题取档案的 `id` 值。配置以 `(machine-ref 'host-name)` 这类访问器消费：访问器由配置仓库的 `modules/machines.scm` 定义，guix-center 只识别字段值是哪种访问器调用，编辑落回键值表。

机器引用的字段是档案键的透明视图：值是 `(machine-ref 'key)`（带可选默认参数）或 `(machine-required 'key)`，键必须是引号符号、参数个数固定，其余形态按计算值只读。模型在字段上记下键、是否必填、默认值、档案文件与键是否存在，展示值取档案里的当前值（字符串去引号，数字、布尔与符号原样，列表与嵌套 alist 显示项数）。字段行标「机器档案」并可跳到机器板块；必填键缺失时行内告警且只读，缺键不自动补。编辑这样的字段写的是档案里那个键的点对，`Change.File` 是档案文件，所以 diff 落在档案上、引用所在文件不变，所有消费点跟着一处改动走；列表与嵌套值不整段替换，引导到源码。

复合值里的机器引用只做呈现：递归扫描字段值内的 `(machine-ref 'key)` / `(machine-required 'key)`，把键按文档顺序去重挂到字段，行尾显示「引用机器键：…」并可跳机器板块，值本身仍按计算形式只读或按 append 锚点编辑。append 集合（如 `%system-kernel-arguments`）里以 `(machine-required 'key)` 提供的列表切片不算集合条目：模型在集合上记下键、档案文件、是否存在与项数，界面显示为「机器档案提供，N 项」只读段，逐条增删与排序只作用于其余字面切片。

键值表编辑语义：键是字符串或符号，值可以是字符串、数字、符号、布尔、嵌套列表或嵌套 alist。标量值可编辑，写回保持原类型；类型不切换，改了类型或结构与引用的对只读展示，编辑引导到可写代码片段。机器档案的键不增删，结构变更走源码。`RegisterCollections` 把批量选中的未注册集合登记进说明书：kind 必须在说明书词汇表（packages/services/strings/alist/users/channels），已登记、无 define、未知模块与坏 domain 全部 fail-fast 不写字节。

## 6. 在线目录：像应用商店一样添加

搜索与读取来自本机频道索引：`internal/channeldb` 扫 `~/.cache/guix/checkouts-v2/<hash>/`（Guix 的 blob 过滤检出缓存，存在时优先于不再更新的旧 `checkouts/`）的 git checkout，解析包、服务与配置字段，每个频道每提交一份索引存在 `~/.cache/guix-center/index/`。索引按来源和提交复用。包和服务显示当前仓库配置的频道名，未配置时从 checkout URL 取名。成功写入后只清理构建开始时发现的同源旧缓存。并发构建的不同提交可以暂时共存。在线目录 `https://toys.whereis.social/api/{packages|services|channels}?search=&page=&limit=`（包：`name` `version` `synopsis` `description` `channel` `module` `file` `url` `homepage` `licenses` `inputs`；服务：`name` `channel` `module` `file` `url` `description`；频道：`name` `url` `branch` `commit` `packagesCount` `servicesCount` `subscriptionSnippet`）有两个用途：发现新频道，以及软件与服务页的「联网搜索」。联网搜索必须显式点按钮，不随输入自动发请求；命中合并进本地索引结果之后，同名的本地命中优先，不重复的标「在线」。在线命中的添加如果所属频道未订阅，先弹确认框说明将先写入频道声明再加包。目录结果已在配置中时行内是删除按钮，与集合内删除一样先弹确认框；所有删除（含批量）共用这一个确认框，确认后索引逆序执行。描述保留 Texinfo 原文，展示前用 `catalog.StripTexinfo`。

包图标优先读取本机 desktop 文件和图标主题。没有匹配项时按频道提供的主页源站取 `/favicon.ico`，响应上限 256 KiB。调试提示显示实际请求地址，空缓存文件记录获取失败。图标定位、获取与解码在后台执行。索引刷新后，软件行的图标、摘要与详情均取当前索引中首个精确匹配的包。

### 6.1 添加软件包

搜索 → 结果卡片（名称、版本、简介、来源频道角标、「已在配置中」/「已安装」状态）→ 点「添加」→ 弹出落点选择框（预选自动建议，见 6.4）→ 写入选中的包集合 → 「1 项待应用」。若包的 `channel` 不在频道文件里 → 弹框「需要添加频道 X」→ 确认后把频道加入。

### 6.2 添加服务

搜索 → 结果卡片（名称、来源频道、模块、说明、「需要配置」标记）→ 点「添加」：

1. 落点选择框（Home 服务还是系统服务按目录的 `module` 判断：`gnu home services …` 为 Home，`gnu services …` 为系统；再在此范围内选具体集合，见 6.4）；
2. 频道不在 → 弹框确认，加入频道；
3. 在入口或该服务所属集合所在文件补 `(use-modules (<module>))`，去重；
4. 在选中的服务集合末尾追加 `(service <name>-service-type)`；优先使用 `channeldb` 给出的精确 `ConfigType`（对扩展型服务拒绝盲拼不存在的 `*-configuration`），目录标为「需要配置」的追加带配置记录空壳的骨架并自动打开源码编辑定位到那一行，提示「请填写必要字段」；
5. 对 `simple-service` 与自定义扩展服务，服务页「添加自定义 / 扩展服务」向导与 `Ctrl+K` 提供 7 类确定性模板（文件映射、环境变量、Shepherd 守护/定时任务、udev 规则、激活钩子、镜像源、Hosts/软链），自动补齐 `use-modules` 并按需落盘伴生脚本/规则文件（经 `App.WriteRepoFile` 保留 `+x` 且入快照链）；
6. 「1 项待应用」。

### 6.3 添加频道

部署页的频道标签发起后台搜索 → 卡片（名称、地址、分支、包数、服务数）→ 添加 → 把 `subscriptionSnippet` 插入频道文件 → 待应用（下次部署的频道锁随之变化，界面提示）。

### 6.4 落点与聚类

包集合与服务集合的本质是把功能或类型相近的东西聚在一起，所以「添加」的落点规则是：

1. **默认集合一定存在**。工具保证每个配置都有四个基础集合：系统软件包（`operating-system` 的 `packages`）、系统服务（`services`）、Home 软件包、Home 服务（配置里有 `home-environment` 时）。配置里没有显式集合时，工具创建一个新模块文件（如 `modules/packages/system.scm`，内含 `(define %system-packages (specifications->packages '()))`）并在入口里接上；没有说明书时，「添加」就落到这四个之一。
2. **Home 还是系统**：目录里的包默认落 Home 软件包（配置里有 Home 的话），服务按 `module` 判断。
3. **自动建议**：点「添加」时弹出的选择框里，预选项由建议算法给出，一键确认即可：
   - 先在现有集合里找匹配：集合的 `;; 分类` 注释、标题或文件名与目录的 `module` 末段相符（如 `gnu packages games` → 含「游戏」的集合）；
   - 没有匹配的集合时，按内置分类表给出类别名（Guix 模块路径本身就是一套分类：`rust-apps`、`emacs-xyz`、`gnome`、`games`、`video`、`window-management`；服务侧 `networking`、`desktop`、`sound`、`xorg`、`ssh`、`virtualization`、`databases`、`pm`），并提议「新建集合：游戏」；
   - 建议只预选，不改。选择框里始终列出全部集合与「新建集合」。
4. **说明书可以覆盖**：配置作者标记某个集合为 `default`，或为某个类别指定落点，建议算法优先用它。
5. **设置项**：「添加时直接用建议、不询问」，默认关闭。

新建集合时工具做的事：在 `modules/packages/`（或 `modules/<area>/`）下建文件，写入 `;;;` 说明注释与 `(define %<name>-packages (specifications->packages '()))`，在入口的 `(append …)` 列表中加一行引用，然后把这一项放进去。

### 6.5 安装状态

「已安装」来自各 profile 的 `guix package -p <profile> -I`（Home profile、系统 profile、用户 profile）。不提供命令式 `guix install`：所有添加都落到配置，保持一个真相。

服务添加器按完整模块路径读取 `use-modules` 和 Guix 的 `use-service-modules`、`use-package-modules`、`use-system-modules`。新增导入在集合求值前生效。已有筛选导入只计入未改名且实际选中的绑定，缺少的服务类型或配置构造器按名补齐。

## 7. 部署页

### 7.1 当前状态

系统第 N 代（时间、标签、内核）、Home 第 M 代、频道（显示当前 `guix describe` 与仓库锁中的 Guix 提交，两者已知且不同时提示）、store 剩余空间、提权方式是否可用（polkit 失败时自动切到密码框，不需要事先检测）。

### 7.2 应用确认

「应用更改」与「仅应用 Home」先弹确认框：逐条列出打包产物与当前代配置之间的**语义化变更**（哪些服务、软件包、配置项、导入被添加、移除或修改），确认后进入应用管线。这里不做逐行文本 diff，结构化对比按名字匹配两侧 Scheme 文本的事实（`internal/config/semdiff.go`），重新排版与在 define 之间移动不算变更。`simple-service` 的名字是它的身份，不是它挂载的服务类型；同一名字的多个实例里形状相同的先互相抵消，其余才按出现顺序配对，增删一个不会让后面的实例跟着报成修改。Home 内嵌在系统配置里时「仅应用 Home」的确认框说明它没有单独的待应用对比，不显示成「没有变化」。条目的展示是叶子级结构 diff（`config.SemDetailLines`）：两侧树逐元素对齐（未变元素锚定最长公共子序列），递归下钻到变化的原子，未变部分省略为 `…`；小表单变化内联在一行里（`(port 22 → 2222)`），大表单只显示通往每个变化点的骨架，构造器不同的表单按移除加新增展示。单条细节超 64 行截断。界面默认折叠成紧凑文本行（符号 + 种类 + 键，单行叶子变更内联 `(key old → new)`），点「展开细节」切换出带 Scheme 高亮的有界只读查看器（`internal/gui/textview.go` 的 `newSemDetailPreview`，高度封顶六行、块内滚动、背景半透融进卡片），因此摘要永远不会把双栏差异挤出栏外。工作树层面的 Git 管理不在部署页，在文件页（§8）。

### 7.3 应用

「应用更改」一次跑完：检查（读取、打包、括号平衡）→ 预演（`guix … build --dry-run`）→ 构建（`guix … build`）→ 应用 Home（`guix home reconfigure`）→ 重建系统（修剪世代 → `guix system reconfigure` → 后置动作）。当仓库配置通过 `guix-home-service-type` 内嵌 Home，且没有独立 Home 入口或该入口定义的正是系统引用的同一个 `home-environment` 时，模型标记 `EmbeddedHome` 为真：应用系统更改的整条管线自动跳过独立 `Home` 步骤以免重复激活，但 `Repo.HomeEntry` 保留，显式「仅应用 Home」仍可单独重建 Home；定义不同 Home 环境的独立入口照常走独立步骤。`deploy.Plan` 同时透传清单或自动发现的仓库内 `-L` 模块根目录。每步一行状态，输出在底部作业面板，可取消。作业面板是统一日志视图（`internal/gui/textview.go` 的 logView）：只读编辑器、软换行、跟随末尾、用户上翻后不打扰；命令输出在 exec 层先过终端行模型，`\r` 覆写与 ANSI 转义折叠成终端语义（guix 的进度更新因此是一行而不是一串 `[K` 残片），stderr 行加 `! ` 前缀。面板上的每一行同时写进该作业的完整日志（`~/.cache/guix-center/jobs/<id>.log`，特权命令与插件动作的输出也在内），`Job.LogPath` 指向它；作业失败时面板自动展开到日志页，顶部横幅给出错误与日志路径，「复制日志路径」把路径放进剪贴板。重建系统经 polkit（§9）。「高级」展开可单步运行、编辑额外参数。

频道锁是硬约束：管线在 `channel.lock` 缺失或字面频道列表未固定提交时拒绝运行，构建、预演与应用均通过 `guix time-machine -C channel.lock --` 执行。后置动作使用计划给出的完整命令。三组额外参数来自设置：重建系统与重建 Home 默认 `--allow-downgrades --fallback`，预构建默认 `--fallback`；设置里留空的组在加载与构造计划时都回落到这个值，空串因此表示默认、不能用来显式清空一组旗标，`--no-kexec` 这类本机专属旗标由用户自行追加。保留世代数（默认 20）、后置动作（如 `guix locate --update`）同样是设置项。

网络代理来自设置项「网络代理」：填写 URL（如 `http://127.0.0.1:7890`，只写 `host:port` 时按 `http://` 处理）后，非特权作业的 `http_proxy`/`https_proxy`/`all_proxy` 与对应大写变量统一设为该地址，在线目录请求经它发出；留空时继承启动进程的代理与 `no_proxy`/`NO_PROXY` 环境变量。频道更新与并行解析、部署、`guix repl` 运行器、插件 scan 与动作都走这套非特权环境；特权命令仍只带白名单变量，不传代理。

联网失败自动重试：命令输出或失败节点的 Guix 构建日志带网络故障印记（下载失败、连接重置、DNS/TLS 错误等，`guixstate.IsNetworkFailure`）的失败才消耗重试预算，编译错误这类确定性失败一次即终。构建树的 `guix repl` 运行器与普通命令走同一重试机制；下载与替换在 daemon/substitute 里发生，失败原因只写进派生物日志（`/var/log/guix/drvs`，压缩或纯文本），判定因此同时读失败节点的日志尾部。决定重试后、退避等待前，未完成节点重置回等待并清空阶段、进度与错误，已完成节点保留，树快照显示当前这一趟的最新状态。次数由设置项「网络重试次数」控制（默认 5，0 不重试），部署、频道更新与在线目录共用同一条预算；在线目录另对 5xx/429 重试。退避指数增长，作业面板写明每次重试。
### 7.4 历史

编辑历史卡在最上：快照链按时间倒序列出每次编辑（时间、摘要），每条有「恢复」。恢复把该快照的受管文件逐字节写回工作树，链顶快照有而目标快照没有的文件删除；只在当前模型受管、链顶与目标都没有的外部新文件保留；恢复本身也入链，因此永远可以再恢复回来，确认框把这层可逆性写进文案。链尾是「初始状态」基线，程序外的改动在写入前自动拍成「外部改动」基线。编辑后的撤销点取本次编辑前的工作树状态，写入前补拍的外部改动基线就是撤销点；首次编辑取初始状态基线。恢复是覆盖性操作：基线补不进链就整个中止，盘上不动一个字节，编辑的基线失败可以降级，恢复的不行。快照链含秘密材料，配置仓库永不推送；mirror 推送或显式推送 `refs/guix-center/*` 等于公开全部历史（决策 A-20）。

世代列表（系统 / Home 切换）：代号、时间、标签、频道提交、配置文件路径。勾选两代 → 配置 diff。单代操作：回滚、删除。「维护」：删除 N 天前的世代、`guix gc`、`guix gc --free-space`。

### 7.5 频道

`guix describe` 的频道与提交；「更新频道」（`guix pull -C channels.scm`）；「锁定当前频道」（`guix describe -f channels` 写入 `channel.lock`）；频道文件编辑。

已配置的频道每行有勾选框与独立的「刷新」按钮：行内刷新只更新这一个频道。勾选若干频道后「更新频道」只更新勾选的，未勾选任何频道时更新全部；工具栏在勾选存在时提示「已选 N 项」。声明里已写死 `(commit …)` 的频道不随 `guix pull` 前进，行内刷新与勾选对它禁用并注明原因；没有在 `channels.scm` 声明的已部署频道同样不能单独更新。

频道表也列出仅在 `channels.scm` 声明、尚未部署进当前 profile 的频道（提交列显示破折号）。已声明频道的行内「移除」按钮从 `channels.scm` 删除该 `(channel …)` 声明（最小字节删除，删除写入进编辑历史快照链）：仓库有 Git 快照链时直接执行并给出可撤销 Toast，没有快照链时先弹确认框。删除后重建本地频道索引，已失效的频道勾选自动修剪。未声明的已部署频道没有可删除的声明，移除按钮禁用并注明原因。

部分更新通过合成临时频道文件实现：未选中的频道钉在 `guix describe -f channels` 给出的当前部署提交上，选中的保持浮动，`guix pull -C` 读这份临时文件而不是仓库的 `channels.scm`（决策 A-26）。`%default-channels` 引用展开为钉住的字面频道，文件里已有显式 `guix` 声明时展开为空列表避免重复定义。某个未选中频道没有部署基线可钉时整个更新拒绝执行，不静默前进它。

更新成功后自动锁定：把 `guix describe -f channels` 写进 `channel.lock`，部署、索引与刚拉取的内容保持同一代（决策 A-27）。「锁定当前频道」保留为手动入口。锁定失败不掩盖已经成功的更新。更新频道与锁定成功后自动重建本地频道索引缓存；「刷新缓存」按钮触发同一重建，重建单飞且进行中禁用并提示原因（决策 A-26）。

频道表的「提交」列是 `guix describe` 的已部署世代，「锁定」列是 `channel.lock` 钉住的提交；索引与部署对齐的是锁定版本，两列不一致时锁定值标警示色。索引按锁构建：锁里钉住的频道用 `git worktree` 把本地克隆物化到钉住的提交再解析，没有钉子的频道按 checkout 的 HEAD。锁提交不在本地克隆时该频道报错上浮、退回 HEAD，不静默蒙混（决策 A-27）。

## 8. 配置页

分组来自说明书或文件名推断。每个分组下是卡片，每张卡片对应一个包集合、服务集合、键值表、系统字段、开关或原始代码。编辑即写入：没有内存暂存层，每次编辑直接原子写工作树，写前复核 sha256 与括号平衡，写入后快照进编辑历史链（决策 A-19）。写前 sha256 不一致即外部修改冲突，编辑不生效，重新加载模型并上报事件，程序从不覆盖界面外写入的字节。服务行的批量勾选在每次写入后清空：勾选键是位置索引，增删会让它漂移，匿名条目没有稳定身份可重映射。配置目录不是 git 仓库时编辑照常可用，打开后弹一次对话框提供 git init（只 init 不提交），「暂不」本会话内不再问。

「文件」分组是配置仓库的 Git 工作区与仓库资产编辑器。左栏上段是变更清单：已暂存、未暂存、未跟踪三段分组，每行显示路径与增删行数；右上菜单提供暂存全部、取消全部暂存、储藏、弹出储藏（含储藏计数）。左栏下段是文件树，随仓库加载和手动刷新在后台枚举工作树中的常规文本资产（`.scm`、频道锁、外置脚本、`files/rules/*` 与 dotfiles 等，排除 `.git/`、`tmp/` 与二进制文件，并提供隐藏目录过滤开关）；存在未提交改动的文件保留在浏览清单中并标示 `M` 徽标，可一键查看源码或切到 Git Diff。右栏选中变更时显示双栏差异与语义摘要，选中文件时支持在只读预览与源码编辑模式间切换（`Ctrl+S` 经 `App.WriteRepoFile` 原子写入、校验 sha256 外部修改冲突、保留脚本执行权限位 `+x` 并记入快照历史链）。

变更视图：文件头显示路径、两侧同时有改动时的侧边切换（暂存区差异/工作树差异）、暂存或取消暂存按钮、丢弃按钮（确认后从暂存区或 HEAD 恢复该文件，校验以工作树字节为准，不匹配拒绝；受管文件的丢弃进入编辑历史）。`.scm` 文件的变更同时给出语义化摘要（条目与展示形态见 §7.2），其下是语法高亮的双栏差异。未跟踪文件与删除文件的差异只有一侧。

「保存到 Git」先弹确认框：逐文件列出已暂存内容与聚合的语义摘要，填写提交说明后提交；提交使用当前配置仓库的暂存区和签名设置，空说明不能提交，没有任何暂存时按钮禁用。未选任何变更时右栏默认视图是待应用配置的语义摘要：工作树的展开产物与部署时配置的展开产物按层对比（对比机制见 §7 开头），模块化仓库由此能看见模块文件的改动。选中文件显示原文，受管集合的定义可从列表打开片段编辑器，保存即写入工作树。

服务条目、服务字段与开关进系统、网络、桌面哪一页按以下优先级判定，高到低：a. 说明书集合注解的 `(domain 'network)` 显式标注；b. 频道索引里该服务类型的 schema 模块查内置的模块到域表（`channeldb.DomainRules`，按路径前缀匹配，最长前缀优先，空格、点、斜线等价，`gnu home services …` 同样认）；c. 条目字节所在文件的领域词（`networking.scm` → 网络，`desktop.scm` → 桌面；经符号引用并进环境集合的条目取来源文件，不取环境入口文件），这是目录即领域树、用户手动分类后的结果；d. 都不命中就不分类，留在服务总览，不参与领域页。没有关键词猜测表：自定义服务类型的关键词认不出来是常态，猜名字是程序越权。

分类动作是用户对配置文件的编辑：服务总览进入多选模式后勾选条目，选择网络或桌面，程序把条目字节从源 define 的列表移到目标领域 define（目标不存在时在对应文件末尾新建 `(define %system-network-services (append (list)))` 风格的空集合）。源 define 被环境 `(services …)` 引用时，目标 define 同步加入该引用链，否则条目会从环境消失；已在引用链上则不重复。条目内部格式逐字保留，增删参数等结构调整仍走源码。无 define 来源的条目和经符号引用来的条目不可移动。

纯装配集合（内容是 `(append %a %b …)` 或 `(list %a %b …)`、每个符号都解析到另一个集合 define 的集合）按逐条目处理：`ServiceCovered` 标出每个条目的字节来源 define 是否已是同 kind 集合。有自己集合的条目在自己的页面出现，装配视图里过滤掉；没有集合的条目（混合 define 或字面内联）留在装配残余视图，标题为「未归类的服务」，说明「这些条目没有自己的集合 define」。全部条目都有归属时残余为空，装配完全消失；`%system-firmware` 这类由包变量组成的列表不是装配。判定按符号解析结果而不是名字猜测。

define 重命名由 `config.RenameDefine(file, old, new)` 完成：重写列 0 的 define 名，并扫描全仓库 `.scm`，按符号解析结果改写所有引用（包括 `config.scm` / `home.scm` 装配层、未加载文件与说明书 `(define 'sym)` 条目）；识别 `let` 系列、`lambda`、`do` 与 `guard` 的局部绑定。新名会捕获这些作用域内的引用时拒绝改名。引号和向量里的数据保持原文，quasiquote 或 gexp 里只改回到宿主表达式的引用，注释只统计不改。无法读取或解析的其他 `.scm` 记入 `RenameReport.Skipped` 并跳过，目标文件本身必须可解析。app 层的 rename 与 MoveServices 同样经直写链路写入并拍快照。

## 9. 特权：polkit 为主，密码框兜底

### 9.1 主路径：polkit

- 包里带 `guix-center-helper` 与 `io.github.shinebreaker.guixcenter.privileged.policy`（`auth_admin_keep`，`exec.path` 指向助手）。图形界面执行特权命令时 `pkexec <助手> run <请求文件>`，请求是一个 JSON 临时文件（放在用户的运行时目录，内容只是命令与路径，不含密码）。
- 本机 `wheel.rules` 把 wheel 组设为管理员身份，所以密码框要的是用户自己的密码，PAM `polkit-1` 指纹在前。认证代理由桌面提供（本机是 nosdshell 的 quickshell Polkit 模块）。
- 包必须装进**系统** profile，策略才会被收进 `/etc/polkit-1/actions`。

### 9.1.1 常驻提权会话

特权作业在开头一次性拉起常驻助手（`pkexec/sudo <助手> serve`）：密码在用户在屏幕前时问，之后整个作业的所有特权命令（包括网络重试的每一趟与跨过凭证缓存的长构建后续步骤）经 stdin/stdout 的 JSON 帧协议复用同一进程，不再询问。作业收尾统一关闭会话，不留后台特权进程。会话进程死亡或帧流错位（取消）即废弃，特权命令退回一次性提权兜住当趟，下一条命令重开会话。单次动作（回滚、修剪、GC）同样走会话，成本与一次性提权相同。`sudo` 路径先用 `sudo -v` 验票（密码错误重问，三次机会与一次性提权一致），凭证缓存后正式会话的 sudo 不再读 stdin，协议帧从第一行起就是干净的 JSON（直接把密码写在会话 stdin 第一行会在凭证恰好还在缓存期时被 helper 当成协议帧）。

### 9.2 兜底：应用内密码框 + sudo

`pkexec` 失败且原因是 polkit 不可用（没有认证代理、`polkitd` 未运行、策略未装）时，界面提示「polkit 不可用，改用密码」并弹出应用自己的密码对话框（遮蔽输入，三次机会，说明文字写明将执行的命令）。确认后运行 `sudo -S -p '' -- <助手> run <请求文件>`，密码写在标准输入第一行，用完即清。两条路径走**同一个助手、同一份白名单**，差别只在谁来问密码。**用户取消 polkit 对话框不是兜底触发条件**：取消即 `ErrElevationDenied`，动作就此结束，不再弹密码框。设置项「提权方式」：自动（先 polkit，失败再密码框）、仅 polkit、仅密码框。命令行不走 polkit：提权方式固定为仅密码框（sudo 路径），不受该设置项影响，密码从 `/dev/tty` 问答，见 §11.6。

并发请求按到达顺序显示。每次答复绑定当前对话框对应的请求，取消作业会解除该作业的等待。

### 9.3 助手白名单

`guix [time-machine -C LOCK --] system reconfigure|build|init|roll-back|switch-generation|delete-generations`、`guix gc`、`guix locate --update`、`herd -s /var/run/shepherd/socket status|start|stop|restart`、`nft list …`。程序路径必须是解析后位于 `/gnu/store/` 的绝对路径；文件参数限 `/gnu/store/`、`/home/`、`/data/`、`/root/`、`/tmp/`、`/var/`、`/mnt/`、`/etc/` 下的现存普通文件；不接受任何执行代码的选项（`-e`、`--expression`、`--file`、`-l`、`-m` 等，含 `=` 前缀形式）。`reconfigure`、`build`、`init` 额外放行 `-L DIR` 与 `--load-path=DIR`，每个目录在 `EvalSymlinks` 解析后必须严格落在已打开配置仓库根（`GUIX_CONFIG_ROOT` 或工作目录）之内，拒绝仓库外路径与越界符号链接。`guix home` 不在白名单：Home 步骤走非特权运行器。

## 10. 安全不变量

1. 只写配置仓库内说明书或形状推断识别出的文件；原子写；写前复核 sha256；写前括号平衡。
2. 结构化编辑 fail-closed；绝不整体重新序列化。
3. 特权命令只经助手白名单；执行前界面显示完整命令行。
4. 不自动应用、不自动提交、不自动 GC；被注释的开关行不得被任何自动化清理。唯一的例外是命令行 `update`（§11.6）：它是 blueprint 工作流的搬运，锁刷新后的提交与 profile 对齐是命令语义的一部分，不是后台自发动作。
5. 在线目录只读；添加进配置的片段先进入「待应用」，由人决定是否部署。

## 11. 信息架构

侧栏：**部署**（当前、历史、频道、维护）、**配置**（软件、服务、系统、网络、桌面、硬件与电源、虚拟化、文件等，分组由配置决定）、插件页、**文件与设置**置底，顶部搜索框（同时搜本机配置与在线目录，结果分「配置中」与「可添加」两栏）。底部可折叠作业面板。

## 11.5 插件

核心只支持 Guix 原生机制；用户自制机制（dotfiles 的 stow 部署、同步脚本、第三方工具包装）走插件。插件是独立可执行程序，协议契约见 `docs/guix-center/PLUGINS.md`，编写指南在 monorepo 仓库根的 `.agents/skills/guix-center-plugins/SKILL.md`。

- 发现：`<仓库>/guix-center/plugins/<id>/` 与 `$XDG_DATA_HOME/guix-center/plugins/<id>/`，仓库级遮蔽用户级；缺 `plugin.scm` 的目录忽略。
- 声明：`(guix-center-plugin (id …) (version 1) (title …) (icon …) (page (order N)) (scan (exec "…")) (actions …))`，未知版本与缺字段 fail-closed。
- 页面：声明了 `page` 的插件在侧栏「配置」分组里有一个条目；页面渲染 `scan` 报告的 rows（状态徽标、标题与副标题、详情、动作按钮），失败时显示失败原因与 stderr 尾部。
- 动作：stdin 收 JSON，输出进作业面板，退出码判成败，完成后自动重新 scan；同插件动作串行。
- 内置的 dotfiles 页已退役：immutable 的部署是 `home-dotfiles-service-type` 的服务配置，在服务页编辑；mutable 的 stow 部署是 `mutable-stow` 插件。

## 11.6 命令行

同一个 `guix-center` 二进制按第一个参数分流：不带参数打开窗口，带参数走命令行（`cli/` 包，直接调 `internal/app`，输出中文不经过 ICU 目录）。命令行是 blueprint.scm 的替代：11 条原生命令覆盖部署、世代浏览与维护，其余机制留在插件里，以 `guix-center <插件> <动作> [key=value…]` 统一调用。

| 命令 | 语义 |
| --- | --- |
| `rebuild` | 检查 → 构建（实时树）→ 重建系统；成功后更新 locate 数据库；`--tree=auto\|always\|never`、`--no-tree`、`--ask` |
| `prebuild` | 检查加构建，不激活；同样支持 `--tree` 与 `--ask` |
| `home` | 检查加应用 Home；仓库没有独立 Home 入口时报错（内嵌场景用 rebuild）；`--tree=auto\|always\|never`、`--no-tree`、`--ask` |
| `init` | 安装到挂载点（默认 `/mnt`），制作作业前必须已是挂载点 |
| `pull` | 以 channel.lock 为频道清单 `guix pull`，对齐用户 profile |
| `update` | 子模块更新（经 submodules 插件，缺席跳过）→ 刷新频道锁 → 提交锁 → 对齐 profile；`--guix`/`-c 频道… [-C 提交]`/`--sub` 选侧，`-c` 可重复，不带参数两侧全刷新。多频道与全量刷新都先并行解析各浮动频道提交再合成一次锁定刷新 |
| `gc` | 删除超出设置保留数的世代后 `guix gc` |
| `info` | 列出当前系统/Home 世代与频道概览；`--json` 机器可读 |
| `rollback` | `[system|home] [世代号]` 回滚到指定世代（省略号取上一代）；system 走特权助手 |
| `diff` | `[system|home] [A [B]]` 输出两代保存配置的统一 diff（省略比较最新两代） |
| `list` | 列出原生命令与发现的插件动作 |

**构建树与图形化任务进度**：`Build` 步骤先以同一 argv 加 `--derivation` 求值根派生，再读取未在 store 中的 `.drv` 输入闭包作为依赖树；`internal/buildtree` 用内嵌的 `guix repl` 运行器把 Guix 的构建事件（`(guix status)` 的 `build-event-output-port`：`build-started`、`build-succeeded`、`build-failed`、`download-*`、`substituter-*`、`build-log` 进度）转成 JSON 行，驱动节点状态（等待、下载、构建、完成、失败）。终端在 TTY 上实时重绘树（nh/rom 风格，非 TTY 退化为逐行日志），`--tree=always` 可强制；GUI 作业面板统一以图形化过程演示为默认视图，覆盖部署管线、频道并行更新、垃圾回收、回滚、修剪世代、索引重建、定位更新、Git 提交、服务控制与插件动作。面板默认展示总体进度条、水平步骤流、频道同步卡片网格或升级版构建树（多色占比条、无衬线包名与版本拆分、行内进度条、中文阶段译名与活动/全部筛选），顶栏与「近期作业」只展示结构化人话摘要而不暴露原始终端文本。原始终端日志默认隐藏，仅在用户主动点击「详细」按钮后切入 `fillWell` 日志视图。树行的 item 只承载结构与折叠身份，节点状态、百分比与下载进度经绑定刷新，进度事件不重建行，悬停与滚动位置保持稳定；构建中状态图标旋转、下载中图标上下轻浮，作业面板头部的状态、标题、摘要与操作同样按绑定更新而不随事件重建。构建失败时面板保持在图形视图并在顶部展示错误横幅（点名失败派生物或步骤、简明原因，并提供「查看详细」与「复制日志路径」），作业日志完整保留失败派生物的 Guix 构建日志路径与末尾 30 行（每行至多 200 字符）。任何前置条件缺失（旧 Guix 没有 `(guix status)`、求值失败、`.drv` 不可读、运行器启动失败）都回退原 `guix … system build` 命令，不改变部署语义与退出码。树覆盖 `Build`（`system build`）与 `Home` 步：`home reconfigure` 先转成 `home build --derivation` 走同一运行器，构建完成后仍执行原 `home reconfigure` 激活；`system reconfigure` 的激活仍走原命令。

**并行频道解析**：多选频道（`update -c` 可重复，GUI 勾选多个）或不选频道的全量更新（`update --guix`、GUI「更新频道」无勾选）都走同一条路径：先用一个 worker 求值 channels 文件枚举浮动频道（`%default-channels` 的隐式 guix 也会列出，固定 commit 的频道跳过）；枚举失败（不可求值的 channels 文件）回退原串行路径。随后每个频道由一个独立的 `guix repl` worker 并行执行 `(guix channels)` 的 `latest-channel-instances`（认证、预取、写入 Guix 仓库缓存），worker 输出 `name commit`；全部成功后把选中的浮动频道钉进合成的临时 channels 文件（多选时其余频道钉在部署基线；隐式 guix 用 `(inherit (car %default-channels))` 加 commit 钉住），再执行一次 `guix pull` 或 `time-machine --channels=… -- describe`。任一频道解析失败即中止，不写锁；并行只做网络解析与预取，Guix 构建与 profile 对齐仍单次执行。

命令行的纪律：部署参数只来自设置（SystemFlags/BuildFlags/HomeFlags，留空的组回落默认值），命令行不加部署参数覆盖旗标；`--dry-run` 与真实运行同一命令构造来源，只打印 argv 并做只读校验；`--ask` 在真正运行前展示将执行的步骤并在 `/dev/tty` 问 y/N，非交互终端读不到答案即中止；特权只经助手白名单，默认以 sudo 提权（不经过 polkit），密码从 `/dev/tty` 问答（ioctl 关回显），不读 stdin；代理（设置页地址优先，留空跟随环境变量，见 §7.3）与 `GIT_CONFIG_*` 变量只进非特权作业；第一个 SIGINT/SIGTERM 取消作业（130/143），第二个直接退。退出码 0 成功、1 失败、2 用法错误、3 提权被拒；失败时在错误行之下打印作业完整日志的路径。命令行分流在图形初始化之前，`env -i` 的纯终端里可用。

## 12. 架构

下图标出主要生产依赖。实线表示 Go 导入，虚线表示进程间请求。运行 `go list -f '{{.ImportPath}} {{join .Imports " "}}' ./...` 可取得当前平台全部直接依赖。

```mermaid
flowchart LR
    MAIN[main] --> UI[gui]
    MAIN --> CLI[cli]
    MAIN --> APP[app]
    CLI --> APP
    CLI --> CMDLINE[cmdline]
    UI --> APP
    UI --> CONFIG[config]
    APP --> CONFIG
    APP --> BUNDLE[bundle]
    APP --> CATALOG[catalog]
    APP --> CHANNELDB[channeldb]
    APP --> DEPLOY[deploy]
    APP --> PRIV[priv]
    APP --> EXEC[exec]
    APP --> PLUGIN[plugin]
    APP --> GUIXSTATE[guixstate]
    UI --> GUIXDOC[guixdoc]
    CONFIG --> SEXP[sexp]
    CONFIG --> GUIXSTATE
    CONFIG --> CATALOG
    CONFIG --> CHANNELDB
    BUNDLE --> SEXP
    CHANNELDB --> SEXP
    GUIXSTATE --> SEXP
    PLUGIN --> SEXP
    DEPLOY --> PRIV
    DEPLOY --> GUIXSTATE
    DEPLOY --> EXEC
    PRIV --> EXEC
    HELPER[guix-center-helper] --> PRIV
    PRIV -. JSON .-> HELPER
```

| 包 | 职责 |
| --- | --- |
| `internal/gui` | 页面与组件（薄）：业务状态与用例经 `internal/app`，模型与状态的读取类型直接来自 config、deploy、plugin 等包 |
| `internal/app` | 用例与状态机：打开、加载、直写、快照历史、恢复、部署、刷新、冲突 |
| `internal/sexp` | 位置保留的 Scheme 读取器、路径选择器、最小文本编辑、括号平衡 |
| `internal/config` | 配置模型：形状推断、集合、字段、开关、基础集合保障、聚类建议、说明书 |
| `internal/bundle` | 入口文件展开为单文件 |
| `internal/catalog` | 在线目录客户端、缓存、Texinfo 去标记 |
| `internal/channeldb` | 本地频道 checkout 索引：发现、URL 匹配、包、服务、字段解析、JSON 缓存与搜索 |
| `internal/deploy` | 管线、两代 diff、Git 操作、git 对象库快照历史 |
| `internal/exec` | 作业运行器，完整日志落盘，内存保留末 50 行。部署和认证逐行消费完整输出，取消向进程组发送 SIGINT，宽限期后向仍存在的组发送 SIGTERM。Linux 通过进程组句柄或延后回收组长固定目标 |
| `internal/priv` | polkit 客户端、密码框兜底、白名单 |
| `internal/plugin` | 插件发现、声明解析、scan 与动作调用 |
| `internal/guixstate` | 世代、频道、已装包、服务、空间、系统参数的采集与解析 |
| `internal/guixdoc` | 离线 GNU Info 手册引擎：发现与解析、Markdown 渲染、索引与符号查询、中英节点等价映射、全文搜索 |
| `internal/atomicfile` | 同目录临时文件与原子替换，见 [A-22](DECISIONS.md#a-22-文件替换) |
| `internal/errs` | 跨包的哨兵错误 |
| `internal/icons` | 包与界面图标的解析与取用 |
| `cmd/guix-center-helper` | 特权助手：校验请求、执行、回流 |
| `cmd/gcmigrate` | 机械化迁移命令行工具：`audit`、`verify`、`flatten-modules`、`gen-imports`、`expand-transforms`、`merge-defines` |
| `cli` | 命令行前端：分流、命令表、终端交互、update 编排；直接调 `internal/app`，见 §11.6 |
| `internal/cmdline` | 共享的子命令参数解析器（选项可混在位置参数之间，`--` 后全是位置参数），guix-center 与 gcmigrate 的命令表都建在它的声明上 |

窗口的 `gui.Shell` 与命令行 `cli` 是 `internal/app` 的两个前端：窗口经 `App.Open` 开全套后台刷新，命令行经 `App.OpenHeadless` 只加载模型与发现插件，作业输出经 `App.Output` 直流终端，密码请求经 `PasswordNeeded` 事件接力到终端问答。窗口的 `gui.Shell` 持有路由、选择、草稿、编辑缓冲和对话框。生产 UI 经 `AppSource` 调用用例，领域模型提供只读数据。MyGo 入口、页面、截图工具与翻译目录使用框架；原型单独位于 `prototypes/ui`。

`app.App` 持有当前仓库、已加载模型、部署计划与异步采集结果。打开、编辑、历史恢复和重载在同一仓库操作锁内完成。刷新插件、频道索引与 Git 状态按请求版本发布。作业状态的归属见 [A-23](DECISIONS.md#a-23-作业状态归属)。

配置原文、字节区间和变更计划属于 `config.Model`。编辑历史由 `deploy.Git` 持久化到专用 ref。系统采集结果来自 `guixstate`，目录响应和本地 checkout 索引分别由 `catalog`、`channeldb` 缓存。外部命令使用 `LC_ALL=C`，界面经 `locales` 展示。

领域包可导入标准库和仓内核心包。应用层编排领域包，界面与翻译处在依赖图上层。根包 [架构测试](../../apps/linux/guix-center/architecture_test.go) 的 `domainImports` 列出领域包之间允许的直接导入。该测试随 `go test ./...` 核对构建图，并检查生产代码与集成测试夹具的边界。慢 I/O 在 goroutine 执行，页面通过 `Window.Update` 接收更新。

## 13. 打包与分发

Guix 包（`go-build-system`，`CGO_ENABLED=0`，输入 `gtk`（GTK 4）与运行期 dlopen 所需库），wrapper 注入 `LD_LIBRARY_PATH`，`-ldflags -X` 注入 mygo 的包名、版本与 identifier；产物含 `bin/guix-center`、`bin/guix-center-helper`、`share/polkit-1/actions/*.policy`、desktop 文件与图标。包定义先进本仓库的开发期模块（monorepo 仓库根 `modules/monorepo/packages/guix-center.scm`）验证，再进 `jeans` 频道并加入系统包清单。细节见 `docs/guix-center/PACKAGING.md`。

## 14. 测试

| 层 | 方式 |
| --- | --- |
| `sexp` | 位置、注释、字符串中的括号、读宏；增删改后 round-trip |
| `config` | 对真实配置仓库的文件：识别出全部包集合、服务集合、字段；每类编辑 golden 测试；形状不符拒绝 |
| `bundle` | 展开结果字节稳定；与 `guix system build --derivations` 对当前配置的哈希一致 |
| `catalog` | 录制样本测解析、Texinfo 去标记、缓存；频道缺失判定 |
| `channeldb` | 迷你频道测 checkout 发现与匹配、包与服务字段提取、缓存命中与换提交、搜索排序 |
| `deploy` | 临时 git 仓库测全部 Git 操作；两代 diff 样本；管线拒绝缺锁的 plan；`Init` 忽略调用方的 `GIT_DIR`；助手 error 帧不丢会话、不多提权一次 |
| `exec` / `priv` | 假命令测流式与取消；助手白名单拒绝用例；`pkexec` 集成人工 |
| `plugin` | 测试插件目录测发现、遮蔽、坏声明、scan 与动作协议 |
| `cli` | `internal/testenv` 的受控假机器端到端：假 guix 按文件应答与注入失败，假 sudo/pkexec/helper 完成提权链（密码模式，不碰真机 polkit 与 sudo）；断言落在调用日志、git 提交与退出码上。假机器的导向文件全部在假 HOME 下，因为 HOME 在 exec 环境白名单里而测试专用变量被有意拒绝穿透（exec 有对应测试） |
| UI | `ui.NewTester` 测导航、添加流程、直写与快照、对比页；`gcshot` 离屏渲染做视觉检查；人工检查中文与输入法 |

真实配置探针由 `GC_REAL_REPO` 指定仓库。纯模型检查直接读取，涉及打开应用或编辑的探针在临时副本运行。副本保留工作树字节与快照引用。真实内核枚举可通过 `GC_REAL_KERNEL_LOCK` 指向含 GNU 与 Nonguix 的频道锁运行。
