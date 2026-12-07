use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, Vec2};

use crate::config::presets::EqPreset;
use crate::config::ChannelId;
use crate::ui::theme::UiTheme;

/// Estado balístico para un vúmetro individual (ataque rápido, caída suave + peak-hold).
#[derive(Debug, Clone, Copy, Default)]
pub struct BallisticMeter {
    pub level: f32,
    pub peak_hold: f32,
    pub hold_timer: f32,
}

impl BallisticMeter {
    /// Actualiza el vúmetro con paso `dt` (segundos) y devuelve `true` si sigue en movimiento.
    pub fn update(&mut self, target: f32, dt: f32) -> bool {
        let clamped = target.clamp(0.0, 1.0);
        let dt = dt.clamp(0.001, 0.1);
        let prev_level = self.level;
        let prev_hold = self.peak_hold;

        if clamped > self.level {
            let k = 1.0 - (-dt * 28.0).exp();
            self.level += (clamped - self.level) * k;
        } else {
            let k = 1.0 - (-dt * 7.5).exp();
            self.level += (clamped - self.level) * k;
            if self.level < 0.002 {
                self.level = 0.0;
            }
        }

        if self.level >= self.peak_hold {
            self.peak_hold = self.level;
            self.hold_timer = 0.45;
        } else if self.hold_timer > 0.0 {
            self.hold_timer = (self.hold_timer - dt).max(0.0);
        } else {
            self.peak_hold = (self.peak_hold - dt * 0.65).max(self.level);
        }

        (self.level - prev_level).abs() > 0.0015
            || (self.peak_hold - prev_hold).abs() > 0.0015
            || self.level > 0.004
    }
}

/// Información de una aplicación actualmente arrastrada entre canales (Drag & Drop nativo).
#[derive(Debug, Clone)]
pub struct DraggedApp {
    pub exe_name: String,
    pub display_name: String,
    pub source_channel: Option<ChannelId>,
}

/// Estado global de animaciones 60 FPS adaptativas.
#[derive(Debug, Clone)]
pub struct UiAnimState {
    pub channel_meters: [BallisticMeter; 6],
    pub mic_raw_meter: BallisticMeter,
    pub mic_proc_meter: BallisticMeter,
    pub mic_vad_smooth: f32,
    pub mic_gr_smooth: f32,
    pub eq_display_gains: [f32; 10],
    pub eq_display_preamp: f32,
    pub eq_last_channel: ChannelId,
    pub dragging_app: Option<DraggedApp>,
}

impl Default for UiAnimState {
    fn default() -> Self {
        Self {
            channel_meters: [BallisticMeter::default(); 6],
            mic_raw_meter: BallisticMeter::default(),
            mic_proc_meter: BallisticMeter::default(),
            mic_vad_smooth: 0.0,
            mic_gr_smooth: 0.0,
            eq_display_gains: [0.0; 10],
            eq_display_preamp: 0.0,
            eq_last_channel: ChannelId::Game,
            dragging_app: None,
        }
    }
}

impl UiAnimState {
    pub fn channel_index(ch: ChannelId) -> usize {
        match ch {
            ChannelId::Master => 0,
            ChannelId::Game => 1,
            ChannelId::Chat => 2,
            ChannelId::Media => 3,
            ChannelId::Aux => 4,
            ChannelId::Mic => 5,
        }
    }

    pub fn update_eq_morph(&mut self, ch: ChannelId, preset: &EqPreset, bypass: bool, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.1);
        let k = 1.0 - (-dt * 16.0).exp();
        let mut moving = false;

        if self.eq_last_channel != ch {
            self.eq_last_channel = ch;
            moving = true;
        }

        let target_preamp = if bypass { 0.0 } else { preset.preamp_db };
        let dp = target_preamp - self.eq_display_preamp;
        if dp.abs() > 0.02 {
            self.eq_display_preamp += dp * k;
            moving = true;
        } else {
            self.eq_display_preamp = target_preamp;
        }

