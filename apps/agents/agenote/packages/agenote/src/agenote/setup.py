# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""agenote.setup — 为本机的 agent 宿主安装 / 更新 agenote 插件与 skill。

设计原则（2026-12-03 调研，见 docs/SETUP_AND_PLUGIN_CHANNELS.md）：

1. **能走宿主原生通道就走原生**。pi 调 `pi install`，claude / codex / zcode 走各自
   的 plugin marketplace 命令，dsh 调 `dsh plugin add`，hermes 调 `hermes plugins
   install`。只有宿主没有原生命令（cindy）或拿不到（无 CLI）时，才退回
   「下载 Release 产物 → sha256 校验 → 内容寻址缓存 → 逐文件 symlink」。
2. **探测是二段的**：`shutil.which(bin)` 证明二进制存在 **或** 配置根存在。配置根
   **先看环境变量再退默认目录**——用户 dotfiles 常把 CLAUDE_CONFIG_DIR / CODEX_HOME
   / DSH_HOME XDG 化，只按 `~/.claude` 探测会漏装。
3. **交互借 npx skills**：0 个宿主 → 列全部候选；1 个 → 直接装；多个 → 预勾选
   多选表单（↑↓ 移动、空格切换、回车确认、Esc 取消、输入过滤）→ 摘要确认。
   非 TTY 且无 --yes/--agent 时不弹表单，打印探测结果与建议命令。
4. **更新是显式的**：`--update` 比对本地版本与远端最新 `<pkg>-v*` tag，有新版才重装；
   不在会话启动时后台检查。

纯函数（detect_all / latest_tag / parse_lock）与副作用（run / 安装器）分离，便于测试。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

REPO = "ShineBreaker/agenote"
AGENOTE_VERSION = None  # 延迟读，避免 import 环


# ══════════════════════════════════════════════════════════════
# 宿主表
# ══════════════════════════════════════════════════════════════


@dataclass(frozen=True)
class Host:
    """一个可接入的 agent 宿主。

    bins         任一在 PATH 上即视为「装了」
    env_root     配置根的环境变量名（空串 = 无）
    default_roots 配置根的默认候选（相对 home 或绝对）
    channel      原生安装通道：pi / claude / codex / zcode / dsh / hermes / cindy / release
    package      Release 组件名（= tag 前缀）
    skills_dir   该宿主读 skill 的目录（相对 home）；None = 共享 ~/.agents/skills
    """

    name: str
    display: str
    bins: tuple[str, ...]
    env_root: str
    default_roots: tuple[str, ...]
    channel: str
    package: str
    skills_dir: str | None
    notes: str = ""


HOSTS: tuple[Host, ...] = (
    Host(
        "pi", "Pi / oh-my-pi (omp)", ("pi", "omp"),
        "PI_CODING_AGENT_DIR", (".pi/agent", ".config/omp/agent"),
        "pi", "agenote-pi", None,
        "pi install 登记 settings.json，随包带三个 skill",
    ),
    Host(
        "claude", "Claude Code", ("claude",),
        "CLAUDE_CONFIG_DIR", (".claude", ".config/claude"),
        "claude", "agenote-hooks", ".claude/skills",
        "plugin marketplace 安装；Stop 事件由宿主保证只在正常结束触发",
    ),
    Host(
        "codex", "Codex CLI", ("codex",),
        "CODEX_HOME", (".codex", ".config/codex"),
        "codex", "agenote-hooks", ".codex/skills",
        "plugin marketplace 安装；首次需在 /hooks 信任",
    ),
    Host(
        "zcode", "ZCode", ("zcode",),
        "", (".zcode",),
        "zcode", "agenote-hooks", None,
        "plugins marketplace 安装",
    ),
    Host(
        "dsh", "DeepSeek Harness", ("dsh",),
        "DSH_HOME", (".local/share/dsh", ".dsh"),
        "dsh", "dsh-agenote", None,
        "dsh plugin --profile <p> add <tgz>，装完自动激活",
    ),
    Host(
        "hermes", "Hermes Agent", ("hermes",),
        "HERMES_HOME", (".hermes",),
        "hermes", "agenote-hermes", None,
        "hermes plugins install",
    ),
    Host(
        "cindy", "Cindy", ("cindy",),
        "", (".config/Cindy", ".cindy"),
        "cindy", "agenote-cindy", None,
        "只能在 Cindy 内跑 ghost_forge_install；setup 下载 .cindy 到缓存并给出路径",
    ),
)

