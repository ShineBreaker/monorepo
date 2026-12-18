---
name: guix
description: "Guix System / Guix Home 的配置维护、排障、打包与从零搭建，并说明在 guix-center 里如何读写配置仓库。触发：改 Guix 配置不生效 / shepherd 服务不响应 / 图形应用缺环境变量 / dotfile 部署异常 / reconfigure 或 substitute 卡住 / profile PATH 漂移 / 写 Guix 包定义 / GTK-Python 适配 / 频道锁与回滚 / 从零配置 Guix 或 Home / 在 guix-center 仓库里改配置模型与写入逻辑，任一出现即调用。"
---

# Guix 配置维护、排障与打包

本文件只是地图：分诊、不可跳过的规则、按需加载哪份参考。模板、字段表、完整流程和错误记录都在 `references/` 与 `examples/` 里，需要时再读。

先分类，再取证，最后才改。改配置前确认它属于哪套部署；命令卡死时查控制面，不要用重启系统掩盖配置问题，也不要用改配置解决死锁。

## 硬规则

1. **改源，不改部署位。** `~/.config/<app>/<file>` 永远是指向 store 副本或仓库源的软链。直接改它，要么被下次重建覆盖，要么把无意改动写进 git。用 `readlink` 与 `md5sum` 验证部署是否吃到改动。
2. **不擅自应用、提交或 GC。** `guix system reconfigure` 需要 sudo，由人执行。agent 只做无特权步骤：构建、`--dry-run`、`guix home reconfigure`、`herd status`、镜像构建。
3. **特权命令在 guix-center 里只经助手白名单。** 白名单在 `internal/priv/whitelist.go`，不在其中的命令直接拒绝，不尝试绕过。
4. **探测记录类型与字段名时锁定频道。** 用 `guix time-machine -C <lock> -- repl`，不要拿 `guix pull` 留下的缓存当依据。
5. **lint 只是括号冒烟测试。** 它抓不到本地错位的括号、旧字段名、错模块路径；语义问题用 repl 探测。
6. **先取证再回滚。** 卡死时先 `time herd status root`、看日志、看 daemon 环境，区分 shepherd 死锁与 substitute 代理假象。死锁的恢复是重启系统，不是反复重建。
7. **服务环境在 start 时求值。** 把 `(environ)` 的求值结果直接传给构造函数，会把登录期的 `DISPLAY` / `WAYLAND_DISPLAY` 固化成快照，`herd set-environment` 也回填不了。
8. **daemon 配置用绝对 store 路径。** daemon 不继承登录 shell，`$HOME` 在它启动时未必是用户家目录。
9. **不连续重试卡死的重建。** 每次重试都在加深现场，先取证。
10. **在 guix-center 仓库里改代码时，配置编辑只做最小字节替换。** fail-closed，原子写并复核 sha256，绝不把解析结果整体重新序列化。

## 分诊与加载

| 现象或主题 | 加载 | 何时 |
|---|---|---|
| 改了 dotfile、包列表或服务定义，行为没变 | `references/config-maintenance.md` §1、§5 | 先判断文件属于哪套部署 |
| `herd status` / `restart` 不响应，缓存旧 PID，环境不更新 | `references/config-maintenance.md` §2 | 查服务定义、`/proc`、shepherd 日志 |
| 双击启动的 GUI 应用缺输入法、代理、字体或 Wayland 变量 | `references/config-maintenance.md` §3–§4 | 查变量由哪一层注入 |
| portal 截图、文件选择器、通知静默失败 | `references/config-maintenance.md` §4 | 查 `XDG_SESSION_TYPE`、`portals.conf`、后端包 |
| Electron 应用在 Wayland 下输入法失效 | `references/electron-wayland-ime.md` | 需要完整诊断与 flag、版本对照 |
| daemon 读配置时路径展开错 | `references/gpg-agent-pinentry.md` | 配置里出现 `$HOME` 或相对路径 |
| 家目录点目录要迁到 XDG 目录 | `references/xdg-migration.md` | 需要迁移流程与回退 |
| `guix system reconfigure` 长时间无进展，`herd` 挂起 | `references/system-debugging.md` | 先区分死锁与代理假象 |
| 重建后命令 `not found`，PATH 指向旧 profile | `references/system-debugging.md` | profile 漂移 |
| 写 `guix build -f` 的内嵌包定义，或做 GTK、Python、meson 适配 | `references/package-authoring.md` | 先核实包名与模块归属 |
| wrap 后 typelib 或 PYTHONPATH 仍缺 | `references/gtk-python-wrap-recipe.md` | 标签冲突、环境被继承掩盖 |
| 从零配置 Guix System：频道、引导、文件系统、用户、桌面、GPU、网络、音频、LUKS | `references/system-foundation.md` | 新装机或大改系统配置 |
| Guix Home、home 频道、home-shepherd | `references/home-setup.md` | 配置用户环境 |
| 安装软件，配置桌面服务、音频、打印机 | `references/software-and-services.md` | 判断系统级还是用户级 |
| 构建 Live 或安装 ISO | `references/iso-build.md` | 只构建，不改运行中的系统 |
| FHS 容器、age 加密 secrets、仓库布局 | `references/advanced.md` | 跑 Electron/AppImage，或管理密钥 |
| 任何非平凡任务开工前 | `references/foot-guns.md` | 扫一遍已验证的坑 |
| 需要命令速查或上游手册地址 | `references/quick-ref.md` | 记不清命令与文档位置时 |
| 在配置仓库里工作：dotfile 两轨部署 | `references/dotfiles-dual-track.md` | 改 dotfiles 或验证部署 |
| 在配置仓库里工作：仓库习惯 | `references/repo-workflow.md` | 生成、检查、应用、验证的循环 |
| 在配置仓库里工作：任务运行器模式 | `references/task-runner.md` | 仓库有 `blue` 一类封装时 |
| 一个真实配置仓库的实例 | `references/repo-example-guix-configs.md` | 需要对照具体目录与命令 |
| 在 guix-center 仓库里工作：配置模型、写入、权限、频道、部署 | `references/guix-center.md` | 改本仓库代码或按它的约定整理配置 |
| 需要最小系统、桌面、Home、频道的配置骨架 | `examples/` | 从模板起步 |

同一主题在多份文件出现时，排障以 `config-maintenance.md` 与 `system-debugging.md` 为准，工作流以 `guix-center.md` 为准，其余文件作背景与实例。

## 参考文件的语言

`references/` 里保留了来源材料原文：中文文档直接读，英文教程（`system-foundation.md`、`home-setup.md`、`software-and-services.md`、`advanced.md`、`iso-build.md`、`task-runner.md`、`repo-workflow.md`、`repo-example-guix-configs.md` 等）也按原文使用，不依赖翻译。
