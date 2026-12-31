//! The draw list: what the UI looks like as renderer-independent commands in physical pixels, and the two renderers
//! (software and GPU) that draw it the same way.

use super::panels::{Drag, PartKind};
use super::{intersect, Content, FontId, ImageId, Ui, WidgetId, WidgetStyle, ROOT};
use crate::sprite::BlitOptions;
use crate::surface::{Color, Rect, Surface};
use crate::text::{Font, FontSet, Layout};
use std::ops::Range;
use std::sync::Arc;

/// One drawing step, in physical pixels. Commands are drawn in order, alpha-blended.
///
/// More kinds may come (it is `#[non_exhaustive]`, since 0.35): a renderer of your own should draw what it knows
/// and can draw the rest onto a surface with [`Ui::draw`] or, for [`DrawCmd::Layout`], [`DrawCmd::draw_layout`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum DrawCmd {
    /// A filled rectangle.
    Rect {
        /// The rectangle.
        rect: Rect,
        /// Its colour.
        color: Color,
    },
    /// A rectangle outline drawn inward, `thickness` pixels wide.
    RectOutline {
        /// The rectangle.
        rect: Rect,
        /// The outline's width in pixels.
        thickness: i32,
        /// Its colour.
        color: Color,
    },
    /// Text with its top-left corner at (x, y), at `px` pixels, laid out as [`Font::draw`] does.
    Text {
        /// Left edge.
        x: i32,
        /// Top edge.
        y: i32,
        /// The text.
        text: String,
        /// Its size in pixels.
        px: f32,
        /// Its colour.
        color: Color,
        /// The font.
        font: FontId,
    },
    /// The `src` part of a registered image, stretched over `rect`, its colours multiplied by `tint`.
    Image {
        /// Where it is drawn.
        rect: Rect,
        /// The image.
        image: ImageId,
        /// The part of the image shown.
        src: Rect,
        /// Its colours are multiplied by this.
        tint: Color,
    },
    /// Limit what follows (until the matching `PopClip`) to this rectangle, within any limit already in effect.
    PushClip(Rect),
    /// End the limit set by the matching `PushClip`.
    PopClip,
    /// Lines of laid-out text (wrapping labels, rich labels, labels cut with an ellipsis; text fields from
    /// 0.35) with the layout's top-left corner at (x, y): only `lines` are drawn. Text without a colour of its own
    /// is drawn in `color`; text with one (a rich label's span) keeps it, its alpha scaled by `color`'s. Draw it
    /// with [`DrawCmd::draw_layout`] and the UI's [font set](Ui::font_set).
    Layout {
        /// Left edge of the layout.
        x: i32,
        /// Top edge of the layout.
        y: i32,
        /// The layout (shared with the UI, which keeps it while the text and its box stay the same).
        layout: Arc<Layout>,
        /// The lines drawn.
        lines: Range<usize>,
        /// The colour of text without its own.
        color: Color,
    },
}

impl PartialEq for DrawCmd {
    /// By value; layouts by what they draw (text, lines, glyphs and decorations), at once when they are the same
    /// `Arc`.
    fn eq(&self, other: &DrawCmd) -> bool {
        use DrawCmd::*;
        match (self, other) {
            (Rect { rect: a, color: c }, Rect { rect: b, color: d }) => a == b && c == d,
            (RectOutline { rect: a, thickness: t, color: c }, RectOutline { rect: b, thickness: u, color: d }) => {
                a == b && t == u && c == d
            }
            (
                Text { x: a, y: b, text: c, px: d, color: e, font: f },
                Text { x: g, y: h, text: i, px: j, color: k, font: l },
            ) => a == g && b == h && c == i && d == j && e == k && f == l,
            (Image { rect: a, image: b, src: c, tint: d }, Image { rect: e, image: f, src: g, tint: h }) => {
                a == e && b == f && c == g && d == h
            }
            (PushClip(a), PushClip(b)) => a == b,
            (PopClip, PopClip) => true,
            (
                Layout { x: a, y: b, layout: c, lines: d, color: e },
                Layout { x: f, y: g, layout: h, lines: i, color: j },
            ) => a == f && b == g && (Arc::ptr_eq(c, h) || c.draws_as(h)) && d == i && e == j,
            _ => false,
        }
    }
}

