//! Optional animation layer (feature `motion`).
//!
//! [`TileMotion`] turns successive [`Document`]s plus the layout a renderer
//! reports into per-node presentation values. Renderers draw exactly what a
//! [`MotionFrame`] says and never run springs of their own:
//!
//! ```
//! use weaver_genui::motion::{Rect, TileMotion};
//! use weaver_genui::parse_document;
//!
//! let doc = parse_document(r#"{"version":"1.0","document_id":"d","revision":1,
//!   "root":{"id":"page","type":"watch_page","props":{},"children":[
//!     {"id":"a","type":"watch_text","props":{"content":"hi"}}]}}"#)?;
//! let mut motion = TileMotion::default(); // the standard scheme
//! motion.update(&doc, 0.0);
//! motion.layout("a", Rect::new(0.0, 0.0, 200.0, 80.0));
//! let mut t = 0.0;
//! while motion.needs_frame() {
//!     t += 1.0 / 60.0;
//!     let frame = motion.tick(t);
//!     let a = frame.get("a").unwrap();
//!     // draw `a` at a.bounds + a.translate, scaled by a.scale, with a.opacity
//!     # let _ = a;
//! }
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! # Motion rules
//!
//! The rules follow the motion research report
//! (`agent_gui/reports/UI motion design principles.md`): every motion onset
//! spends the viewer's attention, so routine data stays quiet and spatial
//! motion is kept for structure changes and states worth an interruption.
//! Every spring comes from a [`MotionScheme`] role, so swapping the scheme
//! changes the feel of everything at once.
//!
//! * **Scheme.** [`TileMotion::default`] uses [`MotionScheme::standard`],
//!   the scheme for always-visible surfaces. A document opts in to the
//!   expressive scheme with its `motion` intent (see
//!   [`TileMotion::set_follow_document_motion`]); nothing else picks it.
//! * **Entrance stagger.** Tiles (direct children of the root) enter rising
//!   [`ENTRANCE_RISE`] px and scaling [`ENTRANCE_SCALE`] → 1 with
//!   `spatial_default` (damping at least [`SCALE_MIN_DAMPING`], since scale
//!   overshoot shows on every edge); opacity uses `effects_default`. When two
//!   or more tiles are new in one [`TileMotion::update`] (first load, or a
//!   bulk add), the k-th new tile waits `min(k, STAGGER_MAX - 1) · interval`
//!   with `interval = min(STAGGER_STEP, STAGGER_BUDGET / n)` for `n` new
//!   tiles: at most [`STAGGER_MAX`] distinct slots, later tiles start with
//!   the last slot. A tile added alone enters at once. Existing tiles never
//!   wait: moves, re-sorts and live updates are never staggered.
//! * **Children.** All new descendants of a tile enter together, one group,
//!   [`CHILD_OFFSET`] after the tile starts (at once when the tile is long
//!   there). Content opacity follows [`CONTENT_DELAY`] after the node's own
//!   start. The latest start is therefore
//!   `(STAGGER_MAX - 1) · STAGGER_STEP + CHILD_OFFSET + CONTENT_DELAY`
//!   = 320 ms, so the whole entrance reads within the 500 ms budget. Delays
//!   are timestamps, not gates on animated state: [`TileMotion::tick`]
//!   starts each one at its exact time, whatever the frame rate. The root
//!   never animates: a new root id replaces the old root instantly.
//! * **Exit.** Ids missing from a new document scale to [`EXIT_SCALE`] and
//!   fade (`effects_default`). They stay in the frame, flagged `exiting`,
//!   until faded, then they are dropped. An id that comes back while exiting
//!   continues from where it visually is.
//! * **Layout.** [`TileMotion::layout`] animates moves and resizes with
//!   `spatial_default`, keeping velocity when retargeted mid-flight. All
//!   tiles move together, never staggered.
//! * **Press / selection.** `press` springs with `spatial_fast` (damping at
//!   least [`SCALE_MIN_DAMPING`]); the box grows [`PRESS_SQUISH`] wide and
//!   shrinks as much tall, exposed both as `press_scale` and as a size delta
//!   `press_size` in px, so renderers can resize the box without stretching
//!   text. The selection shape springs with `spatial_default`, its colour
//!   with `effects_default`. [`CornerRadii`] turns them into a corner radius.
//! * **Routine data never moves a tile.** Value changes animate the value,
//!   other prop changes cross-fade (`swap`); neither ever changes a tile's
//!   position, scale or size. The only data-driven spatial onset is the
//!   completion pop below.
//! * **Values.** Numeric props named in [`ANIMATED_PROPS`] spring with
//!   `spatial_slow`, critically damped (data never overshoots).
//!   - The progress reading of a progress node ([`ProgressStatus::prop`],
//!     when [`ProgressStatus::monotonic`]) retargets keeping its velocity and
//!     is shown monotonic: it never moves backwards and never passes the
//!     document value. A document value *below* the shown value is a reset:
//!     the display snaps down to it at once.
//!   - Every other animated value is a counter: it rolls only when the
//!     previous change is at least [`TileMotion::roll_duration`] old (the
//!     previous roll would have finished); a faster change snaps, and
//!     [`ValueFrame::snapped`] says so.
//!   - Other prop changes are instant: they are listed in the
//!     [`UpdateReport`] and start a `swap` cross-fade (`effects_default`).
//! * **Progress wave.** Progress-like nodes (see [`progress_status`]) get a
//!   `wave_amplitude` that springs (`effects_slow`) to 1 only while the
//!   progress advances: the reading rose within the last [`WAVE_HOLD`] s and
//!   lies within [`WAVE_MIN_FRACTION`]..=[`WAVE_MAX_FRACTION`] of its range.
//!   It is 0 at first appearance, when done or stopped, while paused and
//!   under reduced or off motion (where it snaps to 0). `wave_phase`
//!   advances at [`WAVE_SPEED`] only while the amplitude is above 0.
//! * **Completion pop.** A progress node that becomes done fires one pop: a
//!   `spatial_fast` kick (damping at least [`POP_MIN_DAMPING`], so only the
//!   expressive scheme visibly bounces) whose peak is [`POP_SCALE`]. It never
//!   loops and never fires for routine updates.
//! * **Pause.** [`TileMotion::set_paused`] is the "pause live updates"
//!   control (WCAG 2.2.2): waves stop (snap to 0, phase frozen), value
//!   changes and in-flight values snap to their targets, and no completion
//!   pop or highlight fires. Interaction (press, selection, layout,
//!   entrances) keeps moving. [`MotionFrame::paused`] lets renderers show a
//!   "paused / delayed" notice; the host also stops feeding documents.
//! * **Reduced motion** ([`MotionPolicy::Reduced`]) substitutes instead of
//!   snapping: small spatial motion (press, selection, moves and resizes up
//!   to [`REDUCED_MOVE_LIMIT`] px) keeps moving with critically damped
//!   springs; larger moves jump and cross-fade in place (`crossfade` 0 → 1
//!   with `effects_default`: draw the node at `moved_from` with
//!   `1 - crossfade` and at `bounds` with `crossfade`); entrances lose rise
//!   and scale and become one group fade without stagger; exits only fade;
//!   the completion pop becomes a `highlight` fade (`effects_slow`); waves
//!   stop; values snap; effects are unchanged. [`MotionPolicy::Off`] snaps
//!   everything. (This is local to this module; TODO: switch to the
//!   role-aware reduced-motion policy once weaver-motion provides one.)
//! * **Flashes.** The layer never emits a repeating flash: the only
//!   luminance cue it drives is the single `highlight` fade per completion,
//!   and at most [`MAX_FLASHES_PER_SECOND`] highlights start in any second
//!   across all nodes (WCAG 2.3.1); later ones are skipped.
//!   [`MotionFrame::flashes`] counts the starts in the last second so a host
//!   can fold its own cues into the same budget.
//! * **Determinism.** No wall clock: the same calls with the same
//!   timestamps give the same frames (springs are exact-time).
//!
//! # Time and limits
//!
//! * Time never moves backwards: a `now` earlier than the latest one, or a
//!   non-finite `now`, advances nothing and keeps the latest time.
//! * One call simulates at most [`MAX_DT`] seconds of spring time; every
//!   spring settles well within that, so a longer gap simply arrives at
//!   rest. Scheduled starts and wave ends inside a step are applied at their
//!   exact time, so one big `tick` gives the frame many small ones would.
//! * [`TileMotion::layout`] rejects non-finite bounds, negative sizes and
//!   coordinates or sizes beyond [`COORD_LIMIT`]; animated numeric props are
//!   clamped to ±[`VALUE_LIMIT`]. Every number in a [`NodeFrame`] is finite.
//! * Exiting nodes are bounded: beyond [`MAX_EXITING`] the oldest exits are
//!   dropped at once. Host emphasis overrides are forgotten when their node
//!   is dropped; overrides for ids not seen yet are kept up to
//!   [`MAX_EMPHASIS_OVERRIDES`].

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use crate::{Document, Json, Node};
use weave_scene::Flip;
use weaver_motion::{Animatable, Animated, SpringConfig, Tween};

use crate::draw::{draw_config, DRAW_STAGGER};

pub use weave_geometry::{Radii, Rect};
pub use weave_scene::Transform;
pub use weaver_motion::{MotionPolicy, MotionRole, MotionScheme, Vec2};

/// Numeric props that animate instead of changing instantly.
pub const ANIMATED_PROPS: [&str; 5] = ["value", "progress", "min", "max", "percent"];
/// Type id fragments that make a node progress-like (with a `value` prop).
pub const PROGRESS_TYPES: [&str; 3] = ["progress", "meter", "gauge"];
/// `state` / `status` values that mean "finished": the wave stops and pops.
pub const DONE_STATES: [&str; 6] = [
    "done",
    "complete",
    "completed",
    "finished",
    "success",
    "succeeded",
];
/// `state` / `status` values that stop the wave without a completion pop.
pub const STOPPED_STATES: [&str; 6] = [
    "failed",
    "error",
    "cancelled",
    "canceled",
    "stopped",
    "idle",
];

/// How far a node rises while entering, in px (the report's entrance
/// offsets are 16–30 px; tiles take the small end).
pub const ENTRANCE_RISE: f64 = 16.0;
/// The entrance rise of [`Emphasis::High`] nodes, in px.
pub const ENTRANCE_RISE_HIGH: f64 = 24.0;
/// The scale a node enters from. Within the report's 0.85–0.96 band, at the
/// calm end: tiles are large surfaces, and 0.95 moves the edges of a 320 px
/// tile 8 px, about as far as the rise, where dialog-like 0.85–0.9 would
/// read as a zoom.
pub const ENTRANCE_SCALE: f64 = 0.95;
/// The scale a node exits to (same band and reasoning as the entrance).
pub const EXIT_SCALE: f64 = 0.95;
/// Largest interval between staggered tiles, in s.
pub const STAGGER_STEP: f64 = 0.030;
/// The stagger spread budget, in s: the interval is
/// `min(STAGGER_STEP, STAGGER_BUDGET / n)`.
pub const STAGGER_BUDGET: f64 = 0.5;
/// The most distinct stagger slots; later tiles start with the last one.
pub const STAGGER_MAX: usize = 8;
/// How long after its tile a new group of descendants starts, in s.
pub const CHILD_OFFSET: f64 = 0.060;
/// How long after a node starts its content starts to fade in, in s.
pub const CONTENT_DELAY: f64 = 0.050;
/// The least damping ratio for springs that drive scale (entrance, exit,
/// press): scale overshoot shows on every edge.
pub const SCALE_MIN_DAMPING: f64 = 0.9;
/// Width gain / height loss at full press, as a fraction. The report
/// confirms 4% (well inside M3's 15% limit); `press_size` makes it read
/// without stretching text, so it is not raised.
pub const PRESS_SQUISH: f64 = 0.04;
/// Peak scale gain of the completion pop (the report allows up to ~5%).
pub const POP_SCALE: f64 = 0.04;
/// The least damping ratio of the completion pop: the expressive scheme's
/// fast spatial spring (0.6) bounces, the standard (0.9) and calm (1.0)
/// ones do not visibly.
pub const POP_MIN_DAMPING: f64 = 0.6;
/// Wave phase speed, radians per second.
pub const WAVE_SPEED: f64 = TAU * 0.8;
/// How long, in s, the wave keeps running after the progress last rose.
pub const WAVE_HOLD: f64 = 1.5;
/// Below this fraction of its range the wave is flat (as in Material).
pub const WAVE_MIN_FRACTION: f64 = 0.10;
/// Above this fraction of its range the wave is flat (as in Material).
pub const WAVE_MAX_FRACTION: f64 = 0.95;
/// Under reduced motion, layout changes larger than this many px (centre
/// travel or size change) cross-fade in place instead of moving.
pub const REDUCED_MOVE_LIMIT: f64 = 96.0;
/// The most `highlight` starts in any one second, across all nodes.
pub const MAX_FLASHES_PER_SECOND: usize = 3;

/// The largest time step one call simulates, in seconds.
pub const MAX_DT: f64 = 10.0;
/// The largest coordinate or size [`TileMotion::layout`] accepts, in px.
pub const COORD_LIMIT: f64 = 1.0e6;
/// Animated numeric props are clamped to `-VALUE_LIMIT..=VALUE_LIMIT`.
pub const VALUE_LIMIT: f64 = 1.0e12;
/// The most exiting nodes kept; older exits beyond it are dropped at once.
pub const MAX_EXITING: usize = crate::Limits::COMPACT.max_nodes;
/// The most host emphasis overrides kept for ids that are not shown.
pub const MAX_EMPHASIS_OVERRIDES: usize = 4 * crate::Limits::COMPACT.max_nodes;

/// Settling tolerance for 0..1 tracks: the scheme's effects tolerance, also
/// used for spatial progress (entrance, press, selection) and values.
const UNIT_EPSILON: f64 = weaver_motion::EFFECTS_EPSILON;
const BOUNDS_EPSILON: f64 = 0.01;
/// The role animated values spring with.
const VALUE_ROLE: MotionRole = MotionRole::SpatialSlow;

pub use crate::{Emphasis, Motion};

/// The spring set for a document's motion intent.
pub fn scheme_of(motion: Motion) -> MotionScheme {
    match motion {
        Motion::Standard => MotionScheme::standard(),
        Motion::Expressive => MotionScheme::expressive(),
        Motion::Calm => MotionScheme::calm(),
    }
}

/// The scheme for a motion name: `"standard"`, `"expressive"` or `"calm"`
/// (case-insensitive).
pub fn scheme_for(name: &str) -> Option<MotionScheme> {
    Motion::parse(&name.trim().to_ascii_lowercase()).map(scheme_of)
}

