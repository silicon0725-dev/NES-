use super::*;
#[test]
fn studio_materials_and_normals() {
    let world = Scene3D::load(&assets().join("studio.scene")).unwrap();
    let frame = world.frame(0.).unwrap();
    let materials: Vec<_> = frame
        .draws
        .iter()
        .filter(|d| d.mesh_key == "@sphere")
        .map(|d| d.material.surface.pbr.unwrap())
        .collect();
    assert_eq!(materials, [[1., 0.29], [0., 0.22], [0., 0.65]]);
    let normal = studio::transform_normals(
        [[2., 0., 0.], [0., 1., 0.], [0., 0., 1.], [8.; 3]],
        [V(1., 1., 0.); 3],
    )[0];
    assert!((normal.0 * 2. - normal.1).abs() < 1e-6);
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn pbr_parameters_change_the_same_surface_and_rewind() {
    let scene=Scene3D::parse("camera shot 0 0 4 0 0 40\nsun -1 1 1 ffffff 4\nball root @sphere 0 0 0 0 0 0 1 1 1 ffffff gold.mat3d",&assets()).unwrap();
    let frame = scene.frame(0.).unwrap();
    let rows = camera(frame.camera.unwrap()).rows(1., lights(&frame).0);
    let mut vertices: Vec<_> = scene
        .build(&frame)
        .unwrap()
        .0
        .iter()
        .flat_map(Face::vertices)
        .collect();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mut pass =
        nes_render_wgpu::mesh3d::MeshPass::configured(&ctx, 128, 128, &vertices, &[], false)
            .unwrap();
    let mut render = |params| {
        for v in &mut vertices {
            v.surface.pbr = Some(params)
        }
        pass.update_triangles(0, &vertices).unwrap();
        pass.draw_lit(rows, &frame.lighting).unwrap().rgba
    };
    let smooth = render([1., 0.25]);
    for other in [render([0., 0.25]), render([1., 0.85])] {
        assert_eq!(smooth[..4], other[..4]);
        assert!(
            smooth
                .iter()
                .zip(other)
                .filter(|(a, b)| a.abs_diff(*b) > 10)
                .count()
                > 200
        );
    }
    assert_eq!(smooth, render([1., 0.25]));
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn environment_lights_a_metal_without_direct_lights_and_tracks_view() {
    use nes_render_wgpu::mesh3d::{EnvironmentMap, MeshPass};
    let scene = Scene3D::parse("sun 0 1 0 ffffff 0\nambient ffffff 0\nball root @sphere 0 0 0 0 0 0 1 1 1 ffffff gold.mat3d", &assets()).unwrap();
    let frame = scene.frame(0.).unwrap();
    let cam = |eye| {
        raster::Camera {
            eye,
            target: V(0., 0., 0.),
            fov_y: 0.8,
        }
        .rows(1., lights(&frame).0)
    };
    let mut verts: Vec<_> = scene
        .build(&frame)
        .unwrap()
        .0
        .iter()
        .flat_map(Face::vertices)
        .collect();
    for v in &mut verts {
        v.surface.pbr = Some([1., 0.1]);
    }
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let map = EnvironmentMap::bake(|[x, _, z]| {
        [
            0.1 + (x * 0.5 + 0.5) * 3.0,
            0.3,
            0.1 + (z * 0.5 + 0.5) * 2.0,
        ]
    });
    let mut plain = MeshPass::configured(&ctx, 96, 96, &verts, &[], true).unwrap();
    let mut env = MeshPass::with_environment(&ctx, 96, 96, &verts, &[], true, Some(&map)).unwrap();
    let rows = cam(V(0., 0., 4.));
    let baseline = plain.draw_lit(rows, &frame.lighting).unwrap().rgba;
    let smooth = env.draw_lit(rows, &frame.lighting).unwrap().rgba;
    let center = 4 * (48 * 96 + 48);
    assert_eq!(&baseline[center..center + 3], &[0, 0, 0]);
    assert!(smooth[center] > 50);
    for v in &mut verts {
        v.surface.pbr = Some([1., 0.95]);
    }
    env.update_triangles(0, &verts).unwrap();
    let rough = env.draw_lit(rows, &frame.lighting).unwrap().rgba;
    assert_eq!(&smooth[..4], &rough[..4]);
    assert!(
        smooth
            .iter()
            .zip(&rough)
            .filter(|(x, y)| x.abs_diff(**y) > 8)
            .count()
            > 150
    );
    let rotated = env
        .draw_lit(cam(V(4., 0., 0.)), &frame.lighting)
        .unwrap()
        .rgba;
    assert_ne!(&rough[..4], &rotated[..4]);
    assert_eq!(ctx.errors_len(), 0);
}
fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}
#[test]
fn scene_edits_reach_static_mesh_and_restore() {
    let mut scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let mut mesh = scene.extract().unwrap();
    let before = mesh.0[0].0[0].0;
    let root = scene.tree.root();
    for x in [3., 0.] {
        scene
            .tree
            .set_local3d(root, [x, 0., 0., 0., 0., 0., 1., 1., 1.])
            .unwrap();
        let ranges = scene.evaluate(0., &mut mesh, false).unwrap();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..mesh.0.len());
        assert!((mesh.0[0].0[0].0 - before - x).abs() < 1e-5);
    }
}
#[test]
fn transform_order() {
    let parent = Transform3D::trs([1., 2., 3., 0., 90., 0., 2., 3., 4.]);
    let child = Transform3D::trs([2., 1., 0., 0., 0., 90., 1., 1., 1.]);
    let [x, y, z] = parent.compose(child).point([1., 0., 0.]);
    assert!((x - 1.).abs() < 1e-5 && (y - 8.).abs() < 1e-5 && (z + 1.).abs() < 1e-5);
}
#[test]
fn shared_asset_and_committed_tree_changes() {
    let mut scene = Scene3D::load(&assets().join("harbor.scene")).unwrap();
    let root = scene.tree.root();
    let fleet = scene.tree.children_named(root, "fleet")[0];
    let boats = scene.tree.children(fleet);
    assert_eq!(boats.len(), 3);
    let boat = boats[0];
    let asset = scene.mesh(boat).unwrap().unwrap();
    assert!(Rc::ptr_eq(asset, scene.mesh(boats[1]).unwrap().unwrap()));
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
    compare_scene("harbor.scene");
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn local_lights_match_cpu_when_seeking() {
    compare_scene("night.scene");
}
fn compare_scene(name: &str) {
    let scene = Scene3D::load(&assets().join(name)).unwrap();
    let lights = lights(&scene.frame(0.).unwrap());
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
        let image = gpu
            .draw_lit(camera.rows(4. / 3., lights.0), &lights.1)
            .unwrap();
        cpu.render(&mesh.0, camera, lights);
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
    let rows = demo::camera(0.57, 0.49, 13.4).rows(4. / 3., lights(&scene.frame(0.).unwrap()).0);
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
#[test]
fn camera_projection_and_asset_binding() {
    let mut scene = Scene3D::parse(
        "camera shot 0 1 6 0 0 60\nship root sailboat.obj 0 0 0 0 0 0 1 1 1 ffffff",
        &assets(),
    )
    .unwrap();
    let camera = scene.frame(0.).unwrap().camera.map(super::camera).unwrap();
    assert_eq!(camera.eye.2, 6.);
    assert_eq!(camera.target.2, 5.);
    assert_eq!(camera.fov_y, 60f32.to_radians());
    scene
        .tree
        .set_prop(
            scene.tree.children_named(scene.tree.root(), "shot")[0],
            "active",
            Value::Bool(false),
        )
        .unwrap();
    assert!(scene.frame(0.).unwrap().camera.map(super::camera).is_none());
    let ship = scene.tree.children_named(scene.tree.root(), "ship")[0];
    scene
        .tree
        .set_prop(ship, "mesh_key", Value::Str("missing".into()))
        .unwrap();
    assert!(scene.extract().is_err());
    for bad in [
        "camera a 0 1 2 90 0 60",
        "camera a 0 1 2 0 0 0",
        "camera a 0 1 2 0 0 45\ncamera b 0 1 2 0 0 45",
    ] {
        assert!(Scene3D::parse(bad, &assets()).is_err());
    }
}
#[test]
fn light_nodes_and_limits() {
    let mut scene = Scene3D::load(&assets().join("night.scene")).unwrap();
    let spot = scene.tree.children_named(scene.tree.root(), "__light_1")[0];
    let t = &mut scene.tree;
    assert!(t.kind(spot).unwrap().is_a(nes_scene::NodeKindTag::Light3D));
    let lights = super::lights(&extract_frame3d(t, &(), scene.rig.ambient()).unwrap());
    assert!(lights.1.local[1].axis[1] < -0.5 && lights.1.local[1].axis[2] > 0.5);
    assert!(lights.1.local[0].radiance[0] > lights.1.local[0].radiance[2]);
    let copy = nes_scene::instantiate(&nes_scene::write_ron(t, &Default::default())).unwrap();
    let id = copy.children_named(copy.root(), "__light_1")[0];
    assert_eq!(copy.prop(id, "cone_deg"), Some(&Value::F32(22.)));
    assert_eq!(copy.kind_tag(id), Some(nes_scene::NodeKindTag::SpotLight3D));
    t.set_prop(spot, "visible", Value::Bool(false)).unwrap();
    assert_eq!(
        super::lights(&extract_frame3d(t, &(), scene.rig.ambient()).unwrap())
            .1
            .local[1]
            .radiance,
        [0.; 3]
    );
    for bad in [
        "sun 1 1 1\nsun 1 1 1",
        "point 0 1 0 0 ffffff 1",
        "spot 0 1 0 1 ffffff 1 0 0 90",
        "ambient 123456 NaN",
        "point 0 1 0 1 ffffff 1\npoint 1 1 0 1 ffffff 1\npoint 0 1 2 1 ffffff 1",
    ] {
        assert!(Scene3D::parse(bad, &assets()).is_err());
    }
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn shared_materials_match_cpu_when_seeking() {
    compare_scene("signals.scene");
}

#[test]
fn shared_slots_survive_ron_and_pulse_only_bound_instances() {
    use nes_scene::{instantiate_doc_with_resources, parse_ron, write_ron_with_resources, ResId};
    let text = read(&assets().join("signals.scene"), 65536).unwrap();
    let still = text
        .lines()
        .filter(|l| !l.starts_with("motion "))
        .collect::<Vec<_>>()
        .join("\n");
    let scene = Scene3D::parse(&still, &assets()).unwrap();
    let ron = write_ron_with_resources(&scene.tree, &scene.library.table, &Default::default());
    let (tree, table, report) = instantiate_doc_with_resources(&parse_ron(&ron).unwrap()).unwrap();
    assert!(report.is_clean());
    let fleet = tree.children_named(tree.root(), "fleet")[0];
    let slot = |name: &str| {
        ResId::from_value(
            tree.prop(tree.children_named(fleet, name)[0], "material")
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(slot("mint"), slot("gold"));
    assert_ne!(slot("mint"), slot("coral"));
    assert_eq!(table.iter().count(), 2);
    assert_eq!(
        table.path_of(slot("gold")).unwrap().as_str(),
        "lantern.mat3d"
    );
    let mut mesh = scene.extract().unwrap();
    let end = mesh.0.len();
    let count = scene
        .mesh(
            scene
                .tree
                .children(scene.tree.children_named(scene.tree.root(), "fleet")[0])[0],
        )
        .unwrap()
        .unwrap()
        .0
        .len();
    let start = end - 2 * count;
    assert!(mesh.0[start - 1].3.unlit);
    assert!(mesh.0[start..].iter().all(|f| f.3.emission == 0.85));
    let changes = scene.evaluate(1.5, &mut mesh, false).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0], start..end);
    assert!(mesh.0[start..].iter().all(|f| f.3.emission < 1e-6));
    scene.evaluate(3., &mut mesh, false).unwrap();
    assert!(mesh.0[start..].iter().all(|f| f.3.emission == 0.85));
}
#[test]
fn invalid_material_bindings() {
    for invalid in [
        "pulse lantern.mat3d 0",
        "pulse lantern.mat3d 1\npulse ./lantern.mat3d 2",
        "group root - 0 0 0 0 0 0 1 1 1 ffffff lantern.mat3d",
        "pulse sailboat.obj 3",
        "pulse ../README.md 1",
    ] {
        assert!(Scene3D::parse(invalid, &assets()).is_err());
    }
}
