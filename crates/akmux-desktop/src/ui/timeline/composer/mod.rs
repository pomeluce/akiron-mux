//! Floating ChatGPT/Codex Capsule Composer with:
//! - Multi-trigger (`/`, `@`, `$`, `#`) popup with real GPUI Action interception (`↑`/`↓`/`Tab`/`Enter`/`Esc`)
//! - Localized built-in slash command display names (e.g. `/compact` -> `/压缩上下文`)
//! - First-class atomic inline Skill & Context pills rendered at cursor position via `gpui-kit` `InlineToken`
//! - Upward-anchored pickers and Lucide vector icons (`3`, `5`, `8a`).

mod approval_card;
mod approval_draft;
mod footer;
mod header;
mod locked;
mod prompt_history;
mod question_card;
mod question_draft;
mod queued_bar;
mod triggers;

pub(crate) use approval_draft::{compact_single_line, ApprovalCardDraft};
pub(crate) use prompt_history::ComposerHistoryNavigator;
pub(crate) use question_draft::QuestionCardDraft;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Enter, Escape, Indent, IndentInline, MoveDown, MoveUp, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, AkironMuxApp};

pub(in crate::ui::timeline) fn command_icon_for_name(cmd_name: &str) -> IconName
{
    match cmd_name.trim().trim_start_matches('/').to_ascii_lowercase().as_str() {
        "compact" => IconName::ChevronsDownUp,
        "new" | "clear" => IconName::Plus,
        "fork" | "clone" => IconName::GitBranch,
        "model" | "thinking" | "effort" => IconName::Cpu,
        "name" | "rename" => IconName::Pencil,
        "reload" => IconName::RotateCw,
        "files" => IconName::Folder,
        "diff" | "review" => IconName::Diff,
        "browser" => IconName::Globe,
        "terminal" => IconName::SquareTerminal,
        "side" => IconName::MessageSquare,
        "schedule" => IconName::Clock,
        "plan" | "goal" | "boost" | "grill-me" | "learn" => IconName::Sparkles,
        _ => IconName::SquareTerminal,
    }
}

