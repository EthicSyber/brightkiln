//! The draw list: what the UI looks like as renderer-independent commands in physical pixels, and the two renderers
//! (software and GPU) that draw it the same way.

use super::{intersect, Content, FontId, ImageId, Ui, WidgetId, ROOT};
use crate::sprite::BlitOptions;
use crate::surface::{Color, Rect, Surface};
use crate::text::Font;

/// One drawing step, in physical pixels. Commands are drawn in order, alpha-blended.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    /// A filled rectangle.
    Rect {
        rect: Rect,
        color: Color,
    },
    /// A rectangle outline drawn inward, `thickness` pixels wide.
    RectOutline {
        rect: Rect,
        thickness: i32,
        color: Color,
    },
    /// Text with its top-left corner at (x, y), at `px` pixels, laid out as [`Font::draw`] does.
    Text {
        x: i32,
        y: i32,
        text: String,
        px: f32,
        color: Color,
        font: FontId,
    },
    /// The `src` part of a registered image, stretched over `rect`, its colours multiplied by `tint`.
    Image {
        rect: Rect,
        image: ImageId,
        src: Rect,
        tint: Color,
    },
    /// Limit what follows (until the matching `PopClip`) to this rectangle, within any limit already in effect.
    PushClip(Rect),
    PopClip,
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

pub(super) fn build(ui: &mut Ui) {
    let mut cmds = Vec::new();
    // Enter(id) draws a widget and queues its children; Exit closes a container's clip.
    enum Visit {
        Enter(WidgetId),
        Exit,
    }
    let mut stack = vec![Visit::Enter(ROOT)];
    while let Some(v) = stack.pop() {
        let id = match v {
            Visit::Enter(id) => id,
            Visit::Exit => {
                cmds.push(DrawCmd::PopClip);
                continue;
            }
        };
        let n = ui.node(id).expect("the tree holds live widgets");
        if !n.visible {
            continue;
        }
        let style = n.style.unwrap_or(*ui.theme.for_kind(n.content.kind()));
        let colors = *style.colors(n.enabled, ui.is_pressed(id), ui.is_hovered(id));
        let (rect, font, content) = (n.rect, n.font, n.content.clone());
        let thickness = ((style.border_width * ui.scale).round() as i32).max(1);
        let border = style.border_width > 0.0 && colors.border.a > 0;
        // Checkboxes and sliders draw the background and border on their parts, not over the whole widget.
        if !matches!(content, Content::Checkbox(..) | Content::Slider(_)) {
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
            Content::Label(text) | Content::Button(text) if !text.is_empty() && colors.text.a > 0 => {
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
                if checked && colors.text.a > 0 && side > 2 * inset {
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
            Content::TextInput(t) => {
                let cb = content_box(ui, id);
                let f = &mut ui.fonts[font.0 as usize - 1];
                let (tw, th) = f.measure(&t.text, px);
                let caret_x = f.measure(&t.text[..t.caret], px).0;
                let caret_w = (ui.scale.round() as i32).max(1);
                // Scroll so the caret shows, and no further than the text needs.
                let mut scroll = t.scroll;
                if caret_x - scroll > cb.w - caret_w {
                    scroll = caret_x - (cb.w - caret_w);
                }
                if caret_x < scroll {
                    scroll = caret_x;
                }
                scroll = scroll.min((tw + caret_w - cb.w).max(0)).max(0);
                if let Some(Content::TextInput(st)) = ui.nodes[id.0 as usize - 1].as_mut().map(|n| &mut n.content) {
                    st.scroll = scroll;
                }
                let y = cb.y + (cb.h - th).div_euclid(2);
                cmds.push(DrawCmd::PushClip(cb));
                if !t.text.is_empty() && colors.text.a > 0 {
                    cmds.push(DrawCmd::Text { x: cb.x - scroll, y, text: t.text, px, color: colors.text, font });
                }
                if ui.focus == Some(id) && colors.text.a > 0 {
                    let caret = Rect { x: cb.x - scroll + caret_x, y, w: caret_w, h: th };
                    cmds.push(DrawCmd::Rect { rect: caret, color: colors.text });
                }
                cmds.push(DrawCmd::PopClip);
            }
            _ => {}
        }
        if ui.focus == Some(id) && ui.theme.focus.a > 0 && rect.w > 0 && rect.h > 0 {
            let thickness = ((2.0 * ui.scale).round() as i32).max(1);
            cmds.push(DrawCmd::RectOutline { rect, thickness, color: ui.theme.focus });
        }
        let n = ui.node(id).expect("the tree holds live widgets");
        if n.content.kind().is_container() && n.children.iter().any(|&c| ui.is_visible(c)) {
            cmds.push(DrawCmd::PushClip(rect));
            stack.push(Visit::Exit);
            stack.extend(n.children.iter().rev().map(|&c| Visit::Enter(c)));
        }
    }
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

pub(super) fn render_surface(cmds: &[DrawCmd], fonts: &mut [Font], images: &[Surface], dst: &mut Surface) {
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
        Op::Draw(DrawCmd::Image { rect, image, src, tint }) => {
            if let Some(img) = images.get((image.0 as usize).wrapping_sub(1)) {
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
    images: &[Surface],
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
        Op::Draw(DrawCmd::Image { rect, image, src, tint }) => {
            let i = (image.0 as usize).wrapping_sub(1);
            let (Some(img), Some(slot)) = (images.get(i), gpu_images.get_mut(i)) else { return };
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
