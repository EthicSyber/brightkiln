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
fn content_box(ui: &Ui, id: WidgetId) -> Rect {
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
        let rect = n.rect;
        if colors.background.a > 0 && rect.w > 0 && rect.h > 0 {
            cmds.push(DrawCmd::Rect { rect, color: colors.background });
        }
        if style.border_width > 0.0 && colors.border.a > 0 {
            let thickness = ((style.border_width * ui.scale).round() as i32).max(1);
            cmds.push(DrawCmd::RectOutline { rect, thickness, color: colors.border });
        }
        match &n.content {
            Content::Label(t) | Content::Button(t) if !t.is_empty() && colors.text.a > 0 => {
                let (text, font) = (t.clone(), n.font);
                let centred = matches!(n.content, Content::Button(_));
                let px = style.text_px * ui.scale;
                let cb = content_box(ui, id);
                let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&text, px);
                // Centred in buttons; text too wide for its box starts at the left so its beginning shows.
                let x = if centred && tw <= cb.w { cb.x + (cb.w - tw) / 2 } else { cb.x };
                let y = if centred { cb.y + (cb.h - th).div_euclid(2) } else { cb.y };
                let overflow = tw > cb.w || th > cb.h;
                if overflow {
                    cmds.push(DrawCmd::PushClip(rect));
                }
                cmds.push(DrawCmd::Text { x, y, text, px, color: colors.text, font });
                if overflow {
                    cmds.push(DrawCmd::PopClip);
                }
            }
            Content::Image(image, tint) => {
                let (image, tint) = (*image, *tint);
                let cb = content_box(ui, id);
                if let Ok(img) = ui.image(image) {
                    let src = Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 };
                    if cb.w > 0 && cb.h > 0 && src.w > 0 && src.h > 0 {
                        cmds.push(DrawCmd::Image { rect: cb, image, src, tint });
                    }
                }
            }
            _ => {}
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
            // Upload on first use, and again for a canvas on another GPU context.
            if slot.as_ref().is_none_or(|g| !Arc::ptr_eq(g.context(), &ctx)) {
                *slot = GpuImage::from_surface(&ctx, img).ok();
            }
            if let Some(g) = slot {
                dst.blit_ex(g, rect.x as f32, rect.y as f32, &image_options(*rect, *src, *tint));
            }
        }
        Op::Draw(_) => {}
    });
}
