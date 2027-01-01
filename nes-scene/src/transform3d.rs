//! Optional 3D transforms, independent of the 2D hierarchy cache and GPU types.
use crate::{NodeId, PropError, SceneTree, Value, ValueType};
type V = [f32; 3];
/// Basis columns preserve shear from non-uniformly scaled and rotated descendants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    axes: [V; 3],
    origin: V,
}
impl Transform3D {
    pub const ID: Self = Self {
        axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        origin: [0., 0., 0.],
    };
    /// Right handed, Y up. Translation, XYZ Euler angles in degrees, scale.
    pub fn trs([x, y, z, rx, ry, rz, sx, sy, sz]: [f32; 9]) -> Self {
        let (a, b) = rx.to_radians().sin_cos();
        let (c, d) = ry.to_radians().sin_cos();
        let (e, f) = rz.to_radians().sin_cos();
        let rotate = |[x, y, z]: V| {
            let (y, z) = (b * y - a * z, a * y + b * z);
            let (x, z) = (d * x + c * z, -c * x + d * z);
            [f * x - e * y, e * x + f * y, z]
        };
        Self {
            origin: [x, y, z],
            axes: [[sx, 0., 0.], [0., sy, 0.], [0., 0., sz]].map(rotate),
        }
    }
    /// Check all columns including translation after hierarchical composition.
    pub fn is_finite(&self) -> bool {
        self.axes
            .iter()
            .flatten()
            .chain(&self.origin)
            .all(|v| v.is_finite())
    }
    /// Transform a direction without applying translation.
    pub fn vector(self, v: V) -> V {
        std::array::from_fn(|i| {
            self.axes[0][i] * v[0] + self.axes[1][i] * v[1] + self.axes[2][i] * v[2]
        })
    }
    pub fn point(self, v: V) -> V {
        let d = self.vector(v);
        std::array::from_fn(|i| self.origin[i] + d[i])
    }
    pub fn compose(self, local: Self) -> Self {
        Self {
            origin: self.point(local.origin),
            axes: local.axes.map(|v| self.vector(v)),
        }
    }
}

pub(crate) const KEYS: [&str; 9] = [
    "pos3_x", "pos3_y", "pos3_z", "rot3_x", "rot3_y", "rot3_z", "scale3_x", "scale3_y", "scale3_z",
];

impl SceneTree {
    /// Install or replace a complete component. Never partially write invalid TRS.
    pub fn set_local3d(&mut self, id: NodeId, trs: [f32; 9]) -> Result<(), &'static str> {
        if self.kind(id).is_none() {
            return Err("missing node");
        }
        if !trs.iter().all(|v| v.is_finite()) {
            return Err("non-finite TRS");
        }
        for (key, v) in KEYS.into_iter().zip(trs) {
            self.set_prop_raw(id, key, Value::F32(v));
        }
        Ok(())
    }
    /// Ordinary nodes pass the parent's transform through unchanged.
    pub fn local3d(&self, id: NodeId) -> Result<Transform3D, &'static str> {
        let props = self.props(id).ok_or("missing node")?;
        let mut trs = [0.; 9];
        let mut count = 0;
        for (i, key) in KEYS.iter().enumerate() {
            match props.get(key) {
                Some(Value::F32(v)) if v.is_finite() => {
                    trs[i] = *v;
                    count += 1;
                }
                Some(_) => return Err("invalid 3D transform field"),
                None => {}
            }
        }
        match count {
            0 => Ok(Transform3D::ID),
            9 => Ok(Transform3D::trs(trs)),
            _ => Err("incomplete 3D transform"),
        }
    }
    /// On-demand query; use preorder composition for full-frame extraction.
    pub fn world3d(&self, id: NodeId) -> Result<Transform3D, &'static str> {
        if !self.is_in_tree(id) {
            return Err("node not attached");
        }
        let mut chain = vec![id];
        let mut current = id;
        while let Some(parent) = self.parent(current) {
            chain.push(parent);
            current = parent;
        }
        chain
            .into_iter()
            .rev()
            .try_fold(Transform3D::ID, |parent, node| {
                Ok(parent.compose(self.local3d(node)?))
            })
    }
    // Only installed components accept script edits. Do not unlock arbitrary raw keys.
    pub(crate) fn checked_3d_field(
        &self,
        id: NodeId,
        name: &str,
        value: &Value,
    ) -> Option<Result<Value, PropError>> {
        if !KEYS.contains(&name)
            || !KEYS
                .iter()
                .all(|k| matches!(self.prop(id, k), Some(Value::F32(_))))
        {
            return None;
        }
        Some(
            value
                .coerce_to(ValueType::F32)
                .filter(|v| matches!(v,Value::F32(x) if x.is_finite()))
                .ok_or_else(|| PropError::TypeMismatch {
                    name: name.into(),
                    expected: ValueType::F32,
                    got: value.type_of(),
                }),
        )
    }
}
