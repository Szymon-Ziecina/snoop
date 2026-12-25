//! The full-screen widget on each monitor: the frozen picture, the tint and the selection box.
use crate::animation::{AnimatedValue, FADE, QUICK_FADE, SPATIAL};
use crate::geometry::{Point, Rect};
use crate::selection::{Selection, Selector, Shape};
use crate::theme::Theme;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Border width of a freely drawn box and of the whole screen.
const PLAIN_BORDER: f64 = 2.0;
/// How long the pointer must be outside of all windows until the whole screen is selected. Prevents the box from
/// jumping while the pointer crosses the gap between two windows.
const GAP_DELAY: Duration = Duration::from_millis(120);

/// How the desktop draws its windows on this monitor.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowStyle {
    pub border_width: f64,
    pub rounding: f64,
    /// Pixels per logical unit.
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AnimatedBox {
    x: AnimatedValue,
    y: AnimatedValue,
    width: AnimatedValue,
    height: AnimatedValue,
}

impl AnimatedBox {
    fn set(&mut self, rect: Rect) {
        self.x.set(rect.x);
        self.y.set(rect.y);
        self.width.set(rect.width);
        self.height.set(rect.height);
    }

    fn animate_to(&mut self, rect: Rect, now: i64) {
        self.x.animate_to(rect.x, SPATIAL, now);
        self.y.animate_to(rect.y, SPATIAL, now);
        self.width.animate_to(rect.width, SPATIAL, now);
        self.height.animate_to(rect.height, SPATIAL, now);
    }

    fn value_at(&self, now: i64) -> Rect {
        let at = |value: &AnimatedValue| value.value_at(now);
        Rect::new(at(&self.x), at(&self.y), at(&self.width).max(0.0), at(&self.height).max(0.0))
    }

