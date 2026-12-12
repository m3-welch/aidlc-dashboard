//! Markdown files the workflow generated, and which stage and unit each belongs to.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::model::Workflow;

#[derive(Clone, Debug)]
pub struct Artifact {
    pub path: PathBuf,
    /// Path relative to the record directory, with `/` separators.
    pub rel: String,
    pub phase: Option<String>,
    pub unit: Option<String>,
    pub stage: Option<String>,
    pub is_questions: bool,
    pub modified: Option<SystemTime>,
}

const PHASE_DIRS: &[(&str, &str)] = &[
    ("initialization", "initialization"),
    ("ideation", "ideation"),
    ("inception", "inception"),
    ("construction", "construction"),
    ("operation", "operation"),
    ("operations", "operation"),
];

/// Folder names that are not stages but map onto one.
const ALIASES: &[(&str, &str)] = &[
    ("requirements", "requirements-analysis"),
    ("code", "code-generation"),
    ("execution-plan", "workflow-planning"),
    ("workflow-plan", "workflow-planning"),
    ("units", "units-generation"),
    ("unit-of-work", "units-generation"),
    ("stories", "user-stories"),
];

/// Construction folders shared by all units rather than one unit's.
pub fn is_shared_construction_dir(name: &str) -> bool {
    matches!(
        name,
        "plans" | "build-and-test" | "shared" | "common" | "audit" | "integration"
    )
}

pub fn is_questions_file(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with("-questions.md") || l == "questions.md" || l.ends_with("_questions.md")
}

/// True when `<unit_dir>/<slug>` (or its alias) holds a Markdown file other than questions.
pub fn stage_has_output(unit_dir: &Path, slug: &str) -> bool {
    let mut dirs = vec![unit_dir.join(slug)];
    for (alias, target) in ALIASES {
        if *target == slug {
            dirs.push(unit_dir.join(alias));
        }
    }
    dirs.iter().any(|d| {
        fs::read_dir(d)
            .map(|rd| {
                rd.filter_map(|e| e.ok()).any(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.ends_with(".md") && !is_questions_file(&n) && !n.ends_with("-plan.md")
                })
            })
            .unwrap_or(false)
    })
}

/// Every Markdown file under the record directory, newest first.
pub fn scan(wf: &Workflow) -> Vec<Artifact> {
    let slugs: Vec<String> = wf
        .phases
        .iter()
        .flat_map(|p| {
            p.stages.iter().map(|s| s.slug.clone()).chain(
                p.units
                    .iter()
                    .flat_map(|u| u.stages.iter().map(|s| s.slug.clone())),
            )
        })
        .collect();
    let units: Vec<String> = wf
        .phases
        .iter()
        .flat_map(|p| p.units.iter().map(|u| u.name.clone()))
        .collect();
    let mut files = Vec::new();
    walk(&wf.record_dir, 0, &mut files);
    let mut out: Vec<Artifact> = files
        .into_iter()
        .map(|path| {
            let rel = path
                .strip_prefix(&wf.record_dir)
                .unwrap_or(&path)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            let (phase, unit, stage) = classify(&rel, &slugs, &units);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Artifact {
                modified: fs::metadata(&path).and_then(|m| m.modified()).ok(),
                is_questions: is_questions_file(&name) || has_question_blocks(&path),
                path,
                rel,
                phase,
                unit,
                stage,
            }
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.rel.cmp(&b.rel)));
    out
}

fn has_question_blocks(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|t| t.contains("[Answer]:") && t.contains("Question"))
        .unwrap_or(false)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth + 1, out);
        } else if name.ends_with(".md") {
            out.push(p);
        }
    }
}

fn stage_for(component: &str, slugs: &[String]) -> Option<String> {
    let c = component.trim_end_matches(".md");
    if slugs.iter().any(|s| s == c) {
        return Some(c.to_string());
    }
    ALIASES
        .iter()
        .find(|(a, _)| *a == c)
        .map(|(_, t)| t.to_string())
}

/// Work out `(phase, unit, stage)` from a path relative to the record directory.
pub fn classify(
    rel: &str,
    slugs: &[String],
    units: &[String],
) -> (Option<String>, Option<String>, Option<String>) {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() < 2 {
        return (None, None, None);
    }
    let Some(phase) = PHASE_DIRS
        .iter()
        .find(|(d, _)| *d == parts[0])
        .map(|(_, p)| p.to_string())
    else {
        return (None, None, None);
    };
    let dirs = &parts[1..parts.len() - 1];
    let file = parts[parts.len() - 1];
    let stem = file.trim_end_matches(".md");
    let mut unit = None;
    let mut stage = None;
    let mut rest = dirs;
    if phase == "construction" {
        if let Some(first) = dirs.first() {
            if stage_for(first, slugs).is_none() && !is_shared_construction_dir(first) {
                unit = Some(first.to_string());
                rest = &dirs[1..];
            }
        }
    }
    for d in rest {
        if let Some(s) = stage_for(d, slugs) {
            stage = Some(s);
            break;
        }
    }
    if stage.is_none() {
        // V1 plans: `plans/<unit>-<stage>-plan.md`, `<stage>-questions.md`, `execution-plan.md`.
        let mut best: Option<&String> = None;
        for s in slugs {
            if stem.contains(s.as_str()) && best.is_none_or(|b| s.len() > b.len()) {
                best = Some(s);
            }
        }
        stage = best.cloned().or_else(|| {
            ALIASES
                .iter()
                .find(|(a, _)| stem.contains(a))
                .map(|(_, t)| t.to_string())
        });
        if unit.is_none() {
            unit = units
                .iter()
                .find(|u| stem.starts_with(&format!("{u}-")))
                .cloned();
        }
    }
    (Some(phase), unit, stage)
}

/// A cheap fingerprint of every file under `dir` (paths, sizes, mtimes), to notice changes.
pub fn signature(dir: &Path, extra: &Path) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut files = Vec::new();
    walk(dir, 0, &mut files);
    files.push(extra.to_path_buf());
    files.sort();
    let mut h = DefaultHasher::new();
    for f in files {
        f.hash(&mut h);
        if let Ok(m) = fs::metadata(&f) {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn classifies_paths() {
        let slugs = s(&[
            "requirements-analysis",
            "functional-design",
            "code-generation",
        ]);
        let units = s(&["orders-api"]);
        assert_eq!(
            classify("inception/requirements/requirements.md", &slugs, &units),
            (
                Some("inception".into()),
                None,
                Some("requirements-analysis".into())
            )
        );
        assert_eq!(
            classify(
                "construction/orders-api/functional-design/rules.md",
                &slugs,
                &units
            ),
            (
                Some("construction".into()),
                Some("orders-api".into()),
                Some("functional-design".into())
            )
        );
        assert_eq!(
            classify(
                "construction/plans/orders-api-functional-design-plan.md",
                &slugs,
                &units
            ),
            (
                Some("construction".into()),
                Some("orders-api".into()),
                Some("functional-design".into())
            )
        );
        assert_eq!(classify("audit.md", &slugs, &units), (None, None, None));
    }
}
