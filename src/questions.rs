//! Question files (`*-questions.md` and plans with `[Answer]:` tags): read them, and write an
//! answer back into the `[Answer]:` line.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QOption {
    /// The option letter, or `None` for unlettered options such as `- Looks correct`.
    pub key: Option<char>,
    pub label: String,
    pub is_other: bool,
}

#[derive(Clone, Debug)]
pub struct Question {
    pub file: PathBuf,
    /// Heading text, such as `Question 2`.
    pub heading: String,
    /// Position among the questions of its file, from 0.
    pub ordinal: usize,
    pub text: String,
    pub options: Vec<QOption>,
    /// The filled answer, or `None` while the tag is blank.
    pub answer: Option<String>,
    /// Zero-based line of the `[Answer]:` tag.
    pub answer_line: usize,
    /// The question asks for one or more choices (`select all that apply`).
    pub multi: bool,
}

impl Question {
    pub fn is_open(&self) -> bool {
        self.answer.is_none()
    }
}

fn answer_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*)(?:\*\*)?\[Answer\]:(?:\*\*)?\s*(.*?)\s*$").unwrap())
}

fn option_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^\s*(?:[-*]\s+)?\**([A-Z])[).:]\**\s+(.+?)\s*$").unwrap())
}

fn heading_level(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let n = t.chars().take_while(|c| *c == '#').count();
    if n >= 1 && t[n..].starts_with(' ') {
        Some((n, t[n..].trim()))
    } else {
        None
    }
}

fn is_blank_answer(a: &str) -> bool {
    a.trim().chars().all(|c| c == '_' || c.is_whitespace())
}

pub fn parse_file(path: &Path) -> Vec<Question> {
    fs::read_to_string(path)
        .map(|t| parse_text(&t, path))
        .unwrap_or_default()
}

/// Split the text into heading blocks and keep the ones holding an `[Answer]:` tag.
pub fn parse_text(text: &str, path: &Path) -> Vec<Question> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut in_code = false;
    // Block starts: (line index, heading text, level)
    let mut blocks: Vec<(usize, String, usize)> = Vec::new();
    for (idx, l) in lines.iter().enumerate() {
        if l.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if let Some((lvl, h)) = heading_level(l) {
            if lvl >= 2 {
                blocks.push((idx, h.to_string(), lvl));
            }
        }
    }
    while i < blocks.len() {
        let (start, heading, _lvl) = &blocks[i];
        let end = blocks.get(i + 1).map(|b| b.0).unwrap_or(lines.len());
        i += 1;
        let body = &lines[start + 1..end];
        let Some(rel_ans) = body.iter().position(|l| answer_re().is_match(l)) else {
            continue;
        };
        let ans_line = start + 1 + rel_ans;
        let caps = answer_re().captures(lines[ans_line]).unwrap();
        let raw_answer = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        // Answers may continue on the following lines until a blank line or a heading.
        let mut answer = raw_answer.to_string();
        if is_blank_answer(&answer) {
            answer.clear();
        }
        let mut options = Vec::new();
        let mut text_lines = Vec::new();
        let mut seen_option = false;
        for l in &body[..rel_ans] {
            let t = l.trim();
            if let Some(c) = option_re().captures(l) {
                let label = c[2].trim().to_string();
                let is_other = label.to_ascii_lowercase().starts_with("other");
                options.push(QOption {
                    key: c[1].chars().next(),
                    label,
                    is_other,
                });
                seen_option = true;
            } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                if !seen_option || options.iter().all(|o| o.key.is_none()) {
                    // Unlettered choice list (summary confirmation).
                    if !b.starts_with('[') {
                        options.push(QOption {
                            key: None,
                            label: b.trim().to_string(),
                            is_other: false,
                        });
                        seen_option = true;
                        continue;
                    }
                }
                text_lines.push(t.to_string());
            } else if !t.is_empty() && !seen_option {
                text_lines.push(t.to_string());
            }
        }
        let text = text_lines.join("\n");
        let multi = text.to_ascii_lowercase().contains("select all")
            || text.to_ascii_lowercase().contains("choose all")
            || text.to_ascii_lowercase().contains("more than one");
        let ordinal = out.len();
        out.push(Question {
            file: path.to_path_buf(),
            heading: heading.clone(),
            ordinal,
            text,
            options,
            answer: Some(answer).filter(|a| !a.is_empty()),
            answer_line: ans_line,
            multi,
        });
    }
    out
}

