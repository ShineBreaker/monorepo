#!/usr/bin/env bash
# 在 Fedora 44 容器里把两个 release 二进制打成 .rpm。
# 依赖：rpm-build、cpio 与已构建的 release 二进制。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
RPM_VERSION="${VERSION//-/\~}"
DIST="$ROOT/dist"
STAGE="$(mktemp -d)"
TOPDIR="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$TOPDIR"' EXIT

packaging/stage.sh "$STAGE"
SPEC="$TOPDIR/bot-glance.spec"
sed "s/@VERSION@/${RPM_VERSION}/g" packaging/rpm/bot-glance.spec.in > "$SPEC"

rpmbuild -bb \
  --define "_topdir $TOPDIR" \
  --define "stagedir $STAGE" \
  "$SPEC" >/dev/null

BUILT="$(find "$TOPDIR/RPMS" -type f -name '*.rpm' | head -n 1)"
if [[ -z "$BUILT" ]]; then
  echo "rpmbuild 没有生成 RPM" >&2
  exit 1
fi

mkdir -p "$DIST"
OUT="$DIST/bot-glance-${VERSION}-1.x86_64.rpm"
bash packaging/verify-package.sh "$BUILT"
cp "$BUILT" "$OUT"
echo "已生成 $OUT"
