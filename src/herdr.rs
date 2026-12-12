//! Talk to herdr through its CLI (`HERDR_BIN_PATH`): find the agents working on this project,
//! read a blocked agent's screen, and answer its multiple-choice prompt.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use regex::Regex;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub pane_id: String,
    pub name: Option<String>,
    /// Agent kind, such as `claude` or `codex`.
    pub kind: Option<String>,
    /// `idle`, `working`, `blocked`, `done` or `unknown`.
    pub status: String,
    pub workspace_id: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
}

impl Agent {
    pub fn label(&self) -> String {
        let kind = self.kind.clone().unwrap_or_else(|| "agent".into());
        match &self.name {
            Some(n) => format!("{n} ({kind}, {})", self.pane_id),
            None => format!("{kind} {}", self.pane_id),
        }
    }

    pub fn is_blocked(&self) -> bool {
        self.status == "blocked"
    }

    /// herdr could not classify the screen; it may still show a prompt herdr does not know.
    pub fn is_unclassified(&self) -> bool {
        self.status == "unknown"
    }
}

/// The herdr binary to call, or `None` outside herdr.
pub fn bin() -> Option<String> {
    if let Ok(p) = std::env::var("HERDR_BIN_PATH") {
        if !p.is_empty() {
            return Some(p);
        }
    }
    if std::env::var("HERDR_ENV").is_ok() || std::env::var("HERDR_SOCKET_PATH").is_ok() {
        return Some("herdr".into());
    }
    None
}

fn run(args: &[&str]) -> Result<String> {
    let bin = bin().context("not running inside herdr")?;
    let out = Command::new(&bin)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {bin} {}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = if err.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            err.trim().to_string()
        };
        bail!("herdr {}: {}", args.join(" "), msg);
    }
    Ok(stdout)
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(|x| x.as_str())
        .map(|x| x.to_string())
        .filter(|x| !x.is_empty())
}

/// Parse `herdr agent list` output: `{"result": {"agents": [...]}}` (any nesting).
pub fn parse_agent_list(json: &str) -> Vec<Agent> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    fn find_agents(v: &Value) -> Option<&Vec<Value>> {
        match v {
            Value::Object(m) => {
                if let Some(Value::Array(a)) = m.get("agents") {
                    return Some(a);
                }
                m.values().find_map(find_agents)
            }
            _ => None,
        }
    }
    find_agents(&v)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Agent {
                        pane_id: s(a, "pane_id")?,
                        name: s(a, "name"),
                        kind: s(a, "agent").or_else(|| s(a, "display_agent")),
                        status: s(a, "agent_status").unwrap_or_else(|| "unknown".into()),
                        workspace_id: s(a, "workspace_id"),
                        cwd: s(a, "foreground_cwd").or_else(|| s(a, "cwd")),
                        title: s(a, "terminal_title_stripped").or_else(|| s(a, "title")),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Agents working on this project: those whose folder is inside it (or holds it), or that share
/// this pane's workspace. Our own pane is left out.
pub fn project_agents(project_root: &Path) -> Result<Vec<Agent>> {
    let all = parse_agent_list(&run(&["agent", "list"])?);
    let me = std::env::var("HERDR_PANE_ID").ok();
    let ws = std::env::var("HERDR_WORKSPACE_ID").ok();
    let root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    Ok(all
        .into_iter()
        .filter(|a| me.as_deref() != Some(a.pane_id.as_str()))
        .filter(|a| {
            let in_project = a.cwd.as_deref().is_some_and(|c| {
                let c = Path::new(c)
                    .canonicalize()
                    .unwrap_or_else(|_| Path::new(c).to_path_buf());
                c.starts_with(&root) || root.starts_with(&c) && c.components().count() > 2
            });
            in_project || (ws.is_some() && a.workspace_id == ws)
        })
        .collect())
}

pub fn read_screen(pane: &str) -> Result<String> {
    run(&["agent", "read", pane, "--source", "visible"])
        .or_else(|_| run(&["pane", "read", pane, "--source", "visible"]))
}

pub fn send_keys(pane: &str, keys: &[&str]) -> Result<()> {
    let mut args = vec!["agent", "send-keys", pane];
    args.extend_from_slice(keys);
    run(&args).map(|_| ())
}

/// Type text into the agent and press Enter (works while the agent is blocked).
pub fn send_line(pane: &str, text: &str) -> Result<()> {
    run(&["pane", "send-text", pane, text])?;
    run(&["pane", "send-keys", pane, "enter"]).map(|_| ())
}

pub fn focus(pane: &str) -> Result<()> {
    run(&["agent", "focus", pane]).map(|_| ())
}

/// A multiple-choice prompt read off an agent's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The lines above the options: the question, or the action awaiting approval.
    pub question: Vec<String>,
    /// `(number, label)` in screen order. Unnumbered lists are numbered here from 1.
    pub options: Vec<(u32, String)>,
    /// Index into `options` of the highlighted choice, if marked.
    pub cursor: Option<usize>,
    /// The options carry their own numbers on screen, so number keys can pick them.
    pub numbered: bool,
    /// The key-hint footer under the options, such as `Enter to select · Esc to cancel`.
    pub hint: Option<String>,
}

