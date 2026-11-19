# weaver-genui MCP

Lets agents open native weaver-genui windows on the desktop, keep them current
with patches, and read back what the user clicked.

- `weaver-genui-mcp`: MCP server (stdio). Tools: `genui_catalog`,
  `genui_open_window`, `genui_patch_window`, `genui_set_document`,
  `genui_get_events`, `genui_list_windows`, `genui_close_window`.
- `weaver-genui`: command line client for scripts and other programs (see
  [Without MCP](#without-mcp)).
- `weaver-genui-view`: one window per process, started by the server or the CLI. Motion
  comes from `weaver_genui::motion::TileMotion`; egui is only the canvas.

Windows listen on `$XDG_RUNTIME_DIR/weaver-genui/<id>.sock` (one JSON request
per line, see `src/bin/weaver-genui-view.rs`) and outlive the MCP session, so
any agent can list and reattach to them. Documents are validated before a
window opens; errors come back to the agent as tool errors.

<p align="center"><img src="assets/agent-window.gif" width="420" alt="An agent window drawing itself card by card, then updating as the agent works"></p>

## Install

From the repository root, on Debian/Ubuntu/Mint, Fedora, Arch, openSUSE or
NixOS:

```sh
./install.sh            # libraries, Rust, fonts, build, register with agents, skill
./install.sh --help     # options: --style, --no-deps, --no-fonts, --no-agents, --uninstall
./update.sh             # later: pull the latest version and reinstall, keeping your style
```

It installs into `~/.local/share/weaver-genui/` and registers
`~/.local/share/weaver-genui/mcp.sh` with Claude Code, Codex, opencode and
Antigravity (whichever you have). By hand:

```sh
cargo build --release
claude mcp add -s user weaver-genui -- "$PWD/mcp.sh"
```

`mcp.sh` recovers the desktop session's variables, puts Wayland, xkbcommon
and GL from the Nix store on `LD_LIBRARY_PATH` (NixOS) and starts the server.

## Style

Windows restyle live when their theme changes. First match wins:

1. `WEAVER_GENUI_THEME=/path/theme.json`: flat role colours (`bg`, `surface`,
   `raised`, `line`, `text`, `text-soft`, `accent`, `on-accent`, `ok`,
   `working`, `attention`, `fault`), `radius-scale`, `border`, `font`,
   `heading-font`, `mono-font`, `motion`.
2. The style, from `WEAVER_GENUI_STYLE` or `~/.config/weaver-genui/style`:
   - `rune` (default): weaver-genui's own look, as in its README, after
     [Rune](https://github.com/anomalyco/rune): dark neutral tokens, a blue
     accent, rounded cards with a hairline edge, Inter and Geist Mono, and
     each card drawn by a pen as it appears (`weaver_genui::draw`, timed by
     `TileMotion`).
   - `pixel`: pixel art after Glowgrid: cards with stepped corners and hard
     shadows, Pixelify Sans, Silkscreen, VT323 and IBM Plex Sans.
   - `system`: your desktop. Noctalia (`~/.config/noctalia/config.toml`): the
     active palette, shell font, `corner_radius_scale`, panel border width,
     `[shell.animation] enabled`, and the desktop widgets' font for headings;
     else a neutral dark theme.

## Demo and skill

`python3 examples/demo.py [--keep]` opens four windows through the MCP server
(task, pipeline, dashboard, review) and plays a scripted run that waits for
your approval. `examples/*.json` are the documents.

`skill/weaver-genui/SKILL.md` teaches agents when and how to use the windows.
Install it with `ln -s "$PWD/skill/weaver-genui" ~/.claude/skills/`.

## Without MCP

MCP is only one client. Every window is a process on a Unix socket, and
`weaver-genui` (installed next to the server) speaks the same protocol from a
shell; Rust programs can use `genui_mcp::client` directly.

```sh
weaver-genui open counter --title Counter @counter.json
weaver-genui patch counter '{"op":"set_property","node_id":"count","path":"/props/value","value":3}'
weaver-genui list
weaver-genui close counter
```

Events are pushed, not polled. `subscribe` prints each event as a JSON line
the moment it happens and exits when the window closes; with a command after
`--` it runs that command per event instead (event JSON on stdin,
`WEAVER_EVENT`, `WEAVER_NODE` and `WEAVER_KIND` in the environment):

```sh
weaver-genui subscribe counter                      # stream as JSON lines
weaver-genui subscribe counter --event reset -- ./reset.sh
```

Each subscriber gets every event; subscribing does not take events from the
queue that `events` / `genui_get_events` reads. On the socket this is
`{"op":"subscribe"}`, answered with `{"ok":true}` and then one event per line.

## Window behaviour

Windows open floating at the height their first document needs (min size = max
size, which niri treats as a fixed-size floating window). niri does not let a
floating window grow later, so content that outgrows the window scrolls with
the mouse wheel. Drag any empty spot to move a window. Confirm prompts are
drawn in the theme.

## Lessons

A document with `"state"` is an interactive lesson: it uses the desktop
components (sliders, steppers, charts, cards, ...), formulas and `update`
actions from weaver-genui's [logic](../../README.md#interactive-lessons),
and the window runs it by itself: clicks press, sliders drag, Tab and the
arrows work, and timers tick. It is drawn by the library's own animated
renderer (the same frames as the README GIFs) and rasterised with resvg.

Agents learn when to teach from the server itself. The tool descriptions
split windows into *show your work* and *teach*; `genui_catalog` adds
`lesson_design` (which requests call for a lesson, and how to build an
explorer, simulation, step-through, quiz or comparison), `lesson_examples`
(a complete document for each) and `lessons` (components and formulas). A
document that uses lesson components without `state` is rejected with that
fix, and `genui_open_window` answers with `hints` when a lesson validates but
would not teach well (a control bound to nothing, a button without an action,
a chart that rescales, nothing explaining what just happened).

<p align="center"><img src="assets/lesson-window.gif" width="560" alt="A lesson window teaching bounded channels: Send fills the buffer, a second Send suspends the sender, Receive frees it, then the capacity goes up to 2"></p>

## Interaction

Buttons, approvals and toggles deliver the events named in their `actions`.
Actions with `"confirm": true` ask the user in the window first. Pressing a
control changes its box size (wider, shorter); the label never stretches.