        for i in 0..10 {
            let target_g = if bypass { 0.0 } else { preset.bands[i].gain_db };
            let diff = target_g - self.eq_display_gains[i];
            if diff.abs() > 0.02 {
                self.eq_display_gains[i] += diff * k;
                moving = true;
            } else {
                self.eq_display_gains[i] = target_g;
            }
        }
        moving
    }
}

/// Fader vertical táctil estilo consola de hardware (doble clic = 100%, rueda = ±2%).
pub fn hardware_fader(
    ui: &mut Ui,
    value: &mut f32,
    height: f32,
    accent: Color32,
    muted: bool,
    theme: UiTheme,
) -> Response {
    let size = Vec2::new(36.0, height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if response.double_clicked() {
        if (*value - 1.0).abs() > 0.001 {
            *value = 1.0;
            response.mark_changed();
        }
    } else if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let track_top = rect.min.y + 10.0;
            let track_bottom = rect.max.y - 10.0;
            let norm = 1.0 - ((pos.y - track_top) / (track_bottom - track_top)).clamp(0.0, 1.0);
            if (*value - norm).abs() > 0.0005 {
                *value = norm;
                response.mark_changed();
            }
        }
    } else if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 {
            let step = (scroll_y.signum()) * 0.02;
            let next = (*value + step).clamp(0.0, 1.0);
            if (*value - next).abs() > 0.0005 {
                *value = next;
                response.mark_changed();
            }
        }
    }

    let p = ui.painter();
    let track_w = 8.0;
    let track_rect = Rect::from_center_size(rect.center(), Vec2::new(track_w, height - 20.0));

    // Marcas sutiles de escala (0%, 25%, 50%, 75%, 100%)
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let y = egui::lerp(track_rect.max.y..=track_rect.min.y, t);
        let tick_col = UiTheme::with_alpha(theme.text_muted, if step == 2 { 110 } else { 55 });
        p.line_segment(
            [Pos2::new(track_rect.min.x - 5.0, y), Pos2::new(track_rect.min.x - 2.0, y)],
            Stroke::new(1.0_f32, tick_col),
        );
        p.line_segment(
            [Pos2::new(track_rect.max.x + 2.0, y), Pos2::new(track_rect.max.x + 5.0, y)],
            Stroke::new(1.0_f32, tick_col),
        );
    }

    p.rect_filled(track_rect, 4.0, theme.bg_well);
    p.rect_stroke(track_rect, 4.0, Stroke::new(1.0_f32, theme.border_subtle));

    let v = value.clamp(0.0, 1.0);
    let knob_y = egui::lerp(track_rect.max.y..=track_rect.min.y, v);
    let active_col = if muted {
        UiTheme::with_alpha(accent, 75)
    } else {
        accent
    };

    if v > 0.005 {
        let active_rect = Rect::from_min_max(
            Pos2::new(track_rect.min.x + 1.0, knob_y),
            Pos2::new(track_rect.max.x - 1.0, track_rect.max.y - 1.0),
        );
        if !muted && theme.glow_alpha > 0 {
            let glow_rect = active_rect.expand2(Vec2::new(2.0, 0.0));
            p.rect_filled(
                glow_rect,
                4.0,
                UiTheme::with_alpha(accent, theme.glow_alpha),
            );
        }
        p.rect_filled(active_rect, 3.0, active_col);
    }

    // Fader cap estilo aluminio cepillado
    let hovered = response.hovered() || response.dragged();
    let cap_size = if response.dragged() {
        Vec2::new(30.0, 17.0)
    } else {
        Vec2::new(28.0, 15.0)
    };
    let knob_rect = Rect::from_center_size(Pos2::new(rect.center().x, knob_y), cap_size);

    // Sombra suave bajo el cap
    p.rect_filled(
        knob_rect.translate(Vec2::new(0.0, 2.0)),
        4.0,
        Color32::from_black_alpha(120),
    );

    let cap_bg = if hovered {
        Color32::from_rgb(241, 245, 249)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    p.rect_filled(knob_rect, 3.5, cap_bg);
    // Borde superior iluminado + borde exterior
    p.rect_stroke(
        knob_rect,
        3.5,
        Stroke::new(
            1.0_f32,
            if hovered {
                active_col
            } else {
                Color32::from_rgb(51, 65, 85)
            },
        ),
    );
    // Ranura táctil central
    p.line_segment(
        [
            Pos2::new(knob_rect.min.x + 5.0, knob_rect.center().y),
            Pos2::new(knob_rect.max.x - 5.0, knob_rect.center().y),
        ],
        Stroke::new(1.8_f32, Color32::from_rgb(24, 32, 48)),
    );

    response
}

