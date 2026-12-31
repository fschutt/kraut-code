#!/bin/sh
# Kraut Code installer — https://krautcode.app/install.sh
set -eu

REPO="${KRAUT_REPO:-fschutt/kraut-code}"
INSTALL_DIR="${KRAUT_INSTALL_DIR:-$HOME/.local/bin}"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) TARGET="aarch64-apple-darwin" ;;
      x86_64)        TARGET="x86_64-apple-darwin" ;;
      *) echo "Unsupported macOS architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64)        TARGET="x86_64-unknown-linux-gnu" ;;
      aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
      *) echo "Unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "Unsupported OS: $OS (download Windows binaries from https://github.com/$REPO/releases)" >&2
    exit 1
    ;;
esac

if [ -n "${KRAUT_VERSION:-}" ]; then
  BASE="https://github.com/$REPO/releases/download/$KRAUT_VERSION"
else
  BASE="https://github.com/$REPO/releases/latest/download"
fi

GUI_ARCHIVE="kraut-with-gui-${TARGET}.tar.gz"
ARCHIVE="kraut-${TARGET}.tar.gz"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

if [ "${KRAUT_NO_GUI:-0}" != "1" ] && curl -fsSL "$BASE/$GUI_ARCHIVE" -o "$TMP/$GUI_ARCHIVE" 2>/dev/null; then
  echo "Downloading kraut with GUI ($TARGET)..."
  tar -xzf "$TMP/$GUI_ARCHIVE" -C "$TMP"
else
  echo "Downloading kraut ($TARGET)..."
  curl -fsSL "$BASE/$ARCHIVE" -o "$TMP/$ARCHIVE"
  tar -xzf "$TMP/$ARCHIVE" -C "$TMP"
fi

mkdir -p "$INSTALL_DIR"
mv "$TMP/kraut" "$INSTALL_DIR/kraut"
chmod +x "$INSTALL_DIR/kraut"

echo "Installed $("$INSTALL_DIR/kraut" --version 2>/dev/null || echo kraut) to $INSTALL_DIR/kraut"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Add $INSTALL_DIR to your PATH to run 'kraut' directly." ;;
esac
