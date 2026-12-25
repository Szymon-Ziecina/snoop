//! Opens addresses in the default browser and brings its window to the front.
use crate::hyprland;
use gtk4::gio;
use gtk4::prelude::*;

fn default_browser() -> Result<gio::AppInfo, String> {
    // Local pages may belong to a different program, so the browser is the program for web addresses.
    gio::AppInfo::default_for_uri_scheme("https")
        .ok_or("No default browser is set. Choose one in the system settings and try again.".into())
}

/// Focuses the last used browser window, also on another workspace. Does nothing if there is none.
pub fn focus() -> Result<(), String> {
    if let Some(window) = hyprland::find_window(&window_classes(&default_browser()?))
        && let Err(why) = hyprland::focus_window(&window)
    {
        eprintln!("snoop: {why}");
    }
    Ok(())
}

/// Opens an address in a new tab of the focused window, or starts the browser on the current workspace.
pub fn open(address: &str) -> Result<(), String> {
    default_browser()?
        .launch_uris(&[address], gio::AppLaunchContext::NONE)
        .map_err(|error| format!("The browser can't be started: {}", error.message()))
}

/// Names that the browser's windows may have as their class.
fn window_classes(browser: &gio::AppInfo) -> Vec<String> {
    let desktop_id = browser.id().map(|id| id.trim_end_matches(".desktop").to_string());
    let program = browser.executable().and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
    [desktop_id, program].into_iter().flatten().collect()
}
