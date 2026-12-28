//! Settings → Installed Skills list inside Plugins Hub (`#7`, `#8`, `#16`).
//! Clicking a Skill card opens a concise detail view (Name, Description, rendered `SKILL.md`),
//! without cluttering the view with the full file tree upfront.

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::{SettingsSection, SkillScopeFilter};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

pub(crate) fn scope_badge(lang: Language, scope: SkillScope) -> &'static str
{
    match scope {
        SkillScope::SharedGlobal => i18n::text(lang, "set.skill.scope_shared"),
        SkillScope::AgentGlobal => i18n::text(lang, "set.skill.scope_agent"),
        SkillScope::Project => i18n::text(lang, "set.skill.scope_project"),
        SkillScope::Builtin => i18n::text(lang, "set.skill.scope_builtin"),
    }
}

impl AkironMuxApp
{
    pub(crate) fn open_skill_detail_modal(&mut self, sk: &SkillEntryDto, cx: &mut Context<Self>)
    {
        let markdown = self
            .state
            .read_skill_markdown(&sk.path)
            .map(|(_, content, _)| strip_yaml_frontmatter(&content))
            .unwrap_or_default();
        self.active_overlay = ActiveOverlay::SkillDetailModal {
            skill_path: sk.path.clone(),
            skill_name: sk.name.clone(),
            description: sk.description.clone(),
            scope: sk.scope,
            read_only: sk.read_only,
            markdown,
        };
        cx.notify();
    }

    pub(crate) fn open_skill_file_editor(&mut self, skill_path: &str, skill_name: &str, window: &mut Window, cx: &mut Context<Self>)
    {
        if let Ok((_, ro, file_entries)) = self.state.list_skill_files(skill_path) {
            let mut loaded: Vec<SkillPackageFile> = Vec::new();
            for entry in file_entries.iter().filter(|e| !e.is_dir) {
                let content = self.state.read_skill_file(skill_path, &entry.rel_path).map(|(_, c, _)| c).unwrap_or_default();
                loaded.push(SkillPackageFile {
                    rel_path: entry.rel_path.clone(),
                    content,
                });
            }
            if loaded.is_empty() {
                let md = self.state.read_skill_markdown(skill_path).map(|(_, c, _)| c).unwrap_or_default();
                loaded.push(SkillPackageFile {
                    rel_path: "SKILL.md".into(),
                    content: md,
                });
            }
            let active_rel = loaded
                .iter()
                .find(|f| f.rel_path.eq_ignore_ascii_case("SKILL.md"))
                .or_else(|| loaded.first())
                .map(|f| f.rel_path.clone())
                .unwrap_or_else(|| "SKILL.md".into());
            let active_body = loaded.iter().find(|f| f.rel_path == active_rel).map(|f| f.content.clone()).unwrap_or_default();
            let dirs_loaded: Vec<String> = file_entries
                .iter()
                .filter(|e| e.is_dir)
                .map(|e| e.rel_path.trim_matches('/').to_owned())
                .filter(|d| !d.is_empty())
                .collect();
            self.skill_ui.editor_files = loaded;
            self.skill_ui.editor_dirs = dirs_loaded;
            self.skill_ui.editor_selected_dir = None;
            self.skill_ui.editor_collapsed_dirs.clear();
            self.skill_ui.editor_add_mode = 0;
            self.skill_ui.editor_deleted_files.clear();
            self.skill_ui.editor_active_file = active_rel;
            self.skill_ui.new_file_input.update(cx, |i, cx| i.set_value("", window, cx));
            self.skill_ui.body_input.update(cx, |i, cx| i.set_value(active_body, window, cx));
            self.active_overlay = ActiveOverlay::SkillEditorModal {
                skill_path: skill_path.to_owned(),
                skill_name: skill_name.to_owned(),
                read_only: ro,
            };
            cx.notify();
        }
    }

