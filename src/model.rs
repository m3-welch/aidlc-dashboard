//! The workflow model the TUI draws: phases, stages, units and the current position.

use std::path::PathBuf;

/// Which AI-DLC file layout a project uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// aidlc-rules 0.1.x to 1.x: `aidlc-docs/aidlc-state.md`.
    V1,
    /// 2.x: `aidlc/spaces/<space>/intents/<intent>/aidlc-state.md`.
    V2,
}

impl Layout {
    pub fn label(self) -> &'static str {
        match self {
            Layout::V1 => "V1",
            Layout::V2 => "V2",
        }
    }
}

/// Status of one stage, from its checkbox (`[ ]`, `[-]`, `[?]`, `[R]`, `[x]`, `[S]`) and the
/// `Current Status` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Running,
    AwaitingApproval,
    Revising,
    Done,
    Skipped,
    Failed,
}

impl Status {
    pub fn from_checkbox(c: char) -> Status {
        match c {
            'x' | 'X' => Status::Done,
            '-' | '~' | '>' => Status::Running,
            '?' => Status::AwaitingApproval,
            'R' | 'r' => Status::Revising,
            'S' | 's' => Status::Skipped,
            '!' => Status::Failed,
            _ => Status::Pending,
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Status::Pending => "○",
            Status::Running => "●",
            Status::AwaitingApproval => "◆",
            Status::Revising => "↻",
            Status::Done => "✓",
            Status::Skipped => "⊘",
            Status::Failed => "✗",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Running => "running",
            Status::AwaitingApproval => "awaiting approval",
            Status::Revising => "revising",
            Status::Done => "done",
            Status::Skipped => "skipped",
            Status::Failed => "failed",
        }
    }

    /// True for a stage that is under way: running, revising, or waiting at its gate.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Status::Running | Status::AwaitingApproval | Status::Revising
        )
    }
}

#[derive(Clone, Debug)]
pub struct Stage {
    /// Name as written in the state file.
    pub name: String,
    /// Normalized slug, such as `requirements-analysis`.
    pub slug: String,
    pub status: Status,
    /// Text after the name, such as `EXECUTE`, `SKIP` or `[EXECUTE/SKIP]`.
    pub mode: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub name: String,
    pub owner: Option<String>,
    pub stages: Vec<Stage>,
}

impl Unit {
    pub fn status(&self) -> Status {
        aggregate(self.stages.iter().map(|s| s.status))
    }
}

#[derive(Clone, Debug)]
pub struct Phase {
    /// Display name, such as `CONSTRUCTION`.
    pub name: String,
    /// Status from the `Phase Progress` block (V2), if present.
    pub recorded_status: Option<String>,
    pub stages: Vec<Stage>,
    /// Units of work for Construction; empty elsewhere.
    pub units: Vec<Unit>,
}

impl Phase {
    pub fn key(&self) -> String {
        phase_key(&self.name)
    }

    pub fn status(&self) -> Status {
        if let Some(rec) = &self.recorded_status {
            match rec.to_ascii_lowercase().as_str() {
                "verified" | "complete" | "completed" | "done" => return Status::Done,
                "active" | "in progress" | "running" => return Status::Running,
                "skipped" => return Status::Skipped,
                _ => {}
            }
        }
        let unit_statuses = self.units.iter().map(|u| u.status());
        aggregate(self.stages.iter().map(|s| s.status).chain(unit_statuses))
    }
}

/// Lower-case phase key: `initialization`, `ideation`, `inception`, `construction`, `operation`.
pub fn phase_key(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    for key in ["initialization", "ideation", "inception", "construction"] {
        if n.contains(key) {
            return key.to_string();
        }
    }
    if n.contains("operation") {
        return "operation".to_string();
    }
    slugify(name)
}

/// Combined status of a group of stages.
pub fn aggregate(statuses: impl Iterator<Item = Status>) -> Status {
    let all: Vec<Status> = statuses.collect();
    if all.is_empty() {
        return Status::Pending;
    }
    if let Some(s) = all.iter().find(|s| s.is_active()) {
        return *s;
    }
    if all.contains(&Status::Failed) {
        return Status::Failed;
    }
    if all.iter().all(|s| *s == Status::Skipped) {
        return Status::Skipped;
    }
    if all
        .iter()
        .all(|s| matches!(s, Status::Done | Status::Skipped))
    {
        return Status::Done;
    }
    if all.contains(&Status::Done) {
        return Status::Running;
    }
    Status::Pending
}

