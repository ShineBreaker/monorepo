#!/usr/bin/env python3
"""Build a standalone source tarball for a release project.

The archive root is the project directory itself. Path dependencies on shared
workspace crates (`packages/rust/<name>`) are vendored under `vendor/<name>`
and the project manifests are rewritten to point at those relative paths, so
the published source archive builds outside the monorepo checkout.
"""

from __future__ import annotations

import argparse
import os
import posixpath
import re
import subprocess
import tarfile
import tempfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
PATH_DEPENDENCY = re.compile(r'(path\s*=\s*")([^"]*packages/rust/[^"]+)(")')


def git(*args: str, cwd: Path = ROOT) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True)


def export_tree(treeish: str, destination: Path) -> None:
    archive = git("archive", "--format=tar", treeish).stdout
    with tempfile.NamedTemporaryFile() as handle:
        handle.write(archive)
        handle.flush()
        # Python 3.14 起 extractall 默认改用 data 过滤器，这里显式选用 tar
        # 过滤器：保留 git archive 的执行位，同时保留默认告警之外的确定行为。
        with tarfile.open(handle.name, "r:") as tar:
            tar.extractall(destination, filter="tar")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ref", default="HEAD", help="git revision to archive")
    parser.add_argument("--project", required=True, help="repository-relative project path")
    parser.add_argument("--prefix", required=True, help="archive top-level directory name")
    parser.add_argument("--out", required=True, help="output .tar.gz path")
    args = parser.parse_args()

    project = PurePosixPath(args.project)
    if not (ROOT / project).is_dir():
        raise SystemExit(f"not a project directory: {args.project}")
    prefix = PurePosixPath(args.prefix)
    if prefix.is_absolute() or len(prefix.parts) != 1:
        raise SystemExit(f"prefix must be a single directory name: {args.prefix}")

    with tempfile.TemporaryDirectory(prefix="release-source-") as tmp:
        staging = Path(tmp)
        extract_root = staging / prefix.name
        extract_root.mkdir()
        export_tree(f"{args.ref}:{project.as_posix()}", extract_root)

        vendored: dict[str, PurePosixPath] = {}
        manifests = sorted(extract_root.rglob("Cargo.toml"))
        for manifest in manifests:
            if "vendor" in manifest.relative_to(extract_root).parts:
                continue
            text = manifest.read_text(encoding="utf-8")
            manifest_rel = manifest.relative_to(extract_root).as_posix()
            for match in PATH_DEPENDENCY.finditer(text):
                raw = match.group(2)
                repo_relative = posixpath.normpath(
                    posixpath.join(project.as_posix(), posixpath.dirname(manifest_rel), raw)
                )
                if not repo_relative.startswith("packages/rust/"):
                    raise SystemExit(
                        f"{manifest_rel}: unsupported path dependency outside packages/rust: {raw}"
                    )
                name = PurePosixPath(repo_relative).name
                vendored.setdefault(name, PurePosixPath(repo_relative))

        for name, repo_relative in sorted(vendored.items()):
            destination = extract_root / "vendor" / name
            destination.mkdir(parents=True, exist_ok=True)
            export_tree(f"{args.ref}:{repo_relative.as_posix()}", destination)

        for manifest in manifests:
            if "vendor" in manifest.relative_to(extract_root).parts:
                continue
            text = manifest.read_text(encoding="utf-8")
            manifest_dir = manifest.parent.relative_to(extract_root).as_posix()

            def rewrite(match: re.Match[str]) -> str:
                name = PurePosixPath(match.group(2)).name
                target = f"vendor/{name}"
                relative = posixpath.relpath(target, manifest_dir or ".")
                return f'{match.group(1)}{relative}{match.group(3)}'

            updated = PATH_DEPENDENCY.sub(rewrite, text)
            if updated != text:
                manifest.write_text(updated, encoding="utf-8")

        out = Path(args.out).resolve()
        out.parent.mkdir(parents=True, exist_ok=True)
        with tarfile.open(out, "w:gz") as archive:
            archive.add(extract_root, arcname=prefix.name)
        size = out.stat().st_size
        print(
            f"archived {args.ref}:{project} -> {out} ({size} bytes; "
            f"vendored: {', '.join(sorted(vendored)) or 'none'})"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
