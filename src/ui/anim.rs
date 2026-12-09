//! Widget animation: tracks advanced only by [`Ui::step`], the draw-time effects they drive (offset, opacity,
//! tint) and the theme's built-in transitions (hover fade, tab slide, floating window fade).

use super::{check, len_ok, Content, Size, StateColors, Ui, UiError, UiEvent, UiEventKind, WidgetId, ROOT};
use crate::sprite::div255;
use crate::surface::Color;
use std::collections::{BTreeMap, BTreeSet};

/// How an animation moves from its start to its end: the share of the way covered for a share `t` of its time.
/// Only `+ - * /` are used, so results are the same wherever the same steps are taken.
///
/// ```
/// use brightkiln::ui::Ease;
/// assert_eq!(Ease::Linear.apply(0.25), 0.25);
/// assert_eq!(Ease::InQuad.apply(0.5), 0.25);
/// assert_eq!(Ease::OutQuad.apply(0.5), 0.75);
/// assert!(Ease::OutBack.apply(0.8) > 1.0); // overshoots, then settles
/// assert_eq!(Ease::Step.apply(0.99), 0.0);
/// for e in [Ease::Linear, Ease::InQuad, Ease::OutQuad, Ease::InOutQuad, Ease::OutBack, Ease::Step] {
///     assert_eq!((e.apply(0.0), e.apply(1.0)), (0.0, 1.0));
/// }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ease {
    /// Constant speed.
    Linear,
    /// Starts slowly: `t * t`.
    InQuad,
    /// Ends slowly: `t * (2 - t)` (the default).
    #[default]
    OutQuad,
    /// Starts and ends slowly.
    InOutQuad,
    /// Ends slowly after overshooting the end by about 10%.
    OutBack,
    /// Stays at the start, then jumps to the end when the time is up.
    Step,
}

impl Ease {
    /// The eased share for `t` (limited to 0..=1; NaN counts as 0). 0 gives 0 and 1 gives 1 exactly.
    pub fn apply(self, t: f32) -> f32 {
        if t.is_nan() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        match self {
            Ease::Linear => t,
            Ease::InQuad => t * t,
            Ease::OutQuad => t * (2.0 - t),
            Ease::InOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    let u = 1.0 - t;
                    1.0 - 2.0 * u * u
                }
            }
            Ease::OutBack => {
                const C1: f32 = 1.70158;
                let u = t - 1.0;
                1.0 + (C1 + 1.0) * u * u * u + C1 * u * u
            }
            Ease::Step => 0.0,
        }
    }
}

/// What an animation changes on its widget (see [`Anim`] for what its `to` values mean).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimProp {
    /// A translation of the widget and its children when drawn, `[dx, dy]` in logical pixels. Layout, clipping by
    /// the ancestors and hit tests are unchanged (clicks still land where the widget is laid out). 0, 0 at first.
    Offset,
    /// `[a]` from 0 to 1, multiplied into the alpha of every colour the widget and its children draw (each command
    /// on its own, so overlapping parts show through each other). 1 at first.
    Opacity,
    /// `[r, g, b, a]` from 0 to 255: the widget's background colour (in every state) is mixed toward `r g b`
    /// (opaque) by `a / 255`. Alpha 0 is no tint (as at first); between alpha 0 and more, only alpha moves.
    Tint,
    /// `[width, height]` in logical pixels: the widget's size becomes `Fixed` and the layout runs again each step.
    /// It starts from its fixed sizes, or its laid-out size for an axis that is not fixed. Not for the root.
    Size,
    /// `[x, y]`: a scroll box's, view's or text area's scroll offset (0 or more; the layout limits it). The user's
    /// scrolling cancels it.
    Scroll,
    /// `[value]`: a slider's value, kept in its range (on its step only at the end). Queues no `Changed` event; the
    /// user's dragging cancels it.
    Value,
}

