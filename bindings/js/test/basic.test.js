import { test, before } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { init, Document, Signals, Renderer, Scene, catalogSchema, catalogPrompt } from "../pkg/js/index.js";

before(async () => {
  await init(readFileSync(new URL("../pkg/wasm/weaver_genui_bg.wasm", import.meta.url)));
});

const source = {
  version: "1.0",
  document_id: "d",
  revision: 1,
  root: {
    id: "page", type: "page",
    children: [
      { id: "title", type: "header", props: { title: "Server" } },
      { id: "cpu", type: "value", props: { label: "CPU" }, bind: { value: "host.cpu" } },
      { id: "wifi", type: "toggle", props: { value: false } },
      { id: "restart", type: "button", props: { label: "Restart" },
        actions: [{ on: "press", action: { kind: "invoke_registered_command", command_id: "restart" } }] },
    ],
  },
};

test("documents parse, patch and round-trip", () => {
  const doc = Document.fromJson(source);
  doc.apply({
    document_id: "d", base_revision: 1, transaction_id: "t",
    operations: [{ op: "set_property", node_id: "title", path: "/props/title", value: "Edge" }],
  });
  assert.equal(doc.node("title").props.title, "Edge");
  assert.equal(doc.revision, 2);
  assert.equal(doc.toJson().root.children.length, 4);
});

test("bad patches throw and change nothing", () => {
  const doc = Document.fromJson(source);
  assert.throws(() => doc.set("missing", "title", "x"));
  assert.equal(doc.revision, 1);
});

test("presses return commands and flip toggles", () => {
  const doc = Document.fromJson(source);
  assert.deepEqual(doc.press("restart"), { type: "command", command: "restart", args: null });
  const layout = doc.layout(400, 300);
  const r = layout.wifi;
  assert.equal(doc.press({ x: r.x + 2, y: r.y + 2 }, { width: 400, height: 300 }).type, "changed");
  assert.equal(doc.node("wifi").props.value, true);
});

test("renders with live values and animates", () => {
  const doc = Document.fromJson(source);
  const signals = new Signals({ "host.cpu": 42 });
  const svg = new Renderer(400, 300, { theme: "light" }).render(doc, signals);
  assert.match(svg, /^<svg/);
  assert.match(svg, />42</);
  const scene = new Scene(400, 300).show(doc, signals);
  let frames = 0;
  while (scene.advance(1 / 60) && frames < 600) frames++;
  assert.ok(frames > 5 && frames < 600);
  assert.match(scene.svg(), /Restart/);
});

test("the catalog is described for models", () => {
  const schema = catalogSchema({ catalog: "desktop" });
  assert.equal(schema.title, "weaver-genui document");
  const types = schema.$defs.node.oneOf.map((n) => n.properties.type.const);
  assert.ok(types.includes("chart") && !types.some((t) => t.startsWith("watch_")));
  assert.match(catalogPrompt(), /- header \(leaf\): title\*/);
});

test("keys move focus, press and step values", () => {
  const doc = Document.fromJson(source);
  assert.deepEqual(doc.focusOrder(), ["wifi", "restart"]);
  let reply = doc.key(null, "Tab");
  assert.equal(reply.focus, "wifi");
  reply = doc.key("wifi", " ");
  assert.equal(reply.activation.type, "changed");
  assert.equal(doc.node("wifi").props.value, true);
  reply = doc.key("wifi", "Tab");
  assert.equal(reply.focus, "restart");
  reply = doc.key("restart", "Enter");
  assert.deepEqual(reply.activation, { type: "command", command: "restart", args: null });
  // Tab past the last control hands focus back to the page.
  assert.deepEqual(doc.key("restart", "Tab"), { focus: null, handled: false, activation: { type: "none" } });
  assert.equal(doc.key("wifi", "a").handled, false);
});

test("the scene draws a focus ring", () => {
  const doc = Document.fromJson(source);
  const scene = new Scene(400, 300, { reducedMotion: true }).show(doc).focus("restart");
  assert.match(scene.svg(), /class="focus-ring"/);
  scene.focus(null);
  assert.doesNotMatch(scene.svg(), /class="focus-ring"/);
});

test("pressing a table header sorts it", () => {
  const doc = Document.fromJson({
    version: "1.0", document_id: "t", revision: 1,
    root: { id: "svc", type: "table", props: { columns: ["Service", "ms"], rows: [["api", 112], ["cdn", 9]] } },
  });
  const box = doc.layout(400, 200).svc;
  const reply = doc.press({ x: box.x + box.width * 0.75, y: box.y + 8 }, { width: 400, height: 200 });
  assert.equal(reply.type, "changed");
  assert.equal(doc.node("svc").props.sort_by, "ms");
});

