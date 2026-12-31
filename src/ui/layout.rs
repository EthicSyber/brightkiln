//! The two layout passes: measure (each shown widget's fit size, children before parents) and arrange (each
//! container places its children, parents before children), then the physical rectangles and the drawing order.

use super::panels::{Part, PartKind, TAB_GAP};
use super::{intersect, Align, Content, Node, Size, Ui, WidgetId, ROOT};
use crate::surface::Rect;

type Nodes = Vec<Option<Node>>;

fn get(nodes: &Nodes, id: WidgetId) -> &Node {
    nodes[id.0 as usize - 1].as_ref().expect("the tree holds live widgets")
}

fn get_mut(nodes: &mut Nodes, id: WidgetId) -> &mut Node {
    nodes[id.0 as usize - 1].as_mut().expect("the tree holds live widgets")
}

/// `v` limited to `min..=max`; the minimum wins if they cross.
fn clamp_mm(v: f32, min: f32, max: f32) -> f32 {
    v.min(max).max(min)
}

/// The shown children of a node (of tabs, just the selected page).
fn kids(nodes: &Nodes, id: WidgetId) -> Vec<WidgetId> {
    let n = get(nodes, id);
    // Menus are never laid out in their parent (they show only while open, as popups).
    let visible = n
        .children
        .iter()
        .copied()
        .filter(|&c| get(nodes, c).visible && !matches!(get(nodes, c).content, Content::Menu(_)));
    match &n.content {
        Content::Tabs(t) => visible.filter(|&c| Some(c) == t.selected).collect(),
        Content::MenuBar(_) | Content::Menu(_) => Vec::new(),
        _ => visible.collect(),
    }
}

/// The logical rectangle (x0, y0, x1, y1) in physical pixels, every edge rounded.
pub(super) fn prect(scale: f32, r: [f32; 4]) -> Rect {
    let px = |v: f32| (v * scale).round().clamp(-1e9, 1e9) as i32;
    let (x0, y0, x1, y1) = (px(r[0]), px(r[1]), px(r[2]), px(r[3]));
    Rect { x: x0, y: y0, w: (x1 as i64 - x0 as i64).max(0) as i32, h: (y1 as i64 - y0 as i64).max(0) as i32 }
}

/// Point every tabs' selection at a shown page (the first one, if the selected page went away or is hidden).
fn fix_tabs(nodes: &mut Nodes) {
    for i in 0..nodes.len() {
        let Some(Node { content: Content::Tabs(t), children, .. }) = &nodes[i] else { continue };
        let shown = |c: &WidgetId| get(nodes, *c).visible;
        let sel =
            t.selected.filter(|s| children.contains(s) && shown(s)).or_else(|| children.iter().copied().find(shown));
        if let Some(Node { content: Content::Tabs(t), .. }) = &mut nodes[i] {
            t.selected = sel;
        }
    }
}

/// Shown widgets, parents before children, in drawing order (no recursion, so deep trees are fine).
/// Open dialogs follow the tree, bottom first, each with its subtree.
fn preorder(nodes: &Nodes, dialogs: &[WidgetId]) -> Vec<WidgetId> {
    let mut out = Vec::new();
    let roots = std::iter::once(ROOT).chain(dialogs.iter().copied().filter(|&d| get(nodes, d).visible));
    for top in roots {
        let mut stack = vec![top];
        while let Some(id) = stack.pop() {
            out.push(id);
            stack.extend(kids(nodes, id).into_iter().rev());
        }
    }
    out
}

