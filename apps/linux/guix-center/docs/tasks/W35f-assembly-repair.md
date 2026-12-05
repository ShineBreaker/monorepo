# W35f 装配隐藏与重命名的验收修复 — internal/config + app + gui

## 背景

读 /home/brokenshine/Projects/agents/workspace/w35-acceptance-review.md 全文——复核报告逐项有证据，本卡按它的不通过项组织。W35 已合并入 main，本任务在 main 之上修。

## 修复项（按复核报告编号）

### F1 六条服务消失（复核 §2，最高优先）

现象：backlight、extend-kernel-module-loader、modprobe-configs、waydroid-gbinder、waydroid-service-type、zswap-zstd 六条服务在隐藏装配后从所有页面消失。根因：`%system-udev-services` 等 define 混有非 service 形态元素（udev-rules-service/extra-special-file），未被推断为集合，装配隐藏后条目失去唯一展示位。

修法按复核建议的最小路：装配隐藏的成立条件是**每个同 kind 引用都能在模型里找到承载集合**；找不到的装配保持可见（其成员维持 Inline）。实现 `assemblyFullyCovered` 判定，测试覆盖：全覆盖→隐藏、部分覆盖→可见、以及真机的 6 条服务回归（services 条目数恢复 80 或给出新的正确基线并说明）。

同时排查：`udev-rules-service`/`extra-special-file` 这类元素是否应该让 define 成为「混合集合」（service 元素入条目、其余元素只读展示）——如果工作量可控（<100 行模型改动）就做，这才是正解；否则在报告里记录为后续任务。

### F2 落点选择框排除装配（复核 §2b）

SuggestLanding 不得把 IsAssembly 集合列为候选。测试覆盖 home.scm#%home/packages 不再是 option。

### F3 RenameDefine 三处修复（复核 §3）

1. **坏文件不阻断**：parse 失败的文件记 Issue/Change 注释并跳过，整体继续；测试用含坏文件的 testdata。
2. **说明书引用改写**：`guix-center/modules/*/module.scm` 的 `(define 'sym)` 是引用点，必须同步改写；真机 %system-firmware 重命名后 reload 无 dangling issue。注意 quote 前缀在普通数据里不该改（复核 §3 存疑 3 的 `'(%a-services)` 正确不改），说明书的改写要用「文件在 modules 目录 + 形状是 (define quote sym)」的专门 pass，不是放开 quote 全局改写。
3. **quasiquote 与 gexp 不误改**：quasiquote 数据内部、 gexp 内非 `#$`/`#$(...)` 的裸符号都是数据或构建期绑定，不是引用；`#$` unquote 里的才是宿主机引用。实现正确的遍历纪律并加复核报告里的夹具案例为回归测试。
4. **app 层同文件暂存冲突**：参照 MoveServices 的处理（整文件重写立即写入并丢弃被触碰文件的暂存改动，或在报告中给出替代设计）。

### F4 跳转目标在视野内（复核 §4）

`%system-kernel-arguments` 不在内核页集合清单里。内核页应包含：说明书 attach 的集合 + 声明文件里未被其它板块认领的集合。修正后验证：kernel-arguments 跳转落页且目标集合在页面列表中。

### F5 回归测试补强

- firmware 含本仓库 package 记录条目（steam-fixed）的 IsAssembly=false 案例入库（复核 §1 指出已提交测试缺这个任务卡点名案例）。
- 列 0 纪律校验：非列 0 的顶层 define 不重命名或报告说明。

## 验收

同前命令组 + 复核报告每项不通过对应的真机探针复测通过。分支 ShineBreaker/w35f-assembly-repair，child worktree。注意 W36（主题）在并行改 internal/gui，你的改动主要在 config/app，config.go 的跳转部分若冲突以 main 为准手动合并。

## 不做

- W36 的主题工作。
- 说明书 attach 类型的完整继承体系（复核提到的 AttachTo 未使用，只做 F4 需要的最小接线）。
