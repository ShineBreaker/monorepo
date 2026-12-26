#!/usr/bin/env bash
# 把渲染出的 fish 主题写进 fish 的 universal 变量（fish_variables），
# 这样新开的 fish 会话直接使用 nosdshell 配色。fish 的 fish_config theme
# choose 只改当前会话的 global 变量，持久化要写 -U；这里逐行解析
# themes/nosdshell.theme 并 set -U 每个 fish_color_* / fish_pager_color_*。
set -euo pipefail

config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
theme_file="$config_home/fish/themes/nosdshell.theme"

command -v fish >/dev/null 2>&1 || exit 0
[ -f "$theme_file" ] || { echo "fish: 缺少主题文件 $theme_file" >&2; exit 0; }

fish -c '
set -l theme_file $argv[1]
for line in (string split \n (string collect < $theme_file))
    set -l trimmed (string trim -- $line)
    if string match -qr "^fish_(pager_)?color_" -- $trimmed
        set -l parts (string split " " -- $trimmed)
        set -U $parts[1] $parts[2..]
    end
end
' "$theme_file" >/dev/null
