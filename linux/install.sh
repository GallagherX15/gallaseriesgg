#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

echo "=== GallaSeries GG - Instalador para Linux ==="

# 1. Instalar dependencias del sistema según distro
if command -v apt-get >/dev/null 2>&1; then
  echo "[1/4] Detectado Debian/Ubuntu/Mint/Pop!_OS. Verificando dependencias..."
  sudo apt-get update
  sudo apt-get install -y \
    build-essential pkg-config \
    libasound2-dev libgtk-3-dev libayatana-appindicator3-dev \
    libxdo-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libxkbcommon-dev libgl1-mesa-dev pulseaudio-utils
elif command -v dnf >/dev/null 2>&1; then
  echo "[1/4] Detectado Fedora/RHEL. Verificando dependencias..."
  sudo dnf install -y \
    gcc pkgconf-pkg-config \
    alsa-lib-devel gtk3-devel libayatana-appindicator-gtk3-devel \
    xdotool-devel libxcb-devel libxkbcommon-devel mesa-libGL-devel pulseaudio-utils
elif command -v pacman >/dev/null 2>&1; then
  echo "[1/4] Detectado Arch/Manjaro/CachyOS. Verificando dependencias..."
  sudo pacman -S --needed --noconfirm \
    base-devel pkgconf alsa-lib gtk3 libayatana-appindicator \
    xdotool libxcb libxkbcommon mesa libpulse
else
  echo "Aviso: Gestor de paquetes no reconocido; asegúrate de tener ALSA, GTK3, AppIndicator3, libxdo, XCB/GL y pactl."
fi

# 2. Verificar Rust / Cargo
if ! command -v cargo >/dev/null 2>&1; then
  echo "[2/4] Instalando Rust (rustup)..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
  # shellcheck source=/dev/null
  source "$HOME/.cargo/env"
fi

# 3. Compilar en modo release
echo "[3/4] Compilando GallaSeries GG (release)..."
cd "$ROOT_DIR"
cargo build --release

# 4. Instalar binario, ícono y entrada de menú
echo "[4/4] Instalando en ~/.local ..."
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/32x32/apps"
install -m 755 "$ROOT_DIR/target/release/gallaseriesgg" "$HOME/.local/bin/gallaseriesgg"

if [ -f "$ROOT_DIR/assets/icon.ico" ]; then
  cp "$ROOT_DIR/assets/icon.ico" "$HOME/.local/share/icons/hicolor/32x32/apps/gallaseriesgg.ico"
fi

sed "s|^Exec=.*|Exec=$HOME/.local/bin/gallaseriesgg|" "$SCRIPT_DIR/gallaseriesgg.desktop" \
  > "$HOME/.local/share/applications/gallaseriesgg.desktop"
chmod +x "$HOME/.local/share/applications/gallaseriesgg.desktop"

echo ""
echo "Listo. Ejecuta: gallaseriesgg (o ábrelo desde tu menú de aplicaciones)."
echo "Para iniciar con el sistema, activa la casilla 'Iniciar con el sistema' dentro de la app."
