# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

#

# SPDX-License-Identifier: MIT

# 决策记录（ADR）

每条决策一行结论、一段理由。已通过的门不再翻案；要改，新增一条并写明取代哪一条。

| 编号 | 日期       | 决策                                                                                                                                                        | 理由                                                                                                                      |
| ---- | ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| A-01 | 2026-12-04 | 产品名 `Guix Center`，slug `guix-center`，identifier `io.github.shinebreaker.guixcenter`                                                                    | 发布后 slug 不可改，先定                                                                                                  |
| A-02 | 2026-12-04 | UI 用 MyGo 原生 UI（`ui` 包），不用 Web 页面                                                                                                                | 本机验证原生可开窗；Web 形态缺 WebKitGTK 不能开窗，且启动慢、内存大；原生形态自带代码编辑器与 diff 视图，适合"设置"类程序 |
| A-03 | 2026-12-05 | 不用 Org，配置是纯 Scheme 模块文件，入口用 `load` 串联                                                                                                      | 去掉整个 tangle 环节；Guile 的相对 `load` 以被加载文件目录为基准（已验证）                                                |
| A-04 | 2026-12-05 | 部署时把入口展开为单文件再交给 guix                                                                                                                         | Guix 只保存传给它的那个文件为该代的 `configuration.scm`；打包后每代自包含，两代对比与待应用 diff 都是纯文本 diff          |
| A-05 | 2026-12-05 | 应用配置、世代、Git 合为一个"部署"页；包、服务、频道、存储、系统信息合为"配置"页                                                                            | 它们分别是"系统的时间线"与"同一份 Scheme 的不同视图"                                                                      |
| A-06 | 2026-12-05 | 不调用 `blue`，工具自带管线并用 `guix time-machine -C` 锁频道                                                                                               | 工具面向所有用户，不能依赖个人仓库的脚本                                                                                  |
| A-07 | 2026-12-05 | 提权以 polkit 为主（助手 + 策略 + `wheel.rules` 的管理员身份），polkit 不可用时应用内密码框 + `sudo -S` 兜底，两条路同一助手同一白名单                      | 桌面有认证代理（nosdshell 提供）；兜底覆盖无代理与非 Guix 桌面                                                            |
| A-08 | 2026-12-05 | 特权白名单只含 `guix system reconfigure/build/init/roll-back/delete-generations`、`guix gc`、`herd`（系统 socket 的 status/start/stop/restart）、`nft list` | 面最小；拒绝一切能执行代码的选项（`-e`、`--file`）                                                                        |
| A-09 | 2026-12-05 | "添加"的落点：四个基础集合永远存在（不存在则自动创建），有集合时弹选择框并预选自动建议；聚类两级：频道 → 频道内分类                                         | 包集合与服务集合是聚类；目录的 `module` 字段天然给出频道与分类                                                            |
| A-10 | 2026-12-05 | 添加服务时自动在该集合所在文件头部补 `use-modules`（去重）；包不需要导入                                                                                    | 每个模块文件头部的 `use-modules` 就是该文件的聚类声明                                                                     |
| A-11 | 2026-12-05 | 在线目录用 `toys.whereis.social`，只读，24 小时磁盘缓存                                                                                                     | 三类接口在线且字段齐全；应用从 Go 侧请求无 CORS 问题                                                                      |
| A-12 | 2026-12-05 | 不提供命令式 `guix install`，一切经配置再部署                                                                                                               | 保持一个真相                                                                                                              |
| A-13 | 2026-12-05 | 许可 MIT；安装方式为 Guix 包进 `jeans` 频道并加入系统包清单                                                                                                 | polkit 策略需要包在系统 profile 里                                                                                        |
| A-14 | 2026-12-05 | 语言 zh-CN 为主、en 为辅；视觉参考 Windows 11 设置                                                                                                          | 用户裁决                                                                                                                  |
| A-15 | 2026-12-05 | 结构化编辑 fail-closed，最小字节替换，原子写，写前 sha256 复核                                                                                              | 配置文件是用户的真相，不能被工具弄坏                                                                                      |
| A-16 | 2026-12-05 | 对当前 `Guix-configs` 的拆分是独立工作流，验收为新旧布局 derivation 哈希一致                                                                                | 软件不依赖某个仓库的拆分进度                                                                                              |

