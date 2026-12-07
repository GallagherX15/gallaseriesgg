use egui::{Align2, Color32, FontId, LayerId, Order, Pos2, Rect, RichText, Rounding, Sense, Stroke, Ui, Vec2};

use crate::audio::devices::DeviceList;
use crate::audio::sessions::{AudioAppSession, SessionSnapshot};
use crate::config::{AppConfig, ChannelId};
use crate::ui::theme::UiTheme;
use crate::ui::widgets::{
    draw_chatmix_slider, draw_mini_eq_sparkline, hardware_fader, paint_app_icon_at,
    segmented_led_vu, DraggedApp, UiAnimState,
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

fn apply_app_assignment(
    cfg: &mut AppConfig,
    exe_name: &str,
    target_ch: Option<ChannelId>,
    action: &mut MixerUiAction,
) {
    let current = cfg.resolve_app_assignment(exe_name);
    if current == target_ch {
        return;
    }
    let prev_had_device = current
        .and_then(|c| cfg.channel(c).output_device.as_ref())
        .is_some();
    let target_is_default = target_ch
        .map(|c| cfg.channel(c).output_device.is_none())
        .unwrap_or(true);

    cfg.set_app_assignment(exe_name, target_ch);
    action.config_changed = true;
    action.routing_changed = true;
    if target_is_default && prev_had_device {
        action.clear_default_overrides = true;
    }
}

pub fn render_mixer_tab(
    ui: &mut Ui,
    cfg: &mut AppConfig,
    snap: &SessionSnapshot,
    devices: &DeviceList,
    anim: &mut UiAnimState,
    theme: UiTheme,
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

    let compact = cfg.compact_mode;
    let pointer_pos = ui.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
    let pointer_down = ui.input(|i| i.pointer.primary_down());

    // Pre-resolver asignación por sesión una sola vez por frame (evita repetir lookups en cada columna)
    let resolved_sessions: Vec<(&AudioAppSession, Option<ChannelId>)> = snap
        .sessions
        .iter()
        .map(|s| (s, cfg.resolve_app_assignment(&s.exe_name)))
        .collect();

    // 1. Barra ChatMix (Balance rápido Game <-> Chat)
    theme.card_frame(if compact { 8.0 } else { 11.0 }, None).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("CHATMIX")
                    .strong()
                    .size(12.5)
                    .color(theme.accent_primary),
            );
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
                RichText::new(format!("Game {game_pct}%  •  Chat {chat_pct}%"))
                    .monospace()
                    .size(11.5)
                    .color(theme.text_muted),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("50/50").size(11.0).color(theme.text_primary),
                        )
                        .fill(theme.bg_well)
                        .rounding(5.0),
                    )
                    .on_hover_text("Centrar balance Game/Chat (también doble clic en la barra)")
                    .clicked()
                {
                    cfg.chat_mix = 0.0;
                    action.config_changed = true;
                }
                if !compact {
                    ui.label(
                        RichText::new(format!(
                            "Atajos: {} / {}",
                            cfg.hotkeys.chatmix_game, cfg.hotkeys.chatmix_chat
                        ))
                        .size(10.5)
                        .color(theme.text_muted),
                    );
                }
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("GAME")
                    .strong()
                    .size(11.5)
                    .color(theme.channel_color(ChannelId::Game)),
            );
            let slider_w = (ui.available_width() - 48.0).max(120.0);
            if draw_chatmix_slider(ui, &mut cfg.chat_mix, slider_w, theme) {
                action.config_changed = true;
            }
            ui.label(
                RichText::new("CHAT")
                    .strong()
                    .size(11.5)
                    .color(theme.channel_color(ChannelId::Chat)),
            );
        });
    });

    ui.add_space(if compact { 8.0 } else { 10.0 });

    // 2. Consola de 6 canales con Drop Zones nativas para Drag & Drop de apps
    let mut drop_zones: Vec<(Option<ChannelId>, Rect)> = Vec::with_capacity(5);
    let mut deferred_assign: Option<(String, Option<ChannelId>)> = None;

    ui.columns(6, |cols| {
        for (idx, ch) in ChannelId::ALL.iter().copied().enumerate() {
            let ui = &mut cols[idx];
            let accent = theme.channel_color(ch);
            let is_routable = ChannelId::APP_ROUTABLE.contains(&ch);
            let is_muted = cfg.channel(ch).muted;
            let meter = anim.channel_meters[UiAnimState::channel_index(ch)];

            let channel_apps: Vec<&AudioAppSession> = if is_routable {
                resolved_sessions
                    .iter()
                    .filter(|(_, assigned)| *assigned == Some(ch))
                    .map(|(s, _)| *s)
                    .collect()
            } else {
                Vec::new()
            };

            let border_col = if is_muted {
                Some(theme.accent_red)
            } else {
                None
            };

            let frame_resp = theme
                .card_frame(if compact { 7.0 } else { 9.0 }, border_col)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        // Cabecera del canal
                        ui.label(
                            RichText::new(if compact { ch.short_label() } else { ch.label() })
                                .strong()
                                .size(if compact { 12.5 } else { 13.5 })
                                .color(accent),
                        );

                        let sub_txt = match ch {
                            ChannelId::Master => "Salida global".to_string(),
                            ChannelId::Mic => {
                                if cfg.mic.rnnoise_enabled {
                                    "RNNoise IA".to_string()
                                } else {
                                    "Entrada DSP".to_string()
                                }
                            }
                            _ => {
                                let c = channel_apps.len();
                                if c == 1 {
                                    "1 app".to_string()
                                } else {
                                    format!("{c} apps")
                                }
                            }
                        };
                        ui.label(RichText::new(sub_txt).size(10.5).color(theme.text_muted));

                        ui.add_space(4.0);

                        // Selector de dispositivo por pista
                        render_channel_device_picker(
                            ui,
                            ch,
                            cfg,
                            snap,
                            devices,
                            accent,
                            theme,
                            compact,
                            &mut action,
                        );

                        ui.add_space(6.0);

                        // Fader táctil + Vúmetro LED segmentado con peak-hold
                        let fader_h = if compact { 118.0 } else { 138.0 };
                        let state = cfg.channel_mut(ch);
                        ui.horizontal(|ui| {
                            ui.add_space((ui.available_width() - 54.0).max(0.0) * 0.5);
                            if hardware_fader(ui, &mut state.volume, fader_h, accent, state.muted, theme)
                                .changed()
                            {
                                action.config_changed = true;
                                if ch == ChannelId::Master {
                                    action.master_changed = true;
                                } else if ch == ChannelId::Mic {
                                    action.mic_changed = true;
                                }
                            }
                            ui.add_space(5.0);
                            segmented_led_vu(ui, meter, 11.0, fader_h, accent, state.muted, theme);
                        });

                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(format!("{:.0}%", state.volume * 100.0))
                                .strong()
                                .monospace()
                                .size(12.5)
                                .color(if state.muted {
                                    theme.text_muted
                                } else {
                                    theme.text_primary
                                }),
                        );

                        ui.add_space(4.0);
                        let mute_btn = egui::Button::new(
                            RichText::new(if state.muted { "MUTE" } else { "Silenciar" })
                                .strong()
                                .size(11.0)
                                .color(if state.muted {
                                    Color32::WHITE
                                } else {
                                    theme.text_primary
                                }),
                        )
                        .fill(if state.muted {
                            Color32::from_rgb(190, 32, 42)
                        } else {
                            theme.bg_well
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if state.muted {
                                theme.accent_red
                            } else {
                                theme.border_subtle
                            },
                        ))
                        .rounding(6.0)
                        .min_size(Vec2::new(ui.available_width(), 24.0));

                        if ui.add(mute_btn).clicked() {
                            state.muted = !state.muted;
                            action.config_changed = true;
                            if ch == ChannelId::Master {
                                action.master_changed = true;
                            } else if ch == ChannelId::Mic {
                                action.mic_changed = true;
                            }
                        }

                        // Botón sparkline EQ
                        ui.add_space(4.0);
                        if ch != ChannelId::Master {
                            let eq_resp = draw_mini_eq_sparkline(
                                ui,
                                &state.eq.current,
                                state.eq.bypass,
                                accent,
                                ui.available_width(),
                                22.0,
                                theme,
                            );
                            let eq_tip = format!(
                                "Abrir EQ de {} ({})",
                                ch.label(),
                                if state.eq.bypass {
                                    "Bypass"
                                } else {
                                    state.eq.active_preset_name.as_str()
                                }
                            );
                            if eq_resp.on_hover_text(eq_tip).clicked() {
                                action.open_eq_for_channel = Some(ch);
                            }
                        } else {
                            ui.add_space(22.0);
                        }

                        // Zona integrada de apps asignadas (altura fija uniforme en los 6 canales)
                        ui.add_space(6.0);
                        if is_routable {
                            render_channel_app_dock(
                                ui,
                                ch,
                                &channel_apps,
                                compact,
                                accent,
                                theme,
                                anim,
                                &mut deferred_assign,
                            );
                        } else {
                            let dock_h = if compact { 44.0 } else { 76.0 };
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), dock_h),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(rect, 6.0, UiTheme::with_alpha(theme.bg_well, 140));
                            p.rect_stroke(
                                rect,
                                6.0,
                                Stroke::new(1.0_f32, UiTheme::with_alpha(theme.border_subtle, 140)),
                            );
                            let info = if ch == ChannelId::Master {
                                "Bus Principal"
                            } else {
                                "Cadena Vocal"
                            };
                            p.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                info,
                                FontId::proportional(10.5),
                                UiTheme::with_alpha(theme.text_muted, 160),
                            );
                        }
                    });
                });

            // Pintar línea luminosa superior del canal + resaltado si estamos arrastrando encima
            let card_rect = frame_resp.response.rect;
            let p = ui.painter();
            let top_bar = Rect::from_min_max(
                Pos2::new(card_rect.min.x + 8.0, card_rect.min.y + 0.5),
                Pos2::new(card_rect.max.x - 8.0, card_rect.min.y + 3.0),
            );
            p.rect_filled(
                top_bar,
                1.5,
                if is_muted {
                    UiTheme::with_alpha(accent, 75)
                } else {
                    accent
                },
            );

            if is_routable {
                drop_zones.push((Some(ch), card_rect));
                if let Some(ref drag) = anim.dragging_app {
                    let is_hovered = pointer_pos.is_some_and(|pos| card_rect.contains(pos));
                    if is_hovered && drag.source_channel != Some(ch) {
                        p.rect_filled(
                            card_rect,
                            Rounding::same(theme.card_rounding),
                            UiTheme::with_alpha(accent, 34),
                        );
                        p.rect_stroke(
                            card_rect,
                            Rounding::same(theme.card_rounding),
                            Stroke::new(2.2_f32, accent),
                        );
                        let badge = Rect::from_center_size(
                            Pos2::new(card_rect.center().x, card_rect.max.y - 16.0),
                            Vec2::new((card_rect.width() - 16.0).max(70.0), 20.0),
                        );
                        p.rect_filled(badge, 5.0, accent);
                        p.text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            format!("Soltar en {}", ch.short_label()),
                            FontId::proportional(10.5),
                            Color32::from_rgb(10, 12, 18),
                        );
                    } else if drag.source_channel != Some(ch) {
                        p.rect_stroke(
                            card_rect,
                            Rounding::same(theme.card_rounding),
                            Stroke::new(1.2_f32, UiTheme::with_alpha(accent, 110)),
                        );
                    }
                }
            }
        }
    });

    ui.add_space(if compact { 8.0 } else { 10.0 });

    // 3. Bandeja de aplicaciones (En Compacto: solo iconos sin asignar + drop para desasignar;
    //    En Completo: tarjetas con nombre, filtro y nivel + arrastre libre entre canales)
    let unassigned_sessions: Vec<&AudioAppSession> = resolved_sessions
        .iter()
        .filter(|(_, ch)| ch.is_none())
        .map(|(s, _)| *s)
        .collect();

    let dock_frame = theme
        .card_frame(if compact { 8.0 } else { 11.0 }, None)
        .show(ui, |ui| {
            if compact {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Sin asignar:")
                            .strong()
                            .size(11.5)
                            .color(theme.text_muted),
                    );
                    if unassigned_sessions.is_empty() {
                        let hint = if anim.dragging_app.is_some() {
                            "Suelta aquí para quitar del canal"
                        } else {
                            "Arrastra los íconos entre canales o suelta aquí para desasignar"
                        };
                        ui.label(RichText::new(hint).size(11.0).color(theme.text_muted));
                    } else {
                        for sess in &unassigned_sessions {
                            render_compact_draggable_icon(
                                ui,
                                sess,
                                None,
                                theme,
                                anim,
                                &mut deferred_assign,
                            );
                        }
                    }
                });
            } else {
                // Vista completa: cabecera + filtro + apps arrastrables
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Aplicaciones detectadas — Arrastra a cualquier canal")
                            .strong()
                            .size(13.5)
                            .color(theme.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{} sesiones", snap.sessions.len()))
                            .size(11.5)
                            .color(theme.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::TextEdit::singleline(app_filter)
                                .hint_text("Filtrar app...")
                                .desired_width(185.0),
                        );
                    });
                });

                if let Some(err) = &snap.last_error {
                    ui.label(RichText::new(format!("Aviso audio: {err}")).size(11.5).color(theme.accent_primary));
                }
                if !snap.routing_supported {
                    ui.label(
                        RichText::new("Aviso: el enrutamiento por dispositivo no está disponible en este sistema.")
                            .size(11.0)
                            .color(theme.accent_amber),
                    );
                }
                if let Some(r_status) = &snap.routing_status {
                    ui.label(RichText::new(format!("Ruteo: {r_status}")).size(11.0).color(theme.accent_amber));
                }

                ui.add_space(6.0);

                if snap.sessions.is_empty() {
                    ui.label(
                        RichText::new("No hay aplicaciones reproduciendo audio ahora. Abre un juego, Discord o Spotify y arrástralo hacia Game, Chat, Media o Aux.")
                            .size(12.0)
                            .color(theme.text_muted),
                    );
                } else {
                    let filter_lower = app_filter.trim().to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(190.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (sess, assigned) in &resolved_sessions {
                                if !filter_lower.is_empty()
                                    && !sess.exe_name.contains(&filter_lower)
                                    && !sess.display_name.to_lowercase().contains(&filter_lower)
                                    && !sess.device_name.to_lowercase().contains(&filter_lower)
                                {
                                    continue;
                                }
                                render_full_app_row(
                                    ui,
                                    sess,
                                    *assigned,
                                    theme,
                                    anim,
                                    &mut deferred_assign,
                                );
                                ui.add_space(4.0);
                            }
                        });
                }
            }
        });

    let dock_rect = dock_frame.response.rect;
    drop_zones.push((None, dock_rect));
    if let Some(ref drag) = anim.dragging_app {
        if drag.source_channel.is_some() && pointer_pos.is_some_and(|p| dock_rect.contains(p)) {
            let p = ui.painter();
            p.rect_filled(
                dock_rect,
                Rounding::same(theme.card_rounding),
                UiTheme::with_alpha(theme.text_muted, 28),
            );
            p.rect_stroke(
                dock_rect,
                Rounding::same(theme.card_rounding),
                Stroke::new(2.0_f32, theme.text_muted),
            );
        }
    }

    // Aplicar asignaciones hechas por menú contextual o botones rápidos
    if let Some((exe, target)) = deferred_assign {
        apply_app_assignment(cfg, &exe, target, &mut action);
    }

    // Dibujar fantasma flotante mientras se arrastra y confirmar al soltar
    if let Some(drag) = anim.dragging_app.clone() {
        if let Some(pos) = pointer_pos {
            let hovered_target = drop_zones
                .iter()
                .find(|(_, r)| r.contains(pos))
                .map(|(ch, _)| *ch);

            if pointer_down {
                let painter = ui.ctx().layer_painter(LayerId::new(
                    Order::Tooltip,
                    egui::Id::new("galla_drag_ghost"),
                ));
                let target_txt = match hovered_target {
                    Some(Some(ch)) if Some(ch) != drag.source_channel => {
                        format!(" → {}", ch.short_label())
                    }
                    Some(None) if drag.source_channel.is_some() => " → Sin asignar".to_string(),
                    _ => String::new(),
                };
                let pill_text = format!("{}{target_txt}", truncate_chars(&drag.display_name, 18));
                let pill_w = (pill_text.len() as f32 * 6.8 + 42.0).clamp(110.0, 240.0);
                let pill_rect =
                    Rect::from_center_size(pos + Vec2::new(14.0, -18.0), Vec2::new(pill_w, 30.0));
                let border_col = match hovered_target {
                    Some(Some(ch)) => theme.channel_color(ch),
                    _ => theme.accent_primary,
                };
                painter.rect_filled(
                    pill_rect.translate(Vec2::new(0.0, 3.0)),
                    8.0,
                    Color32::from_black_alpha(150),
                );
                painter.rect_filled(pill_rect, 8.0, theme.bg_card);
                painter.rect_stroke(pill_rect, 8.0, Stroke::new(1.8_f32, border_col));

                let icon_rect = Rect::from_min_size(
                    Pos2::new(pill_rect.min.x + 5.0, pill_rect.min.y + 4.0),
                    Vec2::new(22.0, 22.0),
                );
                paint_app_icon_at(&painter, icon_rect, &drag.exe_name, &drag.display_name, true, true);
                painter.text(
                    Pos2::new(icon_rect.max.x + 7.0, pill_rect.center().y),
                    Align2::LEFT_CENTER,
                    pill_text,
                    FontId::proportional(11.5),
                    theme.text_primary,
                );
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else {
                // Soltado: aplicar drop si está sobre una zona válida
                if let Some(target) = hovered_target {
                    apply_app_assignment(cfg, &drag.exe_name, target, &mut action);
                }
                anim.dragging_app = None;
            }
        } else if !pointer_down {
            anim.dragging_app = None;
        }
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn render_channel_device_picker(
    ui: &mut Ui,
    ch: ChannelId,
    cfg: &mut AppConfig,
    snap: &SessionSnapshot,
    devices: &DeviceList,
    accent: Color32,
    theme: UiTheme,
    compact: bool,
    action: &mut MixerUiAction,
) {
    let max_chars = if compact { 10 } else { 14 };
    if ch == ChannelId::Master {
        let lbl = if snap.default_output_name.is_empty() {
            "Sistema".to_string()
        } else {
            truncate_chars(
                devices.display_label(false, &snap.default_output_name),
                max_chars,
            )
        };
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 5.0, theme.bg_well);
        p.rect_stroke(rect, 5.0, Stroke::new(1.0_f32, theme.border_subtle));
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            lbl,
            FontId::proportional(10.5),
            theme.text_muted,
        );
        if !snap.default_output_name.is_empty() {
            resp.on_hover_text(format!(
                "Salida predeterminada del sistema:\n{}",
                devices.display_label(false, &snap.default_output_name)
            ));
        }
    } else if ch == ChannelId::Mic {
        let current = cfg.mic.input_device.clone();
        let short_lbl = match current.as_deref() {
            Some(name) => truncate_chars(devices.display_label(true, name), max_chars),
            None => "Predet.".to_string(),
        };
        let hover_txt = match current.as_deref() {
            Some(name) => format!("Micrófono:\n{}", devices.display_label(true, name)),
            None if !snap.default_input_name.is_empty() => format!(
                "Micrófono predeterminado:\n{}",
                devices.display_label(true, &snap.default_input_name)
            ),
            None => "Micrófono predeterminado".to_string(),
        };
        let combo = egui::ComboBox::from_id_salt(("track_dev", ch))
            .selected_text(RichText::new(short_lbl).size(10.5).color(if current.is_some() {
                accent
            } else {
                theme.text_primary
            }))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.set_min_width(250.0);
                if ui
                    .selectable_label(cfg.mic.input_device.is_none(), "Predeterminado del sistema")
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
        combo.response.on_hover_text(hover_txt);
    } else {
        let current = cfg.channel(ch).output_device.clone();
        let short_lbl = match current.as_deref() {
            Some(name) => truncate_chars(devices.display_label(false, name), max_chars),
            None => "Predet.".to_string(),
        };
        let hover_txt = match current.as_deref() {
            Some(name) => format!("Salida {}:\n{}", ch.label(), devices.display_label(false, name)),
            None if !snap.default_output_name.is_empty() => format!(
                "Salida {}:\nPredeterminado ({})",
                ch.label(),
                devices.display_label(false, &snap.default_output_name)
            ),
            None => format!("Salida {}: Predeterminado", ch.label()),
        };
        let combo = egui::ComboBox::from_id_salt(("track_dev", ch))
            .selected_text(RichText::new(short_lbl).size(10.5).color(if current.is_some() {
                accent
            } else {
                theme.text_primary
            }))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.set_min_width(250.0);
                if ui
                    .selectable_label(current.is_none(), "Predeterminado del sistema")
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
                        " [Virtual]"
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
                        cfg.channel_mut(ch).output_device = Some(d.name.clone());
                        action.config_changed = true;
                        action.routing_changed = true;
                    }
                }
            });
        combo.response.on_hover_text(hover_txt);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_channel_app_dock(
    ui: &mut Ui,
    ch: ChannelId,
    apps: &[&AudioAppSession],
    compact: bool,
    accent: Color32,
    theme: UiTheme,
    anim: &mut UiAnimState,
    deferred_assign: &mut Option<(String, Option<ChannelId>)>,
) {
    let dock_h = if compact { 44.0 } else { 76.0 };
    if apps.is_empty() {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), dock_h), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 6.0, theme.bg_well);
        p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, theme.border_subtle));
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Arrastra apps aquí",
            FontId::proportional(10.0),
            UiTheme::with_alpha(theme.text_muted, 145),
        );
        return;
    }

    theme.well_frame(5.0).show(ui, |ui| {
        let inner_h = (dock_h - 10.0).max(28.0);
        ui.set_min_width(ui.available_width());
        ui.set_min_height(inner_h);
        ui.set_max_height(inner_h);

        if compact {
            // Vista compacta: íconos arrastrables + tooltip con nombre al pasar el ratón
            egui::ScrollArea::vertical()
                .id_salt(("ch_apps_compact", ch))
                .max_height(inner_h)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        for sess in apps {
                            render_compact_draggable_icon(
                                ui,
                                sess,
                                Some(ch),
                                theme,
                                anim,
                                deferred_assign,
                            );
                        }
                    });
                });
        } else {
            // Vista completa: chips con ícono + nombre de la app, arrastrables entre canales
            egui::ScrollArea::vertical()
                .id_salt(("ch_apps_scroll", ch))
                .max_height(inner_h)
                .show(ui, |ui| {
                    for sess in apps {
                        render_channel_full_chip(
                            ui,
                            sess,
                            ch,
                            accent,
                            theme,
                            anim,
                            deferred_assign,
                        );
                        ui.add_space(3.0);
                    }
                });
        }
    });
}

