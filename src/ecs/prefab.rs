//! Prefabs: entity templates kept by a [`World`] and written as `prefab` blocks in world text.
//!
//! A prefab is a template entity with components and children. [`World::instantiate`] makes an instance of it,
//! and an instance remembers where it came from: world text writes it as `entity "Name" from "Prefab"` followed
//! only by what differs from the prefab (changed fields, added or removed components, changed or removed prefab
//! children, extra children). Changing a prefab later ([`World::define_prefab`] or loading text that defines it
//! again) updates every live instance where it still holds the prefab's old value, so overrides survive.

use super::text::quote;
use super::transform::{propagate_subtree, propagate_subtree_with, GlobalTransform2D, Globals, Name};
use super::{Body, ComponentId, Entity, Value, World, WorldTextError};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// (line, column), both 1-based; (0, 0) when not about a place in text.
pub(crate) type Loc = (usize, usize);

pub(crate) fn err_at(loc: Loc, message: impl Into<String>) -> WorldTextError {
    WorldTextError::new(loc.0, loc.1, message)
}

/// A field value: a plain value, or a reference to an entity by number (`#n`) or `none`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Slot {
    Value(Value),
    Ref(Option<usize>),
}

/// A component line: the fields it gives (field index, value, place).
#[derive(Clone, Debug)]
pub(crate) struct Comp {
    pub id: ComponentId,
    pub fields: Vec<(usize, Slot, Loc)>,
}

/// One step of a path to a prefab child: a child name, or a child index (`[2]`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Seg {
    Name(String),
    Index(usize),
}

/// An entity as written: plain (every component it has), or an instance of a prefab (`from`) with edits.
#[derive(Debug, Default)]
pub(crate) struct Spec {
    pub id: Option<usize>,
    pub name: Option<String>,
    pub from: Option<String>,
    pub comps: Vec<Comp>,
    pub removes: Vec<(ComponentId, Loc)>,
    pub ats: Vec<At>,
    pub children: Vec<Spec>,
    pub from_loc: Loc,
    /// The live entity it was made from (when saving).
    pub entity: Option<Entity>,
}

/// Edits to one child of an instance's prefab, found by path.
#[derive(Debug, Default)]
pub(crate) struct At {
    pub path: Vec<Seg>,
    pub id: Option<usize>,
    pub rename: Option<String>,
    pub removed: bool,
    pub comps: Vec<Comp>,
    pub removes: Vec<(ComponentId, Loc)>,
    pub children: Vec<Spec>,
    pub loc: Loc,
    pub entity: Option<Entity>,
    /// While a saved instance is being written: the `at` edit of the parent prefab child (`usize::MAX` for the
    /// instance itself) and this child's path segment. `path` is filled in only for edits that are kept.
    pub up: Option<(usize, Seg)>,
}

/// An entity with every component in full, after prefabs are applied. `Slot::Ref` holds a serial.
#[derive(Debug)]
pub(crate) struct Node {
    pub serial: usize,
    pub name: Option<String>,
    pub comps: Vec<(ComponentId, Vec<Slot>)>,
    pub children: Vec<Node>,
    pub origin: Option<Origin>,
}

/// Which instance a node belongs to: the prefab, the node's serial in the prefab and its root's serial.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    pub prefab: String,
    pub serial: usize,
    pub root: usize,
}

// Specs and nodes can nest as deep as the hierarchy, so copying, comparing and dropping them walk an explicit
// stack instead of recursing.

/// Where a spec sits in its parent: among its children, or among the children of its `at` edit `k`.
#[derive(Clone, Copy)]
enum Place {
    Child,
    At(usize),
}

impl Spec {
    /// A spec with nothing in it.
    pub(crate) fn new() -> Spec {
        Spec {
            id: None,
            name: None,
            from: None,
            comps: Vec::new(),
            removes: Vec::new(),
            ats: Vec::new(),
            children: Vec::new(),
            from_loc: (0, 0),
            entity: None,
        }
    }

    /// This spec without its children (its `at` edits without theirs).
    fn shallow(&self) -> Spec {
        Spec {
            id: self.id,
            name: self.name.clone(),
            from: self.from.clone(),
            comps: self.comps.clone(),
            removes: self.removes.clone(),
            ats: self.ats.iter().map(At::shallow).collect(),
            children: Vec::with_capacity(self.children.len()),
            from_loc: self.from_loc,
            entity: self.entity,
        }
    }

    /// Moves every child spec (its own and its `at` edits') onto `out`.
    fn take_kids(&mut self, out: &mut Vec<Spec>) {
        out.append(&mut self.children);
        for at in &mut self.ats {
            out.append(&mut at.children);
        }
    }
}

impl Clone for Spec {
    fn clone(&self) -> Spec {
        // Copy every spec shallowly with where it goes (siblings in increasing order), then put them together
        // from the last: each spec is complete when it is reached.
        let mut flat: Vec<(Spec, usize, Place)> = Vec::new();
        let mut stack: Vec<(&Spec, usize, Place)> = vec![(self, usize::MAX, Place::Child)];
        while let Some((s, parent, place)) = stack.pop() {
            let i = flat.len();
            flat.push((s.shallow(), parent, place));
            stack.extend(s.children.iter().rev().map(|c| (c, i, Place::Child)));
            for (k, at) in s.ats.iter().enumerate().rev() {
                stack.extend(at.children.iter().rev().map(|c| (c, i, Place::At(k))));
            }
        }
        while let Some((mut s, parent, place)) = flat.pop() {
            s.children.reverse();
            for at in &mut s.ats {
                at.children.reverse();
            }
            if parent == usize::MAX {
                return s;
            }
            match place {
                Place::Child => flat[parent].0.children.push(s),
                Place::At(k) => flat[parent].0.ats[k].children.push(s),
            }
        }
        unreachable!("the first spec is the last one taken")
    }
}

impl Drop for Spec {
    fn drop(&mut self) {
        let mut stack = Vec::new();
        self.take_kids(&mut stack);
        while let Some(mut s) = stack.pop() {
            s.take_kids(&mut stack);
        }
    }
}

impl At {
    /// An `at` edit of `path` with nothing in it.
    pub(crate) fn new(path: Vec<Seg>) -> At {
        At {
            path,
            id: None,
            rename: None,
            removed: false,
            comps: Vec::new(),
            removes: Vec::new(),
            children: Vec::new(),
            loc: (0, 0),
            entity: None,
            up: None,
        }
    }

    fn shallow(&self) -> At {
        At {
            path: self.path.clone(),
            id: self.id,
            rename: self.rename.clone(),
            removed: self.removed,
            comps: self.comps.clone(),
            removes: self.removes.clone(),
            children: Vec::with_capacity(self.children.len()),
            loc: self.loc,
            entity: self.entity,
            up: self.up.clone(),
        }
    }
}

impl Clone for At {
    fn clone(&self) -> At {
        let mut at = self.shallow();
        at.children = self.children.to_vec();
        at
    }
}

impl Drop for At {
    fn drop(&mut self) {
        let mut stack = std::mem::take(&mut self.children);
        while let Some(mut s) = stack.pop() {
            s.take_kids(&mut stack);
        }
    }
}

impl Node {
    fn shallow(&self) -> Node {
        Node {
            serial: self.serial,
            name: self.name.clone(),
            comps: self.comps.clone(),
            children: Vec::with_capacity(self.children.len()),
            origin: self.origin.clone(),
        }
    }
}

