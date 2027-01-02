//! ChatGPT-style Audio-Equalizer Wave Timeline Minimap (`#5`, `D9`).

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::theme::NeutralPalette;
use crate::timeline_model::TimelineUserAnchor;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// ChatGPT-style Audio-Equalizer Wave Timeline Minimap (`#5`, `#6`):
    /// - Vertically centered inside `timeline_stage` using live stage bounds
    /// - Zero gap between hit targets (`TICK_H = 16px` flush) + continuous rail pointer Y tracking so hover never drops between bars
    /// - Smooth Gaussian equalizer width falloff (`w = base + (26 - base) * intensity * exp(-0.42 * d^2)`)
    /// - Single preview card gliding smoothly along `minimap_anim_pos` with fade-in.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn render_timeline_minimap(
        &self,
        anchors: &[TimelineUserAnchor],
        window_start: usize,
        has_load_more: bool,
        total_blocks: usize,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        const TICK_H: f32 = 16.0;
        const RAIL_PAD_Y: f32 = 6.0;

        // Always include the latest 36 anchors so long conversations stay navigable at the active tail (`L5`).
        let visible: &[TimelineUserAnchor] = &anchors[anchors.len().saturating_sub(36)..];
        let count = visible.len();
        let top_child = self.timeline_scroll_handle.top_item();
        let top_block = if has_load_more {
            window_start + top_child.saturating_sub(1)
        } else {
            window_start + top_child
        };
        let active_anchor_idx = visible.iter().rposition(|a| a.block_index <= top_block).unwrap_or(0);
        let intensity = self.minimap_anim_intensity.clamp(0.0, 1.0);
        let anim_pos = self.minimap_anim_pos.clamp(0.0, count.saturating_sub(1) as f32);
        let hovered_idx = self.minimap_hovered_idx.filter(|&i| i < count);
        let rail_h = RAIL_PAD_Y * 2.0 + (count as f32) * TICK_H;
        let stage_h = self.timeline_stage_bounds.lock().ok().and_then(|g| *g).map(|b| f32::from(b.size.height)).unwrap_or(560.0);
        let top_offset = ((stage_h - rail_h) * 0.5).max(16.0);

        let rail_bounds_slot = self.minimap_rail_bounds.clone();
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = rail_bounds_slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let mut rail = div()
            .id("timeline-minimap-bars")
            .relative()
            .w(px(36.))
            .py(px(RAIL_PAD_Y))
            .pl_1()
            .flex()
            .flex_col()
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let origin_y = this.minimap_rail_bounds.lock().ok().and_then(|g| *g).map(|b| f32::from(b.origin.y)).unwrap_or(20.0);
                let rel_y = f32::from(ev.position.y) - origin_y - RAIL_PAD_Y;
                let max_f = count.saturating_sub(1) as f32;
                let f = ((rel_y / TICK_H) - 0.5).clamp(0.0, max_f);
                let idx = (f.round() as usize).min(count.saturating_sub(1));
                let changed = this.minimap_hovered_idx != Some(idx) || this.minimap_hover_pos.is_none_or(|prev| (prev - f).abs() > 0.004) || this.minimap_anim_intensity < 0.99;
                // Track cursor position 1:1 immediately so the equalizer wave peak & preview follow the pointer with zero lag (`#7`).
                this.minimap_hover_pos = Some(f);
                this.minimap_hovered_idx = Some(idx);
                this.minimap_anim_pos = f;
                if this.state.preferences.effective_reduce_motion() {
                    this.minimap_anim_intensity = 1.0;
                } else if this.minimap_anim_intensity < 0.35 {
                    this.minimap_anim_intensity = 0.35;
                    this.minimap_last_tick = Some(std::time::Instant::now());
                }
                if changed {
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.minimap_hover_pos = None;
                    this.minimap_hovered_idx = None;
                    if this.state.preferences.effective_reduce_motion() {
                        this.minimap_anim_intensity = 0.0;
                    } else {
                        this.minimap_last_tick = Some(std::time::Instant::now());
                    }
                    cx.notify();
                }
            }))
            .child(bounds_tracker);

        for (idx, anchor) in visible.iter().enumerate() {
            let target_block = anchor.block_index;
            let is_active = idx == active_anchor_idx;
            let base_w = if is_active { 14.0_f32 } else { 9.0_f32 };
            let dist = (idx as f32) - anim_pos;
            let wave = (-0.42_f32 * dist * dist).exp();
            let boost = intensity * wave;
            let bar_w = base_w + (26.0 - base_w) * boost;
            let bar_h = 2.5 + 0.9 * boost;
            let highlighted = is_active || boost > 0.52;

            rail = rail.child(
                div()
                    .id(SharedString::from(format!("mm-tick-{idx}")))
                    .h(px(TICK_H))
                    .w_full()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if target_block < window_start {
                            let needed = total_blocks.saturating_sub(target_block).saturating_add(8);
                            this.timeline_visible_tail_limit = this.timeline_visible_tail_limit.max(needed);
                            let new_start = crate::timeline_model::compute_aligned_timeline_window_start(&this.cached_timeline_blocks, this.timeline_visible_tail_limit);
                            let child_idx = target_block.saturating_sub(new_start) + usize::from(new_start > 0);
                            let handle = this.timeline_scroll_handle.clone();
                            window.defer(cx, move |window, cx| {
                                handle.scroll_to_top_of_item(child_idx);
                                let h2 = handle.clone();
                                window.defer(cx, move |_, _| {
                                    h2.scroll_to_top_of_item(child_idx);
                                });
                            });
                        } else {
                            let child_idx = target_block.saturating_sub(window_start) + usize::from(has_load_more);
                            this.timeline_scroll_handle.scroll_to_top_of_item(child_idx);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .h(px(bar_h))
                            .w(px(bar_w))
                            .rounded_full()
                            .bg(if highlighted { rgb(p.text_primary) } else { rgb(p.border_strong) })
                            .opacity(if highlighted { 1.0 } else { 0.55 + 0.45 * boost }),
                    ),
            );
        }

        // Single preview tooltip gliding smoothly alongside the wave peak (`#5`)
        let preview_idx = hovered_idx.or_else(|| {
            if intensity > 0.06 {
                Some((anim_pos.round() as usize).min(count.saturating_sub(1)))
            } else {
                None
            }
        });
        let preview_card = preview_idx.and_then(|idx| visible.get(idx)).map(|anchor| {
            let top_y = (RAIL_PAD_Y + anim_pos * TICK_H - 8.0).max(0.0);
            div()
                .absolute()
                .left(px(40.))
                .top(px(top_y))
                .w(px(264.))
                .px_3()
                .py_2()
                .rounded_xl()
                .bg(rgb(p.popover_bg))
                .border_1()
                .border_color(rgb(p.border_strong))
                .shadow_lg()
                .opacity(intensity.clamp(0.0, 1.0))
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_secondary))
                        .child(format!("#{}", anchor.ordinal)),
                )
                .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_primary)).child(anchor.preview.clone()))
        });

        div()
            .id("timeline-minimap-rail")
            .absolute()
            .left(px(8.))
            .top(px(top_offset))
            .child(div().relative().child(rail).when_some(preview_card, |el, card| el.child(card)))
            .into_any_element()
    }
}
