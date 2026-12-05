# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: MIT

# 领域术语（CONTEXT）

SPEC、代码、UI 文案与并行开发的 agent 共用这套词汇。每条给出定义、在本项目中的精确含义，以及要避免的混淆说法。Guix 自己的术语（generation、profile、channel、shepherd service）按官方含义使用。

## 配置（Config）

**Config Repo（配置仓库）**
一个目录，含入口文件、模块文件、频道文件与可选的说明书。用户在 Guix Center 里"打开"的就是它。
_避免_：项目、工作区（那是 Orca 的词）。

**Entry File（入口文件）**
`config.scm`（可选 `home.scm`）：按依赖顺序 `load` 模块，定义 `%home` 与 `%system`。它被 `guix system reconfigure` 求值。
_避免_：主文件、骨架（骨架是旧 Org 时代的词）。

**Module File（模块文件）**
`modules/**.scm`：顶部 `;;;` 说明注释 + 若干顶层 `(define …)`。入口用 `(load "…")` 引用它；Guile 的相对 `load` 以被加载文件所在目录为基准。
_避免_：块、代码段。

**Define（定义）**
模块文件里的一个顶层 `(define NAME value)`。它是工具定位设置项的基本单位，记作 `(define 'NAME)`。
_避免_：变量（口语可以，文档统一用 define）。

**Doc Comment（说明注释）**
紧跟在 define 上方的 `;;;` 段落，界面直接当帮助文案展示。
_避免_：正文、Prose（旧词）。

**Bundle（打包文件）**
部署时由入口文件展开成的单个 `tmp/config.scm`：每个 `(load "x.scm")` 行被目标文件内容原样替换，递归进行，其它字节不动。每一代的 `configuration.scm` 就是它。
_避免_：tangle、产物、生成文件。

**Layout Convention（布局约定）**
SPEC §3.1 推荐的配置组织方式。不采用它的配置同样能用（靠形状推断）。
_避免_：标准、规范。

## 工具如何理解配置

**Shape Inference（形状推断）**
不依赖说明书，只看 Scheme 的形状识别包集合、服务集合、字符串清单、键值表、系统字段、用户账户、频道、导入。
_避免_：自动检测、启发式。

**Collection（集合）**
可以往里添加、从中移除项的东西：包集合、服务集合、字符串清单、键值表、用户账户、频道。集合的本质是把功能或类型相近的东西聚在一起。
_避免_：列表、数组。

**Replica Collection（循环生成集合）**
顶层 define 的值是 `(map (lambda (x) BODY) '("a" …))` 的集合：一份模板按清单里的实例名反复生成条目。集合的项就是实例名；模板字段改一次全部实例跟着变；引用形参的字段是循环变量位，只读。
_避免_：副本、复制集合。

**Assembly Collection（装配集合）**
内容是符号引用的 `(append …)` 或 `(list …)`，每个已解析符号指向另一个同 kind 集合 define 的集合，如环境 `(services (append %system-services …))`。它自身不拥有条目：`ServiceCovered` 逐条目标出字节来源 define 是否已是同 kind 集合；有自己集合的条目在自己的页面出现，没有集合的条目（混合 define 或字面内联）留在装配残余视图「未归类的服务」，全部有归属后装配消失。
_避免_：合集、聚合列表（装配层是布线，不是用户要编辑的列表）。

**Base Collection（基础集合）**
每个配置都保证有的四个集合：系统软件包、系统服务、Home 软件包、Home 服务。配置里没有显式声明时，工具创建模块文件并在入口接上。没有说明书时"添加"落到这里。
_避免_：默认集合（"默认落点"是另一回事）。

**Landing（落点）**
一次"添加"最终写进哪个集合。由说明书、自动建议与用户选择共同决定。
_避免_：目标、分组。

**Cluster Suggestion（聚类建议）**
添加时对落点的预选建议：按目录给的 `module` 与现有集合的分类注释、标题、文件名匹配，再退到内置分类表并提议新建集合。
_避免_：自动分类、推荐（界面上可叫"建议"）。

**Package Spec（包规格）**
包集合里的一个字符串，如 `"ripgrep"`、`"kitty:terminfo"`、`"freerdp@3"`。
_避免_：包名（不含输出与版本部分）。

