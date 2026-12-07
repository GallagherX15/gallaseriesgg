# gallaseriesgg

Reemplazo nativo, minimalista y de bajo consumo en **Rust** para las funciones de **SteelSeries GG Sonar** en Windows 10/11.

- **Objetivo de memoria:** ~15–30 MB de RAM en reposo (frente a ~1.4 GB de SteelSeries GG).
- **Sin relleno:** interfaz directa en tiempo real, sin Electron, sin WebView2, sin telemetría ni pestañas innecesarias.

---

## 1. Alcance funcional (solo lo esencial de Sonar)

1. **Mezclador por canales y aplicaciones**
   - Canales: `Master`, `Game`, `Chat`, `Media`, `Aux` y `Micrófono`.
   - Volumen independiente, botón de silencio (`Mute`) y balance rápido **Game / Chat (ChatMix)** mediante un deslizador horizontal.
   - Lista de aplicaciones con audio activo para asignarlas a cada canal y guardar la asignación por nombre de ejecutable (ej. `discord.exe` -> `Chat`, `brave.exe` -> `Media`).
2. **Ecualizador con predefinidos**
   - Ecualizador paramétrico de 10 bandas (`Peak`, `LowShelf`, `HighShelf`) + ganancia de preamplificación (`Preamp dB`).
   - Curva de respuesta visual interactiva y activación/desactivación instantánea (`Bypass`).
   - Predefinidos integrados y editables en JSON: `Plano`, `FPS / Pasos`, `Música / Bass`, `Voz clara`, `Películas` y perfiles propios.
3. **Procesamiento de micrófono en tiempo real**
   - Supresión de ruido neuronal en CPU con **RNNoise** (crate `nnnoiseless`, 48 kHz nativo).
   - **Noise Gate** (umbral en dB, tiempo de ataque y liberación).
   - Ganancia de entrada, limitador suave para evitar saturación y medidor de nivel (`VU meter`) con botón de prueba (`Sidetone / Monitor`).
4. **Bandeja del sistema (System Tray)**
   - Minimizar a la bandeja sin cerrar el motor de audio.
   - Cambio rápido de perfil EQ y mute de micrófono desde el menú contextual o atajo de teclado.

---

## 2. Arquitectura y opciones técnicas en Windows

En Windows, una aplicación en modo usuario no puede crear dispositivos de audio virtuales en el kernel sin un driver firmado. Hay **3 estrategias posibles** para implementar `gallaseriesgg`:

### Opción A — Híbrida pragmática (recomendada para máxima estabilidad y 0 ms de latencia en salida)
- **Volumen y ruteo por app:** Rust controla directamente las sesiones de audio de Windows con WASAPI (`IAudioSessionManager2` / `ISimpleAudioVolume`).
- **Ecualizador de salida:** `gallaseriesgg` genera y recarga automáticamente la configuración de **Equalizer APO** (que procesa en el motor nativo de Windows sin latencia ni consumo extra de CPU) **o** procesa en su propio pipeline si se usa loopback.
- **Micrófono con RNNoise:** `gallaseriesgg` captura el micrófono físico con `cpal` / WASAPI, aplica `nnnoiseless` + Noise Gate + EQ en Rust y escribe el audio limpio hacia un dispositivo virtual (ej. **VB-Cable** o driver virtual propio).

### Opción B — Motor 100% en Rust (Windows 11 Process Loopback)
- Captura por proceso mediante `ActivateAudioInterfaceAsync` con `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS` (API nativa de Windows 10 2004+ / Windows 11).
- Cada canal (`Game`, `Chat`, `Media`, `Aux`) procesa su propia cadena de filtros `biquad` en Rust y se mezcla en el dispositivo de salida seleccionado, silenciando la sesión original.
- *Ventaja:* no depende de Equalizer APO para la salida ni requiere driver virtual para separar canales.
- *Desventaja:* mayor complejidad de sincronización de reloj/buffers y ~5–15 ms de latencia adicional.

