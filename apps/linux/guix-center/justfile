# Guix Center 开发入口。`just` 列出全部配方。

# 打开调试版本体：真实仓库、调试开关全开、窗口标题带 [dev]
dev:
    go build -o /tmp/guix-center-dev . && \
    GUIX_CENTER_DEBUG=1 GUIX_CENTER_FAKE= /tmp/guix-center-dev

# 离屏渲染一个页面成 PNG（不碰屏幕）。例：just shot /settings dark
shot page="/settings" theme="light" out="/tmp/gcshot.png":
    go build -o /tmp/gcshot ./cmd/gcshot && \
    /tmp/gcshot -repo ~/Projects/dotfiles/guix/Guix-configs -page {{page}} \
        {{ if theme == "dark" { "-dark" } else { "" } }} -out {{out}} && \
    echo {{out}}

# 展开指定服务的快照。例：just shot-expand "/config/network" "lib/system/networking.scm#%system-networking-services#2"
shot-expand page key out="/tmp/gcshot-expand.png":
    go build -o /tmp/gcshot ./cmd/gcshot && \
    /tmp/gcshot -repo ~/Projects/dotfiles/guix/Guix-configs -page {{page}} -expand '{{key}}' -out {{out}} && \
    echo {{out}}

# 全量验证：构建、vet、测试、格式
check:
    go build ./... && go vet ./... && \
    CGO_ENABLED=0 go test ./... -count=1 && \
    go tool mygo vet . && test -z "$(gofmt -l .)" && echo ALL-GREEN

# 竞态测试
race:
    CGO_ENABLED=1 go test -race ./... -count=1

# 改 locales/*.json 后重生 catalog
gen:
    go tool mygo generate

# 热重载开发（原生 UI，inspector 用 F12 开启）
dev-hot:
    go tool mygo dev

# mygo 原生 UI 静态检查
vet-ui:
    go tool mygo vet .
