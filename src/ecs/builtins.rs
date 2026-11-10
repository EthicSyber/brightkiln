//! Built-in game components (movement, sprites, animation, physics bodies, particle emitters, camera following)
//! and the events their syncs send.

use super::{Entity, FieldKind, FieldType, Transform2D, Value, World};
use crate::collide::{shape_area, BodyDef, BodyKind, Shape, Vec2, ALL_LAYERS, DEFAULT_LAYER};
use crate::Color;

fn options(names: &[&str]) -> FieldKind {
    FieldKind::Enum(names.iter().map(|s| s.to_string()).collect())
}

impl FieldType for BodyKind {
    fn kind() -> FieldKind {
        options(&["static", "kinematic", "dynamic"])
    }
    fn to_value(&self) -> Value {
        Value::Enum(match self {
            BodyKind::Static => 0,
            BodyKind::Kinematic => 1,
            BodyKind::Dynamic => 2,
        })
    }
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Enum(0) => Some(BodyKind::Static),
            Value::Enum(1) => Some(BodyKind::Kinematic),
            Value::Enum(2) => Some(BodyKind::Dynamic),
            _ => None,
        }
    }
}

/// The shape of a [`Collider`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColliderShape {
    /// A rectangle `size.x` by `size.y`, centred on the entity's position plus the offset.
    #[default]
    Rect,
    /// A circle of radius `size.x`, centred on the entity's position plus the offset.
    Circle,
    /// The segment from the entity's position plus the offset to that point plus `size`.
    Segment,
}

impl FieldType for ColliderShape {
    fn kind() -> FieldKind {
        options(&["rect", "circle", "segment"])
    }
    fn to_value(&self) -> Value {
        Value::Enum(*self as u32)
    }
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Enum(0) => Some(ColliderShape::Rect),
            Value::Enum(1) => Some(ColliderShape::Circle),
            Value::Enum(2) => Some(ColliderShape::Segment),
            _ => None,
        }
    }
}

crate::bk_component! {
    /// Movement in units per second (`linear`) and degrees per second clockwise (`angular`), applied to the
    /// [`Transform2D`] by [`integrate_velocity`]. On an entity with a [`Body`] the physics moves it instead, and
    /// [`PhysicsSync`](super::PhysicsSync) keeps `linear` equal to the body's velocity (a write to it sets the
    /// body's).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Velocity {
        /// Units per second.
        pub linear: Vec2,
        /// Degrees per second, clockwise on screen.
        pub angular: f32,
    }
}

crate::bk_component! {
    /// An image drawn at the entity's world transform (see [`sprite_draws`](super::sprite_draws)). `image` is a
    /// number of the app's choosing naming the image; `frame` picks a frame of that image's sprite sheet (the whole
    /// image when it has none). `pivot` is the point of the frame, in its pixels, that lands on the entity's position
    /// and that it turns and scales about. Higher `z` draws later (on top). Default: white tint, visible.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Sprite {
        /// The app's number for the image.
        pub image: u32,
        /// The frame of the image's sprite sheet.
        pub frame: u32,
        /// The point of the frame, in its pixels, that lands on the entity and that it turns and scales about.
        pub pivot: Vec2,
        /// Multiplies the image's colours.
        pub tint: Color,
        /// Flips it left to right.
        pub flip_x: bool,
        /// Flips it top to bottom.
        pub flip_y: bool,
        /// Drawing order: higher draws later (on top).
        pub z: i32,
        /// Drawn or not.
        pub visible: bool,
    }
}

impl Default for Sprite {
    fn default() -> Self {
        Sprite {
            image: 0,
            frame: 0,
            pivot: Vec2::ZERO,
            tint: Color::new(255, 255, 255, 255),
            flip_x: false,
            flip_y: false,
            z: 0,
            visible: true,
        }
    }
}

impl Sprite {
    /// The whole of image `image` (or frame 0 of its sheet), pivot at the top left.
    pub fn new(image: u32) -> Sprite {
        Sprite { image, ..Sprite::default() }
    }
}

crate::bk_component! {
    /// Plays a clip registered with [`AnimSync`](super::AnimSync) by name, setting the entity's [`Sprite::frame`]:
    /// `time` (seconds into the clip) advances by the step times `speed` while `playing`. A clip played once stops
    /// at its end: `playing` turns false and [`AnimFinished`] is sent. Default: speed 1, playing.
    #[derive(Clone, Debug, PartialEq)]
    pub struct SpriteAnim {
        /// The clip's name.
        pub clip: String,
        /// Seconds into the clip.
        pub time: f32,
        /// How fast time advances (1 is normal).
        pub speed: f32,
        /// Advancing or paused.
        pub playing: bool,
    }
}

