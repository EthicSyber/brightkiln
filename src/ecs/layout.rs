//! Component layouts: field kinds, values, the [`Component`] trait and the `bk_component!` macro.

use super::Entity;
use crate::collide::Vec2;
use crate::Color;
use std::fmt;

/// Names a registered component type in one [`crate::ecs::World`]; numbered from 1 in registration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ComponentId(pub u32);

/// What a field holds. Runtime-registered components store their fields as little-endian bytes (the layout of a C
/// struct with the same fields in order, on every supported machine); text fields are kept beside the bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// One byte, 0 or 1.
    Bool,
    /// A signed 32-bit integer.
    I32,
    /// An unsigned 32-bit integer.
    U32,
    /// A 32-bit float.
    F32,
    /// Two f32: x then y.
    Vec2,
    /// Four bytes: r, g, b, a.
    Color,
    /// The 64 bits of an [`Entity`].
    Entity,
    /// A u32 index into these option names.
    Enum(Vec<String>),
    /// A string (no bytes in the layout).
    Text,
}

impl FieldKind {
    /// Bytes the field takes in a runtime component (0 for text).
    pub fn size(&self) -> usize {
        match self {
            FieldKind::Bool => 1,
            FieldKind::I32 | FieldKind::U32 | FieldKind::F32 | FieldKind::Color | FieldKind::Enum(_) => 4,
            FieldKind::Vec2 | FieldKind::Entity => 8,
            FieldKind::Text => 0,
        }
    }

    /// The field's alignment in a runtime component.
    pub fn align(&self) -> usize {
        match self {
            FieldKind::Bool | FieldKind::Color | FieldKind::Text => 1,
            FieldKind::Entity => 8,
            _ => 4,
        }
    }

    /// The value a new component starts with: false, 0, the first option, an empty string, no entity.
    pub fn default_value(&self) -> Value {
        match self {
            FieldKind::Bool => Value::Bool(false),
            FieldKind::I32 => Value::I32(0),
            FieldKind::U32 => Value::U32(0),
            FieldKind::F32 => Value::F32(0.0),
            FieldKind::Vec2 => Value::Vec2(Vec2::ZERO),
            FieldKind::Color => Value::Color(Color::new(0, 0, 0, 0)),
            FieldKind::Entity => Value::Entity(Entity::default()),
            FieldKind::Enum(_) => Value::Enum(0),
            FieldKind::Text => Value::Text(String::new()),
        }
    }

    /// True when `value` can be stored in a field of this kind (an enum index must name an option).
    pub fn fits(&self, value: &Value) -> bool {
        match (self, value) {
            (FieldKind::Enum(options), Value::Enum(i)) => (*i as usize) < options.len(),
            (FieldKind::Bool, Value::Bool(_))
            | (FieldKind::I32, Value::I32(_))
            | (FieldKind::U32, Value::U32(_))
            | (FieldKind::F32, Value::F32(_))
            | (FieldKind::Vec2, Value::Vec2(_))
            | (FieldKind::Color, Value::Color(_))
            | (FieldKind::Entity, Value::Entity(_))
            | (FieldKind::Text, Value::Text(_)) => true,
            _ => false,
        }
    }
}

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A bool.
    Bool(bool),
    /// An i32.
    I32(i32),
    /// A u32.
    U32(u32),
    /// An f32.
    F32(f32),
    /// A vector.
    Vec2(Vec2),
    /// A colour.
    Color(Color),
    /// An entity.
    Entity(Entity),
    /// An option index.
    Enum(u32),
    /// Text.
    Text(String),
}

/// A field's name and kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDef {
    /// The field's name.
    pub name: String,
    /// Its kind.
    pub kind: FieldKind,
}

impl FieldDef {
    /// A field with this name and kind.
    pub fn new(name: &str, kind: FieldKind) -> FieldDef {
        FieldDef { name: name.to_string(), kind }
    }
}

