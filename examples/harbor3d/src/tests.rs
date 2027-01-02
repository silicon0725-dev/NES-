use super::*;

#[test]
fn rigid_lod_chain_and_parent_motion() {
    let scene = Scene3D::load(&assets().join("wave.scene")).unwrap();
    let a = scene.frame(0.).unwrap();
    let b = scene.frame(1.).unwrap();
    let (mesh, batches) = scene.rigid_batches(&a, true).unwrap();
    assert_eq!(mesh.0.len(), 2448);
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[1].worlds.len(), 1024);
    assert_eq!(batches[1].lods.len(), 2);
    assert_eq!(scene.rigid_batches(&a, false).unwrap().0 .0.len(), 1668);
    let changed = rigid_updates(&a, &b).unwrap();
    assert_eq!(changed.len(), 352);
    assert_eq!(changed[0].0, 33);
    assert!(rigid_updates(&a, &a).unwrap().is_empty());
    for (index, world) in rigid_updates(&b, &a).unwrap() {
        assert_eq!(world, a.draws[index].world);
    }
    let mut bad = b.clone();
    bad.draws[0].tint = [0; 3];
    assert!(rigid_updates(&a, &bad).is_err());
    bad.draws.pop();
    assert!(rigid_updates(&a, &bad).is_err());
    let prefix = "pot root vase30.glb 0 0 0 0 0 0 1 1 1 ffffff\n";
    for lod in [
        "lod missing 60 vase16.glb",
        "lod vase30.glb -1 vase16.glb",
        "lod vase30.glb 40 vase.glb",
        "lod vase30.glb 50 vase16.glb\nlod vase30.glb 60 vase10.glb",
        "lod vase30.glb 50 bloom.gltf",
    ] {
        assert!(
            Scene3D::parse(&format!("{prefix}{lod}"), &assets()).is_err(),
            "{lod}"
        );
    }
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn rigid_lod_switch_and_sparse_rewind() {
    use nes_render_wgpu::{mesh3d::MeshPass, GpuContext};
    let scene = Scene3D::parse(
        "camera shot 0 1 5 0 0 42
pot root vase30.glb 0 0 0 0 0 0 1 1 1 ffffff
motion pot 0 0.2 0 4 0
lod vase30.glb 112 vase16.glb
lod vase30.glb 68 vase10.glb",
        &assets(),
    )
    .unwrap();
    let a = scene.frame(0.).unwrap();
    let b = scene.frame(1.).unwrap();
    let (mesh, batches) = scene.rigid_batches(&a, true).unwrap();
    let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let ctx = GpuContext::open().unwrap();
    let mut pass =
        MeshPass::with_instances(&ctx, [160, 120], &v, &maps, true, None, &batches).unwrap();
    assert_eq!(pass.texture_stats().images, 2);
    let mut rows = camera(a.camera.unwrap()).rows(4. / 3., lights(&a).0);
    let first = pass.draw(rows).unwrap().rgba;
    assert_eq!(pass.draw_stats().lod_counts, [0, 1, 0]);
    let edit = rigid_updates(&a, &b).unwrap();
    assert!(pass.update_instances(&[edit[0], (1, edit[0].1)]).is_err());
    assert!(pass.update_instances(&[(0, [[0.; 3]; 4])]).is_err());
    assert_eq!(first, pass.draw(rows).unwrap().rgba);
    assert_eq!(pass.draw_stats().instance_bytes, 0);
    pass.update_instances(&edit).unwrap();
    assert_ne!(first, pass.draw(rows).unwrap().rgba);
    assert_eq!(pass.draw_stats().instance_bytes, 48);
    pass.update_instances(&rigid_updates(&b, &a).unwrap())
        .unwrap();
    assert_eq!(first, pass.draw(rows).unwrap().rgba);
    for (d, triangles) in [(12., 300), (2., 900), (5., 480)] {
        rows[2][3] = d;
        pass.draw(rows).unwrap();
        let stats = pass.draw_stats();
        assert_eq!(stats.triangles, triangles);
        assert_eq!(stats.instance_bytes, 0);
        assert_eq!(stats.shadow_draws, 1);
    }
    assert_eq!(first, pass.draw(rows).unwrap().rgba);
    assert_eq!(ctx.errors_len(), 0);
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn indirect_culling_matches_cpu_across_frames() {
    use nes_render_wgpu::{mesh3d::MeshPass, GpuContext};
    let scene = Scene3D::load(&assets().join("wave.scene")).unwrap();
    let a = scene.frame(0.).unwrap();
    let b = scene.frame(1.).unwrap();
    let (mesh, batches) = scene.rigid_batches(&a, true).unwrap();
    let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let ctx = GpuContext::open().unwrap();
    let make = |shadow| {
        MeshPass::with_instances(&ctx, [160, 120], &v, &maps, shadow, None, &batches).unwrap()
    };
    let mut cpu = make(true);
    let mut gpu = make(true);
    for pass in [&mut cpu, &mut gpu] {
        assert!(pass.set_lod_hysteresis(f32::NAN).is_err());
        pass.set_lod_hysteresis(0.1).unwrap();
    }
    gpu.enable_gpu_culling(true).unwrap();
    assert!(gpu.enable_gpu_culling(false).is_err());
    assert!(gpu.set_lod_hysteresis(0.).is_err());
    let rows = camera(a.camera.unwrap()).rows(4. / 3., lights(&a).0);
    let mut away = rows;
    away[2][3] -= 100.;
    let mut zoom = rows;
    for row in &mut zoom[..2] {
        for v in row {
            *v *= 5.;
        }
    }
    let changed = rigid_updates(&a, &b).unwrap();
    let undo = rigid_updates(&b, &a).unwrap();
    for (view, edits, uploads) in [
        (rows, &[][..], 1025),
        (zoom, &changed[..], 352),
        (away, &[], 0),
        (rows, &undo[..], 352),
        (rows, &[], 0),
    ] {
        cpu.update_instances(edits).unwrap();
        gpu.update_instances(edits).unwrap();
        let expected = cpu.draw(view).unwrap();
        let actual = gpu.draw(view).unwrap();
        let c = cpu.draw_stats();
        let g = gpu.draw_stats();
        assert_eq!(g.instance_bytes, uploads * 48);
        assert!(g.counts_available);
        assert_eq!(g.indirect_commands, 6);
        assert_eq!(
            (g.visible, g.lod_counts, g.draws, g.triangles),
            (c.visible, c.lod_counts, c.draws, c.triangles)
        );
        assert_eq!(
            (g.shadow_instances, g.shadow_triangles, g.shadow_draws),
            (c.shadow_instances, c.shadow_triangles, c.shadow_draws)
        );
        assert!(g.shadow_instances > 0 && g.shadow_instances < 1025);
        if view == away {
            assert_eq!(g.visible, 0);
        }
        assert!(
            expected.rgba == actual.rgba,
            "different image: {c:?} vs {g:?}"
        );
    }
    // Without counter staging, indirect commands still render. No shadow output allocated.
    let mut direct = make(false);
    let mut stream = make(false);
    stream.enable_gpu_culling(false).unwrap();
    assert!(direct.draw(rows).unwrap().rgba == stream.draw(rows).unwrap().rgba);
    assert!(!stream.draw_stats().counts_available);
    assert_eq!(stream.draw_stats().indirect_commands, 4);
    assert_eq!(ctx.errors_len(), 0);
}

#[test]
fn batching_respects_surface_and_motion() {
    let world = Scene3D::load(&assets().join("array.scene")).unwrap();
    let mut frame = world.frame(0.).unwrap();
    let (mesh, b) = world.rigid_batches(&frame, true).unwrap();
    assert_eq!(mesh.0.len(), 2208);
    assert_eq!(b.len(), 2);
    assert_eq!(b[1].worlds.len(), 135);
    frame.draws[2].tint = [1, 2, 3];
    assert_eq!(world.rigid_batches(&frame, true).unwrap().1.len(), 4);
    frame.draws[2].dynamic = true;
    assert!(world.rigid_batches(&frame, true).is_ok());
    frame.draws[2].joints.push([[0.; 3]; 4]);
    assert!(world.rigid_batches(&frame, true).is_err());
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn instance_camera_reuses_geometry_and_keeps_casters() {
    use nes_render_wgpu::{mesh3d::MeshPass, GpuContext};
    let world = Scene3D::load(&assets().join("array.scene")).unwrap();
    let frame = world.frame(0.).unwrap();
    let (mesh, b) = world.rigid_batches(&frame, true).unwrap();
    let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let ctx = GpuContext::open().unwrap();
    let mut pass = MeshPass::with_instances(&ctx, [160, 120], &v, &maps, true, None, &b).unwrap();
    let rows = camera(frame.camera.unwrap()).rows(4. / 3., lights(&frame).0);
    let a = pass.draw(rows).unwrap();
    let stats = pass.draw_stats();
    assert_eq!((stats.visible, stats.draws, stats.shadow_draws), (55, 2, 2));
    // All of the stage casts, so its one transform is shared. The vase batch
    // intersects the light bounds only partially and needs a separate list.
    assert_eq!(stats.shadow_instances, 120);
    assert_eq!(stats.shadow_triangles, 768 + 119 * 1440);
    assert_eq!(stats.instance_bytes, (1 + 136 + 119) * 48);
    assert_eq!(a.rgba, pass.draw(rows).unwrap().rgba);
    assert_eq!(pass.draw_stats().instance_bytes, 0);
    let mut away = rows;
    away[2][3] -= 100.;
    pass.draw(away).unwrap();
    let hidden = pass.draw_stats();
    assert_eq!(hidden.shadow_instances, stats.shadow_instances);
    assert_eq!(hidden.shadow_triangles, stats.shadow_triangles);
    assert_eq!(
        (hidden.visible, hidden.draws, hidden.shadow_draws),
        (0, 0, 2)
    );
    assert_eq!(a.rgba, pass.draw(rows).unwrap().rgba);
    assert!(pass.update_triangles(0, &v[..3]).is_err());
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
fn skin_bind_pose_blending_and_rewind() {
    let world = Scene3D::load(&assets().join("bloom.scene")).unwrap();
    let bind = world.frame(0.).unwrap();
    let sample = world.frame(1.).unwrap();
    let flowers = sample
        .draws
        .iter()
        .filter(|d| !d.joints.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(flowers.len(), 3);
    assert_eq!(flowers.iter().filter(|d| d.dynamic).count(), 2);
    let mut rotations = Vec::new();
    for d in &flowers {
        let m = d.joints[3];
        rotations.push(m[0][1].atan2(m[0][0]).to_degrees().round() as i32);
    }
    rotations.sort();
    assert_eq!(rotations, [-27, 0, 27]);
    for d in &bind.draws {
        for joint in &d.joints {
            for (i, x) in joint.iter().flatten().enumerate() {
                assert!((*x - if [0, 4, 8].contains(&i) { 1. } else { 0. }).abs() < 1e-5);
            }
        }
    }
    let mut mesh = world.build(&bind).unwrap();
    let coords = |m: &Mesh| {
        m.0.iter()
            .map(|f| f.0.map(|V(x, y, z)| [x, y, z]))
            .collect::<Vec<_>>()
    };
    let before = coords(&mesh);
    let changed = world.bake(&sample, &mut mesh, false).unwrap();
    let n = world.meshes["bloom.gltf"].0.len();
    assert_eq!(changed.iter().map(|r| r.len()).sum::<usize>(), 2 * n);
    let after = coords(&mesh);
    assert_ne!(before, after);
    for (i, p) in after.iter().enumerate() {
        if !changed.iter().any(|r| r.contains(&i)) {
            assert_eq!(*p, before[i]);
        }
    }
    world.evaluate(0., &mut mesh, false).unwrap();
    assert_eq!(before, coords(&mesh));
    // A fractional weight on the first stem segment must interpolate translation.
    let skin = &world.skins["bloom.gltf"];
    let mut palette = flowers.iter().find(|d| !d.dynamic).unwrap().joints.clone();
    palette[1][3][0] = 1.;
    // Below 0.22 the stem is fixed. Inside the next 0.53 units, the
    // generator quantizes the influence of joint 1 to normalized u8.
    let (index, f) = world.meshes["bloom.gltf"]
        .0
        .iter()
        .enumerate()
        .find(|(_, f)| (0.4..0.6).contains(&f.0[1].1))
        .unwrap();
    let expected = ((f.0[1].1 - 0.22) / 0.53 * 255.).round() / 255.;
    let (p, _) = skin.deform(index, &palette, f.0, f.4).unwrap();
    assert!((p[1].0 - f.0[1].0 - expected).abs() < 1e-5);
}
#[test]
fn clip_playback_and_transition() {
    let pose = |args: &str, t: f32| {
        let scene = Scene3D::parse(
            &format!("a root bloom.gltf 0 0 0 0 0 0 1 1 1 ffffff\nplay a {args}"),
            &assets(),
        )
        .unwrap();
        scene.frame(t).unwrap().draws.remove(0).joints
    };
    let peak = pose("0 1 0 loop", 1.);
    assert_eq!(peak, pose("0 0 1 once", 99.));
    assert_eq!(peak, pose("0 2 0 loop", 2.5));
    assert_eq!(peak, pose("0 -1 0 loop", 3.));
    assert_eq!(pose("0 1 0 once", 5.), pose("0 1 0 loop", 0.));
    let mix = "0 1 0 loop to 1 2 1";
    assert_eq!(peak, pose(mix, 1.));
    assert_eq!(pose(mix, 3.), pose("1 1 0 loop", 1.));
    assert_eq!(pose("0 1 0 loop to 1 2 0", 2.), pose("1 1 0 loop", 0.));
    let mid = pose(mix, 2.5);
    let angle = mid[1][0][1].atan2(mid[1][0][0]).to_degrees();
    assert!((angle + 4.75).abs() < 1e-4);
    let spring = pose("1 1 0 loop", 0.5);
    assert!((spring[2][3][1] - 0.125).abs() < 1e-5);
    assert_eq!(spring[3][2][2], 1.);
    assert_eq!(pose("1 1 0 loop", 1.)[3][2][2], 1.13);
}
#[test]
fn reject_invalid_bend_commands() {
    for cmd in [
        "play a 2 1 0 loop",
        "play a 0 NaN 0 loop",
        "play a 0 1 0 loop to 1 1 -1",
        "play a 0 1 0 loop\nplay a 1 1 0 once",
        "bend a 4 10 1 0",
        "bend a 1 10 0 0",
        "bend a 0 10 1 0\nbend a 0 5 2 0",
    ] {
        let text = format!("a root bloom.gltf 0 0 0 0 0 0 1 1 1 ffffff\n{cmd}");
        assert!(Scene3D::parse(&text, &assets()).is_err());
    }
}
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
fn alpha_layers_follow_depth_and_partial_updates() {
    use nes_render_wgpu::mesh3d::{
        AlphaMode::*, MeshPass, PbrMaps, SurfaceMap, Texture3DInput, Vertex3D,
    };
    let mut vertices = Vec::new();
    let mut maps = Vec::new();
    let mut add = |z: f32, color, alpha, a: u8, reverse: bool, double_sided| {
        let mut xy = [[-1., -1.], [1., -1.], [0., 1.]];
        if reverse {
            xy.swap(1, 2);
        }
        for [x, y] in xy {
            vertices.push(Vertex3D {
                water_depth: None,
                position: [x * z, y * z, z],
                normal: [0., 0., 1.],
                color,
                surface: nes_render_wgpu::mesh3d::SurfaceResponse {
                    unlit: true,
                    ..Default::default()
                },
            });
        }
        maps.push(Some(SurfaceMap {
            uv: [[0.; 2]; 3],
            texture: Rc::new(Texture3DInput {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, a],
            }),
            detail: Some(Rc::new(PbrMaps {
                alpha,
                double_sided,
                samplers: Default::default(),
                maps: Default::default(),
                normal_scale: 1.,
                strength: 1.,
                emission: [0.; 3],
            })),
        }));
    };
    // Intentionally submit near red before far blue. Opaque ignores texture alpha.
    add(1., [1., 0., 0.], Blend(0.5), 255, false, false);
    add(4., [0.; 3], Opaque, 0, false, false);
    add(2., [0., 0., 1.], Blend(1.), 128, true, true);
    add(
        0.5,
        [1.; 3],
        Mask {
            factor: 0.5,
            cutoff: 0.5,
        },
        254,
        false,
        false,
    );
    add(0.4, [1.; 3], Opaque, 255, true, false);
    add(5., [0., 1., 0.], Blend(1.), 255, false, false);
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mut pass = MeshPass::configured(&ctx, 64, 32, &vertices, &maps, true).unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 1., 0.1],
    ];
    for (z, expected) in [
        (1., [128, 0, 64, 255]),
        (3., [64, 0, 128, 255]),
        (1., [128, 0, 64, 255]),
    ] {
        for v in &mut vertices[..3] {
            v.position[2] = z;
        }
        pass.update_triangles(0, &vertices[..3]).unwrap();
        let image = pass.draw(rows).unwrap();
        let k = (16 * 64 + 32) * 4;
        let actual = &image.rgba[k..k + 4];
        assert!(
            actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
            "{actual:?} vs {expected:?}"
        );
    }
    // Linear red 0.5 over blue 128/255 on black, mapped only AFTER source-over.
    let options = nes_render_wgpu::mesh3d::MeshOptions3D {
        shadows: true,
        post: Some(Default::default()),
        ..Default::default()
    };
    let mut linear =
        MeshPass::with_options(&ctx, [64, 32], &vertices, &maps, &[], options).unwrap();
    let image = linear.draw(rows).unwrap();
    let k = (16 * 64 + 32) * 4;
    let actual = &image.rgba[k..k + 4];
    assert!(
        actual
            .iter()
            .zip([206, 0, 165, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "{actual:?}"
    );
}

#[test]
fn orbit_scene_shares_emission_and_moves() {
    let scene = Scene3D::load(&assets().join("orbit.scene")).unwrap();
    let a = scene.frame(0.).unwrap();
    let b = scene.frame(1.).unwrap();
    let mesh = scene.build(&a).unwrap();
    assert!(mesh.0.iter().any(|f| f.3.emission > 1.));
    assert!(a
        .draws
        .iter()
        .zip(&b.draws)
        .any(|(x, y)| x.world != y.world));
    let glowing: Vec<_> = a.draws.iter().filter(|d| d.mesh_key == "@ring").collect();
    assert_eq!(glowing.len(), 4);
    assert_eq!(glowing[0].material, glowing[1].material);
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn ssao_preserves_direct_emission_and_clears_disocclusion() {
    use nes_render_wgpu::mesh3d::{
        Lighting, MeshOptions3D, MeshPass, Ssao3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., -1., 0.1],
    ];
    // Red has direct light + emission, green ambient + emission, blue emission only.
    let lighting = Lighting {
        ambient: [0., 0.45, 0.],
        sunlight: [0.3, 0., 0.],
        ..Default::default()
    };
    let plane = |half: f32, z: f32| {
        [
            [-1., -1.],
            [1., -1.],
            [1., 1.],
            [-1., -1.],
            [1., 1.],
            [-1., 1.],
        ]
        .map(|[x, y]| Vertex3D {
            water_depth: None,
            position: [x * half, y * half, z],
            normal: [0., 0., -1.],
            color: [0.8; 3],
            surface: SurfaceResponse {
                emission: 0.1,
                ..Default::default()
            },
        })
    };
    let mut vertices = [plane(1.75, 2.), plane(0.4, 1.84)].concat();
    let make = |strength| {
        MeshPass::with_ssao(
            &ctx,
            [161, 121],
            &vertices,
            &[],
            &[],
            MeshOptions3D {
                post: Some(Default::default()),
                ..Default::default()
            },
            Ssao3D {
                strength,
                radius: 0.75,
            },
        )
        .unwrap()
    };
    let mut plain = make(0.);
    let mut ao = make(2.);
    let baseline = plain.draw_lit(rows, &lighting).unwrap().rgba;
    let shaded = ao.draw_lit(rows, &lighting).unwrap().rgba;
    let mut darker = 0;
    for (i, (a, b)) in baseline.chunks(4).zip(shaded.chunks(4)).enumerate() {
        assert_eq!(a[0], b[0]);
        assert_eq!(&a[2..], &b[2..]);
        assert!(b[1] <= a[1]);
        let x = (i % 161).abs_diff(80);
        let y = (i / 161).abs_diff(60);
        if x > 55 || y > 44 || (x <= 17 && y <= 13) {
            assert_eq!(a, b, "sky, distant plane or raised face changed at {i}");
        }
        if a[1] - b[1] > 4 {
            darker += 1;
        }
    }
    assert!(darker > 75, "only {darker} contact pixels");
    // Moving the occluder behind the plane must remove every trace of the previous AO.
    ao.update_triangles(2, &plane(0.4, 3.)).unwrap();
    assert!(ao.draw_lit(rows, &lighting).unwrap().rgba == baseline);
    ao.update_triangles(2, &vertices[6..]).unwrap();
    assert!(ao.draw_lit(rows, &lighting).unwrap().rgba == shaded);
    for v in &mut vertices {
        v.surface.unlit = true;
    }
    for pass in [&mut plain, &mut ao] {
        pass.update_triangles(0, &vertices).unwrap();
    }
    assert!(
        plain.draw_lit(rows, &lighting).unwrap().rgba == ao.draw_lit(rows, &lighting).unwrap().rgba
    );
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn hdr_preserves_highlights_and_clears_bloom_on_reuse() {
    use nes_render_wgpu::mesh3d::{
        MeshOptions3D, MeshPass, PostProcess3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 1., 0.1],
    ];
    let triangle = |emission| {
        [[-0.22, -0.25, 1.], [0.22, -0.25, 1.], [0., 0.25, 1.]].map(|position| Vertex3D {
            water_depth: None,
            position,
            normal: [0., 0., 1.],
            color: [1., 0., 0.],
            surface: SurfaceResponse {
                unlit: true,
                emission,
                ..Default::default()
            },
        })
    };
    let make = |bloom, threshold, fxaa| {
        MeshPass::with_options(
            &ctx,
            [97, 65],
            &triangle(7.),
            &[],
            &[],
            MeshOptions3D {
                post: Some(PostProcess3D {
                    exposure: -3.,
                    bloom,
                    threshold,
                    fxaa,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut plain = make(0., 1., false);
    let mut with = make(1., 1., false);
    let baseline = plain.draw(rows).unwrap().rgba;
    let bright = with.draw(rows).unwrap().rgba;
    let center = (32 * 97 + 48) * 4;
    // Unlit 1 + emission 7, exposed at -3 EV = 1.0, not 0.125 (clamped before exposure).
    assert!(baseline[center].abs_diff(232) <= 1);
    let nearby = center + 14 * 4;
    assert!(bright[nearby] > baseline[nearby] + 8);
    assert_eq!(
        bright[nearby + 1..nearby + 4],
        baseline[nearby + 1..nearby + 4]
    );
    assert_eq!(make(1., 9., false).draw(rows).unwrap().rgba, baseline);
    // On an odd-sized target the AA pass must only change pixels on edges.
    let mut aa = make(0., 1., true);
    let filtered = aa.draw(rows).unwrap().rgba;
    let mut changed = 0;
    assert_eq!(filtered.len(), 97 * 65 * 4);
    for i in 0..97 * 65 {
        let pixel = i * 4..i * 4 + 4;
        let src = &baseline[pixel.clone()];
        let dst = &filtered[pixel];
        if src == dst {
            continue;
        }
        changed += 1;
        let x = i % 97;
        let y = i / 97;
        assert!(x > 0 && x < 96 && y > 0 && y < 64);
        let samples = [i, i - 1, i + 1, i - 97, i + 97].map(|j| baseline[j * 4]);
        assert!(dst[0] > *samples.iter().min().unwrap() && dst[0] < *samples.iter().max().unwrap());
        assert_eq!(dst[3], 255);
    }
    assert!(changed > 10);
    assert_eq!(aa.draw(rows).unwrap().rgba, filtered);
    assert_eq!(ctx.errors_len(), 0);
    for pass in [&mut plain, &mut with] {
        pass.update_triangles(0, &triangle(0.)).unwrap();
    }
    assert_eq!(
        plain.draw(rows).unwrap().rgba,
        with.draw(rows).unwrap().rgba
    );
    with.update_triangles(0, &triangle(7.)).unwrap();
    assert_eq!(with.draw(rows).unwrap().rgba, bright);
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn negative_uv_address_modes_and_bilinear_weights() {
    use nes_render_wgpu::mesh3d::{
        Address3D::*, MeshPass, PbrMaps, Sampler3D, SurfaceMap, Texture3DInput, Vertex3D,
    };
    let texture = Rc::new(Texture3DInput {
        width: 4,
        height: 1,
        rgba: vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    });
    let mut maps = Vec::new();
    let mut vertices = Vec::new();
    for (i, axis) in [Repeat, Clamp, Mirror, Clamp].into_iter().enumerate() {
        let x = i as f32 * 0.5 - 0.75;
        for position in [[x - 0.24, -0.8, 1.], [x + 0.24, -0.8, 1.], [x, 0.8, 1.]] {
            vertices.push(Vertex3D {
                water_depth: None,
                position,
                normal: [0., 0., 1.],
                color: [1.; 3],
                surface: nes_render_wgpu::mesh3d::SurfaceResponse {
                    unlit: true,
                    ..Default::default()
                },
            });
        }
        let state = Sampler3D {
            address: [axis, Clamp],
            mag_linear: i == 3,
            ..Default::default()
        };
        let detail = Rc::new(PbrMaps {
            alpha: Default::default(),
            double_sided: true,
            samplers: [state; 5],
            maps: Default::default(),
            normal_scale: 1.,
            strength: 1.,
            emission: [0.; 3],
        });
        maps.push(Some(SurfaceMap {
            texture: texture.clone(),
            uv: [[if i == 3 { 0.25 } else { -0.375 }, 0.5]; 3],
            detail: Some(detail),
        }));
    }
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mut pass = MeshPass::configured(&ctx, 128, 32, &vertices, &maps, false).unwrap();
    assert_eq!(pass.texture_stats().images, 1);
    let img = pass
        .draw([
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 1., 0.1],
        ])
        .unwrap();
    for (i, expected) in [[0, 0, 255], [255, 0, 0], [0, 255, 0], [128, 128, 0]]
        .into_iter()
        .enumerate()
    {
        let k = (16 * 128 + i * 32 + 16) * 4;
        let rgb = &img.rgba[k..k + 3];
        assert!(
            rgb.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
            "{i}: {rgb:?}"
        );
    }
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn each_detail_map_changes_the_rendered_material() {
    use nes_render_wgpu::mesh3d::{MeshPass, PbrMaps};
    let scene = Scene3D::load(&assets().join("relief.scene")).unwrap();
    let frame = scene.frame(0.).unwrap();
    let rows = camera(frame.camera.unwrap()).rows(1., lights(&frame).0);
    let mesh = scene.build(&frame).unwrap();
    let vertices: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let original = mesh
        .0
        .iter()
        .filter_map(|f| f.2.as_ref()?.detail.as_ref())
        .find(|d| d.maps[0].is_some())
        .unwrap();
    let render = |skip: usize| {
        let mut maps = original.maps.clone();
        if skip < 4 {
            maps[skip] = None;
        }
        let detail = Rc::new(PbrMaps { maps, ..**original });
        let textures: Vec<_> = mesh
            .0
            .iter()
            .map(|f| {
                f.2.clone().map(|mut m| {
                    if m.detail.as_ref().is_some_and(|d| Rc::ptr_eq(d, original)) {
                        m.detail = Some(detail.clone());
                    }
                    m
                })
            })
            .collect();
        MeshPass::configured(&ctx, 128, 128, &vertices, &textures, false)
            .unwrap()
            .draw_lit(rows, &frame.lighting)
            .unwrap()
            .rgba
    };
    let all = render(4);
    for slot in 0..4 {
        let changed = all
            .iter()
            .zip(render(slot))
            .filter(|(a, b)| a.abs_diff(*b) > 1)
            .count();
        assert!(changed > 50, "slot {slot}: {changed} changed channels");
    }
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
    // A procedural draw overrides the atlas only for that frame, including metal reflections.
    let noon = env.draw_sky(rows, &frame.lighting, 12.).unwrap().rgba;
    let night = env.draw_sky(rows, &frame.lighting, 0.).unwrap().rgba;
    assert!(noon[2] > night[2]);
    assert!(noon[center] > night[center]);
    assert_eq!(
        night,
        env.draw_sky(rows, &frame.lighting, 24.).unwrap().rgba
    );
    assert_eq!(smooth, env.draw_lit(rows, &frame.lighting).unwrap().rgba);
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
#[test]
fn terrain_registers_rigid_lods_and_rejects_invalid_inputs() {
    let scene = Scene3D::parse(
        "land root - 0 1 0 0 0 0 1 1 1 ffffff\nterrain land alpine.png 32 11 200 126",
        &assets(),
    )
    .unwrap();
    let frame = scene.frame(0.).unwrap();
    assert_eq!(frame.draws.len(), 64);
    assert!(frame.draws.iter().all(|d| d.world[3][1] == 1.));
    let (_, batches) = scene.rigid_batches(&frame, true).unwrap();
    assert!(batches.iter().all(|b| b.triangles == 512
        && b.lods.len() == 2
        && b.lods[0].triangles == 216
        && b.lods[1].triangles == 104));
    for desc in [
        "root alpine.png 32 11 100 126",
        "root alpine.png 0 11 200 126",
        "bad alpine.png 32 11 200 126",
        "root hull.jpg 32 11 200 126",
        "root canvas.png 32 11 200 126",
        "root alpine.png 32 11 200 126 water 12",
        "root alpine.png 32 11 200 126 water 0",
        "root alpine.png 32 11 200 126 water NaN",
    ] {
        assert!(Scene3D::parse(&format!("terrain {desc}"), &assets()).is_err());
    }
}
#[test]
#[ignore = "needs wgpu-native"]
fn water_replays_with_fixed_sky_and_no_mesh_uploads() {
    use nes_render_wgpu::mesh3d::MeshPass;
    let scene = Scene3D::parse(
        "terrain root alpine.png 32 11 200 126 water 1.95",
        &assets(),
    )
    .unwrap();
    let frame = scene.frame(0.).unwrap();
    let mesh = scene.build(&frame).unwrap();
    let vertices: Vec<_> = mesh
        .0
        .iter()
        .filter(|f| f.5.is_some())
        .flat_map(Face::vertices)
        .collect();
    assert!(!vertices.is_empty() && vertices.len() < 128 * 128 * 6);
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mut pass = MeshPass::configured(&ctx, 96, 96, &vertices, &[], true).unwrap();
    let rows = demo::camera(0.08, 0.33, 6.6).rows(1., lights(&frame).0);
    assert!(pass.set_water_time(f32::NAN).is_err());
    let mut draw = |t| {
        pass.set_water_time(t).unwrap();
        pass.draw_sky(rows, &frame.lighting, 16.8).unwrap().rgba
    };
    let start = draw(0.);
    assert_ne!(start, draw(0.25));
    assert_eq!(start, draw(12.));
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn water_ssr_reflects_a_moving_wall_and_falls_back_on_miss() {
    check_wall_reflection(false);
}
#[test]
#[ignore = "needs wgpu-native"]
fn hybrid_water_tracks_moving_reflector_and_clears_history() {
    check_wall_reflection(true);
}
fn check_wall_reflection(hybrid: bool) {
    use nes_render_wgpu::mesh3d::{
        MeshOptions3D, MeshPass, PostProcess3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    // A flat water surface one unit below the camera. Zero depth suppresses waves.
    let quad = [
        [-1., 0.],
        [1., 0.],
        [1., 1.],
        [-1., 0.],
        [1., 1.],
        [-1., 1.],
    ];
    let water = quad.map(|[x, z]| Vertex3D {
        water_depth: Some(0.),
        position: [12. * x, -1., 0.5 + z * 11.],
        normal: [0., 1., 0.],
        color: [0.; 3],
        surface: Default::default(),
    });
    let wall = |x_offset: f32| {
        quad.map(|[x, y]| Vertex3D {
            water_depth: None,
            position: [x * 2. + x_offset, -1. + y * 4., 5.],
            normal: [0., 0., -1.],
            color: [1., 0., 0.],
            surface: SurfaceResponse {
                unlit: true,
                ..Default::default()
            },
        })
    };
    let vertices = [water, wall(0.)].concat();
    let make = |ssr| {
        MeshPass::with_options(
            &ctx,
            [161, 121],
            &vertices,
            &[],
            &[],
            MeshOptions3D {
                post: Some(PostProcess3D {
                    ssr,
                    hybrid,
                    deferred: hybrid,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut off = make(false);
    let mut on = make(true);
    let base = off.draw(rows).unwrap().rgba;
    let reflected = on.draw(rows).unwrap().rgba;
    let mut red = 0;
    assert_eq!(base.len(), 161 * 121 * 4);
    assert_eq!(base.len(), reflected.len());
    for (i, (a, b)) in base.chunks(4).zip(reflected.chunks(4)).enumerate() {
        if i / 161 < 72 || (i % 161).abs_diff(80) > 36 {
            assert_eq!(a, b, "non-reflected pixel {i}");
        }
        if b[0] > a[0].saturating_add(8) && b[2] < a[2] {
            red += 1;
        }
    }
    assert!(red > 300, "only {red} pixels reflected the red wall");
    for pass in [&mut off, &mut on] {
        pass.update_triangles(2, &wall(20.)).unwrap();
    }
    assert!(on.draw(rows).unwrap().rgba == off.draw(rows).unwrap().rgba);
    on.update_triangles(2, &wall(0.)).unwrap();
    assert!(on.draw(rows).unwrap().rgba == reflected);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn water_refraction_bends_to_marker_and_absorbs_by_distance() {
    use nes_render_wgpu::mesh3d::{
        MeshOptions3D, MeshPass, PostProcess3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let plane = |y: f32, start: f32, end: f32, color: [f32; 3], water: bool| {
        [
            [-1., start],
            [1., start],
            [1., end],
            [-1., start],
            [1., end],
            [-1., end],
        ]
        .map(|[x, z]| Vertex3D {
            water_depth: water.then_some(0.),
            position: [12. * x, y, z],
            normal: [0., 1., 0.],
            color,
            surface: SurfaceResponse {
                unlit: !water,
                ..Default::default()
            },
        })
    };
    let water = plane(-1., 0.5, 12., [0.; 3], true);
    let bed = |depth: f32, color| plane(-1. - depth, 0.5, 30., color, false);
    let marker = |z| plane(-1.495, z, z + 0.44, [1., 0., 0.], false);
    let vertices = [water, bed(0.5, [0.; 3]), marker(2.25)].concat();
    let mut pass = MeshPass::with_options(
        &ctx,
        [161, 121],
        &vertices,
        &[],
        &[],
        MeshOptions3D {
            post: Some(PostProcess3D {
                refraction: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .unwrap();
    // Pixel (80,90) crosses the surface at z=2.02. Straight projection sees
    // black at z=3.03, Snell's law gives z=2.46 inside the red strip.
    let mut sample = |depth, color, z| {
        pass.update_triangles(2, &bed(depth, color)).unwrap();
        pass.update_triangles(4, &marker(z)).unwrap();
        let pixels = pass.draw(rows).unwrap().rgba;
        let idx = (90 * 161 + 80) * 4;
        [pixels[idx], pixels[idx + 1], pixels[idx + 2]]
    };
    let red = sample(0.5, [0.; 3], 2.25);
    let black = sample(0.5, [0.; 3], 40.);
    assert!(red[0] > black[0].saturating_add(45), "{red:?} vs {black:?}");
    assert_eq!(&red[1..], &black[1..]);
    let shallow = sample(0.15, [1.; 3], 40.);
    let deep = sample(1.1, [1.; 3], 40.);
    assert!(
        (0..3).all(|i| deep[i] < shallow[i]),
        "{shallow:?} vs {deep:?}"
    );
    assert!(shallow[0] - deep[0] > shallow[2] - deep[2]);
    assert_eq!(sample(0.5, [0.; 3], 2.25), red);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn water_foam_tracks_contact_without_refraction_or_history() {
    use nes_render_wgpu::mesh3d::{MeshOptions3D, MeshPass, PostProcess3D, Vertex3D};
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let quad = [
        [-1., 0.],
        [1., 0.],
        [1., 1.],
        [-1., 0.],
        [1., 1.],
        [-1., 1.],
    ];
    let lake = quad.map(|[x, z]| Vertex3D {
        position: [12. * x, -1., 0.5 + 11. * z],
        water_depth: Some(0.),
        normal: [0., 1., 0.],
        color: [0.; 3],
        surface: Default::default(),
    });
    let wall = |offset: f32| {
        quad.map(|[x, y]| Vertex3D {
            position: [x + offset, 4. * y - 3., 3.],
            water_depth: None,
            normal: [0., 0., -1.],
            color: [0.; 3],
            surface: Default::default(),
        })
    };
    let vertices = [lake, wall(0.)].concat();
    let make = |foam| {
        MeshPass::with_options(
            &ctx,
            [161, 121],
            &vertices,
            &[],
            &[],
            MeshOptions3D {
                post: Some(PostProcess3D {
                    foam,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut on = make(true);
    let mut off = make(false);
    let draw = |pass: &mut MeshPass<'_>, t| {
        pass.set_water_time(t).unwrap();
        pass.draw(rows).unwrap().rgba
    };
    let a = draw(&mut on, 0.);
    let b = draw(&mut off, 0.);
    let mut changed = 0;
    for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
        if p != q {
            assert!(
                (80..=87).contains(&(i / 161)) && (i % 161).abs_diff(80) <= 27,
                "unexpected foam at {i}"
            );
            changed += 1;
        }
    }
    assert!(changed > 30, "only {changed} contact pixels");
    assert!(a != draw(&mut on, 0.6));
    assert!(a == draw(&mut on, 12.));
    for pass in [&mut on, &mut off] {
        pass.update_triangles(2, &wall(18.)).unwrap();
    }
    assert!(draw(&mut on, 0.) == draw(&mut off, 0.));
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn fog_distance_height_and_sky_are_independent() {
    use nes_render_wgpu::mesh3d::{
        Fog3D, Lighting, MeshOptions3D, MeshPass, PostProcess3D, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let lighting = Lighting {
        ambient: [1.; 3],
        sunlight: [0.; 3],
        ..Default::default()
    };
    let plane = |z: f32| {
        [
            [-1., -1.],
            [1., -1.],
            [1., 1.],
            [-1., -1.],
            [1., 1.],
            [-1., 1.],
        ]
        .map(|[x, y]| Vertex3D {
            position: [x * z * 0.8, y * z * 0.8, z],
            normal: [0., 0., -1.],
            color: [0.; 3],
            water_depth: None,
            surface: Default::default(),
        })
    };
    let make = |fog| {
        MeshPass::with_options(
            &ctx,
            [101, 101],
            &plane(1.),
            &[],
            &[],
            MeshOptions3D {
                post: Some(PostProcess3D {
                    fog,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut linear = make(Fog3D {
        start: 2.,
        end: 6.,
        ..Default::default()
    });
    let mut height = make(Fog3D {
        density: 0.2,
        falloff: 2.,
        ..Default::default()
    });
    let sample = |pass: &mut MeshPass<'_>, z| {
        pass.update_triangles(0, &plane(z)).unwrap();
        let img = pass.draw_lit(rows, &lighting).unwrap();
        [0, 25, 50, 75].map(|y| img.rgba[4 * (y * 101 + 50)])
    };
    let near = sample(&mut linear, 1.);
    let mid = sample(&mut linear, 4.);
    let far = sample(&mut linear, 6.);
    assert_eq!(near[2], 0);
    assert!(near[2] < mid[2] && mid[2] < far[2]);
    assert_eq!(far, sample(&mut linear, 12.));
    let mist = sample(&mut height, 6.);
    assert_eq!(near[0], mist[0]);
    assert!(mist[1] < mist[2] && mist[2] <= mist[3], "{mist:?}");
    let day = height.draw_sky(rows, &lighting, 12.).unwrap();
    let night = height.draw_sky(rows, &lighting, 0.).unwrap();
    assert!(day.rgba[4 * 5100] > night.rgba[4 * 5100]);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn taa_accumulates_edges_and_resets_after_cut_and_disocclusion() {
    use nes_render_wgpu::mesh3d::{
        MeshOptions3D, MeshPass, PostProcess3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let triangle = |dx: f32| {
        [[-0.72, -0.68], [0.72, -0.68], [0., 0.68]].map(|[x, y]| Vertex3D {
            position: [x + dx, y, 1.],
            water_depth: None,
            normal: [0., 0., -1.],
            color: [1., 0., 0.],
            surface: SurfaceResponse {
                unlit: true,
                ..Default::default()
            },
        })
    };
    let mut pass = MeshPass::with_options(
        &ctx,
        [97, 65],
        &triangle(0.),
        &[],
        &[],
        MeshOptions3D {
            post: Some(PostProcess3D {
                taa: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let first = pass.draw(rows).unwrap().rgba;
    let mut stable = first.clone();
    for _ in 1..8 {
        stable = pass.draw(rows).unwrap().rgba;
    }
    let partial = |img: &[u8]| img.chunks(4).filter(|p| p[0] > 125 && p[0] < 228).count();
    assert!(
        partial(&stable) > partial(&first) + 30,
        "partial samples {} vs {}",
        partial(&stable),
        partial(&first)
    );
    pass.reset_history();
    assert!(first == pass.draw(rows).unwrap().rgba);
    let mut camera = rows;
    camera[0][3] = -0.25;
    let moved = pass.draw(camera).unwrap().rgba;
    assert!(
        moved[4 * (32 * 97 + 57)] < 120,
        "stale red at exposed pixel"
    );
    camera[0][3] = 8.;
    let sky = pass.draw(camera).unwrap().rgba;
    assert!(first == pass.draw(rows).unwrap().rgba);
    pass.update_triangles(0, &triangle(5.)).unwrap();
    assert!(sky == pass.draw(rows).unwrap().rgba);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn motion_vectors_follow_source_slots_and_vertex_history() {
    use nes_render_wgpu::mesh3d::{
        InstanceBatch3D, MeshOptions3D, MeshPass, PostProcess3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let triangle = |dx: f32| {
        [[-0.25, -0.68], [0.25, -0.68], [0., 0.68]].map(|[x, y]| Vertex3D {
            position: [x + dx, y, 1.],
            water_depth: None,
            normal: [0., 0., -1.],
            color: [1., 0., 0.],
            surface: SurfaceResponse {
                unlit: true,
                ..Default::default()
            },
        })
    };
    let matrix = |x| [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [x, 0., 0.]];
    let batches = [InstanceBatch3D {
        triangles: 1,
        lods: vec![],
        worlds: vec![matrix(-0.6), matrix(0.)],
    }];
    let make = |b: &[InstanceBatch3D]| {
        MeshPass::with_options(
            &ctx,
            [96, 64],
            &triangle(0.),
            &[],
            b,
            MeshOptions3D {
                post: Some(PostProcess3D {
                    taa: true,
                    show_motion: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let pixel = |img: &[u8], x: usize| {
        let k = 4 * (32 * 96 + x);
        [img[k], img[k + 2]]
    };
    let mut cpu = make(&batches);
    let mut gpu = make(&batches);
    gpu.enable_gpu_culling(true).unwrap();
    for (x, y, px, channel) in [
        (-0.6, 0., 48, 2),
        (4., 0.15, 55, 0),
        (-0.6, 0., 48, 1),
        (-0.6, 0., 48, 2),
    ] {
        let mut expected = None;
        for p in [&mut cpu, &mut gpu] {
            p.update_instances(&[(0, matrix(x)), (1, matrix(y))])
                .unwrap();
            let img = p.draw(rows).unwrap().rgba;
            let c = pixel(&img, px);
            if channel == 2 {
                assert_eq!(c, [0, 0]);
            } else {
                assert!(c[channel] > 180 && c[1 - channel] < 3, "{c:?}");
            }
            if let Some(old) = expected {
                assert!(img == old, "CPU/GPU motion mismatch");
            }
            expected = Some(img);
        }
    }
    let mut p = make(&[]);
    p.draw(rows).unwrap();
    p.update_triangles(0, &triangle(-0.3)).unwrap();
    p.update_triangles(0, &triangle(0.15)).unwrap();
    assert!(pixel(&p.draw(rows).unwrap().rgba, 55)[0] > 180);
    assert_eq!(pixel(&p.draw(rows).unwrap().rgba, 55), [0, 0]);
    p.reset_history();
    p.update_triangles(0, &triangle(0.)).unwrap();
    assert_eq!(pixel(&p.draw(rows).unwrap().rgba, 48), [0, 0]);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn deferred_matches_forward_materials_and_transparency() {
    use nes_render_wgpu::mesh3d::{
        EnvironmentMap, LightMode3D, MeshOptions3D, MeshPass, PostProcess3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let env = EnvironmentMap::studio();
    for name in [
        "gallery.scene",
        "relief.scene",
        "signals.scene",
        "glass.scene",
        "prism.scene",
    ] {
        let scene = Scene3D::load(&assets().join(name)).unwrap();
        let frame = scene.frame(0.).unwrap();
        let mesh = scene.build(&frame).unwrap();
        let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
        let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
        let rows = camera(frame.camera.unwrap()).rows(129. / 97., lights(&frame).0);
        let mut images = Vec::new();
        for deferred in [false, true] {
            let mut p = MeshPass::with_options(
                &ctx,
                [129, 97],
                &v,
                &maps,
                &[],
                MeshOptions3D {
                    lighting: LightMode3D::Reference,
                    environment: Some(&env),
                    post: Some(PostProcess3D {
                        deferred,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
            if deferred {
                let mut water = v[..3].to_vec();
                for v in &mut water {
                    v.water_depth = Some(1.);
                }
                assert!(p.update_triangles(0, &water).is_err());
            }
            images.push(p.draw_lit(rows, &frame.lighting).unwrap().rgba);
        }
        let diff: Vec<_> = images[0]
            .chunks(4)
            .zip(images[1].chunks(4))
            .flat_map(|(a, b)| (0..3).map(move |i| a[i].abs_diff(b[i])))
            .collect();
        let mean = diff.iter().map(|&v| v as f64).sum::<f64>() / diff.len() as f64;
        let large = diff.iter().filter(|&&d| d > 8).count() as f64 / diff.len() as f64;
        eprintln!(
            "deferred {name}: mean={mean:.4} >8={large:.4} max={:?}",
            diff.iter().max()
        );
        assert!(
            mean < 2. && large < 0.02,
            "{name}: mean {mean}, large {large}"
        );
    }
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn deferred_clusters_match_reference_with_culling_ao_and_taa() {
    use nes_render_wgpu::mesh3d::{
        LightMode3D, MeshEffects3D, MeshOptions3D, MeshPass, PostProcess3D, Ssao3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let scene = Scene3D::load(&assets().join("prism.scene")).unwrap();
    let frame = scene.frame(0.).unwrap();
    let (mesh, batches) = scene.rigid_batches(&frame, true).unwrap();
    let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let make = |lighting| {
        MeshPass::with_effects(
            &ctx,
            [129, 97],
            &v,
            &maps,
            &batches,
            MeshOptions3D {
                lighting,
                post: Some(PostProcess3D {
                    deferred: true,
                    taa: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            MeshEffects3D {
                ssao: Ssao3D {
                    strength: 1.,
                    ..Default::default()
                },
                cascade_distance: Some(36.),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut reference = make(LightMode3D::Reference);
    let mut clustered = make(LightMode3D::Clustered { measure: true });
    clustered.enable_gpu_culling(true).unwrap();
    let rows = camera(frame.camera.unwrap()).rows(129. / 97., lights(&frame).0);
    for step in 0..3 {
        let mut world = batches[0].worlds[0];
        world[3][1] += step as f32 * 0.02;
        reference.update_instances(&[(0, world)]).unwrap();
        clustered.update_instances(&[(0, world)]).unwrap();
        let mut view = rows;
        view[0][3] += step as f32 * 0.03;
        let a = reference.draw_sky(view, &frame.lighting, 14.).unwrap().rgba;
        let b = clustered.draw_sky(view, &frame.lighting, 14.).unwrap().rgba;
        assert!(a == b, "clustered and reference disagree at frame {step}");
    }
    assert!(clustered.draw_stats().visible > 0);
    assert_eq!(ctx.errors_len(), 0);
}
#[test]
#[ignore = "needs wgpu-native"]
fn deferred_preserves_interpolated_legacy_emission() {
    use nes_render_wgpu::mesh3d::{
        Lighting, MeshOptions3D, MeshPass, PostProcess3D, Ssao3D, SurfaceResponse, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., -1., 0.1],
    ];
    let mut v = Vec::new();
    for (unlit, dx) in [(false, -0.5), (true, 0.5)] {
        for ([x, y], emission) in [[-0.45, -0.6], [0.45, -0.6], [0., 0.6]]
            .into_iter()
            .zip([0., 1., 0.3])
        {
            v.push(Vertex3D {
                position: [x + dx, y, 1.],
                normal: [0., 0., -1.],
                color: [0.7, 0.9, 0.4],
                water_depth: None,
                surface: SurfaceResponse {
                    unlit,
                    emission,
                    ..Default::default()
                },
            });
        }
    }
    let mut images = Vec::new();
    for deferred in [false, true] {
        let mut p = MeshPass::with_ssao(
            &ctx,
            [97, 65],
            &v,
            &[],
            &[],
            MeshOptions3D {
                post: Some(PostProcess3D {
                    deferred,
                    ..Default::default()
                }),
                ..Default::default()
            },
            Ssao3D {
                strength: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        if deferred {
            let mut water = v[..3].to_vec();
            for v in &mut water {
                v.water_depth = Some(1.);
            }
            assert!(p.update_triangles(0, &water).is_err());
            assert!(MeshPass::with_effects(
                &ctx,
                [97, 65],
                &v,
                &[],
                &[],
                MeshOptions3D {
                    post: Some(PostProcess3D {
                        deferred: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                nes_render_wgpu::mesh3d::MeshEffects3D {
                    msaa4: true,
                    ..Default::default()
                }
            )
            .is_err());
        }
        images.push(
            p.draw_lit(
                rows,
                &Lighting {
                    ambient: [0.15; 3],
                    sunlight: [0.2; 3],
                    ..Default::default()
                },
            )
            .unwrap()
            .rgba,
        );
    }
    let max = images[0]
        .iter()
        .zip(&images[1])
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(max <= 2, "interpolated emission error {max}");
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
        cpu.render(&mesh.0, camera, lights.clone());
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
fn msaa4_resolves_coverage_without_post() {
    use nes_render_wgpu::mesh3d::{MeshEffects3D, MeshPass, SurfaceResponse, Vertex3D};
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 1., 0.1],
    ];
    let triangle = [[-0.7, -0.6, 1.], [0.7, -0.6, 1.], [0., 0.6, 1.]].map(|position| Vertex3D {
        water_depth: None,
        position,
        normal: [0., 0., 1.],
        color: [1., 0., 0.],
        surface: SurfaceResponse {
            unlit: true,
            ..Default::default()
        },
    });
    let make = |msaa4| {
        MeshPass::with_effects(
            &ctx,
            [97, 65],
            &triangle,
            &[],
            &[],
            Default::default(),
            MeshEffects3D {
                msaa4,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let plain = make(false).draw(rows).unwrap().rgba;
    let mut pass = make(true);
    let image = pass.draw(rows).unwrap().rgba;
    let mut levels = [0; 5];
    for i in 0..97 * 65 {
        let r = image[i * 4];
        // The default sky is a vertical gradient, not a black clear color.
        let sky = plain[(i / 97) * 97 * 4];
        assert!(sky < 100 && (plain[i * 4] == sky || plain[i * 4] == 255));
        let k = (0..=4usize)
            .find(|&k| {
                let value = (usize::from(sky) * (4 - k) + k * 255 + 2) / 4;
                r.abs_diff(value as u8) <= 1
            })
            .unwrap_or_else(|| panic!("unexpected red {r} over sky {sky} at {i}"));
        levels[k] += 1;
        assert_eq!(image[i * 4 + 3], 255);
    }
    assert!(levels.iter().all(|&n| n > 0), "coverage levels {levels:?}");
    assert_eq!(pass.draw(rows).unwrap().rgba, image);
    assert_eq!(ctx.errors_len(), 0);
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn cascades_follow_camera_and_match_indirect_draws() {
    use nes_render_wgpu::mesh3d::{LightMode3D, MeshEffects3D, MeshOptions3D, MeshPass, Ssao3D};
    let scene = Scene3D::load(&assets().join("arcade.scene")).unwrap();
    let f = scene.frame(0.).unwrap();
    let (mesh, batches) = scene.rigid_batches(&f, true).unwrap();
    let v: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let maps: Vec<_> = mesh.0.iter().map(|f| f.2.clone()).collect();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let make = || {
        MeshPass::with_effects(
            &ctx,
            [160, 120],
            &v,
            &maps,
            &batches,
            MeshOptions3D {
                lighting: LightMode3D::Clustered { measure: false },
                post: Some(Default::default()),
                ..Default::default()
            },
            MeshEffects3D {
                cascade_distance: Some(36.),
                msaa4: true,
                ssao: Ssao3D {
                    strength: 1.,
                    radius: 0.8,
                },
            },
        )
        .unwrap()
    };
    let (mut cpu, mut gpu) = (make(), make());
    gpu.enable_gpu_culling(true).unwrap();
    assert!(gpu.render_graph().to_string().contains("CSM×3"));
    assert!(gpu
        .render_graph()
        .to_string()
        .lines()
        .any(|s| s.contains("ApplyAo:") && s.contains("MSAA×4 resolve")));
    let raster::Lights(sun, light) = lights(&f);
    let rows = camera(f.camera.unwrap()).rows(4. / 3., sun);
    let mut original = None;
    for shift in [0., -9., -150., 0.] {
        let mut view = rows;
        view[2][3] += shift;
        let a = cpu.draw_lit(view, &light).unwrap();
        let b = gpu.draw_lit(view, &light).unwrap();
        let (c, g) = (cpu.draw_stats(), gpu.draw_stats());
        assert_eq!(c.casters_per_map, g.casters_per_map);
        assert_eq!(c.shadow_triangles, g.shadow_triangles);
        assert_eq!(g.shadow_instances, g.casters_per_map.iter().sum::<usize>());
        assert!(a.rgba == b.rgba, "camera offset {shift}");
        if shift == 0. {
            let [n, m, f] = g.casters_per_map;
            assert!(n > 0 && n < m && m < f && f <= g.instances);
            if let Some(prev) = original {
                assert!(prev == a.rgba);
            }
            original = Some(a.rgba);
        } else if shift == -150. {
            assert_eq!(g.casters_per_map, [0; 3]);
        }
    }
    assert_eq!(ctx.errors_len(), 0);
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn cascades_keep_contact_across_splits_and_fade_out() {
    use nes_render_wgpu::mesh3d::{Lighting, MeshEffects3D, MeshPass, Vertex3D};
    // A blocker one unit nearer the eye casts a shadow at x=-0.75 on a
    // white receiver. Both are outside the legacy box. Move only the camera.
    let plane = |size: f32, z: f32| {
        [
            [-1., -1.],
            [1., -1.],
            [1., 1.],
            [-1., -1.],
            [1., 1.],
            [-1., 1.],
        ]
        .map(|[x, y]| Vertex3D {
            water_depth: None,
            position: [x * size, y * size, z],
            normal: [0., 0., 1.],
            color: [1.; 3],
            surface: Default::default(),
        })
    };
    let vertices = [plane(3., -15.), plane(0.31, -14.)].concat();
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mut pass = MeshPass::with_effects(
        &ctx,
        [256, 128],
        &vertices,
        &[],
        &[],
        Default::default(),
        MeshEffects3D {
            cascade_distance: Some(24.),
            ..Default::default()
        },
    )
    .unwrap();
    let lighting = Lighting {
        sunlight: [1.; 3],
        ambient: [0.1; 3],
        ..Default::default()
    };
    let mut sample = |d: f32| {
        let view = [
            [1., 0., 0., 0.],
            [0., 2., 0., 0.],
            [0., 0., -1., d - 15.],
            [0.6, 0., 0.8, 0.1],
        ];
        let image = pass.draw_lit(view, &lighting).unwrap();
        let pixel = |x: f32| image.rgba[4 * (64 * 256 + (128. * (1. + x / d)) as usize)];
        assert!(pixel(0.75) > 215);
        (pixel(-0.75), pass.draw_stats().cascade_splits)
    };
    let (first, [a, b, end]) = sample(3.);
    assert!(first < 35);
    for d in [a - 0.1, a, a + 0.1, b - 0.1, b, b + 0.1, 21.] {
        assert!(sample(d).0 < 35, "missing shadow at {d}");
    }
    let half = sample(end - (end - b) * 0.06).0;
    assert!((115..140).contains(&half), "half fade {half}");
    assert!(sample(end + 1.).0 > 215);
    assert_eq!(sample(3.).0, first);
    assert_eq!(ctx.errors_len(), 0);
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
fn prism_rig_uses_both_light_kinds() {
    let scene = Scene3D::load(&assets().join("prism.scene")).unwrap();
    let lights = scene.frame(0.).unwrap().lighting.local;
    assert_eq!(lights.len(), 64);
    assert!(lights[..60].iter().all(|l| l.axis == [0.; 3]));
    assert!(lights[60..].iter().all(|l| l.cutoff_cos > 0.));
}

#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn clustered_lights_match_exhaustive_across_words_depth_and_frames() {
    use nes_render_wgpu::mesh3d::{
        AlphaMode, LightMode3D, Lighting, LocalLight, MeshOptions3D, MeshPass, PbrMaps, SurfaceMap,
        Texture3DInput, Vertex3D,
    };
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    // A translucent sheet two octaves in front of a diffuse surface. The
    // non-aligned target exercises partial tiles. Lights in the two slices
    // must not be culled against a single depth buffer value.
    let mut vertices = Vec::new();
    for z in [8., 2.] {
        for [x, y] in [[-1., -1.], [3., -1.], [-1., 3.]] {
            vertices.push(Vertex3D {
                water_depth: None,
                position: [x * z, y * z, z],
                normal: [0., 0., -1.],
                color: [1.; 3],
                surface: Default::default(),
            });
        }
    }
    let maps = [
        None,
        Some(SurfaceMap {
            uv: [[0.; 2]; 3],
            texture: Rc::new(Texture3DInput {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }),
            detail: Some(Rc::new(PbrMaps {
                alpha: AlphaMode::Blend(0.5),
                double_sided: true,
                samplers: Default::default(),
                maps: Default::default(),
                normal_scale: 1.,
                strength: 1.,
                emission: [0.; 3],
            })),
        }),
    ];
    let make = |lighting| {
        MeshPass::with_options(
            &ctx,
            [97, 69],
            &vertices,
            &maps,
            &[],
            MeshOptions3D {
                lighting,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let mut grid = make(LightMode3D::Clustered { measure: true });
    let mut all = make(LightMode3D::Reference);
    let mut rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., -1., 0.125],
    ];
    let mut lights = Lighting {
        ambient: [0.; 3],
        sunlight: [0.; 3],
        local: vec![
            LocalLight {
                position: [0., 0., 1.5],
                range: 1.1,
                radiance: [0.002, 0., 0.],
                ..Default::default()
            };
            256
        ],
    };
    let compare = |g: &mut MeshPass<'_>, r: &mut MeshPass<'_>, rows, l: &Lighting| {
        let a = g.draw_lit(rows, l).unwrap().rgba;
        let b = r.draw_lit(rows, l).unwrap().rgba;
        assert!(a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 1));
        a
    };
    let image = compare(&mut grid, &mut all, rows, &lights);
    assert_eq!(grid.cluster_stats().unwrap().peak, 256);
    assert!(image.chunks(4).any(|p| p[0] > 30));
    lights.local.fill(LocalLight::default());
    lights.local[255] = LocalLight {
        position: [0., 0., 7.],
        range: 2.,
        radiance: [0., 1., 0.],
        axis: [0., 0., 1.],
        cutoff_cos: 0.8,
    };
    lights.local[32] = LocalLight {
        position: [0., 0., 1.5],
        range: 1.,
        radiance: [0., 0., 1.],
        ..Default::default()
    };
    lights.local[31] = LocalLight {
        position: [2.1, 1.5, 1.7],
        range: 0.9,
        radiance: [1., 0., 0.],
        ..Default::default()
    };
    for near in [0.125, 0.0001] {
        // exact slice boundaries, then the infinite last slice
        rows[3][3] = near;
        let image = compare(&mut grid, &mut all, rows, &lights);
        for c in 0..3 {
            assert!(image.chunks(4).any(|p| p[c] > 15), "channel {c}");
        }
    }
    lights.local.push(LocalLight::default());
    assert!(grid.draw_lit(rows, &lights).is_err());
    lights.local.clear();
    let empty = compare(&mut grid, &mut all, rows, &lights);
    assert_eq!(grid.cluster_stats().unwrap().memberships, 0);
    assert!(empty.chunks(4).all(|p| p[..3] == [0; 3]));
    assert_eq!(ctx.errors_len(), 0);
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
            .local
            .len(),
        1
    );
    for bad in [
        "sun 1 1 1\nsun 1 1 1",
        "point 0 1 0 0 ffffff 1",
        "spot 0 1 0 1 ffffff 1 0 0 90",
        "ambient 123456 NaN",
        &"point 0 1 0 1 ffffff 1\n".repeat(257),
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
