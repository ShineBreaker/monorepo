#!/usr/bin/env bash
# 让 atuin 选中 nosdshell 主题：把 config.toml 顶层的 theme 键设为 "nosdshell"。
# atuin 的 config.toml 可能是 dotfiles 仓库的只读软链（Guix store），
# 此时只提示用户手动加 theme，不改写文件。
set -euo pipefail

config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
config_file="$config_home/atuin/config.toml"
theme_name="nosdshell"

if [ ! -f "$config_home/atuin/themes/$theme_name.toml" ]; then
  echo "atuin: 缺少主题文件 $config_home/atuin/themes/$theme_name.toml" >&2
  exit 1
fi

if [ -L "$config_file" ] || { [ -e "$config_file" ] && [ ! -w "$config_file" ]; }; then
  echo "atuin: $config_file 只读（软链），请在 dotfiles 里加 theme = \"$theme_name\"" >&2
  exit 0
fi
[ -f "$config_file" ] || exit 0

tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
trap 'rm -f "$tmp_file"' EXIT

awk -v theme_name="$theme_name" '
  BEGIN { done = 0 }
  /^[[:space:]]*\[/ && !done {
    print "theme = \"" theme_name "\""
    done = 1
  }
  /^[[:space:]]*theme[[:space:]]*=/ && !done {
    print "theme = \"" theme_name "\""
    done = 1
    next
  }
  { print }
  END {
    if (!done) print "theme = \"" theme_name "\""
  }
' "$config_file" > "$tmp_file"

cmp -s "$config_file" "$tmp_file" || cat "$tmp_file" > "$config_file"
