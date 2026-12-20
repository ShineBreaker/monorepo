<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 插件（PLUGINS）

guix-center 的核心只支持 Guix 原生机制：`operating-system` / `home-environment` 的字段、服务集合、包集合。用户自制机制（stow 部署、同步脚本、第三方工具包装）走插件：插件是独立可执行程序，guix-center 按 JSON 协议调用它。任何能读写 stdin/stdout 的语言都能写插件。

插件来自用户自己的仓库或数据目录，与 shell 脚本同级别信任：guix-center 不沙箱、不限制它能做什么，只负责发现、调用、展示与刷新。编写指南在 monorepo 仓库根的 `.agents/skills/guix-center-plugins/SKILL.md`，本文记协议契约与设计取舍。

## 发现与遮蔽

两级目录，仓库级遮蔽用户级同 id：

1. `<配置仓库>/guix-center/plugins/<id>/`（随仓库走的机器定制）
2. `$XDG_DATA_HOME/guix-center/plugins/<id>/`（跨仓库的用户级，未设置时是 `~/.local/share`）

目录必须有 `plugin.scm`；没有声明的目录被忽略，半成品可以停在那里。声明读不懂（S 表达式坏、协议版本未知、缺必填字段）时插件仍出现在界面上，页面显示原因，而不是静默消失。目录名与声明 `id` 不一致同样报错。

## 声明

最小声明：

```scheme
(guix-center-plugin
 (id 'hello)                       ; 符号，必须与目录名一致
 (version 1)                       ; 协议版本，只有 1 被理解
 (title (zh-CN "你好") (en "Hello"))
 (scan (exec "scan")))
```

带页面的插件加 `(page (order 60))`；提供动作的插件加 `(actions (list (action (id 'deploy) (title (zh-CN "部署")) (exec "deploy")) …))`。`exec` 相对插件目录解析，脚本带 shebang 且可执行，guix-center 不猜解释器。可选 `(icon "files")`，未知图标名退回 files。

## 协议

`scan` 在插件目录运行，`GUI_CENTER_REPO` 是配置仓库根，进程继承 guix-center 的环境并叠加设置页的网络代理；stdout 是一个 JSON 对象，含 `sections`（每组 `id`、`title`、`kind`、`rows`）与 `notices`（`level`、`text`）。行有 `id`、`title`、`subtitle`、`status`、`detail`、`actions`。`status` 取 `deployed` / `partial` / `retracted` / `unknown`，映射成绿、黄、灰徽标，缺省按 unknown；`actions` 只能引用声明过的 action id，`args` 原样回传；`kind` 目前只有 `rows`；`notices` 的 `level` 取 `info` / `warn` / `error`。

限制：10 秒超时、1 MiB 输出。超时、超限、非零退出、坏 JSON 都是「插件 scan 失败」，页面显示原因与 stderr 尾部，主程序不受影响。

动作在插件目录运行，进程环境与 scan 相同，参数经 stdin 传 JSON（`{"action": …, "args": …, "repo": …}`）。stdout 与 stderr 合并进作业日志，界面在部署作业同一个面板里流式展示；退出码 0 成功，非 0 失败并显示输出尾部。动作跑完重新 scan 刷新页面。同一插件的动作串行，不同插件并行。动作是可逆性自负的黑盒：guix-center 不理解语义，只负责调用、流式展示与状态刷新。

## 设计取舍

- **插件而不是内置机制**：核心只吃 Guix 原生机制，自制机制的语义属于用户，内置一份就多一份要跟着用户改动维护的代码。
- **JSON 而不是绑定库**：插件不得依赖 guix-center 的 Go 代码或版本；协议是唯一的契约，任何语言都能实现。
- **仓库级优先于用户级**：同一 id 的仓库插件是这台机器的定制，应当胜过用户级通用版本。
- **失败可见而不是消失**：声明坏、scan 失败的插件留在侧栏并显示原因，避免「我明明装了插件却什么都没有」。
- **不沙箱**：插件与 shell 脚本同级，假装隔离只会给出错误的安全感；信任边界写在文档里，由用户选择装什么。

## 参考实现

配置仓库的 `guix-center/plugins/mutable-stow/` 是第一个实例：`scan` 读 `dotfiles/mutable` 的 stow 包并汇报链接状态，`deploy` / `retract` 调 GNU Stow。规则（`.stow-package` 标记、分组包、折叠、忽略清单、链接判定）写在 `mutable_stow.py` 的包注释里。测试：`python3 test.py`（需要 PATH 里有 stow）。

## 配套的核心能力

- `home-dotfiles-service-type` 的服务配置（directories、layout、packages、excluded）在服务字段体系里编辑：immutable 的部署是 Guix Home 的事，guix-center 只编辑声明。
- 内置 dotfiles 页已退役：immutable 部分进服务页，mutable 部分是 `mutable-stow` 插件页。
