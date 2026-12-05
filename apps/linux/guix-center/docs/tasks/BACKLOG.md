# BACKLOG — 欠债总账（2026-12-05 盘点）

每项标注：类别（建模/交互/架构/验证）、现状证据、建议粒度。
按优先级排序，P0 是产品级断裂或安全隐患。

## P0 产品级断裂

### 安全审计四修复 —— 已清（2026-12-05，用户裁决）
排查发现两个可能丢数据的缺陷与一个泄漏面、一个未定语义，全部按裁决修复：
- F1 恢复覆盖外部手改：实际机制是基线快照已能补进外部改动，但失败只降级
  为事件。修复为严格基线（`strictBaseline`）：补不进就中止恢复，盘上不动
  一个字节。验收 `TestRestoreProtectsExternalEdits`：外部手改入「外部改动」
  基线、沿链可重建、链端即盘上状态时无冗余条目。
- F2 多选位置索引漂移：勾选键「集合#序号」在增删后指向别的条目，批量移除
  可能删错。裁决为写入后清空多选（ModelLoaded 事件挂钩）；匿名服务条目
  没有稳定身份，重映射路否决。批量移除/分类动手前收齐引用，不受影响。
- F3 密钥随快照链进对象库：防线是文档纪律（A-20），不加机制。
- F4 非 git 仓库语义：打开后弹一次对话框提供 git init（只 init 不提交），
  「暂不」本会话内不再问。决策全部记入 DECISIONS A-19 修订与 A-20。

### B1 编辑动作的错误吞没与零反馈 —— 已清（2026-12-05）
错误面：config 页 `runOrReport` + `actionErrBanner`；app 事件错误（快照失败、外部
冲突）挂全局横幅 `eventErrBanner`（顶栏下，JobDone 例外不重复）；部署页恢复错误
就地显示。staged 语义随直写架构退役，「移除无视觉变化」整类消失。
2026-12-05 审计收尾：deploy 页 apply/commit/discard/rollback/gc/prune/search
的同步错误全部接上 `eventErr`；config 的 listInsert/AddString/SetReplicaField
三处 `_ =` 改走 `runOrReport`。发现真真空洞：`actionErr` 原只在软件/服务页
渲染，字段页、领域节页、文件页的错误写入后永不可见——横幅上移到 shell 级
（`eventErrBanner` 之后），页内重复挂载删除。`ResolveExternalChange` 经核实
是 staged 时代的空转死代码（函数体只剩空锁+重读，而冲突路径本就重读），
外部修改语义已由 A-19 闭环（中止编辑+重读+盘上字节永远赢），无可「解决」
的选择，函数删除。

### B2 频道维护三桩是空实现 —— 已清（2026-12-05）
`Pull`/`LockChannels`/`LocateUpdate` 已落地（`internal/app/channels.go`）：pull 用
当前 guix（不进 time-machine，要点就是更新的 guix）；锁定把 `guix describe` 输出
原子写进 channel.lock 并入快照链，撤销锁更新能拿回旧锁字节；locate-update 走
非特权 runner。UI 接线到 Actions 接口，返回错误上事件横幅。

### B3 服务条目移除后的界面一致性 —— 已死（2026-12-05）
staged 架构退役后整类不存在：移除即写入即重读，索引漂移无发生面。

## P1 建模欠债

### B4 文件映射表（special-files）建模 —— 已清（2026-12-05）
裁决（用户）：两列映射编辑器。实现：扫描器新增 ServiceFileMap 形状
（(PATH TARGET) 两元素列表或其 (list …) 构造器，键必须字符串，跨 append
分片），Pairs 复用 sexp.Pair 但 Value 保持节点原文；ServiceConfig 新增
Fragments/Elems 节点供增删定位。编辑四操作：SetServiceConfigPair 扩展到
filemap（键行内编辑，结构化值靠原文等值跳过）；AddServiceConfigPair
按末元素风格插 (list "" "") 或 ("" "") 骨架；RemoveServiceConfigPair
按分片定位容器字节删；ReplaceServiceConfigPairValue 单 form 片段替换。
FileAppendParts 导出 file-append 结构化读取。GUI：filemap 行键输入 +
子路径 + base 弱化 + 编辑片段 + 移除，底部添加映射；值片段走第三种
snippet 判别（snippetSvcColl）。真机三实例（networking/default-apps/
environment）验收：键改、值片段、增删 round-trip 全过。

### B5 混合形状 define 的服务集合化 —— 已清（2026-12-05）
udev-rules-service 与 extra-special-file 在 Guix 里是返回 <service> 的
构造器，isServiceForm 现识别两者：混合 define 成为服务集合，条目在
define 自身与装配视图都可见。显示名：udev 取实例名（android 等），
extra-special-file 取目标路径（/etc/libvirt/qemu.conf）。真机验收：
%system-udev-services 9 条、%system-waydroid-services 3 条全部渲染，
RemoveItem 字节路径 round-trip 正确；展开无 schema 时 fail-closed 到
「编辑片段」。assembly fixture 改用 program-file 保持 uncovered 残余
测试面。残余欠债见 B17。

