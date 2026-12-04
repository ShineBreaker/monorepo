# W24 集合类型推断修正：包集合锚点唯一 — internal/config

## 背景

用户裁决（issue.md）：「软件包的锚点应该是 specifications->packages，define 是你这里用来分组的办法」。现状 scanElement（internal/config/append_scan.go）把任何 sexp.String 当 scanPackage、任何未解析符号也当 scanPackage，导致：

- `%system-kernel-arguments`（内核参数 append 里的字符串）成了包集合，UI 渲染成应用商店卡片带「详情/移除」。
- `%system-firmware`（包变量符号 list）成了包集合。

重构后的仓库（STRUCTURE.md S2）包集合的唯一形状是 specifications->packages。模型规则要跟上。

分支：`ShineBreaker/w24-kind-inference`。**完成后 git commit 并附 git log**。

## 范围

### 1. scanElement 收紧

- `sexp.String` 不再无条件是 scanPackage：只有规格形态（无空格、无 `=`、无 `/`、无 `:`，即 specifications 语法的包名或 `name@version`）且**集合的 define 名以 `-packages` 结尾**（或锚点本身是 specifications->packages——该分支本来就对）才算 scanPackage。否则 scanUnknown。
  - 实现注意：scanElement 目前拿不到 define 名。把 define 名沿 scanAppendValue/scanSymbol 的调用链传下去，或在 scan 结构里带上下文。
- 未解析符号不再无条件 scanPackage：同样要求 `-packages` 后缀语境。内核参数里的字符串、firmware 里的符号从此不进包集合。

### 2. strings 集合的兜底

字符串元素既不服务也不包时，集合 Kind 应该是 strings（已有的 Kind）——检查 collectionFromAppend 的 kind 推断链，确保 scanUnknown 居多的字符串列表落成 strings 而不是被丢弃或误判。`%system-kernel-arguments` 应该得到 strings 集合。`%system-firmware`（符号列表）同理落 strings 或 symbol-list 语义——反正不是 Packages。

### 3. UI 连锁检查

- strings 集合的渲染确认不走 packageGrid（itemList 的 strings 分支应该已经存在，验证）。
- 包集合的 items 从此只来自 specifications->packages 锚点，packageCollection 对非规格元素的拒绝逻辑相应收紧。

### 4. 测试

testdata 复刻三种形状：内核参数 append、固件符号 list、真 specifications->packages。断言三者分别落 strings/strings/Packages。扫描测试更新。

## 验收

```sh
go build ./... && go vet ./...
CGO_ENABLED=0 go test ./internal/config/ -count=1
go test -race ./internal/config/ -count=1
gofmt -l .
git -c commit.gpgsign=false commit -am "<约定式>"
```

真机验证（可选加分）：`GC_REAL_REPO=/home/brokenshine/Projects/dotfiles/guix/Guix-configs go test -run TestMigrationRepoLoads -v ./internal/app/` 的包数应该大幅下降（383 里的内核参数和固件不再算包）。

## 不做

- 仓库侧 G3 的内容搬迁（另一个任务）。
- 落点建议（SuggestLanding）逻辑——它已按 `-packages` 后缀工作，收紧后更准。