impl DrawCmd {
    /// Draws a [`DrawCmd::Layout`] onto a surface (within its clip rectangle) as [`Ui::draw`] does, with the UI's
    /// font set ([`Ui::font_set`]); other commands draw nothing. For renderers of your own.
    ///
    /// ```
    /// use brightkiln::ui::{DrawCmd, Ui};
    /// use brightkiln::{Color, Surface};
    ///
    /// let mut ui = Ui::new(120, 80);
    /// let label = ui.add_label(ui.root(), "A label that wraps onto more lines").unwrap();
    /// ui.set_wrap_width(label, Some(60.0)).unwrap();
    /// let cmds = ui.draw_list().to_vec();
    /// let mut s = Surface::new(120, 80);
    /// for c in &cmds {
    ///     if let DrawCmd::Layout { lines, .. } = c {
    ///         assert!(lines.len() > 1);
    ///         c.draw_layout(ui.font_set(), &mut s);
    ///     }
    /// }
    /// assert!(s.as_bytes().iter().any(|&b| b > 0));
    /// ```
    pub fn draw_layout(&self, set: &FontSet, dst: &mut Surface) {
        if let DrawCmd::Layout { x, y, layout, lines, color } = self {
            layout.draw_lines(set, dst, *x, *y, lines.clone(), Some(*color));
        }
    }
}

/// The content box of a widget in physical pixels (its rectangle less its padding, every edge rounded).
pub(super) fn content_box(ui: &Ui, id: WidgetId) -> Rect {
    let n = ui.node(id).expect("drawn widgets are live");
    let pad = super::layout::padding(ui, n);
    let s = ui.scale;
    let px = |v: f32| (v * s).round().clamp(-1e9, 1e9) as i32;
    let [x0, y0, x1, y1] = n.lrect;
    let (cx0, cy0) = (px(x0 + pad.left), px(y0 + pad.top));
    let (cx1, cy1) = (px(x1 - pad.right).max(cx0), px(y1 - pad.bottom).max(cy0));
    Rect { x: cx0, y: cy0, w: (cx1 as i64 - cx0 as i64) as i32, h: (cy1 as i64 - cy0 as i64) as i32 }
}

/// An inspector group's expander mark in its box: a minus, and a plus while collapsed (as a tree's expanders).
fn expander_mark(cmds: &mut Vec<DrawCmd>, b: Rect, open: bool, line: i32, color: crate::Color) {
    let inset = (b.w / 4).max(line);
    if color.a == 0 || b.w <= 2 * inset {
        return;
    }
    let mid_y = b.y + (b.h - line).div_euclid(2);
    cmds.push(DrawCmd::Rect { rect: Rect { x: b.x + inset, y: mid_y, w: b.w - 2 * inset, h: line }, color });
    if !open {
        let mid_x = b.x + (b.w - line).div_euclid(2);
        cmds.push(DrawCmd::Rect { rect: Rect { x: mid_x, y: b.y + inset, w: line, h: b.h - 2 * inset }, color });
    }
}

