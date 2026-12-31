//! Style sheets as a list of rules that count: conditions answered, layers and imports in their places.

use super::super::parse::{parse_components, Component, ComponentKind, Declaration, Item, Rule, StyleSheet};
use super::super::selector::{Selector, SelectorOptions, Specificity};
use super::super::token::{Bracket, Token};
use super::media::{condition, Media};
use super::props::{self, words, Id, Val};
use super::shorthand;
use super::vars::has_var;
use super::Origin;
use std::collections::HashMap;

/// How deeply rules may be in rules, and sheets in sheets.
const DEEPEST: usize = 100;
/// How many sheets `@import` can bring, in all.
const MOST_IMPORTS: usize = 1000;

/// Properties that browsers know and that are not computed here, sorted.
const KNOWN: &str = include_str!("known.txt");

/// A keyword that every property takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wide {
    Initial,
    Inherit,
    Unset,
    Revert,
    RevertLayer,
}

impl Wide {
    pub(super) fn of(list: &[&Component]) -> Option<Wide> {
        let [c] = list else { return None };
        Some(match c.ident()?.to_ascii_lowercase().as_str() {
            "initial" => Wide::Initial,
            "inherit" => Wide::Inherit,
            "unset" => Wide::Unset,
            "revert" => Wide::Revert,
            "revert-layer" => Wide::RevertLayer,
            _ => return None,
        })
    }
}

/// What a declaration sets.
#[derive(Clone, Debug)]
pub(super) enum Sets {
    /// Properties, each with its value.
    Values(Vec<(Id, Val)>),
    /// Properties, all to one keyword.
    Wide(Wide, Vec<Id>),
    /// Properties whose values are known when `var()` is.
    Later(Vec<Id>),
    /// A custom property, to a keyword, or to its value.
    Custom(Option<Wide>),
    /// A property that is not computed.
    Other,
}

#[derive(Clone, Debug)]
pub(super) struct Decl {
    pub(super) source: Declaration,
    pub(super) sets: Sets,
}

impl Decl {
    /// `None` if a browser would leave it out.
    pub(super) fn new(source: Declaration) -> Option<Decl> {
        let sets = Decl::sets(&source)?;
        Some(Decl { source, sets })
    }

    fn sets(d: &Declaration) -> Option<Sets> {
        let list = words(&d.value);
        let later = has_var(&d.value)?;
        if let Some(name) = d.name.strip_prefix("--") {
            return (!name.is_empty()).then(|| Sets::Custom(if later { None } else { Wide::of(&list) }));
        }
        let lower = d.name.to_ascii_lowercase();
        let name = props::real_name(&lower);
        let single = props::id(name);
        let ids = || single.map(|i| vec![i]).or_else(|| shorthand::ids(name));
        if single.is_none() && name != "all" && shorthand::sets(name).is_none() {
            return KNOWN.split_ascii_whitespace().any(|k| k == name).then_some(Sets::Other);
        }
        if later {
            return Some(Sets::Later(ids()?));
        }
        if let Some(w) = Wide::of(&list) {
            return Some(Sets::Wide(w, ids()?));
        }
        read(name, &list).map(Sets::Values)
    }
}

/// The values that a property or a shorthand sets, by its lowercase name.
pub(super) fn read(name: &str, list: &[&Component]) -> Option<Vec<(Id, Val)>> {
    match props::id(name) {
        Some(id) => props::value(props::prop(id).takes, list).map(|v| vec![(id, v)]),
        None => shorthand::read(name, list),
    }
}

/// The declarations of a `style` attribute.
pub(super) fn attribute(text: &str) -> Vec<Decl> {
    let items = super::super::parse::parse_declarations(text).unwrap_or_default();
    let own = |i: Item| if let Item::Declaration(d) = i { Decl::new(d) } else { None };
    items.into_iter().filter_map(own).collect()
}

/// Selectors, and the rule around them if there is one.
#[derive(Clone, Debug)]
pub(super) struct Select {
    pub(super) selector: Selector,
    pub(super) parent: Option<usize>,
    /// How much each of its selectors counts for.
    pub(super) counts: Vec<Specificity>,
}

/// Declarations next to each other in a rule.
#[derive(Clone, Debug)]
pub(super) struct Block {
    pub(super) select: usize,
    pub(super) origin: Origin,
    pub(super) layer: usize,
    pub(super) sheet: usize,
    pub(super) decls: Vec<Decl>,
    /// Whether it stands for HTML's old attributes, which count for less than any style sheet of the page's.
    pub(super) hint: bool,
    /// Whether it is only for pages in quirks mode.
    pub(super) quirks: bool,
}

