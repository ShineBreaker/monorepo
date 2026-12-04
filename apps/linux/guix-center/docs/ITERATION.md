# 迭代点清单：真实配置实测发现

本文收集 guix-center 对准真实配置（Guix-configs）实测暴露的问题，按发现顺序记录，处理后划掉。

## I-01 迁移后布局的间接引用解析（核心模型挑战）

实测（迁移前 config.scm 单文件形态）：`collections=6`、`%system/services` **完全没被识别**、包条目只有 3 个（真实数百）。

根因：真机的 services/packages 是 `(append <块1> <块2> …)` 且块内嵌套 `(specifications->packages '(...))`、`(map (lambda …))`、`simple-service` 混合形状。迁移后更彻底：`(services (append %system-console-services %system-base-daemons …))` 全是**符号引用**，实体在模块文件的 define 里。

模型需要的能力：

1. ~~**跨文件符号解析**：`(append %a %b)` 的 `%a` 能解析到 `modules/system/base-services.scm` 里的 define，把它的集合条目并入环境级集合的呈现，或至少建立「环境集合 → 模块集合」的归属关系。~~（W17：`Model.Resolve` 按 LoadOrder 解析符号，append 的符号参数递归展开，环境级集合保留为入口，被包含的模块集合标 `Inline` 并由引用链传递 layer。）
2. 好消息：`inferCollections` 已经遍历 LoadOrder 全部文件的顶层 define，所以模块文件里的 `%system-console-services` 本身会被识别为集合；缺的是 **layer 归属**（它是 system 还是 home 的服务）与**排序呈现**（服务页按 append 顺序而不是文件名字典序）。layer 归属由 W17 的 `Inline` 标记补上；按 append 顺序排序仍待做。
3. ~~`(specifications->packages` 嵌在 append 块里的形状要下降展开：真机 home packages 5 块全是 `(append (specifications->packages '(…)) …)`，目前只识别出 3 个条目。~~（W17：append 直接参数里的 `specifications->packages` 展开，真机实测 package items=383、service entries=116、`%home/packages` 165 条。）

## I-02 file-systems 误识别为包集合

~~`%file-systems-config`（file-system 记录的列表）被推断为 packages 集合（items=3）。file-system 记录形状 `(file-system (device …) …)` 与 `(service …)`/`(package …)` 都不同，需要专属识别——按 M2 既定方向 v1 只读展示即可，但不能错标成包（用户会在软件页看到 `tmpfs` 这种鬼东西）。~~（W17：新增 `Kind = "file-systems"`，`%file-systems-config`、`%tmpfs` 识别为只读挂载表，编辑调用返回 `ErrUnsupportedShape`。）

## I-03 users 集合已识别但待细化

`%system/users` 正确识别（2 个账户），但 root 的 `(inherit %root-account)` 形状与机器的 username 变量引用显示效果待验证。

## I-04 kernel-arguments append 锚定已验证

`append=true anchors=4`——W13 的锚定模型在真机形状上正确（含 `(list (string-append "resume=" …))` 计算元素、machine-required 引用、字面列表、%default 尾）。

## I-05 私密信息的界面呈现策略缺失

`information.scm` 含 LUKS UUID 等敏感值，目前作为普通字段/集合显示。需要决定：这些值在界面默认遮蔽还是正常显示（本机用户就是 owner，遮蔽意义有限，但截图分享时容易泄密）。

## I-06 issues 机制的验证样本

gitignore 建议正确触发（tmp/ 产物），证明 Issues 管线在真实仓库上工作。

## I-07 main.go 从未调用 core.Open（已修）

启动后 UI 一直显示 fakeSource 的 example/linux 假数据，Open 只在设置页改路径时触发。修复：main.go 启动时后台 Open。教训：M1 的端到端测试全绿但全走 app 层，没人测过 main.go 的接线——GUI 冒烟测试要覆盖「窗口里看到的值是模型来的」。

## I-08 simple-service 显示名与 toggle 键不匹配（已修）

quote 节点 Text 为空导致 `(simple-service 'x …)` 显示成裸类型名；toggle 查找用展示名而不是 serviceTarget 口径，55 个服务开关全部落空。修复：unquoteSymbol + 键口径统一 + 类型名降为注记小字。

## I-09 计算形式字段曾可编辑（已修）

host-name 的 `(machine-required 'host-name)`、subuids 的 list 构造等，之前类型推断成 string 可编辑，编辑会破坏计算。修复：isComputedForm → Opaque 只读。append 锚定形状例外。

## I-10 shepherd-service 记录不识别（W19 进行中）

simple-service 的扩展数据是 shepherd-service 记录列表，字段（requirement/one-shot?/documentation 等）本应可编辑，模型完全不认识。W19 做识别与编辑。

