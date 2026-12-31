//! Viewport-adaptive popover placement geometry and unit tests (`#35`).

use gpui_kit::*;

pub(in crate::ui) enum OverlayPlacement
{
    PopoverUp
    {
        anchor: String,
        width: f32,
        estimated_height: f32,
    },
    PopoverDown
    {
        anchor: String,
        width: f32,
        estimated_height: f32,
    },
    /// Anchored beside a trigger (`⋯`, file tree, etc.); auto-flips horizontally & vertically inside the window (`#35`).
    PopoverContext
    {
        anchor: String,
        width: f32,
        estimated_height: f32,
    },
    CenteredModal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PopoverGeometry
{
    pub left: f32,
    pub pos_y: f32,
    pub use_bottom: bool,
    pub max_height: f32,
}

pub(super) fn compute_popover_geometry(placement: &OverlayPlacement, anchor_bounds: Option<Bounds<Pixels>>, win_w: f32, win_h: f32) -> PopoverGeometry
{
    const MARGIN: f32 = 12.0;
    const MIN_HEIGHT: f32 = 120.0;
    let avail_total = (win_h - MARGIN * 2.0).max(MIN_HEIGHT);

    match placement {
        OverlayPlacement::PopoverUp { width, estimated_height, .. } => {
            let eff_w = width.min((win_w - MARGIN * 2.0).max(160.0));
            let est_h = estimated_height.clamp(80.0, avail_total);
            match anchor_bounds {
                Some(b) => {
                    let ax = f32::from(b.origin.x);
                    let ay = f32::from(b.origin.y);
                    let ah = f32::from(b.size.height);
                    let left = ax.clamp(MARGIN, (win_w - eff_w - MARGIN).max(MARGIN));
                    let gap = 8.0;
                    let space_above = (ay - gap - MARGIN).max(0.0);
                    let space_below = (win_h - (ay + ah + gap) - MARGIN).max(0.0);
                    if space_above >= est_h || space_above >= space_below {
                        let bot = (win_h - ay + gap).clamp(MARGIN, (win_h - MIN_HEIGHT - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: bot,
                            use_bottom: true,
                            max_height: (win_h - bot - MARGIN).max(MIN_HEIGHT),
                        }
                    } else {
                        let top = (ay + ah + gap).clamp(MARGIN, (win_h - MIN_HEIGHT - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: top,
                            use_bottom: false,
                            max_height: (win_h - top - MARGIN).max(MIN_HEIGHT),
                        }
                    }
                }
                None => PopoverGeometry {
                    left: ((win_w - eff_w) * 0.5).max(MARGIN),
                    pos_y: 112.0_f32.min((win_h - MIN_HEIGHT - MARGIN).max(MARGIN)),
                    use_bottom: true,
                    max_height: (win_h - 112.0 - MARGIN).max(MIN_HEIGHT),
                },
            }
        }
        OverlayPlacement::PopoverDown { width, estimated_height, .. } => {
            let eff_w = width.min((win_w - MARGIN * 2.0).max(160.0));
            let est_h = estimated_height.clamp(80.0, avail_total);
            match anchor_bounds {
                Some(b) => {
                    let ax = f32::from(b.origin.x);
                    let ay = f32::from(b.origin.y);
                    let ah = f32::from(b.size.height);
                    let left = ax.clamp(MARGIN, (win_w - eff_w - MARGIN).max(MARGIN));
                    let gap = 6.0;
                    let space_below = (win_h - (ay + ah + gap) - MARGIN).max(0.0);
                    let space_above = (ay - gap - MARGIN).max(0.0);
                    if space_below >= est_h || space_below >= space_above {
                        let top = (ay + ah + gap).clamp(MARGIN, (win_h - MIN_HEIGHT - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: top,
                            use_bottom: false,
                            max_height: (win_h - top - MARGIN).max(MIN_HEIGHT),
                        }
                    } else {
                        let bot = (win_h - ay + gap).clamp(MARGIN, (win_h - MIN_HEIGHT - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: bot,
                            use_bottom: true,
                            max_height: (win_h - bot - MARGIN).max(MIN_HEIGHT),
                        }
                    }
                }
                None => PopoverGeometry {
                    left: 260.0_f32.min((win_w - eff_w - MARGIN).max(MARGIN)),
                    pos_y: 56.0,
                    use_bottom: false,
                    max_height: (win_h - 56.0 - MARGIN).max(MIN_HEIGHT),
                },
            }
        }
        OverlayPlacement::PopoverContext { width, estimated_height, .. } => {
            let eff_w = width.min((win_w - MARGIN * 2.0).max(160.0));
            let est_h = estimated_height.clamp(80.0, avail_total);
            match anchor_bounds {
                Some(b) => {
                    let ax = f32::from(b.origin.x);
                    let ay = f32::from(b.origin.y);
                    let aw = f32::from(b.size.width);
                    let ah = f32::from(b.size.height);
                    let right_x = ax + aw + 6.0;
                    let left = if right_x + eff_w + MARGIN <= win_w {
                        right_x
                    } else if ax - eff_w - 6.0 >= MARGIN {
                        ax - eff_w - 6.0
                    } else {
                        (win_w - eff_w - MARGIN).max(MARGIN)
                    };
                    let space_below = (win_h - ay - MARGIN).max(0.0);
                    let space_above = (ay + ah - MARGIN).max(0.0);
                    if space_below >= est_h {
                        let top = ay.clamp(MARGIN, (win_h - est_h - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: top,
                            use_bottom: false,
                            max_height: (win_h - top - MARGIN).max(MIN_HEIGHT),
                        }
                    } else if space_above >= est_h {
                        let bot = (win_h - (ay + ah)).clamp(MARGIN, (win_h - est_h - MARGIN).max(MARGIN));
                        PopoverGeometry {
                            left,
                            pos_y: bot,
                            use_bottom: true,
                            max_height: (win_h - bot - MARGIN).max(MIN_HEIGHT),
                        }
                    } else {
                        // Tall menu near middle/bottom: pin cleanly to bottom margin and scroll inside full viewport height.
                        PopoverGeometry {
                            left,
                            pos_y: MARGIN,
                            use_bottom: true,
                            max_height: avail_total,
                        }
                    }
                }
                None => PopoverGeometry {
                    left: 268.0_f32.min((win_w - eff_w - MARGIN).max(MARGIN)),
                    pos_y: 96.0,
                    use_bottom: false,
                    max_height: (win_h - 96.0 - MARGIN).max(MIN_HEIGHT),
                },
            }
        }
        OverlayPlacement::CenteredModal => PopoverGeometry {
            left: MARGIN,
            pos_y: MARGIN,
            use_bottom: false,
            max_height: avail_total,
        },
    }
}

#[cfg(test)]
mod tests
{
    use gpui_kit::{point, px, size, Bounds};

    use super::{compute_popover_geometry, OverlayPlacement};

    #[test]
    fn popover_geometry_flips_and_clamps_within_viewport_bounds()
    {
        let near_bottom = Bounds::new(point(px(230.), px(720.)), size(px(24.), px(24.)));
        let ctx_bottom = compute_popover_geometry(
            &OverlayPlacement::PopoverContext {
                anchor: "thr".into(),
                width: 248.,
                estimated_height: 440.,
            },
            Some(near_bottom),
            1280.,
            800.,
        );
        assert!(ctx_bottom.use_bottom);
        assert!(ctx_bottom.pos_y >= 12.0);
        assert!(ctx_bottom.pos_y + ctx_bottom.max_height <= 800.0);

        let mid_short = Bounds::new(point(px(230.), px(300.)), size(px(24.), px(24.)));
        let ctx_tall = compute_popover_geometry(
            &OverlayPlacement::PopoverContext {
                anchor: "thr".into(),
                width: 248.,
                estimated_height: 520.,
            },
            Some(mid_short),
            1000.,
            600.,
        );
        assert!(ctx_tall.use_bottom);
        assert_eq!(ctx_tall.pos_y, 12.0);
        assert_eq!(ctx_tall.max_height, 576.0);

        let dd_bottom = Bounds::new(point(px(800.), px(690.)), size(px(180.), px(32.)));
        let flipped_up = compute_popover_geometry(
            &OverlayPlacement::PopoverDown {
                anchor: "dd".into(),
                width: 236.,
                estimated_height: 300.,
            },
            Some(dd_bottom),
            1280.,
            800.,
        );
        assert!(flipped_up.use_bottom);
        assert!(flipped_up.max_height <= 800.0 - flipped_up.pos_y);

        let up_top = Bounds::new(point(px(400.), px(60.)), size(px(120.), px(28.)));
        let flipped_down = compute_popover_geometry(
            &OverlayPlacement::PopoverUp {
                anchor: "up".into(),
                width: 240.,
                estimated_height: 320.,
            },
            Some(up_top),
            1280.,
            800.,
        );
        assert!(!flipped_down.use_bottom);
    }
}