    pub(super) fn render_settings_skills(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.skill_ui.search_input.read(cx).value().trim().to_ascii_lowercase();
        let enabled_agents = self.state.skills_host_enabled_agents();

        if enabled_agents.is_empty() {
            return self
                .settings_card(p)
                .child(div().text_sm().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "nav.no_enabled_agents")))
                .child(div().flex().child(self.primary_btn(
                    "btn-skills-goto-prov",
                    i18n::text(lang, "composer.manage_agents"),
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.state.open_settings(Some(SettingsSection::Agents));
                        cx.notify();
                    }),
                )))
                .into_any_element();
        }

        let scope_label = match self.state.skills_scope_filter {
            SkillScopeFilter::All => i18n::text(lang, "set.skill.all_scopes"),
            SkillScopeFilter::SharedGlobal => i18n::text(lang, "set.skill.scope_shared"),
            SkillScopeFilter::AgentGlobal => i18n::text(lang, "set.skill.scope_agent"),
            SkillScopeFilter::Project => i18n::text(lang, "set.skill.scope_project"),
        };
        let agent_label = match self.state.skills_agent_filter {
            None => i18n::text(lang, "set.skill.all_agents").to_owned(),
            Some(a) => a.display_name().to_owned(),
        };

        let filter_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.dropdown_trigger("dd-skill-scope", "skill_scope_filter", scope_label.to_owned(), None, false, p, cx))
            .child(self.dropdown_trigger("dd-skill-agent", "skill_agent_filter", agent_label, None, false, p, cx));

        let filtered: Vec<&SkillEntryDto> = self
            .state
            .skills
            .iter()
            .filter(|sk| {
                let scope_ok = match self.state.skills_scope_filter {
                    SkillScopeFilter::All => true,
                    SkillScopeFilter::SharedGlobal => sk.scope == SkillScope::SharedGlobal,
                    SkillScopeFilter::AgentGlobal => sk.scope == SkillScope::AgentGlobal,
                    SkillScopeFilter::Project => sk.scope == SkillScope::Project,
                };
                let agent_ok = match self.state.skills_agent_filter {
                    None => true,
                    Some(a) => sk.owner_agent.is_none() || sk.owner_agent == Some(a) || sk.enabled_for_agents.contains(&a),
                };
                let q_ok = query.is_empty() || sk.name.to_ascii_lowercase().contains(&query) || sk.description.to_ascii_lowercase().contains(&query);
                scope_ok && agent_ok && q_ok
            })
            .collect();

        if filtered.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(filter_row)
                .child(
                    self.settings_card(p).child(
                        div()
                            .py_5()
                            .text_center()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::text(lang, "set.skill.empty")),
                    ),
                )
                .into_any_element();
        }

        let mut cards: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        let no_desc = i18n::pick(lang, "暂无说明", "No description");
        for (idx, sk) in filtered.into_iter().enumerate() {
            let sk_open = sk.clone();
            let sk_path = sk.path.clone();
            let sk_path_del = sk.path.clone();
            let sk_name_del = sk.name.clone();

            let mut agent_toggles = div().flex().items_center().gap_1().min_w_0();
            for &agent in &enabled_agents {
                if sk.owner_agent.is_some() && sk.owner_agent != Some(agent) {
                    continue;
                }
                let on = sk.enabled_for_agents.contains(&agent);
                let path_t = sk_path.clone();
                agent_toggles = agent_toggles.child(self.agent_toggle_pill(
                    SharedString::from(format!("sk-tg-{idx}-{}", agent.key())),
                    agent,
                    on,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.toggle_skill_agent(&path_t, agent, !on);
                        cx.notify();
                    }),
                ));
            }

            let delete_btn = (!sk.read_only).then(|| {
                div()
                    .id(SharedString::from(format!("sk-del-{idx}")))
                    .w(px(26.))
                    .h(px(26.))
                    .rounded_md()
                    .cursor_pointer()
                    .flex_shrink_0()
                    .hover(|s| s.bg(rgb(p.active_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.active_overlay = ActiveOverlay::ConfirmDeleteSkill {
                            skill_path: sk_path_del.clone(),
                            skill_name: sk_name_del.clone(),
                        };
                        cx.notify();
                    }))
                    .child(lucide(IconName::Trash, 13., p.status_error))
                    .into_any_element()
            });

            let card = Self::plugins_card_frame(SharedString::from(format!("sk-card-{idx}")), true, p)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_skill_detail_modal(&sk_open, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Self::plugins_card_header(
                            IconName::Sparkles,
                            sk.name.clone(),
                            Some(scope_badge(lang, sk.scope).to_owned()),
                            None,
                            p,
                        ))
                        .child(Self::plugins_card_description(&sk.description, no_desc, p)),
                )
                .child(Self::plugins_card_footer(agent_toggles, delete_btn, p))
                .into_any_element();

            cards.push(card);
        }

        div().flex().flex_col().gap_3().child(filter_row).child(Self::plugins_card_grid(cards)).into_any_element()
    }
}

fn strip_yaml_frontmatter(raw: &str) -> String
{
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n")) {
        if let Some(end) = rest.find("\n---") {
            let after = &rest[end + 4..];
            return after.trim_start_matches(['\r', '\n']).to_owned();
        }
    }
    raw.to_owned()
}
