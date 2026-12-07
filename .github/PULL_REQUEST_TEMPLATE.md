## Resumen del cambio
Explica brevemente qué añade o corrige este PR.

## Checklist
- [ ] `cargo clippy --all-targets -- -D warnings` pasa sin errores
- [ ] `cargo test` pasa al 100%
- [ ] Sin `.unwrap()`/`.expect()` en rutas de producción ni asignaciones heap en el hilo RT de audio
- [ ] Probado en: (indica Windows y/o Linux)