pub(super) fn build(ui: &mut Ui) {
    let mut cmds = Vec::new();
    // Enter(id) draws a widget and queues its children; Exit closes a container's clip; Over(id) draws what goes
    // over a container's children (a scroll box's scrollbars).
    // Effect(id, start) applies an animation's offset and opacity to everything drawn since `start`.
    enum Visit {
        Enter(WidgetId),
        Exit,
        Over(WidgetId),
        Effect(WidgetId, usize),
    }
    // The tree, then each open dialog (the top one over the dim).
    let dialogs = ui.dialogs();
    let tops: Vec<WidgetId> = std::iter::once(ROOT).chain(dialogs.iter().copied()).collect();
    for (ti, &top) in tops.iter().enumerate() {
        if ti > 0 && ti == tops.len() - 1 && ui.theme.dim.a > 0 && ui.node(top).is_ok_and(|n| n.shown) {
            let (w, h) = ui.viewport;
            let rect = Rect { x: 0, y: 0, w: w.min(i32::MAX as u32) as i32, h: h.min(i32::MAX as u32) as i32 };
            cmds.push(DrawCmd::Rect { rect, color: ui.theme.dim });
        }
        let mut stack = vec![Visit::Enter(top)];
        while let Some(v) = stack.pop() {
            let id = match v {
                Visit::Enter(id) => id,
                Visit::Exit => {
                    cmds.push(DrawCmd::PopClip);
                    continue;
                }
                Visit::Over(id) => {
                    if matches!(ui.node(id).map(|n| &n.content), Ok(Content::Dock(_))) {
                        dock_drag(ui, &mut cmds, id);
                    } else if matches!(ui.node(id).map(|n| &n.content), Ok(Content::ColorPicker(_))) {
                        ui.picker_overlay(&mut cmds, id);
                    } else {
                        scrollbars(ui, &mut cmds, id);
                    }
                    continue;
                }
                Visit::Effect(id, start) => {
                    if let Some(fx) = ui.anim.fx(id) {
                        let px = |v: f32| (v * ui.scale).round().clamp(-1e9, 1e9) as i32;
                        let alpha = (fx.opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
                        super::anim::apply_fx(&mut cmds[start..], (px(fx.offset[0]), px(fx.offset[1])), alpha);
                    }
                    continue;
                }
            };
            let start = cmds.len();
            let n = ui.node(id).expect("the tree holds live widgets");
            if !n.shown {
                continue;
            }
            let style = n.style.unwrap_or(*ui.theme.for_kind(n.content.kind()));
            // The topmost floating window of a dock is drawn in its pressed colours.
            let (enabled, pressed, hovered) = (n.enabled, ui.is_pressed(id) || ui.is_top_float(id), ui.is_hovered(id));
            let mut colors = *style.colors(enabled, pressed, hovered);
            let is_view = matches!(n.content, Content::View(_));
            let is_text = matches!(n.content, Content::Text(_));
            // A view's rows and an editor's text are drawn from their state (not copied here).
            let (rect, font, content) =
                (n.rect, n.font, if is_view || is_text { Content::Row } else { n.content.clone() });
            if ui.theme.hover_fade > 0.0 {
                let state = if !enabled {
                    3
                } else if pressed {
                    2
                } else {
                    hovered as u8
                };
                colors = ui.anim_fade(id, state, colors);
            }
            let fx = ui.anim.fx(id);
            if let Some(fx) = fx {
                colors.background = super::anim::tinted(colors.background, fx.tint);
            }
            let thickness = ((style.border_width * ui.scale).round() as i32).max(1);
            let border = style.border_width > 0.0 && colors.border.a > 0;
            // Checkboxes and sliders draw the background and border on their parts, not over the whole widget; splits
            // draw only their bars.
            if !matches!(content, Content::Checkbox(..) | Content::Slider(_) | Content::Split(_)) {
                if colors.background.a > 0 && rect.w > 0 && rect.h > 0 {
                    cmds.push(DrawCmd::Rect { rect, color: colors.background });
                }
                if border {
                    cmds.push(DrawCmd::RectOutline { rect, thickness, color: colors.border });
                }
            }
            let px = style.text_px * ui.scale;
            let centred = matches!(content, Content::Button(_));
            match content {
                Content::Label(text) if !text.is_empty() && colors.text.a > 0 => {
                    super::label::draw(ui, &mut cmds, id, text, px, font, colors.text, rect);
                }
                Content::Label(_) => {
                    if let Ok(n) = ui.node_mut(id) {
                        n.cut = false;
                    }
                }
                Content::Button(text) if !text.is_empty() && colors.text.a > 0 => {
                    let cb = content_box(ui, id);
                    let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&text, px);
                    // Centred in buttons; text too wide for its box starts at the left so its beginning shows.
                    let x = if centred && tw <= cb.w { cb.x + (cb.w - tw) / 2 } else { cb.x };
                    let y = if centred { cb.y + (cb.h - th).div_euclid(2) } else { cb.y };
                    let overflow = tw > cb.w || th > cb.h;
                    push_text(
                        &mut cmds,
                        overflow.then_some(rect),
                        DrawCmd::Text { x, y, text, px, color: colors.text, font },
                    );
                }
                Content::Image(image, tint) => image_cmd(ui, &mut cmds, id, image, tint),
                Content::Chart(c) => image_cmd(ui, &mut cmds, id, c.image, crate::sprite::WHITE),
                Content::Viewport(image) => image_cmd(ui, &mut cmds, id, image, crate::sprite::WHITE),
                Content::Checkbox(text, checked) => {
                    let cb = content_box(ui, id);
                    let side = px.round().max(1.0) as i32;
                    let bx = Rect { x: cb.x, y: cb.y + (cb.h - side).div_euclid(2), w: side, h: side };
                    if colors.background.a > 0 {
                        cmds.push(DrawCmd::Rect { rect: bx, color: colors.background });
                    }
                    if border {
                        cmds.push(DrawCmd::RectOutline { rect: bx, thickness, color: colors.border });
                    }
                    let inset = (side / 4).max(1);
                    if ui.insp_is_header(id) {
                        expander_mark(&mut cmds, bx, checked, (ui.scale.round() as i32).max(1), colors.text);
                    } else if checked && colors.text.a > 0 && side > 2 * inset {
                        let mark = Rect { x: bx.x + inset, y: bx.y + inset, w: side - 2 * inset, h: side - 2 * inset };
                        cmds.push(DrawCmd::Rect { rect: mark, color: colors.text });
                    }
                    if !text.is_empty() && colors.text.a > 0 {
                        let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&text, px);
                        let x = cb.x + side + (px * 0.5).round() as i32;
                        let y = cb.y + (cb.h - th).div_euclid(2);
                        let overflow = x as i64 + tw as i64 > cb.x as i64 + cb.w as i64 || th > cb.h;
                        let cmd = DrawCmd::Text { x, y, text, px, color: colors.text, font };
                        push_text(&mut cmds, overflow.then_some(rect), cmd);
                    }
                }
                Content::Slider(s) => {
                    let cb = content_box(ui, id);
                    let (thumb, travel) = super::widgets::slider_geometry(cb);
                    if cb.w > 0 && cb.h > 0 {
                        let track_h = (cb.h / 4).max(1);
                        let ty = cb.y + (cb.h - track_h).div_euclid(2);
                        let t = if s.max > s.min { ((s.value - s.min) / (s.max - s.min)).clamp(0.0, 1.0) } else { 0.0 };
                        let tx = cb.x + (t * travel as f32).round() as i32;
                        if colors.background.a > 0 {
                            cmds.push(DrawCmd::Rect {
                                rect: Rect { x: cb.x, y: ty, w: cb.w, h: track_h },
                                color: colors.background,
                            });
                        }
                        if colors.text.a > 0 {
                            let filled = Rect { x: cb.x, y: ty, w: tx - cb.x + thumb / 2, h: track_h };
                            if filled.w > 0 {
                                cmds.push(DrawCmd::Rect { rect: filled, color: colors.text });
                            }
                            cmds.push(DrawCmd::Rect {
                                rect: Rect { x: tx, y: cb.y, w: thumb, h: cb.h },
                                color: colors.text,
                            });
                        }
                        if border {
                            let knob = Rect { x: tx, y: cb.y, w: thumb, h: cb.h };
                            cmds.push(DrawCmd::RectOutline { rect: knob, thickness, color: colors.border });
                        }
                    }
                }
                _ if is_text => {
                    let paint = super::text_edit::Paint {
                        text: colors.text,
                        selection: if ui.window_focus { ui.theme.selection } else { ui.theme.selection_inactive },
                        hint: style.disabled.text,
                        find: [ui.theme.find_match, ui.theme.find_current],
                    };
                    super::text_edit::draw(ui, &mut cmds, id, paint)
                }
                Content::Split(_) => split_bars(ui, &mut cmds, id, &style),
                Content::Tabs(_) => tab_headers(ui, &mut cmds, id),
                Content::Float(_) => float_title(ui, &mut cmds, id, &colors, &style),
                _ if is_view => super::views::draw(ui, &mut cmds, id),
                Content::MenuBar(_) => ui.draw_menu_bar(&mut cmds, id),
                Content::Dialog(_) => dialog_title(ui, &mut cmds, id),
                _ => {}
            }
            let focus_rect = ui.focus_rect(id);
            if let Some(rect) =
                focus_rect.filter(|r| ui.focus == Some(id) && ui.theme.focus.a > 0 && r.w > 0 && r.h > 0)
            {
                let thickness = ((2.0 * ui.scale).round() as i32).max(1);
                cmds.push(DrawCmd::RectOutline { rect, thickness, color: ui.theme.focus });
            }
            if fx.is_some() {
                stack.push(Visit::Effect(id, start));
            }
            let n = ui.node(id).expect("the tree holds live widgets");
            if matches!(n.content, Content::Scroll(_) | Content::Dock(_) | Content::View(_) | Content::ColorPicker(_))
                || matches!(&n.content, Content::Text(e) if e.multi)
            {
                stack.push(Visit::Over(id));
            }
            let shown = |c: &WidgetId| ui.node(*c).is_ok_and(|c| c.shown);
            let holds = n.content.kind().is_container()
                || matches!(n.content, Content::Dialog(_) | Content::ColorPicker(_) | Content::FindBar(_));
            if holds && n.children.iter().any(shown) {
                cmds.push(DrawCmd::PushClip(n.child_clip));
                stack.push(Visit::Exit);
                stack.extend(n.children.iter().rev().map(|&c| Visit::Enter(c)));
            }
        }
    }
    ui.draw_popups(&mut cmds);
    ui.cmds = cmds;
}

