//! What a layout is given of a page.

use super::make::Plan;
use super::{address, Site, SitePage};
use crate::data::{DataError, Document, Value};
use crate::web::html::{el, Element, Page};

/// A heading on a page that a link can lead to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Its `id`: the link is `#` and this.
    pub id: String,
    /// 1 to 6.
    pub level: u8,
    /// Its words.
    pub text: String,
}

/// A page in a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// Its name.
    pub title: String,
    /// The link to it from the page that the menu is on.
    pub link: String,
    /// It is the page that the menu is on.
    pub here: bool,
    /// The pages under it. A menu has those of the page it is on and of the pages above that one.
    pub inside: Vec<MenuItem>,
}

/// A page to be laid out: what a [layout](Site::layout) is given.
pub struct PageView<'a> {
    pub(super) plan: &'a Plan<'a>,
    pub(super) at: usize,
    pub(super) body: &'a Document,
}

impl<'a> PageView<'a> {
    fn page(&self) -> &'a SitePage {
        &self.plan.site.pages[self.at]
    }

    /// The page's title.
    pub fn title(&self) -> &str {
        &self.page().title
    }

    /// What it is about: what it was given, or else the start of its first paragraph. It can be empty.
    pub fn description(&self) -> &str {
        &self.plan.bodies[self.at].description
    }

    /// Its address in the site: `guides/audio/`.
    pub fn address(&self) -> &str {
        &self.page().address
    }

    /// Its whole address: `https://example.com/guides/audio/`.
    pub fn url(&self) -> String {
        self.plan.site.url(&self.page().address)
    }

    /// The site's name.
    pub fn site_name(&self) -> &str {
        &self.plan.site.name
    }

    /// The site's language.
    pub fn lang(&self) -> &str {
        &self.plan.site.lang
    }

    /// What the page was given for its layout ([`SitePage::data`]).
    pub fn page_data(&self) -> Option<&Document> {
        self.page().data.as_ref()
    }

    /// What is in the page, as a document whose root is an array. Its headings all have an `id`.
    pub fn body(&self) -> &Document {
        self.body
    }

    /// The headings in it, in order.
    pub fn headings(&self) -> &[Heading] {
        &self.plan.bodies[self.at].headings
    }

    /// The link from here to an address of the site. (`site:` in front of it in any link does the same.)
    pub fn link(&self, address: &str) -> String {
        self.plan.site.way(&self.page().address, address)
    }

    fn item(&self, page: usize) -> MenuItem {
        let p = &self.plan.site.pages[page];
        let title = p.menu_title.as_ref().unwrap_or(&p.title).clone();
        MenuItem { title, link: self.link(&p.address), here: page == self.at, inside: Vec::new() }
    }

    /// The menu: the pages that are under none, and under each that is open, those in it.
    pub fn menu(&self) -> Vec<MenuItem> {
        let mut open = self.plan.above(self.at);
        open.push(self.at);
        // From the innermost open list out.
        let mut inside: Option<(usize, Vec<MenuItem>)> = None;
        for page in open.iter().rev() {
            let mut items: Vec<_> = self.plan.under[*page].iter().map(|p| self.item(*p)).collect();
            if let Some((next, list)) = inside.take() {
                let place = self.plan.under[*page].iter().position(|p| *p == next);
                place.into_iter().for_each(|i| items[i].inside.clone_from(&list));
            }
            inside = Some((*page, items));
        }
        let mut items: Vec<_> = self.plan.top.iter().map(|p| self.item(*p)).collect();
        if let Some((top, list)) = inside {
            let place = self.plan.top.iter().position(|p| *p == top);
            place.into_iter().for_each(|i| items[i].inside.clone_from(&list));
        }
        items
    }

    /// The menu as a `<ul>` of links, with more of them in it. The page itself has `aria-current="page"`.
    pub fn menu_list(&self) -> Element {
        list(&self.menu())
    }

    /// The pages above this one, from the outermost.
    pub fn trail(&self) -> Vec<MenuItem> {
        self.plan.above(self.at).into_iter().map(|p| self.item(p)).collect()
    }

    /// The page before this one in its part of the site.
    pub fn previous(&self) -> Option<MenuItem> {
        self.plan.around[self.at].0.map(|p| self.item(p))
    }

    /// The page after it.
    pub fn next(&self) -> Option<MenuItem> {
        self.plan.around[self.at].1.map(|p| self.item(p))
    }

    /// All of this for a [template](Site::templates):
    ///
    /// | Name | What it is |
    /// |---|---|
    /// | `site` | `name`, `url`, `lang` |
    /// | `page` | `title`, `description`, `address`, `url`, `data` |
    /// | `body` | what is in the page, for `bk-html` |
    /// | `menu`, `trail` | lists of `title`, `link`, `here`, `inside` |
    /// | `previous`, `next` | `title` and `link`, or null |
    /// | `headings` | a list of `id`, `level`, `text`, `link` |
    pub fn data(&self) -> Result<Document, DataError> {
        let text = |t: &str| Value::String(t.to_string());
        let object =
            |list: Vec<(&str, Value)>| Value::Object(list.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let one = |m: Option<MenuItem>| m.map_or(Value::Null, |m| item_value(&m));
        let list = |m: Vec<MenuItem>| Value::Array(m.iter().map(item_value).collect());
        let site = object(vec![
            ("name", text(self.site_name())),
            ("url", text(&self.plan.site.url(""))),
            ("lang", text(self.lang())),
        ]);
        let page = object(vec![
            ("title", text(self.title())),
            ("description", text(self.description())),
            ("address", text(self.address())),
            ("url", text(&self.url())),
            ("data", self.page_data().and_then(|d| d.to_value(d.root())).unwrap_or(Value::Null)),
        ]);
        let heading = |h: &Heading| {
            let link = format!("#{}", address::encoded(&h.id));
            let level = Value::Int(h.level.into());
            object(vec![("id", text(&h.id)), ("level", level), ("text", text(&h.text)), ("link", text(&link))])
        };
        Document::from_value(&object(vec![
            ("site", site),
            ("page", page),
            ("body", Value::String(self.body.to_html_exact(self.body.root())?)),
            ("menu", list(self.menu())),
            ("trail", list(self.trail())),
            ("previous", one(self.previous())),
            ("next", one(self.next())),
            ("headings", Value::Array(self.headings().iter().map(heading).collect())),
        ]))
    }

    /// The layout of a site that has no other: a header, the menu, the text, and the headings beside it. It has no styles.
    pub(super) fn plain(&self) -> Result<Document, DataError> {
        let title = match self.address().is_empty() {
            true => self.site_name().to_string(),
            false => format!("{} · {}", self.title(), self.site_name()),
        };
        let mut page = Page::new(&title).lang(self.lang());
        if !self.description().is_empty() {
            page = page.description(self.description());
        }
        if self.address() != "404.html" {
            page = page.head(el("link").attr("rel", "canonical").attr("href", self.url()));
        }
        let home = match self.plan.has_home {
            true => el("a").attr("href", self.link("")),
            false => el("span"),
        };
        let home = home.child(self.site_name());
        let menu = el("nav").class("menu").attr("aria-label", "Pages").child(self.menu_list());
        let mut main = el("main");
        let trail = self.trail();
        if !trail.is_empty() {
            main = main.child(el("nav").class("trail").attr("aria-label", "Above this page").child(list(&trail)));
        }
        let mut article = el("article");
        if self.headings().iter().all(|h| h.level != 1) {
            article = article.child(el("h1").child(self.title()));
        }
        main = main.child(article.child(self.body.clone()));
        let around = [("prev", self.previous()), ("next", self.next())];
        if around.iter().any(|(_, m)| m.is_some()) {
            let link = |(rel, m): (&str, Option<MenuItem>)| {
                m.map(|m| el("a").attr("rel", rel).attr("href", m.link).child(m.title))
            };
            let nav = el("nav").class("around").attr("aria-label", "Pages before and after");
            main = main.child(nav.children(around.into_iter().filter_map(link)));
        }
        page = page.child(el("header").child(home)).child(menu).child(main);
        let headings: Vec<_> = self.headings().iter().filter(|h| (2..=3).contains(&h.level)).collect();
        if !headings.is_empty() {
            let link = |h: &&Heading| {
                let a = el("a").attr("href", format!("#{}", address::encoded(&h.id))).child(h.text.as_str());
                el("li").class(&format!("level{}", h.level)).child(a)
            };
            let list = el("ul").children(headings.iter().map(link));
            page = page.child(el("nav").class("contents").attr("aria-label", "On this page").child(list));
        }
        page.to_document()
    }
}

fn list(items: &[MenuItem]) -> Element {
    el("ul").children(items.iter().map(|m| {
        let mut a = el("a").attr("href", &m.link);
        if m.here {
            a = a.attr("aria-current", "page");
        }
        let li = el("li").child(a.child(m.title.as_str()));
        if m.inside.is_empty() {
            li
        } else {
            li.child(list(&m.inside))
        }
    }))
}

fn item_value(m: &MenuItem) -> Value {
    let list = m.inside.iter().map(item_value).collect();
    Value::Object(vec![
        ("title".to_string(), Value::String(m.title.clone())),
        ("link".to_string(), Value::String(m.link.clone())),
        ("here".to_string(), Value::Bool(m.here)),
        ("inside".to_string(), Value::Array(list)),
    ])
}

impl Site {
    /// The link from a page to an address.
    pub(super) fn way(&self, from: &str, to: &str) -> String {
        // (that page is shown at any address, so only links from the server's own root work on it)
        match from == "404.html" {
            true => format!("{}{}", self.base.path(), address::encoded(to)),
            false => address::relative(from, to),
        }
    }

    pub(super) fn url(&self, to: &str) -> String {
        format!("{}{}", self.base, address::encoded(to))
    }
}
