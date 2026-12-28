//! Draft state, multi-step answer synchronization, and RPC submission helpers for the
//! floating interactive Question card above the Composer.

use std::collections::HashMap;

use akmux_protocol::*;
use gpui_kit::*;

use crate::i18n;
use crate::timeline_model::find_pending_question_request;
use crate::ui::AkironMuxApp;

#[derive(Clone, Debug, Default)]
pub(crate) struct QuestionCardDraft
{
    pub request_id: String,
    pub active_step: usize,
    pub focused_option_index: usize,
    pub selected_options: HashMap<String, Vec<String>>,
    pub using_other: HashMap<String, bool>,
    pub custom_texts: HashMap<String, String>,
}

impl QuestionCardDraft
{
    pub fn reset_for(&mut self, request_id: String, questions: &[UserQuestionItem])
    {
        self.request_id = request_id;
        self.active_step = 0;
        self.focused_option_index = 0;
        self.selected_options.clear();
        self.using_other.clear();
        self.custom_texts.clear();
        for q in questions {
            if q.options.is_empty() {
                self.using_other.insert(q.id.clone(), true);
            }
            if let Some(pre) = q.prefill.as_deref().filter(|s| !s.is_empty()) {
                self.custom_texts.insert(q.id.clone(), pre.to_owned());
            }
        }
    }

    pub fn step_focused_option(&mut self, delta: isize, option_count: usize) -> bool
    {
        if option_count == 0 {
            return false;
        }
        let cur = self.focused_option_index.min(option_count - 1);
        self.focused_option_index = if delta < 0 {
            if cur == 0 {
                option_count - 1
            } else {
                cur - 1
            }
        } else {
            (cur + 1) % option_count
        };
        true
    }

    pub fn toggle_option(&mut self, question: &UserQuestionItem, label: &str)
    {
        let entry = self.selected_options.entry(question.id.clone()).or_default();
        if question.is_multi_select {
            if let Some(pos) = entry.iter().position(|s| s == label) {
                entry.remove(pos);
            } else {
                entry.push(label.to_owned());
            }
        } else {
            entry.clear();
            entry.push(label.to_owned());
            self.using_other.insert(question.id.clone(), false);
        }
    }

    pub fn activate_other(&mut self, question: &UserQuestionItem)
    {
        if !question.is_multi_select {
            self.selected_options.entry(question.id.clone()).or_default().clear();
        }
        self.using_other.insert(question.id.clone(), true);
    }

    pub fn answers_for(&self, question: &UserQuestionItem) -> Vec<String>
    {
        let mut out = self.selected_options.get(&question.id).cloned().unwrap_or_default();
        let use_other = self.using_other.get(&question.id).copied().unwrap_or(question.options.is_empty());
        if use_other {
            let custom = self.custom_texts.get(&question.id).map(|s| s.trim()).unwrap_or("");
            if !custom.is_empty() && !out.iter().any(|s| s == custom) {
                out.push(custom.to_owned());
            }
        }
        out
    }

    pub fn build_response(&self, questions: &[UserQuestionItem]) -> QuestionResponse
    {
        let answers = questions
            .iter()
            .map(|q| QuestionAnswerEntry {
                question_id: q.id.clone(),
                answers: self.answers_for(q),
            })
            .collect();
        QuestionResponse { answers, cancelled: false }
    }
}

impl AkironMuxApp
{
    /// Keeps `question_card_draft` and `question_other_input` synchronized with the active thread's pending question.
    pub(in crate::ui) fn sync_question_card_draft(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let pending = self.state.active_thread.as_ref().and_then(|t| find_pending_question_request(&t.turns));
        let Some((req_id, _, questions)) = pending else {
            if !self.question_card_draft.request_id.is_empty() {
                self.question_card_draft = QuestionCardDraft::default();
                self.question_other_input.update(cx, |i, cx| i.set_value("", window, cx));
            }
            return;
        };
        if self.question_card_draft.request_id != req_id {
            self.question_card_draft.reset_for(req_id, &questions);
            self.sync_question_input_for_active_step(&questions, window, cx);
        } else if self.question_card_draft.active_step >= questions.len() {
            self.question_card_draft.active_step = questions.len().saturating_sub(1);
            self.sync_question_input_for_active_step(&questions, window, cx);
        }
    }

    pub(in crate::ui) fn sync_question_input_for_active_step(&mut self, questions: &[UserQuestionItem], window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        let Some(q) = questions.get(self.question_card_draft.active_step) else {
            return;
        };
        let ph = q.placeholder.clone().unwrap_or_else(|| i18n::pick(lang, "输入自定义回答…", "Type your answer…").to_owned());
        let val = self.question_card_draft.custom_texts.get(&q.id).cloned().unwrap_or_default();
        let should_focus = q.options.is_empty() || self.question_card_draft.using_other.get(&q.id).copied().unwrap_or(false);
        self.question_other_input.update(cx, |i, cx| {
            i.set_placeholder(ph, window, cx);
            i.set_value(val, window, cx);
            if should_focus {
                i.focus(window, cx);
            }
        });
    }

    pub(in crate::ui) fn sync_active_question_custom_text(&mut self, cx: &mut Context<Self>)
    {
        let Some((_, _, questions)) = self.state.active_thread.as_ref().and_then(|t| find_pending_question_request(&t.turns)) else {
            return;
        };
        let Some(q) = questions.get(self.question_card_draft.active_step) else {
            return;
        };
        let val = self.question_other_input.read(cx).value().to_string();
        if !val.is_empty() {
            self.question_card_draft.activate_other(q);
        }
        self.question_card_draft.custom_texts.insert(q.id.clone(), val);
    }

