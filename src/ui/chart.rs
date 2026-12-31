//! Charts in the UI: a widget that shows a [`Chart`] in its own size, drawn again only when the size, the scale or the chart changes.

use super::{Content, ImageId, Ui, UiError, WidgetId};
use crate::num::chart::Chart;
use crate::surface::{Rect, Surface};

/// The largest side of a chart's picture.
const LARGEST: i32 = 16384;

/// A chart widget's chart and its picture.
#[derive(Clone, Debug)]
pub(super) struct ChartState {
    pub chart: Chart,
    pub image: ImageId,
    /// The size and the scale that the picture was drawn at.
    drawn: Option<(i32, i32, u32)>,
}

impl Ui {
    /// Add a widget that shows a chart (its numbers are shared, not copied). It is as large as the chart's
    /// [size](Chart::set_size) unless told otherwise, and draws the chart for the size it gets, with all the pixels of a
    /// sharp display. Clicks go through it. Its style is an image's. (0.39)
    ///
    /// ```
    /// use brightkiln::num::chart::{Chart, Series};
    /// use brightkiln::ui::{Size, Ui};
    ///
    /// let mut chart = Chart::new();
    /// chart.add(Series::line(&[0.0, 1.0, 2.0], &[5.0, 3.0, 6.0])).unwrap();
    /// let mut ui = Ui::new(640, 480);
    /// let w = ui.add_chart(ui.root(), &chart).unwrap();
    /// ui.set_size(w, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// chart.add(Series::line(&[0.0, 2.0], &[4.0, 4.0])).unwrap();
    /// ui.set_chart(w, &chart).unwrap(); // the widget has its own: show it the new one
    /// let [x, y] = ui.chart_at(w, 320, 240).unwrap(); // what is under the pointer
    /// assert!(x > 0.0 && x < 2.0 && y > 3.0 && y < 6.0);
    /// ```
    pub fn add_chart(&mut self, parent: WidgetId, chart: &Chart) -> Result<WidgetId, UiError> {
        let state = ChartState { chart: chart.clone(), image: ImageId(0), drawn: None };
        let id = self.add(parent, Content::Chart(Box::new(state)))?;
        match self.own_image(id, Surface::new(1, 1)) {
            Ok(image) => {
                self.chart_state(id)?.image = image;
                self.charts.insert(id);
                Ok(id)
            }
            Err(e) => {
                self.remove_raw(id)?;
                Err(e)
            }
        }
    }

    /// Change the chart that a chart widget shows.
    pub fn set_chart(&mut self, id: WidgetId, chart: &Chart) -> Result<(), UiError> {
        let s = self.chart_state(id)?;
        s.chart = chart.clone();
        s.drawn = None;
        self.layout_dirty = true;
        Ok(())
    }

    /// The chart that a chart widget shows.
    pub fn chart(&self, id: WidgetId) -> Option<&Chart> {
        match &self.node(id).ok()?.content {
            Content::Chart(s) => Some(&s.chart),
            _ => None,
        }
    }

    /// The numbers of x and y at a pixel of the UI, as of the last layout, laying it out first if that is due; `None`
    /// outside the box that a chart widget draws its data in, and for other widgets.
    pub fn chart_at(&mut self, id: WidgetId, x: i32, y: i32) -> Option<[f64; 2]> {
        self.layout();
        self.node(id).ok().filter(|n| n.shown)?;
        let r = super::draw::content_box(self, id);
        let scale = f64::from(self.scale);
        let l = self.chart(id)?.layout(f64::from(r.w) / scale, f64::from(r.h) / scale);
        // the middle of the pixel
        let at = [f64::from(x) - f64::from(r.x) + 0.5, f64::from(y) - f64::from(r.y) + 0.5].map(|v| v / scale);
        let [x0, y0, x1, y1] = l.plot();
        (at[0] >= x0 && at[0] <= x1 && at[1] >= y0 && at[1] <= y1).then(|| l.numbers(at[0], at[1]))
    }

    fn chart_state(&mut self, id: WidgetId) -> Result<&mut ChartState, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::Chart(s) => Ok(s),
            _ => Err(UiError::WrongKind),
        }
    }

    /// After a layout: draw the charts whose size, scale or numbers changed.
    pub(super) fn charts_paint(&mut self) {
        let all: Vec<WidgetId> = self.charts.iter().copied().collect();
        for id in all {
            if !self.node(id).is_ok_and(|n| n.shown) {
                continue;
            }
            let r = super::draw::content_box(self, id);
            let (w, h, scale) = (r.w.min(LARGEST), r.h.min(LARGEST), self.scale);
            let Ok(s) = self.chart_state(id) else { continue };
            let now = Some((w, h, scale.to_bits()));
            if w <= 0 || h <= 0 || s.drawn == now {
                continue;
            }
            s.drawn = now;
            let Some(mut picture) = Surface::try_new(w as u32, h as u32) else { continue };
            s.chart.draw(&mut picture, Rect { x: 0, y: 0, w, h }, f64::from(scale));
            let image = s.image;
            self.set_owned_image(image, picture);
        }
    }
}
