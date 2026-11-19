// weaver-genui for JavaScript: generated UI documents, atomic patches,
// live values and an animated SVG renderer, compiled from Rust to WebAssembly.
//
//   import { init, Document, Scene, mount } from "weaver-genui";
//   await init();
//   const doc = Document.fromJson(json);
//   mount(document.querySelector("#app"), doc, { onCommand: (c) => run(c) });

import initWasm, * as wasm from "../wasm/weaver_genui.js";

const text = (value) => (typeof value === "string" ? value : JSON.stringify(value));

/**
 * Load the WebAssembly module. Call once before anything else. In a browser
 * no argument is needed; in Node pass the bytes of `weaver_genui_bg.wasm`.
 */
export async function init(input) {
  if (input instanceof Uint8Array || input instanceof ArrayBuffer) {
    wasm.initSync({ module: input });
    return;
  }
  await initWasm(input === undefined ? undefined : { module_or_path: input });
}

/**
 * A JSON Schema for documents, for structured-output APIs. Pass
 * `{ catalog: "desktop" }` for the larger limits.
 */
export function catalogSchema({ catalog = "standard" } = {}) {
  return JSON.parse(wasm.catalogSchema(catalog));
}

/** A short guide to the components, to put in a model's system prompt. */
export function catalogPrompt({ catalog = "standard" } = {}) {
  return wasm.catalogPrompt(catalog);
}

/**
 * Show a document while a model is still writing it. `push(text)` each
 * chunk of the reply; it returns the largest valid document so far when
 * that changed (else `null`). Unfinished nodes wait until they are
 * complete. `finish()` parses the whole reply strictly.
 */
export class DocumentStream {
  constructor({ catalog = "standard" } = {}) {
    this.raw = new wasm.DocumentStream(catalog);
  }

  push(chunk) {
    const raw = this.raw.push(chunk);
    return raw === undefined ? null : new Document(raw);
  }

  finish() {
    return new Document(this.raw.finish());
  }
}

/** A validated UI document. */
export class Document {
  /** @internal */
  constructor(raw) {
    this.raw = raw;
  }

  /**
   * Parse a document from JSON text or a plain object.
   * `catalog: "desktop"` allows deeper trees and more nodes.
   */
  static fromJson(source, { catalog = "standard" } = {}) {
    return new Document(wasm.Document.fromJson(text(source), catalog));
  }

  /** The document as a plain object. */
  toJson() {
    return JSON.parse(this.raw.toJson());
  }

  /** Bumped by every patch and local change. */
  get revision() {
    return this.raw.revision;
  }

  /** Apply a patch (text or object). Throws and changes nothing if it is invalid. */
  apply(patch) {
    this.raw.applyPatch(text(patch));
    return this;
  }

  /**
   * The patch that turns this document into `next` (a whole document, as
   * text or an object). Nodes are matched by id, so only what changed is
   * touched, and a renderer animates the change instead of redrawing.
   */
  diff(next) {
    return JSON.parse(this.raw.diff(text(next)));
  }

  /**
   * Become `next` by applying `diff(next)`. Returns that patch, for logging
   * or for sending to other copies of the document.
   */
  update(next) {
    const patch = this.raw.diff(text(next));
    this.raw.applyPatch(patch);
    return JSON.parse(patch);
  }

  /**
   * Undo the last change made through this object (a patch, a press, a
   * key, a value). Typing into one input, or dragging one slider, undoes as
   * a single step. Returns the patch applied, or `null` if there was
   * nothing to undo.
   */
  undo() {
    const patch = this.raw.undo();
    return patch === undefined ? null : JSON.parse(patch);
  }

  /** Redo the last undone change. Returns the patch applied, or `null`. */
  redo() {
    const patch = this.raw.redo();
    return patch === undefined ? null : JSON.parse(patch);
  }

  /** Whether `undo()` would do something. */
  get canUndo() {
    return this.raw.canUndo;
  }

  /** Whether `redo()` would do something. */
  get canRedo() {
    return this.raw.canRedo;
  }

  /** Set one prop on one node. */
  set(nodeId, prop, value) {
    this.raw.setProp(nodeId, prop, JSON.stringify(value));
    return this;
  }

  /** A node as a plain object, or `undefined`. */
  node(id) {
    const json = this.raw.node(id);
    return json === undefined ? undefined : JSON.parse(json);
  }

  /**
   * Press a node by id, or whatever control is at `{ x, y }` in a
   * `{ width, height }` layout. Returns `{ type: "none" | "changed" }`,
   * `{ type: "command", command, args }` for you to run, or an agent tile's
   * `{ type: "emit", node, event, confirm, value }`.
   */
  press(target, size) {
    if (typeof target === "string") return JSON.parse(this.raw.press(target));
    return JSON.parse(this.raw.pressAt(size.width, size.height, target.x, target.y));
  }

