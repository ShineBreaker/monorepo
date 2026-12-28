#!/usr/bin/env python3
"""校验渐进式披露文档、项目矩阵路径与本地文档链接。"""

from __future__ import annotations

import html
import os
import re
import subprocess
import sys
import tomllib
import unicodedata
from pathlib import Path
from urllib.parse import unquote

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from monorepo_registry import validate_matrix  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
MATRIX = ROOT / "tooling/project-matrix.toml"
LINK_RE = re.compile(r"!?\[[^]]*\]\(([^)]+)\)")
HTML_LINK_RE = re.compile(r"<(?:a|img)\b[^>]*?\b(?:href|src)=['\"]([^'\"]+)['\"][^>]*>", re.IGNORECASE)
FENCED_CODE_RE = re.compile(r"(?ms)^(`{3,}|~{3,})[^\n]*\n.*?^\1[ \t]*$")
HEADING_RE = re.compile(r"^ {0,3}#{1,6}[ \t]+(.+?)[ \t]*#*[ \t]*$")
SETEXT_RE = re.compile(r"^ {0,3}(?:=+|-+)[ \t]*$")
EXPLICIT_ID_RE = re.compile(r"[ \t]+\{#([^}]+)\}[ \t]*$")
HTML_ID_RE = re.compile(r"\bid\s*=\s*['\"]([^'\"]+)['\"]", re.IGNORECASE)
HTML_TAG_RE = re.compile(r"<[^>]+>")
URL_SCHEME_RE = re.compile(r"^[a-z][a-z0-9+.-]*:", re.IGNORECASE)


def matrix_paths() -> list[Path]:
    return [
        ROOT / path
        for path in re.findall(r'^path = "([^"]+)"$', MATRIX.read_text(), re.MULTILINE)
    ]


def matrix_values(field: str) -> list[str]:
    return re.findall(rf'^{field} = "([^"]+)"$', MATRIX.read_text(), re.MULTILINE)


def recipe_names_from_just_list(output: str) -> set[str]:
    return set(re.findall(r"^\s{4}([a-z][a-z0-9-]*)(?:\s|$)", output, re.MULTILINE))


def check_project_taskfiles() -> list[str]:
    errors: list[str] = []
    taskfiles = matrix_values("taskfile")
    required = {"build", "run", "test", "ci"}
    for relative_path in taskfiles:
        taskfile = ROOT / relative_path
        if not taskfile.is_file():
            continue
        result = subprocess.run(
            ["just", "--justfile", str(taskfile), "--list", "--unsorted"],
            cwd=taskfile.parent,
            env=os.environ.copy(),
            check=False,
            capture_output=True,
            text=True,
            timeout=30,
        )
        if result.returncode:
            errors.append(f"Justfile 无法解析：{relative_path}: {result.stderr.strip()}")
            continue
        missing = required - recipe_names_from_just_list(result.stdout)
        if missing:
            errors.append(f"Justfile 缺少统一任务 {relative_path}: {', '.join(sorted(missing))}")
    return errors


def markdown_files() -> list[Path]:
    tracked = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        cwd=ROOT,
        env=os.environ.copy(),
        check=True,
        capture_output=True,
        timeout=30,
    ).stdout.decode("utf-8").split("\0")
    return sorted(
        ROOT / name
        for name in tracked
        if name.endswith(".md") and (ROOT / name).is_file()
    )


def heading_slug(heading: str) -> str:
    heading = html.unescape(heading)
    heading = re.sub(r"!?\[([^]]*)\]\([^)]+\)", r"\1", heading)
    heading = re.sub(r"`+([^`]+)`+", r"\1", heading)
    heading = HTML_TAG_RE.sub("", heading).lower()
    heading = "".join(
        character
        for character in heading
        if not unicodedata.category(character).startswith("P") or character in "_-"
    )
    return re.sub(r"\s+", "-", heading.strip())


def markdown_anchors(text: str) -> set[str]:
    anchors = {html.unescape(anchor) for anchor in HTML_ID_RE.findall(text)}
    headings: list[str] = []
    lines = text.splitlines()
    for index, line in enumerate(lines):
        heading = HEADING_RE.match(line)
        if heading:
            headings.append(heading.group(1))
        elif index + 1 < len(lines) and SETEXT_RE.match(lines[index + 1]):
            headings.append(line.strip())

    occurrences: dict[str, int] = {}
    for heading in headings:
        explicit_id = EXPLICIT_ID_RE.search(heading)
        if explicit_id:
            anchors.add(html.unescape(explicit_id.group(1)))
            continue
        slug = heading_slug(heading)
        if not slug:
            continue
        occurrence = occurrences.get(slug, 0)
        anchor = slug if occurrence == 0 else f"{slug}-{occurrence}"
        while anchor in anchors:
            occurrence += 1
            anchor = f"{slug}-{occurrence}"
        anchors.add(anchor)
        occurrences[slug] = occurrence + 1
    return anchors


