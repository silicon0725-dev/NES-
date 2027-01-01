//! Fixed-size, single-queue frame graph. No GPU handles or per-frame compilation.
use super::{BackendError, LightMode3D};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pass {
    Prepare,
    Cull,
    ClusterLights,
    Shadow,
    Opaque,
    Ssao,
    Bilateral,
    ApplyAo,
    Transparent,
    BloomExtract,
    BlurX,
    BlurY,
    ToneMap,
    Fxaa,
    Readback,
}

// Single assignment: OpaqueColor and Composited are successive versions of the
// same target. Only the last reader may overwrite a version in-place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Resource {
    Frame,
    Models,
    Emitters,
    LightMasks,
    Geometry,
    Atlas,
    Rows,
    Indirect,
    ShadowDepth,
    Depth,
    OpaqueColor,
    IndirectLight,
    RawAo,
    FilteredAo,
    Shaded,
    Composited,
    Bright,
    Horizontal,
    Bloom,
    ToneMapped,
    DisplayColor,
    Staging,
}
use Resource::*;

#[derive(Debug)]
struct Node {
    pass: Pass,
    reads: Vec<Resource>,
    writes: Vec<Resource>,
}
impl Node {
    fn new(pass: Pass, reads: &[Resource], writes: &[Resource]) -> Self {
        Self {
            pass,
            reads: reads.to_vec(),
            writes: writes.to_vec(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Step {
    pub resolve_color: bool,
    pub pass: Pass,
    pub load_color: bool,
    pub load_depth: bool,
    pub store_depth: bool,
}

#[derive(Debug)]
pub(super) struct Graph {
    pub steps: Vec<Step>,
    pub shadow_maps: usize,
    nodes: Vec<Node>,
    // Inclusive first/last encoded use; handles live across frames, contents do not.
    ranges: BTreeMap<Resource, (usize, usize)>,
}

impl Graph {
    /// The scene stays multisampled across all in-place edits. Only its final
    /// writer resolves to the single-sample target consumed by post or readback.
    pub fn enable_msaa(&mut self) {
        let last = self
            .steps
            .iter_mut()
            .rev()
            .find(|s| matches!(s.pass, Pass::Opaque | Pass::ApplyAo | Pass::Transparent))
            .expect("scene color writer");
        last.resolve_color = true;
    }
    pub fn build(
        compute: bool,
        shadows: bool,
        blend: bool,
        post: Option<super::PostProcess3D>,
        ssao: bool,
        lighting: LightMode3D,
    ) -> Result<Self, BackendError> {
        use Pass::*;
        // Register from outputs back to inputs. Execution order is derived, not declared.
        if ssao && post.is_none() {
            return Err(BackendError::ConfigMismatch(
                "SSAO requires linear post".into(),
            ));
        }
        let solid = if ssao { Shaded } else { OpaqueColor };
        let output = if blend { Composited } else { solid };
        let mut nodes = vec![Node::new(
            Readback,
            &[if post.is_some() { DisplayColor } else { output }],
            &[Staging],
        )];
        if let Some(settings) = post {
            let tone_output = if settings.fxaa {
                nodes.push(Node::new(Fxaa, &[ToneMapped], &[DisplayColor]));
                ToneMapped
            } else {
                DisplayColor
            };
            if settings.bloom > 0. {
                nodes.push(Node::new(ToneMap, &[output, Bloom], &[tone_output]));
                nodes.push(Node::new(BlurY, &[Horizontal], &[Bloom]));
                nodes.push(Node::new(BlurX, &[Bright], &[Horizontal]));
                nodes.push(Node::new(BloomExtract, &[output], &[Bright]));
            } else {
                nodes.push(Node::new(ToneMap, &[output], &[tone_output]));
            }
        }
        let mut draw = vec![Frame, Geometry, Atlas, Rows];
        let mut visible = vec![Rows];
        if compute {
            draw.push(Indirect);
            visible.push(Indirect);
        }
        let mut lit = draw.clone();
        if lighting != LightMode3D::Forward {
            lit.push(Emitters);
        }
        if matches!(lighting, LightMode3D::Clustered { .. }) {
            lit.push(LightMasks);
            nodes.push(Node::new(ClusterLights, &[Frame, Emitters], &[LightMasks]));
        }
        if shadows {
            lit.push(ShadowDepth);
        }
        if blend {
            let mut inputs = lit.clone();
            inputs.extend([solid, Depth]);
            nodes.push(Node::new(Transparent, &inputs, &[Composited]));
        }
        if ssao {
            nodes.push(Node::new(
                ApplyAo,
                &[Frame, Depth, OpaqueColor, IndirectLight, FilteredAo],
                &[Shaded],
            ));
            nodes.push(Node::new(Bilateral, &[Frame, Depth, RawAo], &[FilteredAo]));
            nodes.push(Node::new(Ssao, &[Frame, Depth], &[RawAo]));
            nodes.push(Node::new(
                Opaque,
                &lit,
                &[OpaqueColor, Depth, IndirectLight],
            ));
        } else {
            nodes.push(Node::new(Opaque, &lit, &[OpaqueColor, Depth]));
        }
        if shadows {
            nodes.push(Node::new(Shadow, &draw, &[ShadowDepth]));
        }
        nodes.push(Node::new(
            if compute { Cull } else { Prepare },
            &[Frame, Models],
            &visible,
        ));
        Self::compile(nodes).map_err(BackendError::ConfigMismatch)
    }

    fn compile(mut pending: Vec<Node>) -> Result<Self, String> {
        let mut ready = BTreeSet::from([Frame, Models, Geometry, Atlas, Emitters]);
        let mut known = ready.clone();
        let mut passes = BTreeSet::new();
        for node in &pending {
            if !passes.insert(node.pass) {
                return Err(format!("duplicate pass {:?}", node.pass));
            }
            for &r in &node.writes {
                if !known.insert(r) {
                    return Err(format!("duplicate or imported output {r:?}"));
                }
            }
        }
        for node in &pending {
            for r in &node.reads {
                if !known.contains(r) {
                    return Err(format!("{:?} missing producer for {r:?}", node.pass));
                }
            }
        }
        let mut nodes = Vec::with_capacity(pending.len());
        let mut ranges = BTreeMap::new();
        // Tiny graph: stable registration order breaks ties between independent nodes.
        while !pending.is_empty() {
            let Some(i) = pending
                .iter()
                .position(|n| n.reads.iter().all(|r| ready.contains(r)))
            else {
                return Err(format!("3D pass dependency cycle: {pending:?}"));
            };
            let node = pending.remove(i);
            let index = nodes.len();
            for &r in node.reads.iter().chain(&node.writes) {
                ranges.entry(r).or_insert((index, index)).1 = index;
            }
            ready.extend(node.writes.iter().copied());
            nodes.push(node);
        }
        // Vertical blur reuses the bright-pass texture. They must never be live together.
        if let (Some(bright), Some(bloom)) = (ranges.get(&Bright), ranges.get(&Bloom)) {
            if bright.1 >= bloom.0 {
                return Err("Bloom would overwrite live Bright".into());
            }
        }
        let mut steps = Vec::with_capacity(nodes.len());
        for (i, n) in nodes.iter().enumerate() {
            let previous = match n.pass {
                Pass::ApplyAo => Some(OpaqueColor),
                Pass::Transparent if ranges.contains_key(&Shaded) => Some(Shaded),
                Pass::Transparent => Some(OpaqueColor),
                _ => None,
            };
            if let Some(r) = previous {
                if !n.reads.contains(&r) || ranges[&r].1 != i {
                    return Err(format!("in-place composite would overwrite live {r:?}"));
                }
            }
            let depth = if n.pass == Pass::Shadow {
                ShadowDepth
            } else {
                Depth
            };
            steps.push(Step {
                resolve_color: false,
                pass: n.pass,
                load_color: previous.is_some(),
                load_depth: n.pass == Pass::Transparent,
                store_depth: n.writes.contains(&depth) && ranges[&depth].1 > i,
            });
        }
        Ok(Self {
            shadow_maps: usize::from(ranges.contains_key(&ShadowDepth)),
            steps,
            nodes,
            ranges,
        })
    }
}

impl fmt::Display for Graph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "RenderGraph3D ({} nodes, 1 submit)", self.steps.len())?;
        for (i, (n, step)) in self.nodes.iter().zip(&self.steps).enumerate() {
            write!(f, "  {i} {:?}: {:?} -> {:?}", n.pass, n.reads, n.writes)?;
            if step.resolve_color {
                write!(f, " MSAA×4 resolve")?;
            }
            if n.pass == Pass::Shadow && self.shadow_maps > 1 {
                write!(f, " CSM×{}", self.shadow_maps)?;
            }
            if matches!(n.pass, Pass::Shadow | Pass::Opaque | Pass::Transparent) {
                write!(
                    f,
                    " depth={}/{}",
                    if step.load_depth { "load" } else { "clear" },
                    if step.store_depth { "store" } else { "discard" }
                )?;
            }
            f.write_char('\n')?;
        }
        f.write_str("  frame-local:")?;
        for (r, (first, last)) in &self.ranges {
            if !matches!(r, Frame | Models | Geometry | Atlas | Emitters | Staging) {
                write!(f, " {r:?}[{first}..={last}]")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pass::*;
    #[test]
    fn options_drive_order_and_attachment_lifetimes() {
        for flags in 0..8 {
            let (gpu, sun, alpha) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
            let g = Graph::build(gpu, sun, alpha, None, false, LightMode3D::Forward).unwrap();
            let mut want = vec![if gpu { Cull } else { Prepare }];
            if sun {
                want.push(Shadow);
            }
            let main = want.len();
            want.push(Opaque);
            if alpha {
                want.push(Transparent);
            }
            want.push(Readback);
            assert_eq!(g.steps.iter().map(|s| s.pass).collect::<Vec<_>>(), want);
            assert_eq!(g.ranges[&Depth], (main, main + usize::from(alpha)));
            assert_eq!(g.steps[main].store_depth, alpha);
            assert!(!g.steps[main].load_depth);
            assert_eq!(g.ranges.contains_key(&Indirect), gpu);
            if sun {
                assert!(g.steps[1].store_depth);
                assert_eq!(g.ranges[&ShadowDepth], (1, want.len() - 2));
            }
            if alpha {
                let a = g.steps[main + 1];
                assert!(a.load_color && a.load_depth && !a.store_depth);
                assert_eq!(g.ranges[&Composited], (main + 1, main + 2));
            }
        }
    }
    #[test]
    fn post_lifetimes_follow_last_color_writer() {
        for compute in [false, true] {
            for alpha in [false, true] {
                for bloom in [0., 0.4] {
                    let g = Graph::build(
                        compute,
                        true,
                        alpha,
                        Some(super::super::PostProcess3D {
                            bloom,
                            ..Default::default()
                        }),
                        false,
                        LightMode3D::Forward,
                    )
                    .unwrap();
                    let end = g.steps.len() - 1;
                    let color = if alpha { Composited } else { OpaqueColor };
                    assert_eq!(g.steps[end - 1].pass, ToneMap);
                    assert_eq!(g.ranges[&color].1, end - 1);
                    assert_eq!(g.ranges[&DisplayColor], (end - 1, end));
                    assert_eq!(g.ranges.contains_key(&Bright), bloom > 0.);
                    if bloom > 0. {
                        assert_eq!(g.ranges[&Bright], (end - 4, end - 3));
                        assert_eq!(g.ranges[&Horizontal], (end - 3, end - 2));
                        assert_eq!(g.ranges[&Bloom], (end - 2, end - 1));
                    }
                }
            }
        }
    }
    #[test]
    fn msaa_resolves_once_after_the_last_scene_edit() {
        for (ao, alpha, writer) in [
            (false, false, Opaque),
            (true, false, ApplyAo),
            (false, true, Transparent),
            (true, true, Transparent),
        ] {
            let mut g = Graph::build(
                true,
                true,
                alpha,
                Some(Default::default()),
                ao,
                LightMode3D::Forward,
            )
            .unwrap();
            assert!(!g.steps.iter().any(|s| s.resolve_color));
            g.enable_msaa();
            let resolves: Vec<_> = g
                .steps
                .iter()
                .filter(|s| s.resolve_color)
                .map(|s| s.pass)
                .collect();
            assert_eq!(resolves, [writer]);
        }
    }
    #[test]
    fn fxaa_consumes_encoded_color_only_when_enabled() {
        for bloom in [0., 0.4] {
            for fxaa in [false, true] {
                let post = super::super::PostProcess3D {
                    bloom,
                    fxaa,
                    ..Default::default()
                };
                let g =
                    Graph::build(true, true, true, Some(post), true, LightMode3D::Forward).unwrap();
                let end = g.steps.len() - 1;
                assert_eq!(g.steps[end].pass, Readback);
                assert_eq!(g.steps[end - 1 - usize::from(fxaa)].pass, ToneMap);
                assert_eq!(g.ranges.contains_key(&ToneMapped), fxaa);
                if fxaa {
                    assert_eq!(g.steps[end - 1].pass, Fxaa);
                    assert_eq!(g.ranges[&ToneMapped], (end - 2, end - 1));
                }
            }
        }
    }
    #[test]
    fn occlusion_samples_stored_depth_before_transparency() {
        assert!(Graph::build(false, false, false, None, true, LightMode3D::Forward).is_err());
        for alpha in [false, true] {
            let g = Graph::build(
                true,
                true,
                alpha,
                Some(Default::default()),
                true,
                LightMode3D::Forward,
            )
            .unwrap();
            let mut order = vec![Cull, Shadow, Opaque, Ssao, Bilateral, ApplyAo];
            if alpha {
                order.push(Transparent);
            }
            order.extend([ToneMap, Readback]);
            assert_eq!(g.steps.iter().map(|s| s.pass).collect::<Vec<_>>(), order);
            assert!(g.steps[2].store_depth);
            assert_eq!(g.ranges[&Depth], (2, 5 + usize::from(alpha)));
            assert_eq!(g.ranges[&IndirectLight], (2, 5));
            assert_eq!(g.ranges[&OpaqueColor], (2, 5));
            assert!(g.steps[5].load_color && !g.steps[5].load_depth);
            if alpha {
                assert!(g.steps[6].load_depth && g.steps[6].load_color);
            }
        }
    }
    #[test]
    fn cluster_masks_feed_both_lit_passes_but_not_shadows() {
        for mode in [
            LightMode3D::Reference,
            LightMode3D::Clustered { measure: false },
        ] {
            let g = Graph::build(true, true, true, Some(Default::default()), true, mode).unwrap();
            let clustered = mode != LightMode3D::Reference;
            assert_eq!(g.ranges.contains_key(&LightMasks), clustered);
            for n in &g.nodes {
                let lit = matches!(n.pass, Opaque | Transparent);
                assert_eq!(n.reads.contains(&LightMasks), clustered && lit);
                assert_eq!(n.reads.contains(&Emitters), lit || n.pass == ClusterLights);
            }
            if clustered {
                let (begin, end) = g.ranges[&LightMasks];
                assert_eq!(g.steps[begin].pass, ClusterLights);
                assert_eq!(g.steps[end].pass, Transparent);
            }
        }
    }
    #[test]
    fn rejects_invalid_dependencies_before_encoding() {
        let bad = |nodes| Graph::compile(nodes).unwrap_err();
        assert!(bad(vec![
            Node::new(BloomExtract, &[], &[Bright]),
            Node::new(BlurY, &[Bright], &[Bloom])
        ])
        .contains("overwrite"));
        assert!(bad(vec![Node::new(Opaque, &[Rows], &[Depth])]).contains("missing producer"));
        assert!(bad(vec![Node::new(Opaque, &[], &[Frame])]).contains("imported"));
        assert!(bad(vec![
            Node::new(Opaque, &[], &[Depth]),
            Node::new(Shadow, &[], &[Depth])
        ])
        .contains("duplicate"));
        assert!(bad(vec![
            Node::new(Opaque, &[Rows], &[Depth]),
            Node::new(Cull, &[Depth], &[Rows])
        ])
        .contains("cycle"));
        assert!(bad(vec![
            Node::new(Transparent, &[OpaqueColor], &[Composited]),
            Node::new(Opaque, &[], &[OpaqueColor]),
            Node::new(Readback, &[OpaqueColor, Composited], &[Staging])
        ])
        .contains("overwrite"));
    }
}
