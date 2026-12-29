//! In-memory conversation branching support for headless Desktop tests.

use std::collections::{HashMap, HashSet};

use akmux_protocol::*;

use super::seed::InMemoryHostData;

impl InMemoryHostData
{
    pub(super) fn sync_thread_branch_tree(&mut self, thread_id: &str)
    {
        let Some(t) = self.threads.iter().find(|t| t.summary.id == thread_id) else {
            return;
        };
        let entry = self.turn_trees.entry(thread_id.to_owned()).or_default();
        if entry.is_empty() && !t.turns.is_empty() {
            let mut prev: Option<String> = None;
            for turn in &t.turns {
                let mut cloned = turn.clone();
                cloned.parent_turn_id = prev.clone();
                cloned.branch_info = None;
                prev = Some(cloned.id.clone());
                entry.push(cloned);
            }
        }
    }

    pub(super) fn append_turn_to_tree(&mut self, thread_id: &str, mut turn: Turn)
    {
        self.sync_thread_branch_tree(thread_id);
        let parent_key = turn.parent_turn_id.clone().unwrap_or_default();
        self.branch_selections.insert((thread_id.to_owned(), parent_key), turn.id.clone());
        turn.branch_info = None;
        self.turn_trees.entry(thread_id.to_owned()).or_default().push(turn);
        self.rebuild_active_branch_turns(thread_id);
    }

    pub(super) fn rebuild_active_branch_turns(&mut self, thread_id: &str)
    {
        let Some(all_turns) = self.turn_trees.get(thread_id) else {
            return;
        };
        let mut children: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, turn) in all_turns.iter().enumerate() {
            let key = turn.parent_turn_id.clone().unwrap_or_default();
            children.entry(key).or_default().push(idx);
        }
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut cur_parent = String::new();
        while let Some(siblings) = children.get(&cur_parent) {
            if siblings.is_empty() {
                break;
            }
            let sel_pos = self
                .branch_selections
                .get(&(thread_id.to_owned(), cur_parent.clone()))
                .and_then(|sel| siblings.iter().position(|&idx| all_turns[idx].id == *sel))
                .unwrap_or(siblings.len() - 1);
            let row_idx = siblings[sel_pos];
            let mut turn = all_turns[row_idx].clone();
            if !visited.insert(turn.id.clone()) {
                break;
            }
            turn.parent_turn_id = if cur_parent.is_empty() { None } else { Some(cur_parent.clone()) };
            turn.branch_info = if siblings.len() >= 2 {
                Some(TurnBranchInfo {
                    sibling_index: sel_pos + 1,
                    sibling_count: siblings.len(),
                    prev_turn_id: sel_pos.checked_sub(1).map(|i| all_turns[siblings[i]].id.clone()),
                    next_turn_id: (sel_pos + 1 < siblings.len()).then(|| all_turns[siblings[sel_pos + 1]].id.clone()),
                })
            } else {
                None
            };
            cur_parent = turn.id.clone();
            out.push(turn);
        }
        if let Some(t) = self.threads.iter_mut().find(|t| t.summary.id == thread_id) {
            t.turns = out;
        }
    }

    pub(super) fn handle_edit_and_resend(&mut self, params: EditAndResendTurnParams, now: String) -> Result<RpcResponse, RpcError>
    {
        let EditAndResendTurnParams {
            thread_id, target_turn_id, text, ..
        } = params;
        let clean_text = text.trim().to_owned();
        if clean_text.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "edited message cannot be empty"));
        }
        self.sync_thread_branch_tree(&thread_id);
        let agent_name = self
            .threads
            .iter()
            .find(|t| t.summary.id == thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?
            .summary
            .agent
            .display_name()
            .to_owned();

        let parent_turn_id = {
            let all = self.turn_trees.get(&thread_id).ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?;
            let target = all
                .iter()
                .find(|t| t.id == target_turn_id)
                .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, target_turn_id.clone()))?;
            target.parent_turn_id.clone()
        };

        let next_idx = self.turn_trees.get(&thread_id).map_or(1, |v| v.len() + 1);
        let turn_id = format!("turn-edit-{next_idx}");
        let new_turn = Turn {
            id: turn_id.clone(),
            parent_turn_id,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: now.clone(),
            completed_at: Some(now),
            items: vec![
                CanonicalTimelineItem::UserMessage {
                    id: format!("u-{turn_id}"),
                    text: clean_text.clone(),
                    attachments: vec![],
                    browser_annotations: vec![],
                },
                CanonicalTimelineItem::AssistantMarkdown {
                    id: format!("a-{turn_id}"),
                    markdown: format!("Branched reply on `{agent_name}`: {clean_text}"),
                },
            ],
            error: None,
        };
        self.append_turn_to_tree(&thread_id, new_turn);
        let thread = self
            .threads
            .iter()
            .find(|t| t.summary.id == thread_id)
            .cloned()
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
        Ok(RpcResponse::Thread(Box::new(thread)))
    }

    pub(super) fn handle_switch_branch(&mut self, params: SwitchTurnBranchParams) -> Result<RpcResponse, RpcError>
    {
        let SwitchTurnBranchParams { thread_id, turn_id } = params;
        self.sync_thread_branch_tree(&thread_id);
        let all = self
            .turn_trees
            .get(&thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?
            .clone();
        if !all.iter().any(|t| t.id == turn_id) {
            return Err(RpcError::new(RpcErrorCode::NotFound, turn_id));
        }
        let mut cur = turn_id;
        let mut seen = HashSet::new();
        while seen.insert(cur.clone()) {
            let Some(t) = all.iter().find(|x| x.id == cur) else {
                break;
            };
            let pkey = t.parent_turn_id.clone().unwrap_or_default();
            self.branch_selections.insert((thread_id.clone(), pkey.clone()), cur.clone());
            if pkey.is_empty() {
                break;
            }
            cur = pkey;
        }
        self.rebuild_active_branch_turns(&thread_id);
        let thread = self
            .threads
            .iter()
            .find(|t| t.summary.id == thread_id)
            .cloned()
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
        Ok(RpcResponse::Thread(Box::new(thread)))
    }
}
