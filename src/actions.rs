//! Plugin actions (`--action open|toggle|close`): open or close the dashboard pane beside the
//! focused pane. A running dashboard records its pane id per workspace under the plugin state
//! directory, so toggle can find it again.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::herdr;

const ENTRYPOINT: &str = "dashboard";

fn state_dir() -> Option<PathBuf> {
    std::env::var("HERDR_PLUGIN_STATE_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/state/herdr/plugins/aidlc-dashboard"))
        })
}

fn marker(workspace: &str) -> Option<PathBuf> {
    let safe: String = workspace
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    state_dir().map(|d| d.join("panes").join(safe))
}

/// Called by the running dashboard: remember this pane for its workspace.
pub fn register_self() {
    let (Ok(ws), Ok(pane)) = (
        std::env::var("HERDR_WORKSPACE_ID"),
        std::env::var("HERDR_PANE_ID"),
    ) else {
        return;
    };
    if let Some(m) = marker(&ws) {
        let _ = fs::create_dir_all(m.parent().unwrap());
        let _ = fs::write(&m, &pane);
    }
    if let Some(bin) = herdr::bin() {
        let _ = std::process::Command::new(bin)
            .args(["pane", "rename", &pane, "aidlc"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Called on exit: forget this pane.
pub fn unregister_self() {
    let (Ok(ws), Ok(pane)) = (
        std::env::var("HERDR_WORKSPACE_ID"),
        std::env::var("HERDR_PANE_ID"),
    ) else {
        return;
    };
    if let Some(m) = marker(&ws) {
        if fs::read_to_string(&m)
            .map(|p| p.trim() == pane)
            .unwrap_or(false)
        {
            let _ = fs::remove_file(m);
        }
    }
}

fn context() -> Value {
    std::env::var("HERDR_PLUGIN_CONTEXT_JSON")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

fn ctx_str(ctx: &Value, key: &str) -> Option<String> {
    ctx.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

fn workspace(ctx: &Value) -> Option<String> {
    ctx_str(ctx, "workspace_id").or_else(|| std::env::var("HERDR_WORKSPACE_ID").ok())
}

fn existing_pane(ws: &str) -> Option<String> {
    let pane = fs::read_to_string(marker(ws)?).ok()?.trim().to_string();
    let bin = herdr::bin()?;
    let ok = std::process::Command::new(bin)
        .args(["pane", "get", &pane])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    ok.then_some(pane)
}

fn open(ctx: &Value) -> Result<()> {
    let bin = herdr::bin().context("not running inside herdr")?;
    let plugin = std::env::var("HERDR_PLUGIN_ID").unwrap_or_else(|_| "aidlc-dashboard".into());
    let mut args: Vec<String> = vec![
        "plugin".into(),
        "pane".into(),
        "open".into(),
        "--plugin".into(),
        plugin,
        "--entrypoint".into(),
        ENTRYPOINT.into(),
        "--placement".into(),
        "split".into(),
        "--direction".into(),
        "right".into(),
        "--no-focus".into(),
    ];
    if let Some(p) = ctx_str(ctx, "focused_pane_id").or_else(|| std::env::var("HERDR_PANE_ID").ok())
    {
        args.push("--target-pane".into());
        args.push(p);
    } else if let Some(ws) = workspace(ctx) {
        args.push("--workspace".into());
        args.push(ws);
    }
    let cwd = ctx
        .get("worktree")
        .and_then(|w| w.get("checkout_path"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| ctx_str(ctx, "focused_pane_cwd"))
        .or_else(|| ctx_str(ctx, "workspace_cwd"));
    if let Some(cwd) = cwd {
        args.push("--cwd".into());
        args.push(cwd);
    }
    let out = std::process::Command::new(bin).args(&args).output()?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

fn close(pane: &str) -> Result<()> {
    let bin = herdr::bin().context("not running inside herdr")?;
    std::process::Command::new(bin)
        .args(["pane", "close", pane])
        .status()?;
    Ok(())
}

pub fn run(action: &str) -> Result<()> {
    let ctx = context();
    let ws = workspace(&ctx);
    let existing = ws.as_deref().and_then(existing_pane);
    match (action, existing) {
        ("open", Some(_)) => Ok(()),
        ("open", None) | ("toggle", None) => open(&ctx),
        ("toggle", Some(p)) | ("close", Some(p)) => close(&p),
        ("close", None) => Ok(()),
        (other, _) => anyhow::bail!("unknown action '{other}' (open, toggle, close)"),
    }
}
