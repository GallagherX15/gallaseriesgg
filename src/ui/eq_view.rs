use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use crate::audio::devices::DeviceList;
use crate::audio::engine::AudioTelemetry;
use crate::config::presets::{EqPreset, FilterKind};
use crate::config::{AppConfig, ChannelId};
use crate::dsp::eq::EqChain;
use crate::ui::{ACCENT_GREEN, ACCENT_ORANGE, BG_CARD, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY};

pub struct EqUiAction {
    pub config_changed: bool,
    pub rebuild_eq_audio: bool,
    pub rebuild_mic_audio: bool,
    pub presets_changed: bool,
}

pub fn render_eq_tab(
    ui: &mut Ui,
    cfg: &mut AppConfig,
    all_presets: &mut Vec<EqPreset>,
    new_preset_name: &mut String,
    apo_export_status: &mut Option<String>,
    devices: &DeviceList,
    telemetry: &AudioTelemetry,
) -> EqUiAction {
    let mut action = EqUiAction {
        config_changed: false,
        rebuild_eq_audio: false,
        rebuild_mic_audio: false,
        presets_changed: false,
    };

    // 0. Selector de pista (Master solo controla el volumen global, no se ecualiza)
    let mut selected_ch = cfg.active_eq_channel();
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Pista:").strong().color(TEXT_PRIMARY));
                for ch in ChannelId::EQ_CHANNELS {
                    let [r, g, b] = ch.accent_rgb();
                    let accent = Color32::from_rgb(r, g, b);
                    let is_sel = selected_ch == ch;
                    let is_active = cfg.channel_eq(ch).is_active();
                    let label_txt = if is_active {
                        format!("● {}", ch.label())
                    } else {
                        ch.label().to_string()
                    };
                    let btn = egui::Button::new(
                        RichText::new(label_txt)
                            .strong()
                            .color(if is_sel { Color32::BLACK } else { accent }),
                    )
                    .fill(if is_sel {
                        accent
                    } else {
                        Color32::from_rgb(28, 34, 46)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if is_sel { accent } else { BORDER_SUBTLE },
                    ));
                    if ui.add(btn).clicked() && !is_sel {
                        cfg.eq.selected_channel = ch;
                        selected_ch = ch;
                        action.config_changed = true;
                    }
                }

                if selected_ch == ChannelId::Mic {
                    ui.separator();
                    if ui
                        .checkbox(&mut cfg.mic.apply_eq_to_mic, "Aplicar EQ al micrófono en vivo")
                        .changed()
                    {
                        action.config_changed = true;
                    }
                }
            });
        });

    ui.add_space(6.0);

    // 1. Barra superior de predefinidos + guardar/eliminar + bypass + exportar APO
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Predefinido:").strong().color(TEXT_PRIMARY));

                let active_preset = cfg.channel_eq(selected_ch).active_preset_name.clone();
                let channel_presets = EqPreset::builtin_presets_for_channel(selected_ch);
                let custom_presets: Vec<&EqPreset> =
                    all_presets.iter().filter(|p| !p.builtin).collect();
                egui::ComboBox::from_id_salt("eq_preset_combo")
                    .selected_text(&active_preset)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for p in &channel_presets {
                            if ui
                                .selectable_label(active_preset == p.name, &p.name)
                                .clicked()
                            {
                                let ch_eq = cfg.channel_eq_mut(selected_ch);
                                ch_eq.active_preset_name = p.name.clone();
                                ch_eq.current = p.clone();
                                action.config_changed = true;
                            }
                        }
                        if !custom_presets.is_empty() {
                            ui.separator();
                            for p in custom_presets {
                                if ui
                                    .selectable_label(
                                        active_preset == p.name,
                                        format!("★ {}", p.name),
                                    )
                                    .clicked()
                                {
                                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                                    ch_eq.active_preset_name = p.name.clone();
                                    ch_eq.current = p.clone();
                                    action.config_changed = true;
                                }
                            }
                        }
                    });

                let is_bypass = cfg.channel_eq(selected_ch).bypass;
                let bypass_btn = egui::Button::new(
                    RichText::new(if is_bypass { "BYPASS ACTIVO" } else { "Bypass EQ" })
                        .color(if is_bypass { Color32::WHITE } else { TEXT_PRIMARY }),
                )
                .fill(if is_bypass {
                    Color32::from_rgb(185, 28, 28)
                } else {
                    Color32::from_rgb(36, 43, 58)
                });
                if ui.add(bypass_btn).clicked() {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.bypass = !ch_eq.bypass;
                    action.config_changed = true;
                }

                if ui.button("Restablecer (Plano)").clicked() {
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.active_preset_name = "Plano".to_string();
                    ch_eq.current = EqPreset::flat();
                    action.config_changed = true;
                }

                ui.separator();

                ui.add(
                    egui::TextEdit::singleline(new_preset_name)
                        .hint_text("Nombre nuevo perfil...")
                        .desired_width(145.0),
                );
                if ui.button("Guardar perfil").clicked() {
                    let trimmed = new_preset_name.trim();
                    if !trimmed.is_empty() {
                        let mut saved = cfg.channel_eq(selected_ch).current.clone();
                        saved.name = trimmed.to_string();
                        saved.builtin = false;
                        if let Some(existing) =
                            all_presets.iter_mut().find(|p| p.name == saved.name && !p.builtin)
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

                let active_preset_now = cfg.channel_eq(selected_ch).active_preset_name.clone();
                let can_delete = all_presets
                    .iter()
                    .any(|p| !p.builtin && p.name == active_preset_now);
                if ui
                    .add_enabled(can_delete, egui::Button::new("Eliminar perfil"))
                    .clicked()
                {
                    all_presets.retain(|p| p.builtin || p.name != active_preset_now);
                    let ch_eq = cfg.channel_eq_mut(selected_ch);
                    ch_eq.active_preset_name = "Plano".to_string();
                    ch_eq.current = EqPreset::flat();
                    action.presets_changed = true;
                    action.config_changed = true;
                }

                if ui.button("Exportar Equalizer APO").clicked() {
                    let txt = cfg.channel_eq(selected_ch).current.to_equalizer_apo_text();
                    let out_path = AppConfig::config_dir().join("gallaseries_eq_apo.txt");
                    let _ = std::fs::create_dir_all(AppConfig::config_dir());
                    let msg = match std::fs::write(&out_path, &txt) {
                        Ok(_) => {
                            #[cfg(target_os = "windows")]
                            {
                                let apo_dir =
                                    std::path::Path::new(r"C:\Program Files\EqualizerAPO\config");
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
            });

            if let Some(msg) = apo_export_status {
                ui.add_space(4.0);
                ui.label(RichText::new(msg.as_str()).size(11.5).color(ACCENT_GREEN));
            }
        });

    ui.add_space(8.0);

    // 2. Gráfica interactiva de curva de respuesta en frecuencia
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            let graph_size = Vec2::new(ui.available_width(), 195.0);
            let (rect, response) = ui.allocate_exact_size(graph_size, Sense::click_and_drag());
            draw_eq_curve(ui, rect, &response, cfg, telemetry.eq_sample_rate.max(48000) as f32, &mut action);
        });

    ui.add_space(8.0);

    // 3. Controles por banda + Preamp
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.columns(11, |cols| {
                let ch_eq = cfg.channel_eq_mut(selected_ch);
                // Columna 0: Preamp
                {
                    let ui = &mut cols[0];
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("PREAMP").strong().size(11.5).color(ACCENT_ORANGE));
                        ui.label(RichText::new("dB").size(10.5).color(TEXT_MUTED));
                        let slider = egui::Slider::new(&mut ch_eq.current.preamp_db, -12.0..=12.0)
                            .vertical()
                            .show_value(false)
                            .step_by(0.1);
                        if ui.add_sized([28.0, 125.0], slider).changed() {
                            ch_eq.active_preset_name = "Personalizado".to_string();
                            action.config_changed = true;
                        }
                        ui.label(
                            RichText::new(format!("{:+.1}", ch_eq.current.preamp_db))
                                .size(11.5)
                                .color(TEXT_PRIMARY),
                        );
                    });
                }

                // Columnas 1..=10: las 10 bandas biquad
                for idx in 0..10 {
                    let ui = &mut cols[idx + 1];
                    let band = &mut ch_eq.current.bands[idx];
                    let freq_label = if band.freq_hz >= 1000.0 {
                        format!("{:.0}k", band.freq_hz / 1000.0)
                    } else {
                        format!("{:.0}", band.freq_hz)
                    };

                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(format!("{freq_label} Hz")).strong().size(11.5).color(TEXT_PRIMARY));

                        egui::ComboBox::from_id_salt(("band_kind", selected_ch, idx))
                            .selected_text(match band.kind {
                                FilterKind::LowShelf => "LS",
                                FilterKind::Peaking => "PK",
                                FilterKind::HighShelf => "HS",
                            })
                            .width(46.0)
                            .show_ui(ui, |ui| {
                                for k in [FilterKind::LowShelf, FilterKind::Peaking, FilterKind::HighShelf] {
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
                        if ui.add_sized([28.0, 108.0], slider).changed() {
                            ch_eq.active_preset_name = "Personalizado".to_string();
                            action.config_changed = true;
                        }

                        ui.label(
                            RichText::new(format!("{:+.1} dB", band.gain_db))
                                .size(11.0)
                                .color(if band.gain_db.abs() > 0.05 {
                                    ACCENT_ORANGE
                                } else {
                                    TEXT_MUTED
                                }),
                        );

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Q").size(10.0).color(TEXT_MUTED));
                            if ui
                                .add(
                                    egui::DragValue::new(&mut band.q)
                                        .range(0.3..=6.0)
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

    // 4. Panel de cadena DSP y ruteo en Windows
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new("Cadena de Audio DSP del Ecualizador (biquad 2.º orden en tiempo real)")
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                RichText::new("Nota de arquitectura Windows: sin un driver virtual de kernel, este EQ en Rust procesa directamente el Micrófono, el Tono de Prueba en vivo o una entrada por Cable Virtual (ej. VB-Cable -> Altavoces). Para EQ global sin cable virtual, usa el botón 'Exportar Equalizer APO'.")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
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
                        "Ruteo Cable Virtual -> Salida",
                    )
                    .changed()
                {
                    action.config_changed = true;
                    action.rebuild_eq_audio = true;
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Entrada de ruteo:").color(TEXT_MUTED));
                let in_label = cfg
                    .eq
                    .loopback_input_device
                    .as_deref()
                    .map(|n| devices.display_label(true, n))
                    .unwrap_or("Predeterminada");
                egui::ComboBox::from_id_salt("eq_loopback_in")
                    .selected_text(in_label)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(cfg.eq.loopback_input_device.is_none(), "Predeterminada")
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
                ui.label(RichText::new("Salida de audio EQ:").color(TEXT_MUTED));
                let out_label = cfg
                    .eq
                    .test_output_device
                    .as_deref()
                    .map(|n| devices.display_label(false, n))
                    .unwrap_or("Predeterminada");
                egui::ComboBox::from_id_salt("eq_test_out")
                    .selected_text(out_label)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(cfg.eq.test_output_device.is_none(), "Predeterminada")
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

            ui.add_space(4.0);
            let st_col = if telemetry.eq_stream_active {
                ACCENT_GREEN
            } else {
                TEXT_MUTED
            };
            ui.label(
                RichText::new(format!("Estado DSP EQ: {}", telemetry.eq_status))
                    .size(11.5)
                    .color(st_col),
            );
        });

    action
}

fn draw_eq_curve(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    cfg: &mut AppConfig,
    sample_rate: f32,
    action: &mut EqUiAction,
) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, Color32::from_rgb(13, 16, 23));
    p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, BORDER_SUBTLE));

    let pad_l = 38.0;
    let pad_r = 16.0;
    let pad_t = 14.0;
    let pad_b = 22.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_l, rect.min.y + pad_t),
        Pos2::new(rect.max.x - pad_r, rect.max.y - pad_b),
    );

    let min_freq = 20.0_f32;
    let max_freq = 20_000.0_f32;
    let min_db = -15.0_f32;
    let max_db = 15.0_f32;

    let freq_to_x = |f: f32| -> f32 {
        let t = (f.clamp(min_freq, max_freq).log10() - min_freq.log10())
            / (max_freq.log10() - min_freq.log10());
        egui::lerp(plot.min.x..=plot.max.x, t)
    };
    let db_to_y = |db: f32| -> f32 {
        let t = ((db.clamp(min_db, max_db) - min_db) / (max_db - min_db)).clamp(0.0, 1.0);
        egui::lerp(plot.max.y..=plot.min.y, t)
    };
    let y_to_db = |y: f32| -> f32 {
        let t = 1.0 - ((y - plot.min.y) / plot.height()).clamp(0.0, 1.0);
        min_db + t * (max_db - min_db)
    };

    // Líneas horizontales de dB
    for db in [-12, -6, 0, 6, 12] {
        let y = db_to_y(db as f32);
        let stroke = if db == 0 {
            Stroke::new(1.2_f32, Color32::from_rgb(75, 85, 105))
        } else {
            Stroke::new(0.7_f32, Color32::from_rgb(32, 38, 52))
        };
        p.line_segment([Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)], stroke);
        p.text(
            Pos2::new(rect.min.x + 6.0, y),
            egui::Align2::LEFT_CENTER,
            format!("{db:+}"),
            egui::FontId::proportional(10.0),
            TEXT_MUTED,
        );
    }

    // Líneas verticales de frecuencia logarítmica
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
            Stroke::new(0.7_f32, Color32::from_rgb(32, 38, 52)),
        );
        p.text(
            Pos2::new(x, plot.max.y + 4.0),
            egui::Align2::CENTER_TOP,
            lbl,
            egui::FontId::proportional(10.0),
            TEXT_MUTED,
        );
    }

    // Curva de magnitud combinada de los 10 filtros biquad + preamp
    let selected_ch = cfg.active_eq_channel();
    let [cr, cg, cb] = selected_ch.accent_rgb();
    let active_color = Color32::from_rgb(cr, cg, cb);

    let samples = 140;
    let mut points = Vec::with_capacity(samples);
    {
        let ch_eq = cfg.channel_eq(selected_ch);
        for i in 0..samples {
            let t = i as f32 / (samples - 1) as f32;
            let f = 10.0_f32.powf(min_freq.log10() + t * (max_freq.log10() - min_freq.log10()));
            let mag_db = EqChain::response_db_for_preset(&ch_eq.current, sample_rate, f, ch_eq.bypass);
            points.push(Pos2::new(freq_to_x(f), db_to_y(mag_db)));
        }
    }

    let is_bypass = cfg.channel_eq(selected_ch).bypass;
    let curve_color = if is_bypass { TEXT_MUTED } else { active_color };
    p.add(egui::Shape::line(points, Stroke::new(2.4_f32, curve_color)));

    // Nodos interactivos arrastrables para cada una de las 10 bandas
    let drag_band_id = egui::Id::new("eq_dragged_band");
    let mut dragged_band: Option<usize> = ui.data(|d| d.get_temp(drag_band_id));

    if response.drag_started() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let mut best: Option<(usize, f32)> = None;
            for (i, b) in cfg.channel_eq(selected_ch).current.bands.iter().enumerate() {
                let bx = freq_to_x(b.freq_hz);
                let by = db_to_y(b.gain_db);
                let dist = pointer.distance(Pos2::new(bx, by));
                if dist < 24.0 && best.is_none_or(|(_, bd)| dist < bd) {
                    best = Some((i, dist));
                }
            }
            dragged_band = best.map(|(i, _)| i);
            ui.data_mut(|d| d.insert_temp(drag_band_id, dragged_band));
        }
    } else if response.drag_stopped() {
        dragged_band = None;
        ui.data_mut(|d| d.remove::<Option<usize>>(drag_band_id));
    }

    if response.dragged() {
        if let (Some(idx), Some(pointer)) = (dragged_band, response.interact_pointer_pos()) {
            let new_db = y_to_db(pointer.y).clamp(-12.0, 12.0);
            let ch_eq = cfg.channel_eq_mut(selected_ch);
            if (ch_eq.current.bands[idx].gain_db - new_db).abs() > 0.05 {
                ch_eq.current.bands[idx].gain_db = (new_db * 10.0).round() / 10.0;
                ch_eq.active_preset_name = "Personalizado".to_string();
                action.config_changed = true;
            }
        }
    }

    for (i, b) in cfg.channel_eq(selected_ch).current.bands.iter().enumerate() {
        let pos = Pos2::new(freq_to_x(b.freq_hz), db_to_y(b.gain_db));
        let is_active = dragged_band == Some(i);
        p.circle_filled(
            pos,
            if is_active { 6.5 } else { 5.0 },
            if is_bypass { TEXT_MUTED } else { active_color },
        );
        p.circle_stroke(pos, if is_active { 6.5 } else { 5.0 }, Stroke::new(1.5_f32, Color32::WHITE));
    }
}
