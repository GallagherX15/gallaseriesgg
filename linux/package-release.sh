#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PKG_NAME="gallaseriesgg"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
ARCH="$(uname -m)"

cd "$ROOT_DIR"
echo "=== Empaquetando release ${PKG_NAME} v${VERSION} (${ARCH}) ==="

cargo test
cargo build --release

STAGE="$ROOT_DIR/target/release-tar/${PKG_NAME}-${VERSION}-linux-${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE"

install -m 755 "$ROOT_DIR/target/release/gallaseriesgg" "$STAGE/gallaseriesgg"
cp "$SCRIPT_DIR/gallaseriesgg.desktop" "$STAGE/gallaseriesgg.desktop"
cp "$ROOT_DIR/README.md" "$STAGE/README.md"
cp "$SCRIPT_DIR/README.md" "$STAGE/README-LINUX.md"
if [ -f "$ROOT_DIR/assets/icon.ico" ]; then
  cp "$ROOT_DIR/assets/icon.ico" "$STAGE/icon.ico"
fi

cat > "$STAGE/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/32x32/apps"
install -m 755 "$HERE/gallaseriesgg" "$HOME/.local/bin/gallaseriesgg"
if [ -f "$HERE/icon.ico" ]; then
  cp "$HERE/icon.ico" "$HOME/.local/share/icons/hicolor/32x32/apps/gallaseriesgg.ico"
fi
sed "s|^Exec=.*|Exec=$HOME/.local/bin/gallaseriesgg|" "$HERE/gallaseriesgg.desktop" \
  > "$HOME/.local/share/applications/gallaseriesgg.desktop"
chmod +x "$HOME/.local/share/applications/gallaseriesgg.desktop"
echo "Instalado en $HOME/.local/bin/gallaseriesgg"
EOF
chmod +x "$STAGE/install.sh"

mkdir -p "$ROOT_DIR/dist"
OUT_TAR="$ROOT_DIR/dist/${PKG_NAME}-${VERSION}-linux-${ARCH}.tar.gz"
tar -C "$ROOT_DIR/target/release-tar" -czf "$OUT_TAR" "${PKG_NAME}-${VERSION}-linux-${ARCH}"
echo "Tarball generado: $OUT_TAR"

if command -v dpkg-deb >/dev/null 2>&1; then
  "$SCRIPT_DIR/build-deb.sh"
fi

(
  cd "$ROOT_DIR/dist"
  sha256sum *.tar.gz *.deb *.exe 2>/dev/null > SHA256SUMS.txt || true
)
echo "Checksums actualizados en dist/SHA256SUMS.txt"
