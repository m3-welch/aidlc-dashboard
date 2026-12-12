//! Rendering.

use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;

use crate::model::{Status, Workflow};
use crate::stages;

use super::app::{App, InputFor, Pending, View};
use super::{markdown, theme};

/// Below this size the dashboard shows a note instead of its views.
const MIN_W: u16 = 24;
const MIN_H: u16 = 8;

/// Which pane survives when the window is too small for two.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    First,
    Second,
}

/// Split a view into two panes: side by side when the window is wide enough, stacked when it
/// is tall enough, else just the pane named by `keep`.
fn two_panes(
    area: Rect,
    side_at: u16,
    left_pct: u16,
    top_pct: u16,
    keep: Keep,
) -> (Option<Rect>, Option<Rect>) {
    if area.width >= side_at {
        let c = Layout::horizontal([
            Constraint::Percentage(left_pct),
            Constraint::Percentage(100 - left_pct),
        ])
        .split(area);
        (Some(c[0]), Some(c[1]))
    } else if area.height >= 18 {
        let c = Layout::vertical([
            Constraint::Percentage(top_pct),
            Constraint::Percentage(100 - top_pct),
        ])
        .split(area);
        (Some(c[0]), Some(c[1]))
    } else if keep == Keep::First {
        (Some(area), None)
    } else {
        (None, Some(area))
    }
}

/// Display width of some spans.
fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.chars().count()).sum()
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_W || area.height < MIN_H {
        let msg = format!("AI-DLC: window too small ({}x{})", area.width, area.height);
        f.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(theme::WARN)),
            area,
        );
        return;
    }
    let gate = gate_banner(app);
    let mut constraints = vec![Constraint::Length(2), Constraint::Length(1)];
    if gate.is_some() {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Min(3));
    constraints.push(Constraint::Length(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);
    let mut i = 0;
    draw_header(f, chunks[i], app);
    i += 1;
    draw_tabs(f, chunks[i], app);
    i += 1;
    if let Some(b) = gate {
        let b = fit_banner(&b, area.width as usize);
        f.render_widget(
            Paragraph::new(b).style(
                Style::default()
                    .fg(ratatui::style::Color::Black)
                    .bg(theme::GATE)
                    .add_modifier(Modifier::BOLD),
            ),
            chunks[i],
        );
        i += 1;
    }
    let body = chunks[i];
    let footer = chunks[i + 1];

    if let Some(err) = &app.load_error {
        let p = Paragraph::new(vec![
            Line::from(Span::styled("No workflow to show", Style::default().fg(theme::WARN).add_modifier(Modifier::BOLD))),
            Line::default(),
            Line::from(err.clone()),
            Line::default(),
            Line::from(Span::styled(
                "Open the dashboard from a project folder, or pass --root <path>. It refreshes every second.",
                Style::default().fg(theme::DIM),
            )),
        ])
        .wrap(Wrap { trim: false })
        .block(panel("AI-DLC"));
        f.render_widget(p, body);
    } else if let Some(v) = &app.viewer {
        let title = format!(" {} ", v.title);
        let p = Paragraph::new(Text::from(v.lines.clone()))
            .wrap(Wrap { trim: false })
            .scroll((v.scroll, 0))
            .block(panel_owned(title));
        f.render_widget(p, body);
    } else {
        match app.view {
            View::Flow => draw_flow(f, body, app),
            View::Files => draw_files(f, body, app),
            View::Questions => draw_questions(f, body, app),
            View::Gate => draw_gate(f, body, app),
        }
    }
    draw_footer(f, footer, app);

    if app.show_help {
        draw_help(f, area);
    }
    if let Some(input) = &app.input {
        draw_input(f, area, input.purpose, &input.buf);
    }
    if let Some(c) = &app.confirm {
        draw_confirm(f, area, c);
    }
}

fn panel(title: &'static str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::DIM))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ))
}

fn panel_owned(title: String) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::DIM))
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ))
}

fn sep() -> Span<'static> {
    Span::styled("  │  ", Style::default().fg(theme::DIM))
}

fn kv(k: &str, v: String, style: Style) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!("{k} "), Style::default().fg(theme::DIM)),
        Span::styled(v, style),
    ]
}

fn draw_header(f: &mut Frame, area: Rect, app: &App) {
    let Some(wf) = &app.wf else {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " AI-DLC dashboard",
                Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ))),
            area,
        );
        return;
    };
    let name = wf
        .project_name
        .clone()
        .or_else(|| {
            wf.project_root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
        .unwrap_or_default();
    let width = area.width as usize;
    let badge = Span::styled(
        " AI-DLC ",
        Style::default()
            .fg(ratatui::style::Color::Black)
            .bg(theme::ACCENT)
            .add_modifier(Modifier::BOLD),
    );
    let name_room = width.saturating_sub(10).max(4);
    let mut l1 = vec![
        badge,
        Span::raw(" "),
        Span::styled(
            truncate(&name, name_room).trim_end().to_string(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ];
    // The rest of line 1, most useful first; each goes in only if it fits.
    let dim = Style::default().fg(theme::DIM);
    let mut extra = vec![Span::styled(format!("  {}", wf.layout.label()), dim)];
    if let Some(i) = &wf.intent {
        extra.push(Span::styled(
            format!("  {}/{}", wf.space.clone().unwrap_or_default(), i),
            dim,
        ));
    }
    for key in ["Scope", "Depth", "Project Type"] {
        if let Some(v) = wf.field(key) {
            extra.push(Span::styled(
                format!("  {}: {v}", key.to_ascii_lowercase()),
                dim,
            ));
        }
    }
    for sp in extra {
        if spans_width(&l1) + sp.content.chars().count() <= width {
            l1.push(sp);
        }
    }
    let cur = &wf.current;
    let mut groups: Vec<Vec<Span<'static>>> = vec![kv(
        "phase",
        cur.lifecycle_phase.clone().unwrap_or_else(|| "-".into()),
        Style::default().fg(theme::ACCENT),
    )];
    groups.push(kv(
        "stage",
        cur.current_stage.clone().unwrap_or_else(|| "-".into()),
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD),
    ));
    if let Some(s) = &cur.status {
        groups.push(kv("status", s.clone(), Style::default()));
    }
    if let Some(a) = &cur.active_agent {
        groups.push(kv("agent", a.clone(), Style::default().fg(theme::CODE)));
    }
    if let Some(u) = &cur.last_updated {
        groups.push(kv("updated", u.clone(), dim));
    }
    let mut l2 = vec![Span::raw(" ")];
    for (gi, g) in groups.into_iter().enumerate() {
        let sep_w = if gi > 0 { spans_width(&[sep()]) } else { 0 };
        let room = width.saturating_sub(spans_width(&l2) + sep_w);
        if spans_width(&g) <= room {
            if gi > 0 {
                l2.push(sep());
            }
            l2.extend(g);
        } else if gi < 2 && room > 8 {
            // Phase and stage are worth showing cut short; the rest is dropped.
            if gi > 0 {
                l2.push(sep());
            }
            let text: String = g.iter().map(|s| s.content.to_string()).collect();
            l2.push(Span::styled(
                truncate(&text, room).trim_end().to_string(),
                Style::default().fg(theme::ACCENT),
            ));
            break;
        } else {
            break;
        }
    }
    f.render_widget(Paragraph::new(vec![Line::from(l1), Line::from(l2)]), area);
}

