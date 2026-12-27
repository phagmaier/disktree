use eframe::egui::{Rect, Ui};

pub struct HoldButton {
    pub label: &'static str,
}

impl HoldButton {
    pub fn new(label: &'static str) -> Self {
        Self { label }
    }

    pub fn show(&mut self, _ui: &Ui, _area: Rect, _is_enabled: bool) -> bool {
        false
    }
}
