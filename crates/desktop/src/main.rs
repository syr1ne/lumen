//! The desktop app's entry point; the app itself is the library (shared with
//! the iPhone app).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    lumen_desktop_lib::run();
}