/// A tab's label at a level of detail: 0 full, 1 short, 2 key and count only.
fn tab_label(v: View, app: &App, level: u8) -> String {
    let count = match v {
        View::Questions => Some(app.open_questions()).filter(|n| *n > 0).map(|n| {
            if level == 0 {
                format!("{n} open")
            } else {
                n.to_string()
            }
        }),
        View::Gate => Some(app.blocked_agents().len())
            .filter(|n| *n > 0)
            .map(|n| {
                if level == 0 {
                    format!("{n} waiting")
                } else {
                    n.to_string()
                }
            }),
        View::Files => Some(app.artifacts.len().to_string()),
        View::Flow => None,
    };
    let title = match (level, v) {
        (0, _) => v.title(),
        (1, View::Flow) => "Flow",
        (1, View::Files) => "Docs",
        (1, View::Questions) => "Q&A",
        (1, View::Gate) => "Gate",
        _ => "",
    };
    let mut label = v.key().to_string();
    if !title.is_empty() {
        label.push(' ');
        label.push_str(title);
    }
    if let Some(c) = count {
        if level == 2 {
            label.push_str(&format!(" {c}"));
        } else {
            label.push_str(&format!(" ({c})"));
        }
    }
    label
}

fn draw_tabs(f: &mut Frame, area: Rect, app: &App) {
    let width = area.width as usize;
    let level = (0..3u8)
        .find(|&lv| {
            View::ALL
                .iter()
                .map(|&v| tab_label(v, app, lv).chars().count() + 3)
                .sum::<usize>()
                < width
        })
        .unwrap_or(2);
    let mut spans = vec![Span::raw(" ")];
    for v in View::ALL {
        let label = tab_label(v, app, level);
        let style = if v == app.view && app.viewer.is_none() {
            Style::default()
                .fg(ratatui::style::Color::Black)
                .bg(theme::ACCENT)
                .add_modifier(Modifier::BOLD)
        } else if (v == View::Gate && !app.blocked_agents().is_empty())
            || (v == View::Questions && app.open_questions() > 0)
        {
            Style::default().fg(theme::GATE)
        } else {
            Style::default().fg(theme::DIM)
        };
        spans.push(Span::styled(format!(" {label} "), style));
        spans.push(Span::raw(" "));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Shorten the banner's message so `(press g)` stays on screen.
fn fit_banner(b: &(String, String, String), width: usize) -> Line<'static> {
    let (head, msg, tail) = b;
    let fixed = head.chars().count() + tail.chars().count();
    if fixed + msg.chars().count() <= width {
        return Line::from(format!("{head}{msg}{tail}"));
    }
    if fixed + 4 <= width {
        let m = truncate(msg, width - fixed);
        return Line::from(format!("{head}{}{tail}", m.trim_end()));
    }
    Line::from(
        truncate(&format!(" ◆ gate: {msg}"), width)
            .trim_end()
            .to_string(),
    )
}

fn gate_banner(app: &App) -> Option<(String, String, String)> {
    if let Some(av) = app.blocked_agents().first() {
        let q = av
            .prompt
            .as_ref()
            .and_then(|p| p.question.last().cloned())
            .unwrap_or_else(|| "waiting for your input".into());
        return Some((
            format!(" ◆ APPROVAL GATE  {} : ", av.agent.label()),
            q,
            "   (press g)".into(),
        ));
    }
    let wf = app.wf.as_ref()?;
    let waiting = wf.awaiting_approval();
    if !waiting.is_empty() {
        return Some((
            " ◆ Awaiting approval: ".into(),
            waiting.join(", "),
            "   (press g)".into(),
        ));
    }
    None
}

fn draw_footer(f: &mut Frame, area: Rect, app: &App) {
    if let Some((msg, err, _)) = &app.toast {
        let style = if *err {
            Style::default().fg(theme::BAD)
        } else {
            Style::default().fg(theme::OK)
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(format!(" {msg}"), style))),
            area,
        );
        return;
    }
    let hints = if app.viewer.is_some() {
        "j/k scroll · space/PgDn page · a answer questions · esc close"
    } else {
        match app.view {
            View::Flow => "j/k stage · h/l unit · enter documents · o open · s state file · c current · i intent · q quit",
            View::Files => "j/k move · enter open · x clear filter · s state file · tab view · q quit",
            View::Questions => "j/k question · 1-9 choose · enter write answer · t type · u clear · o open file · q quit",
            View::Gate => "j/k agent · 1-9 choose option · t type reply · f focus agent · q quit",
        }
    };
    // As many hints as fit, in order, always ending with the help key.
    let width = (area.width as usize).saturating_sub(1);
    let tail = "? help";
    let mut text = String::new();
    for h in hints.split(" · ") {
        let next = if text.is_empty() {
            h.to_string()
        } else {
            format!("{text} · {h}")
        };
        if next.chars().count() + tail.len() + 3 > width {
            break;
        }
        text = next;
    }
    let text = if text.is_empty() {
        tail.to_string()
    } else {
        format!("{text} · {tail}")
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {text}"),
            Style::default().fg(theme::DIM),
        ))),
        area,
    );
}

// ----- Flow -----