pub(super) fn run(ui: &mut Ui) {
    for n in ui.nodes.iter_mut().flatten() {
        n.shown = false;
        n.parts.clear();
    }
    fix_tabs(&mut ui.nodes);
    let dialogs = ui.dialogs();
    let order = preorder(&ui.nodes, &dialogs);
    passes(ui, &order);
    // Height for width: labels that wrap at the width they were given are measured again at it, and if any height
    // changed, measured and arranged once more (once: what still changes waits for the next layout).
    if super::label::given_widths(ui, &order) {
        passes(ui, &order);
    }
    let s = ui.scale;
    // Physical rectangles: every edge rounded, so widgets that share a logical edge share a physical one.
    let view =
        Rect { x: 0, y: 0, w: ui.viewport.0.min(i32::MAX as u32) as i32, h: ui.viewport.1.min(i32::MAX as u32) as i32 };
    for &id in &order {
        let n = get_mut(&mut ui.nodes, id);
        n.rect = prect(s, n.lrect);
        n.shown = true;
        n.child_clip = match &n.content {
            Content::Scroll(sc) => prect(s, sc.view),
            _ => n.rect,
        };
        let clip = match n.parent {
            None => view,
            Some(p) => {
                let p = get(&ui.nodes, p);
                intersect(p.clip, p.child_clip)
            }
        };
        get_mut(&mut ui.nodes, id).clip = clip;
    }
    ui.order = order;
    ui.layout_popups();
}

/// Measure (bottom-up), then arrange (top-down).
fn passes(ui: &mut Ui, order: &[WidgetId]) {
    for &id in order.iter().rev() {
        measure(ui, id);
    }
    let s = ui.scale;
    let root = get_mut(&mut ui.nodes, ROOT);
    root.lrect = [0.0, 0.0, ui.viewport.0 as f32 / s, ui.viewport.1 as f32 / s];
    for &id in order {
        if matches!(get(&ui.nodes, id).content, Content::Dialog(_)) {
            let r = ui.dialog_place(id);
            get_mut(&mut ui.nodes, id).lrect = r;
        }
        arrange(ui, id);
    }
}

/// The padding a node uses.
pub(super) fn padding(ui: &Ui, n: &Node) -> super::Edges {
    n.props.padding.unwrap_or_else(|| n.style.unwrap_or(*ui.theme.for_kind(n.content.kind())).padding)
}

/// Fit sizes (with margins) of a grid's columns and rows, from its shown children.
fn grid_fits(nodes: &Nodes, cols: usize, ks: &[WidgetId]) -> (Vec<f32>, Vec<f32>) {
    let mut col_fit = vec![0.0f32; cols];
    let mut row_fit = vec![0.0f32; ks.len().div_ceil(cols)];
    for (i, &k) in ks.iter().enumerate() {
        let c = get(nodes, k);
        col_fit[i % cols] = col_fit[i % cols].max(c.fit[0] + c.props.margin.sum(0));
        row_fit[i / cols] = row_fit[i / cols].max(c.fit[1] + c.props.margin.sum(1));
    }
    (col_fit, row_fit)
}

fn gaps(gap: f32, n: usize) -> f32 {
    gap * n.saturating_sub(1) as f32
}

