#!/usr/bin/env python3
"""按矩阵与 Git 差异生成中央 CI 的项目矩阵。"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GLOBAL_PATHS = (
    ".github/actions/",
    ".github/scripts/",
    ".github/workflows/",
    "justfile",
    "tooling/",
)


def changed_paths(base: str, head: str) -> list[str]:
    result = subprocess.run(
        ["git", "diff", "--name-only", "--diff-filter=ACDMRTUXB", base, head],
        cwd=ROOT,
        env=os.environ.copy(),
        check=True,
        capture_output=True,
        text=True,
        timeout=30,
    )
    return [path for path in result.stdout.splitlines() if path]


def under(path: str, prefix: str) -> bool:
    return path == prefix or path.startswith(prefix + "/")


def project_prefixes(project: dict[str, str]) -> list[str]:
    return [project["path"], *project.get("watch_paths", [])]


def matrix_rows(changes: list[str] | None, requested: str) -> list[dict[str, str]]:
    with (ROOT / "tooling/project-matrix.toml").open("rb") as matrix_file:
        projects = tomllib.load(matrix_file)["project"]

    if requested:
        selected = [project for project in projects if project["name"] == requested]
        if not selected:
            raise KeyError(f"project is not registered: {requested}")
    elif changes is None or any(path == prefix.rstrip("/") or path.startswith(prefix) for path in changes for prefix in GLOBAL_PATHS):
        selected = projects
    else:
        selected = [
            project
            for project in projects
            if any(under(path, prefix) for path in changes for prefix in project_prefixes(project))
        ]

    return [
        {
            "name": project["name"],
            "path": project["path"],
            "taskfile": project["taskfile"],
            "profile": project["ci_profile"],
            "java": project.get("ci_java", ""),
            "runner": project.get("ci_runner", "ubuntu-latest"),
        }
        for project in selected
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="base Git revision")
    parser.add_argument("--head", default="HEAD", help="head Git revision")
    parser.add_argument("--project", default="", help="select one registered project")
    parser.add_argument("--github-output", help="write GitHub Actions outputs to this path")
    args = parser.parse_args()

    if args.project:
        changes = []
    elif args.base == "0" * 64:
        changes = None
    elif args.base:
        changes = changed_paths(args.base, args.head)
    else:
        changes = None

    rows = matrix_rows(changes, args.project)
    matrix = json.dumps({"include": rows}, separators=(",", ":"))
    names = json.dumps([row["name"] for row in rows], separators=(",", ":"))
    outputs = f"matrix={matrix}\nnames={names}\nhas_projects={'true' if rows else 'false'}\n"
    if args.github_output:
        with Path(args.github_output).open("a", encoding="utf-8") as output:
            output.write(outputs)
    else:
        print(matrix)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired, KeyError) as error:
        print(f"changed-projects: {error}", file=sys.stderr)
        raise SystemExit(1) from error
