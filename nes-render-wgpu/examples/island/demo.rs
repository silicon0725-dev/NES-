use crate::raster::*;
use std::{
    f32::consts::TAU,
    io::{self, BufRead, Write},
};
const W: usize = 800;
const H: usize = 600;
#[derive(Default)]
pub struct Mesh(pub Vec<Face>);
impl Mesh {
    // A capped regular frustum; the position is the centre of its base.
    pub fn layer(&mut self, base: V, lower: f32, upper: f32, height: f32, sides: usize, hex: u32) {
        let color = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
        let top = base + V(0., height, 0.);
        let dir = |i: usize| {
            let a = TAU * (i % sides) as f32 / sides as f32;
            V(a.cos(), 0., a.sin())
        };
        for i in 0..sides {
            let a = dir(i);
            let b = dir(i + 1);
            let l = base + a * lower;
            let r = base + b * lower;
            let u = top + a * upper;
            let v = top + b * upper;
            self.0.push(Face::new([l, u, r], color, None));
            self.0.push(Face::new([base, l, r], color, None));
            if upper > 0. {
                self.0.push(Face::new([r, u, v], color, None));
                self.0.push(Face::new([top, v, u], color, None));
            }
        }
    }
    pub fn island() -> Self {
        let mut m = Self::default();
        m.layer(V(0., -1., 0.), 4.7, 4.9, 0.32, 32, 0x164469);
        m.layer(V(0., -0.68, 0.), 4.9, 4.9, 0.18, 32, 0x32bcd0);
        m.layer(V(0., -0.5, 0.), 3.45, 3.2, 0.22, 13, 0xffd18e);
        m.layer(V(0., -0.28, 0.), 3.18, 3., 0.28, 13, 0x86cb75);
        for (x, z, s) in [
            (-2., 0.4, 1.),
            (-1.6, 1.4, 0.7),
            (-1.8, -1., 0.8),
            (-0.9, -1.8, 1.2),
            (1.8, -1.3, 0.95),
            (2.3, -0.5, 0.6),
            (1.9, 0.55, 0.7),
        ] {
            m.layer(V(x, 0., z), 0.12 * s, 0.1 * s, 0.5 * s, 6, 0x784238);
            for (i, c) in [0x126353, 0x178667, 0x3ead76].into_iter().enumerate() {
                m.layer(
                    V(x, (0.32 + i as f32 * 0.4) * s, z),
                    (0.53 - i as f32 * 0.085) * s,
                    0.,
                    0.96 * s,
                    7,
                    c,
                );
            }
        }
        for i in 0..5 {
            m.layer(
                V(0., 0., 1. + i as f32 * 0.43),
                0.25,
                0.23,
                0.035,
                6,
                0xffdfad,
            );
        }
        for i in 0..5 {
            m.layer(
                V(0., i as f32 * 0.64, 0.),
                0.82 - i as f32 * 0.06,
                0.76 - i as f32 * 0.06,
                0.64,
                12,
                if i % 2 == 0 { 0xfff1ce } else { 0xf34f39 },
            );
        }
        let dark = 0x26304c;
        for (y, r, end, h, c) in [
            (3.2, 0.76, 0.76, 0.15, dark),
            (3.35, 0.5, 0.5, 0.63, 0xffbc39),
            (3.98, 0.75, 0.08, 0.53, 0xd73034),
            (4.51, 0.065, 0.04, 0.28, dark),
        ] {
            m.layer(V(0., y, 0.), r, end, h, 12, c);
        }
        for i in 0..8 {
            let a = TAU * i as f32 / 8.;
            m.layer(
                V(0.5 * a.cos(), 3.35, 0.5 * a.sin()),
                0.042,
                0.042,
                0.63,
                6,
                dark,
            );
        }
        m.layer(V(0., 0., 0.74), 0.23, 0.2, 0.62, 8, dark);
        for i in 0..30 {
            let a = i as f32 * 2.4;
            let r = 3.62 + (i % 5) as f32 * 0.23;
            let p = V(a.cos() * r, -0.5, a.sin() * r);
            if i % 5 == 0 {
                m.layer(p, 0.29, 0.13, 0.31, 5, 0x576785);
            } else {
                m.layer(p, 0.09, 0.085, 0.015, 5, 0x9debe7);
            }
        }
        m
    }
}
pub fn camera(yaw: f32, pitch: f32, distance: f32) -> Camera {
    let target = V(0., 1., 0.);
    let eye = target
        + V(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        ) * distance;
    Camera {
        eye,
        target,
        fov_y: 0.78,
    }
}
pub type Animate<'a> = dyn FnMut(
        f32,
        &mut Mesh,
        Option<&mut nes_render_wgpu::mesh3d::MeshPass<'_>>,
    ) -> Result<Vec<std::ops::Range<usize>>, String>
    + 'a;
