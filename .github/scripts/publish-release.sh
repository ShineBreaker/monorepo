#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "Usage: $0 <create|assets|metadata|upload> <tag> <title> <notes-file> <verify-tag:true|false> <prerelease:true|false> [asset ...]" >&2
  exit 2
}

[[ $# -ge 6 ]] || usage
mode=$1
tag=$2
title=$3
notes_file=$4
verify_tag=$5
prerelease=$6
shift 6

case "$verify_tag" in true|false) ;; *) usage ;; esac
case "$prerelease" in true|false) ;; *) usage ;; esac

create_release() {
  local args=(release create "$tag" --latest=false)
  [[ -n $title ]] && args+=(--title "$title")
  if [[ -n $notes_file ]]; then
    [[ -f $notes_file ]] || { echo "Release notes file not found: $notes_file" >&2; exit 1; }
    args+=(--notes-file "$notes_file")
  fi
  [[ $verify_tag == true ]] && args+=(--verify-tag)
  [[ $prerelease == true ]] && args+=(--prerelease)
  gh "${args[@]}" "$@"
}

case "$mode" in
  create)
    create_release "$@"
    ;;
  assets)
    [[ $# -gt 0 ]] || { echo "assets mode needs at least one asset" >&2; exit 2; }
    if gh release view "$tag" >/dev/null 2>&1; then
      gh release upload "$tag" "$@" --clobber
    else
      create_release "$@"
    fi
    ;;
  metadata)
    if gh release view "$tag" >/dev/null 2>&1; then
      args=(release edit "$tag" --latest=false)
      [[ -n $title ]] && args+=(--title "$title")
      if [[ -n $notes_file ]]; then
        [[ -f $notes_file ]] || { echo "Release notes file not found: $notes_file" >&2; exit 1; }
        args+=(--notes-file "$notes_file")
      fi
      gh "${args[@]}"
    else
      create_release "$@"
    fi
    ;;
  upload)
    [[ $# -gt 0 ]] || { echo "upload mode needs at least one asset" >&2; exit 2; }
    gh release upload "$tag" "$@"
    ;;
  *) usage ;;
esac
