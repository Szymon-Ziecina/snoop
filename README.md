# Snoop

Select a part of the screen on Hyprland and look it up with a reverse image search in your browser.

![Selecting a painting on a web page while the rest of the frozen screen is tinted](assets/screenshot.png)

<sub>Shown: the Wikipedia article [The Great Wave off Kanagawa](https://en.wikipedia.org/wiki/The_Great_Wave_off_Kanagawa), text under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).</sub>

- **The screen freezes at once.** Press the key, and what you see is what you select, even in a playing video. On the development laptop this takes 30 to 40 ms, and a little longer the first time after starting.
- **Box, window or whole screen.** Drag a box, click a window, or click an empty spot. The selection glides from window to window, like the screenshot tool of the [Caelestia](https://github.com/caelestia-dots/shell) shell.
- **Straight to the results.** They open in a new tab, and Snoop takes you to your browser if it is on another workspace.
- **Your choice of site.** Google, Bing, Yandex, SauceNAO, TinEye, or your own.
- **Quiet.** It waits in the background without using the processor.

Written in Rust with GTK 4 and gtk4-layer-shell.

## Will it run on my system?

Snoop is in daily use on Arch-based Linux (CachyOS) with Hyprland 0.57 using a Lua configuration, the Caelestia shell, Intel graphics and Firefox.

| System | What to expect |
|---|---|
| Hyprland with Caelestia | Supported. The colours follow your Caelestia scheme |
| Hyprland without Caelestia | Works, with built-in colours |
| Sway | Works. You bind the key yourself, windows can't be selected by clicking, and the browser isn't brought to the front |
| Other desktops with `wlr-screencopy` and layer shell | May work like on Sway. Untested |
| GNOME, KDE Plasma, X11 | No |

Version 0.2.1 was also tried in virtual machines without Caelestia: installing, opening with the key, dragging a box, choosing a site and handing the picture to the browser. A stand-in took the place of the browser, so the searches themselves weren't part of it.

| Distribution | Desktop | Installed from |
|---|---|---|
| Arch Linux | Hyprland 0.57 | Arch package |
| openSUSE Tumbleweed | Hyprland 0.57 | Source |
| Ubuntu 26.04 | Hyprland 0.53 with `hyprland.conf` | Source |
| Fedora 44 | Sway | Source |
| Debian 13 | Sway | Ready-made download |

Several monitors, scaling and rotated monitors were tested with virtual monitors. Other browsers and touchscreens should work but are untested.

**Required:** GTK 4.18 or newer, gtk4-layer-shell and Mesa (for `libgbm`). Yandex also needs `curl`. The ready-made download is for 64-bit Intel and AMD processors and needs glibc 2.39 or newer.

## Install

**Arch-based systems:** build and install a package, then continue with [Start at login](#3-start-at-login):

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/Szymon-Ziecina/snoop.git
cd snoop/packaging/arch
makepkg -si
```

The programs are then in `/usr/bin`, so write `snoop` wherever this page says `~/.local/bin/snoop`.

The package is called `snoop-hyprland`, because `snoop` in the AUR is a different program.

### 1. Dependencies

| System | Command |
|---|---|
| Arch | `sudo pacman -S --needed gtk4 gtk4-layer-shell mesa curl` |
| Debian 13, Ubuntu 26.04 | `sudo apt install libgtk-4-1 libgtk4-layer-shell0 libgbm1 curl` |
| Fedora | `sudo dnf install gtk4 gtk4-layer-shell mesa-libgbm curl` |

### 2. Snoop

**Ready-made:** download the archive from [Releases](https://github.com/Szymon-Ziecina/snoop/releases/latest), then:

```sh
tar xf snoop-*-x86_64-linux.tar.gz
cd snoop-*-x86_64-linux
install -Dm755 -t ~/.local/bin snoop snoop-daemon
```

**From source,** with Rust 1.93 or newer. Debian 13 has an older one, so use the download there.

| System | Needed to build |
|---|---|
| Arch | `sudo pacman -S --needed base-devel git rust` |
| Ubuntu 26.04 | `sudo apt install git cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libgbm-dev` |
| Fedora | `sudo dnf install git cargo gcc gtk4-devel gtk4-layer-shell-devel mesa-libgbm-devel` |
| openSUSE | `sudo zypper install git cargo gcc gtk4-devel gtk4-layer-shell-devel libgbm-devel` |

```sh
git clone https://github.com/Szymon-Ziecina/snoop.git
cd snoop
cargo build --release
install -Dm755 -t ~/.local/bin target/release/snoop target/release/snoop-daemon
```

Keep the two programs in the same folder: `snoop` is the small one that the key runs, and `snoop-daemon` shows the selection.

### 3. Start at login

For a Lua configuration of Hyprland:

```lua
hl.on("hyprland.start", function() hl.exec_cmd("~/.local/bin/snoop daemon") end)
-- Snoop animates itself
hl.layer_rule({ match = { namespace = "^snoop.*$" }, no_anim = true })
```

For older Hyprland with `hyprland.conf` (0.57 ignored this file when tested):

```ini
exec-once = ~/.local/bin/snoop daemon
layerrule = no_anim on, match:namespace ^snoop.*$
```

For Sway:

```
exec ~/.local/bin/snoop daemon
bindsym Mod4+Shift+f exec ~/.local/bin/snoop
```

To start it right away:

```sh
~/.local/bin/snoop daemon
```

### Update

With the Arch package, run `git pull` and `makepkg -si` in the same folder, then `snoop quit` and `snoop daemon`. Otherwise, download the new archive, or run `git pull` and `cargo build --release` in the source folder. Stop Snoop, install the new version as above, and start it again:

```sh
~/.local/bin/snoop quit
# install
~/.local/bin/snoop daemon
```

### Remove

Delete the lines from your Hyprland configuration. If you installed the Arch package, run `snoop quit` and `sudo pacman -Rns snoop-hyprland`. Otherwise:

```sh
~/.local/bin/snoop quit
rm ~/.local/bin/snoop ~/.local/bin/snoop-daemon
```

Your settings are in `~/.config/snoop`. Delete that folder too if you don't want to keep them.

## Use

Press **Super + Shift + F**.

| | |
|---|---|
| Drag | Search what is in the box |
| Click a window | Search the whole window |
| Click where there is no window | Search the whole screen |
| Esc, right click, or the key again | Cancel |

**The first time,** Snoop asks where to search, and remembers your answer. Choose a site from the list, or **Other…** to enter [your own](#your-own-engine). Esc cancels without searching.

After that, the search starts when you let go of the mouse button. If no browser window is open, the browser starts on the current workspace.

The same from a terminal or your own key binding:

| Command | |
|---|---|
| `snoop` | Start a selection, or cancel it. Starts the background process if necessary |
| `snoop daemon` | Start the background process |
| `snoop quit` | Stop it |

## Settings

Settings are in `~/.config/snoop/config.toml`. Create the file if you want to change something. Changes apply when you save, and mistakes are reported in a notification.

| Setting | Default | |
|---|---|---|
| `engine` | none | Where to search, see below. Without it, Snoop asks after the next selection and adds your answer to the file |
| `key` | `"SUPER + SHIFT + F"` | `SUPER`, `CTRL`, `ALT` and `SHIFT` with a key, or a single special key such as `F12`. `"none"` if you bind it yourself |

### Search engines

| `engine` | Site | Tested |
|---|---|---|
| `"google"` | Google Lens | Works. May ask whether you are a robot, mostly in a browser without cookies |
| `"bing"` | Bing | Works |
| `"yandex"` | Yandex | Works |
| `"saucenao"` | SauceNAO, for anime and art | Works |
| `"tineye"` | TinEye | Asked whether the visitor is a robot in an empty browser profile. Not tested further |

These sites can change how they accept pictures at any time.

### Your own engine

Any site with an upload form for pictures can work. Choose **Other…** when Snoop asks where to search, or write it in the settings yourself:

```toml
engine = "example"

[engines.example]
address = "https://example.com/search"
field = "image"
```

| Setting | |
|---|---|
| `address` | Where the form is sent: the `action` of the site's upload form |
| `field` | The `name` of the form's file input |
| `upload` | `"file"` (default), or `"base64"` if the site expects the picture as Base64 text |

Sites that only accept uploads from their own pages won't work.

## Privacy

- Nothing is sent before you let go of the mouse button and, the first time, choose a site. Then only the selected part is sent, and only to the site that you chose.
- It is sent as a JPEG picture, made smaller if it is longer than 1600 pixels.
- Your browser does the upload, so the site sees your cookies and login there, as with any normal upload. The exception is Yandex: Snoop uploads the picture with `curl`, and the browser only opens the results.
- To hand the picture to the browser, Snoop writes a temporary page to `$XDG_RUNTIME_DIR`, readable only by you. It is deleted after one minute, or when Snoop quits.
- Pictures are never kept or logged. The frozen screens are released when the selection closes.
- If the settings contain a mistake, Snoop keeps the last working ones or doesn't search. It never switches to another site by itself.

## Problems

### The key does nothing

Run `~/.local/bin/snoop` in a terminal.

- **The selection opens:** the key isn't registered. It may be in use, which a notification tells you when Snoop starts. Choose another one, or set `key = "none"` and bind `~/.local/bin/snoop` in your Hyprland configuration.
- **Nothing happens:** run `~/.local/bin/snoop quit`, then `~/.local/bin/snoop-daemon --open`, and read the error.

### Other problems

| What you see | Try |
|---|---|
| The site asks whether you are a robot | Answer it in the browser, or choose another engine |
| The site shows an error or its start page | It may have changed its upload form. Choose another engine |
| The selection slides or fades in twice | Add the layer rule from [Start at login](#3-start-at-login) |
| "The screen couldn't be captured" | Check that the monitor is on and that your desktop supports `wlr-screencopy` |

## Development

```sh
cargo build --profile quick                        # fast incremental build
cargo test
cargo fmt && cargo clippy --all-targets
SNOOP_TRACE=1 target/quick/snoop-daemon --open     # log timings
```

Only one daemon can run at a time, so stop an installed one first with `snoop quit`.

| Path | |
|---|---|
| `src/main.rs`, `src/ipc.rs` | The `snoop` client and its socket connection to the daemon |
| `src/daemon/app.rs` | Windows, application state and events |
| `src/daemon/capture.rs`, `gpu_buffer.rs`, `frame.rs` | Taking the picture of the screen and cutting out the selection |
| `src/daemon/selection.rs`, `geometry.rs` | What is selected, independent of the user interface |
| `src/daemon/overlay.rs`, `animation.rs`, `theme.rs` | Drawing, animation and colours |
| `src/daemon/chooser.rs` | The list of search sites that is shown the first time |
| `src/daemon/engine.rs`, `upload_page.rs`, `yandex.rs` | The search sites and how pictures get there |
| `src/daemon/browser.rs`, `hyprland.rs`, `hotkey.rs` | The browser window, Hyprland and the key |
| `src/daemon/config.rs`, `notification.rs` | Settings and error messages |

**Adding an engine:** if the site has a normal upload form, add it to `BUILT_IN` and `Engine::built_in` in `engine.rs`, and describe it in `describe` in `chooser.rs`.

## License

[MIT](LICENSE)