test("typing into an input and submitting it", () => {
  const doc = Document.fromJson({
    version: "1.0", document_id: "f", revision: 1,
    root: { id: "q", type: "input", props: { label: "Search" },
      actions: [{ on: "press", action: { kind: "invoke_registered_command", command_id: "search" } }] },
  });
  for (const key of ["a", "p", "i", "x", "Backspace"]) assert.equal(doc.key("q", key).handled, true);
  assert.equal(doc.node("q").props.value, "api");
  const reply = doc.key("q", "Enter");
  assert.deepEqual(reply.activation, { type: "command", command: "search", args: { value: "api" } });
  const box = doc.layout(300, 100).q;
  assert.equal(doc.focusableAt({ x: box.x + 5, y: box.y + 30 }, { width: 300, height: 100 }), "q");
});

test("diff and update turn a whole new document into a small patch", () => {
  const doc = Document.fromJson(source);
  const next = structuredClone(source);
  next.root.children[0].props.title = "Server (eu-1)";
  next.root.children.splice(2, 1); // drop the toggle
  const patch = doc.diff(next);
  assert.deepEqual(patch.operations.map((o) => o.op), ["remove_node", "set_property"]);
  const applied = doc.update(next);
  assert.deepEqual(applied, patch);
  assert.deepEqual(doc.toJson().root, Document.fromJson(next).toJson().root);
  assert.equal(doc.revision, 2);
});

test("undo and redo step through changes, typing as one step", () => {
  const doc = Document.fromJson(source);
  assert.equal(doc.canUndo, false);
  doc.press("wifi");
  assert.equal(doc.node("wifi").props.value, true);
  doc.set("title", "title", "Renamed");
  assert.ok(doc.undo());
  assert.equal(doc.node("title").props.title, "Server");
  doc.undo();
  assert.equal(doc.node("wifi").props.value, false);
  assert.equal(doc.undo(), null);
  doc.redo();
  doc.redo();
  assert.equal(doc.node("title").props.title, "Renamed");
  assert.equal(doc.canRedo, false);

  const form = Document.fromJson({ version: "1.0", document_id: "f", revision: 1,
    root: { id: "name", type: "input", props: { label: "Name" } } });
  for (const key of "hey") form.key("name", key);
  assert.equal(form.node("name").props.value, "hey");
  form.undo();
  assert.equal(form.node("name").props.value ?? "", "");
});

test("a streamed reply shows nodes as they complete", async () => {
  const { DocumentStream } = await import("../pkg/js/index.js");
  const text = JSON.stringify(source);
  const stream = new DocumentStream();
  const counts = [];
  for (let i = 0; i < text.length; i += 9) {
    const doc = stream.push(text.slice(i, i + 9));
    if (doc) counts.push(Object.keys(doc.layout(400, 300)).length);
  }
  assert.ok(counts.length > 3);
  assert.equal(counts[0], 1);
  assert.equal(counts.at(-1), 5);
  assert.equal(stream.finish().node("restart").props.label, "Restart");
});

test("dialogs open from a button, trap focus and close on Escape", () => {
  const doc = Document.fromJson({ version: "1.0", document_id: "d", revision: 1,
    root: { id: "page", type: "page", children: [
      { id: "about", type: "button", props: { label: "About" },
        actions: [{ on: "press", action: { kind: "open_dialog", target: "info" } }] },
      { id: "info", type: "dialog", props: { title: "About" }, children: [
        { id: "ok", type: "button", props: { label: "OK" },
          actions: [{ on: "press", action: { kind: "close_dialog" } }] } ] } ] } });
  assert.deepEqual(doc.focusOrder(), ["about"]);
  doc.press("about");
  assert.deepEqual(doc.focusOrder(), ["ok"]);
  const reply = doc.key("ok", "Escape");
  assert.equal(reply.activation.type, "changed");
  assert.equal(doc.node("info").props.open, false);
});

test("interactive documents keep state, run rules and timers", () => {
  const doc = Document.fromJson({
    version: "1.0", document_id: "lesson", revision: 1,
    state: { count: 0, running: false },
    timers: [{ every: 100, if: "running", set: { count: "count + 1" } }],
    root: { id: "page", type: "page", children: [
      { id: "shown", type: "value", props: { label: "Count" }, bind: { value: "=count" } },
      { id: "add", type: "button", props: { label: "Add" },
        actions: [{ on: "press", action: { kind: "update", set: { count: "count + 1" } } }] },
      { id: "run", type: "toggle", props: { label: "Run" }, bind: { on: "=running" } },
      { id: "big", type: "toast", props: { message: "Big!" }, bind: { visible: "=count > 2" } },
    ] },
  });
  assert.deepEqual(doc.press("add"), { type: "changed" });
  assert.equal(doc.state.count, 1);
  assert.equal(doc.eval("count * 10"), 10);
  doc.press("run");
  assert.equal(doc.state.running, true);
  assert.ok(doc.hasTimers);
  assert.ok(doc.tick(250));
  assert.equal(doc.state.count, 3);
  assert.ok(new Renderer(400, 300).render(doc).includes("Big!"));
  doc.undo(); // back to before "run" was pressed
  assert.equal(doc.state.running, false);
  assert.deepEqual(doc.logicErrors(), []);
  assert.ok(doc.hints()[0].startsWith("nothing explains what just happened"));
});
