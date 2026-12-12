//! Colors. Uses the terminal's named colors so it follows the user's palette.

use ratatui::style::{Color, Modifier, Style};

use crate::model::Status;

pub const ACCENT: Color = Color::Cyan;
pub const ACCENT2: Color = Color::Blue;
pub const DIM: Color = Color::DarkGray;
pub const OK: Color = Color::Green;
pub const WARN: Color = Color::Yellow;
pub const BAD: Color = Color::Red;
pub const CODE: Color = Color::Magenta;
pub const GATE: Color = Color::LightYellow;
pub const SELECTED_BG: Color = Color::Indexed(237);

pub fn status(s: Status) -> Style {
    let c = match s {
        Status::Pending => DIM,
        Status::Running => ACCENT,
        Status::AwaitingApproval => GATE,
        Status::Revising => WARN,
        Status::Done => OK,
        Status::Skipped => DIM,
        Status::Failed => BAD,
    };
    let st = Style::default().fg(c);
    if s.is_active() {
        st.add_modifier(Modifier::BOLD)
    } else {
        st
    }
}

pub fn selected() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

pub fn agent_status(status: &str) -> Style {
    match status {
        "blocked" => Style::default().fg(GATE).add_modifier(Modifier::BOLD),
        "working" => Style::default().fg(ACCENT),
        "idle" | "done" => Style::default().fg(OK),
        _ => Style::default().fg(DIM),
    }
}