/// A run of options found on screen: (first line, last line, options, highlighted index).
type OptionRun = (usize, usize, Vec<(u32, String)>, Option<usize>);

/// Selection markers agent TUIs draw on the highlighted option.
const MARKERS: &str = "❯›>▶▸➤→●◉";
/// Box-drawing characters prompts are framed with.
const FRAME: &str = "│┃║|╭╮╰╯─━═┌┐└┘";

fn numbered_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*)([❯›>▶▸➤→●◉]\s*)?(\d{1,2})[.)]\s+(.+)$").unwrap())
}

fn marked_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*)[❯›▶▸➤]\s+(\S.*)$").unwrap())
}

/// Strip a box frame (`│ … │`) from a screen line, keeping the indentation inside it.
fn unframe(line: &str) -> String {
    let t = line.trim_end();
    let t = t.trim_end_matches(|c: char| c.is_whitespace() || "│┃║|╮╯┐┘".contains(c));
    let body = t.trim_start();
    match body.chars().next() {
        Some(c) if "│┃║|".contains(c) => body[c.len_utf8()..].to_string(),
        _ => t.to_string(),
    }
}

/// `[ ] Postgres (Esc)` → `Postgres (Esc)`; drops checkbox and radio decorations.
fn clean_label(label: &str) -> String {
    let mut l = label.trim();
    for pre in [
        "[ ] ", "[x] ", "[X] ", "[✓] ", "[✔] ", "☐ ", "☑ ", "☒ ", "◯ ", "○ ", "◉ ", "● ", "◻ ",
        "◼ ",
    ] {
        if let Some(r) = l.strip_prefix(pre) {
            l = r.trim_start();
            break;
        }
    }
    l.trim().to_string()
}

fn is_hint(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    (l.contains("esc") && (l.contains("cancel") || l.contains("enter")))
        || l.contains("to navigate")
        || l.contains("enter to select")
        || l.contains("enter to confirm")
        || l.contains("number keys")
}

/// The last run of numbered options (1, 2, 3, ...): `(first line, last line, options, cursor)`.
fn numbered_run(lines: &[String]) -> Option<OptionRun> {
    let mut best = None;
    let mut i = 0;
    while i < lines.len() {
        let first = numbered_re().captures(&lines[i]).filter(|c| &c[3] == "1");
        if first.is_none() {
            i += 1;
            continue;
        }
        let (mut opts, mut cursor, mut expect) = (Vec::new(), None, 1u32);
        let (mut j, mut last, mut gap, mut blanks) = (i, i, 0, 0);
        while j < lines.len() {
            match numbered_re().captures(&lines[j]) {
                Some(c) if c[3].parse::<u32>().ok() == Some(expect) => {
                    if c.get(2).is_some() {
                        cursor = Some(opts.len());
                    }
                    opts.push((expect, clean_label(&c[4])));
                    expect += 1;
                    last = j;
                    gap = 0;
                    blanks = 0;
                }
                _ => {
                    // Description lines under an option, or a blank line between options.
                    if lines[j].trim().is_empty() {
                        blanks += 1;
                    } else {
                        blanks = 0;
                    }
                    gap += 1;
                    if gap > 3 || blanks > 1 || is_hint(&lines[j]) {
                        break;
                    }
                }
            }
            j += 1;
        }
        if opts.len() >= 2 {
            best = Some((i, last, opts, cursor));
        }
        // Resume after the last option, so a prompt right below an earlier list is still seen.
        i = (last + 1).max(i + 1);
    }
    best
}

