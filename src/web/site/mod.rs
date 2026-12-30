//! Whole sites as files: pages with menus, links that are checked, a sitemap and a search index.
//!
//! A [`Site`] is given pages and files, each with its address in the site. [`Site::build`] writes them all to a folder, for any web
//! server. It writes nothing if a link leads nowhere:
//!
//! ```
//! use brightkiln::web::{html::el, markdown::Markdown, site::{Site, SitePage}};
//!
//! let mut site = Site::new("https://example.com/kiln/", "The Kiln").unwrap();
//! site.add(SitePage::new("", "Home").child(el("p").child("Welcome."))).unwrap();
//! let text = "# Glazes\n\nSee [celadon](#celadon) and [home](site:).\n\n## Celadon\n\nGreen, fired at 1,260 °C.";
//! site.add(SitePage::markdown("glazes/", text, &Markdown::new()).unwrap()).unwrap();
//! site.add_file("style.css", "body { max-width: 40em }").unwrap();
//! site.stylesheet("style.css");
//! assert!(site.check().unwrap().problems.is_empty());
//!
//! site.add(SitePage::new("clay/", "Clay").child(el("a").attr("href", "../glaze/").child("Glazes"))).unwrap();
//! let problems = site.check().unwrap().problems;
//! assert_eq!(problems[0].to_string(), "/clay/: ../glaze/ (there is no such page or file)");
//! ```
//!
//! # Links
//!
//! Three kinds of links lead to a page or file of the site, in what is in a page and in its layout:
//!
//! - From the page's own address, as browsers read them: `../glazes/#celadon`.
//! - From the site's: `site:glazes/#celadon`. That is turned into the first kind, so that the site works at any address.
//! - From the file a page was written in ([`SitePage::source`]): in `docs/clay.md`, `glazes.md#celadon` leads to the page that was made
//!   from `docs/glazes.md`, so that the same files can be read elsewhere, as on GitHub.
//!
//! Every link is followed: to a page, a file, and the place on a page that a `#` names. So are the addresses in style sheets. Links to
//! other sites are only listed ([`Report::outside`]).
//!
//! # Layout
//!
//! What is around a page's text comes from the site's own plain layout, from [templates](Site::templates), or from
//! [a function](Site::layout). Each gets a [`PageView`]: the menu, the pages before and after, the headings on the page.
//!
//! Pages are in the menu in the order they are added. `glazes/celadon/` is under `glazes/`, if there is one.

mod address;
mod check;
mod make;
mod output;
mod view;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::html::{el, Child, Element};
use super::markdown::Markdown;
use super::template::Templates;
use super::url::Url;
use crate::data::{DataError, Document, Node};

pub use check::{OutsideLink, Problem, ProblemKind, Report};
pub use output::Built;
pub use view::{Heading, MenuItem, PageView};

type Layout = Arc<dyn Fn(&PageView) -> Result<Document, DataError> + Send + Sync>;
pub(crate) type Elsewhere = Arc<dyn Fn(&str, &str) -> Result<Option<String>, DataError> + Send + Sync>;

/// One page of a [`Site`].
#[derive(Clone, Debug)]
#[must_use]
pub struct SitePage {
    address: String,
    title: String,
    menu_title: Option<String>,
    description: Option<String>,
    source: Option<String>,
    under: Option<String>,
    changed: Option<String>,
    body: Element,
    data: Option<Document>,
    in_menu: bool,
    in_sitemap: bool,
    in_search: bool,
    starts_part: bool,
}

impl SitePage {
    /// A page at an address of the site: `""` for the first, `guides/audio/`, `404.html`. What is in it comes from
    /// [`SitePage::child`]. The title is plain text.
    pub fn new(address: &str, title: &str) -> SitePage {
        SitePage {
            address: address.to_string(),
            title: title.to_string(),
            menu_title: None,
            description: None,
            source: None,
            under: None,
            changed: None,
            body: el("div"),
            data: None,
            // (that is the page for addresses that lead nowhere)
            in_menu: address != "404.html",
            in_sitemap: address != "404.html",
            in_search: address != "404.html",
            starts_part: false,
        }
    }

