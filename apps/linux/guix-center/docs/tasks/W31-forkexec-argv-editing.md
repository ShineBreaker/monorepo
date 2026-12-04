# W31 shepherd start 的 forkexec argv 结构化编辑（I-19）— internal/config + GUI

## 背景

issue.md 头号痛点「启动命令不能编辑」。G4 三批次后全部 shepherd start 已收敛为 `#~(make-forkexec-constructor …)` 纯构造函数——argv 是固定形状（程序 + 参数列表），结构化编辑的条件终于成熟。W30 合并后 main 上有 file-systems 先例（记录字段建模 + 静态展开）可参考。

## 范围

### T1 forkexec 构造函数解析

识别 `#~(make-forkexec-constructor <program> <arg…> #:kw …)` 形状：
- 位置参数序列 = argv：第一个是程序（file-append 引用/script 路径/字符串），其余是参数（字符串字面量、gexp 插值、symbol）。
- 关键字参数（#:log-file #:user #:group #:environment-variables #:directory 等）已经是 shepherd 字段体系的一部分或由现有扫描覆盖——本任务只管 **argv 部分**。
- 解析不了的形状（start 不是 forkexec、程序是复杂表达式）保持 Opaque 现状，fail-closed。

### T2 argv 展示与编辑

- start 字段的展开视图：程序行（file-append 显示「<包>/bin/<名>」可读形式 + 引用标注）+ 参数逐条行。
- 字符串字面量参数可编辑（如 mihomo 的 `-d` 路径、功率脚本的模式参数）；插值/引用参数只读带标注。
- 编辑写入用最小字节替换，argv 元素是 gexp 内的节点——注意 gexp 内的写入与顶层字段写入的差异（都在同一文件文本上，sexp 层应该已支持任意位置节点；若发现 gexp 内编辑有陷阱在报告里写明）。
- 不提供增删参数 UI（结构调整走片段编辑），只改现有参数值。

### T3 风险边界

修改 argv 是真改服务行为。UI 在编辑启动参数时应有克制提示（一行小字「启动参数改动在下次部署后生效」，用现有提示样式，locales 加键）。不做确认弹窗。

### T4 测试 + 真机探针

testdata forkexec 场景（file-append 程序 + 字符串参数 + 插值参数混合）；真机验证 mihomo/cpu-dma 等服务的 argv 解析正确、字符串参数可编辑。

## 不做

- make-kill-destructor 侧（stop 通常 const #f 或简单 kill）。
- shepherd actions 的建模。
- one-shot/respawn 等字段已由现有扫描覆盖不动。

## 验收

同前命令组。分支 ShineBreaker/w31-forkexec-argv，child worktree。
