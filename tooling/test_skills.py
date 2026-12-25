from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

MODULE_PATH = Path(__file__).with_name("skills.py")
SPEC = importlib.util.spec_from_file_location("skills_tool", MODULE_PATH)
assert SPEC and SPEC.loader
skills = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(skills)


def make_tarball(repo: str, sha: str, files: dict[str, object]) -> bytes:
    buffer = io.BytesIO()
    root = f"{repo.split('/')[-1]}-{sha}"
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for path, value in files.items():
            if isinstance(value, tuple):
                raw, mode = value
                data = raw.encode("utf-8") if isinstance(raw, str) else raw
            elif isinstance(value, str):
                data, mode = value.encode("utf-8"), 0o644
            else:
                data, mode = value, 0o644
            info = tarfile.TarInfo(f"{root}/{path}")
            info.size = len(data)
            info.mode = mode
            archive.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


class SkillsToolTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)
        self.skills_dir = self.root / ".agents/skills"
        self.skills_dir.mkdir(parents=True)
        self.demo_dir = self.skills_dir / "demo"
        self.demo_dir.mkdir()
        (self.demo_dir / "SKILL.md").write_text("# Demo\n", encoding="utf-8")
        self.source = "owner/repo"
        self.old_commit = "a" * 40
        self.new_commit = "b" * 40
        self.skill_path = "skills/demo/SKILL.md"

    def write_lock(self, entries: dict[str, dict]) -> None:
        lock = {"version": 1, "skills": entries}
        (self.root / skills.LOCK_NAME).write_text(
            json.dumps(lock, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )

    def upstream_entry(self, name: str = "demo", **overrides: object) -> dict:
        skill_dir = self.skills_dir / name
        entry = {
            "source": self.source,
            "sourceType": "github",
            "skillPath": self.skill_path,
            "commit": self.old_commit,
            "computedHash": skills.hash_skill_dir(skill_dir),
        }
        entry.update(overrides)
        return entry

    def project_entry(self, name: str = "local") -> dict:
        skill_dir = self.skills_dir / name
        skill_dir.mkdir(exist_ok=True)
        if not (skill_dir / "SKILL.md").exists():
            (skill_dir / "SKILL.md").write_text("# Local\n", encoding="utf-8")
        return {
            "sourceType": "project",
            "computedHash": skills.hash_skill_dir(skill_dir),
        }

    def read_lock(self) -> dict:
        return json.loads((self.root / skills.LOCK_NAME).read_text(encoding="utf-8"))

    def new_tar(self, commit: str | None = None) -> bytes:
        return make_tarball(
            self.source,
            commit or self.new_commit,
            {
                self.skill_path: ("# Demo v2\n", 0o755),
                "skills/demo/extra.txt": "extra\n",
                "skills/other/SKILL.md": "# Other\n",
                "README.md": "# repo\n",
            },
        )

    def test_hash_is_order_independent_and_content_sensitive(self) -> None:
        files = [("a.txt", b"one"), ("dir/b.txt", b"two")]
        self.assertEqual(skills.hash_files(files), skills.hash_files(list(reversed(files))))
        self.assertEqual(skills.hash_skill_dir(self.demo_dir), skills.hash_files([("SKILL.md", b"# Demo\n")]))
        self.assertNotEqual(skills.hash_files(files), skills.hash_files([("a.txt", b"one!"), ("dir/b.txt", b"two")]))

    def test_check_passes_and_reports_drift(self) -> None:
        entries = {"demo": self.upstream_entry(), "local": self.project_entry()}
        self.write_lock(entries)
        self.assertEqual(skills.check_root(self.root), [])

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(skills.main(["--root", str(self.root), "check"]), 0)
        self.assertIn("上游锁定 1", out.getvalue())

        (self.demo_dir / "SKILL.md").write_text("# changed\n", encoding="utf-8")
        errors = skills.check_root(self.root)
        self.assertTrue(any("computedHash 不匹配" in error for error in errors))

    def test_check_finds_unregistered_missing_and_bad_fields(self) -> None:
        self.write_lock(
            {
                "demo": self.upstream_entry(commit="not-a-sha"),
                "ghost": self.upstream_entry(),
            }
        )
        (self.skills_dir / "extra").mkdir()
        errors = skills.check_root(self.root)
        joined = "\n".join(errors)
        self.assertIn("ghost: 锁内 skill", joined)
        self.assertIn("extra: 未登记", joined)
        self.assertIn("commit 缺失或不是 40 位", joined)

        bad = self.upstream_entry()
        bad["sourceType"] = "gitlab"
        self.write_lock({"demo": bad})
        self.assertIn("不支持的 sourceType", "\n".join(skills.check_root(self.root)))

    def test_extract_skill_only_takes_skill_directory(self) -> None:
        tarball = make_tarball(
            self.source,
            self.new_commit,
            {
                "skills/demo/SKILL.md": ("# new\n", 0o755),
                "skills/demo/scripts/run.sh": ("#!/bin/sh\n", 0o750),
                "skills/other/SKILL.md": "# other",
                "README.md": "# readme",
            },
        )
        files = skills.extract_skill(tarball, self.skill_path)
        self.assertEqual(sorted(files), ["SKILL.md", "scripts/run.sh"])
        self.assertEqual(files["SKILL.md"], (b"# new\n", 0o755))
        self.assertEqual(files["scripts/run.sh"][1], 0o750)
        with self.assertRaises(skills.SkillsError):
            skills.extract_skill(tarball, "skills/missing/SKILL.md")

    def test_update_rewrites_content_and_lock(self) -> None:
        (self.demo_dir / "stale.txt").write_text("old\n", encoding="utf-8")
        self.write_lock({"demo": self.upstream_entry(), "local": self.project_entry()})
        tarball = self.new_tar()
        with patch.object(skills, "resolve_default_head", return_value=self.new_commit), patch.object(
            skills, "download_tarball", return_value=tarball
        ) as download:
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(skills.update_root(self.root, None, False), 0)
        download.assert_called_once_with(self.source, self.new_commit)
        files = skills.collect_files(self.demo_dir)
        self.assertEqual(dict(files), {"SKILL.md": b"# Demo v2\n", "extra.txt": b"extra\n"})
        self.assertEqual((self.demo_dir / "SKILL.md").stat().st_mode & 0o777, 0o755)
        lock = self.read_lock()
        self.assertEqual(lock["skills"]["demo"]["commit"], self.new_commit)
        self.assertEqual(lock["skills"]["demo"]["computedHash"], skills.hash_skill_dir(self.demo_dir))
        self.assertEqual(lock["skills"]["local"]["sourceType"], "project")
        self.assertEqual(skills.check_root(self.root), [])

    def test_update_dry_run_does_not_write(self) -> None:
        self.write_lock({"demo": self.upstream_entry()})
        before = self.read_lock()
        tarball = self.new_tar()
        with patch.object(skills, "resolve_default_head", return_value=self.new_commit), patch.object(
            skills, "download_tarball", return_value=tarball
        ):
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(skills.update_root(self.root, None, True), 0)
        self.assertIn("[dry-run]", out.getvalue())
        self.assertEqual(self.read_lock(), before)
        self.assertEqual((self.demo_dir / "SKILL.md").read_text(encoding="utf-8"), "# Demo\n")

    def test_update_selected_and_project_rejected(self) -> None:
        second = self.skills_dir / "second"
        second.mkdir()
        (second / "SKILL.md").write_text("# Second\n", encoding="utf-8")
        self.write_lock(
            {
                "demo": self.upstream_entry(),
                "second": self.upstream_entry(
                    "second", skillPath="skills/second/SKILL.md"
                ),
                "local": self.project_entry(),
            }
        )
        with patch.object(skills, "resolve_default_head", return_value=self.new_commit), patch.object(
            skills, "download_tarball", return_value=self.new_tar()
        ):
            with contextlib.redirect_stdout(io.StringIO()):
                skills.update_root(self.root, ["demo"], False)
        lock = self.read_lock()
        self.assertEqual(lock["skills"]["demo"]["commit"], self.new_commit)
        self.assertEqual(lock["skills"]["second"]["commit"], self.old_commit)
        with self.assertRaises(skills.SkillsError):
            skills.update_root(self.root, ["local"], False)
        with self.assertRaises(skills.SkillsError):
            skills.update_root(self.root, ["missing"], False)
        with self.assertRaises(skills.SkillsError):
            skills.pin_root(self.root, "local", "deadbeef", False)

    def test_update_failure_leaves_existing_state(self) -> None:
        second = self.skills_dir / "z-last"
        second.mkdir()
        (second / "SKILL.md").write_text("# Last\n", encoding="utf-8")
        self.write_lock(
            {
                "demo": self.upstream_entry(),
                "z-last": self.upstream_entry("z-last"),
            }
        )
        before_lock = self.read_lock()
        broken = make_tarball(self.source, self.new_commit, {"skills/zzz/SKILL.md": "# x"})
        with patch.object(skills, "resolve_default_head", return_value=self.new_commit), patch.object(
            skills, "download_tarball", return_value=broken
        ):
            with self.assertRaises(skills.SkillsError):
                skills.update_root(self.root, None, False)
        self.assertEqual(self.read_lock(), before_lock)
        self.assertEqual((self.demo_dir / "SKILL.md").read_text(encoding="utf-8"), "# Demo\n")

    def test_update_reports_already_latest_without_download(self) -> None:
        self.write_lock({"demo": self.upstream_entry(commit=self.new_commit)})
        with patch.object(skills, "resolve_default_head", return_value=self.new_commit), patch.object(
            skills, "download_tarball"
        ) as download:
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(skills.update_root(self.root, None, False), 0)
        download.assert_not_called()
        self.assertIn("已是最新", out.getvalue())

    def test_install_restores_from_locked_commit(self) -> None:
        tarball = self.new_tar()
        entry = self.upstream_entry("demo", commit=self.new_commit)
        entry["computedHash"] = skills.hash_files(
            [("SKILL.md", b"# Demo v2\n"), ("extra.txt", b"extra\n")]
        )
        self.write_lock({"demo": entry, "local": self.project_entry()})
        (self.demo_dir / "SKILL.md").write_text("# drifted\n", encoding="utf-8")
        (self.demo_dir / "junk.txt").write_text("junk\n", encoding="utf-8")
        with patch.object(skills, "download_tarball", return_value=tarball):
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(skills.install_root(self.root, None), 0)
        self.assertEqual(
            dict(skills.collect_files(self.demo_dir)),
            {"SKILL.md": b"# Demo v2\n", "extra.txt": b"extra\n"},
        )
        self.assertEqual(skills.check_root(self.root), [])

        mismatched = self.upstream_entry("demo")
        mismatched["computedHash"] = "0" * 64
        self.write_lock({"demo": mismatched})
        with patch.object(skills, "download_tarball", return_value=tarball):
            with self.assertRaises(skills.SkillsError):
                skills.install_root(self.root, ["demo"])

    def test_pin_updates_commit_and_content(self) -> None:
        self.write_lock({"demo": self.upstream_entry()})
        tarball = self.new_tar()
        with patch.object(skills, "resolve_ref", return_value=self.new_commit) as resolve, patch.object(
            skills, "download_tarball", return_value=tarball
        ):
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(skills.pin_root(self.root, "demo", "v2", True), 0)
            self.assertIn("[dry-run]", out.getvalue())
            self.assertEqual(self.read_lock()["skills"]["demo"]["commit"], self.old_commit)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(skills.pin_root(self.root, "demo", "v2", False), 0)
        resolve.assert_called_with(self.source, "v2")
        lock = self.read_lock()
        self.assertEqual(lock["skills"]["demo"]["commit"], self.new_commit)
        self.assertEqual(lock["skills"]["demo"]["computedHash"], skills.hash_skill_dir(self.demo_dir))
        self.assertEqual(skills.check_root(self.root), [])

    def test_resolve_ref_prefers_branch_and_peeled_tag(self) -> None:
        sha = "c" * 40
        output = f"{sha}\trefs/tags/v1\n{self.new_commit}\trefs/tags/v1^{{}}\n"
        with patch.object(skills, "_run_git", return_value=output) as run_git:
            self.assertEqual(skills.resolve_ref(self.source, "v1"), self.new_commit)
        run_git.assert_called_once()
        with patch.object(skills, "_run_git") as run_git:
            self.assertEqual(skills.resolve_ref(self.source, self.old_commit), self.old_commit)
        run_git.assert_not_called()

    def test_list_prints_project_and_upstream(self) -> None:
        self.write_lock({"demo": self.upstream_entry(), "local": self.project_entry()})
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(skills.list_root(self.root), 0)
        text = out.getvalue()
        self.assertIn("demo", text)
        self.assertIn(self.old_commit[:12], text)
        self.assertIn("project", text)


if __name__ == "__main__":
    unittest.main()
