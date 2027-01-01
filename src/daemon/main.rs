//! The daemon: waits in the background and shows the selection overlay.

mod animation;
mod app;
mod browser;
mod capture;
mod chooser;
mod config;
mod engine;
mod frame;
mod geometry;
mod gpu_buffer;
mod hotkey;
mod hyprland;
#[path = "../ipc.rs"]
mod ipc;
mod notification;
mod overlay;
mod selection;
mod theme;
mod upload_page;
mod yandex;

fn main() {
    app::run(std::env::args().any(|argument| argument == "--open"));
}
