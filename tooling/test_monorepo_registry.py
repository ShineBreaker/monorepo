from __future__ import annotations

import importlib.util
import subprocess
import sys
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("monorepo_registry.py")
SPEC = importlib.util.spec_from_file_location("monorepo_registry", MODULE_PATH)
assert SPEC and SPEC.loader
registry = importlib.util.module_from_spec(SPEC)
sys.modules["monorepo_registry"] = registry
SPEC.loader.exec_module(registry)

ROOT = Path(__file__).resolve().parent.parent


class RegistryTests(unittest.TestCase):
    def test_release_targets_cover_all_prefixes_and_paths_exist(self) -> None:
        targets = registry.release_targets(ROOT)
        self.assertEqual(registry.validate_matrix(ROOT), [])
        self.assertEqual(
            set(targets),
            {
                "agenote",
                "agenote-el",
                "dsh-agenote",
                "agenote-pi",
                "agenote-hermes",
                "agenote-skills",
                "agenote-cindy",
                "agenote-hooks",
                "bot-glance",
                "dsh-glance",
                "dsh-tui",
                "pi-ui",
                "crossinbox",
                "dakala",
                "termux-float-modern",
                "lzsync",
                "guix-center",
                "nosdshell",
                "nosd-gtk-theme",
                "nosd-kvantum-theme",
                "fcitx5-theme-nosd",
            },
        )
        for target in targets.values():
            with self.subTest(target=target["name"]):
                self.assertTrue((ROOT / target["path"]).is_dir())
                self.assertEqual(target["release_prefix"], f"{target['name']}-v")

    def test_nested_packages_are_listed_with_parent(self) -> None:
        rows = registry.list_rows(ROOT)
        by_name_and_path = {(row[0], row[1]): row for row in rows}
        nosdshell = by_name_and_path[
            ("nosdshell", "apps/linux/nosd/packages/nosdshell")
        ]
        self.assertEqual(nosdshell[3], "apps/linux/nosd/packages/nosdshell/justfile")
        self.assertEqual(nosdshell[4], "nosd")
        hooks = by_name_and_path[
            ("agenote-hooks", "apps/agents/agenote/packages/agenote-hooks")
        ]
        self.assertEqual(hooks[4], "agenote")

    def test_resolve_nested_taskfile_and_missing_taskfile(self) -> None:
        nested = registry.resolve_task_target("nosdshell", ROOT)
        self.assertTrue(nested["nested"])
        self.assertEqual(nested["taskfile"], "apps/linux/nosd/packages/nosdshell/justfile")
        with self.assertRaisesRegex(registry.RegistryError, "没有独立 Justfile"):
            registry.resolve_task_target("agenote-hooks", ROOT)
        with self.assertRaisesRegex(registry.RegistryError, "未在矩阵中登记"):
            registry.resolve_task_target("not-a-project", ROOT)

    def test_monorepo_task_shell_routes_nested_package(self) -> None:
        result = subprocess.run(
            [str(ROOT / "tooling/monorepo-task.sh"), "nosdshell", "just", "--dry-run", "run"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        output = result.stdout + result.stderr
        self.assertIn("nosdshell", output)
        self.assertIn("guix", output)
        missing = subprocess.run(
            [str(ROOT / "tooling/monorepo-task.sh"), "agenote-hooks", "just", "--list"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(missing.returncode, 2)
        self.assertIn("没有独立 Justfile", missing.stderr)


if __name__ == "__main__":
    unittest.main()
