//! The catalog described for generators: JSON Schema and prompt guide.

use weaver_genui::{parse_json, Catalog, Component, Json, Kind};

fn node_types(schema: &Json) -> Vec<String> {
    let nodes = schema
        .get("$defs")
        .and_then(|d| d.get("node"))
        .and_then(|n| n.get("oneOf"))
        .and_then(Json::as_arr)
        .expect("node oneOf");
    nodes
        .iter()
        .map(|n| {
            n.get("properties")
                .and_then(|p| p.get("type"))
                .and_then(|t| t.get("const"))
                .and_then(Json::as_str)
                .expect("type const")
                .to_owned()
        })
        .collect()
}

#[test]
fn schema_lists_current_types_and_hides_legacy_aliases() {
    let types = node_types(&Catalog::standard().json_schema());
    for expected in ["page", "header", "value", "chart", "button", "slider"] {
        assert!(types.iter().any(|t| t == expected), "{expected} missing");
    }
    assert!(types.iter().all(|t| !t.starts_with("watch_")));
    // Legacy names still validate in documents.
    assert!(Catalog::standard()
        .get("watch_header")
        .is_some_and(Component::is_legacy));
}

#[test]
fn schema_round_trips_through_json_text() {
    let schema = Catalog::desktop().json_schema();
    let text = schema.to_string();
    assert_eq!(parse_json(&text).unwrap(), schema);
    let description = schema.get("description").and_then(Json::as_str).unwrap();
    assert!(description.contains("16 deep") && description.contains("2000 nodes"));
}

/// Follow a path of object keys.
fn at<'a>(json: &'a Json, path: &[&str]) -> Option<&'a Json> {
    path.iter().try_fold(json, |json, key| json.get(key))
}

#[test]
fn leaves_have_no_children_and_containers_do() {
    let schema = Catalog::standard().json_schema();
    let nodes = at(&schema, &["$defs", "node", "oneOf"])
        .and_then(Json::as_arr)
        .unwrap();
    let find = |name: &str| {
        nodes
            .iter()
            .find(|n| at(n, &["properties", "type", "const"]).and_then(Json::as_str) == Some(name))
            .unwrap()
    };
    assert!(at(find("header"), &["properties", "children"]).is_none());
    assert!(at(find("panel"), &["properties", "children"]).is_some());
    assert_eq!(
        find("header").get("additionalProperties"),
        Some(&Json::Bool(false))
    );
}

#[test]
fn custom_components_appear_in_schema_and_prompt() {
    let catalog = Catalog::standard()
        .with(Component::leaf("rating").requires(["stars"]))
        .with(Component::leaf("switch").kind(Kind::Toggle));
    let schema = catalog.json_schema();
    assert!(node_types(&schema).iter().any(|t| t == "rating"));
    let prompt = catalog.prompt();
    assert!(prompt.contains("- rating (leaf): stars*."), "{prompt}");
    assert!(prompt.contains("- switch (leaf): label, on."), "{prompt}");
}

#[test]
fn prompt_is_short_and_marks_required_props() {
    let prompt = Catalog::standard().prompt();
    // About 3 KB of components plus 1 KB on interactive documents.
    assert!(prompt.len() < 4608, "prompt grew to {} bytes", prompt.len());
    assert!(prompt
        .contains("- button (leaf): label*, icon, variant (primary|secondary|danger), confirm."));
    assert!(prompt.contains("Nest at most 6 levels and use at most 80 nodes."));
    assert!(!prompt.contains("watch_"));
}

#[test]
fn the_agent_tile_example_validates_against_the_tiles_catalog() {
    // scripts/check-schema.py skips it: the exported schema describes the
    // standard catalog, not agent tiles.
    let text = include_str!("../examples/agent-tile.wui.json");
    weaver_genui::Document::from_json_with(text, weaver_genui::Catalog::tiles()).unwrap();
}
