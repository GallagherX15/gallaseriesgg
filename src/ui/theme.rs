use egui::{Color32, Frame, Margin, Rounding, Stroke};

use crate::config::{ChannelId, ThemeId};

#[derive(Debug, Clone, Copy)]
pub struct UiTheme {
    pub id: ThemeId,
    pub bg_app: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_well: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent_primary: Color32,
    pub accent_green: Color32,
    pub accent_amber: Color32,
    pub accent_red: Color32,
    pub card_rounding: f32,
    pub glow_alpha: u8,
}

impl UiTheme {
    pub fn from_id(id: ThemeId) -> Self {
        match id {
            ThemeId::ObsidianStudio => Self {
                id,
                bg_app: Color32::from_rgb(9, 11, 16),
                bg_panel: Color32::from_rgb(14, 17, 24),
                bg_card: Color32::from_rgb(19, 23, 34),
                bg_card_hover: Color32::from_rgb(26, 31, 46),
                bg_well: Color32::from_rgb(8, 10, 15),
                border_subtle: Color32::from_rgb(36, 43, 60),
                border_strong: Color32::from_rgb(64, 75, 100),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_muted: Color32::from_rgb(139, 151, 176),
                accent_primary: Color32::from_rgb(255, 107, 61),
                accent_green: Color32::from_rgb(52, 211, 153),
                accent_amber: Color32::from_rgb(250, 204, 21),
                accent_red: Color32::from_rgb(248, 113, 113),
                card_rounding: 10.0,
                glow_alpha: 42,
            },
            ThemeId::SonarCyber => Self {
                id,
                bg_app: Color32::from_rgb(7, 11, 23),
                bg_panel: Color32::from_rgb(12, 18, 36),
                bg_card: Color32::from_rgb(17, 25, 48),
                bg_card_hover: Color32::from_rgb(25, 36, 68),
                bg_well: Color32::from_rgb(5, 8, 18),
                border_subtle: Color32::from_rgb(33, 64, 98),
                border_strong: Color32::from_rgb(56, 189, 248),
                text_primary: Color32::from_rgb(248, 250, 252),
                text_muted: Color32::from_rgb(147, 168, 207),
                accent_primary: Color32::from_rgb(255, 94, 43),
                accent_green: Color32::from_rgb(0, 245, 160),
                accent_amber: Color32::from_rgb(253, 224, 71),
                accent_red: Color32::from_rgb(251, 113, 133),
                card_rounding: 12.0,
                glow_alpha: 68,
            },
            ThemeId::NordicConsole => Self {
                id,
                bg_app: Color32::from_rgb(18, 19, 22),
                bg_panel: Color32::from_rgb(22, 24, 28),
                bg_card: Color32::from_rgb(28, 30, 35),
                bg_card_hover: Color32::from_rgb(36, 39, 46),
                bg_well: Color32::from_rgb(15, 16, 19),
                border_subtle: Color32::from_rgb(44, 47, 54),
                border_strong: Color32::from_rgb(76, 80, 90),
                text_primary: Color32::from_rgb(236, 234, 228),
                text_muted: Color32::from_rgb(144, 142, 136),
                accent_primary: Color32::from_rgb(232, 144, 79),
                accent_green: Color32::from_rgb(116, 196, 147),
                accent_amber: Color32::from_rgb(217, 184, 108),
                accent_red: Color32::from_rgb(217, 114, 114),
                card_rounding: 8.0,
                glow_alpha: 26,
            },
        }
    }

    pub fn channel_color(self, ch: ChannelId) -> Color32 {
        match self.id {
            ThemeId::ObsidianStudio => {
                let [r, g, b] = ch.accent_rgb();
                Color32::from_rgb(r, g, b)
            }
            ThemeId::SonarCyber => match ch {
                ChannelId::Master => Color32::from_rgb(255, 94, 43),
                ChannelId::Game => Color32::from_rgb(0, 229, 255),
                ChannelId::Chat => Color32::from_rgb(0, 245, 160),
                ChannelId::Media => Color32::from_rgb(192, 132, 252),
                ChannelId::Aux => Color32::from_rgb(253, 224, 71),
                ChannelId::Mic => Color32::from_rgb(251, 113, 133),
            },
            ThemeId::NordicConsole => match ch {
                ChannelId::Master => Color32::from_rgb(232, 144, 79),
                ChannelId::Game => Color32::from_rgb(116, 169, 207),
                ChannelId::Chat => Color32::from_rgb(116, 196, 147),
                ChannelId::Media => Color32::from_rgb(177, 156, 217),
                ChannelId::Aux => Color32::from_rgb(217, 184, 108),
                ChannelId::Mic => Color32::from_rgb(217, 130, 153),
            },
        }
    }

    pub fn with_alpha(c: Color32, a: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    }

    pub fn card_frame(self, margin: f32, border_override: Option<Color32>) -> Frame {
        Frame::none()
            .fill(self.bg_card)
            .stroke(Stroke::new(
                if border_override.is_some() { 1.4_f32 } else { 1.0_f32 },
                border_override.unwrap_or(self.border_subtle),
            ))
            .rounding(Rounding::same(self.card_rounding))
            .inner_margin(Margin::same(margin))
    }

    pub fn well_frame(self, margin: f32) -> Frame {
        Frame::none()
            .fill(self.bg_well)
            .stroke(Stroke::new(1.0_f32, self.border_subtle))
            .rounding(Rounding::same((self.card_rounding - 2.0).max(4.0)))
            .inner_margin(Margin::same(margin))
    }

    pub fn apply_to_ctx(self, ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = self.bg_panel;
        visuals.panel_fill = self.bg_app;
        visuals.faint_bg_color = self.bg_panel;
        visuals.extreme_bg_color = self.bg_well;
        visuals.override_text_color = Some(self.text_primary);

        visuals.widgets.noninteractive.bg_fill = self.bg_card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

        visuals.widgets.inactive.bg_fill = self.bg_well;
        visuals.widgets.inactive.weak_bg_fill = self.bg_card_hover;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);

        visuals.widgets.hovered.bg_fill = self.bg_card_hover;
        visuals.widgets.hovered.weak_bg_fill = self.bg_card_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, self.border_strong);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);

        visuals.widgets.active.bg_fill = self.accent_primary;
        visuals.widgets.active.weak_bg_fill = self.accent_primary;
        visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        visuals.selection.bg_fill = Self::with_alpha(self.accent_primary, 195);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.window_rounding = Rounding::same(self.card_rounding);
        visuals.window_stroke = Stroke::new(1.0_f32, self.border_strong);
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: egui::vec2(0.0, 6.0),
            blur: 16.0,
            spread: 0.0,
            color: Color32::from_black_alpha(150),
        };

        ctx.set_visuals(visuals);
    }
}
