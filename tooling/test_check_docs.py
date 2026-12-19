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
