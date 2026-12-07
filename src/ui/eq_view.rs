use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};

use crate::audio::devices::DeviceList;
use crate::audio::engine::AudioTelemetry;
use crate::config::presets::{EqPreset, FilterKind};
use crate::config::{write_atomic_secure, AppConfig, ChannelId};
use crate::dsp::eq::EqChain;
use crate::ui::theme::UiTheme;
use crate::ui::widgets::UiAnimState;

pub struct EqUiAction {
    pub config_changed: bool,
    pub rebuild_eq_audio: bool,
    pub rebuild_mic_audio: bool,
    pub presets_changed: bool,
}

type EqCurveCacheKey = (ChannelId, u32, bool, [u32; 10], [u32; 10], [u32; 10], u32);

/// Estado local de la vista EQ: caché de curva, comparación A/B e import/export JSON.
pub struct EqViewState {
    pub slot_b_preset: EqPreset,
    pub using_slot_b: bool,
    pub show_import_export: bool,
    pub import_json_buf: String,
    pub import_status: Option<(bool, String)>,
    pub show_dsp_routing: bool,
    // Caché de la curva calculada para evitar recomputar biquad cuando nada cambia
    cached_key: Option<EqCurveCacheKey>,
    cached_freqs: Vec<f32>,
    cached_db: Vec<f32>,
}

impl Default for EqViewState {
    fn default() -> Self {
        let min_f = 20.0_f32.log10();
        let max_f = 20_000.0_f32.log10();
        let samples = 140;
        let cached_freqs = (0..samples)
            .map(|i| {
                let t = i as f32 / (samples - 1) as f32;
                10.0_f32.powf(min_f + t * (max_f - min_f))
            })
            .collect();
        Self {
            slot_b_preset: EqPreset::flat(),
            using_slot_b: false,
            show_import_export: false,
            import_json_buf: String::new(),
            import_status: None,
            show_dsp_routing: false,
            cached_key: None,
            cached_freqs,
            cached_db: vec![0.0; samples],
        }
    }
}

impl EqViewState {
    fn compute_or_get_curve(
        &mut self,
        ch: ChannelId,
        preset: &EqPreset,
        sample_rate: u32,
        bypass: bool,
    ) -> (&[f32], &[f32]) {
        let mut f_bits = [0_u32; 10];
        let mut g_bits = [0_u32; 10];
        let mut q_bits = [0_u32; 10];
        for i in 0..10 {
            f_bits[i] = (preset.bands[i].freq_hz * 10.0).round() as i32 as u32;
            g_bits[i] = (preset.bands[i].gain_db * 100.0).round() as i32 as u32;
            q_bits[i] = ((preset.bands[i].q * 100.0).round() as u32)
                | ((preset.bands[i].kind as u32) << 24);
        }
        let p_bits = (preset.preamp_db * 100.0).round() as i32 as u32;
        let key = (ch, sample_rate, bypass, f_bits, g_bits, q_bits, p_bits);

        if self.cached_key != Some(key) {
            self.cached_db = EqChain::compute_response_curve(
                preset,
                sample_rate as f32,
                bypass,
                &self.cached_freqs,
            );
            self.cached_key = Some(key);
        }
        (&self.cached_freqs, &self.cached_db)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_eq_tab(
    ui: &mut Ui,
    cfg: &mut AppConfig,
    all_presets: &mut Vec<EqPreset>,
    new_preset_name: &mut String,
    apo_export_status: &mut Option<String>,
    devices: &DeviceList,
    telemetry: &AudioTelemetry,
    anim: &mut UiAnimState,
    view_state: &mut EqViewState,
    theme: UiTheme,
) -> EqUiAction {
    let mut action = EqUiAction {
        config_changed: false,
        rebuild_eq_audio: false,
        rebuild_mic_audio: false,
        presets_changed: false,
    };

    let mut selected_ch = cfg.active_eq_channel();
    let ch_accent = theme.channel_color(selected_ch);

    // 0. Selector de pista + Comparar A/B + Bypass + Import/Export
    theme.card_frame(9.0, None).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("PISTA")
                    .strong()
                    .size(11.0)
                    .color(theme.text_muted),
            );
            for ch in ChannelId::EQ_CHANNELS {
                let accent = theme.channel_color(ch);
                let is_sel = selected_ch == ch;
                let is_active = cfg.channel_eq(ch).is_active();
                let label_txt = if is_active {
                    format!("● {}", ch.short_label())
                } else {
                    ch.short_label().to_string()
                };
                let btn = egui::Button::new(
                    RichText::new(label_txt)
                        .strong()
                        .size(12.0)
                        .color(if is_sel {
                            Color32::from_rgb(10, 12, 18)
                        } else {
                            accent
                        }),
                )
                .fill(if is_sel { accent } else { theme.bg_well })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_sel { accent } else { theme.border_subtle },
                ))
                .rounding(6.0);

