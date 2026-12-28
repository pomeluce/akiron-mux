//! Native GPUI Pick-Element highlight overlay & click confirmation flash inside the browser viewport (`#5`).

use std::time::Duration;

use akmux_protocol::BrowserViewportPreset;
use gpui_kit::*;

use crate::browser_viewport::map_viewport_rect_to_canvas;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_browser_pick_overlay(&self, viewport: BrowserViewportPreset, p: NeutralPalette) -> Option<AnyElement>
    {
        let bounds = self.browser_canvas_bounds.lock().ok().and_then(|g| *g)?;
        let canvas_w = f64::from(f32::from(bounds.size.width));
        let canvas_h = f64::from(f32::from(bounds.size.height));
        let lang = self.state.language;

        if self.state.browser_pick_mode {
            let hovered = self.state.browser_hovered_element.as_ref()?;
            let (x, y, w, h) = map_viewport_rect_to_canvas(hovered.rect, canvas_w, canvas_h, viewport)?;
            let badge_top = if y >= 26.0 { y - 24.0 } else { (y + h + 4.0).min((canvas_h as f32 - 24.0).max(4.0)) };
            let badge_left = x.clamp(4.0, (canvas_w as f32 - 240.0).max(4.0));
            let label = format!(
                "{} · {}×{}",
                compact_selector(&hovered.selector),
                hovered.rect[2].round() as i32,
                hovered.rect[3].round() as i32
            );

            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .w(px(w))
                            .h(px(h))
                            .rounded(px(3.))
                            .border_2()
                            .border_color(rgb(p.accent_bg))
                            .bg(rgba(0x0285FF28)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(badge_left))
                            .top(px(badge_top))
                            .max_w(px(236.))
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.accent_bg))
                            .text_color(rgb(0xFFFFFF))
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .shadow_md()
                            .truncate()
                            .child(label),
                    )
                    .into_any_element(),
            );
        }

        let (picked, picked_at) = self.state.browser_last_picked_element.as_ref()?;
        if picked_at.elapsed() >= Duration::from_secs(2) {
            return None;
        }
        let (x, y, w, h) = map_viewport_rect_to_canvas(picked.rect, canvas_w, canvas_h, viewport)?;
        let badge_top = if y >= 26.0 { y - 24.0 } else { (y + h + 4.0).min((canvas_h as f32 - 24.0).max(4.0)) };
        let badge_left = x.clamp(4.0, (canvas_w as f32 - 240.0).max(4.0));
        let label = format!("✓ {} · {}", i18n::pick(lang, "已选中", "Selected"), compact_selector(&picked.selector));

        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(3.))
                        .border_2()
                        .border_color(rgb(p.status_ok))
                        .bg(rgba(0x10A37F28)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(badge_left))
                        .top(px(badge_top))
                        .max_w(px(236.))
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(rgb(p.status_ok))
                        .text_color(rgb(0xFFFFFF))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .shadow_md()
                        .truncate()
                        .child(label),
                )
                .into_any_element(),
        )
    }
}

fn compact_selector(sel: &str) -> String
{
    let trimmed = sel.trim();
    if trimmed.chars().count() <= 34 {
        trimmed.to_owned()
    } else {
        let short: String = trimmed.chars().take(31).collect();
        format!("{short}…")
    }
}
