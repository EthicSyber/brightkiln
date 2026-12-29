//! The elements that HTML's rules name, what the rules ask of each, and the spellings SVG and MathML get back.

use super::super::HtmlNamespace;

macro_rules! tags {
    ($($tag:ident $name:literal,)*) => {
        /// An element's name, if the rules mention it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Tag {
            $($tag,)*
            Other,
        }

        /// The names in lower case, sorted.
        static TAGS: &[(&str, Tag)] = &[$(($name, Tag::$tag),)*];
    };
}

tags! {
    A "a",
    Address "address",
    AnnotationXml "annotation-xml",
    Applet "applet",
    Area "area",
    Article "article",
    Aside "aside",
    B "b",
    Base "base",
    Basefont "basefont",
    Bgsound "bgsound",
    Big "big",
    Blockquote "blockquote",
    Body "body",
    Br "br",
    Button "button",
    Caption "caption",
    Center "center",
    Code "code",
    Col "col",
    Colgroup "colgroup",
    Dd "dd",
    Desc "desc",
    Details "details",
    Dialog "dialog",
    Dir "dir",
    Div "div",
    Dl "dl",
    Dt "dt",
    Em "em",
    Embed "embed",
    Fieldset "fieldset",
    Figcaption "figcaption",
    Figure "figure",
    Font "font",
    Footer "footer",
    ForeignObject "foreignobject",
    Form "form",
    Frame "frame",
    Frameset "frameset",
    H1 "h1",
    H2 "h2",
    H3 "h3",
    H4 "h4",
    H5 "h5",
    H6 "h6",
    Head "head",
    Header "header",
    Hgroup "hgroup",
    Hr "hr",
    Html "html",
    I "i",
    Iframe "iframe",
    Image "image",
    Img "img",
    Input "input",
    Keygen "keygen",
    Li "li",
    Link "link",
    Listing "listing",
    Main "main",
    Malignmark "malignmark",
    Marquee "marquee",
    Math "math",
    Menu "menu",
    Meta "meta",
    Mglyph "mglyph",
    Mi "mi",
    Mn "mn",
    Mo "mo",
    Ms "ms",
    Mtext "mtext",
    Nav "nav",
    Nobr "nobr",
    Noembed "noembed",
    Noframes "noframes",
    Noscript "noscript",
    Object "object",
    Ol "ol",
    Optgroup "optgroup",
    Opt "option",
    P "p",
    Param "param",
    Plaintext "plaintext",
    Pre "pre",
    Rb "rb",
    Rp "rp",
    Rt "rt",
    Rtc "rtc",
    Ruby "ruby",
    S "s",
    Script "script",
    Search "search",
    Section "section",
    Select "select",
    Small "small",
    Source "source",
    Span "span",
    Strike "strike",
    Strong "strong",
    Style "style",
    Sub "sub",
    Summary "summary",
    Sup "sup",
    Svg "svg",
    Table "table",
    Tbody "tbody",
    Td "td",
    Template "template",
    Textarea "textarea",
    Tfoot "tfoot",
    Th "th",
    Thead "thead",
    Title "title",
    Tr "tr",
    Track "track",
    Tt "tt",
    U "u",
    Ul "ul",
    Var "var",
    Wbr "wbr",
    Xmp "xmp",
}

/// How many different tags there are.
pub(super) const TAG_COUNT: usize = Tag::Other as usize + 1;

impl Tag {
    /// The tag with a name that is in lower case.
    pub(super) fn of(name: &str) -> Tag {
        TAGS.binary_search_by(|t| t.0.cmp(name)).map_or(Tag::Other, |i| TAGS[i].1)
    }

    pub(super) fn is_heading(self) -> bool {
        matches!(self, Tag::H1 | Tag::H2 | Tag::H3 | Tag::H4 | Tag::H5 | Tag::H6)
    }

    /// An element with no end tag, as the serializer has them. Of HTML's own elements only.
    pub(super) fn is_void(self) -> bool {
        use Tag::*;
        matches!(
            self,
            Area | Base
                | Basefont
                | Bgsound
                | Br
                | Col
                | Embed
                | Frame
                | Hr
                | Img
                | Input
                | Keygen
                | Link
                | Meta
                | Param
                | Source
                | Track
                | Wbr
        )
    }

    /// An element whose text is written as it is, if [`scripting`](super::HtmlOptions::scripting) is this.
    pub(super) fn holds_raw_text(self, scripting: bool) -> bool {
        use Tag::*;
        matches!(self, Style | Script | Xmp | Iframe | Noembed | Noframes | Plaintext)
            || (self == Noscript && scripting)
    }

    /// Whether a line end right after its start tag is left out.
    pub(super) fn skips_line(self) -> bool {
        matches!(self, Tag::Pre | Tag::Textarea | Tag::Listing)
    }
}

/// What the rules ask of an element, as bits.
pub(super) mod is {
    /// The standard's "special" elements.
    pub(in super::super) const SPECIAL: u8 = 1;
    /// Ends each kind of scope but the table's.
    pub(in super::super) const SCOPE: u8 = 2;
    /// Ends the list item scope too.
    pub(in super::super) const LIST_SCOPE: u8 = 4;
    /// Ends the button scope too.
    pub(in super::super) const BUTTON_SCOPE: u8 = 8;
    /// Ends the table scope.
    pub(in super::super) const TABLE_SCOPE: u8 = 16;
    /// An HTML integration point.
    pub(in super::super) const HTML_POINT: u8 = 32;
    /// A MathML text integration point.
    pub(in super::super) const TEXT_POINT: u8 = 64;
}

