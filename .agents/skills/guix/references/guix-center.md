# 在 guix-center 里工作

guix-center 是 Guix System 的桌面控制中心：查看与修改配置、从在线目录添加软件包与服务、部署、对比两代、回滚。本文件记录在这个仓库和它的配置模型里工作的约定。术语见项目根 `CONTEXT.md`，完整需求见 `docs/SPEC.md`；下文的相对路径都以 guix-center 项目目录（仓库根下的 `apps/linux/guix-center`）为准。

## 配置仓库的布局

推荐布局（`docs/SPEC.md` §3.1）：

```
<repo>/
  config.scm          入口：按依赖顺序 load 模块，定义 %home 与 %system
  home.scm            可选：独立的 Home 入口
  channels.scm        频道文件；channel.lock 由「锁定频道」生成
  machines.scm        机器档案（可选）
  information.scm     身份与磁盘拓扑（可选）
  modules/            按主题拆分的配置模块
  guix-center/modules/<id>/module.scm   说明书（可选）
  guix-center/plugins/<id>/             仓库级插件
```

整理用户配置时按主题归位到 `modules/`，入口只负责 load 与定义 `%home`、`%system`。不要把所有内容堆进入口文件。

## 工具如何理解配置

无需说明书的默认能力（`docs/SPEC.md` §4）：

- 形状推断：`(define name value)` 的值是列表时视为集合，集合里的项是条目；字段是记录里的字段，开关是布尔。
- 包集合、服务集合、`modify-services` 的呈现各有固定模型（`docs/DECISIONS.md` A-18、A-21）。
- 说明书（`guix-center/modules/<id>/module.scm`）是可选的扩展：给板块命名、排序、分组、附加说明与字段提示。它不改变配置文件的语义。

## 写入模型

全部用户级修改拆成四个原子操作：加条目、删条目、改字段、改开关。写入遵循这些不可协商的规则：

- 只做最小字节替换：用 `internal/sexp` 给出的区间插入、删除、替换，绝不把解析结果重新序列化回文件。
- fail-closed：块内容与声明的形状不符时返回 `errs.ErrUnsupportedShape`，引导用户到源码编辑。
- 原子写：同目录临时文件加 `rename`；写前复核加载时的 sha256，不一致返回 `errs.ErrChangedExternally`。
- 只写配置仓库内被说明书或形状推断识别出的文件。
- 添加服务集合条目时，同时在该集合所在文件头部补上目录给出的 `use-modules` 导入（去重，保持现有排序风格）。包不需要导入。

编辑即写入，没有内存暂存层。写入后把受管文件快照进 `refs/guix-center/history`；快照失败降级为事件，不阻断已完成的写入。恢复时逐字节写回快照内容。细节见 `docs/DECISIONS.md` A-19。

## 不自动做的事

- 不自动应用、不自动提交、不自动 GC。这些动作只由用户点击触发。
- 不清理被注释的开关行。
- 在线目录只读；从目录添加的内容先进入配置，由人决定是否部署。

## 权限边界

需要 root 的命令只经助手（`cmd/guix-center-helper`）：

- 主路径 polkit（`pkexec`），兜底是应用内密码框加 `sudo`。两条路径走同一个助手、同一份白名单。
- 白名单在 `internal/priv/whitelist.go`，接受 `guix ... system reconfigure|build|init|roll-back|switch-generation|delete-generations`、`guix gc`、`guix locate --update`、`herd -s /var/run/shepherd/socket status|start|stop|restart`、`nft list ...`。
- 不接受执行代码的选项（`-e`、`--expression`、`--file`、`-l`、`-m` 等）。
- `guix home` 不在白名单：Home 步骤走非特权运行器。

写代码时不要把新命令塞进普通执行路径，先评估是否属于白名单；需要扩白名单时改 `whitelist.go` 并补测试。

## 频道与部署

- 频道：`channels.scm` 可手编，`channel.lock` 由锁定动作生成。索引重建对齐 `channel.lock`，更新后自动锁定（`docs/DECISIONS.md` A-26、A-27）。
- 部署：在仓库中求值原始入口（A-24）。部署页给出当前状态、应用确认、历史与频道。
- 回滚：历史按代保留，对比任意两代，恢复逐字节写回。
- 作业：构建、部署、索引、GC 都在作业面板里流式输出、可取消、日志落盘。

## 运行时路径

配置里不写词法位置依赖。仓库根通过 `%repo-root` 取：

```scheme
(define (%repo-root)
  (or (getenv "GUIX_CONFIG_ROOT")
      (dirname (dirname (current-filename)))))
```

`local-file`、`include` 一类相对路径在部署时动态拼接。部署管线在跑 guix 前导出 `GUIX_CONFIG_ROOT=<仓库根>`；它是唯一允许穿过特权边界的额外环境变量。`include` 是宏展开期语法，需要运行期求值时改用 `primitive-load`。完整对照见 `docs/RUNTIME-PATHS.md`。

## 插件

核心只支持 Guix 原生机制。用户自制机制（stow 部署、同步脚本、第三方工具包装）走插件：

- 插件是独立可执行目录，协议是 JSON，不是 Go。声明文件 `plugin.scm`，`scan` 输出渲染成页面，动作作为作业运行。
- 插件与 shell 脚本同级别信任，guix-center 不沙箱。
- 编写指南在仓库根的 `.agents/skills/guix-center-plugins/SKILL.md`，协议契约在 `docs/PLUGINS.md`。

## 在本仓库改代码

- 先读 `AGENTS.md` 的硬约束与仓库地图，再读对应包的 `api.go`。
- 并行开发期间只有协调者改 `api.go`。签名不够用时在回报里提出，不私自改。
- 同类机制只留一处实现。动手前先找现成实现，有就复用或扩展。
- 多行文本展示与编辑只经 `internal/gui/textview.go` 的构造器。
- 提交前 `go build ./... && go vet ./... && go test ./...`，`gofmt -l .` 必须为空。
- 计划、进度与任务拆解不写进仓库；未完成事项写不入库的 `PLAN.md`。文档只写当下事实。

## 常见误区

- 把 `~/.config` 里的文件当源文件改。它是 store 副本或仓库源的软链。
- 以为在 guix-center 里点「添加」就会部署。添加只改配置文件，部署要人确认。
- 以为 `herd restart` 会重新求值服务定义。它只作用于当前连接的 daemon，旧 daemon 仍持有旧定义。
- 在未锁定频道的情况下探测记录类型，得到的字段集可能与部署时不同。
