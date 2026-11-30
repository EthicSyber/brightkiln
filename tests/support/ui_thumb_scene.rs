//! The thumbnail grid scene the grid tests and goldens use: a grid of items keyed `7 * index + 1`, labelled
//! "Item N" (every fifth a long name), with pictures made by a formula, and a counter of the rows asked for.
#![allow(dead_code)]
use brightkiln::ui::{Platform, RowSource, Size, Ui, UiEvent, UiEventKind, ViewRow, WidgetId};
use brightkiln::{Color, Surface};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// `n` items; `calls` counts `row` calls; `icon`: the image every ninth item shows until its thumbnail comes.
pub struct Items {
    pub n: usize,
    pub calls: Arc<AtomicUsize>,
    pub icon: Option<brightkiln::ui::ImageId>,
}

pub fn key_of(index: usize) -> u64 {
    7 * index as u64 + 1
}

pub fn label_of(index: usize) -> String {
    if index.is_multiple_of(5) {
        format!("A rather long name for item {index}")
    } else {
        format!("Item {index}")
    }
}

impl RowSource for Items {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        self.n
    }
    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        row.key = key_of(index);
        row.cell(&label_of(index));
        if index.is_multiple_of(9) {
            row.icon = self.icon;
        }
    }
    fn key(&mut self, _parent: Option<u64>, index: usize) -> u64 {
        key_of(index)
    }
    fn find(&mut self, _parent: Option<u64>, key: u64) -> Option<usize> {
        let i = key.checked_sub(1)?;
        (i.is_multiple_of(7) && ((i / 7) as usize) < self.n).then_some((i / 7) as usize)
    }
}

/// Item `index`'s picture: `w` x `h` (landscape, portrait or square by index), colours from integer arithmetic,
/// with a transparent corner.
pub fn picture(index: usize) -> Surface {
    let (w, h) = match index % 3 {
        0 => (160u32, 100u32),
        1 => (90, 150),
        _ => (64, 64),
    };
    let mut s = Surface::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let i = index as i32;
            let c = Color::new(
                ((x * 255) / w as i32 + i * 37) as u8,
                ((y * 255) / h as i32 + i * 11) as u8,
                ((x + y + i * 53) % 256) as u8,
                if x < 12 && y < 12 { 0 } else { 255 },
            );
            s.set(x, y, c);
        }
    }
    s
}

pub struct ThumbScene {
    pub ui: Ui,
    pub grid: WidgetId,
    pub calls: Arc<AtomicUsize>,
}

/// The scene at `scale` on a `w` x `h` viewport (platform Other): a grid filling it, holding `n` items.
pub fn thumb_scene(w: u32, h: u32, scale: f32, n: usize) -> ThumbScene {
    let mut ui = Ui::new(w, h);
    ui.set_scale(scale).unwrap();
    ui.set_platform(Platform::Other);
    let grid = ui.add_thumbnail_grid(ui.root()).unwrap();
    ui.set_size(grid, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let mut icon = Surface::new(8, 8);
    icon.fill(Color::new(240, 200, 60, 255));
    let icon = ui.register_image(&icon).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    ui.set_view_source(grid, Box::new(Items { n, calls: calls.clone(), icon: Some(icon) })).unwrap();
    ThumbScene { ui, grid, calls }
}

/// The keys asked for since the last poll, in order (other events dropped).
pub fn wanted(ui: &mut Ui) -> Vec<u64> {
    ui.layout();
    std::iter::from_fn(|| ui.poll())
        .filter_map(|e: UiEvent| match e.kind {
            UiEventKind::ThumbnailWanted { key } => Some(key),
            _ => None,
        })
        .collect()
}

/// Answer every wanted thumbnail whose index passes `keep`.
pub fn answer(ui: &mut Ui, grid: WidgetId, keep: impl Fn(usize) -> bool) {
    for k in wanted(ui) {
        let i = ((k - 1) / 7) as usize;
        if keep(i) {
            ui.set_thumbnail(grid, k, &picture(i)).unwrap();
        }
    }
}

/// Draw the UI over a dark background.
pub fn shot(ui: &mut Ui) -> Surface {
    let (w, h) = ui.viewport();
    let mut s = Surface::new(w, h);
    s.fill(Color::new(16, 18, 26, 255));
    ui.draw(&mut s);
    s
}