/// Corner radii, in px, that press and selection move between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerRadii {
    /// At rest.
    pub rest: f64,
    /// Fully pressed.
    pub pressed: f64,
    /// Fully selected.
    pub selected: f64,
}

impl Default for CornerRadii {
    fn default() -> Self {
        Self {
            rest: 16.0,
            pressed: 8.0,
            selected: 28.0,
        }
    }
}

/// Whether a node shows progress, and whether that progress is over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProgressStatus {
    /// The node is progress-like.
    pub progress_like: bool,
    /// Value reached its max, or `state`/`status` is in [`DONE_STATES`];
    /// never while stopped.
    pub done: bool,
    /// `state`/`status` is in [`STOPPED_STATES`].
    pub stopped: bool,
    /// The prop holding the reading, if any.
    pub prop: Option<&'static str>,
    /// The reading as a fraction of its range, clamped to 0..=1; `None`
    /// without a reading or with an empty range.
    pub fraction: Option<f64>,
    /// The reading is shown monotonic: progress (`progress` / `percent`
    /// props, `progress` types), not a meter or gauge that may fall.
    pub monotonic: bool,
}

impl ProgressStatus {
    /// Whether the progress is running (neither done nor stopped).
    pub fn active(&self) -> bool {
        self.progress_like && !self.done && !self.stopped
    }
}

fn clamp_value(v: f64) -> f64 {
    v.clamp(-VALUE_LIMIT, VALUE_LIMIT)
}

fn number(props: &Json, key: &str) -> Option<f64> {
    props
        .get(key)
        .and_then(Json::as_f64)
        .filter(|v| v.is_finite())
}

/// Classifies a node for the progress wave.
///
/// The range comes from the prop or the component:
///
/// * a `progress` prop: `min..max` props, default 0..1;
/// * a `percent` prop: `min..max` props, default 0..100;
/// * desktop `progress`: `value` in 0..1 (its schema has no `min`/`max`);
///   an `indeterminate` one without a value is running until a
///   `state`/`status` says otherwise, but never waves (nothing advances);
/// * desktop `meter`: `value` in its `min..max` props, default 0..100;
/// * other types containing one of [`PROGRESS_TYPES`] (the watch profile):
///   `value` in `min..max`, default 0..100.
///
/// Completion is `value >= max` (or a fraction of at least 1); a
/// `state`/`status` in [`DONE_STATES`] also completes, and one in
/// [`STOPPED_STATES`] stops the wave and is never done.
pub fn progress_status(node: &Node) -> ProgressStatus {
    let props = &node.props;
    let ranged = |v: f64, default_max: f64| {
        let lo = number(props, "min").unwrap_or(0.0);
        let hi = number(props, "max").unwrap_or(default_max);
        (v, lo, hi)
    };
    let gauge = node.type_id == "meter"
        || (!node.type_id.contains("progress")
            && PROGRESS_TYPES.iter().any(|t| node.type_id.contains(t)));
    let (progress_like, prop, reading) = if let Some(v) = number(props, "progress") {
        (true, Some("progress"), Some(ranged(v, 1.0)))
    } else if let Some(v) = number(props, "percent") {
        (true, Some("percent"), Some(ranged(v, 100.0)))
    } else if node.type_id == "progress" {
        (
            true,
            Some("value"),
            number(props, "value").map(|v| (v, 0.0, 1.0)),
        )
    } else if node.type_id == "meter" || PROGRESS_TYPES.iter().any(|t| node.type_id.contains(t)) {
        let reading = number(props, "value").map(|v| ranged(v, 100.0));
        (reading.is_some(), Some("value"), reading)
    } else {
        (false, None, None)
    };
    let monotonic = progress_like && (matches!(prop, Some("progress" | "percent")) || !gauge);
    let status = props
        .get("state")
        .or_else(|| props.get("status"))
        .and_then(Json::as_str)
        .map(|s| s.trim().to_ascii_lowercase());
    let in_list = |list: &[&str]| status.as_deref().is_some_and(|s| list.contains(&s));
    let full = reading.is_some_and(|(v, lo, hi)| {
        // `v >= hi` never overflows; the fraction only when the span is sane.
        let span = hi - lo;
        hi > lo
            && (v >= hi
                || (span.is_finite() && (v - lo).is_finite() && (v - lo) / span >= 1.0 - 1e-9))
    });
    let fraction = reading.and_then(|(v, lo, hi)| {
        let f = (v - lo) / (hi - lo);
        (hi > lo && f.is_finite()).then(|| f.clamp(0.0, 1.0))
    });
    let stopped = in_list(&STOPPED_STATES);
    ProgressStatus {
        progress_like,
        done: !stopped && (in_list(&DONE_STATES) || full),
        stopped,
        prop: if progress_like { prop } else { None },
        fraction,
        monotonic,
    }
}

/// What an [`TileMotion::update`] changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateReport {
    /// New ids, and ids that came back while exiting.
    pub entered: Vec<String>,
    /// Ids that started exiting.
    pub exited: Vec<String>,
    /// `(node id, prop)` pairs that now animate to a new value (or snapped
    /// to it, see [`ValueFrame::snapped`]).
    pub animated: Vec<(String, String)>,
    /// `(node id, prop)` pairs that changed instantly (`"type"` for a type
    /// change). They start the node's `swap` cross-fade.
    pub instant: Vec<(String, String)>,
    /// Progress-like ids that just finished (and pop, or highlight under
    /// reduced motion).
    pub finished: Vec<String>,
}

/// One animated numeric prop.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueFrame {
    /// The prop name.
    pub name: String,
    /// The value to show (monotonic for progress readings).
    pub value: f64,
    /// Its velocity, per second.
    pub velocity: f64,
    /// The value from the document.
    pub target: f64,
    /// The latest change jumped instead of rolling (it came before the
    /// previous roll would have finished, or under reduced motion, off
    /// motion, pause, or a progress reset). Renderers that roll digits
    /// should show the value plainly.
    pub snapped: bool,
}

/// The presentation of one node for one frame.
///
/// To draw a node: place it at `bounds` (or keep your own layout and apply
/// `flip`), offset it by `translate`, scale it by `scale` around its centre,
/// grow the box by `press_size` (or scale it per axis by `press_scale`),
/// with `opacity`; draw its content with `opacity * content_opacity`.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeFrame {
    /// The node id.
    pub id: String,
    /// The parent id (last known, for exiting nodes).
    pub parent: Option<String>,
    /// Animated bounds; `None` until the renderer reported a layout.
    pub bounds: Option<Rect>,
    /// Velocity of the bounds, px per second.
    pub bounds_velocity: Rect,
    /// The last reported layout.
    pub layout: Option<Rect>,
    /// The transform that draws the `layout` box at the animated `bounds`
    /// (origin: the layout box centre), for renderers that keep their own
    /// layout.
    pub flip: Transform,
    /// Entrance offset, px.
    pub translate: Vec2,
    /// Uniform scale: entrance × exit × completion pop.
    pub scale: f64,
    /// Opacity of the whole node, 0..1.
    pub opacity: f64,
    /// Opacity of the node's content, 0..1 (multiply with `opacity`).
    pub content_opacity: f64,
    /// Corner radius, px, from [`CornerRadii`], press and selection.
    pub corner_radius: f64,
    /// Press, 0..1.
    pub press: f64,
    /// Per-axis press squish factor (width grows, height shrinks).
    pub press_scale: Vec2,
    /// The same squish as a box size change in px (`+x` wider, `-y`
    /// shorter, about the centre); zero until a layout is known. Resize the
    /// box by it and lay text out at its own size.
    pub press_size: Vec2,
    /// Selection shape progress, 0..1 (spatial; may overshoot).
    pub selected: f64,
    /// Selection colour mix, 0..1 (effects; never overshoots).
    pub selected_color: f64,
    /// Entrance progress (spatial).
    pub entrance: f64,
    /// How far the node has been drawn, 0..1 (see [`crate::draw`]): renderers
    /// that draw boxes trace the outline, then reveal the content. 1 under
    /// reduced or off motion, for the root, and with
    /// [`TileMotion::set_drawing`] off.
    pub draw: f64,
    /// Waiting for its stagger slot; invisible.
    pub waiting: bool,
    /// Entering: waiting, still moving in, or its content still fading in.
    pub entering: bool,
    /// Exiting; it disappears from frames once faded.
    pub exiting: bool,
    /// Cross-fade after an instant prop change: draw the previous node
    /// ([`TileMotion::previous`]) at `1 - swap` and the current at `swap`.
    pub swap: f64,
    /// Reduced-motion move cross-fade, 0..1 (1 when none): draw the node at
    /// `moved_from` with `1 - crossfade` and at `bounds` with `crossfade`.
    pub crossfade: f64,
    /// Where a cross-faded move came from, while `crossfade < 1`.
    pub moved_from: Option<Rect>,
    /// Completion highlight under reduced motion, 0..1: a colour or opacity
    /// cue that starts at 1 and fades out once (never repeats).
    pub highlight: f64,
    /// Animated numeric props ([`ANIMATED_PROPS`]).
    pub values: Vec<ValueFrame>,
    /// Progress wave amplitude, 0..1.
    pub wave_amplitude: f64,
    /// Progress wave phase, radians in `0..TAU`.
    pub wave_phase: f64,
}

impl NodeFrame {
    /// An animated prop by name.
    pub fn value(&self, name: &str) -> Option<&ValueFrame> {
        self.values.iter().find(|v| v.name == name)
    }
}

/// Everything a renderer draws for one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionFrame {
    /// The timestamp of the frame, in seconds.
    pub time: f64,
    /// Nodes in document order; exiting nodes stay where they were.
    pub nodes: Vec<NodeFrame>,
    /// Whether another frame is needed.
    pub needs_frame: bool,
    /// Live updates are paused ([`TileMotion::set_paused`]): show that the
    /// data may be delayed.
    pub paused: bool,
    /// Highlights started within the last second (at most
    /// [`MAX_FLASHES_PER_SECOND`]).
    pub flashes: usize,
}

impl MotionFrame {
    /// A node by id.
    pub fn get(&self, id: &str) -> Option<&NodeFrame> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// Scheme + policy + pause: which spring a role uses and whether it snaps.
#[derive(Clone, Copy, Debug)]
struct Mix {
    scheme: MotionScheme,
    policy: MotionPolicy,
    paused: bool,
    /// New nodes are drawn on ([`TileMotion::set_drawing`]).
    drawing: bool,
}

impl Mix {
    fn snaps(&self) -> bool {
        self.policy == MotionPolicy::Off
    }

    fn full(&self) -> bool {
        self.policy == MotionPolicy::Full
    }

    fn reduced(&self) -> bool {
        self.policy == MotionPolicy::Reduced
    }

    /// The role's spring with the damping floor; reduced motion makes every
    /// spatial spring critically damped (same stiffness).
    // TODO: use weaver-motion's role-aware reduced-motion policy once it
    // has one, instead of adapting the springs here.
    fn config(&self, role: MotionRole, min_damping: f64, epsilon: f64) -> SpringConfig {
        let mut config = self.scheme.spring(role);
        let mut floor = min_damping;
        if self.reduced() && role.is_spatial() {
            floor = floor.max(1.0);
        }
        config.damping_ratio = config.damping_ratio.max(floor);
        config.position_epsilon = epsilon;
        config.velocity_epsilon = epsilon;
        config
    }
}

/// An animated value bound to a motion role.
#[derive(Clone, Copy, Debug)]
struct Track<T: Animatable> {
    anim: Animated<T>,
    role: MotionRole,
    /// Least damping ratio.
    min_damping: f64,
    epsilon: f64,
}

impl<T: Animatable> Track<T> {
    fn new(value: T, role: MotionRole, min_damping: f64, epsilon: f64, mix: &Mix) -> Self {
        Self {
            anim: Animated::resting(value, mix.config(role, min_damping, epsilon)),
            role,
            min_damping,
            epsilon,
        }
    }

    fn config(&self, mix: &Mix) -> SpringConfig {
        mix.config(self.role, self.min_damping, self.epsilon)
    }

    fn to(&mut self, target: T, mix: &Mix) {
        if mix.snaps() {
            self.anim.snap(target);
        } else {
            self.anim.set_config(self.config(mix));
            self.anim.set_target(target);
        }
    }

    fn snap(&mut self, value: T) {
        self.anim.snap(value);
    }

    fn settle(&mut self) {
        self.anim.settle();
    }

    fn kick(&mut self, velocity: T, mix: &Mix) {
        if !mix.snaps() {
            self.anim.set_config(self.config(mix));
            self.anim.set_velocity(velocity);
        }
    }

    fn advance(&mut self, dt: f64, mix: &Mix) {
        if mix.snaps() {
            self.anim.settle();
        } else {
            self.anim.set_config(self.config(mix));
            self.anim.advance(dt);
        }
    }

    fn value(&self) -> T {
        self.anim.value()
    }
    fn velocity(&self) -> T {
        self.anim.velocity()
    }
    fn target(&self) -> T {
        self.anim.target()
    }
    fn active(&self) -> bool {
        self.anim.is_active()
    }
}

type Scalar = Track<f64>;

fn unit(value: f64, role: MotionRole, mix: &Mix) -> Scalar {
    Track::new(value, role, 0.0, UNIT_EPSILON, mix)
}

/// An animated numeric prop: a progress reading or a counter.
#[derive(Clone, Copy, Debug)]
struct ValueTrack {
    track: Scalar,
    /// Shown monotonic (a progress reading).
    monotonic: bool,
    /// The highest value shown since the last reset (monotonic only).
    floor: f64,
    /// When the document value last changed.
    last_change: Option<f64>,
    snapped: bool,
}

impl ValueTrack {
    fn new(value: f64, monotonic: bool, mix: &Mix) -> Self {
        Self {
            track: Track::new(value, VALUE_ROLE, 1.0, UNIT_EPSILON, mix),
            monotonic,
            floor: value,
            last_change: None,
            snapped: false,
        }
    }

    /// A new document value at `now`.
    fn set(&mut self, target: f64, now: f64, roll: f64, mix: &Mix) {
        let quiet = !mix.full() || mix.paused;
        let snap = if self.monotonic {
            // Progress retargets keeping its velocity; a lower value is a
            // reset and jumps.
            quiet || target < self.floor
        } else {
            // Counters roll only once the previous roll would have finished.
            quiet || self.last_change.is_some_and(|t| now - t < roll)
        };
        if snap {
            self.track.snap(target);
            self.floor = target;
        } else {
            self.track.to(target, mix);
        }
        self.snapped = snap;
        self.last_change = Some(now);
    }

    fn settle(&mut self) {
        self.track.settle();
        self.floor = self.track.target();
    }

