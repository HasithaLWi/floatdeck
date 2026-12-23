#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod launcher;
mod models;
mod persistence;
mod screenshot;
mod win32;

fn main() {
    app::run()
}
