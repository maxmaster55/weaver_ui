# Weaver UI core

`weaver-ui` is a small, backend-independent Rust library for bounded GenUI
documents. It parses and validates WUI v1 trees, applies revisioned patches
atomically, checks registered component types, and maintains typed reactive
sources with bounded chart history. It has no third-party dependencies and
does not render pixels or execute action descriptions.

<p align="center">
  <img src="assets/instrument-home.png" width="260" alt="WUI server monitor rendered in Loom's Instrument appearance">
  <img src="assets/dot-matrix-home.png" width="260" alt="The same WUI server monitor rendered in Loom's Dot Matrix appearance">
</p>

<p align="center"><em>One document, two Loom renderer appearances. These are captures from Loom's native host adapter; this crate supplies the validated document and reactive data model, not the watch renderer.</em></p>

<p align="center">
  <img src="assets/instrument-patched.png" width="260" alt="Patched WUI server monitor showing a proposed restart action">
</p>

<p align="center"><em>The local example patch updates the heading and adds a proposed action. Its command is intentionally unconnected in the preview.</em></p>

<p align="center"><img src="assets/patch-example.gif" width="300" alt="Before and after a WUI patch in Loom"></p>
<p align="center"><em>Before and after the patch, shown as alternating captured frames. This comparison does not depict runtime animation.</em></p>

## Parse, validate, and patch

```rust
use weaver_ui::{document_json, parse_document, parse_patch};

let source = include_str!("examples/status.wui.json");
let mut document = parse_document(source)?;
document.validate()?;

let patch = parse_patch(r#"{
  "document_id":"status-card",
  "base_revision":1,
  "transaction_id":"rename",
  "operations":[{
    "op":"set_property",
    "node_id":"heading",
    "path":"/props/title",
    "value":"DEVICE STATUS"
  }]
}"#)?;
document.apply_patch(&patch)?;
let saved_snapshot = document_json(&document);
# Ok::<(), weaver_ui::WuiError>(())
```

A patch is applied to a clone and committed only after the resulting document
validates. Stale revisions, unknown components, duplicate ids, excess depth,
and invalid local values leave the original document unchanged.

## Add typed reactive sources

Source readers are supplied by the embedding application. This keeps device,
network, and application state out of the UI schema:

```rust
use weaver_ui::{DataQuality, ReactiveState, SignalType, SignalValue};

#[derive(Default)]
struct HostState { load_percent: f64 }

let mut reactive = ReactiveState::<HostState>::default();
reactive.register("host.load", SignalType::Number, |host| {
    SignalValue::live(host.load_percent)
});
let host = HostState { load_percent: 37.0 };
let reading = reactive.registry.resolve("host.load", &host);
assert_eq!(reading.quality, DataQuality::Live);
```

Call `sample_document(&document, &host, now_ms)` as part of the embedding
runtime's update cadence. It rebuilds subscriptions from the document and
samples numeric signals no more often than once per second, retaining at most
60 values per source. Unavailable sources resolve to `Offline`; adapters choose
how each quality is presented.

## Build and test

```sh
cargo test
```

The crate is standalone and has no dependency on the neighboring Weave Engine
checkout. Loom vendors the same crate source under `runtime/vendor/weaver-ui`
so the OS workspace builds without a sibling checkout; keep that vendored copy
in sync when updating the standalone component.

The included component catalog is the WUI v1 circular-display profile
(`column`, `row`, `watch_*`). A renderer maps those stable semantic types to its
own visuals and input model. Registered command actions are data descriptors;
the host must map them to a fixed local handler and apply its own permissions.
