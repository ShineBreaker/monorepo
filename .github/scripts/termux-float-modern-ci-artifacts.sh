#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <commit-sha>" >&2
    exit 2
fi

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
PROJECT_DIR=$ROOT/apps/android/termux-float-modern
COMMIT_SHA=$1
CURRENT_VERSION_NAME=$(sed -nE 's/^[[:space:]]*versionName "([^"]+)"$/\1/p' "$PROJECT_DIR/app/build.gradle" | head -n 1)

if [[ -z $CURRENT_VERSION_NAME || -z $COMMIT_SHA ]]; then
    echo "Unable to determine Termux:Float version or commit SHA" >&2
    exit 1
fi
APP_VERSION_NAME="$CURRENT_VERSION_NAME+${COMMIT_SHA:0:7}"
if ! printf '%s' "$APP_VERSION_NAME" | grep -qP '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$'; then
    echo "Generated app version is invalid SemVer: $APP_VERSION_NAME" >&2
    exit 1
fi

RELEASE_VERSION_NAME=v$APP_VERSION_NAME
APK_VERSION_TAG=$RELEASE_VERSION_NAME.github.release
if [ -n "${GITHUB_ENV:-}" ]; then
    printf 'TERMUX_CI_RELEASE_VERSION_NAME=%s\n' "$RELEASE_VERSION_NAME" >> "$GITHUB_ENV"
fi
cd "$PROJECT_DIR"
bash "$ROOT/.github/scripts/build-termux-float-apks.sh" \
    "$APP_VERSION_NAME" "$APK_VERSION_TAG" ./dist
