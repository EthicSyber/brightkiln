//! Pages made from templates.
//!
//! A template is HTML with values in it, written `{{name}}`. It is filled in from an object, such as one read from JSON or
//! made from a struct ([`Document::from_data`]):
//!
//! ```
//! use brightkiln::{data::Document, web::template::Template};
//!
//! let list = Template::parse(
//!     r#"<h1>{{title}}</h1>
//! <ul bk-if="pots"><li bk-each="pot in pots"><a href="/pots/{{pot.id}}">{{pot.name}}</a></li></ul>
//! <p bk-else>Nothing yet.</p>"#,
//! )
//! .unwrap();
//! let data = Document::parse_json(r#"{"title": "Pots", "pots": [{"id": 7, "name": "Salt & <fire>"}]}"#).unwrap();
//! assert_eq!(
//!     list.render_html(&data).unwrap(),
//!     "<h1>Pots</h1>\n<ul><li><a href=\"/pots/7\">Salt &amp; &lt;fire&gt;</a></li></ul>"
//! );
//! ```
//!
//! # Values
//!
//! `{{pot.name}}` can be in text and in attributes. A path goes through objects and lists: `pots.0.name`, `pots.length`,
//! `pot["max heat"]`. There are strings (`'a'`, `"a"`), numbers, `true`, `false` and `null`, `==`, `!=`, `<`, `<=`, `>`, `>=`,
//! `not`, `and`, `or`, and parentheses. `a or b` is `a` unless that is empty, so `{{name or "nobody"}}` has a default, and
//! `{{new and "new"}}` is a word or nothing. Empty are `null`, `false`, 0, `""`, and lists and objects with nothing in them.
//!
//! A name that is not in the data is an error, so that a typing mistake does not go unseen; not so in a condition, and before
//! an `and` or `or`. Two braces as they are: `{{"{{"}}`, or `bk-raw` on an element, whose text is then left alone.
//!
//! An attribute that is one value and no more, such as `disabled="{{sold}}"`, is left out if that is `false` or `null`, and is
//! there with no value if it is `true`. (`aria-` and `data-` attributes, and those where HTML has `false` as a word, say it.)
//!
//! # Loops and conditions
//!
//! - `bk-each="pot in pots"` repeats its element; `"i, pot in pots"` has the place too, and for an object `"key, value in
//!   object"`. `loop.index` counts from 1, `loop.first` and `loop.last` are true or false, `loop.length` is how many there are.
//! - `bk-if="..."`, and on the elements right after it `bk-else-if="..."` and `bk-else`. On one element with a `bk-each`, the
//!   condition is asked for each item.
//! - A `<template>` with one of these is not in the page, only what is in it is.
//!
//! # Components
//!
//! In a set of [`Templates`], `<bk-card title="Hi">` is the template named `card`, filled in with the attributes: they are all
//! that it knows. `list="{{pots}}"` hands it the list itself. What is in the element goes where the component has a `<bk-slot>`:
//!
//! ```
//! use brightkiln::{data::Document, web::template::Templates};
//!
//! let mut set = Templates::new();
//! set.add("card", r#"<section><h2>{{title}}</h2><bk-slot>Empty.</bk-slot><footer><bk-slot name="foot"></bk-slot></footer></section>"#)
//!     .unwrap();
//! set.add("page", r#"<bk-card title="Kiln {{n}}">Hot.<b bk-slot="foot">{{n}}</b></bk-card><bk-card title="Off"></bk-card>"#).unwrap();
//! set.check().unwrap();
//! assert_eq!(
//!     set.render_html("page", &Document::parse_json(r#"{"n": 3}"#).unwrap()).unwrap(),
//!     "<section><h2>Kiln 3</h2>Hot.<footer><b>3</b></footer></section><section><h2>Off</h2>Empty.<footer></footer></section>"
//! );
//! ```
//!
//! Where HTML allows no such elements, as in a table or a `<head>`, `<template bk-use="card" title="Hi">` is the same as
//! `<bk-card title="Hi">`, and `<template bk-place="foot">` the same as `<bk-slot name="foot">`. A whole page can be a component
//! too: the frame that a site's pages share.
//!
//! # What values cannot do
//!
//! A value stays a value, whoever wrote it. In text it is text. In an attribute it cannot leave it, and:
//!
//! - an address (`href`, `src`, `srcset` and others) that is a value has to be on the page's own site or have one of the
//!   [schemes](TemplateOptions::schemes) allowed: not `javascript:`. A value in an address, as in `/pots/{{id}}`, cannot change the
//!   site, or lead out of the folder. Where the address is of something that is run (a script, a style sheet, a frame), a value cannot
//!   be another site at all.
//! - in a `style` it is one plain value of a property.
//! - it cannot be in a `<script>` or `<style>`, in `on...` attributes, in `srcdoc` and a few others: these are errors when the
//!   template is read. `<script type="application/json" bk-json="pots"></script>` hands a script data.
//!
//! `bk-html="body"` puts HTML into its element, scripts and all: only for HTML that you trust.
//!
//! A template has to be HTML without mistakes, such as elements left open; it is refused otherwise, with the place. Its comments are
//! left out of the page.

