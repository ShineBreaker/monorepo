from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

MODULE_PATH = Path(__file__).with_name("changed-projects.py")
SPEC = importlib.util.spec_from_file_location("changed_projects", MODULE_PATH)
assert SPEC and SPEC.loader
changed_projects = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(changed_projects)


class ChangedProjectMatrixTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary_directory.name)
        (self.root / "tooling").mkdir()
        (self.root / "tooling/project-matrix.toml").write_text(
            """[[project]]
name = "alpha"
path = "apps/alpha"
taskfile = "apps/alpha/justfile"
ci_profile = "go"
watch_paths = [".claude-plugin"]

[[project]]
name = "beta"
path = "apps/beta"
taskfile = "apps/beta/justfile"
ci_profile = "rust-audio"
""",
            encoding="utf-8",
        )
        self.root_patch = patch.object(changed_projects, "ROOT", self.root)
        self.root_patch.start()
        self.addCleanup(self.root_patch.stop)
        self.addCleanup(self.temporary_directory.cleanup)

    def test_selects_only_project_touched_by_path(self) -> None:
        rows = changed_projects.matrix_rows(["apps/beta/src/main.rs"], "")
        self.assertEqual([row["name"] for row in rows], ["beta"])
        self.assertEqual(rows[0]["profile"], "rust-audio")

    def test_watched_path_outside_project_selects_only_that_project(self) -> None:
        rows = changed_projects.matrix_rows([".claude-plugin/marketplace.json"], "")
        self.assertEqual([row["name"] for row in rows], ["alpha"])

    def test_shared_ci_configuration_runs_all_registered_projects(self) -> None:
        for path in ("tooling/project-matrix.toml", ".github/scripts/release.sh"):
            with self.subTest(path=path):
                rows = changed_projects.matrix_rows([path], "")
                self.assertEqual([row["name"] for row in rows], ["alpha", "beta"])

    def test_reusable_caller_can_select_one_registered_project(self) -> None:
        rows = changed_projects.matrix_rows([], "alpha")
        self.assertEqual([row["name"] for row in rows], ["alpha"])

    def test_unknown_project_is_rejected(self) -> None:
        with self.assertRaisesRegex(KeyError, "not registered"):
            changed_projects.matrix_rows([], "gamma")


if __name__ == "__main__":
    unittest.main()
