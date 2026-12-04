# W30 file-systems 集合的呈现与编辑 — internal/config + GUI

## 背景

真机 %system-file-systems 是 FileSystems kind 集合（[subvol …] 副属语法 + file-system 记录），目前没有页面：GUI Collections() 只渲染 Packages/Services。机器键 esp-uuid 的消费点藏在其中不可见（W29 探针发现）。文件系统是用户会真实修改的配置（加挂载、改选项）。

## 范围

### T1 file-systems 集合的字段级建模

file-system 记录是标准 Guix 记录，字段扫描应该已经部分覆盖（设备/uuid/挂载点/类型/选项/标志）。盘点现状：哪些字段已识别、哪些 Opaque。`(uuid (machine-required 'esp-uuid) 'fat)` 的 device 字段应带 W29 的机器键标注。subvol 副属语法 `(file-system (inherit …) (device (file-system-label …)))` 等形状盘点，能解析的解析，不能的保持只读。

### T2 系统页或独立板块的展示

file-systems 集合在系统板块渲染（在标量字段下方）或独立「存储」板块（attach-to section）。逐条 file-system 记录显示：挂载点、设备（解析后的可读形式）、类型、选项。记录内嵌套 shape（list-of-flags '(…)、options 字符串）按字段编辑现有规则。**编辑范围与现有字段编辑一致**，不发明新的写入形状。

### T3 测试 + 真机探针

testdata file-systems 场景；真机验证 esp-uuid 机器键标注在 file-systems 呈现里出现、subvol 条目正确列出。

## 不做

- 添加/删除 file-system 条目的 UI。
- LUKS/mapped-devices 的建模。
- 部署或 mount 动作。

## 验收

同前命令组。分支 ShineBreaker/w30-filesystems，child worktree。
