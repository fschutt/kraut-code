#!/usr/bin/env bash
# Recapture every native macOS Terminal + static Azul GUI screenshot and regenerate
# deterministic UI-script SVGs, then rebuild and strictly validate docs/screenshots.
#
# Usage:
#   scripts/capture-all-screenshots.sh
#
# Env overrides:
#   CAPTURE_W=640 CAPTURE_H=480 CAPTURE_SLEEP=2.2 SKIP_GUI=0
#
# Note: requires macOS Screen Recording permission for the calling terminal/agent.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

KRAUT_BIN="${KRAUT_BIN:-$(command -v kraut)}"
EXPECTED_VER="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
ACTUAL_VER="$("$KRAUT_BIN" --version 2>/dev/null | awk '{print $2}' || true)"
echo "Using kraut binary: $KRAUT_BIN (version=${ACTUAL_VER:-unknown}, Cargo.toml=${EXPECTED_VER:-unknown})"
if [ -n "$EXPECTED_VER" ] && [ -n "$ACTUAL_VER" ] && [ "$ACTUAL_VER" != "$EXPECTED_VER" ] && [ "${ALLOW_STALE_BIN:-0}" != "1" ]; then
  echo "ERROR: $KRAUT_BIN is v$ACTUAL_VER, expected v$EXPECTED_VER from Cargo.toml." >&2
  echo "Install the latest release (curl -fsSL https://krautcode.app/install.sh | sh) or pass ALLOW_STALE_BIN=1." >&2
  exit 1
fi

export CAPTURE_W="${CAPTURE_W:-640}"
export CAPTURE_H="${CAPTURE_H:-480}"
export CAPTURE_SLEEP="${CAPTURE_SLEEP:-2.2}"

echo "=== 1/3 Regenerating deterministic UI-script SVGs ==="
for script in docs/ui-scripts/*.json; do
  echo "  -> $script"
  "$KRAUT_BIN" ui-render --script "$script"
done

echo "=== 2/3 Capturing native macOS Terminal screenshots (${CAPTURE_W}x${CAPTURE_H}) ==="
./scripts/capture-terminal.sh site/screenshots/native-kraut-help.png \
  "clear && '$KRAUT_BIN' --help | head -n 28"

./scripts/capture-terminal.sh site/screenshots/native-kraut-docs.png \
  "clear && '$KRAUT_BIN' docs"

./scripts/capture-terminal.sh site/screenshots/native-kraut-providers.png \
  "clear && '$KRAUT_BIN' providers | head -n 28"

./scripts/capture-terminal.sh site/screenshots/native-kraut-private.png \
  "clear && '$KRAUT_BIN' providers --category private"

./scripts/capture-terminal.sh site/screenshots/native-kraut-archive.png \
  "clear && '$KRAUT_BIN' archive --list | head -n 26"

./scripts/capture-terminal.sh site/screenshots/native-kraut-usage.png \
  "clear && '$KRAUT_BIN' usage"

./scripts/capture-terminal.sh site/screenshots/native-kraut-usage-retro.png \
  "clear && '$KRAUT_BIN' usage --retro"

./scripts/capture-terminal.sh site/screenshots/native-kraut-sandbox.png \
  "clear && '$KRAUT_BIN' sandbox"

# Capture the live mascot-free TUI (launches kraut in a clean temp window briefly)
CAPTURE_SLEEP=2.5 ./scripts/capture-terminal.sh site/screenshots/native-kraut-tui.png \
  "clear && '$KRAUT_BIN' --bare"

if [ "${SKIP_GUI:-0}" != "1" ]; then
  echo "=== 2b/3 Capturing native macOS kraut gui (static Azul CPU GUI) ==="
  "$KRAUT_BIN" gui >/tmp/kraut-gui-capture.log 2>&1 &
  GUI_PID=$!
  sleep 3.0
  WID=""
  if command -v swift >/dev/null 2>&1; then
    WID="$(swift <<'SWIFT' 2>/dev/null || true
import CoreGraphics
import Foundation
let opts: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
guard let list = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] else { exit(1) }
for w in list {
    let owner = w[kCGWindowOwnerName as String] as? String ?? ""
    let title = w[kCGWindowName as String] as? String ?? ""
    let layer = w[kCGWindowLayer as String] as? Int ?? 1
    if layer == 0 && (owner.lowercased().contains("kraut") || title.contains("Kraut Code")) {
        if let id = w[kCGWindowNumber as String] as? Int {
            print(id)
            exit(0)
        }
    }
}
SWIFT
)"
  fi
  if [ -n "$WID" ]; then
    screencapture -x -l "$WID" site/screenshots/native-kraut-gui-chat.png
    echo "Saved native GUI screenshot: site/screenshots/native-kraut-gui-chat.png"
  else
    echo "WARNING: could not locate kraut gui window id; inspect /tmp/kraut-gui-capture.log" >&2
  fi
  kill "$GUI_PID" 2>/dev/null || true
  wait "$GUI_PID" 2>/dev/null || true
fi

echo "=== 3/3 Rebuilding docs (azul-doc style) and validating screenshots ==="
python3 scripts/build-docs.py --strict
echo "Done!"
