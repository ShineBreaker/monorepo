# 插件系统设计（2026-12-05 裁决）

## 定位

guix-center 核心只支持 Guix 原生机制。用户自制机制（blue stow、自定义同步脚本、第三方工具包装）经插件接入。插件是**独立可执行程序**，guix-center 经 JSON 协议调用；插件不能用 Go 之外的语言写是假象——任何能读写 stdin/stdout 的语言都行。

## 发现与加载

两级目录，仓库级优先：
1. `<配置仓库>/guix-center/plugins/<id>/`（随配置仓库走的机器定制）
2. `$XDG_DATA_HOME/guix-center/plugins/<id>/`（跨仓库的用户级）

同 id 仓库级遮蔽用户级。每个插件目录必须有 `plugin.scm` 声明；缺声明的目录忽略（不报错，插件可以半成品状态存在）。

## 声明格式（plugin.scm）

```scheme
(guix-center-plugin
 (id 'mutable-stow)                  ; 符号，目录名须一致
 (version 1)                         ; 协议版本，未知版本 fail-closed
 (title (zh-CN "可变配置") (en "Mutable dotfiles"))
 (icon "files")                      ; 内置图标名
 (page (order 60))                   ; 侧栏独立页；无 page 则只提供动作不露面
 (scan (exec "scan"))                ; 相对插件目录的可执行；输出 JSON 到 stdout
 (actions
  (list (action (id 'deploy) (title (zh-CN "部署")) (exec "deploy"))
        (action (id 'retract) (title (zh-CN "撤出")) (exec "retract")))))
```

`exec` 相对插件目录解析；解释型脚本带 shebang 直接可执行，guix-center 不做解释器猜测。

## scan 协议

`scan` 在插件目录下运行，`GUI_CENTER_REPO` 环境变量给配置仓库根。stdout 是单个 JSON 对象：

```json
{
  "sections": [
    {"id": "packages", "title": "包", "kind": "rows",
     "rows": [
       {"id": "emacs", "title": "emacs", "subtitle": "12 个文件",
        "status": "deployed|partial|retracted|unknown",
        "detail": "可选多行详情",
        "actions": [{"action": "retract", "args": {"package": "emacs"}},
                    {"action": "deploy", "args": {"package": "emacs"}}]}
     ]}
  ],
  "notices": [{"level": "warn", "text": "……"}]
}
```

行状态映射开关/徽标：deployed 绿色、partial 黄色、retracted 灰色。`actions` 里引用声明过的 action id，args 原样回传。kind 第一版只有 rows；后续按需要加 key-value/tree，加的时候版本号升。

## action 协议

`<exec>` 在插件目录运行，参数经 stdin 传 JSON：`{"action": "deploy", "args": {...}, "repo": "<根>"}`。stdout/stderr 合并捕获为作业输出流；退出码 0 成功，非 0 失败并展示输出尾部。动作完成后 guix-center 重新调 scan 刷新。**动作是可逆性自负的黑盒**——guix-center 不理解语义，只负责调用、流式展示与状态刷新。

## 安全与失败语义

- 插件来自用户自己的仓库/数据目录，guix-center 不做沙箱——与 shell 脚本同级别信任，文档明示。
- scan 超时 10 秒、输出上限 1 MiB；违规按插件失败处理：页面显示「插件 scan 失败」+ stderr 尾部，不crash 主程序。
- JSON 解析失败、声明缺字段、协议版本未知：同样 fail-closed 显示原因，不静默。
- 动作并发：同一插件的动作串行（插件状态机通常是单的），不同插件并行。

## 第一实例：mutable-stow

`dotfiles/mutable` 的 stow 支持从 internal/dotfiles 核心拆出，做成配置仓库的 `guix-center/plugins/mutable-stow/`。scan/deploy/retract 用 shell 或 Go 单文件实现，逻辑搬自现有 dotfiles.Scan/Stow/Unstow。核心保留的部分：无。

## 配套的核心原生支持（W33，不属于插件）

- `home-dotfiles-service-type` 的服务配置（directories/layout/packages/excluded）进字段编辑体系——immutable 的部署是 Guix Home 的事，guix-center 只编辑声明。
- `fish-configs` 这类 simple-service 已在服务集合体系（W27 的列表配置编辑覆盖 xdg-configuration-files 的形状）。
- 内置 dotfiles 页退役或重做：原生部分在配置编辑体系里呈现后，内置页只剩插件页。
