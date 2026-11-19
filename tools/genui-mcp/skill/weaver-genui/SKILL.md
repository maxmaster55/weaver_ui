---
name: weaver-genui
description: Show the user what you are doing in native desktop windows through the weaver-genui MCP server (genui_* tools), or teach them something with an interactive lesson window (a simulation, step-through or quiz they play with). Use when the user asks you to explain or teach a concept and seeing it would help, when a task runs for more than a few steps, when the user asks to see progress, a dashboard, a review, or a status window, when you need the user to approve something outside the terminal, or when they mention genui, weaver-genui, agent tiles or "a window". Covers document recipes, patching as you work, reading the user's clicks, and the rules the validator enforces.
---

# weaver-genui windows

The `weaver-genui` MCP server opens native windows on the user's desktop. Each
window shows one declarative UI document; you change it with patches, and the
user answers through buttons and approvals that you read back as events.
Windows use weaver-genui's Rune look by default (dark rounded cards, a blue
accent, Inter, each card drawn by a pen as it appears), or the pixel or
desktop look when the user chose `pixel` or `system`, and animate on their own: never try to animate by
sending many small patches.

## Rule: as simple as possible, straight to the point

The user's standing rule for every window any agent makes:

- Show only the answer. One heading that states it, then the fewest nodes that
  support it: about 3-6 nodes, never a wall of text.
- No paragraphs, no caveat blocks, no "what this means" essays. Short labels
  and numbers. A `text` node is one sentence at most.
- One table or one row of values, not both plus markdown.
- Explanations belong in the terminal reply, not the window.
- Prefer pictures to words: `chart` with `kind: "bar"` to compare items,
  `kind: "donut"` for parts of a whole, `line`/`area` for anything over time,
  `gauge` for one key reading, `diagram` for a flow or architecture, `steps`
  for a plan. Use a table only when the numbers themselves are the point.

## When to open a window

- A task with several steps or longer than a minute: open one **task window**
  at the start, patch it at each milestone, leave it in its final state at the
  end.
- A change that needs a decision: a **review window** with the diff and an
  `approval` node, then wait for the answer.
- Watching something live (a build, tests, a service): a **dashboard window**.

One window per task. Reuse it (patch or `genui_set_document`); do not open a
new window for every update. Do not open windows for one-line answers.

After opening, call `genui_list_windows` and confirm the window remains listed.
An open response alone is not proof that the viewer is visible: older servers
can return before the viewer fails. If it disappears, inspect its log in
`$XDG_RUNTIME_DIR/weaver-genui/` or `/tmp/weaver-genui-$(id -u)/`. If the log
reports missing DISPLAY and WAYLAND_DISPLAY, the MCP server lacks desktop
environment variables. The installed `mcp.sh` imports them from
`systemctl --user show-environment`; restart the MCP server to apply that fix.
If the session has no display variables, report the failure rather than
claiming a window is open. Continue with normal progress messages.

## Tools

| Tool | Use |
| --- | --- |
| `genui_open_window(title, document, window_id?, width?, height?)` | Open a window. Pick a stable `window_id` slug (`fix-login`, not `window-1`). Height fits the content when omitted. |
| `genui_patch_window(window_id, operations)` | Change it. All operations apply or none. |
| `genui_set_document(window_id, document)` | Replace everything (nodes with the same id animate from their old state). |
| `genui_get_events(window_id, wait_seconds?)` | Read clicks. `wait_seconds` (max 120) blocks until one arrives. |
| `genui_watch(window_id, sources)` | Link live values once: the window tails files itself (see Live values). |
| `genui_list_windows()` | Find windows, including ones from earlier sessions. |
| `genui_close_window(window_id)` | Close one. |
| `genui_catalog()` | Full component reference, if the summary below is not enough. |

## Document shape

`{"root": NODE, "motion"?}`; the envelope (version, revision, document_id) is
filled in. `NODE = {"id", "type", "props", "children"?, "actions"?, "emphasis"?}`.

