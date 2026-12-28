#!/usr/bin/env python3
"""Guard against the docs-sync CI failure mode: the generated settings
reference block in docs/nosd/shell/legacy/getting-started/nixos.md drifts from
Assets/settings-default.json when keys are added/removed without
regenerating docs/nosd/shell/legacy (the full vendor script needs a network clone,
so lint can only approximate the check locally).

Compares the SET of key names: any name in the JSON but missing from the
generated block (added key, stale doc) or vice versa (removed key, stale
doc) fails with a regenerate reminder. Value-only drift is not covered —
CI still runs the authoritative full regeneration + diff.
"""

import json
import re
import sys
from pathlib import Path

# 内容文档在仓库根 docs/nosd/shell/；本脚本位于 <repo>/apps/linux/nosd/packages/nosdshell/Scripts/dev/
SCRIPT_DIR = Path(__file__).resolve().parent
WORKSPACE = SCRIPT_DIR.parents[6]
DOC = WORKSPACE / "docs/nosd/shell/legacy/getting-started/nixos.md"
ASSETS = SCRIPT_DIR.parent.parent / "Assets/settings-default.json"
MARKER = "complete settings reference"


def json_keys(obj, acc):
    if isinstance(obj, dict):
        for k, v in obj.items():
            acc.add(k)
            json_keys(v, acc)
    elif isinstance(obj, list):
        for v in obj:
            json_keys(v, acc)
    return acc


def main():
    doc = open(DOC, encoding="utf-8").read()
    try:
        block = re.search(r"```\w*\n(.*?)```", doc[doc.index(MARKER):], re.S).group(1)
    except (ValueError, AttributeError):
        print(f"{DOC}: settings reference block not found", file=sys.stderr)
        return 1

    doc_keys = set(re.findall(r"([A-Za-z_][\w]*)\s*=", block))
    json_keys_ = json_keys(json.load(open(ASSETS, encoding="utf-8")), set())

    stale = sorted(json_keys_ - doc_keys)
    extra = sorted(doc_keys - json_keys_)
    if not stale and not extra:
        return 0
    for k in stale:
        print(f"{DOC}: key '{k}' in {ASSETS} but not in the settings reference", file=sys.stderr)
    for k in extra:
        print(f"{DOC}: '{k}' in the settings reference but not in {ASSETS}", file=sys.stderr)
    print("regenerate docs/nosd/shell/legacy (see docs-sync-ci in apps/linux/nosd/justfile)", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
