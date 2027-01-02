#!/usr/bin/env bash
# ARCHIVED — the Rust implementation's CI helpers.
#
# Part of the retired Rust tree (LEGACY-RUST.md). No workflow invokes this script: the only active
# workflow is `.github/workflows/blood-ci.yml`, which runs Blood verbs and no cargo. Kept as the
# record of what the retired pipeline checked.

# Exercise the real BloodFlow window on a private X11 server. This is a graphical
# smoke test, not a substitute for manual validation on every shipped OS.
set -euo pipefail

if [[ "${1:-}" != "--inner" ]]; then
    binary="${1:-target/release/nexus}"
    artifacts="${2:-${RUNNER_TEMP:-/tmp}/nexus-ui-smoke}"
    mkdir -p "$artifacts"
    data_dir="$(mktemp -d)"
    runtime_dir="$(mktemp -d)"
    chmod 700 "$runtime_dir"
    export NEXUS_DATA_DIR="$data_dir"
    export XDG_RUNTIME_DIR="$runtime_dir"
    export LIBGL_ALWAYS_SOFTWARE=1
    export NO_AT_BRIDGE=1
    cleanup() {
        rm -rf "$data_dir" "$runtime_dir"
    }
    trap cleanup EXIT
    timeout --signal=TERM --kill-after=5s 90s \
        xvfb-run -a -s '-screen 0 1280x800x24' \
        bash "$0" --inner "$binary" "$artifacts"
    exit
fi

binary="$2"
artifacts="$3"
mkdir -p "$artifacts"
app_pid=''
wm_pid=''
cleanup() {
    local status=$?
    if [[ -n "$app_pid" ]] && kill -0 "$app_pid" 2>/dev/null; then
        kill -TERM "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
    if [[ -n "$wm_pid" ]] && kill -0 "$wm_pid" 2>/dev/null; then
        kill -TERM "$wm_pid" 2>/dev/null || true
        wait "$wm_pid" 2>/dev/null || true
    fi
    if [[ $status -ne 0 && -f "$artifacts/app.log" ]]; then
        echo '--- BloodFlow application log ---' >&2
        cat "$artifacts/app.log" >&2
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

openbox --sm-disable >"$artifacts/openbox.log" 2>&1 &
wm_pid=$!
start_ns="$(date +%s%N)"
"$binary" >"$artifacts/app.log" 2>&1 &
app_pid=$!

window_id=''
for ((attempt = 0; attempt < 120; attempt++)); do
    if ! kill -0 "$app_pid" 2>/dev/null; then
        echo 'BloodFlow exited before creating a visible window.' >&2
        exit 1
    fi
    window_id="$(xdotool search --onlyvisible --name 'BloodFlow' 2>/dev/null | head -n 1 || true)"
    if [[ -n "$window_id" ]]; then
        break
    fi
    sleep 0.25
done
if [[ -z "$window_id" ]]; then
    echo 'BloodFlow did not create a visible window within 30 seconds.' >&2
    exit 1
fi
window_ns="$(date +%s%N)"
startup_ms=$(( (window_ns - start_ns) / 1000000 ))
window_title="$(xdotool getwindowname "$window_id")"
if [[ "$window_title" != *BloodFlow* ]]; then
    echo "Unexpected BloodFlow window title: $window_title" >&2
    exit 1
fi
xdotool windowactivate --sync "$window_id" 2>/dev/null || true
# Let the first complete frame and storage snapshot arrive before capturing.
sleep 2
import -window "$window_id" "$artifacts/nexus-linux.png"
if [[ ! -s "$artifacts/nexus-linux.png" ]]; then
    echo 'The graphical screenshot was not created.' >&2
    exit 1
fi

# Use the application's native Alt+F4 binding, then fall back to the window
# close message only if the binding did not get a chance to be delivered.
close_ns="$(date +%s%N)"
xdotool key --clearmodifiers alt+F4 2>/dev/null || true
for ((attempt = 0; attempt < 40; attempt++)); do
    if ! kill -0 "$app_pid" 2>/dev/null; then
        break
    fi
    sleep 0.25
done
if kill -0 "$app_pid" 2>/dev/null; then
    xdotool windowclose "$window_id" 2>/dev/null || true
fi
for ((attempt = 0; attempt < 40; attempt++)); do
    if ! kill -0 "$app_pid" 2>/dev/null; then
        break
    fi
    sleep 0.25
done
if kill -0 "$app_pid" 2>/dev/null; then
    echo 'BloodFlow did not shut down after the native window close request.' >&2
    exit 1
fi
set +e
wait "$app_pid"
app_status=$?
set -e
app_pid=''
shutdown_ns="$(date +%s%N)"
shutdown_ms=$(( (shutdown_ns - close_ns) / 1000000 ))
if [[ $app_status -ne 0 ]]; then
    echo "BloodFlow exited with status $app_status during the smoke test." >&2
    exit "$app_status"
fi

printf '{\n  "window_title": "%s",\n  "startup_to_visible_window_ms": %s,\n  "shutdown_after_window_close_ms": %s,\n  "application_exit_code": %s,\n  "screenshot": "nexus-linux.png"\n}\n' \
    "$window_title" "$startup_ms" "$shutdown_ms" "$app_status" \
    >"$artifacts/metrics.json"
cat "$artifacts/metrics.json"