### Opción C — Driver virtual propio (avanzado)
- Driver WDM/KS (`SysVAD`) en C++ para exponer dispositivos `Galla Sonar - Game`, `Galla Sonar - Chat`, `Galla Sonar - Mic`.
- *Desventaja:* requiere firma de driver (EV Code Signing / modo test signing en Windows) y mantenimiento separado en kernel.

---

## 3. Stack y crates recomendados (Rust)

| Capa | Crate / Herramienta | Propósito |
| :--- | :--- | :--- |
| **UI nativa** | `eframe` + `egui` | Interfaz GPU ligera (~15–25 MB RAM), sin navegador embebido |
| **Audio I/O** | `cpal` o `windows` (WASAPI directo) | Captura y reproducción de baja latencia a 48 kHz |
| **Sesiones Windows** | `windows` (`Win32::Media::Audio`) | Control de volumen/mute por proceso (`IAudioSessionManager2`) y enumeración de dispositivos |
| **Supresión de ruido** | `nnnoiseless` | Implementación pura en Rust de RNNoise (sin dependencias C externas) |
| **Ecualizador DSP** | `biquad` | Filtros IIR paramétricos (2.º orden) en punto flotante `f32` |
| **Ring Buffer Lock-Free** | `ringbuf` | Comunicación sin bloqueos entre el hilo de audio en tiempo real y la UI |
| **Persistencia** | `serde` + `serde_json` + `directories` | Guardar perfiles de EQ, asignación de apps y ajustes en `%APPDATA%\gallaseriesgg` |
| **System Tray** | `tray-icon` + `global-hotkey` | Ícono en bandeja de Windows y atajos globales (ej. Mute Mic) |

---

## 4. Estructura propuesta del proyecto

```text
gallaseriesgg/
├── Cargo.toml
├── README.md
├── assets/
│   └── icon.ico
└── src/
    ├── main.rs                 # Punto de entrada, inicialización de tray, motor y ventana egui
    ├── config/
    │   ├── mod.rs              # Carga/guardado de config.json
    │   └── presets.rs          # Predefinidos de EQ (Plano, FPS, Música, Voz, Películas)
    ├── audio/
    │   ├── mod.rs
    │   ├── devices.rs          # Enumeración de dispositivos de entrada/salida (WASAPI)
    │   ├── sessions.rs         # Detección y control de volumen por app (IAudioSessionManager2)
    │   └── engine.rs           # Hilo en tiempo real para micrófono / procesamiento
    ├── dsp/
    │   ├── mod.rs
    │   ├── eq.rs               # Cadena de filtros biquad de 10 bandas + curva de frecuencia
    │   ├── denoise.rs          # Envoltorio sobre nnnoiseless (frames de 480 muestras @ 48 kHz)
    │   └── gate.rs             # Noise Gate + medidor RMS / Peak para VU meter
    └── ui/
        ├── mod.rs
        ├── app.rs              # Ventana principal, tema oscuro minimalista y navegación
        ├── mixer_view.rs       # Faders Master/Game/Chat/Media/Aux/Mic + ChatMix + lista de apps
        ├── eq_view.rs          # Gráfica de curva EQ, sliders de bandas y selector de predefinidos
        └── mic_view.rs         # Controles de RNNoise, Noise Gate, ganancia y medidor de entrada
```

---

## 5. Requisitos de compilación (para cuando decidas construirlo)

Actualmente el equipo no tiene instalados `rustc`/`cargo` ni las herramientas de C++. Cuando quieras compilarlo:

1. Instalar **Visual Studio Build Tools** con el workload *"Desktop development with C++"* (Windows SDK + `link.exe`).
2. Instalar **Rust** vía `rustup` (toolchain `stable-x86_64-pc-windows-msvc`).
3. Perfil de compilación recomendado en `Cargo.toml` para binario pequeño y rápido:

```toml
[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = true
panic = "abort"
```

4. Compilar:
```powershell
cargo build --release
```
El ejecutable final quedará en `target\release\gallaseriesgg.exe` (~6–12 MB). Una vez generado el `.exe`, puedes limpiar `target\` o desinstalar el toolchain si necesitas recuperar los ~4–6 GB de espacio de compilación.
