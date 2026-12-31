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
  SELECTED_ARCHIVE="$GUI_ARCHIVE"
  echo "Downloading kraut with GUI ($TARGET)..."
else
  SELECTED_ARCHIVE="$ARCHIVE"
  echo "Downloading kraut ($TARGET)..."
  curl -fsSL "$BASE/$ARCHIVE" -o "$TMP/$ARCHIVE"
fi

# Verify SHA-384 checksum sidecar (matching tools.azlin.io / azci convention), falling back to SHA-256.
if curl -fsSL "$BASE/$SELECTED_ARCHIVE.sha384" -o "$TMP/$SELECTED_ARCHIVE.sha384" 2>/dev/null; then
  EXPECTED_SHA="$(awk '{print $1}' "$TMP/$SELECTED_ARCHIVE.sha384" | tr -d '[:space:]' | tr '[:upper:]' '[:lower:]')"
  EXPECTED_SHA="${EXPECTED_SHA#sha384:}"
  if command -v sha384sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha384sum "$TMP/$SELECTED_ARCHIVE" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL_SHA="$(shasum -a 384 "$TMP/$SELECTED_ARCHIVE" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
  else
    ACTUAL_SHA=""
  fi
  if [ -n "$EXPECTED_SHA" ] && [ -n "$ACTUAL_SHA" ]; then
    if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
      echo "SHA-384 mismatch for $SELECTED_ARCHIVE! Expected $EXPECTED_SHA, got $ACTUAL_SHA" >&2
      exit 1
    fi
    echo "Verified SHA-384 (sha384:$ACTUAL_SHA)"
  fi
elif curl -fsSL "$BASE/$SELECTED_ARCHIVE.sha256" -o "$TMP/$SELECTED_ARCHIVE.sha256" 2>/dev/null; then
  EXPECTED_SHA="$(awk '{print $1}' "$TMP/$SELECTED_ARCHIVE.sha256" | tr -d '[:space:]' | tr '[:upper:]' '[:lower:]')"
  if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha256sum "$TMP/$SELECTED_ARCHIVE" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL_SHA="$(shasum -a 256 "$TMP/$SELECTED_ARCHIVE" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
  else
    ACTUAL_SHA=""
  fi
  if [ -n "$EXPECTED_SHA" ] && [ -n "$ACTUAL_SHA" ]; then
    if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
      echo "SHA-256 mismatch for $SELECTED_ARCHIVE! Expected $EXPECTED_SHA, got $ACTUAL_SHA" >&2
      exit 1
    fi
    echo "Verified SHA-256 ($ACTUAL_SHA)"
  fi
fi

# Verify minisign signature sidecar if a signing public key (KRAUT_SIGNING_PUB) is provided.
# Note: in Azul's two-tier chain, the root key signs signing-key-statement.txt, while the
# signing key signs the archive itself. Full chain verification runs in `kraut update`.
if [ -n "${KRAUT_SIGNING_PUB:-}" ] && curl -fsSL "$BASE/$SELECTED_ARCHIVE.minisig" -o "$TMP/$SELECTED_ARCHIVE.minisig" 2>/dev/null; then
  if command -v rsign >/dev/null 2>&1; then
    rsign verify -P "$KRAUT_SIGNING_PUB" -x "$TMP/$SELECTED_ARCHIVE.minisig" "$TMP/$SELECTED_ARCHIVE"
    echo "Verified minisign signature (rsign)."
  elif command -v minisign >/dev/null 2>&1; then
    minisign -Vm "$TMP/$SELECTED_ARCHIVE" -P "$KRAUT_SIGNING_PUB" -x "$TMP/$SELECTED_ARCHIVE.minisig"
    echo "Verified minisign signature (minisign)."
  fi
fi

tar -xzf "$TMP/$SELECTED_ARCHIVE" -C "$TMP"

mkdir -p "$INSTALL_DIR"
# Stage on the same filesystem as $INSTALL_DIR so rename is atomic (avoids EXDEV from /tmp).
STAGE_BIN="$INSTALL_DIR/.kraut.tmp.$$"
cp "$TMP/kraut" "$STAGE_BIN"
chmod +x "$STAGE_BIN"
mv -f "$STAGE_BIN" "$INSTALL_DIR/kraut"

echo "Installed $("$INSTALL_DIR/kraut" --version 2>/dev/null || echo kraut) to $INSTALL_DIR/kraut"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Add $INSTALL_DIR to your PATH to run 'kraut' directly." ;;
esac
