mod api;
mod app;
mod auth;
mod dashboard;
mod dom;
mod logs;
mod settings;
mod users;

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn boot_app() {
    app::boot_app();
}