mod compile;
mod expr;
mod place;
mod render;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crate::data::{DataError, Document, Limits, ToData};
use compile::{Op, Program};

/// How templates are filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateOptions {
    /// The schemes that an address from a value may have: `http`, `https` and `mailto`. (`tel:{{number}}`, whose scheme is the
    /// template's own, needs none.)
    pub schemes: Vec<String>,
    /// Keep the templates' comments (default false).
    pub comments: bool,
    /// The most nodes a page may have (`max_nodes`), and the longest text (`max_string`). `max_depth` is for the HTML of
    /// `bk-html`.
    pub limits: Limits,
}

impl Default for TemplateOptions {
    fn default() -> TemplateOptions {
        let schemes = ["http", "https", "mailto"].map(String::from).to_vec();
        TemplateOptions { schemes, comments: false, limits: Limits::default() }
    }
}

/// A template on its own, with no components. See the [module](self).
#[derive(Clone, Debug)]
pub struct Template(Arc<Program>);

impl Template {
    /// Reads a template: a whole page if it starts with `<!DOCTYPE html>` or `<html`, else a part of one.
    pub fn parse(text: &str) -> Result<Template, DataError> {
        Template::parse_in(text, "template")
    }

    /// Reads a template for a part of a page that goes into an element, such as `svg svg` for a part of a picture
    /// ([`Document::read_html_fragment`] says how these are named).
    ///
    /// ```
    /// use brightkiln::{data::Document, web::template::Template};
    ///
    /// let dot = Template::parse_in(r#"<circle r="{{r}}"/>"#, "svg svg").unwrap();
    /// assert_eq!(dot.render_html(&Document::parse_json(r#"{"r": 2}"#).unwrap()).unwrap(), "<circle r=\"2\"></circle>");
    /// ```
    pub fn parse_in(text: &str, element: &str) -> Result<Template, DataError> {
        compile::compile("", text, element).map(|p| Template(Arc::new(p)))
    }

    /// The page, as a document whose root is an array.
    pub fn render(&self, data: &Document) -> Result<Document, DataError> {
        self.render_with(data, &TemplateOptions::default())
    }

    /// [`Template::render`] with options.
    pub fn render_with(&self, data: &Document, opts: &TemplateOptions) -> Result<Document, DataError> {
        render::render(&self.0, &BTreeMap::new(), data, opts)
    }

    /// The page as HTML.
    pub fn render_html(&self, data: &Document) -> Result<String, DataError> {
        let page = self.render(data)?;
        page.to_html_exact(page.root())
    }

