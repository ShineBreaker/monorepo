# W35 装配集合隐藏、跳转修复与 define 重命名 — internal/config + gui

## 用户裁决（2026-12-05）

1. 纯装配集合（内容是符号引用的 append 清单，如 `%system-services`）**完全隐藏**：不出现在任何列表、页面、搜索结果。用户心智里没有「合集」概念，只有领域页里的条目本身。
2. define 重命名必须支持全仓库引用自动同步（含跨文件、含 config.scm/home.scm 装配层）。
3. 集合引用字段的跳转按钮目前有 bug 没反应，必须修。

## 范围

### T1 跳转 bug 修复（先复现）

现象：网络页 kernel-arguments 等集合引用字段的「打开所在板块」按钮点击无反应。
排查方向：vm.go 的 collectionRef jump 动作接线——目标路由是 `/section/<文件推导的板块>` 还是 `/config/<域>`？迁移后的文件在 lib/system/kernel.scm，板块路由解析可能落空。修复后验证：点击跳到内核页且目标集合在视野内（有 anchor/高亮更好，没有至少页面正确）。

### T2 纯装配集合完全隐藏

- config 层：`Collection.IsAssembly`——条目中符号引用占比 100%（无字面服务/字符串/记录）且形状为 append/list 装配。注意区分：`%system-firmware` 的条目是符号引用但它们是**值**（固件包变量），不是装配！判定关键：符号引用解析后的目标是不是**另一个集合 define**。是 → 装配；解析不到或是包变量 → 不是装配。这个区分是全任务最容易错的地方，test 必须覆盖 firmware（不隐藏）vs system-services（隐藏）两个案例。
- GUI 层：IsAssembly 的集合从所有列表剔除（服务总览、领域页、软件页、系统页）。它们的条目仍在环境里生效，但条目本身在哪个集合就在哪个集合的页面出现——装配层纯粹是布线。
- 搜索、统计（collections 计数）同步排除，但报告里给出排除前后的数字对比。

### T3 define 重命名与全仓引用同步

- `config.RenameDefine(file, oldName, newName string) ([]Change, error)`：
  - 重写 define 行（列 0 纪律）；
  - 扫描全仓库 .scm（含 config.scm/home.scm 装配层、其它 define 的引用、操作环境表达式）按符号重写所有引用点；
  - 注释里的提及不改（ prose 是给人看的，名字改动后人会更新；但报告里列出注释命中数提醒）；
  - round-trip：重写后重载模型，按新名能查到集合、旧名查不到、引用解析无 dangling。
- testdata：跨文件引用、装配层引用、同名局部遮蔽（let 绑定同名符号不得改——这是坑，简单做法：只改列 0 define 与引用位置出现在「已解析为该 define」的位置；用现有符号解析机制而不是正则全文替换）。
- UI：本任务只做 config/app 层 API 与测试；GUI 入口后续按需。报告里说明 API 形状。

### T4 验证

- 真机探针：隐藏前后 collections 数、各页条目数；`%system-services`/`%home-services` 等装配集合不再出现；`%system-firmware`/`%system-kernel-arguments`（引用机器键）仍在。
- 跳转：kernel-arguments 跳转后到内核页。
- 全量测试 + race + gofmt + mygo vet。

## 验收

同前命令组。分支 ShineBreaker/w35-assembly-hiding，child worktree。

## 不做

- define 自动命名约定 enforcement（路径推导名字）——本次只隐藏与重命名机制。
- 装配集合的「查看布线」只读视图（用户裁决完全隐藏）。