fn truncate(s: &str, w: usize) -> String {
    if s.chars().count() <= w {
        format!("{s:<w$}")
    } else {
        let mut t: String = s.chars().take(w.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

fn draw_flow(f: &mut Frame, area: Rect, app: &App) {
    let Some(wf) = &app.wf else { return };
    let (a, b) = two_panes(area, 100, 58, 62, Keep::First);
    let cols = [a.unwrap_or_default(), b.unwrap_or_default()];
    let (lines, sel_line) = flow_lines(wf, app, cols[0].width.saturating_sub(2) as usize);
    let inner_h = cols[0].height.saturating_sub(2) as usize;
    let max_scroll = lines.len().saturating_sub(inner_h);
    let scroll = sel_line.saturating_sub(inner_h / 2).min(max_scroll) as u16;
    f.render_widget(
        Paragraph::new(lines)
            .scroll((scroll, 0))
            .block(panel("Workflow")),
        cols[0],
    );
    if cols[1].area() > 0 {
        draw_stage_detail(f, cols[1], app, wf);
    }
}

/// A grid of styled cells the flowchart is drawn on.
struct Canvas {
    width: usize,
    rows: Vec<Vec<(char, Style)>>,
}

impl Canvas {
    fn new(width: usize) -> Canvas {
        Canvas {
            width,
            rows: Vec::new(),
        }
    }

    fn height(&self) -> usize {
        self.rows.len()
    }

    fn ensure(&mut self, y: usize) {
        while self.rows.len() <= y {
            self.rows.push(vec![(' ', Style::default()); self.width]);
        }
    }

    fn put(&mut self, x: usize, y: usize, text: &str, style: Style) {
        self.ensure(y);
        for (i, c) in text.chars().enumerate() {
            if let Some(cell) = self.rows[y].get_mut(x + i) {
                *cell = (c, style);
            }
        }
    }

    /// Shade a rectangle's background, keeping what is drawn in it.
    fn shade(&mut self, x: usize, y: usize, w: usize, h: usize, bg: ratatui::style::Color) {
        for yy in y..y + h {
            self.ensure(yy);
            for xx in x..(x + w).min(self.width) {
                let cell = &mut self.rows[yy][xx];
                cell.1 = cell.1.bg(bg);
            }
        }
    }

    fn into_lines(self) -> Vec<Line<'static>> {
        self.rows
            .into_iter()
            .map(|row| {
                let mut spans: Vec<Span<'static>> = Vec::new();
                let mut buf = String::new();
                let mut cur: Option<Style> = None;
                for (c, st) in row {
                    if cur != Some(st) {
                        if let Some(prev) = cur {
                            spans.push(Span::styled(std::mem::take(&mut buf), prev));
                        }
                        cur = Some(st);
                    }
                    buf.push(c);
                }
                if let Some(prev) = cur {
                    spans.push(Span::styled(buf.trim_end().to_string(), prev));
                }
                Line::from(spans)
            })
            .collect()
    }
}

/// Box-drawing pieces: top-left, top-right, bottom-left, bottom-right, horizontal, vertical.
struct Border(char, char, char, char, char, char);

fn border_for(status: Status, selected: bool) -> Border {
    if selected {
        return Border('┏', '┓', '┗', '┛', '━', '┃');
    }
    match status {
        Status::Running | Status::AwaitingApproval | Status::Revising => {
            Border('┏', '┓', '┗', '┛', '━', '┃')
        }
        Status::Skipped => Border('╭', '╮', '╰', '╯', '┄', '┆'),
        _ => Border('╭', '╮', '╰', '╯', '─', '│'),
    }
}

/// Break a stage name into at most `max_lines` lines of `width`, at hyphens and spaces.
fn wrap_label(name: &str, width: usize, max_lines: usize) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in name.chars() {
        cur.push(c);
        if c == '-' || c == ' ' {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for w in words {
        if line.chars().count() + w.trim_end().chars().count() > width && !line.is_empty() {
            lines.push(line.trim_end().to_string());
            line = String::new();
        }
        line.push_str(&w);
    }
    if !line.trim().is_empty() {
        lines.push(line.trim_end().to_string());
    }
    let mut out: Vec<String> = lines
        .into_iter()
        .map(|l| truncate(&l, width).trim_end().to_string())
        .collect();
    if out.len() > max_lines {
        out.truncate(max_lines);
        let last = out.last_mut().unwrap();
        *last = truncate(&format!("{last}…"), width).trim_end().to_string();
        if !last.ends_with('…') {
            last.pop();
            last.push('…');
        }
    }
    out
}

/// Stage boxes grow and shrink with the window between these widths.
const BOX_MIN: usize = 18;
const BOX_MAX: usize = 30;
const GAP: usize = 4;
const MARGIN: usize = 1;

/// The flowchart: each phase a band of stage boxes, left to right with arrows, wrapping onto
/// more rows; in Construction each box also shows one marker per unit.
fn flow_lines(wf: &Workflow, app: &App, width: usize) -> (Vec<Line<'static>>, usize) {
    if width < BOX_MIN + 2 * MARGIN {
        return flow_list(wf, app, width);
    }
    // As many boxes per row as fit (no more than the longest phase needs), then widen them to
    // fill the row.
    let widest = wf
        .phases
        .iter()
        .map(|p| p.stages.len())
        .max()
        .unwrap_or(1)
        .max(1);
    let fit = ((width - 2 * MARGIN + GAP) / (BOX_MIN + GAP)).max(1);
    let per_row = fit.min(widest);
    let box_w = ((width - 2 * MARGIN - (per_row - 1) * GAP) / per_row).clamp(BOX_MIN, BOX_MAX);
    let mut cv = Canvas::new(width);
    let mut sel_line = 0;
    let rows = app.flow_rows();
    let selected = rows.get(app.flow_sel).copied();
    let current = wf.current_position();
    let next_slug = wf.current.next_stage.as_deref().map(crate::model::slugify);
    let dim = Style::default().fg(theme::DIM);
    let first_center = MARGIN + box_w / 2;
    let mut y = 0;

    for (pi, ph) in wf.phases.iter().enumerate() {
        if pi > 0 {
            cv.put(first_center, y, "│", dim);
            cv.put(first_center, y + 1, "▼", dim);
            y += 2;
        }
        // Phase heading.
        let st = ph.status();
        let done = ph
            .stages
            .iter()
            .filter(|s| matches!(s.status, Status::Done | Status::Skipped))
            .count();
        let title = format!(" {} {} ", st.glyph(), ph.name);
        let count = format!(" {done}/{} ", ph.stages.len());
        cv.put(0, y, &"━".repeat(width), dim);
        cv.put(1, y, &title, theme::status(st).add_modifier(Modifier::BOLD));
        cv.put(
            width.saturating_sub(count.chars().count() + 1),
            y,
            &count,
            dim,
        );
        y += 1;

        // Units legend, with the lane picked by h/l.
        let lane = if selected.map(|s| s.0) == Some(pi) && app.unit_sel > 0 {
            Some(app.unit_sel - 1)
        } else {
            None
        };
        if !ph.units.is_empty() {
            let mut x = 1;
            cv.put(x, y, "units ", dim);
            x += 6;
            for (ui, u) in ph.units.iter().enumerate() {
                let us = u.status();
                let mut style = theme::status(us);
                if lane == Some(ui) {
                    style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
                }
                let label = format!("{} {}", us.glyph(), u.name);
                if x + label.chars().count() + 2 > width {
                    cv.put(x, y, "…", dim);
                    break;
                }
                cv.put(x, y, &label, style);
                x += label.chars().count() + 3;
            }
            y += 1;
            let hint = if lane.is_some() {
                "showing one unit · h/l: lane"
            } else {
                "markers: one per unit · h/l: lane"
            };
            cv.put(1, y, truncate(hint, width - 1).trim_end(), dim);
            y += 1;
        }
        y += 1;
        if ph.stages.is_empty() {
            cv.put(MARGIN + 1, y, "(no stages listed)", dim);
            y += 2;
            continue;
        }

        let has_units = !ph.units.is_empty();
        let box_h = if has_units { 5 } else { 4 };
        let inner = box_w - 4;
        let chunks: Vec<Vec<usize>> = (0..ph.stages.len())
            .collect::<Vec<_>>()
            .chunks(per_row)
            .map(|c| c.to_vec())
            .collect();
        for (ri, chunk) in chunks.iter().enumerate() {
            let top = y;
            for (ci, &si) in chunk.iter().enumerate() {
                let s = &ph.stages[si];
                let x = MARGIN + ci * (box_w + GAP);
                let is_sel = selected == Some((pi, si));
                if is_sel {
                    sel_line = top;
                }
                // With a lane picked, the box shows that unit's status.
                let status = lane
                    .and_then(|ui| ph.units.get(ui))
                    .and_then(|u| u.stages.iter().find(|x| x.slug == s.slug))
                    .map(|x| x.status)
                    .unwrap_or(s.status);
                let b = border_for(status, is_sel);
                let bstyle = if is_sel {
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD)
                } else if status == Status::Pending {
                    dim
                } else {
                    theme::status(status)
                };
                // Top border, with the status of a stage under way written into it.
                cv.put(
                    x,
                    top,
                    &format!("{}{}{}", b.0, b.4.to_string().repeat(box_w - 2), b.1),
                    bstyle,
                );
                if status.is_active() || status == Status::Failed {
                    let tag = format!(" {} ", truncate(status.label(), box_w - 6).trim_end());
                    cv.put(
                        x + 2,
                        top,
                        &tag,
                        theme::status(status).add_modifier(Modifier::BOLD),
                    );
                }
                // Body.
                for row in 1..box_h - 1 {
                    cv.put(x, top + row, &b.5.to_string(), bstyle);
                    cv.put(x + box_w - 1, top + row, &b.5.to_string(), bstyle);
                }
                let label = wrap_label(&s.name, inner - 2, 2);
                let text_style = if status == Status::Pending || status == Status::Skipped {
                    dim
                } else {
                    Style::default().add_modifier(if is_sel || status.is_active() {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    })
                };
                cv.put(x + 2, top + 1, status.glyph(), theme::status(status));
                for (li, l) in label.iter().enumerate() {
                    cv.put(x + 4, top + 1 + li, l, text_style);
                }
                if has_units {
                    let mut ux = x + 2;
                    if ph.units.len() * 2 <= inner {
                        for (ui, u) in ph.units.iter().enumerate() {
                            let us = u.stages.iter().find(|x| x.slug == s.slug).map(|x| x.status);
                            let (g, mut style) = match us {
                                Some(us) => (us.glyph(), theme::status(us)),
                                None => ("·", dim),
                            };
                            if lane == Some(ui) {
                                style = style.add_modifier(Modifier::REVERSED);
                            }
                            cv.put(ux, top + 3, g, style);
                            ux += 2;
                        }
                    } else {
                        let n = ph
                            .units
                            .iter()
                            .filter(|u| {
                                u.stages
                                    .iter()
                                    .any(|x| x.slug == s.slug && x.status == Status::Done)
                            })
                            .count();
                        let t = format!("{n}/{} units done", ph.units.len());
                        cv.put(ux, top + 3, truncate(&t, inner).trim_end(), dim);
                    }
                }
                // Bottom border, tagged with the agent on the current stage or `next`.
                cv.put(
                    x,
                    top + box_h - 1,
                    &format!("{}{}{}", b.2, b.4.to_string().repeat(box_w - 2), b.3),
                    bstyle,
                );
                let tag = if current == Some((pi, si)) {
                    Some((
                        format!(
                            " ⚙ {} ",
                            truncate(
                                wf.current.active_agent.as_deref().unwrap_or("current"),
                                box_w - 8
                            )
                            .trim_end()
                        ),
                        Style::default()
                            .fg(theme::CODE)
                            .add_modifier(Modifier::BOLD),
                    ))
                } else if next_slug.as_deref() == Some(s.slug.as_str()) {
                    Some((" next ".to_string(), dim))
                } else if status == Status::Skipped {
                    Some((" skipped ".to_string(), dim))
                } else {
                    None
                };
                if let Some((t, st)) = tag {
                    cv.put(x + 2, top + box_h - 1, &t, st);
                }
                if is_sel {
                    cv.shade(x + 1, top + 1, box_w - 2, box_h - 2, theme::SELECTED_BG);
                }
                // Arrow to the next box on this row.
                if ci + 1 < chunk.len() {
                    let ay = top + box_h / 2;
                    cv.put(x + box_w, ay, &format!("{}▶ ", "─".repeat(GAP - 2)), dim);
                }
            }
            y = top + box_h;
            // Wrap to the next row: down from the last box, back left, down into the first.
            if ri + 1 < chunks.len() {
                let last_center = MARGIN + (chunk.len() - 1) * (box_w + GAP) + box_w / 2;
                if last_center > first_center {
                    cv.put(first_center, y, "╭", dim);
                    cv.put(
                        first_center + 1,
                        y,
                        &"─".repeat(last_center - first_center - 1),
                        dim,
                    );
                    cv.put(last_center, y, "╯", dim);
                } else {
                    cv.put(first_center, y, "│", dim);
                }
                cv.put(first_center, y + 1, "▼", dim);
                y += 2;
            }
        }
        y += 1;
    }
    cv.ensure(y);
    let _ = cv.height();
    (cv.into_lines(), sel_line)
}

/// The flowchart for a window too narrow for boxes: one line per stage.
fn flow_list(wf: &Workflow, app: &App, width: usize) -> (Vec<Line<'static>>, usize) {
    let rows = app.flow_rows();
    let selected = rows.get(app.flow_sel).copied();
    let current = wf.current_position();
    let dim = Style::default().fg(theme::DIM);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut sel_line = 0;
    for (pi, ph) in wf.phases.iter().enumerate() {
        if pi > 0 {
            lines.push(Line::default());
        }
        let st = ph.status();
        lines.push(Line::from(Span::styled(
            truncate(&format!("{} {}", st.glyph(), ph.name), width)
                .trim_end()
                .to_string(),
            theme::status(st).add_modifier(Modifier::BOLD),
        )));
        let lane = if selected.map(|s| s.0) == Some(pi) && app.unit_sel > 0 {
            Some(app.unit_sel - 1)
        } else {
            None
        };
        if let Some(u) = lane.and_then(|ui| ph.units.get(ui)) {
            lines.push(Line::from(Span::styled(
                truncate(&format!("unit {}", u.name), width)
                    .trim_end()
                    .to_string(),
                dim,
            )));
        }
        for (si, s) in ph.stages.iter().enumerate() {
            let status = lane
                .and_then(|ui| ph.units.get(ui))
                .and_then(|u| u.stages.iter().find(|x| x.slug == s.slug))
                .map(|x| x.status)
                .unwrap_or(s.status);
            let is_sel = selected == Some((pi, si));
            if is_sel {
                sel_line = lines.len();
            }
            let mark = if current == Some((pi, si)) {
                "⚙"
            } else {
                " "
            };
            let name = truncate(&s.name, width.saturating_sub(4));
            let mut name_style = if matches!(status, Status::Pending | Status::Skipped) {
                dim
            } else {
                Style::default()
            };
            let mut glyph_style = theme::status(status);
            if is_sel {
                name_style = theme::selected();
                glyph_style = glyph_style.bg(theme::SELECTED_BG);
            }
            lines.push(Line::from(vec![
                Span::styled(mark.to_string(), Style::default().fg(theme::CODE)),
                Span::styled(format!("{} ", status.glyph()), glyph_style),
                Span::styled(name, name_style),
            ]));
        }
    }
    (lines, sel_line)
}

fn draw_stage_detail(f: &mut Frame, area: Rect, app: &App, wf: &Workflow) {
    let Some((pi, si)) = app.selected_stage() else {
        f.render_widget(
            Paragraph::new("No stages in the state file.").block(panel("Stage")),
            area,
        );
        return;
    };
    let ph = &wf.phases[pi];
    let s = &ph.stages[si];
    let unit = app.selected_unit_name();
    let unit_status = unit.as_ref().and_then(|u| {
        ph.units
            .iter()
            .find(|x| &x.name == u)
            .and_then(|x| x.stages.iter().find(|y| y.slug == s.slug))
            .map(|y| y.status)
    });
    let status = unit_status.unwrap_or(s.status);
    let dim = Style::default().fg(theme::DIM);
    let head = Style::default()
        .fg(theme::ACCENT2)
        .add_modifier(Modifier::BOLD);
    let mut l: Vec<Line> = Vec::new();
    let mut title = vec![Span::styled(
        s.name.clone(),
        Style::default().add_modifier(Modifier::BOLD),
    )];
    if let Some(u) = &unit {
        title.push(Span::styled(
            format!("  unit {u}"),
            Style::default().fg(theme::ACCENT),
        ));
    }
    l.push(Line::from(title));
    l.push(Line::from(vec![
        Span::styled(
            format!("{} {}", status.glyph(), status.label()),
            theme::status(status),
        ),
        Span::styled(format!("   {}", ph.name), dim),
        Span::styled(
            s.mode
                .clone()
                .map(|m| format!("   {m}"))
                .unwrap_or_default(),
            dim,
        ),
    ]));
    l.push(Line::default());
    l.push(Line::from(stages::describe(&s.slug)));
    l.push(Line::default());

    // Agents
    let is_current = wf.current_position() == Some((pi, si));
    let agents: Vec<_> = app.herdr.agents.iter().collect();
    if is_current || !agents.is_empty() {
        l.push(Line::from(Span::styled("Agents", head)));
        if is_current {
            if let Some(a) = &wf.current.active_agent {
                l.push(Line::from(vec![
                    Span::styled("  ⚙ ", Style::default().fg(theme::CODE)),
                    Span::raw(a.clone()),
                    Span::styled("  (state file)", dim),
                ]));
            }
        }
        for av in agents.iter().take(6) {
            l.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    format!("{:<8}", av.agent.status),
                    theme::agent_status(&av.agent.status),
                ),
                Span::raw(av.agent.label()),
            ]));
        }
        if let Some(e) = &app.herdr.error {
            l.push(Line::from(Span::styled(format!("  {e}"), dim)));
        }
        l.push(Line::default());
    }

    // Units
    if !ph.units.is_empty() {
        l.push(Line::from(Span::styled("Units", head)));
        for u in &ph.units {
            let us = u
                .stages
                .iter()
                .find(|x| x.slug == s.slug)
                .map(|x| x.status)
                .unwrap_or(Status::Pending);
            let mut spans = vec![
                Span::styled(format!("  {} ", us.glyph()), theme::status(us)),
                Span::raw(format!("{:<18}", u.name)),
                Span::styled(us.label(), theme::status(us)),
            ];
            if let Some(o) = &u.owner {
                spans.push(Span::styled(format!("  owner {o}"), dim));
            }
            l.push(Line::from(spans));
        }
        l.push(Line::default());
    }

    // Documents
    let files = app.stage_files(&s.slug, unit.as_deref());
    l.push(Line::from(vec![
        Span::styled("Documents", head),
        Span::styled("  enter: browse · o: open", dim),
    ]));
    if files.is_empty() {
        l.push(Line::from(Span::styled("  none yet", dim)));
    }
    for a in files.iter().take(8) {
        let mark = if a.is_questions { "? " } else { "  " };
        l.push(Line::from(vec![
            Span::styled(format!("  {mark}"), Style::default().fg(theme::WARN)),
            Span::raw(short_rel(&a.rel, &s.slug)),
        ]));
    }
    if files.len() > 8 {
        l.push(Line::from(Span::styled(
            format!("  … {} more", files.len() - 8),
            dim,
        )));
    }

    // Questions
    let qs = app.stage_questions(&s.slug, unit.as_deref());
    if !qs.is_empty() {
        let open = qs.iter().filter(|q| q.q.is_open()).count();
        l.push(Line::default());
        l.push(Line::from(vec![
            Span::styled("Questions", head),
            Span::styled(
                format!("  {open} open of {}", qs.len()),
                if open > 0 {
                    Style::default().fg(theme::WARN)
                } else {
                    dim
                },
            ),
            Span::styled("  a: answer", dim),
        ]));
        for q in qs.iter().take(5) {
            let (g, st) = if q.q.is_open() {
                ("○", Style::default().fg(theme::WARN))
            } else {
                ("✓", Style::default().fg(theme::OK))
            };
            let first = q.q.text.lines().next().unwrap_or(&q.q.heading).to_string();
            l.push(Line::from(vec![
                Span::styled(format!("  {g} "), st),
                Span::raw(first),
            ]));
        }
    }
    f.render_widget(
        Paragraph::new(l)
            .wrap(Wrap { trim: false })
            .block(panel("Stage")),
        area,
    );
}