fn measure(ui: &mut Ui, id: WidgetId) {
    let tabs = matches!(get(&ui.nodes, id).content, Content::Tabs(_)).then(|| tab_headers(ui, id));
    let title = matches!(get(&ui.nodes, id).content, Content::Float(_)).then(|| ui.float_title_h(id));
    let bar = matches!(get(&ui.nodes, id).content, Content::MenuBar(_)).then(|| ui.menu_bar_measure(id));
    let dialog = matches!(get(&ui.nodes, id).content, Content::Dialog(_)).then(|| ui.dialog_measure(id));
    let view = match &get(&ui.nodes, id).content {
        Content::View(_) => {
            let size = get(&ui.nodes, id).props.size;
            Some(ui.view_measure(id, [0, 1].map(|a| matches!(size[a], Size::Fill(_)))))
        }
        _ => None,
    };
    let label = super::label::content_size(ui, id);
    let n = get(&ui.nodes, id);
    let pad = padding(ui, n);
    let ks = kids(&ui.nodes, id);
    let gap = n.props.gap;
    let outer = |k: WidgetId, a: usize| {
        let c = get(&ui.nodes, k);
        c.fit[a] + c.props.margin.sum(a)
    };
    let fill = [0, 1].map(|a| matches!(n.props.size[a], Size::Fill(_)));
    // Along a Fill axis, splits, tabs and scroll boxes ask only for their children's minimum sizes.
    let want = |k: WidgetId, a: usize| {
        let c = get(&ui.nodes, k);
        (if fill[a] { c.props.min[a] } else { c.fit[a] }) + c.props.margin.sum(a)
    };
    let content: [f32; 2] = match &n.content {
        Content::Label(_) if label.is_some() => label.expect("checked"),
        Content::Label(t) | Content::Button(t) => {
            let style = n.style.unwrap_or(*ui.theme.for_kind(n.content.kind()));
            let (w, h) = ui.fonts[n.font.0 as usize - 1].measure(t, style.text_px * ui.scale);
            [w as f32 / ui.scale, h as f32 / ui.scale]
        }
        // An image or a viewport along a Fill axis asks for nothing: it takes what it is given and stretches its
        // image. Its image often follows its own size (a render target, a ruler, a navigator), and asking for that
        // size would hold the layout at it (and grow it by the scale on every frame at a scale above 1).
        Content::Image(img, _) | Content::Viewport(img) => {
            let s = ui.image(*img).map_or([0.0; 2], |s| [s.width() as f32, s.height() as f32]);
            [0, 1].map(|a| if matches!(n.props.size[a], Size::Fill(_)) { 0.0 } else { s[a] })
        }
        Content::Chart(c) => {
            let (w, h) = c.chart.size();
            [0, 1].map(|a| if matches!(n.props.size[a], Size::Fill(_)) { 0.0 } else { [w, h][a] as f32 })
        }
        Content::Checkbox(t, _) => {
            let px = n.style.unwrap_or(ui.theme.checkbox).text_px;
            let (w, h) = ui.fonts[n.font.0 as usize - 1].measure(t, px * ui.scale);
            let label = if t.is_empty() { 0.0 } else { px * 0.5 + w as f32 / ui.scale };
            [px + label, px.max(h as f32 / ui.scale)]
        }
        Content::Slider(_) => [ui.theme.slider_length * n.fit_scale, n.style.unwrap_or(ui.theme.slider).text_px],
        Content::Text(e) => {
            let px = n.style.unwrap_or(ui.theme.text_input).text_px;
            let (_, h) = ui.fonts[n.font.0 as usize - 1].measure("", px * ui.scale);
            let h = h as f32 / ui.scale;
            if e.multi {
                let w = if fill[0] { 0.0 } else { ui.theme.text_input_length };
                [w, if fill[1] { 0.0 } else { h * super::text_edit::AREA_FIT_LINES }]
            } else {
                [ui.theme.text_input_length * n.fit_scale, h]
            }
        }
        Content::Row | Content::Column | Content::ColorPicker(_) | Content::FindBar(_) => {
            let a = if matches!(n.content, Content::Row) { 0 } else { 1 };
            let mut c = [0.0f32; 2];
            c[a] = ks.iter().map(|&k| outer(k, a)).sum::<f32>() + gaps(gap, ks.len());
            c[1 - a] = ks.iter().map(|&k| outer(k, 1 - a)).fold(0.0, f32::max);
            c
        }
        Content::AnchorBox => [0, 1].map(|a| ks.iter().map(|&k| outer(k, a)).fold(0.0, f32::max)),
        Content::Split(sp) => {
            let a = sp.dir.axis();
            let mut c = [0.0f32; 2];
            c[a] =
                ks.iter().map(|&k| want(k, a)).sum::<f32>() + ui.theme.split_width * ks.len().saturating_sub(1) as f32;
            c[1 - a] = ks.iter().map(|&k| want(k, 1 - a)).fold(0.0, f32::max);
            c
        }
        Content::Tabs(_) => {
            let (bar_h, headers) = tabs.expect("measured above");
            let bar_w = headers.iter().map(|h| h.1 + TAB_GAP).sum::<f32>() - TAB_GAP;
            let page = |a: usize| ks.first().map_or(0.0, |&k| want(k, a));
            [if fill[0] { page(0) } else { bar_w.max(0.0).max(page(0)) }, bar_h + page(1)]
        }
        // A dock asks for its main tree; floating windows for their tree under the title bar (which sits in the top
        // padding).
        Content::Dock(_) => ks.first().map_or([0.0; 2], |&k| [want(k, 0), want(k, 1)]),
        Content::Float(_) => {
            let t = title.expect("measured above") - pad.top;
            ks.first().map_or([0.0, t], |&k| [want(k, 0), t + want(k, 1)])
        }
        Content::View(_) => view.expect("measured above"),
        Content::MenuBar(_) => bar.expect("measured above"),
        Content::Dialog(_) => dialog.expect("measured above"),
        Content::Menu(_) | Content::MenuItem(_) | Content::MenuSeparator => [0.0; 2],
        Content::Scroll(_) => [
            ks.iter().map(|&k| want(k, 0)).fold(0.0, f32::max),
            ks.iter().map(|&k| want(k, 1)).sum::<f32>() + if fill[1] { 0.0 } else { gaps(gap, ks.len()) },
        ],
        Content::Grid(tracks) | Content::Inspector(tracks) => {
            let (col_fit, row_fit) = grid_fits(&ui.nodes, tracks.len(), &ks);
            let w: f32 = tracks
                .iter()
                .zip(&col_fit)
                .map(|(t, &f)| match *t {
                    Size::Fixed(v) => v,
                    _ => f,
                })
                .sum();
            [w + gaps(gap, tracks.len()), row_fit.iter().sum::<f32>() + gaps(gap, row_fit.len())]
        }
    };
    let p = &n.props;
    let fit = [0, 1].map(|a| {
        let natural = match p.size[a] {
            Size::Fixed(v) => v,
            _ => content[a] + pad.sum(a),
        };
        clamp_mm(natural, p.min[a], p.max[a])
    });
    get_mut(&mut ui.nodes, id).fit = fit;
}