    /// The page as HTML, filled in from a struct or another Rust value that has names.
    ///
    /// ```
    /// use std::collections::BTreeMap;
    /// use brightkiln::web::template::Template;
    ///
    /// let data = BTreeMap::from([("name".to_string(), "Ada".to_string())]);
    /// assert_eq!(Template::parse("<p>Hi {{name}}</p>").unwrap().render_from(&data).unwrap(), "<p>Hi Ada</p>");
    /// ```
    pub fn render_from(&self, data: &(impl ToData + ?Sized)) -> Result<String, DataError> {
        self.render_html(&Document::from_data(data)?)
    }
}

/// Templates that use each other, by name. See the [module](self).
#[derive(Clone, Debug, Default)]
pub struct Templates {
    /// How they are filled in.
    pub options: TemplateOptions,
    list: BTreeMap<String, Arc<Program>>,
}

impl Templates {
    /// A set with none.
    pub fn new() -> Templates {
        Templates::default()
    }

    /// Reads a template ([`Template::parse`]) and adds it, or puts it in the place of the one with its name. As HTML has no
    /// capital letters in elements, `<bk-card>` finds only names that have none.
    pub fn add(&mut self, name: &str, text: &str) -> Result<(), DataError> {
        self.add_in(name, text, "template")
    }

    /// [`Templates::add`] for a part of a page that goes into an element ([`Template::parse_in`]).
    pub fn add_in(&mut self, name: &str, text: &str, element: &str) -> Result<(), DataError> {
        if name.is_empty() {
            return Err(DataError::plain("a template in a set needs a name"));
        }
        let program = compile::compile(name, text, element).map_err(|e| render::named(e, name))?;
        self.list.insert(name.to_string(), Arc::new(program));
        Ok(())
    }

    /// Adds every `.html` file in a folder, not in those inside it, under its name without the ending. If one cannot be read,
    /// none is added.
    pub fn load(&mut self, folder: impl AsRef<Path>) -> Result<(), DataError> {
        let folder = folder.as_ref();
        let io = |path: &Path, e: std::io::Error| DataError::io(format!("{}: {e}", path.display()));
        let mut new = self.clone();
        for entry in std::fs::read_dir(folder).map_err(|e| io(folder, e))? {
            let path = entry.map_err(|e| io(folder, e))?.path();
            let name = path.file_stem().and_then(|n| n.to_str());
            if path.extension().is_some_and(|e| e == "html") && path.is_file() {
                let name =
                    name.ok_or_else(|| DataError::io(format!("{}: a name that is not Unicode", path.display())))?;
                new.add(name, &std::fs::read_to_string(&path).map_err(|e| io(&path, e))?)?;
            }
        }
        *self = new;
        Ok(())
    }

    /// The templates' names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.keys().map(String::as_str)
    }

    /// Checks that all the components that the templates use are there, with the slots that something is put in.
    pub fn check(&self) -> Result<(), DataError> {
        for (name, program) in &self.list {
            for op in &program.ops {
                let Op::Call(call) = op else { continue };
                let found = render::find(&self.list, &call.name).and_then(|p| render::check_fills(p, call));
                found.map_err(|e| render::named(expr::placed(e, call.pos), name))?;
            }
        }
        Ok(())
    }

    /// Fills in the template with that name: the page, as a document whose root is an array.
    pub fn render(&self, name: &str, data: &Document) -> Result<Document, DataError> {
        render::render(render::find(&self.list, name)?, &self.list, data, &self.options)
    }

    /// The page as HTML.
    pub fn render_html(&self, name: &str, data: &Document) -> Result<String, DataError> {
        let page = self.render(name, data)?;
        page.to_html_exact(page.root())
    }

    /// The page as HTML, filled in from a struct or another Rust value that has names.
    pub fn render_from(&self, name: &str, data: &(impl ToData + ?Sized)) -> Result<String, DataError> {
        self.render_html(name, &Document::from_data(data)?)
    }
}