/// Push text, clipped to `clip` if given.
fn push_text(cmds: &mut Vec<DrawCmd>, clip: Option<Rect>, text: DrawCmd) {
    if let Some(r) = clip {
        cmds.push(DrawCmd::PushClip(r));
    }
    cmds.push(text);
    if clip.is_some() {
        cmds.push(DrawCmd::PopClip);
    }
}

/// Draw a registered image over a widget's content box.
fn image_cmd(ui: &Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, image: ImageId, tint: Color) {
    let cb = content_box(ui, id);
    if let Ok(img) = ui.image(image) {
        let src = Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 };
        if cb.w > 0 && cb.h > 0 && src.w > 0 && src.h > 0 {
            cmds.push(DrawCmd::Image { rect: cb, image, src, tint });
        }
    }
}

/// Blit options that stretch `src` over `rect`.
fn image_options(rect: Rect, src: Rect, tint: Color) -> BlitOptions {
    BlitOptions {
        area: Some(src),
        scale: (rect.w as f32 / src.w as f32, rect.h as f32 / src.h as f32),
        tint,
        ..BlitOptions::default()
    }
}

/// Run a draw list through a renderer's operations, keeping the clip stack; the starting clip is restored at the end.
fn replay(cmds: &[DrawCmd], start_clip: Rect, mut op: impl FnMut(Op<'_>)) {
    let mut clips = vec![start_clip];
    for cmd in cmds {
        match cmd {
            DrawCmd::PushClip(r) => {
                let top = intersect(*clips.last().expect("never empty"), *r);
                clips.push(top);
                op(Op::Clip(top));
            }
            DrawCmd::PopClip => {
                if clips.len() > 1 {
                    clips.pop();
                }
                op(Op::Clip(*clips.last().expect("never empty")));
            }
            other => op(Op::Draw(other)),
        }
    }
    op(Op::Clip(start_clip));
}

enum Op<'a> {
    Clip(Rect),
    Draw(&'a DrawCmd),
}

fn font(fonts: &mut [Font], id: FontId) -> Option<&mut Font> {
    fonts.get_mut((id.0 as usize).wrapping_sub(1))
}

pub(super) fn render_surface(
    cmds: &[DrawCmd],
    fonts: &mut [Font],
    set: &FontSet,
    images: &[Surface],
    owned: &[Option<super::OwnedImage>],
    dst: &mut Surface,
) {
    let start = dst.clip();
    replay(cmds, start, |op| match op {
        Op::Clip(r) => dst.set_clip(Some(r)),
        Op::Draw(DrawCmd::Rect { rect, color }) => dst.rect(*rect, *color),
        Op::Draw(DrawCmd::RectOutline { rect, thickness, color }) => dst.rect_outline(*rect, *thickness, *color),
        Op::Draw(DrawCmd::Text { x, y, text, px, color, font: f }) => {
            if let Some(f) = font(fonts, *f) {
                f.draw(dst, text, *x, *y, *px, *color);
            }
        }
        Op::Draw(DrawCmd::Layout { x, y, layout, lines, color }) => {
            layout.draw_lines(set, dst, *x, *y, lines.clone(), Some(*color));
        }
        Op::Draw(DrawCmd::Image { rect, image, src, tint }) => {
            if let Some(img) = super::owned::image_in(images, owned, *image) {
                dst.blit_ex(img, rect.x as f32, rect.y as f32, &image_options(*rect, *src, *tint));
            }
        }
        Op::Draw(_) => {}
    });
}

#[cfg(feature = "gpu")]
pub(super) fn render_canvas(
    cmds: &[DrawCmd],
    fonts: &mut [Font],
    set: &FontSet,
    images: &[Surface],
    owned: &mut [Option<super::OwnedImage>],
    gpu_images: &mut super::GpuImages,
    dst: &mut crate::gpu::Canvas,
) {
    use crate::gpu::GpuImage;
    use std::sync::Arc;
    let start = dst.clip();
    let ctx = dst.context().clone();
    replay(cmds, start, |op| match op {
        Op::Clip(r) => dst.set_clip(Some(r)),
        Op::Draw(DrawCmd::Rect { rect, color }) => dst.fill_rect(*rect, *color),
        Op::Draw(DrawCmd::RectOutline { rect, thickness, color }) => dst.rect_outline(*rect, *thickness, *color),
        Op::Draw(DrawCmd::Text { x, y, text, px, color, font: f }) => {
            if let Some(f) = font(fonts, *f) {
                dst.draw_text(f, text, *x, *y, *px, *color);
            }
        }
        Op::Draw(DrawCmd::Layout { x, y, layout, lines, color }) => {
            dst.draw_layout_lines(set, layout, *x, *y, lines.clone(), Some(*color));
        }
        Op::Draw(DrawCmd::Image { rect, image, src, tint }) => {
            let (img, slot) = match image.0.checked_sub(super::OWNED_BASE) {
                Some(i) => match owned.get_mut(i as usize) {
                    Some(Some(o)) => (&o.surface, &mut o.gpu),
                    _ => return,
                },
                None => {
                    let i = (image.0 as usize).wrapping_sub(1);
                    let (Some(img), Some(slot)) = (images.get(i), gpu_images.get_mut(i)) else { return };
                    (img, slot)
                }
            };
            // Upload on first use, and again for a canvas on another GPU context (never over a pinned image).
            let pinned = slot.as_ref().is_some_and(|g| g.pinned);
            if !pinned && slot.as_ref().is_none_or(|g| !Arc::ptr_eq(g.image.context(), &ctx)) {
                *slot = GpuImage::from_surface(&ctx, img).ok().map(|image| super::GpuSlot { image, pinned: false });
            }
            if let Some(g) = slot.as_ref().filter(|g| Arc::ptr_eq(g.image.context(), &ctx)) {
                dst.blit_ex(&g.image, rect.x as f32, rect.y as f32, &image_options(*rect, *src, *tint));
            }
        }
        Op::Draw(_) => {}
    });
}

/// A fill and outline in one state's colours.
fn boxed(cmds: &mut Vec<DrawCmd>, rect: Rect, colors: &super::StateColors, style: &WidgetStyle, scale: f32) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    if colors.background.a > 0 {
        cmds.push(DrawCmd::Rect { rect, color: colors.background });
    }
    if style.border_width > 0.0 && colors.border.a > 0 {
        let thickness = ((style.border_width * scale).round() as i32).max(1);
        cmds.push(DrawCmd::RectOutline { rect, thickness, color: colors.border });
    }
}

