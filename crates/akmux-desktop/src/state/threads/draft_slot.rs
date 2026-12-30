//! Unified Composer Draft module (`A1`): hides the `active_thread` vs `new_thread_draft`
//! dual-track storage behind one small, testable interface on `WorkspaceState`.
//!
//! Callers in UI and state modules never branch on `self.active_thread` to read/mutate draft
//! text, mentions, attachments, or browser annotations, and payload transfer/rollback during
//! lazy thread creation stays atomic in one place.

use akmux_protocol::*;

use crate::composer_triggers::ComposerMentionChip;
use crate::state::WorkspaceState;

impl WorkspaceState
{
    pub fn save_composer_text(&mut self, text: String)
    {
        if let Some(active) = &self.active_thread {
            self.drafts.entry(active.summary.id.clone()).or_default().text = text;
        } else {
            self.new_thread_draft.text = text;
        }
    }

    pub fn current_composer_text(&self) -> String
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.text.clone()).unwrap_or_default()
        } else {
            self.new_thread_draft.text.clone()
        }
    }

    pub fn current_mentions(&self) -> &[ComposerMentionChip]
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.mentions.as_slice()).unwrap_or(&[])
        } else {
            &self.new_thread_draft.mentions
        }
    }

    pub fn add_composer_mention(&mut self, chip: ComposerMentionChip)
    {
        let list = if let Some(active) = &self.active_thread {
            &mut self.drafts.entry(active.summary.id.clone()).or_default().mentions
        } else {
            &mut self.new_thread_draft.mentions
        };
        if !list.iter().any(|c| c.kind == chip.kind) {
            list.push(chip);
        }
    }

    pub fn remove_composer_mention(&mut self, chip_id: &str)
    {
        if let Some(active) = &self.active_thread {
            if let Some(d) = self.drafts.get_mut(&active.summary.id) {
                d.mentions.retain(|c| c.id != chip_id);
            }
        } else {
            self.new_thread_draft.mentions.retain(|c| c.id != chip_id);
        }
    }

    pub fn current_attachments(&self) -> &[AttachmentRef]
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.attachments.as_slice()).unwrap_or(&[])
        } else {
            &self.new_thread_draft.attachments
        }
    }

    pub(super) fn push_composer_attachments(&mut self, items: Vec<AttachmentRef>)
    {
        if items.is_empty() {
            return;
        }
        let list = if let Some(active) = &self.active_thread {
            &mut self.drafts.entry(active.summary.id.clone()).or_default().attachments
        } else {
            &mut self.new_thread_draft.attachments
        };
        list.extend(items);
    }

    pub fn remove_composer_attachment(&mut self, attachment_id: &str)
    {
        if let Some(active) = &self.active_thread {
            if let Some(d) = self.drafts.get_mut(&active.summary.id) {
                d.attachments.retain(|a| a.id != attachment_id);
            }
        } else {
            self.new_thread_draft.attachments.retain(|a| a.id != attachment_id);
        }
    }

    pub fn current_browser_annotations(&self) -> &[BrowserAnnotation]
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.browser_annotations.as_slice()).unwrap_or(&[])
        } else {
            &self.new_thread_draft.browser_annotations
        }
    }

    pub fn push_composer_browser_annotation(&mut self, anno: BrowserAnnotation)
    {
        if let Some(tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
            self.drafts.entry(tid).or_default().browser_annotations.push(anno);
        } else {
            self.new_thread_draft.browser_annotations.push(anno);
        }
    }

    pub fn remove_composer_browser_annotation(&mut self, idx: usize)
    {
        if let Some(active) = &self.active_thread {
            if let Some(d) = self.drafts.get_mut(&active.summary.id) {
                if idx < d.browser_annotations.len() {
                    d.browser_annotations.remove(idx);
                }
            }
        } else if idx < self.new_thread_draft.browser_annotations.len() {
            self.new_thread_draft.browser_annotations.remove(idx);
        }
    }

    /// Single source of truth for whether the active composer has submittable content
    /// (non-blank text, staged/local attachments, or picked browser annotations).
    pub fn can_submit_composer(&self, raw_text: &str) -> bool
    {
        !raw_text.trim().is_empty() || !self.current_attachments().is_empty() || !self.current_browser_annotations().is_empty()
    }

    /// Switches a blank New Thread Draft into Session Space (optionally targeting `group_id`)
    /// and prunes project-only right-sidebar tabs consistently.
    pub fn set_new_draft_session_space(&mut self, group_id: Option<String>)
    {
        self.new_thread_draft.space = ThreadSpace::Session;
        self.new_thread_draft.group_id = group_id;
        self.new_thread_draft.project_id = None;
        self.new_thread_draft.use_worktree = false;
        self.prune_session_disallowed_right_tabs();
    }

    /// Atomically promotes staged mentions, attachments, and browser annotations from
    /// `new_thread_draft` onto the newly materialized thread's draft slot.
    pub(super) fn promote_new_draft_payload_to_thread(&mut self, thread_id: &str)
    {
        let td = self.drafts.entry(thread_id.to_owned()).or_default();
        td.mentions = std::mem::take(&mut self.new_thread_draft.mentions);
        td.attachments = std::mem::take(&mut self.new_thread_draft.attachments);
        td.browser_annotations = std::mem::take(&mut self.new_thread_draft.browser_annotations);
    }

    /// Restores all draft payload fields back onto `new_thread_draft` when the very first turn of
    /// a lazily-created thread fails before a real CLI session starts.
    pub(super) fn rollback_failed_new_thread_draft(&mut self, thread_id: &str)
    {
        if let Some(draft) = self.drafts.remove(thread_id) {
            self.new_thread_draft.text = draft.text;
            self.new_thread_draft.mentions = draft.mentions;
            self.new_thread_draft.attachments = draft.attachments;
            self.new_thread_draft.browser_annotations = draft.browser_annotations;
        }
    }
}