    fn is_animating(&self, now: i64) -> bool {
        [self.x, self.y, self.width, self.height].iter().any(|value| value.is_animating(now))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Hidden,
    /// Shown, but not drawn yet. The animations start with the first frame.
    Opening,
    Selecting,
    Closing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Selected,
    Cancelled,
}

type Callback<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Overlay {
        pub theme: Cell<Theme>,
        pub style: Cell<WindowStyle>,
        pub phase: Cell<Phase>,
        pub texture: RefCell<Option<gdk::Texture>>,
        pub selector: RefCell<Option<Selector>>,
        pub area: RefCell<AnimatedBox>,
        /// Opacity of the tint and the border.
        pub decoration: Cell<AnimatedValue>,
        /// Opacity of everything, including the frozen picture.
        pub opacity: Cell<AnimatedValue>,
        pub is_ticking: Cell<bool>,
        pub gap_timer: RefCell<Option<glib::SourceId>>,
        pub on_selected: Callback<Selection>,
        pub on_cancelled: Callback<()>,
        pub on_closed: Callback<()>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Overlay {
        const NAME: &'static str = "SnoopOverlay";
        type Type = super::Overlay;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for Overlay {
        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_cursor_from_name(Some("crosshair"));
            widget.connect_pointer();
        }
    }

    impl WidgetImpl for Overlay {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct Overlay(ObjectSubclass<imp::Overlay>) @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

fn call<T>(callback: &Callback<T>, value: T) {
    let callback = callback.borrow().clone();
    if let Some(callback) = callback {
        callback(value);
    }
}

fn to_graphene(rect: Rect) -> graphene::Rect {
    graphene::Rect::new(rect.x as f32, rect.y as f32, rect.width as f32, rect.height as f32)
}

impl Overlay {
    pub fn new(theme: Theme) -> Self {
        let overlay: Self = glib::Object::new();
        overlay.imp().theme.set(theme);
        overlay
    }

    pub fn connect_selected(&self, callback: impl Fn(Selection) + 'static) {
        self.imp().on_selected.replace(Some(Rc::new(callback)));
    }

    pub fn connect_cancelled(&self, callback: impl Fn(()) + 'static) {
        self.imp().on_cancelled.replace(Some(Rc::new(callback)));
    }

    /// Called when the closing animation has finished.
    pub fn connect_closed(&self, callback: impl Fn(()) + 'static) {
        self.imp().on_closed.replace(Some(Rc::new(callback)));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.imp().theme.set(theme);
        self.queue_draw();
    }

    /// Prepares for a new selection. The animations start when the first frame is drawn.
    pub fn open(&self, picture: gdk::Texture, selector: Selector, style: WindowStyle) {
        let imp = self.imp();
        imp.texture.replace(Some(picture));
        imp.style.set(style);
        imp.area.borrow_mut().set(selector.screen());
        imp.selector.replace(Some(selector));
        let mut value = AnimatedValue::default();
        imp.decoration.set(value);
        value.set(1.0);
        imp.opacity.set(value);
        imp.phase.set(Phase::Opening);
        self.start_ticking();
    }

    /// Fades out. After cancelling, the box grows to the full screen meanwhile.
    pub fn close(&self, reason: CloseReason) {
        let imp = self.imp();
        if !matches!(imp.phase.get(), Phase::Opening | Phase::Selecting) {
            return;
        }
        self.stop_gap_timer();
        imp.phase.set(Phase::Closing);
        let now = glib::monotonic_time();
        let curve = match reason {
            CloseReason::Selected => QUICK_FADE,
            CloseReason::Cancelled => {
                if let Some(selector) = imp.selector.borrow().as_ref() {
                    imp.area.borrow_mut().animate_to(selector.screen(), now);
                }
                FADE
            }
        };
        let mut opacity = imp.opacity.get();
        opacity.animate_to(0.0, curve, now);
        imp.opacity.set(opacity);
        self.start_ticking();
    }

    /// Releases the picture without animating.
    pub fn reset(&self) {
        let imp = self.imp();
        self.stop_gap_timer();
        imp.phase.set(Phase::Hidden);
        imp.texture.take();
        imp.selector.take();
    }

    fn animations_enabled(&self) -> bool {
        self.settings().is_gtk_enable_animations()
    }

    fn start_ticking(&self) {
        self.queue_draw();
        if self.imp().is_ticking.replace(true) {
            return;
        }
        self.add_tick_callback(|overlay, clock| {
            let now = clock.frame_time();
            let is_running = overlay.tick(now);
            overlay.queue_draw();
            overlay.imp().is_ticking.set(is_running);
            if is_running { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }

    /// Advances the state to the current frame. Returns `false` when nothing moves any more.
    fn tick(&self, now: i64) -> bool {
        let imp = self.imp();
        match imp.phase.get() {
            Phase::Hidden => false,
            Phase::Opening => {
                imp.phase.set(Phase::Selecting);
                let mut decoration = imp.decoration.get();
                decoration.animate_to(1.0, FADE, now);
                imp.decoration.set(decoration);
                self.move_box(now);
                true
            }
            Phase::Selecting => imp.decoration.get().is_animating(now) || imp.area.borrow().is_animating(now),
            Phase::Closing => {
                let is_running = imp.opacity.get().is_animating(now) && self.animations_enabled();
                if !is_running {
                    self.reset();
                    // The window can't be hidden from within its own frame.
                    let overlay = self.clone();
                    glib::idle_add_local_once(move || call(&overlay.imp().on_closed, ()));
                }
                is_running
            }
        }
    }

    /// Brings the box to the current selection: gliding to a window, directly while dragging.
    fn move_box(&self, now: i64) {
        let imp = self.imp();
        let Some(selection) = imp.selector.borrow().as_ref().map(Selector::current) else { return };
        let rect = selection.rect.snapped(imp.style.get().scale);
        if selection.shape == Shape::Free || !self.animations_enabled() {
            imp.area.borrow_mut().set(rect);
        } else {
            imp.area.borrow_mut().animate_to(rect, now);
        }
        self.start_ticking();
    }

    fn connect_pointer(&self) {
        let motion = gtk4::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_, x, y| overlay.on_motion(Point::new(x, y))
        ));
        self.add_controller(motion);

        let drag = gtk4::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_, x, y| overlay.on_press(Point::new(x, y))
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |gesture, dx, dy| {
                if let Some((x, y)) = gesture.start_point() {
                    overlay.on_drag(Point::new(x + dx, y + dy));
                }
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_, _, _| overlay.on_release()
        ));
        self.add_controller(drag);

        let right_click = gtk4::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        right_click.connect_pressed(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_, _, _, _| call(&overlay.imp().on_cancelled, ())
        ));
        self.add_controller(right_click);
    }

    fn is_open(&self) -> bool {
        matches!(self.imp().phase.get(), Phase::Opening | Phase::Selecting)
    }

    /// Changes the selection and moves the box to it.
    fn update_selection(&self, change: impl FnOnce(&mut Selector)) {
        let imp = self.imp();
        if let Some(selector) = imp.selector.borrow_mut().as_mut() {
            change(selector);
        }
        // The box starts moving with the first frame.
        if imp.phase.get() == Phase::Selecting {
            self.move_box(glib::monotonic_time());
        }
    }

    fn on_motion(&self, point: Point) {
        if !self.is_open() || self.imp().selector.borrow().as_ref().is_none_or(Selector::is_pressed) {
            return;
        }
        let mut is_on_window = false;
        self.update_selection(|selector| is_on_window = selector.hover(point));
        if is_on_window {
            self.stop_gap_timer();
        } else if self.imp().gap_timer.borrow().is_none() {
            let select_screen = glib::clone!(
                #[weak(rename_to = overlay)]
                self,
                move || {
                    overlay.imp().gap_timer.take();
                    overlay.update_selection(Selector::snap_to_screen);
                }
            );
            self.imp().gap_timer.replace(Some(glib::timeout_add_local_once(GAP_DELAY, select_screen)));
        }
    }

    fn stop_gap_timer(&self) {
        if let Some(timer) = self.imp().gap_timer.take() {
            timer.remove();
        }
    }

    fn on_press(&self, point: Point) {
        if self.is_open() {
            self.stop_gap_timer();
            self.update_selection(|selector| {
                // A touch arrives without any motion before it.
                if !selector.hover(point) {
                    selector.snap_to_screen();
                }
                selector.press(point);
            });
        }
    }

    fn on_drag(&self, point: Point) {
        if self.is_open() {
            self.update_selection(|selector| selector.drag(point));
        }
    }

    fn on_release(&self) {
        if !self.is_open() {
            return;
        }
        let selection = self.imp().selector.borrow_mut().as_mut().filter(|s| s.is_pressed()).map(Selector::release);
        if let Some(selection) = selection {
            call(&self.imp().on_selected, selection);
        }
    }

    fn draw(&self, snapshot: &gtk4::Snapshot) {
        let imp = self.imp();
        let texture = imp.texture.borrow();
        let selector = imp.selector.borrow();
        let (Some(texture), Some(selector)) = (texture.as_ref(), selector.as_ref()) else { return };
        let now = self.frame_clock().map_or_else(glib::monotonic_time, |clock| clock.frame_time());
        let screen = selector.screen();
        let bounds = to_graphene(screen);

        snapshot.push_clip(&bounds);
        snapshot.push_opacity(imp.opacity.get().value_at(now));
        snapshot.append_texture(texture, &bounds);

        // Fading the colours instead of the drawing saves an intermediate picture of the whole screen.
        let decoration = imp.decoration.get().value_at(now) as f32;
        let faded = |colour: gdk::RGBA| colour.with_alpha(colour.alpha() * decoration);
        let WindowStyle { border_width, rounding, scale } = imp.style.get();
        let shape = selector.current().shape;
        let (border_width, rounding) =
            if shape == Shape::Window { (border_width, rounding) } else { (PLAIN_BORDER, 0.0) };
        let border_width = (border_width * scale).round() / scale;
        let mut area = imp.area.borrow().value_at(now);
        let theme = imp.theme.get();
        let hole = gsk::RoundedRect::from_rect(to_graphene(area), rounding as f32);
        // A shadow without blur that is wider than the screen fills everything around the box.
        let spread = (screen.width + screen.height) * 2.0;
        snapshot.append_outset_shadow(&hole, &faded(theme.tint), 0.0, 0.0, spread as f32, 0.0);
        if border_width > 0.0 {
            if shape == Shape::Screen {
                // Around the whole screen the border would be out of sight, so it is drawn inside.
                let inner = Rect::new(
                    border_width,
                    border_width,
                    screen.width - 2.0 * border_width,
                    screen.height - 2.0 * border_width,
                );
                area = area.intersection(&inner).unwrap_or(area);
            }
            let outer = area.translated(-border_width, -border_width);
            let outer = Rect::new(outer.x, outer.y, area.width + 2.0 * border_width, area.height + 2.0 * border_width);
            let radius = if rounding > 0.0 { rounding + border_width } else { 0.0 };
            let outline = gsk::RoundedRect::from_rect(to_graphene(outer), radius as f32);
            snapshot.append_border(&outline, &[border_width as f32; 4], &[faded(theme.border); 4]);
        }
        snapshot.pop();
        snapshot.pop();
    }
}
