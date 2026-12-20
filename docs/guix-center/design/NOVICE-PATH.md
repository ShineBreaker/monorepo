<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 新手路径：从安装器的一个文件，或现有 Home，开始管理配置

**第一步是保存一份已经适合这台机器的声明，不是先造一棵目录树。** 有 Guix System，就从安装器留下的 `/etc/config.scm` 的可写副本开始；只用 Guix Home，就从自己的 Home 声明开始。`lib/system/`、`lib/home/`、`packages/` 是配置变多后可以走到的地方，不是打开程序的前提。

这是操作指南，不是安装向导。按当前代码与下列手册核对。下文的「可用」指这一步已有实现；「部分」指只支持注明的配置写法；「手工」指今天要离开界面；「缺失」指界面做不到或结果不能作为依据。最后的验收表是后续工作的判据，不是已发布功能清单。

## 从我手里的文件出发

| 我有什么 | 今天先做什么 | 下一步看什么，不该做什么 |
| --- | --- | --- |
| 刚装好的 Guix System | 把 `/etc/config.scm` 和它引用的本地文件复制到自己的可写目录，保留相对路径和原件。在首次启动的目录选择器中**打开该目录**。 | 入口是副本的 `config.scm`。先核对主机名、账户、根分区、引导目标。无需 Git 就能打开和编辑；不要直接改 `/etc`，也不要拿别人的机器配置替换它。 |
| 一个空目录 | 「新建」默认位置是 `~/.local/share/guix-center/configs`，也可另选空目录。得到示例 `config.scm`、可执行 `apply.scm` 和空 Git 仓库，没有初始提交、Home 或频道锁。 | 示例用了 EFI、标签 `root` 和 Btrfs，不是硬件探测结果。**不要应用示例**。若要同时用脚本和安装器配置，先另存示例，再放入本机声明及依赖。打开已有仓库不会替它安装脚本。 |
| 只有 Guix Home（包括其他发行版） | 已有声明就继续用它；只有默认 profile 和散落的 dotfiles，可用 `guix home import` 导入**新的私有目录**。 | Guix 输出 `home-configuration.scm` 及部分配置文件，不是整套桌面的备份。CLI 可直接用原名。界面即使看到 `home.scm`，只要没有 `config.scm` 也打不开。**不为此伪造 System**。 |
| 已有 System 与 Home | 看 `config.scm` 的服务是否用 `guix-home-service-type` 把某个账户与 `home-environment` 配对，而不只看是否有 `home.scm`。 | 没配对的是独立 Home，用该用户部署。已配对的 Home 随 System 部署一次。单独试配内嵌 Home 的效果只持续到下次 System 激活。 |

如果还没有 Guix Center，不要卡在「要先用它安装它」。在已能运行 Guix、带图形会话的机器上，可从 **monorepo 仓库根**用 `guix shell -L modules -e "(@@ (monorepo packages guix-center) guix-center)" -- guix-center` 临时启动；首次可能需要下载或构建。这不是把程序写入系统配置，也不会自动注册系统的 polkit 策略。[打包说明](../PACKAGING.md)解释了长期声明和策略安装。无图形会话时可直接用下面的锁定命令。

## 安装器和控制中心在哪里交接

[System Installation][installation] 的图形安装器负责键盘、临时网络、分区、加密、账户，最后展示生成的 `operating-system`，让操作者确认。安装时它的文件在 `/mnt/etc/config.scm`，重启后是目标系统的 `/etc/config.scm`。这份声明比重新回答一套硬件问卷更可靠。

[手工安装][manual-install] 的边界不同：先由操作者准备并挂载目标根、ESP 等，按手册 `herd start cow-store /mnt`，把声明保存在目标盘，再由操作者决定是否 `guix system init /mnt/etc/config.scm /mnt`。BIOS 引导目标是设备，UEFI 是已挂载的 ESP 路径；标签、UUID、映射名与依赖顺序必须与盘一致。**读到一个合法 Scheme 文件不证明这些盘存在，也不证明能启动。** 磁盘准备、格式化、首次安装、写介质不属于 Guix Center。本机参考仓库的 `init /mnt` 只检查挂载点，不会代替人判断是不是正确的盘。

