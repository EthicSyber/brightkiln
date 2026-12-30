//! Following the links.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

use super::make::decoded;
use super::{address, Site};
use crate::web::url::Url;

/// What [`Site::check`] found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// What is wrong, in the order of the pages. [`Site::build`] writes nothing if there is any.
    pub problems: Vec<Problem>,
    /// The links to other sites, which are not looked at.
    pub outside: Vec<OutsideLink>,
    /// How many links were followed, those to other sites among them.
    pub links: usize,
}

/// A link to another site.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OutsideLink {
    /// The page that it is on, or the style sheet: its address with a `/` in front.
    pub place: String,
    /// The link.
    pub link: String,
}

/// Something wrong with a site. As a text, it is `/glazes/: ../clay/#red (there is no such place on that page)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The page or file that it is in: its address with a `/` in front.
    pub place: String,
    /// The link, or what else is wrong.
    pub what: String,
    /// Why it is wrong.
    pub kind: ProblemKind,
}

/// Why something is a [`Problem`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProblemKind {
    /// A link to a page or file that is not there.
    NotThere,
    /// A link to a page without the `/` at its end: some servers find it, but links on it would lead elsewhere.
    NoSlash,
    /// A link to a page that is there, with a `#` place that is not on it.
    NoPlace,
    /// A link that leads out of the site, to something else on its server ([`Site::allow`] allows it).
    LeavesSite,
    /// A link that cannot be read as an address, or is to a file on this computer.
    BadAddress,
    /// A link from a page's source to a file that nothing of the site comes from.
    NoSource,
    /// Two elements of a page have the same `id`.
    TwoPlaces,
    /// Two things would be the same file, on some systems at least: capitals count on Linux only.
    SameFile,
    /// The page that this one is put under is not in the menu.
    NotInMenu,
    /// Browsers would read the page as another tree, as with a `<div>` in a `<p>`.
    OtherTree,
}

impl fmt::Display for ProblemKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ProblemKind::NotThere => "there is no such page or file",
            ProblemKind::NoSlash => "that page's address ends with '/'",
            ProblemKind::NoPlace => "there is no such place on that page",
            ProblemKind::LeavesSite => "it leads out of the site",
            ProblemKind::BadAddress => "that is no address on the web",
            ProblemKind::NoSource => "nothing in the site is made from that file",
            ProblemKind::TwoPlaces => "two elements have this id",
            ProblemKind::SameFile => "that would be the same file, or a folder with its name",
            ProblemKind::NotInMenu => "the page to be under is not in the menu",
            ProblemKind::OtherTree => "HTML does not allow this place",
        })
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} ({})", self.place, self.what, self.kind)
    }
}

impl Problem {
    pub(super) fn new(address: &str, what: &str, kind: ProblemKind) -> Problem {
        Problem { place: format!("/{address}"), what: what.to_string(), kind }
    }
}

pub(super) struct Checker<'a> {
    site: &'a Site,
    /// Where the site starts on its server, without `%20` and the like.
    root: String,
    pages: HashMap<&'a str, &'a HashSet<String>>,
    files: HashSet<&'a str>,
    outside: BTreeSet<OutsideLink>,
    /// The page of the last link, as a URL.
    from: Option<(String, Url)>,
    pub report: Report,
}

impl<'a> Checker<'a> {
    pub(super) fn new(site: &'a Site, ids: &'a [HashSet<String>]) -> Checker<'a> {
        let made = [&site.search, &site.sitemap].into_iter().flatten().map(String::as_str);
        Checker {
            site,
            root: decoded(site.base.path()),
            pages: site.pages.iter().zip(ids).map(|(p, ids)| (p.address.as_str(), ids)).collect(),
            files: site.files.iter().map(|f| f.address.as_str()).chain(made).collect(),
            outside: BTreeSet::new(),
            from: None,
            report: Report::default(),
        }
    }

    /// Finds things that would be the same file.
    pub(super) fn clashes(&mut self) {
        let site = self.site;
        let made = [&site.search, &site.sitemap].into_iter().flatten().cloned();
        let all = site.pages.iter().map(|p| address::file(&p.address));
        let all: Vec<String> = all.chain(site.files.iter().map(|f| f.address.clone())).chain(made).collect();
        let mut files: HashMap<String, &str> = HashMap::new();
        let mut found = Vec::new();
        for a in &all {
            if let Some(other) = files.insert(a.to_lowercase(), a) {
                found.push(Problem::new(a, &format!("/{other}"), ProblemKind::SameFile));
            }
        }
        for a in &all {
            for (i, _) in a.match_indices('/') {
                if let Some(other) = files.get(&a[..i].to_lowercase()) {
                    found.push(Problem::new(a, &format!("/{other}"), ProblemKind::SameFile));
                }
            }
        }
        self.report.problems.append(&mut found);
    }

    /// Follows a link from a page or a style sheet.
    pub(super) fn follow(&mut self, from: &str, link: &str) {
        self.report.links += 1;
        if let Some(kind) = self.wrong(from, link) {
            self.report.problems.push(Problem::new(from, link, kind));
        }
    }

    fn wrong(&mut self, from: &str, link: &str) -> Option<ProblemKind> {
        if self.from.as_ref().is_none_or(|(f, _)| f != from) {
            self.from = Some((from.to_string(), Url::parse(&self.site.url(from)).ok()?));
        }
        let (_, here) = self.from.as_ref()?;
        let Ok(to) = here.join(link) else { return Some(ProblemKind::BadAddress) };
        match to.scheme() {
            "http" | "https" => {}
            "file" => return Some(ProblemKind::BadAddress),
            _ => return None,
        }
        if to.origin() != self.site.base.origin() {
            self.outside.insert(OutsideLink { place: format!("/{from}"), link: link.to_string() });
            return None;
        }
        let path = decoded(to.path());
        let inside = path.strip_prefix(self.root.as_str());
        let allowed = |a: &String| match a.starts_with('/') {
            true => path.starts_with(a.as_str()),
            false => inside.is_some_and(|p| p.starts_with(a.as_str())),
        };
        if self.site.allowed.iter().any(allowed) {
            return None;
        }
        let Some(inside) = inside else { return Some(ProblemKind::LeavesSite) };
        let page = match inside.strip_suffix("index.html") {
            Some(folder) if folder.is_empty() || folder.ends_with('/') => folder,
            _ => inside,
        };
        let Some(ids) = self.pages.get(page) else {
            return match self.files.contains(inside) {
                true => None,
                false if self.pages.contains_key(format!("{inside}/").as_str()) => Some(ProblemKind::NoSlash),
                false => Some(ProblemKind::NotThere),
            };
        };
        // (`#top` is every page's start, and `:~:` says what to mark on it)
        let place = to.fragment().unwrap_or("").split(":~:").next().unwrap_or("");
        let there = place.is_empty()
            || place.eq_ignore_ascii_case("top")
            || ids.contains(place)
            || ids.contains(&decoded(place));
        (!there).then_some(ProblemKind::NoPlace)
    }

    pub(super) fn done(mut self) -> Report {
        self.report.outside = self.outside.into_iter().collect();
        self.report
    }
}
