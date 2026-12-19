#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <build|publish>" >&2
    exit 2
fi
mode=$1
RELEASE_TAG="${TAG:?TAG is required}"
case "$RELEASE_TAG" in
    termux-float-modern-v*) ;;
    *) echo "::error::'$RELEASE_TAG' is not a termux-float-modern-v* tag"; exit 1 ;;
esac
RELEASE_VERSION_NAME="${RELEASE_TAG#termux-float-modern-}"
if ! printf "%s" "${RELEASE_VERSION_NAME/v/}" | grep -qP '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$'; then
    echo "The release version is invalid SemVer: ${RELEASE_VERSION_NAME/v/}" >&2
    exit 1
fi

DIST_DIR_PATH="${DIST_DIR_PATH:-./dist}"
APK_VERSION_TAG="$RELEASE_VERSION_NAME+github.release"
APP_VERSION_NAME="${RELEASE_VERSION_NAME#v}"
EMACS_APK_VERSION_TAG="${APK_VERSION_TAG%.github.release}.emacs.release"

case "$mode" in
    build)
        if ! bash "$GITHUB_WORKSPACE/.monorepo-tools/.github/scripts/build-termux-float-apks.sh" \
            "$APP_VERSION_NAME" "$APK_VERSION_TAG" "$DIST_DIR_PATH"; then
            echo "Building APK variants failed for '$RELEASE_VERSION_NAME' release." >&2
            exit 1
        fi
        ;;
    publish)
        upload_files=("$DIST_DIR_PATH/termux-float-app_$APK_VERSION_TAG.apk" "$DIST_DIR_PATH/checksums-sha256.txt")
        if [ -f "$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk" ]; then
            upload_files+=("$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk")
        fi
        if ! bash "$GITHUB_WORKSPACE/.monorepo-tools/.github/scripts/publish-release.sh" \
            upload "$RELEASE_TAG" "" "" false false "${upload_files[@]}"; then
            echo "Uploading files to release failed for '$RELEASE_VERSION_NAME' release." >&2
            exit 1
        fi
        ;;
    *)
        echo "Unknown mode: $mode" >&2
        exit 2
        ;;
esac
