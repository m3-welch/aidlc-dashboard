//! Parse `aidlc-state.md` (V1 and V2) into a [`Workflow`].

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use regex::Regex;
use std::sync::OnceLock;

use crate::artifacts;
use crate::detect::Located;
use crate::model::*;

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("valid regex"))
}

fn field_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"^\s*[-*]\s+\*\*([^*]+?)\*\*\s*:?\s*:\s*(.*?)\s*$|^\s*[-*]\s+\*\*([^*]+?):\*\*\s*(.*?)\s*$",
    )
}

fn checkbox_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^\s*[-*]\s+\[(.)\]\s+(.+?)\s*$")
}

fn per_unit_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"(?i)^\s*(?:[-*]\s+)?\**per[ -]unit\**\s*:\s*\**(.+?)\**\s*$",
    )
}

/// Strip emoji and decoration from a phase heading: `🔵 INCEPTION PHASE` → `INCEPTION`.
fn phase_name(heading: &str) -> String {
    let cleaned: String = heading
        .chars()
        .filter(|c| c.is_ascii() || c.is_alphanumeric())
        .collect();
    let cleaned = cleaned.trim().trim_matches('*').trim();
    let upper = cleaned.to_ascii_uppercase();
    let base = upper
        .strip_suffix(" PHASE")
        .unwrap_or(&upper)
        .trim()
        .to_string();
    if base.is_empty() {
        cleaned.to_string()
    } else {
        base
    }
}

fn is_phase_heading(h: &str) -> bool {
    let l = h.to_ascii_lowercase();
    l.contains("phase")
        || [
            "initialization",
            "ideation",
            "inception",
            "construction",
            "operation",
        ]
        .iter()
        .any(|k| l.contains(k))
}

/// Split `Requirements Analysis - [EXECUTE/SKIP]` into name and mode.
fn split_stage(text: &str) -> (String, Option<String>) {
    let text = text.replace("**", "");
    for sep in [" — ", " – ", " - ", " -- ", ": "] {
        if let Some(idx) = text.find(sep) {
            let name = text[..idx].trim().to_string();
            let mode = text[idx + sep.len()..].trim().to_string();
            return (name, Some(mode).filter(|m| !m.is_empty()));
        }
    }
    (text.trim().to_string(), None)
}

fn is_placeholder_unit(name: &str) -> bool {
    let n = name
        .trim()
        .trim_matches(|c| c == '[' || c == ']' || c == '{' || c == '}');
    n.is_empty() || n.eq_ignore_ascii_case("tbd") || n.eq_ignore_ascii_case("unit-name")
}

#[derive(Debug, Default, Clone)]
pub struct Parsed {
    pub fields: Vec<(String, String, String)>,
    pub phases: Vec<Phase>,
    pub current: CurrentStatus,
    pub project_name: Option<String>,
}