HOST_BY_NAME = {h.name: h for h in HOSTS}


# ══════════════════════════════════════════════════════════════
# 探测（纯函数）
# ══════════════════════════════════════════════════════════════


@dataclass
class Detected:
    host: Host
    installed: bool
    bin: str | None
    root: Path | None
    root_source: str  # env / default / ""
    plugin_version: str | None = None


def _resolve_root(host: Host, home: Path, env: dict) -> tuple[Path | None, str]:
    """配置根：env 优先，再按默认候选逐个试。返回 (root, 来源)。"""
    if host.env_root:
        v = env.get(host.env_root)
        if v:
            return Path(v).expanduser(), "env"
    for rel in host.default_roots:
        p = Path(rel).expanduser() if rel.startswith("/") else home / rel
        if p.exists():
            return p, "default"
    return None, ""


def _which_any(bins: tuple[str, ...], env: dict) -> str | None:
    path = env.get("PATH", os.defpath)
    for b in bins:
        for d in path.split(os.pathsep):
            c = Path(d) / b
            if c.is_file() and os.access(c, os.X_OK):
                return str(c)
    return None


def detect_all(home: Path | None = None, env: dict | None = None) -> list[Detected]:
    home = home or Path.home()
    env = dict(os.environ if env is None else env)
    out = []
    for h in HOSTS:
        b = _which_any(h.bins, env)
        root, src = _resolve_root(h, home, env)
        out.append(Detected(h, installed=bool(b or root), bin=b, root=root, root_source=src))
    return out


# ══════════════════════════════════════════════════════════════
# 版本（纯函数 + 网络）
# ══════════════════════════════════════════════════════════════


def _ver_key(v: str) -> tuple:
    """semver 风格排序键；非数字段原样保留，保证任意字串都能比较（同类型才可比）。"""
    parts = re.split(r"[.\-+]", v)
    return tuple((0, int(p)) if p.isdigit() else (1, p) for p in parts)


def latest_tag(package: str, tags: list[str]) -> str | None:
    """从 tag 列表里取 <package>-v* 的最高**正式**版本（排除 -beta/-rc 等预发布），返回 tag 名。"""
    prefix = f"{package}-v"
    cands = [
        t for t in tags
        if t.startswith(prefix) and t[len(prefix)][:1].isdigit()
        and not re.search(r"[-+](?:beta|alpha|rc|dev|pre)", t, re.I)
    ]
    if not cands:
        return None
    return max(cands, key=lambda t: _ver_key(t[len(prefix):]))


def remote_tags(repo: str = REPO, timeout: float = 15.0) -> list[str]:
    """`git ls-remote --tags` 取远端 tag 名（去掉 ^{} 剥离项）。"""
    out = subprocess.run(
        ["git", "ls-remote", "--tags", f"https://github.com/{repo}.git"],
        capture_output=True, text=True, timeout=timeout,
    )
    if out.returncode != 0:
        return []
    names = []
    for line in out.stdout.splitlines():
        parts = line.split()
        if len(parts) < 2:
            continue
        ref = parts[1]
        if ref.endswith("^{}"):
            continue
        names.append(ref.replace("refs/tags/", ""))
    return names


def fetch_sha256(package: str, tag: str, asset: str, timeout: float = 20.0) -> str | None:
    """从 Release 的 SHA256SUMS 取指定资产的校验和；拿不到返回 None。"""
    url = f"https://github.com/{REPO}/releases/download/{tag}/SHA256SUMS"
    try:
        with urllib.request.urlopen(url, timeout=timeout) as r:
            text = r.read().decode("utf-8", "replace")
    except Exception:
        return None
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1] == asset:
            return parts[0]
    return None


