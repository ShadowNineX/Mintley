//! Toolkit-independent views produced by built-in apps.
use super::display::Bitmap;
use alloc::{string::String, vec::Vec};

#[derive(Clone, Debug, Default)]
pub struct Control {
    pub label: String,
    pub detail: String,
    pub enabled: bool,
    pub toggle: bool,
    pub checked: bool,
    pub action: i32,
}
#[derive(Clone, Debug, Default)]
pub struct KeyRow {
    pub keys: Vec<Control>,
}
#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub amount: String,
    pub remaining: String,
    pub percent: String,
    pub fraction: f32,
}
#[derive(Default)]
pub struct SettingsView {
    pub title: String,
    pub status: String,
    pub label: String,
    pub empty: String,
    pub page: String,
    pub mask: String,
    pub focus: i32,
    pub keyboard: bool,
    pub menu: bool,
    pub compact: bool,
    pub controls: Vec<Control>,
    pub entries: Vec<Control>,
    pub keys: Vec<KeyRow>,
    pub usage: Vec<Usage>,
}
pub struct AppView<'a> {
    pub title: String,
    pub message: &'a str,
    pub bitmap: Option<Bitmap<'a>>,
    pub fullscreen: bool,
    pub controls: [&'a str; 3],
}
