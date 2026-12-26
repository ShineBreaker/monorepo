#!/usr/bin/env bash
# 把渲染出的 Alma 自定义主题（dark/light 两条记录）经 Alma 官方 REST API
# 写入并设为深/浅色槽位的 custom 主题（api-spec.md：http://localhost:23001）。
# Alma 没运行时保留渲染出的 JSON 并安静跳过，下次换主题/换壁纸重算时再生效。
set -euo pipefail

state_home="${XDG_STATE_HOME:-$HOME/.local/state}"
theme_file="$state_home/nosdshell/alma-theme.json"
base="http://127.0.0.1:${ALMA_PORT:-23001}"

command -v curl >/dev/null 2>&1 || { echo "alma: 缺少 curl，跳过应用" >&2; exit 0; }
command -v jq >/dev/null 2>&1 || { echo "alma: 缺少 jq，跳过应用" >&2; exit 0; }
[ -f "$theme_file" ] || { echo "alma: 缺少渲染出的 $theme_file" >&2; exit 1; }

themes="$(curl -fsS "$base/api/custom-themes" 2>/dev/null || true)"
if [ -z "$themes" ]; then
  echo "alma: API 不可达（$base），未应用；主题文件保留在 $theme_file" >&2
  exit 0
fi

for kind in dark light; do
  record="$(jq -c --arg kind "$kind" '.[$kind]' "$theme_file")"
  name="$(jq -r '.name' <<<"$record")"
  id="$(jq -r --arg name "$name" '.[] | select(.name == $name) | .id' <<<"$themes" | head -n 1)"
  body="$(jq -c '{name, displayName, type, base30, base16}' <<<"$record")"
  if [ -n "$id" ]; then
    curl -fsS -X PUT "$base/api/custom-themes/$id" \
      -H 'Content-Type: application/json' -d "$body" >/dev/null
  else
    curl -fsS -X POST "$base/api/custom-themes" \
      -H 'Content-Type: application/json' -d "$body" >/dev/null
  fi
done

# PUT /api/settings 对嵌套普通对象是深合并（server.mjs updateSettings 的 p()），
# 所以只提交 themeConfig 的三个槽位，其它设置与主题样式保持不变。
curl -fsS -X PUT "$base/api/settings" -H 'Content-Type: application/json' \
  -d '{"themeConfig":{"darkTheme":"custom:nosdshell","lightTheme":"custom:nosdshell-light","pluginThemeId":null}}' \
  >/dev/null