### B6 字段级片段编辑 —— 已清（2026-12-05）
`config.ReplaceFieldSnippet`：替换字段的值区间，文本必须恰好一个 form，
标量类型不变（布尔换成字符串是手误），Opaque 接受任意单 form，
append/cons/cons* 复合值与机器引用拒绝。GUI 的「代码片段」按钮在
Opaque 字段上开字段级编辑器（snippetField 判别），不再开整个 define。
真机验收 TestRealRepoFieldSnippet 过：smartd 的 gexp start 替换后
provision/stop 邻域字节不动，round-trip 正确。

### B7 file-systems 与 argv 的增删 UI —— 已清（2026-12-05）
config 层：FileSystemEntry 回填 Node，RemoveItem 支持 FileSystems；
AddFileSystem 插骨架记录到末尾可编辑锚点；AddForkexecArg 在最后参数
（或程序）之后插入字符串参数，RemoveForkexecArg 按容器（含 #$@ splice
内层 list）字节删除，引用参数可删不可改。GUI：file-systems 记录卡右上加
「移除」（生成的只读条目没有）、卡尾「添加记录」；argv 编辑器行尾 × 与
「添加参数…」输入行。真机验收：smartd 末尾加删参数 round-trip、
%file-systems-config 33→34 条 round-trip 全过；gcshot 视觉确认。

### B8 LUKS/mapped-devices 建模
证据：`%luks-uuid`/`%luks-mapper` 在 machines 档案里但 mapped-devices 的完整模型未建。
粒度：config 一个任务。优先级低于上面的，因为真机该配置稳定。

## P2 交互与呈现欠债

### B9 裸标题 `service` —— 已清（2026-12-05）
真机复现：`config.scm#%system-home-service`（无注释 define）卡片标题渲染成裸
`service`。根因是 `DeriveTitle` 的层前缀循环连续剥离：system- 剥掉后剩下的
home- 又被剥掉，剩 service 刚好等于种类后缀，剥光。修复：层前缀最多剥一层
（剥到第一个匹配即停），suffix 剥光或剥成纯类名时回退到剥 suffix 之前的形式。
真机 107 个 define 受此影响的只有这一个实例。fake 不复现的原因同时明了：
fake 数据的 define 命名从来不撞这个形状。

### B10 「新建领域」输入框占位符过长撑宽行 —— 已清（2026-12-05）
placeholder 缩成纯示例 `%system-audio-services`（形状由示例自证，行内
没有副标题位）。排查发现更大的洞：领域页（`kind="services-domain"`）
的复选框条件是 `kind == "services"`，领域页上根本没有多选框，批量条
到不了，这个输入框在领域页不可能出现。修复：复选框条件放宽到
services-domain，批量条挂载到领域页分支。gcshot 验收：领域页行首
复选框、批量条三行（计数/登记/聚类）、新领域输入框宽度受控。
新增 gcshot 开关 `-classify-new` 预置新建领域目标。

### B11 隐式默认服务呈现（I-14）—— 已清（2026-12-05，用户裁决 B+一键恢复）
实现：`modify-services` define 建模为 ModifyServices 集合（`internal/config/modify.go`），
删除子句一键恢复（最小字节删除，类型回到隐式基准），替换子句的记录字段
内联编辑（引号符号写入保留引号）；隐式基准只读折叠枚举，内容从 lock
commit 匹配的频道 checkout（`~/.cache/guix/checkouts/*`，`.git` refs 手工
walk 不开 shell）静态解析：%base-services 的 list 与 desktop-services-for-system
的 cons* 主体，条件分支项标注不求值，simple-service 注 simple-service，
模块级变量注变量，未解析形状注未解析形状。子句形状不在词表内整个
define 拒收（fail-closed）。GUI：服务总页与领域页双挂载，无条目集合
按文件名事实域归类。附带修复：open.go 的频道文件检测补 source/ 子目录
（真机 B2 失效的根因）。验收：TestModify*/TestImplicit*/TestRemoveModifyDelete
六项通过；gcshot 真机 /config/desktop 卡片、elogind 展开六字段内联可编辑、
53 项隐式折叠渲染正确。
### B12 GUI 投影冒烟测试 —— 已清（2026-12-05）
`internal/gui/routes_smoke_test.go`：16 条路由（含 /section/{id}、/plugin/{id}
动态路由与未知路由 404）在 fake/full 与 bare 两种数据源下各渲染一帧，无 panic、
关键文本全中。

## P3 架构与验证欠债

