#!/usr/bin/env bash
# 用法：bash packaging/measure-guix.sh /gnu/store/...-bot-glance-0.8.0 [...]
# 传实际输出而不是包名：不同 channel 可能提供同名、同版本但内容不同的包。
set -euo pipefail
export LC_ALL=C
: "${1:?expected a Guix store output}"

for out in "$@"; do
  echo "Package (closure, self): $out"
  guix size "$out" | awk -v out="${out%/}" '$1 == out || $1 == "total:"'
  find "$out/share/bot-glance" -type f -printf '%P\n' | sort
  for name in bot-glance bot-glance-ui; do
    wrapper="$out/bin/$name"
    if [[ "$name" == bot-glance-ui && ! -e "$wrapper" ]]; then
      echo 'No separate UI binary'
      continue
    fi
    elf="$out/bin/.$name-real"
    test -x "$wrapper" && test -x "$elf" || exit 1
    stat -c '%n: %s bytes' "$elf"
    readelf -d "$elf" | awk '/NEEDED/ {print $NF}'
    # 不把开发 shell 的 LD_LIBRARY_PATH 或 LD_PRELOAD 算入发行包。
    deps="$(env -i PATH="$PATH" LC_ALL=C ldd "$elf")"
    echo "$deps"
    if [[ "$deps" == *'not found'* ]]; then exit 1; fi
    mapfile -t libs < <(awk '{for(i=1;i<=NF;i++) if ($i ~ /^\/gnu\/store\//) print $i}' \
      <<<"$deps" | xargs -r -n1 readlink -f | sort -u)
    (( ${#libs[@]} > 0 ))
    printf 'Resolved ELF libraries (%d files, bytes): ' "${#libs[@]}"
    du -bc "${libs[@]}" | tail -n 1
    mapfile -t roots < <(printf '%s\n' "${libs[@]}" | cut -d/ -f1-4 | sort -u)
    printf 'Guix closure of library providers (excludes application and wrappers): '
    guix size "${roots[@]}" | tail -n 1
  done
done
