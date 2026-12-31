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
  "clear && '$KRAUT_BIN' providers | awk 'NR<=28'"

./scripts/capture-terminal.sh site/screenshots/native-kraut-private.png \
  "clear && '$KRAUT_BIN' providers --category private"

CAPTURE_SLEEP=10.0 ./scripts/capture-terminal.sh site/screenshots/native-kraut-archive.png \
  "clear && '$KRAUT_BIN' archive --list | awk 'NR<=14'"

CAPTURE_SLEEP=2.5 ./scripts/capture-terminal.sh site/screenshots/native-kraut-usage.png \
  "clear && '$KRAUT_BIN' usage"

CAPTURE_SLEEP=7.0 ./scripts/capture-terminal.sh site/screenshots/native-kraut-usage-retro.png \
  "clear && '$KRAUT_BIN' usage --retro | awk 'NR<=26'"

CAPTURE_SLEEP=3.0 ./scripts/capture-terminal.sh site/screenshots/native-kraut-sandbox.png \
  "clear && '$KRAUT_BIN' doctor"

# Capture the live mascot-free TUI (launches kraut in a clean temp window briefly)
CAPTURE_SLEEP=2.5 ./scripts/capture-terminal.sh site/screenshots/native-kraut-tui.png \
  "clear && '$KRAUT_BIN' --bare"

if [ "${SKIP_GUI:-0}" != "1" ]; then
  echo "=== 2b/3 Capturing native macOS kraut gui (static Azul CPU GUI) ==="
  "$KRAUT_BIN" gui >/tmp/kraut-gui-capture.log 2>&1 &
  GUI_PID=$!
  sleep 3.0
  WID=""
  if command -v python3 >/dev/null 2>&1; then
    WID="$(python3 - <<'PY' 2>/dev/null || true
import ctypes, ctypes.util
cf = ctypes.CDLL(ctypes.util.find_library('CoreFoundation'))
cg = ctypes.CDLL(ctypes.util.find_library('CoreGraphics'))
cf.CFArrayGetCount.argtypes = [ctypes.c_void_p]; cf.CFArrayGetCount.restype = ctypes.c_long
cf.CFArrayGetValueAtIndex.argtypes = [ctypes.c_void_p, ctypes.c_long]; cf.CFArrayGetValueAtIndex.restype = ctypes.c_void_p
cf.CFDictionaryGetValue.argtypes = [ctypes.c_void_p, ctypes.c_void_p]; cf.CFDictionaryGetValue.restype = ctypes.c_void_p
cf.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]; cf.CFStringCreateWithCString.restype = ctypes.c_void_p
cf.CFStringGetCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]; cf.CFStringGetCString.restype = ctypes.c_bool
cf.CFNumberGetValue.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]; cf.CFNumberGetValue.restype = ctypes.c_bool
cf.CFRelease.argtypes = [ctypes.c_void_p]
cg.CGWindowListCopyWindowInfo.argtypes = [ctypes.c_uint32, ctypes.c_uint32]; cg.CGWindowListCopyWindowInfo.restype = ctypes.c_void_p
def cfstr(s): return cf.CFStringCreateWithCString(None, s.encode(), 0x08000100)
def get_str(d, key):
    k = cfstr(key); v = cf.CFDictionaryGetValue(d, k); cf.CFRelease(k)
    if not v: return ""
    buf = ctypes.create_string_buffer(512)
    return buf.value.decode(errors="replace") if cf.CFStringGetCString(v, buf, 512, 0x08000100) else ""
def get_int(d, key):
    k = cfstr(key); v = cf.CFDictionaryGetValue(d, k); cf.CFRelease(k)
    if not v: return None
    out = ctypes.c_int64()
    return out.value if cf.CFNumberGetValue(v, 4, ctypes.byref(out)) else None
arr = cg.CGWindowListCopyWindowInfo(1 | 16, 0)
for i in range(cf.CFArrayGetCount(arr)):
    d = cf.CFArrayGetValueAtIndex(arr, i)
    owner, title = get_str(d, "kCGWindowOwnerName"), get_str(d, "kCGWindowName")
    if get_int(d, "kCGWindowLayer") == 0 and ("kraut" in owner.lower() or "kraut code" in title.lower()):
        wid = get_int(d, "kCGWindowNumber")
        if wid: print(wid); break
cf.CFRelease(arr)
PY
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
