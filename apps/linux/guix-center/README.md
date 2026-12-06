<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: MIT -->

# Guix Center

Guix System 的桌面控制中心：查看和编辑 Scheme 配置，从目录添加软件包与服务，按频道锁构建和部署，查看配置历史与世代。原生 UI（[MyGo](https://github.com/egoist/mygo)），纯 Go，无 cgo。

- 从安装器配置或现有 Home 开始：[新手路径与当前限制](docs/design/NOVICE-PATH.md)
- 设计与范围：[`docs/SPEC.md`](docs/SPEC.md)
- 术语：[`CONTEXT.md`](CONTEXT.md)
- 决策：[`docs/DECISIONS.md`](docs/DECISIONS.md)
- 设计系统：[`DESIGN.md`](DESIGN.md)
- 调研事实：[`docs/RESEARCH.md`](docs/RESEARCH.md)
- 插件：[`docs/PLUGINS.md`](docs/PLUGINS.md)
- 系统模型：[`docs/SYSTEM-MODEL.md`](docs/SYSTEM-MODEL.md)
- 写入模型与运行时路径：[`docs/WRITE-MODEL.md`](docs/WRITE-MODEL.md)、[`docs/RUNTIME-PATHS.md`](docs/RUNTIME-PATHS.md)
- 配置布局示例：[`docs/examples/minimal-repo/`](docs/examples/minimal-repo/)
- 打包与发布：[`docs/PACKAGING.md`](docs/PACKAGING.md)
- agent 工作约定：[`AGENTS.md`](AGENTS.md)

## 开发

```sh
direnv allow               # use guix：按 manifest.scm 提供 go、git、gtk+3
go tool mygo dev           # 运行并热重载
go test ./...              # CGO_ENABLED=0
guix build -f guix.scm     # 打成 Guix 包，见 docs/PACKAGING.md
```
