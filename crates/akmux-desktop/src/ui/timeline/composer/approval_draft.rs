//! Draft state, localization, compact text helpers, and keyboard action handlers
//! for the floating Approval Card above the Composer (`#1`, `#2`).

use akmux_protocol::*;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::timeline_model::find_pending_approval_request;
use crate::ui::AkironMuxApp;

#[derive(Clone, Debug, Default)]
pub(crate) struct ApprovalCardDraft
{
    pub approval_id: String,
    pub selected_index: usize,
}

impl ApprovalCardDraft
{
    pub fn sync_for(&mut self, approval_id: &str, option_count: usize)
    {
        if self.approval_id != approval_id {
            self.approval_id = approval_id.to_owned();
            self.selected_index = 0;
        } else if option_count > 0 && self.selected_index >= option_count {
            self.selected_index = option_count - 1;
        }
    }

    pub fn clear(&mut self)
    {
        self.approval_id.clear();
        self.selected_index = 0;
    }

    pub fn step(&mut self, delta: isize, option_count: usize) -> bool
    {
        if option_count == 0 {
            return false;
        }
        let cur = self.selected_index.min(option_count - 1);
        self.selected_index = if delta < 0 {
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
}

pub(crate) fn effective_approval_options(options: &[ApprovalOption], lang: Language) -> Vec<ApprovalOption>
{
    if !options.is_empty() {
        return options.to_vec();
    }
    vec![
        ApprovalOption {
            option_id: "allow".into(),
            label: i18n::text(lang, "approval.allow").into(),
            kind: ApprovalOptionKind::AllowOnce,
        },
        ApprovalOption {
            option_id: "deny".into(),
            label: i18n::text(lang, "approval.deny").into(),
            kind: ApprovalOptionKind::DenyOnce,
        },
    ]
}

pub(crate) fn localized_approval_scope_label(scope: &str, lang: Language) -> &'static str
{
    let lower = scope.to_ascii_lowercase();
    if lower.contains("command") || lower.contains("exec") {
        i18n::pick(lang, "命令执行审批", "Command Approval")
    } else if lower.contains("file") || lower.contains("patch") || lower.contains("edit") {
        i18n::pick(lang, "文件变更审批", "File Change Approval")
    } else if lower.contains("permission") {
        i18n::pick(lang, "权限升级审批", "Permission Approval")
    } else {
        i18n::pick(lang, "操作审批", "Approval Required")
    }
}

pub(crate) fn localized_approval_option_label(opt: &ApprovalOption, lang: Language) -> String
{
    match opt.kind {
        ApprovalOptionKind::AllowOnce => i18n::pick(lang, "仅允许本次", "Allow once").to_owned(),
        ApprovalOptionKind::AllowAlways => i18n::pick(lang, "本会话始终允许", "Allow for session").to_owned(),
        ApprovalOptionKind::DenyOnce => i18n::pick(lang, "拒绝", "Deny").to_owned(),
        ApprovalOptionKind::DenyAlways => i18n::pick(lang, "始终拒绝", "Always deny").to_owned(),
        ApprovalOptionKind::Custom => match opt.label.trim().to_ascii_lowercase().as_str() {
            "allow" | "allow once" | "accept" => i18n::pick(lang, "仅允许本次", "Allow once").to_owned(),
            "allow always" | "allow for session" => i18n::pick(lang, "本会话始终允许", "Allow for session").to_owned(),
            "deny" | "decline" | "reject" => i18n::pick(lang, "拒绝", "Deny").to_owned(),
            "cancel" => i18n::pick(lang, "取消并中断", "Cancel turn").to_owned(),
            _ => opt.label.clone(),
        },
    }
}

pub(super) fn localized_approval_option_hint(opt: &ApprovalOption, lang: Language) -> Option<&'static str>
{
    match opt.kind {
        ApprovalOptionKind::AllowOnce => Some(i18n::pick(lang, "仅批准当前这一次操作", "Approve this action once")),
        ApprovalOptionKind::AllowAlways => Some(i18n::pick(lang, "当前会话内同类操作自动放行", "Auto-approve similar actions this session")),
        ApprovalOptionKind::DenyOnce => Some(i18n::pick(lang, "拒绝执行并让智能体尝试其他方式", "Decline and let the agent adapt")),
        ApprovalOptionKind::DenyAlways => Some(i18n::pick(lang, "本会话内始终拒绝此类操作", "Always decline this action in this session")),
        ApprovalOptionKind::Custom => None,
    }
}

pub(crate) fn compact_single_line(raw: &str, max_chars: usize) -> String
{
    let first = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let char_count = first.chars().count();
    let has_more_lines = raw.lines().filter(|l| !l.trim().is_empty()).nth(1).is_some();
    if char_count <= max_chars && !has_more_lines {
        return first.to_owned();
    }
    let clipped: String = first.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", clipped.trim_end())
}

pub(super) fn clip_preview_chars(raw: &str, max_chars: usize) -> String
{
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let head: String = trimmed.chars().take(max_chars).collect();
    format!("{head}\n… [truncated]")
}

#[cfg(test)]
pub(crate) fn localized_approval_resolution_label(option_id: &str, lang: Language) -> String
{
    crate::timeline_model::localized_approval_resolution_label(option_id, lang)
}

impl AkironMuxApp
{
    pub(in crate::ui) fn sync_approval_card_draft(&mut self)
    {
        let pending = self.state.active_thread.as_ref().and_then(|t| find_pending_approval_request(&t.turns));
        let Some(apr) = pending else {
            if !self.approval_card_draft.approval_id.is_empty() {
                self.approval_card_draft.clear();
            }
            return;
        };
        let opts = effective_approval_options(&apr.options, self.state.language);
        self.approval_card_draft.sync_for(&apr.approval_id, opts.len());
    }

    pub(in crate::ui) fn step_approval_card_selection(&mut self, delta: isize, cx: &mut Context<Self>) -> bool
    {
        let Some(apr) = self.state.active_thread.as_ref().and_then(|t| find_pending_approval_request(&t.turns)) else {
            return false;
        };
        let opts = effective_approval_options(&apr.options, self.state.language);
        self.approval_card_draft.sync_for(&apr.approval_id, opts.len());
        if self.approval_card_draft.step(delta, opts.len()) {
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::ui) fn confirm_approval_card_selection(&mut self, cx: &mut Context<Self>) -> bool
    {
        let Some((tid, apr)) = self
            .state
            .active_thread
            .as_ref()
            .and_then(|t| find_pending_approval_request(&t.turns).map(|a| (t.summary.id.clone(), a)))
        else {
            return false;
        };
        let opts = effective_approval_options(&apr.options, self.state.language);
        self.approval_card_draft.sync_for(&apr.approval_id, opts.len());
        let idx = self.approval_card_draft.selected_index.min(opts.len().saturating_sub(1));
        if let Some(opt) = opts.get(idx) {
            let _ = self.state.respond_approval(&tid, &apr.approval_id, opt.option_id.clone());
            self.approval_card_draft.clear();
            cx.notify();
            return true;
        }
        false
    }

    /// Dismisses the floating approval card safely: sends the Deny option if the request is still
    /// live on the daemon, or automatically reconciles & closes if it was already resolved (`#48`).
    pub(in crate::ui) fn dismiss_approval_card(&mut self, cx: &mut Context<Self>)
    {
        let Some((tid, apr)) = self
            .state
            .active_thread
            .as_ref()
            .and_then(|t| find_pending_approval_request(&t.turns).map(|a| (t.summary.id.clone(), a)))
        else {
            return;
        };
        let opts = effective_approval_options(&apr.options, self.state.language);
        let deny_opt_id = opts
            .iter()
            .find(|o| matches!(o.kind, ApprovalOptionKind::DenyOnce | ApprovalOptionKind::DenyAlways))
            .map(|o| o.option_id.clone())
            .unwrap_or_else(|| "decline".into());
        let _ = self.state.respond_approval(&tid, &apr.approval_id, deny_opt_id);
        self.approval_card_draft.clear();
        cx.notify();
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::{ApprovalOption, ApprovalOptionKind};

    use super::{clip_preview_chars, compact_single_line, localized_approval_option_label, localized_approval_resolution_label, ApprovalCardDraft};
    use crate::i18n::Language;

    #[test]
    fn approval_card_draft_cycles_with_arrow_keys_and_resets_on_new_id()
    {
        let mut d = ApprovalCardDraft::default();
        d.sync_for("apr-1", 3);
        assert_eq!(d.selected_index, 0);
        assert!(d.step(1, 3));
        assert_eq!(d.selected_index, 1);
        assert!(d.step(1, 3));
        assert_eq!(d.selected_index, 2);
        assert!(d.step(1, 3));
        assert_eq!(d.selected_index, 0);
        assert!(d.step(-1, 3));
        assert_eq!(d.selected_index, 2);

        d.sync_for("apr-2", 2);
        assert_eq!(d.selected_index, 0);
    }

    #[test]
    fn localizes_approval_option_and_resolution_labels()
    {
        let allow_opt = ApprovalOption {
            option_id: "accept".into(),
            label: "Allow once".into(),
            kind: ApprovalOptionKind::AllowOnce,
        };
        assert_eq!(localized_approval_option_label(&allow_opt, Language::ZhCn), "仅允许本次");
        assert_eq!(localized_approval_resolution_label("acceptForSession", Language::ZhCn), "本会话始终允许");
        assert_eq!(localized_approval_resolution_label("decline", Language::English), "Denied");
    }

    #[test]
    fn compacts_multiline_approval_titles_and_clips_huge_previews()
    {
        let multiline = "python3 - <<'PY'\nline2\nline3\nPY";
        let one = compact_single_line(multiline, 40);
        assert!(!one.contains('\n'));
        assert!(one.ends_with('…'));

        let long_cjk = "执行超长中文命令测试".repeat(20);
        let clipped_one = compact_single_line(&long_cjk, 24);
        assert!(clipped_one.chars().count() <= 24);
        assert!(clipped_one.ends_with('…'));

        let huge = "x".repeat(5000);
        let preview = clip_preview_chars(&huge, 3000);
        assert!(preview.ends_with("… [truncated]"));
        assert!(preview.chars().count() < 3050);
    }
}
