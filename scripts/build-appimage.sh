#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ARCH="${ARCH:-$(uname -m)}"
VERSION="$(awk -F'"' '/VERSION_LINE/ { split($2, a, " "); print a[2]; exit }' "$ROOT_DIR/src/main.blood")"
OUT_DIR="${OUT_DIR:-$ROOT_DIR/dist}"
BUILD_DIR="$ROOT_DIR/dist/appimage"
BUILD_BIN="$BUILD_DIR/marklight"
APPDIR="$BUILD_DIR/Marklight.AppDir"
OUTPUT="$OUT_DIR/Marklight-${VERSION}-${ARCH}.AppImage"

cd "$ROOT_DIR"

echo "==> Building marklight (Blood release)"
mkdir -p "$BUILD_DIR"
blood build --release --opt 3 --lto thin -o "$BUILD_BIN"

echo "==> Assembling AppDir at $APPDIR"
rm -rf "$APPDIR"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
  "$APPDIR/usr/share/metainfo" \
  "$OUT_DIR"

install -m 755 "$BUILD_BIN" "$APPDIR/usr/bin/marklight"
install -m 644 "$ROOT_DIR/packaging/marklight.desktop" "$APPDIR/marklight.desktop"
install -m 644 "$ROOT_DIR/packaging/marklight.desktop" "$APPDIR/usr/share/applications/marklight.desktop"
install -m 644 "$ROOT_DIR/assets/icon-256.png" "$APPDIR/marklight.png"
install -m 644 "$ROOT_DIR/assets/icon-256.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/marklight.png"
install -m 644 "$ROOT_DIR/assets/icon.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/marklight.svg"
ln -sf marklight.png "$APPDIR/.DirIcon"
install -m 644 "$ROOT_DIR/packaging/io.marklight.Marklight.appdata.xml" \
  "$APPDIR/usr/share/metainfo/io.marklight.Marklight.appdata.xml"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/marklight" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

APPIMAGETOOL="${APPIMAGETOOL:-}"
if [ -z "$APPIMAGETOOL" ]; then
  if command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL="$(command -v appimagetool)"
  else
    CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/marklight-build"
    mkdir -p "$CACHE_DIR"
    APPIMAGETOOL="$CACHE_DIR/appimagetool-${ARCH}.AppImage"
    if [ ! -x "$APPIMAGETOOL" ]; then
      echo "==> Downloading appimagetool for $ARCH"
      curl -fsSL \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${ARCH}.AppImage" \
        -o "$APPIMAGETOOL"
      chmod +x "$APPIMAGETOOL"
    fi
  fi
fi

echo "==> Packaging $OUTPUT"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUTPUT"
chmod +x "$OUTPUT"
echo "==> Done: $OUTPUT ($(du -h "$OUTPUT" | cut -f1))"
