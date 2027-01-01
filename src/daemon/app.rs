//! Application state: one overlay window per monitor, the client's commands and the desktop's events.
use crate::chooser::Chooser;
use crate::config::{self, Config};
use crate::engine::{Engine, Upload};
use crate::frame::Frame;
use crate::geometry::Rect;
use crate::gpu_buffer::{self, DisplayFormats};
use crate::hyprland::{self, Desktop};
use crate::overlay::{CloseReason, Overlay, WindowStyle};
use crate::selection::{Selection, Selector};
use crate::theme::Theme;
use crate::{browser, capture, hotkey, ipc, notification, upload_page, yandex};
use glib::ControlFlow;
use gtk4::prelude::*;
use gtk4::{cairo, gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::time::Duration;

/// Editors often change a file in several steps. The settings are read when it has been quiet for this long.
const CONFIG_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// The screen is being captured.
    Capturing,
    Selecting,
    /// The closing animation is running.
    Closing,
}

/// The overlay on one monitor.
struct Screen {
    /// The monitor's name, such as `DP-1`.
    name: String,
    monitor: gdk::Monitor,
    window: gtk4::Window,
    overlay: Overlay,
    frame: RefCell<Option<Frame>>,
}

impl Screen {
    /// The size of the monitor in logical units, starting at 0, 0.
    fn area(&self) -> Rect {
        let size = self.monitor.geometry();
        Rect::new(0.0, 0.0, f64::from(size.width()), f64::from(size.height()))
    }
}

struct App {
    main_loop: glib::MainLoop,
    state: Cell<State>,
    screens: RefCell<Vec<Rc<Screen>>>,
    monitors: gio::ListModel,
    displayable: DisplayFormats,
    /// `None` until the settings have been read without a mistake. There is no fallback, because it could send a
    /// picture to a site that the user didn't choose.
    config: RefCell<Option<Config>>,
    config_timer: RefCell<Option<glib::SourceId>>,
    /// The list of search sites, while it is open.
    chooser: RefCell<Option<Chooser>>,
    /// Monitors were added or removed while the overlay was open.
    is_outdated: Cell<bool>,
    is_tracing: bool,
}

pub fn run(open: bool) {
    // Only one daemon per session. The lock is held until the process exits.
    let lock = std::fs::File::create(ipc::runtime_dir().join("snoop.lock")).expect("cannot create the lock file");
    if lock.try_lock().is_err() {
        if open {
            ipc::send("toggle");
        }
        return;
    }
    let _ = std::fs::remove_file(ipc::socket_path());
    upload_page::remove_leftovers();
    let listener = UnixListener::bind(ipc::socket_path()).expect("cannot open the socket");
    listener.set_nonblocking(true).expect("cannot use the socket");

    if let Err(error) = gtk4::init() {
        eprintln!("snoop: no display: {error}");
        std::process::exit(1);
    }
    let app = App::new();
    app.create_screens();
    app.connect_signals();
    app.watch_hyprland();
    app.load_config();
    app.listen(listener);
    if open {
        app.open();
    } else {
        app.warm_up();
    }
    app.main_loop.run();
    upload_page::remove_leftovers();
    let _ = std::fs::remove_file(ipc::socket_path());
}

/// Calls `changed` whenever the file is modified, for the lifetime of the process.
fn watch_file(path: std::path::PathBuf, changed: impl Fn() + 'static) {
    let file = gio::File::for_path(path);
    if let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        monitor.connect_changed(move |_, _, _, _| changed());
        // Dropping the monitor would stop it.
        std::mem::forget(monitor);
    }
}

/// Uploads the picture and shows the results in the browser.
async fn search(engine: Engine, jpeg: Vec<u8>) -> Result<(), String> {
    if !gio::NetworkMonitor::default().is_network_available() {
        return Err("There is no internet connection. Connect and try again.".into());
    }
    browser::focus()?;
    let address = match engine.upload {
        Upload::Form(form) => {
            let page = upload_page::create(&engine.name, &form, &jpeg)
                .map_err(|error| format!("The picture can't be handed to the browser: {error}"))?;
            gio::File::for_path(page).uri().into()
        }
        Upload::Yandex => {
            let upload = gio::spawn_blocking(move || yandex::upload(&jpeg)).await;
            upload.unwrap_or_else(|_| Err("The picture couldn't be uploaded.".into()))?
        }
    };
    browser::open(&address)
}

