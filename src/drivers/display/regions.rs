//! Collect the old focus rectangles for one navigation burst. All bounds
//! are in logical panel pixels, with exclusive right and bottom edges.
use super::{HEIGHT, WIDTH, gray4::ROW_BYTES};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rect {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Rect {
    fn area(self) -> usize {
        (self.right - self.left) * (self.bottom - self.top)
    }

    fn padded(self) -> Self {
        // Leave the former stroke inside the region rather than placing
        // it on the drive boundary. Each bus byte controls four pixels.
        // Adjacent Settings rows leave exactly two lines between borders.
        const VERTICAL: usize = 2;
        const HORIZONTAL: usize = 4;
        Self {
            left: self.left.saturating_sub(HORIZONTAL) & !3,
            top: self.top.saturating_sub(VERTICAL),
            right: (self.right + HORIZONTAL)
                .next_multiple_of(4)
                .min(WIDTH as usize),
            bottom: (self.bottom + VERTICAL).min(HEIGHT as usize),
        }
    }
}

/// A focus movement replaces a single highlight. A simultaneous minute
/// change may also remove ink in a different row band. Keep the largest
/// continuous band so that a clock tick cannot bridge two distant regions.
struct Outline {
    top: usize,
    bottom: usize,
    columns: [u8; WIDTH as usize / 8],
    best: Rect,
}

impl Outline {
    fn new() -> Self {
        Self {
            top: 0,
            bottom: 0,
            columns: [0; WIDTH as usize / 8],
            best: Rect::default(),
        }
    }

    fn point(&mut self, x: usize, y: usize) {
        if self.bottom == 0 || y > self.bottom {
            self.best = self.largest();
            self.columns.fill(0);
            self.top = y;
        }
        self.columns[x / 8] |= 1 << (x % 8);
        self.bottom = y + 1;
    }

    fn largest(&self) -> Rect {
        // The new keyboard key also inverts its label. Split at untouched
        // columns so that label cannot stretch the old key across the row.
        let mut best = self.best;
        if self.bottom != 0 {
            let mut left = 0;
            for x in 0..WIDTH as usize {
                if self.columns[x / 8] & (1 << (x % 8)) == 0 {
                    left = x + 1;
                } else if (x + 1 - left) * (self.bottom - self.top) > best.area() {
                    best = Rect {
                        left,
                        top: self.top,
                        right: x + 1,
                        bottom: self.bottom,
                    };
                }
            }
        }
        best
    }
}

#[derive(Default)]
pub struct Regions {
    vacated: Vec<Rect>,
}

impl Regions {
    pub(super) fn record(&mut self, last: &[u8], next: &[u8]) {
        let mut erased = Outline::new();
        let mut drawn = Outline::new();
        for (y, (old, new)) in last
            .as_chunks::<ROW_BYTES>()
            .0
            .iter()
            .zip(next.as_chunks::<ROW_BYTES>().0)
            .enumerate()
        {
            if old == new {
                continue;
            }
            for (i, (&a, &b)) in old.iter().zip(new).enumerate() {
                if a == b {
                    continue;
                }
                for (x, from, to) in [(2 * i, a >> 4, b >> 4), (2 * i + 1, a & 15, b & 15)] {
                    match (from, to) {
                        (0..=1, 15) => erased.point(x, y),
                        (15, 0..=1) => drawn.point(x, y),
                        _ => {}
                    }
                }
            }
        }
        let old = erased.largest();
        let new = drawn.largest();
        // Revisiting a tile restores its outline on the spot. Avoid
        // flashing it again while it is the active selection.
        self.vacated.retain(|&area| area != new);
        if old.area() > 0 && old != new && !self.vacated.contains(&old) {
            self.vacated.push(old);
        }
    }

    pub(super) fn clear(&mut self) {
        self.vacated.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.vacated.is_empty()
    }

    /// The union is represented by individual spans. Overlap is harmless
    /// because each row is submitted exactly once per pass.
    pub fn spans(&self, y: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        self.vacated
            .iter()
            .copied()
            .map(Rect::padded)
            .filter_map(move |rect| {
                (rect.top..rect.bottom)
                    .contains(&y)
                    .then_some(rect.left..rect.right)
            })
    }
}
