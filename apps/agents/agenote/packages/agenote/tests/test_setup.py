# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""agenote setup：探测、版本解析、安装器分派的离线测试（不起网络、不起宿主）。"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from agenote import setup
from agenote.setup import (
    HOST_BY_NAME,
    Detected,
    _resolve_root,
    _which_any,
    component_version,
    detect_all,
    latest_tag,
)


# ── 探测 ────────────────────────────────────────────────────────────────


def _fake_home(tmp_path: Path) -> Path:
    (tmp_path / ".config" / "codex").mkdir(parents=True)
    (tmp_path / ".local" / "share" / "dsh").mkdir(parents=True)
    (tmp_path / ".zcode").mkdir()
    return tmp_path


def test_detect_env_overrides_default(tmp_path):
    """配置根 env 优先：CLAUDE_CONFIG_DIR 指向别处时，~/.claude 不该被当成根。"""
    home = _fake_home(tmp_path)
    custom = tmp_path / "xdg-claude"
    custom.mkdir()
    env = {"CLAUDE_CONFIG_DIR": str(custom), "PATH": ""}
    d = {x.host.name: x for x in detect_all(home, env)}
    assert d["claude"].installed
    assert d["claude"].root == custom
    assert d["claude"].root_source == "env"


def test_detect_falls_back_to_default_dirs(tmp_path):
    """没有 env 时按默认目录逐个试；codex 的 ~/.codex 不存在要看第二个候选 ~/.config/codex。"""
    home = _fake_home(tmp_path)
    d = {x.host.name: x for x in detect_all(home, {"PATH": ""})}
    assert d["codex"].installed
    assert d["codex"].root == home / ".config" / "codex"
    assert d["codex"].root_source == "default"
    assert d["zcode"].installed
    assert not d["hermes"].installed
    assert not d["cindy"].installed


def test_detect_binary_without_root(tmp_path):
    """二进制在 PATH 上但配置根还没建（首次启动前）：算已安装，root 为 None。"""
    home = _fake_home(tmp_path)
    bindir = tmp_path / "bin"
    bindir.mkdir()
    exe = bindir / "hermes"
    exe.write_text("#!/bin/sh\n")
    exe.chmod(0o755)
    d = {x.host.name: x for x in detect_all(home, {"PATH": str(bindir)})}
    assert d["hermes"].installed
    assert d["hermes"].bin == str(exe)
    assert d["hermes"].root is None


def test_resolve_root_expanduser(tmp_path):
    h = HOST_BY_NAME["codex"]
    root, src = _resolve_root(h, tmp_path, {"CODEX_HOME": "~/codex-elsewhere"})
    assert src == "env"
    assert "~" not in str(root)


def test_which_any_skips_non_executable(tmp_path):
    (tmp_path / "pi").write_text("not executable")
    assert _which_any(("pi",), {"PATH": str(tmp_path)}) is None


# ── 版本 ────────────────────────────────────────────────────────────────


def test_latest_tag_picks_highest_and_skips_prerelease():
    tags = [
        "agenote-hooks-v0.1.0", "agenote-hooks-v0.1.10", "agenote-hooks-v0.2.0-beta",
        "agenote-v0.2.5", "agenote-pi-v0.1.1", "v0.1.5",
    ]
    assert latest_tag("agenote-hooks", tags) == "agenote-hooks-v0.1.10"
    assert latest_tag("agenote-pi", tags) == "agenote-pi-v0.1.1"
    assert latest_tag("dsh-agenote", tags) is None


def test_component_version_priority(tmp_path, monkeypatch):
    """env 钉版本 > 远端最新 > 本地缓存最高 > CLI 版本兜底。"""
    cache = tmp_path / "cache"
    monkeypatch.setattr(setup, "cache_dir", lambda env=None: cache)
    monkeypatch.setattr(setup, "_remote_tags_cached", lambda: ["agenote-skills-v0.2.2", "agenote-skills-v0.2.1"])
    monkeypatch.setattr(setup, "_cli_version", lambda: "9.9.9")

    assert component_version("agenote-skills", {}) == "0.2.2"
    assert component_version("agenote-skills", {"AGENOTE_AGENOTE_SKILLS_VERSION": "0.1.0"}) == "0.1.0"

    monkeypatch.setattr(setup, "_remote_tags_cached", lambda: [])
    (cache / "agenote-skills" / "0.2.0").mkdir(parents=True)
    (cache / "agenote-skills" / "0.2.1").mkdir()
    (cache / "agenote-skills" / "notafile").mkdir()
    assert component_version("agenote-skills", {}) == "0.2.1"

    monkeypatch.setattr(setup, "cache_dir", lambda env=None: tmp_path / "empty")
    assert component_version("agenote-skills", {}) == "9.9.9"


