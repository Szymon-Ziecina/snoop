//! Points and rectangles, in logical coordinates and in pixels.

/// Absorbs floating-point noise at exact pixel borders.
const TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A rectangle in the pixels of a captured frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    /// The rectangle between two opposite corners, given in any order.
    pub fn from_corners(a: Point, b: Point) -> Self {
        Self::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, point: Point) -> bool {
        (self.x..=self.right()).contains(&point.x) && (self.y..=self.bottom()).contains(&point.y)
    }

    /// The part of this rectangle inside `bounds`, or `None` if they don't overlap.
    pub fn intersection(&self, bounds: &Rect) -> Option<Self> {
        let (x, y) = (self.x.max(bounds.x), self.y.max(bounds.y));
        let (right, bottom) = (self.right().min(bounds.right()), self.bottom().min(bounds.bottom()));
        (right > x && bottom > y).then(|| Self::new(x, y, right - x, bottom - y))
    }

    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..*self }
    }

    /// Moves the edges inwards to whole pixels, so that lines along them are sharp. `scale` is pixels per logical unit.
    pub fn snapped(&self, scale: f64) -> Self {
        let first = |start: f64| (start * scale - TOLERANCE).ceil() / scale;
        let last = |end: f64| (end * scale + TOLERANCE).floor() / scale;
        let (x, y) = (first(self.x), first(self.y));
        Self::new(x, y, (last(self.right()) - x).max(0.0), (last(self.bottom()) - y).max(0.0))
    }

    /// Converts to pixels of an image that covers `screen` (which starts at 0, 0).
    ///
    /// Rounds inwards, so that nothing outside the selection is included, but never below one pixel.
    pub fn to_pixels(self, screen: &Rect, width: usize, height: usize) -> PixelRect {
        let (x, width) = Self::axis_to_pixels(self.x, self.right(), width as f64 / screen.width, width);
        let (y, height) = Self::axis_to_pixels(self.y, self.bottom(), height as f64 / screen.height, height);
        PixelRect { x, y, width, height }
    }

    fn axis_to_pixels(start: f64, end: f64, scale: f64, length: usize) -> (usize, usize) {
        let first = ((start * scale - TOLERANCE).ceil().max(0.0) as usize).min(length.saturating_sub(1));
        let last = ((end * scale + TOLERANCE).floor().max(0.0) as usize).min(length);
        (first, last.saturating_sub(first).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, width: 1950.0, height: 1300.0 };

    #[test]
    fn corners_can_be_given_in_any_order() {
        let expected = Rect::new(10.0, 20.0, 30.0, 40.0);
        for (a, b) in [
            ((10.0, 20.0), (40.0, 60.0)),
            ((40.0, 60.0), (10.0, 20.0)),
            ((40.0, 20.0), (10.0, 60.0)),
            ((10.0, 60.0), (40.0, 20.0)),
        ] {
            assert_eq!(Rect::from_corners(Point::new(a.0, a.1), Point::new(b.0, b.1)), expected);
        }
    }

    #[test]
    fn intersection_cuts_at_the_bounds() {
        let window = Rect::new(-50.0, 1200.0, 100.0, 300.0);
        assert_eq!(window.intersection(&SCREEN), Some(Rect::new(0.0, 1200.0, 50.0, 100.0)));
        assert_eq!(Rect::new(1950.0, 0.0, 10.0, 10.0).intersection(&SCREEN), None);
    }

    #[test]
    fn pixels_follow_the_scale() {
        let pixels = |rect: Rect| rect.to_pixels(&SCREEN, 3120, 2080);
        assert_eq!(pixels(SCREEN), PixelRect { x: 0, y: 0, width: 3120, height: 2080 });
        assert_eq!(pixels(Rect::new(10.0, 20.0, 100.0, 50.0)), PixelRect { x: 16, y: 32, width: 160, height: 80 });
        // 1.6 to 6.4 contains the whole pixels 2 to 5.
        assert_eq!(pixels(Rect::new(1.0, 1.0, 3.0, 3.0)), PixelRect { x: 2, y: 2, width: 4, height: 4 });
    }

    #[test]
    fn snapped_edges_match_the_cut_out() {
        let window = Rect::new(72.0, 22.0, 921.0, 1256.0);
        let (snapped, pixels) = (window.snapped(1.6), window.to_pixels(&SCREEN, 3120, 2080));
        assert_eq!(pixels, PixelRect { x: 116, y: 36, width: 1472, height: 2008 });
        for (edge, pixel) in
            [(snapped.x, 116.0), (snapped.y, 36.0), (snapped.right(), 1588.0), (snapped.bottom(), 2044.0)]
        {
            assert!((edge * 1.6 - pixel).abs() < 1e-6);
        }
        assert_eq!(SCREEN.snapped(1.6), SCREEN);
    }

    #[test]
    fn pixels_stay_inside_the_image() {
        let pixels = |rect: Rect| rect.to_pixels(&SCREEN, 3120, 2080);
        assert_eq!(pixels(Rect::new(1950.0, 1300.0, 0.0, 0.0)), PixelRect { x: 3119, y: 2079, width: 1, height: 1 });
        assert_eq!(pixels(Rect::new(1900.0, -10.0, 100.0, 20.0)), PixelRect { x: 3040, y: 0, width: 80, height: 16 });
        assert_eq!(pixels(Rect::new(5.0, 5.0, 100.0, 0.0)).height, 1);
    }
}