/// Vúmetro vertical LED segmentado con indicador de Peak-Hold blanco.
pub fn segmented_led_vu(
    ui: &mut Ui,
    meter: BallisticMeter,
    width: f32,
    height: f32,
    accent: Color32,
    muted: bool,
    theme: UiTheme,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, theme.bg_well);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, theme.border_subtle));

    let inner = rect.shrink(2.0);
    let segments: usize = ((height / 5.5).round() as usize).clamp(14, 32);
    let gap = 1.5;
    let seg_h = (inner.height() - gap * (segments as f32 - 1.0)) / segments as f32;
    let lvl = if muted { 0.0 } else { meter.level.clamp(0.0, 1.0) };
    let hold = if muted {
        0.0
    } else {
        meter.peak_hold.clamp(0.0, 1.0)
    };
    let lit_count = (lvl * segments as f32).round() as usize;
    let hold_idx = if hold > 0.02 {
        Some(((hold * segments as f32).floor() as usize).min(segments - 1))
    } else {
        None
    };

    for i in 0..segments {
        let frac = (i as f32 + 0.5) / segments as f32;
        let y_max = inner.max.y - (i as f32) * (seg_h + gap);
        let y_min = y_max - seg_h;
        let seg_rect = Rect::from_min_max(Pos2::new(inner.min.x, y_min), Pos2::new(inner.max.x, y_max));

        let seg_col = if frac > 0.88 {
            theme.accent_red
        } else if frac > 0.72 {
            theme.accent_amber
        } else {
            accent
        };

        if hold_idx == Some(i) && i >= lit_count {
            p.rect_filled(seg_rect, 1.2, Color32::WHITE);
        } else if i < lit_count {
            p.rect_filled(seg_rect, 1.2, seg_col);
        } else {
            p.rect_filled(seg_rect, 1.2, UiTheme::with_alpha(seg_col, 24));
        }
    }
}