/// One animation for [`Ui::animate`]: its property, where it goes, how long it takes after how long a wait, and
/// how it eases. `to` holds 1, 2 or 4 numbers by property ([`AnimProp`]); the unused ones are ignored.
///
/// ```
/// use brightkiln::ui::{Anim, AnimProp, Ease};
/// let a = Anim::offset(0.0, -20.0, 0.25).ease(Ease::OutBack).delay(0.1);
/// assert_eq!((a.prop, a.to, a.duration, a.delay, a.ease), (AnimProp::Offset, [0.0, -20.0, 0.0, 0.0], 0.25, 0.1, Ease::OutBack));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anim {
    /// The property that moves.
    pub prop: AnimProp,
    /// The value it moves to (the first one to four values are used, as the property needs).
    pub to: [f32; 4],
    /// Seconds from start to end (0 to 1e6; 0 jumps at the first step after the delay).
    pub duration: f32,
    /// Seconds to wait before starting (0 to 1e6); the property is left alone meanwhile.
    pub delay: f32,
    /// How it moves over time.
    pub ease: Ease,
}

impl Anim {
    /// An animation of `prop` to `to` over `duration` seconds, eased [`Ease::OutQuad`], with no delay.
    pub fn new(prop: AnimProp, to: [f32; 4], duration: f32) -> Self {
        Self { prop, to, duration, delay: 0.0, ease: Ease::OutQuad }
    }
    /// Move by `dx`, `dy` logical pixels when drawn ([`AnimProp::Offset`]).
    pub fn offset(dx: f32, dy: f32, duration: f32) -> Self {
        Self::new(AnimProp::Offset, [dx, dy, 0.0, 0.0], duration)
    }
    /// Fade to `opacity` (0 to 1).
    pub fn opacity(opacity: f32, duration: f32) -> Self {
        Self::new(AnimProp::Opacity, [opacity, 0.0, 0.0, 0.0], duration)
    }
    /// Tint the background toward `color` (its alpha is the strength; 0 removes the tint).
    pub fn tint(color: Color, duration: f32) -> Self {
        let c = [color.r as f32, color.g as f32, color.b as f32, color.a as f32];
        Self::new(AnimProp::Tint, c, duration)
    }
    /// Resize to `width` x `height` logical pixels (`Fixed`).
    pub fn size(width: f32, height: f32, duration: f32) -> Self {
        Self::new(AnimProp::Size, [width, height, 0.0, 0.0], duration)
    }
    /// Scroll to `x`, `y`.
    pub fn scroll(x: f32, y: f32, duration: f32) -> Self {
        Self::new(AnimProp::Scroll, [x, y, 0.0, 0.0], duration)
    }
    /// Move a slider to `value`.
    pub fn value(value: f32, duration: f32) -> Self {
        Self::new(AnimProp::Value, [value, 0.0, 0.0, 0.0], duration)
    }
    /// The same animation with another easing.
    pub fn ease(self, ease: Ease) -> Self {
        Self { ease, ..self }
    }
    /// The same animation, starting after `seconds`.
    pub fn delay(self, seconds: f32) -> Self {
        Self { delay: seconds, ..self }
    }
}

/// An animation started by [`Ui::animate`]: numbers from 1, never reused within a `Ui` (0 is never an id). Named
/// by [`UiEventKind::AnimDone`] when it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnimId(pub u32);

/// A widget's draw-time effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fx {
    pub offset: [f32; 2],
    pub opacity: f32,
    pub tint: [f32; 4],
}

const NO_FX: Fx = Fx { offset: [0.0; 2], opacity: 1.0, tint: [0.0; 4] };

#[derive(Clone, Copy, Debug)]
struct Track {
    id: u32, // 0: a built-in transition (no event)
    widget: WidgetId,
    prop: AnimProp,
    from: [f32; 4],
    to: [f32; 4],
    start: f64,
    delay: f32,
    duration: f32,
    ease: Ease,
}

enum At {
    Waiting,
    Running([f32; 4]),
    Done,
}

impl Track {
    /// Where the track is at time `now`: a closed form of the time since it started.
    fn at(&self, now: f64) -> At {
        let run = (now - self.start) - self.delay as f64;
        if run < 0.0 {
            return At::Waiting;
        }
        if run >= self.duration as f64 {
            return At::Done;
        }
        let e = self.ease.apply((run / self.duration as f64) as f32);
        let mut v = self.from;
        for (v, &to) in v.iter_mut().zip(&self.to) {
            *v += (to - *v) * e;
        }
        At::Running(v)
    }
}

/// A widget's state colours as last drawn, fading toward its current state's.
#[derive(Clone, Copy, Debug)]
struct Fade {
    state: u8,
    from: StateColors,
    to: StateColors,
    start: f64,
}

