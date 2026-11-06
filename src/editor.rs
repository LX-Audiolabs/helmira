use std::sync::Arc;

use aura::prelude::*;
use aura_editor::typed::LxSlintEditor;

use crate::HelmiraParams;

slint::include_modules!();

pub fn create_editor(params: Arc<HelmiraParams>) -> Option<Box<dyn Editor>> {
    Some(Box::new(LxSlintEditor::new(
        params,
        (1100, 740),
        |_| AppWindow::new().expect("create Helmira window"),
        |_, _| {},
    )))
}