/// A Rust type that can be a component field: how it maps to a [`Value`]. Implemented for `bool`, `i32`, `u32`,
/// `f32`, [`Vec2`], [`Color`], [`Entity`] and `String`; implement it for your own enums with
/// [`FieldKind::Enum`].
pub trait FieldType: Sized {
    /// The field kind this type maps to.
    fn kind() -> FieldKind;
    /// This value as a [`Value`].
    fn to_value(&self) -> Value;
    /// `None` when the value is of another kind (or names no option).
    fn from_value(value: &Value) -> Option<Self>;
}

macro_rules! field_type {
    ($t:ty, $kind:ident, $var:ident) => {
        impl FieldType for $t {
            fn kind() -> FieldKind {
                FieldKind::$kind
            }
            fn to_value(&self) -> Value {
                Value::$var(self.clone())
            }
            fn from_value(value: &Value) -> Option<Self> {
                match value {
                    Value::$var(v) => Some(v.clone()),
                    _ => None,
                }
            }
        }
    };
}
field_type!(bool, Bool, Bool);
field_type!(i32, I32, I32);
field_type!(u32, U32, U32);
field_type!(f32, F32, F32);
field_type!(Vec2, Vec2, Vec2);
field_type!(Color, Color, Color);
field_type!(Entity, Entity, Entity);
field_type!(String, Text, Text);

/// A Rust component type. Usually made with [`crate::bk_component!`], which also lists its fields so inspectors,
/// saving and the C and Python APIs can reach them; a hand-written impl may list only some fields (or none).
///
/// ```
/// use brightkiln::ecs::{Component, World};
///
/// #[derive(Default)]
/// struct Secret(u64);
///
/// impl Component for Secret {
///     fn name() -> &'static str {
///         "Secret"
///     }
/// }
///
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Secret(7));
/// assert_eq!(world.get::<Secret>(e).map(|s| s.0), Some(7));
/// ```
pub trait Component: Default + Send + 'static {
    /// The component's name: letters, digits and `_`, not starting with a digit, unique in a world.
    fn name() -> &'static str;

    /// The fields that can be read and written by index.
    fn fields() -> Vec<FieldDef> {
        Vec::new()
    }

    /// The value of field `field` (an index into [`Component::fields`]).
    fn get(&self, field: usize) -> Option<Value> {
        let _ = field;
        None
    }

    /// Store `value` in field `field`; false when it does not fit.
    fn set(&mut self, field: usize, value: &Value) -> bool {
        let _ = (field, value);
        false
    }
}

