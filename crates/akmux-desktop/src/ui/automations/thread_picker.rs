//! Searchable, project/group-categorized target session dropdown for Scheduled Tasks (`#1`, v3.8).
//!
//! - Filters across ALL non-archived threads for enabled Agents by thread title, project name/alias,
//!   session group name, space label, and Agent name (no pre-filter truncation).
//! - Renders compact 1-line muted section headers (`项目 · xxx` / `会话 · xxx`) so session rows stay
//!   clean (`[Agent icon] Title`) without long project/group tags squeezing the title.

use std::collections::HashMap;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, Input};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::AkironMuxApp;

const MAX_VISIBLE_BOUND_THREADS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::automations) enum BoundThreadGroupKind
{
    Session,
    Project,
    Discovered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::automations) struct BoundThreadOption
{
    pub thread_id: String,
    pub title: String,
    pub agent: AgentKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::automations) struct BoundThreadGroup
{
    pub kind: BoundThreadGroupKind,
    pub header: String,
    pub items: Vec<BoundThreadOption>,
}

struct GroupBucket<'a>
{
    kind: BoundThreadGroupKind,
    header: String,
    sort_tier: u8,
    sort_order: i64,
    pinned: bool,
    latest_updated_at: String,
    threads: Vec<&'a ThreadSummary>,
}

fn cwd_basename(cwd: &str) -> &str
{
    let trimmed = cwd.trim().trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or("")
}

/// Builds filtered and grouped bound-thread sections for the Scheduled Task target session picker.
pub(in crate::ui::automations) fn build_grouped_bound_thread_options(
    threads: &[ThreadSummary],
    projects: &[Project],
    session_groups: &[SessionGroup],
    enabled_agents: &[AgentKind],
    query: &str,
    lang: Language,
) -> Vec<BoundThreadGroup>
{
    let terms: Vec<String> = query.split_whitespace().map(|s| s.to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();

    let proj_by_id: HashMap<&str, &Project> = projects.iter().map(|p| (p.id.as_str(), p)).collect();
    let group_by_id: HashMap<&str, &SessionGroup> = session_groups.iter().map(|g| (g.id.as_str(), g)).collect();

    let mut buckets: HashMap<String, GroupBucket<'_>> = HashMap::new();

    for t in threads {
        if t.archived || !enabled_agents.contains(&t.agent) {
            continue;
        }
        let (bucket_key, kind, header, sort_tier, sort_order, pinned, context_terms): (String, BoundThreadGroupKind, String, u8, i64, bool, String) = match t.space {
            ThreadSpace::Session => {
                if let Some(grp) = t.group_id.as_deref().and_then(|gid| group_by_id.get(gid).copied()) {
                    (
                        format!("s:{}", grp.id),
                        BoundThreadGroupKind::Session,
                        format!("{} · {}", i18n::pick(lang, "会话", "Chats"), grp.name),
                        1,
                        i64::from(grp.sort_order),
                        false,
                        format!("{} 会话 chats session", grp.name),
                    )
                } else {
                    (
                        "s:__ungrouped".to_owned(),
                        BoundThreadGroupKind::Session,
                        format!("{} · {}", i18n::pick(lang, "会话", "Chats"), i18n::pick(lang, "未分组", "Ungrouped")),
                        0,
                        0,
                        false,
                        "会话 chats session 未分组 ungrouped".to_owned(),
                    )
                }
            }
            ThreadSpace::Project => {
                if let Some(pr) = t.project_id.as_deref().and_then(|pid| proj_by_id.get(pid).copied()) {
                    let display = pr.alias.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&pr.name);
                    (
                        format!("p:{}", pr.id),
                        BoundThreadGroupKind::Project,
                        format!("{} · {display}", i18n::pick(lang, "项目", "Project")),
                        2,
                        0,
                        pr.pinned,
                        format!("{} {} {} 项目 project", pr.name, pr.alias.as_deref().unwrap_or(""), cwd_basename(&t.cwd)),
                    )
                } else {
                    let base = cwd_basename(&t.cwd);
                    let display = if base.is_empty() { i18n::pick(lang, "项目", "Project") } else { base };
                    (
                        format!("p_cwd:{display}"),
                        BoundThreadGroupKind::Project,
                        format!("{} · {display}", i18n::pick(lang, "项目", "Project")),
                        2,
                        1,
                        false,
                        format!("{display} {} 项目 project", t.cwd),
                    )
                }
            }
            ThreadSpace::Discovered => {
                let base = cwd_basename(&t.cwd);
                let display = if base.is_empty() { i18n::pick(lang, "其他目录", "Other") } else { base };
                (
                    format!("d:{display}"),
                    BoundThreadGroupKind::Discovered,
                    format!("{} · {display}", i18n::pick(lang, "已发现历史", "Discovered")),
                    3,
                    0,
                    false,
                    format!("{display} {} 已发现历史 discovered", t.cwd),
                )
            }
        };

        if !terms.is_empty() {
            let agent_alias = match t.agent {
                AgentKind::Antigravity => "antigravity agy",
                AgentKind::Codex => "codex",
                AgentKind::Pi => "pi",
            };
            let haystack = format!("{} {} {} {}", t.title, context_terms, t.agent.display_name(), agent_alias).to_ascii_lowercase();
            if !terms.iter().all(|term| haystack.contains(term.as_str())) {
                continue;
            }
        }

        let entry = buckets.entry(bucket_key).or_insert_with(|| GroupBucket {
            kind,
            header,
            sort_tier,
            sort_order,
            pinned,
            latest_updated_at: t.updated_at.clone(),
            threads: Vec::new(),
        });
        if t.updated_at > entry.latest_updated_at {
            entry.latest_updated_at = t.updated_at.clone();
        }
        entry.threads.push(t);
    }

    let mut ordered: Vec<GroupBucket<'_>> = buckets.into_values().collect();
    for b in &mut ordered {
        b.threads.sort_by(|a, c| c.pinned.cmp(&a.pinned).then_with(|| c.updated_at.cmp(&a.updated_at)));
    }
    ordered.sort_by(|a, b| {
        a.sort_tier
            .cmp(&b.sort_tier)
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| b.latest_updated_at.cmp(&a.latest_updated_at))
            .then_with(|| a.header.cmp(&b.header))
    });

    let mut remaining = MAX_VISIBLE_BOUND_THREADS;
    let mut out = Vec::new();
    for b in ordered {
        if remaining == 0 {
            break;
        }
        let take_n = b.threads.len().min(remaining);
        remaining -= take_n;
        out.push(BoundThreadGroup {
            kind: b.kind,
            header: b.header,
            items: b
                .threads
                .into_iter()
                .take(take_n)
                .map(|t| BoundThreadOption {
                    thread_id: t.id.clone(),
                    title: t.title.clone(),
                    agent: t.agent,
                })
                .collect(),
        });
    }
    out
}

