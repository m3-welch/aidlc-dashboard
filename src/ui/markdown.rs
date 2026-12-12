//! A small Markdown-to-ratatui renderer: headings, lists, checkboxes, code blocks, tables,
//! quotes, inline bold/italic/code, and highlighted `[Answer]:` tags.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::theme;

pub fn render(text: &str) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut in_code = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_code = !in_code;
            let lang = t.trim_start_matches(['`', '~']).trim();
            if in_code && !lang.is_empty() {
                out.push(Line::from(Span::styled(
                    format!(" {lang} "),
                    Style::default()
                        .fg(theme::DIM)
                        .add_modifier(Modifier::ITALIC),
                )));
            }
            continue;
        }
        if in_code {
            out.push(Line::from(Span::styled(
                format!("  {line}"),
                Style::default().fg(theme::CODE),
            )));
            continue;
        }
        if let Some(h) = heading(t) {
            let (lvl, txt) = h;
            let style = match lvl {
                1 => Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                2 => Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
                _ => Style::default()
                    .fg(theme::ACCENT2)
                    .add_modifier(Modifier::BOLD),
            };
            if lvl <= 2 && !out.is_empty() {
                out.push(Line::default());
            }
            out.push(Line::from(Span::styled(txt.to_string(), style)));
            continue;
        }
        if t.starts_with("<!--") {
            continue;
        }
        if t.starts_with('|') {
            if t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                out.push(Line::from(Span::styled(
                    t.replace('-', "─").replace('|', "┼").replace(':', "─"),
                    Style::default().fg(theme::DIM),
                )));
            } else {
                let mut spans = Vec::new();
                for (i, cell) in t.trim_matches('|').split('|').enumerate() {
                    spans.push(Span::styled(
                        if i == 0 { "│ " } else { " │ " },
                        Style::default().fg(theme::DIM),
                    ));
                    spans.extend(inline(cell.trim(), Style::default()));
                }
                spans.push(Span::styled(" │", Style::default().fg(theme::DIM)));
                out.push(Line::from(spans));
            }
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            let mut spans = vec![Span::styled("▌ ", Style::default().fg(theme::DIM))];
            spans.extend(inline(
                q.trim(),
                Style::default().add_modifier(Modifier::ITALIC),
            ));
            out.push(Line::from(spans));
            continue;
        }
        if let Some(rest) = t
            .strip_prefix("[Answer]:")
            .or_else(|| t.strip_prefix("**[Answer]:**"))
        {
            let ans = rest.trim();
            let (label, style) = if ans.is_empty() || ans.chars().all(|c| c == '_') {
                (
                    "(unanswered)".to_string(),
                    Style::default()
                        .fg(theme::WARN)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                (
                    ans.to_string(),
                    Style::default().fg(theme::OK).add_modifier(Modifier::BOLD),
                )
            };
            out.push(Line::from(vec![
                Span::styled(
                    "[Answer]: ",
                    Style::default()
                        .fg(theme::ACCENT2)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(label, style),
            ]));
            continue;
        }
        let indent = line.len() - t.len();
        let pad = " ".repeat(indent);
        if let Some(item) = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("+ "))
        {
            let (mark, rest, style) = if let Some(r) = item
                .strip_prefix("[x] ")
                .or_else(|| item.strip_prefix("[X] "))
            {
                ("✓ ", r, Style::default().fg(theme::OK))
            } else if let Some(r) = item.strip_prefix("[ ] ") {
                ("☐ ", r, Style::default().fg(theme::DIM))
            } else {
                ("• ", item, Style::default().fg(theme::ACCENT2))
            };
            let mut spans = vec![Span::raw(pad), Span::styled(mark, style)];
            spans.extend(inline(rest, Style::default()));
            out.push(Line::from(spans));
            continue;
        }
        if let Some((num, rest)) = numbered(t) {
            let mut spans = vec![
                Span::raw(pad),
                Span::styled(format!("{num} "), Style::default().fg(theme::ACCENT2)),
            ];
            spans.extend(inline(rest, Style::default()));
            out.push(Line::from(spans));
            continue;
        }
        if t == "---" || t == "***" {
            out.push(Line::from(Span::styled(
                "─".repeat(40),
                Style::default().fg(theme::DIM),
            )));
            continue;
        }
        let mut spans = vec![Span::raw(pad)];
        spans.extend(inline(t, Style::default()));
        out.push(Line::from(spans));
    }
    out
}

fn heading(t: &str) -> Option<(usize, &str)> {
    let n = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&n) && t[n..].starts_with(' ') {
        Some((n, t[n..].trim()))
    } else {
        None
    }
}

fn numbered(t: &str) -> Option<(&str, &str)> {
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = &t[digits..];
    if rest.starts_with(". ") || rest.starts_with(") ") {
        Some((&t[..digits + 1], &rest[2..]))
    } else {
        None
    }
}

/// Inline `**bold**`, `*italic*`/`_italic_`, and `` `code` ``.
pub fn inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|x| *x == '`') {
                flush(&mut buf, &mut spans, base);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(code, base.fg(theme::CODE)));
                i += end + 2;
                continue;
            }
        }
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            if let Some(end) = find_seq(&chars, i + 2, &['*', '*']) {
                flush(&mut buf, &mut spans, base);
                let inner: String = chars[i + 2..end].iter().collect();
                spans.extend(inline(&inner, base.add_modifier(Modifier::BOLD)));
                i = end + 2;
                continue;
            }
        }
        if (c == '*' || c == '_')
            && chars.get(i + 1).is_some_and(|n| !n.is_whitespace())
            && (i == 0 || !chars[i - 1].is_alphanumeric())
        {
            if let Some(end) = chars[i + 1..].iter().position(|x| *x == c) {
                let end = i + 1 + end;
                if end > i + 1 && chars.get(end + 1).is_none_or(|n| !n.is_alphanumeric()) {
                    flush(&mut buf, &mut spans, base);
                    let inner: String = chars[i + 1..end].iter().collect();
                    spans.push(Span::styled(inner, base.add_modifier(Modifier::ITALIC)));
                    i = end + 1;
                    continue;
                }
            }
        }
        buf.push(c);
        i += 1;
    }
    flush(&mut buf, &mut spans, base);
    spans
}

fn find_seq(chars: &[char], from: usize, seq: &[char]) -> Option<usize> {
    (from..chars.len().saturating_sub(seq.len() - 1)).find(|&i| chars[i..].starts_with(seq))
}

#[allow(dead_code)]
pub fn plain_color(c: Color) -> Style {
    Style::default().fg(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn renders_basics() {
        let lines = render(
            "# Title\n\n- [x] done\n- item **bold** and `code`\n[Answer]:\n```\nlet x = 1;\n```\n",
        );
        let all: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(all[0], "Title");
        assert!(all.contains(&"✓ done".to_string()));
        assert!(all.contains(&"• item bold and code".to_string()));
        assert!(all.contains(&"[Answer]: (unanswered)".to_string()));
        assert!(all.contains(&"  let x = 1;".to_string()));
    }
}
