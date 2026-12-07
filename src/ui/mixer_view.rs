use egui::{Color32, RichText, Stroke, Ui};

use crate::audio::devices::DeviceList;
use crate::audio::sessions::SessionSnapshot;
use crate::config::{AppConfig, ChannelId};
use crate::ui::{
    draw_vertical_meter, vertical_fader, ACCENT_ORANGE, ACCENT_RED, BG_CARD, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub struct MixerUiAction {
    pub config_changed: bool,
    pub master_changed: bool,
    pub mic_changed: bool,
    pub mic_device_changed: bool,
    pub routing_changed: bool,
    pub clear_default_overrides: bool,
    pub rebuild_mic_audio: bool,
    pub open_eq_for_channel: Option<ChannelId>,
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub fn render_mixer_tab(
    ui: &mut Ui,
    cfg: &mut AppConfig,
    snap: &SessionSnapshot,
    devices: &DeviceList,
    mic_proc_db: f32,
    app_filter: &mut String,
) -> MixerUiAction {
    let mut action = MixerUiAction {
        config_changed: false,
        master_changed: false,
        mic_changed: false,
        mic_device_changed: false,
        routing_changed: false,
        clear_default_overrides: false,
        rebuild_mic_audio: false,
        open_eq_for_channel: None,
    };

    // 1. Barra superior: ChatMix (Balance rápido Game <-> Chat)
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ChatMix (Balance Game ↔ Chat)")
                        .strong()
                        .size(14.0)
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(12.0);
                let game_pct = if cfg.chat_mix > 0.0 {
                    ((1.0 - cfg.chat_mix) * 100.0).round() as i32
                } else {
                    100
                };
                let chat_pct = if cfg.chat_mix < 0.0 {
                    ((1.0 + cfg.chat_mix) * 100.0).round() as i32
                } else {
                    100
                };
                ui.label(
                    RichText::new(format!("Game: {game_pct}%   |   Chat: {chat_pct}%"))
                        .color(TEXT_MUTED),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Centrar (50/50)").clicked() {
                        cfg.chat_mix = 0.0;
                        action.config_changed = true;
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("GAME")
                        .strong()
                        .color(Color32::from_rgb(56, 189, 248)),
                );
                let slider = egui::Slider::new(&mut cfg.chat_mix, -1.0..=1.0)
                    .show_value(false)
                    .step_by(0.01);
                if ui
                    .add_sized([ui.available_width() - 55.0, 22.0], slider)
                    .changed()
                {
                    action.config_changed = true;
                }
                ui.label(
                    RichText::new("CHAT")
                        .strong()
                        .color(Color32::from_rgb(52, 211, 153)),
                );
            });
        });

    ui.add_space(10.0);

    // 2. Faders de canales (Master, Game, Chat, Media, Aux, Micrófono) + selector de dispositivo por pista
    ui.columns(6, |cols| {
        for (idx, ch) in ChannelId::ALL.iter().copied().enumerate() {
            let ui = &mut cols[idx];
            let rgb = ch.accent_rgb();
            let accent = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);

            // Calcular pico en vivo para el medidor de cada canal
            let channel_peak = match ch {
                ChannelId::Master => snap.master_peak,
                ChannelId::Mic => {
                    let norm = ((mic_proc_db + 60.0) / 60.0).clamp(0.0, 1.0);
                    norm.max(snap.mic_endpoint_peak)
                }
                _ => snap
                    .sessions
                    .iter()
                    .filter(|s| cfg.resolve_app_assignment(&s.exe_name) == Some(ch))
                    .map(|s| s.peak)
                    .fold(0.0_f32, f32::max),
            };

            let assigned_count = match ch {
                ChannelId::Master | ChannelId::Mic => None,
                _ => Some(
                    snap.sessions
                        .iter()
                        .filter(|s| cfg.resolve_app_assignment(&s.exe_name) == Some(ch))
                        .count(),
                ),
            };

            let is_muted = cfg.channel(ch).muted;

            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_muted { ACCENT_RED } else { BORDER_SUBTLE },
                ))
                .rounding(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(ch.label()).strong().size(14.0).color(accent));
                        if let Some(cnt) = assigned_count {
                            ui.label(
                                RichText::new(format!("{cnt} apps"))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        } else if ch == ChannelId::Master {
                            ui.label(RichText::new("Salida principal").size(11.0).color(TEXT_MUTED));
                        } else {
                            ui.label(RichText::new("Entrada DSP").size(11.0).color(TEXT_MUTED));
                        }

                        ui.add_space(4.0);

                        // Selector manual de dispositivo por pista (Master es mezcla general, sin selector)
                        if ch == ChannelId::Master {
                            ui.allocate_space(egui::vec2(ui.available_width(), 20.0));
                        } else if ch == ChannelId::Mic {
                            let current = cfg.mic.input_device.clone();
                            let short_lbl = match current.as_deref() {
                                Some(name) => {
                                    truncate_chars(devices.display_label(true, name), 14)
                                }
                                None => "Predeterminado".to_string(),
                            };
                            let hover_txt = match current.as_deref() {
                                Some(name) => format!(
                                    "Micrófono seleccionado:\n{}",
                                    devices.display_label(true, name)
                                ),
                                None if !snap.default_input_name.is_empty() => format!(
                                    "Micrófono predeterminado del sistema:\n{}",
                                    devices.display_label(true, &snap.default_input_name)
                                ),
                                None => "Micrófono predeterminado del sistema".to_string(),
                            };
                            let combo_resp = egui::ComboBox::from_id_salt(("track_dev", ch))
                                .selected_text(RichText::new(short_lbl).size(11.0).color(
                                    if current.is_some() {
                                        accent
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                ))
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    ui.set_min_width(250.0);
                                    if ui
                                        .selectable_label(
                                            cfg.mic.input_device.is_none(),
                                            "Predeterminado del sistema",
                                        )
                                        .clicked()
                                    {
                                        cfg.mic.input_device = None;
                                        action.config_changed = true;
                                        action.mic_device_changed = true;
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
                                            action.mic_device_changed = true;
                                            action.rebuild_mic_audio = true;
                                        }
                                    }
                                });
                            combo_resp.response.on_hover_text(hover_txt);
                        } else {
                            let current = cfg.channel(ch).output_device.clone();
                            let short_lbl = match current.as_deref() {
                                Some(name) => {
                                    truncate_chars(devices.display_label(false, name), 14)
                                }
                                None => "Predeterminado".to_string(),
                            };
                            let role_desc = "Dispositivo de salida para esta pista";
                            let hover_txt = match current.as_deref() {
                                Some(name) => format!(
                                    "{role_desc}:\n{}",
                                    devices.display_label(false, name)
                                ),
                                None if !snap.default_output_name.is_empty() => format!(
                                    "{role_desc}:\nPredeterminado ({})",
                                    devices.display_label(false, &snap.default_output_name)
                                ),
                                None => format!("{role_desc}:\nPredeterminado del sistema"),
                            };
                            let combo_resp = egui::ComboBox::from_id_salt(("track_dev", ch))
                                .selected_text(RichText::new(short_lbl).size(11.0).color(
                                    if current.is_some() {
                                        accent
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                ))
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    ui.set_min_width(250.0);
                                    if ui
                                        .selectable_label(
                                            current.is_none(),
                                            "Predeterminado del sistema",
                                        )
                                        .clicked()
                                    {
                                        let was_some = current.is_some();
                                        cfg.channel_mut(ch).output_device = None;
                                        action.config_changed = true;
                                        action.routing_changed = true;
                                        if was_some {
                                            action.clear_default_overrides = true;
                                        }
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
                                                current.as_deref() == Some(&d.name),
                                                format!("{}{tag}", d.label),
                                            )
                                            .clicked()
                                        {
                                            cfg.channel_mut(ch).output_device =
                                                Some(d.name.clone());
                                            action.config_changed = true;
                                            action.routing_changed = true;
                                        }
                                    }
                                });
                            combo_resp.response.on_hover_text(hover_txt);
                        }

                        ui.add_space(6.0);

                        let state = cfg.channel_mut(ch);

                        ui.horizontal(|ui| {
                            ui.add_space((ui.available_width() - 52.0).max(0.0) * 0.5);
                            if vertical_fader(ui, &mut state.volume, 140.0, accent).changed() {
                                action.config_changed = true;
                                if ch == ChannelId::Master {
                                    action.master_changed = true;
                                } else if ch == ChannelId::Mic {
                                    action.mic_changed = true;
                                }
                            }
                            ui.add_space(4.0);
                            draw_vertical_meter(ui, channel_peak, 10.0, 140.0, accent);
                        });

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("{:.0}%", state.volume * 100.0))
                                .strong()
                                .color(TEXT_PRIMARY),
                        );

                        ui.add_space(4.0);
                        let mute_text = if state.muted {
                            "SILENCIADO"
                        } else {
                            "Silenciar"
                        };
                        let btn = egui::Button::new(
                            RichText::new(mute_text)
                                .size(11.5)
                                .color(if state.muted {
                                    Color32::WHITE
                                } else {
                                    TEXT_PRIMARY
                                }),
                        )
                        .fill(if state.muted {
                            Color32::from_rgb(185, 28, 28)
                        } else {
                            Color32::from_rgb(36, 43, 58)
                        })
                        .min_size(egui::vec2(ui.available_width(), 26.0));

                        if ui.add(btn).clicked() {
                            state.muted = !state.muted;
                            action.config_changed = true;
                            if ch == ChannelId::Master {
                                action.master_changed = true;
                            } else if ch == ChannelId::Mic {
                                action.mic_changed = true;
                            }
                        }

                        if ch != ChannelId::Master {
                            ui.add_space(4.0);
                            let eq_active = state.eq.is_active();
                            let eq_lbl = if eq_active {
                                format!("EQ: {}", truncate_chars(&state.eq.active_preset_name, 8))
                            } else if state.eq.bypass {
                                "EQ (Bypass)".to_string()
                            } else {
                                "EQ (Plano)".to_string()
                            };
                            let eq_btn = egui::Button::new(
                                RichText::new(eq_lbl)
                                    .size(10.5)
                                    .color(if eq_active { accent } else { TEXT_MUTED }),
                            )
                            .fill(Color32::from_rgb(24, 30, 42))
                            .stroke(Stroke::new(
                                1.0_f32,
                                if eq_active { accent } else { BORDER_SUBTLE },
                            ))
                            .min_size(egui::vec2(ui.available_width(), 22.0));
                            if ui
                                .add(eq_btn)
                                .on_hover_text(format!("Abrir ecualizador para {}", ch.label()))
                                .clicked()
                            {
                                action.open_eq_for_channel = Some(ch);
                            }
                        } else {
                            ui.add_space(26.0);
                        }
                    });
                });
        }
    });

    ui.add_space(10.0);

    // 3. Lista de sesiones WASAPI por aplicación
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Aplicaciones con audio detectadas")
                        .strong()
                        .size(14.0)
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("{} sesiones", snap.sessions.len()))
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(app_filter)
                            .hint_text("Filtrar app (ej. discord)...")
                            .desired_width(190.0),
                    );
                });
            });

            if let Some(err) = &snap.last_error {
                ui.label(RichText::new(format!("Aviso WASAPI: {err}")).color(ACCENT_ORANGE));
            }
            if !snap.routing_supported {
                ui.label(
                    RichText::new("Aviso: el enrutamiento de audio por pista no está disponible en este sistema.")
                        .size(11.5)
                        .color(ACCENT_ORANGE),
                );
            }
            if let Some(r_status) = &snap.routing_status {
                ui.label(RichText::new(format!("Ruteo: {r_status}")).size(11.5).color(ACCENT_ORANGE));
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            if snap.sessions.is_empty() {
                ui.label(
                    RichText::new("No hay aplicaciones reproduciendo audio en este momento. Abre un juego, navegador o Discord para asignarlo a un canal.")
                        .color(TEXT_MUTED),
                );
            } else {
                let filter_lower = app_filter.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(210.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for sess in &snap.sessions {
                            if !filter_lower.is_empty()
                                && !sess.exe_name.contains(&filter_lower)
                                && !sess.display_name.to_lowercase().contains(&filter_lower)
                                && !sess.device_name.to_lowercase().contains(&filter_lower)
                            {
                                continue;
                            }

                            let assigned = cfg.resolve_app_assignment(&sess.exe_name);
                            let badge_color = match assigned {
                                Some(ch) => {
                                    let rgb = ch.accent_rgb();
                                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                }
                                None => TEXT_MUTED,
                            };

                            ui.horizontal(|ui| {
                                // Indicador activo
                                let status_dot = if sess.is_active { "●" } else { "○" };
                                let dot_col = if sess.is_active {
                                    Color32::from_rgb(52, 211, 153)
                                } else {
                                    TEXT_MUTED
                                };
                                ui.label(RichText::new(status_dot).color(dot_col));

                                ui.vertical(|ui| {
                                    ui.set_min_width(240.0);
                                    ui.label(
                                        RichText::new(&sess.display_name)
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                    let sys_tag = if sess.is_system_sounds {
                                        " [Sistema]"
                                    } else {
                                        ""
                                    };
                                    let dev_tag = if sess.device_name.is_empty() {
                                        String::new()
                                    } else {
                                        format!("  •  {}", truncate_chars(&sess.device_name, 26))
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "{}  (PID {}){sys_tag}{dev_tag}",
                                            sess.exe_name, sess.pid
                                        ))
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                    );
                                });

                                // Barra de nivel en vivo de esa app
                                let peak_bar = egui::ProgressBar::new(sess.peak.clamp(0.0, 1.0))
                                    .desired_width(120.0)
                                    .fill(badge_color)
                                    .text(format!(
                                        "{:.0}%{}",
                                        sess.volume * 100.0,
                                        if sess.muted { " (M)" } else { "" }
                                    ));
                                ui.add(peak_bar);

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let combo_id = egui::Id::new((
                                            "app_route",
                                            &sess.exe_name,
                                            sess.pid,
                                            sess.stream_id,
                                        ));
                                        let current_label = assigned
                                            .map(|c| c.label())
                                            .unwrap_or("Sin asignar");

                                        egui::ComboBox::from_id_salt(combo_id)
                                            .selected_text(
                                                RichText::new(current_label).color(badge_color),
                                            )
                                            .width(135.0)
                                            .show_ui(ui, |ui| {
                                                ui.set_min_width(210.0);
                                                if ui
                                                    .selectable_label(
                                                        assigned.is_none(),
                                                        "Sin asignar",
                                                    )
                                                    .clicked()
                                                {
                                                    let prev_had_device = assigned
                                                        .and_then(|c| {
                                                            cfg.channel(c).output_device.as_ref()
                                                        })
                                                        .is_some();
                                                    cfg.set_app_assignment(&sess.exe_name, None);
                                                    action.config_changed = true;
                                                    action.routing_changed = true;
                                                    if prev_had_device {
                                                        action.clear_default_overrides = true;
                                                    }
                                                }
                                                for ch in ChannelId::APP_ROUTABLE {
                                                    let rgb = ch.accent_rgb();
                                                    let col =
                                                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                                    let ch_label = match cfg
                                                        .channel(ch)
                                                        .output_device
                                                        .as_deref()
                                                    {
                                                        Some(dev) => format!(
                                                            "{} → {}",
                                                            ch.label(),
                                                            truncate_chars(
                                                                devices.display_label(false, dev),
                                                                18
                                                            )
                                                        ),
                                                        None => ch.label().to_string(),
                                                    };
                                                    if ui
                                                        .selectable_label(
                                                            assigned == Some(ch),
                                                            RichText::new(ch_label).color(col),
                                                        )
                                                        .clicked()
                                                    {
                                                        let target_is_default = cfg
                                                            .channel(ch)
                                                            .output_device
                                                            .is_none();
                                                        let prev_had_device = assigned
                                                            .and_then(|c| {
                                                                cfg.channel(c)
                                                                    .output_device
                                                                    .as_ref()
                                                            })
                                                            .is_some();
                                                        cfg.set_app_assignment(
                                                            &sess.exe_name,
                                                            Some(ch),
                                                        );
                                                        action.config_changed = true;
                                                        action.routing_changed = true;
                                                        if target_is_default && prev_had_device {
                                                            action.clear_default_overrides = true;
                                                        }
                                                    }
                                                }
                                            });
                                    },
                                );
                            });
                            ui.add_space(4.0);
                        }
                    });
            }
        });

    action
}
