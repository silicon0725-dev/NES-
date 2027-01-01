//! External .mat3d data. Scenes store a stable slot; the host loads the file once.
use crate::{ResId, ResourceTable, TableError};
use nes_asset::AssetKind;
use std::{fmt, str::FromStr};

/// Opaque material multiplying the mesh color, instance tint and optional OBJ texture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material3D {
    pub base_color: [u8; 3],
    pub unlit: bool,
    pub pbr: bool,
    /// Extra multiple of the textured base, independent of light and shadow.
    pub emission: f32,
    /// Used only by the PBR shader.
    pub metallic: f32,
    /// Used only by the PBR shader.
    pub roughness: f32,
}
impl Default for Material3D {
    fn default() -> Self {
        Self {
            base_color: [255; 3],
            unlit: false,
            pbr: false,
            emission: 0.,
            metallic: 0.,
            roughness: 1.,
        }
    }
}
impl Material3D {
    pub fn declare(table: &mut ResourceTable, path: &str) -> Result<ResId, TableError> {
        table.declare(path, AssetKind::Data)
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.unlit && self.pbr {
            return Err("unlit cannot use PBR");
        }
        if !(0.0..=16.).contains(&self.emission) {
            return Err("emission outside 0..16");
        }
        if !(0.0..=1.).contains(&self.metallic) || !(0.0..=1.).contains(&self.roughness) {
            return Err("metallic/roughness outside 0..1");
        }
        Ok(())
    }
}
impl FromStr for Material3D {
    type Err = &'static str;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut words = text.split_whitespace();
        let [Some("mat3d-v1"), Some(mode), Some(color), Some(emission), Some(metallic), Some(roughness), None] =
            std::array::from_fn(|_| words.next())
        else {
            return Err("expected mat3d-v1 lit|unlit|pbr RRGGBB emission metallic roughness");
        };
        if color.len() != 6 || !color.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("expected RRGGBB");
        }
        let [_, r, g, b] = u32::from_str_radix(color, 16)
            .map_err(|_| "bad color")?
            .to_be_bytes();
        let mat = Self {
            base_color: [r, g, b],
            pbr: mode == "pbr",
            unlit: match mode {
                "lit" | "pbr" => false,
                "unlit" => true,
                _ => return Err("expected lit or unlit"),
            },
            emission: emission.parse().map_err(|_| "invalid emission")?,
            metallic: metallic.parse().map_err(|_| "invalid metallic")?,
            roughness: roughness.parse().map_err(|_| "invalid roughness")?,
        };
        mat.validate()?;
        Ok(mat)
    }
}
impl fmt::Display for Material3D {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.base_color;
        write!(
            f,
            "mat3d-v1 {} {r:02x}{g:02x}{b:02x} {} {} {}",
            if self.unlit {
                "unlit"
            } else if self.pbr {
                "pbr"
            } else {
                "lit"
            },
            self.emission,
            self.metallic,
            self.roughness
        )
    }
}
