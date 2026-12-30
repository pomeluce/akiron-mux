//! Composer multi-trigger (`/`, `@`, `$`, `#`) candidate building, selection stepping, and inline token insertion (`D4`, `5`, `#14`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InlineToken;
use gpui_kit::*;

use super::{command_icon_for_name, token_icon_for_id};
use crate::composer_triggers::{
    build_mention_candidates, build_reference_candidates, build_skill_trigger_candidates, detect_active_trigger_at, filter_slash_commands, replace_trigger_token, ActiveTrigger,
    ComposerMentionChip, ComposerMentionKind,
};
use crate::i18n::{self, Language};
use crate::ui::AkironMuxApp;

#[derive(Clone, Debug)]
pub(in crate::ui::timeline::composer) enum TriggerAction
{
    Slash
    {
        start_byte: usize,
        end_byte: usize,
        cmd_name: String,
        display_name: String,
        source: SlashCommandSource,
    },
    InlineReference
    {
        start_byte: usize,
        end_byte: usize,
        token_id: String,
        token_text: String,
        token_label: String,
        mention_kind: ComposerMentionKind,
    },
}

pub(in crate::ui::timeline::composer) struct TriggerRow
{
    pub(in crate::ui::timeline::composer) icon: IconName,
    pub(in crate::ui::timeline::composer) icon_accent: bool,
    pub(in crate::ui::timeline::composer) primary: String,
    pub(in crate::ui::timeline::composer) raw_hint: Option<String>,
    pub(in crate::ui::timeline::composer) secondary: String,
    pub(in crate::ui::timeline::composer) badge: Option<String>,
    pub(in crate::ui::timeline::composer) action: TriggerAction,
}

fn slash_source_badge(lang: Language, src: SlashCommandSource) -> &'static str
{
    match src {
        SlashCommandSource::AgentBuiltin => i18n::text(lang, "composer.badge_builtin"),
        SlashCommandSource::Skill => i18n::text(lang, "composer.badge_skill"),
        SlashCommandSource::Extension => i18n::text(lang, "composer.badge_ext"),
        SlashCommandSource::PromptTemplate => i18n::text(lang, "composer.badge_tpl"),
        SlashCommandSource::Workspace => i18n::text(lang, "composer.badge_ws"),
    }
}

fn trigger_key(trigger: &ActiveTrigger) -> String
{
    match trigger {
        ActiveTrigger::Slash { start_byte, query } => format!("/{start_byte}:{query}"),
        ActiveTrigger::Mention { start_byte, query } => format!("@{start_byte}:{query}"),
        ActiveTrigger::Skill { start_byte, query } => format!("${start_byte}:{query}"),
        ActiveTrigger::Reference { start_byte, query } => format!("#{start_byte}:{query}"),
    }
}

