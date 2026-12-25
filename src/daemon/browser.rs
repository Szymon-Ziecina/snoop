//! Opens pages in the default browser and brings its window to the front.
use crate::hyprland;
use gtk4::gio;
use gtk4::prelude::*;
use std::path::Path;

/// Opens a local page in a new tab. An open browser window is focused first, also on another workspace. Otherwise the
/// browser starts on the current one.
pub fn open_file(path: &Path) -> Result<(), String> {
    // Local pages may belong to a different program, so the browser is the program for web addresses.
    let browser =
        gio::AppInfo::default_for_uri_scheme("https").ok_or("No default browser is set. Choose one and try again.")?;
    if let Some(window) = hyprland::find_window(&window_classes(&browser))
        && let Err(why) = hyprland::focus_window(&window)
    {
        eprintln!("snoop: {why}");
    }
    let address = gio::File::for_path(path).uri();
    browser
        .launch_uris(&[&address], gio::AppLaunchContext::NONE)
        .map_err(|error| format!("The browser can't be started: {}", error.message()))
}

/// Names that the browser's windows may have as their class.
fn window_classes(browser: &gio::AppInfo) -> Vec<String> {
    let desktop_id = browser.id().map(|id| id.trim_end_matches(".desktop").to_string());
    let program = browser.executable().and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
    [desktop_id, program].into_iter().flatten().collect()
}
