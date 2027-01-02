//! Antigravity ACP interactive question parsing and answer formatting helpers.

use akmux_protocol::{QuestionOption, QuestionResponse, UserQuestionItem};
use serde_json::Value;

use crate::drivers::redact_driver_error;

pub fn format_agy_question_answers(questions: &[UserQuestionItem], response: &QuestionResponse) -> String
{
    let mut lines = Vec::new();
    for (idx, q) in questions.iter().enumerate() {
        let joined = response
            .answers
            .iter()
            .find(|a| a.question_id == q.id)
            .map(|a| a.answers.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        if joined.is_empty() {
            continue;
        }
        if questions.len() == 1 {
            return joined;
        }
        let label = if q.question.trim().is_empty() { &q.header } else { &q.question };
        lines.push(format!("{}. {}: {joined}", idx + 1, label.trim()));
    }
    if lines.is_empty() {
        response
            .answers
            .iter()
            .flat_map(|a| a.answers.iter().map(|s| s.trim()).filter(|s| !s.is_empty()))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        lines.join("\n")
    }
}

pub(super) fn parse_agy_questions(raw: &Value) -> Vec<UserQuestionItem>
{
    let owned_parsed: Option<Value> = raw.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
    let effective = owned_parsed.as_ref().unwrap_or(raw);
    let Some(arr) = effective.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .map(|(idx, q)| {
            let id = q["id"].as_str().map(ToOwned::to_owned).unwrap_or_else(|| format!("q{}", idx + 1));
            let header = redact_driver_error(q["header"].as_str().unwrap_or(""));
            let question = redact_driver_error(q["question"].as_str().unwrap_or(""));
            let is_multi_select = q["is_multi_select"].as_bool().or_else(|| q["isMultiSelect"].as_bool()).unwrap_or(false);
            let options = q["options"]
                .as_array()
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| {
                            let label = o.as_str().or_else(|| o["label"].as_str())?.trim();
                            if label.is_empty() {
                                return None;
                            }
                            Some(QuestionOption {
                                label: redact_driver_error(label),
                                description: redact_driver_error(o["description"].as_str().unwrap_or("")),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            UserQuestionItem {
                id,
                header,
                question,
                options,
                is_multi_select,
                allow_other: q["allow_other"].as_bool().or_else(|| q["isOther"].as_bool()).unwrap_or(true),
                is_secret: q["is_secret"].as_bool().or_else(|| q["isSecret"].as_bool()).unwrap_or(false),
                placeholder: q["placeholder"].as_str().map(ToOwned::to_owned),
                prefill: q["prefill"].as_str().map(ToOwned::to_owned),
            }
        })
        .collect()
}
