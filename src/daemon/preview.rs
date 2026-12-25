//! Shows the selected part in a small window.
use crate::frame::Image;
use gtk4::prelude::*;
use gtk4::{gdk, glib};

const LONGEST_SIDE: f64 = 900.0;

/// `scale` is the number of pixels per logical unit.
pub fn show(image: &Image, scale: f64) {
    let (width, height) = (image.width as f64 / scale, image.height as f64 / scale);
    let fit = (LONGEST_SIDE / width.max(height)).min(1.0);
    let picture = gtk4::Picture::for_paintable(&image.to_texture());
    picture.set_size_request((width * fit).round() as i32, (height * fit).round() as i32);
    // Windows with a fixed size float instead of being tiled.
    let window = gtk4::Window::builder().title("Snoop preview").child(&picture).resizable(false).build();
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gdk::Key::Escape {
                window.close();
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);
    window.present();
}
