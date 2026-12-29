//! Shared form/modal submission handlers and Enter-key input subscriptions.
//!
//! Ensures both clicking the primary Save/Submit button and pressing Enter inside a single-line
//! modal or settings form input execute the exact same validated action.

use akmux_protocol::*;
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::{ActiveOverlay, AkironMuxApp};
use crate::i18n;
use crate::state::{HostBrowserPurpose, SettingsSection, ShellMode, ToastLevel};

impl AkironMuxApp
{
    pub(in crate::ui) fn submit_edit_project_alias(&mut self, project_id: &str, cx: &mut Context<Self>)
    {
        let alias = self.project_alias_input.read(cx).value().trim().to_owned();
        let _ = self.state.update_project(project_id, Some(alias), None, None);
        self.active_overlay = ActiveOverlay::None;
        cx.notify();
    }

    pub(in crate::ui) fn submit_edit_project_hook(&mut self, project_id: &str, cx: &mut Context<Self>)
    {
        let hook = self.project_hook_input.read(cx).value().trim().to_owned();
        let _ = self.state.update_project(project_id, None, None, Some(hook));
        self.active_overlay = ActiveOverlay::None;
        cx.notify();
    }

    pub(in crate::ui) fn submit_add_project_modal(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let target = self.state.folder_browser_selected.clone().unwrap_or_else(|| self.state.folder_browser_path.clone());
        let target = target.trim().to_owned();
        if target.is_empty() {
            return;
        }
        match self.state.folder_browser_purpose.clone() {
            HostBrowserPurpose::AddProject => {
                let alias = self.project_alias_input.read(cx).value().trim().to_owned();
                if self.state.register_project(&target, if alias.is_empty() { None } else { Some(alias) }).is_ok() {
                    self.project_alias_input.update(cx, |i, cx| i.set_value("", window, cx));
                    self.active_overlay = ActiveOverlay::None;
                }
            }
            HostBrowserPurpose::SkillImportZip | HostBrowserPurpose::SkillImportFolder => {
                self.skill_ui.import_source_input.update(cx, |i, cx| i.set_value(target, window, cx));
                self.active_overlay = ActiveOverlay::ImportSkillModal;
            }
            HostBrowserPurpose::BrowserExtensionPackage | HostBrowserPurpose::BrowserExtensionUnpacked => {
                let _ = self.state.install_browser_extension(target);
                self.active_overlay = ActiveOverlay::None;
            }
            HostBrowserPurpose::BrowserExtensionPackDir => {
                let _ = self.state.pack_browser_extension(target);
                self.active_overlay = ActiveOverlay::None;
            }
            HostBrowserPurpose::BrowserDownloadDir => {
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_download_dir = Some(target);
                let _ = self.state.save_host_workspace_settings(next);
                self.active_overlay = ActiveOverlay::None;
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_add_marketplace_modal(&mut self, kind: MarketplaceKind, cx: &mut Context<Self>)
    {
        let url = self.marketplace_url_input.read(cx).value().trim().to_owned();
        if url.is_empty() {
            return;
        }
        let name_raw = self.marketplace_name_input.read(cx).value().trim().to_owned();
        let name = if name_raw.is_empty() { url.clone() } else { name_raw };
        if self.state.add_marketplace(name, kind, url).is_ok() {
            self.state.plugins_tab = match kind {
                MarketplaceKind::Plugin => crate::state::PluginsTab::Plugins,
                MarketplaceKind::Mcp => crate::state::PluginsTab::Mcp,
                MarketplaceKind::Skill => crate::state::PluginsTab::Skills,
            };
            self.state.plugins_source_tab = crate::state::PluginsSourceTab::Online;
            let msg = i18n::pick(self.state.language, "市场源已添加", "Marketplace added");
            self.state.push_toast(ToastLevel::Success, msg);
            self.active_overlay = ActiveOverlay::None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_add_mcp_modal(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let name = self.mcp_name_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let enabled_agents = self.state.skills_host_enabled_agents();
        let target_agent = if enabled_agents.contains(&self.mcp_form_agent) {
            self.mcp_form_agent
        } else {
            enabled_agents.first().copied().unwrap_or(self.mcp_form_agent)
        };
        let (cmd, args, url) = match self.mcp_form_transport {
            McpTransportKind::Stdio => {
                let c = self.mcp_command_input.read(cx).value().trim().to_owned();
                let a: Vec<String> = self.mcp_args_input.read(cx).value().split_whitespace().map(ToOwned::to_owned).collect();
                (Some(c), a, None)
            }
            McpTransportKind::Http => {
                let u = self.mcp_url_input.read(cx).value().trim().to_owned();
                (None, Vec::new(), Some(u))
            }
        };
        if self.state.save_mcp_server(target_agent, name, self.mcp_form_transport, cmd, args, url, true).is_ok() {
            self.mcp_name_input.update(cx, |i, cx| i.set_value("", window, cx));
            self.mcp_command_input.update(cx, |i, cx| i.set_value("", window, cx));
            self.mcp_args_input.update(cx, |i, cx| i.set_value("", window, cx));
            self.mcp_url_input.update(cx, |i, cx| i.set_value("", window, cx));
            let msg = i18n::pick(self.state.language, "MCP 服务配置已保存", "MCP server saved");
            self.state.push_toast(ToastLevel::Success, msg);
            self.active_overlay = ActiveOverlay::None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_new_skill_modal(&mut self, cx: &mut Context<Self>)
    {
        self.flush_active_skill_editor_file(cx);
        let name = self.skill_ui.name_input.read(cx).value().trim().to_owned();
        let desc = self.skill_ui.desc_input.read(cx).value().trim().to_owned();
        let files = self.skill_ui.editor_files.clone();
        if !name.is_empty()
            && self
                .state
                .save_skill_package(name, desc, self.skill_ui.target_scope, self.skill_ui.target_agent, None, files)
                .is_ok()
        {
            self.active_overlay = ActiveOverlay::None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_import_skill_modal(&mut self, cx: &mut Context<Self>)
    {
        let src = self.skill_ui.import_source_input.read(cx).value().trim().to_owned();
        if !src.is_empty() && self.state.import_skill(src, self.skill_ui.target_scope, self.skill_ui.target_agent).is_ok() {
            self.active_overlay = ActiveOverlay::None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_search_palette_top_hit(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let query = self.search_input.read(cx).value().to_string();
        if let Some(first) = self.state.search_threads(&query).into_iter().next() {
            self.switch_to_thread(&first.id, window, cx);
            self.active_overlay = ActiveOverlay::None;
            cx.notify();
        }
    }

    pub(in crate::ui) fn submit_diff_review_comment(&mut self, target_file: Option<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        let comment = self.review_input.read(cx).value().to_string();
        if comment.trim().is_empty() {
            return;
        }
        let path = target_file
            .or_else(|| self.state.diff_selected_file.clone())
            .or_else(|| self.state.diff_files.first().map(|f| f.path.clone()))
            .unwrap_or_default();
        self.review_input.update(cx, |inp, cx| inp.set_value("", window, cx));
        let _ = self.state.submit_inline_review_comment(&path, 1, 1, "", &comment);
        cx.notify();
    }

    pub(in crate::ui) fn submit_connect_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let target = self.ssh_target_input.read(cx).value().trim().to_owned();
        let bin = self.ssh_bin_input.read(cx).value().trim().to_owned();
        if !target.is_empty() {
            let bin_opt = if bin.is_empty() { None } else { Some(bin.as_str()) };
            if self.state.add_ssh_host(&target, bin_opt).is_ok() {
                self.ssh_target_input.update(cx, |i, cx| i.set_value("", window, cx));
                self.ssh_bin_input.update(cx, |i, cx| i.set_value("", window, cx));
            }
            cx.notify();
        }
    }

    pub(in crate::ui) fn submit_pair_uri(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let uri = self.pair_uri_input.read(cx).value().trim().to_owned();
        let name = self.pair_device_name_input.read(cx).value().trim().to_owned();
        let dev = if name.is_empty() { "AkironMux Desktop".into() } else { name };
        if !uri.is_empty() && self.state.pair_remote_host_from_uri(&uri, &dev).is_ok() {
            self.pair_uri_input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(in crate::ui) fn submit_generate_qr(&mut self, cx: &mut Context<Self>)
    {
        let relay = self.relay_url_input.read(cx).value().trim().to_owned();
        let relay_opt = if relay.is_empty() { None } else { Some(relay) };
        let _ = self.state.create_pairing_offer(relay_opt);
        cx.notify();
    }

    pub(in crate::ui) fn install_modal_input_subscriptions(&mut self, window: &mut Window, cx: &mut Context<Self>, subs: &mut Vec<Subscription>)
    {
        subs.push(cx.subscribe_in(&self.project_alias_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                match this.active_overlay.clone() {
                    ActiveOverlay::EditProjectAliasModal { project_id } => {
                        this.submit_edit_project_alias(&project_id, cx);
                    }
                    ActiveOverlay::AddProjectModal => {
                        this.submit_add_project_modal(window, cx);
                    }
                    _ => {}
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.project_hook_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let ActiveOverlay::EditProjectHookModal { project_id } = this.active_overlay.clone() {
                    this.submit_edit_project_hook(&project_id, cx);
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.search_input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } if this.active_overlay == ActiveOverlay::SearchPalette => {
                this.submit_search_palette_top_hit(window, cx);
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&self.marketplace_name_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let ActiveOverlay::AddMarketplaceModal { kind } = this.active_overlay {
                    if this.marketplace_url_input.read(cx).value().trim().is_empty() {
                        this.marketplace_url_input.update(cx, |i, cx| i.focus(window, cx));
                    } else {
                        this.submit_add_marketplace_modal(kind, cx);
                    }
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.marketplace_url_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let ActiveOverlay::AddMarketplaceModal { kind } = this.active_overlay {
                    this.submit_add_marketplace_modal(kind, cx);
                }
            }
        }));
        for entity in [&self.mcp_name_input, &self.mcp_command_input, &self.mcp_args_input, &self.mcp_url_input] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.active_overlay == ActiveOverlay::AddMcpServerModal {
                    this.submit_add_mcp_modal(window, cx);
                }
            }));
        }
        subs.push(cx.subscribe_in(&self.skill_ui.import_source_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.active_overlay == ActiveOverlay::ImportSkillModal {
                this.submit_import_skill_modal(cx);
            }
        }));
        for entity in [&self.skill_ui.name_input, &self.skill_ui.desc_input] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.active_overlay == ActiveOverlay::NewSkillModal {
                    this.submit_new_skill_modal(cx);
                }
            }));
        }
        for entity in [&self.schedule_ui.title_input, &self.schedule_ui.cron_input] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.active_overlay == ActiveOverlay::ThreadScheduleModal {
                    this.submit_schedule_modal(cx);
                }
            }));
        }
        subs.push(cx.subscribe_in(&self.review_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_diff_review_comment(None, window, cx);
            }
        }));
        for entity in [&self.ssh_target_input, &self.ssh_bin_input] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.state.shell_mode == ShellMode::Settings && this.state.settings_section == SettingsSection::Connections {
                    this.submit_connect_ssh(window, cx);
                }
            }));
        }
        for entity in [&self.pair_uri_input, &self.pair_device_name_input] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.state.shell_mode == ShellMode::Settings && this.state.settings_section == SettingsSection::Connections {
                    this.submit_pair_uri(window, cx);
                }
            }));
        }
        subs.push(cx.subscribe_in(&self.relay_url_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.state.shell_mode == ShellMode::Settings && this.state.settings_section == SettingsSection::Connections {
                this.submit_generate_qr(cx);
            }
        }));
    }
}
