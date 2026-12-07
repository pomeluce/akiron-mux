use akmux_core::core::model::{CapabilityState, ProfileMode, SyncState, Target, TargetKind, ToolId, WireProtocol};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{div, hsla, px, AnyElement, Context, Entity, FontWeight};

use super::{sync_color, AkmuxApp, ClaudeModelField, PendingNavigation, WorkbenchTab, SAVED_KEY_MASK};
use crate::gui::catalog_editor;
use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{glass_card, glass_inset_panel, glass_pill_button, glass_toolbar_capsule, Palette, PillVariant};

impl AkmuxApp
{
    pub(super) fn render_workbench(&mut self, tool: ToolId, tab: WorkbenchTab, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let status = self.statuses.get(&tool).cloned();
        let loading_status = self.status_loading && status.is_none();
        let sync = status.as_ref().map(|s| s.sync.clone()).unwrap_or(SyncState::NeverApplied);
        let sync_color = if loading_status { p.muted } else { sync_color(p, &sync) };
        let sync_label = if loading_status { self.tr("status.loading") } else { i18n::sync_text(language, &sync) };
        let version = status.as_ref().and_then(|s| s.detection.as_ref()).and_then(|d| d.version.clone());

        let tabs = [
            (WorkbenchTab::Profiles, self.tr("workbench.tab_profiles")),
            (WorkbenchTab::Preview, self.tr("workbench.tab_preview")),
            (WorkbenchTab::Backups, self.tr("workbench.tab_backups")),
            (WorkbenchTab::Import, self.tr("workbench.tab_import")),
        ];
        let mut tab_bar = glass_toolbar_capsule(div().flex().items_center().gap_1().p_1(), p);
        for (t, label) in tabs {
            tab_bar = tab_bar.child(
                glass_pill_button(format!("wb-tab-{:?}", t), p, PillVariant::Ghost, tab == t)
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_workbench(tool, t, None, false, window, cx);
                    })),
            );
        }

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_1()
            .py_1()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        glass_pill_button("wb-back", p, PillVariant::Glass, false)
                            .child(icons::icon(IconName::ChevronLeft, 13., p.text))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_navigation(PendingNavigation::ToOverview, window, cx);
                            })),
                    )
                    .child(icons::tool_badge(tool, 36., p))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(tool.display_name()))
                                    .when_some(version, |row, v| {
                                        row.child(div().text_xs().text_color(p.muted).child(format!("{}{v}", i18n::text(language, "tool.version"))))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().size(px(7.)).rounded_full().bg(sync_color))
                                    .child(div().text_xs().text_color(sync_color).child(sync_label)),
                            ),
                    ),
            )
            .child(tab_bar);

        let content = match tab {
            WorkbenchTab::Profiles => self.render_profiles_tab(tool, cx),
            WorkbenchTab::Preview => self.render_preview_tab(tool, cx),
            WorkbenchTab::Backups => self.render_backups_tab(tool, cx),
            WorkbenchTab::Import => self.render_import_tab(tool, cx),
        };

        div().flex().flex_col().gap_4().p_5().w_full().child(header).child(content).into_any_element()
    }

    fn render_profiles_tab(&mut self, tool: ToolId, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let Some(editor) = &self.editor else {
            return self.empty_state(self.tr("editor.title"), self.tr("tool.no_profile"));
        };
        let mode = editor.mode;
        let wire = editor.wire;
        let credential_saved = editor.has_saved_key;
        let profile_id = editor.profile_id.clone();
        let error = editor.error.clone();
        let confirm_delete = editor.confirm_delete;
        let inputs = editor.inputs.clone();

        let target_snapshot = self.current_target().cloned();
        let active_profile_id = target_snapshot.as_ref().and_then(|t| t.tool(tool).active_profile_id.clone());
        let profiles = target_snapshot.as_ref().map(|t| t.tool(tool).profiles.clone()).unwrap_or_default();

        let mut profile_list = glass_card(div().flex().flex_col().gap_2().w(px(228.)).flex_shrink_0().p_3(), p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_1()
                .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(self.tr("editor.profiles")))
                .child(
                    glass_pill_button(format!("new-{}", tool.key()), p, PillVariant::Glass, false)
                        .child(icons::icon(IconName::Plus, 11., p.accent))
                        .child(self.tr("editor.new"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_navigation(PendingNavigation::ToNewProfile(tool), window, cx);
                        })),
                ),
        );

        for profile in &profiles {
            let id = profile.id.clone();
            let activate_id = id.clone();
            let selected = profile_id.as_deref() == Some(id.as_str());
            let is_active = active_profile_id.as_deref() == Some(id.as_str());
            profile_list = profile_list.child(
                div()
                    .id(format!("profile-{}", profile.id))
                    .tab_index(0)
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.divider })
                    .bg(if selected { p.panel_strong } else { p.inset_bg })
                    .cursor_pointer()
                    .hover(|style| style.bg(p.panel_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.request_navigation(
                            PendingNavigation::ToWorkbench {
                                tool,
                                tab: WorkbenchTab::Profiles,
                                profile_id: Some(id.clone()),
                                reset_editor: true,
                            },
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(profile.name.clone()))
                            .when(is_active, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(p.panel)
                                        .border_1()
                                        .border_color(p.accent)
                                        .text_xs()
                                        .text_color(p.accent)
                                        .child(self.tr("tool.active_badge")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .mt_1()
                            .child(div().text_xs().text_color(p.muted).child(i18n::mode_name(language, profile.mode)))
                            .when(!is_active, |row| {
                                row.child(
                                    glass_pill_button(format!("activate-{}", activate_id), p, PillVariant::Ghost, false)
                                        .px_2()
                                        .py_0p5()
                                        .child(self.tr("tool.set_active"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.request_navigation(
                                                PendingNavigation::ActivateProfile {
                                                    tool,
                                                    profile_id: activate_id.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    ),
            );
        }

        let targets_list = self.visible_targets();
        let mut form = glass_card(div().flex().flex_col().gap_4().flex_1().min_w(px(0.)).p_5(), p);

        if targets_list.len() > 1 {
            let mut env_row = div().flex().items_center().gap_1p5().flex_wrap();
            for env_target in targets_list {
                let tid = env_target.id.clone();
                let is_current = self.selected_target.as_deref() == Some(tid.as_str());
                env_row = env_row.child(
                    glass_pill_button(format!("wb-env-{}", tid), p, PillVariant::Glass, is_current)
                        .child(icons::icon(
                            if env_target.kind == TargetKind::Wsl {
                                IconName::SquareTerminal
                            } else {
                                IconName::HardDrive
                            },
                            12.,
                            if is_current { p.accent } else { p.muted },
                        ))
                        .child(i18n::target_display_name(language, &env_target))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_navigation(
                                PendingNavigation::SwitchEnv {
                                    target_id: tid.clone(),
                                    tool,
                                    tab: WorkbenchTab::Profiles,
                                },
                                window,
                                cx,
                            );
                        })),
                );
            }
            form = form.child(div().flex().flex_col().gap_1p5().child(self.form_label(self.tr("editor.environment"), p)).child(env_row));
        }

        form = form.child(self.form_field(self.tr("editor.name"), &inputs.name, p)).child(
            glass_inset_panel(div().flex().items_center().gap_1p5().p_1(), p)
                .child(
                    glass_pill_button("mode-official", p, PillVariant::Glass, mode == ProfileMode::Official)
                        .child(self.tr("mode.official"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(editor) = &mut this.editor {
                                editor.mode = ProfileMode::Official;
                                let key_entity = editor.inputs.key.clone();
                                if key_entity.read(cx).value().trim() == SAVED_KEY_MASK {
                                    key_entity.update(cx, |state, cx| state.set_value("", window, cx));
                                }
                            }
                            cx.notify();
                        })),
                )
                .child(
                    glass_pill_button("mode-third-party", p, PillVariant::Glass, mode == ProfileMode::ThirdParty)
                        .child(self.tr("mode.third_party"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(editor) = &mut this.editor {
                                editor.mode = ProfileMode::ThirdParty;
                                let key_entity = editor.inputs.key.clone();
                                if editor.has_saved_key && key_entity.read(cx).value().is_empty() {
                                    key_entity.update(cx, |state, cx| state.set_value(SAVED_KEY_MASK, window, cx));
                                }
                            }
                            cx.notify();
                        })),
                ),
        );

        if mode != ProfileMode::Official {
            let status = self.statuses.get(&tool);
            let antigravity_unsupported = tool == ToolId::Antigravity
                && (target_snapshot
                    .as_ref()
                    .and_then(|t| t.detection(ToolId::Antigravity))
                    .is_some_and(|d| d.capability == CapabilityState::Unsupported)
                    || target_snapshot.as_ref().is_some_and(Target::is_antigravity_gateway_unsupported));

            if antigravity_unsupported {
                let reason = target_snapshot
                    .as_ref()
                    .and_then(|t| t.detection(ToolId::Antigravity))
                    .and_then(|d| d.reason.clone())
                    .map(|r| i18n::localize_runtime_text(language, &r))
                    .unwrap_or_else(|| self.tr("error.unsupported").to_owned());
                form = form.child(
                    glass_inset_panel(div().flex().items_center().gap_2().p_3().border_color(p.warning), p)
                        .child(icons::icon(IconName::TriangleAlert, 14., p.warning))
                        .child(div().text_xs().text_color(p.warning).child(reason)),
                );
            }

            if tool == ToolId::Antigravity {
                if let Some(warnings) = status.map(|s| &s.warnings).filter(|w| !w.is_empty()) {
                    form = form.child(
                        glass_inset_panel(div().flex().flex_col().gap_1().p_3(), p).children(
                            warnings
                                .iter()
                                .map(|w| div().text_xs().text_color(p.warning).child(i18n::localize_runtime_text(language, w))),
                        ),
                    );
                }
            }

            form = form.child(self.form_field(self.tr("editor.url"), &inputs.url, p)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(self.form_label(self.tr("editor.key"), p))
                    .child(Input::new(&inputs.key).w_full())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().text_xs().text_color(if credential_saved { p.success } else { p.muted }).child(if credential_saved {
                                self.tr("editor.key_saved")
                            } else {
                                self.tr("editor.key_missing")
                            }))
                            .when(credential_saved && profile_id.is_some(), |row| {
                                row.child(
                                    glass_pill_button("editor-clear-key", p, PillVariant::Danger, false)
                                        .child(self.tr("editor.clear_key"))
                                        .on_click(cx.listener(|this, _, window, cx| this.clear_editor_secret(window, cx))),
                                )
                            }),
                    ),
            );

            if tool == ToolId::Antigravity {
                form = form.child(
                    div().flex().flex_col().gap_1p5().child(self.form_label(self.tr("editor.wire"), p)).child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                glass_pill_button("wire-genai", p, PillVariant::Glass, wire == WireProtocol::Genai)
                                    .child("genai")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(editor) = &mut this.editor {
                                            editor.wire = WireProtocol::Genai;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                glass_pill_button("wire-openai", p, PillVariant::Glass, wire == WireProtocol::Openai)
                                    .child("openai")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(editor) = &mut this.editor {
                                            editor.wire = WireProtocol::Openai;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
                );
            }

            if tool == ToolId::Codex {
                if let Some(editor) = &self.editor {
                    let catalog_el = catalog_editor::render_catalog_section(&editor.catalog, p, language, cx, |app, window, cx, f| {
                        if let Some(editor) = &mut app.editor {
                            f(&mut editor.catalog, window, cx);
                        }
                        cx.notify();
                    });
                    form = form.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(self.form_label(self.tr("editor.catalog"), p))
                            .child(div().text_xs().text_color(p.muted).child(self.tr("editor.catalog_hint")))
                            .child(catalog_el),
                    );
                }
            }

            if tool == ToolId::ClaudeCode {
                form = form.child(
                    glass_inset_panel(div().flex().flex_col().gap_3().p_3(), p)
                        .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(self.tr("editor.claude_models")))
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .w_full()
                                .child(
                                    div()
                                        .flex_1()
                                        .child(self.render_claude_model_field("claude-model-default", "editor.model", &inputs.model, ClaudeModelField::Model, p, cx)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .child(self.render_claude_model_field("claude-model-opus", "editor.opus", &inputs.opus, ClaudeModelField::Opus, p, cx)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .w_full()
                                .child(div().flex_1().child(self.render_claude_model_field(
                                    "claude-model-sonnet",
                                    "editor.sonnet",
                                    &inputs.sonnet,
                                    ClaudeModelField::Sonnet,
                                    p,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .flex_1()
                                        .child(self.render_claude_model_field("claude-model-haiku", "editor.haiku", &inputs.haiku, ClaudeModelField::Haiku, p, cx)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .w_full()
                                .child(
                                    div()
                                        .flex_1()
                                        .child(self.render_claude_model_field("claude-model-fable", "editor.fable", &inputs.fable, ClaudeModelField::Fable, p, cx)),
                                )
                                .child(div().flex_1().child(self.render_claude_model_field(
                                    "claude-model-subagent",
                                    "editor.subagent",
                                    &inputs.subagent,
                                    ClaudeModelField::Subagent,
                                    p,
                                    cx,
                                ))),
                        ),
                );
            }
        } else {
            form = form.child(
                glass_inset_panel(div().flex().flex_col().gap_1().p_3(), p)
                    .child(div().text_xs().text_color(p.text).child(self.tr("mode.official_hint")))
                    .child(div().text_xs().text_color(p.muted).child(self.tr("editor.official_key_hint"))),
            );
        }

        if let Some(error) = &error {
            form = form.child(
                div()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(p.danger)
                    .text_xs()
                    .text_color(p.danger)
                    .child(error.clone()),
            );
        }

        let sync = self.current_tool_status(tool).map(|s| s.sync.clone());
        let is_corrupt = matches!(sync, Some(SyncState::Corrupt { .. }));
        let is_conflict = matches!(sync, Some(SyncState::ExternalManagedConflict { .. }));

        if is_corrupt {
            form = form.child(
                glass_inset_panel(div().flex().items_center().justify_between().gap_3().p_3().border_color(p.danger), p)
                    .child(div().text_xs().text_color(p.danger).child(self.tr("editor.corrupt_recovery_hint")))
                    .child(
                        glass_pill_button("corrupt-open-backups", p, PillVariant::Danger, false)
                            .child(self.tr("editor.open_backups"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_workbench(tool, WorkbenchTab::Backups, None, false, window, cx);
                            })),
                    ),
            );
        }

        let mut buttons = div().flex().items_center().justify_between().gap_2().flex_wrap().pt_1().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(
                    glass_pill_button("editor-preview", p, PillVariant::Glass, false)
                        .child(self.tr("editor.preview"))
                        .on_click(cx.listener(|this, _, window, cx| this.preview_editor(window, cx))),
                )
                .child(
                    glass_pill_button("editor-save", p, PillVariant::Glass, false)
                        .child(self.tr("editor.save"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_editor(false, false, window, cx);
                        })),
                )
                .when(!is_corrupt, |row| {
                    row.child(
                        glass_pill_button("editor-save-apply", p, PillVariant::Primary, false)
                            .child(icons::icon(IconName::Check, 12., p.accent_text))
                            .child(self.tr("editor.save_apply"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_editor(true, false, window, cx);
                            })),
                    )
                })
                .when(is_conflict && !is_corrupt, |row| {
                    row.child(
                        glass_pill_button("editor-force-apply", p, PillVariant::Warning, false)
                            .child(self.tr("tool.force_apply"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_editor(true, true, window, cx);
                            })),
                    )
                }),
        );

        if profile_id.is_some() {
            buttons = buttons.child(
                glass_pill_button("editor-delete", p, PillVariant::Danger, false)
                    .child(icons::icon(IconName::Delete, 12., p.danger))
                    .child(if confirm_delete { self.tr("editor.delete_confirm") } else { self.tr("editor.delete") })
                    .on_click(cx.listener(|this, _, window, cx| this.delete_editor_profile(window, cx))),
            );
        }
        form = form.child(buttons);

        div().flex().items_start().gap_4().w_full().child(profile_list).child(form).into_any_element()
    }

    fn render_preview_tab(&mut self, tool: ToolId, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        if self.preview_loading {
            return glass_card(div().flex().flex_col().gap_2().p_6().w_full(), p)
                .child(div().text_sm().text_color(p.muted).child(self.tr("status.loading_preview")))
                .into_any_element();
        }
        let preview = self.editor.as_ref().filter(|e| e.tool == tool).and_then(|e| e.preview.clone());
        let preview_error = self.editor.as_ref().filter(|e| e.tool == tool).and_then(|e| e.error.clone());
        let Some(preview) = preview else {
            return glass_card(div().flex().flex_col().gap_2().p_6().w_full(), p)
                .when_some(preview_error.clone(), |card, err| card.child(div().text_xs().text_color(p.danger).child(err)))
                .when(preview_error.is_none(), |card| {
                    card.child(div().text_sm().text_color(p.muted).child(self.tr("editor.preview_select_hint")))
                })
                .into_any_element();
        };
        let preview_profile_id = preview.profile_id.clone();
        let is_corrupt = matches!(preview.sync, SyncState::Corrupt { .. });

        let mut body = glass_card(div().flex().flex_col().gap_3().p_5().w_full(), p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(self.tr("editor.preview")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.muted).child(i18n::sync_text(language, &preview.sync)))
                        .when(!is_corrupt, |row| {
                            let pid = preview_profile_id.clone();
                            row.child(
                                glass_pill_button("preview-apply-now", p, PillVariant::Primary, false)
                                    .child(icons::icon(IconName::Check, 12., p.accent_text))
                                    .child(self.tr("tool.apply"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_profile_id(tool, pid.clone(), false, cx);
                                        this.load_preview_for_workbench(tool, cx);
                                    })),
                            )
                        }),
                ),
        );

        if !preview.files.is_empty() {
            let mut files_box = glass_inset_panel(div().flex().flex_col().gap_1p5().p_3(), p)
                .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(self.tr("editor.preview_files")));
            for file in &preview.files {
                let action = match file.action {
                    "remove" => self.tr("editor.preview_remove"),
                    _ => self.tr("editor.preview_write"),
                };
                files_box = files_box.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(if file.action == "remove" { p.danger } else { p.success }).child(action))
                        .child(div().font_family("monospace").child(file.native_path.clone())),
                );
            }
            body = body.child(files_box);
        }

        if !preview.managed_changes.is_empty() {
            let mut diff_box = div().flex().flex_col().gap_2().child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.tr("editor.preview_changes")),
            );
            for change in &preview.managed_changes {
                diff_box = diff_box.child(
                    glass_inset_panel(div().flex().flex_col().gap_1().p_2p5(), p)
                        .child(div().text_xs().font_family("monospace").child(change.field.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .child(div().text_color(p.muted).child(i18n::localize_runtime_text(language, &change.current)))
                                .child(div().text_color(p.muted).child("→"))
                                .child(div().text_color(p.text).child(i18n::localize_runtime_text(language, &change.desired))),
                        ),
                );
            }
            body = body.child(diff_box);
        }

        if !preview.secret_changes.is_empty() {
            let mut sec_box = glass_inset_panel(div().flex().flex_col().gap_1p5().p_3(), p).child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.tr("editor.preview_secrets")),
            );
            for change in &preview.secret_changes {
                let state = |present: bool| {
                    if present {
                        self.tr("editor.preview_present")
                    } else {
                        self.tr("editor.preview_absent")
                    }
                };
                sec_box = sec_box.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .child(div().font_family("monospace").child(change.field.clone()))
                        .child(div().text_color(p.muted).child(state(change.current_present)))
                        .child(div().text_color(p.muted).child("→"))
                        .child(div().text_color(p.text).child(state(change.desired_present))),
                );
            }
            body = body.child(sec_box);
        }

        for warning in &preview.warnings {
            body = body.child(div().text_xs().text_color(p.warning).child(i18n::localize_runtime_text(language, warning)));
        }

        if preview.files.is_empty() && preview.managed_changes.is_empty() && preview.secret_changes.is_empty() {
            body = body.child(div().text_xs().text_color(p.muted).child(self.tr("editor.preview_none")));
        }

        body.into_any_element()
    }

    fn render_backups_tab(&mut self, tool: ToolId, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let mut list = div().flex().flex_col().gap_3().w_full();
        if self.backups.is_empty() {
            return glass_card(div().p_6().w_full(), p)
                .child(div().text_sm().text_color(p.muted).child(self.tr("backups.empty")))
                .into_any_element();
        }
        for backup in self.backups.clone() {
            let id = backup.id.clone();
            let pending = self.pending_restore.as_deref() == Some(id.as_str());
            let files = backup.files.iter().map(|file| file.original_path.clone()).collect::<Vec<_>>().join(", ");
            let mut row = glass_card(div().flex().flex_col().gap_2p5().p_4().when(pending, |d| d.border_color(p.warning)), p)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(i18n::format_timestamp(&backup.created_at)))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.muted)
                                        .child(format!("{} · {}", i18n::localize_backup_reason(language, &backup.reason), id)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(if backup.contains_secrets {
                                            hsla(p.warning.h, p.warning.s, p.warning.l, 0.18)
                                        } else {
                                            p.inset_bg
                                        })
                                        .border_1()
                                        .border_color(if backup.contains_secrets { p.warning } else { p.divider })
                                        .text_xs()
                                        .text_color(if backup.contains_secrets { p.warning } else { p.muted })
                                        .child(if backup.contains_secrets {
                                            i18n::text(language, "backups.contains_secrets")
                                        } else {
                                            i18n::text(language, "backups.plain")
                                        }),
                                )
                                .when(backup.locked, |row| {
                                    row.child(div().text_xs().text_color(p.success).child(i18n::text(language, "backups.locked")))
                                }),
                        ),
                )
                .child(div().text_xs().font_family("monospace").text_color(p.muted).child(files));

            if pending {
                row = row.child(div().text_xs().text_color(p.warning).child(self.tr("backups.restore_confirm")));
            }
            let lock_label = if backup.locked { self.tr("backups.unlock") } else { self.tr("backups.lock") };
            let locked = backup.locked;
            let lock_id = id.clone();
            let restore_id = id.clone();
            let actions = div()
                .flex()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(
                    glass_pill_button(format!("lock-{}", id), p, PillVariant::Glass, false)
                        .child(lock_label)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_backup_lock(tool, &lock_id, !locked, cx))),
                )
                .child(
                    glass_pill_button(format!("restore-{}", id), p, if pending { PillVariant::Warning } else { PillVariant::Primary }, false)
                        .child(if pending { self.tr("backups.confirm") } else { self.tr("backups.restore") })
                        .on_click(cx.listener(move |this, _, _, cx| this.restore_backup(tool, &restore_id, cx))),
                )
                .when(pending, |row| {
                    row.child(
                        glass_pill_button("restore-cancel", p, PillVariant::Ghost, false)
                            .child(self.tr("backups.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.pending_restore = None;
                                cx.notify();
                            })),
                    )
                });
            row = row.child(actions);
            list = list.child(row);
        }
        list.into_any_element()
    }

    fn render_import_tab(&mut self, tool: ToolId, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        if self.import_loading {
            return glass_card(div().flex().flex_col().gap_2().p_6().w_full(), p)
                .child(div().text_sm().text_color(p.muted).child(self.tr("status.loading_import")))
                .into_any_element();
        }
        let Some(import) = &self.import else {
            return glass_card(div().p_6().w_full(), p)
                .child(div().text_sm().text_color(p.muted).child(self.tr("import.failed")))
                .into_any_element();
        };
        if import.tool != tool {
            return glass_card(div().p_6().w_full(), p)
                .child(div().text_sm().text_color(p.muted).child(self.tr("import.failed")))
                .into_any_element();
        }
        let preview = import.preview.clone();
        let name_input = import.name.clone();
        let import_secret = import.import_secret;
        let error = import.error.clone();

        let mut fields = glass_inset_panel(div().flex().flex_col().gap_1p5().p_3().w_full(), p);
        for (key, value) in &preview.fields {
            fields = fields.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(div().text_xs().text_color(p.muted).child(i18n::localize_import_field_label(language, key)))
                    .child(div().text_xs().font_family("monospace").child(i18n::localize_import_field_value(language, value))),
            );
        }
        let mut warnings = div().flex().flex_col().gap_1();
        for warning in &preview.warnings {
            warnings = warnings.child(div().text_xs().text_color(p.warning).child(i18n::localize_runtime_text(language, warning)));
        }

        glass_card(div().flex().flex_col().gap_4().p_5().w_full(), p)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(self.tr("import.title")))
                            .child(div().text_xs().text_color(p.muted).child(i18n::mode_name(language, preview.mode))),
                    )
                    .child(div().text_xs().text_color(p.muted).child(self.tr("import.hint"))),
            )
            .child(self.form_field(self.tr("import.name"), &name_input, p))
            .child(fields)
            .when(!preview.warnings.is_empty(), |card| card.child(warnings))
            .when_some(error, |card, err| card.child(div().text_xs().text_color(p.danger).child(err)))
            .child(
                Switch::new("import-secret-switch")
                    .checked(import_secret)
                    .label(self.tr("import.secret"))
                    .on_change(cx.listener(|this, next, _, cx| {
                        if let Some(import) = &mut this.import {
                            import.import_secret = *next;
                        }
                        cx.notify();
                    })),
            )
            .child(
                div().flex().items_center().gap_2().child(
                    glass_pill_button("import-confirm", p, PillVariant::Primary, false)
                        .child(icons::icon(IconName::Check, 12., p.accent_text))
                        .child(self.tr("import.confirm"))
                        .on_click(cx.listener(|this, _, window, cx| this.request_navigation(PendingNavigation::ConfirmImport, window, cx))),
                ),
            )
            .into_any_element()
    }

    fn render_claude_model_field(&self, id: &str, label_key: &str, input: &Entity<InputState>, field: ClaudeModelField, p: Palette, cx: &mut Context<Self>) -> AnyElement
    {
        let label = self.tr(label_key);
        let toggle_label = self.tr("editor.context_1m");
        let enabled_1m = self.editor.as_ref().is_some_and(|editor| editor.claude_1m.get(field));
        let bg = if enabled_1m {
            hsla(p.accent.h, p.accent.s, p.accent.l, if p.light { 0.14 } else { 0.22 })
        } else {
            p.inset_bg
        };
        let border = if enabled_1m { p.accent } else { p.divider };
        let fg = if enabled_1m { p.accent } else { p.muted };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div().flex().items_center().justify_between().gap_2().child(self.form_label(label, p)).child(
                    div()
                        .id(format!("{id}-1m"))
                        .tab_index(0)
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .text_xs()
                        .font_weight(if enabled_1m { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |style| style.bg(p.panel_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = &mut this.editor {
                                editor.claude_1m.toggle(field);
                            }
                            cx.notify();
                        }))
                        .child(toggle_label),
                ),
            )
            .child(Input::new(input).w_full())
            .into_any_element()
    }
}
