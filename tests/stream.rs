//! Streaming documents: every prefix gives a valid document that only grows.

use weaver_genui::stream::parse_partial_with;
use weaver_genui::{Catalog, Document, DocumentStream};

fn examples() -> Vec<String> {
    [
        "examples/ops-dashboard.wui.json",
        "examples/status.wui.json",
    ]
    .iter()
    .map(|p| std::fs::read_to_string(p).unwrap())
    .collect()
}

#[test]
fn every_prefix_is_valid_and_nodes_never_vanish() {
    for text in examples() {
        let full = Document::from_json_with(&text, Catalog::desktop()).unwrap();
        let mut last: Vec<String> = Vec::new();
        for (end, _) in text.char_indices() {
            let Some(doc) = parse_partial_with(&text[..end], Catalog::desktop()) else {
                assert!(last.is_empty(), "a document disappeared at byte {end}");
                continue;
            };
            doc.validate().unwrap();
            let ids: Vec<String> = doc.nodes().map(|n| n.id.clone()).collect();
            for id in &last {
                assert!(ids.contains(id), "{id} vanished at byte {end}");
                assert!(full.node(id).is_some());
            }
            last = ids;
        }
        assert_eq!(last.len(), full.nodes().count());
    }
}

#[test]
fn the_stream_reports_changes_and_finishes_strictly() {
    let text = &examples()[0];
    let mut stream = DocumentStream::with_catalog(Catalog::desktop());
    let mut updates = 0;
    let chars: Vec<char> = text.chars().collect();
    for chunk in chars.chunks(7) {
        if stream.push(&chunk.iter().collect::<String>()).is_some() {
            updates += 1;
        }
    }
    assert!(updates > 10, "only {updates} updates");
    let full = Document::from_json_with(text, Catalog::desktop()).unwrap();
    assert_eq!(stream.document().unwrap().root, full.root);
    assert_eq!(stream.finish().unwrap().root, full.root);
}

#[test]
fn prose_and_fences_around_the_json_are_ignored() {
    let reply = "Here you go:\n```json\n{\"version\":\"1.0\",\"document_id\":\"d\",\"revision\":1,\
                 \"root\":{\"id\":\"t\",\"type\":\"header\",\"props\":{\"title\":\"Hi\"}}}\n```\nEnjoy!";
    let mut stream = DocumentStream::new();
    stream.push(reply);
    assert_eq!(stream.finish().unwrap().root.id, "t");
}

#[test]
fn a_reply_that_stops_early_does_not_finish() {
    let text = &examples()[0];
    let mut stream = DocumentStream::with_catalog(Catalog::desktop());
    stream.push(&text[..text.len() / 2]);
    assert!(stream.document().is_some());
    assert!(stream.finish().is_err());
}

#[test]
fn unfinished_nodes_wait_for_their_required_props() {
    let text = r#"{"version":"1.0","document_id":"d","revision":1,"root":{"id":"p","type":"page","children":[{"id":"t","type":"header","props":{"subtitle":"x","#;
    let doc = weaver_genui::stream::parse_partial(text).unwrap();
    assert!(doc.node("t").is_none(), "header has no title yet");
}