impl Default for SpriteAnim {
    fn default() -> Self {
        SpriteAnim { clip: String::new(), time: 0.0, speed: 1.0, playing: true }
    }
}

impl SpriteAnim {
    /// Play clip `clip` from the start.
    pub fn new(clip: &str) -> SpriteAnim {
        SpriteAnim { clip: clip.to_string(), ..SpriteAnim::default() }
    }
}

crate::bk_component! {
    /// The id of the body [`PhysicsSync`](super::PhysicsSync) made for the entity's [`Collider`] in its
    /// [`collide::World`](crate::collide::World), which owns the body. Kept by the sync (not saved in world text).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Body {
        /// The body's id in the physics world.
        pub id: u32,
    }
}

impl Body {
    /// The body's id in the physics world.
    pub fn body_id(&self) -> crate::collide::BodyId {
        crate::collide::ShapeId(self.id)
    }
}

crate::bk_component! {
    /// A physics body for the entity, made and kept in step by [`PhysicsSync`](super::PhysicsSync) (see
    /// [`ColliderShape`] for `shape`, `size` and `offset`). The other fields are those of
    /// [`BodyDef`](crate::collide::BodyDef). The body does not turn or scale with the entity. Default: a 16 by 16
    /// static rectangle with `BodyDef`'s defaults.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Collider {
        /// The shape (see [`ColliderShape`]).
        pub shape: ColliderShape,
        /// The shape's size (see [`ColliderShape`]).
        pub size: Vec2,
        /// Where the shape sits from the entity's position.
        pub offset: Vec2,
        /// Static, kinematic or dynamic.
        pub kind: BodyKind,
        /// Mass per square unit, used when `mass` is 0.
        pub density: f32,
        /// Mass (0: worked out from `density`).
        pub mass: f32,
        /// Bounciness.
        pub restitution: f32,
        /// Friction.
        pub friction: f32,
        /// How strongly gravity pulls it (1 is normal).
        pub gravity_scale: f32,
        /// Its collision layer bits.
        pub layer: u32,
        /// The layers it collides with.
        pub mask: u32,
        /// A sensor reports touches but does not push.
        pub sensor: bool,
    }
}

impl Default for Collider {
    fn default() -> Self {
        Collider {
            shape: ColliderShape::Rect,
            size: Vec2::new(16.0, 16.0),
            offset: Vec2::ZERO,
            kind: BodyKind::Static,
            density: 1.0,
            mass: 0.0,
            restitution: 0.0,
            friction: 0.5,
            gravity_scale: 1.0,
            layer: DEFAULT_LAYER,
            mask: ALL_LAYERS,
            sensor: false,
        }
    }
}

impl Collider {
    /// A `w` by `h` rectangle of this kind, centred on the entity.
    pub fn rect(kind: BodyKind, w: f32, h: f32) -> Collider {
        Collider { kind, size: Vec2::new(w, h), ..Collider::default() }
    }

    /// A circle of this kind and radius, centred on the entity.
    pub fn circle(kind: BodyKind, radius: f32) -> Collider {
        Collider { kind, shape: ColliderShape::Circle, size: Vec2::new(radius, 0.0), ..Collider::default() }
    }

    /// Where the body's centre is relative to the entity's position.
    pub fn anchor(&self) -> Vec2 {
        match self.shape {
            ColliderShape::Segment => self.offset + self.size * 0.5,
            _ => self.offset,
        }
    }

    /// The shape for an entity at `pos`.
    pub fn shape_at(&self, pos: Vec2) -> Shape {
        let o = pos + self.offset;
        match self.shape {
            ColliderShape::Rect => {
                Shape::rect(o.x - self.size.x * 0.5, o.y - self.size.y * 0.5, self.size.x, self.size.y)
            }
            ColliderShape::Circle => Shape::circle(o, self.size.x),
            ColliderShape::Segment => Shape::segment(o, o + self.size),
        }
    }

    /// The mass a dynamic body gets: `mass` when above 0, else `density` times the shape's area.
    pub fn body_mass(&self) -> f32 {
        if self.mass > 0.0 {
            self.mass
        } else {
            self.density * shape_area(&self.shape_at(Vec2::ZERO))
        }
    }

