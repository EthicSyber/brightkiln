//! C interface to the UI's property inspectors and widget animation (see `ui/inspector.rs` and `ui/anim.rs` for how
//! they behave; the conventions are those of `ffi_ui.rs`).
//!
//! **Callbacks**: an inspector's properties come from a `BkUiPropertySource`, a struct of C function pointers plus a
//! `user` pointer handed back to each. They run while the Ui is locked, on the thread of the call that needs them, so
//! a callback cannot call into the same Ui: such a call is `BK_ERR_INVALID` ("inside a property callback"). The Ui
//! keeps the struct until it is replaced or cleared, the inspector is removed or the Ui is freed, then calls
//! `release` (if set).

use crate::ffi_collide::{fail, invalid, out, put, run, yes};
use crate::ffi_tiles::text;
use crate::ffi_ui::{callback, err, live, maybe, missing, new_id, ok, read, with, BkUi};
use crate::ui::{Anim, AnimProp, Ease, PropValue, Property, PropertySource, Ui, UiError, WidgetId, WidgetKind};
use crate::{Color, BK_ERR_NULL, BK_OK};
use std::os::raw::{c_char, c_void};

/// A header that folds the deeper properties after it.
pub const BK_UI_PROP_GROUP: u32 = 0;
/// A checkbox.
pub const BK_UI_PROP_BOOL: u32 = 1;
/// A number: a slider when both bounds are finite, else a text input.
pub const BK_UI_PROP_NUMBER: u32 = 2;
/// A text input.
pub const BK_UI_PROP_TEXT: u32 = 3;
/// One of a list of options.
pub const BK_UI_PROP_CHOICE: u32 = 4;
/// A colour: a swatch and a `#rrggbbaa` text input.
pub const BK_UI_PROP_COLOR: u32 = 5;
/// 2 to 4 numbers side by side.
pub const BK_UI_PROP_VECTOR: u32 = 6;

/// Animates the drawn position: `to` is `[dx, dy]` in logical pixels (hit tests and clips unchanged).
pub const BK_UI_ANIM_OFFSET: u32 = 0;
/// Animates the opacity of the widget and its children: `to` is `[a]`, 0 to 1.
pub const BK_UI_ANIM_OPACITY: u32 = 1;
/// Animates a tint of the background: `to` is `[r, g, b, a]` (0 to 255; alpha 0 is none).
pub const BK_UI_ANIM_TINT: u32 = 2;
/// Animates the size: `to` is `[w, h]` in logical pixels (the widget's sizes become fixed).
pub const BK_UI_ANIM_SIZE: u32 = 3;
/// Animates a scroll box's offset: `to` is `[x, y]` (scrolling by the user cancels it).
pub const BK_UI_ANIM_SCROLL: u32 = 4;
/// Animates a slider's value: `to` is `[v]` (no `BK_UI_EVENT_CHANGED`; dragging by the user cancels it).
pub const BK_UI_ANIM_VALUE: u32 = 5;

/// Easing: constant speed.
pub const BK_UI_EASE_LINEAR: u32 = 0;
/// Easing: starts slowly.
pub const BK_UI_EASE_IN_QUAD: u32 = 1;
/// Easing: ends slowly (what most UI motion uses).
pub const BK_UI_EASE_OUT_QUAD: u32 = 2;
/// Easing: starts and ends slowly.
pub const BK_UI_EASE_IN_OUT_QUAD: u32 = 3;
/// Easing: overshoots a little, then settles.
pub const BK_UI_EASE_OUT_BACK: u32 = 4;
/// Easing: stays at the start, then jumps to the end.
pub const BK_UI_EASE_STEP: u32 = 5;

/// One property of an inspector while a `BkUiPropertySource` fills it (only valid inside that call): set it with
/// `bk_ui_property_*`.
#[allow(dead_code)]
pub struct BkUiProperty {
    _private: [u8; 0],
}

