//! Print one frame of the TUI as plain text (no terminal needed): handy to eyeball layouts
//! and to paste into docs / PRs.
//!
//! ```text
//! cargo run -p discovery-ai-tui --example tui_snapshot -- [EVENTS] [WIDTH] [HEIGHT] [KEYS]
//! cargo run -p discovery-ai-tui --example tui_snapshot -- 103 160 45        # mid-run, wide
//! cargo run -p discovery-ai-tui --example tui_snapshot -- 9999 90 30        # finished, medium
//! cargo run -p discovery-ai-tui --example tui_snapshot -- 9999 160 45 F     # findings list
//! ```
//!
//! `EVENTS` is how many fixture events to fold in. `KEYS` are key presses applied before
//! drawing (`>` tab, `^`/`v` up/down, `!` enter, `~` esc, anything else is that character).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use discovery_tui::{app::App, fixtures, ui};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num =
        |i: usize, default: usize| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let events = num(0, usize::MAX);
    let (w, h) = (num(1, 160) as u16, num(2, 45) as u16);
    let mut app = App::from_state(fixtures::sample_state_at(events));
    app.set_layout((w, h));
    for c in args.get(3).map(String::as_str).unwrap_or("").chars() {
        let code = match c {
            '>' => KeyCode::Tab,
            '^' => KeyCode::Up,
            'v' => KeyCode::Down,
            '!' => KeyCode::Enter,
            '~' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }
    print!("{}", ui::render_to_text(&mut app, w, h));
}
