#!/usr/bin/env python3
"""Check the Rust migration registry, version stamp and retired QML migrations.

Settings migrations are owned by nosd-daemon now:
  rust/crates/nosd-daemon/src/config/migrations.rs

Checks:
1. Commons/Migrations/ must be empty (the QML migration chain is retired;
   any leftover *.qml means a second, divergent chain is still present).
2. `MIGRATION_VERSIONS` must be strictly ascending, contain every expected
   historical migration version (v27..v86) and nothing else.
3. `apply_migration` must handle exactly the versions listed in
   `MIGRATION_VERSIONS` — a listed version without an arm is a silent no-op,
   an extra arm is a migration that never runs.
4. `LATEST_VERSION` must equal the highest registered migration and match
   `Commons/Settings.qml` `settingsVersion`: bumping the version without
   registering the migration stamps every config with a version whose
   migration never runs (Migration82 shipped exactly this way and needed a
   re-run migration to recover; AGENTS.md, migration rules in
   CODING_STANDARDS.md).
5. Optional `LEGACY_CLEANUP_VERSION` (the opt-in v87 3B cleanup) must be
   `LATEST_VERSION + 1` when present.

Any mismatch fails with the offending numbers listed.
"""

import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
MIGRATIONS_DIR = REPO / "Commons" / "Migrations"
SETTINGS = REPO / "Commons" / "Settings.qml"
MIGRATIONS_RS = (
    REPO / "rust" / "crates" / "nosd-daemon" / "src" / "config" / "migrations.rs"
)

# 原 QML 迁移链（v27..v85，含历史跳号占位）加上 v86 剪贴板 watch 键清理。
EXPECTED_VERSIONS = {
    27, 28, 32, 33, 35, 36, 37, 38, 40, 42, 43, 44, 45, 46, 47, 48, 49, 50, 53, 54, 55,
    56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76,
    77, 78, 79, 80, 81, 82, 83, 84, 85, 86,
}


def fail(message: str) -> None:
    print(f"FAIL: {message}")


def extract_match_arms(src: str) -> set[int] | None:
    """Versions handled by `match version { ... }` inside apply_migration."""
    m = re.search(
        r"fn apply_migration\(.*?match version \{(.*?)\n    \}", src, re.S
    )
    if m is None:
        return None
    handled: set[int] = set()
    for line in m.group(1).splitlines():
        arm = re.match(r"\s*([0-9|\s]+?)\s*=>", line)
        if arm is None:
            continue
        for part in arm.group(1).split("|"):
            part = part.strip()
            if part.isdigit():
                handled.add(int(part))
    return handled


def main() -> int:
    ok = True

    qml_files = (
        sorted(MIGRATIONS_DIR.glob("*.qml")) if MIGRATIONS_DIR.is_dir() else []
    )
    if qml_files:
        ok = False
        fail(
            "Commons/Migrations must be empty; still contains: "
            f"{[p.name for p in qml_files]}"
        )

    if not MIGRATIONS_RS.is_file():
        fail(f"missing Rust migration registry: {MIGRATIONS_RS.relative_to(REPO)}")
        return 1
    src = MIGRATIONS_RS.read_text(encoding="utf-8")

    versions_match = re.search(
        r"pub const MIGRATION_VERSIONS:\s*&\[u32\]\s*=\s*&\[(.*?)\];", src, re.S
    )
    if versions_match is None:
        fail("no `MIGRATION_VERSIONS` constant found in migrations.rs")
        return 1
    versions = [int(n) for n in re.findall(r"\d+", versions_match.group(1))]

    if versions != sorted(versions) or len(versions) != len(set(versions)):
        ok = False
        fail(f"MIGRATION_VERSIONS must be strictly ascending without duplicates: {versions}")

    registered = set(versions)
    if registered != EXPECTED_VERSIONS:
        ok = False
        missing = sorted(EXPECTED_VERSIONS - registered)
        extra = sorted(registered - EXPECTED_VERSIONS)
        if missing:
            fail(f"migrations missing from MIGRATION_VERSIONS: {missing}")
        if extra:
            fail(f"unexpected versions in MIGRATION_VERSIONS: {extra}")

    handled = extract_match_arms(src)
    if handled is None:
        ok = False
        fail("could not parse `match version` arms in apply_migration")
    else:
        if registered - handled:
            ok = False
            fail(
                "listed in MIGRATION_VERSIONS but no apply_migration arm "
                f"(migration never runs): {sorted(registered - handled)}"
            )
        if handled - registered:
            ok = False
            fail(
                "apply_migration arm not listed in MIGRATION_VERSIONS "
                f"(migration never reached): {sorted(handled - registered)}"
            )

    latest_match = re.search(
        r"pub const LATEST_VERSION:\s*u32\s*=\s*(\d+);", src
    )
    if latest_match is None:
        ok = False
        fail("no `LATEST_VERSION` constant found in migrations.rs")
        latest = None
    else:
        latest = int(latest_match.group(1))
        if registered and latest != max(registered):
            ok = False
            fail(
                f"LATEST_VERSION={latest} but highest registered migration is "
                f"{max(registered)} — the version stamp must track the registry"
            )

    settings_src = SETTINGS.read_text(encoding="utf-8")
    version_match = re.search(r"settingsVersion:\s*(\d+)", settings_src)
    if version_match is None:
        ok = False
        fail("no `settingsVersion:` found in Commons/Settings.qml")
        version = None
    else:
        version = int(version_match.group(1))
        if latest is not None and version != latest:
            ok = False
            fail(
                f"settingsVersion={version} in Commons/Settings.qml but "
                f"LATEST_VERSION={latest} in migrations.rs — they must match"
            )

    legacy_match = re.search(
        r"pub const LEGACY_CLEANUP_VERSION:\s*u32\s*=\s*(\d+);", src
    )
    legacy = int(legacy_match.group(1)) if legacy_match else None
    if legacy is not None and latest is not None and legacy != latest + 1:
        ok = False
        fail(
            f"LEGACY_CLEANUP_VERSION={legacy} must be LATEST_VERSION+1 "
            f"({latest + 1})"
        )
    if legacy is not None and legacy in registered:
        ok = False
        fail(
            f"LEGACY_CLEANUP_VERSION={legacy} must stay out of MIGRATION_VERSIONS "
            "(it is opt-in via MigrationOptions)"
        )

    if ok:
        extra = (
            f", optional legacy cleanup=v{legacy}" if legacy is not None else ""
        )
        print(
            f"migration registry ok: {len(registered)} rust migrations, "
            f"settingsVersion={version}{extra}"
        )
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
