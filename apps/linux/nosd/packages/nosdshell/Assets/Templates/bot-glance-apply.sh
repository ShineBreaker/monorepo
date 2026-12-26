#!/usr/bin/env bash
# 把 nosdshell 渲染的 bot-glance 自定义配色写进 bot-glance 的 config.toml。
#
# bot-glance 的官方配色接口是 config.toml 的 [theme] 段（--help 与
# docs/bot-glance/SPEC.md §4.6）：palette = "custom" 时启用
# custom_colors —— 16 或 24 个 CSS 颜色的 JSON 数组串。主题文件本身
# 由 nosdshell 模板写到 $XDG_CONFIG_HOME/bot-glance/nosdshell-theme.json，
# 本脚本只维护 [theme] 里的这三个键，保留其它节与其它未知键。
set -euo pipefail

config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/bot-glance"
config_file="$config_dir/config.toml"
theme_file="$config_dir/nosdshell-theme.json"

[ -f "$theme_file" ] || { echo "bot-glance: 缺少渲染出的 $theme_file" >&2; exit 1; }
colors="$(tr -d '\n' < "$theme_file")"
# 空值或未替换的模板占位符不写盘；下次模板渲染成功再重试。
case "$colors" in
  ""|*"{{"*) echo "bot-glance: 配色内容为空或仍含模板占位符，跳过" >&2; exit 0 ;;
esac

mkdir -p "$config_dir"

if [ ! -f "$config_file" ]; then
  {
    printf '[theme]\n'
    printf 'palette = "custom"\n'
    printf 'variant = "base24"\n'
    printf "custom_colors = '%s'\n" "$colors"
  } > "$config_file"
  exit 0
fi

tmp_file="$(mktemp "${config_file}.tmp.XXXXXX")"
trap 'rm -f "$tmp_file"' EXIT

awk -v colors="$colors" '
  BEGIN { in_theme = 0; seen = 0 }
  function emit_theme(   i) {
    print "palette = \"custom\""
    print "variant = \"base24\""
    printf "custom_colors = %c%s%c\n", 39, colors, 39
    for (i = 1; i <= extra; i++) print extra_lines[i]
    extra = 0
  }
  /^[[:space:]]*\[/ {
    if (in_theme) emit_theme()
    in_theme = ($0 ~ /^[[:space:]]*\[theme\][[:space:]]*(#.*)?$/)
    if (in_theme) seen = 1
    print
    next
  }
  in_theme && /^[[:space:]]*(palette|variant|custom_colors)[[:space:]]*=/ { next }
  in_theme { extra_lines[++extra] = $0; next }
  { print }
  END {
    if (in_theme) emit_theme()
    if (!seen) {
      print ""
      print "[theme]"
      emit_theme()
    }
  }
' "$config_file" > "$tmp_file"

cmp -s "$config_file" "$tmp_file" || cat "$tmp_file" > "$config_file"
