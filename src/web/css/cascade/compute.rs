//! From the declarations that apply to an element to the values its properties come out as.

use super::super::selector::Specificity;
use super::super::write::{quote_ident, quote_string};
use super::color::{Color, Paint};
use super::math::{finite, Math, Type, Unit, Units};
use super::media::Media;
use super::props::{self, id, initial, prop, words, Id, Takes, Val, PROPS};
use super::rules::{Decl, Sets, Wide};
use super::vars::{self, Budget, Var, Vars};
use super::Origin;
use crate::text::Family;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Where a declaration stands among others: a greater one wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Rank {
    /// By origin and importance.
    pub(super) level: u8,
    pub(super) layer: u32,
    pub(super) counts: Specificity,
    /// Its rule's place, and its own in it.
    pub(super) order: (u32, u32),
}

/// What a declaration is in, for `revert` and `revert-layer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Home {
    pub(super) origin: Origin,
    /// The level and the layer of its rank.
    pub(super) place: (u8, u32),
    /// The same for what is not important in that layer.
    pub(super) normal: (u8, u32),
    /// Whether it is in a `style` attribute.
    pub(super) style: bool,
}

/// A declaration that applies to an element.
#[derive(Clone, Copy, Debug)]
pub(super) struct Applied<'a> {
    pub(super) rank: Rank,
    pub(super) home: Home,
    pub(super) what: What<'a>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum What<'a> {
    Decl(&'a Decl),
    /// From an attribute.
    Hint(Id, &'a Val),
}

/// A place in [`PROPS`] by name, for the ones that others depend on.
macro_rules! ids {
    ($($name:ident = $text:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Ids { $(pub(super) $name: Id),* }
        pub(super) fn ids() -> &'static Ids {
            static IDS: OnceLock<Ids> = OnceLock::new();
            IDS.get_or_init(|| Ids { $($name: id($text).unwrap_or(0)),* })
        }
    };
}

ids! {
    direction = "direction",
    mode = "writing-mode",
    scheme = "color-scheme",
    font_size = "font-size",
    line_height = "line-height",
    color = "color",
    display = "display",
    position = "position",
    float = "float",
    text_align = "text-align",
    justify_items = "justify-items",
    min_width = "min-width",
    min_height = "min-height",
    overflow_x = "overflow-x",
    overflow_y = "overflow-y",
    border_width = "border-top-width",
    border_style = "border-top-style",
}

/// An element's computed values.
#[derive(Clone, Debug)]
pub(super) struct Values {
    pub(super) all: Arc<Vec<Val>>,
    pub(super) vars: Arc<Vars>,
    /// Whether the colours are those for the dark.
    pub(super) dark: bool,
    /// Whether they are the root element's, which has nothing to inherit from.
    top: bool,
    /// The display and the writing mode of the box that its children are in: its own, or if it has no box that of the one around.
    inside: (&'static str, &'static str),
    /// Whether it is in a flexible box or a grid.
    item: bool,
    pub(super) units: Units,
}

impl Values {
    /// What the root element has around it: everything as it starts.
    pub(super) fn start(media: &Media) -> Values {
        let mut v = Values {
            all: Arc::new((0..PROPS.len()).map(|i| initial(i as Id).clone()).collect()),
            vars: Arc::new(Vars::new()),
            dark: false,
            top: true,
            inside: ("block", "horizontal-tb"),
            item: false,
            units: media.units(),
        };
        let all = (0..PROPS.len() as Id).map(|i| v.compute(i, &Specified::initial(i), &v, media)).collect();
        v.all = Arc::new(all);
        v
    }

    pub(super) fn get(&self, id: Id) -> &Val {
        self.all.get(usize::from(id)).unwrap_or(&Val::Key("none"))
    }

    /// A value as it is used: a border without a style has no width, and `min-width: auto` says something only in a flexible
    /// box or a grid.
    pub(super) fn used(&self, id: Id) -> &Val {
        let ids = ids();
        let bare = matches!(id.checked_sub(ids.border_width), Some(side @ 0..=3)
            if matches!(self.key(ids.border_style + side), "none" | "hidden"));
        // (browsers say so for old pages' sake)
        let small = (id == ids.min_width || id == ids.min_height) && !self.item && self.get(id) == &Val::Key("auto");
        if bare || small {
            &Val::Is(0.0, Unit::Px)
        } else {
            self.get(id)
        }
    }

    pub(super) fn key(&self, id: Id) -> &'static str {
        match self.get(id) {
            Val::Key(k) => k,
            _ => "",
        }
    }

    pub(super) fn color(&self) -> Color {
        match self.get(ids().color) {
            Val::Color(p) => p.resolve(Color::BLACK),
            _ => Color::BLACK,
        }
    }

    fn holds_items(&self) -> bool {
        matches!(self.inside.0, "flex" | "inline-flex" | "grid" | "inline-grid")
    }

    fn rtl(&self) -> bool {
        self.key(ids().direction) == "rtl"
    }

    /// The values of an element in one that has these.
    pub(super) fn child(&self, applied: &[Applied], root: bool, media: &Media, budget: &Budget) -> Values {
        let ids = ids();
        let vars = own_vars(applied, &self.vars, budget);
        let mut own = Values {
            all: self.all.clone(),
            vars,
            dark: self.dark,
            top: root,
            inside: self.inside,
            item: !root && self.holds_items(),
            units: self.units,
        };
        let mut e = Element {
            applied,
            sets: Vec::new(),
            last: vec![0; PROPS.len()],
            vars: own.vars.clone(),
            read: HashMap::new(),
            budget,
        };
        // The direction of the text first, which says where the logical sides are.
        e.collect(&|i| (i == ids.direction || i == ids.mode).then_some(i));
        let mut now: Vec<Option<Val>> = vec![None; PROPS.len()];
        for i in [ids.direction, ids.mode] {
            now[usize::from(i)] = Some(own.compute(i, &e.value(i), self, media));
        }
        let rtl = now[usize::from(ids.direction)] == Some(Val::Key("rtl"));
        let mode = match now[usize::from(ids.mode)] {
            Some(Val::Key(m)) => m,
            _ => "horizontal-tb",
        };
        own.units.vertical = mode != "horizontal-tb";
        e.collect(&|i| Some(props::physical(i, rtl, mode)));
        let scheme = own.compute(ids.scheme, &e.value(ids.scheme), self, media);
        own.dark = match &scheme {
            Val::Row(names) => {
                let has = |k| names.contains(&Val::Key(k));
                has("dark") && (media.dark() || !has("light"))
            }
            _ => false,
        };
        now[usize::from(ids.scheme)] = Some(scheme);
        // Then the size of the text, which lengths are counted in.
        own.units.em = self.units.em;
        own.units.lh = self.units.lh;
        let size = own.compute(ids.font_size, &e.value(ids.font_size), self, media);
        if let Val::Is(px, _) = size {
            own.units.em = px;
            if root {
                own.units.rem = px;
            }
        }
        now[usize::from(ids.font_size)] = Some(size);
        let line = own.compute(ids.line_height, &e.value(ids.line_height), self, media);
        own.units.lh = match line {
            Val::Is(n, Unit::One) => n * own.units.em,
            Val::Is(px, _) => px,
            // (the font's own height, which is not known here)
            _ => own.units.em * 1.2,
        };
        if root {
            own.units.rlh = own.units.lh;
        }
        now[usize::from(ids.line_height)] = Some(line);
        for i in 0..PROPS.len() as Id {
            let place = &mut now[usize::from(i)];
            if place.is_none() {
                *place = Some(own.compute(i, &e.value(i), self, media));
            }
        }
        let mut all: Vec<Val> = now.into_iter().map(|v| v.unwrap_or(Val::Key("none"))).collect();
        settle(&mut all, self, root);
        own.all = Arc::new(all);
        if own.key(ids.display) != "contents" {
            own.inside = (own.key(ids.display), mode);
        }
        own
    }

    /// A specified value as a computed one. `parent` has the values of the element around.
    fn compute(&self, id: Id, v: &Specified<'_>, parent: &Values, media: &Media) -> Val {
        let v = match v {
            Specified::Inherit if !self.top => return parent.get(id).clone(),
            Specified::Inherit => initial(id),
            Specified::Is(v) => &**v,
        };
        let p = prop(id);
        let u = &self.units;
        let px = |v: f64| Val::Is(finite(v), Unit::Px);
        match (p.takes, v) {
            (Takes::FontSize, v) => {
                let em = parent.units.em;
                let size = match v {
                    Val::Key("larger") => em * 1.2,
                    Val::Key("smaller") => em / 1.2,
                    Val::Key(k) => match *k {
                        "xx-small" => 9.0,
                        "x-small" => 10.0,
                        "small" => 13.0,
                        "large" => 18.0,
                        "x-large" => 24.0,
                        "xx-large" => 32.0,
                        "xxx-large" => 48.0,
                        _ => 16.0,
                    },
                    v => number_of(v, u, em).unwrap_or(em),
                };
                px(finite(size).max(0.0))
            }
            (Takes::Weight, v) => {
                let around = match parent.get(id) {
                    Val::Is(w, _) => *w,
                    _ => 400.0,
                };
                let w = match v {
                    Val::Key("bold") => 700.0,
                    Val::Key("bolder") => match around {
                        w if w < 350.0 => 400.0,
                        w if w < 550.0 => 700.0,
                        w if w < 900.0 => 900.0,
                        w => w,
                    },
                    Val::Key("lighter") => match around {
                        w if w < 100.0 => w,
                        w if w < 550.0 => 100.0,
                        w if w < 750.0 => 400.0,
                        _ => 700.0,
                    },
                    Val::Key(_) => 400.0,
                    v => number_of(v, u, 0.0).unwrap_or(400.0),
                };
                Val::Is(finite(w).clamp(1.0, 1000.0), Unit::One)
            }
            (Takes::Stretch, v) => {
                let w = match v {
                    Val::Key(k) => match *k {
                        "ultra-condensed" => 50.0,
                        "extra-condensed" => 62.5,
                        "condensed" => 75.0,
                        "semi-condensed" => 87.5,
                        "semi-expanded" => 112.5,
                        "expanded" => 125.0,
                        "extra-expanded" => 150.0,
                        "ultra-expanded" => 200.0,
                        _ => 100.0,
                    },
                    v => number_of(v, u, 100.0).unwrap_or(100.0),
                };
                Val::Is(finite(w).max(0.0), Unit::Percent)
            }
            (Takes::LineHeight, Val::Key(_)) => v.clone(),
            (Takes::LineHeight, v) => {
                let units = Units { lh: parent.units.lh, ..*u };
                match v {
                    Val::Is(n, Unit::One) => Val::Is(*n, Unit::One),
                    Val::Math(_, Type::NUMBER) => {
                        Val::Is(finite(number_of(v, &units, 0.0).unwrap_or(0.0)).max(0.0), Unit::One)
                    }
                    v => px(finite(number_of(v, &units, u.em).unwrap_or(0.0)).max(0.0)),
                }
            }
            (Takes::LineWidth, v) => {
                let w = match v {
                    Val::Key("thin") => 1.0,
                    Val::Key("medium") => 3.0,
                    Val::Key(_) => 5.0,
                    v => finite(number_of(v, u, 0.0).unwrap_or(0.0)).max(0.0),
                };
                px(whole_dots(w, media))
            }
            (Takes::Length(..), v) if p.name == "outline-offset" => {
                px(whole_dots(finite(number_of(v, u, 0.0).unwrap_or(0.0)), media))
            }
            (Takes::Opacity, v) => {
                let n = finite(number_of(v, u, 1.0).unwrap_or(1.0));
                Val::Is(n.clamp(0.0, 1.0), Unit::One)
            }
            (Takes::Number(whole, least, _), Val::Is(..) | Val::Math(..)) => {
                let n = number_of(v, u, 0.0).unwrap_or(0.0);
                let most = f64::from(i32::MAX);
                let real = f64::from(f32::MAX);
                Val::Is(
                    if whole { (n + 0.5).floor().clamp(-most - 1.0, most) } else { n.clamp(-real, real) }.max(least),
                    Unit::One,
                )
            }
            (Takes::Color, Val::Color(Paint::Current)) if id == ids().color => parent.get(id).clone(),
            (Takes::Color, Val::Color(p)) if id == ids().color => {
                // (`currentcolor` in it is the colour around)
                match p.compute(self.dark) {
                    p @ Paint::Mix(_) => Val::Color(Paint::Is(p.resolve(parent.color()))),
                    p => Val::Color(p),
                }
            }
            (Takes::FontStyle, Val::Is(..) | Val::Math(..)) => {
                Val::Is(finite(number_of(v, u, 0.0).unwrap_or(0.0)).clamp(-90.0, 90.0), Unit::Deg)
            }
            (Takes::Length(..), Val::Key("normal")) if !p.name.ends_with("gap") => px(0.0),
            (Takes::Length(_, positive, _), v) => self.plain(v, positive),
            (Takes::Radius | Takes::Spacing | Takes::Sizes, v) => self.plain(v, true),
            (Takes::TabSize, v) => self.plain(v, true),
            (_, v) => self.plain(v, false),
        }
    }

    /// A value with its lengths and colours worked out.
    fn plain(&self, v: &Val, positive: bool) -> Val {
        let least = |v: f64| if positive { finite(v).max(0.0) } else { finite(v) };
        let all = |l: &[Val]| l.iter().map(|v| self.plain(v, positive)).collect::<Vec<_>>().into();
        match v {
            Val::Is(n, Unit::Percent) => Val::Is(finite(*n), Unit::Percent),
            Val::Is(n, Unit::One | Unit::Deg) => {
                Val::Is(finite(*n), if let Val::Is(_, u) = v { *u } else { Unit::One })
            }
            Val::Is(n, u) => Val::Is(finite(self.units.of(*n, *u)), Unit::Px),
            Val::Math(m, t) => match m.compute(&self.units, *t) {
                Math::Is(n, u) => Val::Is(least(n), u),
                m => Val::Math(Arc::new(m), *t),
            },
            Val::Color(p) => Val::Color(p.compute(self.dark)),
            Val::Row(l) => Val::Row(all(l)),
            Val::List(l) => Val::List(all(l)),
            v => v.clone(),
        }
    }
}

/// A line's thickness as a whole number of dots, and at least one if it is there.
fn whole_dots(px: f64, media: &Media) -> f64 {
    let scale = if media.scale > 0.0 && media.scale.is_finite() { media.scale } else { 1.0 };
    let dots = px.abs() * scale;
    let whole = if dots > 0.0 && dots < 1.0 { 1.0 } else { (dots + 1e-6).floor() };
    (whole / scale).copysign(px)
}

/// A number, a length or a percentage as one number, where a hundred percent is `whole`.
pub(super) fn number_of(v: &Val, u: &Units, whole: f64) -> Option<f64> {
    match v {
        Val::Is(n, Unit::Percent) => Some(n * whole / 100.0),
        Val::Is(n, unit) => Some(u.of(*n, *unit)),
        Val::Math(m, _) => Some(m.value(u, whole)),
        _ => None,
    }
}

/// What properties have on each other when all are known.
fn settle(all: &mut [Val], parent: &Values, root: bool) {
    let ids = ids();
    let at = |all: &[Val], i: Id| match all.get(usize::from(i)) {
        Some(Val::Key(k)) => *k,
        _ => "",
    };
    let put = |all: &mut [Val], i: Id, k: &'static str| all[usize::from(i)] = Val::Key(k);
    let display = at(all, ids.display);
    let out = matches!(at(all, ids.position), "absolute" | "fixed");
    if out {
        put(all, ids.float, "none");
    }
    let item = parent.holds_items() && !root;
    if display != "none" && (out || at(all, ids.float) != "none" || item || root) {
        let block = match display {
            "contents" if !root => "contents",
            "inline-table" => "table",
            "inline-flex" => "flex",
            "inline-grid" => "grid",
            "ruby" => "block ruby",
            "math" => "block math",
            "inline list-item" => "list-item",
            "inline flow-root list-item" => "flow-root list-item",
            "inline" | "inline-block" | "contents" => "block",
            d if d.starts_with("table-") || d.starts_with("ruby-") => "block",
            d => d,
        };
        put(all, ids.display, block);
    } else if display == "inline" && at(all, ids.mode) != parent.inside.1 {
        put(all, ids.display, "inline-block");
    }
    let (x, y) = (at(all, ids.overflow_x), at(all, ids.overflow_y));
    let still = |k: &str| matches!(k, "visible" | "clip");
    if x == "visible" && !still(y) {
        put(all, ids.overflow_x, "auto");
    }
    if y == "visible" && !still(x) {
        put(all, ids.overflow_y, "auto");
    }
    if at(all, ids.text_align) == "match-parent" {
        let k = match (parent.key(ids.text_align), parent.rtl()) {
            ("start", false) | ("end", true) => "left",
            ("start", true) | ("end", false) => "right",
            (k, _) => k,
        };
        put(all, ids.text_align, k);
    }
    if at(all, ids.text_align) == props::TH_CENTER {
        let around = parent.key(ids.text_align);
        put(all, ids.text_align, if around == "start" { "center" } else { around });
    }
    if at(all, ids.justify_items) == "legacy" {
        let around = parent.get(ids.justify_items).clone();
        let kept = matches!(&around, Val::Row(l) if l.first() == Some(&Val::Key("legacy")));
        all[usize::from(ids.justify_items)] = if kept { around } else { Val::Key("normal") };
    }
}

/// A value as it is before it is computed.
enum Specified<'a> {
    Inherit,
    Is(std::borrow::Cow<'a, Val>),
}

impl Specified<'_> {
    fn initial(id: Id) -> Specified<'static> {
        Specified::Is(std::borrow::Cow::Borrowed(initial(id)))
    }
}