#[derive(Clone, Debug)]
struct Layer {
    /// `None` if it has no name, or is all of an origin.
    name: Option<String>,
    parent: Option<usize>,
    children: Vec<usize>,
    named: HashMap<String, usize>,
    /// Its place in the order: a higher one wins.
    rank: u32,
}

#[derive(Clone, Debug)]
pub(super) struct Rules {
    pub(super) selects: Vec<Select>,
    /// Which of them have a text, and are in the same one: equal ones are matched once.
    known: HashMap<(Option<usize>, String), usize>,
    pub(super) blocks: Vec<Block>,
    layers: Vec<Layer>,
    pub(super) sheets: usize,
    imports: usize,
}

/// Where a list of rules is.
#[derive(Clone, Copy)]
struct Place<'a> {
    origin: Origin,
    layer: usize,
    select: Option<usize>,
    sheet: usize,
    namespaces: &'a [(&'a str, &'a str)],
    depth: usize,
}

/// Gives a sheet for an address.
pub(super) type Files<'f> = &'f mut dyn FnMut(&str) -> Option<StyleSheet>;

/// How a sheet is added.
pub(super) struct Added<'a> {
    pub(super) origin: Origin,
    /// Its own address, which those of its imports are from.
    pub(super) base: &'a str,
}

impl Rules {
    pub(super) fn new() -> Rules {
        let top = Layer { name: None, parent: None, children: Vec::new(), named: HashMap::new(), rank: 0 };
        Rules {
            selects: Vec::new(),
            known: HashMap::new(),
            blocks: Vec::new(),
            layers: vec![top.clone(), top.clone(), top],
            sheets: 0,
            imports: 0,
        }
    }

    pub(super) fn rank(&self, layer: usize) -> u32 {
        self.layers.get(layer).map_or(0, |l| l.rank)
    }

    /// A layer's whole name. One without a name is `<anonymous>`.
    pub(super) fn layer_name(&self, layer: usize) -> Option<String> {
        let mut names = Vec::new();
        let mut at = self.layers.get(layer)?;
        while let Some(parent) = at.parent {
            names.push(at.name.as_deref().unwrap_or("<anonymous>"));
            at = self.layers.get(parent)?;
        }
        names.reverse();
        (!names.is_empty()).then(|| names.join("."))
    }

    pub(super) fn add(&mut self, sheet: StyleSheet, how: &Added, media: &Media, files: Files) {
        self.sheet(sheet, how.origin, how.origin as usize, how.base, media, files, &mut Vec::new());
        self.order();
    }

    #[allow(clippy::too_many_arguments)]
    fn sheet(
        &mut self,
        sheet: StyleSheet,
        origin: Origin,
        layer: usize,
        base: &str,
        media: &Media,
        files: Files,
        around: &mut Vec<String>,
    ) {
        // (`@import` comes before all but `@charset` and `@layer a;`, and `@namespace` after it)
        let mut spaces: Vec<(String, String)> = Vec::new();
        let mut from = sheet.rules.len();
        let mut imports = true;
        for (i, r) in sheet.rules.iter().enumerate() {
            let at = r.at.as_deref().map(str::to_ascii_lowercase);
            match at.as_deref() {
                Some("charset") => {}
                Some("layer") if r.block.is_none() && spaces.is_empty() => {
                    self.name_layers(&r.prelude, layer);
                }
                Some("import") if imports => {
                    if r.block.is_none() && spaces.is_empty() {
                        self.import(r, origin, layer, base, media, files, around);
                    }
                }
                Some("namespace") if r.block.is_none() => {
                    imports = false;
                    if let Some((prefix, uri)) = namespace(&r.prelude) {
                        spaces.retain(|s| s.0 != prefix);
                        spaces.push((prefix, uri));
                    }
                }
                _ => {
                    from = i;
                    break;
                }
            }
        }
        let namespaces: Vec<(&str, &str)> = spaces.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let number = self.sheets;
        self.sheets += 1;
        let place = Place { origin, layer, select: None, sheet: number, namespaces: &namespaces, depth: 0 };
        let items = sheet.rules.into_iter().skip(from).map(Item::Rule).collect();
        self.items(items, place, media);
    }