/// A split's bars.
fn split_bars(ui: &Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, style: &WidgetStyle) {
    let n = ui.node(id).expect("drawn widgets are live");
    for p in &n.parts {
        let (hovered, held) = ui.part_state(id, p.kind);
        boxed(cmds, p.rect, style.colors(n.enabled, held, hovered), style, ui.scale);
    }
}

/// A tabs' header bar: each header (the selected one pressed) and a line under them in the selected colour.
fn tab_headers(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let n = ui.node(id).expect("drawn widgets are live");
    let (style, s, font, enabled) = (ui.theme.tab, ui.scale, n.font, n.enabled);
    let selected = ui.selected_tab(id);
    let parts = n.parts.clone();
    let px = style.text_px * s;
    for p in &parts {
        match p.kind {
            PartKind::TabStrip => {
                let line = ((style.border_width * s).round() as i32).max(1);
                let color = style.colors(enabled, true, false).background;
                let r = p.rect;
                if color.a > 0 && r.w > 0 && r.h > line {
                    cmds.push(DrawCmd::Rect { rect: Rect { x: r.x, y: r.y + r.h - line, w: r.w, h: line }, color });
                }
            }
            PartKind::Tab(page) => {
                let (hovered, held) = ui.part_state(id, p.kind);
                let on = enabled && ui.is_enabled(page);
                let colors = *style.colors(on, held || selected == Some(page), hovered);
                boxed(cmds, p.rect, &colors, &style, s);
                let title = ui.node(page).map(|n| n.title.clone()).unwrap_or_default();
                if !title.is_empty() && colors.text.a > 0 {
                    let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&title, px);
                    let x = p.rect.x + (style.padding.left * s).round() as i32;
                    let y = p.rect.y + (style.padding.top * s).round() as i32;
                    let overflow = x as i64 + tw as i64 > p.rect.x as i64 + p.rect.w as i64
                        || y as i64 + th as i64 > p.rect.y as i64 + p.rect.h as i64;
                    let cmd = DrawCmd::Text { x, y, text: title, px, color: colors.text, font };
                    push_text(cmds, overflow.then_some(p.rect), cmd);
                }
            }
            PartKind::TabClose(page) => {
                let (hovered, held) = ui.part_state(id, p.kind);
                let on = enabled && ui.is_enabled(page);
                let tab = *style.colors(on, selected == Some(page), false);
                if hovered || held {
                    let c = style.colors(on, held, true).background;
                    cmds.push(DrawCmd::Rect { rect: p.rect, color: c });
                }
                cross(cmds, p.rect, tab.text, s);
            }
            _ => {}
        }
    }
}