/// Share `free` among `fills` (index, weight) by weight, each at least `lo(i)` and at most `hi(i)`: widgets whose
/// share breaks a limit are set to it and the rest is shared again among the others.
fn distribute(
    sizes: &mut [f32],
    mut fills: Vec<(usize, f32)>,
    mut free: f32,
    lo: impl Fn(usize) -> f32,
    hi: impl Fn(usize) -> f32,
) {
    while !fills.is_empty() {
        let total: f32 = fills.iter().map(|f| f.1).sum();
        let share = |w: f32| free * w / total;
        let under: Vec<usize> = fills.iter().filter(|f| share(f.1) < lo(f.0)).map(|f| f.0).collect();
        let over: Vec<usize> = fills.iter().filter(|f| share(f.1) > hi(f.0).max(lo(f.0))).map(|f| f.0).collect();
        let (frozen, at_lo) = if !under.is_empty() { (under, true) } else { (over, false) };
        if frozen.is_empty() {
            for &(i, w) in &fills {
                sizes[i] = share(w);
            }
            return;
        }
        for &i in &frozen {
            sizes[i] = if at_lo { lo(i) } else { hi(i).max(lo(i)) };
            free -= sizes[i];
        }
        fills.retain(|f| !frozen.contains(&f.0));
    }
}

/// Place a child along axis `a` between `lo` and `hi` (its margins inside that span): (start, end).
fn place(c: &Node, a: usize, lo: f32, hi: f32, align: Align, offset: f32) -> (f32, f32) {
    let p = &c.props;
    let s0 = lo + p.margin.lo(a);
    let avail = (hi - p.margin.hi(a) - s0).max(0.0);
    let size = match p.size[a] {
        Size::Fixed(_) => c.fit[a],
        Size::Fill(_) => clamp_mm(avail, p.min[a], p.max[a]),
        Size::Fit if align == Align::Stretch => clamp_mm(avail, p.min[a], p.max[a]),
        Size::Fit => c.fit[a],
    };
    let start = match align {
        Align::Start | Align::Stretch => s0,
        Align::Center => s0 + (avail - size) * 0.5,
        Align::End => s0 + avail - size,
    } + offset;
    (start, start + size)
}

