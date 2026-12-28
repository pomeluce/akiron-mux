//! Settings & Automation centered form modals (`D2`, `D12`):
//! - Plugins/MCP/Marketplace add & detail modals (`plugins.rs`)
//! - 2-pane multi-file Skill package editor (`skill_workspace.rs`)
//! - Skill detail / create / import / edit modals (`skill_modals.rs`)
//! - `+ Add ▾` menu & shared skill editor tree/file helpers below.

mod plugins;
mod skill_modals;
mod skill_workspace;

use std::collections::BTreeSet;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Anchored `+ Add ▾` popover menu inside Settings → Plugins (`#7`).
    pub(in crate::ui) fn overlay_plugins_add_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        self.popover_card(226., p)
            .child(self.menu_item_icon(
                "padd-plugin-mkt",
                IconName::Store,
                i18n::pick(lang, "添加插件市场", "Add Plugin Marketplace"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.marketplace_name_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.marketplace_url_input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.active_overlay = ActiveOverlay::AddMarketplaceModal { kind: MarketplaceKind::Plugin };
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "padd-mcp-mkt",
                IconName::Globe,
                i18n::pick(lang, "添加 MCP 市场", "Add MCP Marketplace"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.marketplace_name_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.marketplace_url_input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.active_overlay = ActiveOverlay::AddMarketplaceModal { kind: MarketplaceKind::Mcp };
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "padd-mcp",
                IconName::Server,
                i18n::pick(lang, "添加 MCP 服务器", "Add MCP Server"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.open_add_mcp_modal(window, cx);
                }),
            ))
            .child(self.menu_item_icon(
                "padd-skill-mkt",
                IconName::Sparkles,
                i18n::pick(lang, "添加 Skill 市场", "Add Skill Marketplace"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.marketplace_name_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.marketplace_url_input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.active_overlay = ActiveOverlay::AddMarketplaceModal { kind: MarketplaceKind::Skill };
                    cx.notify();
                }),
            ))
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "padd-new-skill",
                IconName::FilePlus,
                i18n::text(lang, "set.skill.new"),
                p,
                cx.listener(|this, _, window, cx| {
                    let default_md = "# Instructions\n\nDescribe step-by-step instructions and when to run bundled scripts/references.\n".to_owned();
                    this.skill_ui.name_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.skill_ui.desc_input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.skill_ui.new_file_input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.skill_ui.editor_files = vec![SkillPackageFile {
                        rel_path: "SKILL.md".into(),
                        content: default_md.clone(),
                    }];
                    this.skill_ui.editor_dirs.clear();
                    this.skill_ui.editor_selected_dir = None;
                    this.skill_ui.editor_collapsed_dirs.clear();
                    this.skill_ui.editor_add_mode = 0;
                    this.skill_ui.editor_deleted_files.clear();
                    this.skill_ui.editor_active_file = "SKILL.md".into();
                    this.skill_ui.body_input.update(cx, |i, cx| i.set_value(default_md, window, cx));
                    this.skill_ui.target_scope = SkillScope::SharedGlobal;
                    this.skill_ui.target_agent = None;
                    this.active_overlay = ActiveOverlay::NewSkillModal;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "padd-import-skill",
                IconName::Download,
                i18n::text(lang, "set.skill.import"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.skill_ui.import_mode = 0;
                    this.skill_ui.import_source_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.skill_ui.target_scope = SkillScope::SharedGlobal;
                    this.active_overlay = ActiveOverlay::ImportSkillModal;
                    cx.notify();
                }),
            ))
    }

    pub(crate) fn open_add_mcp_modal(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if let Some(&first) = self.state.skills_host_enabled_agents().first() {
            if !self.state.skills_host_enabled_agents().contains(&self.mcp_form_agent) {
                self.mcp_form_agent = first;
            }
        }
        self.mcp_name_input.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        self.mcp_command_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.mcp_args_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.mcp_url_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.active_overlay = ActiveOverlay::AddMcpServerModal;
        cx.notify();
    }

    pub(in crate::ui) fn flush_active_skill_editor_file(&mut self, cx: &App)
    {
        let active_rel = self.skill_ui.editor_active_file.clone();
        let body = self.skill_ui.body_input.read(cx).value().to_string();
        if let Some(entry) = self.skill_ui.editor_files.iter_mut().find(|f| f.rel_path == active_rel) {
            entry.content = body;
        }
    }

    pub(in crate::ui) fn select_skill_editor_file(&mut self, rel_path: String, window: &mut Window, cx: &mut Context<Self>)
    {
        self.flush_active_skill_editor_file(cx);
        let content = self
            .skill_ui
            .editor_files
            .iter()
            .find(|f| f.rel_path == rel_path)
            .map(|f| f.content.clone())
            .unwrap_or_default();
        self.skill_ui.editor_active_file = rel_path;
        self.skill_ui.body_input.update(cx, |i, cx| i.set_value(content, window, cx));
    }

    pub(in crate::ui) fn add_skill_editor_file(&mut self, rel_path: String, default_content: String, window: &mut Window, cx: &mut Context<Self>)
    {
        let clean = rel_path.trim().trim_matches('/').replace('\\', "/");
        if clean.is_empty() || clean.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
            return;
        }
        self.flush_active_skill_editor_file(cx);
        // Ensure parent folders exist in our directory list & stay expanded
        let parts: Vec<&str> = clean.split('/').collect();
        if parts.len() > 1 {
            let mut acc = String::new();
            for seg in &parts[..parts.len() - 1] {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                if !self.skill_ui.editor_dirs.iter().any(|d| d == &acc) {
                    self.skill_ui.editor_dirs.push(acc.clone());
                }
                self.skill_ui.editor_collapsed_dirs.remove(&acc);
            }
        }
        self.skill_ui.editor_deleted_files.retain(|d| d != &clean);
        if !self.skill_ui.editor_files.iter().any(|f| f.rel_path == clean) {
            self.skill_ui.editor_files.push(SkillPackageFile {
                rel_path: clean.clone(),
                content: default_content.clone(),
            });
        }
        self.skill_ui.editor_active_file = clean;
        self.skill_ui.body_input.update(cx, |i, cx| i.set_value(default_content, window, cx));
        self.skill_ui.new_file_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.skill_ui.editor_add_mode = 0;
    }

    pub(in crate::ui) fn add_skill_editor_dir(&mut self, rel_dir: String, window: &mut Window, cx: &mut Context<Self>)
    {
        let clean = rel_dir.trim().trim_matches('/').replace('\\', "/");
        if clean.is_empty() || clean.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
            return;
        }
        let mut acc = String::new();
        for seg in clean.split('/') {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            if !self.skill_ui.editor_dirs.iter().any(|d| d == &acc) {
                self.skill_ui.editor_dirs.push(acc.clone());
            }
            self.skill_ui.editor_collapsed_dirs.remove(&acc);
        }
        self.skill_ui.editor_selected_dir = Some(clean);
        self.skill_ui.new_file_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.skill_ui.editor_add_mode = 0;
    }

    pub(in crate::ui) fn confirm_skill_editor_add(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let raw = self.skill_ui.new_file_input.read(cx).value().trim().replace('\\', "/");
        if raw.is_empty() {
            return;
        }
        let trimmed = raw.trim_matches('/');
        let full = if trimmed.contains('/') {
            trimmed.to_owned()
        } else if let Some(parent) = self.skill_ui.editor_selected_dir.as_deref().filter(|s| !s.is_empty()) {
            format!("{parent}/{trimmed}")
        } else {
            trimmed.to_owned()
        };
        if self.skill_ui.editor_add_mode == 2 {
            self.add_skill_editor_dir(full, window, cx);
        } else {
            self.add_skill_editor_file(full, String::new(), window, cx);
        }
    }

    /// Builds a clean hierarchical list of `(rel_path, display_name, depth, is_dir)` rows for the Skill modal tree (`#12`).
    pub(in crate::ui) fn build_skill_tree_rows(&self) -> Vec<(String, String, usize, bool)>
    {
        let mut all_dirs: BTreeSet<String> = BTreeSet::new();
        for d in &self.skill_ui.editor_dirs {
            let mut acc = String::new();
            for seg in d.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                all_dirs.insert(acc.clone());
            }
        }
        for f in &self.skill_ui.editor_files {
            let parts: Vec<&str> = f.rel_path.trim_matches('/').split('/').collect();
            if parts.len() > 1 {
                let mut acc = String::new();
                for seg in &parts[..parts.len() - 1] {
                    if !acc.is_empty() {
                        acc.push('/');
                    }
                    acc.push_str(seg);
                    all_dirs.insert(acc.clone());
                }
            }
        }

        let mut out: Vec<(String, String, usize, bool)> = Vec::new();
        fn visit_dir(
            parent: &str,
            depth: usize,
            all_dirs: &BTreeSet<String>,
            files: &[SkillPackageFile],
            collapsed: &std::collections::HashSet<String>,
            out: &mut Vec<(String, String, usize, bool)>,
        )
        {
            // Direct child directories first
            let mut child_dirs: Vec<String> = all_dirs
                .iter()
                .filter(|d| {
                    if parent.is_empty() {
                        !d.contains('/')
                    } else if let Some(rest) = d.strip_prefix(&format!("{parent}/")) {
                        !rest.is_empty() && !rest.contains('/')
                    } else {
                        false
                    }
                })
                .cloned()
                .collect();
            child_dirs.sort();
            for d in child_dirs {
                let name = d.rsplit('/').next().unwrap_or(&d).to_owned();
                out.push((d.clone(), name, depth, true));
                if !collapsed.contains(&d) {
                    visit_dir(&d, depth + 1, all_dirs, files, collapsed, out);
                }
            }

            // Direct child files (SKILL.md pinned first at root)
            let mut child_files: Vec<String> = files
                .iter()
                .map(|f| f.rel_path.trim_matches('/').to_owned())
                .filter(|rel| {
                    if parent.is_empty() {
                        !rel.contains('/')
                    } else if let Some(rest) = rel.strip_prefix(&format!("{parent}/")) {
                        !rest.is_empty() && !rest.contains('/')
                    } else {
                        false
                    }
                })
                .collect();
            child_files.sort_by(|a, b| {
                let a_root_md = a.eq_ignore_ascii_case("SKILL.md");
                let b_root_md = b.eq_ignore_ascii_case("SKILL.md");
                b_root_md.cmp(&a_root_md).then_with(|| a.cmp(b))
            });
            for rel in child_files {
                let name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
                out.push((rel, name, depth, false));
            }
        }

        visit_dir("", 0, &all_dirs, &self.skill_ui.editor_files, &self.skill_ui.editor_collapsed_dirs, &mut out);
        out
    }
}
