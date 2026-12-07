use egui::{Color32, RichText, Stroke, Ui, Vec2};

use crate::audio::devices::DeviceList;
use crate::audio::engine::AudioTelemetry;
use crate::config::{AppConfig, ChannelId};
use crate::ui::theme::UiTheme;
use crate::ui::widgets::{draw_db_meter_with_threshold, UiAnimState};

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
    anim: &UiAnimState,
    theme: UiTheme,
) -> MicUiAction {
    let mut action = MicUiAction {
        config_changed: false,
        rebuild_mic_audio: false,
        mic_channel_changed: false,
    };

    let mic_accent = theme.channel_color(ChannelId::Mic);

    // 1. Cadena DSP Interactiva en Tiempo Real (clic en cada etapa para activar/desactivar)
    theme.card_frame(10.0, None).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Cadena Vocal en Tiempo Real (Zero-Alloc 48 kHz)")
                    .strong()
                    .size(13.0)
                    .color(theme.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let status_col = if telemetry.mic_stream_active {
                    theme.accent_green
                } else {
                    theme.accent_red
                };
                let out_tag = if telemetry.mic_output_active {
                    " | Salida limpia ACTIVA"
                } else {
                    ""
                };
                crate::ui::widgets::draw_status_dot(ui, status_col, 3.5);
                ui.label(
                    RichText::new(format!("{}{out_tag}", telemetry.mic_status))
                        .size(11.0)
                        .color(status_col),
                );
            });
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;

            dsp_chain_pill(ui, "MIC", !cfg.channel(ChannelId::Mic).muted, mic_accent, theme, true);
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "80Hz HPF", cfg.mic.hpf_enabled, theme.channel_color(ChannelId::Game), theme, false).clicked() {
                cfg.mic.hpf_enabled = !cfg.mic.hpf_enabled;
                action.config_changed = true;
            }
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "RNNoise IA", cfg.mic.rnnoise_enabled, theme.accent_primary, theme, false).clicked() {
                cfg.mic.rnnoise_enabled = !cfg.mic.rnnoise_enabled;
                action.config_changed = true;
            }
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "Noise Gate", cfg.mic.gate_enabled, theme.accent_amber, theme, false).clicked() {
                cfg.mic.gate_enabled = !cfg.mic.gate_enabled;
                action.config_changed = true;
            }
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "Compresor", cfg.mic.compressor_enabled, theme.channel_color(ChannelId::Media), theme, false).clicked() {
                cfg.mic.compressor_enabled = !cfg.mic.compressor_enabled;
                action.config_changed = true;
            }
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "EQ 10B", cfg.mic.apply_eq_to_mic, theme.channel_color(ChannelId::Chat), theme, false).clicked() {
                cfg.mic.apply_eq_to_mic = !cfg.mic.apply_eq_to_mic;
                action.config_changed = true;
            }
            ui.label(RichText::new(">").strong().color(theme.text_muted));

            if dsp_chain_pill(ui, "Limitador", cfg.mic.limiter_enabled, theme.accent_green, theme, false).clicked() {
                cfg.mic.limiter_enabled = !cfg.mic.limiter_enabled;
                action.config_changed = true;
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Entrada:").size(11.5).color(theme.text_muted));
            let in_label = cfg
                .mic
                .input_device
                .as_deref()
                .map(|n| devices.display_label(true, n))
                .unwrap_or("Predeterminado del sistema");
            egui::ComboBox::from_id_salt("mic_in_dev")
                .selected_text(in_label)
                .width(235.0)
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

            ui.add_space(8.0);
            ui.label(RichText::new("Salida limpia / Cable Virtual:").size(11.5).color(theme.text_muted));
            let out_label = cfg
                .mic
                .output_device
                .as_deref()
                .map(|n| devices.display_label(false, n))
                .unwrap_or("Predeterminada (solo Sidetone)");
            egui::ComboBox::from_id_salt("mic_out_dev")
                .selected_text(out_label)
                .width(235.0)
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

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mic_muted = cfg.channel(ChannelId::Mic).muted;
                let mute_btn = egui::Button::new(
                    RichText::new(if mic_muted {
                        "MIC SILENCIADO"
                    } else {
                        "Silenciar Mic"
                    })
                    .strong()
                    .size(11.5)
                    .color(if mic_muted { Color32::WHITE } else { theme.text_primary }),
                )
                .fill(if mic_muted {
                    Color32::from_rgb(190, 32, 42)
                } else {
                    theme.bg_well
                })
                .rounding(6.0);
                if ui.add(mute_btn).clicked() {
                    let m = cfg.channel_mut(ChannelId::Mic);
                    m.muted = !m.muted;
                    action.config_changed = true;
                    action.mic_channel_changed = true;
                }
            });
        });
    });

    ui.add_space(8.0);

    // 2. Vúmetros en vivo con línea interactiva del umbral de Noise Gate + VAD + Compresor GR
    theme.card_frame(11.0, None).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Monitor de Entrada vs Salida Limpia")
                    .strong()
                    .size(13.0)
                    .color(theme.text_primary),
            );
            ui.label(
                RichText::new("Arrastra la línea naranja 'GATE' directamente sobre la barra")
                    .size(11.0)
                    .color(theme.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (gate_txt, gate_col) = if !cfg.mic.gate_enabled {
                    ("GATE: OFF", theme.text_muted)
                } else if telemetry.mic_gate_open {
                    ("GATE ABIERTA", theme.accent_green)
                } else {
                    ("GATE CERRADA", theme.text_muted)
                };
                ui.label(RichText::new(gate_txt).strong().size(11.5).color(gate_col));
                crate::ui::widgets::draw_status_dot(ui, gate_col, 3.5);
            });
        });

        ui.add_space(6.0);
        let bar_w = (ui.available_width() - 210.0).max(180.0);

        // Barra cruda con marcador visual del umbral de Noise Gate
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(105.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new("Entrada cruda:").size(11.5).color(theme.text_muted));
                },
            );
            let thresh_opt = if cfg.mic.gate_enabled {
                Some(&mut cfg.mic.gate_threshold_db)
            } else {
                None
            };
            if draw_db_meter_with_threshold(
                ui,
                anim.mic_raw_meter,
                Vec2::new(bar_w, 19.0),
                theme.channel_color(ChannelId::Game),
                thresh_opt,
                theme,
            ) {
                action.config_changed = true;
            }
            ui.label(
                RichText::new(format!("{:.1} dBFS", telemetry.mic_raw_db))
                    .monospace()
                    .size(11.5)
                    .color(theme.text_primary),
            );
        });

        ui.add_space(5.0);

        // Barra salida procesada limpia
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(105.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new("Salida limpia:").size(11.5).color(theme.text_muted));
                },
            );
            draw_db_meter_with_threshold(
                ui,
                anim.mic_proc_meter,
                Vec2::new(bar_w, 19.0),
                theme.accent_green,
                None,
                theme,
            );
            ui.label(
                RichText::new(format!("{:.1} dBFS", telemetry.mic_proc_db))
                    .monospace()
                    .size(11.5)
                    .color(theme.accent_green),
            );
        });

        ui.add_space(7.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Voz IA (VAD):").size(11.5).color(theme.text_muted));
            ui.add(
                egui::ProgressBar::new(anim.mic_vad_smooth.clamp(0.0, 1.0))
                    .desired_width(140.0)
                    .fill(theme.accent_primary)
                    .text(format!("{:.0}%", anim.mic_vad_smooth * 100.0)),
            );

            ui.add_space(14.0);
            ui.label(RichText::new("Compresión (GR):").size(11.5).color(theme.text_muted));
            let gr_norm = (-anim.mic_gr_smooth / 18.0).clamp(0.0, 1.0);
            ui.add(
                egui::ProgressBar::new(gr_norm)
                    .desired_width(140.0)
                    .fill(theme.channel_color(ChannelId::Media))
                    .text(format!("{:.1} dB", anim.mic_gr_smooth)),
            );
        });
    });

    ui.add_space(8.0);

    // 3. Tres tarjetas modulares de estudio: IA+HPF+Ganancia | Noise Gate | Compresor+Limitador
    ui.columns(3, |cols| {
        // Columna 1: Supresión IA + Filtro 80Hz + Ganancia + Sidetone
        theme.card_frame(11.0, None).show(&mut cols[0], |ui| {
            ui.label(
                RichText::new("IA + Corte 80 Hz + Ganancia")
                    .strong()
                    .size(12.5)
                    .color(theme.text_primary),
            );
            ui.add_space(6.0);

            if ui
                .checkbox(&mut cfg.mic.rnnoise_enabled, "Supresión RNNoise IA (48 kHz)")
                .changed()
            {
                action.config_changed = true;
            }
            if ui
                .checkbox(&mut cfg.mic.hpf_enabled, "Filtro 80 Hz (anti-pop / golpes mesa)")
                .changed()
            {
                action.config_changed = true;
            }
            if ui
                .checkbox(&mut cfg.mic.apply_eq_to_mic, "Aplicar EQ 10 bandas al Mic")
                .changed()
            {
                action.config_changed = true;
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Ganancia: {:+.1} dB", cfg.mic.input_gain_db))
                    .monospace()
                    .size(11.5)
                    .color(theme.accent_primary),
            );
            if ui
                .add(
                    egui::Slider::new(&mut cfg.mic.input_gain_db, -12.0..=24.0)
                        .show_value(false)
                        .step_by(0.5),
                )
                .changed()
            {
                action.config_changed = true;
            }

            ui.add_space(8.0);
            let sidetone_btn = egui::Button::new(
                RichText::new(if cfg.mic.sidetone_enabled {
                    "Sidetone / Monitor ACTIVO"
                } else {
                    "Activar Sidetone / Escucharme"
                })
                .strong()
                .size(11.5)
                .color(if cfg.mic.sidetone_enabled {
                    Color32::WHITE
                } else {
                    theme.text_primary
                }),
            )
            .fill(if cfg.mic.sidetone_enabled {
                Color32::from_rgb(16, 125, 88)
            } else {
                theme.bg_well
            })
            .rounding(6.0)
            .min_size(Vec2::new(ui.available_width(), 28.0));
            if ui.add(sidetone_btn).clicked() {
                cfg.mic.sidetone_enabled = !cfg.mic.sidetone_enabled;
                action.config_changed = true;
                action.rebuild_mic_audio = true;
            }
        });

        // Columna 2: Puerta de Ruido (Noise Gate)
        theme.card_frame(11.0, None).show(&mut cols[1], |ui| {
            ui.label(
                RichText::new("Puerta de Ruido (Noise Gate)")
                    .strong()
                    .size(12.5)
                    .color(theme.text_primary),
            );
            ui.add_space(6.0);

            if ui
                .checkbox(&mut cfg.mic.gate_enabled, "Activar Noise Gate (histéresis 2.5 dB)")
                .changed()
            {
                action.config_changed = true;
            }

            ui.add_space(6.0);
            ui.add_enabled_ui(cfg.mic.gate_enabled, |ui| {
                ui.label(
                    RichText::new(format!("Umbral: {:.1} dB", cfg.mic.gate_threshold_db))
                        .monospace()
                        .size(11.5)
                        .color(theme.accent_amber),
                );
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.mic.gate_threshold_db, -60.0..=-10.0)
                            .show_value(false)
                            .step_by(0.5),
                    )
                    .changed()
                {
                    action.config_changed = true;
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Ataque: {:.1} ms", cfg.mic.gate_attack_ms))
                        .monospace()
                        .size(11.0)
                        .color(theme.text_muted),
                );
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.mic.gate_attack_ms, 0.5..=50.0)
                            .show_value(false)
                            .step_by(0.5),
                    )
                    .changed()
                {
                    action.config_changed = true;
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Liberación: {:.0} ms", cfg.mic.gate_release_ms))
                        .monospace()
                        .size(11.0)
                        .color(theme.text_muted),
                );
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.mic.gate_release_ms, 20.0..=500.0)
                            .show_value(false)
                            .step_by(5.0),
                    )
                    .changed()
                {
                    action.config_changed = true;
                }
            });
        });

        // Columna 3: Compresor Vocal Pro + Limitador Suave
        theme.card_frame(11.0, None).show(&mut cols[2], |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Compresor Vocal + Limitador")
                        .strong()
                        .size(12.5)
                        .color(theme.text_primary),
                );
            });
            ui.add_space(6.0);

            if ui
                .checkbox(&mut cfg.mic.compressor_enabled, "Compresor Broadcast (ClearCast)")
                .changed()
            {
                action.config_changed = true;
            }
            ui.label(
                RichText::new("Nivela susurros y gritos automáticamente con compensación de ganancia.")
                    .size(11.0)
                    .color(theme.text_muted),
            );

            ui.add_space(6.0);
            ui.add_enabled_ui(cfg.mic.compressor_enabled, |ui| {
                let pct = (cfg.mic.compressor_amount * 100.0).round();
                ui.label(
                    RichText::new(format!("Intensidad: {pct:.0}%"))
                        .monospace()
                        .size(11.5)
                        .color(theme.channel_color(ChannelId::Media)),
                );
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.mic.compressor_amount, 0.0..=1.0)
                            .show_value(false)
                            .step_by(0.01),
                    )
                    .changed()
                {
                    action.config_changed = true;
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            if ui
                .checkbox(&mut cfg.mic.limiter_enabled, "Limitador anticlipping (-0.5 dBFS)")
                .changed()
            {
                action.config_changed = true;
            }
        });
    });

    action
}

fn dsp_chain_pill(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    theme: UiTheme,
    readonly: bool,
) -> egui::Response {
    let text_col = if active {
        theme.text_primary
    } else {
        theme.text_muted
    };
    let tag = if active { "ON  " } else { "OFF " };
    let btn = egui::Button::new(
        RichText::new(format!("{tag}{label}"))
            .strong()
            .size(11.0)
            .color(text_col),
    )
    .fill(if active {
        UiTheme::with_alpha(accent, 45)
    } else {
        theme.bg_well
    })
    .stroke(Stroke::new(
        1.1_f32,
        if active { accent } else { theme.border_subtle },
    ))
    .rounding(7.0);

    let resp = ui.add(btn);
    if !readonly {
        resp.clone().on_hover_text(format!("Clic para activar/desactivar {label}"));
    }
    resp
}
