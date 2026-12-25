//! The daemon: waits in the background and shows the selection overlay.

mod animation;
mod app;
mod capture;
mod frame;
mod geometry;
mod gpu_buffer;
mod hotkey;
mod hyprland;
#[path = "../ipc.rs"]
mod ipc;
mod overlay;
mod preview;
mod selection;
mod theme;

fn main() {
    app::run(std::env::args().any(|argument| argument == "--open"));
}
