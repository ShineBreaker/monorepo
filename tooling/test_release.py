from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("release.py")
SPEC = importlib.util.spec_from_file_location("root_release", MODULE_PATH)
assert SPEC and SPEC.loader
release = importlib.util.module_from_spec(SPEC)
sys.modules["root_release"] = release
SPEC.loader.exec_module(release)


def git(root: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=root,
        capture_output=True,
        text=True,
        check=True,
    )
    return result.stdout.strip()


def make_git_repo(root: Path) -> None:
    git(root, "init", "-q", "-b", "main")
    git(root, "config", "user.name", "Release Test")
    git(root, "config", "user.email", "release-test@example.invalid")
    git(root, "config", "commit.gpgsign", "false")
    git(root, "config", "tag.gpgsign", "false")
    git(root, "add", ".")
    git(root, "commit", "-q", "-m", "test: baseline")


class VersionTests(unittest.TestCase):
    def test_add_versions_is_component_wise(self) -> None:
        self.assertEqual(release.add_versions("1.8.2", "0.0.1"), "1.8.3")
        self.assertEqual(release.add_versions("1.8.2", "1.0.0"), "2.8.2")
        self.assertEqual(release.add_versions("1.7.7.5", "0.0.0.1"), "1.7.7.6")
        self.assertEqual(release.add_versions("1.8.2", "0.0.0.1"), "1.8.2.1")

    def test_resolve_version_exact_and_increment(self) -> None:
        self.assertEqual(release.resolve_version("1.8.2", "+0.0.1"), "1.8.3")
        self.assertEqual(release.resolve_version("1.8.2", "1.9.0"), "1.9.0")
        self.assertEqual(release.resolve_version("1.8.2", "v1.9.0"), "1.9.0")
        with self.assertRaises(release.ReleaseError):
            release.resolve_version("1.8.2", "+x.y.z")

    def test_validate_version_rejects_non_semver_for_rust_projects(self) -> None:
        release.validate_version("bot-glance", "1.2.0-rc.1")
        release.validate_version("dsh-tui", "1.2.0")
        release.validate_version("dsh-glance", "1.2.0")
        release.validate_version("nosdshell", "1.7.7.4")
        with self.assertRaises(release.ReleaseError):
            release.validate_version("bot-glance", "1.2")
        with self.assertRaises(release.ReleaseError):
            release.validate_version("dsh-tui", "1.2")
            release.validate_version("dsh-glance", "1.2")
        with self.assertRaises(release.ReleaseError):
            release.validate_version("nosdshell", "1.2.3-beta")


