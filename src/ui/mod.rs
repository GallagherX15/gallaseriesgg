pub mod app;
pub mod eq_view;
pub mod mic_view;
pub mod mixer_view;

use egui::{Color32, Rect, Response, Sense, Stroke, Ui, Vec2};

pub const BG_DARK: Color32 = Color32::from_rgb(13, 16, 23);
pub const BG_PANEL: Color32 = Color32::from_rgb(20, 24, 34);
pub const BG_CARD: Color32 = Color32::from_rgb(26, 31, 44);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 49, 66);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 240, 248);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 174);
pub const ACCENT_ORANGE: Color32 = Color32::from_rgb(255, 110, 64);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_RED: Color32 = Color32::from_rgb(248, 113, 113);

/// Dibuja un medidor de nivel vertical (VU meter) suave en escala normalizada [0.0, 1.0].
pub fn draw_vertical_meter(ui: &mut Ui, level_0_to_1: f32, width: f32, height: f32, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, Color32::from_rgb(14, 17, 24));
    p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, BORDER_SUBTLE));

    let clamped = level_0_to_1.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_h = (rect.height() - 2.0) * clamped;
        let fill_rect = Rect::from_min_max(
            egui::pos2(rect.min.x + 1.0, rect.max.y - 1.0 - fill_h),
            egui::pos2(rect.max.x - 1.0, rect.max.y - 1.0),
        );
        let color = if clamped > 0.90 {
            ACCENT_RED
        } else if clamped > 0.72 {
            Color32::from_rgb(250, 204, 21)
        } else {
            accent
        };
        p.rect_filled(fill_rect, 2.0, color);
    }
}

/// Dibuja un medidor horizontal en dBFS [-60.0 .. 0.0].
pub fn draw_db_meter_bar(ui: &mut Ui, db: f32, width: f32, height: f32, accent: Color32) {
    let norm = ((db.clamp(-60.0, 0.0) + 60.0) / 60.0).clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, Color32::from_rgb(14, 17, 24));
    p.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, BORDER_SUBTLE));

    if norm > 0.005 {
        let fill_w = (rect.width() - 2.0) * norm;
        let fill_rect = Rect::from_min_max(
            egui::pos2(rect.min.x + 1.0, rect.min.y + 1.0),
            egui::pos2(rect.min.x + 1.0 + fill_w, rect.max.y - 1.0),
        );
        let color = if db > -3.0 {
            ACCENT_RED
        } else if db > -12.0 {
            Color32::from_rgb(250, 204, 21)
        } else {
            accent
        };
        p.rect_filled(fill_rect, 3.0, color);
    }
}

/// Fader vertical personalizado estilo consola de audio.
pub fn vertical_fader(ui: &mut Ui, value: &mut f32, height: f32, accent: Color32) -> Response {
    let size = Vec2::new(34.0, height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let norm = 1.0 - ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            if (*value - norm).abs() > 0.0005 {
                *value = norm;
                response.mark_changed();
            }
        }
    }

    let p = ui.painter();
    let track_w = 6.0;
    let track_rect = Rect::from_center_size(rect.center(), Vec2::new(track_w, rect.height() - 16.0));
    p.rect_filled(track_rect, 3.0, Color32::from_rgb(14, 17, 24));
    p.rect_stroke(track_rect, 3.0, Stroke::new(1.0_f32, BORDER_SUBTLE));

    let v = value.clamp(0.0, 1.0);
    let knob_y = egui::lerp(track_rect.max.y..=track_rect.min.y, v);

    let active_rect = Rect::from_min_max(
        egui::pos2(track_rect.min.x, knob_y),
        egui::pos2(track_rect.max.x, track_rect.max.y),
    );
    p.rect_filled(active_rect, 3.0, accent);

    let knob_rect = Rect::from_center_size(egui::pos2(rect.center().x, knob_y), Vec2::new(26.0, 14.0));
    let knob_bg = if response.hovered() || response.dragged() {
        Color32::from_rgb(236, 240, 248)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    p.rect_filled(knob_rect, 3.0, knob_bg);
    p.line_segment(
        [
            egui::pos2(knob_rect.min.x + 5.0, knob_rect.center().y),
            egui::pos2(knob_rect.max.x - 5.0, knob_rect.center().y),
        ],
        Stroke::new(1.5_f32, Color32::from_rgb(30, 41, 59)),
    );

    response
}
