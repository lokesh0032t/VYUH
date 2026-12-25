//! Restrained dark terminal palette.
//!
//! Colours communicate state; they do not decorate. The palette follows the
//! design direction: charcoal background, graphite panels, soft white primary
//! text, muted grey secondary text, muted green for active, amber for warning,
//! restrained red for error.

use ratatui::style::{Color, Modifier, Style};

pub struct Theme {
    pub bg: Color,
    pub panel: Color,
    pub text: Color,
    pub secondary: Color,
    pub separator: Color,
    pub active: Color,
    pub warn: Color,
    pub error: Color,
    pub selection_bg: Color,
    pub monochrome: bool,
}

impl Theme {
    /// The default sophisticated dark theme.
    pub fn dark() -> Self {
        Theme {
            bg: Color::Rgb(0x16, 0x18, 0x1a),
            panel: Color::Rgb(0x1e, 0x21, 0x24),
            text: Color::Rgb(0xe6, 0xe6, 0xe6),
            secondary: Color::Rgb(0x8a, 0x8f, 0x96),
            separator: Color::Rgb(0x33, 0x37, 0x3b),
            active: Color::Rgb(0x6f, 0xa8, 0x7a),
            warn: Color::Rgb(0xcf, 0x9b, 0x53),
            error: Color::Rgb(0xbf, 0x61, 0x5c),
            selection_bg: Color::Rgb(0x2a, 0x2e, 0x33),
            monochrome: false,
        }
    }

    /// A monochrome theme for terminals without colour or by operator
    /// preference.
    pub fn monochrome() -> Self {
        Theme {
            bg: Color::Black,
            panel: Color::Black,
            text: Color::Gray,
            secondary: Color::DarkGray,
            separator: Color::DarkGray,
            active: Color::White,
            warn: Color::White,
            error: Color::White,
            selection_bg: Color::DarkGray,
            monochrome: true,
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }

    pub fn secondary_style(&self) -> Style {
        Style::default().fg(self.secondary)
    }

    pub fn active_style(&self) -> Style {
        Style::default().fg(self.active)
    }

    pub fn header_style(&self) -> Style {
        Style::default().fg(self.text).add_modifier(Modifier::BOLD)
    }

    pub fn selected_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.selection_bg)
    }
}