impl AkironMuxApp
{
    /// Selects the first matching bound-thread option when pressing `Enter` in the picker search box.
    pub(in crate::ui) fn select_first_matching_bound_thread(&mut self, cx: &mut Context<Self>) -> bool
    {
        let query = self.dropdown_filter_input.read(cx).value().to_string();
        let groups = build_grouped_bound_thread_options(
            &self.state.threads,
            &self.state.projects,
            &self.state.session_groups,
            &self.state.enabled_agents,
            &query,
            self.state.language,
        );
        if let Some(first) = groups.into_iter().flat_map(|g| g.items).next() {
            self.apply_schedule_select_value("bound_thread", &first.thread_id);
            self.schedule_ui.draft.open_picker = None;
            return true;
        }
        false
    }

    /// Renders the searchable, grouped floating dropdown content for `"bound_thread"` (`#1`, v3.8).
    pub(in crate::ui::automations) fn render_bound_thread_dropdown_panel(&self, menu_w: f32, current_value: &str, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let query = self.dropdown_filter_input.read(cx).value().to_string();
        let groups = build_grouped_bound_thread_options(
            &self.state.threads,
            &self.state.projects,
            &self.state.session_groups,
            &self.state.enabled_agents,
            &query,
            lang,
        );

        let mut list = div().id("sched-float-list-bound-thread").max_h(px(268.)).overflow_y_scroll().flex().flex_col().gap_0p5();

        if groups.is_empty() {
            list = list.child(div().py_5().px_3().text_center().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                lang,
                "未找到匹配的会话",
                "No matching conversations",
            )));
        } else {
            let mut row_idx = 0usize;
            for (gi, grp) in groups.into_iter().enumerate() {
                let grp_icon = match grp.kind {
                    BoundThreadGroupKind::Session => IconName::MessageSquare,
                    BoundThreadGroupKind::Project => IconName::Folder,
                    BoundThreadGroupKind::Discovered => IconName::Clock,
                };
                list = list.child(
                    div()
                        .when(gi > 0, |el| el.mt_1p5().pt_1p5().border_t_1().border_color(rgb(p.border)))
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(lucide(grp_icon, 11., p.text_secondary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_secondary))
                                .child(grp.header),
                        ),
                );

                for opt in grp.items {
                    let selected = opt.thread_id == current_value;
                    let val_click = opt.thread_id;
                    let dom_idx = row_idx;
                    row_idx += 1;
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("sched-dd-bound-thread-{dom_idx}")))
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if selected { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_schedule_select_value("bound_thread", &val_click);
                                this.schedule_ui.draft.open_picker = None;
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(agent_icon(opt.agent, 14., p))
                                    .child(div().flex_1().min_w_0().truncate().child(opt.title)),
                            )
                            .when(selected, |el| el.child(lucide(IconName::Check, 11., p.accent_bg))),
                    );
                }
            }
        }

        div()
            .w(px(menu_w))
            .p_2()
            .rounded_xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1p5()
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                this.schedule_ui.draft.open_picker = None;
                cx.stop_propagation();
                cx.notify();
            }))
            .child(div().w_full().child(Input::new(&self.dropdown_filter_input)))
            .child(list)
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::*;

    use super::build_grouped_bound_thread_options;
    use crate::i18n::Language;

    fn mk_thread(id: &str, agent: AgentKind, title: &str, space: ThreadSpace, updated_at: &str) -> ThreadSummary
    {
        ThreadSummary {
            id: id.into(),
            host_id: "local".into(),
            agent,
            native_session_id: None,
            title: title.into(),
            cwd: "/tmp".into(),
            space,
            group_id: None,
            project_id: None,
            worktree_id: None,
            pinned: false,
            archived: false,
            read_only_history: false,
            is_live: false,
            active_turn_status: None,
            attention: AttentionState::None,
            pending_interaction: None,
            scheduled_task_count: 0,
            next_schedule_run_at: None,
            additions: 0,
            deletions: 0,
            updated_at: updated_at.into(),
        }
    }

    fn mk_project(id: &str, name: &str, alias: Option<&str>) -> Project
    {
        Project {
            id: id.into(),
            name: name.into(),
            root_path: format!("/repo/{name}"),
            alias: alias.map(ToOwned::to_owned),
            pinned: false,
            default_branch: None,
            current_branch: None,
            is_dirty: false,
            setup_hook: None,
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
        }
    }

    fn mk_group(id: &str, name: &str, order: i32) -> SessionGroup
    {
        SessionGroup {
            id: id.into(),
            name: name.into(),
            sort_order: order,
            collapsed: false,
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
        }
    }

    #[test]
    fn groups_bound_threads_and_filters_by_title_project_group_and_agent()
    {
        let projects = vec![mk_project("p1", "akmux", Some("AkironMux"))];
        let groups = vec![mk_group("g1", "工作日报", 1)];
        let mut t1 = mk_thread("t1", AgentKind::Codex, "周报整理", ThreadSpace::Session, "2026-12-28T02:00:00Z");
        t1.group_id = Some("g1".into());
        let mut t2 = mk_thread("t2", AgentKind::Antigravity, "修复编译报错", ThreadSpace::Project, "2026-12-28T03:00:00Z");
        t2.project_id = Some("p1".into());
        t2.cwd = "/repo/akmux".into();
        let threads = vec![
            t1,
            t2,
            mk_thread("t3", AgentKind::Codex, "随手聊聊", ThreadSpace::Session, "2026-12-28T01:00:00Z"),
            mk_thread("t4", AgentKind::Pi, "Disabled Agent", ThreadSpace::Session, "2026-12-28T04:00:00Z"),
        ];
        let enabled = [AgentKind::Codex, AgentKind::Antigravity];

        // 1. Unfiltered returns clean grouped headers (Ungrouped -> Named Group -> Project) and excludes disabled agent.
        let all = build_grouped_bound_thread_options(&threads, &projects, &groups, &enabled, "", Language::ZhCn);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].header, "会话 · 未分组");
        assert_eq!(all[0].items[0].title, "随手聊聊");
        assert_eq!(all[1].header, "会话 · 工作日报");
        assert_eq!(all[1].items[0].title, "周报整理");
        assert_eq!(all[2].header, "项目 · AkironMux");
        assert_eq!(all[2].items[0].title, "修复编译报错");
        assert!(!all[2].items[0].title.contains('['));

        // 2. Filter by project name/alias finds the project's thread even though project name is not in the thread title.
        let by_proj = build_grouped_bound_thread_options(&threads, &projects, &groups, &enabled, "akmux", Language::ZhCn);
        assert_eq!(by_proj.len(), 1);
        assert_eq!(by_proj[0].items.len(), 1);
        assert_eq!(by_proj[0].items[0].thread_id, "t2");

        // 3. Filter by session group name finds threads inside that group.
        let by_grp = build_grouped_bound_thread_options(&threads, &projects, &groups, &enabled, "工作日报", Language::ZhCn);
        assert_eq!(by_grp.len(), 1);
        assert_eq!(by_grp[0].items[0].thread_id, "t1");

        // 4. Multi-term filter combines project + agent seamlessly.
        let by_multi = build_grouped_bound_thread_options(&threads, &projects, &groups, &enabled, "akironmux agy", Language::ZhCn);
        assert_eq!(by_multi.len(), 1);
        assert_eq!(by_multi[0].items[0].thread_id, "t2");
    }

    #[test]
    fn searches_beyond_40_threads_without_pre_filter_truncation()
    {
        let projects = vec![mk_project("p1", "needle-repo", None)];
        let mut threads: Vec<ThreadSummary> = (0..65)
            .map(|i| mk_thread(&format!("t-{i}"), AgentKind::Codex, &format!("Chat {i}"), ThreadSpace::Session, "2026-12-28T05:00:00Z"))
            .collect();
        let mut target = mk_thread("t-target", AgentKind::Codex, "Old target thread", ThreadSpace::Project, "2026-12-01T00:00:00Z");
        target.project_id = Some("p1".into());
        target.cwd = "/repo/needle-repo".into();
        threads.push(target);

        let hits = build_grouped_bound_thread_options(&threads, &projects, &[], &[AgentKind::Codex], "needle-repo", Language::English);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].items.len(), 1);
        assert_eq!(hits[0].items[0].thread_id, "t-target");
    }
}
