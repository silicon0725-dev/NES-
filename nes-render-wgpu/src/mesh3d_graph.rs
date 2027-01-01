//! Fixed-size, single-queue frame graph. No GPU handles or per-frame compilation.
use super::BackendError;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pass {
    Prepare,
    Cull,
    Shadow,
    Opaque,
    Transparent,
    BloomExtract,
    BlurX,
    BlurY,
    ToneMap,
    Readback,
}

// Single assignment: OpaqueColor and Composited are successive versions of the
// same target. Only the last reader may overwrite a version in-place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Resource {
    Frame,
    Models,
    Geometry,
    Atlas,
    Rows,
    Indirect,
    ShadowDepth,
    Depth,
    OpaqueColor,
    Composited,
    Bright,
    Horizontal,
    Bloom,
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
    pub pass: Pass,
    pub load_color: bool,
    pub load_depth: bool,
    pub store_depth: bool,
}

#[derive(Debug)]
pub(super) struct Graph {
    pub steps: Vec<Step>,
    nodes: Vec<Node>,
    // Inclusive first/last encoded use; handles live across frames, contents do not.
    ranges: BTreeMap<Resource, (usize, usize)>,
}

impl Graph {
    pub fn build(
        compute: bool,
        shadows: bool,
        blend: bool,
        post: Option<super::PostProcess3D>,
    ) -> Result<Self, BackendError> {
        use Pass::*;
        // Register from outputs back to inputs. Execution order is derived, not declared.
        let output = if blend { Composited } else { OpaqueColor };
        let mut nodes = vec![Node::new(
            Readback,
            &[if post.is_some() { DisplayColor } else { output }],
            &[Staging],
        )];
        if let Some(settings) = post {
            if settings.bloom > 0. {
                nodes.push(Node::new(ToneMap, &[output, Bloom], &[DisplayColor]));
                nodes.push(Node::new(BlurY, &[Horizontal], &[Bloom]));
                nodes.push(Node::new(BlurX, &[Bright], &[Horizontal]));
                nodes.push(Node::new(BloomExtract, &[output], &[Bright]));
            } else {
                nodes.push(Node::new(ToneMap, &[output], &[DisplayColor]));
            }
        }
        let mut draw = vec![Frame, Geometry, Atlas, Rows];
        let mut visible = vec![Rows];
        if compute {
            draw.push(Indirect);
            visible.push(Indirect);
        }
        let mut lit = draw.clone();
        if shadows {
            lit.push(ShadowDepth);
        }
        if blend {
            let mut inputs = lit.clone();
            inputs.extend([OpaqueColor, Depth]);
            nodes.push(Node::new(Transparent, &inputs, &[Composited]));
        }
        nodes.push(Node::new(Opaque, &lit, &[OpaqueColor, Depth]));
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
        let mut ready = BTreeSet::from([Frame, Models, Geometry, Atlas]);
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
            if n.writes.contains(&Composited)
                && (!n.reads.contains(&OpaqueColor) || ranges[&OpaqueColor].1 != i)
            {
                return Err("in-place composite would overwrite live OpaqueColor".into());
            }
            let depth = if n.pass == Pass::Shadow {
                ShadowDepth
            } else {
                Depth
            };
            steps.push(Step {
                pass: n.pass,
                load_color: n.writes.contains(&Composited),
                load_depth: n.reads.contains(&Depth),
                store_depth: n.writes.contains(&depth) && ranges[&depth].1 > i,
            });
        }
        Ok(Self {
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
            if !matches!(r, Frame | Models | Geometry | Atlas | Staging) {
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
            let g = Graph::build(gpu, sun, alpha, None).unwrap();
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