[System Configuration][system] 把后续工作交给声明：`operating-system` 的字段、包与服务描述要构建什么；构建、激活和引导新系统是不同的步骤。[Home Configuration][home] 的单位则是一个用户，没有内核、磁盘或引导器；在外部发行版也可用，不要求机器先变成 Guix System。

## 第一处改动：加一个包，而不改变其他东西

**想得到的结果**：从一个安装器文件出发，选一个包，看到它将写到哪个层、哪个集合。确认后只改变该处源码；重新打开仍在；按同一频道锁交给 Guix 求值仍是包。无需 `guix install`，也不该为加一个包先重写账户或服务。

| 输入写法 | 现在能做什么 | 卡住时如何接续 |
| --- | --- | --- |
| 已有 `(specifications->packages '(…))` 的命名集合 | 可用。目录添加写入包规格字符串；多处可写时选择实际目标。服务则把条目写进列表，按需补 `use-modules`。**在即启用**是指条目存在于实际接入装配的集合，不另设服务开关。 | 检查源码差异和最终构建，不把索引里搜得到当作锁定版本一定有。 |
| 安装器省略 System 的 `packages` 字段 | 新建包集合时在入口接入该集合，保留 Guix 的默认基础包，并在系统记录求值前加载集合模块。 | 继承其他系统且未显式给出包集合时，先确认继承来源，再编辑源码。 |
| 安装器的 `(packages (append (list (specification->package "icewm")) %base-packages))` | 包集合列出已有规格。添加和行内修改沿用单数调用，移除时删除整条调用。 | 单数调用接受包名和版本；指定输出的包放到接受完整规格字符串的集合。 |
| `(use-service-modules …)`、`(use-package-modules …)`、内联服务 | 模型按完整路径列出简写导入，添加服务时保留同类简写。 | 搬动内联服务仍需核对条目归属与加载顺序。 |

软件页第一次添加可在落点框确认目标层和新集合。确认后，新模块、首个包和入口引用作为一次编辑写入。启用 Git 的仓库可用一次恢复撤销这次添加。

## 从单文件逐步走到模块化

1. **先保留一份能按锁构建的基线。** 独立于 Git 提交，启用 Git 后界面可用本地快照恢复受管源码；非 Git 目录不具备这条历史。既有 `/etc/config.scm` 与仓库外资产另留副本。不要把密码、密钥或整个家目录放入 Git 或共享 store。
2. **只拆一个能说清来源的集合。** 当前支持通过界面新建包或服务集合、使用 7 类 `simple-service` 场景向导，并在服务页通过多选移动具名集合的本地服务条目；如从社区模块树批量收敛为推荐结构，可使用 `gcmigrate` 工具链（`audit` / `flatten-modules` / `gen-imports` / `expand-transforms` / `merge-defines` / `verify`）按阶段验证后写入。仍不支持从匿名内联 `services` 一键抽取独立模块或批量迁移包集合；手工拆分时保留原顺序、`%base-services`/`%desktop-services`、依赖和相对 `local-file`，不要复制出第二份服务。
3. **两边都验，而不是比目录名。** 重新打开，原处没有重复条目，目标可继续添加，注释、用户和其他域未动；在相同锁、相同机器输入下分别求值及构建。对声称「只搬位置」的改动，比有效包/服务和推导变化，说明因来源路径产生的差异。未验证的 boot 或 activation 不能由源码相似推得。