pub(in crate::ui::timeline::composer) fn token_icon_for_id(id: &str) -> IconName
{
    if let Some(cmd) = id.strip_prefix("cmd:") {
        command_icon_for_name(cmd)
    } else if id.starts_with("skill:") {
        IconName::Sparkles
    } else if id.starts_with("git:") {
        IconName::Diff
    } else if id.starts_with("browser:") {
        IconName::Globe
    } else if id.starts_with("thread:") {
        IconName::MessageSquare
    } else {
        IconName::FileText
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn current_composer_text_and_cursor(&self, cx: &App) -> (String, usize)
    {
        let input = self.composer_input.read(cx);
        let text = input.value().to_string();
        let cursor = input.cursor().min(text.len());
        (text, cursor)
    }

    pub(in crate::ui) fn step_floating_interaction_card(&mut self, delta: isize, cx: &mut Context<Self>) -> bool
    {
        if self.step_approval_card_selection(delta, cx) {
            return true;
        }
        self.step_question_card_selection(delta, cx)
    }

    pub(in crate::ui) fn try_confirm_floating_interaction_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        if self.confirm_approval_card_selection(cx) {
            return true;
        }
        self.confirm_question_card_selection(window, cx)
    }

    pub(in crate::ui) fn handle_external_paths_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.state.active_thread.as_ref().is_some_and(|t| t.locked_in_other_app) {
            return;
        }
        let added = self.state.add_local_file_attachments(paths.paths());
        if added > 0 {
            self.composer_input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    pub(in crate::ui) fn open_local_file_attachment_picker(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(i18n::pick(lang, "选择要附加的文件", "Select files to attach"))),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |app, window, cx| {
                    let added = app.state.add_local_file_attachments(&paths);
                    if added > 0 {
                        app.composer_input.update(cx, |i, cx| i.focus(window, cx));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn effective_composer_height_px(&self) -> Option<f32>
    {
        let win_h = f32::from(self.get_window_size().height);
        if self.composer_expanded {
            Some((win_h * 0.46).clamp(240.0, 500.0))
        } else {
            self.composer_custom_height_px.map(|h| h.clamp(72.0, (win_h * 0.65).max(260.0)))
        }
    }

    pub(in crate::ui) fn toggle_composer_expanded(&mut self, cx: &mut Context<Self>)
    {
        if self.composer_expanded || self.composer_custom_height_px.is_some() {
            self.composer_expanded = false;
            self.composer_custom_height_px = None;
        } else {
            self.composer_expanded = true;
        }
        cx.notify();
    }

    pub(in crate::ui) fn render_composer(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let active_thread = self.state.active_thread.as_ref();

        // `#2`: ChatGPT-style "Open in another app" lock card replaces composer when externally locked.
        if let Some(locked_thread) = active_thread.filter(|t| t.locked_in_other_app) {
            return self.render_locked_composer_card(&locked_thread.summary.id, p, cx);
        }

        let (current_text, current_cursor) = self.current_composer_text_and_cursor(cx);
        let is_running = active_thread.and_then(|t| t.summary.active_turn_status).is_some_and(|s| s == TurnStatus::Running);

        let selected_agent = self.state.selected_composer_agent();
        let agent_model_label = self.format_agent_model_pill_label(
            selected_agent,
            self.state.selected_composer_model().as_deref(),
            self.state.selected_composer_thinking().as_deref(),
        );

        let trigger_popup = self.render_trigger_popup(&current_text, current_cursor, p, cx);
        let floating_approval = self.render_floating_approval_card(p, cx);
        let floating_question = if floating_approval.is_none() { self.render_floating_question_card(p, cx) } else { None };
        let queued_bar = self.render_queued_turns_bar(p, cx);
        let chips_bar = self.render_composer_chips_bar(p, cx);
        let draft_top_shelf = self.render_draft_top_shelf(p, cx);

        let composer_height = self.effective_composer_height_px();
        let composer_max_w = if self.composer_expanded { 900. } else { 780. };
        let entity_for_paste = cx.entity().downgrade();

        // Clean inline capsule token renderer for `/command`, `$skill`, `@file`, `#ref` (`#2`, `#12`)
        let mut composer_textarea = Textarea::new(&self.composer_input)
            .bordered(false)
            .appearance(false)
            .on_paste(move |item, _window, cx| {
                let mut handled = false;
                for entry in item.entries() {
                    match entry {
                        ClipboardEntry::ExternalPaths(ext) => {
                            let paths = ext.paths().to_vec();
                            let _ = entity_for_paste.update(cx, |app, cx| {
                                if app.state.add_local_file_attachments(&paths) > 0 {
                                    cx.notify();
                                }
                            });
                            handled = true;
                        }
                        ClipboardEntry::Image(img) => {
                            let ext = match img.format {
                                ImageFormat::Png => "png",
                                ImageFormat::Jpeg => "jpg",
                                ImageFormat::Webp => "webp",
                                ImageFormat::Gif => "gif",
                                ImageFormat::Svg => "svg",
                                ImageFormat::Bmp => "bmp",
                                _ => "png",
                            };
                            let bytes = img.bytes.clone();
                            let _ = entity_for_paste.update(cx, |app, cx| {
                                if app.state.add_clipboard_image_attachment(&bytes, ext) {
                                    cx.notify();
                                }
                            });
                            handled = true;
                        }
                        ClipboardEntry::String(_) => {}
                    }
                }
                handled
            })
            .token(move |ctx, _, _| {
                let id_str = ctx.token().id().as_ref();
                let icon = token_icon_for_id(id_str);
                let is_skill = id_str.starts_with("skill:");
                let is_cmd = id_str.starts_with("cmd:");
                let pill_bg = if ctx.is_selected() {
                    rgb(p.active_bg)
                } else if is_skill || is_cmd {
                    rgb(p.hover_bg)
                } else {
                    rgb(p.sidebar_bg)
                };
                let icon_color = if is_skill || is_cmd { p.accent_bg } else { p.text_secondary };
                let border_color = if ctx.is_selected() || is_cmd || is_skill { rgb(p.border_strong) } else { rgb(p.border) };
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .h(ctx.line_height())
                    .max_w(ctx.available_width())
                    .rounded_md()
                    .bg(pill_bg)
                    .border_1()
                    .border_color(border_color)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text_primary))
                    .child(icons::lucide(icon, 11., icon_color))
                    .child(div().min_w_0().truncate().child(ctx.token().label().clone()))
                    .into_any_element()
            });
        if let Some(h) = composer_height {
            composer_textarea = composer_textarea.h(px(h));
        }

        let resize_handle = div()
            .id("composer-resize-handle")
            .w_full()
            .h(px(10.))
            .mt(px(-4.))
            .cursor_ns_resize()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count >= 2 {
                        this.composer_expanded = false;
                        this.composer_custom_height_px = None;
                        this.dragging_composer_resize = None;
                    } else {
                        let start_h = this.effective_composer_height_px().unwrap_or(92.0);
                        this.dragging_composer_resize = Some((f32::from(ev.position.y), start_h));
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(36.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgb(if self.dragging_composer_resize.is_some() { p.accent_bg } else { p.border_strong })),
            );

        div()
            .w_full()
            .max_w(px(composer_max_w))
            .mx_auto()
            .flex()
            .flex_col()
            // Capture GPUI Input actions BEFORE Textarea consumes Up/Down/Tab/Enter/Esc (`5`, `#2`, `#4`, `#9`)!
            // Approval / Question cards always take priority over composer send even when draft text exists (`#9`).
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                let handled = this.step_trigger_selection(-1, cx)
                    || this.step_floating_interaction_card(-1, cx)
                    || this.try_recall_queued_turn_on_up(false, window, cx)
                    || this.try_step_composer_history(-1, window, cx);
                if handled {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                let handled = this.step_trigger_selection(1, cx) || this.step_floating_interaction_card(1, cx) || this.try_step_composer_history(1, window, cx);
                if handled {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, act: &Enter, window, cx| {
                if !act.shift && !act.secondary {
                    let handled = this.try_accept_active_trigger_item(window, cx) || this.try_confirm_floating_interaction_card(window, cx);
                    if handled {
                        cx.stop_propagation();
                    }
                }
            }))
            .capture_action(cx.listener(|this, _: &Indent, window, cx| {
                if this.try_accept_active_trigger_item(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.try_accept_active_trigger_item(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.dismiss_active_trigger(cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(Self::handle_composer_trigger_keydown))
            .when_some(floating_approval, |el, ac| el.child(ac))
            .when_some(floating_question, |el, qc| el.child(qc))
            .when_some(trigger_popup, |el, pop| el.child(div().mb_1p5().child(pop)))
            .when_some(queued_bar, |el, bar| el.child(bar))
            .when_some(draft_top_shelf, |el, shelf| el.child(shelf))
            .child(
                div()
                    .id("composer-capsule")
                    .px_3()
                    .pb_3()
                    .pt_1p5()
                    .rounded_2xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .shadow_sm()
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(rgb(p.accent_bg)).bg(rgb(p.active_bg)))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.handle_external_paths_drop(paths, window, cx);
                    }))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(resize_handle)
                    .when_some(chips_bar, |el, bar| el.child(bar))
                    .child(composer_textarea)
                    .child(self.render_composer_toolbar(is_running, selected_agent, agent_model_label, p, cx)),
            )
            .into_any_element()
    }

    pub(in crate::ui) fn format_agent_model_pill_label(&self, agent: Option<AgentKind>, model: Option<&str>, thinking: Option<&str>) -> String
    {
        let lang = self.state.language;
        let Some(agent) = agent else {
            return i18n::text(lang, "composer.manage_agents").to_owned();
        };
        let models = self.state.agent_models.get(&agent);
        let resolved_model_id = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                if self.state.is_global_model_agent(agent) {
                    self.state.agy_model_config.model.clone()
                } else {
                    None
                }
            })
            .or_else(|| models.and_then(|l| l.iter().find(|m| m.is_default).or_else(|| l.first())).map(|m| m.id.clone()));

        let model_display = match resolved_model_id.as_deref() {
            Some("orchestrator") => "Orchestrator".to_owned(),
            Some(mid) => models
                .and_then(|l| l.iter().find(|m| m.id == mid))
                .map(|m| m.display_name.clone())
                .unwrap_or_else(|| mid.to_owned()),
            None => self.state.agent_descriptor(agent).display_name,
        };

        if resolved_model_id.as_deref() == Some("orchestrator") {
            return format!("{} · Orchestrator", self.state.agent_descriptor(agent).display_name);
        }
        let eff = thinking.map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned).or_else(|| {
            if self.state.is_global_model_agent(agent) {
                self.state.agy_model_config.reasoning_effort.clone()
            } else {
                None
            }
        });
        match eff {
            Some(th) if !th.is_empty() => format!("{model_display} · {th}"),
            _ => model_display,
        }
    }
}
