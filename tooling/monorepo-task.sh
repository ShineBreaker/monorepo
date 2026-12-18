#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
matrix="$root/tooling/project-matrix.toml"

if [[ ${1:-} == list ]]; then
  awk -F '"' '/^name = / { name = $2 } /^path = / { print name "\t" $2 }' "$matrix"
  exit 0
fi

project=${1:?用法：monorepo-task.sh <项目> <任务>}
task=${2:?用法：monorepo-task.sh <项目> <任务>}

case "$project:$task" in
  agenote:ci)
    cd "$root/apps/agents/agenote/packages/agenote"
    uv sync --extra test
    uv run pytest -q
    ;;
  dsh-glance:ci)
    cd "$root/apps/agents/dsh-glance"
    just code-verify
    just test-plugin
    ;;
  pi-ui:ci)
    cd "$root/apps/agents/pi-ui"
    bun install --frozen-lockfile
    bun run typecheck
    bun test
    ;;
  crossinbox:ci)
    cd "$root/apps/android/crossinbox"
    ./gradlew testDebugUnitTest assembleDebug
    ;;
  dakala:ci)
    cd "$root/apps/android/dakala"
    ./gradlew ktlintCheck test assembleDebug --no-configuration-cache
    ;;
  termux-float-modern:ci)
    cd "$root/apps/android/termux-float-modern"
    ./gradlew test assembleDebug
    ;;
  lzsync:ci)
    cd "$root/apps/games/LZSync"
    just gates
    ;;
  termania:ci)
    cd "$root/apps/games/termania"
    just gate
    ;;
  guix-center:ci)
    cd "$root/apps/linux/guix-center"
    go build ./...
    go vet ./...
    CGO_ENABLED=0 go test ./... -count=1
    go tool mygo vet .
    go tool mygo generate
    git diff --exit-code -- locales
    test -z "$(gofmt -l .)"
    CGO_ENABLED=1 go test -race ./... -count=1
    ;;
  nosd:ci)
    cd "$root/apps/linux/nosd"
    python3 tools/check-tokens.py .
    cd packages/nosdshell
    just lint-all
    ;;
  *)
    echo "未知任务：$project:$task" >&2
    exit 2
    ;;
esac
