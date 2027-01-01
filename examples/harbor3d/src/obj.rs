//! Small geometry-only OBJ subset. Never follows external material paths.
use crate::{
    demo::Mesh,
    raster::{Face, V},
};

use nes_render_wgpu::mesh3d::{SurfaceMap, Texture3DInput};
use std::{collections::HashMap, rc::Rc};
pub type Materials = HashMap<String, Rc<Texture3DInput>>;
#[cfg(test)]
fn parse(text: &str) -> Result<Mesh, String> {
    parse_with(text, &Materials::new())
}
pub fn parse_with(text: &str, materials: &Materials) -> Result<Mesh, String> {
    let mut points = Vec::new();
    let mut coords = Vec::new();
    let mut texture = None;
    let mut mesh = Mesh::default();
    let mut color = [240, 240, 240];
    for (i, line) in text.lines().enumerate() {
        let mut words = line.split('#').next().unwrap().split_whitespace();
        let Some(tag) = words.next() else { continue };
        let error = || format!("OBJ line {}: invalid {tag}", i + 1);
        match tag {
            "v" => {
                let mut coord = || {
                    words
                        .next()
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite() && v.abs() < 1e8)
                        .ok_or_else(error)
                };
                let v = V(coord()?, coord()?, coord()?);
                if words.next().is_some() {
                    return Err(error());
                }
                points.push(v);
            }
            "vt" => {
                let mut component = || {
                    words
                        .next()
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .ok_or_else(error)
                };
                let u = component()?;
                let v = component()?;
                coords.push([u, 1. - v]);
            }
            "f" => {
                let mut uv = Vec::new();
                let mut face = Vec::new();
                for item in words {
                    let mut fields = item.split('/');
                    let idx = fields.next().unwrap().parse::<i64>().map_err(|_| error())?;
                    let extra: Vec<_> = fields.collect();
                    if extra.len() > 2
                        || extra.last() == Some(&"")
                        || extra
                            .iter()
                            .any(|s| !s.is_empty() && s.parse::<i64>().unwrap_or(0) == 0)
                    {
                        return Err(error());
                    }
                    if let Some(field) = extra.first().filter(|s| !s.is_empty()) {
                        let n = field.parse::<i64>().map_err(|_| error())?;
                        let offset = if n < 0 {
                            coords.len() as i64 + n
                        } else {
                            n - 1
                        };
                        let st = *coords
                            .get(usize::try_from(offset).map_err(|_| error())?)
                            .ok_or_else(error)?;
                        if texture.is_some() && st.iter().any(|x| !(0.0..=1.0).contains(x)) {
                            return Err(error());
                        }
                        uv.push(st);
                    } else if texture.is_some() {
                        return Err(error());
                    }
                    let index = if idx < 0 {
                        points.len() as i64 + idx
                    } else {
                        idx - 1
                    };
                    face.push(
                        *points
                            .get(usize::try_from(index).map_err(|_| error())?)
                            .ok_or_else(error)?,
                    );
                }
                if face.len() < 3 {
                    return Err(error());
                }
                for k in 2..face.len() {
                    if mesh.0.len() >= 500_000 {
                        return Err("OBJ exceeds triangle limit".into());
                    }
                    let map = texture.map(|tex: &Rc<Texture3DInput>| SurfaceMap {
                        texture: tex.clone(),
                        detail: None,
                        uv: [uv[0], uv[k - 1], uv[k]],
                    });
                    mesh.0
                        .push(Face::new([face[0], face[k - 1], face[k]], color, map));
                }
            }
            "usemtl" => {
                let name = words.next().ok_or_else(error)?;
                texture = materials.get(name);
                color = if texture.is_some() {
                    [255; 3]
                } else if let Some(rgb) = name.strip_prefix("rgb_") {
                    if rgb.len() != 6 || !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(error());
                    }
                    let [_, r, g, b] = u32::from_str_radix(rgb, 16)
                        .map_err(|_| error())?
                        .to_be_bytes();
                    [r, g, b]
                } else {
                    [240; 3]
                };
            }
            "o" | "g" | "s" | "vn" | "mtllib" => {}
            _ => return Err(format!("OBJ line {}: unsupported {tag}", i + 1)),
        }
    }
    if mesh.0.is_empty() {
        return Err("OBJ has no triangles".into());
    }
    Ok(mesh)
}
#[cfg(test)]
mod tests {
    use super::*;
    const POINTS: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";
    #[test]
    fn quad_and_relative_indices() {
        let m = parse(&format!(
            "{POINTS}usemtl rgb_aabbcc\nf -4//1 -3//1 -2//1 -1//1"
        ))
        .unwrap();
        assert_eq!(m.0.len(), 2);
        assert_eq!(m.0[0].1, [170, 187, 204]);
        assert_eq!(m.0[1].0[2].1, 1.);
    }
    #[test]
    fn bad_input() {
        for s in [
            "f 0 1 2",
            "f -5 2 3",
            "f 1 2 5",
            "f 1 2",
            "v NaN 0 1\nf 1 2 3",
            "f 1 2 3/",
            "f 1 2 3\nl 1 2",
        ] {
            assert!(parse(&format!("{POINTS}{s}")).is_err());
        }
    }
}
