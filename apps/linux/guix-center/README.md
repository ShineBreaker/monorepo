<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: MIT -->

# Guix Center

Guix System 的桌面控制中心：看配置、改配置、像应用商店一样从在线目录添加软件包与服务、一键部署、对比任意两代、回滚。原生 UI（[MyGo](https://github.com/egoist/mygo)），纯 Go，无 cgo。

- 设计与范围：[`docs/SPEC.md`](docs/SPEC.md)
- 术语：[`CONTEXT.md`](CONTEXT.md)
- 决策：[`docs/DECISIONS.md`](docs/DECISIONS.md)
- 调研事实：[`docs/RESEARCH.md`](docs/RESEARCH.md)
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
