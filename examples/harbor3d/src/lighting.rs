//! Static light rig: scene properties are authoritative; no GPU types in nes-scene.
use super::*;
use nes_render_wgpu::mesh3d::{Lighting, LocalLight};
use nes_scene::NodeKindTag;

fn rgb(s: &str) -> Result<i64, String> {
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected RRGGBB".into());
    }
    i64::from_str_radix(s, 16).map_err(|e| e.to_string())
}
fn radiance(rgb: i64, power: f32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((rgb >> shift) & 255) as f32 / 255. * power)
}
fn number(s: &str, min: f32, max: f32) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("expected number in {min}..={max}"))
}
fn coord(s: &str) -> Result<f32, String> {
    number(s, -1e5, 1e5)
}
#[derive(Default)]
pub struct Rig {
    sun: Option<NodeId>,
    local: Vec<NodeId>,
    ambient: Option<[f32; 3]>,
}
impl Rig {
    pub fn count(&self) -> usize {
        self.local.len() + usize::from(self.sun.is_some())
    }
    pub fn contains(&self, id: NodeId) -> bool {
        self.sun == Some(id) || self.local.contains(&id)
    }
    pub fn parse(&mut self, t: &mut SceneTree, f: &[&str]) -> Result<(), String> {
        let mut put = |kind,
                       name: &str,
                       xyz: [f32; 3],
                       pitch,
                       yaw,
                       color: &str,
                       power: &str,
                       radius: Option<&str>,
                       cone: Option<&str>|
         -> Result<NodeId, String> {
            let [x, y, z] = xyz;
            let id = t.add_node(t.root(), name, kind);
            t.set_local3d(id, [x, y, z, pitch, yaw, 0., 1., 1., 1.])?;
            let mut set = |key: &str, v| t.set_prop(id, key, v).map_err(|e| e.to_string());
            set("light_rgb", Value::I64(rgb(color)?))?;
            set("energy", Value::F32(number(power, 0., 100.)?))?;
            if let Some(r) = radius {
                set("range", Value::F32(number(r, 0.01, 1e5)?))?;
            }
            if let Some(c) = cone {
                set("cone_deg", Value::F32(number(c, 1., 89.)?))?;
            }
            Ok(id)
        };
        match f {
            ["ambient", color, power] if self.ambient.is_none() => {
                self.ambient = Some(radiance(rgb(color)?, number(power, 0., 100.)?))
            }
            ["sun", x, y, z, tail @ ..] if self.sun.is_none() => {
                let (color, power) = match tail {
                    [] => ("ffffff", "0.55"),
                    [c, p] => (*c, *p),
                    _ => return Err("expected sun x y z [color power]".into()),
                };
                let (x, y, z) = (coord(x)?, coord(y)?, coord(z)?);
                let h = x.hypot(z);
                if h.hypot(y) < 1e-6 {
                    return Err("zero light direction".into());
                }
                self.sun = Some(put(
                    NodeKind::DirectionalLight3D,
                    "__light_sun",
                    [0.; 3],
                    -y.atan2(h).to_degrees(),
                    x.atan2(z).to_degrees(),
                    color,
                    power,
                    None,
                    None,
                )?);
            }
            [kind, x, y, z, range, color, power, tail @ ..] if self.local.len() < 2 => {
                let (tag, pitch, yaw, cone) = match (*kind, tail) {
                    ("point", []) => (NodeKind::PointLight3D, 0., 0., None),
                    ("spot", [p, y, c]) => (NodeKind::SpotLight3D, coord(p)?, coord(y)?, Some(*c)),
                    _ => return Err("expected point or spot with pitch yaw half-angle".into()),
                };
                let id = put(
                    tag,
                    &format!("__light_{}", self.local.len()),
                    [coord(x)?, coord(y)?, coord(z)?],
                    pitch,
                    yaw,
                    color,
                    power,
                    Some(range),
                    cone,
                )?;
                self.local.push(id);
            }
            _ => return Err("expected one ambient, one sun and up to two local lights".into()),
        }
        Ok(())
    }
    pub fn finish(&mut self, t: &mut SceneTree) -> Result<(), String> {
        if self.sun.is_none() {
            self.parse(t, &["sun", "-0.5", "1", "0.65"])?;
        }
        Ok(())
    }
    pub fn extract(&self, t: &SceneTree) -> Result<raster::Lights, String> {
        let mut lighting = Lighting::default();
        if let Some(a) = self.ambient {
            lighting.ambient = a;
        }
        let mut sun = V(0., 1., 0.);
        for (index, id) in self.sun.iter().chain(&self.local).copied().enumerate() {
            let pose = t.world3d(id)?;
            let float = |key: &str| match t.prop(id, key) {
                Some(Value::F32(v)) if v.is_finite() => Ok(*v),
                _ => Err(format!("invalid {key}")),
            };
            let Some(Value::I64(color)) = t.prop(id, "light_rgb") else {
                return Err("invalid light color".into());
            };
            let power = if t.prop(id, "visible") == Some(&Value::Bool(false)) {
                0.
            } else {
                float("energy")?
            };
            let intensity = radiance(*color, power);
            let position = pose.point([0.; 3]);
            let axis = pose.vector([0., 0., -1.]);
            let [x, y, z] = axis;
            let len = x.hypot(y).hypot(z);
            if !len.is_finite() || len < 1e-6 {
                return Err("degenerate light transform".into());
            }
            if index == 0 {
                sun = V(-x, -y, -z);
                lighting.sunlight = intensity;
                continue;
            }
            let spot = t.kind_tag(id) == Some(NodeKindTag::SpotLight3D);
            lighting.local[index - 1] = LocalLight {
                position,
                range: float("range")?,
                radiance: intensity,
                axis: if spot { axis.map(|a| a / len) } else { [0.; 3] },
                cutoff_cos: if spot {
                    float("cone_deg")?.to_radians().cos()
                } else {
                    0.
                },
            };
        }
        Ok(raster::Lights(sun, lighting))
    }
}