/// The bits of an element. `holds_html`: a MathML `annotation-xml` that says it holds HTML.
pub(super) fn bits(space: HtmlNamespace, tag: Tag, holds_html: bool) -> u8 {
    use Tag::*;
    match (space, tag) {
        (HtmlNamespace::Html, _) => match tag {
            Html | Table | Template => is::SPECIAL | is::SCOPE | is::TABLE_SCOPE,
            Applet | Caption | Td | Th | Marquee | Object | Select => is::SPECIAL | is::SCOPE,
            Ol | Ul => is::SPECIAL | is::LIST_SCOPE,
            Button => is::SPECIAL | is::BUTTON_SCOPE,
            Address | Area | Article | Aside | Base | Basefont | Bgsound | Blockquote | Body | Br | Center | Col
            | Colgroup | Dd | Details | Dir | Div | Dl | Dt | Embed | Fieldset | Figcaption | Figure | Footer
            | Form | Frame | Frameset | H1 | H2 | H3 | H4 | H5 | H6 | Head | Header | Hgroup | Hr | Iframe | Img
            | Input | Keygen | Li | Link | Listing | Main | Menu | Meta | Nav | Noembed | Noframes | Noscript | P
            | Param | Plaintext | Pre | Script | Search | Section | Source | Style | Summary | Tbody | Textarea
            | Tfoot | Thead | Title | Tr | Track | Wbr | Xmp => is::SPECIAL,
            _ => 0,
        },
        (HtmlNamespace::MathMl, Mi | Mo | Mn | Ms | Mtext) => is::SPECIAL | is::SCOPE | is::TEXT_POINT,
        (HtmlNamespace::MathMl, AnnotationXml) if holds_html => is::SPECIAL | is::SCOPE | is::HTML_POINT,
        (HtmlNamespace::MathMl, AnnotationXml) => is::SPECIAL | is::SCOPE,
        (HtmlNamespace::Svg, ForeignObject | Desc | Title) => is::SPECIAL | is::SCOPE | is::HTML_POINT,
        _ => 0,
    }
}

/// SVG's element names with capitals, in the order of their lower case.
static SVG_ELEMENTS: [&str; 37] = [
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "animateMotion",
    "animateTransform",
    "clipPath",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "foreignObject",
    "glyphRef",
    "linearGradient",
    "radialGradient",
    "textPath",
];

/// SVG's attribute names with capitals, in the order of their lower case.
static SVG_ATTRS: [&str; 58] = [
    "attributeName",
    "attributeType",
    "baseFrequency",
    "baseProfile",
    "calcMode",
    "clipPathUnits",
    "diffuseConstant",
    "edgeMode",
    "filterUnits",
    "glyphRef",
    "gradientTransform",
    "gradientUnits",
    "kernelMatrix",
    "kernelUnitLength",
    "keyPoints",
    "keySplines",
    "keyTimes",
    "lengthAdjust",
    "limitingConeAngle",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "maskContentUnits",
    "maskUnits",
    "numOctaves",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "refX",
    "refY",
    "repeatCount",
    "repeatDur",
    "requiredExtensions",
    "requiredFeatures",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "surfaceScale",
    "systemLanguage",
    "tableValues",
    "targetX",
    "targetY",
    "textLength",
    "viewBox",
    "viewTarget",
    "xChannelSelector",
    "yChannelSelector",
    "zoomAndPan",
];

fn spelled(names: &[&'static str], name: &str) -> Option<&'static str> {
    let lower = |n: &str| n.bytes().map(|b| b.to_ascii_lowercase()).cmp(name.bytes());
    names.binary_search_by(|n| lower(n)).ok().map(|i| names[i])
}

/// The spelling of an SVG or MathML element whose name was put in lower case, if it has capitals.
pub(super) fn element_spelling(space: HtmlNamespace, name: &str) -> Option<&'static str> {
    (space == HtmlNamespace::Svg).then(|| spelled(&SVG_ELEMENTS, name)).flatten()
}

/// The same for an attribute.
pub(super) fn attr_spelling(space: HtmlNamespace, name: &str) -> Option<&'static str> {
    match space {
        HtmlNamespace::Html => None,
        HtmlNamespace::Svg => spelled(&SVG_ATTRS, name),
        HtmlNamespace::MathMl => (name == "definitionurl").then_some("definitionURL"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_sorted() {
        assert!(TAGS.is_sorted_by(|a, b| a.0 < b.0));
        for names in [&SVG_ELEMENTS[..], &SVG_ATTRS] {
            assert!(names.is_sorted_by(|a, b| a.to_ascii_lowercase() < b.to_ascii_lowercase()));
        }
        assert_eq!(element_spelling(HtmlNamespace::Svg, "foreignobject"), Some("foreignObject"));
        assert_eq!(element_spelling(HtmlNamespace::MathMl, "foreignobject"), None);
        assert_eq!(attr_spelling(HtmlNamespace::Svg, "viewbox"), Some("viewBox"));
    }
}