    #[allow(clippy::too_many_arguments)]
    fn import(
        &mut self,
        r: &Rule,
        origin: Origin,
        layer: usize,
        base: &str,
        media: &Media,
        files: Files,
        around: &mut Vec<String>,
    ) {
        let list = words(&r.prelude);
        let Some((first, mut rest)) = list.split_first() else { return };
        let address = match &first.kind {
            ComponentKind::Token(Token::String(u) | Token::Url(u)) => u.clone(),
            ComponentKind::Function { name, args } if name.eq_ignore_ascii_case("url") => match words(args)[..] {
                [c] => match c.token() {
                    Some(Token::String(u)) => u.clone(),
                    _ => return,
                },
                _ => return,
            },
            _ => return,
        };
        let mut layer = layer;
        let mut into = None;
        if let Some(c) = rest.first() {
            match &c.kind {
                ComponentKind::Token(Token::Ident(n)) if n.eq_ignore_ascii_case("layer") => into = Some(None),
                ComponentKind::Function { name, args } if name.eq_ignore_ascii_case("layer") => {
                    into = layer_names(args).filter(|l| l.len() == 1).and_then(|mut l| l.pop()).map(Some);
                }
                _ => {}
            }
        }
        if let Some(name) = &into {
            rest = &rest[1..];
            layer = self.layer(layer, name.as_deref());
        }
        if let Some(Component { kind: ComponentKind::Function { name, args }, .. }) = rest.first() {
            if name.eq_ignore_ascii_case("supports") {
                if !supports(args) && !declares(args) {
                    return;
                }
                rest = &rest[1..];
            }
        }
        let query: Vec<Component> = rest.iter().map(|c| (*c).clone()).collect();
        if !media.matches_all(&query) || around.len() >= DEEPEST || self.imports >= MOST_IMPORTS {
            return;
        }
        let address = super::address(&address, base);
        // (a sheet that brings itself brings nothing)
        if address == base || around.contains(&address) {
            return;
        }
        self.imports += 1;
        let Some(sheet) = files(&address) else { return };
        around.push(address.clone());
        self.sheet(sheet, origin, layer, &address, media, files, around);
        around.pop();
    }

    /// The layer of a name in another, or a new one that has none.
    fn layer(&mut self, parent: usize, names: Option<&[String]>) -> usize {
        let Some(names) = names else { return self.new_layer(parent, None) };
        let mut at = parent;
        for n in names {
            at = match self.layers.get(at).and_then(|l| l.named.get(n)) {
                Some(i) => *i,
                None => self.new_layer(at, Some(n.clone())),
            };
        }
        at
    }

    fn new_layer(&mut self, parent: usize, name: Option<String>) -> usize {
        let i = self.layers.len();
        if let Some(l) = self.layers.get_mut(parent) {
            l.children.push(i);
            if let Some(n) = &name {
                l.named.insert(n.clone(), i);
            }
        }
        let new = Layer { name, parent: Some(parent), children: Vec::new(), named: HashMap::new(), rank: 0 };
        self.layers.push(new);
        i
    }

    fn name_layers(&mut self, prelude: &[Component], parent: usize) {
        for names in layer_names(prelude).unwrap_or_default() {
            self.layer(parent, Some(&names));
        }
    }

    /// Gives layers their ranks: what is in a layer itself comes after the layers in it.
    fn order(&mut self) {
        let mut next = 0;
        for origin in 0..3 {
            let mut stack = vec![(origin, 0)];
            while let Some((layer, child)) = stack.last_mut() {
                let Some(l) = self.layers.get_mut(*layer) else { break };
                if let Some(c) = l.children.get(*child) {
                    *child += 1;
                    stack.push((*c, 0));
                } else {
                    l.rank = next;
                    next += 1;
                    stack.pop();
                }
            }
        }
    }

    fn items(&mut self, items: Vec<Item>, place: Place, media: &Media) {
        if place.depth > DEEPEST {
            return;
        }
        let mut decls = Vec::new();
        for item in items {
            match item {
                Item::Declaration(d) => decls.extend(Decl::new(d)),
                Item::Rule(r) => {
                    self.block(&mut decls, place);
                    self.rule(r, place, media);
                }
            }
        }
        self.block(&mut decls, place);
    }

    fn block(&mut self, decls: &mut Vec<Decl>, place: Place) {
        let decls = std::mem::take(decls);
        if let (Some(select), false) = (place.select, decls.is_empty()) {
            let (origin, layer, sheet) = (place.origin, place.layer, place.sheet);
            self.blocks.push(Block { select, origin, layer, sheet, decls, hint: false, quirks: false });
        }
    }

