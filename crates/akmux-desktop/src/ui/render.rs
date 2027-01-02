//! Root GPUI `Render` implementation and floating toast notification stack.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{icons, ActiveOverlay, AkironMuxApp};
use crate::preferences::UiFontWeight;
use crate::state::{InspectorTab, SettingsSection, ShellMode, ToastLevel};
use crate::theme::{self, NeutralPalette};

impl AkironMuxApp
{
    /// Bottom-right floating Toast notification stack with smooth slide-in animation (`#9`, `D12`).
    pub(in crate::ui) fn render_floating_toasts(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        if self.state.toasts.is_empty() {
            return None;
        }
        let reduce = self.state.preferences.effective_reduce_motion();
        let mut stack = div().absolute().bottom(px(20.)).right(px(20.)).w(px(360.)).flex().flex_col().gap_2();
        for toast in &self.state.toasts {
            let tid = toast.id;
            let accent = match toast.level {
                ToastLevel::Info => p.border_strong,
                ToastLevel::Success => p.status_ok,
                ToastLevel::Warning => p.status_warn,
                ToastLevel::Error => p.status_error,
            };
            let card = div()
                .px_3p5()
                .py_2p5()
                .rounded_xl()
                .bg(rgb(p.popover_bg))
                .border_1()
                .border_color(rgb(p.border_strong))
                .shadow_lg()
                .flex()
                .items_start()
                .justify_between()
                .gap_2p5()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(3.)).h(px(16.)).rounded_full().flex_shrink_0().bg(rgb(accent)))
                        .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_primary)).child(toast.message.clone())),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("toast-close-{tid}")))
                        .p_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.dismiss_toast(tid);
                            cx.notify();
                        }))
                        .child(icons::lucide(IconName::X, 13., p.text_secondary)),
                );
            if reduce {
                stack = stack.child(card);
            } else {
                stack = stack.child(card.with_animation(
                    SharedString::from(format!("toast-enter-{tid}")),
                    Animation::new(Duration::from_millis(165)).with_easing(ease_out_cubic),
                    |el, delta| el.opacity(delta).ml(px((1.0 - delta) * 18.0)),
                ));
            }
        }
        Some(deferred(stack).into_any_element())
    }
}

