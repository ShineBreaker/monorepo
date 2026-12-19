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
  failures=()
  while IFS= read -r project; do
    [[ -n $project ]] || continue
    printf '\n==> just ci %s\n' "$project"
    if ! just --justfile "$root/justfile" ci "$project"; then
      failures+=("$project")
    fi
  done < <(awk -F '"' '/^name = / { print $2 }' "$matrix")
  if (( ${#failures[@]} )); then
    printf '项目门禁失败：%s\n' "${failures[*]}" >&2
    exit 1
  fi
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
if [[ -z $project_taskfile || ! -f "$root/$project_taskfile" ]]; then
  echo "项目没有登记有效的 Justfile：$project" >&2
  exit 2
fi
if [[ $task != just && -z $task ]]; then
  echo "用法：monorepo-task.sh <项目> <配方> [参数…]" >&2
  exit 2
fi
cd "$root/$(dirname "$project_taskfile")"
if [[ $task == just ]]; then
  shift 2
else
  shift 1
fi
exec just --justfile "$root/$project_taskfile" "$@"
