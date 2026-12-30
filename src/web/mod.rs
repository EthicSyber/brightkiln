//! The web's documents as data (the `html` feature): Web Kiln.
//!
//! - [`html`]: pages and elements made in code.
//! - [`template`]: pages made from templates, with components.
//! - [`markdown`]: Markdown as HTML.
//! - [`sanitize`]: HTML from people you do not trust, cleaned.
//! - [`css`]: style sheets, read, made in code and written, and selectors that find elements in HTML and XML documents.
//! - [`encoding`]: the 40 character encodings of the WHATWG Encoding Standard, read and written.
//! - [`idna`]: international host names.
//! - [`url`]: URLs as browsers read them.

mod address;
pub mod css;
pub mod encoding;
pub mod html;
pub mod idna;
pub mod markdown;
pub mod sanitize;
pub mod template;
pub mod url;
