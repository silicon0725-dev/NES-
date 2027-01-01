//! glTF local TRS tracks. Absolute host time keeps seek and replay deterministic.
use super::*;
use std::collections::{HashMap, HashSet};
type Q = [f32; 4];
#[test]
fn quaternion_and_hermite_rules() {
    let identity = [0., 0., 0., 1.];
    assert_eq!(
        blend(identity, identity.map(|v| -v), 0.5, true).unwrap(),
        identity
    );
    let q = blend(identity, [0., 0., 1., 0.], 0.25, true).unwrap();
    assert!((q[2] - std::f32::consts::FRAC_PI_8.sin()).abs() < 1e-6);
    let mut track = Track {
        node: 0,
        path: 0,
        mode: Mode::Cubic,
        times: vec![1., 3.],
        values: vec![[0.; 4]; 6],
    };
    track.values[2][0] = 1.;
    assert_eq!(track.sample(2.).unwrap()[0], 0.25);
    assert_eq!(track.sample(0.).unwrap()[0], 0.);
    track.path = 1;
    track.values[1] = identity;
    track.values[4] = [0., 0., 1., 0.];
    let v = track.sample(2.).unwrap();
    assert!((dot(v, v) - 1.).abs() < 1e-6);
}
type Poses = HashMap<usize, Pose>;
#[derive(Clone, Copy)]
enum Mode {
    Step,
    Linear,
    Cubic,
}
struct Track {
    node: usize,
    path: usize,
    mode: Mode,
    times: Vec<f32>,
    values: Vec<Q>,
}
struct AnimationClip {
    duration: f32,
    tracks: Vec<Track>,
}
pub(crate) struct Library {
    base: Poses,
    clips: Vec<AnimationClip>,
}
pub(crate) struct Player {
    pub clip: usize,
    pub rate: f32,
    pub offset: f32,
    pub looping: bool,
    /// Target clip, start in host seconds, fade length (zero = cut).
    pub transition: Option<(usize, f32, f32)>,
}
fn dot(a: Q, b: Q) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn unit(a: Q) -> Result<Q, String> {
    let n = dot(a, a).sqrt();
    if !n.is_finite() || n < 1e-8 {
        return Err("invalid rotation sample".into());
    }
    Ok(a.map(|x| x / n))
}
fn blend(a: Q, mut b: Q, t: f32, rotation: bool) -> Result<Q, String> {
    let (mut l, mut r) = (1. - t, t);
    if rotation {
        let d = dot(a, b);
        if d < 0. {
            b = b.map(|v| -v);
        }
        if d.abs() < 0.9995 {
            let angle = d.abs().acos();
            l = (l * angle).sin() / angle.sin();
            r = (r * angle).sin() / angle.sin();
        }
    }
    let v = std::array::from_fn(|i| l * a[i] + r * b[i]);
    if rotation {
        unit(v)
    } else {
        Ok(v)
    }
}
impl Track {
    fn sample(&self, t: f32) -> Result<Q, String> {
        let next = self.times.partition_point(|&at| at <= t);
        let i = next.saturating_sub(1);
        let cubic = matches!(self.mode, Mode::Cubic);
        let a = self.values[if cubic { 3 * i + 1 } else { i }];
        if next == 0 || next == self.times.len() || matches!(self.mode, Mode::Step) {
            return Ok(a);
        }
        let dt = self.times[next] - self.times[i];
        let u = (t - self.times[i]) / dt;
        if !cubic {
            return blend(a, self.values[next], u, self.path == 1);
        }
        // glTF stores derivatives per second, not per normalized interval.
        let [outgoing, incoming, b] = [3 * i + 2, 3 * next, 3 * next + 1].map(|k| self.values[k]);
        let h = u * u * (3. - 2. * u);
        let value = std::array::from_fn(|j| {
            (1. - h) * a[j]
                + h * b[j]
                + dt * u * (1. - u) * ((1. - u) * outgoing[j] - u * incoming[j])
        });
        if self.path == 1 {
            unit(value)
        } else {
            Ok(value)
        }
    }
}
impl Library {
    pub(super) fn read(
        json: &J,
        nodes: &[J],
        data: &skin::Data,
        targets: &HashSet<usize>,
    ) -> Result<Self, String> {
        let mut base = HashMap::new();
        let mut clips = Vec::new();
        let mut budget = 1_000_000usize;
        for clip in json
            .get("animations")
            .map(J::arr)
            .transpose()?
            .unwrap_or(&[])
        {
            let samplers = field(clip, "samplers")?.arr()?;
            let mut seen = HashSet::new();
            let mut duration = 0f32;
            let mut tracks = Vec::new();
            for channel in field(clip, "channels")?.arr()? {
                let target = field(channel, "target")?;
                let node = number(target, "node")?;
                if !targets.contains(&node) || nodes[node].get("matrix").is_some() {
                    return Err(
                        "animation needs a TRS skeleton node without baked rigid descendants"
                            .into(),
                    );
                }
                base.insert(node, rest(&nodes[node])?);
                let path = match field(target, "path")?.str()? {
                    "translation" => 0,
                    "rotation" => 1,
                    "scale" => 2,
                    _ => return Err("unsupported animation path".into()),
                };
                if !seen.insert((node, path)) {
                    return Err("duplicate animation channel".into());
                }
                let s = samplers
                    .get(number(channel, "sampler")?)
                    .ok_or("missing animation sampler")?;
                let mode = match s
                    .get("interpolation")
                    .map(J::str)
                    .transpose()?
                    .unwrap_or("LINEAR")
                {
                    "STEP" => Mode::Step,
                    "LINEAR" => Mode::Linear,
                    "CUBICSPLINE" => Mode::Cubic,
                    _ => return Err("invalid interpolation".into()),
                };
                let input = number(s, "input")?;
                let output = number(s, "output")?;
                let n = data
                    .access
                    .get(input)
                    .ok_or("missing animation input")?
                    .count;
                let stride = if matches!(mode, Mode::Cubic) { 3 } else { 1 };
                if n == 0 || (stride == 3 && n < 2) || n > budget / stride {
                    return Err("invalid animation key count".into());
                }
                budget -= n * stride;
                let times: Vec<_> = data
                    .rows::<1>(input, n, false)?
                    .into_iter()
                    .map(|[v]| v)
                    .collect();
                if times[0] < 0. || times.windows(2).any(|w| w[0] >= w[1]) {
                    return Err("animation times must increase".into());
                }
                duration = duration.max(times[n - 1]);
                let values = if path == 1 {
                    let mut rows = data.rows::<4>(output, n * stride, false)?;
                    for q in rows.iter_mut().skip(stride / 2).step_by(stride) {
                        if (dot(*q, *q) - 1.).abs() > 0.002 {
                            return Err("non-unit animation rotation".into());
                        }
                        *q = unit(*q)?;
                    }
                    rows
                } else {
                    data.rows::<3>(output, n * stride, false)?
                        .into_iter()
                        .map(|[x, y, z]| [x, y, z, 0.])
                        .collect()
                };
                tracks.push(Track {
                    node,
                    path,
                    mode,
                    times,
                    values,
                });
            }
            if tracks.is_empty() {
                return Err("empty animation".into());
            }
            clips.push(AnimationClip { duration, tracks });
        }
        Ok(Self { base, clips })
    }
    pub fn check(&self, index: usize) -> Result<(), String> {
        self.clips
            .get(index)
            .map(|_| ())
            .ok_or_else(|| "animation index out of range".into())
    }
    fn pose(&self, index: usize, time: f32, looping: bool) -> Result<Poses, String> {
        let clip = self
            .clips
            .get(index)
            .ok_or("animation index out of range")?;
        if !time.is_finite() {
            return Err("invalid animation time".into());
        }
        let t = if looping && clip.duration > 0. {
            time.rem_euclid(clip.duration)
        } else {
            time.clamp(0., clip.duration)
        };
        let mut pose = self.base.clone();
        for track in &clip.tracks {
            let v = track.sample(t)?;
            if !v.iter().all(|x| x.is_finite()) {
                return Err("invalid animation sample".into());
            }
            pose.get_mut(&track.node).unwrap()[track.path] = v;
        }
        Ok(pose)
    }
    pub(super) fn sample(&self, p: &Player, time: f32) -> Result<Poses, String> {
        let source = || self.pose(p.clip, p.offset + time * p.rate, p.looping);
        let Some((index, start, duration)) = p.transition else {
            return source();
        };
        if time < start {
            return source();
        }
        let elapsed = time - start;
        let target = self.pose(index, elapsed * p.rate, p.looping)?;
        if elapsed >= duration {
            return Ok(target);
        }
        let mut result = source()?;
        for (id, trs) in &mut result {
            for (k, v) in trs.iter_mut().enumerate() {
                *v = blend(*v, target[id][k], elapsed / duration, k == 1)?;
            }
        }
        Ok(result)
    }
}