/// Medidor horizontal dBFS [-60..0] con línea interactiva opcional del umbral de Noise Gate.
pub fn draw_db_meter_with_threshold(
    ui: &mut Ui,
    meter: BallisticMeter,
    size: Vec2,
    accent: Color32,
    gate_threshold_db: Option<&mut f32>,
    theme: UiTheme,
) -> bool {
    let sense = if gate_threshold_db.is_some() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let mut threshold_changed = false;

    let norm = meter.level.clamp(0.0, 1.0);
    let peak_hold_norm = meter.peak_hold.clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect_filled(rect, 5.0, theme.bg_well);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0_f32, theme.border_subtle));

    let inner = rect.shrink(2.0);
    let segments: usize = 36;
    let gap = 1.5;
    let seg_w = (inner.width() - gap * (segments as f32 - 1.0)) / segments as f32;
    let lit = (norm * segments as f32).round() as usize;

    for i in 0..segments {
        let frac = (i as f32 + 0.5) / segments as f32;
        let x0 = inner.min.x + (i as f32) * (seg_w + gap);
        let seg_rect = Rect::from_min_max(Pos2::new(x0, inner.min.y), Pos2::new(x0 + seg_w, inner.max.y));
        let col = if frac > 0.92 {
            theme.accent_red
        } else if frac > 0.78 {
            theme.accent_amber
        } else {
            accent
        };
        if i < lit {
            p.rect_filled(seg_rect, 1.5, col);
        } else {
            p.rect_filled(seg_rect, 1.5, UiTheme::with_alpha(col, 24));
        }
    }

    // Marcador de peak-hold
    if peak_hold_norm > 0.02 {
        let px = egui::lerp(inner.min.x..=inner.max.x, peak_hold_norm.clamp(0.0, 1.0));
        p.line_segment(
            [Pos2::new(px, inner.min.y), Pos2::new(px, inner.max.y)],
            Stroke::new(2.0_f32, Color32::WHITE),
        );
    }

    // Línea arrastrable del umbral del Noise Gate superpuesta sobre el vúmetro
    if let Some(thresh_db) = gate_threshold_db {
        if response.dragged() || response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                let t = ((pos.x - inner.min.x) / inner.width()).clamp(0.0, 1.0);
                let new_db = (-60.0 + t * 50.0).clamp(-60.0, -10.0);
                let snapped = (new_db * 2.0).round() / 2.0;
                if (*thresh_db - snapped).abs() > 0.1 {
                    *thresh_db = snapped;
                    threshold_changed = true;
                }
            }
        }

        let t_norm = ((*thresh_db).clamp(-60.0, 0.0) + 60.0) / 60.0;
        let gx = egui::lerp(inner.min.x..=inner.max.x, t_norm.clamp(0.0, 1.0));
        p.line_segment(
            [Pos2::new(gx, rect.min.y - 1.0), Pos2::new(gx, rect.max.y + 1.0)],
            Stroke::new(2.2_f32, theme.accent_primary),
        );
        let tag_rect = Rect::from_min_size(Pos2::new((gx + 3.0).min(rect.max.x - 36.0), rect.min.y + 1.0), Vec2::new(34.0, 12.0));
        p.rect_filled(tag_rect, 2.5, theme.accent_primary);
        p.text(
            tag_rect.center(),
            Align2::CENTER_CENTER,
            "GATE",
            FontId::proportional(8.5),
            Color32::WHITE,
        );
    }

    threshold_changed
}

/// Deslizador ChatMix personalizado con gradiente dual Game <-> Chat y doble clic para centrar.
pub fn draw_chatmix_slider(ui: &mut Ui, value: &mut f32, width: f32, theme: UiTheme) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(120.0), 24.0), Sense::click_and_drag());
    let mut changed = false;

    if response.double_clicked() {
        if value.abs() > 0.001 {
            *value = 0.0;
            changed = true;
        }
    } else if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - (rect.min.x + 11.0)) / (rect.width() - 22.0)).clamp(0.0, 1.0);
            let next = ((t * 2.0 - 1.0) * 100.0).round() / 100.0;
            if (*value - next).abs() > 0.005 {
                *value = next;
                changed = true;
            }
        }
    }

    let p = ui.painter();
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 22.0, 8.0));
    p.rect_filled(track, 4.0, theme.bg_well);

    let game_col = theme.channel_color(ChannelId::Game);
    let chat_col = theme.channel_color(ChannelId::Chat);
    let mid_x = track.center().x;

    // Segmentos izquierdo (Game) y derecho (Chat)
    let left_half = Rect::from_min_max(track.min, Pos2::new(mid_x, track.max.y));
    let right_half = Rect::from_min_max(Pos2::new(mid_x, track.min.y), track.max);
    let game_alpha = if *value <= 0.0 { 190 } else { 70 };
    let chat_alpha = if *value >= 0.0 { 190 } else { 70 };
    p.rect_filled(left_half, Rounding { nw: 4.0, sw: 4.0, ne: 0.0, se: 0.0 }, UiTheme::with_alpha(game_col, game_alpha));
    p.rect_filled(right_half, Rounding { nw: 0.0, sw: 0.0, ne: 4.0, se: 4.0 }, UiTheme::with_alpha(chat_col, chat_alpha));
    p.rect_stroke(track, 4.0, Stroke::new(1.0_f32, theme.border_subtle));

    // Marca central 50/50
    p.line_segment(
        [Pos2::new(mid_x, track.min.y - 3.0), Pos2::new(mid_x, track.max.y + 3.0)],
        Stroke::new(1.5_f32, UiTheme::with_alpha(theme.text_muted, 160)),
    );

    // Thumb circular con halo
    let t = (value.clamp(-1.0, 1.0) + 1.0) * 0.5;
    let thumb_x = egui::lerp(track.min.x..=track.max.x, t);
    let thumb_center = Pos2::new(thumb_x, rect.center().y);
    let thumb_r = if response.hovered() || response.dragged() { 9.5 } else { 8.5 };
    p.circle_filled(
        thumb_center,
        thumb_r + 3.5,
        UiTheme::with_alpha(theme.accent_primary, theme.glow_alpha),
    );
    p.circle_filled(thumb_center, thumb_r, Color32::WHITE);
    p.circle_stroke(thumb_center, thumb_r, Stroke::new(2.5_f32, theme.accent_primary));

    changed
}