    fn advance(&mut self, dt: f64, mix: &Mix) {
        self.track.advance(dt, mix);
        if self.monotonic {
            let target = self.track.target();
            self.floor = self.floor.max(self.track.value().min(target)).min(target);
        }
    }

    /// The value to show.
    fn shown(&self) -> f64 {
        let value = self.track.value();
        if self.monotonic {
            let target = self.track.target();
            value.clamp(self.floor.min(target), target)
        } else {
            value
        }
    }
}

#[derive(Clone, Debug)]
struct NodeState {
    /// The last node seen, without children.
    node: Node,
    /// The node before the last instant change, for the swap cross-fade.
    before: Option<Node>,
    parent: Option<String>,
    /// When the entrance starts (or started).
    start_at: f64,
    /// When the content fade starts (or started).
    content_at: f64,
    started: bool,
    content_started: bool,
    exiting: bool,
    /// When the exit started, for dropping the oldest exits first.
    exit_seq: u64,
    rise: f64,
    emphasis: Emphasis,
    enter: Scalar,
    /// The draw-on progress; starts with the entrance.
    draw: Tween<f64>,
    fade: Scalar,
    content: Scalar,
    leave: Scalar,
    swap: Scalar,
    bounds: Option<Track<Rect>>,
    crossfade: Scalar,
    moved_from: Option<Rect>,
    press: Scalar,
    select_shape: Scalar,
    select_color: Scalar,
    pop: Scalar,
    highlight: Scalar,
    wave: Scalar,
    wave_phase: f64,
    status: ProgressStatus,
    /// When the progress reading last rose.
    last_advance: Option<f64>,
    values: BTreeMap<String, ValueTrack>,
}

impl NodeState {
    fn new(node: &Node, parent: Option<String>, start_at: f64, mix: &Mix) -> Self {
        let status = progress_status(node);
        let mut values = BTreeMap::new();
        for name in ANIMATED_PROPS {
            if let Some(v) = number(&node.props, name) {
                let monotonic = status.monotonic && status.prop == Some(name);
                values.insert(
                    name.to_string(),
                    ValueTrack::new(clamp_value(v), monotonic, mix),
                );
            }
        }
        let scale_track = |role| Track::new(0.0, role, SCALE_MIN_DAMPING, UNIT_EPSILON, mix);
        Self {
            node: shallow(node),
            before: None,
            parent,
            start_at,
            content_at: start_at + content_delay(mix),
            started: false,
            content_started: false,
            exiting: false,
            exit_seq: 0,
            rise: ENTRANCE_RISE,
            emphasis: Emphasis::Normal,
            enter: scale_track(MotionRole::SpatialDefault),
            draw: Tween::resting(0.0, draw_config()),
            fade: unit(0.0, MotionRole::EffectsDefault, mix),
            content: unit(0.0, MotionRole::EffectsDefault, mix),
            leave: scale_track(MotionRole::SpatialDefault),
            swap: unit(1.0, MotionRole::EffectsDefault, mix),
            bounds: None,
            crossfade: unit(1.0, MotionRole::EffectsDefault, mix),
            moved_from: None,
            press: scale_track(MotionRole::SpatialFast),
            select_shape: unit(0.0, MotionRole::SpatialDefault, mix),
            select_color: unit(0.0, MotionRole::EffectsDefault, mix),
            pop: Track::new(
                0.0,
                MotionRole::SpatialFast,
                POP_MIN_DAMPING,
                UNIT_EPSILON,
                mix,
            ),
            highlight: unit(0.0, MotionRole::EffectsSlow, mix),
            wave: unit(0.0, MotionRole::EffectsSlow, mix),
            wave_phase: 0.0,
            status,
            last_advance: None,
            values,
        }
    }

    fn scalars_mut(&mut self) -> impl Iterator<Item = &mut Scalar> {
        [
            &mut self.enter,
            &mut self.fade,
            &mut self.content,
            &mut self.leave,
            &mut self.swap,
            &mut self.crossfade,
            &mut self.press,
            &mut self.select_shape,
            &mut self.select_color,
            &mut self.pop,
            &mut self.highlight,
            &mut self.wave,
        ]
        .into_iter()
    }

    fn scalars(&self) -> impl Iterator<Item = &Scalar> {
        [
            &self.enter,
            &self.fade,
            &self.content,
            &self.leave,
            &self.swap,
            &self.crossfade,
            &self.press,
            &self.select_shape,
            &self.select_color,
            &self.pop,
            &self.highlight,
            &self.wave,
        ]
        .into_iter()
    }

    fn moving(&self) -> bool {
        self.scalars().any(Track::active)
            || self.draw.is_active()
            || self.values.values().any(|v| v.track.active())
            || self.bounds.as_ref().is_some_and(Track::active)
    }

    fn waiting(&self) -> bool {
        !self.started && !self.exiting
    }

    /// Waiting for its entrance or its content start.
    fn pending(&self) -> bool {
        !self.exiting && (!self.started || !self.content_started)
    }

    /// The root is simply there: no entrance, content shown.
    fn make_present(&mut self) {
        self.started = true;
        self.content_started = true;
        self.enter.snap(1.0);
        self.draw = Tween::resting(1.0, draw_config());
        self.fade.snap(1.0);
        self.content.snap(1.0);
        self.leave.snap(0.0);
    }

    /// Finish drawing at once.
    fn finish_drawing(&mut self) {
        self.draw = Tween::resting(1.0, self.draw.config());
    }

    fn begin_entrance(&mut self, mix: &Mix) {
        self.started = true;
        if mix.full() && mix.drawing {
            self.draw.set_target(1.0);
        } else {
            self.finish_drawing();
        }
        if mix.full() {
            self.enter.to(1.0, mix);
        } else {
            // Reduced: opacity only.
            self.enter.snap(1.0);
        }
        self.fade.to(1.0, mix);
    }

    fn begin_exit(&mut self, seq: u64, mix: &Mix) {
        self.exiting = true;
        self.exit_seq = seq;
        self.fade.to(0.0, mix);
        self.content.to(0.0, mix);
        // Reduced motion keeps the size: the exit is a fade.
        if mix.full() {
            self.leave.to(1.0, mix);
        } else {
            self.leave.snap(0.0);
        }
        self.press.to(0.0, mix);
    }

    fn finished_exit(&self) -> bool {
        self.exiting && !self.fade.active() && self.fade.value() <= UNIT_EPSILON
    }

    /// The wave's destination at `now`.
    fn wave_target(&self, now: f64, mix: &Mix) -> f64 {
        if !mix.full() || mix.paused || !self.status.active() {
            return 0.0;
        }
        let in_band = self
            .status
            .fraction
            .is_some_and(|f| (WAVE_MIN_FRACTION..=WAVE_MAX_FRACTION).contains(&f));
        let advancing = self.last_advance.is_some_and(|at| now - at < WAVE_HOLD);
        if in_band && advancing {
            1.0
        } else {
            0.0
        }
    }

    /// Points the wave at its destination: it fades under full motion and
    /// stops at once when paused or under reduced / off motion.
    fn refresh_wave(&mut self, now: f64, mix: &Mix) {
        let target = self.wave_target(now, mix);
        if !mix.full() || mix.paused {
            self.wave.snap(target);
        } else if self.wave.target() != target {
            self.wave.to(target, mix);
        }
    }

    /// The next scheduled change after `t`, if any.
    fn next_event(&self, t: f64) -> Option<f64> {
        let mut next: Option<f64> = None;
        let mut consider = |at: f64| {
            if at > t && next.is_none_or(|n| at < n) {
                next = Some(at);
            }
        };
        if !self.exiting {
            if !self.started {
                consider(self.start_at);
            }
            if !self.content_started {
                consider(self.content_at);
            }
        }
        if self.wave.target() > 0.0 {
            if let Some(at) = self.last_advance {
                consider(at + WAVE_HOLD);
            }
        }
        next
    }

    /// Applies everything scheduled at or before `t`.
    fn fire_due(&mut self, t: f64, mix: &Mix) {
        if !self.exiting {
            if !self.started && self.start_at <= t {
                self.begin_entrance(mix);
            }
            if self.started && !self.content_started && self.content_at <= t {
                self.content_started = true;
                self.content.to(1.0, mix);
            }
        }
        if self.wave.target() > 0.0 {
            self.refresh_wave(t, mix);
        }
    }
}

fn content_delay(mix: &Mix) -> f64 {
    if mix.full() {
        CONTENT_DELAY
    } else {
        0.0
    }
}

fn shallow(node: &Node) -> Node {
    Node {
        id: node.id.clone(),
        type_id: node.type_id.clone(),
        props: node.props.clone(),
        children: Vec::new(),
        bind: node.bind.clone(),
        actions: node.actions.clone(),
        emphasis: node.emphasis,
    }
}

fn prop_keys(props: &Json) -> BTreeSet<&str> {
    props
        .as_obj()
        .map(|entries| entries.iter().map(|(k, _)| k.as_str()).collect())
        .unwrap_or_default()
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// How far a layout change travels: centre distance or size change, px.
fn travel(from: &Rect, to: &Rect) -> f64 {
    let dx = (to.x + to.width / 2.0) - (from.x + from.width / 2.0);
    let dy = (to.y + to.height / 2.0) - (from.y + from.height / 2.0);
    dx.hypot(dy)
        .max((to.width - from.width).abs())
        .max((to.height - from.height).abs())
}

/// The kick that makes a unit-mass spring at rest peak at `POP_SCALE`.
///
/// The impulse response peaks at `v0 / ω · exp(-ζ φ / √(1-ζ²))` with
/// `φ = atan2(√(1-ζ²), ζ)` when underdamped, and at `v0 / (ω e)` when
/// critically damped; overdamped springs peak lower still.
fn pop_velocity(config: &SpringConfig) -> f64 {
    let omega = config.omega();
    let zeta = config.damping_ratio;
    let gain = if zeta < 1.0 {
        let s = (1.0 - zeta * zeta).sqrt();
        (-(zeta / s) * s.atan2(zeta)).exp()
    } else {
        (-1.0f64).exp()
    };
    let v = POP_SCALE * omega / gain;
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Highlight starts within the last second.
#[derive(Clone, Debug, Default)]
struct FlashLog(Vec<f64>);

impl FlashLog {
    fn recent(&self, now: f64) -> usize {
        self.0.iter().filter(|t| **t > now - 1.0).count()
    }

    fn try_start(&mut self, now: f64) -> bool {
        self.0.retain(|t| *t > now - 1.0);
        if self.0.len() < MAX_FLASHES_PER_SECOND {
            self.0.push(now);
            true
        } else {
            false
        }
    }
}

/// One node of a document walk.
struct Visit<'a> {
    node: &'a Node,
    parent: Option<String>,
    /// The tile (child of the root) this node belongs to; itself for tiles.
    tile: Option<&'a str>,
    depth: usize,
}

fn walk<'a>(node: &'a Node, depth: usize, tile: Option<&'a str>, out: &mut Vec<Visit<'a>>) {
    for child in &node.children {
        let tile = tile.or(Some(child.id.as_str()));
        out.push(Visit {
            node: child,
            parent: Some(node.id.clone()),
            tile,
            depth: depth + 1,
        });
        walk(child, depth + 1, tile, out);
    }
}

/// Turns successive documents and reported layout into presentation frames.
///
/// See the [module docs](self) for the motion rules.
#[derive(Clone, Debug)]
pub struct TileMotion {
    mix: Mix,
    corners: CornerRadii,
    time: Option<f64>,
    nodes: BTreeMap<String, NodeState>,
    order: Vec<String>,
    /// The current root id.
    root: Option<String>,
    exit_seq: u64,
    /// Emphasis set by the host, which wins over the document's.
    emphasis: BTreeMap<String, Emphasis>,
    follow_document_motion: bool,
    flashes: FlashLog,
}

impl Default for TileMotion {
    /// The standard scheme, for always-visible surfaces.
    fn default() -> Self {
        Self::new(MotionScheme::standard())
    }
}

impl TileMotion {
    /// An empty motion state using `scheme` and full motion.
    pub fn new(scheme: MotionScheme) -> Self {
        Self {
            mix: Mix {
                scheme,
                policy: MotionPolicy::Full,
                paused: false,
                drawing: true,
            },
            corners: CornerRadii::default(),
            time: None,
            nodes: BTreeMap::new(),
            order: Vec::new(),
            root: None,
            exit_seq: 0,
            emphasis: BTreeMap::new(),
            follow_document_motion: true,
            flashes: FlashLog::default(),
        }
    }

    /// The active scheme.
    pub fn scheme(&self) -> MotionScheme {
        self.mix.scheme
    }

    /// Swaps the scheme; running motion continues with the new springs.
    pub fn set_scheme(&mut self, scheme: MotionScheme) {
        self.mix.scheme = scheme;
    }

    /// The active policy.
    pub fn policy(&self) -> MotionPolicy {
        self.mix.policy
    }

    /// Whether new nodes are drawn on (a pen traces each box, then its
    /// content is revealed; see [`crate::draw`]). On by default; off, or
    /// under reduced or off motion, [`NodeFrame::draw`] is always 1.
    pub fn set_drawing(&mut self, on: bool) {
        self.mix.drawing = on;
        if !on {
            for state in self.nodes.values_mut() {
                state.finish_drawing();
            }
        }
    }

    /// Changes the policy. Under [`MotionPolicy::Off`] everything jumps to
    /// its destination now. Under [`MotionPolicy::Reduced`] pending
    /// entrances start now as one group fade, entrance and exit scale and
    /// rise vanish, pops end, values snap and waves stop; moves in flight
    /// continue critically damped.
    pub fn set_policy(&mut self, policy: MotionPolicy) {
        self.mix.policy = policy;
        let mix = self.mix;
        let now = self.now();
        for state in self.nodes.values_mut() {
            if !mix.full() {
                state.start_at = state.start_at.min(now);
                state.content_at = state.content_at.min(now);
                if state.started {
                    state.enter.snap(1.0);
                }
                state.finish_drawing();
                state.leave.snap(0.0);
                state.pop.snap(0.0);
                for value in state.values.values_mut() {
                    value.settle();
                }
            }
            for track in state.scalars_mut() {
                track.advance(0.0, &mix);
            }
            for value in state.values.values_mut() {
                value.advance(0.0, &mix);
            }
            if let Some(bounds) = &mut state.bounds {
                bounds.advance(0.0, &mix);
            }
            state.refresh_wave(now, &mix);
            state.fire_due(now, &mix);
        }
        self.drop_finished();
    }

    /// Pauses or resumes live updates (WCAG 2.2.2). While paused, waves stop
    /// and value changes (and values in flight) snap to their targets; no
    /// completion pop or highlight fires. Interaction keeps moving. The
    /// host should also stop feeding documents and show
    /// [`MotionFrame::paused`].
    pub fn set_paused(&mut self, paused: bool) {
        self.mix.paused = paused;
        let mix = self.mix;
        let now = self.now();
        for state in self.nodes.values_mut() {
            if paused {
                for value in state.values.values_mut() {
                    value.settle();
                }
            }
            state.refresh_wave(now, &mix);
        }
    }