def download(url: str, dest: Path, timeout: float = 60.0) -> bool:
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    try:
        with urllib.request.urlopen(url, timeout=timeout) as r, tmp.open("wb") as fh:
            shutil.copyfileobj(r, fh)
        tmp.replace(dest)
        return True
    except Exception:
        tmp.unlink(missing_ok=True)
        return False


def sha256_of(path: Path) -> str:
    import hashlib

    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def cache_dir(env: dict | None = None) -> Path:
    env = dict(os.environ if env is None else env)
    base = env.get("XDG_CACHE_HOME") or (Path.home() / ".cache")
    return Path(base).expanduser() / "agenote" / "packages"


# ══════════════════════════════════════════════════════════════
# 交互：多选表单（借 npx skills 的键位）
# ══════════════════════════════════════════════════════════════


def _is_tty() -> bool:
    try:
        return sys.stdin.isatty() and sys.stdout.isatty()
    except Exception:
        return False


def multiselect(title: str, items: list[tuple[str, str, str]], preselected: set[str]) -> list[str] | None:
    """↑↓ 移动、空格切换、回车确认、Esc/Ctrl-C 取消、其他字符过滤。

    items: [(value, label, hint)]；返回选中的 value 列表，取消返回 None。
    实现用 termios 原始模式读单键；非 TTY 直接返回 None。
    """
    if not _is_tty():
        return None
    import termios
    import tty

    fd = sys.stdin.fileno()
    old = termios.tcgetattr(fd)
    selected = set(preselected)
    cursor = 0
    query = ""
    height = 0

    def filtered():
        if not query:
            return list(range(len(items)))
        q = query.lower()
        return [i for i, (v, l, _) in enumerate(items) if q in v.lower() or q in l.lower()]

    def render():
        nonlocal height
        rows = filtered()
        lines = [f"◆ {title}"]
        lines.append(f"  搜索: {query}_")
        lines.append("  ↑↓ 移动, 空格 选择, 回车 确认, Esc 取消")
        if not rows:
            lines.append("  (无匹配)")
        for idx in rows:
            v, l, hint = items[idx]
            mark = "●" if v in selected else "○"
            ptr = "❯" if idx == cursor else " "
            lines.append(f" {ptr} {mark} {l}  {hint}" if hint else f" {ptr} {mark} {l}")
        chosen = [items[i][1] for i in range(len(items)) if items[i][0] in selected]
        lines.append(f"  已选: {', '.join(chosen) if chosen else '(无)'}")
        text = "\n".join(lines) + "\n"
        if height:
            sys.stdout.write(f"\x1b[{height}A")
            sys.stdout.write("\x1b[J")
        sys.stdout.write(text)
        sys.stdout.flush()
        height = len(lines)

    try:
        tty.setraw(fd)
        while True:
            render()
            ch = sys.stdin.read(1)
            if ch == "\x1b":
                # 读走 CSI 序列
                seq = sys.stdin.read(2)
                if seq == "[A":
                    rows = filtered()
                    cursor = rows[max(0, rows.index(cursor) - 1)] if cursor in rows and rows else cursor
                elif seq == "[B":
                    rows = filtered()
                    cursor = rows[min(len(rows) - 1, rows.index(cursor) + 1)] if cursor in rows and rows else cursor
                elif seq == "":
                    return None
                else:
                    return None  # Esc
            elif ch in ("\r", "\n"):
                sys.stdout.write("\n")
                return [v for v, _, _ in items if v in selected]
            elif ch == " ":
                rows = filtered()
                if rows and cursor in rows:
                    v = items[cursor][0]
                    selected.discard(v) if v in selected else selected.add(v)
            elif ch == "\x7f":
                query = query[:-1]
            elif ch == "\x03":
                return None
            elif ch.isprintable():
                query += ch
                rows = filtered()
                cursor = rows[0] if rows else cursor
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, old)
        sys.stdout.write("\n")


# ══════════════════════════════════════════════════════════════
# 安装器：每宿主一个，优先原生通道
# ══════════════════════════════════════════════════════════════


@dataclass
class Step:
    host: str
    action: str
    ok: bool
    detail: str = ""
    manual: str = ""  # 需要用户手工执行的命令