impl Clone for Node {
    fn clone(&self) -> Node {
        let mut flat: Vec<(Node, usize)> = Vec::new();
        let mut stack: Vec<(&Node, usize)> = vec![(self, usize::MAX)];
        while let Some((n, parent)) = stack.pop() {
            let i = flat.len();
            flat.push((n.shallow(), parent));
            stack.extend(n.children.iter().rev().map(|c| (c, i)));
        }
        while let Some((mut n, parent)) = flat.pop() {
            n.children.reverse();
            if parent == usize::MAX {
                return n;
            }
            flat[parent].0.children.push(n);
        }
        unreachable!("the first node is the last one taken")
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Node) -> bool {
        let mut stack = vec![(self, other)];
        while let Some((a, b)) = stack.pop() {
            if a.serial != b.serial
                || a.name != b.name
                || a.comps != b.comps
                || a.origin != b.origin
                || a.children.len() != b.children.len()
            {
                return false;
            }
            stack.extend(a.children.iter().zip(&b.children));
        }
        true
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let mut stack = std::mem::take(&mut self.children);
        while let Some(mut n) = stack.pop() {
            stack.append(&mut n.children);
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Prefab {
    pub spec: Spec,
    /// Serials 0.. in preorder, no origins.
    pub expanded: Node,
    pub shape: Shape,
}

impl Prefab {
    fn new(spec: Spec, expanded: Node) -> Prefab {
        let shape = Shape::of(&expanded);
        Prefab { spec, expanded, shape }
    }
}

/// Where each node of a prefab's expansion sits, by serial: its parent's serial and its index among the parent's
/// children (`usize::MAX` for the root). Prefab nodes are found by serial, so deep prefabs need no paths.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shape {
    pub parent: Vec<usize>,
    pub index: Vec<usize>,
}

impl Shape {
    fn of(root: &Node) -> Shape {
        let mut sh = Shape::default();
        let mut stack = vec![(root, usize::MAX, usize::MAX)];
        while let Some((n, p, i)) = stack.pop() {
            if sh.parent.len() <= n.serial {
                sh.parent.resize(n.serial + 1, usize::MAX);
                sh.index.resize(n.serial + 1, usize::MAX);
            }
            sh.parent[n.serial] = p;
            sh.index[n.serial] = i;
            stack.extend(n.children.iter().enumerate().map(|(k, c)| (c, n.serial, k)));
        }
        sh
    }

    fn len(&self) -> usize {
        self.parent.len()
    }
}

/// The nodes of a prefab's expansion by serial.
fn by_serial(root: &Node) -> Vec<&Node> {
    let mut out: Vec<&Node> = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if out.len() <= n.serial {
            out.resize(n.serial + 1, root);
        }
        out[n.serial] = n;
        stack.extend(n.children.iter());
    }
    out
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub prefab: String,
    /// The entity's node in the prefab's expansion (0 for the instance root).
    pub serial: usize,
    pub root: Entity,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Prefabs {
    pub map: BTreeMap<String, Prefab>,
    pub links: BTreeMap<Entity, Link>,
}

type Groups = BTreeMap<Entity, Vec<(usize, Entity)>>;

/// Where a spec written by [`World::live_spec`] goes: child `k`, or child `k` of `at` edit `a`.
#[derive(Clone, Copy)]
enum Hole {
    Child(usize),
    At(usize, usize),
}

pub(crate) fn parse_path(s: &str) -> Option<Vec<Seg>> {
    if s.is_empty() {
        return None;
    }
    s.split('/')
        .map(|p| {
            if let Some(d) = p.strip_prefix('[') {
                let d = d.strip_suffix(']')?;
                if d.is_empty() || !d.chars().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                return d.parse().ok().map(Seg::Index);
            }
            (!p.is_empty()).then(|| Seg::Name(p.to_string()))
        })
        .collect()
}

pub(crate) fn path_text(segs: &[Seg]) -> String {
    let parts: Vec<String> = segs
        .iter()
        .map(|s| match s {
            Seg::Name(n) => n.clone(),
            Seg::Index(i) => format!("[{i}]"),
        })
        .collect();
    parts.join("/")
}

/// How each child of `n` is named in a path: its name when that is unique among its siblings and can be written
/// in a path, else its index.
fn segs_of(n: &Node) -> Vec<Seg> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &n.children {
        if let Some(name) = &c.name {
            *count.entry(name.as_str()).or_default() += 1;
        }
    }
    n.children
        .iter()
        .enumerate()
        .map(|(i, c)| match &c.name {
            Some(name)
                if !name.is_empty()
                    && !name.contains('/')
                    && !name.starts_with('[')
                    && count.get(name.as_str()) == Some(&1) =>
            {
                Seg::Name(name.clone())
            }
            _ => Seg::Index(i),
        })
        .collect()
}

/// Finds children by name: a scan for nodes with few children, an index (built once per node) for the others.
#[derive(Default)]
struct Names<'n> {
    ix: HashMap<usize, BTreeMap<&'n str, (usize, usize)>>,
}

impl<'n> Names<'n> {
    /// The child of `n` that `s` names: Ok(index), or Err(number of children with that name, 0 or several).
    fn find(&mut self, n: &'n Node, s: &Seg) -> Result<usize, usize> {
        let name = match s {
            Seg::Index(i) => return if *i < n.children.len() { Ok(*i) } else { Err(0) },
            Seg::Name(name) => name.as_str(),
        };
        let (first, count) = if n.children.len() <= 16 {
            let mut hit = (usize::MAX, 0);
            for (i, c) in n.children.iter().enumerate() {
                if c.name.as_deref() == Some(name) {
                    if hit.1 == 0 {
                        hit.0 = i;
                    }
                    hit.1 += 1;
                }
            }
            hit
        } else {
            let ix = self.ix.entry(n as *const Node as usize).or_insert_with(|| {
                let mut m: BTreeMap<&'n str, (usize, usize)> = BTreeMap::new();
                for (i, c) in n.children.iter().enumerate() {
                    if let Some(cn) = &c.name {
                        m.entry(cn.as_str()).or_insert((i, 0)).1 += 1;
                    }
                }
                m
            });
            ix.get(name).copied().unwrap_or((usize::MAX, 0))
        };
        if count == 1 {
            Ok(first)
        } else {
            Err(count)
        }
    }
}

fn resolve_path<'n>(node: &'n Node, segs: &[Seg], names: &mut Names<'n>) -> Result<Vec<usize>, String> {
    let mut cur = node;
    let mut out = Vec::with_capacity(segs.len());
    for s in segs {
        let i = match names.find(cur, s) {
            Ok(i) => i,
            Err(k) if k > 1 => {
                let Seg::Name(n) = s else { unreachable!("only names repeat") };
                return Err(format!("{} names {} children here; write [index] for the one meant", quote(n), k));
            }
            Err(_) => return Err(format!("the prefab has no child {}", quote(&path_text(segs)))),
        };
        out.push(i);
        cur = &cur.children[i];
    }
    Ok(out)
}

fn node_at_mut<'n>(mut n: &'n mut Node, path: &[usize]) -> Option<&'n mut Node> {
    for &i in path {
        n = n.children.get_mut(i)?;
    }
    Some(n)
}

/// Renumber serials 0.. in preorder (references to nodes no longer there become none) and drop origins.
fn canonical(mut root: Node) -> Node {
    let mut map = BTreeMap::new();
    {
        let mut stack = vec![&root];
        while let Some(x) = stack.pop() {
            let k = map.len();
            map.insert(x.serial, k);
            stack.extend(x.children.iter().rev());
        }
    }
    let mut stack = vec![&mut root];
    while let Some(x) = stack.pop() {
        x.serial = map[&x.serial];
        x.origin = None;
        for (_, slots) in &mut x.comps {
            for s in slots.iter_mut() {
                if let Slot::Ref(Some(t)) = *s {
                    *s = Slot::Ref(map.get(&t).copied());
                }
            }
        }
        stack.extend(x.children.iter_mut().rev());
    }
    root
}