fn render_compact_draggable_icon(
    ui: &mut Ui,
    sess: &AudioAppSession,
    source_ch: Option<ChannelId>,
    theme: UiTheme,
    anim: &mut UiAnimState,
    deferred_assign: &mut Option<(String, Option<ChannelId>)>,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click_and_drag());
    let hovered = resp.hovered();
    paint_app_icon_at(
        ui.painter(),
        rect,
        &sess.exe_name,
        &sess.display_name,
        sess.is_active,
        hovered,
    );

    if resp.drag_started() {
        anim.dragging_app = Some(DraggedApp {
            exe_name: sess.exe_name.clone(),
            display_name: sess.display_name.clone(),
            source_channel: source_ch,
        });
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    let sys_tag = if sess.is_system_sounds {
        " [Sistema]"
    } else {
        ""
    };
    let tip = format!(
        "{}{sys_tag}\n{} (PID {}) • {:.0}%{}\nArrastra para mover de canal (clic derecho para menú)",
        sess.display_name,
        sess.exe_name,
        sess.pid,
        sess.volume * 100.0,
        if sess.muted { " [MUTE]" } else { "" }
    );
    let resp = resp.on_hover_text(tip);
    attach_app_context_menu(&resp, &sess.exe_name, source_ch, theme, deferred_assign);
}

