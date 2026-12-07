# GallaSeries GG para Linux

Versión nativa para **Linux (PulseAudio / PipeWire + ALSA)** con las mismas funciones que en Windows:
- Mezclador por aplicación (`Master`, `Game`, `Chat`, `Media`, `Aux`, `Micrófono`) y **ChatMix** usando `pactl` (compatible con **PipeWire** `pipewire-pulse` y **PulseAudio**).
- Ecualizador paramétrico de 10 bandas con predefinidos.
- Micrófono con supresión neuronal **RNNoise** (`nnnoiseless`) y **Noise Gate**.
- Ícono en bandeja del sistema (clic izquierdo abre directo, clic derecho menú) e inicio automático XDG (`~/.config/autostart/gallaseriesgg.desktop`).

## Instalación rápida en Linux

Copia la carpeta `gallaseriesgg` a tu equipo Linux y ejecuta:

```bash
chmod +x linux/install.sh linux/build-deb.sh
./linux/install.sh
```

Si usas **Ubuntu / Debian / Mint / Pop!_OS** y quieres generar un paquete `.deb` instalable:

```bash
./linux/build-deb.sh
sudo apt install ./dist/gallaseriesgg_0.1.0_amd64.deb
```
