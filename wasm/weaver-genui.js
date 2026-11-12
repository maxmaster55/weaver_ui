// weaver-genui.js: plain ES module glue for weaver_genui_wasm.wasm.
//
//   import { WuiMotion } from "./weaver-genui.js";
//   const motion = await WuiMotion.load("./weaver_genui_wasm.wasm");
//   motion.update(doc);                       // object or JSON text
//   motion.layout("progress", { x, y, width, height });
//   const frame = motion.tick(performance.now() / 1000);
//
// All times are seconds. Errors from Rust are thrown as WuiError (an Error
// whose message is the Rust message and whose `code` names the failure).
// No dependencies; the wasm module imports nothing.

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");

/** Scheme codes for `scheme` options and `setScheme`. */
export const Scheme = Object.freeze({ standard: 0, expressive: 1, calm: 2 });
/** Policy codes for `setPolicy`. */
export const Policy = Object.freeze({ full: 0, reduced: 1, off: 2 });
/** Interaction kind codes for `interact`. */
export const Interaction = Object.freeze({
  press: 0,
  toggle: 1,
  select: 2,
  set_value: 3,
  approve: 4,
  deny: 5,
});

const ERROR_CODES = {
  "-1": "handle",
  "-2": "argument",
  "-3": "rejected",
  "-4": "unknown_node",
  "-5": "no_document",
  "-6": "internal",
};

/** An error reported by the Rust side. `code` is one of the names above. */
export class WuiError extends Error {
  constructor(message, code) {
    super(message);
    this.name = "WuiError";
    this.code = code;
  }
}

const now = () => performance.now() / 1000;

/** JSON text for a value; a WuiError if it has none (undefined, a function, a cycle). */
function toJson(value, what) {
  let text;
  try {
    text = JSON.stringify(value);
  } catch (e) {
    throw new WuiError(`${what} cannot be encoded as JSON: ${e.message}`, "argument");
  }
  if (typeof text !== "string") throw new WuiError(`${what} has no JSON form (got ${typeof value})`, "argument");
  return text;
}

function code(table, name, what) {
  if (typeof name === "number") return name;
  const value = table[name];
  if (value === undefined) throw new WuiError(`unknown ${what} ${JSON.stringify(name)}`, "argument");
  return value;
}

/** One instantiated wasm module; several WuiMotion handles may share it. */
class WuiModule {
  constructor(exports) {
    this.x = exports;
  }

  static async instantiate(source) {
    let bytes = source;
    if (typeof source === "string" || source instanceof URL) {
      const response = await fetch(source);
      if (!response.ok) throw new Error(`fetching ${source}: HTTP ${response.status}`);
      bytes = await response.arrayBuffer();
    } else if (source instanceof Response) {
      bytes = await source.arrayBuffer();
    }
    const result = await WebAssembly.instantiate(bytes, {});
    const instance = result instanceof WebAssembly.Instance ? result : result.instance;
    return new WuiModule(instance.exports);
  }

  bytes(ptr, len) {
    return new Uint8Array(this.x.memory.buffer, ptr >>> 0, len >>> 0);
  }

  error(status) {
    const message = decoder.decode(this.bytes(this.x.wui_last_error_ptr(), this.x.wui_last_error_len()));
    return new WuiError(message || `wui error ${status}`, ERROR_CODES[status] ?? "internal");
  }

  /** Throws on a negative status; returns it otherwise. */
  check(status) {
    if (status < 0) throw this.error(status);
    return status;
  }

  /** The output buffer as text (copied out). */
  out(len) {
    return decoder.decode(this.bytes(this.x.wui_out_ptr(), len));
  }

  /** Copies `text` into module memory for the duration of `call(ptr, len)`. */
  withText(text, call) {
    if (typeof text !== "string") throw new WuiError(`expected a string, got ${typeof text}`, "argument");
    const encoded = encoder.encode(text);
    if (encoded.length === 0) return call(0, 0);
    const ptr = this.x.wui_alloc(encoded.length);
    if (!ptr) throw new WuiError(`cannot allocate ${encoded.length} bytes`, "argument");
    try {
      this.bytes(ptr, encoded.length).set(encoded); // fresh view: memory may have grown
      return call(ptr, encoded.length);
    } finally {
      this.x.wui_free(ptr, encoded.length);
    }
  }
}

const modules = new Map();

/** A motion instance: one held WUI document plus its TileMotion. */
export class WuiMotion {
  /**
   * Loads the wasm module (cached per URL) and creates an instance.
   * `source`: URL string / URL, Response, ArrayBuffer, typed array or
   * WebAssembly.Module. `options.scheme`: "standard" | "expressive" | "calm".
   */
  static async load(source, options = {}) {
    let module;
    if (typeof source === "string" || source instanceof URL) {
      const key = String(source);
      if (!modules.has(key)) {
        const pending = WuiModule.instantiate(source);
        modules.set(key, pending);
        pending.catch(() => modules.delete(key));
      }
      module = await modules.get(key);
    } else {
      module = await WuiModule.instantiate(source);
    }
    return new WuiMotion(module, options);
  }

  constructor(module, options = {}) {
    this.module = module;
    const handle = module.x.wui_motion_new(code(Scheme, options.scheme ?? "standard", "scheme"));
    if (!handle) throw module.error(-2);
    this.handle = handle;
  }

