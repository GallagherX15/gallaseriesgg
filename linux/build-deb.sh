#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PKG_NAME="gallaseriesgg"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
STAGE="$ROOT_DIR/target/deb-pkg"

cd "$ROOT_DIR"
cargo build --release

rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/32x32/apps"

install -m 755 "$ROOT_DIR/target/release/gallaseriesgg" "$STAGE/usr/bin/gallaseriesgg"
cp "$SCRIPT_DIR/gallaseriesgg.desktop" "$STAGE/usr/share/applications/gallaseriesgg.desktop"
if [ -f "$ROOT_DIR/assets/icon.ico" ]; then
  cp "$ROOT_DIR/assets/icon.ico" "$STAGE/usr/share/icons/hicolor/32x32/apps/gallaseriesgg.ico"
fi

cat > "$STAGE/DEBIAN/control" <<EOF
Package: $PKG_NAME
Version: $VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Depends: libasound2 | libasound2t64, libgtk-3-0 | libgtk-3-0t64, libayatana-appindicator3-1, libxdo3, pulseaudio-utils
Maintainer: GallaSeries
Description: Mezclador de audio por app, ecualizador de 10 bandas y supresor RNNoise (alternativa ligera a SteelSeries GG Sonar).
EOF

mkdir -p "$ROOT_DIR/dist"
OUT_DEB="$ROOT_DIR/dist/${PKG_NAME}_${VERSION}_${ARCH}.deb"
dpkg-deb --build "$STAGE" "$OUT_DEB"
echo "Paquete generado: $OUT_DEB"