/// What one declaration sets one property to.
#[derive(Clone, Copy)]
enum Set<'a> {
    Val(&'a Val),
    Wide(Wide),
    /// When `var()` is known, with the name of the property as it was declared.
    Later(Id),
}

/// One element, while its values are worked out.
struct Element<'a> {
    /// The weakest first.
    applied: &'a [Applied<'a>],
    /// Each with the property, the number in `applied`, and the one before that sets the same (from 1; 0 for none).
    sets: Vec<(Set<'a>, usize, u32)>,
    /// The last of each property's, from 1.
    last: Vec<u32>,
    vars: Arc<Vars>,
    /// What declarations with `var()` in them came to.
    #[allow(clippy::type_complexity)]
    read: HashMap<usize, Option<Result<Vec<(Id, Val)>, Wide>>>,
    budget: &'a Budget,
}

impl<'a> Element<'a> {
    /// Finds what is set. `place` says which property it is, or that it is not wanted now.
    fn collect(&mut self, place: &dyn Fn(Id) -> Option<Id>) {
        self.sets.clear();
        self.last.fill(0);
        for (n, a) in self.applied.iter().enumerate() {
            let mut add = |id: Id, set: Set<'a>| {
                let Some(last) = place(id).and_then(|i| self.last.get_mut(usize::from(i))) else { return };
                self.sets.push((set, n, *last));
                *last = self.sets.len() as u32;
            };
            match a.what {
                What::Hint(id, v) => add(id, Set::Val(v)),
                What::Decl(d) => match &d.sets {
                    Sets::Values(l) => l.iter().for_each(|(id, v)| add(*id, Set::Val(v))),
                    Sets::Wide(w, l) => l.iter().for_each(|id| add(*id, Set::Wide(*w))),
                    Sets::Later(l) => l.iter().for_each(|id| add(*id, Set::Later(*id))),
                    Sets::Custom(_) | Sets::Other => {}
                },
            }
        }
    }

    /// A property's cascaded value, or what it is without one.
    fn value(&mut self, id: Id) -> Specified<'a> {
        let unset = || if prop(id).inherited { Specified::Inherit } else { Specified::initial(id) };
        let mut at = self.last.get(usize::from(id)).copied().unwrap_or(0);
        let mut left = Left::default();
        while let Some(&(set, n, before)) = (at as usize).checked_sub(1).and_then(|i| self.sets.get(i)) {
            at = before;
            let Some(a) = self.applied.get(n) else { break };
            if !left.has(a.home) {
                continue;
            }
            let wide = match set {
                Set::Val(v) => return Specified::Is(std::borrow::Cow::Borrowed(v)),
                Set::Wide(w) => w,
                Set::Later(own) => match self.later(n, a) {
                    None => return unset(),
                    Some(Err(w)) => *w,
                    Some(Ok(l)) => match l.iter().rfind(|v| v.0 == own) {
                        Some((_, v)) => return Specified::Is(std::borrow::Cow::Owned(v.clone())),
                        None => return unset(),
                    },
                },
            };
            match wide {
                Wide::Initial => return Specified::initial(id),
                Wide::Inherit => return Specified::Inherit,
                Wide::Unset => return unset(),
                Wide::Revert => left.no_origin(a.home),
                Wide::RevertLayer => left.no_layer(a.home),
            }
        }
        unset()
    }

    fn later(&mut self, n: usize, a: &Applied) -> &Option<Result<Vec<(Id, Val)>, Wide>> {
        let (vars, budget) = (&self.vars, self.budget);
        self.read.entry(n).or_insert_with(|| {
            let What::Decl(d) = a.what else { return None };
            let list = vars::substitute(&d.source.value, vars, &budget.read)?;
            let list = words(&list);
            if let Some(w) = Wide::of(&list) {
                return Some(Err(w));
            }
            let lower = d.source.name.to_ascii_lowercase();
            super::rules::read(props::real_name(&lower), &list).map(Ok)
        })
    }
}

