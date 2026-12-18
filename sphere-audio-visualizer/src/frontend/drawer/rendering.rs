use egui::Ui;

use crate::rendering::wgpu::{MetaballsSettings, RaytracerSettings};

use super::UiDrawer;

impl UiDrawer for RaytracerSettings {
    fn ui(&mut self, _ui: &mut Ui) {}
}

impl UiDrawer for MetaballsSettings {
    fn ui(&mut self, _ui: &mut Ui) {}
}