参考配置把装配留在 `config.scm` / `home.scm`，各域在 `lib/system/`、`lib/home/`，重复使用的数据在 `lib/shared/`，包组在 `packages/`，机器数据与文件资产各有出处。界面已经能在这样的仓库做字段、集合、服务片段和跨文件分类。**缺的是从安装器写法到这个状态的第一两步**，不是再让新手按维护者的迁移清单建目录。可对照 [`docs/WRITE-MODEL.md`](../WRITE-MODEL.md) 与[含模块的小样本](../../../apps/linux/guix-center/docs/examples/minimal-repo)；它们不是本机安装模板。

### 不能从界面推断的机器事实

| 用户要改什么 | 今天的边界 | 安全的下一步与验收 |
| --- | --- | --- |
| 主机名、时区、语言、引导器 | 已有几个标量和 `bootloader-configuration` 的引导器变量可改；选择引导器不等于选择 `targets` 或验证键盘与 ESP。 | 沿用安装器原值。要换引导方式，先在源码与实际挂载中交叉核对。只改时区不得改引导目标。 |
| 根、数据盘、swap、LUKS/RAID | 能编辑已识别的具名 `file-system` 字段；安装器内联的 `file-systems` 并非都可展开。没有 `mapped-devices`、swap、initrd 与解锁依赖的一体编辑。 | 展示原表达式或转源码；不能以「未识别」显示成「没有加密」。保留 UUID、映射名、`dependencies`。能构建也不能代替虚拟机或实机启动。 |
| 账户、组、家目录 | 能列出部分内联 `user-account`，可删除受支持的条目；不是可新建账户、改组与检查登录权限的账户向导。 | 用声明和系统手册核对 `users`、`%base-user-accounts` 与内嵌 Home 的用户名。看到一个账户行不能保证下次能登录。 |
| 网络与固件 | 安装时联网不是已安装系统的网络声明。可编辑可识别的网络服务、已有固件符号列表；没有自动探测硬件、生成缺失 `firmware` 或为新频道建立信任的流程。 | 先分清安装环境、System 服务、用户 Home 服务。保留提供联网的服务，不重复添加；在锁定频道中验证内核/固件包绑定。未知形状的服务保留源码，不建一个猜测的表单。 |

## 频道与独立部署入口

**频道声明管跟踪谁，锁管这次用哪个提交。** 识别根或 `source/` 下的 `channels.scm` / `channel.scm`，锁名是 `channel.lock`。新仓库不会猜频道。界面的「添加频道」「更新频道」「锁定频道」都不能从一片空白生成第一份频道声明；「锁定」实际记录**当前执行的 Guix** 的 `guix describe -f channels`，不是解析 branch 自动求最新提交。

已有锁先从受信的仓库版本恢复，不要覆盖。首次建锁时，先用 `guix system describe`（独立 Home 用 `guix home describe`）查看已部署配置的来源；它不一定与当前用户的 `guix describe` 相同。如果目标确实是复用当前用户的频道，运行 `guix describe -f channels`，先将成功的输出保存到新文件，核对频道、URL、提交与认证信息，再保存为 `channel.lock`。需要界面管理频道时，可从自己已核实的频道声明复制为 `channels.scm`；若仅需固定、不追踪分支，也可用上述**带提交**的列表作为第一份声明。没有可信来源就停在编辑，不启用部署。

`guix pull -C channels.scm` 更新的是用户的 Guix，不改部署锁。新建或更新锁后复核、重新打开目录，再使用新锁。锁固定版本，**不保证离线有全部输入**。

生成仓库根的 `apply.scm` 需要 Guile、可用的 Guix 和仓库文件；只在需要 System 权限时由 root 执行或调用 sudo。不需要图形界面、blue、Org 或 tangle。以下是给操作者的命令契约，不是自动执行清单：

