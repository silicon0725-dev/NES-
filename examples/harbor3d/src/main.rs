//! Application composition root. The renderer never imports nes-scene.
#[path = "../../../nes-render-wgpu/examples/island/demo.rs"]
mod demo;
mod gltf;
mod hdr;
mod lighting;
mod material;
mod obj;
#[path = "../../../nes-render-wgpu/examples/island/raster.rs"]
mod raster;
mod studio;
mod terrain;
use demo::Mesh;
use nes_render_extract::{
    frame3d::{CameraData, RenderFrame3D},
    scene3d::{extract_frame3d, Source3D},
};
use nes_scene::{Material3D, ResId};
use nes_scene::{NodeId, NodeKind, SceneTree, Transform3D, Value};
use raster::{Face, V};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Copy)]
struct Motion {
    yaw_rate: f32,
    lift: f32,
    roll: f32,
    period: f32,
    phase: f32,
}
impl Motion {
    fn sample(self, t: f32) -> Transform3D {
        let angle = (f64::from(t) * f64::from(self.yaw_rate)).rem_euclid(360.) as f32;
        let wave = (std::f64::consts::TAU * (f64::from(t) / f64::from(self.period))
            + f64::from(self.phase).to_radians())
        .sin() as f32;
        Transform3D::trs([
            0.,
            self.lift * wave,
            0.,
            0.,
            angle,
            self.roll * wave,
            1.,
            1.,
            1.,
        ])
    }
}
struct InstanceData {
    motion: Option<Motion>,
    initial_version: u64,
}
struct Scene3D {
    library: material::Library,
    meshes: HashMap<String, Rc<Mesh>>,
    lods: HashMap<String, Vec<(f32, String)>>,
    skins: HashMap<String, gltf::Skin>,
    players: HashMap<NodeId, gltf::Player>,
    bends: HashMap<NodeId, Vec<gltf::Bend>>,

