//! `Document::diff` must produce a patch that reaches the target exactly,
//! and a small one when little changed.

use weaver_genui::{Document, Node, Op};

fn doc(root: Node) -> Document {
    Document::new("d", root)
}

fn reaches(from: &Document, to: &Document) -> Vec<Op> {
    let mut doc = from.clone();
    let patch = doc.diff(to);
    doc.apply(&patch)
        .unwrap_or_else(|e| panic!("{e}: {}", patch.to_json()));
    assert_eq!(doc.root, to.root, "{}", patch.to_json());
    patch.operations
}

fn list(items: &[(&str, &str)]) -> Document {
    let mut root = Node::new("list", "list");
    for (id, title) in items {
        root = root.child(Node::new(*id, "item").prop("title", *title));
    }
    doc(root)
}

#[test]
fn identical_documents_need_no_operations() {
    let a = list(&[("a", "A"), ("b", "B")]);
    assert!(reaches(&a, &a.clone()).is_empty());
}

#[test]
fn a_changed_prop_is_one_set() {
    let ops = reaches(&list(&[("a", "A")]), &list(&[("a", "Apple")]));
    assert!(matches!(&ops[..], [Op::SetProperty { node_id, path, .. }]
        if node_id == "a" && path == "/props/title"));
}

#[test]
fn inserts_and_removals_touch_only_their_items() {
    let ops = reaches(
        &list(&[("a", "A"), ("b", "B"), ("c", "C")]),
        &list(&[("a", "A"), ("x", "X"), ("c", "C")]),
    );
    assert_eq!(ops.len(), 2);
    assert!(matches!(&ops[0], Op::RemoveNode { node_id } if node_id == "b"));
    assert!(matches!(&ops[1], Op::InsertChild { index: 1, .. }));
}

#[test]
fn moving_one_item_moves_only_that_item() {
    let ops = reaches(
        &list(&[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")]),
        &list(&[("b", "B"), ("c", "C"), ("d", "D"), ("a", "A")]),
    );
    assert_eq!(ops.len(), 2, "remove + insert of a");
}

#[test]
fn removed_props_bindings_and_actions_are_cleared() {
    let from = doc(Node::new("v", "value")
        .prop("label", "CPU")
        .prop("unit", "%")
        .bind("value", "host.cpu"));
    let to = doc(Node::new("v", "value").prop("label", "CPU"));
    let ops = reaches(&from, &to);
    assert_eq!(ops.len(), 2, "whole props, cleared bind");
}

#[test]
fn a_changed_type_replaces_the_node() {
    let from = doc(Node::new("p", "page").child(Node::new("x", "label").prop("content", "hi")));
    let to = doc(Node::new("p", "page").child(Node::new("x", "header").prop("title", "hi")));
    reaches(&from, &to);
    let to_root = doc(Node::new("q", "column"));
    assert!(matches!(
        &reaches(&from, &to_root)[..],
        [Op::ReplaceNode { .. }]
    ));
}

#[test]
fn nodes_can_move_between_parents() {
    let from = doc(Node::new("p", "page")
        .child(Node::new("left", "column").child(Node::new("x", "label").prop("content", "x")))
        .child(Node::new("right", "column")));
    let to = doc(Node::new("p", "page")
        .child(Node::new("left", "column"))
        .child(Node::new("right", "column").child(Node::new("x", "label").prop("content", "x"))));
    reaches(&from, &to);
    // And back out of a removed parent.
    let flat = doc(Node::new("p", "page").child(Node::new("x", "label").prop("content", "x")));
    reaches(&from, &flat);
    reaches(&flat, &from);
}

/// A tiny deterministic generator, so the random test needs no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A random tree drawing ids from a shared pool, so two trees overlap.
fn random_tree(rng: &mut Rng, pool: &mut Vec<usize>, depth: usize) -> Node {
    let id = pool.remove(rng.next(pool.len()));
    let container = depth < 3 && rng.next(3) > 0;
    let mut node = if container {
        Node::new(format!("n{id}"), ["column", "row", "panel"][rng.next(3)])
    } else {
        Node::new(format!("n{id}"), ["label", "status"][rng.next(2)])
            .prop("content", format!("{}", rng.next(3)))
    };
    if rng.next(4) == 0 {
        node = node.prop("tone", ["good", "bad"][rng.next(2)]);
    }
    if rng.next(5) == 0 {
        node = node.bind("value", "s");
    }
    if container {
        for _ in 0..rng.next(5) {
            if pool.is_empty() {
                break;
            }
            node = node.child(random_tree(rng, pool, depth + 1));
        }
    }
    node
}

#[test]
fn random_trees_always_reach_their_target() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..500 {
        let mut a_pool: Vec<usize> = (1..30).collect();
        let mut b_pool = a_pool.clone();
        let a = random_tree(&mut rng, &mut a_pool, 1);
        let b = random_tree(&mut rng, &mut b_pool, 1);
        let wrap = |n: Node| doc(Node::new("root", "page").child(n));
        reaches(&wrap(a.clone()), &wrap(b.clone()));
        reaches(&wrap(b), &wrap(a));
    }
}

#[test]
fn patches_from_diff_survive_json() {
    let from = list(&[("a", "A"), ("b", "B")]);
    let to = list(&[("b", "Bee"), ("c", "C")]);
    let patch = from.diff(&to);
    let mut doc = from.clone();
    doc.apply_json(&patch.to_json()).unwrap();
    assert_eq!(doc.root, to.root);
}
