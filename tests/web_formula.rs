//! Formulas: TeX's notation as MathML, in Markdown too, and what comes through a sanitizer.
#![cfg(feature = "html")]

use brightkiln::data::{Document, Limits, ReadOptions, WriteOptions};
use brightkiln::web::formula::mathml;
use brightkiln::web::markdown::Markdown;
use brightkiln::web::sanitize::Sanitizer;
use std::time::Instant;

#[path = "support/formula_checks.rs"]
mod formula_checks;

/// What is in the `<math>`.
fn inner(tex: &str) -> String {
    let html = mathml(tex, false).unwrap_or_else(|e| panic!("{tex}: {e}"));
    html.strip_prefix("<math>").and_then(|h| h.strip_suffix("</math>")).unwrap().to_string()
}

fn check(cases: &[(&str, &str)]) {
    for (tex, want) in cases {
        assert_eq!(inner(tex), *want, "{tex}");
    }
}

/// The text that is shown.
fn shown(tex: &str) -> String {
    let doc = Document::read_html_fragment(&mathml(tex, true).unwrap(), "div", &ReadOptions::default()).unwrap();
    doc.node(doc.root()).unwrap().text_content()
}

#[test]
fn letters_numbers_and_signs() {
    check(&[
        ("", ""),
        ("x", "<mi>x</mi>"),
        ("12.5x", "<mn>12.5</mn><mi>x</mi>"),
        (".5", "<mn>.5</mn>"),
        ("2.", "<mn>2</mn><mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">.</mo>"),
        ("a+b", "<mi>a</mi><mo>+</mo><mi>b</mi>"),
        ("-1", "<mo form=\"prefix\">−</mo><mn>1</mn>"),
        ("a=-b", "<mi>a</mi><mo>=</mo><mo form=\"prefix\">−</mo><mi>b</mi>"),
        ("a<b", "<mi>a</mi><mo>&lt;</mo><mi>b</mi>"),
        (r"a \leq b ≤ c", "<mi>a</mi><mo>≤</mo><mi>b</mi><mo>≤</mo><mi>c</mi>"),
        (r"\alpha\Omega", "<mi>α</mi><mi mathvariant=\"normal\">Ω</mi>"),
        ("αΩ", "<mi>α</mi><mi mathvariant=\"normal\">Ω</mi>"),
        (r"\nabla f", "<mi mathvariant=\"normal\">∇</mi><mi>f</mi>"),
        ("1{,}000", "<mn>1</mn><mo lspace=\"0\" rspace=\"0\">,</mo><mn>000</mn>"),
        (r"{\stackrel a=}", "<mover><mo>=</mo><mi>a</mi></mover>"),
        (r"a \not= b", "<mi>a</mi><mo>≠</mo><mi>b</mi>"),
        (r"a \not\in b", "<mi>a</mi><mo>∉</mo><mi>b</mi>"),
        (r"\not\propto", "<mo>∝\u{338}</mo>"),
        (r"\%\{\&", "<mtext>%</mtext><mo stretchy=\"false\">{</mo><mtext>&amp;</mtext>"),
        (
            r"a\,b~c",
            "<mi>a</mi><mspace width=\"0.1667em\"></mspace><mi>b</mi><mspace width=\"0.3333em\"></mspace><mi>c</mi>",
        ),
        ("☃", "<mtext>☃</mtext>"),
    ]);
}

#[test]
fn above_and_below() {
    check(&[
        ("x^2", "<msup><mi>x</mi><mn>2</mn></msup>"),
        ("x^12", "<msup><mi>x</mi><mn>1</mn></msup><mn>2</mn>"),
        ("x^{12}", "<msup><mi>x</mi><mn>12</mn></msup>"),
        ("x_i^2", "<msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup>"),
        ("x^2_i", "<msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup>"),
        (
            "f'(x)",
            "<msup><mi>f</mi><mo>′</mo></msup><mo stretchy=\"false\">(</mo><mi>x</mi><mo stretchy=\"false\">)</mo>",
        ),
        ("f''^2", "<msup><mi>f</mi><mrow><mo>″</mo><mn>2</mn></mrow></msup>"),
        ("x^{a+b}", "<msup><mi>x</mi><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow></msup>"),
        ("x^+", "<msup><mi>x</mi><mo lspace=\"0\" rspace=\"0\">+</mo></msup>"),
        ("^2", "<msup><mrow></mrow><mn>2</mn></msup>"),
        (r"\sum_i^n", "<munderover><mo>∑</mo><mi>i</mi><mi>n</mi></munderover>"),
        (r"\sum\nolimits_i", "<msub><mo>∑</mo><mi>i</mi></msub>"),
        (r"\sum\limits_i", "<munder><mo movablelimits=\"false\">∑</mo><mi>i</mi></munder>"),
        (r"\int_0^1", "<msubsup><mo>∫</mo><mn>0</mn><mn>1</mn></msubsup>"),
        (r"\max_x", "<munder><mo movablelimits=\"true\" lspace=\"0\" rspace=\"0\">max</mo><mi>x</mi></munder>"),
        (
            r"2\sin x",
            "<mn>2</mn><mspace width=\"0.1667em\"></mspace><mi>sin</mi><mspace width=\"0.1667em\"></mspace><mi>x</mi>",
        ),
        (
            r"\log_2(x)",
            "<msub><mi>log</mi><mn>2</mn></msub><mo stretchy=\"false\">(</mo><mi>x</mi><mo stretchy=\"false\">)</mo>",
        ),
        (r"\hat x", "<mover accent=\"true\"><mi>x</mi><mo stretchy=\"false\">ˆ</mo></mover>"),
        (
            r"\underbrace{x}_{n}",
            "<munder><munder accentunder=\"true\"><mi>x</mi><mo stretchy=\"true\">⏟</mo></munder><mi>n</mi></munder>",
        ),
        (r"a \overset{!}{=} b", "<mi>a</mi><mover><mo>=</mo><mo lspace=\"0\" rspace=\"0\">!</mo></mover><mi>b</mi>"),
    ]);
}

#[test]
fn fractions_roots_and_brackets() {
    check(&[
        (r"\frac12", "<mfrac><mn>1</mn><mn>2</mn></mfrac>"),
        (r"\sqrt2", "<msqrt><mn>2</mn></msqrt>"),
        (r"\sqrt[n]{x+1}", "<mroot><mrow><mi>x</mi><mo>+</mo><mn>1</mn></mrow><mi>n</mi></mroot>"),
        (r"\sqrt[{]}]{x}", "<mroot><mi>x</mi><mo stretchy=\"false\">]</mo></mroot>"),
        (
            r"\binom nk",
            "<mrow><mo fence=\"true\" stretchy=\"true\" form=\"prefix\">(</mo><mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac>\
             <mo fence=\"true\" stretchy=\"true\" form=\"postfix\">)</mo></mrow>",
        ),
        (
            r"\left. x \right|_0",
            "<msub><mrow><mi>x</mi><mo fence=\"true\" stretchy=\"true\" form=\"postfix\">|</mo></mrow><mn>0</mn></msub>",
        ),
        (r"\left<x\middle|y\right>", "<mrow><mo fence=\"true\" stretchy=\"true\" form=\"prefix\">⟨</mo><mi>x</mi>\
            <mo fence=\"true\" stretchy=\"true\" form=\"infix\">|</mo><mi>y</mi><mo fence=\"true\" stretchy=\"true\" form=\"postfix\">⟩</mo></mrow>"),
        (
            r"\bigl(",
            "<mo minsize=\"1.2em\" maxsize=\"1.2em\" stretchy=\"true\" symmetric=\"true\" form=\"prefix\" fence=\"true\">(</mo>",
        ),
        (r"\hat{\big.}", "<mover accent=\"true\"><mrow></mrow><mo stretchy=\"false\">ˆ</mo></mover>"),
        (r"\displaystyle x", "<mstyle displaystyle=\"true\" scriptlevel=\"0\"><mi>x</mi></mstyle>"),
    ]);
}

#[test]
fn fonts_and_words() {
    check(&[
        (r"\mathbb{R}^n", "<msup><mi>ℝ</mi><mi>n</mi></msup>"),
        (r"\mathbf{Ax}", "<mi>𝐀𝐱</mi>"),
        (r"\mathrm{d}x", "<mi mathvariant=\"normal\">d</mi><mi>x</mi>"),
        (r"\mathrm{abc}", "<mi>abc</mi>"),
        (r"\boldsymbol\alpha", "<mi>𝜶</mi>"),
        (r"\mathbf{12}", "<mn>𝟏𝟐</mn>"),
        (r"\text{if } x", "<mtext>if\u{A0}</mtext><mi>x</mi>"),
        (r"\textbf{a 5\%}", "<mtext>𝐚\u{A0}𝟓%</mtext>"),
        (r"\operatorname{rank}A", "<mi>rank</mi><mspace width=\"0.1667em\"></mspace><mi>A</mi>"),
    ]);
    // Each is what Unicode says it is: Python's `unicodedata.normalize("NFKC", ...)` was asked for these.
    let rows = [
        (r"\mathcal{ABEFHILMRZego}", "𝒜ℬℰℱℋℐℒℳℛ𝒵ℯℊℴ"),
        (r"\mathfrak{ACHIRZaz}", "𝔄ℭℌℑℜℨ𝔞𝔷"),
        (r"\mathbb{ACHNPQRZk1}", "𝔸ℂℍℕℙℚℝℤ𝕜𝟙"),
        (r"\mathsf{Az0}", "𝖠𝗓𝟢"),
        (r"\mathtt{Az0}", "𝙰𝚣𝟶"),
        (r"\mathit{Ahz\Gamma\omega}", "𝐴ℎ𝑧𝛤𝜔"),
        (r"\mathbf{Az0\Gamma\omega\epsilon\vartheta\varkappa\phi\varrho\varpi}", "𝐀𝐳𝟎𝚪𝛚𝛜𝛝𝛞𝛟𝛠𝛡"),
        (r"\bm{Az0\Gamma\omega}", "𝑨𝒛𝟎𝜞𝝎"),
    ];
    for (tex, want) in rows {
        assert_eq!(shown(tex), want, "{tex}");
    }
}

#[test]
fn tables() {
    let m = inner(r"\begin{pmatrix} a & b \\ c & d \\ \end{pmatrix}");
    assert!(m.contains("<mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr><mtr>"), "{m}");
    assert_eq!(m.matches("<mtr>").count(), 2);
    let e = inner(r"\begin{aligned} x &= 1 \\[2pt] &- 2 \end{aligned}");
    assert!(e.contains("<mtd style=\"text-align: left; padding-left: 0\"><mo form=\"infix\">−</mo>"), "{e}");
    assert_eq!(shown(r"\begin{aligned} x \\ [a] \end{aligned}"), "x[a]");
    let c = inner(r"|x| = \begin{cases} x & x \ge 0 \\ -x & \text{otherwise} \end{cases}");
    assert_eq!(c.matches("<mtd style=\"text-align: left\">").count(), 4, "{c}");
    let a = inner(r"\begin{array}{l c r} 1 & 2 & 3 \end{array}");
    assert!(a.contains(
        "<mtd style=\"text-align: left\"><mn>1</mn></mtd><mtd><mn>2</mn></mtd><mtd style=\"text-align: right; text-align: -webkit-right\">"
    ));
    assert_eq!(inner(r"\sum_{\substack{i\\j}}").matches("<mtr>").count(), 2);
    assert_eq!(inner(r"\begin{matrix}\end{matrix}"), "<mtable></mtable>");
}

#[test]
fn what_is_wrong_is_told() {
    let cases = [
        (r"\foo", r"the command \foo is not known here", 1),
        ("a}", "a '}' has no '{' before it", 2),
        ("{a", "a '{' is never closed", 1),
        ("a & b", "'&' is for the cells of a table such as aligned or matrix", 3),
        (r"a \\ b", r"'\\' is for the rows of a table such as aligned or matrix", 3),
        ("x^", "'^' needs something after it", 3),
        ("x^^2", "'^' needs something after it", 3),
        ("x^a^b", "a second '^': write {a^b}^c or a^{b^c}", 4),
        (r"\frac{1}", r"\frac needs something after it", 9),
        (r"\left( x", r"a \left has no \right after it", 1),
        (r"\left( {x \right)", "a \\right has no \\left before it", 11),
        (r"x \right)", r"a \right has no \left before it", 3),
        (r"\left x", r"\left needs a bracket after it, or a '.' for none", 7),
        (r"\sqrt[3{x}", "a '[' is never closed", 6),
        (r"\begin{pmatrix} 1", r"\begin{pmatrix} has no \end", 1),
        (r"\begin{pmatrix} 1 \end{bmatrix}", r"\begin{pmatrix} ends with \end{bmatrix}", 19),
        (r"\begin{tikz}\end{tikz}", "the table 'tikz' is not known here", 1),
        (r"\begin{array}{l|r}\end{array}", "an array needs its columns, each l, c or r, as in {lcr}", 14),
        (r"\begin", r"the name of a table is missing, as in \begin{matrix}", 7),
        ("50%", r"a '%' is written '\%'", 3),
        ("a$", r"a '$' in a formula is written '\$'", 2),
        (r"\text{a $b$}", r"a '$' in words is written '\$'", 9),
        (r"\text{\alpha}", r"the command \alpha cannot be in \text", 7),
        (r"\text a", r"\text needs a '{' after it", 7),
        (r"\not a", r"\not needs a relation after it, such as \in", 6),
        (r"x\limits", r"\limits is for a sum, an integral or the like", 2),
        ("\\", r"a '\' needs a command after it", 1),
        ("a\u{1}", "a control character cannot be in a formula", 2),
    ];
    for (tex, message, column) in cases {
        let e = mathml(tex, false).unwrap_err();
        assert_eq!((e.message.as_str(), e.column, e.line), (message, column, 1), "{tex}");
    }
    let e = mathml("α\nβ + \\x", false).unwrap_err();
    assert_eq!((e.line, e.column, e.offset), (2, 5, 8));
}

#[test]
fn deep_and_long_ones() {
    for (open, close) in [("{", "}"), (r"\sqrt{", "}"), (r"\left(", r"\right)"), ("x^{", "}"), (r"\displaystyle ", "")]
    {
        let nested = |n: usize| mathml(&format!("{}x{}", open.repeat(n), close.repeat(n)), false);
        assert!(nested(20).is_ok(), "{open}");
        assert_eq!(nested(100_000).unwrap_err().message, "a formula nests at most 50 deep", "{open}");
    }
    for start in [r"\sqrt", r"\hat", r"\frac", r"\mathbf", r"\not", r"\begin{matrix}", r"\substack{", "x_", r"\sqrt["] {
        assert!(mathml(&start.repeat(100_000), false).is_err(), "{start}");
    }
    let start = Instant::now();
    for part in ["x", "+", "\\alpha ", "☃", "x^2", "'", "\\sum_i", "{x}", "\\!", "\\text{a}", "≤"] {
        mathml(&part.repeat(200_000), true).unwrap();
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

/// What formulas need comes through a sanitizer, if it lets MathML through at all.
#[test]
fn a_sanitizer_keeps_formulas() {
    let all = r"\mathrm d \binom{n}{k} \begin{aligned} a &= b & c &= d \end{aligned} \begin{array}{lr} 1 & 2 \end{array}
        \left( \frac{1}{2} \right) \bigl| \hat{x} \underline{x} \phantom{x} \hphantom{x} \, \sum\limits_i \displaystyle \pmod 3
        \begin{smallmatrix} 1 \end{smallmatrix} \xrightarrow[a]{b}";
    let plain = Markdown::new().formulas(true);
    let clean = plain.clone().sanitize(Sanitizer::new());
    for text in [format!("$${all}$$"), format!("so $\\oops$, ${all}$"), "```math\n\\sqrt2\n```".to_string()] {
        let html = plain.to_html(&text).unwrap();
        assert!(html.contains("<math"), "{html}");
        let read = |html: &str| {
            let doc = Document::read_html_fragment(html, "div", &ReadOptions::default()).unwrap();
            doc.to_html(doc.root(), &WriteOptions::default()).unwrap()
        };
        assert_eq!(read(&clean.to_html(&text).unwrap()), read(&html));
    }
    // Nothing else gets through with them.
    let text =
        "$x$ <p style='text-align: left'>a</p><math><mi mathvariant=bold>a</mi><mtd style='color: red'>b</mtd></math>";
    let html = clean.to_html(text).unwrap();
    assert!(!html.contains("style") && !html.contains("bold"), "{html}");
    let none = plain.sanitize(Sanitizer::new().remove_element("math math")).to_html("a $x$").unwrap();
    assert_eq!(none, "<p>a </p>\n");
}

#[test]
fn in_markdown() {
    let md = Markdown::new().formulas(true);
    let m = |x: &str| format!("<math><mi>{x}</mi></math>");
    let d = |x: &str| format!("<math display=\"block\"><mi>{x}</mi></math>");
    let cases = [
        ("$x$".to_string(), format!("<p>{}</p>\n", m("x"))),
        ("the $n$th, ($x$)".to_string(), format!("<p>the {}th, ({})</p>\n", m("n"), m("x"))),
        // What is money
        ("$5 and $6".into(), "<p>$5 and $6</p>\n".into()),
        ("$5-$10, US$5, a$b$".into(), "<p>$5-$10, US$5, a$b$</p>\n".into()),
        ("$ x$ $x $ \\$x$ $".into(), "<p>$ x$ $x $ $x$ $</p>\n".into()),
        ("`$x$`".into(), "<p><code>$x$</code></p>\n".into()),
        ("$$$x$$$".into(), "<p>$$$x$$$</p>\n".into()),
        // Marks in it are no marks
        ("$a_b$ and $c_d$ *e*".into(), "<p><math><msub><mi>a</mi><mi>b</mi></msub></math> and <math><msub><mi>c</mi><mi>d</mi></msub></math> <em>e</em></p>\n".into()),
        ("*$x$*".into(), format!("<p><em>{}</em></p>\n", m("x"))),
        ("[$x$](a)".into(), format!("<p><a href=\"a\">{}</a></p>\n", m("x"))),
        (r"$\$$".into(), "<p><math><mtext>$</mtext></math></p>\n".into()),
        // On lines of their own
        ("$$x$$".into(), d("x") + "\n"),
        ("$$\nx\n$$".into(), d("x") + "\n"),
        ("a\n$$ x\n$$\nb".into(), format!("<p>a</p>\n{}\n<p>b</p>\n", d("x"))),
        ("$$\nx\n- y\n= z\n$$".into(), format!("{}\n", md.to_html("$$x - y = z$$").unwrap().trim_end())),
        ("> $$\n> x\n> $$\n\n- $$x$$".into(), format!("<blockquote>\n{0}\n</blockquote>\n<ul>\n<li>\n{0}\n</li>\n</ul>\n", d("x"))),
        ("```math\nx\n```".into(), d("x") + "\n"),
        // ... or in the middle of one
        ("a $$x$$ b".into(), format!("<p>a {} b</p>\n", d("x"))),
        ("$$x$$ b".into(), format!("<p>{} b</p>\n", d("x"))),
        ("$$\nx\n$$ b".into(), format!("<p>{} b</p>\n", d("x"))),
        ("a $$\nx\n$$\nb".into(), format!("<p>a {}\nb</p>\n", d("x"))),
        // Those with no end
        ("$$".into(), "<p>$$</p>\n".into()),
        ("$$\n$$".into(), "<p>$$\n$$</p>\n".into()),
        ("$$\n\n$$".into(), "<p>$$</p>\n<p>$$</p>\n".into()),
        ("$$ x\n*y*\n\nz".into(), "<p>$$ x\n<em>y</em></p>\n<p>z</p>\n".into()),
        ("> $$\nx".into(), "<blockquote>\n<p>$$</p>\n</blockquote>\n<p>x</p>\n".into()),
        ("$x".into(), "<p>$x</p>\n".into()),
        (
            "| $x$ |\n|---|\n| $a\\|b$ |".into(),
            format!("<table>\n<thead>\n<tr>\n<th>{}</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td><math><mi>a</mi><mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">|</mo><mi>b</mi></math></td>\n</tr>\n</tbody>\n</table>\n", m("x")),
        ),
        (
            "a $\\oops <$".into(),
            "<p>a <math><merror title=\"the command \\oops is not known here\"><mtext>$\\oops &lt;$</mtext></merror></math></p>\n".into(),
        ),
    ];
    for (text, want) in cases {
        assert_eq!(md.to_html(&text).unwrap(), want, "{text}");
        assert!(!Markdown::new().to_html(&text).unwrap().contains("<math"), "{text}");
    }
    let md = md.heading_ids(true);
    assert!(md.to_html("# The $x$ axis").unwrap().starts_with("<h1 id=\"the-x-axis\">The <math>"));
    let few = md.clone().limits(Limits { max_nodes: 50, ..Limits::default() });
    assert!(few.to_html(&format!("${}$", "x".repeat(100))).is_err());
}

#[test]
fn hostile_texts_are_quick() {
    let md = Markdown::new().formulas(true);
    let n = 200_000;
    let start = Instant::now();
    let texts = [
        "$".repeat(n),
        "$ ".repeat(n),
        "$a ".repeat(n),
        "$$a ".repeat(n),
        "$$\n".repeat(n),
        "$$a\n".repeat(n),
        "a $$b\n".to_string() + &"$$x$$\n".repeat(n),
        "a $$b\n".to_string() + &"$$x$$ y\n".repeat(n),
        "\\$a$ ".repeat(n),
        "$a\\".repeat(n),
        "$\\x$".repeat(n),
        format!("{}$$\nx\n$$", "> ".repeat(90)),
    ];
    for text in texts {
        md.to_html(&text).unwrap();
    }
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// Random rows of parts and random texts (`BK_FORMULAS` says how many).
#[test]
fn any_formula_is_whole_or_an_error() {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let many = number("BK_FORMULAS").unwrap_or(3000);
    let mut state = number("BK_SEED").unwrap_or(7);
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        ((z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB) >> 33) as usize
    };
    let mut good = 0;
    for _ in 0..many {
        let len = 1 + next() % 12;
        let bytes: Vec<u8> = (0..=len).map(|_| (next() % 256) as u8).collect();
        good += u64::from(formula_checks::check(&formula_checks::formula(&bytes)));
    }
    assert!(good > many / 50, "{good} of {many} can be read");
}