/// `construction/widget-cart/nfr-requirements/x.md` → `x.md` under its stage folder;
/// other paths keep their last two parts.
fn short_rel(rel: &str, slug: &str) -> String {
    let parts: Vec<&str> = rel.split('/').collect();
    if let Some(i) = parts.iter().position(|p| *p == slug) {
        if i + 1 < parts.len() {
            return parts[i + 1..].join("/");
        }
    }
    parts[parts.len().saturating_sub(2)..].join("/")
}

// ----- Files -----

fn draw_files(f: &mut Frame, area: Rect, app: &App) {
    let (a, b) = two_panes(area, 80, 42, 40, Keep::First);
    let cols = [a.unwrap_or_default(), b.unwrap_or_default()];
    let files = app.visible_files();
    let items: Vec<ListItem> = files
        .iter()
        .map(|a| {
            let mut spans = Vec::new();
            if a.is_questions {
                let open = app
                    .questions
                    .iter()
                    .filter(|q| q.q.file == a.path && q.q.is_open())
                    .count();
                if open > 0 {
                    spans.push(Span::styled(
                        format!("?{open} "),
                        Style::default()
                            .fg(theme::WARN)
                            .add_modifier(Modifier::BOLD),
                    ));
                } else {
                    spans.push(Span::styled("✓  ", Style::default().fg(theme::OK)));
                }
            } else {
                spans.push(Span::raw("   "));
            }
            spans.push(Span::raw(a.rel.clone()));
            ListItem::new(Line::from(spans))
        })
        .collect();
    let title = match &app.file_filter {
        Some(fl) => format!(
            " Documents: {}{} (x: all) ",
            fl.stage,
            fl.unit
                .as_ref()
                .map(|u| format!(" / {u}"))
                .unwrap_or_default()
        ),
        None => format!(" Documents ({}) ", files.len()),
    };
    let mut state = ListState::default();
    if !files.is_empty() {
        state.select(Some(app.file_sel));
    }
    f.render_stateful_widget(
        List::new(items)
            .block(panel_owned(title))
            .highlight_style(theme::selected()),
        cols[0],
        &mut state,
    );
    if cols[1].area() == 0 {
        return;
    }
    let preview = files.get(app.file_sel).and_then(|a| {
        std::fs::read_to_string(&a.path)
            .ok()
            .map(|t| (a.rel.clone(), t))
    });
    match preview {
        Some((rel, text)) => {
            let p = Paragraph::new(Text::from(markdown::render(&text)))
                .wrap(Wrap { trim: false })
                .block(panel_owned(format!(" {rel} ")));
            f.render_widget(p, cols[1]);
        }
        None => f.render_widget(
            Paragraph::new(Span::styled(
                "No documents.",
                Style::default().fg(theme::DIM),
            ))
            .block(panel("Preview")),
            cols[1],
        ),
    }
}

