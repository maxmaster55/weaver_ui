# Weaver UI core

`weaver-genui` is a small, backend-independent Rust library for bounded GenUI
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

<p align="center">
  <img src="assets/desktop-construction.gif" width="640" alt="Desktop operations dashboard assembling from parsed WUI nodes with spring motion sampled from Weave">
</p>
<p align="center"><em>Construction: the preview adapter parses the WUI document below, then reveals each semantic node using sampled <code>weaver_motion::Animated</code> spring values.</em></p>

<p align="center">
  <img src="assets/desktop-patch.gif" width="640" alt="Desktop operations dashboard responding to an applied WUI patch with spring motion sampled from Weave">
</p>
<p align="center"><em>Patch: the adapter parses and atomically applies the revision-1 patch before rendering the changed title, metrics, service detail, and their Weaver-driven transition.</em></p>

These are reproducible desktop previews, not captures from a shipped desktop runtime. The renderer is a small SVG preview adapter over real `weaver-genui` parsing, validation, and patch application; its dashboard chrome and traffic chart are illustrative renderer elements. Motion is driven by `weaver_motion::Animated` samples from the adjacent `weaver-motion` checkout. The library itself remains renderer-independent.

## Parse, validate, and patch

```rust
use weaver_genui::{document_json, parse_document, parse_patch};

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
# Ok::<(), weaver_genui::WuiError>(())
```

A patch is applied to a clone and committed only after the resulting document
validates. Stale revisions, unknown components, duplicate ids, excess depth,
and invalid local values leave the original document unchanged.

## Add typed reactive sources

Source readers are supplied by the embedding application. This keeps device,
network, and application state out of the UI schema:

```rust
use weaver_genui::{DataQuality, ReactiveState, SignalType, SignalValue};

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

## Regenerate the desktop previews

The GIF generator uses this crate's parser and patch API plus `weaver_motion` from the sibling `weaver-motion` checkout. From this repository root, with Rust and ImageMagick (`convert`) available:

```sh
cargo run --manifest-path tools/preview/Cargo.toml
```

It writes `assets/desktop-construction.gif` and `assets/desktop-patch.gif`. The Rust renderer reads the example WUI files, validates the initial tree, applies the real revisioned patch, and renders SVG frames from those trees. Each frame samples spring values from Weaver; ImageMagick only rasterizes and encodes the sampled frames. The standalone library and its `cargo test` do not require either the sibling checkout or ImageMagick.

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
