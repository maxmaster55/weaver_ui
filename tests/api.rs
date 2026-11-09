use weaver_genui::prelude::*;

fn controls() -> Document {
    Document::new(
        "controls",
        Node::new("page", "page")
            .child(Node::new("wifi", "toggle").prop("value", false))
            .child(
                Node::new("volume", "slider")
                    .prop("min", 0)
                    .prop("max", 10)
                    .prop("value", 3),
            )
            .child(Node::new("view", "choice").prop("items", vec!["Day", "Week", "Month"]))
            .child(
                Node::new("restart", "button")
                    .prop("label", "Restart")
                    .on_press(Action::command_with(
                        "service.restart",
                        Json::object().with("name", "api"),
                    )),
            ),
    )
}

#[test]
fn built_documents_validate_and_round_trip_through_json() {
    let doc = controls();
    doc.validate().unwrap();
    let again = Document::from_json(&doc.to_json()).unwrap();
    assert_eq!(again, doc);
}

#[test]
fn toggles_sliders_and_choices_change_through_patches() {
    let mut doc = controls();
    assert_eq!(doc.press("wifi").unwrap(), Activation::Changed);
    assert_eq!(
        doc.node("wifi").unwrap().get("value"),
        Some(&Json::Bool(true))
    );

    doc.set_value("volume", 42).unwrap();
    assert_eq!(doc.node("volume").unwrap().num_prop("value"), Some(10.0));

    doc.press("view").unwrap();
    assert_eq!(doc.node("view").unwrap().str_prop("selected"), Some("Week"));
    assert!(doc.set_value("view", "Year").is_err());

    assert_eq!(doc.revision, 4);
}

#[test]
fn buttons_report_commands_instead_of_running_code() {
    let mut doc = controls();
    let before = doc.clone();
    match doc.press("restart").unwrap() {
        Activation::Command { command_id, args } => {
            assert_eq!(command_id, "service.restart");
            assert_eq!(
                args.unwrap().get("name").and_then(Json::as_str),
                Some("api")
            );
        }
        other => panic!("expected a command, got {other:?}"),
    }
    assert_eq!(doc, before);
}

#[test]
fn bound_values_cannot_be_changed_locally() {
    let mut doc = Document::new(
        "bound",
        Node::new("volume", "slider").bind("value", "audio.volume"),
    );
    assert!(doc.set_value("volume", 0.5).is_err());
}

#[test]
fn failed_patches_leave_the_document_untouched() {
    let mut doc = controls();
    let before = doc.clone();
    let patch = doc.patch("bad").set("wifi", "value", true).append(
        "restart",
        Node::new("x", "label").prop("content", "leaf has no children"),
    );
    assert!(doc.apply(patch).is_err());
    assert_eq!(doc, before);
}

#[test]
fn append_remove_and_replace_work_by_id() {
    let mut doc = Document::new("list", Node::new("items", "list"));
    let patch = doc
        .patch("fill")
        .append("items", Node::new("a", "item").prop("title", "A"))
        .append("items", Node::new("b", "item").prop("title", "B"))
        .insert(
            "items",
            0,
            Node::new("first", "item").prop("title", "First"),
        );
    doc.apply(&patch).unwrap();
    let ids: Vec<_> = doc
        .node("items")
        .unwrap()
        .children
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(ids, ["first", "a", "b"]);

    doc.apply(
        doc.patch("rm")
            .remove_node("a")
            .replace("b", Node::new("b", "item").prop("title", "Bee")),
    )
    .unwrap();
    assert!(doc.node("a").is_none());
    assert_eq!(doc.node("b").unwrap().str_prop("title"), Some("Bee"));
    assert!(doc.apply(doc.patch("root").remove_node("items")).is_err());
}

#[test]
fn patches_round_trip_through_json() {
    let doc = controls();
    let patch = doc
        .patch("t")
        .set("wifi", "value", true)
        .bind("volume", "value", "audio.volume")
        .append("page", Node::new("note", "label").prop("content", "hi"))
        .remove_node("view");
    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    let mut doc = doc;
    doc.apply_json(&patch.to_json()).unwrap();
    assert!(doc.node("view").is_none());
}

#[test]
fn custom_components_and_limits() {
    let catalog = Catalog::empty()
        .with(Component::container("stack"))
        .with(Component::leaf("rating").requires(["stars"]))
        .with(Component::leaf("switch").kind(Kind::Toggle))
        .with_limits(Limits {
            max_depth: 2,
            max_nodes: 3,
        });

    let ok = Document::new(
        "c",
        Node::new("s", "stack")
            .child(Node::new("r", "rating").prop("stars", 4))
            .child(Node::new("w", "switch")),
    )
    .with_catalog(catalog.clone());
    ok.validate().unwrap();

    let mut ok = ok;
    ok.press("w").unwrap();
    assert_eq!(ok.node("w").unwrap().get("value"), Some(&Json::Bool(true)));

    let missing = Document::new("c", Node::new("r", "rating")).with_catalog(catalog.clone());
    assert!(matches!(missing.validate(), Err(Error::MissingProp { .. })));

    let unknown = Document::new("c", Node::new("h", "header").prop("title", "x"))
        .with_catalog(catalog.clone());
    assert_eq!(unknown.validate(), Err(Error::UnknownType("header".into())));

    let too_many = Document::new(
        "c",
        Node::new("s", "stack").children((0..4).map(|i| Node::new(format!("w{i}"), "switch"))),
    )
    .with_catalog(catalog);
    assert_eq!(too_many.validate(), Err(Error::TooManyNodes));
}

#[test]
fn desktop_catalog_allows_large_documents() {
    let big = Node::new("page", "page")
        .children((0..500).map(|i| Node::new(format!("v{i}"), "value").prop("label", i)));
    assert_eq!(
        Document::new("big", big.clone()).validate(),
        Err(Error::TooManyNodes)
    );
    Document::new("big", big)
        .with_catalog(Catalog::desktop())
        .validate()
        .unwrap();
}

#[test]
fn signals_read_bindings_and_keep_bounded_history() {
    struct Host {
        cpu: f64,
    }
    let doc = Document::new(
        "d",
        Node::new("cpu", "value")
            .prop("label", "CPU")
            .bind("value", "host.cpu"),
    );
    let mut signals = Signals::<Host>::new();
    signals.number("host.cpu", |h| h.cpu);
    signals.number("host.broken", |_| f64::NAN);

    for t in 0..100u32 {
        signals.tick(&doc, &Host { cpu: t as f64 }, t * 1000);
    }
    let history = signals.history("host.cpu");
    assert_eq!(history.len(), weaver_genui::MAX_HISTORY_SAMPLES);
    assert_eq!(history.last(), Some(&99.0));
    assert_eq!(
        signals.read("host.broken", &Host { cpu: 0.0 }).quality,
        DataQuality::Offline
    );
}

#[test]
fn errors_read_like_sentences() {
    let err = Document::from_json(
        r#"{"version":"1.0","document_id":"x","revision":1,
        "root":{"id":"a","type":"nope"}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "\"nope\" is not a registered component type"
    );
}
