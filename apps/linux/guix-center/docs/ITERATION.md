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
