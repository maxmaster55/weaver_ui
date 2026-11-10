//! The table component: validation, sorting, presses and keys.

use weaver_genui::prelude::*;
use weaver_genui::table::display_order;

fn row(cells: &[Json]) -> Json {
    Json::Arr(cells.to_vec())
}

fn services() -> Document {
    Document::new(
        "d",
        Node::new("page", "page").child(
            Node::new("svc", "table")
                .prop("columns", vec!["Service", "Region", "p95 ms"])
                .prop(
                    "rows",
                    Json::Arr(vec![
                        row(&["api".into(), "eu".into(), 112.into()]),
                        row(&["auth".into(), "us".into(), 48.into()]),
                        row(&["Billing".into(), "eu".into(), 230.into()]),
                        row(&["cdn".into(), Json::Null, 9.into()]),
                    ]),
                ),
        ),
    )
    .with_catalog(Catalog::desktop())
}

fn order(doc: &Document) -> Vec<usize> {
    display_order(doc.node("svc").unwrap())
}

#[test]
fn tables_validate_their_shape() {
    services().validate().unwrap();
    let bad = |node: Node| Document::new("d", node).validate().is_err();
    assert!(bad(Node::new("t", "table")), "columns are required");
    assert!(bad(Node::new("t", "table").prop("columns", vec![1, 2])));
    assert!(bad(Node::new("t", "table")
        .prop("columns", vec!["a"])
        .prop("rows", Json::Arr(vec![row(&[row(&[1.into()])])]))));
    let many = Json::Arr((0..201).map(|i| row(&[i.into()])).collect());
    assert!(bad(Node::new("t", "table")
        .prop("columns", vec!["n"])
        .prop("rows", many)));
}

#[test]
fn sorting_is_numeric_for_numbers_case_insensitive_for_text_and_blanks_last() {
    let mut doc = services();
    assert_eq!(order(&doc), [0, 1, 2, 3]);
    doc.sort_table("svc", "p95 ms").unwrap();
    assert_eq!(order(&doc), [3, 1, 0, 2]);
    doc.sort_table("svc", "p95 ms").unwrap(); // again: descending
    assert_eq!(order(&doc), [2, 0, 1, 3]);
    doc.sort_table("svc", "Service").unwrap(); // new column: ascending
    assert_eq!(order(&doc), [0, 1, 2, 3]);
    doc.sort_table("svc", "Region").unwrap(); // ties keep their order, blank last
    assert_eq!(order(&doc), [0, 2, 1, 3]);
    assert!(doc.sort_table("svc", "Nope").is_err());
}

#[cfg(feature = "layout")]
#[test]
fn pressing_a_header_sorts_and_pressing_a_row_does_not() {
    let mut doc = services();
    let layout = doc.layout(600.0, 400.0);
    let r = layout["svc"];
    let header_y = r.y + 10.0;
    let third_column_x = r.x + r.width * 5.0 / 6.0;
    assert_eq!(
        doc.press_at(&layout, third_column_x, header_y).unwrap(),
        Activation::Changed
    );
    assert_eq!(doc.node("svc").unwrap().str_prop("sort_by"), Some("p95 ms"));
    let revision = doc.revision;
    assert_eq!(
        doc.press_at(&layout, third_column_x, r.y + 80.0).unwrap(),
        Activation::None
    );
    assert_eq!(doc.revision, revision);
}

#[test]
fn keys_pick_the_sort_column_and_enter_flips_it() {
    let mut doc = services();
    let mut focus = Focus::new();
    focus.key(&mut doc, Key::Tab).unwrap();
    assert_eq!(focus.get(), Some("svc"));
    focus.key(&mut doc, Key::Enter).unwrap(); // sort by the first column
    assert_eq!(
        doc.node("svc").unwrap().str_prop("sort_by"),
        Some("Service")
    );
    focus.key(&mut doc, Key::End).unwrap();
    assert_eq!(doc.node("svc").unwrap().str_prop("sort_by"), Some("p95 ms"));
    focus.key(&mut doc, Key::Enter).unwrap();
    assert_eq!(
        doc.node("svc").unwrap().get("sort_desc"),
        Some(&Json::Bool(true))
    );
    assert_eq!(focus.key(&mut doc, Key::Right).unwrap(), Activation::None);
    focus.key(&mut doc, Key::Left).unwrap();
    assert_eq!(doc.node("svc").unwrap().str_prop("sort_by"), Some("Region"));
}

#[test]
fn tables_appear_in_the_schema_and_prompt() {
    let catalog = Catalog::standard();
    assert!(catalog
        .prompt()
        .contains("- table (leaf): columns*, rows, sort_by, sort_desc, align, empty."));
    assert!(catalog
        .json_schema()
        .to_string()
        .contains(r#""const":"table""#));
}

#[test]
fn align_overrides_detection_and_is_validated() {
    use weaver_genui::table::right_aligned;
    let doc = services();
    assert_eq!(
        right_aligned(doc.node("svc").unwrap()),
        [false, false, true]
    );

    // Empty rows: nothing is numeric, but `align` keeps the layout steady.
    let mut doc = services();
    let patch = doc
        .patch("empty")
        .set("svc", "rows", Json::Arr(Vec::new()))
        .set("svc", "align", vec!["left", "left", "right"]);
    doc.apply(patch).unwrap();
    assert_eq!(
        right_aligned(doc.node("svc").unwrap()),
        [false, false, true]
    );

    let bad = doc.patch("bad").set("svc", "align", vec!["middle"]);
    assert!(doc.apply(bad).is_err());
}

#[cfg(all(feature = "svg", feature = "motion"))]
#[test]
fn an_empty_table_says_so() {
    use weaver_genui::render::SvgRenderer;
    let mut doc = services();
    doc.apply(doc.patch("empty").set("svc", "rows", Json::Arr(Vec::new())))
        .unwrap();
    let svg = SvgRenderer::new(500.0, 300.0).render(&doc);
    assert!(svg.contains(">No rows<"), "{svg}");
    doc.apply(doc.patch("msg").set("svc", "empty", "Nothing matches"))
        .unwrap();
    assert!(SvgRenderer::new(500.0, 300.0)
        .render(&doc)
        .contains(">Nothing matches<"));
}
