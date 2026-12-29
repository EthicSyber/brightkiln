//! The web's documents as data (the `html` feature): Web Kiln.
//!
//! - [`css`]: style sheets as data, and selectors that find elements in HTML and XML documents.
//! - [`encoding`]: the 40 character encodings of the WHATWG Encoding Standard, read and written.
//! - [`idna`]: international host names.
//! - [`url`]: URLs as browsers read them.

pub mod css;
pub mod encoding;
pub mod idna;
pub mod url;
