//! Full-window ChatGPT / Codex Desktop + Orca/Paseo 11-Section Settings Center (`#21`, `#22`, `#30`).
//!
//! Design principles (matching ChatGPT Desktop):
//! - Compact Dropdown triggers for discrete choices instead of sprawling button grids
//! - Neutral secondary controls (dark-on-dark in Dark mode, light-on-light in Light mode — zero jarring white buttons)
//! - Crisp ChatGPT Blue (`#0285FF` / `#3B82F6`) for toggles and primary CTAs
//! - Dedicated top-level **Agents** onboarding section governing global Agent visibility across the app

mod agents;
mod appearance;
mod archived;
mod browser;
mod code_review;
mod general;
mod hosts;
mod hosts_wsl;
mod notifications;
mod plugins;
mod primitives;
mod provider_workbench;
mod providers;
mod search_index;
mod search_view;
mod shortcuts;
pub(crate) mod skills;
mod worktrees;

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use self::search_index::search_settings_items;

use crate::i18n::{self, Language};
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::sidebar::surface::SidebarSurface;
use crate::ui::window_chrome::{render_window_controls, translucent_sidebar_bg, uses_custom_window_controls, window_drag_spacer};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_settings_view(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sections: [(SettingsSection, IconName, &str); 12] = [
            (SettingsSection::General, IconName::Settings, i18n::text(lang, "settings.general")),
            (SettingsSection::Appearance, IconName::Palette, i18n::text(lang, "settings.appearance")),
            (SettingsSection::Agents, IconName::Bot, i18n::text(lang, "settings.agents")),
            (SettingsSection::Notifications, IconName::Bell, i18n::text(lang, "settings.notifications")),
            (SettingsSection::KeyboardShortcuts, IconName::Keyboard, i18n::text(lang, "settings.shortcuts")),
            (SettingsSection::Plugins, IconName::Plug, i18n::text(lang, "settings.plugins")),
            (SettingsSection::Browser, IconName::Globe, i18n::text(lang, "settings.browser")),
            (SettingsSection::ModelsAndProviders, IconName::SlidersHorizontal, i18n::text(lang, "settings.providers")),
            (SettingsSection::Connections, IconName::Terminal, i18n::text(lang, "settings.connections")),
            (SettingsSection::CodeReview, IconName::Code, i18n::text(lang, "settings.code_review")),
            (SettingsSection::ArchivedChats, IconName::Archive, i18n::text(lang, "settings.archived_chats")),
            (SettingsSection::Worktrees, IconName::GitBranch, i18n::text(lang, "settings.worktrees")),
        ];

        let search_q = self.settings_search_input.read(cx).value().trim().to_owned();
        let search_active = !search_q.is_empty();
        let search_hits = if search_active { search_settings_items(&search_q) } else { Vec::new() };
        let translucent = self.state.preferences.translucent_sidebar;
        let sb = SidebarSurface::resolve(p, translucent);
        let nav_bg = translucent_sidebar_bg(p, translucent, self.state.preferences.windows_backdrop_material);

        // Left 232px Settings Navigation with top `← Back to app` + ChatGPT-style Global Settings Search (`#3`, `#9`, `#11`, `#45`)
        let mut nav = div()
            .w(px(232.))
            .h_full()
            .flex_shrink_0()
            .p_3()
            .when(cfg!(target_os = "macos"), |el| el.pt(px(40.)))
            .bg(nav_bg)
            .border_r_1()
            .border_color(sb.divider)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .h(px(34.))
                    .mb_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("btn-close-settings")
                            .flex_shrink_0()
                            .h_full()
                            .px_2p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(rgba(0x00000000))
                            .hover(move |s| s.bg(sb.hover_bg).text_color(rgb(p.text_primary)))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(sb.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.return_to_workspace_preserving_scroll(cx);
                            }))
                            .child(lucide(IconName::ArrowLeft, 15., p.text_secondary))
                            .child(match lang {
                                Language::ZhCn => "返回应用",
                                Language::English => "Back to app",
                            }),
                    )
                    .child(window_drag_spacer("drag-settings-nav")),
            )
            .child(
                div()
                    .mb_2()
                    .h_8()
                    .px_2()
                    .rounded_lg()
                    .bg(sb.host_pill_bg)
                    .border_1()
                    .border_color(sb.host_pill_border)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(lucide(IconName::Search, 13., p.text_secondary))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.settings_search_input).bordered(false).appearance(false)))
                    .when(search_active, |el| {
                        el.child(
                            div()
                                .id("btn-settings-search-x")
                                .p_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(move |s| s.bg(sb.icon_hover_bg))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.settings_search_input.update(cx, |i, cx| i.set_value("", window, cx));
                                    cx.notify();
                                }))
                                .child(lucide(IconName::X, 11., p.text_secondary)),
                        )
                    }),
            );

        for (sec, icon, label) in sections {
            let match_count = if search_active { search_hits.iter().filter(|h| h.section == sec).count() } else { 0 };
            if search_active && match_count == 0 {
                continue;
            }
            let active = !search_active && self.state.settings_section == sec;
            nav = nav.child(
                div()
                    .id(SharedString::from(format!("set-sec-{sec:?}")))
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if active { sb.active_border } else { rgba(0x00000000) })
                    .bg(if active { sb.active_bg } else { rgba(0x00000000) })
                    .hover(move |s| s.bg(if active { sb.active_bg } else { sb.hover_bg }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                    .text_color(if active || search_active { rgb(p.text_primary) } else { sb.text_secondary })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active_overlay = ActiveOverlay::None;
                        this.shortcut_capturing = false;
                        this.settings_search_input.update(cx, |i, cx| i.set_value("", window, cx));
                        this.state.open_settings(Some(sec));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(lucide(icon, 15., if active { p.text_primary } else { p.text_secondary }))
                            .child(div().truncate().child(label.to_owned())),
                    )
                    .when(search_active, |el| {
                        el.child(
                            div()
                                .h(px(19.))
                                .px_1p5()
                                .rounded_full()
                                .bg(sb.pill_bg)
                                .border_1()
                                .border_color(sb.pill_border)
                                .flex()
                                .items_center()
                                .text_size(px(10.5))
                                .line_height(px(15.))
                                .text_color(sb.pill_text)
                                .child(match_count.to_string()),
                        )
                    }),
            );
        }

        let content: AnyElement = if search_active {
            self.render_settings_search_results(&search_q, p, cx)
        } else {
            match self.state.settings_section {
                SettingsSection::General => self.render_settings_general(p, cx).into_any_element(),
                SettingsSection::ArchivedChats => self.render_settings_archived(p, cx).into_any_element(),
                SettingsSection::Appearance => self.render_settings_appearance(p, cx).into_any_element(),
                SettingsSection::Agents => self.render_settings_agents(p, cx).into_any_element(),
                SettingsSection::Notifications => self.render_settings_notifications(p, cx).into_any_element(),
                SettingsSection::KeyboardShortcuts => self.render_settings_shortcuts(p, cx).into_any_element(),
                SettingsSection::Plugins => self.render_settings_plugins(p, cx).into_any_element(),
                SettingsSection::Browser => self.render_settings_browser(p, cx).into_any_element(),
                SettingsSection::ModelsAndProviders => self.render_settings_providers(p, cx).into_any_element(),
                SettingsSection::Connections => self.render_settings_hosts(p, cx).into_any_element(),
                SettingsSection::CodeReview => self.render_settings_code_review(p, cx).into_any_element(),
                SettingsSection::Worktrees => self.render_settings_worktrees(p, cx).into_any_element(),
            }
        };

        let max_content_w = if self.state.settings_section == SettingsSection::ModelsAndProviders {
            px(960.)
        } else {
            px(760.)
        };
        let reduce = self.state.preferences.effective_reduce_motion();
        let page_anim_id = SharedString::from(format!("settings-page-{:?}-{:?}", self.state.settings_section, self.state.browser_settings_subpage));
        let page_inner = div().w_full().max_w(max_content_w).mx_auto().flex().flex_col().gap_5().child(content);
        let animated_page: AnyElement = if reduce {
            page_inner.into_any_element()
        } else {
            page_inner
                .with_animation(page_anim_id, Animation::new(Duration::from_millis(145)).with_easing(ease_out_cubic), |el, delta| {
                    el.opacity(0.35 + 0.65 * delta).mt(px((1.0 - delta) * 6.0))
                })
                .into_any_element()
        };

        let show_win_controls = uses_custom_window_controls(self.state.preferences.window_titlebar_style);
        let settings_top_bar = div()
            .h(px(40.))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(window_drag_spacer("drag-settings-content"))
            .when(show_win_controls, |el| el.child(render_window_controls(self.is_window_maximized, p, cx)));

        div().flex_1().min_h_0().size_full().flex().child(nav).child(
            div()
                .flex_1()
                .min_h_0()
                .bg(rgb(p.canvas_bg))
                .flex()
                .flex_col()
                .child(settings_top_bar)
                .child(div().id("settings-scroll").flex_1().min_h_0().overflow_y_scroll().px_8().pb_8().pt_2().child(animated_page)),
        )
    }
}