                if ui.add(btn).clicked() && !is_sel {
                    cfg.eq.selected_channel = ch;
                    selected_ch = ch;
                    view_state.using_slot_b = false;
                    action.config_changed = true;
                }
            }

            if selected_ch == ChannelId::Mic {
                ui.separator();
                if ui
                    .checkbox(&mut cfg.mic.apply_eq_to_mic, "Aplicar EQ al Mic en vivo")
                    .changed()
                {
                    action.config_changed = true;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Botón Bypass
                let is_bypass = cfg.channel_eq(selected_ch).bypass;
                let bypass_btn = egui::Button::new(
                    RichText::new(if is_bypass { "BYPASS ON" } else { "Bypass" })
                        .strong()
                        .size(11.5)
                        .color(if is_bypass {
                            Color32::WHITE
                        } else {
                            theme.text_primary
                        }),
                )
                .fill(if is_bypass {
                    Color32::from_rgb(185, 28, 28)
                } else {
                    theme.bg_well
                })
                .rounding(6.0);
                if ui.add(bypass_btn).clicked() {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.bypass = !ch_eq.bypass;
                    action.config_changed = true;
                }

                // Botón Comparar A/B (intercambia instantáneamente el preset actual con Slot B)
                let ab_col = theme.channel_color(ChannelId::Game);
                let ab_btn = egui::Button::new(
                    RichText::new(if view_state.using_slot_b {
                        "A/B: Slot B"
                    } else {
                        "A/B: Slot A"
                    })
                    .strong()
                    .size(11.5)
                    .color(if view_state.using_slot_b {
                        Color32::from_rgb(10, 12, 18)
                    } else {
                        ab_col
                    }),
                )
                .fill(if view_state.using_slot_b {
                    ab_col
                } else {
                    theme.bg_well
                })
                .stroke(Stroke::new(1.0_f32, UiTheme::with_alpha(ab_col, 140)))
                .rounding(6.0);
                if ui
                    .add(ab_btn)
                    .on_hover_text("Alterna al instante entre dos curvas EQ (A y B) para comparar de oído")
                    .clicked()
                {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    std::mem::swap(&mut ch_eq.current, &mut view_state.slot_b_preset);
                    ch_eq.active_preset_name = ch_eq.current.name.clone();
                    view_state.using_slot_b = !view_state.using_slot_b;
                    action.config_changed = true;
                }

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Copiar → B")
                                .size(11.0)
                                .color(theme.text_muted),
                        )
                        .fill(theme.bg_well)
                        .rounding(5.0),
                    )
                    .on_hover_text("Guarda la curva actual en Slot B como referencia A/B")
                    .clicked()
                {
                    view_state.slot_b_preset = cfg.channel_eq(selected_ch).current.clone();
                }

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if view_state.show_import_export {
                                "Cerrar JSON"
                            } else {
                                "Import / Export"
                            })
                            .size(11.0)
                            .color(theme.text_primary),
                        )
                        .fill(theme.bg_well)
                        .rounding(5.0),
                    )
                    .clicked()
                {
                    view_state.show_import_export = !view_state.show_import_export;
                    if view_state.show_import_export {
                        if let Ok(json) = cfg.channel_eq(selected_ch).current.to_share_json() {
                            view_state.import_json_buf = json;
                        }
                    }
                }
            });
        });
    });

    ui.add_space(6.0);

    // 1. Chips rápidos de predefinidos (incluyendo Valorant/CS2, Warzone/Apex, Tarkov, Broadcast)
    let active_preset = cfg.channel_eq(selected_ch).active_preset_name.clone();
    let channel_presets = EqPreset::builtin_presets_for_channel(selected_ch);
    let custom_presets: Vec<EqPreset> = all_presets
        .iter()
        .filter(|p| !p.builtin)
        .cloned()
        .collect();

    theme.card_frame(8.0, None).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for p in &channel_presets {
                let sel = active_preset == p.name;
                let btn = egui::Button::new(
                    RichText::new(&p.name)
                        .size(11.5)
                        .strong()
                        .color(if sel { Color32::WHITE } else { theme.text_muted }),
                )
                .fill(if sel { theme.accent_primary } else { theme.bg_well })
                .stroke(Stroke::new(
                    1.0_f32,
                    if sel {
                        theme.accent_primary
                    } else {
                        theme.border_subtle
                    },
                ))
                .rounding(12.0);
                if ui.add(btn).clicked() {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.active_preset_name = p.name.clone();
                    ch_eq.current = p.clone();
                    ch_eq.bypass = false;
                    action.config_changed = true;
                }
            }
            for p in &custom_presets {
                let sel = active_preset == p.name;
                let btn = egui::Button::new(
                    RichText::new(format!("★ {}", p.name))
                        .size(11.5)
                        .color(if sel { Color32::WHITE } else { ch_accent }),
                )
                .fill(if sel { ch_accent } else { theme.bg_well })
                .stroke(Stroke::new(1.0_f32, UiTheme::with_alpha(ch_accent, 140)))
                .rounding(12.0);
                if ui.add(btn).clicked() {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.active_preset_name = p.name.clone();
                    ch_eq.current = p.clone();
                    ch_eq.bypass = false;
                    action.config_changed = true;
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(new_preset_name)
                    .hint_text("Guardar como perfil propio...")
                    .desired_width(165.0),
            );
            if ui.button("Guardar").clicked() {
                let trimmed = new_preset_name.trim();
                if !trimmed.is_empty() {
                    let mut saved = cfg.channel_eq(selected_ch).current.clone();
                    saved.name = trimmed.to_string();
                    saved.builtin = false;
                    saved.sanitize();
                    if let Some(existing) = all_presets
                        .iter_mut()
                        .find(|p| p.name == saved.name && !p.builtin)
                    {
                        *existing = saved.clone();
                    } else {
                        all_presets.push(saved.clone());
                    }
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.active_preset_name = saved.name.clone();
                    ch_eq.current = saved;
                    new_preset_name.clear();
                    action.presets_changed = true;
                    action.config_changed = true;
                }
            }

            let active_now = cfg.channel_eq(selected_ch).active_preset_name.clone();
            let can_delete = all_presets
                .iter()
                .any(|p| !p.builtin && p.name == active_now);
            if ui
                .add_enabled(can_delete, egui::Button::new("Eliminar"))
                .clicked()
            {
                all_presets.retain(|p| p.builtin || p.name != active_now);
                let ch_eq = cfg.channel_eq_mut(selected_ch);
                ch_eq.active_preset_name = "Plano".to_string();
                ch_eq.current = EqPreset::flat();
                action.presets_changed = true;
                action.config_changed = true;
            }

            if ui.button("Restablecer Plano").clicked() {
                let ch_eq = cfg.channel_eq_mut(selected_ch);
                ch_eq.active_preset_name = "Plano".to_string();
                ch_eq.current = EqPreset::flat();
                action.config_changed = true;
            }

            if ui.button("Exportar Equalizer APO").clicked() {
                export_equalizer_apo(cfg, selected_ch, apo_export_status);
            }

            if let Some(msg) = apo_export_status {
                ui.label(RichText::new(msg.as_str()).size(11.0).color(theme.accent_green));
            }
        });
    });

    // Panel desplegable Importar / Exportar perfil EQ JSON compartible
    if view_state.show_import_export {
        ui.add_space(6.0);
        theme
            .card_frame(10.0, Some(UiTheme::with_alpha(ch_accent, 140)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Importar / Exportar perfil EQ (JSON compartible)")
                            .strong()
                            .size(12.5)
                            .color(theme.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Copiar al portapapeles").clicked() {
                            if let Ok(json) = cfg.channel_eq(selected_ch).current.to_share_json() {
                                view_state.import_json_buf = json.clone();
                                ui.ctx().copy_text(json);
                                view_state.import_status =
                                    Some((true, "JSON copiado al portapapeles".to_string()));
                            }
                        }
                        if ui.button("Importar JSON pegado").clicked() {
                            match EqPreset::from_share_json(&view_state.import_json_buf) {
                                Ok(parsed) => {
                                    if let Some(existing) = all_presets
                                        .iter_mut()
                                        .find(|p| p.name == parsed.name && !p.builtin)
                                    {
                                        *existing = parsed.clone();
                                    } else {
                                        all_presets.push(parsed.clone());
                                    }
                                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                                    ch_eq.active_preset_name = parsed.name.clone();
                                    ch_eq.current = parsed.clone();
                                    ch_eq.bypass = false;
                                    action.presets_changed = true;
                                    action.config_changed = true;
                                    view_state.import_status = Some((
                                        true,
                                        format!("Perfil '{}' importado y activado", parsed.name),
                                    ));
                                }
                                Err(e) => {
                                    view_state.import_status = Some((false, e));
                                }
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut view_state.import_json_buf)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(4),
                    );
                });
                if let Some((ok, ref msg)) = view_state.import_status {
                    ui.label(
                        RichText::new(msg).size(11.0).color(if ok {
                            theme.accent_green
                        } else {
                            theme.accent_red
                        }),
                    );
                }
            });
    }

    ui.add_space(8.0);

    // 2. Gráfica interactiva de curva de respuesta en frecuencia (X/Y + Rueda Q + Relleno luminoso + Caché)
    theme.card_frame(10.0, None).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Curva Paramétrica en Tiempo Real")
                    .strong()
                    .size(12.5)
                    .color(theme.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Arrastra X/Y (Hz/dB) • Rueda = Q • Doble clic = 0 dB")
                        .size(10.5)
                        .color(theme.text_muted),
                );
            });
        });
        ui.add_space(4.0);
        let graph_size = Vec2::new(ui.available_width(), 210.0);
        let (rect, response) = ui.allocate_exact_size(graph_size, Sense::click_and_drag());
        draw_eq_curve(
            ui,
            rect,
            &response,
            cfg,
            telemetry.eq_sample_rate.max(48_000),
            anim,
            view_state,
            theme,
            &mut action,
        );
    });

    ui.add_space(8.0);

    // 3. Controles precisos por banda + Preamp
    theme.card_frame(10.0, None).show(ui, |ui| {
        ui.columns(11, |cols| {
            let ch_eq = cfg.channel_eq_mut(selected_ch);
            // Columna 0: Preamp
            {
                let ui = &mut cols[0];
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("PREAMP")
                            .strong()
                            .size(10.5)
                            .color(theme.accent_primary),
                    );
                    ui.label(RichText::new("dB").size(10.0).color(theme.text_muted));
                    let slider = egui::Slider::new(&mut ch_eq.current.preamp_db, -12.0..=12.0)
                        .vertical()
                        .show_value(false)
                        .step_by(0.1);
                    if ui.add_sized([28.0, 118.0], slider).changed() {
                        ch_eq.active_preset_name = "Personalizado".to_string();
                        action.config_changed = true;
                    }
                    ui.label(
                        RichText::new(format!("{:+.1}", ch_eq.current.preamp_db))
                            .monospace()
                            .size(11.0)
                            .color(theme.text_primary),
                    );
                });
            }

            // Columnas 1..=10: las 10 bandas paramétricas
            for idx in 0..10 {
                let ui = &mut cols[idx + 1];
                let band = &mut ch_eq.current.bands[idx];
                let freq_label = if band.freq_hz >= 1000.0 {
                    format!("{:.1}k", band.freq_hz / 1000.0)
                } else {
                    format!("{:.0}", band.freq_hz)
                };

                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(freq_label)
                            .strong()
                            .size(11.0)
                            .color(theme.text_primary),
                    );

                    egui::ComboBox::from_id_salt(("band_kind", selected_ch, idx))
                        .selected_text(RichText::new(band.kind.short_code()).size(10.0))
                        .width(44.0)
                        .show_ui(ui, |ui| {
                            for k in [
                                FilterKind::LowShelf,
                                FilterKind::Peaking,
                                FilterKind::HighShelf,
                            ] {
                                if ui.selectable_label(band.kind == k, k.label()).clicked() {
                                    band.kind = k;
                                    ch_eq.active_preset_name = "Personalizado".to_string();
                                    action.config_changed = true;
                                }
                            }
                        });

                    let slider = egui::Slider::new(&mut band.gain_db, -12.0..=12.0)
                        .vertical()
                        .show_value(false)
                        .step_by(0.1);
                    if ui.add_sized([28.0, 100.0], slider).changed() {
                        ch_eq.active_preset_name = "Personalizado".to_string();
                        action.config_changed = true;
                    }

                    ui.label(
                        RichText::new(format!("{:+.1}", band.gain_db))
                            .monospace()
                            .size(10.5)
                            .color(if band.gain_db.abs() > 0.05 {
                                ch_accent
                            } else {
                                theme.text_muted
                            }),
                    );

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Q").size(9.5).color(theme.text_muted));
                        if ui
                            .add(
                                egui::DragValue::new(&mut band.q)
                                    .range(0.3..=8.0)
                                    .speed(0.03)
                                    .fixed_decimals(2),
                            )
                            .changed()
                        {
                            ch_eq.active_preset_name = "Personalizado".to_string();
                            action.config_changed = true;
                        }
                    });
                });
            }
        });
    });

    ui.add_space(8.0);

    // 4. Panel colapsable de Audición / Ruteo DSP avanzado (limpia el espacio visual)
    theme.card_frame(9.0, None).show(ui, |ui| {
        ui.horizontal(|ui| {
            let toggle_txt = if view_state.show_dsp_routing {
                "▼ Audición en vivo y Ruteo DSP (Tono de prueba / Cable Virtual)"
            } else {
                "▶ Audición en vivo y Ruteo DSP (Tono de prueba / Cable Virtual)"
            };
            if ui
                .button(RichText::new(toggle_txt).strong().size(12.0))
                .clicked()
            {
                view_state.show_dsp_routing = !view_state.show_dsp_routing;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let st_col = if telemetry.eq_stream_active {
                    theme.accent_green
                } else {
                    theme.text_muted
                };
                ui.label(
                    RichText::new(&telemetry.eq_status)
                        .size(11.0)
                        .color(st_col),
                );
            });
        });

        if view_state.show_dsp_routing {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut cfg.eq.test_tone_enabled, "Tono de prueba EQ en vivo")
                    .changed()
                {
                    action.config_changed = true;
                    action.rebuild_eq_audio = true;
                }
                if ui
                    .checkbox(&mut cfg.mic.apply_eq_to_mic, "Aplicar EQ al Micrófono")
                    .changed()
                {
                    action.config_changed = true;
                    action.rebuild_mic_audio = true;
                }
                if ui
                    .checkbox(
                        &mut cfg.eq.loopback_routing_enabled,
                        "Ruteo Cable Virtual → Salida",
                    )
                    .changed()
                {
                    action.config_changed = true;
                    action.rebuild_eq_audio = true;
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Entrada de ruteo:").color(theme.text_muted));
                let in_label = cfg
                    .eq
                    .loopback_input_device
                    .as_deref()
                    .map(|n| devices.display_label(true, n))
                    .unwrap_or("Predeterminada");
                egui::ComboBox::from_id_salt("eq_loopback_in")
                    .selected_text(in_label)
                    .width(215.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                cfg.eq.loopback_input_device.is_none(),
                                "Predeterminada",
                            )
                            .clicked()
                        {
                            cfg.eq.loopback_input_device = None;
                            action.config_changed = true;
                            action.rebuild_eq_audio = true;
                        }
                        for d in &devices.inputs {
                            let tag = if d.is_virtual_cable { " [Virtual]" } else { "" };
                            if ui
                                .selectable_label(
                                    cfg.eq.loopback_input_device.as_deref() == Some(&d.name),
                                    format!("{}{tag}", d.label),
                                )
                                .clicked()
                            {
                                cfg.eq.loopback_input_device = Some(d.name.clone());
                                action.config_changed = true;
                                action.rebuild_eq_audio = true;
                            }
                        }
                    });

                ui.add_space(10.0);
                ui.label(RichText::new("Salida de audio EQ:").color(theme.text_muted));
                let out_label = cfg
                    .eq
                    .test_output_device
                    .as_deref()
                    .map(|n| devices.display_label(false, n))
                    .unwrap_or("Predeterminada");
                egui::ComboBox::from_id_salt("eq_test_out")
                    .selected_text(out_label)
                    .width(215.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                cfg.eq.test_output_device.is_none(),
                                "Predeterminada",
                            )
                            .clicked()
                        {
                            cfg.eq.test_output_device = None;
                            action.config_changed = true;
                            action.rebuild_eq_audio = true;
                        }
                        for d in &devices.outputs {
                            if ui
                                .selectable_label(
                                    cfg.eq.test_output_device.as_deref() == Some(&d.name),
                                    &d.label,
                                )
                                .clicked()
                            {
                                cfg.eq.test_output_device = Some(d.name.clone());
                                action.config_changed = true;
                                action.rebuild_eq_audio = true;
                            }
                        }
                    });
            });
        }
    });

    action
}