  /** Another instance in the same wasm module. */
  sibling(options = {}) {
    return new WuiMotion(this.module, options);
  }

  /** Frees the instance; it cannot be used afterwards. */
  free() {
    if (this.handle) this.module.x.wui_motion_free(this.handle);
    this.handle = 0;
  }

  #json(len) {
    return JSON.parse(this.module.out(len));
  }

  #id(id, call) {
    if (typeof id !== "string") throw new WuiError(`a node id must be a string, got ${typeof id}`, "argument");
    return this.module.withText(id, call);
  }

  /** Loads a whole document (object or JSON text). Returns the update report. */
  update(doc, time = now()) {
    const text = typeof doc === "string" ? doc : toJson(doc, "the document");
    const m = this.module;
    return this.#json(m.check(m.withText(text, (p, l) => m.x.wui_motion_update(this.handle, p, l, time))));
  }

  /** Applies a patch transaction (object or JSON text). Returns the update report. */
  patch(patch, time = now()) {
    const text = typeof patch === "string" ? patch : toJson(patch, "the patch");
    const m = this.module;
    return this.#json(m.check(m.withText(text, (p, l) => m.x.wui_motion_patch(this.handle, p, l, time))));
  }

  /**
   * Reports a node's layout box `{x, y, width, height}` (or `w`/`h`).
   * Returns false for an id the motion state does not know.
   */
  layout(id, rect) {
    if (rect === null || typeof rect !== "object") {
      throw new WuiError("a layout rect must be an object {x, y, width, height}", "argument");
    }
    const box = [rect.x, rect.y, rect.width ?? rect.w, rect.height ?? rect.h];
    if (!box.every((v) => typeof v === "number")) {
      throw new WuiError("a layout rect needs numeric x, y, width and height", "argument");
    }
    const m = this.module;
    const status = this.#id(id, (p, l) => m.x.wui_motion_layout(this.handle, p, l, ...box));
    return this.#flag(status);
  }

  /** Presses or releases a node. Returns false for an unknown id. */
  press(id, pressed) {
    const m = this.module;
    return this.#flag(this.#id(id, (p, l) => m.x.wui_motion_press(this.handle, p, l, pressed ? 1 : 0)));
  }

  /** Selects or deselects a node. Returns false for an unknown id. */
  select(id, selected) {
    const m = this.module;
    return this.#flag(this.#id(id, (p, l) => m.x.wui_motion_select(this.handle, p, l, selected ? 1 : 0)));
  }

  #flag(status) {
    if (status === -4) return false;
    this.module.check(status);
    return true;
  }

  /** Advances to `time` (seconds) and returns the frame object. */
  tick(time = now()) {
    return this.#json(this.module.check(this.module.x.wui_motion_tick(this.handle, time)));
  }

  /**
   * Applies an interaction: kind "press" | "toggle" | "select" | "set_value"
   * | "approve" | "deny" (or its code); `value` is the JSON value it needs.
   * Returns null when nothing happened, else the activation:
   * `{kind:"emit", node_id, event, confirm, value}` (send it to the agent,
   * asking the user first when `confirm`), `{kind:"changed", revision}` or
   * `{kind:"command", command_id, args}`.
   */
  interact(id, kind, value, time = now()) {
    const m = this.module;
    const valueText = value === undefined ? "" : toJson(value, "the interaction value");
    const kindCode = code(Interaction, kind, "interaction");
    const len = m.check(
      this.#id(id, (ip, il) =>
        m.withText(valueText, (vp, vl) => m.x.wui_interact(this.handle, ip, il, kindCode, vp, vl, time)),
      ),
    );
    const activation = this.#json(len);
    return activation.kind === "none" ? null : activation;
  }

  /** The held document (after patches and interactions). */
  document() {
    return this.#json(this.module.check(this.module.x.wui_motion_document(this.handle)));
  }

  /**
   * The last known version of a node, without children (exiting nodes are
   * drawn from this). With `previous`, the version before its last instant
   * change (for the `swap` cross-fade), or null.
   */
  node(id, { previous = false } = {}) {
    const m = this.module;
    return this.#json(m.check(this.#id(id, (p, l) => m.x.wui_motion_node(this.handle, p, l, previous ? 1 : 0))));
  }

  /** "full" | "reduced" | "off". */
  setPolicy(policy) {
    this.module.check(this.module.x.wui_motion_set_policy(this.handle, code(Policy, policy, "policy")));
  }

  /** Pause live-data motion: waves stop, value changes snap. */
  setPaused(paused) {
    this.module.check(this.module.x.wui_motion_set_paused(this.handle, paused ? 1 : 0));
  }

  /** "standard" | "expressive" | "calm"; see followDocument. */
  setScheme(scheme) {
    this.module.check(this.module.x.wui_motion_set_scheme(this.handle, code(Scheme, scheme, "scheme")));
  }

  /** Whether updates adopt the document's `motion` intent (default true). */
  followDocument(follow) {
    this.module.check(this.module.x.wui_motion_follow_document(this.handle, follow ? 1 : 0));
  }

  /** Corner radii in px: `{rest, pressed, selected}`. */
  setCorners({ rest = 16, pressed = 8, selected = 28 } = {}) {
    this.module.check(this.module.x.wui_motion_set_corners(this.handle, rest, pressed, selected));
  }
}
