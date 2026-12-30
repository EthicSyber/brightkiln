//! Style sheets made and changed in code.

use super::parse::{parse_components, Block, Component, ComponentKind, Declaration, Item, Rule, StyleSheet};
use super::token::{Bracket, Number, Token};
use super::write::components_to_string;
use crate::data::DataError;

/// Refuses what would change what comes after it: a string or `url(` that is broken, a bracket that closes nothing, a `;`, and
/// a block unless `blocks` are allowed.
fn check(list: &[Component], blocks: bool, prelude: bool, what: &str) -> Result<(), DataError> {
    for c in list {
        let bad = match &c.kind {
            ComponentKind::Token(Token::BadString | Token::BadUrl | Token::Close(_)) => true,
            ComponentKind::Token(Token::Semicolon) => true,
            ComponentKind::Token(Token::Delim('\\')) => true,
            // (a sheet skips `<!--`, so that what is after it would come first)
            ComponentKind::Token(Token::Cdo | Token::Cdc) => prelude,
            ComponentKind::Block { bracket: Bracket::Curly, .. } => !blocks,
            _ => false,
        };
        if bad {
            return Err(DataError::at(c.pos, format!("{what} cannot have '{c}' in it")));
        }
        if let ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. } = &c.kind {
            // (a `;` in brackets ends nothing)
            check_inside(items, what)?;
        }
    }
    Ok(())
}

fn check_inside(list: &[Component], what: &str) -> Result<(), DataError> {
    let mut stack: Vec<_> = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        let Some(c) = rest.next() else {
            stack.pop();
            continue;
        };
        match &c.kind {
            ComponentKind::Token(Token::BadString | Token::BadUrl | Token::Close(_) | Token::Delim('\\')) => {
                return Err(DataError::at(c.pos, format!("{what} cannot have '{c}' in it")));
            }
            ComponentKind::Token(_) => {}
            ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. } => {
                stack.push(items.iter())
            }
        }
    }
    Ok(())
}

fn trimmed(text: &str) -> Result<Vec<Component>, DataError> {
    let mut list = parse_components(text)?;
    while list.last().is_some_and(Component::is_whitespace) {
        list.pop();
    }
    let start = list.iter().take_while(|c| c.is_whitespace()).count();
    list.drain(..start);
    Ok(list)
}

impl Component {
    fn of(token: Token) -> Component {
        Component::new(ComponentKind::Token(token))
    }

    /// A name: `auto`.
    pub fn from_ident(name: &str) -> Component {
        Component::of(Token::Ident(name.to_string()))
    }

    /// A string. Any text can be one: it is escaped as it is written.
    pub fn from_string(text: &str) -> Component {
        Component::of(Token::String(text.to_string()))
    }

    /// A number: `1.5`. One that is not finite is 0.
    pub fn from_number(value: f64) -> Component {
        Component::of(Token::Number(Number::new(if value.is_finite() { value } else { 0.0 })))
    }
}