  /** Set a slider, toggle, choice, tabs or stepper value as a user would. */
  setValue(nodeId, value) {
    this.raw.setValue(nodeId, JSON.stringify(value));
    return this;
  }

  /**
   * Handle a keyboard key for the control `focused` (an id or `null`).
   * `key` is `KeyboardEvent.key`. Returns `{ focus, handled, activation }`:
   * the new focused id, whether the document used the key (call
   * `preventDefault` then), and what pressing did (as from `press`).
   * Tab past the last control returns `focus: null, handled: false`.
   */
  key(focused, key, { shift = false } = {}) {
    return JSON.parse(this.raw.key(focused ?? undefined, key, shift));
  }

  /** The focusable node id under `{ x, y }` in a `{ width, height }` layout. */
  focusableAt(point, size) {
    return this.raw.focusableAt(size.width, size.height, point.x, point.y) ?? null;
  }

  /** Interactive node ids in the order Tab visits them. */
  focusOrder() {
    return JSON.parse(this.raw.focusOrder());
  }

  /** The document's state, a plain object (see "Interactive documents"). */
  get state() {
    return JSON.parse(this.raw.stateJson());
  }

  /** Set one state value, as one undoable step. */
  setState(name, value) {
    this.raw.setState(name, JSON.stringify(value));
    return this;
  }

  /** Evaluate a formula against the state, e.g. `doc.eval("count * 2")`. */
  eval(formula) {
    return JSON.parse(this.raw.eval(formula));
  }

  /** Formulas that fail right now, as `"node.prop: message"` strings. */
  logicErrors() {
    return JSON.parse(this.raw.logicErrors());
  }

  /** Advice on making a lesson teach well: controls bound to nothing, buttons without actions, ... */
  hints() {
    return JSON.parse(this.raw.hints());
  }

  /** Whether the document has timers that need `tick`. */
  get hasTimers() {
    return this.raw.hasTimers;
  }

  /** Run the timers for `dtMs` milliseconds. Returns whether the state changed. */
  tick(dtMs) {
    return this.raw.tick(dtMs);
  }

  /** `{ [id]: { x, y, width, height } }` for a `width × height` area. */
  layout(width, height) {
    return JSON.parse(this.raw.layout(width, height));
  }
}

/** Live values that nodes bind to with `"bind": { "value": "source.id" }`. */
export class Signals {
  constructor(values = {}) {
    this.raw = new wasm.Signals();
    this.update(values);
  }

  /** Set one source: a number, string, boolean or array of numbers. */
  set(id, value) {
    if (value === undefined || value === null) this.raw.clear(id);
    else this.raw.set(id, JSON.stringify(value));
    return this;
  }

  /** Set several sources from an object. */
  update(values) {
    for (const [id, value] of Object.entries(values)) this.set(id, value);
    return this;
  }

  /** Record bound numbers into their history (for sparklines and charts). */
  tick(doc, nowMs = Date.now()) {
    this.raw.tick(doc.raw, nowMs % 4294967296);
    return this;
  }
}

/** Draws documents to SVG strings. */
export class Renderer {
  constructor(width, height, { theme = "pixel" } = {}) {
    this.raw = new wasm.Renderer(width, height, theme);
  }

  /** The document as an SVG string, reading bound props from `signals`. */
  render(doc, signals) {
    return signals ? this.raw.renderLive(doc.raw, signals.raw) : this.raw.render(doc.raw);
  }
}

/** An animated rendering. Call `show` on changes and `advance` each frame. */
export class Scene {
  constructor(width, height, { theme = "pixel", reducedMotion = false } = {}) {
    this.raw = new wasm.Scene(width, height, theme);
    this.raw.setReducedMotion(reducedMotion);
  }

  show(doc, signals) {
    if (signals) this.raw.showLive(doc.raw, signals.raw);
    else this.raw.show(doc.raw);
    return this;
  }

  /** Draw a focus ring around node `id`, or hide it with `null`. */
  focus(id) {
    this.raw.focus(id ?? undefined);
    return this;
  }

  /** Step by `dt` seconds; `true` while something is still moving. */
  advance(dt) {
    return this.raw.advance(dt);
  }

  settle() {
    this.raw.settle();
    return this;
  }

  svg() {
    return this.raw.svg();
  }
}

/**
 * Show a document in a DOM element, animated, and make it clickable.
 *
 * Returns a handle: `handle.update(doc?)` redraws after you change the
 * document or its signals, and `handle.destroy()` stops everything.
 *
 * Options: `width`, `height` (default: the element's size), `theme`,
 * `signals`, `onCommand({ command, args })` for buttons, and
 * `onChange(doc)` after a local change such as a toggle, or an undo
 * (Ctrl/Cmd+Z) or redo (Ctrl/Cmd+Shift+Z, Ctrl+Y).
 */