pub fn parse(text: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut section = String::new();
    let mut phase_idx: Option<usize> = None;
    let mut unit_idx: Option<usize> = None;
    let mut table: Vec<Vec<String>> = Vec::new();
    let mut in_code = false;

    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code || t.starts_with("<!--") {
            continue;
        }
        if let Some(h) = t.strip_prefix("## ") {
            section = h.trim().to_string();
            phase_idx = None;
            unit_idx = None;
            continue;
        }
        if let Some(h) = t.strip_prefix("### ") {
            unit_idx = None;
            let in_progress = section.to_ascii_lowercase().contains("progress")
                || section.to_ascii_lowercase().contains("stage");
            if in_progress && is_phase_heading(h) {
                let name = phase_name(h);
                let key = phase_key(&name);
                phase_idx = Some(match p.phases.iter().position(|ph| ph.key() == key) {
                    Some(i) => i,
                    None => {
                        p.phases.push(Phase {
                            name,
                            recorded_status: None,
                            stages: Vec::new(),
                            units: Vec::new(),
                        });
                        p.phases.len() - 1
                    }
                });
            } else {
                phase_idx = None;
            }
            continue;
        }
        if t.starts_with('#') {
            continue;
        }
        if section.eq_ignore_ascii_case("Unit Progress") && t.starts_with('|') {
            table.push(
                t.trim_matches('|')
                    .split('|')
                    .map(|c| c.trim().to_string())
                    .collect(),
            );
            continue;
        }
        if let Some(pi) = phase_idx {
            if let Some(c) = per_unit_re().captures(t) {
                let name = c[1].trim().to_string();
                if is_placeholder_unit(&name) {
                    unit_idx = None;
                } else {
                    let units = &mut p.phases[pi].units;
                    unit_idx = Some(match units.iter().position(|u| u.name == name) {
                        Some(i) => i,
                        None => {
                            units.push(Unit {
                                name,
                                owner: None,
                                stages: Vec::new(),
                            });
                            units.len() - 1
                        }
                    });
                }
                continue;
            }
            if let Some(c) = checkbox_re().captures(line) {
                let mark = c[1].chars().next().unwrap_or(' ');
                let (name, mode) = split_stage(&c[2]);
                let mut status = Status::from_checkbox(mark);
                if status == Status::Pending
                    && mode
                        .as_deref()
                        .is_some_and(|m| m.trim().eq_ignore_ascii_case("skip"))
                {
                    status = Status::Skipped;
                }
                let stage = Stage {
                    slug: slugify(&name),
                    name,
                    status,
                    mode,
                };
                match unit_idx {
                    Some(ui) => p.phases[pi].units[ui].stages.push(stage),
                    None => p.phases[pi].stages.push(stage),
                }
                continue;
            }
        }
        if let Some(c) = field_re().captures(line) {
            let (k, v) = match (c.get(1), c.get(2), c.get(3), c.get(4)) {
                (Some(k), Some(v), _, _) => (k.as_str(), v.as_str()),
                (_, _, Some(k), Some(v)) => (k.as_str(), v.as_str()),
                _ => continue,
            };
            p.fields
                .push((section.clone(), k.trim().to_string(), v.trim().to_string()));
        }
    }

    apply_phase_progress(&mut p);
    apply_unit_table(&mut p, &table);
    p.current = current_status(&p.fields);
    p.project_name = lookup(&p.fields, &["Project Information"], "Project")
        .or_else(|| lookup(&p.fields, &[], "Project Name"));
    merge_construction_template(&mut p);
    infer_running(&mut p);
    p
}

/// Look a field up, preferring the given sections in order, then anywhere.
fn lookup(fields: &[(String, String, String)], sections: &[&str], key: &str) -> Option<String> {
    for s in sections {
        if let Some((_, _, v)) = fields.iter().find(|(sec, k, v)| {
            sec.eq_ignore_ascii_case(s) && k.eq_ignore_ascii_case(key) && !v.is_empty()
        }) {
            return Some(v.clone());
        }
    }
    fields
        .iter()
        .find(|(_, k, v)| k.eq_ignore_ascii_case(key) && !v.is_empty())
        .map(|(_, _, v)| v.clone())
}

fn current_status(fields: &[(String, String, String)]) -> CurrentStatus {
    let cs = ["Current Status"];
    CurrentStatus {
        lifecycle_phase: lookup(fields, &cs, "Lifecycle Phase"),
        current_stage: lookup(fields, &cs, "Current Stage")
            .or_else(|| lookup(fields, &["Execution Plan Summary"], "In Progress")),
        next_stage: lookup(fields, &cs, "Next Stage"),
        status: lookup(fields, &cs, "Status"),
        active_agent: lookup(
            fields,
            &["Project Information", "Current Status"],
            "Active Agent",
        ),
        last_updated: lookup(fields, &cs, "Last Updated"),
        next_action: lookup(fields, &["Session Resume Point"], "Next Action"),
        current_unit: lookup(fields, &cs, "Current Unit")
            .or_else(|| lookup(fields, &cs, "Active Unit"))
            .or_else(|| lookup(fields, &cs, "Unit")),
    }
}

fn apply_phase_progress(p: &mut Parsed) {
    let recs: Vec<(String, String)> = p
        .fields
        .iter()
        .filter(|(s, _, _)| s.eq_ignore_ascii_case("Phase Progress"))
        .map(|(_, k, v)| (phase_key(k), v.clone()))
        .collect();
    for (key, v) in recs {
        match p.phases.iter_mut().find(|ph| ph.key() == key) {
            Some(ph) => ph.recorded_status = Some(v),
            None => p.phases.push(Phase {
                name: key.to_ascii_uppercase(),
                recorded_status: Some(v),
                stages: Vec::new(),
                units: Vec::new(),
            }),
        }
    }
}

