//! Viewport-aware Focus Flight overlay placement in logical points.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    #[inline]
    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    #[inline]
    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }
}

pub fn place(
    work: Rect,
    anchor: Option<Rect>,
    preferred_width: f32,
    preferred_height: f32,
) -> Rect {
    let safety = 12.0_f32
        .min((work.right - work.left) * 0.25)
        .min((work.bottom - work.top) * 0.25);
    let left = work.left + safety;
    let top = work.top + safety;
    let right = work.right - safety;
    let bottom = work.bottom - safety;
    let width = preferred_width.min((right - left).max(0.0));
    let height = preferred_height.min((bottom - top).max(0.0));
    let (x, y) = if let Some(anchor) = anchor {
        let x = (anchor.right - width).clamp(left, (right - width).max(left));
        let below = (anchor.bottom + 8.0).clamp(top, bottom);
        let above = (anchor.top - 8.0).clamp(top, bottom);
        let y = if below + height <= bottom {
            below
        } else if above - height >= top {
            above - height
        } else {
            let centered = (top + bottom - height) * 0.5;
            centered.clamp(top, (bottom - height).max(top))
        };
        (x, y)
    } else {
        (
            (left + right - width) * 0.5,
            (top + bottom - height) * 0.5,
        )
    };
    Rect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_flips_above_a_bottom_anchor_and_fits_short_viewports() {
        let screen = Rect { left: 0.0, top: 0.0, right: 384.0, bottom: 320.0 };
        let anchor = Rect { left: 295.0, top: 220.0, right: 379.0, bottom: 260.0 };
        let above = place(screen, Some(anchor), 300.0, 160.0);
        assert_eq!(above.bottom, anchor.top - 8.0);
        let short = place(screen, Some(anchor), 448.0, 560.0);
        assert!(short.left >= screen.left && short.top >= screen.top);
        assert!(short.right <= screen.right && short.bottom <= screen.bottom);
    }
}
