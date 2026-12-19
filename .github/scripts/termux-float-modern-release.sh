#!/usr/bin/env bash

exit_on_error() {
    echo "$1"
    echo "Deleting '$RELEASE_TAG' release and tag"
    gh release delete "$RELEASE_TAG" --yes --cleanup-tag
    exit 1
}

RELEASE_TAG="$TAG"
case "$RELEASE_TAG" in
    termux-float-modern-v*) ;;
    *) echo "::error::'$RELEASE_TAG' is not a termux-float-modern-v* tag"; exit 1 ;;
esac
RELEASE_VERSION_NAME="${RELEASE_TAG#termux-float-modern-}"
if ! printf "%s" "${RELEASE_VERSION_NAME/v/}" | grep -qP '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$'; then
    exit_on_error "The release version is invalid SemVer: ${RELEASE_VERSION_NAME/v/}"
fi

DIST_DIR_PATH="./dist"
APK_VERSION_TAG="$RELEASE_VERSION_NAME+github.release"
APP_VERSION_NAME="${RELEASE_VERSION_NAME#v}"
if ! bash "$GITHUB_WORKSPACE/.monorepo-tools/.github/scripts/build-termux-float-apks.sh" \
    "$APP_VERSION_NAME" "$APK_VERSION_TAG" "$DIST_DIR_PATH"; then
    exit_on_error "Building APK variants failed for '$RELEASE_VERSION_NAME' release."
fi
EMACS_APK_VERSION_TAG="${APK_VERSION_TAG%.github.release}.emacs.release"

UPLOAD_FILES=("$DIST_DIR_PATH/termux-float-app_$APK_VERSION_TAG.apk" "$DIST_DIR_PATH/checksums-sha256.txt")
if [ -f "$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk" ]; then
    UPLOAD_FILES+=("$DIST_DIR_PATH/termux-float-app_$EMACS_APK_VERSION_TAG.apk")
fi
if ! bash "$GITHUB_WORKSPACE/.monorepo-tools/.github/scripts/publish-release.sh" upload "$RELEASE_TAG" "" "" false false "${UPLOAD_FILES[@]}"; then
    exit_on_error "Uploading files to release failed for '$RELEASE_VERSION_NAME' release."
fi
