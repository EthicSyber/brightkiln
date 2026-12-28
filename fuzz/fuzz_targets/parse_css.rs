#![no_main]
//! CSS: bad CSS never fails, only limits do; every part is in the text; and what is written reads back and is written the same
//! again. The first byte picks the limits and how the bytes become text.
use brightkiln::web::css::{
    parse_component, parse_components, parse_declarations, Block, Component, CssOptions, Declaration, Item, Nth, Rule,
    StyleSheet, Token, Tokens,
};
use libfuzzer_sys::fuzz_target;

/// Whether a block ends in a rule `name: { … }`, which reads as a declaration if nothing is after it.
fn is_ambiguous(block: &Block) -> bool {
    block.items.iter().enumerate().any(|(i, item)| {
        let Item::Rule(r) = item else { return false };
        let words: Vec<&Component> = r.prelude.iter().filter(|c| !c.is_whitespace()).collect();
        let odd = matches!(words[..], [a, b] if a.ident().is_some() && b.token() == Some(&Token::Colon));
        odd && i + 1 == block.items.len() || r.block.as_ref().is_some_and(is_ambiguous)
    })
}

fuzz_target!(|input: &[u8]| {
    let &[first, ref data @ ..] = input else { return };
    let mut opts = CssOptions { max_errors: usize::from(first & 3), ..CssOptions::default() };
    if first & 4 != 0 {
        opts.limits.max_nodes = 50;
        opts.limits.max_depth = 5;
    }
    let sheet = match StyleSheet::read(data, &opts) {
        Ok(sheet) => sheet,
        Err(e) => {
            assert!(e.message.contains("limit"), "{e}");
            return;
        }
    };
    let text = sheet.to_string();
    if !sheet.rules.iter().any(|r| r.block.as_ref().is_some_and(is_ambiguous)) {
        assert_eq!(StyleSheet::parse(&text).unwrap().to_string(), text);
    }

    let text = String::from_utf8_lossy(data);
    let (mut last, mut end) = (0, 0);
    for (token, pos) in Tokens::new(&text) {
        assert!(pos.offset >= last && pos.offset < text.len() as u64, "{token:?} {pos:?}");
        assert!(text.is_char_boundary(pos.offset as usize));
        last = pos.offset;
        end += 1;
    }
    assert!(end <= text.len());
    if let Ok(list) = parse_components(&text) {
        let written = brightkiln::web::css::components_to_string(&list);
        let again = parse_components(&written).unwrap();
        assert_eq!(brightkiln::web::css::components_to_string(&again), written);
    }
    let _ = (parse_declarations(&text), parse_component(&text), Rule::parse(&text), Declaration::parse(&text));
    if let Ok(nth) = Nth::parse(&text) {
        assert_eq!(Nth::parse(&nth.to_string()).unwrap(), nth);
        nth.contains(data.len());
    }
});
