#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
matrix="$root/tooling/project-matrix.toml"

if [[ ${1:-} == list ]]; then
  printf '项目\t路径\t技术栈\n'
  awk -F '"' '/^name = / { name = $2 } /^path = / { path = $2 } /^kind = / { print name "\t" path "\t" $2 }' "$matrix"
  exit 0
fi

project=${1:?用法：monorepo-task.sh <项目> <任务>}
task=${2:?用法：monorepo-task.sh <项目> <任务>}
project_path=$(awk -F '"' -v project="$project" '
  /^\[\[project\]\]$/ { selected = 0 }
  /^name = / { selected = ($2 == project) }
  selected && /^path = / { print $2; exit }
' "$matrix")
if [[ -z $project_path || ! -d "$root/$project_path" ]]; then
  echo "项目未在矩阵中登记：$project" >&2
  exit 2
fi
cd "$root/$project_path"

case "$project:$task" in
  agenote:ci)
    cd packages/agenote
    uv sync --locked --extra test
    uv run pytest -q
    ;;
  dsh-glance:ci)
    just code-verify
    just test-plugin
    node scripts/release.mjs check
    ;;
  pi-ui:ci)
    bun install --frozen-lockfile
    bun run typecheck
    bun test
    ;;
  crossinbox:ci)
    ./gradlew testDebugUnitTest assembleDebug
    ;;
  dakala:ci)
    ./gradlew ktlintCheck test assembleDebug --no-configuration-cache
    ;;
  termux-float-modern:ci)
    ./gradlew test assembleDebug
    ;;
  lzsync:ci)
    just gates
    ;;
  termania:ci)
    just ci
    ;;
  guix-center:ci)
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
    python3 tools/check-tokens.py .
    cd packages/nosdshell
    just lint-all
    ;;
  *)
    echo "未知任务：$project:$task" >&2
    exit 2
    ;;
esac