fn set_span(nodes: &mut Nodes, id: WidgetId, a: usize, span: (f32, f32)) {
    let r = &mut get_mut(nodes, id).lrect;
    r[a] = span.0;
    r[a + 2] = span.1;
}

fn arrange(ui: &mut Ui, id: WidgetId) {
    if matches!(get(&ui.nodes, id).content, Content::View(_)) {
        ui.view_arrange(id);
        return;
    }
    if matches!(&get(&ui.nodes, id).content, Content::Text(e) if e.multi) {
        ui.text_arrange(id);
        return;
    }
    if matches!(get(&ui.nodes, id).content, Content::MenuBar(_)) {
        ui.menu_bar_arrange(id);
        return;
    }
    if matches!(get(&ui.nodes, id).content, Content::Dialog(_)) {
        ui.dialog_arrange(id);
        return;
    }
    let n = get(&ui.nodes, id);
    if !n.content.kind().is_container() && !matches!(n.content, Content::ColorPicker(_) | Content::FindBar(_)) {
        return;
    }
    let pad = padding(ui, n);
    let r = n.lrect;
    // The inner box, never inside out.
    let lo = [r[0] + pad.left, r[1] + pad.top];
    let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
    let (gap, align) = (n.props.gap, n.props.align);
    let ks = kids(&ui.nodes, id);
    let content = n.content.clone();
    match content {
        Content::Row | Content::Column | Content::ColorPicker(_) | Content::FindBar(_) => {
            let a = if matches!(content, Content::Row) { 0 } else { 1 };
            arrange_line(ui, &ks, a, lo, hi, gap, align);
        }
        Content::Split(sp) => arrange_split(ui, id, &ks, sp.dir.axis(), lo, hi, align),
        Content::Tabs(_) => {
            let (bar_h, headers) = tab_headers(ui, id);
            let s = ui.scale;
            let bar_bottom = (lo[1] + bar_h).min(hi[1]);
            let mut parts = vec![Part { kind: PartKind::TabStrip, rect: prect(s, [lo[0], lo[1], hi[0], bar_bottom]) }];
            let mut spans = Vec::with_capacity(headers.len());
            let mut x = lo[0];
            let mark = close_mark(ui);
            for &(page, w) in &headers {
                parts.push(Part { kind: PartKind::Tab(page), rect: prect(s, [x, lo[1], x + w, bar_bottom]) });
                if get(&ui.nodes, page).closable {
                    let (side, right) = mark;
                    let x1 = x + w - right;
                    let y0 = lo[1] + ((bar_bottom - lo[1]) - side) / 2.0;
                    let r = [x1 - side, y0, x1, y0 + side];
                    parts.push(Part { kind: PartKind::TabClose(page), rect: prect(s, r) });
                }
                spans.push((page, x, x + w));
                x += w + TAB_GAP;
            }
            let n = get_mut(&mut ui.nodes, id);
            n.parts = parts;
            if let Content::Tabs(t) = &mut n.content {
                t.headers = spans;
            }
            if let Some(&k) = ks.first() {
                let c = get(&ui.nodes, k);
                let sx = place(c, 0, lo[0], hi[0], Align::Stretch, 0.0);
                let sy = place(c, 1, bar_bottom, hi[1], Align::Stretch, 0.0);
                set_span(&mut ui.nodes, k, 0, sx);
                set_span(&mut ui.nodes, k, 1, sy);
            }
        }
        Content::Scroll(_) => arrange_scroll(ui, id, &ks, lo, hi, gap, align),
        Content::Dock(_) => {
            // The main tree fills the dock; floating windows go where they were put, kept inside it.
            for (i, &k) in ks.iter().enumerate() {
                let c = get(&ui.nodes, k);
                let spans = match &c.content {
                    Content::Float(f) if i > 0 => [0, 1].map(|a| {
                        let room = hi[a] - lo[a];
                        let size = f.rect[a + 2].max(c.fit[a]).min(room).max(0.0);
                        let start = (lo[a] + f.rect[a]).min(hi[a] - size).max(lo[a]);
                        (start, start + size)
                    }),
                    _ => [0, 1].map(|a| place(c, a, lo[a], hi[a], Align::Stretch, 0.0)),
                };
                set_span(&mut ui.nodes, k, 0, spans[0]);
                set_span(&mut ui.nodes, k, 1, spans[1]);
            }
        }
        Content::Float(_) => {
            // The title bar across the top (in the top padding), the tree under it, edges to resize by.
            let th = ui.float_title_h(id);
            let s = ui.scale;
            let title_bottom = (r[1] + th).min(hi[1].max(r[1]));
            let mut parts = vec![Part { kind: PartKind::Title, rect: prect(s, [r[0], r[1], r[2], title_bottom]) }];
            for (e, edges) in super::dock::float_edges(r, ui.theme.float_border) {
                parts.push(Part { kind: PartKind::Edge(edges), rect: prect(s, e) });
            }
            get_mut(&mut ui.nodes, id).parts = parts;
            let top = (r[1] + th).max(lo[1]).min(hi[1]);
            if let Some(&k) = ks.first() {
                let c = get(&ui.nodes, k);
                let sx = place(c, 0, lo[0], hi[0], Align::Stretch, 0.0);
                let sy = place(c, 1, top, hi[1], Align::Stretch, 0.0);
                set_span(&mut ui.nodes, k, 0, sx);
                set_span(&mut ui.nodes, k, 1, sy);
            }
        }
        Content::AnchorBox => {
            for &k in &ks {
                let c = get(&ui.nodes, k);
                let aligns = c.props.anchor.aligns();
                let fill_aligned = |a: usize| match c.props.size[a] {
                    Size::Fill(_) => Align::Stretch,
                    _ => aligns[a],
                };
                let spans = [0, 1].map(|a| place(c, a, lo[a], hi[a], fill_aligned(a), c.props.offset[a]));
                set_span(&mut ui.nodes, k, 0, spans[0]);
                set_span(&mut ui.nodes, k, 1, spans[1]);
            }
        }
        Content::Grid(tracks) | Content::Inspector(tracks) => {
            let cols = tracks.len();
            let (col_fit, row_fit) = grid_fits(&ui.nodes, cols, &ks);
            let mut widths = vec![0.0f32; cols];
            let mut fills = Vec::new();
            let mut free = hi[0] - lo[0] - gaps(gap, cols);
            for (i, t) in tracks.iter().enumerate() {
                match *t {
                    Size::Fill(w) => fills.push((i, w)),
                    Size::Fixed(v) => widths[i] = v,
                    Size::Fit => widths[i] = col_fit[i],
                }
                if !matches!(t, Size::Fill(_)) {
                    free -= widths[i];
                }
            }
            distribute(&mut widths, fills, free, |i| col_fit[i], |_| f32::INFINITY);
            let mut xs = Vec::with_capacity(cols);
            let mut x = lo[0];
            for &w in &widths {
                xs.push((x, x + w.max(0.0)));
                x += w.max(0.0) + gap;
            }
            let mut y = lo[1];
            for (r, &h) in row_fit.iter().enumerate() {
                let ys = (y, y + h);
                for (c, &k) in ks.iter().enumerate().skip(r * cols).take(cols) {
                    let child = get(&ui.nodes, k);
                    let (x0, x1) = xs[c % cols];
                    let sx = place(child, 0, x0, x1, align, 0.0);
                    let sy = place(child, 1, ys.0, ys.1, align, 0.0);
                    set_span(&mut ui.nodes, k, 0, sx);
                    set_span(&mut ui.nodes, k, 1, sy);
                }
                y = ys.1 + gap;
            }
        }
        _ => {}
    }
}