    fn rule(&mut self, r: Rule, place: Place, media: &Media) {
        let deeper = Place { depth: place.depth + 1, ..place };
        let Some(at) = r.at else {
            let opts = SelectorOptions { namespaces: place.namespaces, ..SelectorOptions::default() };
            let read = match place.select {
                Some(_) => Selector::nested(&r.prelude, &opts),
                None => Selector::from_components(&r.prelude, &opts),
            };
            let (Ok(selector), Some(block)) = (read, r.block) else { return };
            let key = (place.select, selector.to_string());
            let known = self.known.get(&key).copied();
            let known = known.filter(|i| self.selects.get(*i).is_some_and(|s| s.selector == selector));
            let select = known.or_else(|| {
                let around = place.select.and_then(|p| self.selects.get(p));
                let most = around.and_then(|p| p.counts.iter().max().copied()).unwrap_or_default();
                let counts = selector.specificities_in(most);
                self.selects.push(Select { selector, parent: place.select, counts });
                self.known.insert(key, self.selects.len() - 1);
                Some(self.selects.len() - 1)
            });
            return self.items(block.items, Place { select, ..deeper }, media);
        };
        let inside = match at.to_ascii_lowercase().as_str() {
            "media" => media.matches_all(&r.prelude).then_some(deeper),
            "supports" => supports(&r.prelude).then_some(deeper),
            "layer" => match (&r.block, words(&r.prelude).is_empty()) {
                (None, _) => {
                    // (in a style rule it says nothing)
                    if place.select.is_none() {
                        self.name_layers(&r.prelude, place.layer);
                    }
                    None
                }
                (_, true) => Some(Place { layer: self.new_layer(place.layer, None), ..deeper }),
                _ => match layer_names(&r.prelude).as_deref() {
                    Some([one]) => Some(Place { layer: self.layer(place.layer, Some(one)), ..deeper }),
                    _ => None,
                },
            },
            _ => None,
        };
        if let (Some(place), Some(block)) = (inside, r.block) {
            self.items(block.items, place, media);
        }
    }
}

/// `a.b, c`: each name in its parts.
fn layer_names(list: &[Component]) -> Option<Vec<Vec<String>>> {
    let mut all = Vec::new();
    for part in list.split(|c| c.is(&Token::Comma)) {
        let mut own = part;
        while let [first, rest @ ..] = own {
            if !first.is_whitespace() {
                break;
            }
            own = rest;
        }
        while let [rest @ .., last] = own {
            if !last.is_whitespace() {
                break;
            }
            own = rest;
        }
        let mut names = Vec::new();
        for (i, c) in own.iter().enumerate() {
            match c.token() {
                Some(Token::Ident(n)) if i % 2 == 0 && !props::wide(&n.to_ascii_lowercase()) => names.push(n.clone()),
                Some(Token::Delim('.')) if i % 2 == 1 => {}
                _ => return None,
            }
        }
        if own.len() % 2 == 0 {
            return None;
        }
        all.push(names);
    }
    Some(all)
}

fn namespace(prelude: &[Component]) -> Option<(String, String)> {
    let list = words(prelude);
    let (prefix, uri) = match list.as_slice() {
        [u] => ("", u),
        [p, u] => (p.ident()?, u),
        _ => return None,
    };
    let uri = match &uri.kind {
        ComponentKind::Token(Token::String(u) | Token::Url(u)) => u.clone(),
        ComponentKind::Function { name, args } if name.eq_ignore_ascii_case("url") => match words(args)[..] {
            [Component { kind: ComponentKind::Token(Token::String(u)), .. }] => u.clone(),
            _ => return None,
        },
        _ => return None,
    };
    Some((prefix.to_string(), uri))
}

/// Whether what `@supports` asks for is true.
pub(super) fn supports(list: &[Component]) -> bool {
    condition(&words(list), true, 0, &supports_part).flatten().unwrap_or(false)
}

fn supports_part(c: &Component, depth: usize) -> Option<Option<bool>> {
    match &c.kind {
        ComponentKind::Block { bracket: Bracket::Round, items } => {
            if declares(items) {
                return Some(Some(true));
            }
            let inner = condition(&words(items), true, depth + 1, &supports_part);
            Some(Some(inner.flatten().unwrap_or(false)))
        }
        ComponentKind::Function { name, args } => {
            let one = !args.iter().any(|c| c.is(&Token::Comma));
            let selector = name.eq_ignore_ascii_case("selector") && one;
            Some(Some(selector && Selector::from_components(args, &SelectorOptions::default()).is_ok()))
        }
        _ => None,
    }
}

/// Whether it is a declaration that is understood.
fn declares(list: &[Component]) -> bool {
    let text = super::super::write::components_to_string(list);
    Declaration::parse(&text).is_ok_and(|d| Decl::new(d).is_some())
}

/// Whether a media query's text is true, for a sheet's `media` attribute.
pub(super) fn media_text(text: &str, media: &Media) -> bool {
    parse_components(text).is_ok_and(|q| media.matches_all(&q))
}
