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

pub(crate) use approval_draft::{compact_single_line, localized_approval_resolution_label, ApprovalCardDraft};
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

        // Clean inline capsule token renderer for `/command`, `$skill`, `@file`, `#ref` (`#2`, `#12`)
        let composer_textarea = Textarea::new(&self.composer_input).bordered(false).appearance(false).token(move |ctx, _, _| {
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

        div()
            .w_full()
            .max_w(px(780.))
            .mx_auto()
            .flex()
            .flex_col()
            // Capture GPUI Input actions BEFORE Textarea consumes Up/Down/Tab/Enter/Esc (`5`, `#2`, `#4`)!
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                let handled = this.step_trigger_selection(-1, cx)
                    || (this.composer_input.read(cx).value().trim().is_empty() && this.step_floating_interaction_card(-1, cx))
                    || this.try_recall_queued_turn_on_up(false, window, cx)
                    || this.try_step_composer_history(-1, window, cx);
                if handled {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                let handled = this.step_trigger_selection(1, cx)
                    || (this.composer_input.read(cx).value().trim().is_empty() && this.step_floating_interaction_card(1, cx))
                    || this.try_step_composer_history(1, window, cx);
                if handled {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, act: &Enter, window, cx| {
                if !act.shift && !act.secondary {
                    let handled = this.try_accept_active_trigger_item(window, cx)
                        || (this.composer_input.read(cx).value().trim().is_empty() && this.try_confirm_floating_interaction_card(window, cx));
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
                    .p_3()
                    .rounded_2xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .shadow_sm()
                    .flex()
                    .flex_col()
                    .gap_2()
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
