<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 运行时路径：仓库可移动

## 规则

配置里不写词法位置依赖：所有 `local-file`、`include`、脚本自反查的相对路径，都在部署时获得当前仓库路径后动态拼接。仓库因此可移动，打包内联也不再造成路径错位。

## 机制

### 配置侧：`%repo-root` 单一真源

`modules/machines.scm`（或独立的 `modules/repo.scm`）提供访问器：

```scheme
;; 仓库根：优先取部署时注入的环境变量，回退到词法位置推导。
(define (%repo-root)
  (or (getenv "GUIX_CONFIG_ROOT")
      (dirname (dirname (current-filename)))))  ; 文件在 modules/ 下时
```

引用仓库内文件的地方写成：

```scheme
(local-file (string-append (%repo-root) "/dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services"))
(primitive-load (string-append (%repo-root) "/source/channel.lock"))
```

要点：

- `current-filename` 在未内联的模块文件里解析正确（每个文件知道自己的词法位置）；`GUIX_CONFIG_ROOT` 是内联与移动场景的覆盖通道。
- 部署管线在跑 guix 前导出 `GUIX_CONFIG_ROOT=<仓库根>`，配置被 bundle 内联或拷贝到别处时路径仍然正确。
- 脚本侧（`hotspot`、`secrets` 等已有 `canonicalize-path` 反查逻辑）不变，它们本来就动态解析。

### 管线侧：注入环境变量

`internal/deploy` 的 Runner 在执行任何 guix 命令前设置 `GUIX_CONFIG_ROOT=plan.Dir`（`internal/app/deploy.go`）。它是白名单里唯一允许穿过特权边界的环境变量（`internal/priv/whitelist.go`）。

### 改写对照

| 构造 | 改写 |
| --- | --- |
| `(include "./channel.lock")` | `(primitive-load (string-append (%repo-root) "/source/channel.lock"))`。include 是宏展开期语法，参数必须是字面字符串；primitive-load 在运行期求值，对纯数据文件语义等价 |
| `(local-file "../dotfiles/…")` | `(local-file (string-append (%repo-root) "/dotfiles/…"))` |
| `(local-file "./nftables.conf")` | 同上，指向迁移后的实际位置 |
| 依赖 `current-filename` 的守卫 `load` 分支 | 机器档案固定就位后分支可删除 |

### derivation 一致性

`local-file` 进 store 按内容加基名哈希，与绝对路径无关，所以改写后 derivation 不变，只要解析到同一文件。`primitive-load` 求值同一文件得到同一绑定集合，与路径无关，derivation 同样不变。

唯一的行为差异：`GUIX_CONFIG_ROOT` 未设置且文件被移动时，回退路径推导可能出错。这是可接受的失败模式（报错而不是静默错值），部署管线总会设置它。
