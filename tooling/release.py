#!/usr/bin/env python3
"""根级统一发版入口：just release <软件> <版本|+版本增量> [--no-push] [--dry-run]。"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path
from typing import Callable

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from monorepo_registry import ROOT, RegistryError, release_targets  # noqa: E402


class ReleaseError(RuntimeError):
    """发版前置条件或版本同步失败。"""


AGENOTE_PACKAGES = frozenset(
    {
        "agenote",
        "agenote-el",
        "dsh-agenote",
        "agenote-pi",
        "agenote-hermes",
        "agenote-skills",
        "agenote-cindy",
        "agenote-hooks",
    }
)
NOSD_PACKAGES = frozenset(
    {
        "nosdshell",
        "nosd-gtk-theme",
        "nosd-kvantum-theme",
        "fcitx5-theme-nosd",
    }
)
PROJECT_CHANGELOGS = {
    "bot-glance": "apps/agents/bot-glance/CHANGELOG.md",
    "dsh-glance": "apps/agents/dsh-glance/CHANGELOG.md",
    "dsh-tui": "apps/agents/dsh-tui/CHANGELOG.md",
    "pi-ui": "apps/agents/pi-ui/CHANGELOG.md",
    "crossinbox": "docs/crossinbox/CHANGELOG.md",
    "dakala": "docs/dakala/CHANGELOG.md",
    "termux-float-modern": "apps/android/termux-float-modern/CHANGELOG.md",
    "lzsync": "apps/games/LZSync/CHANGELOG.md",
    "guix-center": "apps/linux/guix-center/CHANGELOG.md",
}
NUMERIC_VERSION = re.compile(r"^\d+(?:\.\d+)*$")
GENERAL_VERSION = re.compile(r"^\d+(?:\.\d+)*(?:-[0-9A-Za-z.-]+)?$")
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+(?:\.[0-9A-Za-z.-]+)*)?$")


def parse_numeric_version(value: str, label: str) -> list[int]:
    if not NUMERIC_VERSION.fullmatch(value):
        raise ReleaseError(f"{label}不是数字版本号：{value}")
    return [int(part) for part in value.split(".")]


def add_versions(current: str, increment: str) -> str:
    left = parse_numeric_version(current, "当前版本")
    right = parse_numeric_version(increment, "版本增量")
    length = max(len(left), len(right))
    left += [0] * (length - len(left))
    right += [0] * (length - len(right))
    return ".".join(str(a + b) for a, b in zip(left, right))


def resolve_version(current: str, spec: str) -> str:
    if spec.startswith("+"):
        return add_versions(current, spec[1:])
    target = spec[1:] if spec.startswith("v") else spec
    if not target:
        raise ReleaseError("版本号不能为空")
    return target


def validate_version(name: str, version: str) -> None:
    if name in {"bot-glance", "dsh-glance", "dsh-tui", "termux-float-modern"}:
        if not SEMVER.fullmatch(version):
            raise ReleaseError(f"{name} 需要 SemVer 版本号（可带预发布后缀）：{version}")
        return
    if name == "nosdshell":
        if not NUMERIC_VERSION.fullmatch(version):
            raise ReleaseError(f"nosdshell 的版本号必须是点分数字：{version}")
        return
    if not GENERAL_VERSION.fullmatch(version):
        raise ReleaseError(f"{name} 的版本号格式不合法：{version}")


def _read(path: Path) -> str:
    if not path.is_file():
        raise ReleaseError(f"缺少文件：{path}")
    return path.read_text(encoding="utf-8")


def _replace_once(
    text: str,
    pattern: str,
    replacement: str | Callable,
    label: str,
    flags: int = re.MULTILINE,
) -> str:
    if callable(replacement):
        result, count = re.subn(pattern, replacement, text, count=1, flags=flags)
    else:
        result, count = re.subn(pattern, replacement, text, count=1, flags=flags)
    if count != 1:
        raise ReleaseError(f"{label}：期望匹配 1 处，实际 {count} 处")
    return result


def _replace_json_version(text: str, version: str, label: str) -> str:
    return _replace_once(
        text,
        r'("version"\s*:\s*")[^"]+(")',
        lambda match: f"{match.group(1)}{version}{match.group(2)}",
        label,
    )


def _json_version(path: Path, version: str) -> str:
    return _replace_json_version(_read(path), version, str(path))


def _replace_qml_version(text: str, version: str, label: str) -> str:
    text = _replace_once(
        text,
        r'(baseVersion:\s*")[^"]+(")',
        lambda match: f"{match.group(1)}{version}{match.group(2)}",
        f"{label} baseVersion",
    )
    return _replace_once(
        text,
        r"(isDevelopment:\s*)(?:true|false)",
        lambda match: f"{match.group(1)}false",
        f"{label} isDevelopment",
    )


def _update_android_build(text: str, version: str, label: str, groovy: bool) -> str:
    code = re.search(r"^(\s*versionCode\s*=?\s*)(\d+)([ \t]*)$", text, re.MULTILINE)
    if not code:
        raise ReleaseError(f"{label}：找不到 versionCode")
    text = (
        text[: code.start()]
        + f"{code.group(1)}{int(code.group(2)) + 1}"
        + text[code.end() :]
    )
    if groovy:
        pattern = r'^(\s*versionName\s+")[^"]+("[ \t]*)$'
    else:
        pattern = r'^(\s*versionName\s*=\s*")[^"]+("[ \t]*)$'
    return _replace_once(
        text,
        pattern,
        lambda match: f"{match.group(1)}{version}{match.group(2)}",
        f"{label} versionName",
    )


def _agenote_current(name: str, path: Path) -> str:
    if name == "agenote":
        match = re.search(r'^version\s*=\s*"([^"]+)"', _read(path / "pyproject.toml"), re.MULTILINE)
        if not match:
            raise ReleaseError("agenote/pyproject.toml 缺少 [project].version")
        return match.group(1)
    if name == "agenote-el":
        match = re.search(
            r'\(define-package\s+"[^"]+"\s+"([^"]+)"',
            _read(path / "agenote-pkg.el"),
            re.DOTALL,
        )
        if not match:
            raise ReleaseError("agenote-el/agenote-pkg.el 缺少 define-package 版本")
        return match.group(1)
    if name in {"dsh-agenote", "agenote-pi"}:
        return str(json.loads(_read(path / "package.json"))["version"])
    if name == "agenote-hooks":
        return str(json.loads(_read(path / ".claude-plugin/plugin.json"))["version"])
    if name == "agenote-cindy":
        version_file = path / "VERSION"
        if version_file.is_file():
            return version_file.read_text(encoding="utf-8").strip()
        return str(json.loads(_read(path / "ghost.json"))["version"])
    if name == "agenote-hermes":
        version_file = path / "VERSION"
        if version_file.is_file():
            return version_file.read_text(encoding="utf-8").strip()
        match = re.search(r"^version:\s*(\S+)\s*$", _read(path / "plugin.yaml"), re.MULTILINE)
        if not match:
            raise ReleaseError("agenote-hermes/plugin.yaml 缺少 version")
        return match.group(1)
    if name == "agenote-skills":
        return _read(path / "VERSION").strip()
    raise ReleaseError(f"未知的 agenote 包：{name}")


def _nosd_current(name: str, path: Path) -> str:
    if name == "nosdshell":
        match = re.search(r'baseVersion:\s*"([^"]+)"', _read(path / "Commons/Version.qml"))
        if not match:
            raise ReleaseError("nosdshell/Commons/Version.qml 里没有 baseVersion")
        return match.group(1)
    return _read(path / "VERSION").strip()


def _project_current(name: str, path: Path) -> str:
    if name in {"bot-glance", "dsh-glance", "dsh-tui"}:
        section = "workspace.package" if name == "bot-glance" else "package"
        text = _read(path / "Cargo.toml")
        match = re.search(
            rf'^\[{re.escape(section)}\][\s\S]*?^version\s*=\s*"([^"]+)"',
            text,
            re.MULTILINE,
        )
        if not match:
            raise ReleaseError(f"{name}/Cargo.toml 的 [{section}] 缺少 version")
        return match.group(1)
    if name == "pi-ui":
        return str(json.loads(_read(path / "package.json"))["version"])
    if name in {"crossinbox", "dakala"}:
        match = re.search(r'^\s*versionName\s*=\s*"([^"]+)"', _read(path / "app/build.gradle.kts"), re.MULTILINE)
        if not match:
            raise ReleaseError(f"{name}/app/build.gradle.kts 缺少 versionName")
        return match.group(1)
    if name == "termux-float-modern":
        match = re.search(r'^\s*versionName\s+"([^"]+)"', _read(path / "app/build.gradle"), re.MULTILINE)
        if not match:
            raise ReleaseError("termux-float-modern/app/build.gradle 缺少 versionName")
        return match.group(1)
    if name in {"lzsync", "guix-center"}:
        return str(json.loads(_read(path / "mygo.json"))["version"])
    raise ReleaseError(f"未知的发布项目：{name}")


def current_version(name: str, target: dict, root: Path) -> str:
    path = root / target["path"]
    if name in AGENOTE_PACKAGES:
        return _agenote_current(name, path)
    if name in NOSD_PACKAGES:
        return _nosd_current(name, path)
    return _project_current(name, path)


def _update_agenote(name: str, version: str, path: Path) -> dict[Path, str]:
    changes: dict[Path, str] = {}

    def put(target: Path, text: str) -> None:
        changes[target] = text

    if name == "agenote":
        pyproject = path / "pyproject.toml"
        text = _replace_once(
            _read(pyproject),
            r'^(version\s*=\s*")[^"]+(")',
            lambda match: f"{match.group(1)}{version}{match.group(2)}",
            "agenote/pyproject.toml version",
        )
        put(pyproject, text)
        lock = path / "uv.lock"
        if lock.is_file():
            put(
                lock,
                _replace_once(
                    _read(lock),
                    r'(\[\[package\]\]\nname = "agenote"\nversion = ")[^"]+(")',
                    lambda match: f"{match.group(1)}{version}{match.group(2)}",
                    "agenote/uv.lock version",
                ),
            )
    elif name == "agenote-el":
        for source in sorted(path.glob("*.el")):
            text = _read(source)
            if ";; Version:" in text:
                text = _replace_once(
                    text,
                    r"^(;; Version:\s*).*$",
                    lambda match: f"{match.group(1)}{version}",
                    f"{source.name} Version",
                )
            if ";; Package-Version:" in text:
                text = _replace_once(
                    text,
                    r"^(;; Package-Version:\s*).*$",
                    lambda match: f"{match.group(1)}{version}",
                    f"{source.name} Package-Version",
                )
            if source.name == "agenote-pkg.el":
                text = _replace_once(
                    text,
                    r'(\(define-package\s+"[^"]+"\s+")[^"]+(")',
                    lambda match: f"{match.group(1)}{version}{match.group(2)}",
                    "agenote-pkg.el define-package",
                    flags=re.DOTALL,
                )
            put(source, text)
    elif name == "dsh-agenote":
        put(path / "package.json", _json_version(path / "package.json", version))
    elif name == "agenote-pi":
        put(path / "package.json", _json_version(path / "package.json", version))
    elif name == "agenote-hermes":
        put(
            path / "plugin.yaml",
            _replace_once(
                _read(path / "plugin.yaml"),
                r"^(version:\s*).*$",
                lambda match: f"{match.group(1)}{version}",
                "agenote-hermes/plugin.yaml version",
            ),
        )
    elif name == "agenote-cindy":
        put(path / "ghost.json", _json_version(path / "ghost.json", version))
    elif name == "agenote-hooks":
        for manifest in (
            ".claude-plugin/plugin.json",
            ".codex-plugin/plugin.json",
            ".zcode-plugin/plugin.json",
        ):
            manifest_path = path / manifest
            put(manifest_path, _json_version(manifest_path, version))
        hooks_manifest = json.loads(_read(path / ".claude-plugin/plugin.json"))
        for marketplace in (
            path.parents[4] / ".claude-plugin/marketplace.json",
            path.parents[1] / ".claude-plugin/marketplace.json",
        ):
            if not marketplace.is_file():
                continue
            data = json.loads(_read(marketplace))
            changed = False
            for entry in data.get("plugins", []):
                source = entry.get("source", "")
                if isinstance(source, dict):
                    matches = source.get("source") == "npm" and source.get("package") == "@agenote/hooks"
                else:
                    matches = str(source).endswith("packages/agenote-hooks")
                if matches or entry.get("name") == hooks_manifest.get("name"):
                    if entry.get("version") != version:
                        entry["version"] = version
                        changed = True
                    if isinstance(source, dict) and source.get("source") == "npm" and source.get("version") != version:
                        source["version"] = version
                        changed = True
            if changed:
                put(marketplace, json.dumps(data, ensure_ascii=False, indent=2) + "\n")

    version_file = path / "VERSION"
    if version_file.is_file():
        put(version_file, f"{version}\n")
    if not changes:
        raise ReleaseError(f"没有找到 {name} 的版本声明")
    return changes


def _update_nosd(name: str, version: str, path: Path) -> dict[Path, str]:
    if name == "nosdshell":
        source = path / "Commons/Version.qml"
        return {
            source: _replace_qml_version(_read(source), version, "nosdshell/Version.qml"),
        }
    source = path / "VERSION"
    return {source: f"{version}\n"}


def _update_project(name: str, version: str, path: Path) -> dict[Path, str]:
    if name == "bot-glance":
        cargo = path / "Cargo.toml"
        alma_plugin = path / "plugins/bot-glance-alma-plugin/manifest.json"
        lock = path / "Cargo.lock"
        lock_text = _read(lock)
        cargo_text = _read(cargo)
        for member in tomllib.loads(cargo_text)["workspace"]["members"]:
            crate = tomllib.loads(_read(path / member / "Cargo.toml"))["package"]["name"]
            lock_text = _replace_once(
                lock_text,
                rf'(\[\[package\]\]\nname = "{crate}"\nversion = ")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                f"bot-glance/Cargo.lock {crate} version",
            )
        return {
            cargo: _replace_once(
                cargo_text,
                r'(\[workspace\.package\][\s\S]*?^version\s*=\s*")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                "bot-glance/Cargo.toml version",
            ),
            alma_plugin: _json_version(alma_plugin, version),
            lock: lock_text,
        }
    if name == "dsh-glance":
        cargo = path / "Cargo.toml"
        plugin = path / "plugins/dsh-glance-plugin/package.json"
        dsbot_plugin = path / "plugins/dsh-glance-dsbot-plugin/package.json"
        lock = path / "Cargo.lock"
        return {
            cargo: _replace_once(
                _read(cargo),
                r'(\[package\][\s\S]*?^version\s*=\s*")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                "dsh-glance/Cargo.toml version",
            ),
            plugin: _json_version(plugin, version),
            dsbot_plugin: _json_version(dsbot_plugin, version),
            lock: _replace_once(
                _read(lock),
                r'(\[\[package\]\]\nname = "dsh-glance"\nversion = ")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                "dsh-glance/Cargo.lock version",
            ),
        }
    if name == "dsh-tui":
        cargo = path / "Cargo.toml"
        lock = path / "Cargo.lock"
        return {
            cargo: _replace_once(
                _read(cargo),
                r'(\[package\][\s\S]*?^version\s*=\s*")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                "dsh-tui/Cargo.toml version",
            ),
            lock: _replace_once(
                _read(lock),
                r'(\[\[package\]\]\nname = "dsh-tui"\nversion = ")[^"]+(")',
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                "dsh-tui/Cargo.lock version",
            ),
        }
    if name == "pi-ui":
        return {path / "package.json": _json_version(path / "package.json", version)}
    if name in {"crossinbox", "dakala"}:
        source = path / "app/build.gradle.kts"
        return {
            source: _update_android_build(_read(source), version, str(source), groovy=False),
        }
    if name == "termux-float-modern":
        old = _project_current(name, path)
        source = path / "app/build.gradle"
        changes = {
            source: _update_android_build(_read(source), version, str(source), groovy=True),
        }
        for readme_name in ("README.md", "README.zh-CN.md"):
            readme = path / readme_name
            text = _read(readme)
            pattern = r"(Latest version is `v|最新版本为 `v)[^`]+(`)"
            changes[readme] = _replace_once(
                text,
                pattern,
                lambda match: f"{match.group(1)}{version}{match.group(2)}",
                f"{readme_name} 最新版本（原 {old}）",
            )
        return changes
    if name in {"lzsync", "guix-center"}:
        source = path / "mygo.json"
        return {source: _json_version(source, version)}
    raise ReleaseError(f"未知的发布项目：{name}")


def build_changes(name: str, target: dict, version: str, root: Path) -> dict[Path, str]:
    path = root / target["path"]
    if name in AGENOTE_PACKAGES:
        return _update_agenote(name, version, path)
    if name in NOSD_PACKAGES:
        return _update_nosd(name, version, path)
    return _update_project(name, version, path)


def changelog_path(name: str, target: dict, root: Path) -> Path:
    if name in AGENOTE_PACKAGES or name in NOSD_PACKAGES:
        return root / target["path"] / "CHANGELOG.md"
    relative = PROJECT_CHANGELOGS.get(name)
    if not relative:
        raise ReleaseError(f"{name} 没有登记 CHANGELOG 路径")
    return root / relative


def _section_body(text: str, heading_end: int) -> str:
    rest = text[heading_end:]
    next_heading = re.search(r"^##\s*\[", rest, re.MULTILINE)
    return rest[: next_heading.start()] if next_heading else rest


def prepare_changelog(path: Path, version: str, today: str) -> tuple[str | None, str]:
    if not path.is_file():
        raise ReleaseError(
            f"缺少 CHANGELOG：{path}。请先写入 ## [Unreleased] 或 ## [{version}] 的发布说明"
        )
    text = _read(path)
    target = re.search(
        rf"^##\s*\[{re.escape(version)}\][^\n]*$", text, re.MULTILINE
    )
    if target:
        body = _section_body(text, target.end())
        if not body.strip():
            raise ReleaseError(f"{path} 的 [{version}] 段落为空，请先写入发布说明")
        return None, body.strip() + "\n"
    unreleased = re.search(r"^##\s*\[Unreleased\][ \t]*$", text, re.MULTILINE)
    if not unreleased:
        raise ReleaseError(
            f"{path} 中既没有 ## [{version}] 也没有 ## [Unreleased]；请先把发布说明写进 CHANGELOG"
        )
    body = _section_body(text, unreleased.end())
    if not body.strip():
        raise ReleaseError(f"{path} 的 ## [Unreleased] 为空，请先写入发布说明")
    replacement = f"## [Unreleased]\n\n## [{version}] - {today}"
    new_text = text[: unreleased.start()] + replacement + text[unreleased.end() :]
    return new_text, body.strip() + "\n"


def _run(command: list[str], cwd: Path, label: str, input_text: str | None = None) -> str:
    try:
        result = subprocess.run(
            command,
            cwd=cwd,
            input=input_text,
            text=True,
            capture_output=True,
            check=False,
        )
    except FileNotFoundError as error:
        raise ReleaseError(f"{label} 需要命令 {command[0]}：{error}") from error
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise ReleaseError(f"{label} 失败（exit {result.returncode}）：{detail}")
    return result.stdout


def _git(root: Path, *args: str, input_text: str | None = None) -> str:
    return _run(["git", *args], root, f"git {' '.join(args)}", input_text)


def validate_release(
    name: str,
    target: dict,
    version: str,
    notes: str,
    root: Path,
) -> None:
    path = root / target["path"]
    if name in AGENOTE_PACKAGES:
        _run(
            [
                sys.executable,
                "tools/release/build.py",
                "--component",
                name,
                "--tag",
                f"{name}-v{version}",
                "--notes-only",
            ],
            path.parents[1],
            f"{name} 发布脚本校验",
        )
    elif name in NOSD_PACKAGES:
        _run(
            [
                sys.executable,
                "tools/release/build.py",
                "--component",
                name,
                "--tag",
                f"{name}-v{version}",
                "--notes-only",
            ],
            path.parents[1],
            f"{name} 发布脚本校验",
        )
    elif name in {"bot-glance", "dsh-glance", "dsh-tui"}:
        _run(
            ["node", "scripts/release.mjs", "check", "--tag", f"v{version}"],
            path,
            f"{name} 发布校验",
        )
    if current_version(name, target, root) != version:
        raise ReleaseError(f"{name} 版本写入后仍不是 {version}")
    if not notes.strip():
        raise ReleaseError(f"{name} 的 CHANGELOG 发布说明为空")


def check_git_preconditions(
    root: Path, tag: str, push: bool, allowed_paths: set[str] | None = None
) -> None:
    branch = _git(root, "rev-parse", "--abbrev-ref", "HEAD").strip()
    if branch != "main":
        raise ReleaseError(f"发版必须在 main 分支进行（当前：{branch}），请先合并分支并清理")
    status = _git(root, "status", "--porcelain")
    allowed_paths = allowed_paths or set()
    dirty = []
    for line in status.splitlines():
        if not line:
            continue
        path = line[3:]
        if " -> " in path:
            path = path.split(" -> ", 1)[1]
        if path not in allowed_paths:
            dirty.append(line)
    if dirty:
        raise ReleaseError(
            "工作树存在不属于本次发版的改动，请先提交或清理：\n" + "\n".join(dirty)
        )
    if subprocess.run(
        ["git", "rev-parse", "-q", "--verify", f"refs/tags/{tag}"],
        cwd=root,
        capture_output=True,
        check=False,
    ).returncode == 0:
        raise ReleaseError(f"本地 tag 已存在：{tag}")
    if push:
        remote = subprocess.run(
            ["git", "remote", "get-url", "origin"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
        )
        if remote.returncode != 0:
            raise ReleaseError("没有 origin 远端，无法推送；可用 --no-push 只做本地发布")
        remote_tag = _git(root, "ls-remote", "--tags", "origin", f"refs/tags/{tag}")
        if remote_tag.strip():
            raise ReleaseError(f"远端 tag 已存在：{tag}")


def perform_release(
    software: str,
    version_spec: str,
    *,
    push: bool = True,
    dry_run: bool = False,
    root: Path | None = None,
    today: str | None = None,
) -> dict[str, object]:
    root = Path(root or ROOT)
    targets = release_targets(root)
    if software not in targets:
        available = "、".join(sorted(targets))
        raise ReleaseError(f"未登记的发布软件：{software}（可用：{available}）")
    target = targets[software]
    current = current_version(software, target, root)
    version = resolve_version(current, version_spec)
    if version == current:
        raise ReleaseError(f"{software} 当前版本已经是 {current}")
    validate_version(software, version)
    tag = f"{target['release_prefix']}{version}"
    today = today or dt.date.today().isoformat()
    changelog = changelog_path(software, target, root)
    changelog_text, notes = prepare_changelog(changelog, version, today)
    changes = build_changes(software, target, version, root)
    if changelog_text is not None:
        changes[changelog] = changelog_text
    if push and target["release_event"] == "published" and not shutil.which("gh"):
        raise ReleaseError("termux-float-modern 需要 gh 创建 GitHub Release；请先安装并登录 gh")
    if dry_run:
        return {
            "software": software,
            "current": current,
            "version": version,
            "tag": tag,
            "files": [str(path.relative_to(root)) for path in changes],
            "push": push,
        }
    allowed_paths = {str(path.relative_to(root)) for path in changes}
    check_git_preconditions(root, tag, push, allowed_paths)
    snapshot = {
        path: path.read_text(encoding="utf-8") if path.is_file() else None
        for path in changes
    }
    try:
        for path, text in changes.items():
            path.write_text(text, encoding="utf-8")
        validate_release(software, target, version, notes, root)
    except Exception:
        for path, text in snapshot.items():
            if text is None:
                path.unlink(missing_ok=True)
            else:
                path.write_text(text, encoding="utf-8")
        raise
    relative_paths = [str(path.relative_to(root)) for path in changes]
    _git(root, "add", "--", *relative_paths)
    message = f"chore(release): {software} v{version}"
    _git(root, "commit", "-m", message)
    _git(root, "tag", "-a", tag, "-m", tag)
    pushed = False
    gh_release = False
    if push:
        _git(root, "push", "origin", "main")
        _git(root, "push", "origin", tag)
        remote_tag = _git(root, "ls-remote", "--tags", "origin", f"refs/tags/{tag}")
        if not remote_tag.strip():
            raise ReleaseError(f"推送后远端仍找不到 tag：{tag}")
        pushed = True
        if target["release_event"] == "published":
            _run(
                [
                    "gh",
                    "release",
                    "create",
                    tag,
                    "--target",
                    "main",
                    "--title",
                    tag,
                    "--notes-file",
                    "-",
                ],
                root,
                "gh release create",
                input_text=notes,
            )
            gh_release = True
    return {
        "software": software,
        "current": current,
        "version": version,
        "tag": tag,
        "files": relative_paths,
        "commit": _git(root, "rev-parse", "HEAD").strip(),
        "push": pushed,
        "gh_release": gh_release,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("software", help="发布软件/包名称（见 just projects）")
    parser.add_argument("version", help="目标版本，或 +x.x.x 表示在当前版本上按段累加")
    parser.add_argument("--no-push", action="store_true", help="只在本地提交并打 tag，不推送远端")
    parser.add_argument("--dry-run", action="store_true", help="只检查并显示计划，不修改文件")
    args = parser.parse_args(argv)
    try:
        result = perform_release(
            args.software,
            args.version,
            push=not args.no_push,
            dry_run=args.dry_run,
        )
    except (ReleaseError, RegistryError) as error:
        print(f"✗ {error}", file=sys.stderr)
        return 1
    if args.dry_run:
        print(
            f"计划发布 {result['software']}：{result['current']} -> {result['version']}"
            f"（tag {result['tag']}）"
        )
        print("将更新：")
        for path in result["files"]:
            print(f"  - {path}")
        return 0
    print(
        f"✓ {result['software']} {result['version']} 已发布：{result['tag']}"
        f"（commit {str(result['commit'])[:12]}）"
    )
    if result["push"]:
        print("已推送 main 与 tag")
        if result["gh_release"]:
            print("已创建 GitHub Release")
    else:
        print("未推送（--no-push）：main 与 tag 仅存在本地")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