/// The last unnumbered list with a selection marker: the marked line and its neighbours at the
/// same indentation.
fn marked_run(lines: &[String]) -> Option<OptionRun> {
    let (m, caps) = lines
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, l)| marked_re().captures(l).map(|c| (i, c)))?;
    if numbered_re().is_match(&lines[m]) {
        return None;
    }
    let marker_col = caps[1].chars().count();
    // Unmarked options start where the marked option's text starts (or one column either side).
    let text_col = lines[m]
        .chars()
        .position(|c| !c.is_whitespace() && !MARKERS.contains(c))
        .unwrap_or(marker_col + 2);
    let sibling = |l: &String| -> Option<String> {
        if l.trim().is_empty() || is_hint(l) {
            return None;
        }
        let col = l.chars().take_while(|c| c.is_whitespace()).count();
        (col + 1 >= text_col && col <= text_col + 1 && col > marker_col).then(|| clean_label(l))
    };
    let mut start = m;
    while start > 0 && sibling(&lines[start - 1]).is_some() {
        start -= 1;
    }
    let mut end = m;
    while end + 1 < lines.len() && sibling(&lines[end + 1]).is_some() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let opts: Vec<(u32, String)> = (start..=end)
        .map(|i| {
            let label = if i == m {
                clean_label(&caps[2])
            } else {
                sibling(&lines[i]).unwrap_or_default()
            };
            ((i - start + 1) as u32, label)
        })
        .collect();
    Some((start, end, opts, Some(m - start)))
}

/// Read the waiting prompt at the bottom of an agent's screen. Claude Code and Copilot CLI draw
/// numbered choices (`❯ 1. Yes` / `  2. …`), usually in a box, with a key-hint footer; some
/// question pickers list unnumbered choices with only a marker on the highlighted one.
pub fn parse_prompt(screen: &str) -> Option<Prompt> {
    let lines: Vec<String> = screen.lines().map(unframe).collect();
    let numbered = numbered_run(&lines);
    let marked = marked_run(&lines);
    let (is_numbered, (start, end, options, cursor)) = match (numbered, marked) {
        (Some(n), Some(m)) => {
            if m.0 > n.1 {
                (false, m)
            } else {
                (true, n)
            }
        }
        (Some(n), None) => (true, n),
        (None, Some(m)) => (false, m),
        (None, None) => return None,
    };
    // The question: the paragraph above the options. Inside a box, the paragraph above that
    // too (the action being approved, such as the command to run), up to the box's top border.
    let is_border =
        |raw: &str| !raw.is_empty() && raw.trim_matches(|c| FRAME.contains(c)).trim().is_empty();
    let paragraph = |mut k: usize| -> (Vec<String>, usize, bool) {
        let mut out = Vec::new();
        while k > 0 && out.len() < 4 {
            let raw = lines[k - 1].trim();
            if is_border(raw) {
                return (out, k - 1, true);
            }
            let t = raw.trim_matches(|c| FRAME.contains(c)).trim();
            if t.is_empty() {
                if !out.is_empty() {
                    break;
                }
            } else {
                out.insert(0, t.to_string());
            }
            k -= 1;
        }
        (out, k, false)
    };
    let (mut question, k, hit_border) = paragraph(start);
    if !hit_border {
        let (above, _, boxed) = paragraph(k);
        if boxed && !above.is_empty() {
            question = above
                .into_iter()
                .chain(std::iter::once(String::new()))
                .chain(question)
                .collect();
        }
    }
    let hint = lines
        .iter()
        .skip(end + 1)
        .take(6)
        .map(|l| l.trim().to_string())
        .find(|l| is_hint(l));
    Some(Prompt {
        question,
        options,
        cursor,
        numbered: is_numbered,
        hint,
    })
}