type HdrLoader = fn(&str, f32) -> Result<nes_render_wgpu::mesh3d::EnvironmentMap, String>;
pub fn run(
    mut mesh: Mesh,
    lights: impl Into<Lights>,
    scene: Option<&str>,
    scene_camera: Option<Camera>,
    mut animate: Option<&mut Animate<'_>>,
    load_hdr: Option<HdrLoader>,
    batches: &[nes_render_wgpu::mesh3d::InstanceBatch3D],
) -> Result<(), Box<dyn std::error::Error>> {
    let lights = lights.into();
    let mut args = std::env::args().skip(1);
    if scene.is_some() {
        args.next();
        args.next();
    }
    let mut mode = args.next();
    let native = mode.as_deref() == Some("--wgpu");
    if native {
        mode = args.next();
    }
    let mut compute = false;
    let mut hysteresis = false;
    if !batches.is_empty() {
        if !native || mode.as_deref() != Some("--instances") {
            return Err("expected --wgpu --instances".into());
        }
        mode = args.next();
        if mode.as_deref() == Some("--full-detail") {
            mode = args.next();
        }
        compute = mode.as_deref() == Some("--gpu-cull");
        if compute {
            mode = args.next();
        }
        hysteresis = mode.as_deref() == Some("--hysteresis");
        if hysteresis {
            mode = args.next();
        }
    }
    if !native && mesh.0.iter().any(|f| f.3.pbr.is_some()) {
        return Err("PBR materials require --wgpu".into());
    }
    let shadows = mode.as_deref() == Some("--shadows");
    if shadows {
        if !native {
            return Err("--shadows requires --wgpu".into());
        }
        mode = args.next();
    }
    let cascade_distance = if mode.as_deref() == Some("--csm") {
        if !native {
            return Err("--csm requires --wgpu".into());
        }
        let mut distance = 36f32;
        mode = args.next();
        if mode.as_deref() == Some("--shadow-distance") {
            distance = args.next().ok_or("missing shadow distance")?.parse()?;
            mode = args.next();
        }
        Some(distance)
    } else {
        None
    };
    let shadows = shadows || cascade_distance.is_some();
    use nes_render_wgpu::mesh3d::LightMode3D;
    let lighting = match mode.as_deref() {
        Some("--forward-plus" | "--all-lights") if !native => {
            return Err("multi-light modes require --wgpu".into())
        }
        Some("--forward-plus") => {
            mode = args.next();
            LightMode3D::Clustered { measure: false }
        }
        Some("--all-lights") => {
            mode = args.next();
            LightMode3D::Reference
        }
        _ if native && lights.1.local.len() > 2 => LightMode3D::Clustered { measure: false },
        _ => LightMode3D::Forward,
    };
    let environment = mode.as_deref() == Some("--environment");
    if environment {
        if !native {
            return Err("--environment requires --wgpu".into());
        }
        mode = args.next();
    }
    let hdr = if mode.as_deref() == Some("--hdr") {
        if !native || environment {
            return Err("--hdr requires --wgpu and replaces --environment".into());
        }
        let load = load_hdr.ok_or("--hdr is available in harbor3d")?;
        let path = args.next().ok_or("missing HDR file")?;
        mode = args.next();
        let mut ev = 0f32;
        if mode.as_deref() == Some("--ev") {
            ev = args.next().ok_or("missing HDR exposure")?.parse()?;
            if !(-16. ..=16.).contains(&ev) {
                return Err("expected HDR exposure in -16..16 EV".into());
            }
            mode = args.next();
        }
        Some((load, path, ev))
    } else {
        None
    };
    if mode.as_deref() == Some("--ev") {
        return Err("--ev must follow --hdr FILE".into());
    }
    let mut cycle = None;
    let sky = if mode.as_deref() == Some("--sky") {
        if !native || environment || hdr.is_some() {
            return Err("--sky requires --wgpu and replaces --hdr or --environment".into());
        }
        let hour: f32 = args.next().ok_or("missing start hour")?.parse()?;
        if !(0.0..24.).contains(&hour) {
            return Err("--sky expects a start hour in [0,24)".into());
        }
        mode = args.next();
        if mode.as_deref() == Some("--day-seconds") {
            let period: f32 = args.next().ok_or("missing day duration")?.parse()?;
            if !period.is_finite() || period <= 0. {
                return Err("expected a finite positive day duration".into());
            }
            cycle = Some(period);
            mode = args.next();
        }
        Some(hour)
    } else {
        None
    };
    if mode.as_deref() == Some("--day-seconds") {
        return Err("--day-seconds must follow --sky HOUR".into());
    }
    let mut ssao = nes_render_wgpu::mesh3d::Ssao3D::default();
    let msaa4 = mode.as_deref() == Some("--msaa4");
    if msaa4 {
        if !native {
            return Err("--msaa4 requires --wgpu".into());
        }
        mode = args.next();
    }
    let post = if mode.as_deref() == Some("--post") {
        if !native {
            return Err("--post requires --wgpu".into());
        }
        let mut settings = nes_render_wgpu::mesh3d::PostProcess3D::default();
        mode = args.next();
        loop {
            let slot = match mode.as_deref() {
                Some("--motion-vectors") => {
                    settings.taa = true;
                    settings.show_motion = true;
                    mode = args.next();
                    continue;
                }
                Some("--hybrid") => {
                    settings.deferred = true;
                    settings.hybrid = true;
                    mode = args.next();
                    continue;
                }
                Some("--deferred") => {
                    settings.deferred = true;
                    mode = args.next();
                    continue;
                }
                Some("--gbuffer") => {
                    settings.deferred = true;
                    settings.gbuffer = args.next().ok_or("missing G-buffer index")?.parse()?;
                    mode = args.next();
                    continue;
                }
                Some("--taa") => {
                    settings.taa = true;
                    mode = args.next();
                    continue;
                }
                Some("--foam") => {
                    settings.foam = true;
                    mode = args.next();
                    continue;
                }
                Some("--refraction") => {
                    settings.refraction = true;
                    mode = args.next();
                    continue;
                }
                Some("--ssr") => {
                    settings.ssr = true;
                    mode = args.next();
                    continue;
                }
                Some("--fxaa") => {
                    settings.fxaa = true;
                    mode = args.next();
                    continue;
                }
                Some("--fog") => &mut settings.fog.density,
                Some("--fog-start") => &mut settings.fog.start,
                Some("--fog-end") => &mut settings.fog.end,
                Some("--fog-base") => &mut settings.fog.base,
                Some("--fog-falloff") => &mut settings.fog.falloff,
                Some("--exposure") => &mut settings.exposure,
                Some("--bloom") => &mut settings.bloom,
                Some("--threshold") => &mut settings.threshold,
                Some("--ssao") => &mut ssao.strength,
                Some("--ao-radius") => &mut ssao.radius,
                _ => break,
            };
            *slot = args
                .next()
                .ok_or("missing post-processing value")?
                .parse()?;
            mode = args.next();
        }
        settings.validate()?;
        ssao.validate()?;
        Some(settings)
    } else {
        if matches!(
            mode.as_deref(),
            Some(
                "--bloom"
                    | "--exposure"
                    | "--threshold"
                    | "--ssao"
                    | "--ao-radius"
                    | "--fxaa"
                    | "--ssr"
                    | "--refraction"
                    | "--foam"
                    | "--hybrid"
                    | "--deferred"
                    | "--gbuffer"
                    | "--taa"
                    | "--motion-vectors"
                    | "--fog"
                    | "--fog-start"
                    | "--fog-end"
                    | "--fog-base"
                    | "--fog-falloff"
            )
        ) {
            return Err(
                "--exposure, --bloom, --threshold, --ssao, --ao-radius, --fxaa, --ssr, --refraction, --foam, --taa, --motion-vectors, --deferred, --hybrid, --gbuffer and fog options require --post"
                    .into(),
            );
        }
        None
    };
    let graph = mode.as_deref() == Some("--graph");
    if graph {
        if !native {
            return Err("--graph requires --wgpu".into());
        }
        mode = args.next();
    }
    let mut time = 0f32;
    if mode.as_deref() == Some("--time") {
        time = args.next().ok_or("missing seconds")?.parse()?;
        mode = args.next();
        if !time.is_finite() || time < 0. || mode.as_deref() != Some("--png") {
            return Err("expected --time <nonnegative seconds> --png PATH".into());
        }
    }
    if mode.as_deref() == Some("--view") {
        if args.next().is_some() {
            return Err("--view must be last".into());
        }
        let status = std::process::Command::new("python3")
            .args(["-c", include_str!("view.py")])
            .arg(std::env::current_exe()?)
            .args([W.to_string(), H.to_string()])
            .arg(if cascade_distance.is_some() {
                "wgpu+csm"
            } else if hdr.is_some() {
                if shadows {
                    "wgpu+shadows+hdr"
                } else {
                    "wgpu+hdr"
                }
            } else if shadows && environment {
                "wgpu+shadows+environment"
            } else if environment {
                "wgpu+environment"
            } else if shadows {
                "wgpu+shadows"
            } else if native {
                "wgpu"
            } else {
                "cpu"
            })
            .arg(
                if animate.is_some() || cycle.is_some() || mesh.0.iter().any(|f| f.5.is_some()) {
                    "animated"
                } else {
                    "static"
                },
            )
            .args(std::env::args().skip(1).take(std::env::args().len() - 2))
            .status()?;
        if !status.success() {
            return Err("viewer failed".into());
        }
        return Ok(());
    }

    let mut img = Image::new(W, H);
    let ctx = if native {
        let ctx = nes_render_wgpu::GpuContext::open()?;
        eprintln!(
            "{} / {}",
            ctx.info().backend_type_name(),
            ctx.info().adapter_type_name()
        );
        Some(ctx)
    } else {
        None
    };
    let mut gpu = if let Some(ctx) = &ctx {
        let vertices: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
        let maps: Vec<_> = mesh.0.iter().map(|face| face.2.clone()).collect();
        let environment = if let Some((load, path, ev)) = hdr {
            Some(load(&path, ev)?)
        } else {
            environment.then(nes_render_wgpu::mesh3d::EnvironmentMap::studio)
        };
        Some(nes_render_wgpu::mesh3d::MeshPass::with_effects(
            ctx,
            [W as u32, H as u32],
            &vertices,
            &maps,
            batches,
            nes_render_wgpu::mesh3d::MeshOptions3D {
                shadows,
                lighting: match lighting {
                    LightMode3D::Clustered { .. } => LightMode3D::Clustered {
                        measure: graph && mode.as_deref() == Some("--png"),
                    },
                    other => other,
                },
                environment: environment.as_ref(),
                post,
            },
            nes_render_wgpu::mesh3d::MeshEffects3D {
                msaa4,
                ssao,
                cascade_distance,
            },
        )?)
    } else {
        None
    };
    if let Some(pass) = &mut gpu {
        if hysteresis {
            pass.set_lod_hysteresis(0.1)?;
        }
        if compute {
            pass.enable_gpu_culling(mode.as_deref() == Some("--png"))?;
        }
        if graph {
            // Buffer the graph's many small formatter writes before sending it to stderr.
            let report = format!("{}\n", pass.render_graph());
            io::stderr().lock().write_all(report.as_bytes())?;
        }
        eprintln!("{:?}", pass.texture_stats());
    }
    let mut previous = None;
    let mut draw =
        |img: &mut Image, cam: Camera, seconds: f32| -> Result<(), Box<dyn std::error::Error>> {
            if previous.is_some_and(|t: f32| seconds < t || seconds - t > 0.75) {
                if let Some(pass) = &mut gpu {
                    pass.reset_history();
                }
            }
            if previous != Some(seconds) {
                if let Some(update) = &mut animate {
                    let ranges = update(seconds, &mut mesh, gpu.as_mut())?;
                    if let Some(pass) = &mut gpu {
                        for range in ranges {
                            let start = range.start;
                            let vertices: Vec<_> =
                                mesh.0[range].iter().flat_map(Face::vertices).collect();
                            pass.update_triangles(start, &vertices)?;
                        }
                    }
                }
                previous = Some(seconds);
            }
            if let Some(pass) = &mut gpu {
                pass.set_water_time(seconds)?;
                let rows = cam.rows(W as f32 / H as f32, lights.0);
                img.rgba = if let Some(start) = sky {
                    let hour = start + cycle.map_or(0., |period| (seconds % period) / period * 24.);
                    pass.draw_sky(rows, &lights.1, hour)?
                } else {
                    pass.draw_lit(rows, &lights.1)?
                }
                .rgba;
            } else {
                img.render(&mesh.0, cam, lights.clone());
            }
            Ok(())
        };
    match mode.as_deref() {
        Some("--stream") => {
            let mut out = io::stdout().lock();
            let mut rgb = Vec::with_capacity(W * H * 3);
            for line in io::stdin().lock().lines() {
                let params = line?
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()?;
                let (yaw, pitch, d, seconds) = match params[..] {
                    [y, p, d] => (y, p, d, 0.),
                    [y, p, d, t] if t.is_finite() && t >= 0. => (y, p, d, t),
                    _ => return Err("expected yaw pitch distance [seconds]".into()),
                };
                if !yaw.is_finite() || !(-1.5..=1.5).contains(&pitch) || !(1.0..=100.).contains(&d)
                {
                    return Err("invalid camera".into());
                }
                draw(&mut img, camera(yaw, pitch, d), seconds)?;
                rgb.clear();
                for p in img.rgba.chunks(4) {
                    rgb.extend_from_slice(&p[..3]);
                }
                out.write_all(&rgb)?;
                out.flush()?;
            }
        }
        Some("--png") | None => {
            let path = args.next().unwrap_or_else(|| "island.png".into());
            let cam = scene_camera.unwrap_or_else(|| camera(0.57, 0.49, 13.4));
            if post.is_some_and(|s| s.show_motion) {
                draw(&mut img, cam, (time - 1. / 30.).max(0.))?;
                draw(&mut img, cam, time)?;
            } else {
                for _ in 0..if post.is_some_and(|s| s.taa) { 8 } else { 1 } {
                    draw(&mut img, cam, time)?;
                }
            }
            if let Some(pass) = &gpu {
                eprintln!("{:?}", pass.draw_stats());
                if let Some(stats) = pass.cluster_stats() {
                    eprintln!("{stats:?}");
                }
            }
            std::fs::write(
                &path,
                nes_render_wgpu::encode_rgba8(W as u32, H as u32, &img.rgba)?,
            )?;
            println!("{} triangles -> {path}", mesh.0.len());
        }
        _ => return Err("use --view or --png PATH".into()),
    }
    Ok(())
}