| 目的 | 通用脚本 | 能观察到什么 |
| --- | --- | --- |
| 查用法、先看参数 | `./apply.scm --help`；`./apply.scm --print build home` | 后者校验锁及所选入口并显示 argv，不启动 Guix、sudo 或构建。缺 Home 不影响 System；纯 Home 模式也不需要系统入口。 |
| 预估、实际构建 | `./apply.scm dry-run system`、`./apply.scm build system`；把 `system` 换为 `home` 可构建 Home | 均使用 `guix time-machine -C <锁> --`。前者**会**调用 Guix，可能联系替代服务器；后者可下载或构建 store 产物，两者都不激活。 |
| 用户明确决定生效 | `./apply.scm reconfigure` 是 System；`./apply.scm home` 是独立 Home | System 可能要求提权；独立 Home 由目标用户运行，不用 sudo。不要用 `reconfigure` 检验示例配置。已内嵌时选 System，勿再把 Home 当作必做前置。 |

在没有脚本的老目录也不必安装 blue：从配置根用 `guix time-machine -C channel.lock -- system build config.scm`；独立 Home 则用 `guix time-machine -C channel.lock -- home build home-configuration.scm`（按实际文件名和锁路径替换）。缺锁先解决来源，不自动退回任意当前 Guix。

通用脚本优先根锁，其次 `source/channel.lock`；只读形如 `guix describe -f channels` 的非空频道列表，每个频道要有一个 40 或 64 位十六进制提交（分别来自 SHA-1 与 SHA-256 仓库），之后不得有多余表达式。它不验证仓库是否可信，也不替 Guix 证明提交可取得。界面写锁时同样要求固定提交。部署前会回读磁盘并拒绝缺锁、语法错误和未固定提交的字面频道列表；既有仓库用 Scheme 计算的频道列表仍交给 Guix 求值，界面无法从中读出锁定提交。示例上的警告也不是首次激活的强制确认。部署时还应预览管线自己的保留世代数、系统参数和后续动作；不要假定它和通用脚本有相同副作用。

参考仓库的 blue `rebuild`、`prebuild`、`home`、`init` 委派给自己的 `apply.scm`，只取 `source/channel.lock`。System 的 `--no-kexec`、修剪旧代、成功后更新 locate 索引，以及 `init /mnt` 都是这台机器的策略，不进入新仓库脚本。`iso/` 的 desktop/minimal 声明和救援工具只属于配置仓库，镜像不捆绑操作者的私人工作树。不要把构建救援镜像当作新手接管系统的条件。

## Home、待应用与恢复：三个容易作出错误判断的地方

**一、Home 是谁部署的？** [Home 手册][declare-home]的 `guix home import ~/src/guix-config` 从 `~/.guix-profile` 和若干受支持的 dotfile 生成近似配置。不要在现有仓库上盲目再 import。先审查原文件、相对引用、敏感内容和冲突，再在同目录使用原名，或以 `home.scm` 命名供脚本使用。首次 `guix home reconfigure` 会更改家目录，冲突旧文件可能移入 `~/<时间戳>-guix-home-legacy-configs-backup`。可先用 `guix home container` 试环境，仍须在目标会话验证。[登录 shell][shell] 需读 Home 的 `~/.profile` 或对应入口，使 `setup-environment`、`on-first-login` 运行；非 Guix 发行版还要有可用的 daemon 与用户的 `XDG_RUNTIME_DIR`。构建成功或当前终端 PATH 改了都不等于重新登录后生效。

[内嵌 Home][embedded] 的配对来自 System 服务，而不是文件名。模型会向下扫描 `guix-home-service-type` 识别内嵌 `home-environment`（`Model.EmbeddedHome`）；没有独立 Home 入口，或独立入口定义的正是系统引用的同一个 `home-environment` 节点时，模型认定内嵌，应用系统更改的整条管线自动跳过独立的 `guix home reconfigure` 步骤，同时保留 `Repo.HomeEntry` 让「仅应用 Home」仍可单独重建 Home。独立入口定义不同的 Home 环境时仍作为独立部署保留。外部发行版、不同用户和无法静态判定的自定义 Scheme 不应由文件名猜模式。

