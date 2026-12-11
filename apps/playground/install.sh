#!/bin/sh
# Kento CLI installer — downloads the prebuilt release binary for macOS/Linux
# and verifies its SHA-256 checksum against SHA256SUMS.txt before installing.
#
# Usage:
#   curl -fsSL https://tamesystems.github.io/kento/install.sh | sh
#   KENTO_VERSION=v0.1.0 KENTO_INSTALL_DIR=/usr/local/bin sh install.sh

set -eu

REPO="tamesystems/kento"
INSTALL_DIR="${KENTO_INSTALL_DIR:-$HOME/.local/bin}"

need_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "error: required command '$1' not found" >&2
    exit 1
  fi
}

need_cmd curl
need_cmd tar

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) TARGET="aarch64-apple-darwin" ;;
      x86_64)        TARGET="x86_64-apple-darwin" ;;
      *)
        echo "error: unsupported macOS architecture '$ARCH'" >&2
        exit 1
        ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64) TARGET="x86_64-unknown-linux-gnu" ;;
      *)
        echo "error: unsupported Linux architecture '$ARCH' (use 'cargo install kento-cli' or 'npx @tamesystems/kento')" >&2
        exit 1
        ;;
    esac
    ;;
  *)
    echo "error: unsupported OS '$OS' (download Windows .zip from https://github.com/$REPO/releases)" >&2
    exit 1
    ;;
esac

if [ -n "${KENTO_VERSION:-}" ]; then
  VERSION="$KENTO_VERSION"
else
  VERSION="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
    | sed -n 's/.*"tag_name":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1 || true)"
  if [ -z "$VERSION" ]; then
    VERSION="v0.1.0"
  fi
fi

ARCHIVE="kento-${TARGET}.tar.gz"
BASE_URL="https://github.com/$REPO/releases/download/$VERSION"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

echo "Installing kento $VERSION ($TARGET)..."
curl -fsSL "$BASE_URL/$ARCHIVE" -o "$TMP_DIR/$ARCHIVE"
curl -fsSL "$BASE_URL/SHA256SUMS.txt" -o "$TMP_DIR/SHA256SUMS.txt"

EXPECTED="$(grep "  $ARCHIVE\$" "$TMP_DIR/SHA256SUMS.txt" | awk '{print $1}')"
if [ -z "$EXPECTED" ]; then
  echo "error: checksum for '$ARCHIVE' not found in SHA256SUMS.txt" >&2
  exit 1
fi

if command -v shasum >/dev/null 2>&1; then
  ACTUAL="$(shasum -a 256 "$TMP_DIR/$ARCHIVE" | awk '{print $1}')"
elif command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$TMP_DIR/$ARCHIVE" | awk '{print $1}')"
else
  echo "error: neither 'shasum' nor 'sha256sum' found for checksum verification" >&2
  exit 1
fi

if [ "$EXPECTED" != "$ACTUAL" ]; then
  echo "error: SHA-256 mismatch for $ARCHIVE" >&2
  echo "  expected: $EXPECTED" >&2
  echo "  actual:   $ACTUAL" >&2
  exit 1
fi

echo "Verified SHA-256 ($ACTUAL)"
tar -xzf "$TMP_DIR/$ARCHIVE" -C "$TMP_DIR"
mkdir -p "$INSTALL_DIR"
install -m 755 "$TMP_DIR/kento" "$INSTALL_DIR/kento"

echo "Installed $("$INSTALL_DIR/kento" --version) to $INSTALL_DIR/kento"
case ":${PATH}:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo ""
    echo "Add $INSTALL_DIR to your PATH:"
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac
