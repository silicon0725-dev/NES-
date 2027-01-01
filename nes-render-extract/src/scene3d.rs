//! Extract a committed scene in preorder. No file I/O, renderer handles or private clock.
use crate::frame3d::*;
use nes_scene::{Material3D, NodeId, NodeKindTag as Tag, ResId, SceneTree, Transform3D, Value};
use std::collections::HashMap;

/// Per-sample host hooks. The host owns animation time and loaded material resources.
pub trait Source3D {
    /// Post-multiply a local pose delta and report whether this subtree needs refreshing.
    fn motion(&self, _id: NodeId) -> (Transform3D, bool) {
        (Transform3D::ID, false)
    }
    /// Sample instance skin matrices and indicate time-dependent deformation.
    fn skin(&self, _id: NodeId, _mesh: &str) -> Result<(Vec<JointMatrix>, bool), String> {
        Ok((Vec::new(), false))
    }
    /// Resolve a nonzero slot. Return true if the sampled surface is time dependent.
    fn material(&self, id: ResId) -> Result<(Material3D, bool), String> {
        Err(format!("unresolved material {id}"))
    }
}
/// Static scenes without external material bindings need no host hooks.
impl Source3D for () {}

fn direction(pose: Transform3D) -> Result<[f32; 3], String> {
    let axis = pose.vector([0., 0., -1.]);
    let [x, y, z] = axis;
    let len = x.hypot(y).hypot(z);
    if !len.is_finite() || len < 1e-6 {
        return Err("degenerate direction".into());
    }
    Ok(axis.map(|v| v / len))
}
fn rgb(tree: &SceneTree, id: NodeId, key: &str) -> Result<[u8; 3], String> {
    match tree.prop(id, key) {
        Some(Value::I64(v)) if (0..=0xffffff).contains(v) => {
            let [_, r, g, b] = (*v as u32).to_be_bytes();
            Ok([r, g, b])
        }
        _ => Err(format!("invalid {key}")),
    }
}
fn draw(
    tree: &SceneTree,
    id: NodeId,
    pose: Transform3D,
    dynamic: bool,
    source: &impl Source3D,
) -> Result<Option<MeshDrawData>, String> {
    let Some(Value::Str(key)) = tree.prop(id, "mesh_key") else {
        return Err("invalid mesh key".into());
    };
    if key.is_empty() {
        return Ok(None);
    }
    let (mat, animated) = match tree.prop(id, "material") {
        Some(Value::Resource(0)) => (Material3D::default(), false),
        Some(value) => source.material(ResId::from_value(value).ok_or("invalid material slot")?)?,
        None => return Err("missing material property".into()),
    };
    mat.validate()?;
    let (joints, deforming) = source.skin(id, key)?;
    if joints.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err("nonfinite joint palette".into());
    }
    Ok(Some(MeshDrawData {
        joints,
        mesh_key: key.clone(),
        world: [
            pose.vector([1., 0., 0.]),
            pose.vector([0., 1., 0.]),
            pose.vector([0., 0., 1.]),
            pose.point([0.; 3]),
        ],
        tint: rgb(tree, id, "tint_rgb")?,
        material: MaterialData {
            base_color: mat.base_color,

            surface: SurfaceResponse {
                unlit: mat.unlit,
                pbr: mat.pbr.then_some([mat.metallic, mat.roughness]),
                emission: mat.emission,
            },
        },
        dynamic: dynamic || animated || deforming,
    }))
}
/// Build an owned frame in one walk. Hidden ancestors suppress their entire subtree.
/// The first active camera wins. Reject excess visible lights rather than dropping them.
/// Unbound meshes are skipped, unbound materials use the default Lambert surface.
pub fn extract_frame3d(
    tree: &SceneTree,
    source: &impl Source3D,
    ambient: [f32; 3],
) -> Result<RenderFrame3D, String> {
    if !ambient.iter().all(|x| x.is_finite() && *x >= 0.) {
        return Err("invalid ambient light".into());
    }
    let mut frame = RenderFrame3D {
        camera: None,
        sun: [0., 1., 0.],
        lighting: Lighting {
            ambient,
            sunlight: [0.; 3],
            local: Default::default(),
        },
        draws: Vec::new(),
    };
    let mut have_sun = false;
    let mut count = 0;
    let mut states = HashMap::new();
    for id in tree.preorder() {
        let (parent, inherited, visible) = match tree.parent(id) {
            Some(p) => *states.get(&p).ok_or("parent missing from preorder")?,
            None => (Transform3D::ID, false, true),
        };
        if !visible || tree.prop(id, "visible") == Some(&Value::Bool(false)) {
            states.insert(id, (parent, false, false));
            continue;
        }
        let (delta, changed) = source.motion(id);
        let local = tree.local3d(id)?;
        let pose = parent.compose(if delta == Transform3D::ID {
            local
        } else {
            local.compose(delta)
        });
        if !pose.is_finite() {
            return Err(format!("non-finite transform at {id:?}"));
        }
        let dynamic = inherited || changed;
        states.insert(id, (pose, dynamic, true));
        let tag = tree.kind_tag(id).ok_or("missing node")?;
        let float = |key: &str, min: f32, max: f32| match tree.prop(id, key) {
            Some(Value::F32(v)) if (min..=max).contains(v) => Ok(*v),
            _ => Err(format!("invalid {key} at {id:?}")),
        };
        match tag {
            Tag::MeshInstance3D => {
                if let Some(mesh) = draw(tree, id, pose, dynamic, source)? {
                    frame.draws.push(mesh)
                }
            }
            Tag::Camera3D
                if frame.camera.is_none()
                    && tree.prop(id, "active") == Some(&Value::Bool(true)) =>
            {
                let eye = pose.point([0.; 3]);
                let target = pose.point([0., 0., -1.]);
                if !target.iter().all(|v| v.is_finite())
                    || (target[0] - eye[0]).hypot(target[2] - eye[2]) < 1e-6
                {
                    return Err("invalid camera projection".into());
                }
                frame.camera = Some(CameraData {
                    eye,
                    target,
                    fov_y: float("fov_y", 1., 175.)?.to_radians(),
                });
            }
            Tag::DirectionalLight3D | Tag::PointLight3D | Tag::SpotLight3D => {
                let power = float("energy", 0., 100.)?;
                let radiance = rgb(tree, id, "light_rgb")?.map(|v| v as f32 / 255. * power);
                if tag == Tag::DirectionalLight3D {
                    if have_sun {
                        return Err("multiple directional lights".into());
                    }
                    have_sun = true;
                    frame.sun = direction(pose)?.map(|v| -v);
                    frame.lighting.sunlight = radiance;
                } else {
                    let spot = tag == Tag::SpotLight3D;
                    let slot = frame
                        .lighting
                        .local
                        .get_mut(count)
                        .ok_or("more than two local lights")?;
                    *slot = LocalLight {
                        position: pose.point([0.; 3]),
                        range: float("range", 0.01, 1e5)?,
                        radiance,
                        axis: if spot { direction(pose)? } else { [0.; 3] },
                        cutoff_cos: if spot {
                            float("cone_deg", 1., 89.)?.to_radians().cos()
                        } else {
                            0.
                        },
                    };
                    count += 1;
                }
            }
            _ => {}
        }
    }
    Ok(frame)
}
