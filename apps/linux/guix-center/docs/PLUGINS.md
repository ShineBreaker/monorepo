# 插件编写指南

guix-center 的核心只支持 Guix 原生机制：`operating-system` / `home-environment` 的字段、服务集合、包集合。用户自制机制（stow 部署、同步脚本、第三方工具包装）走插件：插件是**独立可执行程序**，guix-center 按 JSON 协议调用它。任何能读写 stdin/stdout 的语言都能写插件。

插件来自你自己的仓库或数据目录，与 shell 脚本同级别信任：guix-center 不沙箱、不限制它能做什么，只负责发现、调用、展示与刷新。

## 目录与声明

两级目录，仓库级遮蔽用户级同 id：

1. `<配置仓库>/guix-center/plugins/<id>/`（随仓库走的机器定制）
2. `$XDG_DATA_HOME/guix-center/plugins/<id>/`（跨仓库的用户级）

每个插件目录必须有 `plugin.scm`；没有声明的目录被忽略，半成品可以放在那里。最小声明：

```scheme
(guix-center-plugin
 (id 'hello)                       ; 符号，必须与目录名一致
 (version 1)                       ; 协议版本，只有 1 被理解
 (title (zh-CN "你好") (en "Hello"))
 (scan (exec "scan")))
```

带页面的插件再加 `(page (order 60))`；提供动作的插件加：

```scheme
 (actions
  (list (action (id 'deploy) (title (zh-CN "部署")) (exec "deploy"))
        (action (id 'retract) (title (zh-CN "撤出")) (exec "retract"))))
```

`exec` 相对插件目录解析，脚本带 shebang 并 `chmod +x`，guix-center 不做解释器猜测。可选 `(icon "files")`，未知图标名退回 files。

## scan 协议

`scan` 在插件目录里运行，环境变量 `GUI_CENTER_REPO` 是配置仓库根。stdout 是一个 JSON 对象：

```json
{
  "sections": [
    {"id": "packages", "title": "包", "kind": "rows",
     "rows": [
       {"id": "emacs", "title": "emacs", "subtitle": "12 个文件",
        "status": "deployed",
        "detail": "可选的多行详情",
        "actions": [{"action": "retract", "args": {"package": "emacs"}}]}
     ]}
  ],
  "notices": [{"level": "warn", "text": "PATH 中没有 stow"}]
}
```

- `status` 取 `deployed` / `partial` / `retracted` / `unknown`，映射成绿、黄、灰徽标；缺省按 unknown。
- `actions` 只能引用声明过的 action id，`args` 原样回传给动作。
- `kind` 目前只有 `rows`。
- `notices` 的 `level` 取 `info` / `warn` / `error`。

限制：10 秒超时、1 MiB 输出。超时、超限、非零退出、坏 JSON 都是「插件 scan 失败」，页面显示原因与 stderr 尾部，主程序不受影响。

## action 协议

动作在插件目录里运行，参数经 stdin 传 JSON：

```json
{"action": "deploy", "args": {"package": "emacs"}, "repo": "/home/me/guix-configs"}
```

stdout 与 stderr 合并进作业日志，界面在部署作业同一个面板里流式展示；退出码 0 成功，非 0 失败并显示输出尾部。动作跑完 guix-center 重新 scan 刷新页面。同一插件的动作串行，不同插件并行。

## 调试

```sh
cd <仓库>/guix-center/plugins/<id>
GUI_CENTER_REPO=<仓库根> ./scan | python3 -m json.tool
echo '{"action":"deploy","args":{"package":"emacs"}}' | GUI_CENTER_REPO=<仓库根> ./deploy
```

声明写坏、版本不认识、目录名与 id 不一致时，插件仍出现在侧栏但页面显示失败原因，不会静默消失。

## 参考实现：mutable-stow

`guix-center/plugins/mutable-stow/` 是第一个实例：`scan` 读 `dotfiles/mutable` 的 stow 包并汇报链接状态（deployed / partial / retracted），`deploy` / `retract` 调 GNU Stow 部署或撤出。它把 guix-center 核心原来的 stow 扫描搬了出来，规则（`.stow-package` 标记、分组包、折叠、忽略清单、链接判定）写在 `mutable_stow.py` 的包注释里。跑它的测试：`python3 guix-center/plugins/mutable-stow/test.py`（需要 PATH 里有 stow）。
