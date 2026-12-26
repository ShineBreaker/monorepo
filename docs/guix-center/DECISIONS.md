<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 决策记录（ADR）

每条决策给结论与理由。已通过的决策不再翻案；要改，新增一条并写明取代哪一条。

## 基础决策

| 编号 | 决策 | 理由 |
| --- | --- | --- |
| A-01 | 产品名 `Guix Center`，slug `guix-center`，identifier `io.github.shinebreaker.guixcenter` | 发布后 slug 不可改，先定 |
| A-02 | UI 用 MyGo 原生 UI（`ui` 包），不用 Web 页面 | 本机原生可开窗；Web 形态缺 WebKitGTK 不能开窗，且启动慢、内存大；原生形态自带代码编辑器与 diff 视图 |
| A-03 | 配置是纯 Scheme 模块文件，入口用 `load` 串联，不用 Org | 去掉 tangle 环节；Guile 的相对 `load` 以被加载文件目录为基准（已验证） |
| A-04（由 A-24 取代） | 部署时把入口展开为单文件再交给 guix | Guix 只保存传给它的那个文件为该代的 `configuration.scm`；打包后每代自包含，两代对比与待应用 diff 都是纯文本 diff |
| A-05 | 应用配置、世代、Git 合为一个「部署」页；包、服务、频道、存储、系统信息合为「配置」页 | 它们分别是系统的时间线与同一份 Scheme 的不同视图 |
| A-06 | 不调用 `blue`，工具自带管线并用 `guix time-machine -C` 锁频道 | 工具面向所有用户，不能依赖个人仓库的脚本 |
| A-07 | 提权以 polkit 为主（助手、策略、wheel 管理员身份），不可用时应用内密码框加 `sudo -S` 兜底，两条路同一助手同一白名单 | 桌面有认证代理；兜底覆盖无代理与非 Guix 桌面 |
| A-08 | 特权白名单只含 `guix system` 的 reconfigure/build/init/roll-back/switch-generation/delete-generations、`guix gc`、`guix locate --update`、系统 socket 的 `herd`、`nft list`；`reconfigure/build/init` 放行经 `EvalSymlinks` 严格限定在仓库根内的 `-L`/`--load-path` | 面最小；支持多模块 `-L` 仓库且不扩大特权面；拒绝一切能执行代码的选项（`-e`、`--file` 等） |
| A-09 | 「添加」的落点：四个基础集合永远存在（不存在则自动创建），有集合时弹选择框并预选建议；聚类按频道与分类两级 | 包集合与服务集合就是聚类；目录的 `module` 字段天然给出频道与分类 |
| A-10 | 添加服务时自动在该集合所在文件头部补 `use-modules`（去重）；包不需要导入 | 模块文件头部的 `use-modules` 就是该文件的聚类声明 |
| A-11 | 在线目录用 `toys.whereis.social`，只读，24 小时磁盘缓存 | 三类接口在线且字段齐全；Go 侧请求无 CORS 问题 |
| A-12 | 不提供命令式 `guix install`，一切经配置再部署 | 保持一个真相 |
| A-13 | 许可 MITNC-1.0；安装方式为 Guix 包进 `jeans` 频道并加入系统包清单 | polkit 策略需要包在系统 profile 里 |
| A-14 | 语言以简体中文为主、英文为辅 | 用户裁决 |
| A-15 | 结构化编辑 fail-closed，最小字节替换，原子写，写前 sha256 复核 | 配置文件是用户的真相，不能被工具弄坏 |
| A-16 | 对某个现有配置仓库的拆分是独立工作流，验收为新旧布局 derivation 哈希一致 | 软件不依赖某个仓库的拆分进度 |

## A-17 集成期裁决

