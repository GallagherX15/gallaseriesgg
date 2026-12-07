# Contribuir a GallaSeries GG

¡Gracias por tu interés en mejorar **GallaSeries GG**! Todas las contribuciones — desde reportes de bugs y nuevos presets EQ hasta mejoras en WASAPI, PipeWire o la interfaz — son bienvenidas.

## Flujo recomendado

1. Haz un **fork** del repositorio y crea una rama descriptiva:
   ```bash
   git checkout -b feat/mi-mejora
   ```
2. Mantén el enfoque del proyecto:
   - **Bajo consumo de RAM/CPU** y cero telemetría.
   - **Cero asignaciones en heap** dentro de los callbacks de audio en tiempo real (`src/audio/engine.rs`, `src/dsp/`).
   - **Sin `.unwrap()` ni `.expect()`** en rutas de producción.
   - Todo bloque `unsafe` (Win32 COM / FFI) debe documentar sus invariantes con un comentario `// SAFETY:`.
3. Antes de abrir el Pull Request, ejecuta las verificaciones locales:
   ```bash
   cargo clippy --all-targets -- -D warnings
   cargo test
   cargo build --release
   ```
4. Abre un **Pull Request** describiendo claramente el cambio y en qué sistema lo probaste (Windows 10/11 o distro Linux + PipeWire/PulseAudio).

## Reportar errores

Al abrir un Issue, incluye por favor:
- Sistema operativo y entorno (ej. Windows 11 24H2, Arch Linux + Hyprland + PipeWire).
- Versión de GallaSeries GG.
- Pasos exactos para reproducir el problema y capturas si es visual.