impl App {
    fn new() -> Rc<Self> {
        let css = gtk4::CssProvider::new();
        css.load_from_string("window.snoop { background: none; }");
        let display = gdk::Display::default().expect("no display");
        gtk4::style_context_add_provider_for_display(&display, &css, gtk4::STYLE_PROVIDER_PRIORITY_USER + 1);
        Rc::new(Self {
            main_loop: glib::MainLoop::new(None, false),
            state: Cell::new(State::Idle),
            screens: RefCell::default(),
            monitors: display.monitors(),
            displayable: gpu_buffer::display_formats(&display),
            config: RefCell::default(),
            config_timer: RefCell::default(),
            chooser: RefCell::default(),
            is_outdated: Cell::default(),
            is_tracing: std::env::var_os("SNOOP_TRACE").is_some(),
        })
    }

    fn connect_signals(self: &Rc<Self>) {
        self.monitors.connect_items_changed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_, _, _, _| {
                app.is_outdated.set(true);
                app.cancel_choice();
                app.cancel();
            }
        ));
        watch_file(
            Theme::path(),
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    if let Some(theme) = Theme::load() {
                        app.screens.borrow().iter().for_each(|screen| screen.overlay.set_theme(theme));
                    }
                }
            ),
        );
        // A folder that doesn't exist can't be watched.
        let _ = std::fs::create_dir_all(config::path().parent().expect("has a folder"));
        watch_file(
            config::path(),
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || app.schedule_config()
            ),
        );
    }

    fn schedule_config(self: &Rc<Self>) {
        let load = glib::clone!(
            #[weak(rename_to = app)]
            self,
            move || {
                app.config_timer.take();
                app.load_config();
            }
        );
        if let Some(earlier) = self.config_timer.replace(Some(glib::timeout_add_local_once(CONFIG_DELAY, load))) {
            earlier.remove();
        }
    }

    /// Applies the settings. After a mistake, the previous ones stay active.
    fn load_config(&self) {
        match config::load() {
            Ok(config) => {
                self.config.replace(Some(config));
            }
            Err(why) => notification::show_problem(&why),
        }
        self.bind_key();
    }

    fn create_screens(self: &Rc<Self>) {
        for screen in self.screens.take() {
            screen.window.destroy();
        }
        self.is_outdated.set(false);
        let monitors = self.monitors.iter::<gdk::Monitor>().filter_map(Result::ok);
        let screens = monitors.filter_map(|monitor| self.create_screen(monitor)).collect();
        self.screens.replace(screens);
    }

    fn create_screen(self: &Rc<Self>, monitor: gdk::Monitor) -> Option<Rc<Screen>> {
        let name = monitor.connector()?.to_string();
        let overlay = Overlay::new(Theme::load().unwrap_or_default());
        let window = gtk4::Window::builder().child(&overlay).decorated(false).build();
        window.set_css_classes(&["snoop"]);
        window.init_layer_shell();
        window.set_namespace(Some("snoop"));
        window.set_layer(Layer::Overlay);
        window.set_monitor(Some(&monitor));
        for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            window.set_anchor(edge, true);
        }
        window.set_exclusive_zone(-1); // cover the panels

        let screen = Rc::new(Screen { name, monitor, window, overlay, frame: RefCell::default() });
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    app.cancel();
                }
                glib::Propagation::Stop
            }
        ));
        screen.window.add_controller(keys);
        screen.overlay.connect_cancelled(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |()| app.cancel()
        ));
        screen.overlay.connect_closed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |()| {
                if app.state.get() == State::Closing {
                    app.hide();
                }
            }
        ));
        screen.overlay.connect_selected(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            screen,
            move |selection| app.accept(&screen, selection)
        ));
        Some(screen)
    }

    fn toggle(self: &Rc<Self>) {
        if self.cancel_choice() {
            return;
        }
        match self.state.get() {
            State::Idle => self.open(),
            State::Capturing => {}
            State::Selecting => self.cancel(),
            State::Closing => {
                self.hide();
                self.open();
            }
        }
    }

    /// Captures all monitors, then shows the overlay with the frozen pictures.
    ///
    /// The windows are mapped during the capture to save time. They are empty until then, so they aren't in the picture.
    fn open(self: &Rc<Self>) {
        let asked = glib::monotonic_time();
        if self.config.borrow().is_none() {
            self.load_config();
            if self.config.borrow().is_none() {
                return;
            }
        }
        self.state.set(State::Capturing);
        if self.is_outdated.get() {
            self.create_screens();
        }
        // Makes sure that an earlier overlay has left the screen.
        gdk::Display::default().expect("no display").sync();
        let displayable = self.displayable.clone();
        let frames = gio::spawn_blocking(move || capture::capture_monitors(displayable));
        self.map_empty_windows();
        let app = self.clone();
        glib::spawn_future_local(async move {
            let desktop = Desktop::load();
            let frames = frames.await.unwrap_or_else(|_| Err("The screen couldn't be captured.".into()));
            app.trace("captured", asked);
            match frames {
                Ok(frames) => app.show(frames, &desktop, asked),
                Err(why) => {
                    app.hide();
                    notification::show_problem(&why);
                }
            }
        });
    }

    fn show(self: &Rc<Self>, frames: Vec<(String, Frame)>, desktop: &Desktop, asked: i64) {
        let screens = self.screens.borrow().clone();
        for (name, frame) in frames {
            let Some(screen) = screens.iter().find(|screen| screen.name == name) else { continue };
            let area = screen.area();
            let selector = Selector::new(area, desktop.windows_on(&name), desktop.pointer_on(&name, area));
            let style = WindowStyle {
                border_width: desktop.border_width,
                rounding: desktop.rounding,
                scale: frame.size().0 as f64 / area.width,
            };
            let texture = match frame.to_texture() {
                Ok(texture) => texture,
                Err(error) => {
                    eprintln!("snoop: the picture of {name} can't be shown: {error}");
                    continue;
                }
            };
            screen.overlay.open(texture, selector, style);
            screen.frame.replace(Some(frame));
            screen.window.set_keyboard_mode(KeyboardMode::Exclusive);
            if let Some(surface) = screen.window.surface() {
                let everything = cairo::RectangleInt::new(0, 0, area.width as i32, area.height as i32);
                surface.set_input_region(Some(&cairo::Region::create_rectangle(&everything)));
            }
            if self.is_tracing {
                self.trace_frames(&screen.window, asked);
            }
        }
        self.state.set(State::Selecting);
        if screens.iter().all(|screen| screen.frame.borrow().is_none()) {
            self.hide();
        }
    }

    fn cancel(&self) {
        self.close(CloseReason::Cancelled);
    }

    /// Starts the closing animation. The desktop can be used again at once.
    fn close(&self, reason: CloseReason) {
        if self.state.get() != State::Selecting {
            return;
        }
        self.state.set(State::Closing);
        for screen in self.screens.borrow().iter() {
            screen.frame.take();
            screen.window.set_keyboard_mode(KeyboardMode::None);
            if let Some(surface) = screen.window.surface() {
                surface.set_input_region(Some(&cairo::Region::create()));
            }
            screen.overlay.close(reason);
        }
    }

    /// Removes the overlay immediately.
    fn hide(&self) {
        for screen in self.screens.borrow().iter() {
            screen.overlay.reset();
            screen.window.set_visible(false);
        }
        self.state.set(State::Idle);
    }

    /// Searches for the selected part.
    fn accept(self: &Rc<Self>, screen: &Screen, selection: Selection) {
        let Some(frame) = screen.frame.take() else { return };
        let asked = glib::monotonic_time();
        let area = screen.area();
        let monitor = screen.monitor.clone();
        self.close(CloseReason::Selected);
        let app = self.clone();
        glib::spawn_future_local(async move {
            let encode = move || {
                let (width, height) = frame.size();
                frame.crop(selection.rect.to_pixels(&area, width, height))?.to_jpeg()
            };
            let picture = gio::spawn_blocking(encode).await;
            let picture = picture.unwrap_or_else(|_| Err("The selection can't be read.".into()));
            app.trace("encoded", asked);
            match picture {
                Ok(jpeg) => app.search_or_ask(&monitor, jpeg, asked),
                Err(why) => notification::show_problem(&why),
            }
        });
    }

    /// Searches with the engine from the settings. If there is none yet, the user chooses it first.
    fn search_or_ask(self: &Rc<Self>, monitor: &gdk::Monitor, jpeg: Vec<u8>, asked: i64) {
        let Some(config) = self.config.borrow().clone() else { return };
        if let Some(engine) = config.engine {
            self.start_search(engine, jpeg, asked);
            return;
        }
        let app = self.clone();
        let theme = Theme::load().unwrap_or_default();
        let chooser = Chooser::open(monitor, &theme, &config.own_engines, move |choice| {
            app.chooser.take();
            let Some(choice) = choice else { return };
            match config::save_engine(&choice) {
                Ok(()) => app.load_config(),
                Err(why) => notification::show_problem(&why),
            }
            app.start_search(choice.engine, jpeg, asked);
        });
        self.chooser.replace(Some(chooser));
    }

    /// Closes the list of search sites. Returns `false` if it isn't open.
    fn cancel_choice(&self) -> bool {
        let chooser = self.chooser.take();
        if let Some(chooser) = &chooser {
            chooser.cancel();
        }
        chooser.is_some()
    }

    fn start_search(self: &Rc<Self>, engine: Engine, jpeg: Vec<u8>, asked: i64) {
        let app = self.clone();
        glib::spawn_future_local(async move {
            match search(engine, jpeg).await {
                Ok(()) => app.trace("browser started", asked),
                Err(why) => notification::show_problem(&why),
            }
        });
    }

    /// Puts empty windows on the screen that don't react to the pointer or the keyboard.
    fn map_empty_windows(&self) {
        for screen in self.screens.borrow().iter() {
            screen.window.set_keyboard_mode(KeyboardMode::None);
            screen.window.set_visible(true);
            if let Some(surface) = screen.window.surface() {
                surface.set_input_region(Some(&cairo::Region::create()));
            }
        }
    }

    /// Maps the windows once, so that the first real opening doesn't include the initialisation cost.
    fn warm_up(self: &Rc<Self>) {
        self.map_empty_windows();
        let app = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if app.state.get() == State::Idle {
                app.hide();
            }
        });
    }

    fn bind_key(&self) {
        // Without usable settings, the key still explains the problem.
        let key = self.config.borrow().as_ref().map_or(config::DEFAULT_KEY.into(), |config| config.key.clone());
        if let Err(why) = hotkey::apply(&key) {
            notification::show_problem(&why);
        }
    }

    /// Registers the key again after Hyprland has reloaded its settings.
    fn watch_hyprland(self: &Rc<Self>) {
        let Some(dir) = hyprland::runtime_dir() else { return };
        let Ok(stream) = UnixStream::connect(dir.join(".socket2.sock")) else { return };
        let mut reader = BufReader::new(stream);
        let app = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let next = gio::spawn_blocking(move || {
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|length| length > 0) {
                        if line.starts_with("configreloaded>>") {
                            return Some(reader);
                        }
                        line.clear();
                    }
                    None
                });
                let Ok(Some(again)) = next.await else { return };
                reader = again;
                app.bind_key();
            }
        });
    }

    /// Handles commands from the client.
    fn listen(self: &Rc<Self>, listener: UnixListener) {
        let app = self.clone();
        glib_unix::unix_fd_add_local(listener.as_raw_fd(), glib::IOCondition::IN, move |_, _| {
            while let Ok((stream, _)) = listener.accept() {
                let mut command = String::new();
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let _ = stream.take(64).read_to_string(&mut command);
                match command.trim() {
                    "toggle" => app.toggle(),
                    "quit" => app.main_loop.quit(),
                    _ => {}
                }
            }
            ControlFlow::Continue
        });
    }

    /// Logs how long ago the key was pressed. Enabled with the `SNOOP_TRACE` environment variable.
    fn trace(&self, what: &str, asked: i64) {
        if self.is_tracing {
            eprintln!("{what} after {:.1} ms", (glib::monotonic_time() - asked) as f64 / 1000.0);
        }
    }

    fn trace_frames(self: &Rc<Self>, window: &gtk4::Window, asked: i64) {
        let Some(clock) = window.frame_clock() else { return };
        let count = Cell::new(0);
        let handler = Rc::new(Cell::new(None));
        let own_handler = handler.clone();
        let app = self.clone();
        handler.set(Some(clock.connect_after_paint(move |clock| {
            count.set(count.get() + 1);
            app.trace(&format!("frame {} painted", count.get()), asked);
            if count.get() == 60
                && let Some(handler) = own_handler.take()
            {
                clock.disconnect(handler);
            }
        })));
    }
}