/// An x across the middle of `r` (inset by a quarter), drawn as runs of small squares, `scale` pixels thick.
fn cross(cmds: &mut Vec<DrawCmd>, r: Rect, color: Color, scale: f32) {
    let inset = r.w.min(r.h) / 4;
    let n = (r.w.min(r.h) - 2 * inset).max(1);
    let t = (scale.round() as i32).max(1);
    let (x0, y0) = (r.x + (r.w - n) / 2, r.y + (r.h - n) / 2);
    for i in 0..n {
        for (x, y) in [(x0 + i, y0 + i), (x0 + n - 1 - i, y0 + i)] {
            cmds.push(DrawCmd::Rect { rect: Rect { x: x - t / 2, y: y - t / 2, w: t, h: t }, color });
        }
    }
}

/// A floating window's title bar: filled in the border colour, with its first stack's selected panel's title.
fn float_title(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId, colors: &super::StateColors, style: &WidgetStyle) {
    let n = ui.node(id).expect("drawn widgets are live");
    let Some(bar) = n.parts.iter().find(|p| p.kind == PartKind::Title).map(|p| p.rect) else { return };
    let (font, s) = (n.font, ui.scale);
    if colors.border.a > 0 && bar.w > 0 && bar.h > 0 {
        cmds.push(DrawCmd::Rect { rect: bar, color: colors.border });
    }
    let title = ui.float_title_text(id);
    if title.is_empty() || colors.text.a == 0 {
        return;
    }
    let px = style.text_px * s;
    let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&title, px);
    let x = bar.x + (style.padding.left * s).round() as i32;
    let y = bar.y + (style.padding.top * s).round() as i32;
    let overflow =
        x as i64 + tw as i64 > bar.x as i64 + bar.w as i64 || y as i64 + th as i64 > bar.y as i64 + bar.h as i64;
    push_text(cmds, overflow.then_some(bar), DrawCmd::Text { x, y, text: title, px, color: colors.text, font });
}

