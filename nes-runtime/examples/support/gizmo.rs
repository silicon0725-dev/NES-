//! Screen-space handles for root-level sprites. All previews use the original snapshot.
use super::editor_shell_logic::STAGE_CELL;
use super::{sprite_targets, Inspector, TransactionLog, GRID_SNAP, STAGE};
use nes_scene::{SceneTree, Transform2D, Uid, Value, Vec2};

const ARM: f32 = 40.0;
const SCALE: f32 = 26.0;
const RADIUS: f32 = 55.0;
const DOTS: usize = 48;
pub(super) const PARTS: usize = 5 + DOTS;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Handle {
    Move,
    X,
    Y,
    Rotate,
    Scale,
}

// Centers and sizes in screen pixels. Part 0/1: X; 2/3: Y; 4: uniform scale.
pub(super) fn part(i: usize) -> (f32, f32, f32, f32) {
    match i {
        0 => (ARM / 2.0, 0.0, ARM, 3.0),
        1 => (ARM, 0.0, 9.0, 9.0),
        2 => (0.0, ARM / 2.0, 3.0, ARM),
        3 => (0.0, ARM, 9.0, 9.0),
        4 => (SCALE, SCALE, 10.0, 10.0),
        _ => {
            let a = std::f32::consts::TAU * (i - 5) as f32 / DOTS as f32;
            (RADIUS * a.cos(), RADIUS * a.sin(), 3.0, 3.0)
        }
    }
}

pub(super) fn hit(x: f32, y: f32) -> Option<Handle> {
    if (x - SCALE).abs() <= 7.0 && (y - SCALE).abs() <= 7.0 {
        Some(Handle::Scale)
    } else if (12.0..=ARM + 6.0).contains(&x) && y.abs() <= 5.0 {
        Some(Handle::X)
    } else if (12.0..=ARM + 6.0).contains(&y) && x.abs() <= 5.0 {
        Some(Handle::Y)
    } else if (x.hypot(y) - RADIUS).abs() <= 5.0 {
        Some(Handle::Rotate)
    } else {
        None
    }
}

pub(super) fn anchor(tree: &SceneTree, ids: &[Uid]) -> Option<Vec2> {
    let nodes = sprite_targets(tree, ids)?;
    for &id in &nodes {
        if tree.parent(id) != Some(tree.root())
            || matches!(tree.prop(id, "visible"), Some(Value::Bool(false)))
        {
            return None;
        }
    }
    Some(tree.local(nodes[0])?.pos)
}

pub(super) struct Drag {
    before: Vec<(Uid, Transform2D)>,
    start: Vec2,
    handle: Handle,
}

