//! Single glTF skin per asset. Model-space palette; NES instance transform comes last.
use super::*;
use nes_render_extract::frame3d::JointMatrix;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub(crate) struct Bend {
    pub joint: usize,
    pub degrees: f32,
    pub period: f32,
    pub phase: f32,
}
#[derive(Clone, Copy)]
pub(super) struct Influence {
    indices: [u16; 4],
    weights: [f32; 4],
}
pub(crate) struct Skin {
    pub(crate) clips: animation::Library,
    order: Vec<(usize, Option<usize>, X)>,
    joints: Vec<usize>,
    inverse: Vec<X>,
    pub(super) faces: HashMap<usize, [Influence; 3]>,
}
pub(super) struct Data<'a> {
    pub access: &'a [Acc],
    pub views: &'a [View],
    pub buffers: &'a [Vec<u8>],
}
impl Data<'_> {
    pub(super) fn rows<const N: usize>(
        &self,
        index: usize,
        count: usize,
        joint: bool,
    ) -> Result<Vec<[f32; N]>, String> {
        let a = self.access.get(index).ok_or("skin accessor missing")?;
        if count == 0
            || a.count != count
            || a.ty
                != match N {
                    1 => "SCALAR",
                    3 => "VEC3",
                    4 => "VEC4",
                    16 => "MAT4",
                    _ => unreachable!(),
                }
        {
            return Err("skin accessor shape or count mismatch".into());
        }
        let size = match (a.comp, a.normalized, joint) {
            (5126, false, false) => 4,
            (5121, n, j) if N == 4 && n != j => 1,
            (5123, n, j) if N == 4 && n != j => 2,
            _ => return Err("invalid skin component type or normalization".into()),
        };
        let v = self.views.get(a.view).ok_or("missing skin bufferView")?;
        let step = if v.stride == 0 { size * N } else { v.stride };
        if step < size * N
            || step > 252
            || a.off
                .checked_add((count - 1) * step + size * N)
                .is_none_or(|end| end > v.len)
        {
            return Err("skin accessor exceeds bufferView".into());
        }
        let bytes = &self.buffers[v.buffer];
        let mut result = Vec::with_capacity(count);
        for i in 0..count {
            let mut row = [0.; N];
            for (c, value) in row.iter_mut().enumerate() {
                let p = v.off + a.off + i * step + c * size;
                let b = bytes.get(p..p + size).ok_or("truncated skin data")?;
                *value = match size {
                    1 => b[0] as f32 / if joint { 1. } else { 255. },
                    2 => {
                        u16::from_le_bytes(b.try_into().unwrap()) as f32
                            / if joint { 1. } else { 65535. }
                    }
                    _ => f32::from_le_bytes(b.try_into().unwrap()),
                };
                if !value.is_finite() {
                    return Err("nonfinite skin data".into());
                }
            }
            result.push(row);
        }
        Ok(result)
    }
}
impl Skin {
    pub(super) fn read(
        json: &J,
        nodes: &[J],
        roots: &[J],
        data: &Data,
    ) -> Result<Option<Self>, String> {
        let skins = json.get("skins").map(J::arr).transpose()?.unwrap_or(&[]);
        if skins.is_empty() {
            if json
                .get("animations")
                .map(J::arr)
                .transpose()?
                .is_some_and(|a| !a.is_empty())
            {
                return Err("animations require a skin".into());
            }
            return Ok(None);
        }
        if skins.len() != 1 {
            return Err("only one glTF skin supported".into());
        }
        let s = &skins[0];
        let list = s.get("joints").ok_or("skins require joints")?.arr()?;
        if !(1..=256).contains(&list.len()) {
            return Err("expected 1..256 joints".into());
        }
        let joints = list.iter().map(J::num).collect::<Result<Vec<_>, _>>()?;
        let mut seen = HashSet::new();
        let mut order = Vec::new();
        let mut stack = Vec::new();
        for root in roots {
            stack.push((root.num()?, None));
        }
        while let Some((id, parent)) = stack.pop() {
            if !seen.insert(id) {
                return Err("cycle or repeated node".into());
            }
            let n = nodes.get(id).ok_or("missing skeleton node")?;
            if let Some(i) = n.get("skin") {
                if i.num()? != 0 || n.get("mesh").is_none() {
                    return Err("invalid skin binding".into());
                }
            }
            let index = order.len();
            order.push((id, parent, local(n)?));
            for child in n.get("children").map(J::arr).transpose()?.unwrap_or(&[]) {
                stack.push((child.num()?, Some(index)));
            }
        }
        if joints.iter().any(|id| !seen.contains(id))
            || joints.iter().collect::<HashSet<_>>().len() != joints.len()
        {
            return Err("missing or duplicate joint".into());
        }
        if let Some(root) = s.get("skeleton") {
            let root = root.num()?;
            let mut under = HashSet::new();
            for &(id, parent, _) in &order {
                if id == root || parent.is_some_and(|p: usize| under.contains(&order[p].0)) {
                    under.insert(id);
                }
            }
            if !joints.iter().all(|id| under.contains(id)) {
                return Err("invalid skeleton root".into());
            }
        }
        let inverse = if let Some(i) = s.get("inverseBindMatrices") {
            data.rows::<16>(i.num()?, joints.len(), false)?
                .into_iter()
                .map(|a| {
                    if [a[3], a[7], a[11], a[15]] != [0., 0., 0., 1.] {
                        return Err("non-affine inverse bind matrix".to_string());
                    }
                    Ok(X {
                        r: std::array::from_fn(|k| [a[k * 4], a[k * 4 + 1], a[k * 4 + 2]]),
                        t: V(a[12], a[13], a[14]),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            vec![X::id(); joints.len()]
        };
        let mut targets: HashSet<_> = joints.iter().copied().collect();
        let mut rigid = HashSet::new();
        for &(id, parent, _) in order.iter().rev() {
            if nodes[id].get("mesh").is_some() && nodes[id].get("skin").is_none() {
                rigid.insert(id);
            }
            if let Some(p) = parent {
                if targets.contains(&id) {
                    targets.insert(order[p].0);
                }
                if rigid.contains(&id) {
                    rigid.insert(order[p].0);
                }
            }
        }
        targets.retain(|id| !rigid.contains(id));
        Ok(Some(Self {
            clips: animation::Library::read(json, nodes, data, &targets)?,
            order,
            joints,
            inverse,
            faces: HashMap::new(),
        }))
    }
    pub(super) fn influences(
        &self,
        data: &Data,
        attrs: &J,
        count: usize,
    ) -> Result<Vec<Influence>, String> {
        let joints = data.rows::<4>(number(attrs, "JOINTS_0")?, count, true)?;
        let weights = data.rows::<4>(number(attrs, "WEIGHTS_0")?, count, false)?;
        joints
            .into_iter()
            .zip(weights)
            .map(|(j, w)| {
                let sum = w.iter().sum::<f32>();
                if j.iter().any(|&x| x as usize >= self.joints.len())
                    || w.iter().any(|x| !(0. ..=1.).contains(x))
                    || sum < 1e-8
                {
                    return Err("invalid joint index or weights".into());
                }
                Ok(Influence {
                    indices: j.map(|x| x as u16),
                    weights: w.map(|x| x / sum),
                })
            })
            .collect()
    }
    pub fn palette(
        &self,
        bends: &[Bend],
        time: f32,
        player: Option<&Player>,
    ) -> Result<Vec<JointMatrix>, String> {
        let pose = player
            .map(|p| self.clips.sample(p, time))
            .transpose()?
            .unwrap_or_default();
        let mut deltas = HashMap::new();
        for b in bends {
            let id = *self.joints.get(b.joint).ok_or("bend joint out of range")?;
            let angle = b.degrees.to_radians()
                * (std::f32::consts::TAU * time / b.period + b.phase.to_radians()).sin();
            let (s, c) = angle.sin_cos();
            deltas.insert(
                id,
                X {
                    r: [[c, s, 0.], [-s, c, 0.], [0., 0., 1.]],
                    ..X::id()
                },
            );
        }
        let mut worlds = Vec::<X>::new();
        let mut by_id = HashMap::new();
        for &(id, parent, mut local) in &self.order {
            if let Some(trs) = pose.get(&id) {
                local = compose(*trs);
            }
            if let Some(delta) = deltas.get(&id) {
                local = local.then(*delta);
            }
            let world = parent.map_or(local, |p| worlds[p].then(local));
            worlds.push(world);
            by_id.insert(id, world);
        }
        Ok(self
            .joints
            .iter()
            .zip(&self.inverse)
            .map(|(id, ib)| {
                let X {
                    r: [a, b, c],
                    t: V(x, y, z),
                } = by_id[id].then(*ib);
                [a, b, c, [x, y, z]]
            })
            .collect())
    }
    pub fn deform(
        &self,
        index: usize,
        palette: &[JointMatrix],
        mut points: [V; 3],
        mut normals: Option<[V; 3]>,
    ) -> Result<([V; 3], Option<[V; 3]>), String> {
        let Some(weights) = self.faces.get(&index) else {
            return Ok((points, normals));
        };
        if palette.len() != self.joints.len() {
            return Err("joint palette mismatch".into());
        }
        for (i, w) in weights.iter().enumerate() {
            let mut m = [[0.; 3]; 4];
            for (&id, &weight) in w.indices.iter().zip(&w.weights) {
                if weight == 0. {
                    continue;
                }
                for (dst, src) in m
                    .iter_mut()
                    .flatten()
                    .zip(palette[id as usize].iter().flatten())
                {
                    *dst += weight * src;
                }
            }
            let [a, b, c, [x, y, z]] = m;
            points[i] = X {
                r: [a, b, c],
                t: V(x, y, z),
            }
            .point(points[i]);
            if let Some(ns) = &mut normals {
                let [u, v, h] = [a, b, c].map(|[x, y, z]| V(x, y, z));
                let V(x, y, z) = u.cross(v);
                let det = x * h.0 + y * h.1 + z * h.2;
                if !det.is_finite() || det.abs() < 1e-12 {
                    return Err("singular skin normal transform".into());
                }
                ns[i] = crate::studio::transform_normals(m, [ns[i] * det.signum(); 3])[0];
            }
        }
        Ok((points, normals))
    }
}