impl Render for AkironMuxApp
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement
    {
        let p = self.palette();
        self.sync_gpui_theme(p, cx);
        let want_translucent = self.state.preferences.translucent_sidebar;
        let backdrop_material = self.state.preferences.windows_backdrop_material;
        let backdrop_key = (want_translucent, backdrop_material, p.is_dark);
        if self.last_translucent_sidebar != Some(backdrop_key) {
            self.last_translucent_sidebar = Some(backdrop_key);
            window.set_background_appearance(super::window_chrome::resolve_window_background_appearance(want_translucent, backdrop_material));
            super::window_chrome::sync_windows_native_backdrop(window, want_translucent, backdrop_material, p.is_dark);
            window.refresh();
            if let Some(root_weak) = self.root_entity.clone() {
                window.defer(cx, move |window, cx| {
                    super::window_chrome::sync_windows_native_backdrop(window, want_translucent, backdrop_material, p.is_dark);
                    if let Some(root_ent) = root_weak.upgrade() {
                        let want_bg = if want_translucent { Some(transparent_black().into()) } else { None };
                        root_ent.update(cx, |r, cx| {
                            if r.style().background != want_bg {
                                r.style().background = want_bg;
                                cx.notify();
                            }
                        });
                    }
                    window.refresh();
                });
            }
        }
        self.is_window_maximized = window.is_maximized();
        // Sync GPUI rem scaling with OS display/font scaling & user UI font size (`8c`, `9b`)
        let desired_rem = theme::system_font_config().effective_rem_px(self.state.preferences.effective_ui_font_px());
        if (f32::from(window.rem_size()) - desired_rem).abs() > 0.25 {
            window.set_rem_size(px(desired_rem));
        }
        self.sync_localized_placeholders(window, cx);
        self.sync_tray_menu();
        self.sync_diff_state(cx);
        self.sync_browser_image(window);
        self.sync_file_preview_image();
        self.sync_file_preview_editor(window, cx);
        self.sync_timeline_blocks_cache();
        self.sync_approval_card_draft();
        self.sync_question_card_draft(window, cx);

        // Preserve & restore per-thread scroll offsets cleanly across thread switches & Settings/Automations transitions (`#12`)
        if self.state.shell_mode == ShellMode::Workspace {
            if !self.was_in_workspace {
                self.was_in_workspace = true;
                if self.pending_scroll_restore.is_none() && !self.state.pending_scroll_to_bottom && self.scroll_to_bottom_settle_frames == 0 {
                    if let Some(tid) = self.state.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                        if let Some(saved) = self.thread_scroll_positions.get(&tid).copied() {
                            self.pending_scroll_restore = Some(saved);
                            self.scroll_restore_guard_frames = 3;
                        }
                    }
                }
            } else if self.scroll_restore_guard_frames > 0 {
                self.scroll_restore_guard_frames -= 1;
            } else {
                self.capture_active_thread_scroll();
            }
        } else {
            self.was_in_workspace = false;
        }

        if self.state.shell_mode == ShellMode::Settings {
            self.sync_workspace_settings_inputs(window, cx);
            if self.state.settings_section == SettingsSection::ModelsAndProviders {
                let agent = self.state.settings_provider_agent;
                self.sync_provider_workbench_editor(agent, window, cx);
            }
        }
        if self.state.inspector_open && self.state.inspector_tab == InspectorTab::Browser {
            self.sync_browser_url_input_from_state(window, cx);
            self.sync_browser_viewport_to_canvas(cx);
        }
        if self.state.inspector_open && self.state.inspector_tab == InspectorTab::Terminal {
            self.ensure_active_terminal_spawned(window, cx);
        }
        if self.state.side_chat_pending_scroll_to_bottom {
            self.state.side_chat_pending_scroll_to_bottom = false;
            self.side_chat_scroll_handle.scroll_to_bottom();
        }

        // Apply either restored scroll offset (`#12`) or multi-frame post-layout scroll-to-bottom (`D5`).
        if self.state.shell_mode == ShellMode::Workspace {
            if self.state.pending_scroll_to_bottom {
                self.state.pending_scroll_to_bottom = false;
                self.pending_scroll_restore = None;
                self.scroll_to_bottom_settle_frames = self.scroll_to_bottom_settle_frames.max(3);
                self.scroll_restore_guard_frames = self.scroll_restore_guard_frames.max(3);
            }
            if let Some(saved) = self.pending_scroll_restore.take() {
                if saved.pinned_to_bottom {
                    self.scroll_to_bottom_settle_frames = self.scroll_to_bottom_settle_frames.max(3);
                    self.scroll_restore_guard_frames = self.scroll_restore_guard_frames.max(3);
                } else {
                    self.scroll_to_bottom_settle_frames = 0;
                    let handle = self.timeline_scroll_handle.clone();
                    let apply = move |h: &ScrollHandle| {
                        let max_y = f32::from(h.max_offset().y);
                        let target_y = if max_y > 0.0 { saved.offset_y.clamp(-max_y, 0.0) } else { saved.offset_y };
                        h.set_offset(point(px(0.), px(target_y)));
                    };
                    apply(&handle);
                    let h1 = handle.clone();
                    window.defer(cx, move |window, cx| {
                        apply(&h1);
                        window.refresh();
                        let h2 = h1.clone();
                        window.defer(cx, move |window, _| {
                            apply(&h2);
                            window.refresh();
                        });
                    });
                }
            }
            if self.scroll_to_bottom_settle_frames > 0 {
                self.scroll_to_bottom_settle_frames -= 1;
                self.timeline_scroll_handle.scroll_to_bottom();
                if self.scroll_to_bottom_settle_frames > 0 {
                    window.defer(cx, |window, _| {
                        window.refresh();
                    });
                }
            }
        }

        let shell_body: AnyElement = match self.state.shell_mode {
            ShellMode::Settings => self.render_settings_view(p, cx).into_any_element(),
            ShellMode::Automations => div()
                .flex_1()
                .min_h_0()
                .flex()
                .when(!self.state.sidebar_collapsed, |el| el.child(self.render_sidebar(p, cx)))
                .child(self.render_automations_inbox(p, cx))
                .into_any_element(),
            ShellMode::Workspace => div()
                .flex_1()
                .min_h_0()
                .flex()
                .when(!self.state.sidebar_collapsed, |el| el.child(self.render_sidebar(p, cx)))
                .child(self.render_center_pane(p, cx))
                .when(self.state.inspector_open, |el| el.child(self.render_inspector(p, cx)))
                .into_any_element(),
        };

        let win_bounds_slot = self.window_bounds.clone();
        let win_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = win_bounds_slot.lock() {
                    *g = bounds;
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let toasts_el = self.render_floating_toasts(p, cx);
        let font_cfg = theme::system_font_config();

        let base_weight = match self.state.preferences.ui_font_weight {
            UiFontWeight::Regular => FontWeight::NORMAL,
            UiFontWeight::Medium => FontWeight::MEDIUM,
            UiFontWeight::Semibold => FontWeight::SEMIBOLD,
        };

        let translucent = self.state.preferences.translucent_sidebar;
        let mut root = div()
            .id("akmux-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_global_keydown))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.dragging_inspector {
                    let win_w = f32::from(this.get_window_size().width);
                    let next_w = win_w - f32::from(ev.position.x);
                    this.state.set_inspector_width(next_w);
                    cx.notify();
                } else if this.dragging_files_splitter {
                    if let Some(bounds) = this.files_pane_bounds.lock().ok().and_then(|g| *g) {
                        let right_edge = f32::from(bounds.origin.x) + f32::from(bounds.size.width);
                        let next_tree_w = (right_edge - f32::from(ev.position.x)).clamp(150.0, 460.0);
                        this.state.set_files_tree_width(next_tree_w);
                        cx.notify();
                    }
                } else if this.dragging_diff_splitter {
                    if let Some(bounds) = this.diff_pane_bounds.lock().ok().and_then(|g| *g) {
                        let right_edge = f32::from(bounds.origin.x) + f32::from(bounds.size.width);
                        this.diff_tree_width_px = (right_edge - f32::from(ev.position.x)).clamp(170.0, 440.0);
                        cx.notify();
                    }
                } else if let Some((start_y, start_h)) = this.dragging_composer_resize {
                    let max_h = (f32::from(this.get_window_size().height) * 0.65).max(260.0);
                    let next_h = (start_h + (start_y - f32::from(ev.position.y))).clamp(72.0, max_h);
                    this.composer_expanded = false;
                    this.composer_custom_height_px = Some(next_h);
                    cx.notify();
                } else if this.handle_scrollbar_drag_move(f32::from(ev.position.y)) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.dragging_inspector {
                        this.dragging_inspector = false;
                        this.state.commit_inspector_width();
                        cx.notify();
                    }
                    if this.dragging_files_splitter {
                        this.dragging_files_splitter = false;
                        this.state.commit_files_tree_width();
                        cx.notify();
                    }
                    if this.dragging_diff_splitter {
                        this.dragging_diff_splitter = false;
                        cx.notify();
                    }
                    if this.dragging_composer_resize.take().is_some() {
                        cx.notify();
                    }
                    if this.dragging_scrollbar.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(if translucent { rgba(0x00000000) } else { rgb(p.canvas_bg) })
            .text_color(rgb(p.text_primary))
            .font_weight(base_weight)
            .child(win_tracker)
            .child(shell_body)
            .when(self.active_overlay != ActiveOverlay::None, |el| el.child(self.render_active_overlay(p, cx)))
            .when_some(self.render_schedule_floating_dropdown_layer(p, cx), |el, dd| el.child(dd))
            .when_some(toasts_el, |el, t| el.child(t));

        // Explicit crisp system primary font (or user custom font) + Noto Sans CJK SC fallback (`D1`, `#13`, `#24`)
        let custom_ui = self.state.preferences.ui_font_family.trim();
        if !custom_ui.is_empty() {
            root = root.font_family(SharedString::from(custom_ui.to_owned()));
        } else if let Some(primary) = &font_cfg.primary {
            root = root.font_family(SharedString::from(primary.clone()));
        }
        if let Some(cjk) = self.resolved_cjk_font.as_ref().or(font_cfg.cjk_fallback.as_ref()) {
            root.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(vec![cjk.clone()]));
        }
        root
    }
}
