use nes_scene::{instantiate, write_ron, NodeKind, SceneTree, ScriptVm, Transform3D, Value};
const UNIT: [f32; 9] = [0., 0., 0., 0., 0., 0., 1., 1., 1.];
#[test]
fn script_after_scene_roundtrip() {
    let mut t = SceneTree::new("root");
    let pivot = t.add_node(t.root(), "pivot", NodeKind::Node);
    let bridge = t.add_node(pivot, "bridge", NodeKind::Node);
    let tip = t.add_node(bridge, "tip", NodeKind::Node);
    let brain = t.add_node(t.root(), "brain", NodeKind::Script);
    t.apply_pending();
    t.set_local3d(pivot, [1., 0., 0., 0., 90., 0., 2., 1., 1.])
        .unwrap();
    t.set_local3d(tip, [2., 0., 0., 0., 0., 0., 1., 1., 1.])
        .unwrap();
    t.set_prop(
        brain,
        "source",
        Value::Str(r#"on "move" { pivot.pos3_x = pivot.pos3_x + arg }"#.into()),
    )
    .unwrap();
    let mut t = instantiate(&write_ron(&t, &Default::default())).unwrap();
    let pivot = t.children_named(t.root(), "pivot")[0];
    let bridge = t.children_named(pivot, "bridge")[0];
    let tip = t.children_named(bridge, "tip")[0];
    let mut vm = ScriptVm::new();
    assert!(vm.attach_all(&mut t).is_empty());
    t.emit_signal("move", Value::F32(3.));
    t.tick(0.016, &mut vm);
    let [x, y, z] = t.world3d(tip).unwrap().point([0.; 3]);
    assert!(
        (x - 4.).abs() < 1e-5 && y == 0. && (z + 4.).abs() < 1e-5,
        "{x} {y} {z}"
    );
    t.reparent(tip, t.root(), None);
    t.apply_pending();
    assert_eq!(t.world3d(tip).unwrap().point([0.; 3]), [2., 0., 0.]);
    t.remove_node(tip, false);
    t.apply_pending();
    assert!(t.world3d(tip).is_err());
}
#[test]
fn optional_and_checked() {
    let mut t = SceneTree::new("root");
    let id = t.root();
    assert_eq!(t.local3d(id).unwrap(), Transform3D::ID);
    assert!(t.set_prop(id, "pos3_x", Value::F32(1.)).is_err());
    t.set_local3d(id, UNIT).unwrap();
    for value in [Value::F32(f32::INFINITY), Value::Str("a".into())] {
        assert!(t.set_prop(id, "pos3_x", value).is_err());
    }
    let mut bad = UNIT;
    bad[8] = f32::NAN;
    bad[0] = 5.;
    assert!(t.set_local3d(id, bad).is_err());
    assert_eq!(t.local3d(id).unwrap(), Transform3D::ID);
    t.set_prop_raw(id, "scale3_z", Value::Bool(false));
    assert!(t.local3d(id).is_err());
}
#[test]
fn typed_nodes_survive_ron() {
    use nes_scene::NodeKindTag as T;
    for (i, t) in T::ALL.into_iter().enumerate() {
        assert_eq!(t.index(), i);
        assert_eq!(t.kind().tag(), t);
        assert_eq!(T::from_str_exact(t.as_str()), Some(t));
    }
    assert_eq!(T::Tabs.index(), 12);
    let mut t = SceneTree::new("root");
    let base = t.add_node(t.root(), "base", NodeKind::Node3D);
    let cam = t.add_node(base, "cam", NodeKind::Camera3D);
    let boat = t.add_node(base, "boat", NodeKind::MeshInstance3D);
    t.apply_pending();
    for id in [base, cam, boat] {
        let kind = t.kind(id).unwrap();
        assert!(kind.is_a(T::Node3D));
        assert!(!kind.uses_transform());
        assert_eq!(t.local3d(id).unwrap(), Transform3D::ID);
    }
    t.set_prop(base, "pos3_y", Value::F32(7.)).unwrap();
    t.set_prop(cam, "fov_y", Value::F32(180.)).unwrap();
    t.set_prop(boat, "mesh_key", Value::Str("boat.obj".into()))
        .unwrap();
    assert!(t
        .set_prop(cam, "mesh_key", Value::Str("bad".into()))
        .is_err());
    let tree = instantiate(&write_ron(&t, &Default::default())).unwrap();
    let base = tree.children_named(tree.root(), "base")[0];
    let cam = tree.children_named(base, "cam")[0];
    let boat = tree.children_named(base, "boat")[0];
    assert_eq!(tree.kind_tag(cam), Some(T::Camera3D));
    assert_eq!(tree.kind_tag(boat), Some(T::MeshInstance3D));
    assert_eq!(tree.prop(cam, "fov_y"), Some(&Value::F32(175.)));
    assert_eq!(
        tree.prop(boat, "mesh_key"),
        Some(&Value::Str("boat.obj".into()))
    );
    assert_eq!(tree.world3d(cam).unwrap().point([0.; 3]), [0., 7., 0.]);
}