/// A value the user edited, handed to `BkUiPropertySource.set` (only valid inside that call). Fields its kind does not
/// use are 0 (`text` null).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BkUiPropValue {
    /// `BK_UI_PROP_*`.
    pub kind: u32,
    /// `BK_UI_PROP_NUMBER`: the value.
    pub number: f32,
    /// `BK_UI_PROP_NUMBER` and `_VECTOR`: the bounds (infinite for none) and step (0 for any value).
    pub min: f32,
    /// The upper bound.
    pub max: f32,
    /// The step (0 for any value).
    pub step: f32,
    /// `BK_UI_PROP_TEXT`: `text_len` bytes of UTF-8 (not NUL-terminated).
    pub text: *const c_char,
    /// The text's length in bytes.
    pub text_len: usize,
    /// `BK_UI_PROP_CHOICE`: the option picked. `BK_UI_PROP_BOOL`: 1 or 0.
    pub index: usize,
    /// `BK_UI_PROP_COLOR`: `0xRRGGBBAA`.
    pub color: u32,
    /// `BK_UI_PROP_VECTOR`: the first `len` (2 to 4) values.
    pub values: [f32; 4],
    /// How many of `values` are used.
    pub len: u32,
}

/// Where an inspector's properties come from: the app's data. `count` and `property` are required; `set` and
/// `release` may be null (null `set`: every edit is refused). The answers must not change until
/// `bk_ui_inspector_refresh`, except for a property `set` just accepted.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkUiPropertySource {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// How many properties there are.
    pub count: Option<unsafe extern "C" fn(user: *mut c_void) -> usize>,
    /// Fill property `index` with `bk_ui_property_*` calls (it comes as a group at depth 0 with key 0 and no name).
    pub property: Option<unsafe extern "C" fn(user: *mut c_void, index: usize, property: *mut BkUiProperty)>,
    /// The user edited property `key` to `*value`: 1 to accept it (`BK_UI_EVENT_EDITED` follows and the property is
    /// read again), 0 to refuse it (the editor goes back to the property's value).
    pub set: Option<unsafe extern "C" fn(user: *mut c_void, key: u64, value: *const BkUiPropValue) -> i32>,
    /// Called once when the Ui lets go of the source.
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// A value as C sees it; `text` points into `v`.
fn c_value(v: &PropValue) -> BkUiPropValue {
    let zero = BkUiPropValue {
        kind: BK_UI_PROP_GROUP,
        number: 0.0,
        min: 0.0,
        max: 0.0,
        step: 0.0,
        text: std::ptr::null(),
        text_len: 0,
        index: 0,
        color: 0,
        values: [0.0; 4],
        len: 0,
    };
    match v {
        PropValue::Group => zero,
        PropValue::Bool(b) => BkUiPropValue { kind: BK_UI_PROP_BOOL, index: usize::from(*b), ..zero },
        PropValue::Number { value, min, max, step } => {
            BkUiPropValue { kind: BK_UI_PROP_NUMBER, number: *value, min: *min, max: *max, step: *step, ..zero }
        }
        PropValue::Text(t) => {
            BkUiPropValue { kind: BK_UI_PROP_TEXT, text: t.as_ptr() as *const c_char, text_len: t.len(), ..zero }
        }
        PropValue::Choice { index, .. } => BkUiPropValue { kind: BK_UI_PROP_CHOICE, index: *index, ..zero },
        PropValue::Color(c) => BkUiPropValue { kind: BK_UI_PROP_COLOR, color: c.to_u32(), ..zero },
        PropValue::Vector { values, len, min, max, step } => BkUiPropValue {
            kind: BK_UI_PROP_VECTOR,
            values: *values,
            len: u32::from(*len),
            min: *min,
            max: *max,
            step: *step,
            ..zero
        },
    }
}

/// A C property source as a [`PropertySource`].
struct CProps(BkUiPropertySource);

// SAFETY: the caller of `bk_ui_set_inspector_source` promises the callbacks and `user` may be used from any thread
// that calls into the Ui (one at a time: the Ui is locked around every call).
unsafe impl Send for CProps {}

