#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
tmp=$(mktemp -d)
mkdir -p "$tmp/bin"
cat > "$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$GH_CALL_LOG"
if [[ $1 == release && $2 == view && $3 == "$GH_EXISTING_TAG" ]]; then
  exit 0
fi
if [[ $1 == release && $2 == view ]]; then
  exit 1
fi
EOF
chmod +x "$tmp/bin/gh"
touch "$tmp/notes.md"
export PATH="$tmp/bin:$PATH"
export GH_CALL_LOG="$tmp/calls.log"
export GH_EXISTING_TAG=exists

bash "$root/.github/scripts/publish-release.sh" create new "Project 1.0" "$tmp/notes.md" false false app.apk
grep -Fx "release create new --latest=false --title Project 1.0 --notes-file $tmp/notes.md app.apk" "$GH_CALL_LOG" >/dev/null

: > "$GH_CALL_LOG"
bash "$root/.github/scripts/publish-release.sh" assets exists Existing "$tmp/notes.md" false false app.apk
grep -Fx "release view exists" "$GH_CALL_LOG" >/dev/null
grep -Fx "release upload exists app.apk --clobber" "$GH_CALL_LOG" >/dev/null

: > "$GH_CALL_LOG"
bash "$root/.github/scripts/publish-release.sh" assets new New "$tmp/notes.md" true true app.apk
grep -Fx "release view new" "$GH_CALL_LOG" >/dev/null
grep -Fx "release create new --latest=false --title New --notes-file $tmp/notes.md --verify-tag --prerelease app.apk" "$GH_CALL_LOG" >/dev/null

: > "$GH_CALL_LOG"
bash "$root/.github/scripts/publish-release.sh" metadata exists "Pi UI 1.0" "$tmp/notes.md" true false
grep -Fx "release edit exists --latest=false --title Pi UI 1.0 --notes-file $tmp/notes.md" "$GH_CALL_LOG" >/dev/null

: > "$GH_CALL_LOG"
bash "$root/.github/scripts/publish-release.sh" upload exists "" "" false false app.apk checksums.txt
grep -Fx "release upload exists app.apk checksums.txt" "$GH_CALL_LOG" >/dev/null

echo "publish-release policies passed"
