#!/usr/bin/env bash
# ARCHIVED — the Rust implementation's CI helpers.
#
# Part of the retired Rust tree (LEGACY-RUST.md). No workflow invokes this script: the only active
# workflow is `.github/workflows/blood-ci.yml`, which runs Blood verbs and no cargo. Kept as the
# record of what the retired pipeline checked.

set -u

: "${RUNNER_TEMP:?RUNNER_TEMP must be set}"

run_logged() {
    local label="$1"
    shift
    local log="$RUNNER_TEMP/$label.log"

    set +e
    "$@" >"$log" 2>&1
    local status=$?
    set -e
    cat "$log"

    if [[ $status -ne 0 ]]; then
        python3 - "$label" "$log" <<'PY'
import sys
from pathlib import Path

label, path = sys.argv[1:]
text = Path(path).read_text(errors="replace")
if len(text) > 24000:
    text = text[:12000] + "\n... output truncated ...\n" + text[-12000:]
escaped = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
print(f"::error title={label}::{escaped}")
PY
        return "$status"
    fi
}

set -e
run_logged zbus-backport-fmt \
    cargo fmt --manifest-path vendor/zbus/zbus/Cargo.toml -- --check
run_logged zbus-backport-test \
    cargo test --manifest-path vendor/zbus/zbus/Cargo.toml --lib message::tests