    /// Whether live updates are paused.
    pub fn paused(&self) -> bool {
        self.mix.paused
    }

    /// How long a counter roll takes, in s: the perceptual duration
    /// `2π / ω` of the value spring. A counter change that comes sooner
    /// after the previous one snaps.
    pub fn roll_duration(&self) -> f64 {
        let d = self.mix.scheme.spring(VALUE_ROLE).natural_period();
        if d.is_finite() && d > 0.0 {
            d
        } else {
            0.0
        }
    }

    /// Sets the corner radii press and selection move between.
    ///
    /// Each radius is clamped to `0..=COORD_LIMIT`; a non-finite one keeps
    /// the default.
    pub fn set_corners(&mut self, corners: CornerRadii) {
        let default = CornerRadii::default();
        let sane = |r: f64, fallback: f64| {
            if r.is_finite() {
                r.clamp(0.0, COORD_LIMIT)
            } else {
                fallback
            }
        };
        self.corners = CornerRadii {
            rest: sane(corners.rest, default.rest),
            pressed: sane(corners.pressed, default.pressed),
            selected: sane(corners.selected, default.selected),
        };
    }

    /// Overrides a node's emphasis, whatever the document says. A running
    /// entrance switches springs.
    ///
    /// Overrides are forgotten when their node is dropped after exiting.
    /// Overrides for ids that are not shown are kept up to
    /// [`MAX_EMPHASIS_OVERRIDES`]; past that, new ones for unknown ids are
    /// ignored.
    pub fn set_emphasis(&mut self, node_id: &str, emphasis: Emphasis) {
        if !self.nodes.contains_key(node_id) && !self.emphasis.contains_key(node_id) {
            let nodes = &self.nodes;
            let unknown = self
                .emphasis
                .keys()
                .filter(|id| !nodes.contains_key(*id))
                .count();
            if unknown >= MAX_EMPHASIS_OVERRIDES {
                return;
            }
        }
        self.emphasis.insert(node_id.to_string(), emphasis);
        if let Some(state) = self.nodes.get_mut(node_id) {
            if state.emphasis != emphasis {
                apply_emphasis(state, emphasis);
            }
        }
    }

    /// Removes an emphasis override; the document's `emphasis` applies again
    /// at the next [`TileMotion::update`].
    pub fn clear_emphasis(&mut self, node_id: &str) {
        self.emphasis.remove(node_id);
    }

    /// Whether [`TileMotion::update`] adopts the document's `motion` intent
    /// as the scheme (the default). Turn it off when the theme pins the
    /// scheme; [`TileMotion::set_scheme`] then has the last word.
    pub fn set_follow_document_motion(&mut self, follow: bool) {
        self.follow_document_motion = follow;
    }

    fn now(&self) -> f64 {
        self.time.unwrap_or(0.0)
    }

    /// Diffs `doc` against the previous document by node id and starts the
    /// resulting motion at `now` (seconds).
    pub fn update(&mut self, doc: &Document, now: f64) -> UpdateReport {
        self.advance_to(now);
        let now = self.now();
        if self.follow_document_motion {
            self.mix.scheme = scheme_of(doc.motion);
        }
        let mix = self.mix;
        let roll = self.roll_duration();
        let mut report = UpdateReport::default();

        let mut visits = vec![Visit {
            node: &doc.root,
            parent: None,
            tile: None,
            depth: 0,
        }];
        walk(&doc.root, 0, None, &mut visits);

        // New tiles: two or more in one update stagger, one enters at once.
        let mut new_tiles = Vec::new();
        for visit in &visits {
            let id = visit.node.id.as_str();
            if visit.depth == 1 && !self.nodes.contains_key(id) && !new_tiles.contains(&id) {
                new_tiles.push(id);
            }
        }
        let stagger = mix.full() && new_tiles.len() >= 2;
        let interval = STAGGER_STEP.min(STAGGER_BUDGET / new_tiles.len().max(1) as f64);
        let tile_delay = |id: &str| -> f64 {
            match new_tiles.iter().position(|t| *t == id) {
                Some(k) if stagger => k.min(STAGGER_MAX - 1) as f64 * interval,
                _ => 0.0,
            }
        };

        let old_root = self.root.replace(doc.root.id.clone());
        let mut new_draws = 0usize;
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        for visit in visits {
            let id = visit.node.id.as_str();
            if !seen.insert(id) {
                continue;
            }
            order.push(id.to_string());
            let emphasis = self
                .emphasis
                .get(id)
                .copied()
                .unwrap_or(visit.node.emphasis);
            match self.nodes.get_mut(id) {
                Some(state) => {
                    if state.exiting {
                        state.exiting = false;
                        if state.started {
                            state.fade.to(1.0, &mix);
                            state.leave.to(0.0, &mix);
                            if state.content_started {
                                state.content.to(1.0, &mix);
                            }
                        } else {
                            // Never shown: it enters now, alone.
                            state.start_at = now;
                            state.content_at = now + content_delay(&mix);
                        }
                        report.entered.push(id.to_string());
                    }
                    state.parent = visit.parent;
                    if state.parent.is_none() {
                        state.make_present();
                    }
                    diff_node(
                        state,
                        visit.node,
                        now,
                        roll,
                        &mix,
                        &mut self.flashes,
                        &mut report,
                    );
                    if state.emphasis != emphasis {
                        apply_emphasis(state, emphasis);
                    }
                }
                None => {
                    let start_at = match (visit.depth, visit.tile) {
                        (0, _) | (_, None) => now,
                        (1, _) => now + tile_delay(id),
                        // Descendants enter as one group after their tile.
                        (_, Some(tile)) if mix.full() => self
                            .nodes
                            .get(tile)
                            .map_or(now, |t| now.max(t.start_at + CHILD_OFFSET)),
                        _ => now,
                    };
                    let mut state = NodeState::new(visit.node, visit.parent, start_at, &mix);
                    // New nodes draw one after another, in document order.
                    if visit.depth > 0 && mix.full() {
                        let delay = new_draws as f64 * DRAW_STAGGER;
                        state.draw = Tween::resting(0.0, draw_config().with_delay(delay));
                        new_draws += 1;
                    }
                    if emphasis != Emphasis::Normal {
                        apply_emphasis(&mut state, emphasis);
                    }
                    if state.parent.is_none() {
                        // The root is the stage, not a tile: it is simply there.
                        state.make_present();
                    }
                    self.nodes.insert(id.to_string(), state);
                    report.entered.push(id.to_string());
                }
            }
        }

        let mut instant_drops = Vec::new();
        for (id, state) in &mut self.nodes {
            if seen.contains(id.as_str()) || state.exiting {
                continue;
            }
            report.exited.push(id.clone());
            if old_root.as_deref() == Some(id.as_str()) {
                // A replaced root goes at once, like it came.
                instant_drops.push(id.clone());
                continue;
            }
            self.exit_seq += 1;
            state.begin_exit(self.exit_seq, &mix);
        }
        // Bound the exiting nodes: drop the oldest exits beyond the limit.
        let mut exiting: Vec<(u64, &String)> = self
            .nodes
            .iter()
            .filter(|(_, state)| state.exiting)
            .map(|(id, state)| (state.exit_seq, id))
            .collect();
        if exiting.len() > MAX_EXITING {
            exiting.sort();
            let excess = exiting.len() - MAX_EXITING;
            instant_drops.extend(exiting[..excess].iter().map(|(_, id)| (*id).clone()));
        }
        for id in instant_drops {
            self.remove(&id);
        }

        // Exiting nodes keep their place: right after their old predecessor.
        for (index, id) in self.order.iter().enumerate() {
            if seen.contains(id.as_str()) || !self.nodes.contains_key(id) {
                continue;
            }
            let at = self.order[..index]
                .iter()
                .rev()
                .find_map(|prev| order.iter().position(|o| o == prev))
                .map_or(0, |p| p + 1);
            order.insert(at, id.clone());
        }
        self.order = order;

        self.fire_due(now);
        self.drop_finished();
        report
    }

    /// Reports where the renderer laid a node out. The first report places
    /// it; later ones animate there, keeping the current velocity (under
    /// reduced motion, changes beyond [`REDUCED_MOVE_LIMIT`] jump and
    /// cross-fade instead). Returns `false` for unknown ids and for bounds
    /// that are not finite, have a negative size, or a coordinate or size
    /// beyond [`COORD_LIMIT`].
    pub fn layout(&mut self, node_id: &str, bounds: Rect) -> bool {
        let sane = [bounds.x, bounds.y, bounds.width, bounds.height]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= COORD_LIMIT);
        if !sane || bounds.width < 0.0 || bounds.height < 0.0 {
            return false;
        }
        let mix = self.mix;
        let Some(state) = self.nodes.get_mut(node_id) else {
            return false;
        };
        let waiting = state.waiting();
        match &mut state.bounds {
            Some(track) if !waiting => {
                let from = track.value();
                if mix.reduced() && travel(&from, &bounds) > REDUCED_MOVE_LIMIT {
                    track.snap(bounds);
                    state.moved_from = Some(from);
                    state.crossfade.snap(0.0);
                    state.crossfade.to(1.0, &mix);
                } else {
                    track.to(bounds, &mix);
                }
            }
            Some(track) => track.snap(bounds),
            None => {
                state.bounds = Some(Track::new(
                    bounds,
                    MotionRole::SpatialDefault,
                    0.0,
                    BOUNDS_EPSILON,
                    &mix,
                ))
            }
        }
        true
    }

    /// Presses or releases a node. Returns `false` for unknown ids.
    pub fn press(&mut self, node_id: &str, pressed: bool) -> bool {
        let mix = self.mix;
        self.nodes.get_mut(node_id).is_some_and(|state| {
            state.press.to(if pressed { 1.0 } else { 0.0 }, &mix);
            true
        })
    }

    /// Selects or deselects a node. Returns `false` for unknown ids.
    pub fn select(&mut self, node_id: &str, selected: bool) -> bool {
        let mix = self.mix;
        let target = if selected { 1.0 } else { 0.0 };
        self.nodes.get_mut(node_id).is_some_and(|state| {
            state.select_shape.to(target, &mix);
            state.select_color.to(target, &mix);
            true
        })
    }

    /// The last known version of a node (without children). Exiting nodes
    /// are no longer in the document; draw them from this.
    pub fn node(&self, node_id: &str) -> Option<&Node> {
        self.nodes.get(node_id).map(|state| &state.node)
    }

    /// The node as it was before its last instant prop change, for the
    /// `swap` cross-fade.
    pub fn previous(&self, node_id: &str) -> Option<&Node> {
        self.nodes
            .get(node_id)
            .and_then(|state| state.before.as_ref())
    }

    /// Advances to `now` (seconds) and returns the frame to draw.
    pub fn tick(&mut self, now: f64) -> MotionFrame {
        self.advance_to(now);
        let nodes = self
            .order
            .iter()
            .filter_map(|id| self.nodes.get(id).map(|state| self.frame_of(id, state)))
            .collect();
        let time = self.now();
        MotionFrame {
            time,
            nodes,
            needs_frame: self.needs_frame(),
            paused: self.mix.paused,
            flashes: self.flashes.recent(time),
        }
    }

    /// Whether anything still moves or waits to start; renderers can stop
    /// their loop when this is `false`. A running progress wave keeps it
    /// `true` (only under full motion and while not paused).
    pub fn needs_frame(&self) -> bool {
        let waves = self.mix.full() && !self.mix.paused;
        self.nodes.values().any(|state| {
            state.moving()
                || state.pending()
                || state.exiting
                || (waves && state.wave.target() > 0.0)
        })
    }

    fn advance_to(&mut self, now: f64) {
        if !now.is_finite() {
            return;
        }
        let Some(previous) = self.time else {
            // Schedules made before the first time was known count from 0.
            for state in self.nodes.values_mut() {
                state.start_at += now;
                state.content_at += now;
            }
            self.time = Some(now);
            self.fire_due(now);
            self.drop_finished();
            return;
        };
        if now <= previous {
            return;
        }
        // Step to each scheduled change in turn so it starts at its exact
        // time; spring time per call is capped at MAX_DT.
        let mut t = previous;
        let mut budget = MAX_DT;
        // Each node has at most three pending changes.
        for _ in 0..=3 * self.nodes.len() + 1 {
            let stop = match self.next_event(t) {
                Some(at) if at < now => at,
                _ => now,
            };
            let dt = (stop - t).min(budget);
            self.step(dt);
            budget -= dt;
            t = stop;
            self.time = Some(t);
            self.fire_due(t);
            if t >= now {
                break;
            }
        }
        if t < now {
            self.step((now - t).min(budget));
            self.fire_due(now);
        }
        self.time = Some(now);
        self.drop_finished();
    }

    fn next_event(&self, t: f64) -> Option<f64> {
        self.nodes
            .values()
            .filter_map(|state| state.next_event(t))
            .reduce(f64::min)
    }

    fn fire_due(&mut self, t: f64) {
        let mix = self.mix;
        for state in self.nodes.values_mut() {
            state.fire_due(t, &mix);
        }
    }

    fn step(&mut self, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let mix = self.mix;
        let waves = mix.full() && !mix.paused;
        for state in self.nodes.values_mut() {
            for track in state.scalars_mut() {
                track.advance(dt, &mix);
            }
            state.draw.advance(dt);
            for value in state.values.values_mut() {
                value.advance(dt, &mix);
            }
            if let Some(bounds) = &mut state.bounds {
                bounds.advance(dt, &mix);
            }
            if waves && state.wave.value() > 0.0 {
                state.wave_phase = (state.wave_phase + WAVE_SPEED * dt) % TAU;
            }
        }
    }

    fn drop_finished(&mut self) {
        let done: Vec<String> = self
            .nodes
            .iter()
            .filter(|(_, state)| state.finished_exit())
            .map(|(id, _)| id.clone())
            .collect();
        for id in done {
            self.remove(&id);
        }
    }

    /// Forgets a node entirely, with its emphasis override.
    fn remove(&mut self, id: &str) {
        self.nodes.remove(id);
        self.emphasis.remove(id);
        self.order.retain(|o| o != id);
    }