impl PropertySource for CProps {
    fn count(&self) -> usize {
        let f = self.0.count.expect("checked when set");
        // SAFETY: the callback was given by the caller for this purpose.
        callback("property", || unsafe { f(self.0.user) })
    }

    fn property(&self, index: usize, out: &mut Property) {
        let f = self.0.property.expect("checked when set");
        *out = Property::default(); // the C callback sets only what it needs
        let p = out as *mut Property as *mut BkUiProperty;
        // SAFETY: as in `count`; `p` lives for the call.
        callback("property", || unsafe { f(self.0.user, index, p) });
    }

    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        let Some(f) = self.0.set else { return false };
        let c = c_value(value);
        // SAFETY: as in `count`; `c` and the text it points to live for the call.
        callback("property", || unsafe { f(self.0.user, key, &c) }) != 0
    }
}

impl Drop for CProps {
    fn drop(&mut self) {
        if let Some(f) = self.0.release {
            // SAFETY: as in `count`; called once.
            callback("property", || unsafe { f(self.0.user) });
        }
    }
}

fn prop_arg<'a>(p: *mut BkUiProperty) -> Result<&'a mut Property, i32> {
    // SAFETY: a non-null property is one handed to a property callback, live for that call.
    unsafe { (p as *mut Property).as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, "the property is null"))
}

fn set_value(p: *mut BkUiProperty, v: PropValue) -> i32 {
    run(|| {
        prop_arg(p)?.value = v;
        Ok(BK_OK)
    })
}

/// `id` if it is a live inspector.
fn insp(u: &Ui, id: u32) -> Result<WidgetId, i32> {
    let w = live(u, id)?;
    match u.kind(w) {
        Some(WidgetKind::Inspector) => Ok(w),
        _ => Err(err(UiError::WrongKind)),
    }
}

fn anim_prop(p: u32) -> Result<AnimProp, i32> {
    use AnimProp::*;
    const ALL: [AnimProp; 6] = [Offset, Opacity, Tint, Size, Scroll, Value];
    ALL.get(p as usize).copied().ok_or_else(|| invalid(format!("{p} is not a BK_UI_ANIM_* value")))
}

fn ease(e: u32) -> Result<Ease, i32> {
    use Ease::*;
    const ALL: [Ease; 6] = [Linear, InQuad, OutQuad, InOutQuad, OutBack, Step];
    ALL.get(e as usize).copied().ok_or_else(|| invalid(format!("{e} is not a BK_UI_EASE_* value")))
}

fn anim(prop: u32, to: *const f32, duration: f32, delay: f32, ease_: u32) -> Result<Anim, i32> {
    let p = anim_prop(prop)?;
    let e = ease(ease_)?;
    let to = read(to as *const [f32; 4], "target")?;
    Ok(Anim::new(p, *to, duration).ease(e).delay(delay))
}

// ------------------------------------------------------------------ property setters

/// Sets a property's key (unique in the inspector, stable while the property exists).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_set_key(property: *mut BkUiProperty, key: u64) -> i32 {
    run(|| {
        prop_arg(property)?.key = key;
        Ok(BK_OK)
    })
}

/// Sets a property's name (`len` bytes of UTF-8), shown in the name column.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_set_name(property: *mut BkUiProperty, name: *const c_char, len: usize) -> i32 {
    run(|| {
        let p = prop_arg(property)?;
        p.name = text(name, len, "name")?.to_string();
        Ok(BK_OK)
    })
}

/// Sets how far a property is indented (0 to 255): properties deeper than a group just before them belong to it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_set_depth(property: *mut BkUiProperty, depth: u32) -> i32 {
    run(|| {
        let p = prop_arg(property)?;
        p.depth = u8::try_from(depth).map_err(|_| invalid("a property's depth is 0 to 255"))?;
        Ok(BK_OK)
    })
}

/// Makes a property shown but not editable (not 0) or editable (0).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_set_read_only(property: *mut BkUiProperty, read_only: i32) -> i32 {
    run(|| {
        prop_arg(property)?.read_only = read_only != 0;
        Ok(BK_OK)
    })
}

