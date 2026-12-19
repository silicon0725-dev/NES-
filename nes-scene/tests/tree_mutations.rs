use nes_scene::*;

#[test]
fn add_accepts_only_live_placeholders() {
    let mut t = SceneTree::new("root");
    let root = t.root();
    let child = t.add_node(root, "child", NodeKind::Node2D);
    let stale = t.add_node(root, "stale", NodeKind::Node2D);
    t.remove_node(stale, false);
    t.apply_pending();
    for (node, parent) in [(child, stale), (stale, root), (child, root), (root, root)] {
        t.queue(TreeOp::Add {
            node,
            parent,
            at: None,
        });
        assert!(matches!(
            t.apply_pending().as_slice(),
            [TreeEvent::Rejected { op: "Add", .. }]
        ));
        assert_eq!(t.children(root), &[child]);
        assert!(t.is_in_tree(child));
    }
}

#[test]
fn indexed_attach_survives_append_and_move() {
    let mut t = SceneTree::new("root");
    let r = t.root();
    let a = t.add_node(r, "a", NodeKind::Node2D);
    let b = t.add_node_at(r, "b", NodeKind::Node2D, Some(0));
    let c = t.add_node(a, "c", NodeKind::Node2D);
    t.reparent(c, r, Some(1));
    let d = t.add_node_at(r, "d", NodeKind::Node2D, Some(99));
    t.apply_pending();
    assert_eq!(t.children(r), &[b, c, a, d]);
    t.queue(TreeOp::Move {
        node: d,
        new_index: 0,
    });
    t.apply_pending();
    assert_eq!(t.children(r), &[d, b, c, a]);
}

#[test]
fn exit_observes_live_nodes_only_once() {
    struct Exits(Vec<NodeId>);
    impl SceneObserver for Exits {
        fn on_exit_tree(&mut self, tree: &SceneTree, node: NodeId) {
            assert!(tree.is_in_tree(node));
            self.0.push(node);
        }
    }
    for keep in [true, false] {
        let mut t = SceneTree::new("root");
        let mut obs = Exits(Vec::new());
        let a = t.add_node(t.root(), "a", NodeKind::Node2D);
        let b = t.add_node(a, "b", NodeKind::Node2D);
        t.tick(0.01, &mut obs);
        let fresh = t.add_node(t.root(), "fresh", NodeKind::Node2D);
        t.remove_node(fresh, false);
        t.remove_node(a, keep);
        t.remove_node(a, keep);
        t.tick(0.01, &mut obs);
        assert_eq!(obs.0, if keep { vec![a] } else { vec![a, b] });
        assert_eq!(t.is_in_tree(b), keep);
    }
}
