//! The mouse cursor the UI wants: from what is being dragged, else from the widget and part under the pointer.

use super::panels::{Drag, Orientation, PartKind};
use super::{Content, Ui, UiError, WidgetId};
use crate::cursor::{
    resize_cursor, CursorShape, BK_CURSOR_ARROW, BK_CURSOR_GRABBING, BK_CURSOR_HAND, BK_CURSOR_MOVE,
    BK_CURSOR_RESIZE_EW, BK_CURSOR_RESIZE_NS, BK_CURSOR_TEXT,
};

impl Ui {
    /// The mouse cursor shape the UI wants now, for the program to show, typically with
    /// the window's `set_cursor` once a frame after input. A drag in progress decides first: a split's bar or a
    /// table column's edge shows a resize arrow along its axis, a floating window's edge or corner the resize arrow
    /// for it, a torn-out panel or a floating window moved by its title `BK_CURSOR_MOVE`, content panned
    /// `BK_CURSOR_GRABBING` and a text selection `BK_CURSOR_TEXT`. Otherwise the widget under the pointer (or the
    /// one holding it) decides: its own cursor ([`set_widget_cursor`](Self::set_widget_cursor)) first, then its
    /// kind's (the same resize arrows over bars and edges, `BK_CURSOR_TEXT` over an enabled text input or text
    /// area, `BK_CURSOR_HAND` over a label's link), then the nearest ancestor's own cursor. Anything else, or no pointer, is `BK_CURSOR_ARROW`.
    ///
    /// ```
    /// use brightkiln::cursor::CursorShape;
    /// use brightkiln::ui::{Size, Ui};
    ///
    /// let mut ui = Ui::new(200, 100);
    /// let field = ui.add_text_input(ui.root(), "name").unwrap();
    /// ui.set_size(field, Size::Fixed(100.0), Size::Fixed(30.0)).unwrap();
    /// ui.pointer_moved(10, 10);
    /// assert_eq!(ui.cursor(), CursorShape::Text);
    /// ui.pointer_moved(150, 80);
    /// assert_eq!(ui.cursor(), CursorShape::Arrow);
    /// ```
    pub fn cursor(&self) -> CursorShape {
        CursorShape::try_from(self.cursor_num()).unwrap_or_default()
    }

    /// [`cursor`](Self::cursor) as its `BK_CURSOR_*` number (for C).
    pub(crate) fn cursor_num(&self) -> u32 {
        if let Some(d) = self.drag {
            return self.drag_cursor(d);
        }
        let Some((x, y)) = self.pointer else { return BK_CURSOR_ARROW };
        let Some(w) = self.capture.or_else(|| self.hit(x, y)) else { return BK_CURSOR_ARROW };
        if let Some(&c) = self.cursors.get(&w) {
            return c;
        }
        // Over a link: the hand (over a text area's only while Ctrl or Command is held, as it opens only then).
        let area = self.kind(w) == Some(super::WidgetKind::TextArea);
        if self.hovered_link().is_some_and(|(l, _)| l == w) && (!area || self.link_mod()) {
            return BK_CURSOR_HAND;
        }
        if let Some((_, part)) = self.hover_part.filter(|&(h, _)| h == w) {
            return self.part_cursor(w, part);
        }
        let Ok(n) = self.node(w) else { return BK_CURSOR_ARROW };
        if matches!(n.content, Content::Text(_)) && self.enabled_here(w) {
            return BK_CURSOR_TEXT;
        }
        let mut up = n.parent;
        while let Some(p) = up {
            if let Some(&c) = self.cursors.get(&p) {
                return c;
            }
            up = self.node(p).ok().and_then(|n| n.parent);
        }
        BK_CURSOR_ARROW
    }

    /// Give a widget a cursor shape of its own, shown over it and over its descendants that have none of their own
    /// or of their kind (a text input keeps its I-beam), in [`cursor`](Self::cursor). `None` takes it away again.
    /// Use it for a game view (`CursorShape::Crosshair` on a viewport), links (`CursorShape::Hand` on a button) or a
    /// panel that is busy (`CursorShape::Wait`).
    pub fn set_widget_cursor(&mut self, id: WidgetId, shape: Option<CursorShape>) -> Result<(), UiError> {
        self.node(id)?;
        match shape {
            None => self.cursors.remove(&id),
            Some(s) => self.cursors.insert(id, s.into()),
        };
        Ok(())
    }

    /// A widget's own cursor shape, or `None` if it has none ([`set_widget_cursor`](Self::set_widget_cursor)).
    pub fn widget_cursor(&self, id: WidgetId) -> Result<Option<CursorShape>, UiError> {
        self.node(id)?;
        Ok(self.cursors.get(&id).and_then(|&c| CursorShape::try_from(c).ok()))
    }

    /// Whether a widget and all its ancestors are enabled.
    pub(super) fn enabled_here(&self, id: WidgetId) -> bool {
        let mut at = Some(id);
        while let Some(w) = at {
            let Ok(n) = self.node(w) else { return false };
            if !n.enabled {
                return false;
            }
            at = n.parent;
        }
        true
    }

    fn split_cursor(&self, split: WidgetId) -> u32 {
        match self.split_orientation(split) {
            Some(Orientation::Horizontal) => BK_CURSOR_RESIZE_EW,
            Some(Orientation::Vertical) => BK_CURSOR_RESIZE_NS,
            None => BK_CURSOR_ARROW,
        }
    }

    fn part_cursor(&self, w: WidgetId, part: PartKind) -> u32 {
        match part {
            PartKind::Bar(_) => self.split_cursor(w),
            PartKind::Edge(edges) => resize_cursor(edges),
            PartKind::ColumnEdge(_) => BK_CURSOR_RESIZE_EW,
            _ => BK_CURSOR_ARROW,
        }
    }

    fn drag_cursor(&self, d: Drag) -> u32 {
        match d {
            Drag::Bar { split, .. } => self.split_cursor(split),
            Drag::FloatSize { edges, .. } => resize_cursor(edges),
            Drag::Column { .. } => BK_CURSOR_RESIZE_EW,
            Drag::Dock { .. } => BK_CURSOR_MOVE,
            Drag::Pan { .. } => BK_CURSOR_GRABBING,
            Drag::Text { .. } => BK_CURSOR_TEXT,
            Drag::Tab { .. } | Drag::Thumb { .. } | Drag::View { .. } => BK_CURSOR_ARROW,
        }
    }
}