/// Makes a property a group header (the default).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_group(property: *mut BkUiProperty) -> i32 {
    set_value(property, PropValue::Group)
}

/// Makes a property a checkbox, checked if `value` is not 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_bool(property: *mut BkUiProperty, value: i32) -> i32 {
    set_value(property, PropValue::Bool(value != 0))
}

/// Makes a property a number from `min` to `max` (infinite for no bound) on `step` (0 for any value).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_number(
    property: *mut BkUiProperty,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
) -> i32 {
    set_value(property, PropValue::number(value, min, max, step))
}

/// Makes a property a text (`len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_text(property: *mut BkUiProperty, value: *const c_char, len: usize) -> i32 {
    run(|| {
        let t = text(value, len, "text")?.to_string();
        prop_arg(property)?.value = PropValue::Text(t);
        Ok(BK_OK)
    })
}

/// Makes a property a choice with option `index` picked; add the options with `bk_ui_property_add_option`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_choice(property: *mut BkUiProperty, index: usize) -> i32 {
    set_value(property, PropValue::Choice { index, options: Vec::new() })
}

/// Adds a choice's next option (`len` bytes of UTF-8), after `bk_ui_property_choice`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_add_option(
    property: *mut BkUiProperty,
    option: *const c_char,
    len: usize,
) -> i32 {
    run(|| {
        let t = text(option, len, "option")?.to_string();
        match &mut prop_arg(property)?.value {
            PropValue::Choice { options, .. } => options.push(t),
            _ => return Err(invalid("options are added after bk_ui_property_choice")),
        }
        Ok(BK_OK)
    })
}

/// Makes a property a colour (`0xRRGGBBAA`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_color(property: *mut BkUiProperty, rgba: u32) -> i32 {
    set_value(property, PropValue::Color(Color::from_u32(rgba)))
}

/// Makes a property a vector of the `len` (2 to 4) floats at `values`, each from `min` to `max` (infinite for no
/// bound) on `step` (0 for any value).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_property_vector(
    property: *mut BkUiProperty,
    values: *const f32,
    len: usize,
    min: f32,
    max: f32,
    step: f32,
) -> i32 {
    run(|| {
        if !(2..=4).contains(&len) {
            return Err(invalid("a vector has 2 to 4 values"));
        }
        if values.is_null() {
            return Err(fail(BK_ERR_NULL, "the values are null"));
        }
        let mut v = [0.0; 4];
        // SAFETY: the caller promises `len` readable floats at a non-null `values`.
        v[..len].copy_from_slice(unsafe { std::slice::from_raw_parts(values, len) });
        prop_arg(property)?.value = PropValue::Vector { values: v, len: len as u8, min, max, step };
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ inspectors

/// Adds a property inspector (a column of name and editor rows, empty until it has a source); its id to `*id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_inspector(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_inspector(WidgetId(parent)), id))
}

/// Gives an inspector its properties (null: none) and reads them. The Ui keeps a copy of `*source`; the one it had is
/// released.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_inspector_source(ui: *mut BkUi, id: u32, source: *const BkUiPropertySource) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        match maybe(source) {
            None => ok(u.set_inspector_source(w, None)),
            Some(s) => {
                if s.count.is_none() || s.property.is_none() {
                    return Err(fail(BK_ERR_NULL, "a property source needs its count and property callbacks"));
                }
                ok(u.set_inspector_source(w, Some(Box::new(CProps(s)))))
            }
        }
    })
}

/// Reads an inspector's properties again (after the data changed), keeping focus and folding where it can.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_inspector_refresh(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        ok(u.inspector_refresh(w))
    })
}

/// The editor widget of property `key` to `*widget` (its first one for a vector): returns 1, or writes 0 and returns
/// 0 if no property has that key or its row is not built (under a collapsed group).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_inspector_widget(ui: *const BkUi, id: u32, key: u64, widget: *mut u32) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        let o = out(widget, "the widget id")?;
        let found = u.inspector_widget(w, key);
        *o = found.map_or(0, |x| x.0);
        Ok(yes(found.is_some()))
    })
}

