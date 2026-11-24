#!/usr/bin/env bash
# Lint nosDshell QML files with qmllint, resolving qs.* and Quickshell.*
# imports via a generated mirror tree (never written into the repo).
#
# Usage:
#   Scripts/dev/lint.sh                 # all repo .qml files
#   Scripts/dev/lint.sh --changed       # files changed vs HEAD + untracked,
#                                       # plus every file that uses a changed type
#   Scripts/dev/lint.sh file.qml ...    # explicit files
#
# Mirror tree: $NOSD_VERIFY_DIR/qmlimp/qs/... with a generated `qmldir` per
# dir (qmllint requires qmldir to resolve directory imports; Quickshell
# itself doesn't need it). Quickshell.* qmltypes come from the same fork as
# runtime by default; QS_PKG=quickshell is an explicit upstream check.
#
# Prints only Error:/Critical:/Fatal: diagnostics; full output for failing
# files goes to $NOSD_VERIFY_DIR/logs/lint-errors.log. Exits non-zero if any
# file produces an error.
#
# Repo-level consistency checks (settings keys, translations) always run too,
# even under --changed: dead keys are only detectable against the whole
# corpus, not per file.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/../.." && pwd)"
WORK="${NOSD_VERIFY_DIR:-/tmp/nosd-verify}"
MIRROR="$WORK/qmlimp"
mkdir -p "$WORK/logs"

# No qmllint on this host (no guix home, no distro Qt): rerun the whole
# script inside the nix test environment, which carries qmllint and the
# quickshell qml modules (Scripts/test/lib/pkgenv.sh).
if [ -z "${QMLLINT:-}" ] && [ -z "${NOSD_LINT_IN_ENV:-}" ] \
  && [ ! -x "$HOME/.guix-home/profile/bin/qmllint" ] && ! command -v qmllint > /dev/null; then
  # shellcheck source=../test/lib/pkgenv.sh
  . "$REPO/Scripts/test/lib/pkgenv.sh"
  if [ "$(nosd_pkg_backend)" = nix ]; then
    NOSD_LINT_IN_ENV=1 nosd_pkg_run "" "$0" "$@"
    exit $?
  fi
fi

# --- repo consistency checks ---------------------------------------------
FAIL=0
pushd "$REPO" > /dev/null
for check in check-settings-keys check-translations check-popup-motion check-motion check-locale-format check-docs-sync check-groove-separators check-launch-path check-layer-namespaces check-wheel-accepted check-scrollview-content check-migration-registry check-settings-row-budget check-raw-values check-on-signal-collision; do
  if ! python3 "$SCRIPT_DIR/$check.py"; then
    FAIL=1
  fi
done
# Motion curve tokens in Commons/Style.qml must match their CDS references
# (DESIGN §1.7; the script also generates them with --emit).
if ! python3 "$REPO/Scripts/test/test-motion-curves.py"; then
  FAIL=1
fi
if [ "$FAIL" -gt 0 ]; then
  popd > /dev/null
  exit 1
fi
# The settings search index must match what the current sources generate
# (lefthook's pre-commit rebuild is not available on this machine).
if ! python3 "$REPO/Scripts/test/build-settings-search-index.py" --check; then
  FAIL=1
fi
popd > /dev/null
[ "$FAIL" -gt 0 ] && exit 1

QMLLINT="${QMLLINT:-$HOME/.guix-home/profile/bin/qmllint}"
[ -x "$QMLLINT" ] || QMLLINT=$(command -v qmllint) || { echo "qmllint not found" >&2; exit 2; }
QTQML="${QTQML:-${NOSD_QTQML:-$HOME/.guix-home/profile/lib/qt6/qml}}"
[ -d "$QTQML" ] || QTQML=/usr/lib/qt6/qml   # distro layout fallback (CI containers)
[ -d "$QTQML" ] || QTQML=""

# Quickshell qml dir. QSQML/NOSD_QSQML overrides win (CI can pass a
# distro package's lib/qt6/qml); otherwise resolve the selected package from
# the same backend as the runtime. Do not silently lint against a different
# fork: that hides missing fork-only imports and qmltypes.
# The earlier nix fallback branch is skipped when this host already has
# qmllint, so load the backend helpers before resolving the runtime package.
if ! declare -F nosd_pkg_backend >/dev/null; then
  # shellcheck source=../test/lib/pkgenv.sh
  . "$REPO/Scripts/test/lib/pkgenv.sh"
fi
QSQML="${QSQML:-${NOSD_QSQML:-}}"
if [ -z "$QSQML" ]; then
  qspkg="${QS_PKG:-quickshell-nosd-git}"
  case "$(nosd_pkg_backend)" in
    guix)
      d=$(guix build "$qspkg" 2>/dev/null | tail -1)/lib/qt6/qml
      [ -d "$d" ] && QSQML="$d"
      ;;
    nix)
      qspkg_path=$(nosd_nix_env 2>/dev/null) || qspkg_path=""
      if [ -n "$qspkg_path" ] && [ -f "$qspkg_path/quickshell-path" ]; then
        d=$(cat "$qspkg_path/quickshell-path")/lib/qt-6/qml
        [ -d "$d" ] && QSQML="$d"
      fi
      ;;
  esac
fi
echo "qmllint=$QMLLINT  qsqml=${QSQML:-none}"

