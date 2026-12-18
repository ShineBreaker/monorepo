from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parents[1]
DOCS_SCRIPT = SCRIPT_DIR / "docs/vendor-legacy-docs.py"
SYNC_SCRIPT = SCRIPT_DIR / "dev/sync-community-templates.py"


def load_script(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class VendorDocImageTests(unittest.TestCase):
    def test_legacy_converter_copies_nested_images_and_rewrites_paths(self) -> None:
        converter_module = load_script("vendor_legacy_docs_test", DOCS_SCRIPT)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source_root = root / "src/content/docs/noctalia-shell-legacy"
            page_dir = source_root / "theming/program-specific"
            page_dir.mkdir(parents=True)
            asset_root = root / "src/assets/app-theming"
            asset_root.mkdir(parents=True)
            (asset_root / "preview.png").write_bytes(b"preview")
            page = page_dir / "app.mdx"
            page.write_text("![Preview](../../../../../assets/app-theming/preview.png)", encoding="utf-8")

            old_output, old_assets = converter_module.OUT, converter_module.ASSET_OUT
            output = root / "rendered"
            converter_module.OUT = output
            converter_module.ASSET_OUT = output / "assets"
            try:
                converter = converter_module.Converter(source_root)
                relative_path, content = converter.convert_file(page)
            finally:
                converter_module.OUT, converter_module.ASSET_OUT = old_output, old_assets

            self.assertIn("../../assets/app-theming/preview.png", content)
            self.assertEqual((output / "assets/app-theming/preview.png").read_bytes(), b"preview")

    def test_community_readme_screenshots_use_existing_pinned_source_files(self) -> None:
        sync = load_script("sync_community_templates_test", SYNC_SCRIPT)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "community/example"
            source.mkdir(parents=True)
            (root / "community/example/preview.png").write_bytes(b"preview")
            (root / "community/outside.png").write_bytes(b"outside")
            (source / "README.md").write_text(
                "![Preview](preview.png) ![Outside](../outside.png)", encoding="utf-8"
            )
            destination = root / "vendored/example"

            sync.copy_app_files(
                source, destination,
                "https://raw.githubusercontent.com/example/templates/0123456789abcdef/example/",
            )

            readme = (destination / "README.md").read_text(encoding="utf-8")
            self.assertIn("https://raw.githubusercontent.com/example/templates/0123456789abcdef/example/preview.png", readme)
            self.assertIn("![Outside](../outside.png)", readme)
            self.assertFalse((destination / "preview.png").exists())


if __name__ == "__main__":
    unittest.main()