/// What `revert` and `revert-layer` have left.
#[derive(Default)]
struct Left {
    /// Only origins before this one, if there is one.
    before: Option<Origin>,
    /// Only what is weaker than this.
    below: Option<(u8, u32)>,
    no_style: bool,
}

impl Left {
    fn has(&self, home: Home) -> bool {
        self.before.is_none_or(|o| home.origin < o)
            && self.below.is_none_or(|b| home.place < b)
            && !(self.no_style && home.style)
    }

    fn no_origin(&mut self, home: Home) {
        self.before = Some(home.origin);
    }

    /// Goes back to what is under the layer, and so over all that is between what is important in it and what is not. An
    /// important declaration of a `style` attribute takes only the attribute away.
    fn no_layer(&mut self, home: Home) {
        if home.style {
            self.no_style = true;
        } else {
            self.below = Some(home.normal);
        }
    }
}

/// The custom properties of an element, whose declarations are given from the weakest.
fn own_vars(applied: &[Applied], parent: &Arc<Vars>, budget: &Budget) -> Arc<Vars> {
    let mut order: Vec<&str> = Vec::new();
    #[allow(clippy::type_complexity)]
    let mut decls: HashMap<&str, Vec<(&Decl, Home, Option<Wide>)>> = HashMap::new();
    for a in applied {
        let What::Decl(d) = a.what else { continue };
        if let Sets::Custom(w) = &d.sets {
            let l = decls.entry(d.source.name.as_str()).or_default();
            if l.is_empty() {
                order.push(&d.source.name);
            }
            l.push((d, a.home, *w));
        }
    }
    if order.is_empty() {
        return parent.clone();
    }
    // What each is when keywords are followed.
    enum Is<'a> {
        Parent,
        Nothing,
        Value(&'a Decl, Home),
    }
    let follow = |name: &str, mut wide: Option<(Wide, Home)>, left: &mut Left| {
        let list = decls.get(name).map_or(&[][..], |l| l);
        loop {
            match wide {
                Some((Wide::Initial, _)) => return Is::Nothing,
                Some((Wide::Inherit | Wide::Unset, _)) => return Is::Parent,
                Some((Wide::Revert, h)) => left.no_origin(h),
                Some((Wide::RevertLayer, h)) => left.no_layer(h),
                None => {}
            }
            match list.iter().rev().find(|d| left.has(d.1)) {
                None => return Is::Parent,
                Some((_, h, Some(w))) => wide = Some((*w, *h)),
                Some((d, h, None)) => return Is::Value(d, *h),
            }
        }
    };
    let numbers: HashMap<&str, usize> = order.iter().copied().zip(0..).collect();
    let mut lefts: Vec<Left> = order.iter().map(|_| Left::default()).collect();
    let is: Vec<Is> = order.iter().zip(&mut lefts).map(|(n, left)| follow(n, None, left)).collect();
    // (a value of the one around is not known for one that is declared here)
    let mut done: Vars = (**parent).clone();
    // Each waits for those it needs. One that is needed while it waits itself is in a circle with all that wait after it.
    let mut finished = vec![false; is.len()];
    let mut place = vec![usize::MAX; is.len()];
    struct Wait {
        i: usize,
        /// The first in the stack that it leads back to.
        low: usize,
        next: Vec<usize>,
        /// Those that it leads back to by itself.
        back: Vec<usize>,
    }
    let new = |i| Wait { i, low: usize::MAX, next: Vec::new(), back: Vec::new() };
    for start in 0..is.len() {
        let mut stack = if finished[start] { Vec::new() } else { vec![new(start)] };
        while let Some(w) = stack.last_mut() {
            let i = w.i;
            if place[i] == usize::MAX {
                place[i] = stack.len() - 1;
                continue;
            }
            if let Some(j) = w.next.pop() {
                if finished[j] {
                } else if place[j] != usize::MAX {
                    w.low = w.low.min(place[j]);
                    w.back.push(j);
                } else {
                    stack.push(new(j));
                }
                continue;
            }
            if let Is::Value(d, _) = &is[i] {
                let known = |name: &str| match numbers.get(name) {
                    Some(j) if !finished[*j] && !w.back.contains(j) => vars::Known::Wait(*j),
                    Some(j) if !finished[*j] => vars::Known::Value,
                    // (what is in a circle has no value, so what it falls back on does not matter)
                    _ if done.contains_key(name) || w.low <= place[i] => vars::Known::Value,
                    _ => vars::Known::Nothing,
                };
                w.next = vars::waits(&d.source.value, &known);
                if !w.next.is_empty() {
                    continue;
                }
            }
            let low = w.low;
            stack.pop();
            if let Some(w) = stack.last_mut().filter(|_| low < place[i]) {
                w.low = w.low.min(low);
            }
            finished[i] = true;
            let circle = low <= place[i];
            let (name, mut value) = (order[i], &is[i]);
            let mut next;
            loop {
                match value {
                    Is::Parent => match parent.get(name) {
                        Some(v) => _ = done.insert(name.into(), v.clone()),
                        None => _ = done.remove(name),
                    },
                    Is::Nothing => _ = done.remove(name),
                    Is::Value(..) if circle => _ = done.remove(name),
                    Is::Value(d, home) => {
                        let text = d.source.text.as_deref();
                        let list = &d.source.value;
                        if vars::has_var(list) != Some(true) {
                            done.insert(name.into(), Var::new(list.clone(), text));
                        } else if let Some(l) = vars::substitute(list, &done, &budget.kept) {
                            if let Some(w) = Wide::of(&words(&l)) {
                                next = follow(name, Some((w, *home)), &mut lefts[i]);
                                value = &next;
                                continue;
                            }
                            done.insert(name.into(), Var::new(l, None));
                        } else {
                            done.remove(name);
                        }
                    }
                }
                break;
            }
        }
    }
    Arc::new(done)
}

