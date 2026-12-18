# Guix Center 开发入口。`just` 列出全部配方。

# 打开调试版本体：真实仓库、调试开关全开、窗口标题带 [dev]。
# 助手必须与主程序同目录（提权链按 os.Executable 的目录解析），
# 两个二进制一起构建，缺一不可。
dev:
    go build -o /tmp/guix-center-dev . && \
    go build -o /tmp/guix-center-helper ./cmd/guix-center-helper && \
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

# 热重载开发（原生 UI，inspector 用 F12 开启）。mygo dev 把二进制
# 放在 .mygo/dev/linux-amd64/ 自己管理，助手先编译到同一目录；
# 该目录在 gitignore 内，重复构建只是覆盖。
dev-hot:
    mkdir -p .mygo/dev/linux-amd64 && \
    go build -o .mygo/dev/linux-amd64/guix-center-helper ./cmd/guix-center-helper && \
    go tool mygo dev

# mygo 原生 UI 静态检查
vet-ui:
    go tool mygo vet .