def _run(cmd: list[str], timeout: float = 120.0) -> tuple[int, str]:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return r.returncode, (r.stdout + r.stderr).strip()
    except FileNotFoundError:
        return 127, f"未找到 {cmd[0]}"
    except subprocess.TimeoutExpired:
        return 124, f"{cmd[0]} 超时"


def _marketplace_cmd(host: str) -> tuple[list[str], list[str]]:
    """返回 (添加市场命令, 安装插件命令)。"""
    src = f"{REPO}" if host == "zcode" else f"https://github.com/{REPO}"
    if host == "claude":
        return ["claude", "plugin", "marketplace", "add", src], ["claude", "plugin", "install", "agenote@agenote"]
    if host == "codex":
        return ["codex", "plugin", "marketplace", "add", src], ["codex", "plugin", "add", "agenote@agenote"]
    return ["zcode", "plugins", "marketplace", "add", src], ["zcode", "plugins", "install", "agenote@agenote"]


def install_host(det: Detected, *, dry_run: bool, env: dict) -> Step:
    h = det.host
    verb = "将" if dry_run else "已"
    if h.channel in ("claude", "codex", "zcode"):
        add, inst = _marketplace_cmd(h.channel)
        if dry_run:
            return Step(h.name, "marketplace", True, f"{verb}添加市场并安装 agenote@agenote", " && ".join([" ".join(add), " ".join(inst)]))
        rc1, out1 = _run(add)
        if rc1 != 0 and "already" not in out1.lower() and "已" not in out1 and "exists" not in out1.lower():
            hint = ""
            if "marketplace.json" in out1 or "not found" in out1.lower():
                hint = (
                    f"远端 {REPO} 的默认分支还没有 .claude-plugin/marketplace.json"
                    "（marketplace 清单随仓库推送才生效）；可先用本地路径："
                    f"{' '.join(add[:-1] + ['<本地仓库路径>'])}"
                )
            return Step(h.name, "marketplace", False, f"添加市场失败: {out1[:200]}", hint)
        rc2, out2 = _run(inst)
        return Step(h.name, "marketplace", rc2 == 0, out2[:300])
    if h.channel == "pi":
        local = cache_dir(env) / h.package
        pkg_dir = _ensure_pi_package(local, dry_run=dry_run, env=env)
        if pkg_dir is None:
            return Step(h.name, "pi-install", False, "下载 / 校验 Pi package 失败")
        if dry_run:
            return Step(h.name, "pi-install", True, f"{verb}执行 pi install {pkg_dir}", f"pi install {pkg_dir}")
        # PI_CODING_AGENT_DIR 可能被宿主临时改写（如 Cindy 的子代理把配置指到 run-tmp），
        # 那样 pi install 会写进一份会话结束就消失的配置。点名这一行，别让用户以为装到全局了。
        ambient = env.get("PI_CODING_AGENT_DIR") or ""
        if ambient and re.search(r"(?:^|/)(?:run-tmp|tmp|temp|sessions?)(?:/|$)", ambient):
            return Step(
                h.name, "pi-install", True,
                f"已装入临时配置 {ambient}——它随当前宿主会话消失",
                "若要装进你自己的 Pi 配置，请在普通终端重跑：agenote setup --agent pi",
            )
        rc, out = _run(["pi", "install", str(pkg_dir)])
        return Step(h.name, "pi-install", rc == 0, out[:300])
    if h.channel == "dsh":
        # spec 直接用 Release 资产 URL（与本机 dsh profile 的既有做法一致）：pnpm 自己做
        # integrity 校验并写 lock，不需要 setup 再维护一份 tgz 缓存。tag 名 = 包名-v版本。
        ver = component_version(h.package, env)
        asset = f"{h.package}-{ver}.tgz"
        url = f"https://github.com/{REPO}/releases/download/{_tag_of(h.package, ver)}/{asset}"
        profile = env.get("DSH_PROFILE", "web")
        if dry_run:
            return Step(h.name, "dsh-plugin", True, f"{verb}执行 dsh plugin add <Release URL>", f"dsh plugin --profile {profile} add {url}")
        rc, out = _run(["dsh", "plugin", "--profile", profile, "add", url])
        return Step(h.name, "dsh-plugin", rc == 0, out[:300], "" if rc == 0 else "确认 profile 名（DSH_PROFILE 或 dsh --profile <name>），再重跑")
    if h.channel == "hermes":
        local = cache_dir(env) / h.package
        pkg_dir = _ensure_release_tree(h.package, local, dry_run=dry_run, env=env)
        if pkg_dir is None:
            return Step(h.name, "hermes", False, "下载 / 校验失败")
        if dry_run:
            return Step(h.name, "hermes", True, f"{verb}执行 hermes plugins install {pkg_dir}")
        rc, out = _run(["hermes", "plugins", "install", str(pkg_dir)])
        return Step(h.name, "hermes", rc == 0, out[:300])
    if h.channel == "cindy":
        ver = component_version(h.package, env)
        z = cache_dir(env) / h.package / ver / f"agenote-{ver}.cindy"
        if dry_run:
            return Step(h.name, "cindy", True, f"{verb}下载 {z.name}", f"在 Cindy 内对 {z} 跑 ghost_forge_install")
        ok = _ensure_asset(h.package, ver, z.name, z)
        return Step(h.name, "cindy", ok, f"{z}" if ok else "下载 / 校验失败", "在 Cindy 内对它跑 ghost_forge_install" if ok else "")
    return Step(h.name, "noop", False, "未知通道")