fn export_equalizer_apo(
    cfg: &AppConfig,
    selected_ch: ChannelId,
    apo_export_status: &mut Option<String>,
) {
    let txt = cfg.channel_eq(selected_ch).current.to_equalizer_apo_text();
    let out_path = AppConfig::config_dir().join("gallaseries_eq_apo.txt");
    let msg = match write_atomic_secure(&out_path, &txt) {
        Ok(()) => {
            #[cfg(target_os = "windows")]
            {
                let apo_dir = std::path::Path::new(r"C:\Program Files\EqualizerAPO\config");
                if apo_dir.exists() {
                    let apo_file = apo_dir.join("gallaseriesgg.txt");
                    if std::fs::write(&apo_file, &txt).is_ok() {
                        format!(
                            "Exportado a {} y {}",
                            out_path.display(),
                            apo_file.display()
                        )
                    } else {
                        format!(
                            "Guardado en {} (sin permisos en Program Files)",
                            out_path.display()
                        )
                    }
                } else {
                    format!("Guardado en {}", out_path.display())
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                format!("Guardado en {}", out_path.display())
            }
        }
        Err(e) => format!("Error exportando APO: {e}"),
    };
    *apo_export_status = Some(msg);
}

#[allow(clippy::too_many_arguments)]
fn draw_eq_curve(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    cfg: &mut AppConfig,
    sample_rate: u32,
    anim: &mut UiAnimState,
    view_state: &mut EqViewState,
    theme: UiTheme,
    action: &mut EqUiAction,
) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 7.0, theme.bg_well);
    p.rect_stroke(rect, 7.0, Stroke::new(1.0_f32, theme.border_subtle));

    let pad_l = 38.0;
    let pad_r = 18.0;
    let pad_t = 16.0;
    let pad_b = 24.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_l, rect.min.y + pad_t),
        Pos2::new(rect.max.x - pad_r, rect.max.y - pad_b),
    );

    let min_freq = 20.0_f32;
    let max_freq = 20_000.0_f32;
    let min_log = min_freq.log10();
    let max_log = max_freq.log10();
    let min_db = -15.0_f32;
    let max_db = 15.0_f32;

    let freq_to_x = |f: f32| -> f32 {
        let t = (f.clamp(min_freq, max_freq).log10() - min_log) / (max_log - min_log);
        egui::lerp(plot.min.x..=plot.max.x, t)
    };
    let x_to_freq = |x: f32| -> f32 {
        let t = ((x - plot.min.x) / plot.width()).clamp(0.0, 1.0);
        10.0_f32.powf(min_log + t * (max_log - min_log))
    };
    let db_to_y = |db: f32| -> f32 {
        let t = ((db.clamp(min_db, max_db) - min_db) / (max_db - min_db)).clamp(0.0, 1.0);
        egui::lerp(plot.max.y..=plot.min.y, t)
    };
    let y_to_db = |y: f32| -> f32 {
        let t = 1.0 - ((y - plot.min.y) / plot.height()).clamp(0.0, 1.0);
        min_db + t * (max_db - min_db)
    };

    // Rejilla horizontal dB
    for db in [-12, -6, 0, 6, 12] {
        let y = db_to_y(db as f32);
        let stroke = if db == 0 {
            Stroke::new(1.2_f32, UiTheme::with_alpha(theme.text_muted, 130))
        } else {
            Stroke::new(0.7_f32, UiTheme::with_alpha(theme.border_subtle, 130))
        };
        p.line_segment([Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)], stroke);
        p.text(
            Pos2::new(rect.min.x + 6.0, y),
            Align2::LEFT_CENTER,
            format!("{db:+}"),
            FontId::monospace(9.5),
            theme.text_muted,
        );
    }

    // Rejilla vertical frecuencias logarítmicas
    for (f, lbl) in [
        (31.0, "31"),
        (62.0, "62"),
        (125.0, "125"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (4000.0, "4k"),
        (8000.0, "8k"),
        (16000.0, "16k"),
    ] {
        let x = freq_to_x(f);
        p.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(0.7_f32, UiTheme::with_alpha(theme.border_subtle, 110)),
        );
        p.text(
            Pos2::new(x, plot.max.y + 4.0),
            Align2::CENTER_TOP,
            lbl,
            FontId::monospace(9.5),
            theme.text_muted,
        );
    }

    let selected_ch = cfg.active_eq_channel();
    let active_color = theme.channel_color(selected_ch);
    let is_bypass = cfg.channel_eq(selected_ch).bypass;

    // Construir preset animado (morphing suave al cambiar predefinido o A/B)
    let mut anim_preset = cfg.channel_eq(selected_ch).current.clone();
    anim_preset.preamp_db = anim.eq_display_preamp;
    for i in 0..10 {
        anim_preset.bands[i].gain_db = anim.eq_display_gains[i];
    }

    // Evaluar curva usando caché de coeficientes (solo recalcula biquad cuando cambia)
    let (freqs, dbs) =
        view_state.compute_or_get_curve(selected_ch, &anim_preset, sample_rate, false);
    let points: Vec<Pos2> = freqs
        .iter()
        .zip(dbs.iter())
        .map(|(&f, &db)| Pos2::new(freq_to_x(f), db_to_y(db)))
        .collect();

    let curve_color = if is_bypass {
        theme.text_muted
    } else {
        active_color
    };

    // Relleno translúcido entre la línea de 0 dB y la curva EQ
    let zero_y = db_to_y(0.0);
    if !is_bypass && points.len() >= 2 {
        let fill_col = UiTheme::with_alpha(active_color, theme.glow_alpha.max(28));
        for pair in points.windows(2) {
            let quad = vec![
                pair[0],
                pair[1],
                Pos2::new(pair[1].x, zero_y),
                Pos2::new(pair[0].x, zero_y),
            ];
            p.add(Shape::convex_polygon(quad, fill_col, Stroke::NONE));
        }
        // Trazo halo suave detrás de la curva principal
        p.add(Shape::line(
            points.clone(),
            Stroke::new(6.0_f32, UiTheme::with_alpha(active_color, theme.glow_alpha)),
        ));
    }
    p.add(Shape::line(points, Stroke::new(2.4_f32, curve_color)));

    // Interacción sobre los 10 nodos: arrastrar X (Hz) + Y (dB), rueda = Q, doble clic = 0 dB
    let drag_band_id = egui::Id::new("eq_dragged_band");
    let mut dragged_band: Option<usize> = ui.data(|d| d.get_temp(drag_band_id));
    let pointer_hover = response.hover_pos();

    let find_nearest_band = |ptr: Pos2, bands: &[crate::config::presets::EqBand; 10]| -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (i, b) in bands.iter().enumerate() {
            let bx = freq_to_x(b.freq_hz);
            let by = db_to_y(if is_bypass { 0.0 } else { b.gain_db });
            let dist = ptr.distance(Pos2::new(bx, by));
            if dist < 24.0 && best.is_none_or(|(_, bd)| dist < bd) {
                best = Some((i, dist));
            }
        }
        best.map(|(i, _)| i)
    };

    let hovered_band = pointer_hover
        .and_then(|ptr| find_nearest_band(ptr, &cfg.channel_eq(selected_ch).current.bands));

    if response.double_clicked() {
        if let Some(idx) = hovered_band {
            let ch_eq = cfg.channel_eq_mut(selected_ch);
            ch_eq.current.bands[idx].gain_db = 0.0;
            ch_eq.active_preset_name = "Personalizado".to_string();
            action.config_changed = true;
        }
    } else if response.drag_started() {
        if let Some(pointer) = response.interact_pointer_pos() {
            dragged_band = find_nearest_band(pointer, &cfg.channel_eq(selected_ch).current.bands);
            ui.data_mut(|d| d.insert_temp(drag_band_id, dragged_band));
        }
    } else if response.drag_stopped() {
        dragged_band = None;
        ui.data_mut(|d| d.remove::<Option<usize>>(drag_band_id));
    }

    if response.dragged() {
        if let (Some(idx), Some(pointer)) = (dragged_band, response.interact_pointer_pos()) {
            let new_db = (y_to_db(pointer.y).clamp(-12.0, 12.0) * 10.0).round() / 10.0;
            let new_freq = x_to_freq(pointer.x).clamp(20.0, 18_000.0).round();
            let ch_eq = cfg.channel_eq_mut(selected_ch);
            let band = &mut ch_eq.current.bands[idx];
            if (band.gain_db - new_db).abs() > 0.05 || (band.freq_hz - new_freq).abs() >= 1.0 {
                band.gain_db = new_db;
                band.freq_hz = new_freq;
                anim.eq_display_gains[idx] = new_db;
                ch_eq.active_preset_name = "Personalizado".to_string();
                action.config_changed = true;
            }
        }
    }

    // Rueda del ratón sobre un nodo ajusta factor Q en tiempo real
    if let Some(idx) = dragged_band.or(hovered_band) {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 && response.hovered() {
            let ch_eq = cfg.channel_eq_mut(selected_ch);
            let band = &mut ch_eq.current.bands[idx];
            let next_q = ((band.q + scroll_y.signum() * 0.12).clamp(0.3, 8.0) * 100.0).round() / 100.0;
            if (band.q - next_q).abs() > 0.01 {
                band.q = next_q;
                ch_eq.active_preset_name = "Personalizado".to_string();
                action.config_changed = true;
            }
        }
    }

    // Dibujar los 10 nodos interactivos + HUD flotante del nodo activo
    let focus_idx = dragged_band.or(hovered_band);
    for (i, b) in cfg.channel_eq(selected_ch).current.bands.iter().enumerate() {
        let pos = Pos2::new(freq_to_x(b.freq_hz), db_to_y(anim.eq_display_gains[i]));
        let is_focus = focus_idx == Some(i);
        let r = if is_focus { 7.0 } else { 5.0 };

        if is_focus && !is_bypass {
            p.circle_filled(pos, r + 5.0, UiTheme::with_alpha(active_color, 75));
        }
        p.circle_filled(pos, r, curve_color);
        p.circle_stroke(pos, r, Stroke::new(1.6_f32, Color32::WHITE));

        if is_focus {
            let freq_txt = if b.freq_hz >= 1000.0 {
                format!("{:.2} kHz", b.freq_hz / 1000.0)
            } else {
                format!("{:.0} Hz", b.freq_hz)
            };
            let hud_txt = format!(
                "{} • {freq_txt} • {:+.1} dB • Q {:.2}",
                b.kind.short_code(),
                b.gain_db,
                b.q
            );
            let hud_pos = Pos2::new(
                pos.x.clamp(plot.min.x + 88.0, plot.max.x - 88.0),
                (pos.y - 22.0).max(plot.min.y + 12.0),
            );
            let hud_rect = Rect::from_center_size(hud_pos, Vec2::new(172.0, 20.0));
            p.rect_filled(hud_rect, 5.0, theme.bg_card);
            p.rect_stroke(hud_rect, 5.0, Stroke::new(1.0_f32, active_color));
            p.text(
                hud_rect.center(),
                Align2::CENTER_CENTER,
                hud_txt,
                FontId::monospace(10.0),
                theme.text_primary,
            );
        }
    }
}