/// The prefabs `spec` uses directly or through its children, with where.
fn deps(spec: &Spec, out: &mut Vec<(String, Loc)>) {
    let mut stack = vec![spec];
    while let Some(s) = stack.pop() {
        if let Some(f) = &s.from {
            out.push((f.clone(), s.from_loc));
        }
        stack.extend(s.children.iter().rev());
        for at in s.ats.iter().rev() {
            stack.extend(at.children.iter().rev());
        }
    }
}

/// Puts `name` and every prefab it uses into `order`, used ones first (a depth-first walk with its own stack).
fn visit(
    name: &str,
    specs: &BTreeMap<String, Spec>,
    state: &mut BTreeMap<String, u8>,
    order: &mut Vec<String>,
) -> Result<(), WorldTextError> {
    let enter = |n: &str, state: &mut BTreeMap<String, u8>| {
        state.insert(n.to_string(), 1);
        let mut ds = Vec::new();
        deps(&specs[n], &mut ds);
        (n.to_string(), ds, 0usize)
    };
    let mut frames = vec![enter(name, state)];
    while let Some(top) = frames.last_mut() {
        if top.2 == top.1.len() {
            let (n, _, _) = frames.pop().expect("a frame");
            state.insert(n.clone(), 2);
            order.push(n);
            continue;
        }
        let (d, loc) = top.1[top.2].clone();
        top.2 += 1;
        if !specs.contains_key(&d) {
            continue;
        }
        match state.get(&d) {
            Some(1) => return Err(err_at(loc, format!("prefab {} uses itself", quote(&d)))),
            Some(_) => {}
            None => {
                let f = enter(&d, state);
                frames.push(f);
            }
        }
    }
    Ok(())
}

/// Expand every prefab, those used by others first.
pub(crate) fn build_prefabs(
    world: &World,
    specs: &BTreeMap<String, Spec>,
) -> Result<BTreeMap<String, Prefab>, WorldTextError> {
    let mut state = BTreeMap::new();
    let mut order = Vec::new();
    for name in specs.keys() {
        if !state.contains_key(name) {
            visit(name, specs, &mut state, &mut order)?;
        }
    }
    let mut done: BTreeMap<String, Prefab> = BTreeMap::new();
    for name in order {
        let spec = &specs[&name];
        let mut ex = Expander::new(world, &done);
        let mut node = ex.expand(spec)?;
        ex.finish(std::slice::from_mut(&mut node))?;
        let expanded = canonical(node);
        done.insert(name, Prefab::new(spec.clone(), expanded));
    }
    Ok(done)
}

fn uses(spec: &Spec, name: &str, map: &BTreeMap<String, Prefab>) -> bool {
    let mut seen = BTreeSet::new();
    let mut todo = Vec::new();
    deps(spec, &mut todo);
    while let Some((d, _)) = todo.pop() {
        if d == name {
            return true;
        }
        if seen.insert(d.clone()) {
            if let Some(p) = map.get(&d) {
                deps(&p.spec, &mut todo);
            }
        }
    }
    false
}

/// One spec being expanded: its `at` targets one by one (the children of target `target` expanded into `kids`,
/// `next` counting them), then its children (`next` counting again).
struct ExFrame<'s> {
    spec: &'s Spec,
    node: Node,
    targets: Vec<(Vec<usize>, &'s At)>,
    target: usize,
    kids: Vec<Node>,
    next: usize,
    targets_done: bool,
}

/// Turns specs into nodes, applying prefabs.
pub(crate) struct Expander<'a> {
    world: &'a World,
    prefabs: &'a BTreeMap<String, Prefab>,
    next: usize,
    ids: BTreeMap<usize, usize>,
    refs: Vec<(usize, ComponentId, usize, usize, Loc)>,
}