def check_links() -> list[str]:
    errors: list[str] = []
    anchor_cache: dict[Path, set[str]] = {}
    for document in markdown_files():
        text = FENCED_CODE_RE.sub("", document.read_text(encoding="utf-8"))
        for raw_target in (*LINK_RE.findall(text), *HTML_LINK_RE.findall(text)):
            target = raw_target.strip()
            if target.startswith("<") and target.endswith(">"):
                target = target[1:-1]
            if URL_SCHEME_RE.match(target):
                continue
            path, has_fragment, fragment = target.partition("#")
            path = unquote(path).strip()
            if path.startswith("?"):
                path = ""
            candidate = document if not path else (document.parent / path).resolve()
            try:
                candidate.relative_to(ROOT)
            except ValueError:
                continue
            if not candidate.exists():
                errors.append(f"{document.relative_to(ROOT)} -> {target}")
                continue
            if not has_fragment or not fragment:
                continue
            anchor_document = candidate / "README.md" if candidate.is_dir() else candidate
            if anchor_document.suffix.lower() != ".md" or not anchor_document.is_file():
                continue
            if anchor_document not in anchor_cache:
                anchor_text = FENCED_CODE_RE.sub("", anchor_document.read_text(encoding="utf-8"))
                anchor_cache[anchor_document] = markdown_anchors(anchor_text)
            if unquote(fragment) not in anchor_cache[anchor_document]:
                errors.append(f"{document.relative_to(ROOT)} -> {target} (标题锚点不存在)")
    return errors


def check_docs_roots() -> list[str]:
    """docs/ 顶层目录必须被项目矩阵的 docs 字段认领；docs 路径必须存在。"""
    errors: list[str] = []
    try:
        projects = tomllib.loads(MATRIX.read_text(encoding="utf-8")).get("project", [])
    except tomllib.TOMLDecodeError as error:
        return [f"无法解析项目矩阵：{error}"]
    claimed: dict[str, str] = {}
    for project in projects:
        docs = project.get("docs")
        if not docs:
            continue
        if not (ROOT / docs).is_dir():
            errors.append(f"项目矩阵 docs 路径不存在：{docs}")
            continue
        if docs in claimed:
            errors.append(f"项目矩阵 docs 路径重复：{docs}（{claimed[docs]} 与 {project['name']}）")
        claimed[docs] = project["name"]
    docs_dir = ROOT / "docs"
    if docs_dir.is_dir():
        for child in sorted(docs_dir.iterdir()):
            if not child.is_dir() or child.name == "decisions":
                continue
            rel = child.relative_to(ROOT).as_posix()
            if rel not in claimed:
                errors.append(f"docs/ 目录未登记到项目矩阵 docs 字段：{rel}")
    return errors


def check_project_licenses() -> list[str]:
    """项目根许可证不得仍为 MIT；MITNC-1.0 是模板默认值。"""
    errors: list[str] = []
    template = ROOT / "tooling/templates/LICENSE-MITNC-1.0"
    if not template.is_file():
        return ["缺少默认许可证模板：tooling/templates/LICENSE-MITNC-1.0"]
    template_text = template.read_text(encoding="utf-8")
    for marker in ("MIT + NO CLAUDE License (MITNC-1.0)", "SPDX-License-Identifier: LicenseRef-MITNC-1.0"):
        if marker not in template_text:
            errors.append(f"默认许可证模板缺少标识：{marker}")

    root_names = ("LICENSE", "LICENCE", "LICENSE.md", "LICENSE.txt")
    for path in matrix_paths():
        for license_file in (path / name for name in root_names if (path / name).is_file()):
            content = license_file.read_text(encoding="utf-8")
            if "MIT + NO CLAUDE License (MITNC-1.0)" in content:
                if "SPDX-License-Identifier: LicenseRef-MITNC-1.0" not in content:
                    errors.append(f"项目许可证缺少 SPDX 标识：{license_file.relative_to(ROOT)}")
            elif "MIT License" in content and "Permission is hereby granted" in content:
                errors.append(f"项目许可证仍为 MIT：{license_file.relative_to(ROOT)}")
    return errors

def main() -> int:
    errors: list[str] = []
    if not MATRIX.exists():
        errors.append("tooling/project-matrix.toml 不存在")
    else:
        names = matrix_values("name")
        profiles = matrix_values("ci_profile")
        paths = matrix_values("path")
        taskfiles = matrix_values("taskfile")
        if not names or len(set(names)) != len(names):
            errors.append("项目矩阵名称缺失或重复")
        if len(set(paths)) != len(paths):
            errors.append("项目矩阵路径重复")
        if len(set(taskfiles)) != len(taskfiles):
            errors.append("项目矩阵 Justfile 路径重复")
        supported_profiles = {"android", "bun", "go", "go-native", "nosd", "python", "rust", "rust-audio", "rust-desktop", "site"}
        invalid_profiles = sorted(set(profiles) - supported_profiles)
        if invalid_profiles:
            errors.append("项目矩阵 CI 环境类型未登记：" + ", ".join(invalid_profiles))
        errors.extend(
            f"项目路径不存在：{path.relative_to(ROOT)}"
            for path in matrix_paths()
            if not path.is_dir()
        )
        errors.extend(
            f"项目 Justfile 不存在：{path.relative_to(ROOT)}"
            for path in (ROOT / name for name in taskfiles)
            if not path.is_file()
        )
        errors.extend(check_project_taskfiles())
        errors.extend(validate_matrix(ROOT))
    errors.extend(check_project_licenses())
    errors.extend(check_docs_roots())
    errors.extend(check_links())
    if errors:
        print("文档/矩阵校验失败：", file=sys.stderr)
        print("\n".join(f"- {error}" for error in errors), file=sys.stderr)
        return 1
    print(f"文档链接、{len(matrix_paths())} 个项目路径与 Just 任务契约校验通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