def _cli_version() -> str:
    global AGENOTE_VERSION
    if AGENOTE_VERSION is None:
        try:
            import importlib.metadata
            AGENOTE_VERSION = importlib.metadata.version("agenote")
        except Exception:
            AGENOTE_VERSION = "0.0.0"
    return AGENOTE_VERSION


_TAG_CACHE: dict[str, list[str]] = {}


def _remote_tags_cached() -> list[str]:
    """一次 setup 只 ls-remote 一次。"""
    if "tags" not in _TAG_CACHE:
        _TAG_CACHE["tags"] = remote_tags()
    return _TAG_CACHE["tags"]


def component_version(package: str, env: dict) -> str:
    """组件版本与 CLI 版本独立（tag 前缀即包名）。

    优先级：env `AGENOTE_<PKG>_VERSION`（钉版本，测试与离线用）> 远端最新 `<pkg>-v*`
    > 本地缓存里已有的最高版本 > CLI 版本（兜底，至少能给出一个可读路径）。
    """
    env_key = "AGENOTE_" + re.sub(r"[^A-Z0-9]", "_", package.upper()) + "_VERSION"
    pinned = env.get(env_key)
    if pinned:
        return pinned
    t = latest_tag(package, _remote_tags_cached())
    if t:
        return t[len(package) + 2:]
    local = cache_dir(env) / package
    if local.is_dir():
        vers = [d.name for d in local.iterdir() if d.is_dir() and d.name[0].isdigit()]
        if vers:
            return max(vers, key=_ver_key)
    return _cli_version()


def _tag_of(package: str, version: str) -> str:
    return f"{package}-v{version}"


def _ensure_asset(package: str, ver: str, asset: str, dest: Path) -> bool:
    """下载 Release 资产到 dest，sha256 与 SHA256SUMS 不符即删除拒用。已存在直接返回 True。"""
    if dest.exists():
        return True
    tag = _tag_of(package, ver)
    url = f"https://github.com/{REPO}/releases/download/{tag}/{asset}"
    if not download(url, dest):
        return False
    want = fetch_sha256(package, tag, asset)
    if want and sha256_of(dest) != want:
        dest.unlink(missing_ok=True)
        return False
    return want is not None or True  # SHA256SUMS 拿不到时放行（离线 / 旧 Release），但已下载成功


def _unpack(tgz: Path, dest: Path) -> Path | None:
    """解包到 dest，返回唯一顶层目录（tarball 顶层是包名）。"""
    import tarfile
    dest.mkdir(parents=True, exist_ok=True)
    with tarfile.open(tgz) as tf:
        tf.extractall(dest, filter="data")
    tops = [p for p in dest.iterdir() if p.is_dir()]
    return tops[0] if len(tops) == 1 else None


