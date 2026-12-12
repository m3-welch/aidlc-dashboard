# aidlc-dashboard: requirements draft

A [herdr](https://herdr.dev) plugin that opens a TUI pane showing the live state of an
[AI-DLC](https://github.com/awslabs/aidlc-workflows) workflow in the current workspace.

## Requirements (as described)

1. **Herdr plugin.** Ships a `herdr-plugin.toml` with a pane entrypoint (split or overlay) plus
   `open` / `toggle` actions, so it can be bound to a key.
2. **V1 and V2 layouts.** Detect which layout the workspace uses and read the right state file:
   - **V1** (aidlc-rules 0.1.x to 1.0.x): `aidlc-docs/aidlc-state.md`, artifacts under
     `aidlc-docs/{inception,construction,operations}/`, `aidlc-docs/audit.md`.
   - **V2** (2.x): `aidlc/spaces/<space>/intents/<intent>/aidlc-state.md`, with the active intent
     from `aidlc/spaces/<space>/intents/active-intent`. Has five phases (Initialization,
     Ideation, Inception, Construction, Operation), stage slugs such as `functional-design`,
     and `**Active Agent**` / `**Current Stage**` fields.
3. **Flowchart of stages.** Phases and stages drawn as a flow, each marked pending, done,
   running, skipped or failed, read from the state file's checklist and `Current Status` block.
4. **Stage details.** Selecting a stage shows what it does (short built-in description per
   stage), its status, and the artifacts it produced.
5. **Running agents.** Show the agent working on a stage where the state file records one
   (V2 `Active Agent`), and, where possible, which herdr agent pane is driving the workflow.
6. **Multiple units.** In Construction, show each unit (`Per unit: <name>`) as its own lane with
   its own per-stage status.
7. **Markdown viewer.** Browse and render the Markdown files the workflow generated.
8. **Approval gates.** When the agent is waiting at an approval gate, show that prominently in
   the TUI, with the stage and what is being approved.
9. **Questions.** Detect question files (`*-questions.md`, `## Question N` blocks with options and
   an `[Answer]:` tag) and show them in the TUI, marking which are still unanswered.

## Open questions

- Answering from the TUI: should approving a gate or picking an answer write back (fill
  `[Answer]:` in the file, or send the reply to the agent pane through herdr), or is the TUI
  read-only for now?
- V2 records gates through its engine (`.aidlc-engine/`, plan-approval asks); exact detection
  needs checking against a real V2 project.
- Implementation language. Proposed: Rust with ratatui (same stack as herdr and most herdr
  plugins; one binary, file watching via `notify`).
