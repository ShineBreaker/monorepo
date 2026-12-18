#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
matrix="$root/tooling/project-matrix.toml"

if [[ ${1:-} == list ]]; then
  printf '项目\t路径\t类别\t局部 Justfile\n'
  awk -F '"' '/^name = / { name = $2; taskfile = "-" } /^path = / { path = $2 } /^taskfile = / { taskfile = $2 } /^kind = / { print name "\t" path "\t" $2 "\t" taskfile }' "$matrix"
  exit 0
fi
if [[ ${1:-} == all-ci ]]; then
  while IFS= read -r recipe; do
    [[ -n $recipe ]] || continue
    just --justfile "$root/justfile" "$recipe"
  done < <(awk -F '"' '/^ci_recipe = / { print $2 }' "$matrix")
  exit 0
fi

project=${1:?用法：monorepo-task.sh <项目> <任务>}
task=${2:?用法：monorepo-task.sh <项目> <任务>}
project_path=$(awk -F '"' -v project="$project" '
  /^\[\[project\]\]$/ { selected = 0 }
  /^name = / { selected = ($2 == project) }
  selected && /^path = / { print $2; exit }
' "$matrix")
project_taskfile=$(awk -F '"' -v project="$project" '
  /^\[\[project\]\]$/ { selected = 0 }
  /^name = / { selected = ($2 == project) }
  selected && /^taskfile = / { print $2; exit }
' "$matrix")
if [[ -z $project_path || ! -d "$root/$project_path" ]]; then
  echo "项目未在矩阵中登记：$project" >&2
  exit 2
fi
if [[ $task == just ]]; then
  recipe=${3:?用法：monorepo-task.sh <项目> just <配方> [参数…]}
  if [[ -z $project_taskfile || ! -f "$root/$project_taskfile" ]]; then
    echo "项目没有登记局部 Justfile：$project" >&2
    exit 2
  fi
  exec just --justfile "$root/$project_taskfile" "$recipe" "${@:4}"
fi
cd "$root/$project_path"

case "$project:$task" in
  agenote:cli-ci)
    cd packages/agenote
    uv sync --locked --extra test
    uv run pytest -q
    ;;
  agenote:spec-ci)
    set -euo pipefail
    python3 tools/codegen/generate.py --check
    python3 tools/codegen/check.py
    python3 tools/codegen/generate.py
    git -C "$root" diff --exit-code -- apps/agents/agenote
    ;;
  agenote:adapters-ci)
    set -euo pipefail
    for file in packages/agenote-hooks/hooks/*.mjs; do
      node --check "$file"
    done
    for file in packages/dsh-agenote/*.js; do
      temp_file="/tmp/dsh-$(basename "${file%.js}").mjs"
      cp "$file" "$temp_file"
      node --check "$temp_file"
    done
    python3 -m py_compile packages/agenote-hermes/__init__.py
    for file in packages/agenote/injectors/lib.sh packages/agenote/injectors/claude/*.sh packages/agenote/injectors/codex/*.sh; do
      bash -n "$file"
    done
    ;;
  agenote:elisp-ci)
    cd packages/agenote-el
    emacs -Q --batch -L . -l package -f batch-byte-compile *.el
    ;;
  agenote:injectors-ci)
    cd packages/agenote
    uv sync --locked
    bash injectors/selftest.sh
    ;;
  agenote:packages-ci)
    set -euo pipefail
    components=$(python3 tools/release/build.py --list | awk '{print $1}')
    while IFS= read -r component; do
      [[ -n $component ]] || continue
      python3 tools/release/build.py --component "$component"
    done <<< "$components"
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
  nosd:scripts-ci)
    cd packages/nosdshell
    set -euo pipefail
    find Scripts -name "*.sh" -print0 | xargs -0 -n1 bash -n
    find Scripts -name "*.py" -print0 | xargs -0 -n1 python3 -m py_compile
    python3 Scripts/dev/check-settings-keys.py
    python3 Scripts/dev/check-translations.py
    ;;
  nosd:tools-ci)
    set -euo pipefail
    find tools -name "*.py" -print0 | xargs -0 -n1 python3 -m py_compile
    PYTHONDONTWRITEBYTECODE=1 python3 packages/nosdshell/Scripts/test/test-vendor-doc-images.py
    python3 tools/release/build.py --list
    python3 tools/release/test_release_script.py
    ;;
  nosd:docs-sync-ci)
    set -euo pipefail
    source_repo=/tmp/noctalia-docs
    source_url=https://github.com/noctalia-dev/noctalia-docs.git
    source_commit=ed33c13421ff6b852606d1f755c251dc390031a3
    git init --object-format=sha1 "$source_repo"
    if git -C "$source_repo" remote get-url origin >/dev/null 2>&1; then
      git -C "$source_repo" remote set-url origin "$source_url"
    else
      git -C "$source_repo" remote add origin "$source_url"
    fi
    timeout 120 git -C "$source_repo" fetch --depth 1 origin "$source_commit"
    git -C "$source_repo" checkout --detach FETCH_HEAD
    python3 packages/nosdshell/Scripts/docs/vendor-legacy-docs.py "$source_repo"
    if ! git -C "$root" diff --exit-code -- apps/linux/nosd/packages/nosdshell/docs/legacy; then
      echo "::error::docs/legacy/ is out of sync with Scripts/docs/vendor-legacy-docs.py — regenerate it" >&2
      exit 1
    fi
    ;;
  *)
    echo "未知任务：$project:$task" >&2
    exit 2
    ;;
esac
