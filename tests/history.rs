//! Undo and redo with `History`.

use weaver_genui::prelude::*;

fn title(doc: &Document) -> &str {
    doc.node("t").unwrap().str_prop("title").unwrap()
}

fn doc() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(Node::new("t", "header").prop("title", "a"))
            .child(
                Node::new("name", "input")
                    .prop("label", "Name")
                    .prop("value", ""),
            ),
    )
}

fn rename(history: &mut History, doc: &mut Document, to: &str) {
    history
        .apply(doc, doc.patch("rename").set("t", "title", to))
        .unwrap();
}

#[test]
fn undo_and_redo_walk_the_steps() {
    let (mut doc, mut history) = (doc(), History::new());
    assert!(!history.can_undo());
    rename(&mut history, &mut doc, "b");
    rename(&mut history, &mut doc, "c");
    assert!(history.undo(&mut doc).unwrap().is_some());
    assert_eq!(title(&doc), "b");
    history.undo(&mut doc).unwrap();
    assert_eq!(title(&doc), "a");
    assert!(history.undo(&mut doc).unwrap().is_none());
    history.redo(&mut doc).unwrap();
    history.redo(&mut doc).unwrap();
    assert_eq!(title(&doc), "c");
    assert!(!history.can_redo());
    // Undo moves the revision forward: 1 + 2 edits + 2 undos + 2 redos.
    assert_eq!(doc.revision, 7);
}

#[test]
fn a_new_edit_clears_redo() {
    let (mut doc, mut history) = (doc(), History::new());
    rename(&mut history, &mut doc, "b");
    history.undo(&mut doc).unwrap();
    rename(&mut history, &mut doc, "x");
    assert!(!history.can_redo());
}

#[test]
fn failed_and_empty_edits_record_nothing() {
    let (mut doc, mut history) = (doc(), History::new());
    let patch = doc.patch("bad").remove_node("page");
    let bad = history.apply(&mut doc, patch);
    assert!(bad.is_err());
    history.edit(&mut doc, |_| ());
    assert!(!history.can_undo());
}

#[test]
fn grouped_typing_undoes_as_one_step() {
    let (mut doc, mut history) = (doc(), History::new());
    let mut focus = Focus::new();
    focus.set("name");
    for c in "hey".chars() {
        history
            .edit_grouped(&mut doc, "name", |doc| focus.key(doc, Key::Char(c)))
            .unwrap();
    }
    rename(&mut history, &mut doc, "b");
    history
        .edit_grouped(&mut doc, "name", |doc| focus.key(doc, Key::Char('!')))
        .unwrap();
    let value = |doc: &Document| {
        doc.node("name")
            .unwrap()
            .str_prop("value")
            .unwrap()
            .to_owned()
    };
    assert_eq!(value(&doc), "hey!");
    history.undo(&mut doc).unwrap();
    assert_eq!(value(&doc), "hey", "the rename broke the group");
    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(value(&doc), "");
    assert!(!history.can_undo());
}

#[test]
fn the_limit_drops_the_oldest_steps() {
    let (mut doc, mut history) = (doc(), History::with_limit(2));
    for to in ["b", "c", "d"] {
        rename(&mut history, &mut doc, to);
    }
    while history.undo(&mut doc).unwrap().is_some() {}
    assert_eq!(title(&doc), "b");
}
