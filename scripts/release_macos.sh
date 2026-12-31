#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${TINYHAND_VERSION:-0.1.0}"
ARCH="$(uname -m)"
ARCHIVE_NAME="TinyHand-v${VERSION}-macos-${ARCH}.zip"
DIST_DIR="$ROOT_DIR/dist"

"$ROOT_DIR/scripts/bundle_macos.sh"

echo "==> Packaging GitHub Release archive: $DIST_DIR/$ARCHIVE_NAME"
rm -f "$DIST_DIR/$ARCHIVE_NAME" "$DIST_DIR/${ARCHIVE_NAME}.sha256"
ditto -c -k --sequesterRsrc --keepParent "$DIST_DIR/TinyHand.app" "$DIST_DIR/$ARCHIVE_NAME"

(
    cd "$DIST_DIR"
    shasum -a 256 "$ARCHIVE_NAME" > "${ARCHIVE_NAME}.sha256"
)

echo "==> Release artifacts ready:"
ls -lh "$DIST_DIR/$ARCHIVE_NAME" "$DIST_DIR/${ARCHIVE_NAME}.sha256"
cat "$DIST_DIR/${ARCHIVE_NAME}.sha256"
