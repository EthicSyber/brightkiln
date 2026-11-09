//! The entity hierarchy: parents, ordered children and the ordered root list.

use super::transform::{global_of, global_opt, Transform2D};
use super::{EcsError, Entity, World};

impl World {
    /// `e`'s parent (None for a root or a dead entity).
    pub fn parent(&self, e: Entity) -> Option<Entity> {
        self.ents().parent(e)
    }

    /// `e`'s children in order (empty when it is dead).
    pub fn children(&self, e: Entity) -> Vec<Entity> {
        self.ents().children(e)
    }

    /// How many children `e` has.
    pub fn child_count(&self, e: Entity) -> usize {
        self.ents().child_count(e)
    }

    /// The entities without a parent, in order: new entities are added at the end.
    pub fn roots(&self) -> Vec<Entity> {
        self.ents().roots()
    }

    /// `e`'s position among its siblings (or among the roots); None when it is dead.
    pub fn sibling_index(&self, e: Entity) -> Option<usize> {
        self.ents().sibling_index(e)
    }

    /// `e`'s descendants, depth first with each before its children (`e` itself not included).
    pub fn descendants(&self, e: Entity) -> Vec<Entity> {
        self.ents().descendants(e)
    }

    /// Move `child` under `parent` (None: to the roots) at position `index` among its new siblings, counted after
    /// taking it from its old place (an index past the end appends; `usize::MAX` always does). Its
    /// [`Transform2D`] stays as it is, so it moves with its new parent. Fails with [`EcsError::DeadEntity`] or,
    /// when `parent` is `child` or one of its descendants, [`EcsError::Cycle`].
    ///
    /// ```
    /// use brightkiln::ecs::{EcsError, World};
    ///
    /// let mut world = World::new();
    /// let (a, b, c) = (world.spawn(), world.spawn(), world.spawn());
    /// world.set_parent(b, Some(a), usize::MAX).unwrap();
    /// world.set_parent(c, Some(a), 0).unwrap();
    /// assert_eq!(world.children(a), [c, b]);
    /// assert_eq!(world.roots(), [a]);
    /// assert_eq!(world.set_parent(a, Some(b), 0), Err(EcsError::Cycle));
    ///
    /// world.destroy(a); // takes its children
    /// assert!(world.is_empty());
    /// ```
    pub fn set_parent(&mut self, child: Entity, parent: Option<Entity>, index: usize) -> Result<(), EcsError> {
        self.ents().set_parent(child, parent, index)
    }

    /// Like [`World::set_parent`], but keeps `child` where it is in the world by rewriting its [`Transform2D`]
    /// (if it has one; see [`super::GlobalTransform2D::local_of`]).
    pub fn set_parent_keep_global(
        &mut self,
        child: Entity,
        parent: Option<Entity>,
        index: usize,
    ) -> Result<(), EcsError> {
        let g = global_of(self, child);
        self.set_parent(child, parent, index)?;
        if self.has::<Transform2D>(child) {
            let pg = match parent {
                Some(p) => global_of(self, p),
                None => Default::default(),
            };
            let local = pg.local_of(&g);
            if let Some(mut t) = self.get_mut::<Transform2D>(child) {
                *t = local;
            }
        }
        Ok(())
    }

    /// Destroy `e` alone: its children take its place among its siblings (in order), keeping where they are in the
    /// world. False when `e` was not alive. Costs time linear in the number of children, at any depth.
    ///
    /// ```
    /// use brightkiln::ecs::World;
    ///
    /// let mut world = World::new();
    /// let (a, b, c) = (world.spawn(), world.spawn(), world.spawn());
    /// world.set_parent(c, Some(b), 0).unwrap();
    /// assert!(world.destroy_keep_children(b));
    /// assert_eq!(world.roots(), [a, c]);
    /// ```
    pub fn destroy_keep_children(&mut self, e: Entity) -> bool {
        if !self.alive(e) {
            return false;
        }
        let kids = self.children(e);
        if !kids.is_empty() {
            // The same fold and local_of as set_parent_keep_global per child, with e's world transform and its
            // parent's computed once, and the children spliced into e's place in one pass (time linear in the
            // number of children, whatever the depth).
            let ge = global_opt(self, e);
            let pg = match self.parent(e) {
                Some(p) => global_of(self, p),
                None => Default::default(),
            };
            for c in kids {
                let Some(t) = self.get::<Transform2D>(c).copied() else { continue };
                let g = match ge {
                    Some(p) => p.compose(&t),
                    None => t.into(),
                };
                let local = pg.local_of(&g);
                if let Some(mut m) = self.get_mut::<Transform2D>(c) {
                    *m = local;
                }
            }
            self.ents().lift_children(e);
        }
        self.destroy(e)
    }

    /// Destroy every entity, root by root.
    pub fn clear(&mut self) {
        for r in self.roots() {
            self.destroy(r);
        }
    }
}
