# 任务卡 W3 — `internal/catalog` 在线目录客户端 + `internal/guixstate` 实况采集

## 目标

实现两个只读数据包：在线目录（软件包、服务、频道）与机器实况（世代、频道、已装包、服务、空间、系统参数）。它们给"部署"页与"配置"页喂数据。

## 先读

1. `AGENTS.md`、`CONTEXT.md`。
2. `docs/SPEC.md` §6（在线目录、落点与两级聚类：频道 → 频道内分类）、§7（部署页数据）、§12（数据源速查）。
3. `internal/catalog/api.go`、`internal/guixstate/api.go`。
4. `docs/RESEARCH.md` §3.4（数据源实测）、§5（在线目录字段）。
5. `~/Projects/apps/rust/Guix-conf-rs/docs/api-search-guix-moe.md`（同一接口的字段说明与坑；只借鉴设计）。

## 范围

- `catalog`：`New`（`http.Client` 带超时）；`SearchPackages/Services/Channels` 调 `https://toys.whereis.social/api/<kind>?search=&page=&limit=`；磁盘缓存（`~/.cache/guix-center/catalog/`，键为 kind+query+page+limit 的 sha256，24 小时 TTL；`Cache` 为 nil 不缓存）；`StripTexinfo`；`ChannelOf`/`CategoryOf`/`IsHomeModule`/`ServiceType`；`ConfigurationType` 用内置表（覆盖 guix 频道常见服务，如 openssh、network-manager、xdg-desktop-portal、bluetooth、docker、libvirt、nix-ld、openssh、sysctl 等，至少 60 条；表放在 `catalog/config-types.table` 并有测试）。
- `guixstate`：`Generations`（`LC_ALL=C guix system|home list-generations`，解析 `N\tMon DD YYYY HH:MM:SS`、`(current)`、频道行、`config file: /gnu/store/…`；中文 locale 下不依赖文案，因为强制 `LC_ALL=C`）；`Channels`（优先 `guix describe -f json`，解析 commits）；`Installed`（`guix package -p PROFILE -I`）；`FreeSpace`（`syscall.Statfs` 于 `/gnu/store`，Linux only，其它平台返回错误）；`ReadParams`（解析 `/run/current-system/parameters` 的 s 表达式，可用 `internal/sexp`（若 W1 未完成则写一个极简读取器仅取 `kernel-arguments` 列表与 `label`，并在回报里注明待替换）；`/etc/hostname`、`/etc/timezone`）；`UserServices`（`herd status`）；`SystemServicesOf`（经传入的 `Runner` 跑 `herd -s /var/run/shepherd/socket status`）；`PowerProfile`；`GuixPath`；`Collect`（并发采集，每源独立超时，失败写入 `Errors`）。

## 约束

- 只用标准库；无 cgo；不改其它包与 `api.go`。
- 外部命令一律 `LC_ALL=C`；测试用录制的样本（`testdata/*.txt`），不真跑 guix（除一个带 `//go:build integration` 的标签测试）。
- 解析要容忍未知行；表驱动测试；无 wall-clock 等待（超时测试用假采集器注入）。

## 验收

1. `go test ./internal/catalog/ ./internal/guixstate/` 全绿；`CGO_ENABLED=0` 同；vet、gofmt。
2. `catalog`：用录制的 JSON 样本解析出完整字段；`StripTexinfo` 对 `@code{}`、`@command{}`、`@file{}`、`@uref{url, text}`、`@email{}`、`@@`、`@itemize`/`@item` 有 golden；缓存命中不打网络（用假 `RoundTripper`）；`ChannelOf("gnu packages games") == "guix"`、`ChannelOf("rosenthal services desktop") == "rosenthal"`、`CategoryOf(...)` 为末段。
3. `guixstate`：对录制的 `list-generations` 样本（英文）解析出代号、时间、频道、配置文件、`(current)` 标记；`Collect` 在某源失败时其余源仍有值且 `Errors` 记录该源。
4. 在本机手工跑一次 `go test -tags integration ./internal/guixstate/`（会真跑 guix），把输出摘要贴进回报。

## 交付物

代码、测试、`testdata/`、验收证据；约定式提交到分支，不 push。
