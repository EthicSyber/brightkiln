//! Built-in components: names and 2D transforms, and the propagation of transforms down the hierarchy.

use super::{Entity, World};
use crate::collide::Vec2;
use std::collections::{BTreeMap, BTreeSet};

crate::bk_component! {
    /// An entity's name, shown by editors and written on its `entity` line in world text.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Name {
        /// The name.
        pub name: String,
    }
}

impl Name {
    /// A name.
    pub fn new(name: &str) -> Name {
        Name { name: name.to_string() }
    }
}

crate::bk_component! {
    /// Position, rotation and scale relative to the parent (or to the world for a root): the scale applies first,
    /// then the rotation (degrees, clockwise on screen), then the move to `pos`. The default is the identity.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Transform2D {
        /// Position.
        pub pos: Vec2,
        /// Rotation in degrees, clockwise on screen.
        pub angle: f32,
        /// Scale on each axis.
        pub scale: Vec2,
    }
}

impl Default for Transform2D {
    fn default() -> Self {
        Transform2D { pos: Vec2::default(), angle: 0.0, scale: Vec2 { x: 1.0, y: 1.0 } }
    }
}

impl Transform2D {
    /// A transform at `pos` without rotation or scaling.
    pub fn at(pos: Vec2) -> Transform2D {
        Transform2D { pos, ..Transform2D::default() }
    }
}

crate::bk_component! {
    /// The world transform of an entity with a [`Transform2D`], kept by [`propagate_transforms`]: the parent's
    /// world transform applied to the local one. Rotation and scale compose without skew: angles add, scales
    /// multiply per axis.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct GlobalTransform2D {
        /// Position in the world.
        pub pos: Vec2,
        /// Rotation in degrees, clockwise on screen.
        pub angle: f32,
        /// Scale on each axis.
        pub scale: Vec2,
    }
}

impl Default for GlobalTransform2D {
    fn default() -> Self {
        Transform2D::default().into()
    }
}

impl From<Transform2D> for GlobalTransform2D {
    fn from(t: Transform2D) -> Self {
        GlobalTransform2D { pos: t.pos, angle: t.angle, scale: t.scale }
    }
}

fn sc(angle: f32) -> (f32, f32) {
    let (s, c) = crate::sprite::sin_cos_deg(angle as f64);
    (s as f32, c as f32)
}

fn div_or_zero(a: f32, b: f32) -> f32 {
    if b == 0.0 {
        0.0
    } else {
        a / b
    }
}

impl GlobalTransform2D {
    /// Where local point `p` lands in the world.
    pub fn apply(&self, p: Vec2) -> Vec2 {
        let (s, c) = sc(self.angle);
        let (x, y) = (p.x * self.scale.x, p.y * self.scale.y);
        Vec2 { x: self.pos.x + x * c - y * s, y: self.pos.y + x * s + y * c }
    }

    /// The world transform of a child with local transform `local`.
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::ecs::{GlobalTransform2D, Transform2D};
    ///
    /// let parent = GlobalTransform2D { pos: Vec2::new(10.0, 0.0), angle: 90.0, scale: Vec2::new(2.0, 2.0) };
    /// let child = parent.compose(&Transform2D::at(Vec2::new(1.0, 0.0)));
    /// assert_eq!((child.pos, child.angle, child.scale), (Vec2::new(10.0, 2.0), 90.0, Vec2::new(2.0, 2.0)));
    /// ```
    pub fn compose(&self, local: &Transform2D) -> GlobalTransform2D {
        GlobalTransform2D {
            pos: self.apply(local.pos),
            angle: self.angle + local.angle,
            scale: Vec2 { x: self.scale.x * local.scale.x, y: self.scale.y * local.scale.y },
        }
    }

    /// The local transform that puts a child of this transform at `global` (the inverse of
    /// [`GlobalTransform2D::compose`]). Along an axis where this scale is 0, the position comes out 0 and the
    /// scale is `global`'s.
    pub fn local_of(&self, global: &GlobalTransform2D) -> Transform2D {
        let (s, c) = sc(self.angle);
        let (dx, dy) = (global.pos.x - self.pos.x, global.pos.y - self.pos.y);
        let (x, y) = (dx * c + dy * s, dy * c - dx * s);
        let keep = |g: f32, p: f32| if p == 0.0 { g } else { g / p };
        Transform2D {
            pos: Vec2 { x: div_or_zero(x, self.scale.x), y: div_or_zero(y, self.scale.y) },
            angle: global.angle - self.angle,
            scale: Vec2 { x: keep(global.scale.x, self.scale.x), y: keep(global.scale.y, self.scale.y) },
        }
    }

    pub(crate) fn same_bits(&self, o: &GlobalTransform2D) -> bool {
        let bits = |g: &GlobalTransform2D| [g.pos.x, g.pos.y, g.angle, g.scale.x, g.scale.y].map(f32::to_bits);
        bits(self) == bits(o)
    }
}

/// The world transform `e` would have, computed from the [`Transform2D`]s of it and its ancestors (an entity
/// without one passes its parent's on). The identity for a dead entity or one without any.
pub(crate) fn global_of(world: &World, e: Entity) -> GlobalTransform2D {
    global_opt(world, e).unwrap_or_default()
}

/// Like [`global_of`], `None` when neither `e` nor an ancestor has a [`Transform2D`].
pub(crate) fn global_opt(world: &World, e: Entity) -> Option<GlobalTransform2D> {
    if !world.alive(e) {
        return None;
    }
    let mut chain = vec![e];
    let mut a = e;
    while let Some(p) = world.parent(a) {
        chain.push(p);
        a = p;
    }
    let mut g: Option<GlobalTransform2D> = None;
    for &x in chain.iter().rev() {
        if let Some(t) = world.get::<Transform2D>(x) {
            g = Some(match g {
                Some(p) => p.compose(t),
                None => (*t).into(),
            });
        }
    }
    g
}