/// Writes a computed value as browsers do. `current` is what `currentcolor` is.
pub(super) fn write(takes: Takes, v: &Val, current: Color, out: &mut String) {
    let join = |l: &[Val], sep: &str, out: &mut String| {
        for (i, v) in l.iter().enumerate() {
            out.push_str(if i > 0 { sep } else { "" });
            write(takes, v, current, out);
        }
    };
    match v {
        Val::Is(0.0, Unit::Deg) if takes == Takes::FontStyle => out.push_str("normal"),
        Val::Is(_, Unit::Deg) if takes == Takes::FontStyle => {
            out.push_str("oblique ");
            write(Takes::Opacity, v, current, out);
        }
        Val::Key(k) => out.push_str(k),
        Val::Is(n, u) => Math::Is(*n, *u).write(out),
        Val::Math(m, _) => m.write(out),
        Val::Color(p) => p.resolve(current).write(out),
        Val::Name(n) => out.push_str(&quote_ident(n)),
        Val::Text(t) => out.push_str(&quote_string(t)),
        Val::Url(u) => {
            out.push_str("url(");
            out.push_str(&quote_string(u));
            out.push(')');
        }
        Val::Raw(t) => out.push_str(t),
        Val::Families(l) => {
            for (i, f) in l.iter().enumerate() {
                out.push_str(if i > 0 { ", " } else { "" });
                match f {
                    Family::Generic(g) => out.push_str(g.keyword()),
                    Family::Named(n) => {
                        let plain = quote_ident(n) == *n
                            && crate::text::Generic::from_keyword(&n.to_ascii_lowercase()).is_none()
                            && !props::wide(&n.to_ascii_lowercase());
                        out.push_str(&if plain { n.clone() } else { quote_string(n) });
                    }
                }
            }
        }
        Val::Row(l) => match (takes, &**l) {
            (Takes::Radius, [a, b]) if a == b => write(takes, a, current, out),
            (Takes::Spacing, [a, b]) if a == b => write(takes, a, current, out),
            (_, l) => join(l, " ", out),
        },
        Val::List(l) => join(l, ", ", out),
    }
}
