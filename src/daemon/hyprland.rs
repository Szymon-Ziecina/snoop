//! Asks Hyprland about windows, monitors and the pointer. Other desktops simply get no windows.
use crate::geometry::{Point, Rect};
use crate::ipc;
use crate::selection::WindowArea;
use serde_json::Value;
use std::cmp::Reverse;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// Hyprland's runtime folder, or `None` on other desktops.
pub fn runtime_dir() -> Option<PathBuf> {
    Some(ipc::runtime_dir().join("hypr").join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?))
}

/// Sends a command to Hyprland's control socket and returns the reply.
pub fn request(command: &str) -> Result<String, String> {
    let dir = runtime_dir().ok_or("Hyprland isn't running")?;
    let talk = || -> std::io::Result<String> {
        let mut socket = UnixStream::connect(dir.join(".socket.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.write_all(command.as_bytes())?;
        let mut reply = String::new();
        socket.read_to_string(&mut reply)?;
        Ok(reply.trim().to_string())
    };
    talk().map_err(|e| format!("Hyprland doesn't answer: {e}"))
}

pub fn request_json(command: &str) -> Result<Value, String> {
    serde_json::from_str(&request(&format!("j/{command}"))?).map_err(|_| "Hyprland's reply isn't readable".into())
}

/// Finds the most recently used window with one of the given classes and returns its address.
pub fn find_window(classes: &[String]) -> Option<String> {
    find_window_in(&request_json("clients").ok()?, classes)
}

fn find_window_in(clients: &Value, classes: &[String]) -> Option<String> {
    let is_wanted = |client: &&Value| {
        let class = client["class"].as_str().unwrap_or("");
        client["mapped"] == true && classes.iter().any(|wanted| wanted.eq_ignore_ascii_case(class))
    };
    let windows = clients.as_array()?.iter().filter(is_wanted);
    let window = windows.min_by_key(|client| client["focusHistoryID"].as_i64().unwrap_or(i64::MAX))?;
    window["address"].as_str().map(String::from)
}

/// Focuses a window and shows its workspace.
pub fn focus_window(address: &str) -> Result<(), String> {
    // The first command is for a Lua configuration, the second for `hyprland.conf`.
    let reply = request(&format!("/eval hl.dispatch(hl.dsp.focus({{ window = \"address:{address}\" }}))"))?;
    if reply == "ok" || request(&format!("/dispatch focuswindow address:{address}"))? == "ok" {
        return Ok(());
    }
    Err(format!("Hyprland can't show the browser window: {reply}"))
}

/// The state of the desktop at one moment.
#[derive(Debug, Default)]
pub struct Desktop {
    monitors: Value,
    clients: Value,
    pointer: Option<Point>,
    pub border_width: f64,
    pub rounding: f64,
}

impl Desktop {
    pub fn load() -> Self {
        let get = |command| request_json(command).unwrap_or_default();
        let pointer = get("cursorpos");
        Self {
            monitors: get("monitors"),
            clients: get("clients"),
            pointer: number(&pointer["x"]).zip(number(&pointer["y"])).map(|(x, y)| Point::new(x, y)),
            border_width: number(&get("getoption general:border_size")["int"]).unwrap_or(1.0),
            rounding: number(&get("getoption decoration:rounding")["int"]).unwrap_or(0.0),
        }
    }

    fn monitor(&self, name: &str) -> Option<&Value> {
        self.monitors.as_array()?.iter().find(|monitor| monitor["name"] == name)
    }

    /// The pointer relative to the monitor, or `None` if it is on another one.
    pub fn pointer_on(&self, monitor: &str, screen: Rect) -> Option<Point> {
        let origin = position(self.monitor(monitor)?)?;
        let point = Point::new(self.pointer?.x - origin.x, self.pointer?.y - origin.y);
        ((0.0..screen.width).contains(&point.x) && (0.0..screen.height).contains(&point.y)).then_some(point)
    }

    /// The visible windows on a monitor, topmost first, relative to the monitor.
    pub fn windows_on(&self, monitor: &str) -> Vec<WindowArea> {
        self.find_windows(monitor).unwrap_or_default()
    }

    fn find_windows(&self, monitor: &str) -> Option<Vec<WindowArea>> {
        let monitor = self.monitor(monitor)?;
        let origin = position(monitor)?;
        // An open special workspace covers the normal one.
        let special = &monitor["specialWorkspace"];
        let is_special_open = special["name"].as_str().is_some_and(|name| !name.is_empty());
        let workspace = if is_special_open { &special["name"] } else { &monitor["activeWorkspace"]["name"] };

        let mut windows: Vec<&Value> = self.clients.as_array()?.iter().collect();
        windows.retain(|w| w["workspace"]["name"] == *workspace && w["mapped"] == true && w["hidden"] == false);
        windows.sort_by_key(|w| {
            let floating = w["floating"] == true;
            // Recently used floating windows are usually above the others.
            let last_used = if floating { w["focusHistoryID"].as_i64() } else { None };
            (Reverse(w["pinned"] == true), Reverse(is_fullscreen(w)), Reverse(floating), last_used)
        });
        let area = |w: &Value| {
            let (at, size) = (&w["at"], &w["size"]);
            let rect = Rect::new(number(&at[0])?, number(&at[1])?, number(&size[0])?, number(&size[1])?);
            Some(WindowArea { rect: rect.translated(-origin.x, -origin.y), fullscreen: is_fullscreen(w) })
        };
        Some(windows.into_iter().filter_map(area).collect())
    }
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64()
}

fn position(monitor: &Value) -> Option<Point> {
    Some(Point::new(number(&monitor["x"])?, number(&monitor["y"])?))
}

/// Maximised windows (1) keep their border and gaps, unlike fullscreen ones (2 and 3).
fn is_fullscreen(window: &Value) -> bool {
    window["fullscreen"].as_i64().is_some_and(|state| state >= 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn client(x: i32, workspace: &str, changes: Value) -> Value {
        let mut client = json!({"at": [x, 0], "size": [100, 100], "workspace": {"name": workspace}, "mapped": true,
            "hidden": false, "pinned": false, "floating": false, "fullscreen": 0, "focusHistoryID": 0});
        client.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        client
    }

    fn desktop(special: &str, clients: Vec<Value>) -> Desktop {
        let monitors = json!([
            {"name": "DP-1", "x": 0, "y": 0, "activeWorkspace": {"name": "1"}, "specialWorkspace": {"name": special}},
            {"name": "DP-2", "x": -1920, "y": -200, "activeWorkspace": {"name": "2"}, "specialWorkspace": {"name": ""}},
        ]);
        Desktop { monitors, clients: clients.into(), pointer: Some(Point::new(-1900.0, -150.0)), ..Desktop::default() }
    }

    fn positions(desktop: &Desktop, monitor: &str) -> Vec<f64> {
        desktop.windows_on(monitor).iter().map(|window| window.rect.x).collect()
    }

    #[test]
    fn windows_are_sorted_from_top_to_bottom() {
        let desktop = desktop(
            "",
            vec![
                client(1, "1", json!({})),
                client(2, "1", json!({"floating": true, "focusHistoryID": 5})),
                client(3, "1", json!({"floating": true, "focusHistoryID": 2})),
                client(4, "1", json!({"fullscreen": 2})),
                client(5, "1", json!({"floating": true, "pinned": true, "focusHistoryID": 9})),
            ],
        );
        assert_eq!(positions(&desktop, "DP-1"), [5.0, 4.0, 3.0, 2.0, 1.0]);
    }

    #[test]
    fn only_visible_windows_count() {
        let clients = vec![
            client(1, "1", json!({})),
            client(2, "3", json!({})),
            client(3, "special:notes", json!({})),
            client(4, "1", json!({"hidden": true})),
        ];
        assert_eq!(positions(&desktop("", clients.clone()), "DP-1"), [1.0]);
        assert_eq!(positions(&desktop("special:notes", clients), "DP-1"), [3.0]);
    }

    #[test]
    fn positions_are_relative_to_the_monitor() {
        let desktop = desktop("", vec![client(-1910, "2", json!({}))]);
        let window = desktop.windows_on("DP-2")[0].rect;
        assert_eq!((window.x, window.y), (10.0, 200.0));
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        assert_eq!(desktop.pointer_on("DP-2", screen), Some(Point::new(20.0, 50.0)));
        assert_eq!(desktop.pointer_on("DP-1", screen), None);
    }

    #[test]
    fn finds_the_last_used_browser_window() {
        let window = |class: &str, address: &str, last_used: i32| json!({"class": class, "address": address, "focusHistoryID": last_used, "mapped": true});
        let clients = json!([window("Firefox", "0x1", 4), window("foot", "0x2", 0), window("firefox", "0x3", 2)]);
        assert_eq!(find_window_in(&clients, &["firefox".into()]).as_deref(), Some("0x3"));
        assert_eq!(find_window_in(&clients, &["chromium".into()]), None);
    }

    #[test]
    fn missing_answers_mean_no_windows() {
        assert!(Desktop::default().windows_on("DP-1").is_empty());
    }
}