/// World transforms of many entities in one pass, each computed once: [`Globals::get`] walks up only to the
/// nearest entity already computed (or the top) and folds down from there in the same order as [`global_opt`],
/// so results are bit-identical to it and a pass over a hierarchy costs time linear in its size, not depth per
/// entity. The cache follows the world only through [`Globals::forget`]: call it right after changing an
/// entity's [`Transform2D`] (or its parent).
#[derive(Default)]
pub(crate) struct Globals {
    // Every cached entity's world transform and its cached children. The cached set holds every ancestor of each
    // entity in it (get caches the whole way down), so forgetting a subtree needs only these child sets.
    cache: BTreeMap<Entity, (Option<GlobalTransform2D>, BTreeSet<Entity>)>,
}

impl Globals {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// [`global_opt`] of `e`, computing (and caching) only what is not cached yet. `None` for a dead entity.
    pub(crate) fn get(&mut self, world: &World, e: Entity) -> Option<GlobalTransform2D> {
        if let Some(v) = self.cache.get(&e) {
            return v.0;
        }
        if !world.alive(e) {
            return None;
        }
        let mut chain = vec![e];
        let mut a = e;
        let mut g: Option<GlobalTransform2D> = None;
        while let Some(p) = world.parent(a) {
            if let Some(v) = self.cache.get(&p) {
                g = v.0;
                break;
            }
            chain.push(p);
            a = p;
        }
        for &x in chain.iter().rev() {
            if let Some(t) = world.get::<Transform2D>(x) {
                g = Some(match g {
                    Some(p) => p.compose(t),
                    None => (*t).into(),
                });
            }
            if let Some(p) = world.parent(x) {
                if let Some(v) = self.cache.get_mut(&p) {
                    v.1.insert(x);
                }
            }
            self.cache.insert(x, (g, BTreeSet::new()));
        }
        g
    }

    /// Drop `e` and its cached descendants (after `e`'s [`Transform2D`] changed). Costs time linear in what was
    /// cached under `e`.
    pub(crate) fn forget(&mut self, world: &World, e: Entity) {
        let Some((_, kids)) = self.cache.remove(&e) else {
            return;
        };
        if let Some(p) = world.parent(e) {
            if let Some(v) = self.cache.get_mut(&p) {
                v.1.remove(&e);
            }
        }
        let mut stack: Vec<Entity> = kids.into_iter().collect();
        while let Some(x) = stack.pop() {
            if let Some((_, k)) = self.cache.remove(&x) {
                stack.extend(k);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.cache.len()
    }
}

/// Set every [`GlobalTransform2D`] from the [`Transform2D`]s, walking the hierarchy from the roots. An entity with
/// a `Transform2D` gets a `GlobalTransform2D` (added if missing, written only when its bits differ, so unchanged
/// ones keep their changed tick); one without passes its parent's world transform on to its children.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{propagate_transforms, GlobalTransform2D, Transform2D, World};
///
/// let mut world = World::new();
/// let ship = world.spawn();
/// world.insert(ship, Transform2D { pos: Vec2::new(100.0, 50.0), angle: 90.0, scale: Vec2::new(1.0, 1.0) });
/// let gun = world.spawn();
/// world.insert(gun, Transform2D::at(Vec2::new(10.0, 0.0)));
/// world.set_parent(gun, Some(ship), 0).unwrap();
/// propagate_transforms(&mut world);
/// assert_eq!(world.get::<GlobalTransform2D>(gun).unwrap().pos, Vec2::new(100.0, 60.0));
/// ```
pub fn propagate_transforms(world: &mut World) {
    let roots = world.roots();
    propagate_from(world, &roots);
}

/// [`propagate_transforms`] for the trees under `roots` only (roots of the world).
pub(crate) fn propagate_from(world: &mut World, roots: &[Entity]) {
    let stack: Vec<(Entity, Option<GlobalTransform2D>)> = roots.iter().rev().map(|&r| (r, None)).collect();
    propagate_stack(world, stack);
}

/// [`propagate_transforms`] for `e` and its descendants only.
pub(crate) fn propagate_subtree(world: &mut World, e: Entity) {
    propagate_subtree_with(world, e, &mut Globals::new());
}

/// [`propagate_subtree`] taking the parent's world transform from `globals` (which stays valid: propagating
/// writes only [`GlobalTransform2D`]s).
pub(crate) fn propagate_subtree_with(world: &mut World, e: Entity, globals: &mut Globals) {
    if world.alive(e) {
        let pg = match world.parent(e) {
            Some(p) => globals.get(world, p),
            None => None,
        };
        propagate_stack(world, vec![(e, pg)]);
    }
}

fn propagate_stack(world: &mut World, mut stack: Vec<(Entity, Option<GlobalTransform2D>)>) {
    while let Some((e, pg)) = stack.pop() {
        let mut g = pg;
        if let Some(t) = world.get::<Transform2D>(e).copied() {
            let ng = match pg {
                Some(p) => p.compose(&t),
                None => t.into(),
            };
            let old = world.get::<GlobalTransform2D>(e).copied();
            if old.is_none_or(|o| !o.same_bits(&ng)) {
                world.insert(e, ng);
            }
            g = Some(ng);
        }
        for c in world.children(e).into_iter().rev() {
            stack.push((c, g));
        }
    }
}