/// Lay children out along axis `a` (as a row or column does) in the box `lo`..`hi`.
fn arrange_line(ui: &mut Ui, ks: &[WidgetId], a: usize, lo: [f32; 2], hi: [f32; 2], gap: f32, align: Align) {
    let nodes = &ui.nodes;
    let mut sizes = vec![0.0f32; ks.len()];
    let mut fills = Vec::new();
    let mut free = hi[a] - lo[a] - gaps(gap, ks.len());
    for (i, &k) in ks.iter().enumerate() {
        let c = get(nodes, k);
        free -= c.props.margin.sum(a);
        match c.props.size[a] {
            Size::Fill(w) => fills.push((i, w)),
            _ => {
                sizes[i] = c.fit[a];
                free -= sizes[i];
            }
        }
    }
    let fit = |i: usize| get(nodes, ks[i]).fit[a];
    let max = |i: usize| get(nodes, ks[i]).props.max[a];
    distribute(&mut sizes, fills, free, fit, max);
    let mut cursor = lo[a];
    for (i, &k) in ks.iter().enumerate() {
        let c = get(&ui.nodes, k);
        let start = cursor + c.props.margin.lo(a);
        let end = start + sizes[i].max(0.0);
        cursor = end + c.props.margin.hi(a) + gap;
        let cross = place(c, 1 - a, lo[1 - a], hi[1 - a], align, 0.0);
        set_span(&mut ui.nodes, k, a, (start, end));
        set_span(&mut ui.nodes, k, 1 - a, cross);
    }
}

