# W9 本地频道索引验收报告

分支：`ShineBreaker/w9-channeldb`

## 交付

- `internal/channeldb`：checkout 发现、URL 匹配、包/服务/字段解析、按提交缓存、搜索与服务查询。
- `api.go`：公开契约；`Build` 用 checkout URL 推断频道名，`BuildFor` 接受配置里的频道名。
- 缓存：`~/.cache/guix-center/index/<sanitized-url>-<commit12>.json`，同频道只保留最新提交的一份。
- 测试：`testdata/mini` 与 `testdata/broken`；覆盖发现、匹配、构建、缓存命中、换提交、mtime 复用、损坏文件、服务字段、搜索排序。
- 文档：`docs/SPEC.md` 的架构与测试表；`AGENTS.md` 仓库地图。

## 契约补充

- `ServiceField` 带完整 JSON 标签；`Type` 保存 `define-configuration` 的类型符号，老 `define-record-type*` 留空；`Default` 保留原文；裸符号默认值标 `Opaque`。
- `Package` 增加 `HomePage`、`License`、`Location`、`BuildSystem`、`Inputs`；`Inputs` 合并 `inputs` 与 `propagated-inputs`，不含 `native-inputs`。
- `Search` 的 `kind` 同时覆盖包与服务，因此返回 `[]Hit`；另有 `SearchPackages` 与 `SearchServices` 两个 typed 包装。现有包 `api.go` 未改。

## 验收命令

```sh
gofmt -l .
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/channeldb/ -count=1 -v
go test -race ./internal/channeldb/ -count=1
go tool mygo vet .
```

结果：`gofmt -l .`、`go build`、`go vet`、`go tool mygo vet .` 无输出；channeldb 的 15 个测试全部通过；`-race` 通过。

`CGO_ENABLED=0 go test ./...` 曾有一次既有 `internal/exec` 的 `TestLongLine` 分片断言失败，单跑该测试通过，与 channeldb 无关。

## 真实 guix checkout

checkout：

```text
/home/brokenshine/.cache/guix/checkouts/7x37p6bub2newlthjx5kk2mco2aq44vxbqp5gwa3sifqxzfb3aqq
commit ee51a3fdc1cc768ec71172ecd488167a5f095181
```

构建：

```text
build=1.254s packages=27479 services=350 skipped=785 bytes=16740488
```

缓存命中：

```text
build=105ms packages=27479 services=350 skipped=785 bytes=16740488
```

索引文件：

```text
~/.cache/guix-center/index/https-git.guix.gnu.org-guix.git-ee51a3fdc1cc.json
16740488 bytes
```

`ripgrep` 前三：

```text
ripgrep 15.2.0 | Line-oriented search tool and Rust successor to @command{grep} | gnu packages rust-apps | gnu/packages/rust-apps.scm
ripgrep-all 0.10.10 | Line-oriented search tool for text and binary formats | gnu packages rust-apps | gnu/packages/rust-apps.scm
emacs-ripgrep 0.4.0 | Search using ripgrep from inside Emacs | gnu packages emacs-xyz | gnu/packages/emacs-xyz.scm
```

## 说明

- `skipped` 统计两类单位：损坏文件或形状不符的记录，以及字段存在但不是字面量的包。真实 guix 的 785 主要来自 `(version (git-version …))`、`(home-page (package-home-page …))` 这类计算值，包本身仍进入索引。
- 服务数 350 对应 `gnu/services` 与 `gnu/home/services` 中名字以 `-configuration` 结尾的配置记录；`define-configuration` 与 `define-record-type*` 两种形状都覆盖。
