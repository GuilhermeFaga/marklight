use super::*;
use rune::{LineCap, Path, Shape};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
#[repr(usize)]
pub(super) enum Icon {
    Plus,
    Pencil,
    Archive,
    ChevronLeft,
    ChevronRight,
    Close,
}

impl Icon {
    const ALL: [Icon; 6] = [
        Icon::Plus,
        Icon::Pencil,
        Icon::Archive,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Close,
    ];

    fn svg(self) -> &'static str {
        match self {
            Self::Plus => "M8 3.25 V12.75 M3.25 8 H12.75",
            Self::Pencil => "M3 13 L3.9 9.7 L10.8 2.8 L13.2 5.2 L6.3 12.1 Z M9.5 4.1 L11.9 6.5",
            Self::Archive => "M3 9.5 V12.75 H13 V9.5 M8 2.75 V9.75 M5.25 7 L8 9.75 L10.75 7",
            Self::ChevronLeft => "M2.5 2.5 V13.5 M12 3.5 L7.5 8 L12 12.5",
            Self::ChevronRight => "M2.5 2.5 V13.5 M7.5 3.5 L12 8 L7.5 12.5",
            Self::Close => "M4 4 L12 12 M12 4 L4 12",
        }
    }

    fn shape(self, color: rune::Color) -> Shape {
        static PATHS: OnceLock<[Path; 6]> = OnceLock::new();
        let paths = PATHS.get_or_init(|| Icon::ALL.map(|icon| Path::from_svg(icon.svg())));
        Shape::new()
            .stroke_path(&paths[self as usize], 1.5, LineCap::Round, color)
            .view_box(16., 16.)
    }
}

fn icon_el(c: &ThemeColors, icon: Icon) -> El {
    el().size(14., 14.)
        .shape(icon.shape(ink(c.text_primary)))
        .a11y_hidden()
}

pub(super) fn icon_button(
    c: &ThemeColors,
    ui: UiStyle,
    key: impl Into<String>,
    icon: Icon,
    accessible_name: &str,
    cmd: Command,
) -> El {
    button_base(c, ui, key, accessible_name, cmd).child(icon_el(c, icon))
}
