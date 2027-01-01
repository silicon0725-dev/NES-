use super::*;
fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}
#[test]
fn transform_order() {
    let parent = Transform3D::trs([1., 2., 3., 0., 90., 0., 2., 3., 4.]);
    let child = Transform3D::trs([2., 1., 0., 0., 0., 90., 1., 1., 1.]);
    let p = parent.compose(child).point(V(1., 0., 0.));
    assert!((p.0 - 1.).abs() < 1e-5 && (p.1 - 8.).abs() < 1e-5 && (p.2 + 1.).abs() < 1e-5);
}
#[test]
fn shared_asset_and_committed_tree_changes() {
    let mut scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let root = scene.tree.root();
    let fleet = scene.tree.children_named(root, "fleet")[0];
    let boats = scene.tree.children(fleet);
    assert_eq!(boats.len(), 3);
    let boat = boats[0];
    let asset = scene.nodes[&boat].mesh.as_ref().unwrap();
    assert!(Rc::ptr_eq(
        asset,
        scene.nodes[&boats[1]].mesh.as_ref().unwrap()
    ));
    let count = asset.0.len();
    let initial = scene.extract().unwrap();
    let first = initial.0.len() - 3 * count;
    scene.tree.reparent(boat, root, None);
    scene.tree.remove_node(fleet, false);
    assert_eq!(scene.extract().unwrap().0.len(), initial.0.len());
    scene.tree.apply_pending();
    let after = scene.extract().unwrap();
    assert_eq!(after.0.len(), first + count);
    assert!((after.0[first].0[0].1 - initial.0[first].0[0].1 - 0.5).abs() < 1e-5);
}
#[test]
fn invalid_scene() {
    for text in [
        "sun 0 0 0",
        "x bad - 0 0 0 0 0 0 1 1 1 ffffff",
        "x root - 0 0 0 0 0 0 1 0 1 ffffff",
        "x root ../Cargo.toml 0 0 0 0 0 0 1 1 1 ffffff",
        "root root - 0 0 0 0 0 0 1 1 1 ffffff",
    ] {
        assert!(Scene3D::parse(text, &assets()).is_err(), "{text}");
    }
}

