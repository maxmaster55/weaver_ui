//! Text inputs: typing, limits, submitting.

use weaver_genui::prelude::*;

fn search() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(
                Node::new("q", "input")
                    .prop("label", "Search")
                    .prop("placeholder", "Service name")
                    .prop("max_length", 5)
                    .on_press(Action::command_with(
                        "search",
                        Json::object().with("scope", "all"),
                    )),
            )
            .child(Node::new("go", "button").prop("label", "Go")),
    )
}

fn value(doc: &Document) -> &str {
    doc.node("q").unwrap().str_prop("value").unwrap_or("")
}

fn typed(doc: &mut Document, focus: &mut Focus, text: &str) {
    for c in text.chars() {
        let key = Key::from_dom(&c.to_string(), false).unwrap();
        focus.key(doc, key).unwrap();
    }
}

#[test]
fn typing_appends_and_stops_at_max_length() {
    let mut doc = search();
    doc.validate().unwrap();
    let mut focus = Focus::new();
    focus.key(&mut doc, Key::Tab).unwrap();
    assert_eq!(focus.get(), Some("q"));
    typed(&mut doc, &mut focus, "a b");
    assert_eq!(value(&doc), "a b");
    typed(&mut doc, &mut focus, "cdef");
    assert_eq!(value(&doc), "a bcd", "capped at max_length 5");
    assert_eq!(
        focus.key(&mut doc, Key::Char('x')).unwrap(),
        Activation::None
    );
}

#[test]
fn backspace_deletes_and_stops_when_empty() {
    let mut doc = search();
    let mut focus = Focus::new();
    focus.set("q");
    typed(&mut doc, &mut focus, "hé");
    focus.key(&mut doc, Key::Backspace).unwrap();
    assert_eq!(value(&doc), "h");
    focus.key(&mut doc, Key::Backspace).unwrap();
    let revision = doc.revision;
    assert_eq!(
        focus.key(&mut doc, Key::Backspace).unwrap(),
        Activation::None
    );
    assert_eq!(doc.revision, revision);
}

#[test]
fn enter_submits_the_text_with_the_command() {
    let mut doc = search();
    let mut focus = Focus::new();
    focus.set("q");
    typed(&mut doc, &mut focus, "api");
    match focus.key(&mut doc, Key::Enter).unwrap() {
        Activation::Command { command_id, args } => {
            assert_eq!(command_id, "search");
            let args = args.unwrap();
            assert_eq!(args.get("value").and_then(Json::as_str), Some("api"));
            assert_eq!(args.get("scope").and_then(Json::as_str), Some("all"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn inputs_validate_length_and_type_and_accept_set_value() {
    let input = |value: Json| {
        Document::new(
            "d",
            Node::new("q", "input")
                .prop("label", "Q")
                .prop("max_length", 3)
                .prop("value", value),
        )
    };
    assert!(input("abc".into()).validate().is_ok());
    assert!(input("abcd".into()).validate().is_err());
    assert!(input(4.into()).validate().is_err());
    let mut doc = input("".into());
    doc.set_value("q", "xy").unwrap();
    assert_eq!(doc.node("q").unwrap().str_prop("value"), Some("xy"));
    assert!(
        doc.set_value("q", "wxyz").is_err(),
        "set_value honours max_length"
    );
}

#[test]
fn bound_inputs_ignore_typing() {
    let mut doc = Document::new(
        "d",
        Node::new("q", "input")
            .prop("label", "Q")
            .bind("value", "app.query"),
    );
    let mut focus = Focus::new();
    focus.set("q");
    assert_eq!(
        focus.key(&mut doc, Key::Char('a')).unwrap(),
        Activation::None
    );
}

#[test]
fn dom_keys_map_printable_characters() {
    assert_eq!(Key::from_dom("a", false), Some(Key::Char('a')));
    assert_eq!(Key::from_dom("É", true), Some(Key::Char('É')));
    assert_eq!(Key::from_dom("Backspace", false), Some(Key::Backspace));
    assert_eq!(Key::from_dom("Shift", true), None);
    assert_eq!(Key::from_dom("F5", false), None);
}

#[test]
fn inputs_are_in_the_prompt() {
    assert!(Catalog::standard()
        .prompt()
        .contains("- input (leaf): label*, value, placeholder, max_length, secret."));
}

#[test]
fn pressing_an_input_does_not_submit_it() {
    let mut doc = search();
    assert_eq!(doc.press("q").unwrap(), Activation::None);
}