export function mount(element, doc, options = {}) {
  const width = options.width ?? (element.clientWidth || 640);
  const height = options.height ?? (element.clientHeight || 400);
  const reducedMotion =
    globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
  const scene = new Scene(width, height, { theme: options.theme, reducedMotion });
  let current = doc;
  let frame = 0;
  let last = 0;

  const draw = (time) => {
    const elapsed = last ? time - last : 1000 / 60;
    const dt = Math.min(elapsed / 1000, 0.05);
    last = time;
    // Timers run on the frame clock, and keep the frames coming.
    if (current.hasTimers && current.tick(elapsed)) {
      options.onChange?.(current);
      scene.show(current, options.signals);
    }
    const moving = scene.advance(dt);
    element.innerHTML = scene.svg();
    frame = moving || current.hasTimers ? requestAnimationFrame(draw) : 0;
  };
  const update = (next = current) => {
    current = next;
    if (options.signals) options.signals.tick(current);
    scene.show(current, options.signals);
    if (!frame) {
      last = 0;
      frame = requestAnimationFrame(draw);
    }
  };
  const point = (event) => {
    const svg = element.querySelector(":scope > svg");
    if (!svg) return null;
    const box = svg.getBoundingClientRect();
    return {
      x: ((event.clientX - box.left) / box.width) * width,
      y: ((event.clientY - box.top) / box.height) * height,
    };
  };
  // Dragging a slider keeps pressing along its track.
  let dragY = null;
  const onPointerDown = (event) => {
    const at = point(event);
    const hit = at && current.focusableAt(at, { width, height });
    dragY = hit && current.node(hit)?.type === "slider" ? at.y : null;
  };
  const onPointerMove = (event) => {
    if (dragY === null || !(event.buttons & 1)) return;
    const at = point(event);
    if (at) handle(current.press({ x: at.x, y: dragY }, { width, height }));
  };
  const onPointerUp = () => {
    dragY = null;
  };
  const onClick = (event) => {
    const at = point(event);
    if (!at) return;
    const { x, y } = at;
    // A click into a text input focuses it for typing; elsewhere pointer
    // users don't need a focus ring.
    const hit = current.focusableAt({ x, y }, { width, height });
    setFocus(hit && current.node(hit)?.type === "input" ? hit : null);
    handle(current.press({ x, y }, { width, height }));
  };
  const handle = (result) => {
    if (result.type === "command") options.onCommand?.(result);
    if (result.type === "emit") options.onEmit?.(result);
    if (result.type === "changed") {
      options.onChange?.(current);
      update();
    }
  };
  let focused = null;
  const setFocus = (id) => {
    if (id === focused) return;
    focused = id;
    scene.focus(id);
    update();
  };
  const onKey = (event) => {
    // Ctrl/Cmd+Z undoes, Ctrl/Cmd+Shift+Z or Ctrl+Y redoes.
    if ((event.ctrlKey || event.metaKey) && !event.altKey) {
      const key = event.key.toLowerCase();
      const redo = key === "y" || (key === "z" && event.shiftKey);
      if (key !== "z" && key !== "y") return;
      const patch = redo ? current.redo() : current.undo();
      if (!patch) return;
      event.preventDefault();
      options.onChange?.(current);
      update();
      return;
    }
    if (event.altKey) return;
    const reply = current.key(focused, event.key, { shift: event.shiftKey });
    setFocus(reply.focus);
    if (!reply.handled) return;
    event.preventDefault();
    handle(reply.activation);
  };
  const onFocusIn = () => {
    // Arriving by keyboard: start at the first control.
    if (focused !== null || !element.matches(":focus-visible")) return;
    const [first] = current.focusOrder();
    if (first) setFocus(first);
  };
  const onFocusOut = () => setFocus(null);


  if (!element.hasAttribute("tabindex")) element.tabIndex = 0;
  element.addEventListener("click", onClick);
  element.addEventListener("pointerdown", onPointerDown);
  element.addEventListener("pointermove", onPointerMove);
  element.addEventListener("pointerup", onPointerUp);
  element.addEventListener("keydown", onKey);
  element.addEventListener("focus", onFocusIn);
  element.addEventListener("blur", onFocusOut);
  update();
  return {
    update,
    destroy() {
      cancelAnimationFrame(frame);
      element.removeEventListener("click", onClick);
      element.removeEventListener("pointerdown", onPointerDown);
      element.removeEventListener("pointermove", onPointerMove);
      element.removeEventListener("pointerup", onPointerUp);
      element.removeEventListener("keydown", onKey);
      element.removeEventListener("focus", onFocusIn);
      element.removeEventListener("blur", onFocusOut);
    },
  };
}