    /// A page with ready content, whose title is the text of its first `<h1>`: an error if it has none.
    pub fn from_document(address: &str, content: Document) -> Result<SitePage, DataError> {
        let title = content.query("h1")?.map(|h| words(&h.text_content())).filter(|t| !t.is_empty());
        let title = title.ok_or_else(|| {
            DataError::plain(format!(
                "the page /{address} has no <h1> to take its title from: give it one with SitePage::new"
            ))
        })?;
        Ok(SitePage::new(address, &title).child(content))
    }

    /// A page from Markdown, whose title is its first heading `# like this`.
    pub fn markdown(address: &str, text: &str, markdown: &Markdown) -> Result<SitePage, DataError> {
        SitePage::from_document(address, markdown.to_document(text)?)
    }

    /// Adds something at the end of the page's text: an element, a text, a [`Document`], or HTML with [`Child::trusted_html`].
    pub fn child(mut self, child: impl Into<Child>) -> SitePage {
        self.body.push(child);
        self
    }

    /// Its name in menus, if that is not its title.
    pub fn menu_title(mut self, title: &str) -> SitePage {
        self.menu_title = Some(title.to_string());
        self
    }

    /// What it is about, which search engines show. If this is not called, the start of its first paragraph.
    pub fn description(mut self, text: &str) -> SitePage {
        self.description = Some(text.to_string());
        self
    }

    /// The file it was written in, such as `docs/clay.md`, by which links in other files name it. Links in the page's own text then
    /// start from that file. Several pages can come from one file: a link goes to the one that has its `#` place.
    pub fn source(mut self, path: &str) -> SitePage {
        self.source = Some(path.to_string());
        self
    }

    /// Puts it under another page in the menu than the one whose address its own starts with. `None`: under none.
    pub fn under(mut self, address: Option<&str>) -> SitePage {
        // (its own address stands for none)
        self.under = Some(address.unwrap_or(&self.address).to_string());
        self
    }

    /// The day of its last change, `2026-12-30`, for the sitemap.
    pub fn changed(mut self, date: &str) -> SitePage {
        self.changed = Some(date.to_string());
        self
    }

    /// Anything your layout needs to know of this page: `page.data` in a template.
    pub fn data(mut self, data: Document) -> SitePage {
        self.data = Some(data);
        self
    }

    /// Whether it is in the menu, and so has pages before and after it (default true, but for `404.html`).
    pub fn in_menu(mut self, on: bool) -> SitePage {
        self.in_menu = on;
        self
    }

    /// Whether the sitemap has it (default true, but for `404.html`).
    pub fn in_sitemap(mut self, on: bool) -> SitePage {
        self.in_sitemap = on;
        self
    }

    /// Whether the search index has it (default true, but for `404.html`).
    pub fn in_search(mut self, on: bool) -> SitePage {
        self.in_search = on;
        self
    }

    /// Makes it the first page of a part, such as a book: it has no page before it, and the last one under it has none after it.
    /// Pages with none above them always are.
    pub fn starts_part(mut self, on: bool) -> SitePage {
        self.starts_part = on;
        self
    }
}

#[derive(Clone)]
enum Content {
    Bytes(Arc<[u8]>),
    Path(PathBuf),
}

#[derive(Clone)]
struct SiteFile {
    address: String,
    source: Option<String>,
    content: Content,
}

/// A site to be built. See the [module](self).
#[derive(Clone)]
pub struct Site {
    base: Url,
    name: String,
    lang: String,
    pages: Vec<SitePage>,
    files: Vec<SiteFile>,
    head: Vec<Child>,
    layout: Option<Layout>,
    elsewhere: Option<Elsewhere>,
    allowed: Vec<String>,
    folder: PathBuf,
    search: Option<String>,
    sitemap: Option<String>,
}