// ----- Questions -----

fn draw_questions(f: &mut Frame, area: Rect, app: &App) {
    let (a, b) = two_panes(area, 80, 40, 35, Keep::Second);
    let cols = [a.unwrap_or_default(), b.unwrap_or_default()];
    let items: Vec<ListItem> = app
        .questions
        .iter()
        .map(|q| {
            let (g, st) = if q.q.is_open() {
                ("○ ", Style::default().fg(theme::WARN))
            } else {
                ("✓ ", Style::default().fg(theme::OK))
            };
            let where_ = q.stage.clone().unwrap_or_else(|| q.rel.clone());
            let first = q.q.text.lines().next().unwrap_or("").to_string();
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(g, st),
                    Span::styled(
                        format!("{} ", q.q.heading),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "{}{}",
                            where_,
                            q.unit
                                .as_ref()
                                .map(|u| format!(" / {u}"))
                                .unwrap_or_default()
                        ),
                        Style::default().fg(theme::DIM),
                    ),
                ]),
                Line::from(Span::raw(format!("  {first}"))),
            ])
        })
        .collect();
    let mut state = ListState::default();
    if !app.questions.is_empty() {
        state.select(Some(app.q_sel));
    }
    let title = format!(
        " Questions ({} open of {}) ",
        app.open_questions(),
        app.questions.len()
    );
    f.render_stateful_widget(
        List::new(items)
            .block(panel_owned(title))
            .highlight_style(theme::selected()),
        cols[0],
        &mut state,
    );

    let Some(item) = app.questions.get(app.q_sel) else {
        f.render_widget(
            Paragraph::new(Span::styled(
                "No question files found.",
                Style::default().fg(theme::DIM),
            ))
            .block(panel("Question")),
            cols[1],
        );
        return;
    };
    let q = &item.q;
    let dim = Style::default().fg(theme::DIM);
    let mut l: Vec<Line> = vec![
        Line::from(Span::styled(
            q.heading.clone(),
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(item.rel.clone(), dim)),
        Line::default(),
    ];
    for t in q.text.lines() {
        l.push(Line::from(markdown::inline(t, Style::default())));
    }
    l.push(Line::default());
    for (i, o) in q.options.iter().enumerate() {
        let chosen = app.q_choice.contains(&i);
        let mark = match (q.multi, chosen) {
            (true, true) => "[x]",
            (true, false) => "[ ]",
            (false, true) => "(•)",
            (false, false) => "( )",
        };
        let key = o.key.map(|c| format!("{c}) ")).unwrap_or_default();
        let style = if chosen {
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        l.push(Line::from(vec![
            Span::styled(
                format!(" {} ", i + 1),
                Style::default()
                    .fg(ratatui::style::Color::Black)
                    .bg(theme::DIM),
            ),
            Span::styled(format!(" {mark} {key}"), style),
            Span::styled(o.label.clone(), style),
        ]));
    }
    if q.options.is_empty() {
        l.push(Line::from(Span::styled(
            "(free-text question: press t to type an answer)",
            dim,
        )));
    }
    l.push(Line::default());
    let current = match &q.answer {
        Some(a) => Span::styled(
            a.clone(),
            Style::default().fg(theme::OK).add_modifier(Modifier::BOLD),
        ),
        None => Span::styled("(blank)", Style::default().fg(theme::WARN)),
    };
    l.push(Line::from(vec![
        Span::styled("In file:   [Answer]: ", dim),
        current,
    ]));
    if let Some(t) = &app.q_text {
        l.push(Line::from(vec![
            Span::styled("Your text: ", dim),
            Span::raw(t.clone()),
        ]));
    }
    let pending = crate::questions::format_answer(q, &app.q_choice, app.q_text.as_deref());
    if !pending.is_empty() {
        l.push(Line::from(vec![
            Span::styled("To write:  [Answer]: ", dim),
            Span::styled(
                pending,
                Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   (enter)", dim),
        ]));
    }
    if q.multi {
        l.push(Line::from(Span::styled(
            "Several choices allowed: number keys toggle.",
            dim,
        )));
    }
    f.render_widget(
        Paragraph::new(l)
            .wrap(Wrap { trim: false })
            .block(panel("Question")),
        cols[1],
    );
}

// ----- Gate -----

fn draw_gate(f: &mut Frame, area: Rect, app: &App) {
    let (a, b) = two_panes(area, 80, 34, 30, Keep::Second);
    let cols = [a.unwrap_or_default(), b.unwrap_or_default()];
    let dim = Style::default().fg(theme::DIM);
    let items: Vec<ListItem> = app
        .herdr
        .agents
        .iter()
        .map(|av| {
            let g = if av.waiting { "◆ " } else { "  " };
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(g, Style::default().fg(theme::GATE)),
                    Span::styled(
                        format!("{:<8}", av.agent.status),
                        theme::agent_status(&av.agent.status),
                    ),
                    Span::raw(av.agent.label()),
                ]),
                Line::from(Span::styled(
                    format!("    {}", av.agent.title.clone().unwrap_or_default()),
                    dim,
                )),
            ])
        })
        .collect();
    let mut state = ListState::default();
    if !app.herdr.agents.is_empty() {
        state.select(Some(app.gate_sel));
    }
    f.render_stateful_widget(
        List::new(items)
            .block(panel("Agents on this project"))
            .highlight_style(theme::selected()),
        cols[0],
        &mut state,
    );

    let mut l: Vec<Line> = Vec::new();
    if let Some(wf) = &app.wf {
        let waiting = wf.awaiting_approval();
        if !waiting.is_empty() {
            l.push(Line::from(vec![
                Span::styled("State file: ", dim),
                Span::styled(
                    format!("◆ awaiting approval: {}", waiting.join(", ")),
                    Style::default()
                        .fg(theme::GATE)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
            if let Some(a) = &wf.current.next_action {
                l.push(Line::from(vec![
                    Span::styled("Next action: ", dim),
                    Span::raw(a.clone()),
                ]));
            }
            l.push(Line::default());
        }
    }
    match app.herdr.agents.get(app.gate_sel) {
        None => {
            if let Some(e) = &app.herdr.error {
                l.push(Line::from(Span::styled(
                    e.clone(),
                    Style::default().fg(theme::WARN),
                )));
            } else {
                l.push(Line::from(Span::styled(
                    "No herdr agents found in this project's folder or workspace.",
                    dim,
                )));
            }
        }
        Some(av) if !av.waiting => {
            l.push(Line::from(vec![
                Span::raw(av.agent.label()),
                Span::styled(
                    format!(" is {}", av.agent.status),
                    theme::agent_status(&av.agent.status),
                ),
            ]));
            l.push(Line::from(Span::styled(
                "No prompt waiting. Options appear here when the agent asks.",
                dim,
            )));
            l.push(Line::from(Span::styled(
                "t: send a message to the agent",
                dim,
            )));
        }
        Some(av) => {
            l.push(Line::from(vec![
                Span::styled("◆ ", Style::default().fg(theme::GATE)),
                Span::styled(
                    av.agent.label(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(" is waiting for you", Style::default().fg(theme::GATE)),
            ]));
            l.push(Line::default());
            match &av.prompt {
                Some(p) => {
                    for q in &p.question {
                        l.push(Line::from(Span::styled(
                            q.clone(),
                            Style::default().add_modifier(Modifier::BOLD),
                        )));
                    }
                    l.push(Line::default());
                    for (i, (n, label)) in p.options.iter().enumerate() {
                        let cur = p.cursor == Some(i);
                        l.push(Line::from(vec![
                            Span::styled(
                                format!(" {n} "),
                                Style::default()
                                    .fg(ratatui::style::Color::Black)
                                    .bg(if cur { theme::ACCENT } else { theme::DIM }),
                            ),
                            Span::raw(" "),
                            Span::styled(
                                label.clone(),
                                if cur {
                                    Style::default()
                                        .fg(theme::ACCENT)
                                        .add_modifier(Modifier::BOLD)
                                } else {
                                    Style::default()
                                },
                            ),
                        ]));
                    }
                    if let Some(h) = &p.hint {
                        l.push(Line::from(Span::styled(format!("agent keys: {h}"), dim)));
                    }
                    l.push(Line::default());
                    let how = if p.cursor.is_some() {
                        "arrow keys and Enter"
                    } else {
                        "its number key"
                    };
                    l.push(Line::from(Span::styled(
                        format!("Press 1-{} to choose; the dashboard sends {how} to the agent. t: type a reply instead.", p.options.len()),
                        dim,
                    )));
                }
                None => {
                    l.push(Line::from(Span::styled(
                        "No choices found on its screen. t: type a reply, f: focus the agent.",
                        dim,
                    )));
                }
            }
            if let Some(screen) = &av.screen {
                l.push(Line::default());
                l.push(Line::from(Span::styled("── agent screen ──", dim)));
                let lines: Vec<&str> = screen.lines().filter(|x| !x.trim().is_empty()).collect();
                for s in lines.iter().skip(lines.len().saturating_sub(14)) {
                    l.push(Line::from(Span::styled(s.to_string(), dim)));
                }
            }
        }
    }
    f.render_widget(
        Paragraph::new(l)
            .wrap(Wrap { trim: false })
            .block(panel("Gate")),
        cols[1],
    );
}

// ----- Popups -----

/// Rows that `lines` take when wrapped inside a box `outer` columns wide.
fn wrapped_height(lines: &[Line], outer: u16) -> u16 {
    let inner = (outer as usize).saturating_sub(2).max(1);
    lines
        .iter()
        .map(|l| spans_width(&l.spans).max(1).div_ceil(inner))
        .sum::<usize>()
        .min(u16::MAX as usize) as u16
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn draw_input(f: &mut Frame, area: Rect, purpose: InputFor, buf: &str) {
    let r = centered(area, 70, 5);
    f.render_widget(Clear, r);
    let title = match purpose {
        InputFor::QuestionText => " Answer text (enter: keep · esc: cancel) ",
        InputFor::AgentText => " Message to the agent (enter: review · esc: cancel) ",
    };
    let p = Paragraph::new(Line::from(vec![
        Span::raw(buf.to_string()),
        Span::styled("▏", Style::default().fg(theme::ACCENT)),
    ]))
    .wrap(Wrap { trim: false })
    .block(panel_owned(title.to_string()).border_style(Style::default().fg(theme::ACCENT)));
    f.render_widget(p, r);
}

fn draw_confirm(f: &mut Frame, area: Rect, c: &Pending) {
    let (title, body): (&str, Vec<Line>) = match c {
        Pending::WriteAnswer { q, rel, answer } => {
            let what = if answer.is_empty() {
                "[Answer]:  (clear)".to_string()
            } else {
                format!("[Answer]: {answer}")
            };
            (
                " Write answer to file? ",
                vec![
                    Line::from(format!("{}  ({})", q.heading, rel)),
                    Line::default(),
                    Line::from(Span::styled(
                        what,
                        Style::default()
                            .fg(theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    )),
                ],
            )
        }
        Pending::SendKeys { pane, keys, label } => (
            " Choose this option in the agent? ",
            vec![
                Line::from(Span::styled(
                    label.clone(),
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::default(),
                Line::from(Span::styled(
                    format!("sends keys {} to {pane}", keys.join(" ")),
                    Style::default().fg(theme::DIM),
                )),
            ],
        ),
        Pending::SendLine { pane, text } => (
            " Send this to the agent? ",
            vec![
                Line::from(Span::styled(
                    text.clone(),
                    Style::default().fg(theme::ACCENT),
                )),
                Line::default(),
                Line::from(Span::styled(
                    format!("types it into {pane} and presses Enter"),
                    Style::default().fg(theme::DIM),
                )),
            ],
        ),
    };
    let mut body = body;
    body.push(Line::default());
    body.push(Line::from(Span::styled(
        "y / enter: yes    n / esc: no",
        Style::default().fg(theme::DIM),
    )));
    let r = centered(
        area,
        72,
        wrapped_height(&body, 72.min(area.width.saturating_sub(2))) + 2,
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(body)
            .alignment(Alignment::Left)
            .wrap(Wrap { trim: false })
            .block(panel_owned(title.to_string()).border_style(Style::default().fg(theme::GATE))),
        r,
    );
}

fn draw_help(f: &mut Frame, area: Rect) {
    let rows = [
        ("Views", ""),
        (
            "w d a g · tab",
            "workflow · documents · questions · approval gate · next view",
        ),
        ("r", "reload now (it also reloads every second)"),
        ("i", "next intent (V2)"),
        ("q · ctrl+c", "quit"),
        ("Workflow", ""),
        ("j k · h l", "move between stages · between unit lanes"),
        (
            "enter · o",
            "browse the stage's documents · open the first one",
        ),
        ("s · c", "open aidlc-state.md · jump to the current stage"),
        ("Questions", ""),
        ("1-9", "choose an option (toggles when several are allowed)"),
        ("t", "type an answer, or the text for 'Other'"),
        (
            "enter · u",
            "write [Answer]: into the file · clear a written answer",
        ),
        ("Approval gate", ""),
        ("1-9", "choose that option in the waiting agent"),
        ("t · f", "type a reply to the agent · focus its pane"),
    ];
    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, v)| {
            if v.is_empty() {
                Line::from(Span::styled(
                    k.to_string(),
                    Style::default()
                        .fg(theme::ACCENT2)
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(vec![
                    Span::styled(format!("  {k:<16}"), Style::default().fg(theme::ACCENT)),
                    Span::raw(v.to_string()),
                ])
            }
        })
        .collect();
    let r = centered(
        area,
        80,
        wrapped_height(&lines, 80.min(area.width.saturating_sub(2))) + 2,
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel("Keys (any key closes)")),
        r,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::app::{AgentView, Pending};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    const SCREEN: &str = "Bash command\n\n  npm test -- widget-cart\n\nDo you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again for npm test commands\n  3. No, and tell Claude what to do differently (esc)\n";

    fn app(fixture: &str) -> App {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture);
        let mut app = App::new(root, None);
        let json = r#"{"result":{"agents":[{"pane_id":"w1:p1","agent":"claude","agent_status":"blocked","workspace_id":"w1","cwd":"/x"}]}}"#;
        let agent = crate::herdr::parse_agent_list(json).remove(0);
        app.herdr.agents = vec![AgentView {
            agent,
            waiting: true,
            screen: Some(SCREEN.into()),
            prompt: crate::herdr::parse_prompt(SCREEN),
        }];
        app
    }

    fn render(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        let buf = t.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n")
            .collect()
    }

    #[test]
    fn every_view_draws_at_every_size() {
        for fixture in ["v1", "v2"] {
            let mut a = app(fixture);
            assert!(a.wf.is_some(), "{fixture} did not load");
            let sizes = (0..=220u16)
                .step_by(7)
                .flat_map(|w| [0u16, 1, 5, 8, 12, 18, 24, 40, 70].map(|h| (w.max(1), h.max(1))));
            for (w, h) in sizes.collect::<Vec<_>>() {
                for view in View::ALL {
                    a.view = view;
                    for unit in [0, 1] {
                        a.unit_sel = unit;
                        render(&a, w, h);
                    }
                }
                a.show_help = true;
                render(&a, w, h);
                a.show_help = false;
                a.confirm = Some(Pending::SendLine {
                    pane: "w1:p1".into(),
                    text: "a long reply ".repeat(12),
                });
                render(&a, w, h);
                a.confirm = None;
            }
        }
    }

    #[test]
    fn flowchart_fits_the_window() {
        let mut a = app("v2");
        a.view = View::Flow;
        for w in [30u16, 50, 80, 99, 100, 140, 200] {
            let out = render(&a, w, 40);
            // The stage boxes and their arrows stay inside the window: no box is cut off on
            // the right, so every row with a box's top-left corner has its top-right corner.
            for line in out.lines() {
                let opens = line.matches(['╭', '┏']).count();
                // A wrap connector's `╭` is closed by a `╯` with no `╰` beside it.
                let closes = line.matches(['╮', '┓']).count() + line.matches('╯').count()
                    - line.matches('╰').count();
                assert_eq!(opens, closes, "width {w}: {line}");
            }
            assert!(out.contains("requirements"), "width {w}:\n{out}");
        }
        // Too narrow for boxes (narrower than the window minimum allows): one stage a line.
        let wf = a.wf.as_ref().unwrap();
        let (lines, _) = flow_lines(wf, &a, 15);
        let out: String = lines.iter().map(|l| l.to_string() + "\n").collect();
        assert!(!out.contains('╭'), "{out}");
        assert!(out.contains("nfr-requir"), "{out}");
    }
}
