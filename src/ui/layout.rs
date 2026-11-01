//! The two layout passes: measure (each shown widget's fit size, children before parents) and arrange (each
//! container places its children, parents before children), then the physical rectangles and the drawing order.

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

/// The shown children of a node.
fn kids(nodes: &Nodes, id: WidgetId) -> Vec<WidgetId> {
    get(nodes, id).children.iter().copied().filter(|&c| get(nodes, c).visible).collect()
}

/// Shown widgets, parents before children, in drawing order (no recursion, so deep trees are fine).
fn preorder(nodes: &Nodes) -> Vec<WidgetId> {
    let mut out = Vec::new();
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend(kids(nodes, id).into_iter().rev());
    }
    out
}

pub(super) fn run(ui: &mut Ui) {
    for n in ui.nodes.iter_mut().flatten() {
        n.shown = false;
    }
    let order = preorder(&ui.nodes);
    for &id in order.iter().rev() {
        measure(ui, id);
    }
    let s = ui.scale;
    let root = get_mut(&mut ui.nodes, ROOT);
    root.lrect = [0.0, 0.0, ui.viewport.0 as f32 / s, ui.viewport.1 as f32 / s];
    for &id in &order {
        arrange(ui, id);
    }
    // Physical rectangles: every edge rounded, so widgets that share a logical edge share a physical one.
    let px = |v: f32| (v * s).round().clamp(-1e9, 1e9) as i32;
    let view =
        Rect { x: 0, y: 0, w: ui.viewport.0.min(i32::MAX as u32) as i32, h: ui.viewport.1.min(i32::MAX as u32) as i32 };
    for &id in &order {
        let n = get_mut(&mut ui.nodes, id);
        let [x0, y0, x1, y1] = n.lrect;
        let (x0, y0, x1, y1) = (px(x0), px(y0), px(x1), px(y1));
        n.rect =
            Rect { x: x0, y: y0, w: (x1 as i64 - x0 as i64).max(0) as i32, h: (y1 as i64 - y0 as i64).max(0) as i32 };
        n.shown = true;
        let clip = match n.parent {
            None => view,
            Some(p) => {
                let p = get(&ui.nodes, p);
                intersect(p.clip, p.rect)
            }
        };
        get_mut(&mut ui.nodes, id).clip = clip;
    }
    ui.order = order;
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
    let n = get(&ui.nodes, id);
    let pad = padding(ui, n);
    let ks = kids(&ui.nodes, id);
    let gap = n.props.gap;
    let outer = |k: WidgetId, a: usize| {
        let c = get(&ui.nodes, k);
        c.fit[a] + c.props.margin.sum(a)
    };
    let content: [f32; 2] = match &n.content {
        Content::Label(t) | Content::Button(t) => {
            let style = n.style.unwrap_or(*ui.theme.for_kind(n.content.kind()));
            let (w, h) = ui.fonts[n.font.0 as usize - 1].measure(t, style.text_px * ui.scale);
            [w as f32 / ui.scale, h as f32 / ui.scale]
        }
        Content::Image(img, _) => ui.image(*img).map_or([0.0; 2], |s| [s.width() as f32, s.height() as f32]),
        // A viewport's image is a render target that usually follows the viewport's own size, so along a Fill axis
        // it asks for nothing (it takes what it is given and stretches its image); otherwise a target made the size
        // of its rectangle would hold the layout at that size (and grow it at a scale above 1).
        Content::Viewport(img) => {
            let s = ui.image(*img).map_or([0.0; 2], |s| [s.width() as f32, s.height() as f32]);
            [0, 1].map(|a| if matches!(n.props.size[a], Size::Fill(_)) { 0.0 } else { s[a] })
        }
        Content::Checkbox(t, _) => {
            let px = n.style.unwrap_or(ui.theme.checkbox).text_px;
            let (w, h) = ui.fonts[n.font.0 as usize - 1].measure(t, px * ui.scale);
            let label = if t.is_empty() { 0.0 } else { px * 0.5 + w as f32 / ui.scale };
            [px + label, px.max(h as f32 / ui.scale)]
        }
        Content::Slider(_) => [ui.theme.slider_length, n.style.unwrap_or(ui.theme.slider).text_px],
        Content::TextInput(_) => {
            let px = n.style.unwrap_or(ui.theme.text_input).text_px;
            let (_, h) = ui.fonts[n.font.0 as usize - 1].measure("", px * ui.scale);
            [ui.theme.text_input_length, h as f32 / ui.scale]
        }
        Content::Row | Content::Column => {
            let a = if matches!(n.content, Content::Row) { 0 } else { 1 };
            let mut c = [0.0f32; 2];
            c[a] = ks.iter().map(|&k| outer(k, a)).sum::<f32>() + gaps(gap, ks.len());
            c[1 - a] = ks.iter().map(|&k| outer(k, 1 - a)).fold(0.0, f32::max);
            c
        }
        Content::AnchorBox => [0, 1].map(|a| ks.iter().map(|&k| outer(k, a)).fold(0.0, f32::max)),
        Content::Grid(tracks) => {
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
    let n = get(&ui.nodes, id);
    if !n.content.kind().is_container() {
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
        Content::Row | Content::Column => {
            let a = if matches!(content, Content::Row) { 0 } else { 1 };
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
        Content::Grid(tracks) => {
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
