//! Smooth 60 FPS character-by-character streaming pacer for live Agent responses.
//!
//! Keeps `Thread.turns` 100% authoritative (so copy, save, search, and completion always see
//! full received text) while pacing bursty incoming chunks (such as `agy acp`'s 100–160 char
//! updates) smoothly along UTF-8 character boundaries at 60 FPS like ChatGPT / Codex web UI.

use std::collections::HashMap;

use akmux_protocol::{CanonicalTimelineItem, Turn, TurnId, TurnStatus};

use crate::i18n::Language;
use crate::preferences::ActivityDisplayMode;
use crate::timeline_model::{build_thread_display_blocks, TimelineDisplayBlock};

#[derive(Default)]
pub struct StreamingRevealState
{
    thread_id: Option<String>,
    per_thread: HashMap<String, HashMap<(TurnId, String), usize>>,
    has_lagging: bool,
}

impl StreamingRevealState
{
    pub fn reset(&mut self)
    {
        self.thread_id = None;
        self.per_thread.clear();
        self.has_lagging = false;
    }

    /// Leaves the currently viewed thread (e.g. entering New Thread Draft) without discarding
    /// previously revealed offsets for background threads so returning never replays them.
    pub fn deactivate(&mut self)
    {
        self.thread_id = None;
        self.has_lagging = false;
    }

    pub fn active_thread_id(&self) -> Option<&str>
    {
        self.thread_id.as_deref()
    }

    pub fn has_pending(&self) -> bool
    {
        self.has_lagging
    }

    /// Marks all currently loaded text in `thread_id`'s active turn as already revealed so
    /// switching into a thread never replays historical or already-rendered streaming content;
    /// only fresh deltas arriving after this point will stream smoothly.
    pub fn snap_to_thread(&mut self, thread_id: &str, turns: &[Turn])
    {
        self.thread_id = Some(thread_id.to_owned());
        self.has_lagging = false;
        let Some(last_turn) = turns.last().filter(|t| matches!(t.status, TurnStatus::Running | TurnStatus::WaitingApproval)) else {
            self.per_thread.remove(thread_id);
            return;
        };
        if self.per_thread.len() > 64 && !self.per_thread.contains_key(thread_id) {
            self.per_thread.clear();
        }
        let map = self.per_thread.entry(thread_id.to_owned()).or_default();
        let mut active_keys = Vec::new();
        for item in &last_turn.items {
            let (item_id, full_text) = match item {
                CanonicalTimelineItem::AssistantMarkdown { id, markdown } => (id, markdown.as_str()),
                CanonicalTimelineItem::Reasoning { id, content_markdown, .. } => (id, content_markdown.as_str()),
                _ => continue,
            };
            if full_text.is_empty() {
                continue;
            }
            let key = (last_turn.id.clone(), item_id.clone());
            active_keys.push(key.clone());
            map.insert(key, full_text.len());
        }
        map.retain(|k, _| active_keys.contains(k));
    }

    /// Returns a compact signature of current revealed lengths for the active thread so timeline
    /// cache invalidates on every smooth frame advancement.
    pub fn signature(&self) -> u64
    {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.thread_id.hash(&mut h);
        if let Some(map) = self.thread_id.as_deref().and_then(|id| self.per_thread.get(id)) {
            map.len().hash(&mut h);
            let mut pairs: Vec<(&str, &str, usize)> = map.iter().map(|((tid, iid), &len)| (tid.as_str(), iid.as_str(), len)).collect();
            pairs.sort_unstable();
            for p in pairs {
                p.hash(&mut h);
            }
        }
        h.finish()
    }