#[test]
fn motion_updates_only_boats_and_rewinds_without_drift() {
    let scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let mut mesh = scene.extract().unwrap();
    let initial = mesh
        .0
        .iter()
        .map(|face| face.0.map(|V(x, y, z)| [x, y, z]))
        .collect::<Vec<_>>();
    let ranges = scene.evaluate(7.5, &mut mesh, false).unwrap();
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0], 2198..2252);
    for (index, face) in mesh.0[..2198].iter().enumerate() {
        assert_eq!(initial[index], face.0.map(|V(x, y, z)| [x, y, z]));
    }
    let [x, _, z] = initial[2198][0];
    let V(nx, _, nz) = mesh.0[2198].0[0];
    assert!((nx - z).abs() < 1e-4 && (nz + x).abs() < 1e-4);
    scene.evaluate(0., &mut mesh, false).unwrap();
    for (index, face) in mesh.0.iter().enumerate() {
        assert_eq!(initial[index], face.0.map(|V(x, y, z)| [x, y, z]));
    }
}
#[test]
fn motion_requires_valid_target_and_period() {
    let node = "group root - 0 0 0 0 0 0 1 1 1 ffffff\n";
    for bad in [
        "motion missing 0 0 0 1 0",
        "motion group 0 0 0 0 0",
        "motion group NaN 0 0 1 0",
        "motion group 1 0 0 1 0\nmotion group 1 0 0 1 0",
    ] {
        assert!(Scene3D::parse(&format!("{node}{bad}"), &assets()).is_err());
    }
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn partial_updates_match_cpu_when_seeking() {
    let scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let mut mesh = scene.extract().unwrap();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let vertices: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let mut gpu =
        nes_render_wgpu::mesh3d::MeshPass::with_maps(&ctx, 320, 240, &vertices, &maps).unwrap();
    let mut cpu = raster::Image::new(320, 240);
    assert!(gpu.update_triangles(usize::MAX, &vertices[..3]).is_err());
    assert!(gpu.update_triangles(mesh.0.len(), &vertices[..3]).is_err());
    assert!(gpu.update_triangles(0, &vertices[..2]).is_err());
    let mut first = None;
    for t in [0., 7.5, 2., 0.] {
        for range in scene.evaluate(t, &mut mesh, false).unwrap() {
            let offset = range.start;
            let patch: Vec<_> = mesh.0[range].iter().flat_map(Face::vertices).collect();
            gpu.update_triangles(offset, &patch).unwrap();
        }
        let camera = demo::camera(0.57, 0.49, 13.4);
        let image = gpu.draw(camera.rows(4. / 3., scene.sun)).unwrap();
        cpu.render(&mesh.0, camera, scene.sun);
        let delta = image
            .rgba
            .chunks(4)
            .zip(cpu.rgba.chunks(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
            .count();
        println!("t={t}: {delta} pixels outside tolerance");
        assert!(delta < 100);
        if let Some(previous) = &first {
            assert_eq!(previous == &image.rgba, t == 0.);
        } else {
            first = Some(image.rgba);
        }
    }
    assert_eq!(ctx.errors_len(), 0);
}

#[test]
fn textures_are_shared_and_pose_independent() {
    let world = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let mut mesh = world.extract().unwrap();
    let mapped: Vec<_> = mesh.0.iter().filter_map(|f| f.2.clone()).collect();
    assert_eq!(mapped.len(), 36);
    assert_eq!(mapped[0].texture.height, 64);
    assert_eq!(mapped[10].texture.height, 256);
    assert!(Rc::ptr_eq(&mapped[0].texture, &mapped[12].texture));
    assert_eq!(mapped[10].uv, [[0., 1.], [0., 0.], [1., 1.]]);
    world.evaluate(7.5, &mut mesh, false).unwrap();
    let after = mesh.0.iter().find_map(|f| f.2.as_ref()).unwrap();
    assert!(Rc::ptr_eq(&after.texture, &mapped[0].texture));
}
#[test]
fn textured_faces_require_valid_coordinates() {
    let src = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl sail\n";
    let mut materials = obj::Materials::new();
    materials.insert(
        "sail".into(),
        Rc::new(nes_render_wgpu::mesh3d::Texture3DInput {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        }),
    );
    let parse = |f: &str| obj::parse_with(&format!("{src}f {f}"), &materials);
    assert_eq!(
        parse("1/-3 2/-2 3/-1").unwrap().0[0].2.as_ref().unwrap().uv,
        [[0., 1.], [1., 1.], [0., 0.]]
    );
    for bad in ["1 2 3", "1/1 2/2 3/0", "1/1 2/2 3/4", "1/1 2/2 3/-4"] {
        assert!(parse(bad).is_err());
    }
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn shadow_pass_darkens_receivers_and_tracks_motion() {
    let scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let mut mesh = scene.extract().unwrap();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let vertices: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let make = |shadows| {
        nes_render_wgpu::mesh3d::MeshPass::configured(&ctx, 320, 240, &vertices, &maps, shadows)
            .unwrap()
    };
    let mut lit = make(false);
    let mut shadow = make(true);
    let rows = demo::camera(0.57, 0.49, 13.4).rows(4. / 3., scene.sun);
    let mut masks = Vec::new();
    for t in [0., 4., 0.] {
        for range in scene.evaluate(t, &mut mesh, false).unwrap() {
            let start = range.start;
            let patch: Vec<_> = mesh.0[range].iter().flat_map(Face::vertices).collect();
            for pass in [&mut lit, &mut shadow] {
                pass.update_triangles(start, &patch).unwrap();
            }
        }
        let a = lit.draw(rows).unwrap().rgba;
        let b = shadow.draw(rows).unwrap().rgba;
        assert_eq!(&a[..4], &b[..4]);
        assert!(a.iter().zip(&b).all(|(x, y)| x >= y));
        let mask: Vec<_> = a
            .chunks(4)
            .zip(b.chunks(4))
            .map(|(x, y)| x[1] - y[1] > 8)
            .collect();
        assert!(mask.iter().filter(|v| **v).count() > 150);
        masks.push(mask);
    }
    assert!(masks[0] != masks[1]);
    assert!(masks[0] == masks[2]);
    assert_eq!(ctx.errors_len(), 0);
}