impl fmt::Debug for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Site")
            .field("address", &self.base.to_string())
            .field("name", &self.name)
            .field("pages", &self.pages.len())
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl Site {
    /// A site with no pages yet. The address is where it will be: `https://example.com/` or, in a folder of one,
    /// `https://example.com/kiln/`.
    pub fn new(address: &str, name: &str) -> Result<Site, DataError> {
        let bad = |why: String| DataError::plain(format!("the site's address {address:?} {why}"));
        let base = Url::parse(address).map_err(|e| bad(format!("cannot be read: {e}")))?;
        if !matches!(base.scheme(), "http" | "https") || base.query().is_some() || base.fragment().is_some() {
            return Err(bad("has to be an http or https address with no '?' or '#'".to_string()));
        }
        if !base.path().ends_with('/') {
            return Err(bad("has to end with '/'".to_string()));
        }
        Ok(Site {
            base,
            name: name.to_string(),
            lang: "en".to_string(),
            pages: Vec::new(),
            files: Vec::new(),
            head: Vec::new(),
            layout: None,
            elsewhere: None,
            allowed: Vec::new(),
            folder: PathBuf::new(),
            search: Some("search.json".to_string()),
            sitemap: Some("sitemap.xml".to_string()),
        })
    }

    /// Adds a page. An error if its address cannot be one; that two things have the same is found by [`Site::check`].
    pub fn add(&mut self, page: SitePage) -> Result<(), DataError> {
        address::check(&page.address, true)?;
        if let Some(date) = page.changed.as_ref().filter(|d| !output::is_date(d)) {
            return Err(DataError::plain(format!("{date:?} is no day like 2026-12-30")));
        }
        self.pages.push(page);
        Ok(())
    }

    /// Adds a file that is in memory: a style sheet, a script, a picture.
    pub fn add_file(&mut self, address: &str, bytes: impl AsRef<[u8]>) -> Result<(), DataError> {
        self.put(address, None, Content::Bytes(bytes.as_ref().into()))
    }

    /// Adds a file from disk, which is read when the site is built. Its path is also its name for links in pages with a
    /// [`SitePage::source`].
    pub fn copy(&mut self, path: &str, address: &str) -> Result<(), DataError> {
        let from = self.folder.join(path);
        if !from.is_file() {
            return Err(DataError::io(format!("{} is not a file", from.display())));
        }
        self.put(address, Some(path.replace('\\', "/")), Content::Path(from))
    }

    /// Adds all files in a folder and the folders in it, but for those whose names start with a dot. Links to them are
    /// followed; HTML among them is not looked into. `address` is `""` or ends with `/`.
    pub fn copy_folder(&mut self, path: &str, address: &str) -> Result<(), DataError> {
        if !(address.is_empty() || address.ends_with('/')) {
            return Err(DataError::plain(format!("the address {address:?} is a folder's, so it has to end with '/'")));
        }
        let path = path.trim_end_matches('/');
        let mut work = vec![String::new()];
        while let Some(inner) = work.pop() {
            let from = self.folder.join(path).join(&inner);
            let io = |e: std::io::Error| DataError::io(format!("{}: {e}", from.display()));
            let mut names = Vec::new();
            for entry in std::fs::read_dir(&from).map_err(io)? {
                let entry = entry.map_err(io)?;
                let name = entry.file_name().into_string();
                let name = name.map_err(|n| DataError::io(format!("{}: {n:?} is not Unicode", from.display())))?;
                if !name.starts_with('.') {
                    names.push((name, entry.file_type().map_err(io)?.is_dir()));
                }
            }
            names.sort();
            for (name, folder) in names {
                match folder {
                    true => work.push(format!("{inner}{name}/")),
                    // (a link to a folder is none that is followed)
                    false if self.folder.join(path).join(&inner).join(&name).is_file() => {
                        self.copy(&format!("{path}/{inner}{name}"), &format!("{address}{inner}{name}"))?;
                    }
                    false => {}
                }
            }
        }
        Ok(())
    }

    fn put(&mut self, address: &str, source: Option<String>, content: Content) -> Result<(), DataError> {
        address::check(address, false)?;
        self.files.push(SiteFile { address: address.to_string(), source, content });
        Ok(())
    }

    /// The folder that the paths of [`Site::copy`] start from (default: the one the program runs in).
    pub fn folder(&mut self, path: impl AsRef<Path>) {
        self.folder = path.as_ref().to_path_buf();
    }

    /// The language the site is in, such as `de` (default `en`).
    pub fn lang(&mut self, lang: &str) {
        self.lang = lang.to_string();
    }

    /// Adds something at the end of every page's `<head>`, whatever its layout. Its links can start with `site:`.
    pub fn head(&mut self, element: Element) {
        self.add_head(element.into());
    }

    pub(crate) fn add_head(&mut self, child: Child) {
        self.head.push(child);
    }

    /// Links every page to a style sheet of the site.
    pub fn stylesheet(&mut self, address: &str) {
        self.head(el("link").attr("rel", "stylesheet").attr("href", format!("site:{}", address::encoded(address))));
    }

    /// Adds [icons](super::pictures::IconSet): their files, and their links on every page.
    pub fn icons(&mut self, icons: &super::pictures::IconFiles) -> Result<(), DataError> {
        for f in &icons.files {
            self.add_file(&f.address, &f.bytes)?;
        }
        icons.links("site:").into_iter().for_each(|l| self.head(l));
        Ok(())
    }

    /// Lets a function make each page from its [`PageView`].
    ///
    /// ```
    /// use brightkiln::web::{html::{el, Page}, site::{Site, SitePage}};
    ///
    /// let mut site = Site::new("https://example.com/", "Kiln").unwrap();
    /// site.layout(|v| {
    ///     let body = el("main").child(v.body().clone());
    ///     Page::new(v.title()).child(el("nav").child(v.menu_list())).child(body).to_document()
    /// });
    /// site.add(SitePage::new("", "Home").child("Hi")).unwrap();
    /// assert!(site.page_html("").unwrap().ends_with(
    ///     "<nav><ul><li><a href=\"./\" aria-current=\"page\">Home</a></li></ul></nav><main>Hi</main></body></html>"
    /// ));
    /// ```
    pub fn layout(&mut self, make: impl Fn(&PageView) -> Result<Document, DataError> + Send + Sync + 'static) {
        self.layout = Some(Arc::new(make));
    }

    /// Makes each page with the template of that name, filled in from [`PageView::data`].
    ///
    /// ```
    /// use brightkiln::web::{site::{Site, SitePage}, template::Templates};
    ///
    /// let mut set = Templates::new();
    /// set.add(
    ///     "page",
    ///     r#"<!DOCTYPE html><html><head><title>{{page.title}}</title><link rel="stylesheet" href="site:a.css"></head>
    ///     <body><a bk-each="p in menu" href="{{p.link}}">{{p.title}}</a><main bk-html="body"></main></body></html>"#,
    /// )
    /// .unwrap();
    /// let mut site = Site::new("https://example.com/", "Kiln").unwrap();
    /// site.templates(set, "page");
    /// site.add_file("a.css", "").unwrap();
    /// site.add(SitePage::new("clay/", "Clay").child("Red")).unwrap();
    /// let page = site.page_html("clay/").unwrap();
    /// assert!(page.contains("href=\"../a.css\"") && page.contains("<a href=\"./\">Clay</a><main>Red</main>"));
    /// ```
    pub fn templates(&mut self, templates: Templates, name: &str) {
        let name = name.to_string();
        self.layout(move |v| templates.render(&name, &v.data()?));
    }

    /// Says where links lead that name a file no page was made from. The function gets the file, from the folder that all sources
    /// are in, and what is after the `#`. `None`: nowhere.
    ///
    /// ```
    /// use brightkiln::web::{html::el, site::{Site, SitePage}};
    ///
    /// let mut site = Site::new("https://example.com/", "Kiln").unwrap();
    /// site.elsewhere(|file, _| file.ends_with(".rs").then(|| format!("https://git.example/{file}")));
    /// let link = el("a").attr("href", "../src/lib.rs").child("the source");
    /// site.add(SitePage::new("", "Home").source("docs/home.md").child(link)).unwrap();
    /// assert!(site.page_html("").unwrap().contains("href=\"https://git.example/src/lib.rs\""));
    /// ```
    pub fn elsewhere(&mut self, find: impl Fn(&str, &str) -> Option<String> + Send + Sync + 'static) {
        self.elsewhere = Some(Arc::new(move |file, place| Ok(find(file, place))));
    }

    /// [`Site::elsewhere`] with a function that can fail.
    pub(crate) fn set_elsewhere(&mut self, find: Option<Elsewhere>) {
        self.elsewhere = find;
    }

    /// Back to the plain layout.
    pub(crate) fn no_layout(&mut self) {
        self.layout = None;
    }

    /// Does not follow links to addresses that start with this: `reference/rust/` in the site, for pages that something else puts
    /// there, or `/shop/` beside it.
    pub fn allow(&mut self, start: &str) {
        self.allowed.push(start.to_string());
    }

    /// Where the search index is written (default `search.json`), or `None` for no index. It is a JSON array with an entry for each
    /// heading, and one for the text before a page's first: `[page's title, heading, address, text]`. The address starts from the
    /// site's.
    pub fn search_index(&mut self, address: Option<&str>) {
        self.search = address.map(String::from);
    }

    /// Where the sitemap for search engines is written (default `sitemap.xml`), or `None` for none. With more than 50,000 pages, it is a
    /// list of others beside it (`sitemap-1.xml`).
    pub fn sitemap(&mut self, address: Option<&str>) {
        self.sitemap = address.map(String::from);
    }

    /// Makes every page and follows every link. The error is one of making a page.
    pub fn check(&self) -> Result<Report, DataError> {
        Ok(self.make()?.report)
    }

    /// One page as HTML, as it will be written. Its links are not checked.
    pub fn page_html(&self, address: &str) -> Result<String, DataError> {
        let at = self.pages.iter().position(|p| p.address == address);
        let at = at.ok_or_else(|| DataError::plain(format!("the site has no page /{address}")))?;
        let plan = make::Plan::new(self)?;
        Ok(plan.page(at, &mut Vec::new())?.html)
    }

    /// Writes the site to a folder, which is made if there is none. An error with every problem if there is one ([`Site::check`]);
    /// nothing is written then.
    ///
    /// Built again into the same folder, files that are the same are left alone, and those that the last build wrote and this one does
    /// not are taken away. What it wrote is in the file `.brightkiln-site` there. A folder that has other things in it, and not that
    /// file, is refused.
    pub fn build(&self, folder: impl AsRef<Path>) -> Result<Built, DataError> {
        output::build(self, folder.as_ref())
    }
}

/// A text with single spaces.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The nodes of a document in their order, each with whether it is left (`true`) or come to; nothing in one for which `into` is false.
fn walk<'a>(doc: &'a Document, into: impl Fn(&Node) -> bool, mut each: impl FnMut(Node<'a>, bool)) {
    let mut work: Vec<(Node, bool)> = doc.node(doc.root()).map(|n| (n, false)).into_iter().collect();
    while let Some((n, left)) = work.pop() {
        if left {
            each(n, true);
        } else if into(&n) {
            each(n, false);
            work.push((n, true));
            let from = work.len();
            work.extend(n.items().map(|c| (c, false)));
            work[from..].reverse();
        }
    }
}
