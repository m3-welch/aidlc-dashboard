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

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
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
    let mut l1 = vec![
        Span::styled(
            " AI-DLC ",
            Style::default()
                .fg(ratatui::style::Color::Black)
                .bg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(name, Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("  {}", wf.layout.label()),
            Style::default().fg(theme::DIM),
        ),
    ];
    if let Some(i) = &wf.intent {
        l1.push(Span::styled(
            format!("  {}/{}", wf.space.clone().unwrap_or_default(), i),
            Style::default().fg(theme::DIM),
        ));
    }
    for key in ["Scope", "Depth", "Project Type"] {
        if let Some(v) = wf.field(key) {
            l1.push(Span::styled(
                format!("  {}: {v}", key.to_ascii_lowercase()),
                Style::default().fg(theme::DIM),
            ));
        }
    }
    let cur = &wf.current;
    let mut l2 = vec![Span::raw(" ")];
    l2.extend(kv(
        "phase",
        cur.lifecycle_phase.clone().unwrap_or_else(|| "-".into()),
        Style::default().fg(theme::ACCENT),
    ));
    l2.push(sep());
    l2.extend(kv(
        "stage",
        cur.current_stage.clone().unwrap_or_else(|| "-".into()),
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD),
    ));
    if let Some(s) = &cur.status {
        l2.push(sep());
        l2.extend(kv("status", s.clone(), Style::default()));
    }
    if let Some(a) = &cur.active_agent {
        l2.push(sep());
        l2.extend(kv("agent", a.clone(), Style::default().fg(theme::CODE)));
    }
    if let Some(u) = &cur.last_updated {
        l2.push(sep());
        l2.extend(kv("updated", u.clone(), Style::default().fg(theme::DIM)));
    }
    f.render_widget(Paragraph::new(vec![Line::from(l1), Line::from(l2)]), area);
}

fn draw_tabs(f: &mut Frame, area: Rect, app: &App) {
    let mut spans = vec![Span::raw(" ")];
    for v in View::ALL {
        let mut label = format!("{} {}", v.key(), v.title());
        match v {
            View::Questions => {
                let n = app.open_questions();
                if n > 0 {
                    label.push_str(&format!(" ({n} open)"));
                }
            }
            View::Gate => {
                let n = app.blocked_agents().len();
                if n > 0 {
                    label.push_str(&format!(" ({n} waiting)"));
                }
            }
            View::Files => label.push_str(&format!(" ({})", app.artifacts.len())),
            View::Flow => {}
        }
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

fn gate_banner(app: &App) -> Option<Line<'static>> {
    if let Some(av) = app.blocked_agents().first() {
        let q = av
            .prompt
            .as_ref()
            .and_then(|p| p.question.last().cloned())
            .unwrap_or_else(|| "waiting for your input".into());
        return Some(Line::from(format!(
            " ◆ APPROVAL GATE  {} : {}   (press g)",
            av.agent.label(),
            q
        )));
    }
    let wf = app.wf.as_ref()?;
    let waiting = wf.awaiting_approval();
    if !waiting.is_empty() {
        return Some(Line::from(format!(
            " ◆ Awaiting approval: {}   (press g)",
            waiting.join(", ")
        )));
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
            View::Flow => "j/k stage · h/l unit · enter documents · o open · s state file · c current · i intent · ? help · q quit",
            View::Files => "j/k move · enter open · x clear filter · s state file · tab view · q quit",
            View::Questions => "j/k question · 1-9 choose · t type · enter write answer · u clear · o open file · q quit",
            View::Gate => "j/k agent · 1-9 choose option · t type reply · f focus agent · q quit",
        }
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {hints}"),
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
    let cols = if area.width >= 100 {
        Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)]).split(area)
    } else {
        Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)]).split(area)
    };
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
    draw_stage_detail(f, cols[1], app, wf);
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

const BOX_W: usize = 22;
const GAP: usize = 4;
const MARGIN: usize = 1;

/// The flowchart: each phase a band of stage boxes, left to right with arrows, wrapping onto
/// more rows; in Construction each box also shows one marker per unit.
fn flow_lines(wf: &Workflow, app: &App, width: usize) -> (Vec<Line<'static>>, usize) {
    let width = width.max(BOX_W + 2);
    let mut cv = Canvas::new(width);
    let mut sel_line = 0;
    let rows = app.flow_rows();
    let selected = rows.get(app.flow_sel).copied();
    let current = wf.current_position();
    let next_slug = wf.current.next_stage.as_deref().map(crate::model::slugify);
    let dim = Style::default().fg(theme::DIM);
    let per_row = ((width - MARGIN + GAP) / (BOX_W + GAP)).max(1);
    let first_center = MARGIN + BOX_W / 2;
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
            cv.put(
                1,
                y,
                if lane.is_some() {
                    "showing one unit · h/l: lane"
                } else {
                    "markers: one per unit · h/l: lane"
                },
                dim,
            );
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
        let inner = BOX_W - 4;
        let chunks: Vec<Vec<usize>> = (0..ph.stages.len())
            .collect::<Vec<_>>()
            .chunks(per_row)
            .map(|c| c.to_vec())
            .collect();
        for (ri, chunk) in chunks.iter().enumerate() {
            let top = y;
            for (ci, &si) in chunk.iter().enumerate() {
                let s = &ph.stages[si];
                let x = MARGIN + ci * (BOX_W + GAP);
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
                    &format!("{}{}{}", b.0, b.4.to_string().repeat(BOX_W - 2), b.1),
                    bstyle,
                );
                if status.is_active() || status == Status::Failed {
                    let tag = format!(" {} ", status.label());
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
                    cv.put(x + BOX_W - 1, top + row, &b.5.to_string(), bstyle);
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
                        cv.put(
                            ux,
                            top + 3,
                            &format!("{n}/{} units done", ph.units.len()),
                            dim,
                        );
                    }
                }
                // Bottom border, tagged with the agent on the current stage or `next`.
                cv.put(
                    x,
                    top + box_h - 1,
                    &format!("{}{}{}", b.2, b.4.to_string().repeat(BOX_W - 2), b.3),
                    bstyle,
                );
                let tag = if current == Some((pi, si)) {
                    Some((
                        format!(
                            " ⚙ {} ",
                            truncate(
                                wf.current.active_agent.as_deref().unwrap_or("current"),
                                BOX_W - 8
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
                    cv.shade(x + 1, top + 1, BOX_W - 2, box_h - 2, theme::SELECTED_BG);
                }
                // Arrow to the next box on this row.
                if ci + 1 < chunk.len() {
                    let ay = top + box_h / 2;
                    cv.put(x + BOX_W, ay, &format!("{}▶ ", "─".repeat(GAP - 2)), dim);
                }
            }
            y = top + box_h;
            // Wrap to the next row: down from the last box, back left, down into the first.
            if ri + 1 < chunks.len() {
                let last_center = MARGIN + (chunk.len() - 1) * (BOX_W + GAP) + BOX_W / 2;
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
    let cols =
        Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)]).split(area);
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
    let cols =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).split(area);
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
    let cols =
        Layout::horizontal([Constraint::Percentage(34), Constraint::Percentage(66)]).split(area);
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
    let r = centered(area, 72, body.len() as u16 + 2);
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
    let r = centered(area, 80, lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(panel("Keys (any key closes)")),
        r,
    );
}