/// A dialog's title bar: a strip across its top (inside its border) in the `dialog_title` style, the title at the
/// style's padding.
fn dialog_title(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let n = ui.node(id).expect("drawn widgets are live");
    let (font, s, r, enabled) = (n.font, ui.scale, n.lrect, n.enabled);
    let own = n.style.unwrap_or(ui.theme.dialog);
    let title = ui.text(id).unwrap_or("").to_string();
    let th = ui.dialog_title_h(id);
    let style = ui.theme.dialog_title;
    let colors = *style.colors(enabled, false, false);
    let b = if own.border_width > 0.0 { ((own.border_width * s).round() as i32).max(1) } else { 0 };
    let full = super::layout::prect(s, [r[0], r[1], r[2], r[1] + th]);
    let bar = Rect { x: full.x + b, y: full.y + b, w: (full.w - 2 * b).max(0), h: (full.h - b).max(0) };
    if colors.background.a > 0 && bar.w > 0 && bar.h > 0 {
        cmds.push(DrawCmd::Rect { rect: bar, color: colors.background });
    }
    if title.is_empty() || colors.text.a == 0 {
        return;
    }
    let px = style.text_px * s;
    let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&title, px);
    let x = full.x + (style.padding.left * s).round() as i32;
    let y = full.y + (style.padding.top * s).round() as i32;
    let overflow =
        x as i64 + tw as i64 > bar.x as i64 + bar.w as i64 || y as i64 + th as i64 > bar.y as i64 + bar.h as i64;
    push_text(cmds, overflow.then_some(bar), DrawCmd::Text { x, y, text: title, px, color: colors.text, font });
}