/// Identidad visual (color + iniciales/símbolo) determinística por aplicación.
pub fn app_visual_identity(exe_name: &str, display_name: &str) -> (Color32, String) {
    let low = exe_name.to_lowercase();
    let disp_low = display_name.to_lowercase();
    let probe = if low.is_empty() { &disp_low } else { &low };

    if probe.contains("discord") {
        return (Color32::from_rgb(88, 101, 242), "DC".to_string());
    }
    if probe.contains("spotify") {
        return (Color32::from_rgb(30, 215, 96), "SP".to_string());
    }
    if probe.contains("brave") {
        return (Color32::from_rgb(251, 84, 43), "BR".to_string());
    }
    if probe.contains("chrome") || probe.contains("chromium") {
        return (Color32::from_rgb(66, 133, 244), "CH".to_string());
    }
    if probe.contains("firefox") || probe.contains("zen") {
        return (Color32::from_rgb(255, 113, 57), "FF".to_string());
    }
    if probe.contains("steam") {
        return (Color32::from_rgb(42, 130, 218), "ST".to_string());
    }
    if probe.contains("valorant") {
        return (Color32::from_rgb(255, 70, 85), "VL".to_string());
    }
    if probe.contains("cs2") || probe.contains("csgo") {
        return (Color32::from_rgb(234, 179, 8), "CS".to_string());
    }
    if probe.contains("obs") {
        return (Color32::from_rgb(100, 116, 139), "OB".to_string());
    }
    if probe.contains("vlc") {
        return (Color32::from_rgb(249, 115, 22), "VL".to_string());
    }
    if probe.contains("telegram") {
        return (Color32::from_rgb(41, 182, 246), "TG".to_string());
    }
    if probe.contains("teamspeak") || probe.contains("ts3") {
        return (Color32::from_rgb(56, 142, 218), "TS".to_string());
    }
    if probe.contains("minecraft") || probe.contains("java") {
        return (Color32::from_rgb(74, 222, 128), "MC".to_string());
    }
    if probe.contains("sistema") || probe.contains("system") {
        return (Color32::from_rgb(148, 163, 184), "OS".to_string());
    }

    // Hash determinístico para apps desconocidas -> paleta viva y legible
    let palette = [
        Color32::from_rgb(56, 189, 248),
        Color32::from_rgb(168, 85, 247),
        Color32::from_rgb(52, 211, 153),
        Color32::from_rgb(244, 114, 182),
        Color32::from_rgb(251, 146, 60),
        Color32::from_rgb(96, 165, 250),
    ];
    let hash = probe
        .bytes()
        .fold(0_usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    let color = palette[hash % palette.len()];

    let label_src = if !display_name.trim().is_empty() {
        display_name.trim()
    } else {
        exe_name.trim()
    };
    let initials: String = label_src
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let initials = if initials.is_empty() {
        "AP".to_string()
    } else {
        initials
    };
    (color, initials)
}

/// Dibuja un ícono/badge cuadrado redondeado nítido para una app (usado en vista completa y compacta).
pub fn paint_app_icon_at(
    painter: &egui::Painter,
    rect: Rect,
    exe_name: &str,
    display_name: &str,
    is_active: bool,
    hovered: bool,
) {
    let (bg, initials) = app_visual_identity(exe_name, display_name);
    let rounding = (rect.width() * 0.28).clamp(4.0, 9.0);

    if hovered {
        painter.rect_filled(rect.expand(2.0), rounding + 1.5, UiTheme::with_alpha(bg, 75));
    }
    painter.rect_filled(rect, rounding, UiTheme::with_alpha(bg, 225));
    painter.rect_stroke(
        rect,
        rounding,
        Stroke::new(
            if hovered { 1.6_f32 } else { 1.0_f32 },
            if hovered {
                Color32::WHITE
            } else {
                UiTheme::with_alpha(Color32::WHITE, 65)
            },
        ),
    );

    let font_size = (rect.height() * 0.42).clamp(8.5, 13.0);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials,
        FontId::proportional(font_size),
        Color32::WHITE,
    );

    if is_active {
        let dot_pos = Pos2::new(rect.max.x - 2.5, rect.min.y + 2.5);
        painter.circle_filled(dot_pos, 3.3, Color32::from_rgb(10, 14, 22));
        painter.circle_filled(dot_pos, 2.3, Color32::from_rgb(52, 211, 153));
    }
}

