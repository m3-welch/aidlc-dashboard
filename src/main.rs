//! aidlc-dashboard: a herdr plugin pane that shows the live state of an AI-DLC workflow.

mod actions;
mod artifacts;
mod detect;
mod herdr;
mod model;
mod questions;
mod stages;
mod state;
mod ui;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

const HELP: &str = "\
aidlc-dashboard: live view of an AI-DLC workflow (V1 aidlc-docs/ and V2 aidlc/spaces/)

USAGE:
    aidlc-dashboard [--root PATH] [--intent NAME]   open the dashboard
    aidlc-dashboard --dump [--root PATH]            print the parsed workflow and exit
    aidlc-dashboard --action open|toggle|close      herdr plugin actions

OPTIONS:
    --root PATH      project folder (default: the current folder, searching upward)
    --intent NAME    V2 intent record folder to show (default: the active intent)
    -h, --help       show this help
    -V, --version    show the version
";

struct Args {
    root: Option<PathBuf>,
    intent: Option<String>,
    action: Option<String>,
    dump: bool,
}

fn parse_args() -> Result<Option<Args>> {
    let mut a = Args {
        root: None,
        intent: None,
        action: None,
        dump: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("aidlc-dashboard {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--root" => a.root = Some(PathBuf::from(it.next().context("--root needs a path")?)),
            "--intent" => a.intent = Some(it.next().context("--intent needs a name")?),
            "--action" => a.action = Some(it.next().context("--action needs a name")?),
            "--dump" => a.dump = true,
            other if !other.starts_with('-') && a.root.is_none() => {
                a.root = Some(PathBuf::from(other))
            }
            other => bail!("unknown argument '{other}'\n\n{HELP}"),
        }
    }
    Ok(Some(a))
}

fn dump(start: PathBuf, intent: Option<String>) -> Result<()> {
    let loc = detect::locate(&start, intent.as_deref())
        .with_context(|| format!("no AI-DLC workflow found from {} upward", start.display()))?;
    let wf = state::load(&loc)?;
    println!(
        "layout: {}  state: {}",
        wf.layout.label(),
        wf.state_file.display()
    );
    if let Some(i) = &wf.intent {
        println!("intent: {}/{}", wf.space.clone().unwrap_or_default(), i);
    }
    let c = &wf.current;
    println!(
        "phase: {}  stage: {}  next: {}  status: {}  agent: {}",
        c.lifecycle_phase.as_deref().unwrap_or("-"),
        c.current_stage.as_deref().unwrap_or("-"),
        c.next_stage.as_deref().unwrap_or("-"),
        c.status.as_deref().unwrap_or("-"),
        c.active_agent.as_deref().unwrap_or("-"),
    );
    for ph in &wf.phases {
        println!(
            "{} {} [{}]",
            ph.status().glyph(),
            ph.name,
            ph.status().label()
        );
        for s in &ph.stages {
            println!(
                "    {} {:<28} {}",
                s.status.glyph(),
                s.slug,
                s.status.label()
            );
        }
        for u in &ph.units {
            let row: Vec<String> = u
                .stages
                .iter()
                .map(|s| format!("{}{}", s.status.glyph(), s.slug))
                .collect();
            println!("    unit {:<20} {}", u.name, row.join(" "));
        }
    }
    let waiting = wf.awaiting_approval();
    if !waiting.is_empty() {
        println!("awaiting approval: {}", waiting.join(", "));
    }
    let arts = artifacts::scan(&wf);
    println!("documents: {}", arts.len());
    for a in &arts {
        let tag = match (&a.stage, &a.unit) {
            (Some(s), Some(u)) => format!("{s} / {u}"),
            (Some(s), None) => s.clone(),
            _ => "-".into(),
        };
        println!("    {:<60} {}", a.rel, tag);
    }
    let qs: Vec<_> = arts
        .iter()
        .filter(|a| a.is_questions)
        .flat_map(|a| questions::parse_file(&a.path))
        .collect();
    let open = qs.iter().filter(|q| q.is_open()).count();
    println!("questions: {} ({} open)", qs.len(), open);
    for q in &qs {
        println!(
            "    {} {} :: {} [{} options] answer={}",
            if q.is_open() { "○" } else { "✓" },
            q.file.file_name().unwrap().to_string_lossy(),
            q.heading,
            q.options.len(),
            q.answer.as_deref().unwrap_or("")
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let Some(args) = parse_args()? else {
        return Ok(());
    };
    if let Some(action) = &args.action {
        return actions::run(action);
    }
    let start = match args.root {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    if args.dump {
        return dump(start, args.intent);
    }
    actions::register_self();
    let res = ui::run(start, args.intent);
    actions::unregister_self();
    res
}