impl<'a> Expander<'a> {
    pub(crate) fn new(world: &'a World, prefabs: &'a BTreeMap<String, Prefab>) -> Expander<'a> {
        Expander { world, prefabs, next: 0, ids: BTreeMap::new(), refs: Vec::new() }
    }

    fn fresh(&mut self) -> usize {
        self.next += 1;
        self.next - 1
    }

    /// A copy of a cached prefab with new serials, every node marked as part of this instance.
    fn graft(&mut self, base: &Node, prefab: &str) -> Node {
        let off = self.next;
        let mut n = base.clone();
        let mut count = 0;
        let mut stack: Vec<&mut Node> = vec![&mut n];
        while let Some(x) = stack.pop() {
            let serial = x.serial;
            x.serial += off;
            count += 1;
            for (_, slots) in &mut x.comps {
                for s in slots.iter_mut() {
                    if let Slot::Ref(Some(t)) = s {
                        *t += off;
                    }
                }
            }
            x.origin = Some(Origin { prefab: prefab.to_string(), serial, root: off });
            stack.extend(x.children.iter_mut());
        }
        self.next = off + count;
        n
    }

    /// The start of expanding `spec`: its node, name, id, own edits and `at` targets.
    fn open<'s>(&mut self, spec: &'s Spec) -> Result<ExFrame<'s>, WorldTextError> {
        let mut node = match &spec.from {
            Some(p) => {
                let prefabs = self.prefabs;
                let Some(pf) = prefabs.get(p) else {
                    return Err(err_at(spec.from_loc, format!("no prefab {}", quote(p))));
                };
                self.graft(&pf.expanded, p)
            }
            None => Node { serial: self.fresh(), name: None, comps: Vec::new(), children: Vec::new(), origin: None },
        };
        node.name = spec.name.clone();
        if let Some(n) = spec.id {
            self.ids.insert(n, node.serial);
        }
        self.edit(&mut node, &spec.comps, &spec.removes)?;
        let mut targets: Vec<(Vec<usize>, &'s At)> = Vec::new();
        {
            let mut names = Names::default();
            let mut seen: BTreeSet<Vec<usize>> = BTreeSet::new();
            for at in &spec.ats {
                let path = resolve_path(&node, &at.path, &mut names).map_err(|m| err_at(at.loc, m))?;
                if !seen.insert(path.clone()) {
                    return Err(err_at(at.loc, format!("at {} is given twice", quote(&path_text(&at.path)))));
                }
                targets.push((path, at));
            }
        }
        Ok(ExFrame { spec, node, targets, target: 0, kids: Vec::new(), next: 0, targets_done: false })
    }

    /// Applies `at` target `t` of `f` (its children already expanded into `f.kids`).
    fn apply_target(&mut self, f: &mut ExFrame<'_>) -> Result<(), WorldTextError> {
        let (path, at) = (&f.targets[f.target].0, f.targets[f.target].1);
        let kids = std::mem::take(&mut f.kids);
        let x = node_at_mut(&mut f.node, path).expect("resolved path");
        if let Some(n) = at.id {
            self.ids.insert(n, x.serial);
        }
        if let Some(r) = &at.rename {
            x.name = Some(r.clone());
        }
        self.edit(x, &at.comps, &at.removes)?;
        x.children.extend(kids);
        Ok(())
    }

    /// Expands `spec` and everything under it: `at` targets (their children first, then their edits), removed
    /// prefab children, then its own children. Walks its own stack, so any depth is fine.
    pub(crate) fn expand(&mut self, spec: &Spec) -> Result<Node, WorldTextError> {
        let mut stack = vec![self.open(spec)?];
        loop {
            let top = stack.last_mut().expect("a frame");
            let next: Option<&Spec> = if !top.targets_done {
                if top.target < top.targets.len() {
                    let at = top.targets[top.target].1;
                    if top.next < at.children.len() {
                        top.next += 1;
                        Some(&at.children[top.next - 1])
                    } else {
                        self.apply_target(top)?;
                        top.target += 1;
                        top.next = 0;
                        None
                    }
                } else {
                    let mut removed: Vec<&Vec<usize>> =
                        top.targets.iter().filter(|t| t.1.removed).map(|t| &t.0).collect();
                    removed.sort();
                    for p in removed.into_iter().rev() {
                        if let Some((&last, parent)) = p.split_last() {
                            if let Some(par) = node_at_mut(&mut top.node, parent) {
                                if last < par.children.len() {
                                    par.children.remove(last);
                                }
                            }
                        }
                    }
                    top.targets_done = true;
                    top.next = 0;
                    None
                }
            } else if top.next < top.spec.children.len() {
                top.next += 1;
                Some(&top.spec.children[top.next - 1])
            } else {
                let done = stack.pop().expect("a frame");
                let node = done.node;
                match stack.last_mut() {
                    None => return Ok(node),
                    Some(p) if !p.targets_done => p.kids.push(node),
                    Some(p) => p.node.children.push(node),
                }
                continue;
            };
            if let Some(c) = next {
                let f = self.open(c)?;
                stack.push(f);
            }
        }
    }

    fn edit(&mut self, node: &mut Node, comps: &[Comp], removes: &[(ComponentId, Loc)]) -> Result<(), WorldTextError> {
        let name_id = self.world.component_id::<Name>();
        for (id, loc) in removes {
            if Some(*id) == name_id {
                if node.name.take().is_none() {
                    return Err(err_at(*loc, "the prefab gives no Name to remove"));
                }
                continue;
            }
            match node.comps.iter().position(|c| c.0 == *id) {
                Some(i) => {
                    node.comps.remove(i);
                }
                None => {
                    let cname = self.world.component_info(*id).map_or("?", |i| i.name());
                    return Err(err_at(*loc, format!("the prefab gives no {cname} to remove")));
                }
            }
        }
        for c in comps {
            if Some(c.id) == name_id {
                let text = c.fields.iter().find_map(|(f, s, _)| match (f, s) {
                    (0, Slot::Value(Value::Text(t))) => Some(t.clone()),
                    _ => None,
                });
                node.name = Some(text.unwrap_or_default());
                continue;
            }
            let i = match node.comps.iter().position(|x| x.0 == c.id) {
                Some(i) => i,
                None => {
                    let at = node.comps.partition_point(|x| x.0 < c.id);
                    node.comps.insert(at, (c.id, self.world.default_slots(c.id)));
                    at
                }
            };
            for (f, slot, loc) in &c.fields {
                let Some(dst) = node.comps[i].1.get_mut(*f) else { continue };
                match slot {
                    Slot::Ref(Some(n)) => {
                        self.refs.push((node.serial, c.id, *f, *n, *loc));
                        *dst = Slot::Ref(None);
                    }
                    Slot::Value(Value::Entity(_)) => *dst = Slot::Ref(None),
                    s => *dst = s.clone(),
                }
            }
        }
        Ok(())
    }

    /// Resolve `#n` references; an undefined one is an error.
    pub(crate) fn finish(&mut self, roots: &mut [Node]) -> Result<(), WorldTextError> {
        let mut fix: BTreeMap<usize, Vec<(ComponentId, usize, usize)>> = BTreeMap::new();
        for &(serial, comp, f, n, loc) in &self.refs {
            let t = *self.ids.get(&n).ok_or_else(|| err_at(loc, format!("#{n} is not defined")))?;
            fix.entry(serial).or_default().push((comp, f, t));
        }
        if fix.is_empty() {
            return Ok(());
        }
        let mut stack: Vec<&mut Node> = roots.iter_mut().collect();
        while let Some(x) = stack.pop() {
            if let Some(v) = fix.get(&x.serial) {
                for (c, f, t) in v {
                    if let Some(slots) = x.comps.iter_mut().find(|k| k.0 == *c) {
                        slots.1[*f] = Slot::Ref(Some(*t));
                    }
                }
            }
            stack.extend(x.children.iter_mut());
        }
        Ok(())
    }
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => x.to_bits() == y.to_bits(),
        (Value::Vec2(x), Value::Vec2(y)) => x.x.to_bits() == y.x.to_bits() && x.y.to_bits() == y.y.to_bits(),
        _ => a == b,
    }
}

fn collect_refs(s: &Spec, out: &mut BTreeSet<Entity>) {
    let comps = |cs: &[Comp], out: &mut BTreeSet<Entity>| {
        for c in cs {
            for (_, v, _) in &c.fields {
                if let Slot::Value(Value::Entity(t)) = v {
                    out.insert(*t);
                }
            }
        }
    };
    let mut stack = vec![s];
    while let Some(s) = stack.pop() {
        comps(&s.comps, out);
        for at in &s.ats {
            comps(&at.comps, out);
            stack.extend(at.children.iter());
        }
        stack.extend(s.children.iter());
    }
}

