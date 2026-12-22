#!/usr/bin/env python3
"""Keep settings groups and the settings search field on their shared paths."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SETTINGS = ROOT / "Modules" / "Panels" / "Settings"
VIEW = ROOT / "Modules" / "Panels" / "ControlCenter" / "SettingsModuleView.qml"
GROUP = re.compile(r"\bNSettingsGroup\s*\{")
TYPE_BEFORE_BRACE = re.compile(r"([A-Z][\w.]*)\s*$")
WRAPPERS = {"ColumnLayout", "RowLayout", "GridLayout"}


def skip_string(text, i):
    quote = text[i]
    i += 1
    while i < len(text):
        if text[i] == chr(92):
            i += 2
            continue
        if text[i] == quote:
            return i + 1
        i += 1
    return i


def skip_comment(text, i):
    if text[i + 1:i + 2] == "/":
        end = text.find("\n", i)
        return len(text) if end < 0 else end
    end = text.find("*/", i + 2)
    return len(text) if end < 0 else end + 2


def direct_children(text, start):
    depth = 1
    i = start
    children = []
    while i < len(text) and depth:
        c = text[i]
        if c in ('"', "'"):
            i = skip_string(text, i)
            continue
        if c == "/" and text[i + 1:i + 2] in ("/", "*"):
            i = skip_comment(text, i)
            continue
        if c == "{":
            if depth == 1:
                line = text[text.rfind("\n", 0, i) + 1:i]
                match = TYPE_BEFORE_BRACE.search(line)
                prefix = line[:match.start()] if match else ""
                if match and ":" not in prefix and not prefix.rstrip().endswith(" on"):
                    children.append(match.group(1))
            depth += 1
        elif c == "}":
            depth -= 1
        i += 1
    return children


def check_group_wrappers():
    hits = []
    for path in SETTINGS.rglob("*.qml"):
        text = path.read_text(errors="replace")
        for match in GROUP.finditer(text):
            bad = [child for child in direct_children(text, match.end()) if child in WRAPPERS]
            if bad:
                line = text.count("\n", 0, match.start()) + 1
                hits.append(f"{path.relative_to(ROOT)}:{line}: NSettingsGroup wraps direct rows in {', '.join(bad)}")
    return hits


def main():
    hits = check_group_wrappers()
    view = VIEW.read_text(errors="replace")
    if not re.search(r"\bNTextInput\s*\{[\s\S]*?inputIconName:\s*\"search\"", view):
        hits.append(f"{VIEW.relative_to(ROOT)}: settings search must use NTextInput")
    if re.search(r"\bid:\s*searchField\b", view) or re.search(r"\bid:\s*searchInput\b[\s\S]*?\bTextInput\s*\{", view):
        hits.append(f"{VIEW.relative_to(ROOT)}: settings search must not reintroduce a hand-written TextInput")
    if hits:
        print("settings construction FAIL:")
        for hit in hits:
            print(f"  {hit}")
        return 1
    print("settings construction ok: groups use direct rows and search uses NTextInput")
    return 0


if __name__ == "__main__":
    sys.exit(main())
