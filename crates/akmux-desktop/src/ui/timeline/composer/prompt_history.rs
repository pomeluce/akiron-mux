//! Empty-composer Up/Down prompt history navigation (`#4`).
//!
//! Matches mainstream terminal & agent desktop ergonomics:
//! - When the composer is empty and no popup/approval/queued-recall takes priority, `↑` steps
//!   backward through sent prompts (current thread first, falling back to recent session prompts).
//! - While browsing history (`cursor.is_some()` and text unchanged), `↑` / `↓` continue stepping
//!   cleanly across even multi-line historical prompts; stepping `↓` past the newest entry
//!   restores the empty draft and exits browsing mode.
//! - Typing or modifying any text immediately exits browsing mode so normal multi-line cursor
//!   movement is never hijacked.

use akmux_protocol::{CanonicalTimelineItem, Turn};
use gpui_kit::*;

use super::queued_bar::end_lsp_position;
use crate::ui::AkironMuxApp;

const MAX_SESSION_HISTORY: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HistoryStep
{
    NotHandled,
    AtBoundary,
    Loaded(String),
}

#[derive(Default, Debug, Clone)]
pub(crate) struct ComposerHistoryNavigator
{
    session_prompts: Vec<String>,
    cursor: Option<usize>,
    saved_draft: String,
    last_loaded_text: Option<String>,
}

impl ComposerHistoryNavigator
{
    pub(crate) fn record_submitted(&mut self, text: &str)
    {
        let trimmed = text.trim();
        if !trimmed.is_empty() && self.session_prompts.last().map(String::as_str) != Some(trimmed) {
            self.session_prompts.push(trimmed.to_owned());
            if self.session_prompts.len() > MAX_SESSION_HISTORY {
                let overflow = self.session_prompts.len() - MAX_SESSION_HISTORY;
                self.session_prompts.drain(0..overflow);
            }
        }
        self.reset_browsing();
    }

    pub(crate) fn reset_browsing(&mut self)
    {
        self.cursor = None;
        self.saved_draft.clear();
        self.last_loaded_text = None;
    }

    pub(crate) fn on_text_changed(&mut self, updated_text: &str)
    {
        if self.cursor.is_some() && self.last_loaded_text.as_deref() != Some(updated_text) {
            self.reset_browsing();
        }
    }

    pub(crate) fn collect_entries(&self, turns: Option<&[Turn]>) -> Vec<String>
    {
        let mut entries = Vec::new();
        if let Some(turns) = turns {
            for turn in turns {
                for item in &turn.items {
                    if let CanonicalTimelineItem::UserMessage { text, .. } = item {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() && entries.last().map(String::as_str) != Some(trimmed) {
                            entries.push(trimmed.to_owned());
                        }
                    }
                }
            }
        }
        if entries.is_empty() {
            return self.session_prompts.clone();
        }
        entries
    }

    pub(crate) fn step(&mut self, delta: isize, current_text: &str, entries: &[String]) -> HistoryStep
    {
        if entries.is_empty() {
            return HistoryStep::NotHandled;
        }
        let browsing_unchanged = self.cursor.is_some() && self.last_loaded_text.as_deref() == Some(current_text);
        if delta < 0 {
            if !browsing_unchanged && !current_text.is_empty() {
                return HistoryStep::NotHandled;
            }
            let next_idx = match self.cursor {
                None => {
                    self.saved_draft = current_text.to_owned();
                    entries.len() - 1
                }
                Some(0) => return HistoryStep::AtBoundary,
                Some(idx) => idx.saturating_sub(1).min(entries.len() - 1),
            };
            let loaded = entries[next_idx].clone();
            self.cursor = Some(next_idx);
            self.last_loaded_text = Some(loaded.clone());
            HistoryStep::Loaded(loaded)
        } else {
            if !browsing_unchanged {
                return HistoryStep::NotHandled;
            }
            let cur = self.cursor.unwrap_or(0);
            if cur + 1 < entries.len() {
                let next_idx = cur + 1;
                let loaded = entries[next_idx].clone();
                self.cursor = Some(next_idx);
                self.last_loaded_text = Some(loaded.clone());
                HistoryStep::Loaded(loaded)
            } else {
                let restored = std::mem::take(&mut self.saved_draft);
                self.cursor = None;
                self.last_loaded_text = None;
                HistoryStep::Loaded(restored)
            }
        }
    }
}

