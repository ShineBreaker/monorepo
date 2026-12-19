#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
tmp=$(mktemp -d)
check() {
  ruby "$root/.github/scripts/check-workflows.rb" "$@"
}

cat > "$tmp/bad.yml" <<'EOF'
env:
  GIT_DEFAULT_HASH: sha256
jobs:
  gate:
    runs-on: ubuntu-latest
    steps:
      - name: reads a project file from the repository root
        run: sed -n 's/x/y/p' mygo.json
      - name: nested script keeps the step working directory
        run: docker run -v "$PWD:/src" fedora:44 bash -c 'bash packaging/build-rpm.sh'
      - name: cd changes the directory for later tokens
        run: cd apps && cat mygo.json
      - name: unterminated quote still checks the rest of the step
        run: cat 'unterminated mygo.json
EOF
if output=$(check "$tmp/bad.yml" 2>&1); then
  echo "check-workflows accepted a wrong working directory" >&2
  exit 1
fi
for expected in "mygo.json 不存在于 仓库根" "packaging/build-rpm.sh 不存在于 仓库根" "mygo.json 不存在于 apps" "unterminated quote still checks"; do
  grep -qF "$expected" <<< "$output" || { echo "check-workflows 没有报告：$expected" >&2; exit 1; }
done

cat > "$tmp/good.yml" <<'EOF'
env:
  GIT_DEFAULT_HASH: sha256
jobs:
  gate:
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: apps/games/LZSync
    steps:
      - run: sed -n 's/x/y/p' mygo.json
      - run: go tool mygo vet ./internal/nativeui
      - run: cp app.apk resources/windows-amd64/
      - run: echo "see CHANGELOG.md" > CHANGELOG.md
      - run: bash packaging/build-rpm.sh
        working-directory: apps/agents/dsh-glance
      - run: cd ../../agents/dsh-glance && bash packaging/build-rpm.sh
      - run: bash .github/scripts/release.sh
        working-directory: ${{ github.workspace }}
      - run: ./gradlew assembleRelease
        working-directory: apps/android/${{ matrix.project }}
  root:
    runs-on: ubuntu-latest
    steps:
      - run: printf 'x' 2>mygo.json
      - run: |
          cat <<'EOT' | tee notes.md
          see mygo.json and packaging/build-rpm.sh
          EOT
      - name: pwsh steps are not tokenized as bash
        shell: pwsh
        run: Compress-Archive -Path mygo.json -DestinationPath out.zip
EOF
check "$tmp/good.yml"

printf 'env:\n  GIT_DEFAULT_HASH: sha1\njobs: {}\n' > "$tmp/hash.yml"
if check "$tmp/hash.yml" 2>/dev/null; then
  echo "check-workflows accepted a missing SHA-256 environment" >&2
  exit 1
fi

printf 'jobs: [\n' > "$tmp/syntax.yml"
if check "$tmp/syntax.yml" 2>/dev/null; then
  echo "check-workflows accepted broken YAML" >&2
  exit 1
fi

echo "check-workflows policies passed"