    pub(in crate::ui) fn step_question_card_selection(&mut self, delta: isize, cx: &mut Context<Self>) -> bool
    {
        let Some((_, _, questions)) = self.state.active_thread.as_ref().and_then(|t| find_pending_question_request(&t.turns)) else {
            return false;
        };
        let step = self.question_card_draft.active_step.min(questions.len().saturating_sub(1));
        let Some(q) = questions.get(step) else {
            return false;
        };
        if self.question_card_draft.using_other.get(&q.id).copied().unwrap_or(false) || q.options.is_empty() {
            return false;
        }
        if self.question_card_draft.step_focused_option(delta, q.options.len()) {
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::ui) fn confirm_question_card_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        let Some((_, _, questions)) = self.state.active_thread.as_ref().and_then(|t| find_pending_question_request(&t.turns)) else {
            return false;
        };
        let step = self.question_card_draft.active_step.min(questions.len().saturating_sub(1));
        let Some(q) = questions.get(step).cloned() else {
            return false;
        };
        if self.question_card_draft.using_other.get(&q.id).copied().unwrap_or(false) || q.options.is_empty() {
            return false;
        }
        let idx = self.question_card_draft.focused_option_index.min(q.options.len().saturating_sub(1));
        if let Some(opt) = q.options.get(idx) {
            if q.is_multi_select {
                if self.question_card_draft.answers_for(&q).is_empty() {
                    self.question_card_draft.toggle_option(&q, &opt.label);
                    cx.notify();
                } else {
                    self.advance_or_submit_question_card(window, cx);
                }
            } else {
                self.question_card_draft.toggle_option(&q, &opt.label);
                self.advance_or_submit_question_card(window, cx);
            }
            return true;
        }
        false
    }

    pub(in crate::ui) fn advance_or_submit_question_card(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        self.sync_active_question_custom_text(cx);
        let Some((tid, req_id, questions)) = self
            .state
            .active_thread
            .as_ref()
            .and_then(|t| find_pending_question_request(&t.turns).map(|(qid, _, qs)| (t.summary.id.clone(), qid, qs)))
        else {
            return;
        };
        let step = self.question_card_draft.active_step.min(questions.len().saturating_sub(1));
        if step + 1 < questions.len() {
            self.question_card_draft.active_step = step + 1;
            self.question_card_draft.focused_option_index = 0;
            self.sync_question_input_for_active_step(&questions, window, cx);
            cx.notify();
            return;
        }
        let response = self.question_card_draft.build_response(&questions);
        if self.state.respond_question(&tid, &req_id, response).is_ok() {
            self.question_card_draft = QuestionCardDraft::default();
            self.question_other_input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(in crate::ui) fn cancel_question_card(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let Some((tid, req_id)) = self
            .state
            .active_thread
            .as_ref()
            .and_then(|t| find_pending_question_request(&t.turns).map(|(qid, _, _)| (t.summary.id.clone(), qid)))
        else {
            return;
        };
        let response = QuestionResponse {
            answers: Vec::new(),
            cancelled: true,
        };
        if self.state.respond_question(&tid, &req_id, response).is_ok() {
            self.question_card_draft = QuestionCardDraft::default();
            self.question_other_input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::*;

    use super::QuestionCardDraft;

    #[test]
    fn question_card_draft_handles_single_select_multi_select_and_other_answers()
    {
        let q1 = UserQuestionItem {
            id: "db".into(),
            header: "Storage".into(),
            question: "Pick DB".into(),
            options: vec![
                QuestionOption {
                    label: "SQLite".into(),
                    description: "Embedded".into(),
                },
                QuestionOption {
                    label: "Postgres".into(),
                    description: "Server".into(),
                },
            ],
            is_multi_select: false,
            allow_other: true,
            is_secret: false,
            placeholder: None,
            prefill: None,
        };
        let q2 = UserQuestionItem {
            id: "os".into(),
            header: "Targets".into(),
            question: "Pick OS".into(),
            options: vec![
                QuestionOption {
                    label: "Linux".into(),
                    description: String::new(),
                },
                QuestionOption {
                    label: "macOS".into(),
                    description: String::new(),
                },
            ],
            is_multi_select: true,
            allow_other: true,
            is_secret: false,
            placeholder: None,
            prefill: None,
        };
        let qs = vec![q1.clone(), q2.clone()];
        let mut draft = QuestionCardDraft::default();
        draft.reset_for("req-1".into(), &qs);

        draft.toggle_option(&q1, "SQLite");
        draft.toggle_option(&q1, "Postgres");
        assert_eq!(draft.answers_for(&q1), vec!["Postgres"]);

        draft.toggle_option(&q2, "Linux");
        draft.toggle_option(&q2, "macOS");
        draft.activate_other(&q2);
        draft.custom_texts.insert("os".into(), "Windows".into());
        assert_eq!(draft.answers_for(&q2), vec!["Linux", "macOS", "Windows"]);

        let resp = draft.build_response(&qs);
        assert!(!resp.cancelled);
        assert_eq!(resp.answers.len(), 2);
        assert_eq!(resp.answers[0].question_id, "db");
        assert_eq!(resp.answers[0].answers, vec!["Postgres"]);
        assert_eq!(resp.answers[1].question_id, "os");
        assert_eq!(resp.answers[1].answers, vec!["Linux", "macOS", "Windows"]);
    }
}
