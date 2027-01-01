//! Experimental 3D submission data, independent of the frozen 2D command stream.
/// Maximum number of visible point and spot emitters in an experimental frame.
pub const MAX_LOCAL_LIGHTS: usize = 256;
/// A finite-range local light. Zero range disables this slot.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LocalLight {
    /// World-space emitter position.
    pub position: [f32; 3],
    /// Radius of influence in world units.
    pub range: f32,
    /// RGB multiplied by light intensity.
    pub radiance: [f32; 3],
    /// Unit emission axis for a spot light, zero for a point light.
    pub axis: [f32; 3],
    /// Cosine of the outer spot half-angle (1 to 89 degrees).
    pub cutoff_cos: f32,
}
/// Linear channel multipliers. Direction comes from the final camera row.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// Constant diffuse fill.
    pub ambient: [f32; 3],
    /// Directional RGB intensity before shadowing.
    pub sunlight: [f32; 3],
    /// Visible unshadowed emitters in stable scene order, up to MAX_LOCAL_LIGHTS.
    pub local: Vec<LocalLight>,
}
impl Default for Lighting {
    fn default() -> Self {
        Self {
            ambient: [0.55; 3],
            sunlight: [0.55; 3],
            local: Default::default(),
        }
    }
}
/// Surface response, constant across a triangle. Defaults to Lambert lighting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceResponse {
    /// Ignore incoming light (but still cast shadows).
    pub unlit: bool,
    /// Add this multiple of the textured base color after lighting.
    pub emission: f32,
    /// Metallic and perceptual roughness in [0,1]. None selects legacy shading.
    pub pbr: Option<[f32; 2]>,
}

/// Perspective camera in world coordinates. The preview uses a fixed +Y up vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraData {
    /// Eye position.
    pub eye: [f32; 3],
    /// Point on the forward ray.
    pub target: [f32; 3],
    /// Vertical field of view in radians.
    pub fov_y: f32,
}
/// Resolved material values; texture coordinates remain part of the mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialData {
    /// Base RGB multiplier.
    pub base_color: [u8; 3],
    /// Lighting and emissive response.
    pub surface: SurfaceResponse,
}
/// Model-space joint × inverse bind, basis columns then translation.
pub type JointMatrix = [[f32; 3]; 4];
/// An opaque instance. No scene handles or graphics API resources cross this boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshDrawData {
    /// Host-resolved logical asset name.
    pub mesh_key: String,
    /// Owned palette in skin joint order; empty for rigid instances.
    pub joints: Vec<JointMatrix>,
    /// Three basis columns followed by world translation.
    pub world: [[f32; 3]; 4],
    /// Per-instance color multiplier.
    pub tint: [u8; 3],
    /// Resolved surface.
    pub material: MaterialData,
    /// Conservative hint for a stable draw list, never a topology guarantee.
    pub dynamic: bool,
}
impl MeshDrawData {
    /// Apply the affine transform without decomposing shear.
    pub fn point(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [a, b, c, p] = self.world;
        std::array::from_fn(|i| p[i] + (a[i] * x + b[i] * y + c[i] * z))
    }
}
/// Owned 3D snapshot. Draws are in stable preorder for a fixed visible hierarchy.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderFrame3D {
    /// First visible active camera or host fallback.
    pub camera: Option<CameraData>,
    /// Direction toward the directional emitter.
    pub sun: [f32; 3],
    /// Ambient and direct illumination.
    pub lighting: Lighting,
    /// Visible bound meshes.
    pub draws: Vec<MeshDrawData>,
}