#[derive(Clone, Debug, Default)]
pub struct CurrentStatus {
    pub lifecycle_phase: Option<String>,
    pub current_stage: Option<String>,
    pub next_stage: Option<String>,
    pub status: Option<String>,
    pub active_agent: Option<String>,
    pub last_updated: Option<String>,
    pub next_action: Option<String>,
    pub current_unit: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Workflow {
    pub layout: Layout,
    /// The project directory that holds `aidlc-docs/` or `aidlc/`.
    pub project_root: PathBuf,
    /// The directory that holds the state file and the generated artifacts.
    pub record_dir: PathBuf,
    pub state_file: PathBuf,
    pub space: Option<String>,
    pub intent: Option<String>,
    pub project_name: Option<String>,
    /// Every `- **Key**: value` field, with the `##` section it sits under.
    pub fields: Vec<(String, String, String)>,
    pub phases: Vec<Phase>,
    pub current: CurrentStatus,
}

impl Workflow {
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(_, k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, _, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    /// The `(phase index, stage index)` of the stage the workflow is on, if it can be found.
    pub fn current_position(&self) -> Option<(usize, usize)> {
        let cur = self.current.current_stage.as_deref().map(slugify);
        for (pi, phase) in self.phases.iter().enumerate() {
            for (si, st) in phase.stages.iter().enumerate() {
                if let Some(c) = &cur {
                    if &st.slug == c || c.starts_with(&st.slug) {
                        return Some((pi, si));
                    }
                }
            }
        }
        for (pi, phase) in self.phases.iter().enumerate() {
            for (si, st) in phase.stages.iter().enumerate() {
                if st.status.is_active() {
                    return Some((pi, si));
                }
            }
        }
        None
    }

    /// True when the state file says a stage waits at its approval gate.
    pub fn awaiting_approval(&self) -> Vec<String> {
        let mut out = Vec::new();
        for phase in &self.phases {
            // A phase with units lists its gates per unit.
            for st in phase.stages.iter().filter(|_| phase.units.is_empty()) {
                if st.status == Status::AwaitingApproval {
                    out.push(st.name.clone());
                }
            }
            for unit in &phase.units {
                for st in &unit.stages {
                    if st.status == Status::AwaitingApproval {
                        out.push(format!("{} ({})", st.name, unit.name));
                    }
                }
            }
        }
        if let Some(s) = &self.current.status {
            let l = s.to_ascii_lowercase();
            if (l.contains("approval") || l.contains("approve")) && out.is_empty() {
                out.push(
                    self.current
                        .current_stage
                        .clone()
                        .unwrap_or_else(|| s.clone()),
                );
            }
        }
        out
    }
}

/// `Requirements Analysis (if applicable)` → `requirements-analysis`.
pub fn slugify(name: &str) -> String {
    let mut n = name.trim().to_string();
    // Drop parentheticals and a leading phase prefix such as `INCEPTION - `.
    while let (Some(a), Some(b)) = (n.find('('), n.find(')')) {
        if b > a {
            n.replace_range(a..=b, "");
        } else {
            break;
        }
    }
    if let Some(idx) = n.find(" - ") {
        let head = n[..idx].trim().to_ascii_lowercase();
        if [
            "initialization",
            "ideation",
            "inception",
            "construction",
            "operation",
            "operations",
        ]
        .contains(&head.as_str())
        {
            n = n[idx + 3..].to_string();
        }
    }
    let mut out = String::new();
    let mut dash = false;
    for c in n.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out = out.replace("-complete", "");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("Requirements Analysis"), "requirements-analysis");
        assert_eq!(
            slugify("Reverse Engineering (if applicable)"),
            "reverse-engineering"
        );
        assert_eq!(slugify("Build and Test"), "build-and-test");
        assert_eq!(slugify("NFR Requirements"), "nfr-requirements");
        assert_eq!(
            slugify("INCEPTION - Workflow Planning"),
            "workflow-planning"
        );
        assert_eq!(slugify("functional-design"), "functional-design");
    }

    #[test]
    fn aggregate_status() {
        use Status::*;
        assert_eq!(aggregate([Done, Done].into_iter()), Done);
        assert_eq!(aggregate([Done, Pending].into_iter()), Running);
        assert_eq!(
            aggregate([Done, AwaitingApproval].into_iter()),
            AwaitingApproval
        );
        assert_eq!(aggregate([Skipped, Done].into_iter()), Done);
        assert_eq!(aggregate([Pending].into_iter()), Pending);
    }
}