## I-11 化简 define 是机器解析的障碍（W20 进行中，用户裁决）

`home-daemon-service`/`root-daemon-service`/`root-one-shot-service` 把 shepherd-service 样板折进自定义函数。用户裁决：程序管理时规范化优先于简洁性，21 处调用点展开回 Guix 原貌，derivation 相等性验证。

## I-12 部署安全链两个缺口（已修）

- Pipeline 无 lock 时裸跑，VERIFICATION-C 证明这会按错误频道版本求值。现 fail-closed。
- GUIX_CONFIG_ROOT 注入通道打通：deploy.Adapter.Env → exec.Job.Env / priv.Request.Env（白名单只允许 GUIX_CONFIG_ROOT，任意环境变量是 LD_PRELOAD 注入向量）→ helper 转发。等阶段 3 落地 `%repo-root` 后生效。

## I-13 域页平铺服务字段卡的混乱（已修）

网络页曾把 dnsmasq 的服务字段平铺成页级卡片，与服务行重复且脱离条目上下文；「查看文件」跳集合 ID 而不是文件路径。修复：服务字段只待在服务行展开区；跳转取 ID 的文件段。遗留语义问题：provision 这种单值列表也显示「添加」（schema 无基数标记）；移除按钮对语义必填项无防护。这两项需要 schema/说明书标注机制，记入待办。

## I-14 隐式服务集不可见

network-manager 经 `%desktop-services` 的 `modify-services` 引入，配置里没有一个字面 `(service …)` 节点，模型无从显示。这是 modify-services 大主题的一部分（M2 已列），但域页的用户预期「网络页看到我的网络管理」因此落空——域页应该有种方式呈现隐式默认集，哪怕只读。

## I-15 map 循环生成的服务完全不可见（W21 进行中）

kmscon tty2-6、persist-filesystem、bind-mounts 三处循环生成，模型不识别为集合。W21 做副本生成机制。

## I-16 helpers.scm 残骸（已删）

desugar 后 135 行只剩导入块，0 个 define。删除后 derivation 第四次逐字一致。各模块文件的 use-modules 是整块复制的所以本来就自给自足——这同时证明 W16 的保守复制让文件级独立性很强。

## I-17 裸字符串与符号被当成包（已修，用户裁决）

真机 `package items=383` 里混进了 `%system-kernel-arguments` 的 11 条内核参数（`nowatchdog` 这类字符串）与 `%system-firmware`、`%system-kernel-loadable-modules` 的 6 个符号，界面上它们成了带「详情/移除」的包卡片。根因：`scanElement` 把任何字符串与未解析符号都当包。修复：包集合的锚点只有 `specifications->packages` / `specifications->manifest`；`(append …)` 里的裸字符串与未解析符号只在 define 名以 `-packages` 结尾（字段级集合看 `packages` 头）且字符串具备规格形态时才算包，其余落字符串清单。真机实测 `package items=366`。

## I-18 机器页主机名显示 machine-required 且看似可编辑（待 G5 消解）

现象：机器板块说明书挂的 host-name 字段显示原文 `(machine-required 'host-name)`，文本框可输入。编辑它会用字面值覆盖机器引用——恰好是逆 G5 方向。
定位：结构性。config.scm 里机器相关字段经 machine-ref 查询是 S5 的正确形状；字段本身不该呈现为可编辑文本。消解路径：G5 机器维度数据化后，字段编辑器对机器引用形态应显示只读+指向机器档案的链接，或说明书把这类字段标只读。记入 G5 任务卡。

## I-19 shepherd start 的 argv 结构化编辑（迭代点，未排期）

现状：G4 批次一后 start 收敛为 `#~(make-forkexec-constructor …)` 纯构造函数，模型按 Opaque 只读展示原文，用户可经 W27 的可写代码片段编辑——这是已满足的底线。
深层机会：forkexec argv 是固定形状（程序路径 + 参数列表），可解析为结构化编辑：程序路径（file-append 引用或脚本）、逐参数编辑、#:log-file/#:user/#:group 等关键字已在 shepherd 字段体系里。argv 里的 file-append 与 script 引用需要理解 gexp 插值，复杂度高。等批次二落地、用户实际用片段编辑几次后再决定是否值得。

## I-20 file-systems 等集合级机器键消费点视图（迭代点）

W29 探针发现：esp-uuid 只出现在 %system-file-systems 集合的记录里（file-system/uuid 记录字段），不是顶层 Field；GUI Collections() 只渲染 Packages/Services，file-systems 集合本身就没有页面。机器键的消费点全景（哪些配置在吃哪个键）要等 file-systems 集合获得展示位后补齐。与 I-14（隐式默认服务展示）同属「系统侧呈现面」设计范畴。
