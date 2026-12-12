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
    /// `(number, label)` in screen order.
    pub options: Vec<(u32, String)>,
    /// Index into `options` of the highlighted choice, if marked.
    pub cursor: Option<usize>,
}

fn option_line_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"^[\s│┃|]*([❯›>▶➤→●◉]\s*)?(\d{1,2})[.)]\s+(.+?)[\s│┃|]*$").unwrap()
    })
}

/// A run of numbered options found on screen: (first line, options, highlighted index).
type OptionRun = (usize, Vec<(u32, String)>, Option<usize>);

/// Find the last run of numbered options (1, 2, 3, ...) on screen. Agent SDK selection prompts
/// (Claude Code, Codex, and others) draw their choices this way, with a marker on the current one.
pub fn parse_prompt(screen: &str) -> Option<Prompt> {
    let lines: Vec<&str> = screen.lines().collect();
    // (first line, options, cursor) of the last run found.
    let mut best: Option<OptionRun> = None;
    let mut i = 0;
    while i < lines.len() {
        let Some(c) = option_line_re().captures(lines[i]) else {
            i += 1;
            continue;
        };
        if c[2].parse::<u32>().ok() != Some(1) {
            i += 1;
            continue;
        }
        let start = i;
        let mut opts = Vec::new();
        let mut cursor = None;
        let mut expect = 1u32;
        let mut j = i;
        let mut gap = 0;
        while j < lines.len() {
            match option_line_re().captures(lines[j]) {
                Some(c) if c[2].parse::<u32>().ok() == Some(expect) => {
                    if c.get(1).is_some() {
                        cursor = Some(opts.len());
                    }
                    opts.push((expect, c[3].trim().to_string()));
                    expect += 1;
                    gap = 0;
                }
                _ => {
                    // Allow wrapped description lines under an option.
                    gap += 1;
                    if gap > 2 || lines[j].trim().is_empty() && gap > 1 {
                        break;
                    }
                }
            }
            j += 1;
        }
        if opts.len() >= 2 {
            best = Some((start, opts, cursor));
        }
        i = j.max(i + 1);
    }
    let (start, options, cursor) = best?;
    let mut question = Vec::new();
    let mut k = start;
    while k > 0 && question.len() < 4 {
        k -= 1;
        let t = lines[k]
            .trim()
            .trim_matches(|c| "│┃|╭╮╰╯─━".contains(c))
            .trim();
        if t.is_empty() {
            if !question.is_empty() {
                break;
            }
            continue;
        }
        question.insert(0, t.to_string());
    }
    Some(Prompt {
        question,
        options,
        cursor,
    })
}

/// Keys that pick option `index`: arrows from the highlighted option then Enter when the cursor
/// is known, else the option's number key.
pub fn keys_for(prompt: &Prompt, index: usize) -> Vec<String> {
    let mode = std::env::var("AIDLC_DASHBOARD_SELECT").unwrap_or_default();
    match (prompt.cursor, mode.as_str()) {
        (_, "digits") | (None, _) => vec![prompt.options[index].0.to_string()],
        (Some(cur), _) => {
            let mut keys = Vec::new();
            if index > cur {
                keys.extend(std::iter::repeat_n("down".to_string(), index - cur));
            } else {
                keys.extend(std::iter::repeat_n("up".to_string(), cur - index));
            }
            keys.push("enter".into());
            keys
        }
    }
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
