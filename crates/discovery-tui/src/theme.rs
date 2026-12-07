//! Visual language: dark, rounded borders, violet accent, mint for success, amber warnings,
//! red failures and dim gray secondary text.
//!
//! The accent (emphasis: wordmark, keys, titles, focus, spinners, ★, sizes) is kept apart from
//! `OK` (✔, completed, checks pass, done), so green keeps meaning "this went well".

use ratatui::style::{Color, Modifier, Style};

/// Emphasis. The end color of Ollie's logo gradient.
pub const ACCENT: Color = Color::Rgb(0xA6, 0x78, 0xF7);
/// Decorations only: idle spinner, `→`, lead markers.
pub const ACCENT_DIM: Color = Color::Rgb(0x6B, 0x64, 0xC9);
/// Success: ✔, completed, checks pass, done.
pub const OK: Color = Color::Rgb(0x7F, 0xD9, 0xC0);
pub const AMBER: Color = Color::Rgb(0xFF, 0xB8, 0x4D);
pub const RED: Color = Color::Rgb(0xFF, 0x6B, 0x6B);
pub const BLUE: Color = Color::Rgb(0x7A, 0xA2, 0xF7);
pub const TEXT: Color = Color::Rgb(0xE2, 0xE6, 0xEC);
pub const SOFT: Color = Color::Rgb(0x9A, 0xA3, 0xB0);
pub const DIM: Color = Color::Rgb(0x6B, 0x74, 0x82);
pub const BORDER: Color = Color::Rgb(0x3A, 0x40, 0x4A);
pub const SEL_BG: Color = Color::Rgb(0x22, 0x28, 0x32);
pub const SEL_BG_FOCUS: Color = Color::Rgb(0x1A, 0x13, 0x42);

pub fn text() -> Style {
    Style::new().fg(TEXT)
}
pub fn soft() -> Style {
    Style::new().fg(SOFT)
}
pub fn dim() -> Style {
    Style::new().fg(DIM)
}
pub fn accent() -> Style {
    Style::new().fg(ACCENT)
}
pub fn accent_bold() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}
pub fn ok() -> Style {
    Style::new().fg(OK)
}
pub fn ok_bold() -> Style {
    Style::new().fg(OK).add_modifier(Modifier::BOLD)
}
pub fn bold() -> Style {
    Style::new().fg(TEXT).add_modifier(Modifier::BOLD)
}
pub fn amber() -> Style {
    Style::new().fg(AMBER)
}
pub fn red() -> Style {
    Style::new().fg(RED)
}
pub fn key() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// Braille spinner frame for animated "working" icons.
pub fn spinner(tick: u64) -> &'static str {
    const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    FRAMES[(tick % FRAMES.len() as u64) as usize]
}

/// Half-circle spinner used for running phases.
pub fn phase_spinner(tick: u64) -> &'static str {
    const FRAMES: [&str; 4] = ["◐", "◓", "◑", "◒"];
    FRAMES[((tick / 2) % FRAMES.len() as u64) as usize]
}