    root_version: u64,
    tree: SceneTree,
    nodes: HashMap<NodeId, InstanceData>,
    rig: lighting::Rig,
}
fn read(path: &Path, limit: u64) -> Result<String, String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_string(&mut text))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if text.len() as u64 > limit {
        return Err(format!("{} exceeds size limit", path.display()));
    }
    Ok(text)
}
impl Scene3D {
    fn load(path: &Path) -> Result<Self, String> {
        let text = read(path, 256 * 1024)?;
        let base = path
            .parent()
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        Self::parse(&text, &base)
    }
    fn parse(text: &str, base: &Path) -> Result<Self, String> {
        let mut tree = SceneTree::new("root");
        let mut names = HashMap::from([("root".to_owned(), tree.root())]);
        let mut nodes = HashMap::<NodeId, InstanceData>::new();
        let mut skins = HashMap::<String, gltf::Skin>::new();
        let mut players = HashMap::new();
        let mut bends = HashMap::<NodeId, Vec<gltf::Bend>>::new();
        let mut meshes = HashMap::<String, Rc<Mesh>>::new();
        let mut lods = HashMap::<String, Vec<(f32, String)>>::new();
        let mut rig = lighting::Rig::default();
        let mut library = material::Library::default();
        let mut materials = obj::Materials::new();
        let mut textures = HashMap::new();
        let mut triangles = 0;
        let mut camera_id = None;
        let mut input = text.lines().enumerate();
        let mut generated = Vec::new();
        let mut terrain_seen = false;
        while let Some((i, line)) = generated
            .pop()
            .or_else(|| input.next().map(|(i, s)| (i, s.to_owned())))
        {
            let fields: Vec<_> = line.split('#').next().unwrap().split_whitespace().collect();
            if fields.is_empty() {
                continue;
            }
            let err = |why: &str| format!("scene line {}: {why}", i + 1);
            let number = |s: &str| {
                s.parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite() && n.abs() <= 1e5)
                    .ok_or_else(|| err("invalid number"))
            };
            if let ["terrain", parent, file, span, peak, mid, far, extra @ ..] = fields.as_slice() {
                let (mid, far) = (number(mid)?, number(far)?);
                if terrain_seen || !names.contains_key(*parent) || mid <= far || far <= 0. {
                    return Err(err("expected one terrain with existing parent and descending positive pixel thresholds"));
                }
                terrain_seen = true;
                let field = terrain::Field::load(base, file, number(span)?, number(peak)?)
                    .map_err(|e| err(&e))?;
                match extra {
                    [] => {}
                    ["water", level] => {
                        let level = number(level)?;
                        if level <= 0. || level > number(peak)? {
                            return Err(err("water level outside terrain"));
                        }
                        let water = field.water(level);
                        if water.0.is_empty() {
                            return Err(err("water level covers no samples"));
                        }
                        meshes.insert("@water".into(), Rc::new(water));
                        generated
                            .push((i, format!("lake {parent} @water 0 0 0 0 0 0 1 1 1 ffffff")));
                    }
                    _ => return Err(err("expected optional water LEVEL")),
                }
                for z in 0..field.tiles() {
                    for x in 0..field.tiles() {
                        let key = format!("@terrain_{x}_{z}");
                        for step in [1, 2, 4] {
                            let mesh = field.chunk(x, z, step);
                            let id = if step == 1 {
                                key.clone()
                            } else {
                                triangles += mesh.0.len();
                                let id = format!("{key}_{step}");
                                lods.entry(key.clone())
                                    .or_default()
                                    .push((if step == 2 { mid } else { far }, id.clone()));
                                id
                            };
                            if meshes.insert(id, Rc::new(mesh)).is_some() {
                                return Err(err("terrain key collision"));
                            }
                        }
                        generated.push((
                            i,
                            format!("tile_{x}_{z} {parent} {key} 0 0 0 0 0 0 1 1 1 ffffff"),
                        ));
                    }
                }
                continue;
            }
            if let ["lod", key, px, coarse] = fields.as_slice() {
                // Alternatives are assets, not scene nodes. Keep a single flat chain per source.
                meshes
                    .get(*key)
                    .ok_or_else(|| err("lod requires a preceding mesh"))?;
                if skins.contains_key(*key) {
                    return Err(err("lod requires rigid geometry"));
                }
                let threshold = number(px)?;
                let levels = lods.entry((*key).into()).or_default();
                if threshold <= 0.
                    || levels.len() >= 2
                    || levels.last().is_some_and(|(p, _)| threshold >= *p)
                {
                    return Err(err("expected up to two descending positive LOD thresholds"));
                }
                if !meshes.contains_key(*coarse) {
                    let p = base
                        .join(coarse)
                        .canonicalize()
                        .map_err(|e| err(&e.to_string()))?;
                    if !p.starts_with(base)
                        || !p.is_file()
                        || !matches!(
                            p.extension().and_then(|ext| ext.to_str()),
                            Some("gltf" | "glb")
                        )
                    {
                        return Err(err("lod expects a local glTF or GLB"));
                    }
                    let (mesh, skin) = gltf::load(&p, base).map_err(|e| err(&e))?;
                    if skin.is_some() {
                        return Err(err("skinned LOD unsupported"));
                    }
                    triangles += mesh.0.len();
                    if triangles > 1_000_000 {
                        return Err(err("too many triangles"));
                    }
                    meshes.insert((*coarse).into(), Rc::new(mesh));
                }
                let prev = levels.last().map_or(*key, |(_, k)| k.as_str());
                if skins.contains_key(*coarse) || meshes[*coarse].0.len() >= meshes[prev].0.len() {
                    return Err(err("LOD must be rigid with fewer triangles"));
                }
                levels.push((threshold, (*coarse).into()));
                continue;
            }
            if let ["pulse", file, seconds] = fields.as_slice() {
                let slot = library.load(base, file).map_err(|e| err(&e))?;
                library.pulse(slot, number(seconds)?).map_err(|e| err(&e))?;
                continue;
            }
            if let ["camera", name, x, y, z, pitch, yaw, fov] = fields.as_slice() {
                if name.starts_with("__light_") || camera_id.is_some() || names.contains_key(*name)
                {
                    return Err(err("expected one camera with a unique name"));
                }
                let (pitch, fov) = (number(pitch)?, number(fov)?);
                if pitch.abs() >= 90. || !(1.0..=175.0).contains(&fov) {
                    return Err(err("invalid camera pitch or vertical FOV"));
                }
                let id = tree.add_node(tree.root(), name, NodeKind::Camera3D);
                tree.set_local3d(
                    id,
                    [
                        number(x)?,
                        number(y)?,
                        number(z)?,
                        pitch,
                        number(yaw)?,
                        0.,
                        1.,
                        1.,
                        1.,
                    ],
                )?;
                tree.set_prop(id, "fov_y", Value::F32(fov))
                    .map_err(|e| e.to_string())?;
                camera_id = Some(id);
                continue;
            }
            if let ["texture", material, file] = fields.as_slice() {
                if !meshes.is_empty() || materials.contains_key(*material) {
                    return Err(err("declare unique textures before meshes"));
                }
                let p = base
                    .join(file)
                    .canonicalize()
                    .map_err(|e| err(&format!("{file}: {e}")))?;
                if !p.starts_with(base) || !p.is_file() {
                    return Err(err("texture must be inside scene directory"));
                }
                if !textures.contains_key(&p) {
                    if textures.len() >= 64 {
                        return Err(err("maximum 64 textures"));
                    }
                    let mut bytes = Vec::new();
                    const LIMIT: u64 = 4 * 1024 * 1024;
                    std::fs::File::open(&p)
                        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
                        .map_err(|e| err(&e.to_string()))?;
                    if bytes.len() > LIMIT as usize
                        || !(bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                            || bytes.starts_with(&[255, 216, 255]))
                    {
                        return Err(err("expected PNG/JPEG up to 4 MiB"));
                    }
                    let image = nes_media::decode_image(&bytes)
                        .map_err(|e| err(&format!("{file}: {e:?}")))?;
                    if image.width.max(image.height) > 2048 {
                        return Err(err("texture exceeds 2048x2048"));
                    }
                    textures.insert(
                        p.clone(),
                        Rc::new(nes_render_wgpu::mesh3d::Texture3DInput {
                            width: image.width,
                            height: image.height,
                            rgba: image.rgba,
                        }),
                    );
                }
                materials.insert(material.to_string(), textures[&p].clone());
                continue;
            }
            if matches!(fields[0], "sun" | "ambient" | "point" | "spot") {
                rig.parse(&mut tree, &fields).map_err(|e| err(&e))?;
                continue;
            }
            if let ["play", name, clip, rate, offset, mode, tail @ ..] = fields.as_slice() {
                let id = *names
                    .get(*name)
                    .ok_or_else(|| err("play requires previous instance"))?;
                let Some(Value::Str(key)) = tree.prop(id, "mesh_key") else {
                    return Err(err("play requires a mesh"));
                };
                let skin = skins.get(key).ok_or_else(|| err("play requires a skin"))?;
                let index = |x: &str| -> Result<usize, String> {
                    let i = x.parse().map_err(|_| err("invalid clip index"))?;
                    skin.clips.check(i).map_err(|e| err(&e))?;
                    Ok(i)
                };
                let looping = match *mode {
                    "loop" => true,
                    "once" => false,
                    _ => return Err(err("expected loop or once")),
                };
                let transition = match tail {
                    [] => None,
                    ["to", target, start, length] => {
                        let start = number(start)?;
                        let length = number(length)?;
                        if start < 0. || length < 0. {
                            return Err(err("negative transition time"));
                        }
                        Some((index(target)?, start, length))
                    }
                    _ => return Err(err("expected to CLIP START LENGTH")),
                };
                let player = gltf::Player {
                    clip: index(clip)?,
                    rate: number(rate)?,
                    offset: number(offset)?,
                    looping,
                    transition,
                };
                if players.insert(id, player).is_some() {
                    return Err(err("duplicate player"));
                }
                continue;
            }
            if let ["bend", name, joint, degrees, period, phase] = fields.as_slice() {
                let id = *names
                    .get(*name)
                    .ok_or_else(|| err("bend requires previous instance"))?;
                let Some(Value::Str(key)) = tree.prop(id, "mesh_key") else {
                    return Err(err("bend requires a mesh"));
                };
                let skin = skins
                    .get(key)
                    .ok_or_else(|| err("bend requires a skinned mesh"))?;
                let bend = gltf::Bend {
                    joint: joint.parse().map_err(|_| err("invalid joint"))?,
                    degrees: number(degrees)?,
                    period: number(period)?,
                    phase: number(phase)?,
                };
                let list = bends.entry(id).or_default();
                if bend.period <= 0. || list.iter().any(|b| b.joint == bend.joint) {
                    return Err(err("invalid bend period or duplicate joint"));
                }
                skin.palette(&[bend], 0., None).map_err(|e| err(&e))?;
                list.push(bend);
                continue;
            }
            if let ["motion", name, yaw, lift, roll, period, phase] = fields.as_slice() {
                let node = names
                    .get(*name)
                    .and_then(|id| nodes.get_mut(id))
                    .ok_or_else(|| err("motion requires a previously declared node"))?;
                let motion = Motion {
                    yaw_rate: number(yaw)?,
                    lift: number(lift)?,
                    roll: number(roll)?,
                    period: number(period)?,
                    phase: number(phase)?,
                };
                if motion.period <= 0. || node.motion.is_some() {
                    return Err(err("expected positive period and only one motion per node"));
                }
                node.motion = Some(motion);
                continue;
            }
            if !matches!(fields.len(), 13 | 14) {
                return Err(err(
                    "expected name parent mesh, translation xyz, rotation xyz, scale xyz, RGB and optional .mat3d",
                ));
            }
            let (name, parent, key) = (fields[0], fields[1], fields[2]);
            if name.starts_with("__light_")
                || names.contains_key(name)
                || camera_id.is_some_and(|id| tree.name(id) == Some(name))
            {
                return Err(err("duplicate node name"));
            }
            let parent = *names
                .get(parent)
                .ok_or_else(|| err("unknown parent; declare parents first"))?;
            let mut trs = [0.; 9];
            for (n, s) in trs.iter_mut().zip(&fields[3..12]) {
                *n = number(s)?;
            }
            if trs[6..].iter().any(|v| *v <= 0.) {
                return Err(err("scale must be positive"));
            }
            let rgb = fields[12];
            if rgb.len() != 6 || !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(err("expected RRGGBB"));
            }
            let [_, r, g, b] = u32::from_str_radix(rgb, 16).unwrap().to_be_bytes();
            let kind = if key == "-" {
                NodeKind::Node3D
            } else {
                if !meshes.contains_key(key) {
                    let resource = if key == "@island" {
                        Mesh::island()
                    } else if key == "@sphere" {
                        studio::sphere()
                    } else if key == "@ring" {
                        studio::ring()
                    } else if key == "@plinth" {
                        studio::plinth()
                    } else {
                        let p = base
                            .join(key)
                            .canonicalize()
                            .map_err(|e| err(&format!("{key}: {e}")))?;
                        if !p.starts_with(base) || !p.is_file() {
                            return Err(err("asset must be a file inside the scene directory"));
                        }
                        if matches!(p.extension().and_then(|s| s.to_str()), Some("gltf" | "glb")) {
                            gltf::load(&p, base).map(|(mesh, skin)| {
                                if let Some(s) = skin {
                                    skins.insert(key.into(), s);
                                }
                                mesh
                            })
                        } else {
                            obj::parse_with(&read(&p, 16 * 1024 * 1024)?, &materials)
                        }
                        .map_err(|e| err(&format!("{key}: {e}")))?
                    };
                    meshes.insert(key.into(), Rc::new(resource));
                }
                if fields.len() == 14 && meshes[key].0.iter().any(|face| face.3.pbr.is_some()) {
                    return Err(err("glTF owns its materials"));
                }
                triangles += meshes[key].0.len();
                if triangles > 1_000_000 {
                    return Err(err("too many triangles"));
                }
                NodeKind::MeshInstance3D
            };
            let id = tree.add_node(parent, name, kind);
            if let Some(file) = fields.get(13) {
                if key == "-" {
                    return Err(err("only meshes can bind materials"));
                }
                let slot = library.load(base, file).map_err(|e| err(&e))?;
                tree.set_prop(id, "material", slot.to_value())
                    .map_err(|e| err(&e.to_string()))?;
            }
            if key != "-" {
                tree.set_prop(
                    id,
                    "tint_rgb",
                    Value::I64(u32::from_be_bytes([0, r, g, b]) as i64),
                )
                .map_err(|e| e.to_string())?;
                tree.set_prop(id, "mesh_key", Value::Str(key.to_owned()))
                    .map_err(|e| e.to_string())?;
            }
            tree.set_local3d(id, trs)?;
            names.insert(name.to_owned(), id);
            nodes.insert(
                id,
                InstanceData {
                    motion: None,
                    initial_version: tree.props(id).unwrap().version(),
                },
            );
        }
        rig.finish(&mut tree)?;
        tree.apply_pending();
        if tree.preorder().len() != nodes.len() + 1 + rig.count() + usize::from(camera_id.is_some())
        {
            return Err("node attachment failed".into());
        }
        Ok(Self {
            library,
            lods,
            meshes,
            skins,
            bends,
            players,

            root_version: tree.props(tree.root()).unwrap().version(),
            tree,
            nodes,
            rig,
        })
    }
    fn frame(&self, t: f32) -> Result<RenderFrame3D, String> {
        extract_frame3d(&self.tree, &Sample(self, t), self.rig.ambient())
    }
    #[cfg(test)]
    fn mesh(&self, id: NodeId) -> Result<Option<&Rc<Mesh>>, String> {
        match self.tree.prop(id, "mesh_key") {
            Some(Value::Str(key)) if !key.is_empty() => self
                .meshes
                .get(key)
                .map(Some)
                .ok_or_else(|| format!("unresolved mesh: {key}")),
            _ => Ok(None),
        }
    }
    #[cfg(test)]
    fn evaluate(
        &self,
        t: f32,
        out: &mut Mesh,
        initial: bool,
    ) -> Result<Vec<std::ops::Range<usize>>, String> {
        self.bake(&self.frame(t)?, out, initial)
    }
    // The demo keeps a fixed draw layout; only animated ranges need uploading.
    fn bake(
        &self,
        frame: &RenderFrame3D,
        out: &mut Mesh,
        initial: bool,
    ) -> Result<Vec<std::ops::Range<usize>>, String> {
        let mut cursor = 0;
        let mut dirty: Vec<std::ops::Range<usize>> = Vec::new();
        for draw in &frame.draws {
            let asset = self
                .meshes
                .get(&draw.mesh_key)
                .ok_or_else(|| format!("unresolved mesh: {}", draw.mesh_key))?;
            let start = cursor;
            cursor += asset.0.len();
            if cursor > 1_000_000 {
                return Err("too many triangles".into());
            }
            if !initial && !draw.dynamic {
                continue;
            }
            if !initial {
                match dirty.last_mut() {
                    Some(range) if range.end == start => range.end = cursor,
                    _ => dirty.push(start..cursor),
                }
            }
            let material = draw.material;
            let response = material.surface;
            for (index, Face(points, color, map, source, normals, depth)) in
                asset.0.iter().enumerate()
            {
                let response = if source.pbr.is_some() {
                    *source
                } else {
                    response
                };
                let (points, normals) = match self.skins.get(&draw.mesh_key) {
                    Some(s) => s.deform(index, &draw.joints, *points, *normals)?,
                    None => (*points, *normals),
                };
                let xyz = points.map(|V(x, y, z)| {
                    let [x, y, z] = draw.point([x, y, z]);
                    V(x, y, z)
                });
                if xyz.iter().any(|v| {
                    ![v.0, v.1, v.2]
                        .iter()
                        .all(|c| c.is_finite() && c.abs() < 1e8)
                }) {
                    return Err("out of range world coordinates".into());
                }
                let tint = std::array::from_fn(|i| {
                    ((color[i] as u32 * draw.tint[i] as u32 * material.base_color[i] as u32
                        + 32512)
                        / 65025) as u8
                });
                let smooth = normals.map(|ns| studio::transform_normals(draw.world, ns));
                let face = Face(xyz, tint, map.clone(), response, smooth, *depth);
                if initial {
                    out.0.push(face);
                } else {
                    *out.0
                        .get_mut(start + index)
                        .ok_or("scene topology changed; rebuild mesh")? = face;
                }
            }
        }
        if cursor != out.0.len() {
            return Err("scene topology changed; rebuild mesh".into());
        }
        Ok(dirty)
    }
    #[cfg(test)]
    fn extract(&self) -> Result<Mesh, String> {
        self.build(&self.frame(0.)?)
    }
    // Preserve draw order at coincident depths. Only merge adjacent identical surfaces.
    fn rigid_batches(
        &self,
        frame: &RenderFrame3D,
        use_lods: bool,
    ) -> Result<(Mesh, Vec<nes_render_wgpu::mesh3d::InstanceBatch3D>), String> {
        use nes_render_wgpu::mesh3d::InstanceBatch3D;
        let mut local = frame.clone();
        local.draws.clear();
        let mut batches: Vec<InstanceBatch3D> = Vec::new();
        let mut previous = None::<&nes_render_extract::frame3d::MeshDrawData>;
        if self.library.animated() {
            return Err("animated materials require baked geometry".into());
        }
        for draw in &frame.draws {
            if !draw.joints.is_empty() {
                return Err("--instances requires rigid geometry".into());
            }
            if previous.is_some_and(|d| {
                d.mesh_key == draw.mesh_key && d.tint == draw.tint && d.material == draw.material
            }) {
                batches.last_mut().unwrap().worlds.push(draw.world);
                continue;
            }
            let asset = self
                .meshes
                .get(&draw.mesh_key)
                .ok_or("unknown instance mesh")?;
            previous = Some(draw);
            let mut d = draw.clone();
            d.world = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.; 3]];
            local.draws.push(d.clone());
            let mut lods = Vec::new();
            if let Some(chain) = self.lods.get(&draw.mesh_key).filter(|_| use_lods) {
                for (below_px, key) in chain {
                    d.mesh_key = key.clone();
                    local.draws.push(d.clone());
                    lods.push(nes_render_wgpu::mesh3d::Lod3D {
                        below_px: *below_px,
                        triangles: self.meshes[key].0.len(),
                    });
                }
            }
            batches.push(InstanceBatch3D {
                triangles: asset.0.len(),
                lods,
                worlds: vec![draw.world],
            });
        }
        Ok((self.build(&local)?, batches))
    }
    fn build(&self, frame: &RenderFrame3D) -> Result<Mesh, String> {
        let mut out = Mesh::default();
        self.bake(frame, &mut out, true)?;
        if out.0.is_empty() {
            return Err("scene has no visible geometry".into());
        }
        Ok(out)
    }
}
struct Sample<'a>(&'a Scene3D, f32);
impl Source3D for Sample<'_> {
    fn skin(
        &self,
        id: NodeId,
        key: &str,
    ) -> Result<(Vec<nes_render_extract::frame3d::JointMatrix>, bool), String> {
        let Some(skin) = self.0.skins.get(key) else {
            return Ok((Vec::new(), false));
        };
        let bends = self.0.bends.get(&id).map_or(&[][..], Vec::as_slice);
        let player = self.0.players.get(&id);
        Ok((
            skin.palette(bends, self.1, player)?,
            !bends.is_empty() || player.is_some(),
        ))
    }
    fn motion(&self, id: NodeId) -> (Transform3D, bool) {
        let scene = self.0;
        let version = scene.tree.props(id).unwrap().version();
        match scene.nodes.get(&id) {
            Some(node) => match node.motion {
                Some(m) => (m.sample(self.1), true),
                None => (Transform3D::ID, version != node.initial_version),
            },
            None => (
                Transform3D::ID,
                id == scene.tree.root() && version != scene.root_version,
            ),
        }
    }
    fn material(&self, id: ResId) -> Result<(Material3D, bool), String> {
        self.0.library.sample(id, self.1)
    }
}
type RigidUpdate = (usize, nes_render_extract::frame3d::JointMatrix);
fn rigid_updates(
    initial: &RenderFrame3D,
    frame: &RenderFrame3D,
) -> Result<Vec<RigidUpdate>, String> {
    if initial.draws.len() != frame.draws.len() {
        return Err("instance count changed; rebuild".into());
    }
    let mut updates = Vec::new();
    for (i, (a, b)) in initial.draws.iter().zip(&frame.draws).enumerate() {
        if a.mesh_key != b.mesh_key
            || a.tint != b.tint
            || a.material != b.material
            || !b.joints.is_empty()
        {
            return Err("instance mesh or material changed; rebuild".into());
        }
        if a.world != b.world {
            updates.push((i, b.world))
        }
    }
    Ok(updates)
}
fn camera(data: CameraData) -> raster::Camera {
    let [x, y, z] = data.eye;
    let [a, b, c] = data.target;
    raster::Camera {
        eye: V(x, y, z),
        target: V(a, b, c),
        fov_y: data.fov_y,
    }
}
fn lights(frame: &RenderFrame3D) -> raster::Lights {
    let [x, y, z] = frame.sun;
    raster::Lights(V(x, y, z), frame.lighting.clone())
}
#[cfg(test)]
mod tests;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let scene = if args.next().as_deref() == Some("--scene") {
        Some(args.next().ok_or("expected scene path")?)
    } else {
        None
    };
    let path = scene
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/harbor.scene"));
    let world = Scene3D::load(&path)?;
    let first = world.frame(0.)?;
    let motion = !world.players.is_empty()
        || !world.bends.is_empty()
        || world.library.animated()
        || world.nodes.values().any(|node| node.motion.is_some());
    let (mesh, batches) = if std::env::args()
        .skip(if scene.is_some() { 3 } else { 1 })
        .take(2)
        .eq(["--wgpu", "--instances"])
    {
        let full = std::env::args()
            .nth(if scene.is_some() { 5 } else { 3 })
            .as_deref()
            == Some("--full-detail");
        world.rigid_batches(&first, !full)?
    } else {
        (world.build(&first)?, Vec::new())
    };
    let mut previous = first.clone();
    let mut update = |t: f32,
                      mesh: &mut Mesh,
                      pass: Option<&mut nes_render_wgpu::mesh3d::MeshPass<'_>>|
     -> Result<_, String> {
        let frame = world.frame(t)?;
        if batches.is_empty() {
            return world.bake(&frame, mesh, false);
        }
        let changed = rigid_updates(&previous, &frame)?;
        pass.ok_or("instances require wgpu")?
            .update_instances(&changed)
            .map_err(|e| e.to_string())?;
        previous = frame;
        Ok(Vec::new())
    };
    demo::run(
        mesh,
        lights(&first),
        scene.as_deref(),
        first.camera.map(camera),
        if motion { Some(&mut update) } else { None },
        Some(hdr::load),
        &batches,
    )
}