**二、待应用按层比较配置文本。** 界面展示当前代保存的配置与本地展开的入口，System 与 Home 各自比较。单独修改被 `load` 的文件也会进入右侧预览。部署仍在仓库原位置求值原始入口，以保留相对路径的语义。当前代若只保存了原始入口，文本差异也包含展开方式的差异。

**三、三种历史不能互相代替。**

| 想恢复什么 | 依据 | 结果与边界 |
| --- | --- | --- |
| 刚才写错的源码 | 本地 Git 快照 `refs/guix-center/history` | 恢复受管文件，不切用户分支，也不改变已激活的代；外部改动不能先保护时，恢复应中止。删掉工作树里的敏感文件也不会清掉历史对象。 |
| 求值时使用的 Guix 与包集 | 经核实的 `channel.lock` | 恢复旧锁后还需按它构建；不是回退系统，也不会还原源码其他字段。 |
| 已部署的 System 或特定用户的 Home | 各自的 generation 编号与当前指针 | `guix system list-generations` 与 `guix home list-generations` 分开查。去上一代是 `roll-back`（**无编号**），去指定代是 `switch-generation N`。System 的切换要重启才运行目标系统；Home 不重启系统，可能需重新登录。世代切换不会撤回普通用户数据的修改。 |

确认框显示所选代的完整命令，System 经助手执行，Home 以当前用户身份执行。对比读取所选层的两份世代配置。取消作业会撤下对应密码请求。

## 下一轮先做什么，怎样算走通

**建议顺序：先证明「能改对并能回来」，再扩展可编辑的字段。** 下列均是待裁决的产品工作，不是这份文档附带的安装器方案。

| 优先 | 场景与操作 | 可观察的通过条件 | 当前状态 |
| --- | --- | --- | --- |
| P0 | A. 拿一份安装器文件接管；另一人从空目录新建 | 首次打开不改原件；只在副本工作。示例与本机声明有明确区别，目标未核实时不能误激活。首个包不要求预先建目录或写 Scheme。 | 打开与生成脚本可用；省略包字段时可新建集合；占位配置确认待裁决。 |
| P0 | B. 用有/无额外包的两种官方形状各添加一次，再撤销 | 各只出现一个新规格；同锁求值为包，没有未绑定变量；撤销后字节恢复，其余字段未动。 | 两种安装器写法均有回读测试，单数规格用 Guix 求值验证。 |
| P0 | C. 从无频道文件开始，分别提供空锁、仅 branch 的锁、已核实的锁 | 前两者拒绝，解释下一步，不启动构建或提权；最后一种预演给出实际入口与固定提交来源。无需猜本机的频道或伪造锁。 | 脚本与界面管线均已验证空锁和仅分支的字面锁会被拒绝；首份声明与信任流程待裁决。 |
| P0 | D. System 与 Home 都有第 3 代，选择 Home 第 3 代，再选择 System 上一代 | 用替身记录到 `home switch-generation 3`、`system roll-back`，Home 不提权；差异来自所选层的文件。取消认证后作业结束。 | 选代命令、同号历史与密码请求的取消由夹具验证。 |
| P1 | E. 在外部发行版导入 Home，只改一个用户包 | 无 `config.scm` 仍能打开；能确认导入哪些文件，看到 Home 差异、构建 Home，全程没有 System 命令。由本人在测试账户验证冲突备份和重新登录。 | 官方 CLI 与准备好的脚本可接续；GUI 打开仓库要求 System 入口。 |
| P1 | F. 对同一用户分别准备独立 Home 和内嵌 Home | 明示哪个声明、哪个账户拥有 Home。应用系统更改只出现一个 System 部署，没有额外 `home reconfigure`；只改加载的模块也能看对差异；仍需单独应用 Home 时保留入口。 | 已识别 `guix-home-service-type` 内嵌 Home 并通过 `EmbeddedHome` 与 `HomeEntry` 区分部署所有权；独立 `home.scm` 指向同一个 `home-environment` 时应用系统更改自动跳过独立步骤，仅应用 Home 保留；独立环境保留；同时提供 `repo.scm` 多主机显式入口配置。 |
| P1 | G. 从单文件抽取一组包和服务，再改它们 | 目标文件和 define 明确；源码无重复、原顺序与本地资产仍有效；按同一锁构建前后对照。未知表达式保留原文而非隐式改写。 | 新建集合和具名服务移动部分可用；从匿名字段首次拆出、批量移包缺失。 |
| P2 | H. 取 EFI + LUKS 及 BIOS 两份样本，只改时区 | 未支持的磁盘、引导、账户字段仍可定位且原文不变；不会把「未知」画成「没有」。虚拟机验证启动/解锁/登录留给操作者。 | 以保真显示和不误写为先；不是启动验收，不要求实现分区器。 |

