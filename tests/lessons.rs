//! The example lessons validate, have no formula errors, and play through.

use weaver_genui::prelude::*;

fn lesson(name: &str) -> Document {
    let path = format!(
        "{}/examples/lessons/{name}.wui.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let doc = Document::from_json(&std::fs::read_to_string(path).unwrap()).unwrap();
    doc.validate().unwrap();
    assert!(
        doc.logic_errors().is_empty(),
        "{name}: {:?}",
        doc.logic_errors()
    );
    doc
}

#[test]
fn every_example_lesson_is_clean() {
    for name in ["channel", "wave", "sort", "quiz"] {
        let doc = lesson(name);
        assert!(doc.has_formulas(), "{name}");
    }
}

#[test]
fn stepping_bubble_sort_sorts_the_list() {
    let mut doc = lesson("sort");
    for _ in 0..40 {
        doc.press("step").unwrap();
    }
    assert_eq!(
        doc.eval("arr").unwrap(),
        "[1, 2, 3, 4, 5, 8]".parse::<Json>().unwrap()
    );
    assert_eq!(doc.eval("pass").unwrap(), Json::from(5));
    assert!(doc
        .eval("note")
        .unwrap()
        .as_str()
        .unwrap()
        .starts_with("Sorted after"));

    // Play runs the same steps on a timer and stops by itself.
    doc.press("shuffle").unwrap();
    doc.press("play").unwrap();
    for _ in 0..40 {
        doc.tick(700.0).unwrap();
    }
    assert_eq!(
        doc.eval("arr").unwrap(),
        "[1, 2, 3, 4, 5, 8]".parse::<Json>().unwrap()
    );
    assert_eq!(doc.eval("playing").unwrap(), Json::Bool(false));
}

#[test]
fn the_quiz_checks_answers_and_keeps_score() {
    let mut doc = lesson("quiz");
    assert!(doc.resolved_node("verdict").is_none());
    doc.set_value("pick", "O(n²)").unwrap();
    doc.press("check").unwrap();
    assert_eq!(doc.eval("score").unwrap(), Json::from(1));
    let verdict = doc.resolved_node("verdict").unwrap();
    assert_eq!(verdict.str_prop("label"), Some("Right!"));

    doc.press("next").unwrap();
    doc.set_value("pick", "O(n)").unwrap();
    doc.press("check").unwrap();
    assert_eq!(doc.eval("score").unwrap(), Json::from(1));
    assert_eq!(
        doc.resolved_node("verdict").unwrap().str_prop("label"),
        Some("Not quite: it is O(1)")
    );
}