    /// Advances smooth character reveal by one 16ms frame for the active thread's running turn.
    /// Returns `true` when any visible slice changed (requiring repaint + optional auto-scroll).
    pub fn step_for_thread(&mut self, thread_id: &str, turns: &[Turn], reduce_motion: bool) -> bool
    {
        let mut changed = false;
        let switched_from_other = self.thread_id.as_deref().is_some_and(|prev| prev != thread_id);
        let returning_known = self.thread_id.is_none() && self.per_thread.contains_key(thread_id);
        if switched_from_other || returning_known {
            // Switching between threads or returning to an already-seen thread must snap existing
            // text immediately instead of replaying from byte 0 (`#21`).
            self.snap_to_thread(thread_id, turns);
            return false;
        }
        if self.thread_id.as_deref() != Some(thread_id) {
            self.thread_id = Some(thread_id.to_owned());
        }
        if reduce_motion {
            self.has_lagging = false;
            if self.per_thread.remove(thread_id).is_some_and(|m| !m.is_empty()) {
                return true;
            }
            return changed;
        }
        let Some(last_turn) = turns.last() else {
            self.has_lagging = false;
            if self.per_thread.remove(thread_id).is_some_and(|m| !m.is_empty()) {
                return true;
            }
            return changed;
        };
        // Keep revealed offsets across `WaitingApproval` so resuming the turn after an approval
        // never replays already-shown text from byte 0 (`#1`). Clear only on terminal/non-active states.
        if !matches!(last_turn.status, TurnStatus::Running | TurnStatus::WaitingApproval) {
            self.has_lagging = false;
            if self.per_thread.remove(thread_id).is_some_and(|m| !m.is_empty()) {
                return true;
            }
            return changed;
        }

        if self.per_thread.len() > 64 && !self.per_thread.contains_key(thread_id) {
            self.per_thread.clear();
        }
        let revealed_bytes = self.per_thread.entry(thread_id.to_owned()).or_default();
        let mut active_keys = Vec::new();
        let mut any_lagging = false;

        for item in &last_turn.items {
            let (item_id, full_text) = match item {
                CanonicalTimelineItem::AssistantMarkdown { id, markdown } => (id, markdown.as_str()),
                CanonicalTimelineItem::Reasoning { id, content_markdown, .. } => (id, content_markdown.as_str()),
                _ => continue,
            };
            let target_len = full_text.len();
            if target_len == 0 {
                continue;
            }
            let key = (last_turn.id.clone(), item_id.clone());
            active_keys.push(key.clone());

            let cur = *revealed_bytes.get(&key).unwrap_or(&0);
            if cur >= target_len {
                if cur > target_len {
                    revealed_bytes.insert(key, target_len);
                    changed = true;
                }
                continue;
            }

            let cur_safe = floor_char_boundary(full_text, cur);
            let remaining = &full_text[cur_safe..];
            let rem_chars = remaining.chars().count();
            // Adaptive pacing: crisp 3 chars/frame for small tails, faster catch-up on large bursts
            // so 150-char ACP bursts glide smoothly across ~250ms while huge code dumps stay snappy.
            let step_chars = if rem_chars <= 24 {
                3
            } else if rem_chars <= 180 {
                rem_chars.div_ceil(10).max(4)
            } else {
                rem_chars.div_ceil(6).max(18)
            };
            let next_byte = advance_chars_byte(full_text, cur_safe, step_chars);
            revealed_bytes.insert(key, next_byte);
            if next_byte < target_len {
                any_lagging = true;
            }
            if next_byte != cur {
                changed = true;
            }
        }

        let before_len = revealed_bytes.len();
        revealed_bytes.retain(|k, _| active_keys.contains(k));
        if revealed_bytes.len() != before_len {
            changed = true;
        }
        self.has_lagging = any_lagging;
        changed
    }