impl Declaration {
    /// A property with its value, which can end in `!important`. The value is one value and no more: a text that would end the
    /// declaration, or the block it is in, is an error. Whether the property exists is not looked at.
    ///
    /// ```
    /// use brightkiln::web::css::Declaration;
    ///
    /// assert_eq!(Declaration::new("margin", "0  auto!important").unwrap().to_string(), "margin: 0 auto !important");
    /// assert!(Declaration::new("color", "red; display: none").is_err());
    /// assert!(Declaration::new("color", "red } body { display: none").is_err());
    /// ```
    pub fn new(name: &str, value: &str) -> Result<Declaration, DataError> {
        if name.is_empty() || name == "--" {
            return Err(DataError::plain("a declaration needs a property's name"));
        }
        // (CSS has no way to write it: reading would give another name)
        if name.contains('\0') {
            return Err(DataError::plain("a property's name cannot have U+0000 in it"));
        }
        let mut value = trimmed(value)?;
        // (only the values of custom properties can have blocks)
        let custom = name.starts_with("--");
        check(&value, custom, false, "a declaration's value")?;
        let is = |c: &Component, word: &str| c.ident().is_some_and(|w| w.eq_ignore_ascii_case(word));
        let last = value.iter().rposition(|c| !c.is_whitespace()).filter(|&i| is(&value[i], "important"));
        let bang = last.and_then(|i| value[..i].iter().rposition(|c| !c.is_whitespace()));
        let bang = bang.filter(|&i| value[i].token() == Some(&Token::Delim('!')));
        if let Some(i) = bang {
            value.truncate(i);
            while value.last().is_some_and(Component::is_whitespace) {
                value.pop();
            }
        }
        if value.iter().any(|c| c.token() == Some(&Token::Delim('!'))) {
            return Err(DataError::plain("a declaration's value cannot have '!' in it but in '!important'"));
        }
        if value.is_empty() && !custom {
            return Err(DataError::plain(format!("the property '{name}' has no value")));
        }
        Ok(Declaration {
            name: name.to_string(),
            value,
            important: bang.is_some(),
            text: None,
            pos: Default::default(),
        })
    }

    /// The value as CSS, without `!important`.
    pub fn value_text(&self) -> String {
        self.text.clone().unwrap_or_else(|| components_to_string(&self.value))
    }
}

impl From<Declaration> for Item {
    fn from(d: Declaration) -> Item {
        Item::Declaration(d)
    }
}

impl From<Rule> for Item {
    fn from(r: Rule) -> Item {
        Item::Rule(r)
    }
}

impl Block {
    /// The property's value that counts here: its last declaration, or the last with `!important` if any has that.
    pub fn get(&self, property: &str) -> Option<&Declaration> {
        let found =
            || self.items.iter().rev().filter_map(|i| if let Item::Declaration(d) = i { Some(d) } else { None });
        let mut found = found().filter(|d| d.is(property)).peekable();
        let last = found.peek().copied();
        found.find(|d| d.important).or(last)
    }

    /// Sets a property ([`Declaration::new`]): in the place of its last declaration, without any others that it had, or else after the
    /// block's declarations.
    pub fn set(&mut self, property: &str, value: &str) -> Result<(), DataError> {
        let new = Declaration::new(property, value)?;
        let is = |i: &Item| matches!(i, Item::Declaration(d) if d.is(property));
        let at = match self.items.iter().rposition(is) {
            Some(last) => {
                let before = self.items[..last].iter().filter(|i| is(i)).count();
                self.items.retain(|i| !is(i));
                last - before
            }
            None => self.items.iter().rposition(|i| matches!(i, Item::Declaration(_))).map_or(0, |i| i + 1),
        };
        self.items.insert(at, new.into());
        Ok(())
    }

    /// Takes a property out. Gives whether it was there.
    pub fn remove(&mut self, property: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| !matches!(i, Item::Declaration(d) if d.is(property)));
        self.items.len() != before
    }
}

impl Rule {
    /// A style rule: its selectors, and its properties with their values ([`Declaration::new`]).
    ///
    /// ```
    /// use brightkiln::web::css::Rule;
    ///
    /// let mut rule = Rule::style("a:hover, a:focus", &[("color", "red")]).unwrap();
    /// rule.set("color", "blue").unwrap();
    /// rule.push(Rule::style("& > img", &[("opacity", "0.8")]).unwrap());
    /// assert_eq!(rule.to_string(), "a:hover, a:focus {\n  color: blue;\n  & > img {\n    opacity: 0.8;\n  }\n}");
    /// assert!(Rule::style("a {} b", &[]).is_err());
    /// ```
    pub fn style(selectors: &str, properties: &[(&str, &str)]) -> Result<Rule, DataError> {
        let prelude = trimmed(selectors)?;
        check(&prelude, false, true, "a selector")?;
        match prelude.first().map(Component::token) {
            None => return Err(DataError::plain("a style rule needs a selector")),
            Some(Some(Token::AtKeyword(name))) => {
                return Err(DataError::plain(format!("'@{name}' starts an at-rule, not a style rule")));
            }
            _ => {}
        }
        // (which reads as a custom property's declaration, and is dropped)
        let mut two = prelude.iter().filter(|c| !c.is_whitespace());
        let custom = two.next().and_then(Component::ident).is_some_and(|n| n.starts_with("--"));
        if custom && two.next().and_then(Component::token) == Some(&Token::Colon) {
            return Err(DataError::plain("a style rule cannot start with '--' and a ':'"));
        }
        let items = properties.iter().map(|(name, value)| Ok(Declaration::new(name, value)?.into()));
        let block = Block { items: items.collect::<Result<_, DataError>>()?, ..Block::default() };
        Ok(Rule { at: None, prelude, block: Some(block), pos: Default::default() })
    }

