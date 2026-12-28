//! Selectors written back, as CSSOM has them.

use super::super::write::{ident, string};
use super::*;
use std::fmt::{self, Write};

/// The selectors as CSS: with one space around `>`, `+` and `~` and after commas, and values in double quotes.
impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        list(&self.list, false, &mut out);
        f.write_str(&out)
    }
}

fn list(l: &List, relative: bool, out: &mut String) {
    for (i, arg) in l.args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match arg {
            Ok(c) => complex(c, relative, out),
            Err(text) => out.push_str(text),
        }
    }
}

fn complex(c: &Complex, relative: bool, out: &mut String) {
    for (i, (how, part)) in c.parts.iter().enumerate() {
        let first = i == 0;
        if !first || relative && *how != Combinator::Descendant {
            if !first {
                out.push(' ');
            }
            out.push_str(match how {
                Combinator::Descendant => "",
                Combinator::Child => "> ",
                Combinator::Next => "+ ",
                Combinator::Later => "~ ",
            });
        }
        compound(part, out);
    }
}

fn space(s: &Space, element: bool, out: &mut String) {
    match s {
        // `*|a` is `a`, but for attributes, which are in no namespace if nothing else is said.
        Space::Any if element => {}
        Space::Any => out.push_str("*|"),
        Space::None if element => out.push('|'),
        Space::None | Space::Is(None, _) => {}
        Space::Is(Some(prefix), _) => {
            ident(prefix, out);
            out.push('|');
        }
    }
}

fn compound(c: &Compound, out: &mut String) {
    if let Some(t) = &c.kind {
        // A `*` that says nothing is left out before something that does.
        if t.name.is_some() || t.space != Space::Any || c.simples.is_empty() {
            space(&t.space, true, out);
            match &t.name {
                Some(name) => ident(&name.text, out),
                None => out.push('*'),
            }
        }
    }
    c.simples.iter().for_each(|s| simple(s, out));
}

fn attribute(a: &AttrTest, out: &mut String) {
    out.push('[');
    space(&a.space, false, out);
    ident(&a.name.text, out);
    if let Some((op, value)) = &a.test {
        out.push_str(match op {
            Operator::Equals => "=",
            Operator::Word => "~=",
            Operator::Dash => "|=",
            Operator::Start => "^=",
            Operator::End => "$=",
            Operator::Part => "*=",
        });
        string(value, out);
    }
    out.push_str(match a.case {
        Case::Usual => "]",
        Case::Ignore => " i]",
        Case::Exact => " s]",
    });
}

fn simple(s: &Simple, out: &mut String) {
    let in_list = |name: &str, l: &List, out: &mut String| {
        out.push_str(name);
        list(l, name == ":has(", out);
        out.push(')');
    };
    match s {
        Simple::Id(name) => {
            out.push('#');
            ident(name, out);
        }
        Simple::Class(name) => {
            out.push('.');
            ident(name, out);
        }
        Simple::Attr(a) => attribute(a, out),
        Simple::State(state) => {
            out.push(':');
            out.push_str(STATES.iter().find(|s| s.1 == *state).map_or("", |s| s.0));
        }
        Simple::Is(l, true) => in_list(":is(", l, out),
        Simple::Is(l, false) => in_list(":where(", l, out),
        Simple::Not(l) => in_list(":not(", l, out),
        Simple::Has(l) => in_list(":has(", l, out),
        Simple::Only(of) => out.push_str(if *of == Of::SameType { ":only-of-type" } else { ":only-child" }),
        Simple::Nth { nth, of, name, .. } => {
            out.push(':');
            out.push_str(name);
            if name.starts_with("nth") {
                _ = write!(out, "({nth}");
                if let Of::List(l) = of {
                    out.push_str(" of ");
                    list(l, false, out);
                }
                out.push(')');
            }
        }
        Simple::Lang(ranges) => {
            out.push_str(":lang(");
            for (i, (range, quoted)) in ranges.iter().enumerate() {
                out.push_str(if i > 0 { ", " } else { "" });
                (if *quoted { string } else { ident })(range, out);
            }
            out.push(')');
        }
        Simple::Dir(dir) => {
            out.push_str(":dir(");
            ident(dir, out);
            out.push(')');
        }
        Simple::Heading(levels) => {
            let levels: Vec<String> = levels.iter().map(i32::to_string).collect();
            _ = write!(out, ":heading({})", levels.join(", "));
        }
        Simple::Nesting => out.push('&'),
        Simple::Never { name, element, args } => {
            out.push_str(if *element { "::" } else { ":" });
            ident(name, out);
            match args {
                NeverArgs::None => {}
                NeverArgs::Names(names) => {
                    for (i, n) in names.iter().enumerate() {
                        out.push(if i == 0 { '(' } else { ' ' });
                        if n == "*" {
                            out.push('*')
                        } else {
                            ident(n, out)
                        }
                    }
                    out.push(')');
                }
                NeverArgs::Selector(c) => {
                    out.push('(');
                    compound(c, out);
                    out.push(')');
                }
            }
        }
    }
}