1. `config.CreateCollection` 返回 `[]Change` 与集合 ID：新文件、入口接入等全部改动一次返回。
2. 用户取消 polkit 对话框即 `ErrElevationDenied`，不触发密码框兜底。
3. `priv` 白名单接受 `/gnu/store/<hash>-guix-command` 作为 guix。
4. Home 步骤（`guix home reconfigure`）不需 root，走非特权 runner；用户 shepherd 的 herd 操作同理（用户自己的 socket 即访问控制），白名单不加 herd 用户条目。
5. `Plan.Post` 后置动作不自动套 time-machine；需要锁定的由调用方用 `plan.Timemachine` 包装。
6. 密码框接线：`priv.Client.Ask` 回调阻塞作业 goroutine，app 暴露 `PasswordRequest` / `AnswerPassword` 给界面，事件 `PasswordNeeded` 触发弹窗。
7. bundle 产物写 `<repo>/tmp/`；界面把 `tmp/` 从 git 面板过滤；`.gitignore` 缺失时以 Issue 形式提示，不自动改用户文件。

## A-18 集合类型推断：包集合的锚点

包集合由规格调用或受限的命名约定识别。复数规格清单、单数 `specification->package` 与包变量的写入规则见 [SPEC §4](SPEC.md)。define 只负责分组。

理由：内核参数与固件这类裸数据混进包集合后，界面会把它们渲染成包卡片，用户在软件页看到 `nowatchdog`。类型判断看锚点与命名约定，不看元素的字面形状。

## A-19 编辑直写与 git 对象库快照历史

没有内存暂存层。编辑动作直接写工作树：原子写、写前 sha256 复核、括号检查的纪律不变，只是不再有内存里的中间层。理由：暂存层制造了编辑与整文件操作（重命名、移动服务）之间的双轨语义，连续编辑时的索引漂移是一类修不干净的 bug；用户要的是 git 式的版本管理，不是程序自造的第二种版本管理。

快照历史挂在 `refs/guix-center/history`：每次写入后把受管文件集合经独立索引（`GIT_INDEX_FILE` 指向临时文件）写成 tree，用原始字节生成 blob，以 NUL 分隔路径记录，再用 `commit-tree` 挂到链上，机器身份 `Guix Center <guix-center@localhost>`。整条链不进用户分支，`git log` 与 `git status` 零污染；`commit-tree` 不经过用户 hook。快照命令关闭用户 Git hook，更新 ref 时核对读到的旧端点。挂 ref 而不是挂分支，因为用户不该在 `git log` 里看到机器提交。不引入 jujutsu：外部工具依赖违反核心只依赖标准库的约束，且 jj 不会在文件写入时自动快照。

写入前基线保底：快照链末端与当前工作树不一致时（首个编辑之前，或用户在程序外改了文件），先把工作树现状拍成基线快照（首个叫「初始状态」，之后叫「外部改动」）再写入。理由：undo 必须能跨过外部改动回到任意点。界面撤销点取编辑开始前的工作树状态：写入前补拍了「外部改动」基线时撤销点是该基线，否则是编辑前的链顶；首次编辑的撤销点是「初始状态」基线。

恢复（`App.RestoreTo`）从编辑历史按完整提交号或唯一缩写选择快照。当前模型、链端与目标涉及的文件共同进入写前基线。恢复把目标快照的文件逐字节写回工作树：链顶快照有而目标快照没有的文件删除（它们是目标快照之后经链创建的）；只在当前模型受管、链顶与目标都没有的外部新文件保留，并随恢复快照入链。恢复本身也入链，因此恢复永远可逆。

外部修改冲突：写前 sha256 不一致即 `errs.ErrChangedExternally`，编辑不生效，重新加载模型并上报事件；用户在界面外改的字节永远在盘上。

恢复路径与编辑路径的失败语义不同：编辑的基线快照失败降级为事件、编辑照常写入，因为编辑本身合法且原子；恢复的唯一合法性来自链可逆，基线补不进就整个中止，盘上不动一个字节。

多选的位置索引在每次写入后清空：批量勾选键是「集合#序号」，任何增删都会让它漂移到别的条目，匿名服务条目没有稳定身份可重映射。批量移除与批量分类在动手前收齐引用。

配置目录不是 git 仓库时编辑照常可用，打开后弹一次对话框提供 `git init`（只 init 不提交，提交永远是用户的动作）；「暂不」本会话内不再问。

同一 App 内，打开仓库、配置编辑、频道锁写入、Git 文件暂存或丢弃和历史恢复串行。Git 面板显示的每个改动属于生成这份状态的仓库。丢弃受管文件的工作树改动与普通编辑共用基线和写后快照。编辑从取得模型到写盘、快照和重新加载共用这段互斥区间。已有频道锁随每次编辑入链，创建或恢复锁后重新探测仓库路径。