# ── 安装器分派（mock 子进程与网络）────────────────────────────────────────


def _det(name: str) -> Detected:
    h = HOST_BY_NAME[name]
    return Detected(h, True, f"/bin/{name}", None, "")


def test_marketplace_channels_use_native_cli(monkeypatch, tmp_path):
    """claude / codex / zcode 必须调各自的原生命令，而不是自己铺文件。"""
    calls: list[list[str]] = []
    monkeypatch.setattr(setup, "_run", lambda cmd, timeout=120.0: (calls.append(cmd), (0, "ok"))[1])
    for name, first, second in (
        ("claude", "claude", ["plugin", "marketplace", "add"]),
        ("codex", "codex", ["plugin", "marketplace", "add"]),
        ("zcode", "zcode", ["plugins", "marketplace", "add"]),
    ):
        calls.clear()
        step = setup.install_host(_det(name), dry_run=False, env={})
        assert step.ok, step.detail
        assert calls[0][0] == first and calls[0][1:4] == second
        assert "agenote@agenote" in calls[1]


def test_marketplace_failure_is_reported(monkeypatch):
    monkeypatch.setattr(setup, "_run", lambda cmd, timeout=120.0: (0, "added") if "add" in cmd[1:4] and "marketplace" in cmd else (1, "boom"))
    step = setup.install_host(_det("claude"), dry_run=False, env={})
    assert not step.ok and "boom" in step.detail


def test_dsh_passes_release_url_to_pnpm(monkeypatch, tmp_path):
    """dsh 的 spec 是 Release 资产 URL（与本机 profile 既有做法一致），不经本地缓存。"""
    calls: list[list[str]] = []
    monkeypatch.setattr(setup, "_ensure_asset", lambda *a, **k: pytest.fail("dsh 不该走本地缓存"))
    monkeypatch.setattr(setup, "component_version", lambda pkg, env: "0.2.0")
    monkeypatch.setattr(setup, "_run", lambda cmd, timeout=120.0: (calls.append(cmd), (0, "ok"))[1])
    step = setup.install_host(_det("dsh"), dry_run=False, env={"DSH_PROFILE": "custom"})
    assert step.ok
    assert calls[0][:5] == ["dsh", "plugin", "--profile", "custom", "add"]
    assert calls[0][5] == "https://github.com/ShineBreaker/agenote/releases/download/dsh-agenote-v0.2.0/dsh-agenote-0.2.0.tgz"


def test_dsh_installed_version_parses_release_url(tmp_path, monkeypatch):
    """profile package.json 里是 Release URL 时，从 URL 尾部截版本号。"""
    home = tmp_path / "home"
    pj = home / ".local" / "share" / "dsh" / "profiles" / "web" / "package.json"
    pj.parent.mkdir(parents=True)
    pj.write_text(json.dumps({"dependencies": {"dsh-agenote": "https://github.com/ShineBreaker/agenote/releases/download/dsh-agenote-v0.1.4/dsh-agenote-0.1.4.tgz"}}))
    monkeypatch.setattr(Path, "home", lambda: home)
    det = Detected(HOST_BY_NAME["dsh"], True, None, None, "")
    assert setup.installed_version(det, {}) == "0.1.4"


def test_skills_symlink_into_host_dir(monkeypatch, tmp_path):
    """非 pi 宿主：三个 skill 以目录 symlink 铺到宿主 skills 目录；已是 symlink 的不重复建。"""
    src = tmp_path / "pkg" / "agenote-skills"
    for s in ("agenote-base", "agenote-review", "agenote-curator"):
        (src / s).mkdir(parents=True)
    home = tmp_path / "home"
    monkeypatch.setattr(Path, "home", lambda: home)
    monkeypatch.setattr(setup, "_ensure_release_tree", lambda pkg, local, dry_run, env: src)
    step = setup.install_skills(_det("claude"), dry_run=False, env={})
    assert step.ok
    link = home / ".claude" / "skills" / "agenote-base"
    assert link.is_symlink() and link.resolve() == (src / "agenote-base").resolve()