/// Defines a struct with named fields and implements [`ecs::Component`](crate::ecs::Component) for it, listing
/// every field (each field's type must implement [`ecs::FieldType`](crate::ecs::FieldType)). The component's name
/// is the struct's name. The struct must implement `Default` (derive it).
///
/// ```
/// use brightkiln::bk_component;
/// use brightkiln::ecs::{Component, Value, World};
///
/// bk_component! {
///     /// Hit points.
///     #[derive(Clone, Debug, Default, PartialEq)]
///     pub struct Health {
///         pub hp: i32,
///         pub max: i32,
///     }
/// }
///
/// assert_eq!(Health::name(), "Health");
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Health { hp: 3, max: 5 });
/// let id = world.component_id::<Health>().unwrap();
/// world.set_field(e, id, 0, &Value::I32(4)).unwrap();
/// assert_eq!(world.get::<Health>(e), Some(&Health { hp: 4, max: 5 }));
/// ```
#[macro_export]
macro_rules! bk_component {
    (
        $(#[$m:meta])*
        $v:vis struct $name:ident {
            $($(#[$fm:meta])* $fv:vis $f:ident : $t:ty),* $(,)?
        }
    ) => {
        $(#[$m])*
        $v struct $name {
            $($(#[$fm])* $fv $f: $t),*
        }

        impl $crate::ecs::Component for $name {
            fn name() -> &'static str {
                stringify!($name)
            }

            fn fields() -> ::std::vec::Vec<$crate::ecs::FieldDef> {
                ::std::vec![$($crate::ecs::FieldDef::new(stringify!($f), <$t as $crate::ecs::FieldType>::kind())),*]
            }

            #[allow(unused_variables, unused_mut, unused_assignments)]
            fn get(&self, field: usize) -> ::std::option::Option<$crate::ecs::Value> {
                let mut index = 0usize;
                $(
                    if field == index {
                        return ::std::option::Option::Some($crate::ecs::FieldType::to_value(&self.$f));
                    }
                    index += 1;
                )*
                ::std::option::Option::None
            }

            #[allow(unused_variables, unused_mut, unused_assignments)]
            fn set(&mut self, field: usize, value: &$crate::ecs::Value) -> bool {
                let mut index = 0usize;
                $(
                    if field == index {
                        return match <$t as $crate::ecs::FieldType>::from_value(value) {
                            ::std::option::Option::Some(v) => {
                                self.$f = v;
                                true
                            }
                            ::std::option::Option::None => false,
                        };
                    }
                    index += 1;
                )*
                false
            }
        }
    };
}

/// Why an ECS call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EcsError {
    /// The entity is not alive.
    DeadEntity,
    /// No component with that id (or name).
    UnknownComponent,
    /// The component has no such field.
    UnknownField,
    /// The value does not fit the field.
    WrongKind,
    /// The entity does not have that component.
    Missing,
    /// A component, field or option name that is not 1 to 64 letters, digits or `_` starting with a letter or `_`.
    BadName(String),
    /// Another component already has this name.
    NameTaken(String),
    /// Two fields (or two options of one enum) share this name.
    DuplicateName(String),
    /// More than 255 fields, or an enum without options.
    BadLayout,
    /// Raw bytes are only for runtime-registered components.
    RustComponent,
    /// The bytes have the wrong length or hold an invalid bool or enum.
    BadBytes,
    /// The commands were made by another world.
    OtherWorld,
    /// The new parent is the entity itself or one of its descendants.
    Cycle,
    /// No event kind with that id (or name).
    UnknownEvent,
    /// A schedule already has a system with this name.
    SystemNameTaken(String),
    /// A schedule has no system with this name.
    UnknownSystem(String),
}

impl fmt::Display for EcsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EcsError::DeadEntity => f.write_str("the entity is not alive"),
            EcsError::UnknownComponent => f.write_str("no such component"),
            EcsError::UnknownField => f.write_str("the component has no such field"),
            EcsError::WrongKind => f.write_str("the value does not fit the field"),
            EcsError::Missing => f.write_str("the entity does not have that component"),
            EcsError::BadName(n) => {
                write!(f, "bad name {n:?}: use 1 to 64 letters, digits or _, not starting with a digit")
            }
            EcsError::NameTaken(n) => write!(f, "component name {n:?} is already used"),
            EcsError::DuplicateName(n) => write!(f, "name {n:?} is used twice"),
            EcsError::BadLayout => f.write_str("a component has at most 255 fields and every enum needs options"),
            EcsError::RustComponent => f.write_str("raw bytes are only for runtime-registered components"),
            EcsError::BadBytes => f.write_str("the bytes have the wrong length or an invalid bool or enum"),
            EcsError::OtherWorld => f.write_str("the commands belong to another world"),
            EcsError::Cycle => f.write_str("an entity cannot become a child of itself or of its descendants"),
            EcsError::UnknownEvent => f.write_str("no such event kind"),
            EcsError::SystemNameTaken(n) => write!(f, "system name {n:?} is already used"),
            EcsError::UnknownSystem(n) => write!(f, "no system named {n:?}"),
        }
    }
}

impl std::error::Error for EcsError {}

/// True for 1 to 64 ASCII letters, digits or `_`, not starting with a digit.
pub(crate) fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    s.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A registered component: its name and fields and, for runtime components, where each field sits in the bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentInfo {
    name: String,
    fields: Vec<FieldDef>,
    offsets: Vec<Option<usize>>,
    size: usize,
    rust: bool,
}

impl ComponentInfo {
    pub(crate) fn build(name: &str, fields: Vec<FieldDef>, rust: bool) -> Result<ComponentInfo, EcsError> {
        if !valid_name(name) {
            return Err(EcsError::BadName(name.to_string()));
        }
        if fields.len() > 255 {
            return Err(EcsError::BadLayout);
        }
        for (i, f) in fields.iter().enumerate() {
            if !valid_name(&f.name) {
                return Err(EcsError::BadName(f.name.clone()));
            }
            if fields[..i].iter().any(|g| g.name == f.name) {
                return Err(EcsError::DuplicateName(f.name.clone()));
            }
            if let FieldKind::Enum(options) = &f.kind {
                if options.is_empty() {
                    return Err(EcsError::BadLayout);
                }
                for (j, o) in options.iter().enumerate() {
                    if !valid_name(o) {
                        return Err(EcsError::BadName(o.clone()));
                    }
                    if options[..j].contains(o) {
                        return Err(EcsError::DuplicateName(o.clone()));
                    }
                }
            }
        }
        let mut offsets = Vec::with_capacity(fields.len());
        let mut size: usize = 0;
        let mut max_align = 1;
        for f in &fields {
            if rust || f.kind == FieldKind::Text {
                offsets.push(None);
                continue;
            }
            let a = f.kind.align();
            max_align = max_align.max(a);
            size = size.next_multiple_of(a);
            offsets.push(Some(size));
            size += f.kind.size();
        }
        size = size.next_multiple_of(max_align);
        Ok(ComponentInfo { name: name.to_string(), fields, offsets, size, rust })
    }

    /// The component's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its fields, in order.
    pub fn fields(&self) -> &[FieldDef] {
        &self.fields
    }

    /// The index of the field with this name.
    pub fn field(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }

    /// Where field `field` starts in a runtime component's bytes (`None` for text fields and Rust components).
    pub fn offset(&self, field: usize) -> Option<usize> {
        self.offsets.get(field).copied().flatten()
    }

    /// The byte size of a runtime component (fields aligned as in C, rounded up to the largest alignment); 0 for
    /// Rust components.
    pub fn size(&self) -> usize {
        self.size
    }

    /// True for a Rust type, false for a component registered at run time.
    pub fn is_rust(&self) -> bool {
        self.rust
    }
}

pub(crate) fn encode(kind: &FieldKind, value: &Value, out: &mut [u8]) {
    match value {
        Value::Bool(b) => out[0] = *b as u8,
        Value::I32(v) => out[..4].copy_from_slice(&v.to_le_bytes()),
        Value::U32(v) | Value::Enum(v) => out[..4].copy_from_slice(&v.to_le_bytes()),
        Value::F32(v) => out[..4].copy_from_slice(&v.to_le_bytes()),
        Value::Vec2(v) => {
            out[..4].copy_from_slice(&v.x.to_le_bytes());
            out[4..8].copy_from_slice(&v.y.to_le_bytes());
        }
        Value::Color(c) => out[..4].copy_from_slice(&[c.r, c.g, c.b, c.a]),
        Value::Entity(e) => out[..8].copy_from_slice(&e.to_bits().to_le_bytes()),
        Value::Text(_) => {}
    }
    let _ = kind;
}

fn four(b: &[u8]) -> [u8; 4] {
    [b[0], b[1], b[2], b[3]]
}

/// The value stored in `b`, or `None` for a bool other than 0 or 1 or an enum index naming no option.
pub(crate) fn decode(kind: &FieldKind, b: &[u8]) -> Option<Value> {
    Some(match kind {
        FieldKind::Bool => match b[0] {
            0 => Value::Bool(false),
            1 => Value::Bool(true),
            _ => return None,
        },
        FieldKind::I32 => Value::I32(i32::from_le_bytes(four(b))),
        FieldKind::U32 => Value::U32(u32::from_le_bytes(four(b))),
        FieldKind::F32 => Value::F32(f32::from_le_bytes(four(b))),
        FieldKind::Vec2 => Value::Vec2(Vec2::new(f32::from_le_bytes(four(b)), f32::from_le_bytes(four(&b[4..])))),
        FieldKind::Color => Value::Color(Color::new(b[0], b[1], b[2], b[3])),
        FieldKind::Entity => {
            let mut e = [0; 8];
            e.copy_from_slice(&b[..8]);
            Value::Entity(Entity::from_bits(u64::from_le_bytes(e)))
        }
        FieldKind::Enum(options) => {
            let i = u32::from_le_bytes(four(b));
            if (i as usize) >= options.len() {
                return None;
            }
            Value::Enum(i)
        }
        FieldKind::Text => Value::Text(String::new()),
    })
}
