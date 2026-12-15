# aidlc-dashboard

A [herdr](https://herdr.dev) plugin that opens a pane beside your agents showing the live
state of an [AI-DLC](https://github.com/awslabs/aidlc-workflows) workflow:

- **Flowchart of stages**: each stage is a box joined by arrows, phase by phase. The box's border
  and colour show its status (pending, running, awaiting approval, revising, done, skipped), and
  the current stage carries the agent working on it.
- **Units of work**: in Construction, each stage box shows one marker per unit; pick a unit with
  `h`/`l` to see the flow for that unit alone.
- **Stage details**: what the stage does, the agents involved, its documents and its questions.
- **Fits any pane size**: views sit side by side in a wide pane and stack in a narrow one; stage
  boxes widen, narrow and rewrap to fill the width, and the header, tabs and key hints shorten to
  fit.
- **Documents**: browse and read the Markdown files the workflow generated, rendered in the
  terminal.
- **Questions**: every question in `*-questions.md` files and plans with `[Answer]:` tags.
  Choose an option or type an answer, and it is written back into the file's `[Answer]:` tag.
- **Approval gates**: when an agent stops at a multiple-choice prompt (an approval gate or a
  structured question from the agent SDK), the dashboard shows the question and its options, and
  choosing one sends that choice to the agent.

![Workflow view: phases and stages as a flowchart, with a lane per unit in Construction](docs/screenshots/flow.png)

<table>
<tr>
<td width="33%"><img src="docs/screenshots/gate.png" alt="Approval gate view"><br><b>Approval gate</b>: the waiting agent's question and options, answered from the dashboard.</td>
<td width="33%"><img src="docs/screenshots/questions.png" alt="Questions view"><br><b>Questions</b>: choose an option and write it into the file's <code>[Answer]:</code> tag.</td>
<td width="33%"><img src="docs/screenshots/documents.png" alt="Documents view"><br><b>Documents</b>: the workflow's Markdown files, rendered.</td>
</tr>
</table>

The screenshots use the V2 example project in `tests/fixtures/v2`.

It reads both file layouts:

| Layout | State file | Documents |
| --- | --- | --- |
| V1 (aidlc-rules 0.1 to 1.x) | `aidlc-docs/aidlc-state.md` | `aidlc-docs/{inception,construction,operations}/` |
| V2 (2.x) | `aidlc/spaces/<space>/intents/<intent>/aidlc-state.md` | the same intent folder |

For V2 it follows `aidlc/active-space` and the space's `intents/active-intent`. Press `i` to
switch to another intent in the space.

## Install

Requirements:

- **herdr 0.9.0 or later.**
- **Rust 1.82 or later, with `cargo` on your `PATH`.** herdr builds the plugin from source when it
  installs or updates it (`cargo build --release --locked`), so there is no prebuilt binary to
  download. Check with `cargo --version`; install Rust with [rustup](https://rustup.rs), or bring
  an older toolchain up to date with `rustup update`. The first build takes a minute or two.

```bash
herdr plugin install m3-welch/aidlc-dashboard
```

Then open it beside the focused pane:

```bash
herdr plugin action invoke m3-welch.aidlc-dashboard.toggle
```

or bind a key in `~/.config/herdr/config.toml`:

```toml
[[keys.command]]
key = "prefix+a"
type = "plugin_action"
command = "m3-welch.aidlc-dashboard.toggle"
description = "AI-DLC dashboard"
```

To pin a release instead of following `main`, pass its tag:

```bash
herdr plugin install m3-welch/aidlc-dashboard --ref 0.1.0
```

Release tags are the bare version, with no `v` prefix (`0.1.0`, not `v0.1.0`), and match
`version` in `herdr-plugin.toml` and `Cargo.toml`.

For local development, link a checkout instead (link does not build, so build first):

```bash
cargo build --release
herdr plugin link .
```

It also runs on its own, outside herdr, with everything except the agent gate:

```bash
aidlc-dashboard --root ~/code/my-project
aidlc-dashboard --dump --root ~/code/my-project   # print the parsed workflow and exit
```

## Keys

| Key | Action |
| --- | --- |
| `w` `d` `a` `g`, `tab` | Workflow, Documents, Questions, Approval gate; next view |
| `j` `k`, arrows | Move |
| `h` `l` | Workflow: move between unit lanes |
| `enter` | Workflow: browse the stage's documents. Documents: open |
| `o` | Open the stage's first document, or the question's file |
| `s` | Open `aidlc-state.md` |
| `c` | Jump to the current stage |
| `1`-`9` | Questions: choose an option (toggles for "select all that apply"). Gate: choose that option in the agent |
| `t` | Questions: type an answer or the text for "Other". Gate: type a reply to the agent |
| `enter` (Questions) | Write the answer into the file |
| `u` | Clear a written answer |
| `f` | Gate: focus the agent's pane |
| `i` | Next V2 intent |
| `r` | Reload now (it also reloads every second) |
| `?` | Help |
| `q` | Quit |

Every write asks for confirmation first, showing exactly what will be written or sent.

## How it works

- **State**: the dashboard parses the `## Stage Progress` checklist under each phase heading.
  Checkboxes `[ ]`, `[-]`, `[?]`, `[R]`, `[x]` and `[S]` map to pending, running, awaiting
  approval, revising, done and skipped. `Per unit: <name>` lines and the V2 `## Unit Progress`
  table give the units. Folders under `construction/<unit>/` add units the state file does not
  list, with each stage's status read from the documents present. The `## Current Status` block
  gives the current stage, the next stage and the status, and `Active Agent` names the agent.
  V1 marks the running stage `[ ]`, so the stage named in `Current Stage` is shown as running.
- **Questions**: any heading block holding an `[Answer]:` tag is a question. Lettered options
  are written as letters (`B`, or `A, C`), as the AI-DLC question format asks. Unlettered options,
  such as the V2 summary confirmation, are written as their exact label (`Looks correct`).
  Free text for an "Other" option follows its letter (`X - <text>`). The file is read again just
  before writing, only that one line is changed, and the write is refused if the question has
  moved.
- **Agents and gates**: no agent SDK is involved. The dashboard works through herdr, so it does
  not depend on which agent runs the workflow. `herdr agent list` gives the agents whose folder
  is in the project or that share the dashboard's workspace. herdr reports an agent as
  `blocked` when it shows an approval or question UI. The dashboard then reads the agent's
  screen (`herdr agent read`) and finds the choices. Choosing one sends the arrow keys from the
  highlighted option and Enter (`herdr agent send-keys`), or the option's number key when no
  option is highlighted. Set `AIDLC_DASHBOARD_SELECT=digits` to always send the number key.

  | Agent | Prompts covered |
  | --- | --- |
  | Claude Code | Permission prompts (`❯ 1. Yes` …) and `AskUserQuestion` choices, including description lines under options and `[ ]` multi-select boxes |
  | GitHub Copilot CLI | Tool permission and folder trust prompts (`1. Yes` … `3. No, and tell Copilot what to do differently (Esc)`) and question pickers |
  | Others | Any prompt drawn as a numbered list, or an unnumbered list with a `❯` marker |

  Choices inside a box (`│ … │`) are read with the action they approve, such as the command
  to run. If herdr cannot classify an agent's screen (`unknown`), the dashboard still treats it
  as waiting when the screen shows choices with a key-hint footer such as
  `enter to select · esc to cancel`.

## Development

```bash
cargo test
cargo run -- --root tests/fixtures/v2
cargo run -- --dump --root tests/fixtures/v1
```

`tests/fixtures/` holds a small V1 project and a V2 project with two units and a stage waiting at
its approval gate.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this project by you, as defined in the Apache-2.0 license,
shall be dual licensed as above, without any additional terms or conditions.
