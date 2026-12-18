#!/usr/bin/env bash
# 从当前检出切出源码包：TAG 决定文件名，其后的参数是要带上的仓库相对路径
# （项目目录，以及它依赖的共享目录），归档内保留仓库相对布局。
# 只含被跟踪的文件，LFS 文件是指针；输出到仓库根的 dist-src/。
#
# 用法：source-archive.sh <项目>-v<版本> <路径>...
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

tag=$1
shift
project=${tag%-v*}
version=${tag#"$project"-v}
out=dist-src/$project-$version-src.tar.gz

mkdir -p dist-src
git archive --format=tar.gz --prefix="$project-$version/" HEAD -- "$@" > "$out"
ls -l "$out"
