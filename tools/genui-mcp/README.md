# weaver-genui MCP

Lets agents open native weaver-genui windows on the desktop, keep them current
with patches, and read back what the user clicked.

- `weaver-genui-mcp`: MCP server (stdio). Tools: `genui_catalog`,
  `genui_open_window`, `genui_patch_window`, `genui_set_document`,
  `genui_get_events`, `genui_list_windows`, `genui_close_window`.
- `weaver-genui-view`: one window per process, started by the server. Motion
  comes from `weaver_genui::motion::TileMotion`; egui is only the canvas.

Windows listen on `$XDG_RUNTIME_DIR/weaver-genui/<id>.sock` (one JSON request
per line, see `src/bin/weaver-genui-view.rs`) and outlive the MCP session, so
any agent can list and reattach to them. Documents are validated before a
window opens; errors come back to the agent as tool errors.

## Build and register

```sh
cargo build --release --offline
claude mcp add -s user weaver-genui -- "$PWD/mcp.sh"
```

`mcp.sh` puts Wayland, xkbcommon and GL from the Nix store on
`LD_LIBRARY_PATH` (NixOS) and starts the server.

## Theme

Windows follow the system theme and restyle live when it changes:

1. `WEAVER_GENUI_THEME=/path/theme.json`: flat role colours (`bg`, `surface`,
   `raised`, `line`, `text`, `text-soft`, `accent`, `on-accent`, `ok`,
   `working`, `attention`, `fault`), `radius-scale`, `border`, `font`,
   `heading-font`, `mono-font`, `motion`.
2. Noctalia (`~/.config/noctalia/config.toml`): the active palette, shell
   font, `corner_radius_scale`, panel border width, `[shell.animation]
   enabled`, and the desktop widgets' font for headings.
3. A neutral dark fallback.

## Demo and skill

`python3 examples/demo.py [--keep]` opens four windows through the MCP server
(task, pipeline, dashboard, review) and plays a scripted run that waits for
your approval. `examples/*.json` are the documents.

`skill/weaver-genui/SKILL.md` teaches agents when and how to use the windows.
Install it with `ln -s "$PWD/skill/weaver-genui" ~/.claude/skills/`.

## Window behaviour

Windows open floating at the height their first document needs (min size = max
size, which niri treats as a fixed-size floating window). niri does not let a
floating window grow later, so content that outgrows the window scrolls with
the mouse wheel. Drag any empty spot to move a window. Confirm prompts are
drawn in the theme.

## Interaction

Buttons, approvals and toggles deliver the events named in their `actions`.
Actions with `"confirm": true` ask the user in the window first. Pressing a
control changes its box size (wider, shorter); the label never stretches.
