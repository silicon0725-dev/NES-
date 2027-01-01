use nes_render_extract::scene3d::{extract_frame3d, Source3D};
use nes_scene::{NodeId, NodeKind, SceneTree, Transform3D, Value};

struct Motion(NodeId);
impl Source3D for Motion {
    fn motion(&self, id: NodeId) -> (Transform3D, bool) {
        if id == self.0 {
            (Transform3D::trs([2., 0., 0., 0., 0., 0., 1., 1., 1.]), true)
        } else {
            (Transform3D::ID, false)
        }
    }
}
#[test]
fn one_pose_for_camera_emitter_and_mesh() {
    let mut t = SceneTree::new("root");
    let pivot = t.add_node(t.root(), "pivot", NodeKind::Node3D);
    let cube = t.add_node(pivot, "cube", NodeKind::MeshInstance3D);
    t.add_node(pivot, "cam", NodeKind::Camera3D);
    t.add_node(pivot, "light", NodeKind::PointLight3D);
    t.apply_pending();
    t.set_prop(cube, "mesh_key", Value::Str("cube".into()))
        .unwrap();
    t.set_prop(cube, "tint_rgb", Value::I64(0x123456)).unwrap();
    t.set_local3d(pivot, [1., 0., 0., 0., 0., 0., 3., 1., 1.])
        .unwrap();
    let frame = extract_frame3d(&t, &Motion(pivot), [0.; 3]).unwrap();
    let p = [7., 0., 0.];
    assert_eq!(frame.camera.unwrap().eye, p);
    assert_eq!(frame.lighting.local[0].position, p);
    assert_eq!(frame.draws[0].point([0.; 3]), p);
    assert_eq!(frame.draws[0].tint, [0x12, 0x34, 0x56]);
    assert!(frame.draws[0].dynamic);
    t.set_prop(pivot, "visible", Value::Bool(false)).unwrap();
    let hidden = extract_frame3d(&t, &(), [0.; 3]).unwrap();
    assert!(hidden.camera.is_none() && hidden.draws.is_empty());
    assert!(hidden.lighting.local.is_empty());
    assert_eq!(frame.draws.len(), 1);
}
#[test]
fn first_active_camera_and_visible_light_limits() {
    let mut t = SceneTree::new("root");
    let first = t.add_node(t.root(), "first", NodeKind::Camera3D);
    let next = t.add_node(t.root(), "second", NodeKind::Camera3D);
    let extra = t.add_node(t.root(), "extra", NodeKind::DirectionalLight3D);
    t.add_node(t.root(), "sun", NodeKind::DirectionalLight3D);
    t.apply_pending();
    t.set_prop(next, "fov_y", Value::F32(72.)).unwrap();
    let read = |tree: &SceneTree| extract_frame3d(tree, &(), [0.; 3]);
    assert!(read(&t).is_err());
    t.set_prop(extra, "visible", Value::Bool(false)).unwrap();
    assert_eq!(read(&t).unwrap().camera.unwrap().fov_y, 60f32.to_radians());
    t.set_prop(first, "active", Value::Bool(false)).unwrap();
    assert_eq!(read(&t).unwrap().camera.unwrap().fov_y, 72f32.to_radians());
}
#[test]
fn light_limit_counts_only_visible_emitters_in_stable_order() {
    use nes_render_extract::frame3d::MAX_LOCAL_LIGHTS;
    let mut t = SceneTree::new("root");
    let ids: Vec<_> = (0..=MAX_LOCAL_LIGHTS)
        .map(|i| t.add_node(t.root(), &format!("p{i}"), NodeKind::PointLight3D))
        .collect();
    t.apply_pending();
    for (i, &id) in ids.iter().enumerate() {
        t.set_local3d(id, [i as f32, 0., 0., 0., 0., 0., 1., 1., 1.])
            .unwrap();
    }
    assert!(extract_frame3d(&t, &(), [0.; 3])
        .unwrap_err()
        .contains("256"));
    t.set_prop(ids[0], "visible", Value::Bool(false)).unwrap();
    let local = extract_frame3d(&t, &(), [0.; 3]).unwrap().lighting.local;
    assert_eq!(local.len(), MAX_LOCAL_LIGHTS);
    assert!(local
        .iter()
        .enumerate()
        .all(|(i, l)| l.position[0] == (i + 1) as f32));
}
#[test]
fn unbound_mesh_skipped_unresolved_material_rejected() {
    let mut t = SceneTree::new("root");
    let mesh = t.add_node(t.root(), "mesh", NodeKind::MeshInstance3D);
    t.apply_pending();
    t.set_prop(mesh, "material", Value::Resource(77)).unwrap();
    assert!(extract_frame3d(&t, &(), [0.; 3]).unwrap().draws.is_empty());
    t.set_prop(mesh, "mesh_key", Value::Str("test".into()))
        .unwrap();
    assert!(extract_frame3d(&t, &(), [0.; 3])
        .unwrap_err()
        .contains("material"));
}
