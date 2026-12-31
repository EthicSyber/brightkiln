//! CSS as data: tokens, rules, declarations and values as [CSS Syntax 3](https://www.w3.org/TR/css-syntax-3/) reads them,
//! and [`Selector`]s that find the elements of an HTML or XML document as browsers do.
//!
//! A [`StyleSheet`] holds [`Rule`]s, whose [`Block`]s hold [`Declaration`]s and more rules, and a declaration's value is a
//! list of [`Component`]s. All of them say where they were read, can be changed or made in code, and are written back as CSS
//! by `to_string()`. Bad CSS never fails: what cannot be read is left out, as in browsers, and can be listed
//! ([`CssOptions::max_errors`]). What a property or a value means is not looked at: `color: 12px` is a declaration.
//!
//! ```
//! use brightkiln::web::css::{Item, StyleSheet, Token};
//!
//! let sheet = StyleSheet::parse("nav a[href] { color: #0af; margin: 0 auto !important }").unwrap();
//! let block = sheet.rules[0].block.as_ref().unwrap();
//! let Item::Declaration(margin) = &block.items[1] else { panic!() };
//! assert_eq!((margin.name.as_str(), margin.important), ("margin", true));
//! assert_eq!(margin.value[2].ident(), Some("auto"));
//! assert_eq!((margin.pos.line, margin.pos.column), (1, 28));
//! ```
//!
//! Sheets are made from [`Rule::style`], [`Rule::at`] and [`Declaration::new`]:
//!
//! ```
//! use brightkiln::web::css::{Rule, StyleSheet};
//!
//! let mut sheet = StyleSheet::new();
//! sheet.push(Rule::style("nav a", &[("color", "#0af"), ("margin", "0 auto")]).unwrap());
//! let mut print = Rule::at("media", "print").unwrap();
//! print.push(Rule::style("nav", &[("display", "none")]).unwrap());
//! sheet.push(print);
//! let text = "nav a {\n  color: #0af;\n  margin: 0 auto;\n}\n@media print {\n  nav {\n    display: none;\n  }\n}\n";
//! assert_eq!(sheet.to_string(), text);
//! ```
//!
//! Selectors are used on [`data`](crate::data) documents, most simply by [`Document::query_all`](crate::data::Document::query_all):
//!
//! ```
//! use brightkiln::data::Document;
//!
//! let page = Document::parse_html("<nav><a href=/>Home</a> <a href=//x.org class=external>X</a></nav>").unwrap();
//! let links = page.query_all("nav a[href]:not(.external)").unwrap();
//! assert_eq!(links.len(), 1);
//! assert_eq!(links[0].attr("href"), Some("/"));
//! ```

mod anb;
mod as_data;
mod cascade;
mod make;
mod parse;
mod selector;
mod token;
mod write;

pub use anb::Nth;
pub(crate) use as_data::{components_to_data, items_to_data};
pub use cascade::{
    AppliedDeclaration, Cascade, ComputedStyle, Media, Origin, RichPage, SheetOptions, Styles, TextLink,
};
pub use parse::{
    parse_component, parse_components, parse_declarations, read_declarations, Block, Component, ComponentKind,
    CssError, CssOptions, Declaration, Item, Rule, StyleSheet,
};
pub use selector::{Matcher, Selector, SelectorOptions, Specificity};
pub use token::{Bracket, Number, Token, Tokens};
pub use write::{components_to_string, quote_ident, quote_string};