/// The height of a tabs' header bar and each shown page's header width (logical).
fn tab_headers(ui: &mut Ui, id: WidgetId) -> (f32, Vec<(WidgetId, f32)>) {
    let n = get(&ui.nodes, id);
    let style = ui.theme.tab;
    let (s, font) = (ui.scale, n.font.0 as usize - 1);
    let pages: Vec<WidgetId> = n.children.iter().copied().filter(|&c| get(&ui.nodes, c).visible).collect();
    let px = style.text_px * s;
    let (_, th) = ui.fonts[font].measure("", px);
    let bar_h = th as f32 / s + style.padding.top + style.padding.bottom;
    let headers = pages
        .into_iter()
        .map(|p| {
            let (tw, _) = ui.fonts[font].measure(&get(&ui.nodes, p).title, px);
            let extra = if get(&ui.nodes, p).closable { close_mark(ui).0 + CLOSE_GAP } else { 0.0 };
            (p, tw as f32 / s + style.padding.left + style.padding.right + extra)
        })
        .collect();
    (bar_h, headers)
}

/// The gap between a closable tab's title and its close mark, in logical pixels.
const CLOSE_GAP: f32 = 6.0;

/// A close mark's side and its distance from the header's right edge, in logical pixels: a square the height of
/// the tab's text, inside the header's right padding.
fn close_mark(ui: &Ui) -> (f32, f32) {
    let style = ui.theme.tab;
    (style.text_px.max(1.0), style.padding.right)
}

/// Panes by weight along axis `a`, with a bar after each but the last.
fn arrange_split(ui: &mut Ui, id: WidgetId, ks: &[WidgetId], a: usize, lo: [f32; 2], hi: [f32; 2], align: Align) {
    let bw = ui.theme.split_width;
    let count = ks.len();
    let nodes = &ui.nodes;
    let avail = (hi[a] - lo[a] - bw * count.saturating_sub(1) as f32).max(0.0);
    let mut sizes = vec![0.0f32; count];
    let fills = ks.iter().enumerate().map(|(i, &k)| (i, get(nodes, k).weight)).collect();
    let lim = |i: usize, max: bool| {
        let c = get(nodes, ks[i]);
        (if max { c.props.max[a] } else { c.props.min[a] }) + c.props.margin.sum(a)
    };
    distribute(&mut sizes, fills, avail, |i| lim(i, false), |i| lim(i, true));
    let s = ui.scale;
    let (mut slots, mut parts) = (Vec::with_capacity(count), Vec::new());
    let mut cursor = lo[a];
    for (i, &k) in ks.iter().enumerate() {
        let (start, end) = (cursor, cursor + sizes[i].max(0.0));
        let c = get(&ui.nodes, k);
        let s0 = start + c.props.margin.lo(a);
        let span = (s0, (end - c.props.margin.hi(a)).max(s0));
        let cross = place(c, 1 - a, lo[1 - a], hi[1 - a], align, 0.0);
        set_span(&mut ui.nodes, k, a, span);
        set_span(&mut ui.nodes, k, 1 - a, cross);
        slots.push((start, end));
        cursor = end;
        if i + 1 < count {
            let mut r = [0.0f32; 4];
            (r[a], r[a + 2], r[1 - a], r[3 - a]) = (cursor, cursor + bw, lo[1 - a], hi[1 - a]);
            parts.push(Part { kind: PartKind::Bar(i), rect: prect(s, r) });
            cursor += bw;
        }
    }
    let n = get_mut(&mut ui.nodes, id);
    n.parts = parts;
    if let Content::Split(sp) = &mut n.content {
        sp.panes = ks.to_vec();
        sp.slots = slots;
    }
}