# --- build mirror tree ---------------------------------------------------
rm -rf "$MIRROR"; mkdir -p "$MIRROR/qs"
cd "$REPO"
find . \( -name "*.qml" -o -name "*.js" -o -name "*.mjs" \) -not -path "./references/*" | while read -r f; do
  rel="${f#./}"; d=$(dirname "$rel")
  mkdir -p "$MIRROR/qs/$d"
  ln -sf "$REPO/$rel" "$MIRROR/qs/$d/$(basename "$f")"
done
find "$MIRROR/qs" -type d | while read -r d; do
  mapfile -t qmls < <(find "$d" -maxdepth 1 -name "*.qml" -printf "%f\n" | sort)
  [ ${#qmls[@]} -eq 0 ] && continue
  rel="${d#$MIRROR/qs}"; rel="${rel#/}"
  mod="qs"; [ -n "$rel" ] && mod="qs.${rel//\//.}"
  {
    echo "module $mod"
    for f in "${qmls[@]}"; do
      t="${f%.qml}"
      if head -3 "$d/$f" | grep -q "^pragma Singleton"; then
        echo "singleton $t 1.0 $f"
      else
        echo "$t 1.0 $f"
      fi
    done
  } > "$d/qmldir"
done
echo "mirror: $(find "$MIRROR/qs" -name qmldir | wc -l) qmldir files in $MIRROR/qs"

# --- file selection ------------------------------------------------------
if [ "${1:-}" = "--changed" ]; then
  mapfile -t CHANGED < <(cd "$REPO" && { git diff --name-only HEAD -- '*.qml'; git ls-files -o --exclude-standard -- '*.qml'; } | sort -u | grep -v '^references/')
  # A changed component can break the files that instantiate it (a removed
  # property fails `Foo { bar: 1 }` at load time, and the whole config with
  # it), so lint every file that uses a changed type name too. Build one
  # regular expression instead of rescanning the repository once per file.
  types_pattern=$(printf '%s\n' "${CHANGED[@]}" | sed 's/\.qml$//' | grep -v '^$' | paste -sd'|' -)
  USERS=()
  if [ -n "$types_pattern" ]; then
    mapfile -t USERS < <(cd "$REPO" && grep -rlE --include='*.qml' "(^|[^A-Za-z0-9_.])(${types_pattern})[[:space:]]*\{" . | sed 's|^\./||' | grep -v '^references/' || true)
  fi
  mapfile -t FILES < <(printf '%s\n' "${CHANGED[@]}" "${USERS[@]}" | grep -v '^$' | sort -u | sed "s|^|$REPO/|")
elif [ $# -gt 0 ]; then
  mapfile -t FILES < <(printf "%s\n" "$@" | while read -r f; do
    case "$f" in /*) echo "$f" ;; *) echo "$REPO/$f" ;; esac
  done | grep -v "/references/")
else
  mapfile -t FILES < <(find "$REPO" -name "*.qml" -not -path "$REPO/references/*" | sort)
fi
[ ${#FILES[@]} -eq 0 ] && { echo "no files to lint"; exit 0; }

# --- lint ----------------------------------------------------------------
TOTAL=0; ERRFILES=0; ERRN=0
ERRLOG="$WORK/logs/lint-errors.log"; : > "$ERRLOG"
for f in "${FILES[@]}"; do
  out=$("$QMLLINT" ${QSQML:+-I "$QSQML"} ${QTQML:+-I "$QTQML"} -I "$MIRROR" "$f" 2>&1)
  # Assigning a property the type does not have ("Could not find property"
  # in an object declaration) is only a qmllint warning, but at runtime it
  # aborts loading the whole configuration. Count it as an error. Member
  # lookups on dynamic objects share the [missing-property] category and
  # stay warnings: those are mostly settings JSON reads qmllint cannot type.
  # qmllint cannot resolve Quickshell's PanelWindow `margins.top/bottom/left/
  # right` group either, so those four names are left out (blind spot: a
  # component property literally named top/bottom/left/right). PopupWindow's
  # `anchor` group is the same class of blind spot: PopupAnchor is opaque in
  # the qmltypes, so `anchor.item`/`anchor.rect.*`/`anchor.adjustment` all
  # report missing. The names are too common to ignore globally, so drop
  # hits whose source line is an `anchor.` group assignment.
  PATTERN='^(Error|Critical|Fatal):|^Warning: .*Could not find property "[^"]*"\. \[missing-property\]'
  IGNORE='Could not find property "(top|bottom|left|right)"'
  hits=$(grep -E "$PATTERN" <<<"$out" | grep -vE "$IGNORE" || true)
  if grep -qE 'Could not find property' <<<"$hits"; then
    keep=""
    while IFS= read -r h; do
      ln=$(grep -oE ':[0-9]+:' <<<"$h" | head -1 | tr -d ':')
      if [ -n "$ln" ] && sed -n "${ln}p" "$f" | grep -qE '^[[:space:]]*anchor\.'; then
        continue
      fi
      keep+="$h"$'\n'
    done <<<"$hits"
    hits="${keep%$'\n'}"
  fi
  errs=$(grep -c . <<<"$hits" || true)
  if [ "$errs" -gt 0 ]; then
    echo "== ${f#$REPO/} ($errs)"
    head -10 <<<"$hits"
    { echo "== $f"; echo "$out"; echo; } >> "$ERRLOG"
    ERRFILES=$((ERRFILES+1)); ERRN=$((ERRN+errs))
  fi
  TOTAL=$((TOTAL+1))
done
echo "---- linted $TOTAL files | files with errors: $ERRFILES | error lines: $ERRN"
echo "full output: $ERRLOG"
[ "$ERRFILES" -gt 0 ] && exit 1
exit 0
