use crate::domain::{AppState, Rgb, ThemeColors};

#[derive(Clone, Copy)]
pub(super) struct UiStyle {
    pub control_border: f32,
    pub popup_border: f32,
    pub selection_border: f32,
    pub button_border: f32,
    pub active_border: Option<Rgb>,
    pub panel_border_color: Rgb,
    pub control_radius: f32,
    pub group_radius: f32,
    pub card_radius: f32,
    pub panel_radius: f32,
}

impl UiStyle {
    pub(super) fn from_state(s: &AppState) -> Self {
        let c = &s.theme_colors;
        if let Some(style) = s.active_omarchy_style() {
            let border = style.border_width.clamp(0.0, 3.0);
            let active_border = style.active_border;
            Self {
                control_border: border,
                popup_border: style.popup_border_width.clamp(0.0, 4.0),
                selection_border: style.window_border_width.clamp(1.0, 3.0),
                button_border: border,
                active_border,
                panel_border_color: active_border.unwrap_or(c.accent),
                control_radius: s.kit.radius.sm,
                group_radius: s.kit.radius.md,
                card_radius: s.kit.radius.md,
                panel_radius: s.kit.radius.xl,
            }
        } else {
            Self {
                control_border: 1.0,
                popup_border: 1.0,
                selection_border: 2.0,
                button_border: 0.0,
                active_border: None,
                panel_border_color: c.border,
                control_radius: 5.0,
                group_radius: 7.0,
                card_radius: 6.0,
                panel_radius: 12.0,
            }
        }
    }

    pub(super) fn selection_color(self, c: &ThemeColors) -> Rgb {
        self.active_border.unwrap_or(c.accent)
    }
}