    /// Builds timeline display blocks, slicing only actively lagging streaming items in the
    /// active tail turn so historical turns incur zero extra cloning.
    pub fn build_display_blocks(&self, turns: &[Turn], mode: ActivityDisplayMode, lang: Language) -> Vec<TimelineDisplayBlock>
    {
        let Some(revealed_bytes) = self.thread_id.as_deref().and_then(|id| self.per_thread.get(id)).filter(|m| !m.is_empty()) else {
            return build_thread_display_blocks(turns, mode, lang);
        };
        let Some(last) = turns.last() else {
            return Vec::new();
        };
        if !matches!(last.status, TurnStatus::Running | TurnStatus::WaitingApproval) {
            return build_thread_display_blocks(turns, mode, lang);
        }
        let mut adjusted_last = last.clone();
        let mut any_sliced = false;
        for item in &mut adjusted_last.items {
            match item {
                CanonicalTimelineItem::AssistantMarkdown { id, markdown } => {
                    if let Some(&lim) = revealed_bytes.get(&(adjusted_last.id.clone(), id.clone())) {
                        if lim < markdown.len() {
                            let safe = floor_char_boundary(markdown, lim);
                            markdown.truncate(safe);
                            any_sliced = true;
                        }
                    }
                }
                CanonicalTimelineItem::Reasoning { id, content_markdown, .. } => {
                    if let Some(&lim) = revealed_bytes.get(&(adjusted_last.id.clone(), id.clone())) {
                        if lim < content_markdown.len() {
                            let safe = floor_char_boundary(content_markdown, lim);
                            content_markdown.truncate(safe);
                            any_sliced = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if !any_sliced {
            return build_thread_display_blocks(turns, mode, lang);
        }
        let mut out = build_thread_display_blocks(&turns[..turns.len() - 1], mode, lang);
        out.extend(build_thread_display_blocks(&[adjusted_last], mode, lang));
        out
    }
}

fn floor_char_boundary(s: &str, idx: usize) -> usize
{
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn advance_chars_byte(s: &str, start_byte: usize, count: usize) -> usize
{
    let mut byte = start_byte;
    for (n, ch) in s[start_byte..].chars().enumerate() {
        if n >= count {
            break;
        }
        byte += ch.len_utf8();
    }
    byte
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn paces_bursty_utf8_chunks_smoothly_and_flushes_on_completion()
    {
        let mut reveal = StreamingRevealState::default();
        let mut turn = Turn {
            id: "t1".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Running,
            started_at: "2026-12-28T11:00:00Z".into(),
            completed_at: None,
            items: vec![CanonicalTimelineItem::AssistantMarkdown {
                id: "m1".into(),
                markdown: "这是一段模拟逐字流式输出的中文回复，用来验证 60 FPS 平滑展示效果。".repeat(3),
            }],
            error: None,
        };
        let full_len = match &turn.items[0] {
            CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => markdown.len(),
            _ => unreachable!(),
        };

        // First tick advances smoothly without dumping the entire 3x burst in 1 frame.
        assert!(reveal.step_for_thread("thr-1", std::slice::from_ref(&turn), false));
        let blocks = reveal.build_display_blocks(std::slice::from_ref(&turn), ActivityDisplayMode::default(), Language::ZhCn);
        let first_visible = match &blocks[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert!(first_visible > 0 && first_visible < full_len);

        // Keep stepping until fully revealed.
        let mut steps = 1;
        while reveal.step_for_thread("thr-1", std::slice::from_ref(&turn), false) {
            steps += 1;
            assert!(steps < 60, "reveal must converge quickly");
        }
        let done_blocks = reveal.build_display_blocks(std::slice::from_ref(&turn), ActivityDisplayMode::default(), Language::ZhCn);
        let done_len = match &done_blocks[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(done_len, full_len);

        // Completing a turn mid-reveal flushes immediately to 100%.
        let mut reveal2 = StreamingRevealState::default();
        assert!(reveal2.step_for_thread("thr-1", std::slice::from_ref(&turn), false));
        turn.status = TurnStatus::Completed;
        assert!(reveal2.step_for_thread("thr-1", std::slice::from_ref(&turn), false));
        assert!(!reveal2.has_pending());
    }

    #[test]
    fn approval_pause_and_resume_never_replays_already_revealed_text()
    {
        let mut reveal = StreamingRevealState::default();
        let initial = "前半段已经流式输出完成的分析内容。".repeat(2);
        let initial_len = initial.len();
        let mut turn = Turn {
            id: "t-apr".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Running,
            started_at: "2026-12-29T00:00:00Z".into(),
            completed_at: None,
            items: vec![CanonicalTimelineItem::AssistantMarkdown {
                id: "m1".into(),
                markdown: initial.clone(),
            }],
            error: None,
        };

        // Stream initial content to 100%.
        while reveal.step_for_thread("thr-1", std::slice::from_ref(&turn), false) {}
        assert!(!reveal.has_pending());

        // Turn pauses on tool approval (`WaitingApproval`): revealed state MUST stay intact.
        turn.status = TurnStatus::WaitingApproval;
        assert!(!reveal.step_for_thread("thr-1", std::slice::from_ref(&turn), false));
        assert!(!reveal.has_pending());

        // User approves and turn resumes (`Running`) with new text appended + a second block.
        turn.status = TurnStatus::Running;
        if let CanonicalTimelineItem::AssistantMarkdown { markdown, .. } = &mut turn.items[0] {
            markdown.push_str("审批通过后新追加的后续输出内容。".repeat(2).as_str());
        }
        turn.items.push(CanonicalTimelineItem::AssistantMarkdown {
            id: "m2".into(),
            markdown: "第二段审批后新生成的回复。".repeat(2),
        });

        assert!(reveal.step_for_thread("thr-1", std::slice::from_ref(&turn), false));
        let blocks = reveal.build_display_blocks(std::slice::from_ref(&turn), ActivityDisplayMode::default(), Language::ZhCn);
        let first_len = match &blocks[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert!(
            first_len > initial_len,
            "already-revealed prefix ({initial_len} bytes) must NEVER restart from 0 after approval; got {first_len}"
        );
    }

    #[test]
    fn switching_threads_never_replays_already_rendered_streaming_output()
    {
        let mut reveal = StreamingRevealState::default();
        let text_a = "会话 A 已经流式输出完毕的一段长回复内容。".repeat(3);
        let text_b = "会话 B 在后台运行中已经收到的一段输出内容。".repeat(3);
        let mut turn_a = Turn {
            id: "ta1".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Running,
            started_at: "2026-12-30T10:00:00Z".into(),
            completed_at: None,
            items: vec![CanonicalTimelineItem::AssistantMarkdown {
                id: "ma1".into(),
                markdown: text_a.clone(),
            }],
            error: None,
        };
        let mut turn_b = Turn {
            id: "tb1".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Running,
            started_at: "2026-12-30T10:00:01Z".into(),
            completed_at: None,
            items: vec![CanonicalTimelineItem::AssistantMarkdown {
                id: "mb1".into(),
                markdown: text_b.clone(),
            }],
            error: None,
        };

        // Stream Thread A to 100%.
        while reveal.step_for_thread("thr-a", std::slice::from_ref(&turn_a), false) {}
        assert!(!reveal.has_pending());

        // Switch to Thread B (which already has output): snaps immediately, never replays from 0!
        assert!(!reveal.step_for_thread("thr-b", std::slice::from_ref(&turn_b), false));
        assert!(!reveal.has_pending());
        let blocks_b = reveal.build_display_blocks(std::slice::from_ref(&turn_b), ActivityDisplayMode::default(), Language::ZhCn);
        let len_b = match &blocks_b[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(len_b, text_b.len());

        // Only NEW delta arriving on Thread B after switch animates smoothly.
        if let CanonicalTimelineItem::AssistantMarkdown { markdown, .. } = &mut turn_b.items[0] {
            markdown.push_str("后续新到达的增量流式片段。".repeat(2).as_str());
        }
        assert!(reveal.step_for_thread("thr-b", std::slice::from_ref(&turn_b), false));
        let blocks_b2 = reveal.build_display_blocks(std::slice::from_ref(&turn_b), ActivityDisplayMode::default(), Language::ZhCn);
        let len_b2 = match &blocks_b2[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert!(len_b2 > text_b.len(), "existing prefix must never rewind");

        // Leave to New Draft (`deactivate`) and switch back to Thread A: MUST NOT replay!
        reveal.deactivate();
        assert!(!reveal.step_for_thread("thr-a", std::slice::from_ref(&turn_a), false));
        assert!(!reveal.has_pending());
        let blocks_a = reveal.build_display_blocks(std::slice::from_ref(&turn_a), ActivityDisplayMode::default(), Language::ZhCn);
        let len_a = match &blocks_a[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(len_a, text_a.len());

        // Verify a fresh delta on Thread A after returning starts from text_a.len(), not 0.
        if let CanonicalTimelineItem::AssistantMarkdown { markdown, .. } = &mut turn_a.items[0] {
            markdown.push_str("切回后新产生的流式补充内容。".repeat(2).as_str());
        }
        assert!(reveal.step_for_thread("thr-a", std::slice::from_ref(&turn_a), false));
        let blocks_a2 = reveal.build_display_blocks(std::slice::from_ref(&turn_a), ActivityDisplayMode::default(), Language::ZhCn);
        let len_a2 = match &blocks_a2[0] {
            TimelineDisplayBlock::AssistantMarkdown { markdown, .. } => markdown.len(),
            other => panic!("unexpected {other:?}"),
        };
        assert!(len_a2 > text_a.len());
    }
}