/// Keys that pick option `index`: arrows from the highlighted option then Enter when the cursor
/// is known, else the option's number key.
pub fn keys_for(prompt: &Prompt, index: usize) -> Vec<String> {
    let mode = std::env::var("AIDLC_DASHBOARD_SELECT").unwrap_or_default();
    let digits = prompt.numbered && (mode == "digits" || prompt.cursor.is_none());
    if digits {
        return vec![prompt.options[index].0.to_string()];
    }
    let cur = prompt.cursor.unwrap_or(0);
    let mut keys = Vec::new();
    if index > cur {
        keys.extend(std::iter::repeat_n("down".to_string(), index - cur));
    } else {
        keys.extend(std::iter::repeat_n("up".to_string(), cur - index));
    }
    keys.push("enter".into());
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = "\
 ⏺ The NFR requirements for widget-cart are ready for review.

╭──────────────────────────────────────────────────────────╮
│ NFR Requirements approval                                │
│ Approve the NFR requirements for widget-cart?            │
│                                                          │
│ ❯ 1. Approve and continue                                │
│   2. Request changes                                     │
│   3. Type something.                                     │
╰──────────────────────────────────────────────────────────╯
";

    #[test]
    fn parses_claude_select() {
        let p = parse_prompt(CLAUDE).unwrap();
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.options[1], (2, "Request changes".into()));
        assert_eq!(p.cursor, Some(0));
        assert_eq!(
            p.question.last().unwrap(),
            "Approve the NFR requirements for widget-cart?"
        );
        assert_eq!(keys_for(&p, 1), vec!["down", "enter"]);
        assert_eq!(keys_for(&p, 0), vec!["enter"]);
    }

    #[test]
    fn parses_plain_numbers() {
        let screen = "Allow command `npm test`?\n 1. Yes\n 2. Yes, always\n 3. No\n\n> ";
        let p = parse_prompt(screen).unwrap();
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.cursor, None);
        assert_eq!(keys_for(&p, 2), vec!["3"]);
    }

    /// Copilot CLI tool permission prompt.
    const COPILOT_PERMISSION: &str = "\
● Run the unit tests for widget-cart

╭────────────────────────────────────────────────────────────────────────╮
│ Run shell command                                                        │
│                                                                          │
│ $ npm test -- widget-cart                                                │
│                                                                          │
│ Do you want to run this command?                                         │
│                                                                          │
│ ❯ 1. Yes                                                                 │
│   2. Yes, and approve `npm` for the rest of the running session          │
│   3. No, and tell Copilot what to do differently (Esc)                   │
│                                                                          │
│ Confirm with number keys or ↑↓ keys and Enter, Cancel with Esc           │
╰────────────────────────────────────────────────────────────────────────╯
";

    #[test]
    fn parses_copilot_permission() {
        let p = parse_prompt(COPILOT_PERMISSION).unwrap();
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.options[0], (1, "Yes".into()));
        assert_eq!(
            p.options[2].1,
            "No, and tell Copilot what to do differently (Esc)"
        );
        assert_eq!(p.cursor, Some(0));
        assert!(p.numbered);
        assert_eq!(
            p.question.last().unwrap(),
            "Do you want to run this command?"
        );
        assert!(p.hint.as_deref().unwrap().contains("number keys"));
        assert_eq!(keys_for(&p, 2), vec!["down", "down", "enter"]);
    }

    /// Copilot CLI asking the user a question (ask_user), with a free-text choice.
    const COPILOT_ASK: &str = "\
● I need one decision before writing the NFR requirements.

 Which availability target should the cart service meet?

 ❯ 1. 99.9%
   2. 99.95%
   3. 99.99%
   4. Other (type your answer)

 ↑↓ to navigate · enter to select · esc to cancel
