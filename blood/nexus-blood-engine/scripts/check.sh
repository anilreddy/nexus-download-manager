#!/usr/bin/env bash
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

if ! command -v blood >/dev/null 2>&1; then
  echo "Blood 0.0.28 is required. Install the checksum-verified official toolchain first." >&2
  exit 127
fi

version=$(blood --version)
printf 'toolchain: %s\n' "$version"
case "$version" in
  *0.0.28*) ;;
  *) echo "expected Blood 0.0.28, got: $version" >&2; exit 2 ;;
esac

blood check
blood lint
blood test
mkdir -p build
blood build nexus_blood.main --release -o build/nexus-blood-engine
printf 'built: %s/build/nexus-blood-engine\n' "$root"
