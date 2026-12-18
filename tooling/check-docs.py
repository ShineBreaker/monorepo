#!/usr/bin/env python3
"""校验渐进式披露文档、项目矩阵路径与本地 Markdown 链接。"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MATRIX = ROOT / "tooling/project-matrix.toml"
LINK_RE = re.compile(r"!?\[[^]]*\]\(([^)]+)\)")
FENCED_CODE_RE = re.compile(r"(?ms)^(`{3,}|~{3,})[^\n]*\n.*?^\1[ \t]*$")
URL_SCHEMES = ("http://", "https://", "mailto:", "#")


def matrix_paths() -> list[Path]:
    return [
        ROOT / path
        for path in re.findall(r'^path = "([^"]+)"$', MATRIX.read_text(), re.MULTILINE)
    ]


def matrix_values(field: str) -> list[str]:
    return re.findall(rf'^{field} = "([^"]+)"$', MATRIX.read_text(), re.MULTILINE)


def markdown_files() -> list[Path]:
    tracked = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        cwd=ROOT,
        check=True,
        capture_output=True,
    ).stdout.decode("utf-8").split("\0")
    return sorted(
        ROOT / name
        for name in tracked
        if name.endswith(".md") and (ROOT / name).is_file()
    )


def check_links() -> list[str]:
    errors: list[str] = []
    for document in markdown_files():
        text = FENCED_CODE_RE.sub("", document.read_text(encoding="utf-8"))
        for target in LINK_RE.findall(text):
            target = target.strip().split("#", 1)[0].strip()
            if not target or target.startswith(URL_SCHEMES):
                continue
            if target.startswith("<") and target.endswith(">"):
                target = target[1:-1]
            if Path(target).suffix.lower() in {".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp"}:
                continue
            candidate = (document.parent / target).resolve()
            try:
                candidate.relative_to(ROOT)
            except ValueError:
                continue
            if not candidate.exists():
                errors.append(f"{document.relative_to(ROOT)} -> {target}")
    return errors


def main() -> int:
    errors: list[str] = []
    if not MATRIX.exists():
        errors.append("tooling/project-matrix.toml 不存在")
    else:
        names = matrix_values("name")
        recipes = matrix_values("ci_recipe")
        paths = matrix_values("path")
        if len(names) != 10:
            errors.append(f"项目矩阵登记数应为 10，实际为 {len(names)}")
        if not names or len(set(names)) != len(names):
            errors.append("项目矩阵名称缺失或重复")
        if len(set(paths)) != len(paths):
            errors.append("项目矩阵路径重复")
        if len(set(recipes)) != len(recipes):
            errors.append("项目矩阵门禁任务重复")
        justfile = (ROOT / "justfile").read_text(encoding="utf-8")
        missing_recipes = [recipe for recipe in recipes if not re.search(rf"^{re.escape(recipe)}:", justfile, re.MULTILINE)]
        if missing_recipes:
            errors.append("项目矩阵任务未在根 justfile 定义：" + ", ".join(missing_recipes))
        errors.extend(
            f"项目路径不存在：{path.relative_to(ROOT)}"
            for path in matrix_paths()
            if not path.is_dir()
        )
    errors.extend(check_links())
    if errors:
        print("文档/矩阵校验失败：", file=sys.stderr)
        print("\n".join(f"- {error}" for error in errors), file=sys.stderr)
        return 1
    print(f"文档链接与 {len(matrix_paths())} 个项目路径校验通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