- `emphasis`: `low` (secondary detail), `normal` (default) or `high` (what the
  user should look at now; the window highlights it).
- `motion`: `expressive` (default: lively springs that bounce into place),
  `standard` (tighter, for busy windows) or `calm` (for dashboards that
  update often). You choose
  intent, never durations; reduced-motion settings always win.

- Ids are unique, made of letters, digits and `_ - . : /`.
- At most 80 nodes, depth 6; text props are capped (log lines, table rows).
- Layout: `column` and `row` with `gap` = `none|small|medium|large`. A `row`
  splits its width evenly, so keep rows to 2 or 3 short leaves.

Leaves (req = required):

| Type | Props |
| --- | --- |
| `heading` | text(req) |
| `text` | text(req), tone = normal, muted, success, warning or danger |
| `markdown` | text(req) |
| `diff` | text(req, unified diff), title |
| `value` | label(req), value(req), unit |
| `meter` | label(req), value(req), min, max, unit |
| `progress` | label(req), value 0..1 or `indeterminate: true` (one is required), eta_s |
| `status` | label(req), state(req) = idle, running, waiting, attention, done or failed; detail |
| `kv` | rows(req) = `[{"label", "value"}]` |
| `table` | columns(req), rows(req) = `[["a", "b"], ...]` |
| `log` | lines(req), title (the window shows the last 8 lines) |
| `checklist` | items(req) = `[{"label", "done"}]`, title |
| `steps` | steps(req) = `[{"label", "state": pending, running, done, failed or skipped}]` |
| `chart` | series(req, numbers), label, unit, kind = line, area, bar or donut, labels (bar and slice names); hover shows values; event `select` |
| `gauge` | label(req), value(req), min, max, unit: a round meter |
| `diagram` | nodes(req, texts), direction = right or down, title: boxes joined by arrows; event `select` |
| `button` | label(req), style = primary, secondary or danger; event `press` |
| `toggle` | label(req), on; event `change` |
| `approval` | title(req), detail, command; events `approve`, `deny` |

## Rules the validator enforces (errors come back as tool errors)

- A `danger` button's action must have `"confirm": true`.
- An `approval` needs emit actions on both `approve` (with `"confirm": true`)
  and `deny`.
- Actions: `[{"on": "press", "action": {"kind": "emit", "event": "stop", "confirm": true}}]`.
  `on` must be one of the component's events. `confirm` makes the window ask the
  user first.
- Every required prop present with the right type; unknown props and
  component types are rejected.
- `state` values must come from the lists above (no `stopped`, `paused`).

## Live values (no polling)

For anything that changes on its own (training loss, a download, a build
counter), do not patch in a loop. Bind props to a source id and call
`genui_watch` once; the window reads the file and animates by itself:

```json
{"id": "loss", "type": "value", "props": {"label": "loss"}, "bind": {"value": "loss"}}
{"id": "curve", "type": "chart", "props": {"kind": "area", "series": []}, "bind": {"series": "loss"}}
{"id": "dl", "type": "progress", "props": {"label": "download"}, "bind": {"value": "dl"}}
```

```json
genui_watch("train", {"loss": {"file": "/abs/train.log", "regex": "loss ([0-9.]+)"},
                      "dl": {"file": "/abs/curl.log", "regex": "([0-9.]+)%", "scale": 0.01}})
```

- Each new match's first capture group is a reading. Number props get the
  latest number × `scale`; `series` gets the last `history` points (default
  64); text props (`text`, `detail`, `label`, `title`) get the capture as text.
- Lines ending in `\r` count, so progress bars that redraw one line work.
- `every_ms` 100..60000 (default 500). `null` removes a source. Absolute paths only.
- Numbers, meters, gauges and progress bars spring to each new value; charts
  crossfade to the new curve.

## Patches