def test_skills_leaves_hand_made_dir_alone(monkeypatch, tmp_path):
    """真目录（非 symlink）不被替换：用户手改过的内容不能被 setup 覆盖，给出手动命令。"""
    src = tmp_path / "pkg" / "agenote-skills"
    (src / "agenote-base").mkdir(parents=True)
    home = tmp_path / "home"
    (home / ".claude" / "skills" / "agenote-base").mkdir(parents=True)
    (home / ".claude" / "skills" / "agenote-base" / "SKILL.md").write_text("hand edited")
    monkeypatch.setattr(Path, "home", lambda: home)
    monkeypatch.setattr(setup, "_ensure_release_tree", lambda pkg, local, dry_run, env: src)
    step = setup.install_skills(_det("claude"), dry_run=False, env={})
    assert step.ok  # 不是失败：是「保留」
    assert "拒绝覆盖" in step.detail and "mv " in step.manual
    assert (home / ".claude" / "skills" / "agenote-base" / "SKILL.md").read_text() == "hand edited"


def test_skills_recognizes_dotfiles_managed_dir(monkeypatch, tmp_path):
    """dotfiles sync-agenote.sh 铺的形态：目录是真的、内部文件是指向 cache 的 symlink。识别并提示改 lock。"""
    cache = tmp_path / ".cache" / "agenote" / "packages" / "agenote-skills" / "0.2.0" / "agenote-skills"
    (cache / "agenote-base").mkdir(parents=True)
    (cache / "agenote-base" / "SKILL.md").write_text("managed")
    home = tmp_path / "home"
    deployed = home / ".agents" / "skills" / "agenote-base"
    deployed.mkdir(parents=True)
    (deployed / "SKILL.md").symlink_to(cache / "agenote-base" / "SKILL.md")
    monkeypatch.setattr(Path, "home", lambda: home)
    monkeypatch.setattr(setup, "_ensure_release_tree", lambda pkg, local, dry_run, env: cache)
    step = setup.install_skills(_det("zcode"), dry_run=False, env={})
    assert step.ok and "sync-agenote.sh" in step.detail and step.manual == ""


def test_pi_skills_bundled():
    step = setup.install_skills(_det("pi"), dry_run=False, env={})
    assert step.ok and "随 Pi package" in step.detail


def test_dry_run_never_spawns_or_downloads(monkeypatch, tmp_path):
    """--dry-run 只打印计划：不跑子进程、不下载。"""
    monkeypatch.setattr(setup, "_run", lambda *a, **k: pytest.fail("dry-run 不该起子进程"))
    monkeypatch.setattr(setup, "download", lambda *a, **k: pytest.fail("dry-run 不该下载"))
    monkeypatch.setattr(setup, "cache_dir", lambda env=None: tmp_path)
    monkeypatch.setattr(setup, "component_version", lambda pkg, env: "0.0.1")
    for name in HOST_BY_NAME:
        s = setup.install_host(_det(name), dry_run=True, env={})
        assert s.ok, (name, s.detail)


def test_cli_json_listing(tmp_path, capsys):
    """`setup --json` 输出探测结果，不弹表单、不安装。"""
    from agenote.cli import _main  # noqa: F401  确认可导入
    det = detect_all(tmp_path, {"PATH": ""})
    payload = [{"host": d.host.name, "installed": d.installed} for d in det]
    assert set(x["host"] for x in payload) == set(HOST_BY_NAME)
    assert all(isinstance(x["installed"], bool) for x in payload)
    json.dumps(payload)  # 可序列化


def test_pi_warns_when_config_dir_is_ephemeral(monkeypatch, tmp_path):
    """PI_CODING_AGENT_DIR 指向 run-tmp 时不静默装进临时配置，而是明确提示。"""
    monkeypatch.setattr(setup, "cache_dir", lambda env=None: tmp_path)
    monkeypatch.setattr(setup, "_ensure_pi_package", lambda local, dry_run, env: tmp_path / "pkg")
    monkeypatch.setattr(setup, "_run", lambda *a, **k: pytest.fail("不该真的跑 pi install"))
    step = setup.install_host(
        _det("pi"), dry_run=False,
        env={"PI_CODING_AGENT_DIR": "/home/u/.config/Cindy/pi-agent-home/run-tmp/abc/bash-package-home"},
    )
    assert step.ok
    assert "临时配置" in step.detail
    assert "普通终端" in step.manual


def test_pi_installs_normally_without_ephemeral_dir(monkeypatch, tmp_path):
    calls = []
    monkeypatch.setattr(setup, "cache_dir", lambda env=None: tmp_path)
    monkeypatch.setattr(setup, "_ensure_pi_package", lambda local, dry_run, env: tmp_path / "pkg")
    monkeypatch.setattr(setup, "_run", lambda cmd, timeout=120.0: (calls.append(cmd), (0, "ok"))[1])
    step = setup.install_host(_det("pi"), dry_run=False, env={"PI_CODING_AGENT_DIR": "/home/u/.pi/agent"})
    assert step.ok and calls[0][:2] == ["pi", "install"]
