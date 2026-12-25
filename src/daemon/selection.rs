//! What is selected on one monitor, and how the pointer changes it. Coordinates are relative to the monitor.
use crate::geometry::{Point, Rect};

/// Shorter movements between pressing and releasing count as a click.
const DRAG_THRESHOLD: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowArea {
    pub rect: Rect,
    pub fullscreen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Screen,
    Window,
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub rect: Rect,
    pub shape: Shape,
}

#[derive(Debug)]
pub struct Selector {
    screen: Rect,
    /// Topmost first.
    windows: Vec<WindowArea>,
    /// The window or screen that a click selects.
    snapped: Selection,
    pressed_at: Option<Point>,
    dragged: Option<Rect>,
}

impl Selector {
    /// `pointer` is `None` if the pointer is on another monitor. The topmost window is suggested there.
    pub fn new(screen: Rect, windows: Vec<WindowArea>, pointer: Option<Point>) -> Self {
        let whole = Selection { rect: screen, shape: Shape::Screen };
        let mut selector = Self { screen, windows, snapped: whole, pressed_at: None, dragged: None };
        let suggested = match pointer {
            Some(point) => selector.window_at(point),
            None => selector.windows.first().and_then(|window| selector.window_selection(window)),
        };
        selector.snapped = suggested.unwrap_or(whole);
        selector
    }

    pub fn screen(&self) -> Rect {
        self.screen
    }

    pub fn current(&self) -> Selection {
        match self.dragged {
            Some(rect) => Selection { rect, shape: Shape::Free },
            None => self.snapped,
        }
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed_at.is_some()
    }

    fn window_selection(&self, window: &WindowArea) -> Option<Selection> {
        let shape = if window.fullscreen { Shape::Screen } else { Shape::Window };
        window.rect.intersection(&self.screen).map(|rect| Selection { rect, shape })
    }

    fn window_at(&self, point: Point) -> Option<Selection> {
        let window = self.windows.iter().find(|window| window.rect.contains(point))?;
        self.window_selection(window)
    }

    /// Selects the window under the pointer. Returns `false` if there is none, which changes nothing.
    pub fn hover(&mut self, point: Point) -> bool {
        match self.window_at(point) {
            Some(selection) => {
                self.snapped = selection;
                true
            }
            None => false,
        }
    }

    pub fn snap_to_screen(&mut self) {
        self.snapped = Selection { rect: self.screen, shape: Shape::Screen };
    }

    pub fn press(&mut self, point: Point) {
        self.pressed_at = Some(point);
    }

    pub fn drag(&mut self, point: Point) {
        let Some(start) = self.pressed_at else { return };
        let clamp = |p: Point| Point::new(p.x.clamp(0.0, self.screen.width), p.y.clamp(0.0, self.screen.height));
        let moved = (point.x - start.x).abs().max((point.y - start.y).abs());
        if self.dragged.is_some() || moved >= DRAG_THRESHOLD {
            self.dragged = Some(Rect::from_corners(clamp(start), clamp(point)));
        }
    }

    /// Ends the drag and returns what was selected.
    pub fn release(&mut self) -> Selection {
        self.pressed_at = None;
        // Dragging back to the start is a click again.
        self.dragged = self.dragged.filter(|rect| rect.width.max(rect.height) >= DRAG_THRESHOLD);
        self.current()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, width: 1000.0, height: 800.0 };
    const WINDOW: Rect = Rect { x: 100.0, y: 100.0, width: 300.0, height: 200.0 };

    fn selector(pointer: Option<Point>) -> Selector {
        let window = |rect| WindowArea { rect, fullscreen: false };
        let windows = vec![window(WINDOW), window(Rect::new(50.0, 50.0, 700.0, 600.0))];
        Selector::new(SCREEN, windows, pointer)
    }

    #[test]
    fn starts_with_the_window_under_the_pointer() {
        assert_eq!(selector(Some(Point::new(200.0, 200.0))).current().rect, WINDOW);
        assert_eq!(selector(Some(Point::new(60.0, 60.0))).current().rect.width, 700.0);
        assert_eq!(
            selector(Some(Point::new(990.0, 790.0))).current(),
            Selection { rect: SCREEN, shape: Shape::Screen }
        );
        assert_eq!(selector(None).current().rect, WINDOW);
        assert_eq!(Selector::new(SCREEN, vec![], None).current().shape, Shape::Screen);
    }

    #[test]
    fn hovering_empty_space_keeps_the_window() {
        let mut s = selector(Some(Point::new(200.0, 200.0)));
        assert!(!s.hover(Point::new(990.0, 790.0)));
        assert_eq!(s.current().rect, WINDOW);
        s.snap_to_screen();
        assert_eq!(s.current().rect, SCREEN);
    }

    #[test]
    fn a_shaky_click_selects_the_window() {
        let mut s = selector(Some(Point::new(200.0, 200.0)));
        s.press(Point::new(200.0, 200.0));
        s.drag(Point::new(204.0, 197.0));
        assert_eq!(s.release(), Selection { rect: WINDOW, shape: Shape::Window });
    }

    #[test]
    fn dragging_works_in_every_direction() {
        for (dx, dy) in [(50.0, 40.0), (-50.0, 40.0), (50.0, -40.0), (-50.0, -40.0)] {
            let mut s = selector(Some(Point::new(200.0, 200.0)));
            s.press(Point::new(200.0, 200.0));
            s.drag(Point::new(200.0 + dx, 200.0 + dy));
            let expected = Rect::new(200.0 + f64::min(dx, 0.0), 200.0 + f64::min(dy, 0.0), 50.0, 40.0);
            assert_eq!(s.release(), Selection { rect: expected, shape: Shape::Free });
        }
    }

    #[test]
    fn dragging_back_to_the_start_is_a_click() {
        let mut s = selector(Some(Point::new(200.0, 200.0)));
        s.press(Point::new(200.0, 200.0));
        s.drag(Point::new(300.0, 300.0));
        s.drag(Point::new(202.0, 201.0));
        assert_eq!(s.current().shape, Shape::Free);
        assert_eq!(s.release().shape, Shape::Window);
    }

    #[test]
    fn dragging_stops_at_the_screen_edge() {
        let mut s = selector(None);
        s.press(Point::new(900.0, 700.0));
        s.drag(Point::new(1500.0, 750.0));
        assert_eq!(s.release().rect, Rect::new(900.0, 700.0, 100.0, 50.0));
    }

    #[test]
    fn windows_are_cut_at_the_screen_edge() {
        let window = WindowArea { rect: Rect::new(-100.0, 700.0, 300.0, 300.0), fullscreen: false };
        let s = Selector::new(SCREEN, vec![window], Some(Point::new(10.0, 750.0)));
        assert_eq!(s.current().rect, Rect::new(0.0, 700.0, 200.0, 100.0));
    }
}