/// `## Unit Progress` (V2 team ownership): `| unit | owner | <stage>… | gate |`.
fn apply_unit_table(p: &mut Parsed, rows: &[Vec<String>]) {
    let Some(header) = rows.first() else { return };
    let stage_cols: Vec<(usize, String)> = header
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            let l = h.to_ascii_lowercase();
            !["unit", "owner", "gate", "merged"].contains(&l.as_str())
        })
        .map(|(i, h)| (i, h.clone()))
        .collect();
    let ci = match p.phases.iter().position(|ph| ph.key() == "construction") {
        Some(i) => i,
        None => {
            p.phases.push(Phase {
                name: "CONSTRUCTION".into(),
                recorded_status: None,
                stages: Vec::new(),
                units: Vec::new(),
            });
            p.phases.len() - 1
        }
    };
    for row in rows.iter().skip(1) {
        if row
            .iter()
            .all(|c| c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' '))
        {
            continue;
        }
        let Some(name) = row.first().cloned() else {
            continue;
        };
        let owner = row.get(1).cloned().filter(|o| o != "-" && !o.is_empty());
        let stages = stage_cols
            .iter()
            .map(|(i, h)| {
                let cell = row.get(*i).map(|s| s.as_str()).unwrap_or("[ ]");
                let mark = cell
                    .trim()
                    .trim_start_matches('[')
                    .chars()
                    .next()
                    .unwrap_or(' ');
                Stage {
                    name: h.clone(),
                    slug: slugify(h),
                    status: Status::from_checkbox(mark),
                    mode: None,
                }
            })
            .collect();
        let units = &mut p.phases[ci].units;
        match units.iter_mut().find(|u| u.name == name) {
            Some(u) => {
                u.owner = owner;
                u.stages = stages;
            }
            None => units.push(Unit {
                name,
                owner,
                stages,
            }),
        }
    }
}

/// For a phase with units, the phase's own stage row is the union of the unit stages, each
/// with the combined status across units.
fn merge_construction_template(p: &mut Parsed) {
    for ph in &mut p.phases {
        if ph.units.is_empty() {
            continue;
        }
        let mut order: Vec<(String, String)> = ph
            .stages
            .iter()
            .map(|s| (s.slug.clone(), s.name.clone()))
            .collect();
        for u in &ph.units {
            for s in &u.stages {
                if !order.iter().any(|(sl, _)| sl == &s.slug) {
                    order.push((s.slug.clone(), s.name.clone()));
                }
            }
        }
        let template = ph.stages.clone();
        ph.stages = order
            .into_iter()
            .map(|(slug, name)| {
                let tpl = template.iter().find(|s| s.slug == slug);
                let unit_statuses: Vec<Status> = ph
                    .units
                    .iter()
                    .filter_map(|u| u.stages.iter().find(|s| s.slug == slug).map(|s| s.status))
                    .collect();
                let status = if unit_statuses.is_empty() {
                    tpl.map(|s| s.status).unwrap_or(Status::Pending)
                } else {
                    aggregate(unit_statuses.into_iter())
                };
                Stage {
                    name,
                    slug,
                    status,
                    mode: tpl.and_then(|s| s.mode.clone()),
                }
            })
            .collect();
        // Units listed without their own stages get the phase template.
        for u in &mut ph.units {
            if u.stages.is_empty() {
                u.stages = template.clone();
            }
        }
    }
}

/// V1 marks the running stage `[ ]` and names it in `Current Stage`. Mark it running.
fn infer_running(p: &mut Parsed) {
    let any_active = p.phases.iter().any(|ph| {
        ph.stages.iter().any(|s| s.status.is_active())
            || ph
                .units
                .iter()
                .any(|u| u.stages.iter().any(|s| s.status.is_active()))
    });
    if any_active {
        return;
    }
    let done = p
        .current
        .status
        .as_deref()
        .map(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("complete") && !l.contains("incomplete")
        })
        .unwrap_or(false);
    let Some(cur) = p.current.current_stage.as_deref().map(slugify) else {
        return;
    };
    if done || cur.is_empty() {
        return;
    }
    for ph in &mut p.phases {
        for s in &mut ph.stages {
            if s.status == Status::Pending && (s.slug == cur || cur.starts_with(&s.slug)) {
                s.status = Status::Running;
                return;
            }
        }
    }
}