/// Mini vista previa de la curva EQ (sparkline) para mostrar directamente en el strip del canal.
pub fn draw_mini_eq_sparkline(
    ui: &mut Ui,
    preset: &EqPreset,
    bypass: bool,
    accent: Color32,
    width: f32,
    height: f32,
    theme: UiTheme,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let p = ui.painter();
    let bg = if response.hovered() {
        theme.bg_card_hover
    } else {
        theme.bg_well
    };
    let active = !bypass && preset.bands.iter().any(|b| b.gain_db.abs() > 0.1);
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(
        rect,
        5.0,
        Stroke::new(
            1.0_f32,
            if response.hovered() || active {
                UiTheme::with_alpha(accent, if response.hovered() { 230 } else { 130 })
            } else {
                theme.border_subtle
            },
        ),
    );

    let inner = rect.shrink2(Vec2::new(5.0, 4.0));
    let mid_y = inner.center().y;
    p.line_segment(
        [Pos2::new(inner.min.x, mid_y), Pos2::new(inner.max.x, mid_y)],
        Stroke::new(0.8_f32, UiTheme::with_alpha(theme.text_muted, 65)),
    );

    let pts: Vec<Pos2> = (0..10)
        .map(|i| {
            let x = egui::lerp(inner.min.x..=inner.max.x, i as f32 / 9.0);
            let g = if bypass {
                0.0
            } else {
                preset.bands[i].gain_db.clamp(-12.0, 12.0)
            };
            let y = mid_y - (g / 12.0) * (inner.height() * 0.45);
            Pos2::new(x, y)
        })
        .collect();

    let stroke_col = if bypass {
        theme.text_muted
    } else if active {
        accent
    } else {
        UiTheme::with_alpha(theme.text_muted, 170)
    };
    p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, stroke_col)));

    response
}

