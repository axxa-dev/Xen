//! Putting one rectangle to a side of another: where a window stands that is attached to one, a panel, a label.
use crate::Rect;

/// A side of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// Where it begins horizontally.
    Left,
    /// Where it begins vertically.
    Top,
    /// Where it ends horizontally.
    Right,
    /// Where it ends vertically.
    Bottom,
}

/// Where a rectangle stands along the side of another it is put to. The two need not be of one length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Along {
    /// Where it is, as long as the two sides have so much in common: all of the shorter one at most.
    Free(f32),
    /// In order: the shorter of the two sides lies within the longer, and two ends that are nearer than this meet.
    Snapped(f32),
}

impl Along {
    /// Where a length that begins at `from` begins next to one from `other` that is `most` long.
    fn place(self, from: f32, long: f32, other: f32, most: f32) -> f32 {
        // The first place and the last, whichever of the two is longer.
        let last = other + most - long;
        let between = |a: f32, b: f32| from.max(a.min(b)).min(a.max(b));
        match self {
            Self::Free(least) => {
                let least = least.min(long).min(most).max(0.);
                between(other + least - long, other + most - least)
            }
            Self::Snapped(near) => {
                let within = between(other, last);
                let (first, end) = ((within - other).abs(), (within - last).abs());
                match (first < near, end < near) {
                    (true, true) if end < first => last,
                    (true, _) => other,
                    (false, true) => last,
                    (false, false) => within,
                }
            }
        }
    }
}

impl Rect {
    /// This rectangle, moved until it stands against that side of `other` from outside.
    pub fn beside(self, other: Self, side: Side, along: Along) -> Self {
        let across = || along.place(self.x, self.w, other.x, other.w);
        let down = || along.place(self.y, self.h, other.y, other.h);
        let (x, y) = match side {
            Side::Left => (other.x - self.w, down()),
            Side::Right => (other.x + other.w, down()),
            Side::Top => (across(), other.y - self.h),
            Side::Bottom => (across(), other.y + other.h),
        };
        Self::new(x, y, self.w, self.h)
    }

    /// This rectangle against the side of `other` that it is nearest to, and which side that is.
    ///
    /// ```
    /// use xen_scene::{Along, Rect, Side};
    /// let window = Rect::new(0., 0., 400., 100.);
    /// // Let go near the right side, half of it below the end.
    /// let held = Rect::new(412., 75., 80., 50.);
    /// let loose = Rect::new(400., 75., 80., 50.);
    /// assert_eq!(held.against(window, Along::Free(1.)), (Side::Right, loose));
    /// let tidy = Rect::new(400., 50., 80., 50.);
    /// assert_eq!(held.against(window, Along::Snapped(12.)), (Side::Right, tidy));
    /// ```
    pub fn against(self, other: Self, along: Along) -> (Side, Self) {
        let far = |to: Self| (to.x - self.x).hypot(to.y - self.y);
        let mut nearest = (Side::Left, self.beside(other, Side::Left, along));
        for side in [Side::Top, Side::Right, Side::Bottom] {
            let to = self.beside(other, side, along);
            if far(to) < far(nearest.1) {
                nearest = (side, to);
            }
        }
        nearest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::new(100., 100., 200., 100.);

    #[test]
    fn it_goes_to_the_side_it_is_nearest_to() {
        let near = |x, y| Rect::new(x, y, 40., 50.).against(WINDOW, Along::Free(1.));
        assert_eq!(
            near(50., 120.),
            (Side::Left, Rect::new(60., 120., 40., 50.))
        );
        assert_eq!(
            near(310., 90.),
            (Side::Right, Rect::new(300., 90., 40., 50.))
        );
        assert_eq!(near(150., 55.), (Side::Top, Rect::new(150., 50., 40., 50.)));
        assert_eq!(
            near(150., 195.),
            (Side::Bottom, Rect::new(150., 200., 40., 50.))
        );
    }

    #[test]
    fn a_part_of_a_side_is_enough_and_no_less_than_was_asked_for() {
        let at = |y, least| {
            let window = Rect::new(0., y, 40., 50.);
            window.beside(WINDOW, Side::Right, Along::Free(least)).y
        };
        for (y, kept) in [
            (130., 130.),
            (51., 51.),
            (0., 51.),
            (199., 199.),
            (500., 199.),
        ] {
            assert_eq!(at(y, 1.), kept);
        }
        // At most all of the shorter one.
        assert_eq!(
            (at(0., 20.), at(0., 500.), at(500., 500.)),
            (70., 100., 150.)
        );
    }

    #[test]
    fn in_order_the_shorter_lies_within_the_longer_and_near_ends_meet() {
        let at = |y, h| {
            let window = Rect::new(0., y, 40., h);
            window.beside(WINDOW, Side::Left, Along::Snapped(8.)).y
        };
        // Fifty units against a hundred.
        for (y, tidy) in [
            (0., 100.),
            (107., 100.),
            (108., 108.),
            (143., 150.),
            (400., 150.),
        ] {
            assert_eq!(at(y, 50.), tidy);
        }
        // A longer one holds the side of the other within its own.
        for (y, tidy) in [(0., 0.), (-60., 0.), (30., 30.), (95., 100.), (170., 100.)] {
            assert_eq!(at(y, 200.), tidy);
        }
        // As long as the side, it has one place.
        assert_eq!((at(10., 100.), at(700., 100.)), (100., 100.));
        // Above or below, the same goes for the other direction.
        let above = Rect::new(90., 0., 50., 20.).beside(WINDOW, Side::Top, Along::Snapped(8.));
        assert_eq!(above, Rect::new(100., 80., 50., 20.));
    }
}
