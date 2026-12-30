#!/usr/bin/env python3
"""构建期裁剪 Commons/IconsTabler.qml 的 Tabler 图标表。

扫描 packages/nosdshell/ 下所有 .qml、.json、.js 与 .rs 源码中实际引用的
Tabler 图标名，只保留真正用到的字形，同时保留全部 aliases（及其目标图标）、
defaultIcon 与动态模板前缀安全白名单覆盖的图标。

用法：
  Scripts/dev/trim-icons-tabler.py --dry-run
  Scripts/dev/trim-icons-tabler.py --check
  Scripts/dev/trim-icons-tabler.py --output /tmp/IconsTabler.trimmed.qml

默认只打印统计，不改任何文件；--output 显式指定输出路径并拒绝覆盖源文件。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable

SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_ROOT = SCRIPT_DIR.parent.parent
SKIP_DIRS = {".git", "target", "node_modules", "__pycache__", "references"}

# 动态拼接图标前缀的安全白名单：这些前缀下的图标无法逐一静态确认，
# 整组保留。与真实源码中的模板/拼接用法对齐；出现未登记前缀时会报告。
DEFAULT_DYNAMIC_PREFIXES = (
    "wifi-",
    "battery-",
    "volume-",
    "weather-",
    "brightness-",
    "bluetooth-",
    "signal-",
    "circle-number-",
    "square-number-",
)

ICON_ENTRY_RE = re.compile(r'^(\s*)"([^"]+)":\s*"((?:\\u\{[0-9a-fA-F]+\})+)"\s*,?\s*$')
DISABLED_ENTRY_RE = re.compile(
    r'^(\s*)//\s*"([^"]+)":\s*"((?:\\u\{[0-9a-fA-F]+\})+)"\s*,?\s*$'
)
ALIAS_ENTRY_RE = re.compile(r'^(\s*)"([^"]+)":\s*"([^"]+)"\s*,?\s*$')
DEFAULT_ICON_RE = re.compile(r'^\s*readonly property string defaultIcon:\s*"([^"]+)"')
ALIASES_START_RE = re.compile(r"^\s*readonly property var aliases\s*:\s*\{")
ICONS_START_RE = re.compile(r"^\s*readonly property var icons\s*:\s*\{")
JSON_ICON_KEY_RE = re.compile(
    r"^(?:icon|icons|iconName|iconNames|fallbackIcon|leftIcon|rightIcon|defaultIcon|iconSource|.*Icon)$"
)


@dataclass
class IconEntry:
    key: str
    codepoint: str
    line_index: int
    raw_line: str


@dataclass
class TablerTable:
    text: str
    lines: list[str]
    trailing_newline: bool
    default_icon: str
    aliases: dict[str, str]
    icons: list[IconEntry]
    disabled: dict[str, IconEntry]
    icons_block_start: int
    icons_block_end: int


@dataclass
class Analysis:
    table: TablerTable
    used_names: dict[str, set[str]]
    dynamic_keep: set[str]
    dynamic_prefix_counts: dict[str, int]
    unlisted_dynamic_prefixes: dict[str, set[str]]
    keep: set[str]
    scanned_files: dict[str, int]
    json_icon_fields: dict[str, set[str]]
    errors: list[str]


def brace_delta(line: str) -> int:
    """忽略字符串字面量后的花括号净增量。"""
    delta = 0
    index = 0
    quote = None
    length = len(line)
    while index < length:
        ch = line[index]
        if quote is not None:
            if ch == "\\":
                index += 2
                continue
            if ch == quote:
                quote = None
            index += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            index += 1
            continue
        if ch == "{":
            delta += 1
        elif ch == "}":
            delta -= 1
        index += 1
    return delta


def find_block(lines: list[str], start_re: re.Pattern[str]) -> tuple[int, int]:
    start = next((i for i, line in enumerate(lines) if start_re.match(line)), None)
    if start is None:
        raise ValueError(f"missing block: {start_re.pattern}")
    depth = 0
    for index in range(start, len(lines)):
        depth += brace_delta(lines[index])
        if depth == 0:
            return start, index
    raise ValueError(f"unterminated block starting at line {start + 1}")


def parse_tabler_qml(text: str) -> TablerTable:
    lines = text.splitlines()
    trailing_newline = text.endswith("\n")
    default_icon = next(
        (match.group(1) for line in lines if (match := DEFAULT_ICON_RE.match(line))),
        None,
    )
    if default_icon is None:
        raise ValueError("missing defaultIcon declaration")

    aliases_start, aliases_end = find_block(lines, ALIASES_START_RE)
    aliases: dict[str, str] = {}
    for index in range(aliases_start + 1, aliases_end):
        line = lines[index]
        if not line.strip():
            continue
        match = ALIAS_ENTRY_RE.match(line)
        if not match:
            raise ValueError(f"unexpected line in aliases block: {index + 1}: {line!r}")
        alias = match.group(2)
        target = match.group(3)
        if alias in aliases:
            raise ValueError(f"duplicate alias: {alias!r}")
        aliases[alias] = target

    icons_start, icons_end = find_block(lines, ICONS_START_RE)
    icons: list[IconEntry] = []
    disabled: dict[str, IconEntry] = {}
    seen: set[str] = set()
    for index in range(icons_start + 1, icons_end):
        line = lines[index]
        if not line.strip():
            continue
        disabled_match = DISABLED_ENTRY_RE.match(line)
        if disabled_match:
            key = disabled_match.group(2)
            if key in disabled:
                raise ValueError(f"duplicate disabled icon: {key!r}")
            disabled[key] = IconEntry(key, disabled_match.group(3), index, line)
            continue
        match = ICON_ENTRY_RE.match(line)
        if not match:
            raise ValueError(f"unexpected line in icons block: {index + 1}: {line!r}")
        key = match.group(2)
        if key in seen:
            raise ValueError(f"duplicate icon entry: {key!r}")
        seen.add(key)
        icons.append(IconEntry(key, match.group(3), index, line))

    if not icons:
        raise ValueError("icons block is empty")
    return TablerTable(
        text=text,
        lines=lines,
        trailing_newline=trailing_newline,
        default_icon=default_icon,
        aliases=aliases,
        icons=icons,
        disabled=disabled,
        icons_block_start=icons_start,
        icons_block_end=icons_end,
    )


def validate_table(table: TablerTable) -> list[str]:
    errors: list[str] = []
    if table.default_icon not in {entry.key for entry in table.icons}:
        errors.append(f"defaultIcon {table.default_icon!r} missing from icons")
    icon_names = {entry.key for entry in table.icons}
    for alias, target in sorted(table.aliases.items()):
        if target not in icon_names:
            errors.append(f"alias {alias!r} points to missing icon {target!r}")
    overlap = icon_names & set(table.disabled)
    if overlap:
        errors.append(f"icons both enabled and disabled: {sorted(overlap)}")
    return errors


def balanced_braces(text: str) -> bool:
    """检查去除注释与字符串后的 {} / [] / () 是否配平。"""
    pairs = {"}": "{", "]": "[", ")": "("}
    stack: list[str] = []
    index = 0
    length = len(text)
    last_sig = ""
    while index < length:
        ch = text[index]
        nxt = text[index + 1] if index + 1 < length else ""
        if ch == "/" and nxt == "/":
            end = text.find("\n", index)
            index = length if end == -1 else end + 1
            continue
        if ch == "/" and nxt == "*":
            end = text.find("*/", index + 2)
            index = length if end == -1 else end + 2
            continue
        if ch in ('"', "'", "`"):
            quote = ch
            index += 1
            while index < length:
                current = text[index]
                if current == "\\":
                    index += 2
                    continue
                if current == quote:
                    index += 1
                    break
                index += 1
            last_sig = "x"
            continue
        if ch == "/" and last_sig in "=:(,[!&|?{;+-*%<>~^":
            index += 1
            in_class = False
            while index < length:
                current = text[index]
                if current == "\\":
                    index += 2
                    continue
                if current == "[":
                    in_class = True
                elif current == "]":
                    in_class = False
                elif current == "/" and not in_class:
                    index += 1
                    break
                index += 1
            last_sig = "x"
            continue
        if ch in "{[(":
            stack.append(ch)
        elif ch in "}])":
            if not stack or stack[-1] != pairs[ch]:
                return False
            stack.pop()
        if not ch.isspace():
            last_sig = ch
        index += 1
    return not stack


@dataclass
class StringToken:
    quote: str
    content: str
    start: int
    end: int


def _decode_escape(text: str, index: int) -> tuple[str, int]:
    """解码从反斜杠开始的转义，返回 (字符, 新下标)。"""
    if index + 1 >= len(text):
        return "\\", index + 1
    nxt = text[index + 1]
    mapping = {
        "n": "\n",
        "t": "\t",
        "r": "\r",
        "\\": "\\",
        '"': '"',
        "'": "'",
        "`": "`",
        "/": "/",
        "b": "\b",
        "f": "\f",
        "v": "\v",
        "0": "\0",
    }
    if nxt == "u" and index + 5 < len(text):
        hex_part = text[index + 2 : index + 6]
        if re.fullmatch(r"[0-9a-fA-F]{4}", hex_part):
            return chr(int(hex_part, 16)), index + 6
    if nxt in mapping:
        return mapping[nxt], index + 2
    return nxt, index + 2


def split_template(raw: str) -> list[str]:
    """把模板字面量按 ${...} 拆成静态片段（已解码常见转义）。"""
    chunks: list[str] = []
    current: list[str] = []
    index = 0
    length = len(raw)
    while index < length:
        ch = raw[index]
        if ch == "\\":
            decoded, index = _decode_escape(raw, index)
            current.append(decoded)
            continue
        if ch == "$" and index + 1 < length and raw[index + 1] == "{":
            chunks.append("".join(current))
            current = []
            index += 2
            depth = 1
            quote = None
            while index < length and depth > 0:
                inner = raw[index]
                if quote is not None:
                    if inner == "\\":
                        index += 2
                        continue
                    if inner == quote:
                        quote = None
                    index += 1
                    continue
                if inner in ('"', "'", "`"):
                    quote = inner
                elif inner == "{":
                    depth += 1
                elif inner == "}":
                    depth -= 1
                index += 1
            continue
        current.append(ch)
        index += 1
    chunks.append("".join(current))
    return chunks


def scan_string_tokens(text: str) -> list[StringToken]:
    """扫描 JS/QML/Rust 源码中的字符串与模板字面量，跳过注释与正则字面量。"""
    tokens: list[StringToken] = []
    index = 0
    length = len(text)
    last_sig = ""
    while index < length:
        ch = text[index]
        nxt = text[index + 1] if index + 1 < length else ""
        if ch == "/" and nxt == "/":
            end = text.find("\n", index)
            index = length if end == -1 else end + 1
            continue
        if ch == "/" and nxt == "*":
            end = text.find("*/", index + 2)
            index = length if end == -1 else end + 2
            continue
        if ch in ('"', "'", "`"):
            quote = ch
            start = index
            index += 1
            buf: list[str] = []
            while index < length:
                current = text[index]
                if current == "\\":
                    if quote == "`":
                        buf.append(current)
                        if index + 1 < length:
                            buf.append(text[index + 1])
                        index += 2
                    else:
                        decoded, index = _decode_escape(text, index)
                        buf.append(decoded)
                    continue
                if current == quote:
                    index += 1
                    break
                buf.append(current)
                index += 1
            tokens.append(StringToken(quote, "".join(buf), start, index))
            last_sig = "x"
            continue
        if ch == "/" and last_sig in "=:(,[!&|?{;+-*%<>~^":
            index += 1
            in_class = False
            while index < length:
                current = text[index]
                if current == "\\":
                    index += 2
                    continue
                if current == "[":
                    in_class = True
                elif current == "]":
                    in_class = False
                elif current == "/" and not in_class:
                    index += 1
                    break
                index += 1
            last_sig = "x"
            continue
        if not ch.isspace():
            last_sig = ch
        index += 1
    return tokens


def walk_json_icon_fields(node, callback) -> None:
    if isinstance(node, dict):
        for key, value in node.items():
            if JSON_ICON_KEY_RE.match(key):
                if isinstance(value, str):
                    callback(value)
                elif isinstance(value, list):
                    for item in value:
                        if isinstance(item, str):
                            callback(item)
            walk_json_icon_fields(value, callback)
    elif isinstance(node, list):
        for item in node:
            walk_json_icon_fields(item, callback)


def iter_source_files(root: Path, excluded: set[Path]) -> Iterable[tuple[str, Path]]:
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root)
        if any(part in SKIP_DIRS for part in relative.parts):
            continue
        if path.resolve() in excluded:
            continue
        if path.suffix in (".qml", ".js"):
            yield "code", path
        elif path.suffix == ".json":
            yield "json", path
        elif path.suffix == ".rs":
            yield "rust", path


def analyze(root: Path, source: Path, excluded_paths: set[Path]) -> Analysis:
    text = source.read_text(encoding="utf-8")
    table = parse_tabler_qml(text)
    icon_names = {entry.key for entry in table.icons}
    alias_names = set(table.aliases)
    names = icon_names | alias_names

    used_names: dict[str, set[str]] = {}
    json_icon_fields: dict[str, set[str]] = {}
    dynamic_prefix_counts = {prefix: 0 for prefix in DEFAULT_DYNAMIC_PREFIXES}
    candidate_prefixes: dict[str, set[str]] = {}
    scanned_files = {"qml_js": 0, "json": 0, "rust": 0}
    errors: list[str] = list(validate_table(table))

    def mark(name: str, where: str) -> None:
        if name in names:
            used_names.setdefault(name, set()).add(where)

    for kind, path in iter_source_files(root, excluded_paths):
        relative = str(path.relative_to(root))
        try:
            content = path.read_text(encoding="utf-8", errors="ignore")
        except OSError as err:
            errors.append(f"failed to read {relative}: {err}")
            continue

        if kind == "json":
            scanned_files["json"] += 1
            parsed = None
            try:
                parsed = json.loads(content)
            except json.JSONDecodeError:
                # 模板 manifest 等带注释/非标准 JSON：退回针对 icon 字段的正则。
                for match in re.finditer(
                    r'"[A-Za-z0-9_]*[Ii]con[A-Za-z0-9_]*"\s*:\s*"([^"]+)"', content
                ):
                    value = match.group(1)
                    if value in names:
                        mark(value, relative)
                        json_icon_fields.setdefault(value, set()).add(relative)
            else:
                found: list[str] = []

                def on_icon_value(value: str) -> None:
                    found.append(value)

                walk_json_icon_fields(parsed, on_icon_value)
                for value in found:
                    if value in names:
                        mark(value, relative)
                        json_icon_fields.setdefault(value, set()).add(relative)
            continue

        scanned_files["qml_js" if kind == "code" else "rust"] += 1
        tokens = scan_string_tokens(content)
        for token in tokens:
            if token.quote == "`":
                chunks = split_template(token.content)
                has_interpolation = len(chunks) > 1
                if not has_interpolation:
                    chunk = chunks[0]
                    if chunk in names:
                        mark(chunk, relative)
                    continue
                for index, chunk in enumerate(chunks):
                    if chunk in names:
                        mark(chunk, relative)
                    if chunk.endswith("-") and len(chunk) >= 2:
                        if any(name.startswith(chunk) for name in icon_names):
                            candidate_prefixes.setdefault(chunk, set()).add(
                                f"{relative}:{content.count(chr(10), 0, token.start) + 1}"
                            )
            else:
                value = token.content
                if value in names:
                    mark(value, relative)
                if value.endswith("-") and len(value) >= 2:
                    tail = content[token.end : token.end + 8].lstrip()
                    if tail.startswith("+"):
                        candidate_prefixes.setdefault(value, set()).add(
                            f"{relative}:{content.count(chr(10), 0, token.start) + 1}"
                        )


    for prefix in DEFAULT_DYNAMIC_PREFIXES:
        # 前缀可命中 icons 键，也可命中 aliases（如 weather-* 全在 aliases 中）。
        dynamic_prefix_counts[prefix] = sum(
            1 for name in (icon_names | alias_names) if name.startswith(prefix)
        )
        if dynamic_prefix_counts[prefix] == 0:
            errors.append(f"dynamic prefix {prefix!r} matches no icon or alias")

    unlisted_dynamic_prefixes: dict[str, set[str]] = {}
    for prefix, locations in candidate_prefixes.items():
        if prefix in DEFAULT_DYNAMIC_PREFIXES:
            continue
        for location in locations:
            rel, _, line_no_text = location.rpartition(":")
            try:
                line_no = int(line_no_text)
            except ValueError:
                continue
            path_obj = root / rel
            try:
                line = path_obj.read_text(encoding="utf-8", errors="ignore").splitlines()[
                    line_no - 1
                ]
            except (OSError, IndexError):
                continue
            if re.search(r"icon", line, re.IGNORECASE):
                unlisted_dynamic_prefixes.setdefault(prefix, set()).add(location)
                errors.append(f"unlisted dynamic icon prefix {prefix!r} at {location}")

    used_icons = {name for name in used_names if name in icon_names}
    for name in used_names:
        if name in table.disabled:
            errors.append(f"referenced icon {name!r} is commented out in IconsTabler.qml")

    alias_targets = {target for target in table.aliases.values() if target in icon_names}
    dynamic_keep = {
        name
        for name in icon_names
        if any(name.startswith(prefix) for prefix in DEFAULT_DYNAMIC_PREFIXES)
    }
    keep = set(used_icons) | alias_targets | dynamic_keep
    if table.default_icon in icon_names:
        keep.add(table.default_icon)
    for name in used_names:
        if name not in icon_names and name not in table.aliases:
            errors.append(f"referenced icon {name!r} is missing from IconsTabler.qml")

    # 每个静态引用都必须能在保留集或 aliases 解析。
    for name in sorted(used_names):
        if name in icon_names and name not in keep:
            errors.append(f"used icon {name!r} would be dropped")
        if name in table.aliases and table.aliases[name] not in keep:
            errors.append(
                f"used alias {name!r} target {table.aliases[name]!r} would be dropped"
            )

    return Analysis(
        table=table,
        used_names=used_names,
        dynamic_keep=dynamic_keep,
        dynamic_prefix_counts=dynamic_prefix_counts,
        unlisted_dynamic_prefixes=unlisted_dynamic_prefixes,
        keep=keep,
        scanned_files=scanned_files,
        json_icon_fields=json_icon_fields,
        errors=errors,
    )


def build_trimmed_text(analysis: Analysis) -> str:
    table = analysis.table
    kept_entries = [entry for entry in table.icons if entry.key in analysis.keep]
    icon_lines: list[str] = []
    for index, entry in enumerate(kept_entries):
        base = entry.raw_line.rstrip().rstrip(",").rstrip()
        if index + 1 < len(kept_entries):
            base += ","
        icon_lines.append(base)
    lines = (
        table.lines[: table.icons_block_start + 1]
        + icon_lines
        + table.lines[table.icons_block_end :]
    )
    text = "\n".join(lines)
    if table.trailing_newline:
        text += "\n"
    return text


def validate_generated(analysis: Analysis, text: str) -> list[str]:
    errors: list[str] = []
    try:
        candidate = parse_tabler_qml(text)
    except ValueError as err:
        return [f"generated QML parse failed: {err}"]
    if candidate.aliases != analysis.table.aliases:
        errors.append("generated aliases block differs from source")
    if candidate.default_icon != analysis.table.default_icon:
        errors.append("generated defaultIcon differs from source")
    candidate_keys = [entry.key for entry in candidate.icons]
    if len(candidate_keys) != len(set(candidate_keys)):
        errors.append("generated icons contain duplicate keys")
    if set(candidate_keys) != analysis.keep:
        missing = sorted(analysis.keep - set(candidate_keys))
        extra = sorted(set(candidate_keys) - analysis.keep)
        errors.append(f"generated icon set mismatch (missing={missing[:5]}, extra={extra[:5]})")
    errors.extend(validate_table(candidate))
    if not balanced_braces(text):
        errors.append("generated QML has unbalanced braces/brackets/parentheses")
    if not balanced_braces(analysis.table.text):
        errors.append("source QML has unbalanced braces/brackets/parentheses")
    return errors


def format_report(analysis: Analysis, candidate_text: str, source: Path) -> str:
    table = analysis.table
    before_lines = len(table.lines)
    after_lines = len(candidate_text.splitlines())
    before_bytes = len(table.text.encode("utf-8"))
    after_bytes = len(candidate_text.encode("utf-8"))
    saved_bytes = before_bytes - after_bytes
    saved_pct = (saved_bytes / before_bytes * 100.0) if before_bytes else 0.0
    kept_count = len(analysis.keep)
    dropped_count = len(table.icons) - kept_count
    icon_keys = {entry.key for entry in table.icons}
    used_icons = {name for name in analysis.used_names if name in icon_keys}
    used_aliases = {name for name in analysis.used_names if name in table.aliases}
    alias_targets = set(table.aliases.values())
    uncovered: list[str] = []
    for name in analysis.used_names:
        if name in icon_keys:
            if name not in analysis.keep:
                uncovered.append(name)
        elif name in table.aliases:
            if table.aliases[name] not in analysis.keep:
                uncovered.append(name)
        else:
            uncovered.append(name)

    lines = [
        f"source: {source}",
        f"before: {before_lines} lines, {before_bytes} bytes, "
        f"{len(table.icons)} enabled icons (+{len(table.disabled)} commented-out disabled)",
        f"after:  {after_lines} lines, {after_bytes} bytes, {kept_count} icons",
        f"drop:   {dropped_count} icons, {saved_bytes} bytes saved ({saved_pct:.1f}%)",
        f"keep breakdown: static icon refs={len(used_icons)}, "
        f"referenced aliases={len(used_aliases)}, all alias targets={len(alias_targets & {e.key for e in table.icons})}, "
        f"dynamic prefix whitelist={len(analysis.dynamic_keep)}, defaultIcon={table.default_icon}",
        f"aliases kept verbatim: {len(table.aliases)}",
        "dynamic prefixes: "
        + ", ".join(
            f"{prefix}*={count}"
            for prefix, count in analysis.dynamic_prefix_counts.items()
        ),
        "scanned files: "
        f"qml/js={analysis.scanned_files['qml_js']}, "
        f"json={analysis.scanned_files['json']}, "
        f"rs={analysis.scanned_files['rust']}; "
        f"static names used={len(analysis.used_names)}, json icon fields={len(analysis.json_icon_fields)}",
        f"coverage: {len(analysis.used_names) - len(uncovered)}/{len(analysis.used_names)} references resolvable; "
        f"uncovered static refs={len(uncovered)}",
    ]
    if analysis.unlisted_dynamic_prefixes:
        lines.append(
            "unlisted dynamic prefixes: "
            + ", ".join(sorted(analysis.unlisted_dynamic_prefixes))
        )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Trim IconsTabler.qml to referenced Tabler icons")
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT, help="nosdshell package root")
    parser.add_argument(
        "--source",
        type=Path,
        default=None,
        help="IconsTabler.qml path (default: <root>/Commons/IconsTabler.qml)",
    )
    parser.add_argument("--output", type=Path, default=None, help="write trimmed QML to PATH")
    parser.add_argument("--dry-run", action="store_true", help="report only; never write files")
    parser.add_argument("--check", action="store_true", help="validate source, references and generated QML")
    args = parser.parse_args(argv)

    root = args.root.resolve()
    source = (args.source or (root / "Commons" / "IconsTabler.qml")).resolve()
    if not source.is_file():
        print(f"error: source not found: {source}", file=sys.stderr)
        return 2
    if args.output is not None:
        output = args.output.resolve()
        if output == source:
            print("error: refusing to overwrite source IconsTabler.qml (use --dry-run)", file=sys.stderr)
            return 2
        excluded = {source, output}
    else:
        output = None
        excluded = {source}

    try:
        analysis = analyze(root, source, excluded)
    except ValueError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2

    candidate_text = build_trimmed_text(analysis)
    errors = list(analysis.errors) + validate_generated(analysis, candidate_text)
    report = format_report(analysis, candidate_text, source)
    print(report)

    if args.check:
        if errors:
            for err in errors:
                print(f"check FAILED: {err}", file=sys.stderr)
            return 1
        print(
            "check OK: source valid, all aliases resolve, references covered, "
            "generated QML valid, dynamic whitelist complete"
        )
        return 0

    if args.dry_run:
        if errors:
            for err in errors:
                print(f"error: {err}", file=sys.stderr)
            return 1
        print("dry-run: no files written")
        return 0

    if output is None:
        if errors:
            for err in errors:
                print(f"error: {err}", file=sys.stderr)
            return 1
        print("no --output given: no files written (use --output PATH or --dry-run)")
        return 0

    if errors:
        for err in errors:
            print(f"error: {err}", file=sys.stderr)
        return 1
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(candidate_text, encoding="utf-8")
    written = output.read_text(encoding="utf-8")
    written_errors = validate_generated(analysis, written)
    if written_errors:
        for err in written_errors:
            print(f"error: {err}", file=sys.stderr)
        return 1
    print(f"wrote {output} ({len(written.splitlines())} lines, {len(written.encode('utf-8'))} bytes)")
    print("validation OK: generated QML parses and icon set matches keep set")
    return 0


if __name__ == "__main__":
    sys.exit(main())