";

    #[test]
    fn parses_copilot_question() {
        let p = parse_prompt(COPILOT_ASK).unwrap();
        assert_eq!(p.options.len(), 4);
        assert_eq!(
            p.question,
            vec!["Which availability target should the cart service meet?"]
        );
        assert_eq!(
            p.hint.as_deref(),
            Some("↑↓ to navigate · enter to select · esc to cancel")
        );
        assert_eq!(keys_for(&p, 1), vec!["down", "enter"]);
    }

    /// Claude Code AskUserQuestion: numbered options with a description line under each.
    const CLAUDE_ASK: &str = "\
╭───────────────────────────────────────────────╮
 ☐ Storage

 Where should the cart be stored for signed-out visitors?

 ❯ 1. Browser local storage
      Survives reloads, lost on another device
   2. Server session
      Keyed by a cookie, kept for 30 days
   3. Type something.

 Enter to select · ↑/↓ to navigate · Esc to cancel
";

    #[test]
    fn parses_claude_ask_with_descriptions() {
        let p = parse_prompt(CLAUDE_ASK).unwrap();
        let labels: Vec<&str> = p.options.iter().map(|o| o.1.as_str()).collect();
        assert_eq!(
            labels,
            ["Browser local storage", "Server session", "Type something."]
        );
        assert_eq!(p.cursor, Some(0));
        assert_eq!(
            p.question.last().unwrap(),
            "Where should the cart be stored for signed-out visitors?"
        );
        assert!(p.hint.is_some());
    }

    #[test]
    fn parses_multi_select_checkboxes() {
        let screen = "Pick the NFR categories (select all)\n❯ 1. [ ] Performance\n  2. [x] Security\n  3. [ ] Scale\n  4. Submit\n";
        let p = parse_prompt(screen).unwrap();
        assert_eq!(p.options[1].1, "Security");
        assert_eq!(p.options[3].1, "Submit");
    }

    #[test]
    fn parses_unnumbered_marker_list() {
        let screen = "\
Approve the plan for widget-cart?

  Approve
❯ Request changes
  Reject

esc to cancel · enter to select
";
        let p = parse_prompt(screen).unwrap();
        assert!(!p.numbered);
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.options[0].1, "Approve");
        assert_eq!(p.cursor, Some(1));
        assert_eq!(p.question, vec!["Approve the plan for widget-cart?"]);
        // No number keys for an unnumbered list: arrows from the marker, then Enter.
        assert_eq!(keys_for(&p, 0), vec!["up", "enter"]);
        assert_eq!(keys_for(&p, 2), vec!["down", "enter"]);
    }

    #[test]
    fn ignores_earlier_numbered_output() {
        let screen =
            "Plan:\n1. Write tests\n2. Write code\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n";
        let p = parse_prompt(screen).unwrap();
        assert_eq!(p.options, vec![(1, "Yes".into()), (2, "No".into())]);
        assert_eq!(p.question, vec!["Do you want to proceed?"]);
    }

    #[test]
    fn no_prompt() {
        assert!(parse_prompt("just output\n1. a single numbered line\n").is_none());
    }

    #[test]
    fn agent_list_json() {
        let j = r#"{"id":"cli:agent:list","result":{"type":"agent_list","agents":[
          {"terminal_id":"t1","agent":"claude","agent_status":"blocked","workspace_id":"w1",
           "tab_id":"w1:t1","pane_id":"w1:p2","focused":false,"cwd":"/x/proj"}]}}"#;
        let a = parse_agent_list(j);
        assert_eq!(a.len(), 1);
        assert!(a[0].is_blocked());
        assert_eq!(a[0].kind.as_deref(), Some("claude"));
    }
}
