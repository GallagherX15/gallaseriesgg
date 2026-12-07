use egui::{Color32, RichText, Stroke, Ui};

use crate::audio::devices::DeviceList;
use crate::audio::engine::AudioTelemetry;
use crate::config::{AppConfig, ChannelId};
use crate::ui::{
    draw_db_meter_bar, ACCENT_GREEN, ACCENT_ORANGE, ACCENT_RED, BG_CARD, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub struct MicUiAction {
    pub config_changed: bool,
    pub rebuild_mic_audio: bool,
    pub mic_channel_changed: bool,
}

pub fn render_mic_tab(
    ui: &mut Ui,
    cfg: &mut AppConfig,
    devices: &DeviceList,
    telemetry: &AudioTelemetry,
) -> MicUiAction {
    let mut action = MicUiAction {
        config_changed: false,
        rebuild_mic_audio: false,
        mic_channel_changed: false,
    };

    // 1. Dispositivos de entrada y salida + estado
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Cadena de Micrófono en Tiempo Real (48 kHz)")
                        .strong()
                        .size(14.0)
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mic_muted = cfg.channel(ChannelId::Mic).muted;
                    let mute_btn = egui::Button::new(
                        RichText::new(if mic_muted {
                            "MICRÓFONO SILENCIADO (Ctrl+Shift+M)"
                        } else {
                            "Silenciar Micrófono (Ctrl+Shift+M)"
                        })
                        .color(if mic_muted { Color32::WHITE } else { TEXT_PRIMARY }),
                    )
                    .fill(if mic_muted {
                        Color32::from_rgb(185, 28, 28)
                    } else {
                        Color32::from_rgb(36, 43, 58)
                    });
                    if ui.add(mute_btn).clicked() {
                        let m = cfg.channel_mut(ChannelId::Mic);
                        m.muted = !m.muted;
                        action.config_changed = true;
                        action.mic_channel_changed = true;
                    }
                });
            });

            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Micrófono de entrada:").color(TEXT_MUTED));
                let in_label = cfg
                    .mic
                    .input_device
                    .as_deref()
                    .map(|n| devices.display_label(true, n))
                    .unwrap_or("Predeterminado del sistema");
                egui::ComboBox::from_id_salt("mic_in_dev")
                    .selected_text(in_label)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                cfg.mic.input_device.is_none(),
                                "Predeterminado del sistema",
                            )
                            .clicked()
                        {
                            cfg.mic.input_device = None;
                            action.config_changed = true;
                            action.rebuild_mic_audio = true;
                        }
                        for d in &devices.inputs {
                            let tag = if d.is_default { " [Predet.]" } else { "" };
                            if ui
                                .selectable_label(
                                    cfg.mic.input_device.as_deref() == Some(&d.name),
                                    format!("{}{tag}", d.label),
                                )
                                .clicked()
                            {
                                cfg.mic.input_device = Some(d.name.clone());
                                action.config_changed = true;
                                action.rebuild_mic_audio = true;
                            }
                        }
                    });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("Salida limpia / Cable Virtual:").color(TEXT_MUTED),
                );
                let out_label = cfg
                    .mic
                    .output_device
                    .as_deref()
                    .map(|n| devices.display_label(false, n))
                    .unwrap_or("Predeterminada (solo si Sidetone activo)");
                egui::ComboBox::from_id_salt("mic_out_dev")
                    .selected_text(out_label)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                cfg.mic.output_device.is_none(),
                                "Predeterminada (solo si Sidetone activo)",
                            )
                            .clicked()
                        {
                            cfg.mic.output_device = None;
                            action.config_changed = true;
                            action.rebuild_mic_audio = true;
                        }
                        for d in &devices.outputs {
                            let tag = if d.is_virtual_cable {
                                " [Cable Virtual]"
                            } else if d.is_default {
                                " [Predet.]"
                            } else {
                                ""
                            };
                            if ui
                                .selectable_label(
                                    cfg.mic.output_device.as_deref() == Some(&d.name),
                                    format!("{}{tag}", d.label),
                                )
                                .clicked()
                            {
                                cfg.mic.output_device = Some(d.name.clone());
                                action.config_changed = true;
                                action.rebuild_mic_audio = true;
                            }
                        }
                    });
            });

            ui.add_space(6.0);
            let status_color = if telemetry.mic_stream_active {
                ACCENT_GREEN
            } else {
                ACCENT_RED
            };
            let out_tag = if telemetry.mic_output_active {
                "  |  Salida limpia: ACTIVA"
            } else {
                ""
            };
            ui.label(
                RichText::new(format!("Estado motor: {}{out_tag}", telemetry.mic_status))
                    .size(11.5)
                    .color(status_color),
            );
        });

    ui.add_space(8.0);

    // 2. Medidores VU en tiempo real (Crudo vs Procesado + VAD + Noise Gate)
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Medidores en vivo (VU Meter)").strong().color(TEXT_PRIMARY));
            ui.add_space(6.0);

            let bar_w = (ui.available_width() - 210.0).max(160.0);

            ui.horizontal(|ui| {
                ui.set_min_width(120.0);
                ui.label(RichText::new("Entrada cruda:").color(TEXT_MUTED));
                draw_db_meter_bar(
                    ui,
                    telemetry.mic_raw_db,
                    bar_w,
                    16.0,
                    Color32::from_rgb(56, 189, 248),
                );
                ui.label(
                    RichText::new(format!("{:.1} dBFS", telemetry.mic_raw_db))
                        .monospace()
                        .color(TEXT_PRIMARY),
                );
            });

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.set_min_width(120.0);
                ui.label(RichText::new("Salida limpia:").color(TEXT_MUTED));
                draw_db_meter_bar(ui, telemetry.mic_proc_db, bar_w, 16.0, ACCENT_GREEN);
                ui.label(
                    RichText::new(format!("{:.1} dBFS", telemetry.mic_proc_db))
                        .monospace()
                        .color(TEXT_PRIMARY),
                );
            });

            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Detección de voz (RNNoise VAD):").color(TEXT_MUTED));
                ui.add(
                    egui::ProgressBar::new(telemetry.mic_vad.clamp(0.0, 1.0))
                        .desired_width(170.0)
                        .fill(ACCENT_ORANGE)
                        .text(format!("{:.0}%", telemetry.mic_vad * 100.0)),
                );
                ui.add_space(16.0);
                let gate_lbl = if !cfg.mic.gate_enabled {
                    RichText::new("Noise Gate: DESACTIVADO").color(TEXT_MUTED)
                } else if telemetry.mic_gate_open {
                    RichText::new("Noise Gate: ABIERTA (voz pasando)").strong().color(ACCENT_GREEN)
                } else {
                    RichText::new("Noise Gate: CERRADA (silencio)").color(TEXT_MUTED)
                };
                ui.label(gate_lbl);
            });
        });

    ui.add_space(8.0);

    // 3. Controles DSP (RNNoise, Noise Gate, Ganancia, Limitador, Sidetone)
    ui.columns(2, |cols| {
        // Columna izquierda: RNNoise + Ganancia + Sidetone
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(8.0)
            .inner_margin(12.0)
            .show(&mut cols[0], |ui| {
                ui.label(
                    RichText::new("Supresión Neuronal y Monitoreo")
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(6.0);

                if ui
                    .checkbox(
                        &mut cfg.mic.rnnoise_enabled,
                        "Supresión de ruido RNNoise (nnnoiseless @ 48 kHz)",
                    )
                    .changed()
                {
                    action.config_changed = true;
                }
                ui.label(
                    RichText::new("Elimina ventiladores, teclado mecánico y ruido de fondo usando red neuronal en CPU (<2% CPU).")
                        .size(11.5)
                        .color(TEXT_MUTED),
                );

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Ganancia de entrada (dB):");
                    if ui
                        .add(
                            egui::Slider::new(&mut cfg.mic.input_gain_db, -12.0..=24.0)
                                .suffix(" dB")
                                .step_by(0.5),
                        )
                        .changed()
                    {
                        action.config_changed = true;
                    }
                });

                ui.add_space(4.0);
                if ui
                    .checkbox(
                        &mut cfg.mic.limiter_enabled,
                        "Limitador suave anticlipping (-0.5 dBFS)",
                    )
                    .changed()
                {
                    action.config_changed = true;
                }

                if ui
                    .checkbox(
                        &mut cfg.mic.apply_eq_to_mic,
                        "Aplicar Ecualizador de 10 bandas al micrófono",
                    )
                    .changed()
                {
                    action.config_changed = true;
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                let sidetone_btn = egui::Button::new(
                    RichText::new(if cfg.mic.sidetone_enabled {
                        "🎧 Sidetone / Monitor ACTIVO (escuchándote)"
                    } else {
                        "🎧 Activar Sidetone / Monitor de prueba"
                    })
                    .color(if cfg.mic.sidetone_enabled {
                        Color32::WHITE
                    } else {
                        TEXT_PRIMARY
                    }),
                )
                .fill(if cfg.mic.sidetone_enabled {
                    Color32::from_rgb(16, 125, 88)
                } else {
                    Color32::from_rgb(36, 43, 58)
                });
                if ui.add(sidetone_btn).clicked() {
                    cfg.mic.sidetone_enabled = !cfg.mic.sidetone_enabled;
                    action.config_changed = true;
                    action.rebuild_mic_audio = true;
                }
                ui.label(
                    RichText::new("Para enviar este micrófono limpio a Discord/OBS sin auriculares, instala VB-Cable y selecciona 'CABLE Input' en Salida limpia.")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            });

        // Columna derecha: Noise Gate
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(8.0)
            .inner_margin(12.0)
            .show(&mut cols[1], |ui| {
                ui.label(
                    RichText::new("Puerta de Ruido (Noise Gate)")
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(6.0);

                if ui
                    .checkbox(&mut cfg.mic.gate_enabled, "Activar Noise Gate")
                    .changed()
                {
                    action.config_changed = true;
                }

                ui.add_space(8.0);
                ui.add_enabled_ui(cfg.mic.gate_enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Umbral (Threshold):");
                        if ui
                            .add(
                                egui::Slider::new(&mut cfg.mic.gate_threshold_db, -80.0..=-10.0)
                                    .suffix(" dB")
                                    .step_by(0.5),
                            )
                            .changed()
                        {
                            action.config_changed = true;
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Ataque (Attack):      ");
                        if ui
                            .add(
                                egui::Slider::new(&mut cfg.mic.gate_attack_ms, 0.5..=50.0)
                                    .suffix(" ms")
                                    .step_by(0.5),
                            )
                            .changed()
                        {
                            action.config_changed = true;
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Liberación (Release):");
                        if ui
                            .add(
                                egui::Slider::new(&mut cfg.mic.gate_release_ms, 20.0..=500.0)
                                    .suffix(" ms")
                                    .step_by(5.0),
                            )
                            .changed()
                        {
                            action.config_changed = true;
                        }
                    });
                });

                ui.add_space(10.0);
                ui.label(
                    RichText::new("Consejo: habla normal y ajusta el umbral justo por encima del ruido de fondo para cortar respiración o clics cuando no hablas.")
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            });
    });

    action
}
