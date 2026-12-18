#!/usr/bin/env bash
# 在 Fedora 44 容器里把已构建的 target/release/dsh-glance 打成 .rpm。
# 依赖：rpm-build 与已构建的 release 二进制。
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
SPEC="$TOPDIR/dsh-glance.spec"
sed "s/@VERSION@/${RPM_VERSION}/g" packaging/rpm/dsh-glance.spec.in > "$SPEC"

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
OUT="$DIST/dsh-glance-${VERSION}-1.x86_64.rpm"
cp "$BUILT" "$OUT"
echo "已生成 $OUT"
