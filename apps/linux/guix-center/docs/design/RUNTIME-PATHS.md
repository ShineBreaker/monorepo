# 运行时路径决议（用户裁决 2026-12-04）

## 裁决

迁移时消除配置中的词法位置依赖：所有 `local-file`、`include`、脚本自反查的相对路径改为**部署时获取当前仓库路径后动态拼接**。仓库因此可移动，bundle 内联不再造成路径错位。

## 机制设计

### 1. 配置侧：`%repo-root` 单一真源

`modules/machines.scm`（或独立的 `modules/repo.scm`）提供一个访问器：

```scheme
;; 仓库根：优先取部署时注入的环境变量，回退到词法位置推导。
(define (%repo-root)
  (or (getenv "GUIX_CONFIG_ROOT")
      (dirname (dirname (current-filename)))))  ; 文件在 modules/ 下时
```

所有需要引用仓库内文件的地方改为：

```scheme
(local-file (string-append (%repo-root) "/dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services"))
(primitive-load (string-append (%repo-root) "/source/channel.lock"))
```

要点：

- `current-filename` 在**未内联**的模块文件里解析正确（每个文件知道自己的词法位置）；`GUIX_CONFIG_ROOT` 环境变量是内联/移动场景的覆盖通道。
- 部署管线在跑 guix 前 `export GUIX_CONFIG_ROOT=<仓库根>`，于是即使配置被 bundle 内联或拷贝到别处，路径仍然正确。这是「先获取当前路径再动态拼接」的落点。
- 脚本侧（hotspot、secrets 等已经有 `canonicalize-path` 反查逻辑）不变，它们本来就动态解析。

### 2. 管线侧：注入环境变量

`internal/deploy` 的 Runner 在执行任何 guix 命令前设置 `GUIX_CONFIG_ROOT=plan.Dir`。同时 `plan.Entry` 可以安全地用 bundle（因为路径已不再依赖词法位置），也可以继续用原入口——两者语义一致后这就是自由选择了。建议仍用原入口，少一层变换少一层风险。

### 3. 迁移时的改写清单

W16 执行时对每一处做判断：

| 构造 | 现状 | 改写 |
|---|---|---|
| `(include "./channel.lock")` | information.scm，词法相对 | `(primitive-load (string-append (%repo-root) "/source/channel.lock"))`——注意 include 是宏展开期语法，参数必须是字面字符串，不能动态拼接（W16 实测）；primitive-load 在运行期求值，对 channel.lock 这种纯数据文件语义等价 |
| `(local-file "../dotfiles/...")` | 服务定义多处 | `(local-file (string-append (%repo-root) "/dotfiles/..."))` |
| `(local-file "./nftables.conf")` 等 | tangle 产物引用 | 同上，指向 tmp/ 或迁移后的新位置 |
| 动态 load unless 分支 | information.scm:15 | 迁移后机器档案固定就位，分支可删除（execution-log 记录） |

### 4. derivation 一致性的影响

`local-file` 进 store 按**内容+基名**哈希，与绝对路径无关，所以改写后 derivation 不变——只要解析到同一文件。验证回路（W16 已有）会逐阶段确认。

`primitive-load` 求值同一文件得到同一绑定集合，与路径无关，derivation 同样不变。

唯一的行为差异：`GUIX_CONFIG_ROOT` 未设置且文件被移动时，回退路径推导可能出错。这是可接受的失败模式（报错而不是静默错值），因为部署管线总会设置它。

## 待办

- [ ] W16 执行时落地改写（已在本文件记录机制）
- [ ] deploy 管线注入 `GUIX_CONFIG_ROOT`（app/deploy 层，小改动）
- [ ] plan.md §5 风险清单同步此裁决
