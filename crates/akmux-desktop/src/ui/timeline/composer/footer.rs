//! Composer bottom toolbar: Attach, Permission picker, circular Context Progress Ring, Model picker, and Send/Stop (`#3`).

use akmux_protocol::{AgentKind, ApprovalPermissionMode};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Circular Context Progress Ring (`#3`): hidden on new blank chats, shown ONLY once conversation starts!
    pub(in crate::ui) fn render_context_ring(&self, selected_agent: Option<AgentKind>, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let active_thread = self.state.active_thread.as_ref()?;
        if !self.state.preferences.show_context_usage {
            return None;
        }
        let lang = self.state.language;
        let model_cw = selected_agent
            .and_then(|a| self.state.agent_models.get(&a))
            .and_then(|list| {
                let mid = self.state.selected_composer_model();
                mid.as_deref().and_then(|m| list.iter().find(|x| x.id == m)).or_else(|| list.first())
            })
            .and_then(|m| m.context_window);
        let default_cw = self.state.agent_default_context_window(selected_agent, self.state.selected_composer_model().as_deref());
        let live_usage = active_thread.context_usage.clone();
        let (used, total, estimated, input_t, output_t, cached_t) = match live_usage {
            Some(u) => {
                let cw = u.context_window.filter(|&w| w > 0).or(model_cw).unwrap_or(default_cw);
                (u.used_tokens, cw, u.estimated, u.input_tokens, u.output_tokens, u.cached_tokens)
            }
            None => (0u64, model_cw.unwrap_or(default_cw), true, None, None, None),
        };
        let ratio = if total > 0 { (used as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
        let pct = ratio * 100.0;
        let pct_text = if pct > 0.0 && pct < 1.0 { "<1%".to_owned() } else { format!("{}%", pct.round() as u32) };
        let ring_col = if pct >= 90.0 {
            p.status_error
        } else if pct >= 70.0 {
            p.status_warn
        } else {
            p.accent_bg
        };
        let track_col = p.border_strong;
        let hovered = self.hovered_context_pill;
        let fmt_tok = |n: u64| -> String {
            if n >= 1_000_000 {
                format!("{:.1}M", n as f64 / 1_000_000.0)
            } else if n >= 1_000 {
                format!("{:.1}K", n as f64 / 1_000.0)
            } else {
                n.to_string()
            }
        };

        let ring_canvas = canvas(
            move |_, _, _| {},
            move |bounds, _, window, _| {
                let cx_pt = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                let cy_pt = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                let radius = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 2.0).max(4.0);
                let steps = 36usize;

                // Full circular track
                let mut track = PathBuilder::stroke(px(2.2));
                for i in 0..=steps {
                    let ang = (i as f32 / steps as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let pt = point(px(cx_pt + radius * ang.cos()), px(cy_pt + radius * ang.sin()));
                    if i == 0 {
                        track.move_to(pt);
                    } else {
                        track.line_to(pt);
                    }
                }
                if let Ok(path) = track.build() {
                    window.paint_path(path, rgb(track_col));
                }

                // Active progress arc
                let arc_frac = if used > 0 { ratio.max(0.04) } else { 0.0 };
                if arc_frac > 0.0 {
                    let arc_steps = ((arc_frac * steps as f32).ceil() as usize).max(2);
                    let mut arc = PathBuilder::stroke(px(2.4));
                    for i in 0..=arc_steps {
                        let ang = (i as f32 / arc_steps as f32) * (arc_frac * std::f32::consts::TAU) - std::f32::consts::FRAC_PI_2;
                        let pt = point(px(cx_pt + radius * ang.cos()), px(cy_pt + radius * ang.sin()));
                        if i == 0 {
                            arc.move_to(pt);
                        } else {
                            arc.line_to(pt);
                        }
                    }
                    if let Ok(path) = arc.build() {
                        window.paint_path(path, rgb(ring_col));
                    }
                }
            },
        )
        .w(px(20.))
        .h(px(20.));

        Some(
            div()
                .id("composer-context-ring")
                .relative()
                .w(px(28.))
                .h(px(28.))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .flex()
                .items_center()
                .justify_center()
                .on_hover(cx.listener(|this, entered: &bool, _, cx| {
                    if this.hovered_context_pill != *entered {
                        this.hovered_context_pill = *entered;
                        cx.notify();
                    }
                }))
                .child(ring_canvas)
                .when(hovered, |pill| {
                    pill.child(
                        deferred(
                            div()
                                .absolute()
                                .bottom(px(36.))
                                .right(px(0.))
                                .w(px(284.))
                                .occlude()
                                .p_3()
                                .rounded_xl()
                                .bg(rgb(p.popover_bg))
                                .border_1()
                                .border_color(rgb(p.border_strong))
                                .shadow_lg()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(p.text_primary))
                                                .child(i18n::text(lang, "ctx.title")),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(rgb(p.sidebar_bg))
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_secondary))
                                                .child(if estimated { i18n::text(lang, "ctx.estimated") } else { i18n::text(lang, "ctx.live") }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .text_xs()
                                        .child(div().text_color(rgb(p.text_secondary)).flex_shrink_0().child(i18n::text(lang, "ctx.used_total")))
                                        .child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).whitespace_nowrap().child(format!(
                                            "{} / {} ({pct_text})",
                                            fmt_tok(used),
                                            fmt_tok(total)
                                        ))),
                                )
                                .when(input_t.is_some() || output_t.is_some() || cached_t.is_some(), |tip| {
                                    let mut parts = Vec::new();
                                    if let Some(i) = input_t {
                                        parts.push(format!("In {}", fmt_tok(i)));
                                    }
                                    if let Some(o) = output_t {
                                        parts.push(format!("Out {}", fmt_tok(o)));
                                    }
                                    if let Some(c) = cached_t.filter(|&v| v > 0) {
                                        parts.push(format!("Cached {}", fmt_tok(c)));
                                    }
                                    tip.child(
                                        div()
                                            .pt_1()
                                            .border_t_1()
                                            .border_color(rgb(p.border))
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_secondary))
                                            .child(parts.join(" · ")),
                                    )
                                }),
                        )
                        .with_priority(1),
                    )
                })
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn render_composer_toolbar(
        &self,
        is_running: bool,
        selected_agent: Option<AgentKind>,
        agent_model_label: String,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let lang = self.state.language;
        let perm_mode = self.state.selected_composer_permission();
        let (perm_icon, perm_label) = match (perm_mode, lang) {
            (ApprovalPermissionMode::Plan, Language::ZhCn) => (IconName::Eye, "规划"),
            (ApprovalPermissionMode::Plan, Language::English) => (IconName::Eye, "Plan"),
            (ApprovalPermissionMode::Ask, Language::ZhCn) => (IconName::Shield, "按需审批"),
            (ApprovalPermissionMode::Ask, Language::English) => (IconName::Shield, "Ask"),
            (ApprovalPermissionMode::AutoEdit, Language::ZhCn) => (IconName::FilePen, "自动"),
            (ApprovalPermissionMode::AutoEdit, Language::English) => (IconName::FilePen, "Auto"),
            (ApprovalPermissionMode::FullAccess, Language::ZhCn) => (IconName::ShieldAlert, "完全访问"),
            (ApprovalPermissionMode::FullAccess, Language::English) => (IconName::ShieldAlert, "Full access"),
        };
        let context_ring_el = self.render_context_ring(selected_agent, p, cx);

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            // Left toolbar: [+] Attach + immediately next to it [Permission ▾] (`#3`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id("btn-composer-attach")
                            .relative()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_full()
                            .cursor_pointer()
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = if this.active_overlay == ActiveOverlay::ComposerAttachMenu {
                                    ActiveOverlay::None
                                } else {
                                    ActiveOverlay::ComposerAttachMenu
                                };
                                cx.notify();
                            }))
                            .child(self.anchor_tracker("composer-attach"))
                            .child(icons::lucide(IconName::Plus, 14., p.text_primary)),
                    )
                    .child(
                        div()
                            .id("btn-composer-permission")
                            .relative()
                            .h(px(28.))
                            .px_2p5()
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if self.active_overlay == ActiveOverlay::ComposerPermissionPicker {
                                rgb(p.active_bg)
                            } else {
                                rgb(p.card_bg)
                            })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .border_1()
                            .border_color(if perm_mode == ApprovalPermissionMode::FullAccess {
                                rgb(p.status_warn)
                            } else {
                                rgb(p.border)
                            })
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(if perm_mode == ApprovalPermissionMode::FullAccess {
                                rgb(p.status_warn)
                            } else {
                                rgb(p.text_secondary)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = if this.active_overlay == ActiveOverlay::ComposerPermissionPicker {
                                    ActiveOverlay::None
                                } else {
                                    ActiveOverlay::ComposerPermissionPicker
                                };
                                cx.notify();
                            }))
                            .child(self.anchor_tracker("composer-permission"))
                            .child(icons::lucide(
                                perm_icon,
                                12.,
                                if perm_mode == ApprovalPermissionMode::FullAccess {
                                    p.status_warn
                                } else {
                                    p.text_secondary
                                },
                            ))
                            .child(perm_label)
                            .child(icons::lucide(IconName::ChevronDown, 12., p.text_secondary)),
                    ),
            )
            // Right toolbar: [Expand/Collapse] + [Progress Ring (only after chat starts)] + [Model ▾] + [Send/Stop] (`#3`, `#20`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id("btn-composer-expand")
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if self.composer_expanded || self.composer_custom_height_px.is_some() {
                                rgb(p.active_bg)
                            } else {
                                rgb(p.card_bg)
                            })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_composer_expanded(cx);
                            }))
                            .child(icons::lucide(
                                if self.composer_expanded || self.composer_custom_height_px.is_some() {
                                    IconName::Minimize2
                                } else {
                                    IconName::Maximize2
                                },
                                13.,
                                p.text_secondary,
                            )),
                    )
                    .when_some(context_ring_el, |el, ring| el.child(ring))
                    .child(
                        div()
                            .id("btn-composer-agent-model")
                            .relative()
                            .h(px(28.))
                            .px_2p5()
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if self.active_overlay == ActiveOverlay::ComposerAgentModelPicker {
                                rgb(p.active_bg)
                            } else {
                                rgb(p.card_bg)
                            })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.active_overlay == ActiveOverlay::ComposerAgentModelPicker {
                                    this.active_overlay = ActiveOverlay::None;
                                    cx.notify();
                                } else {
                                    this.open_agent_model_picker(window, cx);
                                }
                            }))
                            .child(self.anchor_tracker("composer-agent-model"))
                            .when_some(selected_agent, |el, a| el.child(icons::agent_icon(a, 14., p)))
                            .child(agent_model_label)
                            .child(icons::lucide(IconName::ChevronDown, 12., p.text_secondary)),
                    )
                    .child(if is_running {
                        div()
                            .id("btn-stop-turn")
                            .h(px(30.))
                            .px_3()
                            .rounded_full()
                            .cursor_pointer()
                            .bg(rgb(p.status_error))
                            .text_color(rgb(0xFFFFFF))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.state.cancel_active_turn();
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::Square, 11., 0xFFFFFF))
                            .child(i18n::text(lang, "composer.cancel"))
                            .into_any_element()
                    } else {
                        div()
                            .id("btn-send-turn")
                            .w(px(30.))
                            .h(px(30.))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(rgb(p.send_btn_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_composer_from_ui(window, cx);
                            }))
                            .child(icons::lucide(IconName::ArrowUp, 15., p.send_btn_fg))
                            .into_any_element()
                    }),
            )
    }
}
