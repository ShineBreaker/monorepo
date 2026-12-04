# G3 字段归位与包集合收敛 — 配置仓库 + guix-center 模型

## 背景

已完成的实证探针（docs/migration 探针记录）：

1. **表达式形状无关，顺序有语义**：`(list a b)` vs `(append (list a) (list b))` 求值出同样的包对象序列时，derivation 逐字相同；顺序不同则 derivation 不同。所以 S2 收敛是**纯结构变换（第一层验证纪律）**，但变换必须保序——逐字节或逐序保序。
2. `specification->package` 按名解析时替换包（`blue-fix`/`steam-fixed` 继承同名包）永远解析到频道原版。**变量引用是替换包的语义必需**，S2 形状因此修订为：锚点 `(specifications->packages …)` 唯一承载规格字符串；in-repo 的 define-public 包经独立 `(list 变量…)` 锚点进入同一集合，其余符号引用元素视为形状违例。
3. `insertCollectionItem`（internal/config/append.go）目前只认 `list`/`cons*` 锚点，specifications->packages 锚点不可插入——模型侧必须补上，否则收敛后「添加包」全部落到错误的锚点。

## 仓库侧任务（配置仓库 migration/pure-scheme，先决：W23 G2 已合并）

### T1 包集合收敛

- `%home-custom-packages`（packages/home-custom.scm）：`(list blue-fix fprintd-next steam-fixed)` 收敛为
  ```scheme
  (define %home-custom-packages
    (append (specifications->packages '("fprintd-next"))
            (list blue-fix steam-fixed)))
  ```
  fprintd-next 是 bluebox 频道导出、规格可解析；blue-fix/steam-fixed 是替换包变量。保序验证：append 顺序必须与消费点展开的原始顺序一致（探针 2 的纪律）。
- 审计 packages/*.scm 全部集合：规格里有 `@version`、`:output` 形态的条目确认 specifications 语法支持（支持则保留），不支持（带空格等）的列为人工审查清单。**禁止把带 `:output` 的规格拆掉改成别的形状**。
- 审计 lib/system/*.scm 里残留的伪集合：`kernel-arguments` 的 append 形状属于 G5（机器查询层），本阶段不动；`%system-firmware`/`%system-kernel-loadable-modules` 是纯变量列表、形状已合法，不动。

### T2 derivation 验证（第一层）

每完成一个文件的收敛跑：
```sh
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- system build config.scm -d
# 必须输出 /gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
/home 层（若改动波及 home.scm 链路）：
guix time-machine -C source/channel.lock -- home build home.scm -d   # 基线先跑一次记录
```
漂移时按 docs/design/STRUCTURE.md 五点五节的方法二分，先修变换器。

### T3 说明书归位

guix-center/modules/software/module.scm：固件与内核模块集合移出软件板块——审计它们该归系统/内核域的哪个页，按 guix-center/modules/ 现有板块组织移动（不要新建板块，除非现有板块确实没有内核归属）。软件页只留真包集合。

## 模型侧任务（guix-center 仓库 main 分支）

### T4 specifications->packages 锚点可编辑化

`compoundOf`/insertCollectionItem 链路：

- specifications->packages / specifications->manifest 锚点标记 editable，插入目标是其**引号数据列表**（`(specifications->packages '("a" "b"))` 的新条目插进引号列表末尾），条目渲染为 `"spec"` 带引号字符串。
- 多锚点 append 的插入选择规则：包集合优先插 specifications->packages 锚点（规格字符串），不插变量 list 锚点；变量 list 锚点标记为「替换包」语义、界面只读展示。
- validatePackageSpec 收紧：拒绝含空格/控制字符，允许 `name@version` 与 `name:output`。

### T5 包集合变量的呈现

`blue-fix` 这类变量引用条目：界面渲染为「定制包变量」样式（不查在线目录，无移除按钮歧义——移除允许，但详情跳「代码片段」到变量定义处）。itemList 的 Packages 分支需要区分字符串项与符号项的副标题。

### T6 测试

- testdata：复刻收敛后的 append 双锚点集合；插入断言落在规格锚点内、保序。
- 真机回归：`GC_REAL_REPO=… go test -run TestMigrationRepoLoads -v ./internal/app/` 记录包集合 items 数与集合形状。

## 交付

- 配置仓库：T1-T3 的 commit，derivation 验证证据（命令与输出）。
- guix-center 仓库：T4-T6 的 commit（约定式前缀，全绿验收）。
- 报告：漂移次数与原因、人工审查清单、真机回归数字对比。

## 不做

- kernel-arguments 的机器查询层改造（G5）。
- shepherd 标准化（G4）。
- 散文迁移（G4c）。
