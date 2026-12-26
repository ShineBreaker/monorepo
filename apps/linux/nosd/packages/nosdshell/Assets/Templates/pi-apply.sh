#!/usr/bin/env bash
# 让 pi 使用 nosdshell 主题：把 settings.json 的 "theme" 键设为 "nosdshell"。
# pi 的主题接口（docs/themes.md）：<agent-dir>/themes/<name>.json，settings.json
# 的 theme 选择名称；本机按 home 环境把 PI_CODING_AGENT_DIR 指到
# $XDG_CONFIG_HOME/pi（没有该变量时退回 $XDG_CONFIG_HOME/pi）。
set -euo pipefail

agent_dir="${PI_CODING_AGENT_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/pi}"
settings="$agent_dir/settings.json"
theme_name="nosdshell"

if [ ! -f "$agent_dir/themes/$theme_name.json" ]; then
  echo "pi: 缺少渲染出的主题 $agent_dir/themes/$theme_name.json" >&2
  exit 1
fi

mkdir -p "$agent_dir"
if [ ! -f "$settings" ]; then
  printf '{\n  "theme": "%s"\n}\n' "$theme_name" > "$settings"
  exit 0
fi

tmp_file="$(mktemp "${settings}.tmp.XXXXXX")"
trap 'rm -f "$tmp_file"' EXIT

if grep -q '"theme"[[:space:]]*:' "$settings"; then
  sed -E 's/("theme"[[:space:]]*:[[:space:]]*")[^"]*(")/\1'"$theme_name"'\2/' "$settings" > "$tmp_file"
else
  sed '0,/{/s//{\n  "theme": "'"$theme_name"'",/' "$settings" > "$tmp_file"
fi

if ! cmp -s "$settings" "$tmp_file"; then
  cat "$tmp_file" > "$settings"
fi
