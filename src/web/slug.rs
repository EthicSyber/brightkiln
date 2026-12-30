//! Ids for headings, made from their words as GitHub makes them.

use crate::unicode::general_category;
use std::collections::HashMap;

/// The ids given so far, and how often each was asked for again.
#[derive(Default)]
pub(super) struct Slugs(HashMap<String, usize>);

impl Slugs {
    /// Keeps an id from being given.
    pub(super) fn take(&mut self, id: &str) {
        self.0.entry(id.to_string()).or_insert(0);
    }

    /// The id for a heading: a second one with the same words gets `-1` at its end.
    pub(super) fn give(&mut self, text: &str) -> String {
        let mut base = String::new();
        for c in text.trim().chars().flat_map(char::to_lowercase) {
            if c == ' ' || c == '\n' {
                base.push('-');
            } else if c == '-' || c == '_' || c.is_alphanumeric() || general_category(c).is_mark() {
                base.push(c);
            }
        }
        let mut id = base.clone();
        while self.0.contains_key(&id) {
            let n = self.0.get_mut(&base).map_or(1, |n| {
                *n += 1;
                *n
            });
            id = format!("{base}-{n}");
        }
        self.0.insert(id.clone(), 0);
        id
    }
}