```json
{"op": "set_property", "node_id": "progress", "path": "/props/value", "value": 0.6}
{"op": "set_property", "node_id": "state", "path": "/emphasis", "value": "high"}
{"op": "insert_node", "parent_id": "root", "after": "state", "node": NODE}
{"op": "remove_node", "node_id": "approve"}
{"op": "move_node", "node_id": "log", "parent_id": "root", "before": "stop"}
{"op": "replace_node", "node_id": "files", "node": NODE}
```

Setting a prop to `null` removes it. Batch everything that changed at one milestone into one patch: the window
animates the whole change together. Lists (`steps`, `lines`, `rows`) are
replaced whole with `set_property`.

## Recipes

**Task window** (open at the start):

```json
{"root": {"id": "root", "type": "column", "props": {"gap": "medium"}, "children": [
  {"id": "title", "type": "heading", "props": {"text": "Fix the flaky login test"}},
  {"id": "state", "type": "status", "props": {"label": "Claude", "state": "running", "detail": "reading tests/login.rs"}},
  {"id": "progress", "type": "progress", "props": {"label": "Plan", "value": 0.1}},
  {"id": "plan", "type": "steps", "props": {"steps": [
    {"label": "Reproduce", "state": "running"}, {"label": "Find the cause", "state": "pending"},
    {"label": "Fix and test", "state": "pending"}]}},
  {"id": "log", "type": "log", "props": {"title": "Commands", "lines": ["$ cargo test login"]}},
  {"id": "stop", "type": "button", "props": {"label": "Stop", "style": "danger"},
   "actions": [{"on": "press", "action": {"kind": "emit", "event": "stop", "confirm": true}}]}]}}
```

At each milestone patch `progress`, `plan`, `state.detail` and `log`. At the
end set `state` to `done` (or `failed` with the reason), `progress` to 1, and
remove `stop`. Between milestones, check `genui_get_events(window_id)` (no
wait) for a `stop` event and honour it.

**Asking for approval**: insert an `approval` node (or open a review window
with a `diff`), then `genui_get_events(window_id, wait_seconds=120)`. Repeat
the wait if nothing arrived; tell the user in the terminal that you are
waiting. `approve`/`deny` arrive as `{"kind": "emit", "event": ...}`. Remove
the approval node afterwards and show the outcome with a `status`.

**Dashboard**: `row` of `value`s for headline numbers, `meter` for bounded
readings, `chart` for history (send the whole series, last ~24 points),
`table` for lists. Insert a `status` with `emphasis: "high"` for an incident
and remove it when it clears.

## Clickable charts and diagrams

Hovering any chart shows the value under the pointer. Add a `select` action
and bars, points, donut slices and diagram boxes become clickable; the event
value is `{"index", "label", "value"}` (diagrams: `{"index", "label"}`):

```json
{"id": "size", "type": "chart", "props": {"kind": "bar", "series": [4.2, 2.6], "labels": ["A", "C"]},
 "actions": [{"on": "select", "action": {"kind": "emit", "event": "model"}}]}
```

