//! Application composition root. The renderer never imports nes-scene.
#[path = "../../../nes-render-wgpu/examples/island/demo.rs"]
mod demo;
mod obj;
#[path = "../../../nes-render-wgpu/examples/island/raster.rs"]
mod raster;
use demo::Mesh;
use nes_scene::{NodeId, NodeKind, SceneTree};
use raster::{Face, V};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

// Basis columns preserve shear from non-uniformly scaled and rotated descendants.
#[derive(Clone, Copy)]
struct Transform3D {
    axes: [V; 3],
    origin: V,
}
impl Transform3D {
    const ID: Self = Self {
        axes: [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
        origin: V(0., 0., 0.),
    };
    fn trs([x, y, z, rx, ry, rz, sx, sy, sz]: [f32; 9]) -> Self {
        let (a, b) = rx.to_radians().sin_cos();
        let (c, d) = ry.to_radians().sin_cos();
        let (e, f) = rz.to_radians().sin_cos();
        let rotate = |V(x, y, z): V| {
            let (y, z) = (b * y - a * z, a * y + b * z);
            let (x, z) = (d * x + c * z, -c * x + d * z);
            V(f * x - e * y, e * x + f * y, z)
        };
        Self {
            origin: V(x, y, z),
            axes: [V(sx, 0., 0.), V(0., sy, 0.), V(0., 0., sz)].map(rotate),
        }
    }
    fn vector(self, v: V) -> V {
        self.axes[0] * v.0 + self.axes[1] * v.1 + self.axes[2] * v.2
    }
    fn point(self, v: V) -> V {
        self.origin + self.vector(v)
    }
    fn compose(self, local: Self) -> Self {
        Self {
            origin: self.point(local.origin),
            axes: local.axes.map(|v| self.vector(v)),
        }
    }
}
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
struct Node3D {
    motion: Option<Motion>,
    local: Transform3D,
    mesh: Option<Rc<Mesh>>,
    tint: [u8; 3],
}
struct Scene3D {
    tree: SceneTree,
    nodes: HashMap<NodeId, Node3D>,
    sun: V,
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
        let mut names = HashMap::from([("root", tree.root())]);
        let mut nodes = HashMap::<NodeId, Node3D>::new();
        let mut meshes = HashMap::<String, Rc<Mesh>>::new();
        let mut sun = V(-0.5, 1., 0.65);
        let mut materials = obj::Materials::new();
        let mut textures = HashMap::new();
        let mut triangles = 0;
        for (i, line) in text.lines().enumerate() {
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
                    if image.width.max(image.height) > nes_render_wgpu::TextureRegistry::TILE_PX {
                        return Err(err("texture exceeds 256x256"));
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
            if let ["sun", x, y, z] = fields.as_slice() {
                sun = V(number(x)?, number(y)?, number(z)?);
                if sun.0.abs() + sun.1.abs() + sun.2.abs() < 1e-6 {
                    return Err(err("zero light direction"));
                }
                continue;
            }
            if let ["motion", name, yaw, lift, roll, period, phase] = fields.as_slice() {
                let node = names
                    .get(name)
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
            if fields.len() != 13 {
                return Err(err(
                    "expected name parent mesh, translation xyz, rotation xyz, scale xyz and RGB",
                ));
            }
            let (name, parent, key) = (fields[0], fields[1], fields[2]);
            if names.contains_key(name) {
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
            let mesh = if key == "-" {
                None
            } else {
                if !meshes.contains_key(key) {
                    let resource = if key == "@island" {
                        Mesh::island()
                    } else {
                        let p = base
                            .join(key)
                            .canonicalize()
                            .map_err(|e| err(&format!("{key}: {e}")))?;
                        if !p.starts_with(base) || !p.is_file() {
                            return Err(err("asset must be a file inside the scene directory"));
                        }
                        obj::parse_with(&read(&p, 16 * 1024 * 1024)?, &materials)
                            .map_err(|e| err(&format!("{key}: {e}")))?
                    };
                    meshes.insert(key.into(), Rc::new(resource));
                }
                let asset = meshes[key].clone();
                triangles += asset.0.len();
                if triangles > 1_000_000 {
                    return Err(err("too many triangles"));
                }
                Some(asset)
            };
            let id = tree.add_node(parent, name, NodeKind::Node);
            names.insert(name, id);
            nodes.insert(
                id,
                Node3D {
                    motion: None,
                    local: Transform3D::trs(trs),
                    mesh,
                    tint: [r, g, b],
                },
            );
        }
        tree.apply_pending();
        if tree.preorder().len() != nodes.len() + 1 {
            return Err("node attachment failed".into());
        }
        Ok(Self { tree, nodes, sun })
    }
    // Build a stable draw list once. Later frames overwrite only moving subtrees.
    fn evaluate(
        &self,
        t: f32,
        out: &mut Mesh,
        initial: bool,
    ) -> Result<Vec<std::ops::Range<usize>>, String> {
        let mut world = HashMap::from([(self.tree.root(), (Transform3D::ID, false))]);
        let mut cursor = 0;
        let mut dirty: Vec<std::ops::Range<usize>> = Vec::new();
        for id in self.tree.preorder().into_iter().skip(1) {
            let node = &self.nodes[&id];
            let (parent, inherited) = world[&self.tree.parent(id).unwrap()];
            let moving = inherited || node.motion.is_some();
            let local = match node.motion {
                Some(m) => node.local.compose(m.sample(t)),
                None => node.local,
            };
            let transform = parent.compose(local);
            world.insert(id, (transform, moving));
            let Some(asset) = &node.mesh else { continue };
            let start = cursor;
            cursor += asset.0.len();
            if !initial && !moving {
                continue;
            }
            if !initial {
                match dirty.last_mut() {
                    Some(range) if range.end == start => range.end = cursor,
                    _ => dirty.push(start..cursor),
                }
            }
            for (index, Face(points, color, map)) in asset.0.iter().enumerate() {
                let xyz = points.map(|p| transform.point(p));
                if xyz.iter().any(|v| {
                    ![v.0, v.1, v.2]
                        .iter()
                        .all(|c| c.is_finite() && c.abs() < 1e8)
                }) {
                    return Err("out of range world coordinates".into());
                }
                let tint = std::array::from_fn(|i| {
                    ((color[i] as u16 * node.tint[i] as u16 + 127) / 255) as u8
                });
                if initial {
                    out.0.push(Face(xyz, tint, map.clone()));
                } else {
                    *out.0
                        .get_mut(start + index)
                        .ok_or("scene topology changed; rebuild mesh")? =
                        Face(xyz, tint, map.clone());
                }
            }
        }
        if cursor != out.0.len() {
            return Err("scene topology changed; rebuild mesh".into());
        }
        Ok(dirty)
    }
    fn extract(&self) -> Result<Mesh, String> {
        let mut out = Mesh::default();
        self.evaluate(0., &mut out, true)?;
        if out.0.is_empty() {
            return Err("scene has no visible geometry".into());
        }
        Ok(out)
    }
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
    let mut update = |t: f32, mesh: &mut Mesh| world.evaluate(t, mesh, false);
    let motion = world.nodes.values().any(|node| node.motion.is_some());
    demo::run(
        world.extract()?,
        world.sun,
        scene.as_deref(),
        if motion { Some(&mut update) } else { None },
    )
}
