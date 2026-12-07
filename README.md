<p align="center">
  <img src="assets/social-preview.png" alt="GallaSeries GG Banner" width="100%" />
</p>

<h1 align="center">GallaSeries GG</h1>

<p align="center">
  <a href="https://github.com/GallagherX15/gallaseriesgg/releases/latest"><img src="https://img.shields.io/github/v/release/GallagherX15/gallaseriesgg?style=flat-square&color=ff6b3d" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-34d399.svg?style=flat-square" alt="License: MIT" /></a>
  <a href="https://github.com/GallagherX15/gallaseriesgg/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/GallagherX15/gallaseriesgg/ci.yml?label=CI&style=flat-square" alt="CI" /></a>
  <a href="#descarga-e-instalaci%C3%B3n"><img src="https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-38bdf8.svg?style=flat-square" alt="Platform" /></a>
</p>

Alternativa **nativa, abierta y ultraligera en Rust** a **SteelSeries GG Sonar** para **Windows 10/11** y **Linux (PipeWire / PulseAudio)**.

- **~15–25 MB de RAM** en reposo (frente a ~1.4 GB de suites Electron/WebView).
- **Cero telemetría, cero cuentas obligatorias, cero bloatware.**
- **Motor DSP en tiempo real** (*zero-alloc* en hilo de audio) + interfaz GPU nativa (`egui` / `eframe`) con animaciones adaptativas a **60 FPS**.

---

## Capturas de pantalla

### Mezclador + ChatMix + Drag & Drop (`Obsidian Studio`)
![Mezclador GallaSeries GG](assets/screenshots/mixer.png)

### Ecualizador Paramétrico 10 Bandas X/Y + Q (`Sonar Cyber`)
![Ecualizador 10 Bandas GallaSeries GG](assets/screenshots/equalizer.png)

### Estudio de Micrófono + IA RNNoise + Compresor (`Nordic Console`)
![Estudio de Micrófono GallaSeries GG](assets/screenshots/mic-studio.png)

---

## Características principales

### Mezclador y ruteo por aplicación
- **6 canales independientes:** `Master`, `Game`, `Chat`, `Media`, `Aux` y `Micrófono`.
- **Drag & Drop nativo:** arrastra cualquier aplicación directamente hacia `Game`, `Chat`, `Media` o `Aux` (o hacia la bandeja inferior para desasignar).
- **Vista Completa y Vista Compacta:** alterna en 1 clic entre vista de estudio con nombres/lista y vista compacta con íconos arrastrables y *tooltips* detallados.
- **ChatMix en tiempo real:** balance rápido `Game ↔ Chat` con deslizador dual y atajos globales.
- **Faders táctiles + Vúmetros LED segmentados** con suavizado balístico e indicador *peak-hold*.
- **3 temas intercambiables en vivo:** `Obsidian Studio`, `Sonar Cyber` y `Nordic Console`.

### Ecualizador paramétrico de 10 bandas por canal
- **EQ independiente** para `Game`, `Chat`, `Media`, `Aux` y `Micrófono` (en Linux mediante `pipewire-filter-chain` en vivo; en Windows para micrófono, cable virtual o exportación directa a Equalizer APO).
- **Gráfica interactiva completa:** arrastra nodos en **X (Hz)** e **Y (dB)**, usa la **rueda del ratón para factor Q** y **doble clic** para resetear a `0 dB`.
- **Comparar A / B** instantáneo y **Importar / Exportar perfiles JSON** compartibles + formato **Equalizer APO**.
- **Predefinidos competitivos integrados:** `Valorant / CS2`, `Warzone / Apex`, `Escape from Tarkov`, `FPS / Pasos`, `MOBA`, `Música / Bass`, `Voz Broadcast`, `Estudio / Podcast`, `Películas` y perfiles propios.

### Estudio de Micrófono + IA (48 kHz)
- **Cadena DSP interactiva (clicable):** `MIC → Filtro 80 Hz → RNNoise IA → Noise Gate → Compresor Vocal → EQ 10B → Limitador`.
- **Supresión de ruido neuronal (RNNoise)** en CPU mediante `nnnoiseless` (puro en Rust).
- **Filtro pasa-altos 80 Hz** (corta golpes de escritorio y explosivos graves).
- **Noise Gate con umbral visual arrastrable** directamente sobre el vúmetro de entrada.
- **Compresor Vocal Broadcast** con telemetría de reducción de ganancia (`GR dB`) y limitador suave anticlipping (`-0.5 dBFS`).
- **Sidetone / Monitor** de prueba y soporte de salida a cable virtual (ej. VB-Cable para Discord/OBS).

### Bandeja del sistema y atajos globales
- Minimizar a la bandeja sin interrumpir el audio ni el procesamiento DSP.
- **Atajos globales configurables en vivo** para `Mute Mic`, `ChatMix Game`, `ChatMix Chat` y `Cambiar perfil EQ`.

---

## Descarga e instalación

Descarga el binario precompilado más reciente en [**Releases**](https://github.com/GallagherX15/gallaseriesgg/releases/latest):

- **Windows:** ejecuta `GallaSeriesGG-Setup-*.exe` (instalador) o descomprime `gallaseriesgg-*-windows-x86_64.zip` (portable).
- **Linux (Debian / Ubuntu):** `sudo apt install ./gallaseriesgg_*_amd64.deb`
- **Linux (Arch / Fedora / genérico):** descomprime `gallaseriesgg-*-linux-x86_64.tar.gz` y ejecuta `./install.sh`, o compila desde el código fuente con `./linux/install.sh`.

---

## Compilar desde el código fuente

### Requisitos
- **Rust** (`stable` vía [rustup](https://rustup.rs/))
- **Windows:** Visual Studio Build Tools (*Desktop development with C++*)
- **Linux:** ALSA, GTK3, Ayatana AppIndicator3, `libxdo`, XCB/OpenGL y `pactl`/`pipewire` (ver [linux/install.sh](linux/install.sh))

### Comandos
```bash
# Verificar formato, clippy estricto y pruebas
cargo clippy --all-targets -- -D warnings
cargo test

# Compilar binario optimizado (LTO + strip)
cargo build --release
```

---

## Contribuir y Seguridad

- ¿Encontraste un bug o tienes una idea? Abre un [Issue](https://github.com/GallagherX15/gallaseriesgg/issues) o revisa [CONTRIBUTING.md](CONTRIBUTING.md).
- Para reportar vulnerabilidades de seguridad, consulta [SECURITY.md](SECURITY.md).

## Licencia

Distribuido bajo licencia **MIT**. Consulta [LICENSE](LICENSE) para más información.
