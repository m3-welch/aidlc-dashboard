//! Application state, the event loop, and key handling.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Line;
use ratatui::DefaultTerminal;

use crate::artifacts::{self, Artifact};
use crate::detect::{self, Located};
use crate::herdr::{self, Agent, Prompt};
use crate::model::Workflow;
use crate::questions::{self, Question};
use crate::state;

use super::{draw, markdown};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Flow,
    Files,
    Questions,
    Gate,
}

impl View {
    pub const ALL: [View; 4] = [View::Flow, View::Files, View::Questions, View::Gate];

    pub fn title(self) -> &'static str {
        match self {
            View::Flow => "Workflow",
            View::Files => "Documents",
            View::Questions => "Questions",
            View::Gate => "Approval gate",
        }
    }

    pub fn key(self) -> char {
        match self {
            View::Flow => 'w',
            View::Files => 'd',
            View::Questions => 'a',
            View::Gate => 'g',
        }
    }
}

#[derive(Clone, Debug)]
pub struct AgentView {
    pub agent: Agent,
    /// Blocked at a prompt: herdr says so, or its screen shows choices herdr did not classify.
    pub waiting: bool,
    pub screen: Option<String>,
    pub prompt: Option<Prompt>,
}

#[derive(Clone, Debug, Default)]
pub struct HerdrSnap {
    pub agents: Vec<AgentView>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct QItem {
    pub q: Question,
    pub rel: String,
    pub stage: Option<String>,
    pub unit: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Pending {
    WriteAnswer {
        q: Box<Question>,
        rel: String,
        answer: String,
    },
    SendKeys {
        pane: String,
        keys: Vec<String>,
        label: String,
    },
    SendLine {
        pane: String,
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFor {
    QuestionText,
    AgentText,
}

pub struct Input {
    pub purpose: InputFor,
    pub buf: String,
}

pub struct Viewer {
    pub title: String,
    pub path: PathBuf,
    pub lines: Vec<Line<'static>>,
    pub scroll: u16,
}

/// Files view filter: phase, unit, stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub phase: String,
    pub unit: Option<String>,
    pub stage: String,
}

pub struct App {
    pub start: PathBuf,
    pub intent: Option<String>,
    pub loc: Option<Located>,
    pub wf: Option<Workflow>,
    pub load_error: Option<String>,
    pub artifacts: Vec<Artifact>,
    pub questions: Vec<QItem>,
    pub herdr: HerdrSnap,
    herdr_rx: Option<Receiver<HerdrSnap>>,
    herdr_root: Arc<Mutex<Option<PathBuf>>>,
    pub view: View,
    pub flow_sel: usize,
    /// 0: the whole stage; n: the n-th unit's column.
    pub unit_sel: usize,
    pub file_sel: usize,
    pub file_filter: Option<FileFilter>,
    pub q_sel: usize,
    pub q_choice: Vec<usize>,
    pub q_text: Option<String>,
    pub gate_sel: usize,
    pub viewer: Option<Viewer>,
    pub input: Option<Input>,
    pub confirm: Option<Pending>,
    pub toast: Option<(String, bool, Instant)>,
    pub show_help: bool,
    sig: u64,
    pub quit: bool,
}

impl App {
    pub fn new(start: PathBuf, intent: Option<String>) -> App {
        let mut app = App {
            start,
            intent,
            loc: None,
            wf: None,
            load_error: None,
            artifacts: Vec::new(),
            questions: Vec::new(),
            herdr: HerdrSnap::default(),
            herdr_rx: None,
            herdr_root: Arc::new(Mutex::new(None)),
            view: View::Flow,
            flow_sel: 0,
            unit_sel: 0,
            file_sel: 0,
            file_filter: None,
            q_sel: 0,
            q_choice: Vec::new(),
            q_text: None,
            gate_sel: 0,
            viewer: None,
            input: None,
            confirm: None,
            toast: None,
            show_help: false,
            sig: 0,
            quit: false,
        };
        app.reload(true);
        if let Some((pi, si)) = app.wf.as_ref().and_then(|w| w.current_position()) {
            if let Some(idx) = app.flow_rows().iter().position(|r| *r == (pi, si)) {
                app.flow_sel = idx;
            }
        }
        app
    }

    pub fn start_herdr_poller(&mut self) {
        if herdr::bin().is_none() {
            self.herdr.error = Some("not running inside herdr: agent gates unavailable".into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.herdr_rx = Some(rx);
        let root = self.herdr_root.clone();
        std::thread::spawn(move || loop {
            let dir = root.lock().ok().and_then(|r| r.clone());
            let snap = match dir {
                None => HerdrSnap::default(),
                Some(dir) => poll_herdr(&dir),
            };
            if tx.send(snap).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1500));
        });
    }

    /// Re-locate and re-read everything. `force` skips the change check.
    pub fn reload(&mut self, force: bool) {
        let loc = detect::locate(&self.start, self.intent.as_deref());
        let sig = loc
            .as_ref()
            .map(|l| artifacts::signature(&l.record_dir, &l.state_file))
            .unwrap_or(0);
        if !force && sig == self.sig && loc == self.loc {
            return;
        }
        self.sig = sig;
        if let Ok(mut r) = self.herdr_root.lock() {
            *r = loc.as_ref().map(|l| l.project_root.clone());
        }
        self.loc = loc.clone();
        let Some(loc) = loc else {
            self.wf = None;
            self.load_error = Some(format!(
                "No AI-DLC workflow found from {} upward (looked for aidlc-docs/aidlc-state.md and aidlc/spaces/).",
                self.start.display()
            ));
            self.artifacts.clear();
            self.questions.clear();
            return;
        };
        match state::load(&loc) {
            Ok(wf) => {
                let keep_q = self
                    .questions
                    .get(self.q_sel)
                    .map(|q| (q.q.file.clone(), q.q.ordinal));
                let keep_f = self
                    .visible_files()
                    .get(self.file_sel)
                    .map(|a| a.path.clone());
                self.artifacts = artifacts::scan(&wf);
                self.questions = collect_questions(&self.artifacts);
                if let Some(k) = keep_q {
                    if let Some(i) = self
                        .questions
                        .iter()
                        .position(|q| (q.q.file.clone(), q.q.ordinal) == k)
                    {
                        self.q_sel = i;
                    }
                }
                if let Some(p) = keep_f {
                    if let Some(i) = self.visible_files().iter().position(|a| a.path == p) {
                        self.file_sel = i;
                    }
                }
                self.wf = Some(wf);
                self.load_error = None;
            }
            Err(e) => {
                self.load_error = Some(format!("{e:#}"));
            }
        }
        self.clamp();
        if let Some(v) = &mut self.viewer {
            if let Ok(t) = std::fs::read_to_string(&v.path) {
                v.lines = markdown::render(&t);
            }
        }
    }

    fn clamp(&mut self) {
        let rows = self.flow_rows().len();
        self.flow_sel = self.flow_sel.min(rows.saturating_sub(1));
        let units = self.selected_phase_units();
        self.unit_sel = self.unit_sel.min(units);
        self.file_sel = self
            .file_sel
            .min(self.visible_files().len().saturating_sub(1));
        self.q_sel = self.q_sel.min(self.questions.len().saturating_sub(1));
        self.gate_sel = self.gate_sel.min(self.herdr.agents.len().saturating_sub(1));
    }

    /// Selectable flowchart rows: `(phase index, stage index)`.
    pub fn flow_rows(&self) -> Vec<(usize, usize)> {
        let Some(wf) = &self.wf else {
            return Vec::new();
        };
        wf.phases
            .iter()
            .enumerate()
            .flat_map(|(pi, p)| (0..p.stages.len()).map(move |si| (pi, si)))
            .collect()
    }

    pub fn selected_stage(&self) -> Option<(usize, usize)> {
        self.flow_rows().get(self.flow_sel).copied()
    }

    fn selected_phase_units(&self) -> usize {
        match (self.selected_stage(), &self.wf) {
            (Some((pi, _)), Some(wf)) => wf.phases[pi].units.len(),
            _ => 0,
        }
    }

    pub fn selected_unit_name(&self) -> Option<String> {
        let (pi, _) = self.selected_stage()?;
        let wf = self.wf.as_ref()?;
        if self.unit_sel == 0 {
            return None;
        }
        wf.phases[pi]
            .units
            .get(self.unit_sel - 1)
            .map(|u| u.name.clone())
    }

    pub fn visible_files(&self) -> Vec<&Artifact> {
        self.artifacts
            .iter()
            .filter(|a| match &self.file_filter {
                None => true,
                Some(f) => {
                    a.stage.as_deref() == Some(f.stage.as_str())
                        && a.phase.as_deref().is_none_or(|p| p == f.phase)
                        && (f.unit.is_none() || a.unit == f.unit || a.unit.is_none())
                }
            })
            .collect()
    }

    /// Artifacts for a stage (and unit, if given).
    pub fn stage_files(&self, stage: &str, unit: Option<&str>) -> Vec<&Artifact> {
        self.artifacts
            .iter()
            .filter(|a| a.stage.as_deref() == Some(stage))
            .filter(|a| unit.is_none() || a.unit.as_deref() == unit || a.unit.is_none())
            .collect()
    }

    pub fn stage_questions(&self, stage: &str, unit: Option<&str>) -> Vec<&QItem> {
        self.questions
            .iter()
            .filter(|q| q.stage.as_deref() == Some(stage))
            .filter(|q| unit.is_none() || q.unit.as_deref() == unit || q.unit.is_none())
            .collect()
    }

    pub fn open_questions(&self) -> usize {
        self.questions.iter().filter(|q| q.q.is_open()).count()
    }

    pub fn blocked_agents(&self) -> Vec<&AgentView> {
        self.herdr.agents.iter().filter(|a| a.waiting).collect()
    }

    fn toast(&mut self, msg: impl Into<String>, err: bool) {
        self.toast = Some((msg.into(), err, Instant::now()));
    }

    fn open_viewer(&mut self, path: &Path, title: String) {
        match std::fs::read_to_string(path) {
            Ok(t) => {
                self.viewer = Some(Viewer {
                    title,
                    path: path.to_path_buf(),
                    lines: markdown::render(&t),
                    scroll: 0,
                })
            }
            Err(e) => self.toast(format!("cannot read {}: {e}", path.display()), true),
        }
    }

    fn cycle_intent(&mut self) {
        let Some(loc) = &self.loc else { return };
        let Some(space) = &loc.space else {
            self.toast("V1 projects have a single workflow", false);
            return;
        };
        let all = detect::list_intents(&loc.project_root, space);
        if all.len() < 2 {
            self.toast("only one intent in this space", false);
            return;
        }
        let mut sorted = all.clone();
        sorted.sort();
        let cur = loc.intent.clone().unwrap_or_default();
        let idx = sorted
            .iter()
            .position(|i| *i == cur)
            .map(|i| (i + 1) % sorted.len())
            .unwrap_or(0);
        self.intent = Some(sorted[idx].clone());
        self.flow_sel = 0;
        self.unit_sel = 0;
        self.file_filter = None;
        self.reload(true);
        self.toast(format!("intent: {}", sorted[idx]), false);
    }

    fn poll_herdr(&mut self) {
        if let Some(rx) = &self.herdr_rx {
            let mut latest = None;
            while let Ok(s) = rx.try_recv() {
                latest = Some(s);
            }
            if let Some(s) = latest {
                let was_blocked = !self.blocked_agents().is_empty();
                self.herdr = s;
                // Jump to the gate the first time an agent blocks.
                if !was_blocked
                    && !self.blocked_agents().is_empty()
                    && self.input.is_none()
                    && self.confirm.is_none()
                {
                    self.toast("an agent is waiting at an approval gate: press g", false);
                }
                // Keep blocked agents first.
                self.herdr.agents.sort_by_key(|a| !a.waiting);
                self.clamp();
            }
        }
    }

    // ----- key handling -----

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.kind != KeyEventKind::Press {
            return;
        }
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.confirm.is_some() {
            return self.on_confirm_key(k);
        }
        if self.input.is_some() {
            return self.on_input_key(k);
        }
        if self.show_help {
            self.show_help = false;
            return;
        }
        if self.viewer.is_some() {
            return self.on_viewer_key(k);
        }
        match k.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.show_help = true,
            KeyCode::Tab => self.view = next_view(self.view, 1),
            KeyCode::BackTab => self.view = next_view(self.view, -1),
            KeyCode::Char('r') => {
                self.reload(true);
                self.toast("reloaded", false);
            }
            KeyCode::Char('i') => self.cycle_intent(),
            KeyCode::Char(c) if View::ALL.iter().any(|v| v.key() == c) => {
                self.view = *View::ALL.iter().find(|v| v.key() == c).unwrap();
            }
            _ => match self.view {
                View::Flow => self.on_flow_key(k),
                View::Files => self.on_files_key(k),
                View::Questions => self.on_questions_key(k),
                View::Gate => self.on_gate_key(k),
            },
        }
        self.clamp();
    }

    fn on_flow_key(&mut self, k: KeyEvent) {
        let rows = self.flow_rows().len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.flow_sel = (self.flow_sel + 1).min(rows.saturating_sub(1));
                self.unit_sel = self.unit_sel.min(self.selected_phase_units());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.flow_sel = self.flow_sel.saturating_sub(1);
                self.unit_sel = self.unit_sel.min(self.selected_phase_units());
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.unit_sel = (self.unit_sel + 1).min(self.selected_phase_units());
            }
            KeyCode::Left | KeyCode::Char('h') => self.unit_sel = self.unit_sel.saturating_sub(1),
            KeyCode::Home => self.flow_sel = 0,
            KeyCode::End => self.flow_sel = rows.saturating_sub(1),
            KeyCode::Char('c') => {
                if let Some((pi, si)) = self.wf.as_ref().and_then(|w| w.current_position()) {
                    if let Some(idx) = self.flow_rows().iter().position(|r| *r == (pi, si)) {
                        self.flow_sel = idx;
                    }
                }
            }
            KeyCode::Enter => {
                if let (Some((pi, si)), Some(wf)) = (self.selected_stage(), &self.wf) {
                    let ph = &wf.phases[pi];
                    self.file_filter = Some(FileFilter {
                        phase: ph.key(),
                        unit: self.selected_unit_name(),
                        stage: ph.stages[si].slug.clone(),
                    });
                    self.file_sel = 0;
                    self.view = View::Files;
                }
            }
            KeyCode::Char('o') => {
                if let (Some((pi, si)), Some(wf)) = (self.selected_stage(), &self.wf) {
                    let slug = wf.phases[pi].stages[si].slug.clone();
                    let unit = self.selected_unit_name();
                    let first = self
                        .stage_files(&slug, unit.as_deref())
                        .first()
                        .map(|a| (a.path.clone(), a.rel.clone()));
                    match first {
                        Some((p, rel)) => self.open_viewer(&p, rel),
                        None => self.toast("no documents for this stage yet", false),
                    }
                }
            }
            KeyCode::Char('s') => {
                if let Some(wf) = &self.wf {
                    let p = wf.state_file.clone();
                    self.open_viewer(&p, "aidlc-state.md".into());
                }
            }
            _ => {}
        }
    }

    fn on_files_key(&mut self, k: KeyEvent) {
        let n = self.visible_files().len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.file_sel = (self.file_sel + 1).min(n.saturating_sub(1))
            }
            KeyCode::Up | KeyCode::Char('k') => self.file_sel = self.file_sel.saturating_sub(1),
            KeyCode::PageDown => self.file_sel = (self.file_sel + 10).min(n.saturating_sub(1)),
            KeyCode::PageUp => self.file_sel = self.file_sel.saturating_sub(10),
            KeyCode::Char('x') | KeyCode::Esc => {
                self.file_filter = None;
                self.file_sel = 0;
            }
            KeyCode::Enter | KeyCode::Char('o') => {
                if let Some(a) = self
                    .visible_files()
                    .get(self.file_sel)
                    .map(|a| (a.path.clone(), a.rel.clone()))
                {
                    self.open_viewer(&a.0, a.1);
                }
            }
            KeyCode::Char('s') => {
                if let Some(wf) = &self.wf {
                    let p = wf.state_file.clone();
                    self.open_viewer(&p, "aidlc-state.md".into());
                }
            }
            _ => {}
        }
    }

    fn on_viewer_key(&mut self, k: KeyEvent) {
        let Some(v) = &mut self.viewer else { return };
        let max = v.lines.len().saturating_sub(1) as u16;
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.viewer = None,
            KeyCode::Down | KeyCode::Char('j') => v.scroll = (v.scroll + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => v.scroll = v.scroll.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => v.scroll = (v.scroll + 20).min(max),
            KeyCode::PageUp => v.scroll = v.scroll.saturating_sub(20),
            KeyCode::Home => v.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => v.scroll = max,
            KeyCode::Char('a') => {
                let path = v.path.clone();
                if let Some(i) = self.questions.iter().position(|q| q.q.file == path) {
                    self.viewer = None;
                    self.view = View::Questions;
                    self.q_sel = i;
                    self.q_choice.clear();
                    self.q_text = None;
                } else {
                    self.toast("no questions in this document", false);
                }
            }
            _ => {}
        }
    }

    fn on_questions_key(&mut self, k: KeyEvent) {
        let n = self.questions.len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.q_sel = (self.q_sel + 1).min(n.saturating_sub(1));
                self.q_choice.clear();
                self.q_text = None;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.q_sel = self.q_sel.saturating_sub(1);
                self.q_choice.clear();
                self.q_text = None;
            }
            KeyCode::Char(c @ '1'..='9') => {
                let Some(item) = self.questions.get(self.q_sel) else {
                    return;
                };
                let idx = (c as u8 - b'1') as usize;
                if idx >= item.q.options.len() {
                    return;
                }
                if item.q.multi {
                    if let Some(p) = self.q_choice.iter().position(|x| *x == idx) {
                        self.q_choice.remove(p);
                    } else {
                        self.q_choice.push(idx);
                        self.q_choice.sort();
                    }
                } else {
                    self.q_choice = vec![idx];
                    if item.q.options[idx].is_other && self.q_text.is_none() {
                        self.input = Some(Input {
                            purpose: InputFor::QuestionText,
                            buf: String::new(),
                        });
                    }
                }
            }
            KeyCode::Char('t') => {
                let buf = self.q_text.clone().unwrap_or_default();
                self.input = Some(Input {
                    purpose: InputFor::QuestionText,
                    buf,
                });
            }
            KeyCode::Char('c') => {
                self.q_choice.clear();
                self.q_text = None;
            }
            KeyCode::Enter => {
                let Some(item) = self.questions.get(self.q_sel) else {
                    return;
                };
                let answer =
                    questions::format_answer(&item.q, &self.q_choice, self.q_text.as_deref());
                if answer.is_empty() {
                    self.toast("pick an option (1-9) or type an answer (t) first", true);
                    return;
                }
                self.confirm = Some(Pending::WriteAnswer {
                    q: Box::new(item.q.clone()),
                    rel: item.rel.clone(),
                    answer,
                });
            }
            KeyCode::Char('u') => {
                if let Some(item) = self.questions.get(self.q_sel).filter(|q| !q.q.is_open()) {
                    self.confirm = Some(Pending::WriteAnswer {
                        q: Box::new(item.q.clone()),
                        rel: item.rel.clone(),
                        answer: String::new(),
                    });
                }
            }
            KeyCode::Char('o') => {
                if let Some(item) = self.questions.get(self.q_sel) {
                    let (p, rel) = (item.q.file.clone(), item.rel.clone());
                    self.open_viewer(&p, rel);
                }
            }
            _ => {}
        }
    }

    fn on_gate_key(&mut self, k: KeyEvent) {
        let n = self.herdr.agents.len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.gate_sel = (self.gate_sel + 1).min(n.saturating_sub(1))
            }
            KeyCode::Up | KeyCode::Char('k') => self.gate_sel = self.gate_sel.saturating_sub(1),
            KeyCode::Char(c @ '1'..='9') => {
                let Some(av) = self.herdr.agents.get(self.gate_sel) else {
                    return;
                };
                let Some(p) = &av.prompt else {
                    self.toast("this agent shows no multiple-choice prompt", true);
                    return;
                };
                let idx = (c as u8 - b'1') as usize;
                if idx >= p.options.len() {
                    return;
                }
                let keys = herdr::keys_for(p, idx);
                self.confirm = Some(Pending::SendKeys {
                    pane: av.agent.pane_id.clone(),
                    label: format!("{}. {}", p.options[idx].0, p.options[idx].1),
                    keys,
                });
            }
            KeyCode::Char('t') => {
                if self.herdr.agents.get(self.gate_sel).is_some() {
                    self.input = Some(Input {
                        purpose: InputFor::AgentText,
                        buf: String::new(),
                    });
                }
            }
            KeyCode::Char('f') => {
                if let Some(av) = self.herdr.agents.get(self.gate_sel) {
                    let pane = av.agent.pane_id.clone();
                    if let Err(e) = herdr::focus(&pane) {
                        self.toast(format!("{e:#}"), true);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_input_key(&mut self, k: KeyEvent) {
        let Some(input) = &mut self.input else { return };
        match k.code {
            KeyCode::Esc => self.input = None,
            KeyCode::Backspace => {
                input.buf.pop();
            }
            KeyCode::Char(c) => input.buf.push(c),
            KeyCode::Enter => {
                let input = self.input.take().unwrap();
                let text = input.buf.trim().to_string();
                match input.purpose {
                    InputFor::QuestionText => {
                        self.q_text = Some(text).filter(|t| !t.is_empty());
                    }
                    InputFor::AgentText => {
                        if let Some(av) = self.herdr.agents.get(self.gate_sel) {
                            if !text.is_empty() {
                                self.confirm = Some(Pending::SendLine {
                                    pane: av.agent.pane_id.clone(),
                                    text,
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn on_confirm_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                let p = self.confirm.take().unwrap();
                self.execute(p);
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.confirm = None,
            _ => {}
        }
    }

    fn execute(&mut self, p: Pending) {
        match p {
            Pending::WriteAnswer { q, answer, .. } => {
                let heading = q.heading.clone();
                match questions::write_answer(&q, &answer) {
                    Ok(()) => {
                        let msg = if answer.is_empty() {
                            format!("cleared the answer to {heading}")
                        } else {
                            format!("wrote [Answer]: {answer} to {heading}")
                        };
                        self.toast(msg, false);
                        self.q_choice.clear();
                        self.q_text = None;
                        self.reload(true);
                        // Move on to the next open question after this one, if any.
                        let index = self
                            .questions
                            .iter()
                            .position(|x| x.q.file == q.file && x.q.ordinal == q.ordinal);
                        if let (false, Some(index)) = (answer.is_empty(), index) {
                            let n = self.questions.len();
                            if let Some(next) = (1..n)
                                .map(|d| (index + d) % n)
                                .find(|i| self.questions[*i].q.is_open())
                            {
                                self.q_sel = next;
                            }
                        }
                    }
                    Err(e) => self.toast(format!("{e:#}"), true),
                }
            }
            Pending::SendKeys { pane, keys, label } => {
                let refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
                match herdr::send_keys(&pane, &refs) {
                    Ok(()) => self.toast(format!("chose {label}"), false),
                    Err(e) => self.toast(format!("{e:#}"), true),
                }
            }
            Pending::SendLine { pane, text } => match herdr::send_line(&pane, &text) {
                Ok(()) => self.toast("sent to the agent", false),
                Err(e) => self.toast(format!("{e:#}"), true),
            },
        }
    }
}

fn next_view(v: View, d: i32) -> View {
    let i = View::ALL.iter().position(|x| *x == v).unwrap() as i32;
    View::ALL[((i + d).rem_euclid(View::ALL.len() as i32)) as usize]
}

fn collect_questions(arts: &[Artifact]) -> Vec<QItem> {
    let mut out: Vec<QItem> = arts
        .iter()
        .filter(|a| a.is_questions)
        .flat_map(|a| {
            questions::parse_file(&a.path)
                .into_iter()
                .map(move |q| QItem {
                    q,
                    rel: a.rel.clone(),
                    stage: a.stage.clone(),
                    unit: a.unit.clone(),
                })
        })
        .collect();
    // A stable order (by path, then position in the file), so writing an answer does not move
    // the list under the cursor.
    out.sort_by(|a, b| a.rel.cmp(&b.rel).then(a.q.ordinal.cmp(&b.q.ordinal)));
    out
}

fn poll_herdr(root: &Path) -> HerdrSnap {
    match herdr::project_agents(root) {
        Ok(agents) => HerdrSnap {
            error: None,
            agents: agents
                .into_iter()
                .map(|agent| {
                    let (screen, prompt) = if agent.is_blocked() || agent.is_unclassified() {
                        let screen = herdr::read_screen(&agent.pane_id).ok();
                        let prompt = screen.as_deref().and_then(herdr::parse_prompt);
                        (screen, prompt)
                    } else {
                        (None, None)
                    };
                    // An unclassified screen counts only with a key-hint footer, not a bare numbered list.
                    let waiting =
                        agent.is_blocked() || prompt.as_ref().is_some_and(|p| p.hint.is_some());
                    AgentView {
                        agent,
                        waiting,
                        screen,
                        prompt,
                    }
                })
                .collect(),
        },
        Err(e) => HerdrSnap {
            error: Some(format!("{e:#}")),
            agents: Vec::new(),
        },
    }
}

pub fn run(start: PathBuf, intent: Option<String>) -> Result<()> {
    let mut app = App::new(start, intent);
    app.start_herdr_poller();
    let mut terminal = ratatui::init();
    let res = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    res
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    let mut last_reload = Instant::now();
    while !app.quit {
        app.poll_herdr();
        if let Some((_, _, at)) = &app.toast {
            if at.elapsed() > Duration::from_secs(4) {
                app.toast = None;
            }
        }
        terminal.draw(|f| draw::draw(f, app))?;
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(k) => app.on_key(k),
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
        if last_reload.elapsed() > Duration::from_secs(1) {
            app.reload(false);
            last_reload = Instant::now();
        }
    }
    Ok(())
}
