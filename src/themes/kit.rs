use crate::{
    domain::{Rgb, ThemeColors},
    markdown::{TASK_CHECKBOX_SIZE, unchecked_checkbox_color},
    themes::OmarchyStyle,
};
use rune_kit::{CheckboxColors, Kit, MarkdownStyle, Radius};

pub fn rgb_to_color([r, g, b]: Rgb) -> rune::Color {
    rune::Color::srgb(u32::from_be_bytes([0, r, g, b]))
}

pub fn build_kit(colors: &ThemeColors) -> Kit {
    build_kit_for(colors, None)
}

pub fn build_kit_for(colors: &ThemeColors, style: Option<&OmarchyStyle>) -> Kit {
    let mut kit = Kit::neutral(colors.is_dark);
    let base_radius = kit.radius;
    let c = &mut kit.c;
    c.page = rgb_to_color(colors.editor_bg);
    c.bg_base = c.page;
    c.bg_deep = rgb_to_color(colors.sidebar_bg);
    c.layer_01 = c.bg_deep;
    c.layer_02 = rgb_to_color(colors.hover_bg);
    c.layer_03 = rgb_to_color(colors.selection_bg);
    c.layer_04 = rgb_to_color(colors.border_strong);
    c.surface_base = c.page;
    c.surface_weak = c.bg_deep;
    c.surface_hover = c.layer_02;
    c.surface_raised = c.bg_deep;
    c.surface_raised_base = c.page;
    c.surface_raised_hover = c.layer_02;
    c.surface_float = c.bg_deep;
    c.bg_button_neutral = c.layer_02;
    c.text_base = rgb_to_color(colors.text_primary);
    c.text_strong = rgb_to_color(colors.text_strong);
    c.text_muted = rgb_to_color(colors.text_muted);
    c.text_faint = c.text_muted;
    c.text_weak = c.text_muted;
    c.text_accent = rgb_to_color(colors.accent);
    c.icon_base = c.text_base;
    c.icon_muted = c.text_muted;
    c.icon_faint = c.text_muted;
    c.icon_weaker = c.text_muted;
    c.icon_accent = c.text_accent;
    c.border_base = rgb_to_color(colors.border);
    c.border_muted = c.border_base;
    c.border_weak = c.border_base;
    c.border_strong = c.layer_04;
    c.border_hover = c.border_strong;
    c.border_active = c.text_accent;
    c.border_focus = c.text_accent;
    c.hover = c.layer_02;
    c.pressed = c.layer_04;
    c.bg_accent = c.text_accent;
    c.danger.fg = rgb_to_color(colors.danger);
    c.danger.icon = c.danger.fg;
    c.danger.border = c.danger.fg.alpha(0.5);
    c.danger.bg = c.danger.fg.alpha(0.12);
    if let Some(style) = style {
        kit.radius = if style.rounding <= 0.0 {
            Radius::square()
        } else {
            let scale = (style.rounding / 6.0).clamp(0.0, 2.0);
            Radius {
                xs: base_radius.xs * scale,
                sm: base_radius.sm * scale,
                md: base_radius.md * scale,
                lg: base_radius.lg * scale,
                xl: base_radius.xl * scale,
            }
        };
    }
    let mut checkbox = CheckboxColors::kit(&kit);
    checkbox.size = TASK_CHECKBOX_SIZE;
    checkbox.radius = kit.radius.sm;
    checkbox.border_width = style.map_or(1.0, |style| style.border_width.clamp(1.0, 3.0));
    checkbox.fill = rgb_to_color(colors.accent);
    checkbox.border = rgb_to_color(colors.accent);
    checkbox.mark = rgb_to_color(colors.editor_bg);
    checkbox.unchecked_fill = Some(rune::Color::TRANSPARENT);
    checkbox.unchecked_border = Some(unchecked_checkbox_color(colors));
    kit.metrics.checkbox = Some(checkbox);
    kit
}

pub fn build_markdown_style(colors: &ThemeColors, kit: &Kit) -> MarkdownStyle {
    MarkdownStyle::from_kit(kit)
        .text(rgb_to_color(colors.text_primary))
        .muted(rgb_to_color(colors.text_muted))
        .heading_color(rgb_to_color(colors.heading))
        .inline_code_bg(rgb_to_color(colors.code_bg))
        .inline_code_text(rgb_to_color(colors.code_fg))
        .code_block(rgb_to_color(colors.code_bg), rgb_to_color(colors.border))
        .code_block_text(rgb_to_color(colors.code_fg))
        .quote_rule(rgb_to_color(colors.quote_rule))
        .rule(rgb_to_color(colors.border))
        .strong_color(rgb_to_color(colors.text_strong))
        .link(rgb_to_color(colors.accent))
        .link_hover(rgb_to_color(colors.text_high))
        .task_checkbox(
            TASK_CHECKBOX_SIZE,
            kit.radius.sm,
            4.0,
            None,
            rgb_to_color(colors.accent),
            rgb_to_color(colors.editor_bg),
            rune::Color::TRANSPARENT,
            unchecked_checkbox_color(colors),
        )
}
