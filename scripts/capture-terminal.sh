#!/usr/bin/env bash
# Capture a real native macOS terminal window (iTerm2 if installed, else Terminal.app)
# showing Kraut Code with native macOS window chrome.
#
# Usage:
#   scripts/capture-terminal.sh [output.png] [command-to-run]
#
# Note: macOS requires Screen Recording permission for the calling app to capture another
# window via `screencapture -l <window-id>`.

set -euo pipefail

OUT="${1:-site/screenshots/native-terminal.png}"
CMD="${2:-clear && kraut --version && echo '' && cat art/ourlady-16.ans && printf '\n  \033[1mKraut Code\033[0m — one Rust binary for every coding model\n  \033[2mhttps://krautcode.app\033[0m\n\n  ❯ kraut --model auto\n'}"
mkdir -p "$(dirname "$OUT")"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "capture-terminal.sh requires macOS (iTerm2 / Terminal.app + screencapture)." >&2
  exit 1
fi

ABS_OUT="$(cd "$(dirname "$OUT")" && pwd)/$(basename "$OUT")"
CWD="$(pwd)"
RUN_SCRIPT="$(mktemp -t kraut-capture.XXXXXX.sh)"
trap 'rm -f "$RUN_SCRIPT"' EXIT
cat > "$RUN_SCRIPT" <<RUNEOF
#!/usr/bin/env bash
cd "$CWD"
$CMD
RUNEOF
chmod +x "$RUN_SCRIPT"

CAPTURE_W="${CAPTURE_W:-640}"
CAPTURE_H="${CAPTURE_H:-480}"
RIGHT=$((120 + CAPTURE_W))
BOTTOM=$((90 + CAPTURE_H))

if [ -d "/Applications/iTerm.app" ]; then
  APP_NAME="iTerm2"
  osascript <<EOF
tell application "iTerm"
  activate
  set newWin to (create window with default profile)
  set bounds of newWin to {120, 90, $RIGHT, $BOTTOM}
  tell current session of newWin
    write text "bash '$RUN_SCRIPT'"
  end tell
end tell
EOF
else
  APP_NAME="Terminal"
  osascript <<EOF
tell application "Terminal"
  activate
  do script "bash '$RUN_SCRIPT'"
  set bounds of front window to {120, 90, $RIGHT, $BOTTOM}
end tell
EOF
fi

sleep "${CAPTURE_SLEEP:-2.0}"

# Find the CGWindowID of the frontmost terminal window via Swift/CoreGraphics or Quartz.
WID=""
if command -v swift >/dev/null 2>&1; then
  WID="$(swift - "$APP_NAME" <<'SWIFT' 2>/dev/null || true
import CoreGraphics
import Foundation
let target = CommandLine.arguments[1]
let opts: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
guard let list = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] else { exit(1) }
for w in list {
    let owner = w[kCGWindowOwnerName as String] as? String ?? ""
    let layer = w[kCGWindowLayer as String] as? Int ?? 1
    if layer == 0 && (owner == target || owner.contains(target)) {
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
  echo "Capturing native $APP_NAME window (id=$WID) -> $ABS_OUT"
  screencapture -x -l "$WID" "$ABS_OUT"
else
  echo "Capturing native $APP_NAME region (fallback: bounds 120,90,${CAPTURE_W}x${CAPTURE_H}) -> $ABS_OUT"
  screencapture -x -R "120,90,${CAPTURE_W},${CAPTURE_H}" "$ABS_OUT"
fi

if [ -s "$ABS_OUT" ]; then
  echo "Saved native screenshot: $ABS_OUT"
  ls -lh "$ABS_OUT"
else
  echo "Screenshot file empty — check macOS Screen Recording permission." >&2
  exit 1
fi
