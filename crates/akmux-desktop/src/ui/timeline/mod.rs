//! Center Timeline pane: top clickable Thread tab (`D10`), blank New Chat canvas (`D13`),
//! 1:1 indexed auto-scrolling timeline (`D5`), and ChatGPT-style left-edge Minimap (`D9`).

mod blocks;
mod composer;
mod minimap;
mod welcome;

pub(crate) use composer::{ApprovalCardDraft, ComposerHistoryNavigator, QuestionCardDraft};

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::timeline_model::TimelineUserAnchor;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::window_chrome::{render_window_controls, uses_custom_window_controls, window_drag_spacer, MACOS_TRAFFIC_LIGHT_INSET_PX};
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_center_pane(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active = self.state.active_thread.as_ref();

        let (breadcrumb, header_branch): (Option<String>, Option<(String, bool)>) = match active {
            Some(t) => match t.summary.space {
                ThreadSpace::Project => {
                    let proj = t.summary.project_id.as_deref().and_then(|pid| self.state.projects.iter().find(|pr| pr.id == pid));
                    let pname = proj.map(|pr| pr.alias.as_deref().unwrap_or(&pr.name).to_owned()).unwrap_or_else(|| t.summary.cwd.clone());
                    let wt_branch = t
                        .summary
                        .worktree_id
                        .as_deref()
                        .and_then(|wid| self.state.managed_worktrees.iter().find(|w| w.id == wid).map(|w| (w.branch.clone(), w.is_dirty)));
                    let branch_tag =
                        wt_branch.or_else(|| proj.and_then(|pr| pr.current_branch.as_deref().filter(|b| !b.trim().is_empty()).map(|b| (b.trim().to_owned(), pr.is_dirty))));
                    (Some(pname), branch_tag)
                }
                ThreadSpace::Session => (
                    t.summary
                        .group_id
                        .as_deref()
                        .and_then(|gid| self.state.session_groups.iter().find(|g| g.id == gid))
                        .map(|g| g.name.clone())
                        .or_else(|| Some(i18n::text(lang, "nav.session_space").to_owned())),
                    None,
                ),
                ThreadSpace::Discovered => (Some(i18n::text(lang, "nav.discovered_inbox").to_owned()), None),
            },
            None => (None, None),
        };

        let show_center_win_controls = !self.state.inspector_open && uses_custom_window_controls(self.state.preferences.window_titlebar_style);
        let header_pl = if cfg!(target_os = "macos") && self.state.sidebar_collapsed {
            px(MACOS_TRAFFIC_LIGHT_INSET_PX + 8.0)
        } else {
            px(16.)
        };

        // Top 48px Custom Titlebar & Context Bar (`#7`, `#9` right-sidebar shifted left of native controls)
        let header = div()
            .h(px(48.))
            .pl(header_pl)
            .when(!show_center_win_controls, |el| el.pr_4())
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .when(self.state.sidebar_collapsed, |el| {
                        el.child(
                            div()
                                .id("btn-expand-sidebar")
                                .w(px(30.))
                                .h(px(30.))
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.sidebar_collapsed = false;
                                    cx.notify();
                                }))
                                .child(lucide(IconName::PanelLeft, 16., p.text_secondary)),
                        )
                        .child(
                            div()
                                .id("btn-top-new-thread")
                                .w(px(30.))
                                .h(px(30.))
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let sp = this.state.new_thread_draft.space;
                                    let gid = this.state.new_thread_draft.group_id.clone();
                                    let pid = this.state.new_thread_draft.project_id.clone();
                                    this.switch_to_new_draft(sp, gid, pid, window, cx);
                                    this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                                    cx.notify();
                                }))
                                .child(lucide(IconName::SquarePen, 15., p.text_secondary)),
                        )
                    })
                    .when_some(breadcrumb, |el, bc| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(bc))
                                .when_some(header_branch, |el2, (branch, dirty)| {
                                    el2.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(rgb(p.active_bg))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(lucide(IconName::GitBranch, 10., p.text_secondary))
                                            .child(div().max_w(px(110.)).truncate().text_size(px(10.5)).text_color(rgb(p.text_secondary)).child(branch))
                                            .when(dirty, |el3| el3.child(div().w(px(4.)).h(px(4.)).rounded_full().bg(rgb(p.status_warn)))),
                                    )
                                })
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child("/")),
                        )
                    })
                    // Only show clickable thread tab menu when an actual thread is open (`D10`, `D13`, `#1` inline rename)
                    .when_some(active, |el, t| {
                        let renaming_top = self.inline_rename_target.as_ref() == Some(&InlineRenameTarget::TopThreadTitle(t.summary.id.clone()));
                        if renaming_top {
                            return el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .w(px(280.))
                                    .child(agent_icon(t.summary.agent, 15., p))
                                    .child(div().flex_1().min_w_0().child(Input::new(&self.inline_name_input)))
                                    .child(
                                        div()
                                            .id("top-ren-ok")
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, window, cx| this.commit_inline_rename(window, cx)))
                                            .child(lucide(IconName::Check, 13., p.text_primary)),
                                    )
                                    .child(
                                        div()
                                            .id("top-ren-cancel")
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, _, cx| this.cancel_inline_rename(cx)))
                                            .child(lucide(IconName::X, 13., p.text_secondary)),
                                    ),
                            );
                        }
                        let menu_open = self.active_overlay == ActiveOverlay::ThreadTitleMenu;
                        el.child(
                            div()
                                .id("btn-thread-title")
                                .relative()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(if menu_open { rgb(p.active_bg) } else { rgb(p.canvas_bg) })
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_overlay = if this.active_overlay == ActiveOverlay::ThreadTitleMenu {
                                        ActiveOverlay::None
                                    } else {
                                        ActiveOverlay::ThreadTitleMenu
                                    };
                                    cx.notify();
                                }))
                                .child(self.anchor_tracker("thread-title-menu"))
                                .child(agent_icon(t.summary.agent, 15., p))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(t.summary.title.clone()),
                                )
                                .child(lucide(IconName::ChevronDown, 13., p.text_secondary)),
                        )
                    }),
            )
            .child(window_drag_spacer("drag-center-header"))
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(show_center_win_controls, |el| el.pr_1p5())
                    .when(active.is_some(), |el| {
                        el.child(
                            div()
                                .id("btn-top-schedule")
                                .p_1p5()
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_thread_schedule_modal(window, cx);
                                }))
                                .child(lucide(IconName::Clock, 15., p.text_secondary)),
                        )
                    })
                    .child(
                        div()
                            .id("btn-top-right-panel")
                            .px_2()
                            .py_1()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if self.state.inspector_open { rgb(p.active_bg) } else { rgb(p.canvas_bg) })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(if self.state.inspector_open { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.state.inspector_open {
                                    this.state.inspector_open = false;
                                } else {
                                    this.state.ensure_right_sidebar_open_home();
                                }
                                cx.notify();
                            }))
                            .child(lucide(IconName::PanelRight, 15., if self.state.inspector_open { p.text_primary } else { p.text_secondary })),
                    ),
            )
            .when(show_center_win_controls, |el| el.child(render_window_controls(self.is_window_maximized, p, cx)));

        // Main Reading Column (`max-w: 780px`, direct 1:1 scroll children for exact `scroll_to_top_of_item`)
        let font_px = self.state.preferences.reading_density.base_font_px();

        let mut timeline_scroll = div()
            .id("timeline-scroll")
            .track_scroll(&self.timeline_scroll_handle)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, _| {
                if f32::from(ev.delta.pixel_delta(px(24.)).y) > 0.0 {
                    this.scroll_to_bottom_settle_frames = 0;
                    this.state.pending_scroll_to_bottom = false;
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .py_6()
            .flex()
            .flex_col()
            .text_size(px(font_px));

        let mut has_blocks = false;
        let mut anchors_slice: &[TimelineUserAnchor] = &[];
        let mut window_start: usize = 0;
        let mut has_load_more = false;
        let total_blocks = self.cached_timeline_blocks.len();
        let is_loading_target = self.loading_thread_id.as_deref().is_some_and(|lid| active.map(|t| t.summary.id.as_str()) != Some(lid));

        if self.state.enabled_agents.is_empty() {
            timeline_scroll = timeline_scroll.child(
                div().w_full().max_w(px(780.)).mx_auto().child(
                    div()
                        .my_16()
                        .p_6()
                        .rounded_2xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_primary))
                                .child(i18n::text(lang, "nav.no_enabled_agents")),
                        )
                        .child(
                            div()
                                .id("btn-center-enable-agents")
                                .px_4()
                                .py_2()
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(rgb(p.primary_btn_bg))
                                .text_color(rgb(p.primary_btn_fg))
                                .text_sm()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_settings_preserving_scroll(Some(SettingsSection::Agents), cx);
                                }))
                                .child(i18n::text(lang, "composer.manage_agents")),
                        ),
                ),
            );
        } else if is_loading_target {
            timeline_scroll = timeline_scroll.child(
                div()
                    .w_full()
                    .max_w(px(780.))
                    .mx_auto()
                    .py_24()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_sm()
                    .text_color(rgb(p.text_secondary))
                    .child(lucide(IconName::LoaderCircle, 16., p.text_secondary))
                    .child(i18n::pick(lang, "正在加载会话记录…", "Loading conversation…")),
            );
        } else if let Some(thread) = active {
            if self.cached_timeline_blocks.is_empty() {
                timeline_scroll = timeline_scroll.child(div().w_full().max_w(px(780.)).mx_auto().child(self.render_welcome_canvas(p, cx)));
            } else {
                has_blocks = true;
                anchors_slice = &self.cached_timeline_anchors;
                window_start = crate::timeline_model::compute_aligned_timeline_window_start(&self.cached_timeline_blocks, self.timeline_visible_tail_limit);
                has_load_more = window_start > 0;
                if has_load_more {
                    let hidden = window_start;
                    timeline_scroll = timeline_scroll.child(
                        div().w_full().max_w(px(780.)).mx_auto().pb_4().flex().justify_center().child(
                            div()
                                .id("btn-timeline-load-earlier")
                                .h_8()
                                .px_3p5()
                                .rounded_full()
                                .cursor_pointer()
                                .bg(rgb(p.secondary_btn_bg))
                                .border_1()
                                .border_color(rgb(p.secondary_btn_border))
                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.secondary_btn_fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.timeline_visible_tail_limit = this.timeline_visible_tail_limit.saturating_add(80);
                                    cx.notify();
                                }))
                                .child(lucide(IconName::ChevronUp, 13., p.text_secondary))
                                .child(match lang {
                                    i18n::Language::ZhCn => format!("显示更早的 {hidden} 条记录"),
                                    i18n::Language::English => format!("Show {hidden} earlier items"),
                                }),
                        ),
                    );
                }
                let last_idx = total_blocks.saturating_sub(1);
                let turn_streaming = thread.turns.last().is_some_and(|t| t.status == TurnStatus::Running) && self.streaming_reveal.has_pending();
                for (rel_idx, block) in self.cached_timeline_blocks[window_start..].iter().enumerate() {
                    let global_idx = window_start + rel_idx;
                    let streaming_this = turn_streaming && global_idx == last_idx;
                    timeline_scroll = timeline_scroll.child(div().w_full().max_w(px(780.)).min_w_0().flex_shrink_0().mx_auto().pb_4().child(self.render_display_block(
                        &thread.summary.id,
                        block,
                        streaming_this,
                        p,
                        cx,
                    )));
                }
            }
        } else {
            timeline_scroll = timeline_scroll.child(div().w_full().max_w(px(780.)).mx_auto().child(self.render_welcome_canvas(p, cx)));
        }

        // Check whether user scrolled up from bottom (`D5`)
        let max_y = f32::from(self.timeline_scroll_handle.max_offset().y);
        let cur_y = f32::from(self.timeline_scroll_handle.offset().y);
        let show_jump_bottom = has_blocks && max_y > 80.0 && (max_y + cur_y) > 120.0;

        let minimap_el = if anchors_slice.len() >= 2 {
            Some(self.render_timeline_minimap(anchors_slice, window_start, has_load_more, total_blocks, p, cx))
        } else {
            None
        };

        let stage_bounds_slot = self.timeline_stage_bounds.clone();
        let stage_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = stage_bounds_slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let timeline_stage = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(stage_tracker)
            .child(timeline_scroll)
            .when_some(minimap_el, |el, mm| el.child(mm))
            .when(show_jump_bottom, |el| {
                el.child(
                    div()
                        .id("btn-jump-bottom")
                        .absolute()
                        .bottom(px(14.))
                        .right(px(24.))
                        .px_3()
                        .py_1p5()
                        .rounded_full()
                        .cursor_pointer()
                        .bg(rgb(p.popover_bg))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .shadow_md()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(p.text_primary))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.timeline_scroll_handle.scroll_to_bottom();
                            this.state.pending_scroll_to_bottom = true;
                            cx.notify();
                        }))
                        .child(lucide(IconName::ArrowDown, 12., p.text_primary))
                        .child(i18n::text(lang, "timeline.jump_bottom")),
                )
            });

        div()
            .id("center-workspace-dropzone")
            .flex_1()
            .h_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(p.canvas_bg))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(rgb(p.accent_bg)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_external_paths_drop(paths, window, cx);
            }))
            .child(header)
            .child(timeline_stage)
            .child(div().px_6().pb_4().child(self.render_composer(p, cx)))
    }
}