impl Drag {
    pub(super) fn begin(
        tree: &SceneTree,
        ids: &[Uid],
        start: Vec2,
        handle: Handle,
    ) -> Option<Self> {
        anchor(tree, ids)?;
        let before = ids
            .iter()
            .map(|u| Some((u.clone(), tree.local(tree.find_by_uid(u)?)?)))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            before,
            start,
            handle,
        })
    }

    pub(super) fn matches(&self, ids: &[Uid]) -> bool {
        self.before.iter().map(|(u, _)| u).eq(ids.iter())
    }

    pub(super) fn restore(&self, tree: &mut SceneTree) {
        for (uid, t) in &self.before {
            if let Some(id) = tree.find_by_uid(uid) {
                tree.set_local(id, *t);
            }
        }
    }

    // Intersect allowed offsets rather than clamping objects independently.
    fn offset(&self, raw: f32, x: bool, snap: bool, clamp: bool) -> f32 {
        if (x && self.handle == Handle::Y) || (!x && self.handle == Handle::X) {
            return 0.0;
        }
        let axis = |t: &Transform2D| if x { t.pos.x } else { t.pos.y };
        let p = axis(&self.before[0].1);
        let d = if snap && raw != 0.0 {
            ((p + raw) / GRID_SNAP).round() * GRID_SNAP - p
        } else {
            raw
        };
        if !clamp || d == 0.0 {
            return d;
        }
        if self.before.len() == 1 {
            let pos = self.before[0].1.pos;
            let target = if x { (p + d, pos.y) } else { (pos.x, p + d) };
            let (landed, _) = super::editor_shell_logic::stage_clamp_feedback(target, true);
            let target = if x { landed.0 } else { landed.1 };
            return if target == p + d { d } else { target - p };
        }
        let (min, size) = if x {
            (STAGE.0, STAGE.2)
        } else {
            (STAGE.1, STAGE.3)
        };
        let mut lo = f32::NEG_INFINITY;
        let mut hi = f32::INFINITY;
        for (_, t) in &self.before {
            lo = lo.max(min - axis(t));
            hi = hi.min(min + size - STAGE_CELL - axis(t));
        }
        if lo > hi {
            0.0
        } else {
            d.clamp(lo, hi)
        }
    }

    pub(super) fn preview(
        &self,
        tree: &mut SceneTree,
        mouse: Vec2,
        snap: bool,
        clamp: bool,
    ) -> bool {
        let p = self.before[0].1.pos;
        let (sx, sy) = (self.start.x - p.x, self.start.y - p.y);
        let (mx, my) = (mouse.x - p.x, mouse.y - p.y);
        let mut corrected = false;
        let (mut dx, mut dy, mut angle, mut scale) = (0.0, 0.0, 0.0f32, 1.0);
        match self.handle {
            Handle::Rotate => {
                angle = (sx * my - sy * mx).atan2(sx * mx + sy * my);
                if snap {
                    let step = std::f32::consts::PI / 12.0;
                    angle = (angle / step).round() * step;
                }
            }
            Handle::Scale => {
                scale = ((sx * mx + sy * my) / (sx * sx + sy * sy)).clamp(0.01, 100.0);
                if snap {
                    scale = ((scale * 10.0).round() / 10.0).max(0.1);
                }
            }
            _ => {
                let (x, y) = (mouse.x - self.start.x, mouse.y - self.start.y);
                dx = self.offset(x, true, snap, clamp);
                dy = self.offset(y, false, snap, clamp);
                corrected = clamp
                    && (dx != self.offset(x, true, snap, false)
                        || dy != self.offset(y, false, snap, false));
            }
        }
        let (sin, cos) = angle.sin_cos();
        let mut updates = Vec::new();
        for (uid, t) in &self.before {
            let Some(id) = tree.find_by_uid(uid) else {
                self.restore(tree);
                return false;
            };
            let mut next = *t;
            next.pos = Vec2::new(t.pos.x + dx, t.pos.y + dy);
            if angle != 0.0 || scale != 1.0 {
                let (x, y) = (t.pos.x - p.x, t.pos.y - p.y);
                next.pos = Vec2::new(
                    p.x + scale * (cos * x - sin * y),
                    p.y + scale * (sin * x + cos * y),
                );
                next.rot += angle;
                next.scale.x *= scale;
                next.scale.y *= scale;
            }
            if ![
                next.pos.x,
                next.pos.y,
                next.rot,
                next.scale.x,
                next.scale.y,
                next.skew,
            ]
            .iter()
            .all(|v| v.is_finite())
            {
                self.restore(tree);
                return false;
            }
            updates.push((id, next));
        }
        for (id, t) in updates {
            tree.set_local(id, t);
        }
        corrected
    }

    pub(super) fn commit(
        self,
        tree: &mut SceneTree,
        log: &mut TransactionLog,
    ) -> Result<(), String> {
        let after = self
            .before
            .iter()
            .map(|(uid, _)| tree.local(tree.find_by_uid(uid)?))
            .collect::<Option<Vec<_>>>();
        self.restore(tree);
        let after = after.ok_or("missing drag target")?;
        let mut changes = self
            .before
            .into_iter()
            .zip(after)
            .filter(|((_, a), b)| a != b)
            .peekable();
        if changes.peek().is_none() {
            return Ok(());
        }
        let mut inspector = Inspector::new(tree, log);
        inspector.begin()?;
        for ((uid, _), t) in changes {
            inspector.modify_local(&uid, t)?;
        }
        inspector.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nes_scene::{NodeId, NodeKind};

    fn pair() -> (SceneTree, [NodeId; 2], [Uid; 2]) {
        let mut tree = SceneTree::new("root");
        let nodes = ["a", "b"].map(|s| tree.add_node(tree.root(), s, NodeKind::Sprite2D));
        tree.apply_pending();
        let ids = nodes.map(|n| tree.uid_of(n).unwrap());
        for (n, x) in nodes.into_iter().zip([100.0, 200.0]) {
            tree.set_local(n, Transform2D::from_pos(x, 100.0));
        }
        (tree, nodes, ids)
    }

    #[test]
    fn tips_ring_and_center() {
        assert_eq!(hit(0.0, 0.0), None);
        assert_eq!(hit(ARM, 0.0), Some(Handle::X));
        assert_eq!(hit(0.0, ARM), Some(Handle::Y));
        assert_eq!(hit(SCALE, SCALE), Some(Handle::Scale));
        for i in 5..PARTS {
            let (x, y, _, _) = part(i);
            assert_eq!(hit(x, y), Some(Handle::Rotate));
        }
    }

    #[test]
    fn shared_offset_clamps_leading_sprite_and_keeps_history() {
        let (mut tree, [a, b], ids) = pair();
        let mut log = TransactionLog::new();
        let d = Drag::begin(&tree, &ids, Vec2::ZERO, Handle::X).unwrap();
        assert!(d.preview(&mut tree, Vec2::new(900.0, 50.0), false, true));
        assert_eq!(tree.local(a).unwrap().pos, Vec2::new(652.0, 100.0));
        assert_eq!(tree.local(b).unwrap().pos, Vec2::new(752.0, 100.0));
        d.commit(&mut tree, &mut log).unwrap();
        assert!(log.undo(&mut tree).unwrap());
        assert!(!log.can_undo());
        let d = Drag::begin(&tree, &ids, Vec2::ZERO, Handle::Y).unwrap();
        assert!(!d.preview(&mut tree, Vec2::new(60.0, 9.0), true, true));
        assert_eq!(tree.local(a).unwrap().pos, Vec2::new(100.0, 112.0));
        d.restore(&mut tree);
        assert!(log.redo(&mut tree).unwrap());
        assert_eq!(tree.local(b).unwrap().pos.x, 752.0);
    }

    #[test]
    fn rotate_scale_about_primary_without_accumulation() {
        let (mut tree, [a, b], ids) = pair();
        let d = Drag::begin(&tree, &ids, Vec2::new(155.0, 100.0), Handle::Rotate).unwrap();
        for _ in 0..3 {
            d.preview(&mut tree, Vec2::new(100.0, 155.0), true, true);
        }
        assert_eq!(tree.local(a).unwrap().pos, Vec2::new(100.0, 100.0));
        let t = tree.local(b).unwrap();
        assert!((t.pos.x - 100.0).abs() < 0.001 && (t.pos.y - 200.0).abs() < 0.001);
        assert!((t.rot - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        d.restore(&mut tree);
        let d = Drag::begin(&tree, &ids, Vec2::new(126.0, 126.0), Handle::Scale).unwrap();
        d.preview(&mut tree, Vec2::new(152.0, 152.0), false, false);
        assert_eq!(tree.local(b).unwrap().pos.x, 300.0);
        assert_eq!(tree.local(a).unwrap().scale, Vec2::new(2.0, 2.0));
        d.restore(&mut tree);
        assert_eq!(tree.local(b).unwrap(), Transform2D::from_pos(200.0, 100.0));
    }
}
