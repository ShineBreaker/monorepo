#!/usr/bin/env python3
"""把发布事件的 tag 映射到项目矩阵中登记的发布档案。"""

from __future__ import annotations

import argparse
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def registered_projects() -> list[dict[str, object]]:
    with (ROOT / "tooling/project-matrix.toml").open("rb") as matrix_file:
        return tomllib.load(matrix_file)["project"]


def route_release(
    event: str,
    ref_type: str,
    ref_name: str,
    explicit_tag: str,
    requested_project: str,
) -> dict[str, str]:
    projects = registered_projects()
    if event == "workflow_dispatch" and explicit_tag and requested_project:
        raise ValueError("choose either an existing tag or a build-only project, not both")
    if event == "workflow_dispatch" and not explicit_tag and requested_project:
        project = next((row for row in projects if row["name"] == requested_project), None)
        if project is None:
            raise ValueError(f"project is not registered: {requested_project}")
        if requested_project == "lzsync" and ref_type != "tag":
            return {
                "profile": str(project["release_profile"]),
                "project": requested_project,
                "tag": ref_name,
                "publish": "false",
            }
        raise ValueError("a registered project tag is required for this manual release")

    tag = explicit_tag or ref_name
    matches = [
        project
        for project in projects
        if any(tag.startswith(str(prefix)) for prefix in project.get("release_prefixes", []))
    ]
    if len(matches) > 1:
        raise ValueError(f"tag prefix is ambiguous: {tag}")
    if not matches:
        if event == "workflow_dispatch":
            raise ValueError(f"no release prefix is registered for tag: {tag}")
        return {"profile": "skip", "project": "", "tag": tag, "publish": "false"}

    project = matches[0]
    trigger = str(project.get("release_event", "tag"))
    if (event == "push" and trigger != "tag") or (event == "release" and trigger != "published"):
        return {"profile": "skip", "project": str(project["name"]), "tag": tag, "publish": "false"}

    return {
        "profile": str(project["release_profile"]),
        "project": str(project["name"]),
        "tag": tag,
        "publish": "true",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--event", required=True)
    parser.add_argument("--ref-type", default="")
    parser.add_argument("--ref-name", default="")
    parser.add_argument("--tag", default="")
    parser.add_argument("--project", default="")
    parser.add_argument("--github-output", required=True)
    args = parser.parse_args()

    result = route_release(args.event, args.ref_type, args.ref_name, args.tag, args.project)
    with Path(args.github_output).open("a", encoding="utf-8") as output:
        for name, value in result.items():
            output.write(f"{name}={value}\n")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, KeyError, ValueError) as error:
        print(f"route-release: {error}", file=sys.stderr)
        raise SystemExit(1) from error
