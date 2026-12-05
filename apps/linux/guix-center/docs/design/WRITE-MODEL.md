# 写入代数：define 原子化模型（2026-12-05 用户裁决）

## 核心命题

配置文件的全部用户级修改拆解为**四个原子操作**：

```
1. 加条目    add-item(define, item)      往集合 define 里加一项
2. 删条目    remove-item(define, item)   从集合 define 里删一项
3. 新增 define  add-define(file, name, shape)   新建一个集合（程序自动布线进装配层）
4. 删除 define  remove-define(file, name)       删除集合（程序自动从装配层拆线）
```

用户的每一次点击（加包、删服务、分类移动、建集合）最终都编译为这四个原语的组合。MoveServices 已经是 1+2 的组合；W35 的 RenameDefine 是第零类维护操作（不改语义）。

## 骨架的所有权

- **装配层（config.scm / home.scm / services 表达式）= 程序的 noweb 骨架**：org 时代的 `<<noweb-ref>>` 就是今天的符号引用。区别：org 时代人手工维护引用关系，现在程序维护。用户永远不需要看到它（W35 的隐藏裁决是这一半）。
- **集合 define = 用户意图的容器**：每个 define 承载一组同类条目（一个网络服务集合、一份固件清单、一台机器的事实表）。define 的名字、文件位置、装配布线**程序自动推导与维护**：文件路径决定归属域，域 + 用途推导名字（`lib/system/networking.scm` 里新建服务集合自动叫 `%system-networking-…`），布线自动追加到对应层的 append 清单。
- **新增 define 的自动布线**：程序知道每个域文件的集合该布进哪一层装配（lib/system/*.scm → %system-services，lib/home/*.scm → %home-services）。这是程序维护骨架的直接含义。
- **删除 define 的自动拆线**：从装配层移除引用后再删 define 本体；装配清单空了的 define 自身不递归删（它可能还有别的用途引用——程序检查引用数，有 dangling 引用时 fail-closed 报告）。

## 四类之外的写入

这四个原语覆盖**集合成员**级别的全部修改。字段级修改（服务配置的端口号、机器档案的事实、sysctl 键值）是**定义内部**的编辑，沿用现有的字节级字段写入体系，不走四原语。边界：四原语管「什么东西在配置里」，字段写入管「这些东西的参数是什么」。

## 判定后果

- 在线目录加包 → add-item(包集合)；没有合适的包集合 → add-define + add-item + 自动布线，用户无感。
- 分类移动（W32 的 MoveServices）→ remove-item + add-item，目标集合不存在时前置 add-define。已实现，本模型追认为正例。
- 删除 define 里最后一项 → define 还在但空了：不自动删 define（空集合是合法的占位）；用户显式「删除这个集合」才走 remove-define。
- 程序拒绝的形态：任何跨越 define 边界的「自由编辑」。snippet 编辑权限定在单个 define 体内（现在的 ReplaceSnippet 已是此约束），超界即 fail-closed。

## 与 SPEC 的关系

这是 SPEC §4 写入语义的公理化。原「最小字节替换」纪律不变——四原语是实现层，字节纪律是执行层。
