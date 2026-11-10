//! Drawing [`Sprite`]s: a sorted list of what to draw, and helpers that draw it.

use super::builtins::Sprite;
use super::transform::{GlobalTransform2D, Transform2D};
use super::{Entity, World};
use crate::anim::SpriteSheet;
use crate::camera::Camera2D;
use crate::collide::Vec2;
use crate::sprite::BlitOptions;
use crate::Surface;

/// One sprite to draw, from [`sprite_draws`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteDraw {
    /// The entity.
    pub entity: Entity,
    /// [`Sprite::image`].
    pub image: u32,
    /// [`Sprite::frame`].
    pub frame: u32,
    /// [`Sprite::z`].
    pub z: i32,
    /// Where the pivot lands, in world units.
    pub pos: Vec2,
    /// Pivot, scale, angle, flips and tint from the sprite and the entity's world transform (`area` is `None`: the
    /// draw helpers take it from the image's sheet).
    pub opts: BlitOptions,
}

/// The visible sprites in drawing order: by [`Sprite::z`], ties in hierarchy order (roots in order, each entity
/// before its children, children in order). World transforms are computed from the [`Transform2D`]s as
/// [`propagate_transforms`](super::propagate_transforms) would, so they need not be propagated first.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{sprite_draws, Sprite, Transform2D, World};
///
/// let mut world = World::new();
/// let back = world.spawn();
/// world.insert(back, Transform2D::at(Vec2::new(5.0, 5.0)));
/// world.insert(back, Sprite { z: -1, ..Sprite::new(1) });
/// let hero = world.spawn();
/// world.insert(hero, Transform2D::at(Vec2::new(10.0, 20.0)));
/// world.insert(hero, Sprite::new(2));
/// let hat = world.spawn();
/// world.insert(hat, Transform2D::at(Vec2::new(0.0, -8.0)));
/// world.insert(hat, Sprite::new(3));
/// world.set_parent(hat, Some(hero), 0).unwrap();
/// let draws = sprite_draws(&world);
/// assert_eq!(draws.iter().map(|d| d.image).collect::<Vec<_>>(), [1, 2, 3]);
/// assert_eq!(draws[2].pos, Vec2::new(10.0, 12.0));
/// ```
pub fn sprite_draws(world: &World) -> Vec<SpriteDraw> {
    let mut out = Vec::new();
    let mut stack: Vec<(Entity, Option<GlobalTransform2D>)> =
        world.roots().into_iter().rev().map(|r| (r, None)).collect();
    while let Some((e, pg)) = stack.pop() {
        let mut g = pg;
        if let Some(t) = world.get::<Transform2D>(e) {
            g = Some(match pg {
                Some(p) => p.compose(t),
                None => (*t).into(),
            });
        }
        if let Some(s) = world.get::<Sprite>(e).filter(|s| s.visible) {
            let gt = g.unwrap_or_default();
            out.push(SpriteDraw {
                entity: e,
                image: s.image,
                frame: s.frame,
                z: s.z,
                pos: gt.pos,
                opts: BlitOptions {
                    pivot: (s.pivot.x, s.pivot.y),
                    scale: (gt.scale.x, gt.scale.y),
                    angle: gt.angle,
                    flip_x: s.flip_x,
                    flip_y: s.flip_y,
                    tint: s.tint,
                    ..BlitOptions::default()
                },
            });
        }
        for c in world.children(e).into_iter().rev() {
            stack.push((c, g));
        }
    }
    out.sort_by_key(|d| d.z);
    out
}

/// The `blit_ex` position and options for `d` drawn from an image of `size` pixels with this sheet (`None` for the
/// whole image), through `camera` if any. `None` when there is nothing to draw: the frame is not in the sheet, or
/// the camera sees none of it.
pub fn place_sprite(
    d: &SpriteDraw,
    size: (u32, u32),
    sheet: Option<&SpriteSheet>,
    camera: Option<&Camera2D>,
) -> Option<(f32, f32, BlitOptions)> {
    let mut opts = d.opts;
    opts.area = match sheet {
        Some(s) => Some(s.frame(d.frame)?),
        None => None,
    };
    match camera {
        Some(c) => c.place(size, d.pos, &opts),
        None => Some((d.pos.x, d.pos.y, opts)),
    }
}

/// Draw `draws` in order onto `target`, through `camera` if any (otherwise world units are pixels). `images` gives
/// the image (and its sheet, if it has one) for a [`SpriteDraw::image`]; sprites whose image it doesn't know are
/// skipped.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{draw_sprites, sprite_draws, Sprite, Transform2D, World};
/// use brightkiln::{Color, Surface};
///
/// let mut dot = Surface::new(2, 2);
/// dot.fill(Color::new(255, 0, 0, 255));
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Transform2D::at(Vec2::new(3.0, 4.0)));
/// world.insert(e, Sprite::new(7));
/// let mut screen = Surface::new(8, 8);
/// draw_sprites(&mut screen, &sprite_draws(&world), None, &|image| (image == 7).then_some((&dot, None)));
/// assert_eq!(screen.get(3, 4), Some(Color::new(255, 0, 0, 255)));
/// assert_eq!(screen.get(5, 4), Some(Color::new(0, 0, 0, 0)));
/// ```
pub fn draw_sprites<'a>(
    target: &mut Surface,
    draws: &[SpriteDraw],
    camera: Option<&Camera2D>,
    images: &dyn Fn(u32) -> Option<(&'a Surface, Option<&'a SpriteSheet>)>,
) {
    for d in draws {
        if let Some((img, sheet)) = images(d.image) {
            if let Some((x, y, o)) = place_sprite(d, (img.width(), img.height()), sheet, camera) {
                target.blit_ex(img, x, y, &o);
            }
        }
    }
}

/// [`draw_sprites`] onto a GPU canvas (the same pixels within rounding).
#[cfg(feature = "gpu")]
pub fn draw_sprites_gpu<'a>(
    target: &mut crate::gpu::Canvas,
    draws: &[SpriteDraw],
    camera: Option<&Camera2D>,
    images: &dyn Fn(u32) -> Option<(&'a crate::gpu::GpuImage, Option<&'a SpriteSheet>)>,
) {
    for d in draws {
        if let Some((img, sheet)) = images(d.image) {
            if let Some((x, y, o)) = place_sprite(d, (img.width(), img.height()), sheet, camera) {
                target.blit_ex(img, x, y, &o);
            }
        }
    }
}
