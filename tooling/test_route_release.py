from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

MODULE_PATH = Path(__file__).with_name("route-release.py")
SPEC = importlib.util.spec_from_file_location("route_release", MODULE_PATH)
assert SPEC and SPEC.loader
route_release_module = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(route_release_module)


class ReleaseRoutingTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary_directory.name)
        (self.root / "tooling").mkdir()
        matrix = [
            "[[project]]",
            'name = "alpha"',
            'release_profile = "generic"',
            'release_prefixes = ["alpha-v"]',
            "",
            "[[project]]",
            'name = "termux"',
            'release_profile = "android-release"',
            'release_prefixes = ["termux-v"]',
            'release_event = "published"',
            "",
            "[[project]]",
            'name = "lzsync"',
            'release_profile = "lzsync"',
            'release_prefixes = ["lzsync-v"]',
        ]
        (self.root / "tooling/project-matrix.toml").write_text("\n".join(matrix) + "\n", encoding="utf-8")
        self.root_patch = patch.object(route_release_module, "ROOT", self.root)
        self.root_patch.start()
        self.addCleanup(self.root_patch.stop)
        self.addCleanup(self.temporary_directory.cleanup)

    def test_routes_tag_to_registered_profile(self) -> None:
        result = route_release_module.route_release("push", "tag", "alpha-v1.2.3", "", "")
        self.assertEqual(result, {"profile": "generic", "project": "alpha", "tag": "alpha-v1.2.3", "publish": "true"})

    def test_published_release_profile_does_not_run_on_tag_push(self) -> None:
        result = route_release_module.route_release("push", "tag", "termux-v1.2.3", "", "")
        self.assertEqual(result["profile"], "skip")

    def test_published_release_profile_runs_on_release_event(self) -> None:
        result = route_release_module.route_release("release", "tag", "termux-v1.2.3", "", "")
        self.assertEqual(result["profile"], "android-release")

    def test_lzsync_branch_dispatch_builds_without_publishing(self) -> None:
        result = route_release_module.route_release("workflow_dispatch", "branch", "main", "", "lzsync")
        self.assertEqual(result, {"profile": "lzsync", "project": "lzsync", "tag": "main", "publish": "false"})

    def test_manual_dispatch_rejects_tag_and_build_only_project_together(self) -> None:
        with self.assertRaisesRegex(ValueError, "either an existing tag or a build-only project"):
            route_release_module.route_release("workflow_dispatch", "branch", "main", "lzsync-v1.0.0", "lzsync")

    def test_unknown_tag_is_skipped_but_manual_unknown_tag_fails(self) -> None:
        result = route_release_module.route_release("push", "tag", "old-v1.0.0", "", "")
        self.assertEqual(result["profile"], "skip")
        with self.assertRaisesRegex(ValueError, "no release prefix"):
            route_release_module.route_release("workflow_dispatch", "branch", "main", "old-v1.0.0", "")

    def test_ambiguous_registered_prefixes_fail_closed(self) -> None:
        matrix_path = self.root / "tooling/project-matrix.toml"
        with matrix_path.open("a", encoding="utf-8") as matrix_file:
            matrix_file.write(
                '\n[[project]]\nname = "alpha-overlap"\nrelease_profile = "other"\n'
                'release_prefixes = ["alpha-v"]\n'
            )
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            route_release_module.route_release("push", "tag", "alpha-v1.2.3", "", "")


class RegisteredReleaseProjectTests(unittest.TestCase):
    def test_every_registered_prefix_routes_to_its_project(self) -> None:
        for project in route_release_module.registered_projects():
            event = "release" if project.get("release_event") == "published" else "push"
            for prefix in project.get("release_prefixes", []):
                with self.subTest(project=project["name"], prefix=prefix):
                    result = route_release_module.route_release(event, "tag", f"{prefix}1.2.3", "", "")
                    self.assertEqual(result["project"], project["name"])
                    self.assertEqual(result["profile"], project["release_profile"])
                    self.assertEqual(result["publish"], "true")


if __name__ == "__main__":
    unittest.main()