## A-17 集成期裁决（2026-12-04）

1. `config.CreateCollection` 返回 `[]Change`：新文件 + 入口接入等全部改动（W4 报告后裁决，已改 api.go）。
2. SPEC §9.2 修订：用户取消 polkit 对话框即 `ErrElevationDenied`，不触发密码框兜底（与 api.go 一致）。
3. `priv` 白名单接受 `/gnu/store/<hash>-guix-command` 作为 guix（W2 裁决落地）。
4. Home 步骤（`guix home reconfigure`）不需 root，走非特权 runner；用户 shepherd 的 herd 操作同理（用户自己的 socket 即访问控制），白名单不加 herd 用户条目。
5. `Plan.Post` 后置动作不自动套 time-machine；需要锁定的由调用方用 `plan.Timemachine` 包装。
6. 密码框接线：`priv.Client.Ask` 回调阻塞作业 goroutine，app 暴露 `PasswordRequest`/`AnswerPassword` 给界面，事件 `PasswordNeeded` 触发弹窗。
7. bundle 产物写 `<repo>/tmp/`；界面把 `tmp/` 从 git 面板过滤；`.gitignore` 建议以 Issue 形式提示（W7），不自动改用户文件。

## A-18 集合类型推断：包集合的锚点（2026-12-04，用户裁决）

包集合的唯一锚点是 `specifications->packages` / `specifications->manifest`；define 只是分组，不是类型声明。`(append …)` 里的裸字符串与未解析符号只在集合的 define 名以 `-packages` 结尾（字段级集合看 `packages` 头）且字符串是规格形态（无空格、无 `=`、`/`、`:`）时才算包，否则落字符串清单。理由：内核参数与固件这类裸数据混进包集合后，界面把它们渲染成包卡片，用户会在软件页看到 `nowatchdog`；类型判断必须看锚点与命名约定，不能看元素的字面形状。

## A-19 编辑直写与 git 对象库快照历史（2026-12-05，用户裁决）

内存暂存（staged）模型退役，「写入 N 处」按钮随之删除。编辑动作直接写工作树：原子写、写前 sha256 复核、括号检查的纪律不变，只是不再有内存里的中间层。理由：暂存层制造了编辑与整文件操作（重命名、移动服务）之间的双轨语义，连续编辑时的索引漂移是一类不可能修干净的 bug；用户要的是 git 式的版本管理，不是程序自造的第二种版本管理。

快照历史挂在 `refs/guix-center/history`：每次写入后把受管文件集合经独立索引（`GIT_INDEX_FILE` 指向临时文件）写成 tree，再用 `commit-tree` 挂到链上，机器身份 `Guix Center <guix-center@localhost>`。整条链不进用户分支，`git log` 与 `git status` 零污染；`commit-tree` 不经过用户 hook。挂 ref 而不是挂分支，因为用户不该在 `git log` 里看到机器提交。不引入 jujutsu：外部工具依赖违反核心只依赖标准库的约束，且 jj 不会在文件写入时自动快照。

写入前基线保底：快照链末端与当前工作树不一致时（首个编辑之前，或用户在程序外改了文件），先把工作树现状拍成基线快照（首个叫「初始状态」，之后叫「外部改动」）再写入。理由：undo 必须能跨过外部改动回到任意点，基线缺失时最早的编辑前状态不可达。

恢复（`App.RestoreTo`）就是把某个快照的文件逐字节写回工作树：快照没有而当前有的文件删除（它们是该快照之后创建的），恢复本身也入链，因此恢复永远可逆，误恢复可以再恢复回来。恢复快照失败降级为事件，不阻断已完成的写入；这与编辑快照的失败纪律一致。

外部修改冲突：写前 sha256 不一致即 `errs.ErrChangedExternally`，编辑不生效，重新加载模型并上报事件；用户在界面外改的字节永远在盘上，程序从不覆盖它们。