## A-20 快照链的密钥防线是文档纪律

快照链把每次写入后的受管文件完整存进对象库，包括机器档案里的密钥字段与 wireguard 配置等秘密材料。仓库本来就含秘密、永不推送；快照链改变的是两点：已删除的秘密在链上永久留存（对象库不被 GC），`git push --mirror` 或显式推送 `refs/guix-center/*` 会把全部历史送上远端。

防线是文档而不是机制：本文件、`docs/guix-center/SPEC.md` 与仓库说明书注释写明纪律，配置仓库永不推送；任何 mirror 推送或显式推送 `refs/guix-center/*` 等于公开全部历史快照。否决的三条机制路：自动写 git config 限制 push refspec 侵入用户配置且挡不住命令行直推；快照时检测并排除密钥文件违背「快照范围等于受管文件全集」且让密钥文件上的编辑失去 undo；密钥文件加密存储属于配置仓库自身的设计，不在本程序范围。

## A-21 modify-services 的呈现模型

`(modify-services BASE CLAUSE…)` define 建模为独立集合类型，编辑面是子句而不是条目：`(delete TYPE)` 子句的逆操作是恢复，一键恢复就是从源码删掉这行 delete（最小字节删除），类型回到隐式基准集合，与「在即启用，不在即没有」同一精神；`(TYPE config => VALUE)` 子句的普通记录构造器按服务条目的字段规则内联编辑，非记录形状只读走代码片段。子句形状不在词表内整个 define 拒收：半解析比不解析更危险，界面会漏掉它认不出的子句。

隐式基准（`%base-services`、`%desktop-services`）的枚举是只读标注，内容来自 lock commit 匹配的频道 checkout 的静态解析，不跑 Guile：`%base-services` 是静态 list，`desktop-services-for-system` 的 list、cons、cons* 主体逐参数读取。只有 cons 或 cons* 的尾项是 `%base-services` 时才展开基础服务，其他尾项标为未解析。架构条件项标注「条件分支」不求值，simple-service 与模块级变量如实标注身份。理由：内容随频道版本变，求值需要 time-machine 级别的环境，而用户要的是「系统在跑什么」的图景，近似但标注清楚的静态解析比精确但昂贵的求值更适合只读呈现；枚举失败（无 lock、无匹配 checkout）降级为空折叠加如实说明，不阻断加载。

频道索引与隐式基准共用 channeldb 的 checkout 根目录。在 Linux 上取当前用户缓存目录下的 `guix/checkouts`，遵循 `XDG_CACHE_HOME`。隐式基准按提交号读取 `.git/HEAD`、松散或打包引用。频道文件的检测认根目录与 `source/` 子目录两处（`Repo.Channels` / `Repo.Lock`），本机的频道文件在 `source/`。

## A-22 文件替换

`internal/atomicfile` 负责在目标目录创建独占临时文件、写完同步并关闭、重命名和失败清理。索引通过编码器流式写入，其余调用方直接提供字节。调用方负责创建目录、指定权限和决定如何处理失败。配置编辑以已打开的仓库目录为根解析目标路径，预检整批目标为普通文件或新路径，沿用既有权限位，新文件取 0600，均受 umask 限制。配置写入的形状、散列与基线检查属于配置和用例层。

## A-23 作业状态归属

App 为每次操作分配会话内唯一 ID。进程输出、管线步骤摘要、取消函数与终态归属于该 ID。作业面板读取按启动顺序倒排的快照，取消操作携带所显示作业的 ID。插件及普通、特权部署步骤共用此约定。

## A-24 部署在仓库中求值原始入口

