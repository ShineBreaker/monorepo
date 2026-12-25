#!/usr/bin/env python3
"""项目级 agent skills 的版本锁定、校验与一键更新。"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path, PurePosixPath

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent
SKILLS_REL = Path(".agents/skills")
LOCK_NAME = "skills-lock.json"
SHA_RE = re.compile(r"^[0-9a-f]{40}$")
HASH_RE = re.compile(r"^[0-9a-f]{64}$")
SOURCE_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
HTTP_TIMEOUT = 300


class SkillsError(RuntimeError):
    """skills 锁或上游操作失败。"""


def read_lock(root: Path) -> dict:
    path = root / LOCK_NAME
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise SkillsError(f"缺少 {LOCK_NAME}") from None
    except json.JSONDecodeError as exc:
        raise SkillsError(f"{LOCK_NAME} 不是合法 JSON：{exc}") from None
    if data.get("version") != 1 or not isinstance(data.get("skills"), dict):
        raise SkillsError(f"{LOCK_NAME} 格式不符：需要 version=1 与 skills 对象")
    return data


def write_lock(root: Path, lock: dict) -> None:
    skills = {name: lock["skills"][name] for name in sorted(lock["skills"])}
    payload = json.dumps({"version": 1, "skills": skills}, ensure_ascii=False, indent=2) + "\n"
    target = root / LOCK_NAME
    temporary = root / f".{LOCK_NAME}.tmp"
    temporary.write_text(payload, encoding="utf-8")
    try:
        os.replace(temporary, target)
    finally:
        if temporary.exists():
            temporary.unlink()


def collect_files(directory: Path) -> list[tuple[str, bytes]]:
    files: list[tuple[str, bytes]] = []
    if not directory.is_dir():
        return files
    for current, dirs, names in os.walk(directory):
        dirs[:] = sorted(name for name in dirs if name not in (".git", "node_modules"))
        for name in sorted(names):
            path = Path(current) / name
            if path.is_symlink() or not path.is_file():
                continue
            relative = path.relative_to(directory).as_posix()
            files.append((relative, path.read_bytes()))
    files.sort(key=lambda item: item[0])
    return files


def hash_files(files: list[tuple[str, bytes]]) -> str:
    digest = hashlib.sha256()
    for relative, data in sorted(files, key=lambda item: item[0]):
        digest.update(relative.encode("utf-8"))
        digest.update(data)
    return digest.hexdigest()


def hash_skill_dir(directory: Path) -> str:
    return hash_files(collect_files(directory))


def local_skill_names(root: Path) -> list[str]:
    skills_dir = root / SKILLS_REL
    if not skills_dir.is_dir():
        return []
    return sorted(
        path.name
        for path in skills_dir.iterdir()
        if path.is_dir() and not path.is_symlink() and not path.name.startswith(".")
    )


def validate_entry(name: str, entry: object) -> list[str]:
    errors: list[str] = []
    if not isinstance(entry, dict):
        return [f"{name}: 锁条目不是对象"]
    computed = entry.get("computedHash")
    if not isinstance(computed, str) or not HASH_RE.match(computed):
        errors.append(f"{name}: computedHash 缺失或不是 64 位小写十六进制")
    source_type = entry.get("sourceType")
    if source_type == "github":
        source = entry.get("source")
        if not isinstance(source, str) or not SOURCE_RE.match(source):
            errors.append(f"{name}: source 应为 owner/repo")
        skill_path = entry.get("skillPath")
        if (
            not isinstance(skill_path, str)
            or not skill_path
            or skill_path.startswith("/")
            or ".." in PurePosixPath(skill_path).parts
        ):
            errors.append(f"{name}: skillPath 缺失或路径非法")
        commit = entry.get("commit")
        if not isinstance(commit, str) or not SHA_RE.match(commit):
            errors.append(f"{name}: commit 缺失或不是 40 位 commit SHA")
    elif source_type != "project":
        errors.append(f"{name}: 不支持的 sourceType：{source_type!r}")
    return errors


def check_root(root: Path) -> list[str]:
    try:
        lock = read_lock(root)
    except SkillsError as exc:
        return [str(exc)]
    errors: list[str] = []
    entries = lock["skills"]
    local = set(local_skill_names(root))
    locked = set(entries)
    for name in sorted(locked - local):
        errors.append(f"{name}: 锁内 skill 在 {SKILLS_REL} 缺失")
    for name in sorted(local - locked):
        errors.append(f"{name}: 未登记到 {LOCK_NAME}")
    for name in sorted(locked & local):
        entry = entries[name]
        errors.extend(validate_entry(name, entry))
        if isinstance(entry, dict):
            expected = entry.get("computedHash")
            actual = hash_skill_dir(root / SKILLS_REL / name)
            if isinstance(expected, str) and expected != actual:
                errors.append(f"{name}: 内容与锁不一致（computedHash 不匹配）")
    return errors


def git_url(source: str) -> str:
    return f"https://github.com/{source}.git"


def _run_git(args: list[str]) -> str:
    try:
        result = subprocess.run(
            ["git", *args],
            check=False,
            capture_output=True,
            text=True,
            timeout=120,
        )
    except FileNotFoundError:
        raise SkillsError("需要 git 命令") from None
    except subprocess.TimeoutExpired:
        raise SkillsError(f"git {' '.join(args)} 超时") from None
    if result.returncode != 0:
        raise SkillsError(f"git {' '.join(args[:2])} 失败：{result.stderr.strip()}")
    return result.stdout


def resolve_default_head(source: str) -> str:
    output = _run_git(["ls-remote", git_url(source), "HEAD"])
    for line in output.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[1] == "HEAD" and SHA_RE.match(parts[0].lower()):
            return parts[0].lower()
    raise SkillsError(f"无法解析 {source} 的默认分支 HEAD")


def resolve_ref(source: str, ref: str) -> str:
    ref = ref.strip()
    if SHA_RE.match(ref.lower()):
        return ref.lower()
    patterns = [f"refs/heads/{ref}", f"refs/tags/{ref}", f"refs/tags/{ref}^{{}}"]
    output = _run_git(["ls-remote", git_url(source), *patterns])
    found: dict[str, str] = {}
    for line in output.splitlines():
        parts = line.split()
        if len(parts) >= 2:
            found[parts[1]] = parts[0].lower()
    for key in (f"refs/heads/{ref}", f"refs/tags/{ref}^{{}}", f"refs/tags/{ref}"):
        sha = found.get(key, "")
        if SHA_RE.match(sha):
            return sha
    api = f"https://api.github.com/repos/{source}/commits/{urllib.parse.quote(ref, safe='')}"
    headers = {"User-Agent": "monorepo-skills", "Accept": "application/vnd.github+json"}
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    try:
        request = urllib.request.Request(api, headers=headers)
        with urllib.request.urlopen(request, timeout=60) as response:  # noqa: S310
            data = json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        raise SkillsError(f"无法解析 {source} 的 ref「{ref}」：HTTP {exc.code}") from None
    except urllib.error.URLError as exc:
        raise SkillsError(f"无法解析 {source} 的 ref「{ref}」：{exc.reason}") from None
    sha = str(data.get("sha", "")).lower()
    if not SHA_RE.match(sha):
        raise SkillsError(f"无法解析 {source} 的 ref「{ref}」：返回中没有 commit SHA")
    return sha


def download_tarball(source: str, sha: str) -> bytes:
    url = f"https://codeload.github.com/{source}/tar.gz/{sha}"
    request = urllib.request.Request(url, headers={"User-Agent": "monorepo-skills"})
    try:
        with urllib.request.urlopen(request, timeout=HTTP_TIMEOUT) as response:  # noqa: S310
            return response.read()
    except urllib.error.HTTPError as exc:
        raise SkillsError(f"下载 {source}@{sha[:12]} 失败：HTTP {exc.code}") from None
    except urllib.error.URLError as exc:
        raise SkillsError(f"下载 {source}@{sha[:12]} 失败：{exc.reason}") from None


def extract_skill(tarball: bytes, skill_path: str) -> dict[str, tuple[bytes, int]]:
    normalized = PurePosixPath(skill_path).as_posix()
    skill_dir = posixpath.dirname(normalized)
    skill_file = posixpath.basename(normalized)
    try:
        archive = tarfile.open(fileobj=io.BytesIO(tarball), mode="r:gz")
    except (tarfile.TarError, OSError) as exc:
        raise SkillsError(f"上游 tarball 无法打开：{exc}") from None
    with archive:
        members = archive.getmembers()
        root = None
        for member in members:
            if not member.isfile():
                continue
            if member.name == normalized or member.name.endswith("/" + normalized):
                root = member.name[: -len(normalized)]
                break
        if root is None:
            raise SkillsError(f"上游 commit 中找不到 {skill_path}")
        prefix = root + (skill_dir + "/" if skill_dir else "")
        files: dict[str, tuple[bytes, int]] = {}
        for member in members:
            if not member.name.startswith(prefix):
                continue
            relative = member.name[len(prefix) :]
            if not relative:
                continue
            if member.isdir():
                continue
            if not member.isfile():
                raise SkillsError(f"上游 skill 目录包含非普通文件：{member.name}")
            if relative.startswith("/") or ".." in PurePosixPath(relative).parts:
                raise SkillsError(f"上游路径非法：{member.name}")
            extracted = archive.extractfile(member)
            if extracted is None:
                raise SkillsError(f"无法读取上游文件：{member.name}")
            files[relative] = (extracted.read(), member.mode & 0o777)
        if skill_file not in files:
            raise SkillsError(f"上游 commit 中缺少 {skill_path}")
    return files


def write_skill_dir(skill_dir: Path, files: dict[str, tuple[bytes, int]]) -> None:
    parent = skill_dir.parent
    parent.mkdir(parents=True, exist_ok=True)
    incoming = parent / f".{skill_dir.name}.incoming-{os.getpid()}"
    backup = parent / f".{skill_dir.name}.backup-{os.getpid()}"
    if incoming.exists():
        shutil.rmtree(incoming)
    if backup.exists():
        shutil.rmtree(backup)
    incoming.mkdir()
    try:
        for relative, (data, mode) in sorted(files.items()):
            target = incoming / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
            os.chmod(target, (mode & 0o777) or 0o644)
        if skill_dir.exists():
            skill_dir.rename(backup)
        try:
            incoming.rename(skill_dir)
        except OSError:
            if backup.exists() and not skill_dir.exists():
                backup.rename(skill_dir)
            raise
        if backup.exists():
            shutil.rmtree(backup)
    except Exception:
        if incoming.exists():
            shutil.rmtree(incoming)
        raise


def changed_summary(
    current: dict[str, bytes], incoming: dict[str, tuple[bytes, int]]
) -> tuple[list[str], list[str], list[str]]:
    added = sorted(set(incoming) - set(current))
    removed = sorted(set(current) - set(incoming))
    modified = sorted(
        path for path in set(current) & set(incoming) if current[path] != incoming[path][0]
    )
    return added, removed, modified


def print_change(
    name: str,
    old_commit: str | None,
    new_commit: str,
    added: list[str],
    removed: list[str],
    modified: list[str],
    prefix: str = "",
) -> None:
    old_label = old_commit[:12] if old_commit else "未锁"
    print(
        f"{prefix}{name}: {old_label} → {new_commit[:12]}"
        f"（修改 {len(modified)}，新增 {len(added)}，删除 {len(removed)}）"
    )
    changed = [*modified, *added, *(f"-{path}" for path in removed)]
    for path in changed[:12]:
        print(f"{prefix}  {path}")
    if len(changed) > 12:
        print(f"{prefix}  … 另有 {len(changed) - 12} 个文件")


def load_remote_files(
    source: str, commit: str, skill_path: str, cache: dict[tuple[str, str], bytes]
) -> dict[str, tuple[bytes, int]]:
    key = (source, commit)
    if key not in cache:
        cache[key] = download_tarball(source, commit)
    return extract_skill(cache[key], skill_path)


def update_root(root: Path, skill_names: list[str] | None, dry_run: bool) -> int:
    lock = read_lock(root)
    entries = lock["skills"]
    selected = list(skill_names) if skill_names else sorted(entries)
    if skill_names:
        unknown = [name for name in selected if name not in entries]
        if unknown:
            raise SkillsError("锁中没有这些 skill：" + ", ".join(unknown))

    heads: dict[str, str] = {}
    cache: dict[tuple[str, str], bytes] = {}
    plans: list[dict] = []
    for name in selected:
        entry = entries[name]
        errors = validate_entry(name, entry)
        if errors:
            raise SkillsError(errors[0])
        if entry["sourceType"] == "project":
            if skill_names:
                raise SkillsError(f"{name} 是 project skill，没有上游可更新")
            continue
        source = entry["source"]
        if source not in heads:
            heads[source] = resolve_default_head(source)
        new_commit = heads[source]
        old_commit = entry.get("commit", "")
        if old_commit == new_commit:
            skill_dir = root / SKILLS_REL / name
            if hash_skill_dir(skill_dir) == entry["computedHash"]:
                print(f"{name}: 已是最新 {new_commit[:12]}")
                continue
        incoming = load_remote_files(source, new_commit, entry["skillPath"], cache)
        new_hash = hash_files([(path, data) for path, (data, _) in incoming.items()])
        current = dict(collect_files(root / SKILLS_REL / name))
        added, removed, modified = changed_summary(current, incoming)
        plans.append(
            {
                "name": name,
                "old_commit": old_commit,
                "new_commit": new_commit,
                "incoming": incoming,
                "new_hash": new_hash,
                "added": added,
                "removed": removed,
                "modified": modified,
            }
        )

    prefix = "[dry-run] " if dry_run else ""
    for plan in plans:
        print_change(
            plan["name"],
            plan["old_commit"],
            plan["new_commit"],
            plan["added"],
            plan["removed"],
            plan["modified"],
            prefix=prefix,
        )
    if dry_run:
        print(f"[dry-run] 共 {len(plans)} 个 skill 待更新，未写入磁盘。")
        return 0
    for plan in plans:
        write_skill_dir(root / SKILLS_REL / plan["name"], plan["incoming"])
        entries[plan["name"]]["commit"] = plan["new_commit"]
        entries[plan["name"]]["computedHash"] = plan["new_hash"]
    if plans:
        write_lock(root, lock)
    print(f"已更新 {len(plans)} 个 skill。")
    return 0


def install_root(root: Path, skill_names: list[str] | None) -> int:
    lock = read_lock(root)
    entries = lock["skills"]
    selected = list(skill_names) if skill_names else sorted(entries)
    if skill_names:
        unknown = [name for name in selected if name not in entries]
        if unknown:
            raise SkillsError("锁中没有这些 skill：" + ", ".join(unknown))
    cache: dict[tuple[str, str], bytes] = {}
    restored = 0
    for name in selected:
        entry = entries[name]
        errors = validate_entry(name, entry)
        if errors:
            raise SkillsError(errors[0])
        if entry["sourceType"] == "project":
            if skill_names:
                raise SkillsError(f"{name} 是 project skill，内容随仓库跟踪，无需安装")
            continue
        incoming = load_remote_files(entry["source"], entry["commit"], entry["skillPath"], cache)
        expected = entry["computedHash"]
        actual = hash_files([(path, data) for path, (data, _) in incoming.items()])
        if actual != expected:
            raise SkillsError(f"{name}: 锁中 computedHash 与上游 commit 目录不符")
        skill_dir = root / SKILLS_REL / name
        if hash_skill_dir(skill_dir) == expected:
            print(f"{name}: 已是锁中版本 {entry['commit'][:12]}")
            continue
        write_skill_dir(skill_dir, incoming)
        restored += 1
        print(f"{name}: 已按锁恢复 {entry['commit'][:12]}")
    print(f"已恢复 {restored} 个 skill。")
    return 0


def pin_root(root: Path, skill: str, ref: str, dry_run: bool) -> int:
    lock = read_lock(root)
    entries = lock["skills"]
    if skill not in entries:
        raise SkillsError(f"锁中没有 skill：{skill}")
    entry = entries[skill]
    errors = validate_entry(skill, entry)
    if errors:
        raise SkillsError(errors[0])
    if entry["sourceType"] == "project":
        raise SkillsError(f"{skill} 是 project skill，没有上游版本可锁定")
    commit = resolve_ref(entry["source"], ref)
    incoming = load_remote_files(entry["source"], commit, entry["skillPath"], {})
    new_hash = hash_files([(path, data) for path, (data, _) in incoming.items()])
    current = dict(collect_files(root / SKILLS_REL / skill))
    added, removed, modified = changed_summary(current, incoming)
    prefix = "[dry-run] " if dry_run else ""
    print_change(skill, entry.get("commit"), commit, added, removed, modified, prefix=prefix)
    if dry_run:
        print(f"[dry-run] 未写入磁盘（{skill} 保持原版本）。")
        return 0
    write_skill_dir(root / SKILLS_REL / skill, incoming)
    entry["commit"] = commit
    entry["computedHash"] = new_hash
    write_lock(root, lock)
    print(f"已锁定 {skill} 到 {commit[:12]}。")
    return 0


def list_root(root: Path) -> int:
    lock = read_lock(root)
    entries = lock["skills"]
    if not entries:
        print("锁为空。")
        return 0
    rows = []
    for name in sorted(entries):
        entry = entries[name]
        if entry.get("sourceType") == "project":
            rows.append((name, "project", "随仓库", "-"))
        else:
            rows.append(
                (
                    name,
                    str(entry.get("source", "?")),
                    str(entry.get("commit", "?"))[:12],
                    str(entry.get("computedHash", "?"))[:12],
                )
            )
    widths = [max(len(str(row[i])) for row in rows) for i in range(4)]
    header = tuple("名称 来源 commit 哈希".split())
    print("  ".join(header[i].ljust(widths[i]) for i in range(4)))
    for row in rows:
        print("  ".join(str(row[i]).ljust(widths[i]) for i in range(4)))
    return 0


def cmd_check(root: Path) -> int:
    errors = check_root(root)
    if errors:
        for error in errors:
            print(f"skills: {error}", file=sys.stderr)
        return 1
    lock = read_lock(root)
    entries = lock["skills"]
    upstream = sum(1 for entry in entries.values() if entry.get("sourceType") == "github")
    project = sum(1 for entry in entries.values() if entry.get("sourceType") == "project")
    print(f"skills 锁一致：{len(entries)} 个（上游锁定 {upstream}，project {project}）")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="skills.py",
        description="管理仓库级 .agents/skills 的版本锁定与更新。",
    )
    parser.add_argument(
        "--root", type=Path, default=ROOT, help=argparse.SUPPRESS
    )
    subparsers = parser.add_subparsers(dest="command")

    subparsers.add_parser("check", help="校验锁与本地内容一致")
    subparsers.add_parser("list", help="列出锁内 skill")

    update = subparsers.add_parser("update", help="升级到上游默认分支最新 commit")
    update.add_argument("skills", nargs="*", help="只更新这些 skill（默认全部）")
    update.add_argument("--dry-run", action="store_true", help="只显示变更，不写盘")

    install = subparsers.add_parser("install", help="按锁中 commit 还原内容")
    install.add_argument("skills", nargs="*", help="只还原这些 skill（默认全部上游 skill）")

    pin = subparsers.add_parser("pin", help="锁定某个 skill 到指定 commit/tag/分支")
    pin.add_argument("skill")
    pin.add_argument("ref")
    pin.add_argument("--dry-run", action="store_true", help="只显示变更，不写盘")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if not args.command:
        parser.print_help()
        return 0
    root = Path(args.root).resolve()
    try:
        if args.command == "check":
            return cmd_check(root)
        if args.command == "list":
            return list_root(root)
        if args.command == "update":
            return update_root(root, args.skills, args.dry_run)
        if args.command == "install":
            return install_root(root, args.skills)
        if args.command == "pin":
            return pin_root(root, args.skill, args.ref, args.dry_run)
    except SkillsError as exc:
        print(f"skills: {exc}", file=sys.stderr)
        return 1
    parser.print_help()
    return 0


if __name__ == "__main__":
    sys.exit(main())
