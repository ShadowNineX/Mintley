//! Durable, ordered Home widgets. Only app IDs and display preferences are
//! persisted. Rendering, app data and platform handles stay out of the record.
use crate::{apps::UserAppId, preferences::Record};

pub const MAX_WIDGETS: usize = 6;
pub const ROWS: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Clock,
    Focus,
    Status,
    Trmnl,
    Apps,
    Settings,
    Shortcut(UserAppId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Widget {
    pub kind: Kind,
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    widgets: [Option<Widget>; MAX_WIDGETS],
}

impl Default for Layout {
    fn default() -> Self {
        let mut layout = Self::empty();
        for kind in [
            Kind::Clock,
            Kind::Trmnl,
            Kind::Apps,
            Kind::Status,
            Kind::Settings,
        ] {
            layout.add(kind);
        }
        layout.resize(0);
        layout
    }
}

impl Layout {
    pub const fn empty() -> Self {
        Self {
            widgets: [None; MAX_WIDGETS],
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = Widget> {
        self.widgets.iter().flatten().copied()
    }
    pub fn len(&self) -> usize {
        self.iter().count()
    }
    pub fn is_empty(&self) -> bool {
        self.widgets[0].is_none()
    }
    pub fn get(&self, index: usize) -> Option<Widget> {
        self.widgets.get(index).copied().flatten()
    }
    pub fn position(&self, kind: Kind) -> Option<usize> {
        self.iter().position(|widget| widget.kind == kind)
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn add(&mut self, kind: Kind) -> bool {
        if self.position(kind).is_some() {
            return false;
        }
        let Some(slot) = self.widgets.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(Widget { kind, wide: false });
        true
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.len() {
            return false;
        }
        self.widgets[index..].rotate_left(1);
        self.widgets[MAX_WIDGETS - 1] = None;
        true
    }
    pub fn move_to(&mut self, index: usize, to: usize) -> bool {
        if index.max(to) >= self.len() || index == to {
            return false;
        }
        if index < to {
            self.widgets[index..=to].rotate_left(1);
        } else {
            self.widgets[to..=index].rotate_right(1);
        }
        true
    }
    pub fn resize(&mut self, index: usize) -> bool {
        let Some(Some(widget)) = self.widgets.get_mut(index) else {
            return false;
        };
        widget.wide = !widget.wide;
        true
    }
    /// Row-major order. A wide widget never straddles rows or pages.
    pub fn placement(&self, index: usize) -> Option<(usize, usize, usize)> {
        let mut cell = 0usize;
        for (i, widget) in self.iter().enumerate() {
            if widget.wide {
                cell = cell.next_multiple_of(2);
            }
            if i == index {
                return Some((cell / (2 * ROWS), cell / 2 % ROWS, cell % 2));
            }
            cell += if widget.wide { 2 } else { 1 };
        }
        None
    }

    /// Compact ASCII transport, also stored as one validated NVS blob.
    pub fn encode_text(&self) -> String {
        let mut out = String::from("1");
        for widget in self.iter() {
            out.push(',');
            out.push(if widget.wide { '+' } else { '-' });
            let token = match &widget.kind {
                Kind::Clock => "c",
                Kind::Focus => "f",
                Kind::Status => "s",
                Kind::Trmnl => "t",
                Kind::Apps => "a",
                Kind::Settings => "p",
                Kind::Shortcut(id) => {
                    out.push('@');
                    id.as_str()
                }
            };
            out.push_str(token);
        }
        out
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(',');
        if parts.next()? != "1" {
            return None;
        }
        let mut layout = Self::empty();
        // Older builds also allowed a shortcut to the removable Clock.
        // Preserve the real widget when both exist, regardless of order.
        let has_clock = parts.clone().any(|part| matches!(part, "-c" | "+c"));
        let mut shortcut = false;
        for part in parts {
            let (width, token) = part.split_at_checked(1)?;
            let kind = match token {
                "c" => Kind::Clock,
                "@clock" if !shortcut && matches!(width, "-" | "+") => {
                    shortcut = true;
                    if has_clock {
                        continue;
                    }
                    Kind::Clock
                }
                "f" => Kind::Focus,
                "s" => Kind::Status,
                "t" => Kind::Trmnl,
                "a" => Kind::Apps,
                "p" => Kind::Settings,
                _ => Kind::Shortcut(UserAppId::parse(token.strip_prefix('@')?)?),
            };
            if !layout.add(kind) {
                return None;
            }
            match width {
                "+" => {
                    layout.resize(layout.len() - 1);
                }
                "-" => (),
                _ => return None,
            }
        }
        Some(layout)
    }
}

impl Record for Layout {
    const MAX_BYTES: usize = 1 + MAX_WIDGETS * 23;
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(self.encode_text().as_bytes());
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        Self::parse(core::str::from_utf8(bytes).ok()?)
    }
}

#[cfg(test)]
#[path = "../../tests/os/home.rs"]
mod tests;