**Package Variable（包变量）**
包集合里的一个符号条目，指向本仓库 define 的 package 值或频道的包变量，如 `my-fix`、`steam-fixed`、`%base-packages`。界面把它标成「定制包变量」，详情跳到定义处的源码，不查在线目录。
_避免_：包名（那是规格字符串）。

**Machine Archive（机器档案）**
每台机器一个文件里的 `(define %machine '((key . value) …))` 键值表：符号键、混合类型的纯数据，标量值在机器板块行内编辑，嵌套值与引用只读。档案文件由 `machines.scm` 的 `%machine-id` 选择器 load 进来。
_避免_：机器配置（配置体里 `machine-ref` 的消费点才是配置）。

**Machine Ref（机器引用）**
配置体里 `(machine-ref 'key)` 或 `(machine-required 'key)` 的字段值：机器档案某键的透明视图。展示值取档案里的当前值，编辑写回档案里那个键的点对（`Change.File` 是档案文件），引用本身不动，所有消费点跟着一处改动走。缺键的必填引用在字段行告警并只读，列表与嵌套值不整段替换。复合值内部嵌着的引用不改变值的可编辑性，字段行只列出它读取的键（只读，点击去机器板块）；append 集合里由档案提供列表的切片以可读段显示项数，不进入逐条编辑。
_避免_：机器配置、覆盖值（值只存在档案里）。

**File System Entry（文件系统记录）**
文件系统集合里的一条 `(file-system …)`：挂载点、设备、类型与选项是摘要，记录内的设置按普通字段编辑。`(map …)` 从字面列表静态展开的记录只读，值来自模板与列表。
_避免_：挂载表（那是整份 `file-systems` 字段）。

**Forkexec Argv（启动参数）**
shepherd start 的 `#~(make-forkexec-constructor (list 程序 参数…) #:关键字 …)` 拆出的程序与参数序列。程序只读显示可读路径与引用类型，字符串字面量参数可逐条改，插值与 file-append/local-file 引用只读；增删参数仍走代码片段。
_避免_：命令行（那是整条 argv 的字符串拼法）。

**Domain（领域）**
系统 / 网络 / 桌面三个内置配置页的归属。判定优先级：说明书显式标注、频道 schema 模块、集合文件名的领域词、不分类；没有关键词猜测。用户分类时程序把条目物理移进目标领域 define，配置文件即分类事实。
_避免_：分类猜测、关键词命中。

**Service Entry（服务条目）**
服务集合里的一个元素：`(service TYPE …)` 或 `(simple-service 'name …)`。整条可启停。
_避免_：守护进程（那是运行期的事）。

**Field（字段）**
某个 define 内部的一个命名值，用**路径**定位：`(define '%system) → (field 'host-name)`，或 `(service openssh-service-type) → (openssh-configuration) → password-authentication?`。
_避免_：属性、参数。

**Selector（路径选择器）**
说明书或推断用来指向一段字节区间的表达式：文件 + define + 字段链，或文件 + 某个服务条目。
_避免_：锚点、正则（v1 用过，v2 不再用）。

**Toggle（开关）**
入口 `(append …)` 列表里独占一行的模块变量，或服务集合里的一整条服务条目。注释即停用，取消注释即启用。
_避免_：禁用项、死代码。

**Setting（设置项）**
UI 上一个可改单元，绑定到一个集合、字段或开关。
_避免_：表单、字段（字段只是 define 内的一个值）。

**Staged Change（暂存改动）**
用户在界面上改了但还没写进文件的改动，内存中持有"新文本"，写入时才落盘。
_避免_：未保存、草稿。

**Pending Change（待应用更改）**
配置文件与当前已部署世代之间的差异（`tmp/config.scm` 对该代的 `configuration.scm`）。
_避免_：漂移、脏状态。

## 说明书与模块

**Descriptor（说明书）**
`guix-center/modules/<id>/module.scm`，配置作者写的可选文件：分组、标题、帮助、默认落点、动作按钮、状态卡片。只描述，不含代码。
_避免_：manifest、schema、配置文件。

**Module（模块）**
一个 id 下的设置项、动作与状态卡片的集合，界面上是一个分组或挂在其它页面。公共模块随应用发布，私有模块来自说明书。
_避免_：插件（口语可说）。