本条取代 A-04。System 与独立 Home 的部署计划分别传入仓库中的原始入口。移动或展开配置会改变 `current-filename`、`include` 和 `local-file` 所依赖的源码位置。展开文件供本地检查与待应用文本对比使用。世代对比读取每代实际保存的配置。具体路径见 [SPEC §3.2](SPEC.md#32-打包bundle)。

## A-25 MyGo 1.0 的渲染契约

界面运行在 MyGo v1.0.0-beta.16。视图函数只跑一次（挂载时），之后只有信号与绑定驱动重算。Shell 各 state 簇用 `rev` 信号加 `touch()` 发布普通字段的变化；输入草稿、对话框开关、选中集都是 `*ui.Signal`。编辑器与 diff 查看器常驻，改字段后 `Refresh()`。写信号只在 handler、`ui.Watch` 的 apply、`win.Update`/`c.Post` 回调里。`Dynamic` 重建整棵子树，不放有状态控件。依赖面从 GTK 3 换到 GTK 4 加 pango 文本栈，WebKitGTK 6.0 与 gtk4-layer-shell 是可选懒加载。0.11 时代的迁移过程与裁决细节在 git 历史的迁移提交链里，不进本文档。

## A-26 部分频道更新合成临时文件，索引重建进作业流

`guix pull -C channels.scm` 本身没有「只前进部分频道」的语义，Guix 也不提供按频道选择更新的接口。部分更新通过在仓库 `tmp/` 下合成临时频道文件实现：未选中的频道以行内 `(commit "…")` 钉在 `guix describe -f channels` 给出的当前部署提交上，选中的保持浮动，拉起 `guix pull -C` 读这份临时文件。未选中频道没有部署基线可钉（从未成功构建过）时整个更新拒绝执行，原因是静默前进它会越过用户的选择。合成只做插入与替换的最小文本编辑，不重序列化。`%default-channels` 展开为钉住的字面 `(list …)`，文件已有显式 `guix` 声明时展开为空列表避免重复定义。声明里写死 `(commit …)` 的频道本就不随 pull 前进，界面禁用其行内刷新与勾选并在校验层二次拒绝，错误包装 `errs.ErrValidation`。

更新频道成功后自动重建本地频道索引，界面另有「刷新缓存」按钮单独触发同一重建：手动入口作为命名作业（重建频道索引）进入作业流，自动重建在后台进行。重建单飞：进行中收到的新请求只推进索引版本，当前这趟结束后用最新模型与锁补跑一趟，多个请求合并成一次；构建期间按钮禁用，悬停提示说明正在重建。索引复用 `internal/channeldb` 的按提交缓存，重复构建同一提交是廉价命中。

## A-27 索引对齐 channel.lock，更新后自动锁定

曾经按 checkout HEAD 索引：HEAD 是缓存里最晚抓取的提交，与构建使用的 channel.lock 无关，拉过但没锁（或回滚过）时索引领先于锁，搜到的包部署时报 unknown package。索引改为对齐锁：锁里钉住的频道用 `git worktree --detach` 把本地克隆物化到钉住的提交再解析，提交缺失报错上浮而不退回 HEAD（退回会重新引入索引与锁的脱节）。物化是本地 git 操作，不进作业流也不触发网络抓取。

更新与锁定合并为一个动作的闭环：部署走锁，更新后不锁定会导致刚拉到的内容能搜到却装不上。`PullChannels` 成功后同一作业内联写锁（不进快照历史的额外作业），锁定失败只提示不掩盖更新已成功。「锁定当前频道」按钮保留给回滚后重锁这类手动场景。

## A-28 网络故障按输出印记重试，特权经常驻会话一次覆盖

构建期下载失败与编译错误的失败模式完全不同：前者重试有意义，后者重复多少次都是同一个回答。重试判定读命令输出尾部的网络印记（`guixstate.IsNetworkFailure`），不看退出码；构建树运行器同样走这套重试，daemon/substitute 的下载失败原因只出现在失败节点的派生物构建日志里（gzip/bzip2/纯文本），判定一并读日志尾部。决定重试后、退避前把未完成节点重置回等待并清空进度与错误，已完成节点保留，避免把上一趟的失败与百分比显示成当前状态。预算统一为设置项 NetworkRetries（默认 5，0 关闭），外部命令与在线目录共用，在线目录另按 5xx/429 判定。这来自一次真实的部署失败：GitHub 大文件并发下载偶发中断，整套派生链因此白跑。

常驻提权会话解决的是问密码的时机：`auth_admin_keep` 与 sudo 凭证都只有分钟级缓存，构建超过缓存窗口后 reconfigure 会再次询问，人不在场即超时失败。会话在作业开头一次性拉起 serve 模式的常驻助手，其后所有特权命令复用同一进程，重试多少趟、构建多长都与凭证缓存无关。帧协议（stdin 请求 / stdout 行帧）与单次 run 共用同一份白名单与命令构造。sudo 路径经 `sudo -v` 先验票再开会话：密码错误当场败露可以重问，且避免凭证恰在缓存期时密码行被 helper 误读为协议帧。会话死亡即废弃并退回一次性提权，因为半死的会话比没有会话危险；取消亦然，帧流错位后请求响应的对应关系不可恢复。

## A-29 复杂配置原生兼容边界与任意资产编辑

`simple-service` 载荷、本地 `define-module`、至多 3 层 `(operating-system (inherit …))` 穿透与内嵌 `guix-home-service-type` 纳入核心模型直接支持；动态元编译器（rde、mods DSL、多机 `guix deploy` 集群、Org-babel 活体双源）继续坚持 fail-closed，不强行拍平。内嵌 `guix-home-service-type` 只补全 Home 视图，不伪造 `Repo.HomeEntry`，避免应用系统更改时重复运行独立 `guix home reconfigure`；独立 `home.scm` 定义的环境与系统内嵌引用的 `home-environment` 是同一节点时，模型自动认定内嵌，应用系统更改跳过独立 Home 步骤，但保留 `Repo.HomeEntry` 让「仅应用 Home」与 CLI `home` 仍可单独执行；若定义不同环境则保留独立 Home 步骤。

外部脚本、规则文件与 dotfiles 经 `App.WriteRepoFile` 原地原子写入，保持既有执行权限位（`mode & 0o111`）并随受管文件一起入 `refs/guix-center/history` 快照链，`RestoreTo` 按快照树模式同步还原执行位。模板生成的伴生脚手架文件走同一写路径，不绕过快照历史。

## A-30 待应用对比以部署时的展开配置为旧侧

世代的 `configuration.scm` 只保存部署时的入口文件；模块化仓库的模块改动在入口级对比里不可见，展开对入口的混比又把每个模块都报成假新增（差异统计噪音的根因）。裁决：两侧都展开后对比。部署时的树从 git 对象库还原，候选按时间序取早于世代创建时间且入口字节匹配的最近快照链 commit 或用户提交；入口字节相同而模块不同的候选无法区分，这是固有的歧义，只有部署成功后写入快照链的 `部署基线: <层>` 标记是精确记录。解析不到基线时退回入口级对比，fail-closed 不假装看得到模块改动。回滚到老世代时，字节不符的部署标记按创建时间回溯到世代之前最近的一条。

## A-31 命令行与窗口共用一个二进制，CLI 分流在图形初始化之前

blueprint.scm 的 20 条命令里只有部署与频道维护属于 Guix 原生机制，进核心为 8 条原生命令；其余 12 条（stow、ISO、structor 等）是仓库自制机制，留在插件动作里以 `guix-center <插件> <动作>` 统一调用，核心不为它们开例外。命令行不加部署参数覆盖旗标：参数的唯一来源是设置，界面与命令行改的是同一份，避免两条路径长出两套构建行为。

`update` 的自动提交与自动 pull 是命令语义的一部分（blueprint 的工作流搬运），§10 为它记了唯一例外；后台与界面仍旧什么都不自动做。命令行分流必须在 mygo 初始化之前：GTK 4 是运行期 dlopen 的，无图形环境里只要不走窗口路径，`env -i` 也能跑全部命令。

## A-32 构建树经 Guix 自身构建事件，不解析人类输出；只包 Build 步

Nix 侧 nh 的构建树依赖 `--log-format internal-json` 事件流；Guix 没有 CLI 开关，但 `(guix status)` 的 `build-event-output-port` 已把 daemon 的 build trace 解析成结构化事件。裁决：树模式包住管线的 `system build` 与 `home reconfigure`（后者先变成 `home build --derivation` 构建，再执行原 reconfigure 激活），system 先用同一 argv 加 `--derivation` 求值根派生，Go 侧读 `.drv` 的 `outputs`/`inputDrvs` 剪出未在 store 中的闭包作计划，再以内嵌 runner 经 `guix repl` 调 `build-derivations`，把事件与 `build-status-updater` 算出的阶段/百分比转换成 JSON 行。`System` 步不改为树：`guix system reconfigure` 本来就在 Build 后再次求值且已构建，激活仍由白名单内的原命令完成；回退路径是任何前置条件缺失时直接跑原命令，树是观测层不是新部署管线。终端实时树仅在 TTY 上启用，GUI 树页复用同一不可变快照。

## A-33 多频道并行只并行解析与预取，构建与 profile 对齐保持单次

Guix 的 `latest-channel-instances` 串行遍历频道且分支引用每次都 fetch，重复一次 `guix pull` 才会构建；裁决不改 Guix、也不并发跑多个 `guix pull`（会争用户 profile）。多选频道时每频道一个独立 `guix repl` worker 并行调用 `(guix channels)` 的认证与 fetch，输出提交；全部成功后把这些提交连同未选中频道的部署基线一起钉进临时 channels 文件，再执行原单次 `guix pull` 或 `time-machine --channels=… -- describe`（commit 引用命中本地缓存即跳过网络）。任一频道失败中止且不落锁；`-c` 可重复，GUI 勾选多个走同一路径。全量更新（不选频道）同样先由 worker 求值 channels 文件枚举全部浮动频道（隐式 `%default-channels` 的 guix 也在内，不可求值时回退原串行路径），再并行解析并全部钉进临时文件；隐式 guix 的钉法用 `(inherit (car %default-channels))` 只覆盖 commit，保留 URL、分支与 introduction。

## A-34 作业日志记面板所见的一切，构建失败报 Guix 构建日志的路径

命令日志只覆盖经 `exec` 跑的非特权命令：`system reconfigure` 这类特权命令（含系统回滚与 herd 动作）与插件动作的输出只经过作业面板，从不落盘；`Outcome.LogPath` 把「最后一条写了日志的命令」向上传，一个多步作业因此指向与失败无关的文件；界面层从不读这个路径。裁决：日志按作业而不是按命令落盘。`app` 在作业开始时经 `exec.Runner.CreateLog` 建文件，面板的每一行与最终的错误同时写进去，`Job.LogPath` 只指向这一个文件；`Outcome.LogPath` 随之删除。日志建不出来不挡作业：回滚这类救火操作不能因为写不了日志而拒绝执行，面板留一行说明。

构建树运行器接管了 Guix 的构建事件，`build-failed` 只落一行「失败」，而失败原因只写在 Guix 自己的构建日志里；guix 命令行在同一个事件上报「build of … failed」与「View build log at …」。裁决：运行器在 `build-failed` 里带上 `derivation-log-file` 算出的路径，作业日志点名失败的派生物与这份日志，并附日志末尾 30 行；失败时界面弹出带路径复制与「查看详细」入口的横幅。store 协议错误只报它的 message，与 guix 命令行一致。

## A-35 作业面板默认以图形化过程演示呈现，原始终端日志按需经「详细」披露

旧作业面板只在 `Build`/`Home` 步进入构建树后提供图形界面，其余阶段（频道并行更新、`time-machine` 拉频道、检查配置、系统激活、垃圾回收、回滚、世代修剪、索引重建、插件动作）直接展开白底等宽终端日志框，顶栏与「近期作业」也直接拼接最后一行原始输出（含 `! Updating channel ...` 与退出码），对非技术用户产生强烈终端割裂感。裁决：`internal/app` 为所有作业维护不可变的结构化进度快照 `JobProgress`（阶段步进、子任务项、百分比、关键指标、人话摘要），既由各用例主动推进，也对 Guix/Git 常见输出做轻量语义翻译（不侵入命令执行与日志落盘）。GUI 作业面板默认只呈现图形化演示视图（总体进度条、水平步骤流、频道同步卡片网格、带占比条与行内进度条的升级版构建树、单步状态卡片），彻底不在常规界面暴露终端字样；原始日志视图完整保留，默认隐藏，仅在用户主动点击「详细」按钮（或失败横幅中的「查看详细」）时展开。
