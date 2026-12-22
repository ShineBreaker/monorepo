#!/usr/bin/env python3
"""统一解析 tooling/project-matrix.toml 中的项目、嵌套包与发布目标。"""

from __future__ import annotations

import argparse
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MATRIX = "tooling/project-matrix.toml"


class RegistryError(ValueError):
    """项目矩阵未登记或登记不一致。"""


def load_projects(root: Path | None = None) -> list[dict]:
    matrix = Path(root or ROOT) / MATRIX
    with matrix.open("rb") as matrix_file:
        return list(tomllib.load(matrix_file).get("project", []))


def iter_packages(project: dict) -> list[dict]:
    packages: list[dict] = []
    for package in project.get("packages", []):
        packages.append(
            {
                "name": package["name"],
                "path": package["path"],
                "taskfile": package.get("taskfile", ""),
                "parent": project["name"],
                "kind": project.get("kind", ""),
                "project": project,
            }
        )
    return packages


def iter_all_packages(root: Path | None = None) -> list[dict]:
    packages: list[dict] = []
    for project in load_projects(root):
        packages.extend(iter_packages(project))
    return packages


def release_targets(root: Path | None = None) -> dict[str, dict]:
    targets: dict[str, dict] = {}
    for project in load_projects(root):
        prefixes = project.get("release_prefixes", [])
        if not prefixes:
            continue
        packages = {package["name"]: package for package in iter_packages(project)}
        for prefix in prefixes:
            if not prefix.endswith("-v"):
                raise RegistryError(f"发布前缀必须以 -v 结尾：{prefix}")
            name = prefix[:-2]
            package = packages.get(name)
            if package:
                path = package["path"]
                taskfile = package["taskfile"]
                nested = True
            elif project["name"] == name:
                path = project["path"]
                taskfile = project.get("taskfile", "")
                nested = False
            else:
                raise RegistryError(
                    f"发布前缀 {prefix} 找不到对应的包目录：项目 {project['name']}"
                )
            if name in targets:
                raise RegistryError(f"发布包重名：{name}")
            targets[name] = {
                "name": name,
                "project": project["name"],
                "path": path,
                "taskfile": taskfile,
                "nested": nested,
                "kind": project.get("kind", ""),
                "release_prefix": prefix,
                "release_profile": project.get("release_profile"),
                "release_event": project.get("release_event", "tag"),
            }
    return targets


def resolve_task_target(name: str, root: Path | None = None) -> dict:
    projects = load_projects(root)
    for project in projects:
        if project["name"] == name:
            return {
                "name": name,
                "path": project["path"],
                "taskfile": project.get("taskfile", ""),
                "kind": project.get("kind", ""),
                "parent": "",
                "nested": False,
            }
    for project in projects:
        for package in iter_packages(project):
            if package["name"] == name:
                if not package["taskfile"]:
                    raise RegistryError(
                        f"嵌套包 {name} 没有独立 Justfile：请使用 just <任务> {project['name']}，"
                        f"或 just project-task {project['name']} ..."
                    )
                return {
                    "name": name,
                    "path": package["path"],
                    "taskfile": package["taskfile"],
                    "kind": package["kind"],
                    "parent": package["parent"],
                    "nested": True,
                }
    raise RegistryError(f"项目未在矩阵中登记：{name}")


def list_rows(root: Path | None = None) -> list[list[str]]:
    rows: list[list[str]] = []
    for project in load_projects(root):
        rows.append(
            [
                project["name"],
                project["path"],
                project.get("kind", "-"),
                project.get("taskfile", "-"),
                "-",
            ]
        )
        for package in iter_packages(project):
            rows.append(
                [
                    package["name"],
                    package["path"],
                    package["kind"] or "-",
                    package["taskfile"] or "-",
                    package["parent"],
                ]
            )
    return rows


def validate_matrix(root: Path | None = None) -> list[str]:
    root = Path(root or ROOT)
    errors: list[str] = []
    try:
        projects = load_projects(root)
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [f"无法读取项目矩阵：{error}"]
    for project in projects:
        for package in iter_packages(project):
            path = root / package["path"]
            if not path.is_dir():
                errors.append(f"嵌套包路径不存在：{package['path']}")
            if package["taskfile"]:
                taskfile = root / package["taskfile"]
                if not taskfile.is_file():
                    errors.append(f"嵌套包 Justfile 不存在：{package['taskfile']}")
    try:
        targets = release_targets(root)
    except RegistryError as error:
        errors.append(str(error))
        return errors
    for target in targets.values():
        path = root / target["path"]
        if not path.is_dir():
            errors.append(f"发布包路径不存在：{target['path']}")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("list", "projects", "resolve"))
    parser.add_argument("name", nargs="?")
    args = parser.parse_args()
    if args.command == "list":
        for row in list_rows():
            print("\t".join(row))
        return 0
    if args.command == "projects":
        for project in load_projects():
            print(project["name"])
        return 0
    if not args.name:
        parser.error("resolve 需要项目或嵌套包名称")
    try:
        target = resolve_task_target(args.name)
    except RegistryError as error:
        print(error, file=sys.stderr)
        return 2
    print(f"{target['path']}\t{target['taskfile']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
