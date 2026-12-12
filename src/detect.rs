//! Find the AI-DLC project, its layout, and the state file to read.

use std::fs;
use std::path::{Path, PathBuf};

use crate::model::Layout;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub layout: Layout,
    pub project_root: PathBuf,
    pub record_dir: PathBuf,
    pub state_file: PathBuf,
    pub space: Option<String>,
    pub intent: Option<String>,
}

const STATE: &str = "aidlc-state.md";

/// Walk up from `start` to the first directory holding an AI-DLC workflow.
/// `intent` picks a V2 intent by its record directory name.
pub fn locate(start: &Path, intent: Option<&str>) -> Option<Located> {
    let start = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
    let mut dir: Option<&Path> = Some(&start);
    while let Some(d) = dir {
        if let Some(found) = locate_in(d, intent) {
            return Some(found);
        }
        dir = d.parent();
    }
    None
}

/// Look for a workflow in exactly this directory.
pub fn locate_in(root: &Path, intent: Option<&str>) -> Option<Located> {
    let v2 = root.join("aidlc").join("spaces");
    if v2.is_dir() {
        if let Some(found) = locate_v2(root, intent) {
            return Some(found);
        }
    }
    let v1_state = root.join("aidlc-docs").join(STATE);
    if v1_state.is_file() {
        return Some(Located {
            layout: Layout::V1,
            project_root: root.to_path_buf(),
            record_dir: root.join("aidlc-docs"),
            state_file: v1_state,
            space: None,
            intent: None,
        });
    }
    None
}

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The active space: `aidlc/active-space`, else `default`, else the first space with intents.
pub fn active_space(root: &Path) -> Option<String> {
    let spaces = root.join("aidlc").join("spaces");
    if let Some(sp) = read_trim(&root.join("aidlc").join("active-space")) {
        if spaces.join(&sp).is_dir() {
            return Some(sp);
        }
    }
    if spaces.join("default").is_dir() {
        return Some("default".into());
    }
    let mut names: Vec<String> = fs::read_dir(&spaces)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("intents").is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Intent record directories (those holding `aidlc-state.md`) in a space, newest state first.
pub fn list_intents(root: &Path, space: &str) -> Vec<String> {
    let dir = root
        .join("aidlc")
        .join("spaces")
        .join(space)
        .join("intents");
    let mut found: Vec<(std::time::SystemTime, String)> = fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().join(STATE).is_file())
                .filter_map(|e| {
                    let m = fs::metadata(e.path().join(STATE))
                        .and_then(|m| m.modified())
                        .ok()?;
                    Some((m, e.file_name().into_string().ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, n)| n).collect()
}

fn locate_v2(root: &Path, intent: Option<&str>) -> Option<Located> {
    let space = active_space(root)?;
    let intents_dir = root
        .join("aidlc")
        .join("spaces")
        .join(&space)
        .join("intents");
    let all = list_intents(root, &space);

    let chosen = intent
        .map(|s| s.to_string())
        .filter(|i| intents_dir.join(i).join(STATE).is_file())
        .or_else(|| {
            read_trim(&intents_dir.join("active-intent"))
                .filter(|i| intents_dir.join(i).join(STATE).is_file())
        })
        // Several intents and no cursor: the one most recently written.
        .or_else(|| all.first().cloned());

    if let Some(intent) = chosen {
        let record = intents_dir.join(&intent);
        return Some(Located {
            layout: Layout::V2,
            project_root: root.to_path_buf(),
            state_file: record.join(STATE),
            record_dir: record,
            space: Some(space),
            intent: Some(intent),
        });
    }
    // Before any intent exists the engine writes to the bare space record root.
    let bare = intents_dir.join(STATE);
    if bare.is_file() {
        return Some(Located {
            layout: Layout::V2,
            project_root: root.to_path_buf(),
            state_file: bare,
            record_dir: intents_dir,
            space: Some(space),
            intent: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_v1_from_subdir() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("aidlc-docs")).unwrap();
        fs::write(
            t.path().join("aidlc-docs").join(STATE),
            "# AI-DLC State Tracking",
        )
        .unwrap();
        fs::create_dir_all(t.path().join("src/deep")).unwrap();
        let l = locate(&t.path().join("src/deep"), None).unwrap();
        assert_eq!(l.layout, Layout::V1);
        assert!(l.state_file.ends_with("aidlc-docs/aidlc-state.md"));
    }

    #[test]
    fn finds_v2_active_intent() {
        let t = tempfile::tempdir().unwrap();
        let intents = t.path().join("aidlc/spaces/default/intents");
        for i in ["a-11111111", "b-22222222"] {
            fs::create_dir_all(intents.join(i)).unwrap();
            fs::write(intents.join(i).join(STATE), "x").unwrap();
        }
        fs::write(intents.join("active-intent"), "a-11111111\n").unwrap();
        let l = locate(t.path(), None).unwrap();
        assert_eq!(l.layout, Layout::V2);
        assert_eq!(l.intent.as_deref(), Some("a-11111111"));
        let l = locate(t.path(), Some("b-22222222")).unwrap();
        assert_eq!(l.intent.as_deref(), Some("b-22222222"));
    }
}