fn render_channel_full_chip(
    ui: &mut Ui,
    sess: &AudioAppSession,
    source_ch: ChannelId,
    accent: Color32,
    theme: UiTheme,
    anim: &mut UiAnimState,
    deferred_assign: &mut Option<(String, Option<ChannelId>)>,
) {
    let w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click_and_drag());
    let hovered = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        5.0,
        if hovered {
            theme.bg_card_hover
        } else {
            theme.bg_card
        },
    );
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(
            1.0_f32,
            if hovered {
                accent
            } else {
                theme.border_subtle
            },
        ),
    );

    let icon_rect = Rect::from_min_size(Pos2::new(rect.min.x + 3.0, rect.min.y + 3.0), Vec2::new(18.0, 18.0));
    paint_app_icon_at(p, icon_rect, &sess.exe_name, &sess.display_name, sess.is_active, hovered);

    let max_lbl = ((w - 30.0) / 6.2).clamp(6.0, 18.0) as usize;
    p.text(
        Pos2::new(icon_rect.max.x + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        truncate_chars(&sess.display_name, max_lbl),
        FontId::proportional(11.0),
        theme.text_primary,
    );

    if resp.drag_started() {
        anim.dragging_app = Some(DraggedApp {
            exe_name: sess.exe_name.clone(),
            display_name: sess.display_name.clone(),
            source_channel: Some(source_ch),
        });
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let resp = resp.on_hover_text(format!(
        "{} ({})\nArrastra hacia otro canal para moverla",
        sess.display_name, sess.exe_name
    ));
    attach_app_context_menu(&resp, &sess.exe_name, Some(source_ch), theme, deferred_assign);
}

fn render_full_app_row(
    ui: &mut Ui,
    sess: &AudioAppSession,
    assigned: Option<ChannelId>,
    theme: UiTheme,
    anim: &mut UiAnimState,
    deferred_assign: &mut Option<(String, Option<ChannelId>)>,
) {
    let badge_color = assigned
        .map(|ch| theme.channel_color(ch))
        .unwrap_or(theme.text_muted);

    let row_resp = theme.well_frame(6.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            // Área arrastrable (ícono + nombre + info)
            let drag_w = (ui.available_width() - 320.0).clamp(180.0, 360.0);
            let (drag_rect, drag_resp) =
                ui.allocate_exact_size(Vec2::new(drag_w, 30.0), Sense::click_and_drag());
            let hovered = drag_resp.hovered();
            if hovered {
                ui.painter().rect_filled(
                    drag_rect,
                    6.0,
                    UiTheme::with_alpha(theme.bg_card_hover, 160),
                );
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }

            // Handle visual de arrastre (⋮⋮)
            ui.painter().text(
                Pos2::new(drag_rect.min.x + 6.0, drag_rect.center().y),
                Align2::LEFT_CENTER,
                "::",
                FontId::monospace(12.0),
                UiTheme::with_alpha(theme.text_muted, if hovered { 230 } else { 130 }),
            );

            let icon_rect = Rect::from_min_size(
                Pos2::new(drag_rect.min.x + 22.0, drag_rect.min.y + 2.0),
                Vec2::new(26.0, 26.0),
            );
            paint_app_icon_at(
                ui.painter(),
                icon_rect,
                &sess.exe_name,
                &sess.display_name,
                sess.is_active,
                hovered,
            );

            let text_x = icon_rect.max.x + 8.0;
            ui.painter().text(
                Pos2::new(text_x, drag_rect.min.y + 9.0),
                Align2::LEFT_CENTER,
                truncate_chars(&sess.display_name, 28),
                FontId::proportional(12.5),
                theme.text_primary,
            );
            let dev_part = if sess.device_name.is_empty() {
                String::new()
            } else {
                format!(" • {}", truncate_chars(&sess.device_name, 22))
            };
            ui.painter().text(
                Pos2::new(text_x, drag_rect.max.y - 6.0),
                Align2::LEFT_CENTER,
                format!("{}{dev_part}", sess.exe_name),
                FontId::proportional(10.0),
                theme.text_muted,
            );

            if drag_resp.drag_started() {
                anim.dragging_app = Some(DraggedApp {
                    exe_name: sess.exe_name.clone(),
                    display_name: sess.display_name.clone(),
                    source_channel: assigned,
                });
            }
            let drag_resp = drag_resp.on_hover_text(
                "Arrastra esta aplicación hacia cualquier canal (Game, Chat, Media, Aux)",
            );
            attach_app_context_menu(&drag_resp, &sess.exe_name, assigned, theme, deferred_assign);

            // Mini barra de nivel
            let bar = egui::ProgressBar::new(sess.peak.clamp(0.0, 1.0))
                .desired_width(86.0)
                .fill(badge_color)
                .text(format!(
                    "{:.0}%{}",
                    sess.volume * 100.0,
                    if sess.muted { " M" } else { "" }
                ));
            ui.add(bar);

            // Pills rápidos 1-clic (alternativa instantánea al Drag & Drop)
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if assigned.is_some()
                    && ui
                        .add(
                            egui::Button::new(RichText::new("×").size(11.0).color(theme.text_muted))
                                .fill(theme.bg_card)
                                .rounding(4.0)
                                .min_size(Vec2::new(20.0, 22.0)),
                        )
                        .on_hover_text("Quitar asignación")
                        .clicked()
                {
                    *deferred_assign = Some((sess.exe_name.clone(), None));
                }

                for ch in ChannelId::APP_ROUTABLE.iter().rev().copied() {
                    let ch_col = theme.channel_color(ch);
                    let is_sel = assigned == Some(ch);
                    let btn = egui::Button::new(
                        RichText::new(ch.short_label())
                            .strong()
                            .size(10.5)
                            .color(if is_sel {
                                Color32::from_rgb(9, 11, 16)
                            } else {
                                theme.text_muted
                            }),
                    )
                    .fill(if is_sel { ch_col } else { theme.bg_card })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if is_sel { ch_col } else { theme.border_subtle },
                    ))
                    .rounding(5.0)
                    .min_size(Vec2::new(44.0, 22.0));

                    if ui.add(btn).clicked() {
                        *deferred_assign = Some((sess.exe_name.clone(), Some(ch)));
                    }
                }
            });
        });
    });
    let _ = row_resp;
}

fn attach_app_context_menu(
    resp: &egui::Response,
    exe_name: &str,
    current: Option<ChannelId>,
    theme: UiTheme,
    deferred_assign: &mut Option<(String, Option<ChannelId>)>,
) {
    resp.context_menu(|ui| {
        ui.label(
            RichText::new(format!("Mover {exe_name}"))
                .strong()
                .size(11.5)
                .color(theme.text_primary),
        );
        ui.separator();
        for ch in ChannelId::APP_ROUTABLE {
            let col = theme.channel_color(ch);
            let lbl = if current == Some(ch) {
                format!("✓ {}", ch.label())
            } else {
                format!("→ {}", ch.label())
            };
            if ui.button(RichText::new(lbl).color(col)).clicked() {
                *deferred_assign = Some((exe_name.to_string(), Some(ch)));
                ui.close_menu();
            }
        }
        if current.is_some() {
            ui.separator();
            if ui.button("Quitar del canal (Sin asignar)").clicked() {
                *deferred_assign = Some((exe_name.to_string(), None));
                ui.close_menu();
            }
        }
    });
}
