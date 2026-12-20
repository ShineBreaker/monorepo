from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

MODULE_PATH = Path(__file__).with_name("check-docs.py")
SPEC = importlib.util.spec_from_file_location("check_docs", MODULE_PATH)
assert SPEC and SPEC.loader
check_docs = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_docs)


class MarkdownAnchorTests(unittest.TestCase):
    def test_task_list_parser_accepts_recipes_with_parameters(self) -> None:
        output = "Available recipes:\n    build\n    run *ARGS\n    fmt-check project # check formatting\n"
        self.assertEqual(
            check_docs.recipe_names_from_just_list(output),
            {"build", "run", "fmt-check"},
        )

    def test_github_heading_slugs_and_duplicate_suffixes(self) -> None:
        text = """
## 配置项（KB_ROOT）
## 配置项（KB_ROOT）
## 配置项（KB_ROOT）-1

Legacy Guide
------------
"""
        self.assertEqual(
            check_docs.markdown_anchors(text),
            {"配置项kb_root", "配置项kb_root-1", "配置项kb_root-1-1", "legacy-guide"},
        )

    def test_explicit_heading_and_html_ids(self) -> None:
        text = """
## Configuration Defaults {#config-ref}
<a id="compat-anchor"></a>
"""
        self.assertEqual(
            check_docs.markdown_anchors(text),
            {"config-ref", "compat-anchor"},
        )

    def test_project_license_check_rejects_legacy_license(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tooling/templates").mkdir(parents=True)
            (root / "tooling/project-matrix.toml").write_text(
                '[[project]]\nname = "demo"\npath = "apps/demo"\n',
                encoding="utf-8",
            )
            template = (
                "MIT + NO CLAUDE License (MITNC-1.0)\n"
                "SPDX-License-Identifier: LicenseRef-MITNC-1.0\n"
            )
            (root / "tooling/templates/LICENSE-MITNC-1.0").write_text(template, encoding="utf-8")
            (root / "apps/demo").mkdir(parents=True)
            (root / "apps/demo/LICENSE").write_text(
                "MIT License\nPermission is hereby granted, free of charge, to any person\n",
                encoding="utf-8",
            )
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "MATRIX", root / "tooling/project-matrix.toml"
            ):
                self.assertEqual(
                    check_docs.check_project_licenses(),
                    ["项目许可证仍为 MIT：apps/demo/LICENSE"],
                )

    def test_project_license_check_allows_explicit_other_license(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tooling/templates").mkdir(parents=True)
            (root / "tooling/project-matrix.toml").write_text(
                '[[project]]\nname = "demo"\npath = "apps/demo"\n',
                encoding="utf-8",
            )
            template = (
                "MIT + NO CLAUDE License (MITNC-1.0)\n"
                "SPDX-License-Identifier: LicenseRef-MITNC-1.0\n"
            )
            (root / "tooling/templates/LICENSE-MITNC-1.0").write_text(template, encoding="utf-8")
            (root / "apps/demo").mkdir(parents=True)
            (root / "apps/demo/LICENSE.md").write_text(
                "GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007\n", encoding="utf-8"
            )
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "MATRIX", root / "tooling/project-matrix.toml"
            ), patch.object(
                check_docs, "matrix_paths", return_value=[root / "apps/demo"]
            ):
                self.assertEqual(check_docs.check_project_licenses(), [])

    def test_project_license_check_allows_unlicensed_existing_project(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tooling/templates").mkdir(parents=True)
            (root / "tooling/project-matrix.toml").write_text(
                '[[project]]\nname = "demo"\npath = "apps/demo"\n',
                encoding="utf-8",
            )
            template = (
                "MIT + NO CLAUDE License (MITNC-1.0)\n"
                "SPDX-License-Identifier: LicenseRef-MITNC-1.0\n"
            )
            (root / "tooling/templates/LICENSE-MITNC-1.0").write_text(template, encoding="utf-8")
            (root / "apps/demo").mkdir(parents=True)
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "MATRIX", root / "tooling/project-matrix.toml"
            ), patch.object(
                check_docs, "matrix_paths", return_value=[root / "apps/demo"]
            ):
                self.assertEqual(check_docs.check_project_licenses(), [])

    def test_project_license_check_allows_mixed_component_licenses(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tooling/templates").mkdir(parents=True)
            (root / "tooling/project-matrix.toml").write_text(
                '[[project]]\nname = "demo"\npath = "apps/demo"\n',
                encoding="utf-8",
            )
            template = (
                "MIT + NO CLAUDE License (MITNC-1.0)\n"
                "SPDX-License-Identifier: LicenseRef-MITNC-1.0\n"
            )
            (root / "tooling/templates/LICENSE-MITNC-1.0").write_text(template, encoding="utf-8")
            (root / "apps/demo/packages/shell").mkdir(parents=True)
            (root / "apps/demo/packages/shell/LICENSE").write_text("GNU GENERAL PUBLIC LICENSE\n", encoding="utf-8")
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "MATRIX", root / "tooling/project-matrix.toml"
            ), patch.object(
                check_docs, "matrix_paths", return_value=[root / "apps/demo"]
            ):
                self.assertEqual(check_docs.check_project_licenses(), [])

    def test_project_license_check_accepts_mitnc_and_scans_root_only(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tooling/templates").mkdir(parents=True)
            (root / "tooling/project-matrix.toml").write_text(
                '[[project]]\nname = "demo"\npath = "apps/demo"\n',
                encoding="utf-8",
            )
            template = (
                "MIT + NO CLAUDE License (MITNC-1.0)\n"
                "SPDX-License-Identifier: LicenseRef-MITNC-1.0\n"
            )
            (root / "tooling/templates/LICENSE-MITNC-1.0").write_text(template, encoding="utf-8")
            (root / "apps/demo").mkdir(parents=True)
            (root / "apps/demo/LICENSE").write_text(template, encoding="utf-8")
            (root / "apps/demo/packages/sub").mkdir(parents=True)
            (root / "apps/demo/packages/sub/LICENSE-MIT").write_text("MIT License\n", encoding="utf-8")
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "MATRIX", root / "tooling/project-matrix.toml"
            ), patch.object(
                check_docs, "matrix_paths", return_value=[root / "apps/demo"]
            ):
                self.assertEqual(check_docs.check_project_licenses(), [])

    def test_internal_links_check_paths_and_fragments(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source.md"
            target = root / "target.md"
            source.write_text(
                '[valid](target.md#real-heading) [broken](target.md#missing) '
                '![image](missing.png) <img src="missing-html.png"> '
                '<a href="missing-page.md">broken</a>',
                encoding="utf-8",
            )
            target.write_text("# Real Heading", encoding="utf-8")
            with patch.object(check_docs, "ROOT", root), patch.object(
                check_docs, "markdown_files", return_value=[source, target]
            ):
                self.assertEqual(
                    check_docs.check_links(),
                    [
                        "source.md -> target.md#missing (标题锚点不存在)",
                        "source.md -> missing.png",
                        "source.md -> missing-html.png",
                        "source.md -> missing-page.md",
                    ],
                )


if __name__ == "__main__":
    unittest.main()