class ChangelogTests(unittest.TestCase):
    def test_uses_existing_version_section(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "CHANGELOG.md"
            path.write_text(
                "# Changelog\n\n## [1.0.0] - 2026-12-01\n\n- done\n\n## [0.9.0]\n",
                encoding="utf-8",
            )
            changed, notes = release.prepare_changelog(path, "1.0.0", "2026-12-22")
            self.assertIsNone(changed)
            self.assertIn("- done", notes)

    def test_lands_unreleased_section_as_target_version(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "CHANGELOG.md"
            path.write_text(
                "# Changelog\n\n## [Unreleased]\n\n### Added\n- 新功能\n\n## [0.1.0]\n",
                encoding="utf-8",
            )
            changed, notes = release.prepare_changelog(path, "0.2.0", "2026-12-22")
            assert changed is not None
            self.assertIn("## [Unreleased]\n\n## [0.2.0] - 2026-12-22", changed)
            self.assertIn("### Added\n- 新功能", changed)
            self.assertIn("- 新功能", notes)

    def test_requires_existing_entry(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "CHANGELOG.md"
            path.write_text("# Changelog\n\n## [Unreleased]\n\n## [0.1.0]\n", encoding="utf-8")
            with self.assertRaisesRegex(release.ReleaseError, "Unreleased.*为空"):
                release.prepare_changelog(path, "0.2.0", "2026-12-22")
            path.write_text("# Changelog\n\n## [0.1.0]\n", encoding="utf-8")
            with self.assertRaisesRegex(release.ReleaseError, "请先把发布说明写进 CHANGELOG"):
                release.prepare_changelog(path, "0.2.0", "2026-12-22")


class VersionFileTests(unittest.TestCase):
    def test_agenote_hooks_manifests_stay_in_sync(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pkg = root / "apps/agents/agenote/packages/agenote-hooks"
            for rel in (
                ".claude-plugin/plugin.json",
                ".codex-plugin/plugin.json",
                ".zcode-plugin/plugin.json",
            ):
                path = pkg / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text('{"name": "agenote", "version": "0.1.0"}\n', encoding="utf-8")
            changes = release._update_agenote("agenote-hooks", "0.2.0", pkg)
            self.assertEqual(len(changes), 3)
            for text in changes.values():
                self.assertIn('"version": "0.2.0"', text)

    def test_nosdshell_update_sets_version_and_false(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pkg = root / "apps/linux/nosd/packages/nosdshell"
            source = pkg / "Commons/Version.qml"
            source.parent.mkdir(parents=True)
            source.write_text(
                'Singleton {\n  readonly property string baseVersion: "1.8.2"\n'
                "  readonly property bool isDevelopment: true\n}\n",
                encoding="utf-8",
            )
            changes = release._update_nosd("nosdshell", "1.8.3", pkg)
            text = changes[source]
            self.assertIn('baseVersion: "1.8.3"', text)
            self.assertIn("isDevelopment: false", text)

    def test_android_update_bumps_version_code(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "build.gradle.kts"
            source.write_text(
                'defaultConfig {\n        versionCode = 16\n        versionName = "1.3.0"\n}\n',
                encoding="utf-8",
            )
            text = release._update_android_build(
                source.read_text(encoding="utf-8"), "1.4.0", str(source), groovy=False
            )
            self.assertIn("versionCode = 17", text)
            self.assertIn('versionName = "1.4.0"', text)

    def test_bot_glance_updates_workspace_cargo_plugins_and_lock(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            pkg = Path(directory) / "apps/agents/bot-glance"
            workspace_crates = (
                "bot-glance",
                "bot-glance-core",
                "bot-glance-fixture-adapter",
            )
            (pkg / "plugins/bot-glance-alma-plugin").mkdir(parents=True)
            for crate in workspace_crates:
                member = pkg / "crates" / crate
                member.mkdir(parents=True)
                (member / "Cargo.toml").write_text(
                    f'[package]\nname = "{crate}"\nversion.workspace = true\n', encoding="utf-8"
                )
            (pkg / "Cargo.toml").write_text(
                '[workspace]\nmembers = ['
                + ', '.join(f'"crates/{name}"' for name in workspace_crates)
                + ']\n\n'
                '[workspace.package]\nversion = "1.3.2"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (pkg / "Cargo.lock").write_text(
                "\n".join(
                    f'[[package]]\nname = "{crate}"\nversion = "1.3.2"\n'
                    for crate in workspace_crates
                )
                + '\n[[package]]\nname = "serde"\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            (pkg / "plugins/bot-glance-alma-plugin/manifest.json").write_text(
                '{"id": "bot-glance", "version": "1.3.2"}\n', encoding="utf-8"
            )
            self.assertEqual(release._project_current("bot-glance", pkg), "1.3.2")
            changes = release._update_project("bot-glance", "1.3.3", pkg)
            self.assertEqual(
                set(changes),
                {
                    pkg / "Cargo.toml",
                    pkg / "Cargo.lock",
                    pkg / "plugins/bot-glance-alma-plugin/manifest.json",
                },
            )
            for path, text in changes.items():
                expected = '"version": "1.3.3"' if path.suffix == ".json" else 'version = "1.3.3"'
                self.assertIn(expected, text)
            for crate in workspace_crates:
                self.assertIn(f'name = "{crate}"\nversion = "1.3.3"', changes[pkg / "Cargo.lock"])
            self.assertIn('name = "serde"\nversion = "1.0.0"', changes[pkg / "Cargo.lock"])

    def test_dsh_glance_updates_package_plugins_and_lock(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            pkg = Path(directory) / "apps/agents/dsh-glance"
            for rel in ("plugins/dsh-glance-plugin", "plugins/dsh-glance-dsbot-plugin"):
                (pkg / rel).mkdir(parents=True)
            (pkg / "Cargo.toml").write_text(
                '[package]\nname = "dsh-glance"\nversion = "0.1.0"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (pkg / "Cargo.lock").write_text(
                '[[package]]\nname = "dsh-glance"\nversion = "0.1.0"\n', encoding="utf-8"
            )
            (pkg / "plugins/dsh-glance-plugin/package.json").write_text(
                '{"name": "dsh-glance-plugin", "version": "0.1.0"}\n', encoding="utf-8"
            )
            (pkg / "plugins/dsh-glance-dsbot-plugin/package.json").write_text(
                '{"name": "dsh-glance-dsbot-plugin", "version": "0.1.0"}\n', encoding="utf-8"
            )
            self.assertEqual(release._project_current("dsh-glance", pkg), "0.1.0")
            changes = release._update_project("dsh-glance", "0.1.1", pkg)
            self.assertEqual(
                set(changes),
                {
                    pkg / "Cargo.toml",
                    pkg / "Cargo.lock",
                    pkg / "plugins/dsh-glance-plugin/package.json",
                    pkg / "plugins/dsh-glance-dsbot-plugin/package.json",
                },
            )
            for path, text in changes.items():
                expected = '"version": "0.1.1"' if path.suffix == ".json" else 'version = "0.1.1"'
                self.assertIn(expected, text)

    def test_dsh_tui_updates_package_cargo_and_lock(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            pkg = Path(directory) / "apps/agents/dsh-tui"
            pkg.mkdir(parents=True)
            (pkg / "Cargo.toml").write_text(
                '[package]\nname = "dsh-tui"\nversion = "0.1.0"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (pkg / "Cargo.lock").write_text(
                '[[package]]\nname = "dsh-tui"\nversion = "0.1.0"\n', encoding="utf-8"
            )
            self.assertEqual(release._project_current("dsh-tui", pkg), "0.1.0")
            changes = release._update_project("dsh-tui", "0.1.1", pkg)
            self.assertEqual(set(changes), {pkg / "Cargo.toml", pkg / "Cargo.lock"})
            for text in changes.values():
                self.assertIn('version = "0.1.1"', text)


class LocalReleaseTests(unittest.TestCase):
    def make_pi_ui_repo(self) -> tuple[tempfile.TemporaryDirectory, Path]:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "tooling").mkdir()
        (root / "tooling/project-matrix.toml").write_text(
            '[[project]]\n'
            'name = "pi-ui"\n'
            'path = "apps/agents/pi-ui"\n'
            'taskfile = "apps/agents/pi-ui/justfile"\n'
            'kind = "typescript"\n'
            'release_profile = "pi-ui"\n'
            'release_prefixes = ["pi-ui-v"]\n',
            encoding="utf-8",
        )
        project = root / "apps/agents/pi-ui"
        project.mkdir(parents=True)
        (project / "package.json").write_text(
            '{\n  "name": "pi-ui",\n  "version": "0.4.0"\n}\n', encoding="utf-8"
        )
        (project / "CHANGELOG.md").write_text(
            "# Changelog\n\n## [Unreleased]\n\n- 新功能\n\n## [0.4.0] - 2026-12-13\n\n- 旧版本\n",
            encoding="utf-8",
        )
        make_git_repo(root)
        return tmp, root

    def test_local_release_updates_commits_and_tags(self) -> None:
        _, root = self.make_pi_ui_repo()
        result = release.perform_release(
            "pi-ui", "+0.0.1", push=False, root=root, today="2026-12-22"
        )
        self.assertEqual(result["version"], "0.4.1")
        self.assertEqual(result["tag"], "pi-ui-v0.4.1")
        package = json.loads((root / "apps/agents/pi-ui/package.json").read_text())
        self.assertEqual(package["version"], "0.4.1")
        changelog = (root / "apps/agents/pi-ui/CHANGELOG.md").read_text()
        self.assertIn("## [Unreleased]\n\n## [0.4.1] - 2026-12-22", changelog)
        self.assertIn("- 新功能", changelog)
        self.assertEqual(
            git(root, "log", "-1", "--format=%s"),
            "chore(release): pi-ui v0.4.1",
        )
        self.assertEqual(git(root, "rev-parse", "HEAD"), git(root, "rev-parse", "pi-ui-v0.4.1^{}"))
        self.assertEqual(git(root, "status", "--porcelain"), "")

    def test_dry_run_does_not_modify_files(self) -> None:
        _, root = self.make_pi_ui_repo()
        before = (root / "apps/agents/pi-ui/package.json").read_text()
        result = release.perform_release(
            "pi-ui", "+0.0.1", push=False, dry_run=True, root=root, today="2026-12-22"
        )
        self.assertEqual(result["version"], "0.4.1")
        self.assertEqual((root / "apps/agents/pi-ui/package.json").read_text(), before)
        self.assertEqual(git(root, "tag", "--list"), "")

    def test_uncommitted_release_changelog_is_included_in_release_commit(self) -> None:
        _, root = self.make_pi_ui_repo()
        changelog = root / "apps/agents/pi-ui/CHANGELOG.md"
        changelog.write_text(
            changelog.read_text(encoding="utf-8").replace("- 新功能", "- 未提交的新功能"),
            encoding="utf-8",
        )
        release.perform_release(
            "pi-ui", "+0.0.1", push=False, root=root, today="2026-12-22"
        )
        self.assertIn("- 未提交的新功能", changelog.read_text(encoding="utf-8"))
        self.assertEqual(git(root, "status", "--porcelain"), "")

    def test_release_refuses_dirty_worktree(self) -> None:
        _, root = self.make_pi_ui_repo()
        (root / "untracked.txt").write_text("x", encoding="utf-8")
        with self.assertRaisesRegex(release.ReleaseError, "不属于本次发版的改动"):
            release.perform_release("pi-ui", "+0.0.1", push=False, root=root, today="2026-12-22")

    def test_release_refuses_non_main_branch(self) -> None:
        _, root = self.make_pi_ui_repo()
        git(root, "switch", "-q", "-c", "feature")
        with self.assertRaisesRegex(release.ReleaseError, "必须在 main 分支"):
            release.perform_release("pi-ui", "+0.0.1", push=False, root=root, today="2026-12-22")

    def test_missing_changelog_entry_changes_nothing(self) -> None:
        _, root = self.make_pi_ui_repo()
        changelog = root / "apps/agents/pi-ui/CHANGELOG.md"
        changelog.write_text("# Changelog\n\n## [0.4.0] - 2026-12-13\n\n- 旧版本\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-q", "-m", "test: drop unreleased")
        before = (root / "apps/agents/pi-ui/package.json").read_text()
        with self.assertRaisesRegex(release.ReleaseError, "请先把发布说明写进 CHANGELOG"):
            release.perform_release("pi-ui", "+0.0.1", push=False, root=root, today="2026-12-22")
        self.assertEqual((root / "apps/agents/pi-ui/package.json").read_text(), before)


if __name__ == "__main__":
    unittest.main()