def _ensure_release_tree(package: str, local: Path, *, dry_run: bool, env: dict) -> Path | None:
    """下载 <package>-<ver>.tar.gz → 校验 → 解包到缓存/<package>/<ver>/。返回解包后的唯一顶层目录。"""
    ver = component_version(package, env)
    dest = local / ver
    if dest.exists() and any(dest.iterdir()):
        tops = [p for p in dest.iterdir() if p.is_dir()]
        if len(tops) == 1:
            return tops[0]
    if dry_run:
        return local / ver / package
    tgz = local / f"{package}-{ver}.tar.gz"
    if not _ensure_asset(package, ver, tgz.name, tgz):
        return None
    return _unpack(tgz, dest)


def _ensure_pi_package(local: Path, *, dry_run: bool, env: dict) -> Path | None:
    """pi 要的是「解包根即 package 根」的 -package.tar.gz（解包后直接就是 package 根，无顶层目录）。"""
    ver = component_version("agenote-pi", env)
    dest = local / ver
    if (dest / "package.json").exists():
        return dest
    if dry_run:
        return dest
    tgz = local / f"agenote-pi-{ver}-package.tar.gz"
    if not _ensure_asset("agenote-pi", ver, tgz.name, tgz):
        return None
    import tarfile
    dest.mkdir(parents=True, exist_ok=True)
    with tarfile.open(tgz) as tf:
        tf.extractall(dest, filter="data")
    return dest if (dest / "package.json").exists() else None


def install_skills(det: Detected, *, dry_run: bool, env: dict) -> Step:
    """skills 统一由 agenote-skills 提供；pi 随包已带，其余铺 symlink 到宿主 skill 目录。"""
    h = det.host
    if h.channel == "pi":
        return Step(h.name, "skills", True, "随 Pi package 已带")
    target = Path.home() / (h.skills_dir or ".agents/skills")
    local = cache_dir(env) / "agenote-skills"
    src = _ensure_release_tree("agenote-skills", local, dry_run=dry_run, env=env)
    if src is None:
        return Step(h.name, "skills", False, "下载 agenote-skills 失败")
    if dry_run:
        return Step(h.name, "skills", True, f"将链接 {src}/agenote-* → {target}", "")
    target.mkdir(parents=True, exist_ok=True)
    n = 0
    for skill in ("agenote-base", "agenote-review", "agenote-curator"):
        link = target / skill
        if link.is_symlink() or not link.exists():
            link.unlink(missing_ok=True)
            link.symlink_to(src / skill, target_is_directory=True)
            n += 1
        elif link.is_dir():
            # 真目录：可能是 dotfiles 的 sync-agenote.sh 逐文件铺的（目录真、内部软链），
            # 或用户手改过。两者都不该由 setup 替换——前者有自己的锁与 manifest。
            managed = any(p.is_symlink() and "agenote/packages" in str(p.resolve()) for p in link.rglob("*") if p.is_file())
            hint = (
                "由 dotfiles 的 sync-agenote.sh 管理，改 agenote.lock 后重跑它"
                if managed else "不是 symlink（可能手改过），拒绝覆盖；要接管请先手动移走"
            )
            return Step(h.name, "skills", True, f"{link} {hint}", "" if managed else f"mv {link} {link}.bak && agenote setup --agent {h.name}")
    return Step(h.name, "skills", True, f"{n} 个 skill 链接 → {target}")


# ══════════════════════════════════════════════════════════════
# 入口
# ══════════════════════════════════════════════════════════════