    fn frame_of(&self, id: &str, state: &NodeState) -> NodeFrame {
        let enter = state.enter.value();
        let leave = state.leave.value();
        let press = state.press.value();
        let shape = state.select_shape.value();
        let bounds = state.bounds.as_ref().map(Track::value);
        let layout = state.bounds.as_ref().map(Track::target);

        let base = lerp(
            self.corners.rest,
            self.corners.selected,
            shape.clamp(0.0, 1.0),
        );
        let mut radius = lerp(base, self.corners.pressed, press.clamp(0.0, 1.0)).max(0.0);
        if let Some(b) = bounds {
            radius = Radii::uniform(radius).clamped(&b).top_left;
        }
        let crossfade = state.crossfade.value().clamp(0.0, 1.0);
        let squish = PRESS_SQUISH * press;

        NodeFrame {
            id: id.to_string(),
            parent: state.parent.clone(),
            bounds,
            bounds_velocity: state
                .bounds
                .as_ref()
                .map(Track::velocity)
                .unwrap_or_default(),
            layout,
            flip: match (layout, bounds) {
                (Some(last), Some(now)) => Flip::new(last, now).invert(),
                _ => Transform::IDENTITY,
            },
            translate: Vec2::new(0.0, (1.0 - enter) * state.rise),
            scale: lerp(ENTRANCE_SCALE, 1.0, enter)
                * lerp(1.0, EXIT_SCALE, leave)
                * (1.0 + state.pop.value().clamp(-POP_SCALE, POP_SCALE)),
            opacity: state.fade.value().clamp(0.0, 1.0),
            content_opacity: state.content.value().clamp(0.0, 1.0),
            corner_radius: radius,
            press,
            press_scale: Vec2::new(1.0 + squish, 1.0 - squish),
            press_size: bounds.map_or(Vec2::ZERO, |b| {
                Vec2::new(b.width * squish, -b.height * squish)
            }),
            selected: shape,
            selected_color: state.select_color.value().clamp(0.0, 1.0),
            entrance: enter,
            draw: if state.started {
                state.draw.value().clamp(0.0, 1.0)
            } else {
                0.0
            },
            waiting: state.waiting(),
            entering: !state.exiting
                && (!state.started
                    || !state.content_started
                    || state.enter.active()
                    || state.fade.active()
                    || state.content.active()),
            exiting: state.exiting,
            swap: state.swap.value().clamp(0.0, 1.0),
            crossfade,
            moved_from: if crossfade < 1.0 {
                state.moved_from
            } else {
                None
            },
            highlight: state.highlight.value().clamp(0.0, 1.0),
            values: state
                .values
                .iter()
                .map(|(name, track)| ValueFrame {
                    name: name.clone(),
                    value: track.shown(),
                    velocity: track.track.velocity(),
                    target: track.track.target(),
                    snapped: track.snapped,
                })
                .collect(),
            wave_amplitude: state.wave.value().clamp(0.0, 1.0),
            wave_phase: state.wave_phase,
        }
    }
}

fn apply_emphasis(state: &mut NodeState, emphasis: Emphasis) {
    let (role, min_damping, rise) = match emphasis {
        Emphasis::Low => (MotionRole::SpatialDefault, 1.0, ENTRANCE_RISE),
        Emphasis::Normal => (MotionRole::SpatialDefault, SCALE_MIN_DAMPING, ENTRANCE_RISE),
        Emphasis::High => (
            MotionRole::SpatialSlow,
            SCALE_MIN_DAMPING,
            ENTRANCE_RISE_HIGH,
        ),
    };
    state.enter.role = role;
    state.enter.min_damping = min_damping;
    state.rise = rise;
    state.emphasis = emphasis;
}

