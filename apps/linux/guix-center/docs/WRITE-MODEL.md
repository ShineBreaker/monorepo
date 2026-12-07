<!-- SPDX-License-Identifier: MIT -->

# 写入模型：define 原子化

多行 Scheme 字段与片段编辑器按每一行原有的换行符读回草稿。CRLF 与 LF 混用的源码也可逐字节回读。

## 核心命题

配置文件的全部用户级修改拆解为四个原子操作：

```
1. 加条目      add-item(define, item)             往集合 define 里加一项
2. 删条目      remove-item(define, item)          从集合 define 里删一项
3. 新增 define add-define(file, name, shape)      新建一个集合（程序自动布线进装配层）
4. 删除 define remove-define(file, name)          删除集合（程序自动从装配层拆线）
```

用户每一次点击（加包、删服务、分类移动、建集合）最终都编译为这四个原语的组合。`MoveServices` 是 1 加 2 的组合；`RenameDefine` 是维护操作，不改语义。

## 骨架的所有权

- **装配层（`config.scm` / `home.scm` / services 表达式）是程序的骨架**：用户永远不需要看到它。
- **集合 define 是用户意图的容器**：每个 define 承载一组同类条目（一个网络服务集合、一份固件清单、一台机器的事实表）。define 的名字、文件位置与装配布线由程序推导与维护：文件路径决定归属域，域加用途推导名字（`lib/system/networking.scm` 里新建服务集合自动叫 `%system-networking-…`），布线自动追加到对应层的 append 清单。
- **新增 define 自动布线**：程序知道每个域文件的集合该布进哪一层装配（`lib/system/*.scm` → `%system-services`，`lib/home/*.scm` → `%home-services`）。
- **删除 define 自动拆线**：先从装配层移除引用，再删 define 本体；装配清单空了的 define 不递归删除（它可能还有别的引用），程序检查引用数，有 dangling 引用时 fail-closed 报告。

## 四类之外的写入

四原语覆盖集合成员级别的全部修改。字段级修改（服务配置的端口号、机器档案的事实、sysctl 键值）是 define 内部的编辑，沿用字节级字段写入体系，不走四原语。边界：四原语管「什么东西在配置里」，字段写入管「这些东西的参数是什么」。

## 判定后果

- 在线目录加包 → `add-item`(包集合)；没有合适的包集合 → `add-define` 加 `add-item` 加自动布线，用户无感。
- 分类移动（`MoveServices`）→ `remove-item` 加 `add-item`，目标集合不存在时前置 `add-define`。
- 删除 define 里最后一项 → define 还在但空了，不自动删 define（空集合是合法的占位）；用户显式「删除这个集合」才走 `remove-define`。
- 程序拒绝的形态：任何跨越 define 边界的自由编辑。集合片段连同紧邻的独立文档注释读写一个具名变量定义（`define`、`define-public` 或 `define*`，恰有一个值表达式），空行和上一个表达式的行尾注释划开边界（`ReplaceSnippet` 已是此约束），超界即 fail-closed。

## 与 SPEC 的关系

这是 SPEC §4 写入语义的公理化。最小字节替换的纪律不变：四原语是实现层，字节纪律是执行层。
