# W18 网络/桌面页的模块归类机制 — internal/config + internal/gui

## 背景

用户裁决：网络/桌面页的服务归类用 **use-module 分类**为主、内置关键词表兜底、说明书扩展覆盖。channeldb 索引的 `Service.Module` 是模块路径（如 `gnu.services.networking`、`gnu.home.services.desktop`），这是最可靠的分类依据——服务条目类型名查 schema 得模块，模块映射到域。

分支：`ShineBreaker/w18-domain-pages`。**完成后 git commit 并附 `git log --oneline -1`**。授权修改各包 api.go（新增导出，不改语义）。UI 部分只做最小接线：本任务的核心在 config/channeldb 层的归类服务，页面渲染协调者收尾。

## 范围

### 1. 模块→域映射表（internal/channeldb 或 internal/config，选合适的）

```go
// DomainOf maps a Guile module path to a config-page domain:
// "network", "desktop", "system" or "" (unclassified).
// 映射规则（前缀匹配，取最长匹配）：
//   gnu.services.networking, gnu.home.services.networking → network
//   gnu.services.dns → network
//   gnu.services.ssh → network
//   gnu.services.vpn → network
//   gnu.home.services.desktop, gnu.services.desktop, gnu.services.xorg → desktop
//   gnu.services.sound, gnu.home.services.sound → desktop
//   gnu.services.fontutils, gnu.home.services.fontutils → desktop
//   gnu.services.sddm, gnu.services.greetd（如存在）→ desktop
// 表要是导出变量（切片字面量）而不是硬编码 switch，说明书/后续版本可以追加。
func DomainOf(module string) string
```

### 2. 服务条目的域推断（internal/config 或 app 层）

输入：服务条目的类型名（`openssh-service-type`）或 simple-service 的目标类型 + channeldb 的索引。输出：domain。

- 类型名 `foo-service-type` → 在 channeldb 索引里找 Name==`foo` 的 Service → `DomainOf(svc.Module)`。
- 找不到（自定义服务类型、索引未加载）→ 关键词兜底表：类型名含 `network|dnsmasq|nftables|ssh|wireless|network-manager|ntp|tor` → network；含 `x11|wayland|niri|sddm|greetd|pipewire|fontconfig|fcitx|ibus|sound|pulse` → desktop。
- `internal/config` 新增（在 ServiceEntry 或并行结构）或者 app 层按需查——选不产生循环依赖的位置（config 不依赖 channeldb，所以大概率在 app 层做，config 只暴露类型名提取）。想好放置并在任务回报里说明。

### 3. 关键词兜底表同样导出可扩展。

### 4. 测试

表驱动：
- DomainOf 前缀匹配（`gnu.services.networking`→network，最长匹配优先：`gnu.home.services.sound` 不能被 `gnu.services` 抢先）。
- 类型名→schema→域的端到端：用 channeldb 的 testdata 索引（若没有，构造最小索引 JSON 放 testdata）。
- 兜底：未知类型 `my-nftables-thing-service-type` 关键词命中 network；完全未知的返回 ""。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/channeldb/ ./internal/config/ ./internal/app/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

## 不做

- 页面的实际渲染改动（协调者收尾）。
- 说明书覆盖语义的实现（attach-to 已有机制，本任务只保证域推断可被说明书替代）。