/// A spec or an `at` edit on a walk's stack.
enum Item<'a> {
    Spec(&'a mut Spec),
    At(&'a mut At),
}

/// Number the referenced entities in the order they are written.
fn number(s: &mut Spec, refd: &BTreeSet<Entity>, ids: &mut BTreeMap<Entity, usize>) {
    let mut stack = vec![Item::Spec(s)];
    while let Some(item) = stack.pop() {
        match item {
            Item::Spec(s) => {
                if let Some(e) = s.entity.filter(|e| refd.contains(e)) {
                    let n = ids.len() + 1;
                    ids.insert(e, n);
                    s.id = Some(n);
                }
                stack.extend(s.children.iter_mut().rev().map(Item::Spec));
                stack.extend(s.ats.iter_mut().rev().map(Item::At));
            }
            Item::At(at) => {
                if let Some(e) = at.entity.filter(|e| refd.contains(e)) {
                    let n = ids.len() + 1;
                    ids.insert(e, n);
                    at.id = Some(n);
                }
                stack.extend(at.children.iter_mut().rev().map(Item::Spec));
            }
        }
    }
}

impl World {
    fn not_saved(&self, id: ComponentId) -> bool {
        Some(id) == self.component_id::<Name>()
            || Some(id) == self.component_id::<GlobalTransform2D>()
            || Some(id) == self.component_id::<Body>()
    }

    /// The components world text writes (not Name, GlobalTransform2D or Body), in id order.
    pub(crate) fn saved_components(&self, e: Entity) -> Vec<ComponentId> {
        self.components_of(e).into_iter().filter(|&id| !self.not_saved(id)).collect()
    }

    /// Default field values of component `id` (entities as none).
    pub(crate) fn default_slots(&self, id: ComponentId) -> Vec<Slot> {
        let n = self.component_info(id).map_or(0, |i| i.fields().len());
        let Ok(col) = self.column(id) else { return Vec::new() };
        (0..n)
            .map(|f| match col.default_value(f) {
                Some(Value::Entity(_)) | None => Slot::Ref(None),
                Some(v) => Slot::Value(v),
            })
            .collect()
    }

    fn full_comp(&self, e: Entity, id: ComponentId) -> Comp {
        let n = self.component_info(id).map_or(0, |i| i.fields().len());
        let fields =
            (0..n).filter_map(|f| self.get_field(e, id, f).ok().map(|v| (f, Slot::Value(v), (0, 0)))).collect();
        Comp { id, fields }
    }

    pub(crate) fn groups_for_text(&self) -> Groups {
        self.groups()
    }

    fn groups(&self) -> Groups {
        let mut g: Groups = BTreeMap::new();
        for (e, l) in &self.prefabs.links {
            if self.alive(*e) && self.alive(l.root) {
                g.entry(l.root).or_default().push((l.serial, *e));
            }
        }
        g
    }

    /// The live entities of instance `r` by serial in a prefab of shape `shape`: each must still sit under its
    /// prefab parent. Members are taken in (serial, entity) order, the first that fits winning.
    fn matched(&self, r: Entity, shape: &Shape, group: &[(usize, Entity)]) -> Vec<Option<Entity>> {
        let mut sorted: Vec<(usize, Entity)> = group.to_vec();
        sorted.sort();
        let mut m: Vec<Option<Entity>> = vec![None; shape.len()];
        for (sl, x) in sorted {
            if sl >= m.len() || m[sl].is_some() {
                continue;
            }
            let ok = match shape.parent[sl] {
                usize::MAX => x == r,
                p => m[p].is_some_and(|pe| self.parent(x) == Some(pe)),
            };
            if ok {
                m[sl] = Some(x);
            }
        }
        m
    }

    /// `e` as written: an instance as its edits against its prefab, anything else in full. Each entity is
    /// written by [`World::live_one`] with empty places for the specs under it, which are filled in afterwards.
    pub(crate) fn live_spec(&self, e: Entity, flat: bool, groups: &Groups) -> Spec {
        let mut done: Vec<(Spec, usize, Hole)> = Vec::new();
        let mut todo: Vec<(Entity, bool, usize, Hole)> = vec![(e, flat, usize::MAX, Hole::Child(0))];
        while let Some((x, flat, parent, hole)) = todo.pop() {
            let i = done.len();
            let (s, under) = self.live_one(x, flat, groups);
            todo.extend(under.into_iter().map(|(h, c, f)| (c, f, i, h)));
            done.push((s, parent, hole));
        }
        // Every spec comes after the one it goes into.
        while let Some((s, parent, hole)) = done.pop() {
            if parent == usize::MAX {
                return s;
            }
            let p = &mut done[parent].0;
            match hole {
                Hole::Child(k) => p.children[k] = s,
                Hole::At(a, k) => p.ats[a].children[k] = s,
            }
        }
        unreachable!("the first spec is the last one taken")
    }

    /// `e` alone, with empty specs where the ones under it go, and those (place, entity, flat).
    fn live_one(&self, e: Entity, flat: bool, groups: &Groups) -> (Spec, Vec<(Hole, Entity, bool)>) {
        if !flat {
            if let Some(link) = self.prefabs.links.get(&e) {
                if link.root == e && link.serial == 0 {
                    if let Some(pf) = self.prefabs.map.get(&link.prefab) {
                        if let Some(s) = self.instance_spec(e, &link.prefab, pf, groups) {
                            return s;
                        }
                    }
                }
            }
        }
        let kids = self.children(e);
        let mut s = Spec::new();
        s.name = self.get::<Name>(e).map(|n| n.name.clone());
        s.comps = self.saved_components(e).into_iter().map(|id| self.full_comp(e, id)).collect();
        s.children = kids.iter().map(|_| Spec::new()).collect();
        s.entity = Some(e);
        (s, kids.into_iter().enumerate().map(|(k, c)| (Hole::Child(k), c, flat)).collect())
    }

    #[allow(clippy::type_complexity)]
    fn instance_spec(
        &self,
        e: Entity,
        prefab: &str,
        pf: &Prefab,
        groups: &Groups,
    ) -> Option<(Spec, Vec<(Hole, Entity, bool)>)> {
        let base = &pf.expanded;
        let m = self.matched(e, &pf.shape, groups.get(&e).map_or(&[][..], |v| v));
        let inside: BTreeSet<Entity> = m.iter().flatten().copied().collect();
        let index_of: BTreeMap<Entity, usize> =
            m.iter().enumerate().filter_map(|(sl, x)| x.map(|x| (x, pf.shape.index[sl]))).collect();
        // Prefab children must come first, in prefab order; otherwise the instance is written in full.
        for &y in m.iter().flatten() {
            let mut last: Option<usize> = None;
            let mut extra = false;
            for c in self.children(y) {
                match index_of.get(&c).copied().filter(|&i| i != usize::MAX) {
                    Some(i) => {
                        if extra || last.is_some_and(|l| l >= i) {
                            return None;
                        }
                        last = Some(i);
                    }
                    None => extra = true,
                }
            }
        }
        let smap: BTreeMap<usize, Entity> = m.iter().enumerate().filter_map(|(sl, x)| x.map(|x| (sl, x))).collect();
        let extras =
            |y: Entity| -> Vec<Entity> { self.children(y).into_iter().filter(|c| !inside.contains(c)).collect() };
        let mut under: Vec<(Hole, Entity, bool)> = Vec::new();
        let (comps, removes, _) = self.diff(e, base, &smap);
        let mut ats = Vec::new();
        // Each prefab child gets an `at` edit holding its parent's edit and its own path segment; paths are made
        // only for the edits that are kept (see `World::convert`).
        let mut stack: Vec<(&Node, usize, Seg)> = Vec::new();
        for (i, sg) in segs_of(base).into_iter().enumerate().rev() {
            stack.push((&base.children[i], usize::MAX, sg));
        }
        while let Some((n, up, sg)) = stack.pop() {
            let mut at = At::new(Vec::new());
            at.up = Some((up, sg));
            match m[n.serial] {
                None => {
                    at.removed = true;
                    ats.push(at);
                }
                Some(x) => {
                    let (comps, removes, rename) = self.diff(x, n, &smap);
                    let k = ats.len();
                    for (i, sg) in segs_of(n).into_iter().enumerate().rev() {
                        stack.push((&n.children[i], k, sg));
                    }
                    let kids = extras(x);
                    under.extend(kids.iter().enumerate().map(|(j, &c)| (Hole::At(k, j), c, false)));
                    at.rename = rename;
                    at.comps = comps;
                    at.removes = removes;
                    at.children = kids.iter().map(|_| Spec::new()).collect();
                    at.entity = Some(x);
                    ats.push(at);
                }
            }
        }
        let kids = extras(e);
        under.extend(kids.iter().enumerate().map(|(k, &c)| (Hole::Child(k), c, false)));
        let mut s = Spec::new();
        s.name = self.get::<Name>(e).map(|n| n.name.clone());
        s.from = Some(prefab.to_string());
        s.comps = comps;
        s.removes = removes;
        s.ats = ats;
        s.children = kids.iter().map(|_| Spec::new()).collect();
        s.entity = Some(e);
        Some((s, under))
    }

    fn same(&self, v: &Value, s: &Slot, smap: &BTreeMap<usize, Entity>) -> bool {
        match (v, s) {
            (Value::Entity(t), Slot::Ref(r)) => {
                let want = r.and_then(|k| smap.get(&k).copied());
                let got = Some(*t).filter(|t| self.alive(*t));
                want == got
            }
            (_, Slot::Value(w)) => same_value(v, w),
            _ => false,
        }
    }

    #[allow(clippy::type_complexity)]
    fn diff(
        &self,
        x: Entity,
        node: &Node,
        smap: &BTreeMap<usize, Entity>,
    ) -> (Vec<Comp>, Vec<(ComponentId, Loc)>, Option<String>) {
        let live = self.saved_components(x);
        let mut comps = Vec::new();
        for id in &live {
            match node.comps.iter().find(|c| c.0 == *id) {
                Some((_, slots)) => {
                    let fields: Vec<(usize, Slot, Loc)> = slots
                        .iter()
                        .enumerate()
                        .filter_map(|(f, s)| {
                            let v = self.get_field(x, *id, f).ok()?;
                            (!self.same(&v, s, smap)).then_some((f, Slot::Value(v), (0, 0)))
                        })
                        .collect();
                    if !fields.is_empty() {
                        comps.push(Comp { id: *id, fields });
                    }
                }
                None => comps.push(self.full_comp(x, *id)),
            }
        }
        let mut removes: Vec<(ComponentId, Loc)> =
            node.comps.iter().filter(|c| !live.contains(&c.0)).map(|c| (c.0, (0, 0))).collect();
        let name = self.get::<Name>(x).map(|n| n.name.clone());
        let mut rename = None;
        if name != node.name {
            match name {
                None => {
                    if let Some(id) = self.component_id::<Name>() {
                        removes.insert(0, (id, (0, 0)));
                    }
                }
                Some(n) => rename = Some(n),
            }
        }
        (comps, removes, rename)
    }

    /// Give referenced entities numbers, turn entity values into references and drop empty `at` edits. In a
    /// prefab (`prefab`), a reference to an entity outside it is an error.
    pub(crate) fn localize(&self, specs: &mut [Spec], prefab: bool) -> Result<(), WorldTextError> {
        let mut refd = BTreeSet::new();
        for s in specs.iter() {
            collect_refs(s, &mut refd);
        }
        refd.retain(|e| self.alive(*e));
        let mut ids = BTreeMap::new();
        for s in specs.iter_mut() {
            number(s, &refd, &mut ids);
        }
        for s in specs.iter_mut() {
            self.convert(s, &ids, prefab)?;
        }
        Ok(())
    }

    fn convert(&self, s: &mut Spec, ids: &BTreeMap<Entity, usize>, prefab: bool) -> Result<(), WorldTextError> {
        let fix = |cs: &mut [Comp]| -> Result<(), WorldTextError> {
            for c in cs {
                for (_, v, _) in &mut c.fields {
                    if let Slot::Value(Value::Entity(t)) = *v {
                        *v = match ids.get(&t) {
                            Some(&n) => Slot::Ref(Some(n)),
                            None if prefab && self.alive(t) => {
                                return Err(err_at((0, 0), "a field refers to an entity outside the prefab"))
                            }
                            None => Slot::Ref(None),
                        };
                    }
                }
            }
            Ok(())
        };
        let mut stack = vec![Item::Spec(s)];
        while let Some(item) = stack.pop() {
            match item {
                Item::Spec(s) => {
                    fix(&mut s.comps)?;
                    fill_paths(&mut s.ats);
                    // Only edits with nothing in them are dropped, so no reference is skipped.
                    s.ats.retain(kept);
                    stack.extend(s.children.iter_mut().rev().map(Item::Spec));
                    stack.extend(s.ats.iter_mut().rev().map(Item::At));
                }
                Item::At(at) => {
                    fix(&mut at.comps)?;
                    stack.extend(at.children.iter_mut().rev().map(Item::Spec));
                }
            }
        }
        Ok(())
    }

    /// Make entities for `nodes` (as children of `parent`, or as new roots) and return the top ones.
    pub(crate) fn spawn_nodes(&mut self, nodes: &[Node], parent: Option<Entity>) -> Vec<Entity> {
        let mut made: BTreeMap<usize, Entity> = BTreeMap::new();
        let mut all: Vec<(&Node, Entity)> = Vec::new();
        let mut roots = Vec::new();
        let mut stack: Vec<(&Node, Option<Entity>, bool)> = nodes.iter().rev().map(|n| (n, parent, true)).collect();
        while let Some((n, p, top)) = stack.pop() {
            let e = self.spawn();
            if let Some(p) = p {
                let _ = self.set_parent(e, Some(p), usize::MAX);
            }
            if top {
                roots.push(e);
            }
            if let Some(name) = &n.name {
                self.insert(e, Name::new(name));
            }
            made.insert(n.serial, e);
            all.push((n, e));
            stack.extend(n.children.iter().rev().map(|c| (c, Some(e), false)));
        }
        for (n, e) in &all {
            for (id, slots) in &n.comps {
                let _ = self.add_id(*e, *id);
                for (f, s) in slots.iter().enumerate() {
                    let v = resolve(s, &made);
                    let _ = self.set_field(*e, *id, f, &v);
                }
            }
            if let Some(o) = &n.origin {
                if let Some(&root) = made.get(&o.root) {
                    self.prefabs.links.insert(*e, Link { prefab: o.prefab.clone(), serial: o.serial, root });
                }
            }
        }
        roots
    }

    /// Define `prefabs` (replacing ones of the same name), then add `roots` as new root entities. Everything is
    /// checked first: on an error nothing changes.
    pub(crate) fn load_specs(
        &mut self,
        prefabs: Vec<(String, Spec, Loc)>,
        roots: Vec<Spec>,
        runner: &crate::Runner,
    ) -> Result<Vec<Entity>, WorldTextError> {
        let mut specs: BTreeMap<String, Spec> =
            self.prefabs.map.iter().map(|(k, p)| (k.clone(), p.spec.clone())).collect();
        let mut given = BTreeSet::new();
        for (name, spec, loc) in prefabs {
            if !given.insert(name.clone()) {
                return Err(err_at(loc, format!("prefab {} is given twice", quote(&name))));
            }
            specs.insert(name, spec);
        }
        let built = if given.is_empty() { self.prefabs.map.clone() } else { build_prefabs(self, &specs)? };
        let mut nodes = Vec::with_capacity(roots.len());
        {
            let mut ex = Expander::new(self, &built);
            for (k, s) in roots.iter().enumerate() {
                if k.is_multiple_of(256) && runner.cancelled() {
                    return Err(WorldTextError::cancelled());
                }
                nodes.push(ex.expand(s)?);
            }
            ex.finish(&mut nodes)?;
        }
        if !given.is_empty() {
            self.commit_prefabs(built);
        }
        self.prune_links();
        let made = self.spawn_nodes(&nodes, None);
        super::transform::propagate_from(self, &made);
        Ok(made)
    }

    fn prune_links(&mut self) {
        let ents = self.entities.lock().unwrap_or_else(|p| p.into_inner());
        self.prefabs.links.retain(|e, l| ents.is_alive(*e) && ents.is_alive(l.root));
    }

    fn commit_prefabs(&mut self, built: BTreeMap<String, Prefab>) {
        let old = std::mem::replace(&mut self.prefabs.map, built);
        let changed: Vec<(String, Prefab, Prefab)> = self
            .prefabs
            .map
            .iter()
            .filter_map(|(n, p)| {
                let o = old.get(n)?;
                (o.expanded != p.expanded).then(|| (n.clone(), o.clone(), p.clone()))
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        // Links and groups are gathered once; entities destroyed by one update are skipped by the later ones.
        self.prune_links();
        let groups = self.groups();
        let mut roots: BTreeMap<String, Vec<Entity>> = BTreeMap::new();
        for (e, l) in &self.prefabs.links {
            if l.serial == 0 && l.root == *e {
                roots.entry(l.prefab.clone()).or_default().push(*e);
            }
        }
        let mut updated = Vec::new();
        for (n, o, p) in changed {
            let Some(rs) = roots.get(&n) else { continue };
            let (on, nn) = (by_serial(&o.expanded), by_serial(&p.expanded));
            for &r in rs {
                if !self.alive(r) || self.prefabs.links.get(&r).is_none_or(|l| l.prefab != n || l.root != r) {
                    continue;
                }
                let group = groups.get(&r).map_or(&[][..], |v| v);
                if self.update_one(&n, r, (&o.shape, &on), (&p.shape, &nn), group) {
                    updated.push(r);
                }
            }
        }
        self.prune_links();
        // World transforms once for the updated instances, each tree from its topmost updated root.
        let mut globals = Globals::new();
        for r in self.topmost(&updated) {
            propagate_subtree_with(self, r, &mut globals);
        }
    }

    /// The live entities of `roots` (in their order) that have none of the others above them.
    fn topmost(&self, roots: &[Entity]) -> Vec<Entity> {
        let set: BTreeSet<Entity> = roots.iter().copied().filter(|&r| self.alive(r)).collect();
        // Whether an entity has a member of `set` above it (itself excluded), for every entity walked.
        let mut above: BTreeMap<Entity, bool> = BTreeMap::new();
        let mut out = Vec::new();
        for &r in roots {
            if !set.contains(&r) {
                continue;
            }
            let mut chain = vec![r];
            let mut known = false;
            while let Some(p) = self.parent(*chain.last().expect("a link")) {
                if let Some(&v) = above.get(&p) {
                    known = v || set.contains(&p);
                    break;
                }
                chain.push(p);
            }
            for &x in chain.iter().rev() {
                above.insert(x, known);
                known = known || set.contains(&x);
            }
            if !above[&r] {
                out.push(r);
            }
        }
        out
    }

    /// Bring instance `r` from prefab version `old` to `new` (shapes and nodes by serial), keeping its own edits.
    /// False when `r` no longer matches the old prefab (nothing done).
    fn update_one(
        &mut self,
        name: &str,
        r: Entity,
        old: (&Shape, &[&Node]),
        new: (&Shape, &[&Node]),
        group: &[(usize, Entity)],
    ) -> bool {
        let (os, on) = old;
        let (ns, nn) = new;
        let group: Vec<(usize, Entity)> = group.iter().copied().filter(|&(_, x)| self.alive(x)).collect();
        let m_old = self.matched(r, os, &group);
        if m_old[0].is_none() {
            return false;
        }
        // Old nodes correspond to new ones by path segment (names where unique), parent by parent; serial order
        // visits parents first.
        let mut corr: Vec<Option<usize>> = vec![None; on.len()];
        corr[0] = Some(0);
        let mut names = Names::default();
        for sl in 0..on.len() {
            let Some(np) = corr[sl] else { continue };
            let (o, nw) = (on[sl], nn[np]);
            for (c, sg) in o.children.iter().zip(segs_of(o)) {
                if let Ok(j) = names.find(nw, &sg) {
                    corr[c.serial] = Some(nw.children[j].serial);
                }
            }
        }
        let mut m_new: Vec<Option<Entity>> = vec![None; nn.len()];
        let mut back: Vec<Option<usize>> = vec![None; nn.len()];
        let mut doomed = Vec::new();
        for (sl, x) in m_old.iter().enumerate() {
            let Some(x) = *x else { continue };
            match corr[sl] {
                Some(np) => {
                    m_new[np] = Some(x);
                    back[np] = Some(sl);
                }
                None => doomed.push(x),
            }
        }
        let mut deleted = vec![false; nn.len()];
        for (sl, c) in corr.iter().enumerate() {
            if let (Some(np), None) = (c, m_old[sl]) {
                deleted[*np] = true;
            }
        }
        let smap_old: BTreeMap<usize, Entity> =
            m_old.iter().enumerate().filter_map(|(sl, x)| x.map(|x| (sl, x))).collect();
        // Make the new prefab children.
        let mut created = vec![false; nn.len()];
        let mut stack: Vec<&Node> = vec![nn[0]];
        while let Some(n) = stack.pop() {
            let sl = n.serial;
            if sl != 0 && m_new[sl].is_none() {
                if deleted[sl] {
                    continue;
                }
                let Some(parent) = m_new[ns.parent[sl]] else { continue };
                let e = self.spawn();
                let _ = self.set_parent(e, Some(parent), usize::MAX);
                if let Some(nm) = &n.name {
                    self.insert(e, Name::new(nm));
                }
                m_new[sl] = Some(e);
                created[sl] = true;
            }
            stack.extend(n.children.iter().rev());
        }
        let smap_new: BTreeMap<usize, Entity> =
            m_new.iter().enumerate().filter_map(|(sl, x)| x.map(|x| (sl, x))).collect();
        let name_id = self.component_id::<Name>();
        for (sl, x) in m_new.iter().enumerate() {
            let Some(x) = *x else { continue };
            let nd = nn[sl];
            self.prefabs.links.insert(x, Link { prefab: name.to_string(), serial: sl, root: r });
            let od = if created[sl] { None } else { back[sl].map(|op| on[op]) };
            let Some(od) = od else {
                for (id, slots) in &nd.comps {
                    let _ = self.add_id(x, *id);
                    for (f, s) in slots.iter().enumerate() {
                        let _ = self.set_field(x, *id, f, &resolve(s, &smap_new));
                    }
                }
                continue;
            };
            let live = self.saved_components(x);
            for (id, nslots) in &nd.comps {
                let oslots = od.comps.iter().find(|c| c.0 == *id).map(|c| &c.1);
                match (live.contains(id), oslots) {
                    (true, Some(oslots)) => {
                        for (f, ns) in nslots.iter().enumerate() {
                            let Ok(v) = self.get_field(x, *id, f) else { continue };
                            if oslots.get(f).is_some_and(|os| self.same(&v, os, &smap_old)) {
                                let _ = self.set_field(x, *id, f, &resolve(ns, &smap_new));
                            }
                        }
                    }
                    (false, None) => {
                        let _ = self.add_id(x, *id);
                        for (f, s) in nslots.iter().enumerate() {
                            let _ = self.set_field(x, *id, f, &resolve(s, &smap_new));
                        }
                    }
                    _ => {}
                }
            }
            for (id, oslots) in &od.comps {
                if nd.comps.iter().any(|c| c.0 == *id) || !live.contains(id) {
                    continue;
                }
                let unchanged = oslots
                    .iter()
                    .enumerate()
                    .all(|(f, os)| self.get_field(x, *id, f).is_ok_and(|v| self.same(&v, os, &smap_old)));
                if unchanged {
                    let _ = self.remove_id(x, *id);
                }
            }
            let live_name = self.get::<Name>(x).map(|n| n.name.clone());
            if sl == 0 || live_name != od.name {
                continue;
            }
            match (&nd.name, name_id) {
                (Some(nm), _) => {
                    self.insert(x, Name::new(nm));
                }
                (None, Some(id)) => {
                    let _ = self.remove_id(x, id);
                }
                (None, None) => {}
            }
        }
        for x in doomed {
            self.prefabs.links.remove(&x);
            self.destroy(x);
        }
        // Members that did not match the old prefab (moved out of place) follow their node to the new prefab, or
        // stop being part of the instance when it has none there.
        let placed: BTreeSet<Entity> = m_new.iter().flatten().copied().collect();
        for &(sl, x) in &group {
            if placed.contains(&x) || !self.alive(x) || self.prefabs.links.get(&x).is_none_or(|l| l.root != r) {
                continue;
            }
            match corr.get(sl).copied().flatten() {
                Some(np) => {
                    if let Some(l) = self.prefabs.links.get_mut(&x) {
                        l.serial = np;
                    }
                }
                None => {
                    self.prefabs.links.remove(&x);
                }
            }
        }
        // Prefab children first, in prefab order.
        for (sl, y) in m_new.iter().enumerate() {
            let Some(y) = *y else { continue };
            if !self.alive(y) || nn[sl].children.is_empty() {
                continue;
            }
            let mut kids: Vec<(usize, Entity)> = self
                .children(y)
                .into_iter()
                .filter_map(|c| {
                    let l = self.prefabs.links.get(&c)?;
                    (l.root == r && l.serial < ns.len() && ns.parent[l.serial] == sl).then(|| (ns.index[l.serial], c))
                })
                .collect();
            kids.sort();
            for (i, (_, c)) in kids.into_iter().enumerate() {
                let _ = self.set_parent(c, Some(y), i);
            }
        }
        true
    }

    fn link_tree(&mut self, root: Entity, name: &str, expanded: &Node) {
        let mut stack: Vec<(Entity, &Node)> = vec![(root, expanded)];
        while let Some((e, n)) = stack.pop() {
            self.prefabs.links.insert(e, Link { prefab: name.to_string(), serial: n.serial, root });
            let kids = self.children(e);
            if kids.len() != n.children.len() {
                continue;
            }
            stack.extend(kids.into_iter().zip(&n.children));
        }
    }

    // ---- public prefab calls ----

    /// Define prefab `name` (replacing any of that name) from the live entity `root` and its descendants, and
    /// make `root` an instance of it. The root's [`Name`] is not part of the prefab (each instance has its own);
    /// references from its fields to entities outside the tree are an error. When `root` is an instance of another
    /// prefab, the new prefab is a variant of that one (it keeps only what differs). Replacing a prefab updates
    /// every live instance wherever it still holds the old prefab value. Errors have line 0.
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::ecs::{Name, Transform2D, World};
    ///
    /// let mut world = World::new();
    /// let ship = world.spawn();
    /// world.insert(ship, Transform2D::at(Vec2::new(5.0, 0.0)));
    /// world.define_prefab("Ship", ship).unwrap();
    /// let copy = world.instantiate("Ship", None).unwrap();
    /// assert_eq!(world.get::<Transform2D>(copy).unwrap().pos, Vec2::new(5.0, 0.0));
    /// assert_eq!(world.prefab_of(copy).as_deref(), Some("Ship"));
    /// ```
    pub fn define_prefab(&mut self, name: &str, root: Entity) -> Result<(), WorldTextError> {
        if name.is_empty() {
            return Err(err_at((0, 0), "a prefab name cannot be empty"));
        }
        if !self.alive(root) {
            return Err(err_at((0, 0), "the entity is not alive"));
        }
        let groups = self.groups();
        let mut spec = self.live_spec(root, false, &groups);
        if uses(&spec, name, &self.prefabs.map) {
            spec = self.live_spec(root, true, &groups);
        }
        spec.name = None;
        self.localize(std::slice::from_mut(&mut spec), true)?;
        let mut specs: BTreeMap<String, Spec> =
            self.prefabs.map.iter().map(|(k, p)| (k.clone(), p.spec.clone())).collect();
        specs.insert(name.to_string(), spec);
        let built = build_prefabs(self, &specs)?;
        let expanded = built[name].expanded.clone();
        let mut tree = BTreeSet::new();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            tree.insert(e);
            stack.extend(self.children(e));
        }
        self.prefabs.links.retain(|e, _| !tree.contains(e));
        self.commit_prefabs(built);
        self.link_tree(root, name, &expanded);
        Ok(())
    }

    /// Make an instance of prefab `name`, named after it, as the last child of `parent` (or the last root), with
    /// its transforms computed; return its root entity. Errors (line 0): no such prefab, or a dead parent.
    pub fn instantiate(&mut self, name: &str, parent: Option<Entity>) -> Result<Entity, WorldTextError> {
        if !self.prefabs.map.contains_key(name) {
            return Err(err_at((0, 0), format!("no prefab {}", quote(name))));
        }
        if parent.is_some_and(|p| !self.alive(p)) {
            return Err(err_at((0, 0), "the parent is not alive"));
        }
        let mut spec = Spec::new();
        spec.name = Some(name.to_string());
        spec.from = Some(name.to_string());
        let node = {
            let mut ex = Expander::new(self, &self.prefabs.map);
            let mut n = ex.expand(&spec)?;
            ex.finish(std::slice::from_mut(&mut n))?;
            n
        };
        let e = self.spawn_nodes(std::slice::from_ref(&node), parent)[0];
        propagate_subtree(self, e);
        Ok(e)
    }

    /// The names of the prefabs, in order.
    pub fn prefab_names(&self) -> Vec<String> {
        self.prefabs.map.keys().cloned().collect()
    }

    /// The prefab `e` is an instance of (when `e` is the root of a live instance).
    pub fn prefab_of(&self, e: Entity) -> Option<String> {
        let l = self.prefabs.links.get(&e)?;
        (l.root == e && l.serial == 0 && self.alive(e) && self.prefabs.map.contains_key(&l.prefab))
            .then(|| l.prefab.clone())
    }

    /// Make the instance rooted at `e` plain entities (they stay as they are); false when `e` is not an
    /// instance root.
    pub fn unlink(&mut self, e: Entity) -> bool {
        if self.prefab_of(e).is_none() {
            return false;
        }
        self.prefabs.links.retain(|_, l| l.root != e);
        true
    }

    /// Remove prefab `name`; its instances become plain entities. Ok(false) when there is no such prefab; an
    /// error (line 0) when another prefab uses it.
    pub fn remove_prefab(&mut self, name: &str) -> Result<bool, WorldTextError> {
        if !self.prefabs.map.contains_key(name) {
            return Ok(false);
        }
        for (other, p) in &self.prefabs.map {
            let mut ds = Vec::new();
            deps(&p.spec, &mut ds);
            if other != name && ds.iter().any(|d| d.0 == name) {
                return Err(err_at((0, 0), format!("prefab {} is used by prefab {}", quote(name), quote(other))));
            }
        }
        self.prefabs.map.remove(name);
        self.prefabs.links.retain(|_, l| l.prefab != name);
        Ok(true)
    }
}

fn resolve(s: &Slot, map: &BTreeMap<usize, Entity>) -> Value {
    match s {
        Slot::Value(v) => v.clone(),
        Slot::Ref(r) => Value::Entity(r.and_then(|k| map.get(&k).copied()).unwrap_or_default()),
    }
}

/// Whether an `at` edit made when saving is written: only ones with nothing in them are dropped.
fn kept(a: &At) -> bool {
    a.removed
        || a.id.is_some()
        || a.rename.is_some()
        || !a.comps.is_empty()
        || !a.removes.is_empty()
        || !a.children.is_empty()
}

/// Give the kept `at` edits made by `World::instance_spec` their paths, from the chain of parent edits. A path
/// costs as much as writing it, so deep prefabs stay linear unless edits are made deep down.
fn fill_paths(ats: &mut [At]) {
    if ats.iter().all(|a| a.up.is_none()) {
        return;
    }
    let mut paths: Vec<(usize, Vec<Seg>)> = Vec::new();
    for k in 0..ats.len() {
        if !kept(&ats[k]) || ats[k].up.is_none() {
            continue;
        }
        let mut segs = Vec::new();
        let mut j = k;
        while let Some((p, sg)) = &ats[j].up {
            segs.push(sg.clone());
            if *p == usize::MAX {
                break;
            }
            j = *p;
        }
        segs.reverse();
        paths.push((k, segs));
    }
    for (k, p) in paths {
        ats[k].path = p;
    }
    for a in ats.iter_mut() {
        a.up = None;
    }
}
