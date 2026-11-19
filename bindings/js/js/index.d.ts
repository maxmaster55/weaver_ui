export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

export interface Rect { x: number; y: number; width: number; height: number }

export type Activation =
  | { type: "none" }
  | { type: "changed" }
  | { type: "command"; command: string; args: Json }
  | { type: "emit"; node: string; event: string; confirm: boolean; value: Json };

export type Theme = "rune" | "pixel" | "dark" | "light";

/** A revisioned, atomic list of operations against one document. */
export interface Patch {
  document_id: string;
  base_revision: number;
  transaction_id: string;
  operations: Array<{ op: string; [key: string]: Json }>;
}

/** Load the WebAssembly module. In Node, pass the bytes of `weaver_genui_bg.wasm`. */
export function init(input?: Uint8Array | ArrayBuffer | URL | string): Promise<void>;

export interface CatalogOptions { catalog?: "standard" | "desktop" }
/** A JSON Schema (draft 2020-12) for documents, for structured-output APIs. */
export function catalogSchema(options?: CatalogOptions): { [key: string]: Json };
/** A short guide to the components, to put in a model's system prompt. */
export function catalogPrompt(options?: CatalogOptions): string;

export interface KeyReply {
  /** The focused id after the key, or null when focus left the document. */
  focus: string | null;
  /** Whether the document used the key (call preventDefault then). */
  handled: boolean;
  activation: Activation;
}

export class Document {
  /** Parse a document from JSON text or a plain object. */
  static fromJson(source: string | object, options?: { catalog?: "standard" | "desktop" }): Document;
  toJson(): any;
  readonly revision: number;
  /** Apply a patch atomically. Throws and changes nothing if it is invalid. */
  apply(patch: string | object): this;
  /** The patch that turns this document into `next` (matched by node id). */
  diff(next: string | object): Patch;
  /** Apply `diff(next)` and return that patch. */
  update(next: string | object): Patch;
  /** Undo the last change; typing into one control undoes as one step. */
  undo(): Patch | null;
  /** Redo the last undone change. */
  redo(): Patch | null;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  set(nodeId: string, prop: string, value: Json): this;
  node(id: string): any | undefined;
  press(nodeId: string): Activation;
  press(point: { x: number; y: number }, size: { width: number; height: number }): Activation;
  /** Handle `KeyboardEvent.key` for the focused control (an id or null). */
  key(focused: string | null, key: string, options?: { shift?: boolean }): KeyReply;
  /** The focusable node id under a point, or null. */
  focusableAt(point: { x: number; y: number }, size: { width: number; height: number }): string | null;
  /** Interactive node ids in Tab order. */
  focusOrder(): string[];
  setValue(nodeId: string, value: Json): this;
  layout(width: number, height: number): Record<string, Rect>;
  /** The document's state: named values that formulas read and rules change. */
  readonly state: Record<string, any>;
  /** Set one state value, as one undoable step. */
  setState(name: string, value: any): this;
  /** Evaluate a formula against the state, e.g. `doc.eval("count * 2")`. */
  eval(formula: string): any;
  /** Formulas that fail right now, as `"node.prop: message"` strings. */
  logicErrors(): string[];
  /** Advice on making a lesson teach well: controls bound to nothing, buttons without actions, ... */
  hints(): string[];
  /** Whether the document has timers that need `tick`. */
  readonly hasTimers: boolean;
  /** Run the timers for `dtMs` milliseconds. Returns whether the state changed. */
  tick(dtMs: number): boolean;
}

export class Signals {
  constructor(values?: Record<string, number | string | boolean | number[]>);
  set(id: string, value: number | string | boolean | number[] | null | undefined): this;
  update(values: Record<string, number | string | boolean | number[]>): this;
  tick(doc: Document, nowMs?: number): this;
}

export class Renderer {
  constructor(width: number, height: number, options?: { theme?: Theme });
  render(doc: Document, signals?: Signals): string;
}

export class Scene {
  constructor(width: number, height: number, options?: { theme?: Theme; reducedMotion?: boolean });
  show(doc: Document, signals?: Signals): this;
  advance(dt: number): boolean;
  settle(): this;
  /** Draw a focus ring around node `id`, or hide it with null. */
  focus(id: string | null): this;
  svg(): string;
}

export interface MountOptions {
  width?: number;
  height?: number;
  theme?: Theme;
  signals?: Signals;
  onCommand?: (command: { command: string; args: Json }) => void;
  /** An agent tile's event (`type: "emit"`); ask the user first when `confirm` is true. */
  onEmit?: (event: { node: string; event: string; confirm: boolean; value: Json }) => void;
  onChange?: (doc: Document) => void;
}

export interface Mounted {
  update(doc?: Document): void;
  destroy(): void;
}

/** Show a document in an element, animated and clickable. */
/** Show a document while a model is still writing it. */
export class DocumentStream {
  constructor(options?: CatalogOptions);
  /** Add a chunk of the reply; the document so far when it changed, else null. */
  push(chunk: string): Document | null;
  /** The whole reply, strictly parsed and validated. Throws if it stopped early. */
  finish(): Document;
}

export function mount(element: HTMLElement, doc: Document, options?: MountOptions): Mounted;