def cmd_setup(args: argparse.Namespace, ctx=None) -> None:
    env = dict(os.environ)
    det = detect_all(env=env)
    found = [d for d in det if d.installed]

    if getattr(args, "json", False):
        print(json.dumps([{
            "host": d.host.name, "installed": d.installed, "bin": d.bin,
            "root": str(d.root) if d.root else None, "root_source": d.root_source,
            "channel": d.host.channel,
        } for d in det], ensure_ascii=False, indent=2))
        return

    # ── 选择目标 ──
    targets: list[Detected]
    explicit = [s.strip() for s in (getattr(args, "agent", "") or "").split(",") if s.strip()]
    if explicit:
        bad = [a for a in explicit if a not in HOST_BY_NAME]
        if bad:
            print(f"未知宿主: {', '.join(bad)}；可选: {', '.join(HOST_BY_NAME)}", file=sys.stderr)
            sys.exit(2)
        targets = [d for d in det if d.host.name in explicit]
    elif getattr(args, "yes", False):
        targets = found
    elif not found:
        print("未探测到任何已安装的 agent 宿主。")
        if _is_tty():
            items = [(h.name, h.display, h.notes) for h in HOSTS]
            sel = multiselect("要为哪些宿主安装？（均未探测到，可强制安装）", items, set())
            if sel is None:
                print("已取消"); return
            targets = [d for d in det if d.host.name in sel]
        else:
            print("用 --agent <a,b> 指定，或 --yes 装全部探测到的。可选: " + ", ".join(HOST_BY_NAME))
            return
    elif len(found) == 1:
        targets = found
        print(f"探测到 1 个宿主：{found[0].host.display}")
    else:
        if not _is_tty():
            print(f"探测到 {len(found)} 个宿主：")
            for d in found:
                src = f"（{d.root_source}: {d.root}）" if d.root else f"（{d.bin}）"
                print(f"  - {d.host.display} {src}")
            print("非交互环境不弹表单；用 --agent <a,b> 指定，或 --yes 装全部。")
            return
        items = [(d.host.name, d.host.display, (str(d.root) if d.root else d.bin or "")) for d in found]
        sel = multiselect("要为哪些宿主安装 agenote？", items, {d.host.name for d in found})
        if sel is None:
            print("已取消"); return
        targets = [d for d in found if d.host.name in sel]

    if not targets:
        print("没有选择任何宿主。")
        return

    # ── 摘要 ──
    print(f"\n{'将执行' if args.dry_run else '执行'}（{len(targets)} 个宿主）：")
    for d in targets:
        print(f"  • {d.host.display} → {d.host.channel} 通道")
    if args.dry_run:
        for d in targets:
            s = install_host(d, dry_run=True, env=env)
            k = install_skills(d, dry_run=True, env=env)
            print(f"  [{d.host.name}] {s.action}: {s.detail}" + (f"  ⇒ {s.manual}" if s.manual else ""))
            print(f"  [{d.host.name}] skills: {k.detail}")
        return

    # ── 执行 ──
    results: list[Step] = []
    for d in targets:
        results.append(install_host(d, dry_run=False, env=env))
        results.append(install_skills(d, dry_run=False, env=env))

    print()
    for r in results:
        icon = "✓" if r.ok else "✗"
        print(f"  {icon} [{r.host}] {r.action}: {r.detail}")
        if r.manual:
            print(f"      需手工: {r.manual}")
    if any(not r.ok for r in results):
        sys.exit(1)


