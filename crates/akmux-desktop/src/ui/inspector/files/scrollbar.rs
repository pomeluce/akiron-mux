//! Draggable & clickable vertical scrollbar overlay backed by GPUI `ScrollHandle` (`#11`).

use gpui_kit::*;

use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Renders an interactive vertical scrollbar along the right edge of a scrollable container
    /// tracked by `handle`. Visible whenever content overflows vertically (`max_offset().y > 1px`).
    pub(in crate::ui) fn render_vertical_scrollbar(&self, id: &'static str, handle: &ScrollHandle, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let max_y = f32::from(handle.max_offset().y);
        if max_y <= 1.0 {
            return None;
        }
        let bounds = handle.bounds();
        let track_h = f32::from(bounds.size.height).max(40.0);
        let cur_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
        let visible_ratio = (track_h / (track_h + max_y)).clamp(0.08, 1.0);
        let thumb_h = (track_h * visible_ratio).clamp(28.0, track_h);
        let travel = (track_h - thumb_h).max(1.0);
        let thumb_top = (cur_y / max_y) * travel;
        let is_dragging = self.dragging_scrollbar.is_some_and(|(active_id, _, _)| active_id == id);

        let track_bg = if p.is_dark { hsla(0., 0., 1., 0.04) } else { hsla(0., 0., 0., 0.03) };
        let thumb_bg = if is_dragging {
            Hsla::from(rgb(p.accent_bg)).opacity(0.85)
        } else if p.is_dark {
            hsla(0., 0., 0.78, 0.45)
        } else {
            hsla(0., 0., 0.28, 0.38)
        };
        let thumb_hover = if p.is_dark { hsla(0., 0., 0.88, 0.72) } else { hsla(0., 0., 0.20, 0.62) };

        let track_top_y = f32::from(bounds.origin.y);
        Some(
            div()
                .id(SharedString::from(format!("vscroll-{id}")))
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(11.))
                .px(px(2.))
                .bg(track_bg)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let click_y = f32::from(ev.position.y);
                        let local_y = (click_y - track_top_y - thumb_h * 0.5).clamp(0.0, travel);
                        let target_scroll = (local_y / travel) * max_y;
                        this.set_named_scrollbar_offset(id, target_scroll);
                        this.dragging_scrollbar = Some((id, click_y, target_scroll));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(2.))
                        .right(px(2.))
                        .top(px(thumb_top))
                        .h(px(thumb_h))
                        .rounded_full()
                        .bg(thumb_bg)
                        .hover(move |s| s.bg(thumb_hover)),
                )
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn handle_scrollbar_drag_move(&mut self, mouse_y: f32) -> bool
    {
        let Some((id, start_y, start_scroll)) = self.dragging_scrollbar else {
            return false;
        };
        let handle = match id {
            "files-preview" => &self.files_preview_scroll_handle,
            "files-tree" => &self.files_tree_scroll_handle,
            _ => return false,
        };
        let max_y = f32::from(handle.max_offset().y);
        if max_y <= 1.0 {
            return false;
        }
        let track_h = f32::from(handle.bounds().size.height).max(40.0);
        let visible_ratio = (track_h / (track_h + max_y)).clamp(0.08, 1.0);
        let thumb_h = (track_h * visible_ratio).clamp(28.0, track_h);
        let travel = (track_h - thumb_h).max(1.0);
        let delta_scroll = ((mouse_y - start_y) / travel) * max_y;
        let next_scroll = (start_scroll + delta_scroll).clamp(0.0, max_y);
        self.set_named_scrollbar_offset(id, next_scroll);
        true
    }

    fn set_named_scrollbar_offset(&self, id: &'static str, scroll_y: f32)
    {
        let handle = match id {
            "files-preview" => &self.files_preview_scroll_handle,
            "files-tree" => &self.files_tree_scroll_handle,
            _ => return,
        };
        let cur_x = handle.offset().x;
        handle.set_offset(point(cur_x, px(-scroll_y.max(0.0))));
    }
}