/// Dibuja el ícono de marca GallaSeries GG en la barra superior.
pub fn draw_brand_badge(ui: &mut Ui, theme: UiTheme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 7.0, theme.bg_well);
    p.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.3_f32, UiTheme::with_alpha(theme.accent_primary, 190)),
    );

    let bars = [
        (0.22, 0.36, theme.channel_color(ChannelId::Game)),
        (0.41, 0.66, Color32::WHITE),
        (0.60, 0.48, theme.accent_primary),
        (0.79, 0.72, theme.accent_primary),
    ];
    for (fx, fh, col) in bars {
        let cx = rect.min.x + rect.width() * fx;
        let h = rect.height() * fh;
        let b_rect = Rect::from_center_size(Pos2::new(cx, rect.center().y), Vec2::new(2.8, h));
        p.rect_filled(b_rect, 1.4, col);
    }
}

/// Dibuja un punto de estado vectorial sólido (evita glifos Unicode faltantes).
pub fn draw_status_dot(ui: &mut Ui, color: Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.0 + 4.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowControlKind {
    Minimize,
    Maximize { is_maximized: bool },
    Close,
    Refresh,
}

/// Botón de control de ventana vectorial nítido (sin depender de fuentes Unicode).
pub fn window_control_button(
    ui: &mut Ui,
    kind: WindowControlKind,
    theme: UiTheme,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();

    let (bg, fg, border) = match kind {
        WindowControlKind::Close => {
            if hovered {
                (
                    Color32::from_rgb(220, 38, 38),
                    Color32::WHITE,
                    Color32::from_rgb(248, 113, 113),
                )
            } else {
                (theme.bg_well, theme.text_muted, theme.border_subtle)
            }
        }
        WindowControlKind::Minimize | WindowControlKind::Maximize { .. } => {
            if hovered {
                (theme.bg_card_hover, Color32::WHITE, theme.border_strong)
            } else {
                (theme.bg_well, theme.text_muted, theme.border_subtle)
            }
        }
        WindowControlKind::Refresh => {
            if hovered {
                (
                    theme.bg_card_hover,
                    theme.accent_primary,
                    theme.border_strong,
                )
            } else {
                (theme.bg_well, theme.text_muted, theme.border_subtle)
            }
        }
    };

    p.rect_filled(rect, 6.0, bg);
    p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, border));

    let c = rect.center();
    let stroke = Stroke::new(1.5_f32, fg);
    match kind {
        WindowControlKind::Minimize => {
            p.line_segment([Pos2::new(c.x - 5.0, c.y + 2.0), Pos2::new(c.x + 5.0, c.y + 2.0)], stroke);
        }
        WindowControlKind::Maximize { is_maximized } => {
            if is_maximized {
                let back = Rect::from_center_size(c + Vec2::new(1.5, -1.5), Vec2::splat(7.5));
                let front = Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(7.5));
                p.rect_stroke(back, 1.2, stroke);
                p.rect_filled(front, 1.2, bg);
                p.rect_stroke(front, 1.2, stroke);
            } else {
                let sq = Rect::from_center_size(c, Vec2::splat(9.0));
                p.rect_stroke(sq, 1.5, stroke);
            }
        }
        WindowControlKind::Close => {
            p.line_segment([Pos2::new(c.x - 4.2, c.y - 4.2), Pos2::new(c.x + 4.2, c.y + 4.2)], stroke);
            p.line_segment([Pos2::new(c.x + 4.2, c.y - 4.2), Pos2::new(c.x - 4.2, c.y + 4.2)], stroke);
        }
        WindowControlKind::Refresh => {
            // Arco circular limpio + flecha
            let r = 4.6_f32;
            let mut pts = Vec::with_capacity(14);
            for i in 0..=12 {
                let ang = -0.35 + (i as f32 / 12.0) * 4.85;
                pts.push(Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin()));
            }
            p.add(egui::Shape::line(pts, stroke));
            let tip = Pos2::new(c.x + r * (-0.35_f32).cos(), c.y + r * (-0.35_f32).sin());
            p.line_segment([tip, tip + Vec2::new(-3.2, -0.8)], stroke);
            p.line_segment([tip, tip + Vec2::new(-0.5, -3.2)], stroke);
        }
    }

    resp.on_hover_text(tooltip)
}