    /// An at-rule: its name without the `@`, and its conditions. It ends in a `;`, as an `@import` does, until something is put in
    /// its block with [`Rule::push`] or [`Rule::set`].
    ///
    /// ```
    /// use brightkiln::web::css::{quote_string, Rule};
    ///
    /// assert_eq!(Rule::at("import", &quote_string("a.css")).unwrap().to_string(), "@import \"a.css\";");
    /// let mut font = Rule::at("font-face", "").unwrap();
    /// font.set("font-family", "kiln").unwrap();
    /// assert_eq!(font.to_string(), "@font-face {\n  font-family: kiln;\n}");
    /// ```
    pub fn at(name: &str, prelude: &str) -> Result<Rule, DataError> {
        if name.is_empty() {
            return Err(DataError::plain("an at-rule needs a name"));
        }
        let prelude = trimmed(prelude)?;
        check(&prelude, false, true, "an at-rule's prelude")?;
        Ok(Rule { at: Some(name.to_string()), prelude, block: None, pos: Default::default() })
    }

    /// Adds a declaration or a rule at the end of the rule's block.
    pub fn push(&mut self, item: impl Into<Item>) {
        self.block.get_or_insert_with(Block::default).items.push(item.into());
    }

    /// The property's value that counts in this rule ([`Block::get`]).
    pub fn get(&self, property: &str) -> Option<&Declaration> {
        self.block.as_ref()?.get(property)
    }

    /// Sets a property ([`Block::set`]).
    pub fn set(&mut self, property: &str, value: &str) -> Result<(), DataError> {
        if let Some(block) = &mut self.block {
            return block.set(property, value);
        }
        let mut block = Block::default();
        block.set(property, value)?;
        self.block = Some(block);
        Ok(())
    }

    /// What is before the block, as CSS: a style rule's selectors, an at-rule's conditions.
    pub fn prelude_text(&self) -> String {
        components_to_string(&self.prelude)
    }
}

impl StyleSheet {
    /// A sheet with no rules.
    pub fn new() -> StyleSheet {
        StyleSheet::default()
    }

    /// Adds a rule at the end.
    pub fn push(&mut self, rule: Rule) {
        self.rules.push(rule);
    }

    /// The sheet as the text of a `<style>` element. In CSS that is the same as [`to_string`](ToString::to_string), but a
    /// `</style` in one of its strings does not end the element.
    ///
    /// ```
    /// use brightkiln::web::css::{Rule, StyleSheet};
    ///
    /// let mut sheet = StyleSheet::new();
    /// sheet.push(Rule::style("p::after", &[("content", "'</style>'")]).unwrap());
    /// assert_eq!(sheet.to_style_text(), "p::after {\n  content: \"<\\/style>\";\n}\n");
    /// ```
    pub fn to_style_text(&self) -> String {
        let text = self.to_string();
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(i) = rest.find("</") {
            let after = i + 2;
            out.push_str(&rest[..i + 1]);
            // (`\/` is a `/`)
            if rest.as_bytes()[after..].get(..5).is_some_and(|w| w.eq_ignore_ascii_case(b"style")) {
                out.push('\\');
            }
            out.push('/');
            rest = &rest[after..];
        }
        out.push_str(rest);
        out
    }
}
