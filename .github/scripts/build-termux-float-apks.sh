#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "Usage: $0 <app-version> <apk-version-tag> <dist-directory>" >&2
    exit 2
fi

APP_VERSION_NAME=$1
APK_VERSION_TAG=$2
DIST_DIR_PATH=$3
APK_DIR_PATH=./app/build/outputs/apk/release
EMACS_APK_VERSION_TAG="${APK_VERSION_TAG%.github.release}.emacs.release"
EMACS_KEYSTORE_FILE="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/emacs.keystore"

if ! printf '%s' "$APP_VERSION_NAME" | grep -qP '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$'; then
    echo "Invalid app version: $APP_VERSION_NAME" >&2
    exit 1
fi
case "$APK_VERSION_TAG" in
    *.github.release) ;;
    *) echo "Invalid GitHub APK version tag: $APK_VERSION_TAG" >&2; exit 1 ;;
esac

mkdir -p "$DIST_DIR_PATH"
rm -f local.properties
export TERMUX_FLOAT_APP__BUILD__APP_VERSION_NAME="$APP_VERSION_NAME"
export TERMUX_FLOAT_APP__BUILD__APK_VERSION_TAG="$APK_VERSION_TAG"
echo "Building test-key APK for '$APP_VERSION_NAME' as '$APK_VERSION_TAG'"
if ! ../gradlew -p .. :termux-float-modern:app:assembleRelease; then
    echo "Primary APK build failed" >&2
    exit 1
fi
mv "$APK_DIR_PATH/termux-float-app_$APK_VERSION_TAG.apk" "$DIST_DIR_PATH/"

if [ -n "${EMACS_KEYSTORE_BASE64:-}" ]; then
    printf '%s' "$EMACS_KEYSTORE_BASE64" | base64 -d > "$EMACS_KEYSTORE_FILE"
elif [ -n "${EMACS_KEYSTORE_URL:-}" ]; then
    curl -fsSL --connect-timeout 15 -o "$EMACS_KEYSTORE_FILE" "$EMACS_KEYSTORE_URL"
fi

if [ -s "$EMACS_KEYSTORE_FILE" ]; then
    printf 'sdk.dir=%s\nemacs.keystore.path=%s\n' "$ANDROID_HOME" "$EMACS_KEYSTORE_FILE" > local.properties
    export TERMUX_FLOAT_APP__BUILD__APK_VERSION_TAG="$EMACS_APK_VERSION_TAG"
    echo "Building Emacs-key APK for '$APP_VERSION_NAME' as '$EMACS_APK_VERSION_TAG'"
    if ! ../gradlew -p .. :termux-float-modern:app:assembleRelease; then
        rm -f local.properties
        echo "Emacs-key APK build failed" >&2
        exit 1
    fi
    mv "$APK_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk" "$DIST_DIR_PATH/"
    rm -f local.properties
else
    echo "::warning::No emacs keystore available; skipping the emacs-signed build"
fi
unset TERMUX_FLOAT_APP__BUILD__APP_VERSION_NAME TERMUX_FLOAT_APP__BUILD__APK_VERSION_TAG

if [ ! -f "$DIST_DIR_PATH/termux-float-app_$APK_VERSION_TAG.apk" ]; then
    echo "Missing primary APK in $DIST_DIR_PATH" >&2
    exit 1
fi
if [ -s "$EMACS_KEYSTORE_FILE" ] && [ ! -f "$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk" ]; then
    echo "Missing Emacs-key APK in $DIST_DIR_PATH" >&2
    exit 1
fi

apk_files=("termux-float-app_$APK_VERSION_TAG.apk")
if [ -f "$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk" ]; then
    apk_files+=("termux-float-app_$EMACS_APK_VERSION_TAG.apk")
fi
(cd "$DIST_DIR_PATH" && sha256sum "${apk_files[@]}" > checksums-sha256.txt)
printf '%s\n' 'checksums-sha256.txt:' '```' "$(cat "$DIST_DIR_PATH/checksums-sha256.txt")" '```'
