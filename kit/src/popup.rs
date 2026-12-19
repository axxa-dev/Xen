use xen::{Align, Rect};

/// The side of an anchor preferred by a popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupSide {
    /// Above the top edge of the anchor.
    Above,
    /// Below its bottom edge.
    Below,
}

/// Positioning for a measured panel. This does not paint or register any input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupPlacement {
    /// Keep this side if the panel fits or the available heights tie.
    pub side: PopupSide,
    /// Horizontal alignment relative to the anchor.
    pub align: Align,
    /// Clearance between the panel and anchor, in scene units.
    pub gap: f32,
}

impl PopupPlacement {
    /// Place a panel in the supplied, already inset viewport. Flip to the side
    /// with more space if needed, then reduce the height and shift horizontally.
    /// Returns empty bounds when no panel can fit.
    pub fn place(self, anchor: Rect, size: (f32, f32), usable: Rect) -> Rect {
        let (width, height) = size;
        let right = usable.x + usable.w;
        let bottom = usable.y + usable.h;
        let end = anchor.x + anchor.w;
        let foot = anchor.y + anchor.h;
        if ![width, height, usable.w, usable.h]
            .into_iter()
            .all(|v| v.is_finite() && v > 0.)
            || ![anchor.x, anchor.y, end, foot, right, bottom, self.gap]
                .into_iter()
                .all(f32::is_finite)
            || anchor.w < 0.
            || anchor.h < 0.
        {
            return Rect::default();
        }
        let gap = self.gap.max(0.);
        let top = anchor.y.clamp(usable.y, bottom) - gap;
        let base = foot.clamp(usable.y, bottom) + gap;
        let above = (top - usable.y).max(0.);
        let below = (bottom - base).max(0.);
        let up = match self.side {
            PopupSide::Above => above >= height || above >= below,
            PopupSide::Below => below < height && above > below,
        };
        let h = height.min(if up { above } else { below });
        if h <= 0. {
            return Rect::default();
        }
        let w = width.min(usable.w);
        let max_x = (right - w).max(usable.x);
        let first = anchor.x;
        let last = end - w;
        let fits = |x| (usable.x..=max_x).contains(&x);
        let x = match self.align {
            Align::Center => anchor.x + (anchor.w - w) * 0.5,
            Align::Start if !fits(first) && fits(last) => last,
            Align::End if !fits(last) && fits(first) => first,
            Align::Start => first,
            Align::End => last,
        };
        Rect::new(
            x.clamp(usable.x, max_x),
            if up { top - h } else { base },
            w,
            h,
        )
    }
}