#[cfg(test)]
mod tests
{
    use std::sync::Arc;

    use super::*;
    use crate::client::InMemoryHostAdapter;
    use crate::composer_triggers::ComposerMentionKind;

    #[test]
    fn unified_draft_interface_isolates_new_draft_and_active_thread_and_rolls_back_atomically()
    {
        let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local Host", HostKind::Local));
        let mut state = WorkspaceState::new(client);
        state.enter_new_thread_draft(ThreadSpace::Session, None, None);

        assert!(!state.can_submit_composer("   "));
        state.push_composer_browser_annotation(BrowserAnnotation {
            url: "https://example.test".into(),
            selector: "#submit".into(),
            tag_name: "button".into(),
            text_snippet: "Submit".into(),
            screenshot_ref: None,
            styles: Default::default(),
        });
        assert!(state.can_submit_composer(""));
        assert_eq!(state.current_browser_annotations().len(), 1);

        state.add_composer_mention(ComposerMentionChip {
            id: "git:diff".into(),
            label: "@git:diff".into(),
            kind: ComposerMentionKind::GitDiff,
        });
        state.promote_new_draft_payload_to_thread("thr-temp");
        assert!(state.new_thread_draft.browser_annotations.is_empty());
        assert_eq!(state.drafts["thr-temp"].browser_annotations.len(), 1);
        assert_eq!(state.drafts["thr-temp"].mentions.len(), 1);

        state.rollback_failed_new_thread_draft("thr-temp");
        assert!(!state.drafts.contains_key("thr-temp"));
        assert_eq!(state.current_browser_annotations().len(), 1);
        assert_eq!(state.current_mentions().len(), 1);

        state.remove_composer_browser_annotation(0);
        assert!(state.current_browser_annotations().is_empty());
        assert!(!state.can_submit_composer(""));
    }
}
