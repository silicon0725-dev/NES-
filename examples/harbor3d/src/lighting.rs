//! Static light rig: scene properties are authoritative; no GPU types in nes-scene.
use super::*;
use nes_render_extract::frame3d::MAX_LOCAL_LIGHTS;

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
    pub fn ambient(&self) -> [f32; 3] {
        self.ambient.unwrap_or([0.55; 3])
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
            [kind, x, y, z, range, color, power, tail @ ..]
                if self.local.len() < MAX_LOCAL_LIGHTS =>
            {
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
            _ => {
                return Err(format!(
                    "expected one ambient, one sun and up to {MAX_LOCAL_LIGHTS} local lights"
                ))
            }
        }
        Ok(())
    }
    pub fn finish(&mut self, t: &mut SceneTree) -> Result<(), String> {
        if self.sun.is_none() {
            self.parse(t, &["sun", "-0.5", "1", "0.65"])?;
        }
        Ok(())
    }
}