/// Read and parse the located state file, then add units found on disk.
pub fn load(loc: &Located) -> Result<Workflow> {
    let text = fs::read_to_string(&loc.state_file)
        .with_context(|| format!("reading {}", loc.state_file.display()))?;
    let parsed = parse(&text);
    let mut wf = Workflow {
        layout: loc.layout,
        project_root: loc.project_root.clone(),
        record_dir: loc.record_dir.clone(),
        state_file: loc.state_file.clone(),
        space: loc.space.clone(),
        intent: loc.intent.clone(),
        project_name: parsed.project_name,
        fields: parsed.fields,
        phases: parsed.phases,
        current: parsed.current,
    };
    discover_units(&mut wf);
    Ok(wf)
}

/// Add Construction units that have a folder under `construction/` but are not in the state
/// file, deriving each stage's status from the artifacts it holds.
fn discover_units(wf: &mut Workflow) {
    let dir = wf.record_dir.join("construction");
    let Ok(rd) = fs::read_dir(&dir) else { return };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && !artifacts::is_shared_construction_dir(n))
        .collect();
    names.sort();
    let Some(ci) = wf.phases.iter().position(|p| p.key() == "construction") else {
        return;
    };
    let template: Vec<Stage> = wf.phases[ci].stages.clone();
    // Folder names that are stage slugs belong to a unit-less Construction layout.
    names.retain(|n| !template.iter().any(|s| &s.slug == n));
    if names.is_empty() {
        return;
    }
    let cur_stage = wf.current.current_stage.as_deref().map(slugify);
    let cur_unit = wf.current.current_unit.clone();
    for name in names {
        if wf.phases[ci].units.iter().any(|u| u.name == name) {
            continue;
        }
        let unit_dir = dir.join(&name);
        let stages = template
            .iter()
            .map(|t| {
                let mut status = if t.status == Status::Skipped {
                    Status::Skipped
                } else if artifacts::stage_has_output(&unit_dir, &t.slug) {
                    Status::Done
                } else {
                    Status::Pending
                };
                // The stage under way stays under way for the current unit (any unit, when the
                // state file does not name one): drafts on disk do not finish it.
                if t.status.is_active()
                    && cur_stage.as_deref().is_none_or(|c| c == t.slug)
                    && cur_unit.as_deref().is_none_or(|u| u == name)
                {
                    status = t.status;
                }
                Stage {
                    status,
                    ..t.clone()
                }
            })
            .collect();
        wf.phases[ci].units.push(Unit {
            name,
            owner: None,
            stages,
        });
    }
}

#[allow(dead_code)]
pub fn load_path(p: &Path) -> Result<Parsed> {
    Ok(parse(&fs::read_to_string(p)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = include_str!("../tests/fixtures/v1/aidlc-docs/aidlc-state.md");
    const V2: &str = include_str!(
        "../tests/fixtures/v2/aidlc/spaces/default/intents/widget-cart-1a2b3c4d/aidlc-state.md"
    );

    #[test]
    fn parses_v1() {
        let p = parse(V1);
        let names: Vec<_> = p.phases.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["INCEPTION", "CONSTRUCTION", "OPERATIONS"]);
        let inc = &p.phases[0];
        assert_eq!(inc.stages[0].slug, "workspace-detection");
        assert_eq!(inc.stages[0].status, Status::Done);
        assert_eq!(p.current.lifecycle_phase.as_deref(), Some("CONSTRUCTION"));
        // `Current Stage` names a `[ ]` stage: it reads as running.
        let fd = p.phases[1]
            .stages
            .iter()
            .find(|s| s.slug == "functional-design")
            .unwrap();
        assert_eq!(fd.status, Status::Running);
        let skipped = inc
            .stages
            .iter()
            .find(|s| s.slug == "user-stories")
            .unwrap();
        assert_eq!(skipped.status, Status::Skipped);
    }

    #[test]
    fn parses_v2_units() {
        let p = parse(V2);
        assert_eq!(p.phases.len(), 5);
        let c = p.phases.iter().find(|p| p.key() == "construction").unwrap();
        let units: Vec<_> = c.units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(units, ["widget-cart", "widget-checkout"]);
        assert_eq!(c.units[0].stages[0].status, Status::Done);
        assert_eq!(c.units[0].stages[1].status, Status::AwaitingApproval);
        assert_eq!(c.status(), Status::Running);
        assert_eq!(
            p.current.active_agent.as_deref(),
            Some("aidlc-architect-agent")
        );
        let fd = c
            .stages
            .iter()
            .find(|s| s.slug == "nfr-requirements")
            .unwrap();
        assert_eq!(fd.status, Status::AwaitingApproval);
    }
}
