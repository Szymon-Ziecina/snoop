//! Desktop notifications, used for problems only.
use gtk4::gio;
use gtk4::glib::prelude::*;
use gtk4::glib::{self, Variant};
use std::collections::HashMap;

pub fn show_problem(message: &str) {
    eprintln!("snoop: {message}");
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    let (actions, hints): (Vec<String>, HashMap<String, Variant>) = Default::default();
    let parameters = ("Snoop", 0u32, "dialog-warning", "Snoop", message, actions, hints, -1i32).to_variant();
    bus.call(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "Notify",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
        |result: Result<Variant, glib::Error>| {
            if let Err(error) = result {
                eprintln!("snoop: no notification: {error}");
            }
        },
    );
}