### 证据与验证边界

- **官方依据**：Guix checkout `ee51a3fdc1cc768ec71172ecd488167a5f095181`，`doc/guix.texi` 的三个章节分别从节点行 2325、18758、54154 开始；在线链接会随开发版更新。安装器的输出路径见 `gnu/installer/steps.scm` 的 `%installer-configuration-file`，包列表形状见 `gnu/installer/services.scm` 的 `system-services->configuration`。编号规则另与 `guix/scripts/system.scm`、`guix/scripts/home.scm` 对读。
- **实现依据**：[仓库识别](../../../apps/linux/guix-center/internal/config/open.go)、[新建与部署计划](../../../apps/linux/guix-center/internal/app/app.go)、[集合接入](../../../apps/linux/guix-center/internal/config/base.go)、[包写入](../../../apps/linux/guix-center/internal/config/edit.go)、[服务移动](../../../apps/linux/guix-center/internal/config/move.go)、[频道](../../../apps/linux/guix-center/internal/app/channels.go)、[独立脚本](../../../apps/linux/guix-center/internal/app/scaffold/apply.scm)、[管线与命令](../../../apps/linux/guix-center/internal/deploy/plan.go)、[选代与比较](../../../apps/linux/guix-center/internal/app/deploy.go)。规格中的「四个基础集合」等表述是设计目标，不用来证明首启行为。
- **已验证**：`TestCreateRepoEndToEnd` 从目录外运行实际生成的脚本，以真 Guile 和记录 argv 的假 Guix 检查缺锁、坏锁、缺 Home、预演不执行及退出码传播；`TestPipelineRejectsMissingLock` 验证管线拒绝缺锁。空目录、仅 Home、安装器包列表反例均用临时目录检查。在与参考提交 `f8ceeb62` 的锁逐字匹配的 Guix 下，System、Home、两种 ISO 均返回正确记录；两个 ISO 引用的小工具包推导相同，单独构建后 `bin/` 恰好有两个可执行文件，字节与各自来源相同。这不是完整镜像构建或启动测试。
- **留给操作者**：实际 System/Home 激活、登录后环境、内嵌 Home 更新、选代重启、LUKS 解锁与镜像启动。没有在用户机器上执行 `init`、修剪世代、回退或 GC，也没有全量构建、烧录或发布 ISO。

[installation]: https://guix.gnu.org/manual/devel/en/html_node/System-Installation.html
[manual-install]: https://guix.gnu.org/manual/devel/en/html_node/Proceeding-with-the-Installation.html
[system]: https://guix.gnu.org/manual/devel/en/html_node/System-Configuration.html
[home]: https://guix.gnu.org/manual/devel/en/html_node/Home-Configuration.html
[declare-home]: https://guix.gnu.org/manual/devel/en/html_node/Declaring-the-Home-Environment.html
[shell]: https://guix.gnu.org/manual/devel/en/html_node/Configuring-the-Shell.html
[embedded]: https://guix.gnu.org/manual/devel/en/html_node/Guix-Services.html
[system-cli]: https://guix.gnu.org/manual/devel/en/html_node/Invoking-guix-system.html
[home-cli]: https://guix.gnu.org/manual/devel/en/html_node/Invoking-guix-home.html
