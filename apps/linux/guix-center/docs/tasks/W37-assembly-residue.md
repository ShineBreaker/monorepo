# W37 装配残余视图：逐条目覆盖粒度 — internal/config + gui

## 背景

W35f 的 AssemblyCovered 是二值粒度：装配全覆盖才隐藏，未全覆盖则整体可见且 define 级集合副本全部隐藏。真机后果：dnsmasq/static-networking 在 networking.scm 有自己完好的 define 级集合（标题正确派生），却因为装配里混着 6 个无集合可归的条目（backlight 等），被株连进环境聚合卡「系统服务集合」——正是用户裁决要消灭的无脸呈现。

## 目标语义

逐条目覆盖：
1. 装配引用链里**有 define 级集合的条目**：在自己的集合页出现（无论装配整体是否可见），装配视图里不再显示。
2. **没有 define 级集合的条目**（混合形态 define 或字面内联条目）：留在装配残余视图。残余视图的标题应该从「系统服务集合」改成语义准确的「未归类的服务」或「环境直挂的服务」（本地化），并在卡片 doc 位说明「这些条目没有自己的集合 define」。
3. 全覆盖时装配完全消失（现状保持）。

## 实现要求

- config 层：装配集合的 Services 增加平行标注（如 `ServiceCovered []bool` 或在 ServiceEntry 结构上加字段），标记每个条目的字节来源 define 是否已是同 kind 集合。装配链接扫描已有此信息（AssemblyCovered 就是它的聚合），把它下沉到逐条目。
- InlineAssembly 的赋值条件放宽：不再要求装配整体隐藏，只要条目自己的 define 是集合就在自己的集合页显示（home.scm 环境同理）。
- GUI 层：装配集合渲染时过滤掉 covered 条目；残余视图按上述标题与说明呈现；条目数为零时（全覆盖）不渲染。
- 去重不变式：任何条目在全域页+服务总览里**恰好出现一次**。真机探针验证：dnsmasq 在 dnsmasq 卡里出现、不在装配残余里；backlight 在装配残余里出现；总数仍 80。

## 验证

真机探针 + 服务总览/网络页截图核对。命令组同前。分支 ShineBreaker/w37-assembly-residue，child worktree，main 已含 W36 按钮修复与标题派生，先同步。

## 不做

- 混合形态 define 的集合化建模（udev-rules-service 等成为只读条目）——那是下一层正解，做完后装配残余自然清零；本任务先把呈现语义修对。