    /// The body for an entity at `pos`.
    pub fn body_def(&self, pos: Vec2, velocity: Vec2, user_data: u64) -> BodyDef {
        BodyDef {
            velocity,
            mass: self.mass,
            density: self.density,
            restitution: self.restitution,
            friction: self.friction,
            gravity_scale: self.gravity_scale,
            layer: self.layer,
            mask: self.mask,
            sensor: self.sensor,
            user_data,
            ..BodyDef::new(self.kind, self.shape_at(pos))
        }
    }
}

crate::bk_component! {
    /// A particle emitter made by [`EmitterSync`](super::EmitterSync) from the preset named `preset`, kept at the
    /// entity's position plus `offset` (turned and scaled with the entity, which also sets the emitter's angle, when
    /// `follow_angle`). `id` is the emitter's id in the sync's [`ParticleSet`](crate::particles::ParticleSet), 0
    /// until it is made; set it to 0 to start a new one. When the entity or this component goes, a `linger`ing
    /// emitter stops and its particles live out their lives; otherwise they vanish at once. Default: lingering.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Emitter {
        /// The preset's name.
        pub preset: String,
        /// The emitter's id in the sync's particle set (0 until it is made).
        pub id: u32,
        /// Where the emitter sits from the entity.
        pub offset: Vec2,
        /// Turn and scale the offset with the entity, and set the emitter's angle from it.
        pub follow_angle: bool,
        /// When it goes, let its particles live out their lives.
        pub linger: bool,
    }
}

impl Default for Emitter {
    fn default() -> Self {
        Emitter { preset: String::new(), id: 0, offset: Vec2::ZERO, follow_angle: false, linger: true }
    }
}

impl Emitter {
    /// An emitter from preset `preset`.
    pub fn new(preset: &str) -> Emitter {
        Emitter { preset: preset.to_string(), ..Emitter::default() }
    }
}

crate::bk_component! {
    /// Makes [`CameraSync`](super::CameraSync)'s camera follow the entity's position plus `offset`. Of the `active`
    /// ones the highest `priority` wins (the first in query order on a tie). Default: active.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct CameraFollow {
        /// Where the camera looks from the entity.
        pub offset: Vec2,
        /// Of the active follows, the highest priority wins.
        pub priority: i32,
        /// Whether this follow counts.
        pub active: bool,
    }
}

impl Default for CameraFollow {
    fn default() -> Self {
        CameraFollow { offset: Vec2::ZERO, priority: 0, active: true }
    }
}

crate::bk_component! {
    /// Event (kind 5): two bodies started (`begin`) or stopped touching, sent by
    /// [`PhysicsSync`](super::PhysicsSync); `a` owns the body with the smaller id. A body the sync did not make
    /// gives no entity (`Entity::default()`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Contact {
        /// The entity owning the body with the smaller id.
        pub a: Entity,
        /// The other entity.
        pub b: Entity,
        /// True when they start touching, false when they stop.
        pub begin: bool,
    }
}

crate::bk_component! {
    /// Event (kind 6): a [`SpriteAnim`] playing a clip once reached its end.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct AnimFinished {
        /// The entity whose clip ended.
        pub entity: Entity,
    }
}

/// Move every entity that has a [`Velocity`] and a [`Transform2D`] but no [`Body`] by its velocity for `dt` seconds.
/// Angles stay below 360 degrees in size.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{integrate_velocity, Transform2D, Velocity, World};
///
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Transform2D::default());
/// world.insert(e, Velocity { linear: Vec2::new(60.0, 0.0), angular: 90.0 });
/// integrate_velocity(&mut world, 0.5);
/// let t = world.get::<Transform2D>(e).unwrap();
/// assert_eq!((t.pos, t.angle), (Vec2::new(30.0, 0.0), 45.0));
/// ```
pub fn integrate_velocity(world: &mut World, dt: f32) {
    if !dt.is_finite() {
        return;
    }
    for (_, (mut t, v)) in world.query_mut::<(&mut Transform2D, &Velocity)>().without::<Body>() {
        if v.linear != Vec2::ZERO {
            t.pos += v.linear * dt;
        }
        if v.angular != 0.0 {
            let mut a = t.angle + v.angular * dt;
            if a.abs() >= 360.0 {
                a -= 360.0 * (a / 360.0).trunc();
            }
            t.angle = a;
        }
    }
}
