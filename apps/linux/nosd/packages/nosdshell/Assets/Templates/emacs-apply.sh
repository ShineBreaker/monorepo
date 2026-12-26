#!/usr/bin/env bash
# 通知运行中的 Emacs 重新加载 nosdshell 主题。主题文件写在
# $XDG_CONFIG_HOME/emacs/theme/nosdshell-theme.el，这里先把该目录加入
# custom-theme-load-path 再 load-theme。优先 emacsclient，其次 neomacsclient；
# 没有客户端或没有运行中的 daemon 时安静跳过（下次启动 Emacs 时加载即可）。
set -euo pipefail

client=""
for candidate in emacsclient neomacsclient; do
  if command -v "$candidate" >/dev/null 2>&1; then
    client="$candidate"
    break
  fi
done
[ -n "$client" ] || exit 0

elisp='(progn (add-to-list (quote custom-theme-load-path) (expand-file-name "emacs/theme" (or (getenv "XDG_CONFIG_HOME") (expand-file-name "~/.config")))) (load-theme (quote nosdshell) t))'
"$client" -e "$elisp" >/dev/null 2>&1 || true