/// During a dock drag: the preview of where the panel lands (or the floating window it would make), then the drop
/// targets, each with a mark showing where it puts the panel.
fn dock_drag(ui: &Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let Some(Drag::Dock { dock, piece, at, grab, start }) = ui.drag else { return };
    if dock != id || !ui.contains(piece) {
        return;
    }
    let (style, s) = (ui.theme.dock_preview, ui.scale);
    let p = [at.0, at.1];
    let drop = ui.drop_target(dock, piece, p);
    let float_piece = ui.kind(piece) == Some(super::WidgetKind::Float);
    let ghost = [p[0] - grab.0, p[1] - grab.1, p[0] - grab.0 + start[2], p[1] - grab.1 + start[3]];
    let preview = match drop {
        Some((_, r)) => Some(r),
        None => (!float_piece).then_some(ghost),
    };
    if let Some(r) = preview {
        boxed(cmds, super::layout::prect(s, r), &style.pressed, &style, s);
    }
    let squares = ui.compass(dock, piece, p);
    let hot = squares.iter().rposition(|(_, sq)| super::dock::inside(*sq, p));
    for (i, (t, sq)) in squares.iter().enumerate() {
        let c = style.colors(true, false, Some(i) == hot);
        let r = super::layout::prect(s, *sq);
        boxed(cmds, r, c, &style, s);
        let q = r.w / 4;
        let (w, h) = (r.w - 2 * q, r.h - 2 * q);
        let mark = match t {
            super::DockTarget::Split { side, .. } => match side {
                super::DockSide::Left => Rect { x: r.x + q, y: r.y + q, w: w / 2, h },
                super::DockSide::Right => Rect { x: r.x + q + w - w / 2, y: r.y + q, w: w / 2, h },
                super::DockSide::Top => Rect { x: r.x + q, y: r.y + q, w, h: h / 2 },
                super::DockSide::Bottom => Rect { x: r.x + q, y: r.y + q + h - h / 2, w, h: h / 2 },
            },
            _ => Rect { x: r.x + q, y: r.y + q, w, h },
        };
        if c.text.a > 0 && mark.w > 0 && mark.h > 0 {
            cmds.push(DrawCmd::Rect { rect: mark, color: c.text });
        }
    }
}

/// A scroll box's scrollbars: tracks, then thumbs inset by the style's padding.
fn scrollbars(ui: &Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let n = ui.node(id).expect("drawn widgets are live");
    let (style, s) = (ui.theme.scrollbar, ui.scale);
    let track = |a: usize| n.parts.iter().find(|p| p.kind == PartKind::Track(a));
    for p in &n.parts {
        match p.kind {
            PartKind::Track(_) => {
                let c = style.colors(n.enabled, false, false);
                if c.background.a > 0 && p.rect.w > 0 && p.rect.h > 0 {
                    cmds.push(DrawCmd::Rect { rect: p.rect, color: c.background });
                }
            }
            PartKind::Thumb(a) => {
                let (hovered, held) = ui.part_state(id, p.kind);
                let c = style.colors(n.enabled, held, hovered);
                // Inset across the bar by the padding, and along it within the track.
                let pad = style.padding;
                let r = p.rect;
                let (l, t, rr, b) = (
                    (pad.left * s).round() as i32,
                    (pad.top * s).round() as i32,
                    (pad.right * s).round() as i32,
                    (pad.bottom * s).round() as i32,
                );
                let inner = Rect { x: r.x + l, y: r.y + t, w: r.w - l - rr, h: r.h - t - b };
                let inner = track(a).map_or(inner, |tr| intersect(inner, tr.rect));
                if c.text.a > 0 && inner.w > 0 && inner.h > 0 {
                    cmds.push(DrawCmd::Rect { rect: inner, color: c.text });
                }
            }
            _ => {}
        }
    }
}