/// Build the answer text for the chosen options and optional free text.
///
/// Lettered options are written as letters (`B`, or `A, C` for several), as the AI-DLC question
/// format asks. Unlettered options are written as their exact label (`Looks correct`). Free text
/// for an `Other` option follows its letter: `X - <text>`.
pub fn format_answer(q: &Question, selected: &[usize], text: Option<&str>) -> String {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    let chosen: Vec<&QOption> = selected.iter().filter_map(|i| q.options.get(*i)).collect();
    if chosen.is_empty() {
        return text.unwrap_or("").to_string();
    }
    if chosen.iter().all(|o| o.key.is_none()) {
        let labels: Vec<&str> = chosen.iter().map(|o| o.label.as_str()).collect();
        let base = labels.join(", ");
        return match text {
            Some(t) => format!("{base} - {t}"),
            None => base,
        };
    }
    let letters: Vec<String> = chosen
        .iter()
        .map(|o| {
            o.key
                .map(|c| c.to_string())
                .unwrap_or_else(|| o.label.clone())
        })
        .collect();
    let base = letters.join(", ");
    match text {
        Some(t) => format!("{base} - {t}"),
        None => base,
    }
}

/// Write `answer` into the question's `[Answer]:` tag. The file is read again first, and the
/// write is refused if the question is no longer where it was read.
pub fn write_answer(q: &Question, answer: &str) -> Result<()> {
    if answer.contains('\n') {
        bail!("an answer must fit on one line");
    }
    let text =
        fs::read_to_string(&q.file).with_context(|| format!("reading {}", q.file.display()))?;
    let fresh = parse_text(&text, &q.file);
    let target = fresh
        .iter()
        .find(|f| f.heading == q.heading && f.ordinal == q.ordinal)
        .or_else(|| {
            fresh
                .iter()
                .find(|f| f.heading == q.heading && f.text == q.text)
        })
        .with_context(|| {
            format!(
                "question '{}' is no longer in {}",
                q.heading,
                q.file.display()
            )
        })?;
    let line_ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let line = &lines[target.answer_line];
    let caps = answer_re().captures(line).context("answer tag moved")?;
    let indent = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let bold = line.trim_start().starts_with("**[Answer]:**");
    let tag = if bold { "**[Answer]:**" } else { "[Answer]:" };
    lines[target.answer_line] = if answer.is_empty() {
        format!("{indent}{tag}")
    } else {
        format!("{indent}{tag} {answer}")
    };
    let mut out = lines.join(line_ending);
    if text.ends_with('\n') {
        out.push_str(line_ending);
    }
    let tmp = q.file.with_extension("md.aidlc-dashboard.tmp");
    fs::write(&tmp, out).with_context(|| format!("writing {}", tmp.display()))?;
    fs::rename(&tmp, &q.file).with_context(|| format!("replacing {}", q.file.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Questions\n\n## Question 1\nWhich store?\n\nA) Local\n\nB) Server\n\nX) Other (please describe after [Answer]: tag below)\n\n[Answer]:\n\n## Question 2\nPick all that apply (select all that apply)\n\nA) One\n\nB) Two\n\n[Answer]: A\n\n## Consolidated Summary Confirmation\nDoes this all look correct?\n\n- Looks correct\n- Request changes\n\n[Answer]:\n";

    #[test]
    fn parses_blocks() {
        let qs = parse_text(SAMPLE, Path::new("q.md"));
        assert_eq!(qs.len(), 3);
        assert_eq!(qs[0].text, "Which store?");
        assert_eq!(qs[0].options.len(), 3);
        assert!(qs[0].options[2].is_other);
        assert!(qs[0].is_open());
        assert_eq!(qs[1].answer.as_deref(), Some("A"));
        assert!(qs[1].multi);
        assert_eq!(
            qs[2].options[0],
            QOption {
                key: None,
                label: "Looks correct".into(),
                is_other: false
            }
        );
    }

    #[test]
    fn formats_answers() {
        let qs = parse_text(SAMPLE, Path::new("q.md"));
        assert_eq!(format_answer(&qs[0], &[1], None), "B");
        assert_eq!(format_answer(&qs[0], &[2], Some("Redis")), "X - Redis");
        assert_eq!(format_answer(&qs[1], &[0, 1], None), "A, B");
        assert_eq!(format_answer(&qs[2], &[0], None), "Looks correct");
        assert_eq!(format_answer(&qs[0], &[], Some("free")), "free");
    }

    #[test]
    fn writes_back_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x-questions.md");
        fs::write(&p, SAMPLE).unwrap();
        let qs = parse_file(&p);
        write_answer(&qs[0], "B").unwrap();
        write_answer(&qs[2], "Looks correct").unwrap();
        let after = fs::read_to_string(&p).unwrap();
        assert_eq!(
            after,
            SAMPLE
                .replacen(
                    "[Answer]:\n\n## Question 2",
                    "[Answer]: B\n\n## Question 2",
                    1
                )
                .replacen(
                    "Request changes\n\n[Answer]:\n",
                    "Request changes\n\n[Answer]: Looks correct\n",
                    1
                )
        );
        let qs = parse_file(&p);
        assert_eq!(qs[0].answer.as_deref(), Some("B"));
        assert_eq!(qs[1].answer.as_deref(), Some("A"));
    }
}