impl AkironMuxApp
{
    pub(in crate::ui::timeline::composer) fn build_trigger_popup_rows(&self, text: &str, cursor_byte: usize) -> Option<(String, &'static str, Vec<TriggerRow>)>
    {
        let (trigger, end_byte) = detect_active_trigger_at(text, cursor_byte)?;
        let key = trigger_key(&trigger);
        if self.trigger_dismissed_key.as_deref() == Some(key.as_str()) {
            return None;
        }
        let lang = self.state.language;
        let agent = self.state.selected_composer_agent().unwrap_or(AgentKind::Codex);

        let (title_key, rows): (&'static str, Vec<TriggerRow>) = match trigger {
            ActiveTrigger::Slash { start_byte, query } => {
                let hits = filter_slash_commands(&self.state.slash_commands, &query, lang);
                let rows = hits
                    .into_iter()
                    .map(|cmd| {
                        let disp = i18n::slash_command_display_name(lang, cmd);
                        let raw_hint = if disp != cmd.name { Some(format!("/{}", cmd.name)) } else { None };
                        let icon = if cmd.source == SlashCommandSource::Skill {
                            IconName::Sparkles
                        } else {
                            command_icon_for_name(&cmd.name)
                        };
                        let icon_accent = matches!(cmd.source, SlashCommandSource::Skill | SlashCommandSource::AgentBuiltin | SlashCommandSource::Workspace);
                        TriggerRow {
                            icon,
                            icon_accent,
                            primary: format!("/{disp}"),
                            raw_hint,
                            secondary: i18n::slash_command_description(lang, cmd),
                            badge: Some(slash_source_badge(lang, cmd.source).to_owned()),
                            action: TriggerAction::Slash {
                                start_byte,
                                end_byte,
                                cmd_name: cmd.name.clone(),
                                display_name: disp,
                                source: cmd.source,
                            },
                        }
                    })
                    .collect();
                ("composer.slash_title", rows)
            }
            ActiveTrigger::Mention { start_byte, query } => {
                let files = if self.state.workspace_search_hits.is_empty() {
                    &self.state.workspace_dir_entries
                } else {
                    &self.state.workspace_search_hits
                };
                let cands = build_mention_candidates(files, &self.state.skills, agent, &query, lang);
                let rows = cands
                    .into_iter()
                    .map(|c| {
                        let (token_id, token_label) = match &c.kind {
                            ComposerMentionKind::Skill(name) => (format!("skill:{name}"), name.clone()),
                            ComposerMentionKind::WorkspaceFile(rel) => (format!("file:{rel}"), rel.clone()),
                            ComposerMentionKind::GitDiff => ("git:diff".into(), "git:diff".into()),
                            ComposerMentionKind::GitStaged => ("git:staged".into(), "git:staged".into()),
                            ComposerMentionKind::BrowserPage => ("browser:page".into(), "browser:page".into()),
                            ComposerMentionKind::BrowserErrors => ("browser:errors".into(), "browser:errors".into()),
                            ComposerMentionKind::ThreadRef { thread_id, title } => (format!("thread:{thread_id}"), title.clone()),
                            ComposerMentionKind::PromptTemplate(name) => (format!("prompt:{name}"), name.clone()),
                        };
                        TriggerRow {
                            icon: token_icon_for_id(&token_id),
                            icon_accent: token_id.starts_with("skill:"),
                            primary: c.label.clone(),
                            raw_hint: None,
                            secondary: c.subtitle,
                            badge: None,
                            action: TriggerAction::InlineReference {
                                start_byte,
                                end_byte,
                                token_id,
                                token_text: c.label,
                                token_label,
                                mention_kind: c.kind,
                            },
                        }
                    })
                    .collect();
                ("composer.mention_title", rows)
            }
            ActiveTrigger::Skill { start_byte, query } => {
                let hits = build_skill_trigger_candidates(&self.state.skills, agent, &query);
                let rows = hits
                    .into_iter()
                    .map(|sk| {
                        let token_text = format!("${}", sk.name);
                        TriggerRow {
                            icon: IconName::Sparkles,
                            icon_accent: true,
                            primary: sk.name.clone(),
                            raw_hint: Some(token_text.clone()),
                            secondary: if sk.description.is_empty() { sk.path.clone() } else { sk.description.clone() },
                            badge: Some(i18n::text(lang, "composer.badge_skill").to_owned()),
                            action: TriggerAction::InlineReference {
                                start_byte,
                                end_byte,
                                token_id: format!("skill:{}", sk.name),
                                token_text,
                                token_label: sk.name.clone(),
                                mention_kind: ComposerMentionKind::Skill(sk.name.clone()),
                            },
                        }
                    })
                    .collect();
                ("composer.skill_title", rows)
            }
            ActiveTrigger::Reference { start_byte, query } => {
                let active_tid = self.state.active_thread.as_ref().map(|t| t.summary.id.as_str());
                let cands = build_reference_candidates(&self.state.threads, &self.state.slash_commands, &self.state.enabled_agents, active_tid, &query);
                let rows = cands
                    .into_iter()
                    .map(|c| {
                        let (token_id, token_label) = match &c.kind {
                            ComposerMentionKind::ThreadRef { thread_id, title } => (format!("thread:{thread_id}"), title.clone()),
                            ComposerMentionKind::PromptTemplate(name) => (format!("prompt:{name}"), name.clone()),
                            _ => (format!("ref:{}", c.label), c.label.clone()),
                        };
                        TriggerRow {
                            icon: token_icon_for_id(&token_id),
                            icon_accent: false,
                            primary: c.label.clone(),
                            raw_hint: None,
                            secondary: c.subtitle,
                            badge: None,
                            action: TriggerAction::InlineReference {
                                start_byte,
                                end_byte,
                                token_id,
                                token_text: c.label,
                                token_label,
                                mention_kind: c.kind,
                            },
                        }
                    })
                    .collect();
                ("composer.ref_title", rows)
            }
        };

        if rows.is_empty() {
            None
        } else {
            Some((key, title_key, rows))
        }
    }

    /// Keeps default pre-selection clamped to index 0 whenever the active trigger token changes (`D4`, `5`).
    pub(in crate::ui) fn sync_trigger_selection_for_text(&mut self, text: &str, cursor: usize)
    {
        match detect_active_trigger_at(text, cursor.min(text.len())) {
            Some((trig, _)) => {
                let key = trigger_key(&trig);
                if self.trigger_last_key != key {
                    self.trigger_last_key = key;
                    self.trigger_dismissed_key = None;
                    self.trigger_selected_index = 0;
                }
            }
            None => {
                self.trigger_last_key.clear();
                self.trigger_dismissed_key = None;
                self.trigger_selected_index = 0;
            }
        }
    }

    pub(in crate::ui::timeline::composer) fn apply_trigger_action(&mut self, action: TriggerAction, window: &mut Window, cx: &mut Context<Self>)
    {
        match action {
            TriggerAction::Slash {
                start_byte,
                end_byte,
                cmd_name,
                display_name,
                source,
            } => {
                // Skills and built-in/workspace commands both embed inline right at the cursor
                // as styled atomic capsules (`#2`, `5`, `#14`), while keeping canonical `/cmd`
                // or `$skill` as the underlying submitted text.
                let (token, fallback_text) = if source == SlashCommandSource::Skill {
                    let clean_name = cmd_name.strip_prefix("skill:").unwrap_or(&cmd_name).to_owned();
                    let raw = format!("${clean_name}");
                    (InlineToken::new(format!("skill:{clean_name}"), raw.clone()).with_label(clean_name), raw)
                } else {
                    let raw = format!("/{cmd_name}");
                    let label = format!("/{display_name}");
                    (InlineToken::new(format!("cmd:{cmd_name}"), raw.clone()).with_label(label), raw)
                };
                let mut inserted = false;
                self.composer_input.update(cx, |inp, cx| {
                    if inp.replace_range_with_token(start_byte..end_byte, token, window, cx).is_ok() {
                        inp.insert(" ", window, cx);
                        inserted = true;
                    }
                    inp.focus(window, cx);
                });
                if !inserted {
                    let val = self.composer_input.read(cx).value().to_string();
                    let mut safe_end = end_byte.min(val.len());
                    while safe_end > 0 && !val.is_char_boundary(safe_end) {
                        safe_end -= 1;
                    }
                    let mut safe_start = start_byte.min(safe_end);
                    while safe_start > 0 && !val.is_char_boundary(safe_start) {
                        safe_start -= 1;
                    }
                    let tail = &val[safe_end..];
                    let replaced = format!("{}{tail}", replace_trigger_token(&val[..safe_end], safe_start, &format!("{fallback_text} ")));
                    self.composer_input.update(cx, |i, cx| {
                        i.set_value(replaced, window, cx);
                        i.focus(window, cx);
                    });
                }
                self.trigger_selected_index = 0;
                self.trigger_last_key.clear();
                self.trigger_dismissed_key = None;
                // Strictly complete into the composer input (identical for Tab, Enter, and mouse click)
                // without auto-sending so users can review or append arguments before pressing Enter again (`#5`).
                cx.notify();
            }
            TriggerAction::InlineReference {
                start_byte,
                end_byte,
                token_id,
                token_text,
                token_label,
                mention_kind,
            } => {
                // Always insert atomic inline capsule right at the typed position (`#14` decoupled from plain_text_editor).
                let mut inserted_inline = false;
                let token = InlineToken::new(token_id.clone(), token_text.clone()).with_label(token_label);
                self.composer_input.update(cx, |inp, cx| {
                    if inp.replace_range_with_token(start_byte..end_byte, token, window, cx).is_ok() {
                        inp.insert(" ", window, cx);
                        inserted_inline = true;
                    }
                    inp.focus(window, cx);
                });
                if !inserted_inline {
                    let val = self.composer_input.read(cx).value().to_string();
                    let replaced = replace_trigger_token(&val, start_byte, &format!("{token_text} "));
                    self.composer_input.update(cx, |i, cx| {
                        i.set_value(replaced, window, cx);
                        i.focus(window, cx);
                    });
                }
                // Keep structured context chip ONLY for git/browser context attachments that expand into prompt preamble;
                // skills & inline files live cleanly inside the inline token flow!
                if matches!(
                    mention_kind,
                    ComposerMentionKind::GitDiff | ComposerMentionKind::GitStaged | ComposerMentionKind::BrowserPage | ComposerMentionKind::BrowserErrors
                ) {
                    self.state.add_composer_mention(ComposerMentionChip {
                        id: token_id,
                        label: token_text,
                        kind: mention_kind,
                    });
                }
                self.trigger_selected_index = 0;
                self.trigger_last_key.clear();
                self.trigger_dismissed_key = None;
                cx.notify();
            }
        }
    }

    /// Accepts the currently highlighted trigger popup entry when pressing `Tab` or `Enter` (`5`).
    pub(in crate::ui) fn try_accept_active_trigger_item(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        let (text, cursor) = self.current_composer_text_and_cursor(cx);
        let Some((_, _, rows)) = self.build_trigger_popup_rows(&text, cursor) else {
            return false;
        };
        let idx = self.trigger_selected_index.min(rows.len().saturating_sub(1));
        if let Some(row) = rows.into_iter().nth(idx) {
            self.apply_trigger_action(row.action, window, cx);
            return true;
        }
        false
    }

    pub(in crate::ui) fn step_trigger_selection(&mut self, delta: isize, cx: &mut Context<Self>) -> bool
    {
        let (text, cursor) = self.current_composer_text_and_cursor(cx);
        let Some((_, _, rows)) = self.build_trigger_popup_rows(&text, cursor) else {
            return false;
        };
        let count = rows.len();
        if count == 0 {
            return false;
        }
        let cur = self.trigger_selected_index.min(count - 1);
        self.trigger_selected_index = if delta < 0 {
            if cur == 0 {
                count - 1
            } else {
                cur - 1
            }
        } else {
            (cur + 1) % count
        };
        cx.notify();
        true
    }

    pub(in crate::ui) fn dismiss_active_trigger(&mut self, cx: &mut Context<Self>) -> bool
    {
        let (text, cursor) = self.current_composer_text_and_cursor(cx);
        let Some((key, _, _)) = self.build_trigger_popup_rows(&text, cursor) else {
            return false;
        };
        self.trigger_dismissed_key = Some(key);
        cx.notify();
        true
    }

    pub(in crate::ui) fn handle_composer_trigger_keydown(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>)
    {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if key == "tab" && !mods.shift && !mods.control && !mods.platform && self.try_accept_active_trigger_item(window, cx) {
            cx.stop_propagation();
            return;
        }
        // `Alt+Up` always recalls the latest unconsumed queued follow-up (matching Codex CLI / Pi Agent).
        if key == "up" && mods.alt && !mods.shift && !mods.control && !mods.platform && self.try_recall_queued_turn_on_up(true, window, cx) {
            cx.stop_propagation();
            return;
        }
        // `Alt+M` immediately steers/sends message during an active turn (matching Antigravity/Codex/Pi, `#10`).
        if key.eq_ignore_ascii_case("m") && mods.alt && !mods.shift && !mods.control && !mods.platform {
            if !self.composer_input.read(cx).value().trim().is_empty() {
                self.submit_composer_from_ui_with_mode(true, window, cx);
                cx.stop_propagation();
                return;
            }
            if self.state.active_thread.as_ref().is_some_and(|t| !t.queued_turns.is_empty()) {
                let _ = self.state.send_queued_turn_now(false, None);
                cx.notify();
                cx.stop_propagation();
                return;
            }
        }
        // `#11`: Support Alt+Enter newline (matching CLI) and Ctrl+Enter newline when configured.
        let is_enter = key == "enter" || key == "return";
        if is_enter {
            let alt_newline = mods.alt && !mods.control && !mods.platform;
            let ctrl_newline = self.state.preferences.send_shortcut == crate::preferences::SendShortcutMode::CtrlEnterNewline && (mods.control || mods.platform) && !mods.alt;
            if alt_newline || ctrl_newline {
                self.composer_input.update(cx, |inp, cx| inp.insert("\n", window, cx));
                cx.stop_propagation();
            }
        }
    }
}
