//! Teaching guidance for agents: when a request calls for an interactive
//! lesson instead of a status window, which lesson pattern fits, worked
//! examples of each, and feedback on the lessons agents write.

use serde_json::{json, Value};
use weaver_genui::Document;

/// How to decide between showing and teaching, and how to build a lesson.
pub const DESIGN: &str = r#"SHOW or TEACH? Decide before you open a window.
- SHOW (agent tiles, no state): you report your own work. Progress, a plan, a diff to approve, a dashboard. The user watches.
- TEACH (a lesson: a document with "state"): the user wants to understand something. They say explain, how does X work, what is/what does X mean, why, what happens if, what is the difference between, visualize, help me learn, quiz me, or they are puzzled by a behaviour (why does my channel block, why is this O(n^2)). The user does, and learns from cause and effect.
- Make it interactive only when the insight comes from changing something and watching the result. A single fact, a definition or a one-line fix needs no window: answer in text.

HOW: pick one pattern, name its inputs and outputs, then write the document.
1. EXPLORER: "what does <parameter> do to <result>?" (a formula, physics, interest rates, learning rate, a CSS property, a hash table's load factor).
   state = the 1-3 inputs. Each input is a slider/stepper/toggle bound "=input". Outputs are chart/value/progress/arc_meter props computed by formulas; fix chart min/max. A label names the regime the user is in ("A big amplitude: ...").
2. SIMULATION: "what happens when ...?" for a system with limits or time (queues, channels, caches, locks, rate limits, TCP windows, an epidemic).
   state = the system (lists, counters) plus playing. Buttons are the user's actions on it (send, receive, add load); each is an update whose if/else shows what succeeds, blocks or fails. Highlight the part that is full or blocked with "emphasis". Add a timer only for time passing.
3. STEP-THROUGH: "how does <algorithm or process> work?" (sorting, binary search, recursion, Dijkstra, a TLS handshake, git rebase).
   state = the data plus the position (index, pass, phase). Step = one update that does exactly one step; Play = a timer gated by "playing" that runs the same step; Reset or Shuffle. Draw the data (bar chart, list, cards), mark the active item, and say what this step did and why.
4. QUIZ: "test me", or after you explained something.
   state = parallel lists (questions, options, answers, why) plus i, pick, checked, score. A choice binds items "=options[i]" and selected "=pick"; Check, Next and Start over buttons show and hide with "visible" formulas.
5. COMPARE: "A vs B" (LRU vs FIFO, mutex vs channel). A choice or tabs bound "=mode", and formulas that branch on mode == 'A'. Usually inside an explorer or simulation.

Rules for every lesson:
- One idea. 6-15 nodes. A header that asks the question the lesson answers.
- Use the user's own numbers and names (their capacity, their array, their function) when they come from their code.
- Start in an interesting state, not an empty one, and keep a one-line label bound to a note in state that reacts to every action.
- Every input the user can change must be state that some formula reads; every button needs an update action.
- After opening, tell the user in your reply what to try first ("press Send twice, then Receive").
- The window runs the lesson by itself: do not patch it while the user plays.

genui_open_window answers with "hints" when a lesson misses one of these: fix them with genui_set_document."#;

/// The installed example lessons, one per pattern.
pub fn examples() -> Value {
    let doc = |text: &str| serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    json!([
        {
            "pattern": "explorer",
            "use_when": "what does a parameter do to a result",
            "document": doc(include_str!("../../../examples/lessons/wave.wui.json")),
        },
        {
            "pattern": "simulation",
            "use_when": "what happens in a system with limits, when the user acts on it",
            "document": doc(include_str!("../../../examples/lessons/channel.wui.json")),
        },
        {
            "pattern": "step-through",
            "use_when": "how an algorithm or process works, one step at a time",
            "document": doc(include_str!("../../../examples/lessons/sort.wui.json")),
        },
        {
            "pattern": "quiz",
            "use_when": "check what the user understood",
            "document": doc(include_str!("../../../examples/lessons/quiz.wui.json")),
        },
    ])
}

/// Types and features only lessons have. A tiles document that uses them
/// was meant to be a lesson.
const LESSON_TYPES: [&str; 10] = [
    "page",
    "card",
    "header",
    "label",
    "slider",
    "stepper",
    "choice",
    "tabs",
    "arc_meter",
    "icon",
];

fn looks_interactive(node: &Value) -> bool {
    let typ = node.get("type").and_then(Value::as_str).unwrap_or("");
    let formula = node
        .get("bind")
        .and_then(Value::as_object)
        .is_some_and(|b| {
            b.values()
                .any(|v| v.as_str().is_some_and(|s| s.starts_with('=')))
        });
    let update = node
        .get("actions")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|a| a["action"]["kind"] == "update"));
    LESSON_TYPES.contains(&typ)
        || formula
        || update
        || node
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|c| c.iter().any(looks_interactive))
}

/// When a document without state failed the tiles check but uses lesson
/// components, formulas or update actions, the fix the agent needs.
pub fn missing_state(doc: &Value) -> Option<&'static str> {
    let root = doc.get("root")?;
    looks_interactive(root).then_some(
        "This looks like an interactive lesson (it uses lesson components, \"=formulas\" or update actions), \
         but the document has no \"state\". Add \"state\": {name: initial value, ...} for every value the \
         user changes, and build it from the lesson components (see \"lessons\" and \"lesson_design\" in genui_catalog).",
    )
}

/// Advice for a lesson the agent just opened, if any.
pub fn hints(doc: &Document) -> Option<Value> {
    let hints = doc.hints();
    (!hints.is_empty()).then(|| json!(hints))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_is_a_clean_lesson() {
        for example in examples().as_array().unwrap() {
            let text = example["document"].to_string();
            let doc = crate::check_document(&text).unwrap();
            assert!(hints(&doc).is_none(), "{}", example["pattern"]);
        }
    }

    #[test]
    fn a_slider_without_state_is_explained() {
        let doc = json!({ "root": { "id": "p", "type": "column", "children": [
            { "id": "a", "type": "slider", "props": { "label": "A" }, "bind": { "value": "=a" } }
        ] } });
        assert!(missing_state(&doc).is_some());
        let tiles = json!({ "root": { "id": "p", "type": "column", "children": [
            { "id": "t", "type": "heading", "props": { "text": "Hi" } }
        ] } });
        assert!(missing_state(&tiles).is_none());
    }
}