/// Sets the width of an inspector's name column in logical pixels (the default is 120).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_inspector_name_width(ui: *mut BkUi, id: u32, width: f32) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        ok(u.set_inspector_name_width(w, width))
    })
}

/// The width of an inspector's name column to `*width`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_inspector_name_width(ui: *const BkUi, id: u32, width: *mut f32) -> i32 {
    with(ui, |u| {
        let o = out(width, "the width")?;
        *o = u.inspector_name_width(insp(u, id)?).ok_or_else(|| missing(u, id))?;
        Ok(BK_OK)
    })
}

/// Expands (not 0) or collapses (0) the group `key` without queuing an event.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_inspector_expanded(ui: *mut BkUi, id: u32, key: u64, expanded: i32) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        ok(u.set_inspector_expanded(w, key, expanded != 0))
    })
}

/// Whether the group `key` is expanded, to `*expanded` (1 or 0): returns 1, or writes 0 and returns 0 if there is no
/// such group.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_inspector_expanded(ui: *const BkUi, id: u32, key: u64, expanded: *mut i32) -> i32 {
    with(ui, |u| {
        let w = insp(u, id)?;
        let o = out(expanded, "the answer")?;
        let e = u.inspector_expanded(w, key);
        *o = yes(e == Some(true));
        Ok(yes(e.is_some()))
    })
}

// ------------------------------------------------------------------ animation

/// Animates property `prop` (`BK_UI_ANIM_*`) of a widget from its current value to the 4 floats at `to` (unused ones
/// ignored) over `duration` seconds after `delay` seconds, eased `ease` (`BK_UI_EASE_*`), replacing any animation of
/// the same property. It moves only with `bk_ui_step`; `BK_UI_EVENT_ANIM_DONE` comes when it ends. Its id (from 1)
/// to `*anim` (may be null).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn bk_ui_animate(
    ui: *mut BkUi,
    id: u32,
    prop: u32,
    to: *const f32,
    duration: f32,
    delay: f32,
    ease_: u32,
    anim_out: *mut u32,
) -> i32 {
    with(ui, |u| {
        let a = anim(prop, to, duration, delay, ease_)?;
        put(anim_out, u.animate(WidgetId(id), a).map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Stops a widget's animation of `prop` where it is (no event; nothing to stop is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_cancel_anim(ui: *mut BkUi, id: u32, prop: u32) -> i32 {
    with(ui, |u| {
        let p = anim_prop(prop)?;
        ok(u.cancel_anim(WidgetId(id), p))
    })
}

/// Jumps every animation of a widget to its end (`BK_UI_EVENT_ANIM_DONE` for each, in the order they started).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_finish_anims(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| ok(u.finish_anims(WidgetId(id))))
}

/// 1 if any animation of a widget is running or waiting (theme transitions included), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_animating(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.animating(live(u, id)?))))
}

/// A widget's current value of `prop` to the 4 floats at `value` (unused ones 0): returns 1, or writes zeros and
/// returns 0 if the widget does not have that property (`BK_UI_ANIM_SCROLL` on a widget that does not scroll,
/// `BK_UI_ANIM_VALUE` on one that is not a slider).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_anim_value(ui: *const BkUi, id: u32, prop: u32, value: *mut f32) -> i32 {
    with(ui, |u| {
        let p = anim_prop(prop)?;
        let w = live(u, id)?;
        let o = out(value as *mut [f32; 4], "the values")?;
        let v = u.anim_value(w, p);
        *o = v.unwrap_or([0.0; 4]);
        Ok(yes(v.is_some()))
    })
}

/// Animates the last immediate call's widget as `bk_ui_animate` does, but only when `to` differs from where its
/// `prop` is going (the running animation's target, else its current value), so calling it every frame starts it once.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_animate(
    ui: *mut BkUi,
    prop: u32,
    to: *const f32,
    duration: f32,
    delay: f32,
    ease_: u32,
) -> i32 {
    with(ui, |u| {
        let a = anim(prop, to, duration, delay, ease_)?;
        ok(u.imm_animate(a))
    })
}
