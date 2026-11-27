#!/usr/bin/env bash
# Downloads one tool release, checks its SHA-256 against the pinned value, and puts the binary
# on PATH. Usage: fetch-pinned.sh <url> <sha256> <binary-name>
# A .tar.gz is unpacked; any other file is the binary itself.
set -euo pipefail
url=$1 sum=$2 name=$3
bin="$RUNNER_TEMP/pinned-bin"
mkdir -p "$bin"
file="$RUNNER_TEMP/$name.download"
curl -fsSL --retry 5 --retry-delay 3 -o "$file" "$url"
echo "$sum  $file" | sha256sum --check --strict
case "$url" in
  *.tar.gz) tar -xzf "$file" -C "$bin" "$name" ;;
  *) mv "$file" "$bin/$name" ;;
esac
chmod +x "$bin/$name"
echo "$bin" >> "$GITHUB_PATH"