**Action（动作）**
说明书声明的一个按钮：执行一条命令，可选特权（经 polkit）与二次确认。
_避免_：任务、脚本。

**Status Card（状态卡片）**
说明书声明的一块实况：运行一条命令，按解析规则取值显示。
_避免_：监控、指标。

## 部署（Deploy）

**Deploy（部署）**
把配置的当前内容落地到机器的动作，也是页面的名字。包含应用、历史、Git、频道、维护。
_避免_：应用配置（那是其中一步）、reconfigure（那是 guix 的命令）。

**Pipeline（管线）**
"应用更改"背后的步骤：检查 → 预演 → 构建 → 应用 Home → 重建系统。
_避免_：构建链。

**Job（作业）**
一次子进程运行：指定目录启动、流式输出、可取消、有退出码、日志落盘。
_避免_：命令、进程。

**Generation（世代）**
Guix 的一次部署快照，系统层与 Home 层各有独立序列。每代保留 `configuration.scm`（即打包文件）与频道来源。
_避免_：版本、快照。

**Generation Diff（两代对比）**
任选两代，比较它们的 `configuration.scm`，并排显示频道提交差异。
_避免_：变更日志。

**Current（当前）**
`/run/current-system` 与 `~/.guix-home` 指向的世代，以及它们相对频道锁的状态。
_避免_：线上、生产。

**History（历史）**
世代列表（部署页的一块），可对比、回滚、删除。
_避免_：日志。

**Save（保存到 Git）**
把配置仓库的改动提交：暂存、写说明、`git commit`。只针对配置仓库。
_避免_：提交（口语可说，但"应用"与"提交"必须分清）。

**Maintenance（维护）**
删除旧世代、GC、更新频道、锁定频道。
_避免_：清理。

## 在线目录

**Catalog（在线目录）**
`toys.whereis.social` 提供的软件包、服务、频道三类数据的只读接口。
_避免_：商店（界面上可以叫"获取应用"）。

**Add（添加）**
从目录把一项写进配置：包 → 包集合；服务 → 服务集合 + `use-modules`；频道 → 频道文件。添加只进配置，不直接装到系统。
_避免_：安装（安装是部署之后的结果）。

**Channel Prompt（频道提示框）**
添加的包或服务来自频道文件里没有的频道时弹出的确认框，确认后一并加入频道。
_避免_：依赖提示。

## 特权

**Privileged Job（特权作业）**
需要 root 的 Job：重建系统、回滚、删除世代、GC、控制系统服务、更新频道。先经 `pkexec` 调用特权助手；polkit 不可用时切到密码框兜底。
_避免_：sudo、提权。

**Elevation Mode（提权方式）**
设置项：自动（先 polkit，失败再密码框）/ 仅 polkit / 仅密码框。
_避免_：认证方式。

**Password Fallback（密码框兜底）**
polkit 不可用时，应用自己弹密码对话框，然后以 `sudo -S` 运行同一个特权助手。密码只存在于内存，用完即清。
_避免_：手动提权、sudo 模式。

**Helper（特权助手）**
随应用发布的 `guix-center-helper`：只接受结构化请求，只放行白名单命令，由 `pkexec` 以 root 运行。
_避免_：代理、服务。

**Auth Agent（认证代理）**
桌面会话里负责弹出 polkit 密码或指纹框的组件。没有它任何特权作业都失败。
_避免_：polkit 本身（那是 `polkitd`）。

**Plugin（插件）**
配置仓库或用户数据目录里的独立可执行目录，`plugin.scm` 声明 id、版本、页面与动作，按 JSON 协议被 guix-center 调用。核心只吃 Guix 原生机制，自制机制（stow 部署、同步脚本）以插件形式接入。
_避免_：扩展、模块（那是 Go 包的）。

**Plugin Page（插件页）**
声明了 `(page …)` 的插件在侧栏配置分组里的独立条目，页面内容来自它的 `scan` 输出（rows 与 notices）。
_避免_：自定义页面。

**Plugin Action（插件动作）**
插件声明的可触发操作（部署、撤出、同步……），stdin 收 JSON、输出进作业面板、退出码判成败；guix-center 不理解语义。
_避免_：命令、脚本。
