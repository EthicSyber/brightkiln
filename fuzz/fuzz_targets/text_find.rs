#![no_main]
//! Finding text (`unicode::find`) against its definition tried plainly: from each grapheme boundary in turn, the
//! first end whose text, decomposed, case folded and decomposed again, is the query's; both ends word boundaries
//! when asked. Byte 0: match case, whole word, and where the query comes from (the rest of the input, or part of the
//! text in another spelling); the first few bytes of a match's text are also its type-ahead prefix.
use brightkiln::ui::starts_with_folded;
use brightkiln::unicode::{find, fold_case, grapheme_indices, graphemes, is_word_boundary, nfc, nfd, FindOptions};
use libfuzzer_sys::fuzz_target;
use std::ops::Range;

fn key(s: &str, match_case: bool) -> String {
    let d = nfd(s).into_owned();
    if match_case {
        return d;
    }
    nfd(&fold_case(&d)).into_owned()
}

fn plain(s: &str, q: &str, o: FindOptions) -> Vec<Range<usize>> {
    let mut b: Vec<usize> = grapheme_indices(s).map(|(i, _)| i).collect();
    b.push(s.len());
    let want = key(q, o.match_case);
    let keys: Vec<String> = graphemes(s).map(|g| key(g, o.match_case)).collect();
    let word = |i: usize| !o.whole_word || is_word_boundary(s, i);
    let (mut out, mut i) = (Vec::new(), 0);
    while i < keys.len() && !q.is_empty() {
        let mut k = String::new();
        let mut j = i;
        while j < keys.len() && k.len() < want.len() {
            k.push_str(&keys[j]);
            j += 1;
        }
        if k == want && word(b[i]) && word(b[j]) {
            out.push(b[i]..b[j]);
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let [mode, at, rest @ ..] = data else { return };
    let o = FindOptions { match_case: mode & 1 != 0, whole_word: mode & 2 != 0 };
    let rest = &rest[..rest.len().min(512)];
    let cut = usize::from(*at) % (rest.len() + 1);
    let (a, b) = rest.split_at(cut);
    let (text, other) = (String::from_utf8_lossy(b), String::from_utf8_lossy(a));
    let text: &str = &text;
    let query = if mode & 4 != 0 {
        let from = text.floor_char_boundary(cut % (text.len() + 1));
        let to = text.floor_char_boundary((from + 1 + usize::from(mode >> 5)).min(text.len()));
        let part = &text[from..to];
        match mode >> 3 & 3 {
            0 => part.to_string(),
            1 => part.to_uppercase(),
            2 => nfd(part).into_owned(),
            _ => nfc(&part.to_lowercase()).into_owned(),
        }
    } else {
        other.into_owned()
    };
    assert_eq!(graphemes(text).map(|g| key(g, o.match_case)).collect::<String>(), key(text, o.match_case));
    let got: Vec<Range<usize>> = find(text, &query, o).collect();
    assert_eq!(got, plain(text, &query, o), "{query:?} in {text:?}, {o:?}");
    let folded = find(text, &query, FindOptions::default()).next().is_some_and(|r| r.start == 0);
    assert_eq!(starts_with_folded(text, &query), folded || query.is_empty(), "{query:?} starts {text:?}");
});