Answer with a patch (show details, swap a chart's series) after reading the
event with `genui_get_events`.

## Interactive lessons (teach by letting the user play)

Decide first whether the request is about **your work** (show it with
tiles) or about **the user understanding something** (teach it). Teach when
they say explain, how does X work, what does X do, why, what happens if,
A vs B, help me learn or quiz me, or when they are puzzled by a behaviour,
and when changing an input and watching the result would make it click. A
definition or a one-line answer needs no window.

Pick the pattern from the question:

| They ask | Pattern | State | The user... |
| --- | --- | --- | --- |
| what does X do to Y? | explorer | the 1-3 inputs | drags sliders, a chart/value follows |
| what happens when...? | simulation | the system + `playing` | presses actions (send, receive), sees what blocks |
| how does this algorithm work? | step-through | data + position | presses Step or Play, sees each step explained |
| quiz me / after explaining | quiz | questions, options, answers, why, i, pick, checked, score | picks, checks, reads why |
| A vs B? | compare | `mode` | flips a choice; formulas branch on it |

Use the user's own numbers and names, start in an interesting state, and
after opening tell them what to try first. `genui_catalog` has the full
`lesson_design` and a complete example of each pattern in
`lesson_examples`; if `genui_open_window` answers with `hints`, fix them
with `genui_set_document`.

When the user wants to understand something (how a bounded channel blocks,
what a parameter does to a curve, how an algorithm steps), open a **lesson**:
a document with `"state"`. It runs in the window by itself: buttons change
state, sliders write it, formulas recompute the view, timers animate it. You
don't patch it while the user plays. Read the full guide under `lessons` in
`genui_catalog` first; the essentials:

- Lessons use the desktop components, not the tiles above: `page`, `row`,
  `column`, `card` (with `title`), `header`, `label`, `value`, `status`,
  `progress`, `chart` (`min`/`max` fix the y axis), `slider`, `stepper`,
  `toggle`, `choice`, `tabs`, `button`, `icon`, `toast`.
- `"state": {"amp": 1, "queue": []}` holds the values.
- `"bind": {"title": "='Msg ' + first(queue)"}` computes a prop from state
  (arithmetic, `c ? a : b`, `len push shift map filter range fixed`, ...).
  Bind `visible` to show or hide a node, `emphasis` (`low|normal|high`) to
  light one up.
- `"bind": {"value": "=amp"}` on a slider/stepper/toggle/choice makes it
  read and write `amp`.
- A button changes state: `"actions": [{"on": "press", "action": {"kind":
  "update", "if": "len(queue) < 1", "set": {"queue": "push(queue, n)", "n": "n + 1"},
  "else": {"note": "'full'"}}]}`. Formulas in `set` all read the old state.
- `"timers": [{"every": 100, "if": "playing", "set": {"t": "t + 1"}}]`.
- Motion is expressive (bouncy, lively) by default.

A typo in a state name or formula is a tool error that names it. Lesson
windows open 720 px wide. Keep a lesson to one idea and give the reader a
one-line `label` that reacts to what they did (`"bind": {"content": "=note"}`).
Four full examples are installed in
`~/.local/share/weaver-genui/examples/lessons/`: `wave.wui.json` (explorer),
`channel.wui.json` (simulation), `sort.wui.json` (step-through) and
`quiz.wui.json` (quiz).

## Events

`{"kind": "emit", "node_id", "event", "value", "time"}` for actions;
`{"kind": "command", "node_id", "command_id", "args", "state"}` when a lesson
button runs `invoke_registered_command` (with the lesson's state, so you can
see the user's answer);
`{"kind": "closed"}` when the user closed the window (stop patching it);
`{"kind": "error", ...}` when an interaction was rejected. Events are removed
once read.

## Setup (if the tools are missing)

Ask the user to run the installer from a clone of the weaver_ui repository:

```sh
git clone https://github.com/maxmaster55/weaver_ui && cd weaver_ui && ./install.sh
```

It installs the libraries, Rust, the fonts, builds the server into
`~/.local/share/weaver-genui/`, registers `~/.local/share/weaver-genui/mcp.sh`
(stdio) with Claude Code, Codex, opencode and Antigravity, and installs this
skill. By hand: `claude mcp add -s user weaver-genui -- ~/.local/share/weaver-genui/mcp.sh`
(Claude Code), `agy mcp add weaver-genui <path>/mcp.sh` (Antigravity),
opencode `"mcp": {"weaver-genui": {"type": "local", "command": ["<path>/mcp.sh"]}}`,
codex `[mcp_servers.weaver-genui] command = "<path>/mcp.sh"`.

Some agents prefix tool names with the server name (for example
`weaver-genui_genui_open_window`); the tools are the same. `python3 examples/demo.py` plays a scripted demo
with four windows (`~/.local/share/weaver-genui/examples/demo.py` once
installed). Windows live in `$XDG_RUNTIME_DIR/weaver-genui/`; each has
a `.log` file for errors.