/// Updates a known node from its new version.
fn diff_node(
    state: &mut NodeState,
    node: &Node,
    now: f64,
    roll: f64,
    mix: &Mix,
    flashes: &mut FlashLog,
    report: &mut UpdateReport,
) {
    let id = &node.id;
    let was = state.status;
    let status = progress_status(node);
    let monotonic = |key: &str| status.monotonic && status.prop == Some(key);
    let old = &state.node.props;
    let new = &node.props;
    let mut instant = Vec::new();
    if state.node.type_id != node.type_id {
        instant.push("type".to_string());
    }
    let keys: BTreeSet<&str> = prop_keys(old).union(&prop_keys(new)).copied().collect();
    for key in keys {
        let (before, after) = (old.get(key), new.get(key));
        if before == after {
            continue;
        }
        let animated = ANIMATED_PROPS.contains(&key);
        match (
            animated,
            after
                .and_then(Json::as_f64)
                .filter(|v| v.is_finite())
                .map(clamp_value),
        ) {
            (true, Some(target)) => match state.values.get_mut(key) {
                Some(track) => {
                    track.monotonic = monotonic(key);
                    track.set(target, now, roll, mix);
                    report.animated.push((id.clone(), key.to_string()));
                }
                None => {
                    state.values.insert(
                        key.to_string(),
                        ValueTrack::new(target, monotonic(key), mix),
                    );
                    instant.push(key.to_string());
                }
            },
            (true, None) => {
                state.values.remove(key);
                instant.push(key.to_string());
            }
            (false, _) => instant.push(key.to_string()),
        }
    }
    if !instant.is_empty() {
        state.before = Some(state.node.clone());
        state.swap.snap(0.0);
        state.swap.to(1.0, mix);
        report
            .instant
            .extend(instant.into_iter().map(|key| (id.clone(), key)));
    }
    // The type may have changed which value is the progress reading.
    for (key, track) in &mut state.values {
        track.monotonic = monotonic(key);
    }

    if let (Some(before), Some(after)) = (was.fraction, status.fraction) {
        if after > before && was.prop == status.prop {
            state.last_advance = Some(now);
        }
    }
    if was.progress_like && status.progress_like && !was.done && status.done {
        report.finished.push(id.clone());
        if mix.paused || mix.snaps() {
            // No pop or highlight while paused or with motion off.
        } else if mix.full() {
            let config = state.pop.config(mix);
            state.pop.kick(pop_velocity(&config), mix);
        } else if flashes.try_start(now) {
            // Reduced: a single highlight fade replaces the pop.
            state.highlight.snap(1.0);
            state.highlight.to(0.0, mix);
        }
    }
    state.status = status;
    state.node = shallow(node);
    state.refresh_wave(now, mix);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_document;

    const DT: f64 = 1.0 / 120.0;

    /// A document that asks for standard motion, so timings are exact.
    fn doc(children: &str) -> Document {
        parse_document(&format!(
            r#"{{"version":"1.0","document_id":"d","revision":1,"motion":"standard",
            "root":{{"id":"page","type":"watch_page","props":{{}},"children":[{children}]}}}}"#
        ))
        .unwrap()
    }

    fn text(id: &str) -> String {
        format!(r#"{{"id":"{id}","type":"watch_text","props":{{"content":"{id}"}}}}"#)
    }

    fn bar(id: &str, props: &str) -> String {
        format!(r#"{{"id":"{id}","type":"watch_text","props":{{{props}}}}}"#)
    }

    fn tiles(n: usize) -> Vec<String> {
        (0..n).map(|i| text(&format!("t{i}"))).collect()
    }

    /// A motion state that follows no document intent, with `scheme`.
    fn pinned(scheme: MotionScheme) -> TileMotion {
        let mut motion = TileMotion::new(scheme);
        motion.set_follow_document_motion(false);
        motion
    }

    /// Ticks from `from` until at rest (or `max` seconds), returning the time.
    fn settle(motion: &mut TileMotion, from: f64, max: f64) -> f64 {
        let mut t = from;
        while motion.needs_frame() && t < from + max {
            t += DT;
            motion.tick(t);
        }
        t
    }

    fn start_at(motion: &TileMotion, id: &str) -> f64 {
        motion.nodes[id].start_at
    }

    #[test]
    fn new_tiles_are_drawn_one_after_another_and_settle_exactly() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles(3).join(",")), 0.0);
        let early = motion.tick(0.5);
        assert_eq!(
            early.get("page").unwrap().draw,
            1.0,
            "the root is not drawn"
        );
        let (a, b, c) = (
            early.get("t0").unwrap().draw,
            early.get("t1").unwrap().draw,
            early.get("t2").unwrap().draw,
        );
        assert!(a > b && b > c && c > 0.0, "{a} {b} {c}");
        assert!(a < 1.0);
        let t = settle(&mut motion, 0.5, 10.0);
        assert!(t >= crate::draw::DRAW_SECONDS);
        let done = motion.tick(t);
        assert!(done.nodes.iter().all(|n| n.draw == 1.0));
        assert!(!done.needs_frame);
    }

    #[test]
    fn reduced_motion_and_drawing_off_skip_the_drawing() {
        let mut reduced = TileMotion::default();
        reduced.set_policy(MotionPolicy::Reduced);
        reduced.update(&doc(&tiles(2).join(",")), 0.0);
        assert!(reduced
            .tick(0.01)
            .nodes
            .iter()
            .all(|n| n.waiting || n.draw == 1.0));

        let mut off = TileMotion::default();
        off.update(&doc(&tiles(2).join(",")), 0.0);
        assert!(off.tick(0.3).get("t0").unwrap().draw < 1.0);
        off.set_drawing(false);
        assert!(off.tick(0.31).nodes.iter().all(|n| n.draw == 1.0));
        off.update(
            &doc(&[tiles(2), vec![text("late")]].concat().join(",")),
            0.4,
        );
        let t = settle(&mut off, 0.4, 10.0);
        assert!(
            t < 0.4 + crate::draw::DRAW_SECONDS,
            "nothing waits on a drawing"
        );
        assert_eq!(off.tick(t).get("late").unwrap().draw, 1.0);

        // Turning motion down mid-drawing finishes it at once.
        let mut mid = TileMotion::default();
        mid.update(&doc(&tiles(2).join(",")), 0.0);
        assert!(mid.tick(0.3).get("t0").unwrap().draw < 1.0);
        mid.set_policy(MotionPolicy::Off);
        assert!(mid.tick(0.31).nodes.iter().all(|n| n.draw == 1.0));
    }

    #[test]
    fn documents_pick_the_scheme_and_default_to_expressive() {
        let mut motion = TileMotion::default();
        // A document that names no motion is expressive.
        let plain = parse_document(
            r#"{"version":"1.0","document_id":"d","revision":1,"root":{"id":"p","type":"watch_page"}}"#,
        )
        .unwrap();
        assert_eq!(plain.motion, Motion::Expressive);
        assert_eq!(motion.scheme(), MotionScheme::standard());
        motion.update(&doc(&text("a")), 0.0);
        assert_eq!(motion.scheme(), MotionScheme::standard());
        let mut d = doc(&text("a"));
        d.motion = Motion::Expressive;
        motion.update(&d, 0.1);
        assert_eq!(motion.scheme(), MotionScheme::expressive());
    }

    #[test]
    fn three_new_tiles_stagger_by_thirty_ms() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles(3).join(",")), 0.0);
        for (i, id) in ["t0", "t1", "t2"].iter().enumerate() {
            assert!((start_at(&motion, id) - i as f64 * STAGGER_STEP).abs() < 1e-12);
        }
        let frame = motion.tick(0.029);
        assert!(!frame.get("t0").unwrap().waiting);
        let t1 = frame.get("t1").unwrap();
        assert!(t1.waiting && t1.opacity == 0.0);
        assert!((t1.translate.y - ENTRANCE_RISE).abs() < 1e-9);
        assert!((t1.scale - ENTRANCE_SCALE).abs() < 1e-9);
        let frame = motion.tick(0.031);
        let t1 = frame.get("t1").unwrap();
        assert!(!t1.waiting && t1.entrance > 0.0 && t1.entrance < 0.1);
        assert!(frame.get("t2").unwrap().waiting);
        assert!(!motion.tick(0.061).get("t2").unwrap().waiting);

        let t = settle(&mut motion, 0.061, 10.0);
        let frame = motion.tick(t);
        for id in ["t0", "t1", "t2"] {
            let n = frame.get(id).unwrap();
            assert!(!n.entering && n.opacity == 1.0 && n.scale == 1.0 && n.translate.y == 0.0);
        }
    }

    #[test]
    fn stagger_caps_at_eight_slots_within_the_budget() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles(12).join(",")), 0.0);
        let last = (STAGGER_MAX - 1) as f64 * STAGGER_STEP;
        for i in 0..12 {
            let expected = i.min(STAGGER_MAX - 1) as f64 * STAGGER_STEP;
            assert!((start_at(&motion, &format!("t{i}")) - expected).abs() < 1e-12);
        }
        let frame = motion.tick(last - 0.001);
        assert_eq!(frame.nodes.iter().filter(|n| n.waiting).count(), 5);
        let frame = motion.tick(last + 0.001);
        assert!(frame.nodes.iter().all(|n| !n.waiting));

        // Many tiles shrink the interval: 20 tiles get 25 ms.
        let mut many = TileMotion::default();
        many.update(&doc(&tiles(20).join(",")), 0.0);
        let interval = STAGGER_BUDGET / 20.0;
        assert!((start_at(&many, "t19") - 7.0 * interval).abs() < 1e-12);
        assert!((start_at(&many, "t1") - interval).abs() < 1e-12);

        // With children and content, everything has started within 500 ms.
        let nested = |i: usize| {
            format!(
                r#"{{"id":"p{i}","type":"watch_panel","props":{{}},"children":[
                {{"id":"c{i}","type":"watch_text","props":{{}}}}]}}"#
            )
        };
        let mut motion = TileMotion::default();
        let all: Vec<String> = (0..12).map(nested).collect();
        motion.update(&doc(&all.join(",")), 0.0);
        let latest = motion
            .nodes
            .values()
            .map(|s| s.content_at)
            .fold(0.0, f64::max);
        assert!(latest <= last + CHILD_OFFSET + CONTENT_DELAY + 1e-12);
        assert!(latest < STAGGER_BUDGET);
        let frame = motion.tick(STAGGER_BUDGET);
        assert!(frame
            .nodes
            .iter()
            .all(|n| !n.waiting && n.content_opacity > 0.0));
    }

    #[test]
    fn a_single_later_add_enters_at_once_and_a_bulk_add_staggers() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&[text("a"), text("b")].join(",")), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&[text("a"), text("b"), text("c")].join(",")), t);
        assert_eq!(start_at(&motion, "c"), t);
        assert!(!motion.tick(t).get("c").unwrap().waiting);
        assert!(motion.tick(t + DT).get("c").unwrap().opacity > 0.0);

        let t = settle(&mut motion, t + DT, 10.0);
        let five = [text("a"), text("b"), text("c"), text("d"), text("e")];
        motion.update(&doc(&five.join(",")), t);
        assert_eq!(start_at(&motion, "d"), t);
        assert!((start_at(&motion, "e") - (t + STAGGER_STEP)).abs() < 1e-12);
    }

    #[test]
    fn re_sorts_move_together_without_stagger() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&[text("a"), text("b"), text("c")].join(",")), 0.0);
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            motion.layout(id, Rect::new(0.0, 100.0 * i as f64, 100.0, 80.0));
        }
        let t = settle(&mut motion, 0.0, 10.0);
        let report = motion.update(&doc(&[text("c"), text("b"), text("a")].join(",")), t);
        assert!(report.entered.is_empty());
        motion.layout("c", Rect::new(0.0, 0.0, 100.0, 80.0));
        motion.layout("a", Rect::new(0.0, 200.0, 100.0, 80.0));
        let frame = motion.tick(t + DT);
        let (a, c) = (frame.get("a").unwrap(), frame.get("c").unwrap());
        assert!(frame.nodes.iter().all(|n| !n.waiting));
        let (ay, cy) = (a.bounds.unwrap().y, c.bounds.unwrap().y);
        assert!(ay > 0.0 && ay < 200.0 && cy > 0.0 && cy < 200.0);
        assert!(a.bounds_velocity.y > 0.0 && c.bounds_velocity.y < 0.0);
        assert!((a.bounds_velocity.y + c.bounds_velocity.y).abs() < 1e-9);
    }

    #[test]
    fn children_enter_as_one_group_after_their_tile() {
        let tile = r#"{"id":"t","type":"watch_panel","props":{},"children":[
            {"id":"x","type":"watch_text","props":{}},
            {"id":"y","type":"watch_panel","props":{},"children":[
              {"id":"z","type":"watch_text","props":{}}]}]}"#;
        let mut motion = TileMotion::default();
        motion.update(&doc(&[tile, &text("u")].join(",")), 0.0);
        for id in ["x", "y", "z"] {
            assert!((start_at(&motion, id) - CHILD_OFFSET).abs() < 1e-12);
        }
        assert!(motion.tick(CHILD_OFFSET - 0.001).get("x").unwrap().waiting);
        for step in 1..120 {
            let frame = motion.tick(CHILD_OFFSET - 0.001 + step as f64 * DT);
            let (x, y, z) = (
                frame.get("x").unwrap(),
                frame.get("y").unwrap(),
                frame.get("z").unwrap(),
            );
            assert_eq!((x.entrance, x.opacity), (y.entrance, y.opacity));
            assert_eq!((x.entrance, x.opacity), (z.entrance, z.opacity));
        }

        // A child added to a settled tile enters at once.
        let t = settle(&mut motion, 1.0, 10.0);
        let grown = r#"{"id":"t","type":"watch_panel","props":{},"children":[
            {"id":"x","type":"watch_text","props":{}},
            {"id":"w","type":"watch_text","props":{}}]}"#;
        motion.update(&doc(grown), t);
        assert!(!motion.tick(t).get("w").unwrap().waiting);
    }

    #[test]
    fn routine_value_changes_never_move_the_tile() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&bar("v", r#""label":"A","value":1"#)), 0.0);
        let rect = Rect::new(10.0, 20.0, 200.0, 80.0);
        motion.layout("v", rect);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&bar("v", r#""label":"B","value":50"#)), t);
        let mut moved = false;
        let mut time = t;
        while motion.needs_frame() && time < t + 10.0 {
            time += DT;
            let frame = motion.tick(time);
            let v = frame.get("v").unwrap();
            assert_eq!(
                (v.translate, v.scale, v.bounds),
                (Vec2::ZERO, 1.0, Some(rect))
            );
            assert_eq!((v.press, v.press_size, v.highlight), (0.0, Vec2::ZERO, 0.0));
            let value = v.value("value").unwrap().value;
            moved |= value > 1.0 && value < 50.0;
        }
        assert!(moved, "the value itself animates");
    }

    #[test]
    fn counters_snap_when_updates_outpace_the_roll() {
        let mut motion = TileMotion::default();
        let roll = motion.roll_duration();
        let expected = MotionScheme::standard().spatial_slow.natural_period();
        assert!((roll - expected).abs() < 1e-12 && roll > 0.2 && roll < 0.5);
        motion.update(&doc(&bar("n", r#""value":1"#)), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);

        motion.update(&doc(&bar("n", r#""value":2"#)), t);
        let n = motion
            .tick(t + DT)
            .get("n")
            .unwrap()
            .value("value")
            .cloned();
        let n = n.unwrap();
        assert!(!n.snapped && n.value > 1.0 && n.value < 2.0);

        let soon = t + roll / 2.0;
        motion.update(&doc(&bar("n", r#""value":3"#)), soon);
        let n = motion.tick(soon).get("n").unwrap().value("value").cloned();
        let n = n.unwrap();
        assert!(n.snapped);
        assert_eq!((n.value, n.velocity), (3.0, 0.0));

        let later = soon + roll + 0.01;
        motion.update(&doc(&bar("n", r#""value":4"#)), later);
        let n = motion
            .tick(later + DT)
            .get("n")
            .unwrap()
            .value("value")
            .cloned();
        let n = n.unwrap();
        assert!(!n.snapped && n.value > 3.0 && n.value < 4.0);
    }

    #[test]
    fn progress_display_is_monotonic_and_resets_snap() {
        let mut motion = pinned(MotionScheme::expressive());
        motion.update(&doc(&bar("p", r#""percent":0"#)), 0.0);
        let mut shown = 0.0;
        let mut t = 0.0;
        // A big step, then a small one while still moving fast.
        for (at, next) in [(0.0, 80.0), (0.06, 81.0), (0.3, 83.0), (0.32, 90.0)] {
            while t + DT <= at {
                t += DT;
                let p = motion.tick(t).get("p").unwrap().value("percent").cloned();
                let p = p.unwrap();
                assert!(p.value >= shown, "never backwards at {t}");
                assert!(p.value <= p.target + 1e-12, "never past the document");
                shown = p.value;
            }
            motion.update(&doc(&bar("p", &format!(r#""percent":{next}"#))), at);
        }
        let end = settle(&mut motion, t, 10.0);
        assert_eq!(
            motion
                .tick(end)
                .get("p")
                .unwrap()
                .value("percent")
                .unwrap()
                .value,
            90.0
        );

        // A lower document value is a reset: the display jumps down.
        motion.update(&doc(&bar("p", r#""percent":10"#)), end);
        let p = motion.tick(end).get("p").unwrap().value("percent").cloned();
        let p = p.unwrap();
        assert!(p.snapped);
        assert_eq!(p.value, 10.0);
    }

    #[test]
    fn value_retarget_keeps_velocity() {
        let mut motion = pinned(MotionScheme::expressive());
        motion.update(&doc(&bar("p", r#""progress":0.0"#)), 0.0);
        let mut t = 0.5;
        motion.tick(t);
        // A progress signal every 400 ms: each one continues the motion.
        for k in 1..=6 {
            let before = motion.tick(t).get("p").unwrap().value("progress").cloned();
            let next = 0.12 * k as f64;
            motion.update(&doc(&bar("p", &format!(r#""progress":{next}"#))), t);
            let after = motion.tick(t).get("p").unwrap().value("progress").cloned();
            let (before, after) = (before.unwrap(), after.unwrap());
            assert_eq!(before.value, after.value);
            assert_eq!(before.velocity, after.velocity);
            assert!((after.target - next).abs() < 1e-12);
            assert!(!after.snapped);
            if k > 1 {
                assert!(after.velocity != 0.0, "still moving when retargeted");
            }
            t += 0.4;
        }
    }

    #[test]
    fn wave_runs_only_while_progress_advances() {
        let mut motion = TileMotion::default();
        let p = |v: f64| doc(&bar("p", &format!(r#""progress":{v}"#)));
        motion.update(&p(0.3), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        assert!(!motion.needs_frame(), "a static reading does not wave");
        assert_eq!(motion.tick(t).get("p").unwrap().wave_amplitude, 0.0);

        // Advancing: the wave rises and the phase moves.
        motion.update(&p(0.4), t);
        let frame = motion.tick(t + 0.8);
        let w = frame.get("p").unwrap();
        assert!(w.wave_amplitude > 0.9 && w.wave_phase > 0.0);
        assert!(frame.needs_frame);
        // Idle: it flattens after WAVE_HOLD and the loop ends.
        let end = settle(&mut motion, t + 0.8, 10.0);
        assert!(end < t + WAVE_HOLD + 1.0);
        let idle = motion.tick(end).get("p").cloned().unwrap();
        assert_eq!(idle.wave_amplitude, 0.0);
        let phase = idle.wave_phase;
        assert_eq!(motion.tick(end + 1.0).get("p").unwrap().wave_phase, phase);

        // Flat near the ends: below 10% and above 95%.
        for (from, to) in [(0.02, 0.05), (0.9, 0.97)] {
            let t = settle(&mut motion, end, 10.0) + 1.0;
            motion.update(&p(from), t);
            motion.update(&p(to), t + 0.1);
            assert_eq!(motion.tick(t + 0.6).get("p").unwrap().wave_amplitude, 0.0);
        }

        // Paused: the wave stops at once and the phase freezes.
        let t = settle(&mut motion, end + 2.0, 10.0) + 1.0;
        motion.update(&p(0.5), t);
        motion.update(&p(0.6), t + 0.5);
        assert!(motion.tick(t + 1.0).get("p").unwrap().wave_amplitude > 0.5);
        motion.set_paused(true);
        let frame = motion.tick(t + 1.0);
        let w = frame.get("p").unwrap();
        assert!(frame.paused && w.wave_amplitude == 0.0);
        let phase = w.wave_phase;
        assert!(!motion.needs_frame());
        assert_eq!(motion.tick(t + 1.2).get("p").unwrap().wave_phase, phase);
        motion.set_paused(false);
        assert!(motion.needs_frame(), "still advancing recently: resumes");

        // Reduced: no wave even while advancing.
        motion.set_policy(MotionPolicy::Reduced);
        assert_eq!(motion.tick(t + 1.3).get("p").unwrap().wave_amplitude, 0.0);
        motion.update(&p(0.7), t + 1.4);
        assert_eq!(motion.tick(t + 1.6).get("p").unwrap().wave_amplitude, 0.0);
        assert!(!motion.needs_frame());
    }

    #[test]
    fn completion_pops_once_and_small() {
        for scheme in [MotionScheme::expressive(), MotionScheme::standard()] {
            let mut motion = pinned(scheme);
            motion.update(&doc(&bar("p", r#""percent":50"#)), 0.0);
            let t = settle(&mut motion, 0.0, 10.0);
            motion.update(&doc(&bar("p", r#""percent":60"#)), t);
            let mut time = t;
            for _ in 0..60 {
                time += DT;
                assert_eq!(motion.tick(time).get("p").unwrap().scale, 1.0);
            }
            let report = motion.update(&doc(&bar("p", r#""percent":100"#)), time);
            assert_eq!(report.finished, vec!["p".to_string()]);
            let (mut peak, mut low): (f64, f64) = (1.0, 1.0);
            let mut rises = 0;
            let mut above = false;
            while motion.needs_frame() {
                time += 1.0 / 1000.0;
                let scale = motion.tick(time).get("p").unwrap().scale;
                peak = peak.max(scale);
                low = low.min(scale);
                if scale > 1.0 + POP_SCALE / 2.0 && !above {
                    rises += 1;
                }
                above = scale > 1.0 + POP_SCALE / 2.0;
                assert!(time < t + 10.0);
            }
            assert_eq!(rises, 1, "a single pop");
            assert!(peak <= 1.0 + POP_SCALE + 1e-9 && peak > 1.0 + 0.95 * POP_SCALE);
            if scheme == MotionScheme::standard() {
                assert!(low > 1.0 - 1e-3, "no visible bounce: {low}");
            }
            let p = motion.tick(time).get("p").cloned().unwrap();
            assert_eq!((p.wave_amplitude, p.scale), (0.0, 1.0));
        }

        // A status prop also counts as done.
        let mut motion = TileMotion::default();
        motion.update(&doc(&bar("q", r#""progress":0.2,"state":"running""#)), 0.0);
        settle(&mut motion, 0.0, 2.0);
        let report = motion.update(&doc(&bar("q", r#""progress":0.2,"state":"done""#)), 2.0);
        assert_eq!(report.finished, vec!["q".to_string()]);
        assert_eq!(report.instant, vec![("q".to_string(), "state".to_string())]);
        let t = settle(&mut motion, 2.0, 10.0);
        assert!(!motion.needs_frame());
        assert_eq!(motion.tick(t).get("q").unwrap().wave_amplitude, 0.0);
    }

    #[test]
    fn reduced_completion_highlights_within_the_flash_budget() {
        let ids: Vec<String> = (0..6).map(|i| format!("p{i}")).collect();
        let all = |state: &str| {
            let bars: Vec<String> = ids
                .iter()
                .map(|id| bar(id, &format!(r#""progress":0.5,"state":"{state}""#)))
                .collect();
            doc(&bars.join(","))
        };
        let mut motion = TileMotion::default();
        motion.set_policy(MotionPolicy::Reduced);
        motion.update(&all("running"), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        let report = motion.update(&all("done"), t);
        assert_eq!(report.finished.len(), 6);
        let frame = motion.tick(t);
        assert_eq!(frame.flashes, MAX_FLASHES_PER_SECOND);
        let lit = frame.nodes.iter().filter(|n| n.highlight == 1.0).count();
        assert_eq!(lit, MAX_FLASHES_PER_SECOND);
        assert!(frame.nodes.iter().all(|n| n.scale == 1.0), "no pop");
        let end = settle(&mut motion, t, 10.0);
        let frame = motion.tick(end + 1.0);
        assert!(frame.nodes.iter().all(|n| n.highlight == 0.0));
        assert_eq!(frame.flashes, 0);
    }

    #[test]
    fn reduced_motion_substitutes_instead_of_snapping() {
        let mut motion = TileMotion::default();
        motion.set_policy(MotionPolicy::Reduced);
        motion.update(&doc(&[text("a"), text("b"), text("c")].join(",")), 0.0);
        motion.layout("a", Rect::new(0.0, 0.0, 100.0, 50.0));
        let frame = motion.tick(DT);
        let opacity = frame.get("a").unwrap().opacity;
        for id in ["a", "b", "c"] {
            let n = frame.get(id).unwrap();
            assert!(!n.waiting, "one group, no stagger");
            assert_eq!((n.entrance, n.scale, n.translate.y), (1.0, 1.0, 0.0));
            assert!(n.opacity > 0.0 && n.opacity < 1.0, "{id} fades");
            assert_eq!(n.opacity, opacity);
        }
        let t = settle(&mut motion, DT, 5.0);

        // A small move still moves, critically damped.
        motion.layout("a", Rect::new(40.0, 0.0, 100.0, 50.0));
        let a = motion.tick(t + 0.03).get("a").cloned().unwrap();
        let x = a.bounds.unwrap().x;
        assert!(x > 0.0 && x < 40.0 && a.crossfade == 1.0 && a.moved_from.is_none());
        let mut time = t + 0.03;
        while motion.needs_frame() {
            time += DT;
            assert!(motion.tick(time).get("a").unwrap().bounds.unwrap().x <= 40.0);
        }

        // A large move jumps and cross-fades in place.
        motion.layout("a", Rect::new(400.0, 0.0, 100.0, 50.0));
        let a = motion.tick(time).get("a").cloned().unwrap();
        assert_eq!(a.bounds.unwrap().x, 400.0);
        assert_eq!(a.crossfade, 0.0);
        assert_eq!(a.moved_from.unwrap().x, 40.0);
        let a = motion.tick(time + DT).get("a").cloned().unwrap();
        assert!(a.crossfade > 0.0 && a.crossfade < 1.0 && a.moved_from.is_some());
        let time = settle(&mut motion, time + DT, 5.0);
        let a = motion.tick(time).get("a").cloned().unwrap();
        assert!(a.crossfade == 1.0 && a.moved_from.is_none());

        // Press never overshoots.
        motion.press("a", true);
        let mut t = time;
        while motion.needs_frame() {
            t += DT;
            assert!(motion.tick(t).get("a").unwrap().press <= 1.0);
        }

        // Exits only fade; counters snap.
        motion.update(&doc(&[text("b"), bar("c", r#""value":5"#)].join(",")), t);
        let frame = motion.tick(t + DT);
        let a = frame.get("a").unwrap();
        assert!(a.exiting && a.scale == 1.0 && a.opacity > 0.0 && a.opacity < 1.0);

        let mut off = TileMotion::default();
        off.set_policy(MotionPolicy::Off);
        off.update(&doc(&[text("a"), text("b")].join(",")), 0.0);
        assert!(!off.needs_frame());
        let frame = off.tick(0.0);
        assert!(frame
            .nodes
            .iter()
            .all(|n| n.opacity == 1.0 && n.scale == 1.0));
        off.update(&doc(&text("b")), 0.1);
        assert!(off.tick(0.1).get("a").is_none());
    }

    #[test]
    fn reduced_counters_snap() {
        let mut motion = TileMotion::default();
        motion.set_policy(MotionPolicy::Reduced);
        motion.update(&doc(&bar("n", r#""value":1"#)), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&bar("n", r#""value":9"#)), t);
        let n = motion.tick(t).get("n").unwrap().value("value").cloned();
        let n = n.unwrap();
        assert!(n.snapped && n.value == 9.0);
    }

    #[test]
    fn pause_snaps_values_and_flags_frames() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&bar("v", r#""value":1"#)), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&bar("v", r#""value":9"#)), t);
        assert!(
            motion
                .tick(t + DT)
                .get("v")
                .unwrap()
                .value("value")
                .unwrap()
                .value
                < 9.0
        );
        motion.set_paused(true);
        assert!(motion.paused());
        let frame = motion.tick(t + DT);
        assert!(frame.paused);
        assert_eq!(frame.get("v").unwrap().value("value").unwrap().value, 9.0);
        motion.update(&doc(&bar("v", r#""value":20"#)), t + 2.0);
        let frame = motion.tick(t + 2.0);
        let v = frame.get("v").unwrap().value("value").cloned().unwrap();
        assert!(v.snapped && v.value == 20.0);
        assert!(!frame.needs_frame);

        // Interaction keeps moving while paused.
        motion.press("v", true);
        assert!(motion.needs_frame());
        motion.set_paused(false);
        // The next change is a full roll after the last one: it rolls.
        // (A hair past the roll, so rounding never makes it look early.)
        let t = settle(&mut motion, t + 2.0, 10.0).max(t + 2.0 + motion.roll_duration() + 1e-6);
        assert!(!motion.tick(t).paused);
        motion.update(&doc(&bar("v", r#""value":30"#)), t);
        let v = motion
            .tick(t + DT)
            .get("v")
            .unwrap()
            .value("value")
            .cloned();
        assert!(!v.unwrap().snapped);
    }

    #[test]
    fn press_is_small_damped_and_exposed_as_box_size() {
        let mut motion = pinned(MotionScheme::expressive());
        motion.update(&doc(&text("a")), 0.0);
        motion.layout("a", Rect::new(0.0, 0.0, 200.0, 80.0));
        let t = settle(&mut motion, 0.0, 10.0);
        assert!(motion.press("a", true));
        assert!(!motion.press("missing", true));
        let a = motion.tick(t + 0.03).get("a").cloned().unwrap();
        assert!(a.press > 0.0 && a.press_scale.x > 1.0 && a.press_scale.y < 1.0);
        assert!(a.corner_radius < 16.0 && a.corner_radius > 8.0);
        assert!((a.press_size.x - 200.0 * (a.press_scale.x - 1.0)).abs() < 1e-9);
        assert!((a.press_size.y - 80.0 * (a.press_scale.y - 1.0)).abs() < 1e-9);
        let mut peak: f64 = 0.0;
        let mut time = t + 0.03;
        while motion.needs_frame() {
            time += 1.0 / 1000.0;
            peak = peak.max(motion.tick(time).get("a").unwrap().press);
        }
        // Damping >= 0.9 overshoots at most 0.15%.
        assert!(peak <= 1.0 + 2e-3, "{peak}");
        let a = motion.tick(time).get("a").cloned().unwrap();
        assert!((a.press_size.x - 200.0 * PRESS_SQUISH).abs() < 1e-9);
    }

    #[test]
    fn exit_fades_then_drops_and_siblings_flip_into_the_gap() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&[text("a"), text("b")].join(",")), 0.0);
        motion.layout("a", Rect::new(0.0, 0.0, 100.0, 50.0));
        motion.layout("b", Rect::new(0.0, 60.0, 100.0, 50.0));
        let t = settle(&mut motion, 0.0, 10.0);
        assert!(!motion.needs_frame());

        let report = motion.update(&doc(&text("b")), t);
        assert_eq!(report.exited, vec!["a".to_string()]);
        let frame = motion.tick(t + 0.05);
        let a = frame.get("a").unwrap();
        assert!(a.exiting && a.opacity < 1.0 && a.scale < 1.0);
        assert!(a.scale >= EXIT_SCALE - 1e-9);
        assert_eq!(frame.nodes[1].id, "a", "exiting keeps its place");
        assert_eq!(motion.node("a").unwrap().type_id, "watch_text");

        let mut t = t + 0.05;
        while motion.tick(t).get("a").is_some() {
            t += DT;
            assert!(t < 5.0, "never dropped");
        }
        assert!(motion.node("a").is_none());

        // The renderer closes the gap.
        motion.layout("b", Rect::new(0.0, 0.0, 100.0, 50.0));
        let b = motion.tick(t + 0.05).get("b").cloned().unwrap();
        let bounds = b.bounds.unwrap();
        assert!(bounds.y > 0.0 && bounds.y < 60.0);
        assert!(b.flip.translate_y > 0.0);
        settle(&mut motion, t + 0.05, 10.0);
        assert_eq!(
            motion.tick(t + 20.0).get("b").unwrap().bounds.unwrap().y,
            0.0
        );
    }

    #[test]
    fn relayout_mid_flight_keeps_velocity() {
        let mut motion = pinned(MotionScheme::expressive());
        motion.update(&doc(&text("a")), 0.0);
        motion.layout("a", Rect::new(0.0, 0.0, 100.0, 50.0));
        let t = settle(&mut motion, 0.0, 10.0);
        motion.layout("a", Rect::new(300.0, 0.0, 100.0, 50.0));
        let before = motion.tick(t + 0.08).get("a").cloned().unwrap();
        assert!(before.bounds_velocity.x > 0.0);
        motion.layout("a", Rect::new(0.0, 200.0, 100.0, 50.0));
        let after = motion.tick(t + 0.08).get("a").cloned().unwrap();
        assert_eq!(before.bounds, after.bounds);
        assert_eq!(before.bounds_velocity, after.bounds_velocity);
        let next = motion.tick(t + 0.09).get("a").cloned().unwrap();
        assert!(
            next.bounds.unwrap().x > after.bounds.unwrap().x,
            "keeps going"
        );
    }

    #[test]
    fn needs_frame_turns_false_at_rest() {
        let mut motion = TileMotion::default();
        assert!(!motion.needs_frame());
        motion.update(&doc(&[text("a"), text("b"), text("c")].join(",")), 0.0);
        motion.layout("a", Rect::new(0.0, 0.0, 10.0, 10.0));
        motion.press("a", true);
        motion.select("b", true);
        assert!(motion.needs_frame());
        let t = settle(&mut motion, 0.0, 10.0);
        assert!(t < 10.0);
        let resting = motion.tick(t + 1.0);
        assert!(!resting.needs_frame);
        assert_eq!(resting.nodes, motion.tick(t + 2.0).nodes);
        let a = resting.get("a").unwrap();
        assert_eq!(a.press, 1.0);
        assert!(
            (a.corner_radius - 5.0).abs() < 1e-9,
            "clamped to the bounds"
        );
        let b = resting.get("b").unwrap();
        assert_eq!(
            (b.selected, b.selected_color, b.corner_radius),
            (1.0, 1.0, 28.0)
        );
    }

    #[test]
    fn readded_during_exit_comes_back_from_where_it_is() {
        let mut motion = TileMotion::default();
        let both = doc(&[text("a"), text("b")].join(","));
        motion.update(&both, 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&text("b")), t);
        let mid = motion.tick(t + 0.04).get("a").cloned().unwrap();
        assert!(mid.exiting && mid.opacity < 1.0);

        let report = motion.update(&both, t + 0.04);
        assert_eq!(report.entered, vec!["a".to_string()]);
        let back = motion.tick(t + 0.04);
        assert_eq!(back.nodes.iter().filter(|n| n.id == "a").count(), 1);
        let a = back.get("a").unwrap();
        assert!(!a.exiting && !a.waiting);
        assert_eq!((a.opacity, a.scale), (mid.opacity, mid.scale));
        let end = settle(&mut motion, t + 0.04, 10.0);
        let frame = motion.tick(end);
        let ids: Vec<&str> = frame.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["page", "a", "b"]);
        let a = frame.get("a").unwrap();
        assert_eq!((a.opacity, a.scale, a.content_opacity), (1.0, 1.0, 1.0));
    }

    #[test]
    fn instant_changes_cross_fade_and_values_report_as_animated() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&bar("v", r#""label":"A","value":1"#)), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        let report = motion.update(&doc(&bar("v", r#""label":"B","value":2"#)), t);
        assert_eq!(report.animated, vec![("v".into(), "value".into())]);
        assert_eq!(report.instant, vec![("v".into(), "label".into())]);
        assert_eq!(
            motion
                .previous("v")
                .unwrap()
                .props
                .get("label")
                .and_then(Json::as_str),
            Some("A")
        );
        let v = motion.tick(t + DT).get("v").cloned().unwrap();
        assert!(v.swap > 0.0 && v.swap < 1.0);
        let value = v.value("value").unwrap();
        assert!(value.value > 1.0 && value.value < 2.0 && value.velocity > 0.0);
    }

    #[test]
    fn same_calls_same_frames() {
        let run = |policy: MotionPolicy| {
            let mut motion = pinned(MotionScheme::expressive());
            motion.set_policy(policy);
            motion.set_emphasis("b", Emphasis::High);
            motion.update(
                &doc(&[text("a"), text("b"), bar("p", r#""percent":3"#)].join(",")),
                0.0,
            );
            motion.layout("a", Rect::new(0.0, 0.0, 10.0, 10.0));
            let mut frames = Vec::new();
            for step in 1..120 {
                if step == 30 {
                    motion.update(
                        &doc(&[text("b"), bar("p", r#""percent":60"#)].join(",")),
                        0.25,
                    );
                    motion.layout("b", Rect::new(200.0, 0.0, 10.0, 10.0));
                }
                if step == 60 {
                    motion.update(
                        &doc(&[text("b"), bar("p", r#""percent":100"#)].join(",")),
                        0.5,
                    );
                    motion.set_paused(step % 2 == 0);
                }
                frames.push(motion.tick(step as f64 / 60.0));
            }
            frames
        };
        for policy in [MotionPolicy::Full, MotionPolicy::Reduced, MotionPolicy::Off] {
            assert_eq!(run(policy), run(policy));
        }
    }

    #[test]
    fn document_motion_and_emphasis_drive_the_springs() {
        assert_eq!(scheme_for("Expressive"), Some(MotionScheme::expressive()));
        assert_eq!(scheme_for("calm"), Some(MotionScheme::calm()));
        assert_eq!(scheme_for("standard"), Some(MotionScheme::standard()));
        assert_eq!(scheme_for("wild"), None);
        assert_eq!(scheme_of(Motion::Calm), MotionScheme::calm());

        let mut d = doc(&[text("a"), text("b")].join(","));
        d.motion = Motion::Expressive;
        d.root.children[0].emphasis = Emphasis::High;
        d.root.children[1].emphasis = Emphasis::Low;

        let mut motion = TileMotion::new(MotionScheme::standard());
        motion.update(&d, 0.0);
        assert_eq!(motion.scheme(), MotionScheme::expressive());
        let frame = motion.tick(0.0);
        assert!((frame.get("a").unwrap().translate.y - ENTRANCE_RISE_HIGH).abs() < 1e-9);
        // Entrances never overshoot visibly; low emphasis not at all.
        let mut t = 0.0;
        for _ in 0..600 {
            t += DT;
            let frame = motion.tick(t);
            assert!(frame.get("b").unwrap().entrance <= 1.0 + 1e-9);
            assert!(frame.get("a").unwrap().scale <= 1.0 + 1e-4);
        }

        // A pinned scheme and host overrides win over the document.
        let mut pinned = TileMotion::new(MotionScheme::calm());
        pinned.set_follow_document_motion(false);
        pinned.set_emphasis("a", Emphasis::Normal);
        pinned.update(&d, 0.0);
        assert_eq!(pinned.scheme(), MotionScheme::calm());
        let a = pinned.tick(0.0).get("a").cloned().unwrap();
        assert!((a.translate.y - ENTRANCE_RISE).abs() < 1e-9);
    }

    fn finite(frame: &MotionFrame) -> bool {
        let rect = |r: &Rect| [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
        frame.time.is_finite()
            && frame.nodes.iter().all(|n| {
                n.bounds.as_ref().is_none_or(rect)
                    && n.layout.as_ref().is_none_or(rect)
                    && n.moved_from.as_ref().is_none_or(rect)
                    && rect(&n.bounds_velocity)
                    && [
                        n.flip.translate_x,
                        n.flip.translate_y,
                        n.flip.scale_x,
                        n.flip.scale_y,
                        n.translate.x,
                        n.translate.y,
                        n.scale,
                        n.opacity,
                        n.content_opacity,
                        n.corner_radius,
                        n.press,
                        n.press_scale.x,
                        n.press_scale.y,
                        n.press_size.x,
                        n.press_size.y,
                        n.selected,
                        n.selected_color,
                        n.entrance,
                        n.swap,
                        n.crossfade,
                        n.highlight,
                        n.wave_amplitude,
                        n.wave_phase,
                    ]
                    .iter()
                    .all(|v| v.is_finite())
                    && n.values.iter().all(|v| {
                        v.value.is_finite() && v.velocity.is_finite() && v.target.is_finite()
                    })
            })
    }

    #[test]
    fn policy_switch_mid_flight_starts_pending_and_finishes_exits() {
        let tiles = [text("a"), text("b"), text("c"), text("d")].join(",");
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles), 0.0);
        let frame = motion.tick(DT);
        assert!(frame.get("d").unwrap().waiting);
        motion.set_policy(MotionPolicy::Off);
        assert!(!motion.needs_frame(), "nothing left to do without a tick");
        let frame = motion.tick(DT);
        for n in frame.nodes.iter().filter(|n| n.id != "page") {
            assert!(!n.waiting && !n.entering);
            assert_eq!((n.opacity, n.content_opacity, n.scale), (1.0, 1.0, 1.0));
        }

        // Reduced starts the pending tiles now, as one fade.
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles), 0.0);
        motion.tick(DT);
        motion.set_policy(MotionPolicy::Reduced);
        let frame = motion.tick(DT);
        for n in frame.nodes.iter().filter(|n| n.id != "page") {
            assert!(!n.waiting);
            assert_eq!((n.scale, n.translate.y), (1.0, 0.0));
        }

        // An exit under full motion ends at once when motion is switched off.
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&text("b")), t);
        motion.tick(t + 0.03);
        motion.set_policy(MotionPolicy::Off);
        assert!(motion.node("a").is_none());
        assert!(!motion.needs_frame());

        // Switching to reduced mid-exit keeps the size and keeps fading.
        let mut motion = TileMotion::default();
        motion.update(&doc(&tiles), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(&text("b")), t);
        let shrinking = motion.tick(t + 0.03).get("a").cloned().unwrap();
        assert!(shrinking.scale < 1.0);
        motion.set_policy(MotionPolicy::Reduced);
        let a = motion.tick(t + 0.03).get("a").cloned().unwrap();
        assert_eq!(a.scale, 1.0);
        assert_eq!(a.opacity, shrinking.opacity);
        let a = motion.tick(t + 0.03 + DT).get("a").cloned().unwrap();
        assert!(a.exiting && a.scale == 1.0 && a.opacity < shrinking.opacity);
    }

    #[test]
    fn stopped_progress_at_full_is_not_done() {
        let node = |props: &str| {
            doc(&bar("p", props))
                .root
                .children
                .into_iter()
                .next()
                .unwrap()
        };
        let failed = progress_status(&node(r#""progress":1.0,"state":"failed""#));
        assert!(failed.stopped && !failed.done && !failed.active());
        let cancelled = progress_status(&node(r#""percent":100,"status":"cancelled""#));
        assert!(cancelled.stopped && !cancelled.done);
        let running = progress_status(&node(r#""percent":40"#));
        assert_eq!(running.prop, Some("percent"));
        assert_eq!(running.fraction, Some(0.4));
        assert!(running.monotonic);

        let mut motion = TileMotion::default();
        motion.update(&doc(&bar("p", r#""progress":0.5,"state":"running""#)), 0.0);
        let t = 1.0;
        motion.tick(t);
        let report = motion.update(&doc(&bar("p", r#""progress":1.0,"state":"error""#)), t);
        assert!(report.finished.is_empty());
        let mut time = t;
        while motion.needs_frame() && time < t + 10.0 {
            time += DT;
            let p = motion.tick(time).get("p").cloned().unwrap();
            assert!(p.scale <= 1.0, "no completion pop");
        }
        assert_eq!(motion.tick(time).get("p").unwrap().wave_amplitude, 0.0);
    }

    #[test]
    fn desktop_progress_completes_at_one() {
        let desktop = |value: f64| {
            parse_document(&format!(
                r#"{{"version":"1.0","document_id":"agent","revision":1,"profile":"desktop",
                "root":{{"id":"tile","type":"column","props":{{}},"children":[
                  {{"id":"tests","type":"progress","props":{{"label":"Tests","value":{value}}}}},
                  {{"id":"cpu","type":"meter","props":{{"label":"CPU","value":{value},"min":0,"max":1}}}}]}}}}"#
            ))
            .unwrap()
        };
        let running = desktop(0.4);
        running.validate().unwrap();
        let status = progress_status(running.node("tests").unwrap());
        assert!(status.progress_like && status.active() && status.monotonic);
        let cpu = progress_status(running.node("cpu").unwrap());
        assert!(cpu.progress_like && !cpu.monotonic, "a meter may fall");

        let mut motion = TileMotion::default();
        motion.update(&running, 0.0);
        assert_eq!(motion.tick(2.0).get("tests").unwrap().wave_amplitude, 0.0);
        motion.update(&desktop(0.6), 2.0);
        assert!(motion.tick(2.8).get("tests").unwrap().wave_amplitude > 0.9);
        let done = desktop(1.0);
        done.validate().unwrap();
        let report = motion.update(&done, 2.8);
        assert_eq!(
            report.finished,
            vec!["tests".to_string(), "cpu".to_string()]
        );
        let end = settle(&mut motion, 2.8, 10.0);
        assert!(!motion.needs_frame());
        assert_eq!(motion.tick(end).get("tests").unwrap().wave_amplitude, 0.0);

        // A meter's range comes from its min/max props (default 0..100).
        let meter = |props: &str| {
            let d = parse_document(&format!(
                r#"{{"version":"1.0","document_id":"m","revision":1,"profile":"desktop",
                "root":{{"id":"tile","type":"column","props":{{}},"children":[
                  {{"id":"m","type":"meter","props":{{"label":"Disk",{props}}}}}]}}}}"#
            ))
            .unwrap();
            progress_status(d.node("m").unwrap())
        };
        assert!(!meter(r#""value":1"#).done);
        assert!(meter(r#""value":100"#).done);
        assert!(meter(r#""value":5,"min":0,"max":5"#).done);
    }

    #[test]
    fn time_never_moves_backwards_and_bad_now_is_ignored() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&[text("a"), text("b")].join(",")), f64::NAN);
        let first = motion.tick(f64::INFINITY);
        assert_eq!(first.time, 0.0);
        motion.tick(0.0);
        let at = motion.tick(0.2);
        assert_eq!(motion.tick(0.1), at, "an earlier now changes nothing");
        assert_eq!(motion.tick(f64::NAN), at);
        assert_eq!(motion.tick(f64::NEG_INFINITY), at);
        motion.update(&doc(&text("a")), 0.05);
        let later = motion.tick(0.2);
        assert_eq!(later.time, 0.2);
        assert!(later.get("b").unwrap().exiting);
        assert!(finite(&later));

        // Schedules made before the first time count from it.
        let mut late = TileMotion::default();
        late.update(&doc(&[text("a"), text("b")].join(",")), f64::NAN);
        late.tick(100.0);
        assert!((start_at(&late, "b") - (100.0 + STAGGER_STEP)).abs() < 1e-9);
        assert!(late.tick(100.0).get("b").unwrap().waiting);
    }

    #[test]
    fn scheme_and_corners_change_mid_animation() {
        let mut motion = pinned(MotionScheme::expressive());
        motion.update(&doc(&text("a")), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.press("a", true);
        let before = motion.tick(t + 0.02).get("a").cloned().unwrap();
        motion.set_scheme(MotionScheme::calm());
        let same = motion.tick(t + 0.02).get("a").cloned().unwrap();
        assert_eq!(before, same, "a scheme swap does not jump");
        let next = motion.tick(t + 0.03).get("a").cloned().unwrap();
        assert!(next.press > same.press);

        motion.set_corners(CornerRadii {
            rest: 40.0,
            pressed: 20.0,
            selected: 60.0,
        });
        let now = motion.tick(t + 0.03).get("a").cloned().unwrap();
        assert!(now.corner_radius > 20.0 && now.corner_radius < 40.0);
        motion.set_corners(CornerRadii {
            rest: f64::NAN,
            pressed: f64::INFINITY,
            selected: -5.0,
        });
        let end = settle(&mut motion, t + 0.03, 10.0);
        let a = motion.tick(end).get("a").cloned().unwrap();
        assert_eq!(a.corner_radius, CornerRadii::default().pressed);
        motion.select("a", true);
        motion.press("a", false);
        let end = settle(&mut motion, end, 10.0);
        assert_eq!(motion.tick(end).get("a").unwrap().corner_radius, 0.0);
    }

    #[test]
    fn extreme_input_stays_finite() {
        let mut motion = TileMotion::default();
        let wild = bar(
            "p",
            r#""progress":1e308,"min":-1e308,"max":1e308,"value":-1e308"#,
        );
        motion.update(&doc(&[wild, text("a")].join(",")), 0.0);
        assert!(!motion.layout("a", Rect::new(0.0, 0.0, -10.0, 10.0)));
        assert!(!motion.layout("a", Rect::new(f64::MAX, 0.0, 10.0, 10.0)));
        assert!(!motion.layout("a", Rect::new(0.0, 0.0, f64::MAX, f64::MAX)));
        assert!(!motion.layout("a", Rect::new(f64::NAN, 0.0, 10.0, 10.0)));
        assert!(motion.layout("a", Rect::new(-COORD_LIMIT, 0.0, COORD_LIMIT, 0.0)));
        assert!(motion.layout("a", Rect::new(COORD_LIMIT, COORD_LIMIT, 0.0, COORD_LIMIT)));
        assert!(motion.layout("p", Rect::new(0.0, 0.0, 1e-300, 1e-300)));
        assert!(motion.layout("p", Rect::new(COORD_LIMIT, 0.0, COORD_LIMIT, 1.0)));
        assert!(finite(&motion.tick(0.01)));
        motion.update(
            &doc(&[bar("p", r#""progress":-1e308,"value":1e308"#), text("a")].join(",")),
            0.02,
        );
        assert!(finite(&motion.tick(0.03)));
        motion.set_policy(MotionPolicy::Reduced);
        assert!(motion.layout("a", Rect::new(-COORD_LIMIT, -COORD_LIMIT, 0.0, 0.0)));
        assert!(finite(&motion.tick(0.04)));
        assert!(finite(&motion.tick(1e300)));
        assert!(finite(&motion.tick(f64::MAX)));
        let p = motion.tick(f64::MAX).get("p").cloned().unwrap();
        assert!(p.value("value").unwrap().target <= VALUE_LIMIT);
        assert!(pop_velocity(&MotionScheme::expressive().spatial_fast).is_finite());
    }

    #[test]
    fn a_new_root_is_instant_and_entering_covers_content() {
        let mut motion = TileMotion::default();
        motion.update(&doc(&text("a")), 0.0);
        let mut t = 0.0;
        while motion.needs_frame() {
            t += DT;
            let frame = motion.tick(t);
            let a = frame.get("a").unwrap();
            if a.content_opacity < 1.0 {
                assert!(a.entering, "content still fading in at {t}");
            }
        }
        let other = parse_document(
            r#"{"version":"1.0","document_id":"d","revision":2,
            "root":{"id":"page2","type":"watch_page","props":{},"children":[
              {"id":"a","type":"watch_text","props":{"content":"a"}}]}}"#,
        )
        .unwrap();
        let report = motion.update(&other, t);
        assert_eq!(report.exited, vec!["page".to_string()]);
        let frame = motion.tick(t);
        assert!(frame.get("page").is_none(), "the old root goes at once");
        let root = frame.get("page2").unwrap();
        assert!(!root.entering && root.opacity == 1.0);
        assert!(!motion.needs_frame());
    }

    #[test]
    fn exits_and_overrides_are_bounded() {
        let group = |prefix: &str| -> Vec<String> {
            (0..50).map(|i| text(&format!("{prefix}{i:02}"))).collect()
        };
        let (older, newer) = (group("old"), group("new"));
        let mut motion = TileMotion::default();
        motion.update(
            &doc(&[older.clone(), newer.clone()].concat().join(",")),
            0.0,
        );
        motion.tick(10.0);
        motion.update(&doc(&newer.join(",")), 10.0);
        motion.tick(10.01);
        motion.update(&doc(""), 10.01);
        let exiting: Vec<&String> = motion
            .nodes
            .iter()
            .filter(|(_, s)| s.exiting)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(exiting.len(), MAX_EXITING);
        assert_eq!(
            exiting.iter().filter(|id| id.starts_with("new")).count(),
            50
        );
        assert_eq!(motion.nodes.len(), motion.order.len());

        for i in 0..1000 {
            motion.set_emphasis(&format!("ghost{i}"), Emphasis::High);
        }
        assert!(motion.emphasis.len() <= MAX_EMPHASIS_OVERRIDES);

        // An override is forgotten when its node is dropped.
        let mut motion = TileMotion::default();
        motion.set_emphasis("a", Emphasis::High);
        motion.update(&doc(&text("a")), 0.0);
        let t = settle(&mut motion, 0.0, 10.0);
        motion.update(&doc(""), t);
        let t = settle(&mut motion, t, 10.0);
        assert!(motion.node("a").is_none() && motion.emphasis.is_empty());
        motion.update(&doc(&text("a")), t);
        let a = motion.tick(t).get("a").cloned().unwrap();
        assert!((a.translate.y - ENTRANCE_RISE).abs() < 1e-9);
    }

    #[test]
    fn one_big_tick_matches_many_small_ones() {
        let all = tiles(8).join(",");
        let mut motion = TileMotion::default();
        motion.update(&doc(&all), 0.0);
        let frame = motion.tick(5.0);
        for n in frame.nodes.iter() {
            assert!(!n.waiting && !n.entering, "{} after one tick", n.id);
            assert_eq!(n.opacity, 1.0);
        }
        assert!(!frame.needs_frame);

        // Starts land at their exact time, whatever the step size.
        let mut fine = TileMotion::default();
        fine.update(&doc(&all), 0.0);
        let mut t = 0.0;
        while t < 0.1 {
            t += 1.0 / 240.0;
            fine.tick(t);
        }
        let mut coarse = TileMotion::default();
        coarse.update(&doc(&all), 0.0);
        let (a, b) = (fine.tick(t), coarse.tick(t));
        for (x, y) in a.nodes.iter().zip(&b.nodes) {
            assert_eq!(x.waiting, y.waiting);
            assert!((x.entrance - y.entrance).abs() < 1e-9, "{}", x.id);
            assert!((x.opacity - y.opacity).abs() < 1e-9, "{}", x.id);
        }
    }
}
