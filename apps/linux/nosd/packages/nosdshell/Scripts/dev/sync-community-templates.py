#!/usr/bin/env python3
"""同步上游 noctalia 模板集合到 Assets/Templates/community/ 并生成目录文件。

用法：
  sync-community-templates.py --community-src <clone> [--v5-src <clone>]
      从上游克隆复制模板文件（screenshot 与 VCS 文件除外），按
      _overrides.toml 的排除/覆盖规则生成 catalog-community.json 与
      _provenance.json。
  sync-community-templates.py --check
      离线校验：catalog-community.json 与磁盘上的模板清单一致、每个
      input/input_modes 文件存在、hook 引用的脚本存在。挂在 lint.sh。

上游有两条来源：
  - noctalia-dev/community-templates（社区仓库，每应用一目录 + template.toml）
  - noctalia-dev/noctalia-shell assets/templates 里的 luciole/umbriel
    （v5 内置但 v4 fork 没有的应用；其余 v5 内置应用我们已有 v4 继承版本，
    不重复引入）。v5 内置清单的 input_path 形如 ./<app>/<file>、hook 形如
    {{ config_dir }}/<app>/<script>，复制后目录结构扁平化，路径需要重写。

排除规则（_overrides.toml）：
  [overlap] 与精选内置模板覆盖同一应用的社区模板不进 catalog（内置优先）。
  [skip]   渲染器/机制不支持的应用不进 catalog；复制文件也一并跳过，
           排除理由留在文件里供以后适配时查阅。
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path
from urllib.parse import unquote, urljoin, urlsplit

SHELL_ROOT = Path(__file__).resolve().parent.parent.parent
VENDOR_DIR = SHELL_ROOT / "Assets" / "Templates" / "community"
OVERRIDES_PATH = VENDOR_DIR / "_overrides.toml"
CATALOG_PATH = VENDOR_DIR / "catalog-community.json"
PROVENANCE_PATH = VENDOR_DIR / "_provenance.json"

SKIP_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".mp4"}
SKIP_NAMES = {".git", ".gitignore", ".gitattributes"}

# 渲染器不支持的清单键：出现即整条目丢弃并告警。
UNSUPPORTED_KEYS = ("output_path_dynamic", "input_path_dynamic", "post_action", "gtk_extension")


def load_overrides() -> dict:
    with open(OVERRIDES_PATH, "rb") as f:
        return tomllib.load(f)


def is_screenshot(path: Path) -> bool:
    return path.suffix.lower() in SKIP_SUFFIXES or "screenshot" in path.name.lower()


def copy_app_files(src_dir: Path, dst_dir: Path, image_base_url: str) -> list:
    """复制应用文件，并让 README 截图链接指向钉版本的上游图像。"""
    copied = []
    if dst_dir.exists():
        shutil.rmtree(dst_dir)
    dst_dir.mkdir(parents=True)
    for item in sorted(src_dir.iterdir()):
        if item.name in SKIP_NAMES or is_screenshot(item):
            continue
        if item.is_file():
            destination = dst_dir / item.name
            if item.name == "README.md":
                readme = item.read_text(encoding="utf-8")
                image_link = re.compile(r"(!\[[^]]*\]\()([^)\s]+)([^)]*\))")

                def upstream_image(match: re.Match) -> str:
                    target = match.group(2)
                    if urlsplit(target).scheme or target.startswith(("//", "/", "#")):
                        return match.group(0)
                    source = (src_dir / unquote(target.split("#", 1)[0])).resolve()
                    try:
                        source.relative_to(src_dir.resolve())
                    except ValueError:
                        return match.group(0)
                    if not source.is_file():
                        return match.group(0)
                    return f"{match.group(1)}{urljoin(image_base_url, target)}{match.group(3)}"

                destination.write_text(image_link.sub(upstream_image, readme), encoding="utf-8")
            else:
                shutil.copy2(item, destination)
            copied.append(item.name)
    return copied


def normalize_v5_path(value: str, app: str) -> str:
    """v5 内置清单的路径带 ./<app>/ 前缀或 {{ config_dir }}/<app>/ 前缀，扁平化。"""
    for prefix in (f"./{app}/", "./"):
        if value.startswith(prefix):
            value = value[len(prefix):]
            break
    return value.replace("{{ config_dir }}/" + app + "/", "{{ config_dir }}/")


def read_manifest(app_dir: Path):
    manifest = app_dir / "template.toml"
    if not manifest.is_file():
        return None
    with open(manifest, "rb") as f:
        return tomllib.load(f)


def v5_manifest(app: str, builtin_toml: dict) -> dict:
    """从 v5 的 builtin.toml 提取单个应用的清单，伪装成社区格式。"""
    entries = {}
    for key, entry in builtin_toml.get("templates", {}).items():
        if key == app or key.startswith(app + "_"):
            entries[key] = entry
    catalog = builtin_toml.get("catalog", {}).get(app, {})
    return {"catalog": {app: catalog}, "templates": entries}


def build_catalog_entry(app: str, manifest: dict, overrides: dict, v5: bool):
    """生成单个应用的 catalog 条目。返回 (entry, warnings)；entry 为 None 表示排除。"""
    warnings = []
    app_ov = overrides.get("apps", {}).get(app, {})
    catalog_meta = manifest.get("catalog", {}).get(app, {})

    entry = {
        "id": app,
        "name": app_ov.get("name") or catalog_meta.get("name", app),
        "category": app_ov.get("category") or catalog_meta.get("category", "misc"),
        "detect": {
            "bins": app_ov.get("bins", []),
            "paths": app_ov.get("paths", []),
        },
        "entries": [],
    }

    for key, tmpl in manifest.get("templates", {}).items():
        bad = [k for k in UNSUPPORTED_KEYS if k in tmpl]
        if bad:
            warnings.append(f"{app}/{key}: unsupported keys {bad} — entry dropped")
            continue
        out = tmpl.get("output_path")
        if out is None:
            warnings.append(f"{app}/{key}: no output_path — entry dropped")
            continue
        outputs = out if isinstance(out, list) else [out]

        def norm(v):
            return normalize_v5_path(v, app) if v5 else v

        item = {}
        if "input_path" in tmpl:
            item["input"] = norm(tmpl["input_path"])
        if "input_path_modes" in tmpl:
            item["input_modes"] = {m: norm(p) for m, p in tmpl["input_path_modes"].items()}
        if "input" not in item and "input_modes" not in item:
            warnings.append(f"{app}/{key}: no input path — entry dropped")
            continue
        item["outputs"] = outputs
        for hook in ("pre_hook", "post_hook", "undo_hook"):
            if hook in tmpl:
                item[hook] = norm(tmpl[hook])
        if "requires_path" in tmpl:
            item["requires_path"] = tmpl["requires_path"]
        item["key"] = key
        entry["entries"].append(item)

    if not entry["entries"]:
        return None, warnings
    return entry, warnings


def write_catalog(entries: list) -> None:
    entries.sort(key=lambda e: e["id"])
    doc = {
        "version": 1,
        "comment": (
            "GENERATED by Scripts/dev/sync-community-templates.py — 手改会被覆盖。"
            "排除与探测规则在 _overrides.toml。"
        ),
        "apps": entries,
    }
    CATALOG_PATH.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")


def check() -> int:
    if not CATALOG_PATH.is_file():
        print(f"error: {CATALOG_PATH} 不存在，先跑 sync-community-templates.py", file=sys.stderr)
        return 1
    catalog = json.loads(CATALOG_PATH.read_text())
    overrides = load_overrides()
    overlap = set(overrides.get("overlap", {}).get("ids", []))
    skip = set(overrides.get("skip", {}).keys())
    errors = []
    seen_ids = set()
    for app in catalog["apps"]:
        aid = app["id"]
        seen_ids.add(aid)
        if aid in overlap:
            errors.append(f"{aid}: 在 [overlap] 里却进了 catalog")
        if aid in skip:
            errors.append(f"{aid}: 在 [skip] 里却进了 catalog")
        app_dir = VENDOR_DIR / aid
        if not app_dir.is_dir():
            errors.append(f"{aid}: 目录 {app_dir} 不存在")
            continue
        for entry in app["entries"]:
            inputs = []
            if "input" in entry:
                inputs.append(entry["input"])
            inputs.extend(entry.get("input_modes", {}).values())
            for inp in inputs:
                if not (app_dir / inp).is_file():
                    errors.append(f"{aid}/{entry['key']}: input 文件缺失 {inp}")
            for hook in ("pre_hook", "post_hook", "undo_hook"):
                if hook not in entry:
                    continue
                text = entry[hook]
                marker = "{{ config_dir }}/"
                while marker in text:
                    rest = text.split(marker, 1)[1]
                    script = rest.split("'")[0].split('"')[0].split()[0]
                    if script and not (app_dir / script).is_file():
                        errors.append(f"{aid}/{entry['key']}: {hook} 引用的 {script} 不存在")
                    text = rest
    # 目录里的应用都必须进 catalog（除了排除项）：vendoring 不留死文件
    for child in sorted(VENDOR_DIR.iterdir()):
        if not child.is_dir() or child.name.startswith("_"):
            continue
        if child.name not in seen_ids and child.name not in overlap and child.name not in skip:
            errors.append(f"{child.name}: 目录存在但不在 catalog，也不在排除清单")
    if errors:
        for e in errors:
            print(f"error: {e}", file=sys.stderr)
        return 1
    print(f"ok: catalog {len(catalog['apps'])} apps, inputs/hooks 齐备")
    return 0


def sync(community_src: Path, v5_src) -> int:
    overrides = load_overrides()
    overlap = set(overrides.get("overlap", {}).get("ids", []))
    skip = set(overrides.get("skip", {}).keys())
    entries = []
    warnings = []
    provenance = {"sources": {}}

    commit = subprocess.run(
        ["git", "-C", str(community_src), "rev-parse", "HEAD"],
        capture_output=True, text=True,
    ).stdout.strip()
    provenance["sources"]["community-templates"] = {
        "repo": "https://github.com/noctalia-dev/community-templates",
        "commit": commit,
    }
    for app_dir in sorted(community_src.iterdir()):
        if not app_dir.is_dir() or app_dir.name.startswith("."):
            continue
        app = app_dir.name
        manifest = read_manifest(app_dir)
        if manifest is None:
            continue
        if app in overlap or app in skip:
            continue  # 文件也不复制：排除理由见 _overrides.toml
        image_base_url = f"https://raw.githubusercontent.com/noctalia-dev/community-templates/{commit}/{app}/"
        copied = copy_app_files(app_dir, VENDOR_DIR / app, image_base_url)
        if not copied:
            warnings.append(f"{app}: no files copied")
            continue
        entry, warns = build_catalog_entry(app, manifest, overrides, v5=False)
        warnings.extend(warns)
        if entry:
            entries.append(entry)
        else:
            warnings.append(f"{app}: no usable entries — not in catalog (files still vendored)")

    if v5_src is not None:
        tpl_dir = v5_src / "assets" / "templates"
        builtin_path = tpl_dir / "builtin.toml"
        commit = subprocess.run(
            ["git", "-C", str(v5_src), "rev-parse", "HEAD"],
            capture_output=True, text=True,
        ).stdout.strip()
        provenance["sources"]["noctalia-v5-builtin"] = {
            "repo": "https://github.com/noctalia-dev/noctalia-shell",
            "commit": commit,
            "apps": ["luciole", "umbriel"],
        }
        with open(builtin_path, "rb") as f:
            builtin_toml = tomllib.load(f)
        for app in ("luciole", "umbriel"):
            if app in overlap or app in skip:
                continue
            src = tpl_dir / app
            if not src.is_dir():
                warnings.append(f"{app}: v5 源目录不存在")
                continue
            image_base_url = f"https://raw.githubusercontent.com/noctalia-dev/noctalia-shell/{commit}/assets/templates/{app}/"
            copy_app_files(src, VENDOR_DIR / app, image_base_url)
            manifest = v5_manifest(app, builtin_toml)
            entry, warns = build_catalog_entry(app, manifest, overrides, v5=True)
            warnings.extend(warns)
            if entry:
                entries.append(entry)

    write_catalog(entries)
    PROVENANCE_PATH.write_text(json.dumps(provenance, indent=2, ensure_ascii=False) + "\n")
    for w in warnings:
        print(f"warning: {w}", file=sys.stderr)
    print(f"synced {len(entries)} apps into {CATALOG_PATH.relative_to(SHELL_ROOT)}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--community-src", type=Path, help="community-templates 克隆路径")
    parser.add_argument("--v5-src", type=Path, help="noctalia-shell (v5) 克隆路径")
    parser.add_argument("--check", action="store_true", help="离线校验 catalog 与 vendored 文件")
    args = parser.parse_args()
    if args.check:
        return check()
    if args.community_src is None:
        parser.error("--community-src is required unless --check")
    return sync(args.community_src, args.v5_src)


if __name__ == "__main__":
    sys.exit(main())