impl AkironMuxApp
{
    /// Navigates historical inputs via `↑` (when composer is empty or actively browsing) and `↓`
    /// (while browsing back toward the empty draft).
    pub(in crate::ui) fn try_step_composer_history(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        let current_text = self.composer_input.read(cx).value().to_string();
        let entries = self.composer_history.collect_entries(self.state.active_thread.as_ref().map(|t| t.turns.as_slice()));
        match self.composer_history.step(delta, &current_text, &entries) {
            HistoryStep::NotHandled => false,
            HistoryStep::AtBoundary => true,
            HistoryStep::Loaded(text) => {
                let end_pos = end_lsp_position(&text);
                let val_for_input = text.clone();
                self.composer_input.update(cx, |inp, cx| {
                    inp.set_value(val_for_input, window, cx);
                    inp.set_cursor_position(end_pos, window, cx);
                });
                self.state.save_composer_text(text.clone());
                self.sync_trigger_selection_for_text(&text, text.len());
                cx.notify();
                true
            }
        }
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::{CanonicalTimelineItem, Turn, TurnStatus};

    use super::{ComposerHistoryNavigator, HistoryStep};

    fn make_turn(id: &str, text: &str) -> Turn
    {
        Turn {
            id: id.into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: "2026-12-29T00:00:00Z".into(),
            completed_at: Some("2026-12-29T00:00:01Z".into()),
            items: vec![CanonicalTimelineItem::UserMessage {
                id: format!("u-{id}"),
                text: text.into(),
                attachments: vec![],
                browser_annotations: vec![],
            }],
            error: None,
        }
    }

    #[test]
    fn empty_composer_cycles_history_up_and_down_and_exits_on_edit()
    {
        let mut nav = ComposerHistoryNavigator::default();
        let turns = vec![
            make_turn("t1", "first prompt"),
            make_turn("t2", "second\nmultiline prompt"),
            make_turn("t3", "third prompt"),
        ];
        let entries = nav.collect_entries(Some(&turns));
        assert_eq!(entries, vec!["first prompt", "second\nmultiline prompt", "third prompt"]);

        // Non-empty unsent draft must NOT be hijacked by Up.
        assert_eq!(nav.step(-1, "typing something", &entries), HistoryStep::NotHandled);

        // Empty composer walks newest -> older -> oldest -> boundary.
        assert_eq!(nav.step(-1, "", &entries), HistoryStep::Loaded("third prompt".into()));
        assert_eq!(nav.step(-1, "third prompt", &entries), HistoryStep::Loaded("second\nmultiline prompt".into()));
        assert_eq!(nav.step(-1, "second\nmultiline prompt", &entries), HistoryStep::Loaded("first prompt".into()));
        assert_eq!(nav.step(-1, "first prompt", &entries), HistoryStep::AtBoundary);

        // Down walks forward and restores empty draft past newest.
        assert_eq!(nav.step(1, "first prompt", &entries), HistoryStep::Loaded("second\nmultiline prompt".into()));
        assert_eq!(nav.step(1, "second\nmultiline prompt", &entries), HistoryStep::Loaded("third prompt".into()));
        assert_eq!(nav.step(1, "third prompt", &entries), HistoryStep::Loaded(String::new()));
        assert_eq!(nav.step(1, "", &entries), HistoryStep::NotHandled);

        // User editing recalled prompt immediately exits history browsing.
        assert_eq!(nav.step(-1, "", &entries), HistoryStep::Loaded("third prompt".into()));
        nav.on_text_changed("third prompt edited");
        assert_eq!(nav.step(-1, "third prompt edited", &entries), HistoryStep::NotHandled);
        assert_eq!(nav.step(1, "third prompt edited", &entries), HistoryStep::NotHandled);
    }

    #[test]
    fn blank_draft_falls_back_to_session_history_and_deduplicates_consecutive()
    {
        let mut nav = ComposerHistoryNavigator::default();
        nav.record_submitted("hello");
        nav.record_submitted("hello");
        nav.record_submitted("follow up");

        let entries = nav.collect_entries(None);
        assert_eq!(entries, vec!["hello", "follow up"]);
        assert_eq!(nav.step(-1, "", &entries), HistoryStep::Loaded("follow up".into()));
    }
}