/// Animation state of a [`Ui`].
#[derive(Debug, Default)]
pub(super) struct AnimState {
    last_id: u32,
    tracks: Vec<Track>, // in the order they started
    fx: BTreeMap<WidgetId, Fx>,
    fades: BTreeMap<WidgetId, Fade>,
    fade_end: f64,                              // when the last hover fade started ends
    watching: bool,                             // tab slides or float fades are on and their memory is filled
    tabs: BTreeMap<WidgetId, Option<WidgetId>>, // each tabs widget's shown page, as last seen
    floats: BTreeSet<WidgetId>,                 // floating windows seen
}

impl AnimState {
    /// Forget a removed widget (its tracks end with no event).
    pub(super) fn forget(&mut self, w: WidgetId) {
        if !self.tracks.is_empty() {
            self.tracks.retain(|t| t.widget != w);
        }
        self.fx.remove(&w);
        self.fades.remove(&w);
        self.tabs.remove(&w);
        self.floats.remove(&w);
    }

    /// The draw-time effects of `w`, when it has any.
    pub(super) fn fx(&self, w: WidgetId) -> Option<Fx> {
        self.fx.get(&w).copied().filter(|f| *f != NO_FX)
    }
}

/// `a` mixed toward `b` by `w` / 255.
fn mix(a: Color, b: Color, w: u32) -> Color {
    let m = |x: u8, y: u8| div255(x as u32 * (255 - w) + y as u32 * w) as u8;
    Color::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

fn mix_colors(a: &StateColors, b: &StateColors, w: u32) -> StateColors {
    StateColors {
        background: mix(a.background, b.background, w),
        border: mix(a.border, b.border, w),
        text: mix(a.text, b.text, w),
    }
}

/// An eased share as a weight out of 255.
fn weight(e: f32) -> u32 {
    (e.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// A background tinted by an [`AnimProp::Tint`] value.
pub(super) fn tinted(background: Color, tint: [f32; 4]) -> Color {
    let c = |v: f32| v.clamp(0.0, 255.0).round() as u8;
    let w = c(tint[3]) as u32;
    if w == 0 {
        return background;
    }
    mix(background, Color::new(c(tint[0]), c(tint[1]), c(tint[2]), 255), w)
}

/// The draw-time part of an effect over `cmds` (a widget and everything drawn inside it): moved by `d` physical
/// pixels, alpha multiplied by `alpha` / 255.
pub(super) fn apply_fx(cmds: &mut [super::DrawCmd], d: (i32, i32), alpha: u32) {
    use super::DrawCmd;
    let mv = |r: &mut crate::surface::Rect| {
        r.x = r.x.saturating_add(d.0);
        r.y = r.y.saturating_add(d.1);
    };
    let fade = |c: &mut Color| c.a = crate::sprite::mul255(c.a as u32, alpha) as u8;
    for cmd in cmds {
        match cmd {
            DrawCmd::Rect { rect, color } | DrawCmd::RectOutline { rect, color, .. } => {
                mv(rect);
                fade(color);
            }
            DrawCmd::Text { x, y, color, .. } | DrawCmd::Layout { x, y, color, .. } => {
                *x = x.saturating_add(d.0);
                *y = y.saturating_add(d.1);
                fade(color);
            }
            DrawCmd::Image { rect, tint, .. } => {
                mv(rect);
                fade(tint);
            }
            DrawCmd::PushClip(r) => mv(r),
            DrawCmd::PopClip => {}
        }
    }
}

const DURATION: &str = "an animation's duration and delay are 0 to 1e6 seconds";

impl Ui {
    /// Start animating a property of `id` ([`Anim`], [`AnimProp`]) from its current value, replacing any animation
    /// of the same property of that widget (which then ends with no event). It advances only with [`Ui::step`]:
    /// its value is a closed form of the time stepped since it started, so the same steps give bit-identical
    /// results, and one step of `2 * dt` gives the same as two of `dt` (time is summed exactly in `f64`). At the
    /// step where it ends its property takes `to` exactly and [`UiEventKind::AnimDone`] is queued on `id`.
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] for `Scroll` on a widget that does not scroll or
    /// `Value` on a non-slider; [`UiError::Root`] for the root's `Size`; [`UiError::InvalidValue`] for a duration or
    /// delay outside 0 to 1e6 seconds or a `to` out of range (offsets within 1e6, opacity 0 to 1, tint 0 to 255,
    /// sizes 0 to 1e6, scroll offsets 0 or more, finite values).
    ///
    /// ```
    /// use brightkiln::ui::{Anim, AnimProp, Ease, Ui, UiEventKind};
    /// let mut ui = Ui::new(200, 100);
    /// let ok = ui.add_button(ui.root(), "OK").unwrap();
    /// let fade = ui.animate(ok, Anim::opacity(0.0, 0.5).ease(Ease::Linear)).unwrap();
    /// ui.step(0.25).unwrap();
    /// assert_eq!(ui.anim_value(ok, AnimProp::Opacity), Some([0.5, 0.0, 0.0, 0.0]));
    /// ui.step(0.25).unwrap();
    /// assert!(!ui.animating(ok));
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::AnimDone { anim: fade }));
    /// ```
    pub fn animate(&mut self, id: WidgetId, anim: Anim) -> Result<super::AnimId, UiError> {
        if anim.prop == AnimProp::Size && self.layout_dirty {
            self.layout();
        }
        let from = self.anim_get(id, anim.prop)?;
        let ok = |v: f32| v.is_finite() && (0.0..=1e6).contains(&v);
        check(ok(anim.duration) && ok(anim.delay), DURATION)?;
        let to = self.anim_target(id, anim.prop, anim.to)?;
        check(self.anim.last_id < u32::MAX, "no animation ids are left")?;
        self.anim.last_id += 1;
        let id_n = self.anim.last_id;
        self.anim_start(id, anim.prop, from, to, anim, id_n);
        Ok(AnimId(id_n))
    }

    /// `to` checked and cleaned up for `prop` on `id` (unused numbers 0).
    fn anim_target(&self, id: WidgetId, prop: AnimProp, to: [f32; 4]) -> Result<[f32; 4], UiError> {
        let [a, b, c, d] = to;
        Ok(match prop {
            AnimProp::Offset => {
                check([a, b].iter().all(|v| v.is_finite() && v.abs() <= 1e6), "an offset is within 1e6")?;
                [a, b, 0.0, 0.0]
            }
            AnimProp::Opacity => {
                check((0.0..=1.0).contains(&a), "opacity from 0 to 1")?;
                [a, 0.0, 0.0, 0.0]
            }
            AnimProp::Tint => {
                check(to.iter().all(|v| (0.0..=255.0).contains(v)), "tint channels from 0 to 255")?;
                [a, b, c, d]
            }
            AnimProp::Size => {
                check(len_ok(a) && len_ok(b), "sizes from 0 to 1e6")?;
                [a, b, 0.0, 0.0]
            }
            AnimProp::Scroll => {
                check(a.is_finite() && b.is_finite() && a >= 0.0 && b >= 0.0, "a scroll offset is 0 or more")?;
                [a, b, 0.0, 0.0]
            }
            AnimProp::Value => {
                check(a.is_finite(), "slider value must be finite")?;
                match &self.node(id)?.content {
                    Content::Slider(s) => [s.snap(a), 0.0, 0.0, 0.0],
                    _ => return Err(UiError::WrongKind),
                }
            }
        })
    }

    fn anim_start(&mut self, id: WidgetId, prop: AnimProp, from: [f32; 4], to: [f32; 4], a: Anim, n: u32) {
        let (mut from, mut to) = (from, to);
        if prop == AnimProp::Tint {
            // From or to no tint, only the strength moves.
            if from[3] == 0.0 {
                from[..3].copy_from_slice(&to[..3]);
            } else if to[3] == 0.0 {
                to[..3].copy_from_slice(&from[..3]);
            }
        }
        self.anim.tracks.retain(|t| !(t.widget == id && t.prop == prop));
        let (start, delay, duration, ease) = (self.time, a.delay, a.duration, a.ease);
        self.anim.tracks.push(Track { id: n, widget: id, prop, from, to, start, delay, duration, ease });
    }

    /// A property's current value, as [`Anim::to`] holds it (`Size` for an axis that is not `Fixed` as of the last
    /// layout). `None` for a dead widget or a property it does not have.
    ///
    /// ```
    /// use brightkiln::ui::{AnimProp, Ui};
    /// let mut ui = Ui::new(200, 100);
    /// let s = ui.add_slider(ui.root(), 0.0, 10.0, 4.0).unwrap();
    /// assert_eq!(ui.anim_value(s, AnimProp::Value), Some([4.0, 0.0, 0.0, 0.0]));
    /// assert_eq!(ui.anim_value(s, AnimProp::Opacity), Some([1.0, 0.0, 0.0, 0.0]));
    /// assert_eq!(ui.anim_value(s, AnimProp::Scroll), None);
    /// ```
    pub fn anim_value(&self, id: WidgetId, prop: AnimProp) -> Option<[f32; 4]> {
        self.anim_get(id, prop).ok()
    }

    fn anim_get(&self, id: WidgetId, prop: AnimProp) -> Result<[f32; 4], UiError> {
        let n = self.node(id)?;
        let fx = self.anim.fx.get(&id).copied().unwrap_or(NO_FX);
        Ok(match prop {
            AnimProp::Offset => [fx.offset[0], fx.offset[1], 0.0, 0.0],
            AnimProp::Opacity => [fx.opacity, 0.0, 0.0, 0.0],
            AnimProp::Tint => fx.tint,
            AnimProp::Size => {
                if id == ROOT {
                    return Err(UiError::Root);
                }
                let axis = |a: usize| match n.props.size[a] {
                    Size::Fixed(v) => v,
                    _ => n.lrect[a + 2] - n.lrect[a],
                };
                [axis(0), axis(1), 0.0, 0.0]
            }
            AnimProp::Scroll => {
                let (x, y) = self.scroll_offset(id).ok_or(UiError::WrongKind)?;
                [x, y, 0.0, 0.0]
            }
            AnimProp::Value => match &n.content {
                Content::Slider(s) => [s.value, 0.0, 0.0, 0.0],
                _ => return Err(UiError::WrongKind),
            },
        })
    }

    /// Set a property to an animation's value (`end`: its last).
    fn anim_set(&mut self, id: WidgetId, prop: AnimProp, v: [f32; 4], end: bool) {
        if matches!(prop, AnimProp::Offset | AnimProp::Opacity | AnimProp::Tint) {
            self.draw_dirty = true;
        }
        let fx = |ui: &mut Ui, f: &mut dyn FnMut(&mut Fx)| f(ui.anim.fx.entry(id).or_insert(NO_FX));
        match prop {
            AnimProp::Offset => fx(self, &mut |f| f.offset = [v[0], v[1]]),
            AnimProp::Opacity => fx(self, &mut |f| f.opacity = v[0].clamp(0.0, 1.0)),
            AnimProp::Tint => fx(self, &mut |f| f.tint = v.map(|c| c.clamp(0.0, 255.0))),
            AnimProp::Size => {
                let s = |v: f32| Size::Fixed(v.clamp(0.0, super::MAX_LEN));
                let _ = self.edit_props(id, |p| p.size = [s(v[0]), s(v[1])]);
            }
            AnimProp::Scroll => {
                let _ = self.set_scroll_offset(id, (v[0].max(0.0), v[1].max(0.0)));
            }
            AnimProp::Value => self.anim_slider(id, v[0], end),
        }
    }

    fn anim_slider(&mut self, id: WidgetId, v: f32, end: bool) {
        if let Ok(Content::Slider(s)) = self.node_mut(id).map(|n| &mut n.content) {
            s.value = if end { s.snap(v) } else { v.clamp(s.min, s.max) };
            self.draw_dirty = true;
        }
    }

    /// Advance the animations to the time stepped (from [`Ui::step`]).
    pub(super) fn anim_step(&mut self, before: f64) {
        if self.anim.fade_end > before {
            self.draw_dirty = true;
        }
        if self.anim.tracks.is_empty() {
            return;
        }
        let now = self.time;
        let mut done = Vec::new();
        for t in std::mem::take(&mut self.anim.tracks) {
            match t.at(now) {
                At::Waiting => self.anim.tracks.push(t),
                At::Running(v) => {
                    self.anim_set(t.widget, t.prop, v, false);
                    self.anim.tracks.push(t);
                }
                At::Done => {
                    self.anim_set(t.widget, t.prop, t.to, true);
                    if t.id != 0 {
                        done.push(UiEvent { widget: t.widget, kind: UiEventKind::AnimDone { anim: AnimId(t.id) } });
                    }
                }
            }
        }
        for e in done {
            self.push_event(e);
        }
    }

    /// Stop animating `prop` of `id`, leaving it where it is (no event). Errors only for a dead widget.
    pub fn cancel_anim(&mut self, id: WidgetId, prop: AnimProp) -> Result<(), UiError> {
        self.node(id)?;
        self.anim.tracks.retain(|t| !(t.widget == id && t.prop == prop));
        Ok(())
    }

    /// Jump every animation of `id` to its end now: each property takes its `to` and
    /// [`UiEventKind::AnimDone`] is queued for each, in the order they started. Errors only for a dead widget.
    pub fn finish_anims(&mut self, id: WidgetId) -> Result<(), UiError> {
        self.node(id)?;
        let (mine, rest): (Vec<Track>, Vec<Track>) =
            std::mem::take(&mut self.anim.tracks).into_iter().partition(|t| t.widget == id);
        self.anim.tracks = rest;
        for t in mine {
            self.anim_set(id, t.prop, t.to, true);
            if t.id != 0 {
                self.push_event(UiEvent { widget: id, kind: UiEventKind::AnimDone { anim: AnimId(t.id) } });
            }
        }
        Ok(())
    }

    /// Whether any animation of `id` is running or waiting (built-in transitions included).
    pub fn animating(&self, id: WidgetId) -> bool {
        self.anim.tracks.iter().any(|t| t.widget == id)
    }

    /// The user scrolled or dragged: their own scroll offset or slider value wins over an animation.
    pub(super) fn anim_user(&mut self, e: &UiEvent) {
        let prop = match e.kind {
            UiEventKind::Scrolled => AnimProp::Scroll,
            UiEventKind::Changed if matches!(self.node(e.widget).map(|n| &n.content), Ok(Content::Slider(_))) => {
                AnimProp::Value
            }
            _ => return,
        };
        self.anim.tracks.retain(|t| !(t.widget == e.widget && t.prop == prop));
    }

    /// Immediate style: animate a property of the last call's widget ([`Ui::imm_last`]) toward `anim.to`. Call it
    /// every frame: a running animation to the same `to` is left alone, and none starts while the property is
    /// already there, so it starts once each time `to` changes (or something else moved the property).
    ///
    /// ```
    /// use brightkiln::ui::{Anim, AnimProp, Ui};
    /// let mut ui = Ui::new(200, 100);
    /// let panel = ui.add_column(ui.root()).unwrap();
    /// for _ in 0..3 {
    ///     ui.imm_begin(panel).unwrap();
    ///     ui.imm_button("Play").unwrap();
    ///     ui.imm_animate(Anim::offset(0.0, 8.0, 0.2)).unwrap();
    ///     ui.imm_end().unwrap();
    ///     ui.draw_list();
    ///     ui.step(0.1).unwrap();
    /// }
    /// let play = ui.children(panel).unwrap()[0];
    /// assert_eq!(ui.anim_value(play, AnimProp::Offset), Some([0.0, 8.0, 0.0, 0.0])); // one 0.2 s animation
    /// ```
    pub fn imm_animate(&mut self, anim: Anim) -> Result<(), UiError> {
        if !self.imm_active() {
            return Err(UiError::Immediate("no immediate frame is open (call imm_begin first)"));
        }
        let id = self.imm_last().ok_or(UiError::Immediate("imm_animate needs a widget call before it"))?;
        let to = self.anim_target(id, anim.prop, anim.to)?;
        let running = self.anim.tracks.iter().find(|t| t.widget == id && t.prop == anim.prop);
        let same = match running {
            Some(t) => t.to == to || (anim.prop == AnimProp::Tint && to[3] == 0.0 && t.to[3] == 0.0),
            None => self.anim_get(id, anim.prop).is_ok_and(|v| v == to),
        };
        if same {
            return Ok(());
        }
        self.animate(id, anim).map(|_| ())
    }

    // ---- built-in transitions

    /// A widget's state colours with the theme's hover fade: `state` 0 normal, 1 hovered, 2 pressed, 3 disabled.
    pub(super) fn anim_fade(&mut self, id: WidgetId, state: u8, target: StateColors) -> StateColors {
        let d = self.theme.hover_fade as f64;
        let now = self.time;
        let shown = |f: &Fade| {
            let p = ((now - f.start) / d) as f32;
            mix_colors(&f.from, &f.to, weight(Ease::OutQuad.apply(p)))
        };
        let fade = match self.anim.fades.get(&id) {
            None => Fade { state, from: target, to: target, start: now - d },
            Some(f) if f.state == state => Fade { to: target, ..*f },
            Some(f) => {
                self.anim.fade_end = self.anim.fade_end.max(now + d);
                Fade { state, from: shown(f), to: target, start: now }
            }
        };
        self.anim.fades.insert(id, fade);
        shown(&fade)
    }

    /// Before drawing: start the theme's tab slides and floating window fades for what changed since last time.
    pub(super) fn anim_watch(&mut self) {
        let (slide, float) = (self.theme.tab_slide, self.theme.float_fade);
        if slide <= 0.0 && float <= 0.0 {
            if self.anim.watching {
                self.anim.watching = false;
                self.anim.tabs.clear();
                self.anim.floats.clear();
            }
            return;
        }
        let first = !self.anim.watching;
        self.anim.watching = true;
        let mut tabs = Vec::new();
        let mut floats = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(n) = n.as_ref().filter(|n| n.shown) else { continue };
            let id = WidgetId(i as u32 + 1);
            match n.content {
                Content::Tabs(_) => tabs.push(id),
                Content::Float(_) => floats.push(id),
                _ => {}
            }
        }
        for t in tabs {
            let page = self.selected_tab(t);
            let old = self.anim.tabs.insert(t, page);
            if let (Some(Some(old)), Some(page), false) = (old, page, first) {
                if old != page && slide > 0.0 {
                    self.slide_in(t, old, page, slide);
                }
            }
        }
        for f in floats {
            if self.anim.floats.insert(f) && !first && float > 0.0 {
                let a = Anim::opacity(1.0, float);
                self.anim_set(f, AnimProp::Opacity, [0.0; 4], false);
                self.anim_start(f, AnimProp::Opacity, [0.0; 4], [1.0, 0.0, 0.0, 0.0], a, 0);
            }
        }
    }

    /// Slide a newly shown page in from the side of the old one (later pages from the right).
    fn slide_in(&mut self, tabs: WidgetId, old: WidgetId, page: WidgetId, duration: f32) {
        let pages = self.children(tabs).unwrap_or(&[]);
        let index = |w: WidgetId| pages.iter().position(|&c| c == w);
        let Ok(n) = self.node(page) else { return };
        let width = n.lrect[2] - n.lrect[0];
        let dx = if index(page) > index(old) { width } else { -width };
        let from = [dx, 0.0, 0.0, 0.0];
        self.anim_set(page, AnimProp::Offset, from, false);
        self.anim_start(page, AnimProp::Offset, from, [0.0; 4], Anim::offset(0.0, 0.0, duration), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_and_tint_round_to_nearest() {
        let (a, b) = (Color::new(0, 100, 200, 255), Color::new(255, 0, 100, 0));
        assert_eq!(mix(a, b, 0), a);
        assert_eq!(mix(a, b, 255), b);
        assert_eq!(mix(a, b, 128), Color::new(128, 50, 150, 127));
        assert_eq!(tinted(a, [255.0, 0.0, 0.0, 0.0]), a);
        assert_eq!(tinted(Color::new(0, 0, 0, 0), [255.0, 0.0, 0.0, 255.0]), Color::new(255, 0, 0, 255));
    }

    #[test]
    fn tracks_wait_run_and_end() {
        let t = Track {
            id: 1,
            widget: WidgetId(2),
            prop: AnimProp::Opacity,
            from: [1.0, 0.0, 0.0, 0.0],
            to: [0.0; 4],
            start: 1.0,
            delay: 0.5,
            duration: 1.0,
            ease: Ease::Linear,
        };
        assert!(matches!(t.at(1.25), At::Waiting));
        assert!(matches!(t.at(2.0), At::Running(v) if v[0] == 0.5));
        assert!(matches!(t.at(2.5), At::Done));
        let jump = Track { duration: 0.0, delay: 0.0, ..t };
        assert!(matches!(jump.at(1.0), At::Done));
    }
}