### B18 未注册集合的说明书登记功能 —— 已清（2026-12-05）
实现：config.RegisterCollections(regs) 按目标模块归组，每个模块文件一个
Change，条目经 appendElement 连续追加进 (collections (list …))（逐条重解析
保持区间新鲜）；kind 必须说明书词汇表（packages/services/strings/alist/
users/channels），file-systems 等拒绝；已登记（Descriptor 非空）、无 define、
未知模块、坏 domain 全部 fail-fast 不写字节。条目形状跟现有说明书惯例：
(kind (file …) (define '%x) (title (zh-CN …)) (domain 'network))。GUI：批量条
新增「登记到说明书」行，openRegisterDialog 收齐选中条目覆盖的去重未注册
集合（已登记与无 define 的在打开时丢弃），对话框顶部选模块、每行标题预填
当前显示标题可改、服务集合带领域选择器（不设/network/desktop/system）。
app 层薄包装走 a.apply（说明书文件不在 m.Files，Write 回退 change.Old 哈希，
快照经 snapshotFilesOf 的 change 追加覆盖）。验收：单测三例（写入+重载
Descriptor/Title 生效、三拒绝路径不落盘、无标题省略 title）；真机副本登记
config.scm#%system-home-service 往返成功；gcshot 单卡片与双卡片渲染正确
（SelectRows/OpenRegisterDialog 是 gcshot 专用预置钩子）。

### B17 服务集合里的未知形状条目静默消失
证据：services 集合的 scan 只收 scanService，scanUnknown 条目（如
program-file、computed-file 直接写在 (list …) 里当服务）在 define 自身
与装配视图都不渲染。真机当前无实例（扫描 lib/**/*.scm：直接条目形状
只有 service/simple-service/udev-rules-service/extra-special-file），
按复杂度预算不预先建模。修法方向：未知形状作为只读+片段编辑条目收进
Collection.Services（注意装配 foreign 去重与文档序）。
粒度：config 一个任务，出现真机实例时再做。

### B13 真机编辑验收全链路 —— 已清（2026-12-05）
`internal/app/realrepo_probe_test.go` 五条 GC_REAL_REPO 门控测试全过（副本上）：
DirectWrite（加包+移除+快照链+恢复+用户分支零污染）、MachineField（机器档案
host-name 经 SetPair 落 machines/）、ForkexecArg（smartd argv[0] 替换，邻服务
argv 不受影响）、ReplaceSnippet（坏形状被拒，合法整段替换 diff 不出 define
区间）、MoveServices（条目字节移动、新 define 装配可达、恢复基线全还原）。
发现的事实修正：机器档案是 quote alist，走 SetPair 而非 SetField；SetPair 接收
裸值由 config 层按节点类型加引号；smartd 的可编辑字符串参数只有 arg[0]。

### B14 部署链路真机验证
证据：apply/rollback/GC 从未真跑过（需要 polkit/sudo 在场）。
粒度：用户手动任务，代码侧已无已知阻塞。

### B15 `%tmpfs` 噪音 —— 已清（2026-12-05）
噪音实情是三层：条目头（挂载点+类型）、摘要行（设备/选项）、字段行三重
重复；且 mount-point/device/type/options 全是字符串字面却只有「代码片段」
一个编辑位。根因是 GUI 的 `fieldValueKind` 词法猜测：模型把字符串剥了
引号存 Value，剥后词法与裸符号不可区分，短字符串（/、tmpfs）被误判为
符号引用变只读。修法是模型层定形状：`Field.Ref` 标记裸符号引用（节点
Kind 决定，界面不猜）；引号符号是数据不是引用，写入时 `renderFieldValue`
按节点形状把引号放回去（'sym 不变成 "sym"）。摘要行只留给只读条目。
验收 `TestFileSystemFieldRefFlags`/`TestSetFieldQuotedSymbolKeepsQuote`；
gcshot 真机：file-systems 字段全部内联可编辑。

### B16 replica 识别覆盖面 —— 已清（2026-12-05，盘点后判无需扩展）
真机盘点结论：集合级循环只有一个实例 `%system-console-services`
（map+单参 lambda+引号字符串清单），已被 replicaCollection 完整识别
（replica:tty，5 实例可增删）。其余循环形状都不是集合级：
tuned-profiles 的 map 在 tuned-configuration 字段内部（服务配置域，
走字段片段编辑）；file-systems 的 subvol/bind map 已被 file-systems
扫描器静态展开为只读条目；`#%`(… ) gexp 内的 map 是构建期逻辑。
未识别形状（match-lambda 模板、多参 lambda、档案键做实例清单）在
真机零实例，按复杂度预算不预先建模，出现实例时再扩。

## 已关闭（不再追踪）

- 注释开关语义骗局 → 已退役为移除+多选（2026-12-05）
- 仓库路径不持久化/openRepo 空函数/UpdateSettings 丢 Appearance → 已修
- 图标 currentColor 绑 accent → 已烘焙灰色
- 多选框 nil map panic → 已修