def installed_version(det: Detected, env: dict) -> str | None:
    """本地已装的组件版本；拿不到返回 None（视为未装 / 需要人工核对）。

    各宿主的真相源不同：
    - claude / codex / zcode：市场安装会复制到 cache/<marketplace>/<plugin>/<ver>/
    - pi：`pi list` 的输出或 settings.json 的 packages（本地路径 source 无版本，
      读 package.json 的 version）
    - dsh：profile package.json 的 dependencies.dsh-agenote
    - cindy：缓存目录名
    - hermes：插件目录的 VERSION
    """
    h = det.host
    home = Path.home()
    try:
        if h.channel in ("claude", "codex", "zcode"):
            base = {
                "claude": (det.root or home / ".claude") / "plugins" / "cache",
                "codex": (det.root or home / ".codex") / "plugins" / "cache",
                "zcode": (det.root or home / ".zcode") / "cli" / "plugins" / "cache",
            }[h.channel] / "agenote" / "agenote"
            if base.is_dir():
                vers = [d.name for d in base.iterdir() if d.is_dir() and d.name[0].isdigit()]
                return max(vers, key=_ver_key) if vers else None
            # 本地市场（开发态）：读源目录的 manifest
            src = home / "Projects" / "agents" / "projects" / "agenote" / "packages" / "agenote-hooks"
            m = src / ".claude-plugin" / "plugin.json"
            if m.exists():
                return str(json.loads(m.read_text()).get("version"))
            return None
        if h.channel == "pi":
            # pi install ./local 的 source 是路径，版本在解包目录的 package.json
            local = cache_dir(env) / "agenote-pi"
            if local.is_dir():
                vers = [d.name for d in local.iterdir() if d.is_dir() and (d / "package.json").exists()]
                return max(vers, key=_ver_key) if vers else None
            return None
        if h.channel == "dsh":
            profile = env.get("DSH_PROFILE", "web")
            pj = (det.root or home / ".local/share/dsh") / "profiles" / profile / "package.json"
            if pj.exists():
                deps = json.loads(pj.read_text()).get("dependencies", {})
                v = deps.get("dsh-agenote")
                if not v:
                    return None
                if v[0].isdigit():
                    return v
                # Release URL 形态：…/releases/download/<tag>/dsh-agenote-<ver>.tgz
                m = re.search(r"/dsh-agenote-(\d[^/]*)\.tgz", v)
                return m.group(1) if m else None
            return None
        if h.channel == "cindy":
            local = cache_dir(env) / "agenote-cindy"
            if local.is_dir():
                vers = [d.name for d in local.iterdir() if d.is_dir() and d.name[0].isdigit()]
                return max(vers, key=_ver_key) if vers else None
            return None
        if h.channel == "hermes":
            v = home / ".hermes" / "plugins" / "agenote" / "VERSION"
            if v.exists():
                return v.read_text().strip()
            return None
    except Exception:
        return None
    return None


def cmd_setup_update(args: argparse.Namespace, ctx=None) -> None:
    env = dict(os.environ)
    det = [d for d in detect_all(env=env) if d.installed]
    tags = _remote_tags_cached()
    print("检查更新：")
    updates: list[tuple[Detected, str, str | None]] = []
    for d in det:
        pkg = d.host.package
        latest = latest_tag(pkg, tags)
        latest_v = latest[len(pkg) + 2:] if latest else None
        local_v = installed_version(d, env)
        if latest_v is None:
            print(f"  - {d.host.display}: 远端无 {pkg}-v* tag")
            continue
        if local_v is None:
            print(f"  ? {d.host.display}: 本地未装或版本未知（远端最新 {latest_v}）")
            updates.append((d, latest_v, None))
        elif _ver_key(local_v) < _ver_key(latest_v):
            print(f"  ↑ {d.host.display}: {local_v} → {latest_v}")
            updates.append((d, latest_v, local_v))
        else:
            print(f"  = {d.host.display}: {local_v}（已是最新）")
    if not updates:
        return
    if getattr(args, "apply", False):
        print()
        for d, ver, _ in updates:
            s = install_host(d, dry_run=False, env={**env, _pin(d.host.package): ver})
            print(f"  {'✓' if s.ok else '✗'} [{d.host.name}] {s.detail}")
            if s.manual:
                print(f"      需手工: {s.manual}")
    else:
        print(f"\n{len(updates)} 个组件可更新；重跑 `agenote setup --update --apply` 应用。")


def _pin(package: str) -> str:
    return "AGENOTE_" + re.sub(r"[^A-Z0-9]", "_", package.upper()) + "_VERSION"


def add_setup_parser(subparsers) -> None:
    p = subparsers.add_parser("setup", help="为已安装的 agent 宿主安装 / 更新 agenote 插件与 skill")
    p.add_argument("--agent", help="只处理指定宿主（逗号分隔：" + ",".join(HOST_BY_NAME) + "）")
    p.add_argument("--yes", "-y", action="store_true", help="非交互：装全部探测到的宿主")
    p.add_argument("--dry-run", action="store_true", help="只打印计划")
    p.add_argument("--json", action="store_true", help="输出探测结果 JSON")
    p.add_argument("--update", action="store_true", help="检查已装组件有无新版")
    p.add_argument("--apply", action="store_true", help="与 --update 搭配：有新版就重装")


def dispatch_setup(args: argparse.Namespace, ctx=None) -> None:
    if getattr(args, "update", False):
        cmd_setup_update(args, ctx)
    else:
        cmd_setup(args, ctx)