/// A scroll box: its children in a column, moved by the offset, with scrollbars where the content does not fit.
fn arrange_scroll(ui: &mut Ui, id: WidgetId, ks: &[WidgetId], lo: [f32; 2], hi: [f32; 2], gap: f32, align: Align) {
    let Content::Scroll(mut st) = get(&ui.nodes, id).content.clone() else { return };
    let outer = |k: WidgetId, a: usize| {
        let c = get(&ui.nodes, k);
        c.fit[a] + c.props.margin.sum(a)
    };
    let fit = [
        ks.iter().map(|&k| outer(k, 0)).fold(0.0, f32::max),
        ks.iter().map(|&k| outer(k, 1)).sum::<f32>() + gaps(gap, ks.len()),
    ];
    let avail = [hi[0] - lo[0], hi[1] - lo[1]];
    let bw = ui.theme.scrollbar_width;
    let mut need = [false; 2];
    need[1] = st.axes[1] && fit[1] > avail[1];
    need[0] = st.axes[0] && fit[0] > avail[0] - if need[1] { bw } else { 0.0 };
    if st.axes[1] && !need[1] && need[0] {
        need[1] = fit[1] > avail[1] - bw;
    }
    let view = [
        lo[0],
        lo[1],
        (hi[0] - if need[1] { bw } else { 0.0 }).max(lo[0]),
        (hi[1] - if need[0] { bw } else { 0.0 }).max(lo[1]),
    ];
    let vlen = [view[2] - view[0], view[3] - view[1]];
    let content = [0, 1].map(|a| if st.axes[a] { fit[a].max(vlen[a]) } else { vlen[a] });
    for a in 0..2 {
        let max = if st.axes[a] { (content[a] - vlen[a]).max(0.0) } else { 0.0 };
        st.offset[a] = st.offset[a].min(max).max(0.0);
    }
    let origin = [view[0] - st.offset[0], view[1] - st.offset[1]];
    arrange_line(ui, ks, 1, origin, [origin[0] + content[0], origin[1] + content[1]], gap, align);
    st.content = content;
    st.view = view;
    st.bars = need;
    st.track = [(view[0], view[2]), (view[1], view[3])];
    let s = ui.scale;
    let mut parts = Vec::new();
    for a in 0..2 {
        if !need[a] {
            continue;
        }
        // Axis 0's bar runs along the bottom, axis 1's along the right.
        let mut track = [0.0f32; 4];
        (track[a], track[a + 2]) = st.track[a];
        (track[1 - a], track[3 - a]) = (view[3 - a], view[3 - a] + bw);
        let (t, len) = st.thumb(a, bw);
        let mut thumb = track;
        (thumb[a], thumb[a + 2]) = (t, t + len);
        parts.push(Part { kind: PartKind::Track(a), rect: prect(s, track) });
        parts.push(Part { kind: PartKind::Thumb(a), rect: prect(s, thumb) });
    }
    let n = get_mut(&mut ui.nodes, id);
    n.parts = parts;
    n.content = Content::Scroll(st);
}
