use akmux_core::core::catalog::{CodexCatalog, CodexModel, ReasoningEffortLevel, TruncationPolicy, INPUT_MODALITIES, REASONING_EFFORTS, TRUNCATION_MODES, VERBOSITY_LEVELS};
use akmux_core::core::model::Language;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{Map, Value};

use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{glass_inset_panel, glass_pill_button, Palette, PillVariant};

pub struct ModelDraft
{
    pub slug: Entity<InputState>,
    pub display_name: Entity<InputState>,
    pub description: Entity<InputState>,
    pub context_window: Entity<InputState>,
    pub max_context_window: Entity<InputState>,
    pub effective_percent: Entity<InputState>,
    pub default_reasoning_effort: String,
    pub supported_reasoning_efforts: Vec<ReasoningEffortLevel>,
    pub input_modalities: Vec<String>,
    pub truncation_mode: String,
    pub truncation_limit: Entity<InputState>,
    pub supports_parallel_tool_calls: bool,
    pub support_verbosity: bool,
    pub default_verbosity: String,
    pub supports_search_tool: bool,
    pub is_default: bool,
    pub extra: Map<String, Value>,
}

impl ModelDraft
{
    fn from_model<V>(window: &mut Window, cx: &mut Context<V>, model: &CodexModel) -> Self
    {
        let supported_reasoning_efforts = model
            .supported_reasoning_efforts
            .iter()
            .map(|level| ReasoningEffortLevel::new(&level.effort, &level.description))
            .collect();
        let truncation_mode = if TRUNCATION_MODES.contains(&model.truncation_policy.mode.as_str()) {
            model.truncation_policy.mode.clone()
        } else {
            "tokens".to_owned()
        };
        Self {
            slug: make_input(window, cx, &model.slug, "gpt-5.2-custom"),
            display_name: make_input(window, cx, &model.display_name, "Custom Model"),
            description: make_input(window, cx, &model.description, "Third-party Responses API model"),
            context_window: make_input(window, cx, &model.context_window.to_string(), "128000"),
            max_context_window: make_input(window, cx, &model.max_context_window.map(|v| v.to_string()).unwrap_or_default(), "200000"),
            effective_percent: make_input(window, cx, &model.effective_context_window_percent.to_string(), "95"),
            default_reasoning_effort: model.default_reasoning_effort.clone(),
            supported_reasoning_efforts,
            input_modalities: if model.input_modalities.is_empty() {
                vec!["text".to_owned()]
            } else {
                model.input_modalities.clone()
            },
            truncation_mode,
            truncation_limit: make_input(window, cx, &model.truncation_policy.limit.to_string(), "10000"),
            supports_parallel_tool_calls: model.supports_parallel_tool_calls,
            support_verbosity: model.support_verbosity,
            default_verbosity: model.default_verbosity.clone().unwrap_or_else(|| "medium".to_owned()),
            supports_search_tool: model.supports_search_tool,
            is_default: model.is_default,
            extra: model.extra.clone(),
        }
    }

    fn insert_supported_effort(&mut self, effort: &str)
    {
        if self.supported_reasoning_efforts.iter().any(|item| item.effort == effort) {
            return;
        }
        let target_rank = REASONING_EFFORTS.iter().position(|item| *item == effort).unwrap_or(usize::MAX);
        let insert_at = self
            .supported_reasoning_efforts
            .iter()
            .position(|existing| {
                let rank = REASONING_EFFORTS.iter().position(|item| *item == existing.effort).unwrap_or(usize::MAX);
                rank > target_rank
            })
            .unwrap_or(self.supported_reasoning_efforts.len());
        self.supported_reasoning_efforts.insert(insert_at, ReasoningEffortLevel::with_default_description(effort));
    }

    fn to_model(&self, language: Language, cx: &App) -> Result<CodexModel, String>
    {
        let slug = self.slug.read(cx).value().to_string();
        let display_name = self.display_name.read(cx).value().to_string();
        let description = self.description.read(cx).value().to_string();
        let cw_str = self.context_window.read(cx).value().to_string();
        let context_window = cw_str.trim().parse::<u64>().map_err(|_| match language {
            Language::ZhCn => format!("无效的 context_window：{cw_str}"),
            Language::English => format!("Invalid context_window: {cw_str}"),
        })?;
        let max_cw_str = self.max_context_window.read(cx).value().to_string();
        let max_context_window = if max_cw_str.trim().is_empty() {
            None
        } else {
            Some(max_cw_str.trim().parse::<u64>().map_err(|_| match language {
                Language::ZhCn => format!("无效的 max_context_window：{max_cw_str}"),
                Language::English => format!("Invalid max_context_window: {max_cw_str}"),
            })?)
        };
        let eff_str = self.effective_percent.read(cx).value().to_string();
        let effective_context_window_percent = if eff_str.trim().is_empty() {
            100
        } else {
            eff_str.trim().parse::<u8>().map_err(|_| match language {
                Language::ZhCn => format!("无效的 effective_context_window_percent：{eff_str}"),
                Language::English => format!("Invalid effective_context_window_percent: {eff_str}"),
            })?
        };
        let limit_str = self.truncation_limit.read(cx).value().to_string();
        let limit = limit_str.trim().parse::<u64>().map_err(|_| match language {
            Language::ZhCn => format!("无效的 truncation_policy.limit：{limit_str}"),
            Language::English => format!("Invalid truncation_policy.limit: {limit_str}"),
        })?;
        Ok(CodexModel {
            slug: slug.trim().to_owned(),
            display_name: display_name.trim().to_owned(),
            description: description.trim().to_owned(),
            context_window,
            max_context_window,
            effective_context_window_percent,
            default_reasoning_effort: self.default_reasoning_effort.clone(),
            supported_reasoning_efforts: self.supported_reasoning_efforts.clone(),
            input_modalities: self.input_modalities.clone(),
            supports_parallel_tool_calls: self.supports_parallel_tool_calls,
            support_verbosity: self.support_verbosity,
            default_verbosity: if self.support_verbosity { Some(self.default_verbosity.clone()) } else { None },
            supports_search_tool: self.supports_search_tool,
            truncation_policy: TruncationPolicy {
                mode: self.truncation_mode.clone(),
                limit,
            },
            is_default: self.is_default,
            extra: self.extra.clone(),
        })
    }
}

pub struct CatalogEditorState
{
    pub enabled: bool,
    pub raw_mode: bool,
    pub models: Vec<ModelDraft>,
    pub selected_index: usize,
    pub raw_json: Entity<TextareaState>,
    pub error: Option<String>,
    pub extra: Map<String, Value>,
}

impl CatalogEditorState
{
    pub fn new<V>(window: &mut Window, cx: &mut Context<V>, catalog: Option<&CodexCatalog>) -> Self
    {
        let raw_text = catalog.and_then(|c| serde_json::to_string_pretty(c).ok()).unwrap_or_default();
        let raw_json = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            if !raw_text.is_empty() {
                state = state.default_value(raw_text);
            }
            state
        });
        let models = catalog
            .map(|c| c.models.iter().map(|m| ModelDraft::from_model(window, cx, m)).collect())
            .unwrap_or_default();
        Self {
            enabled: catalog.is_some(),
            raw_mode: false,
            models,
            selected_index: 0,
            raw_json,
            error: None,
            extra: catalog.map(|c| c.extra.clone()).unwrap_or_default(),
        }
    }

    pub fn add_starter_model<V>(&mut self, window: &mut Window, cx: &mut Context<V>)
    {
        let existing_slugs: std::collections::BTreeSet<String> = self.models.iter().map(|m| m.slug.read(cx).value().trim().to_owned()).collect();
        let (slug, display_name) = if !existing_slugs.contains("custom-model") {
            ("custom-model".to_owned(), "Custom Model".to_owned())
        } else {
            let mut n = 2usize;
            while existing_slugs.contains(&format!("custom-model-{n}")) {
                n += 1;
            }
            (format!("custom-model-{n}"), format!("Custom Model {n}"))
        };
        let is_default = self.models.is_empty();
        let model = CodexModel {
            slug,
            display_name,
            description: "Third-party Responses API model".to_owned(),
            context_window: 128000,
            max_context_window: Some(200000),
            effective_context_window_percent: 95,
            default_reasoning_effort: "medium".to_owned(),
            supported_reasoning_efforts: vec![
                ReasoningEffortLevel::with_default_description("low"),
                ReasoningEffortLevel::with_default_description("medium"),
                ReasoningEffortLevel::with_default_description("high"),
            ],
            input_modalities: vec!["text".to_owned(), "image".to_owned()],
            supports_parallel_tool_calls: true,
            support_verbosity: false,
            default_verbosity: None,
            supports_search_tool: false,
            truncation_policy: TruncationPolicy::default(),
            is_default,
            extra: Default::default(),
        };
        self.models.push(ModelDraft::from_model(window, cx, &model));
        self.selected_index = self.models.len() - 1;
        self.enabled = true;
        self.error = None;
    }

    pub fn remove_selected(&mut self)
    {
        if self.models.is_empty() {
            return;
        }
        let idx = self.selected_index.min(self.models.len() - 1);
        let was_default = self.models[idx].is_default;
        self.models.remove(idx);
        if was_default && !self.models.is_empty() {
            self.models[0].is_default = true;
        }
        self.selected_index = idx.min(self.models.len().saturating_sub(1));
    }

    pub fn set_default(&mut self, index: usize)
    {
        for (i, model) in self.models.iter_mut().enumerate() {
            model.is_default = i == index;
        }
    }

    pub fn switch_to_raw<V>(&mut self, language: Language, window: &mut Window, cx: &mut Context<V>)
    {
        if self.raw_mode {
            return;
        }
        self.error = None;
        if self.models.is_empty() {
            self.raw_json.update(cx, |state, cx| state.set_value("", window, cx));
            self.raw_mode = true;
            return;
        }
        match self.build_from_form(language, cx) {
            Ok(Some(catalog)) => {
                if let Ok(text) = serde_json::to_string_pretty(&catalog) {
                    self.raw_json.update(cx, |state, cx| state.set_value(text, window, cx));
                }
                self.raw_mode = true;
            }
            Ok(None) => {
                self.raw_mode = true;
            }
            Err(error) => {
                self.error = Some(error);
            }
        }
    }

    pub fn switch_to_form<V>(&mut self, language: Language, window: &mut Window, cx: &mut Context<V>)
    {
        if !self.raw_mode {
            return;
        }
        let raw = self.raw_json.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.models.clear();
            self.selected_index = 0;
            self.error = None;
            self.raw_mode = false;
            return;
        }
        match CodexCatalog::from_codex_json(raw.as_bytes(), None) {
            Ok(catalog) => {
                self.models = catalog.models.iter().map(|m| ModelDraft::from_model(window, cx, m)).collect();
                self.extra = catalog.extra;
                self.selected_index = 0;
                self.error = None;
                self.raw_mode = false;
            }
            Err(error) => {
                self.error = Some(i18n::localized_error(language, &error));
            }
        }
    }

    pub fn to_catalog(&self, language: Language, cx: &App) -> Result<Option<CodexCatalog>, String>
    {
        if !self.enabled {
            return Ok(None);
        }
        if self.raw_mode {
            let raw = self.raw_json.read(cx).value().to_string();
            if raw.trim().is_empty() {
                return Err(match language {
                    Language::ZhCn => "Codex Catalog 启用后至少需要一个模型。".to_owned(),
                    Language::English => "Codex Catalog must contain at least one model.".to_owned(),
                });
            }
            let catalog = CodexCatalog::from_codex_json(raw.as_bytes(), None).map_err(|error| i18n::localized_error(language, &error))?;
            Ok(Some(catalog))
        } else {
            let catalog = self.build_from_form(language, cx)?;
            if let Some(ref catalog) = catalog {
                catalog.validate().map_err(|error| i18n::localized_error(language, &error))?;
            }
            Ok(catalog)
        }
    }

    fn build_from_form(&self, language: Language, cx: &App) -> Result<Option<CodexCatalog>, String>
    {
        if !self.enabled {
            return Ok(None);
        }
        if self.models.is_empty() {
            return Err(match language {
                Language::ZhCn => "Codex Catalog 至少需要包含一个模型。".to_owned(),
                Language::English => "Codex Catalog must contain at least one model.".to_owned(),
            });
        }
        let mut models = Vec::with_capacity(self.models.len());
        for draft in &self.models {
            models.push(draft.to_model(language, cx)?);
        }
        Ok(Some(CodexCatalog {
            models,
            extra: self.extra.clone(),
        }))
    }

    pub fn snapshot(&self, cx: &App) -> String
    {
        if !self.enabled {
            return "disabled".to_owned();
        }
        if self.raw_mode {
            let raw = self.raw_json.read(cx).value().to_string();
            if let Ok(catalog) = CodexCatalog::from_codex_json(raw.as_bytes(), None) {
                if let Ok(json) = serde_json::to_string(&catalog) {
                    return format!("json:{json}");
                }
            }
            return format!("raw:{raw}");
        }
        if let Ok(Some(catalog)) = self.build_from_form(Language::English, cx) {
            if let Ok(json) = serde_json::to_string(&catalog) {
                return format!("json:{json}");
            }
        }
        let mut out = format!("form:{}:", self.models.len());
        for draft in &self.models {
            let efforts: Vec<String> = draft.supported_reasoning_efforts.iter().map(|item| item.effort.clone()).collect();
            out.push_str(&format!(
                "[{}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{}:{}|{}|{}|{}|{}|{}]",
                draft.slug.read(cx).value(),
                draft.display_name.read(cx).value(),
                draft.description.read(cx).value(),
                draft.context_window.read(cx).value(),
                draft.max_context_window.read(cx).value(),
                draft.effective_percent.read(cx).value(),
                draft.default_reasoning_effort,
                efforts,
                draft.input_modalities,
                draft.truncation_mode,
                draft.truncation_limit.read(cx).value(),
                draft.supports_parallel_tool_calls,
                draft.support_verbosity,
                draft.default_verbosity,
                draft.supports_search_tool,
                draft.is_default,
            ));
        }
        out
    }
}

pub fn render_catalog_section<V: Render>(
    state: &CatalogEditorState,
    p: Palette,
    language: Language,
    cx: &mut Context<V>,
    mutate: impl Fn(&mut V, &mut Window, &mut Context<V>, Box<dyn FnOnce(&mut CatalogEditorState, &mut Window, &mut Context<V>)>) + Clone + 'static,
) -> AnyElement
{
    let tr = |key: &str| i18n::text(language, key);
    let enabled = state.enabled;
    let raw_mode = state.raw_mode;

    let m_toggle = mutate.clone();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Switch::new("catalog-enable-switch").checked(enabled).on_change(cx.listener(move |this, next, window, cx| {
                    let next = *next;
                    m_toggle(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, window, cx| {
                            cat.enabled = next;
                            if next && cat.models.is_empty() && !cat.raw_mode {
                                cat.add_starter_model(window, cx);
                            }
                        }),
                    );
                })))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(tr("catalog.enable"))),
        )
        .when(enabled, |row| {
            let m_form = mutate.clone();
            let m_raw = mutate.clone();
            row.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        glass_pill_button("catalog-mode-form", p, PillVariant::Glass, !raw_mode)
                            .child(tr("catalog.mode_form"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                m_form(this, window, cx, Box::new(move |cat, window, cx| cat.switch_to_form(language, window, cx)));
                            })),
                    )
                    .child(
                        glass_pill_button("catalog-mode-raw", p, PillVariant::Glass, raw_mode)
                            .child(tr("catalog.mode_json"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                m_raw(this, window, cx, Box::new(move |cat, window, cx| cat.switch_to_raw(language, window, cx)));
                            })),
                    ),
            )
        });

    let mut container = glass_inset_panel(div().flex().flex_col().gap_3().p_3().w_full(), p).child(header);

    if let Some(error) = &state.error {
        container = container.child(
            div()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(p.danger)
                .text_xs()
                .text_color(p.danger)
                .child(error.clone()),
        );
    }

    if !enabled {
        return container.into_any_element();
    }

    if raw_mode {
        return container.child(Textarea::new(&state.raw_json).h(px(220.))).into_any_element();
    }

    // Structured model list + add button
    let mut model_tabs = div().flex().items_center().gap_1p5().flex_wrap();
    for (index, model) in state.models.iter().enumerate() {
        let label = {
            let slug = model.slug.read(cx).value().to_string();
            if slug.trim().is_empty() {
                format!("{} {}", tr("catalog.model_tab"), index + 1)
            } else {
                slug
            }
        };
        let selected = index == state.selected_index;
        let is_default = model.is_default;
        let m_sel = mutate.clone();
        model_tabs = model_tabs.child(
            glass_pill_button(format!("catalog-model-{index}"), p, PillVariant::Glass, selected)
                .when(is_default, |pill| pill.child(icons::icon(IconName::StarFill, 11., p.amber)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    m_sel(this, window, cx, Box::new(move |cat, _, _| cat.selected_index = index));
                })),
        );
    }

    let m_add = mutate.clone();
    model_tabs = model_tabs.child(
        glass_pill_button("catalog-add-model", p, PillVariant::Ghost, false)
            .child(icons::icon(IconName::Plus, 12., p.accent))
            .child(if state.models.is_empty() {
                tr("catalog.insert_starter")
            } else {
                tr("catalog.add_model")
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                m_add(this, window, cx, Box::new(|cat, window, cx| cat.add_starter_model(window, cx)));
            })),
    );
    container = container.child(model_tabs);

    let Some(selected) = state.models.get(state.selected_index) else {
        return container.into_any_element();
    };
    let idx = state.selected_index;
    let m_def = mutate.clone();
    let m_rem = mutate.clone();

    let model_header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .when(selected.is_default, |row| {
                    row.child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.panel_strong)
                            .border_1()
                            .border_color(p.amber)
                            .text_xs()
                            .text_color(p.amber)
                            .child(tr("catalog.default_badge")),
                    )
                })
                .when(!selected.is_default, |row| {
                    row.child(
                        glass_pill_button("catalog-set-default", p, PillVariant::Glass, false)
                            .child(icons::icon(IconName::Star, 12., p.amber))
                            .child(tr("catalog.set_default"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                m_def(this, window, cx, Box::new(move |cat, _, _| cat.set_default(idx)));
                            })),
                    )
                }),
        )
        .child(
            glass_pill_button("catalog-remove-model", p, PillVariant::Danger, false)
                .child(icons::icon(IconName::Delete, 12., p.danger))
                .child(tr("catalog.remove_model"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    m_rem(this, window, cx, Box::new(|cat, _, _| cat.remove_selected()));
                })),
        );

    let row_identity = div()
        .flex()
        .gap_3()
        .w_full()
        .child(labeled_input(tr("catalog.slug"), &selected.slug, p).flex_1())
        .child(labeled_input(tr("catalog.display_name"), &selected.display_name, p).flex_1());

    let row_windows = div()
        .flex()
        .gap_3()
        .w_full()
        .child(labeled_input(tr("catalog.context_window"), &selected.context_window, p).flex_1())
        .child(labeled_input(tr("catalog.max_context_window"), &selected.max_context_window, p).flex_1())
        .child(labeled_input(tr("catalog.effective_percent"), &selected.effective_percent, p).w(px(120.)));

    let mut default_effort_row = div().flex().items_center().gap_1p5().flex_wrap();
    for effort in REASONING_EFFORTS {
        let active = selected.default_reasoning_effort == effort;
        let m_eff = mutate.clone();
        default_effort_row = default_effort_row.child(
            glass_pill_button(format!("def-effort-{effort}"), p, PillVariant::Glass, active)
                .child(effort)
                .on_click(cx.listener(move |this, _, window, cx| {
                    m_eff(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, _, _| {
                            if let Some(m) = cat.models.get_mut(idx) {
                                m.default_reasoning_effort = effort.to_owned();
                                if !m.supported_reasoning_efforts.is_empty() && !m.supported_reasoning_efforts.iter().any(|item| item.effort == effort) {
                                    m.insert_supported_effort(effort);
                                }
                            }
                        }),
                    );
                })),
        );
    }

    let mut supported_effort_pills = div().flex().items_center().gap_1p5().flex_wrap();
    for effort in REASONING_EFFORTS {
        let active = selected.supported_reasoning_efforts.iter().any(|item| item.effort == effort);
        let m_sup = mutate.clone();
        supported_effort_pills = supported_effort_pills.child(glass_pill_button(format!("sup-effort-{effort}"), p, PillVariant::Glass, active).child(effort).on_click(
            cx.listener(move |this, _, window, cx| {
                m_sup(
                    this,
                    window,
                    cx,
                    Box::new(move |cat, _, _| {
                        if let Some(m) = cat.models.get_mut(idx) {
                            if let Some(pos) = m.supported_reasoning_efforts.iter().position(|item| item.effort == effort) {
                                m.supported_reasoning_efforts.remove(pos);
                                if m.default_reasoning_effort == effort {
                                    if let Some(first) = m.supported_reasoning_efforts.first() {
                                        m.default_reasoning_effort = first.effort.clone();
                                    }
                                }
                            } else {
                                m.insert_supported_effort(effort);
                            }
                        }
                    }),
                );
            }),
        ));
    }
    let supported_effort_section = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(supported_effort_pills)
        .child(div().text_xs().text_color(p.muted).child(tr("catalog.reasoning_descriptions_hint")));

    let mut modalities_row = div().flex().items_center().gap_1p5().flex_wrap();
    for modality in INPUT_MODALITIES {
        let active = selected.input_modalities.iter().any(|item| item == modality);
        let m_mod = mutate.clone();
        modalities_row = modalities_row.child(
            glass_pill_button(format!("mod-{modality}"), p, PillVariant::Glass, active)
                .child(modality)
                .on_click(cx.listener(move |this, _, window, cx| {
                    m_mod(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, _, _| {
                            if let Some(m) = cat.models.get_mut(idx) {
                                if let Some(pos) = m.input_modalities.iter().position(|item| item == modality) {
                                    if m.input_modalities.len() > 1 {
                                        m.input_modalities.remove(pos);
                                    }
                                } else {
                                    m.input_modalities.push(modality.to_owned());
                                }
                            }
                        }),
                    );
                })),
        );
    }

    let mut truncation_modes = div().flex().items_center().gap_1p5();
    for mode in TRUNCATION_MODES {
        let active = selected.truncation_mode == mode;
        let m_trunc = mutate.clone();
        truncation_modes = truncation_modes.child(glass_pill_button(format!("trunc-{mode}"), p, PillVariant::Glass, active).child(mode).on_click(cx.listener(
            move |this, _, window, cx| {
                m_trunc(
                    this,
                    window,
                    cx,
                    Box::new(move |cat, _, _| {
                        if let Some(m) = cat.models.get_mut(idx) {
                            m.truncation_mode = mode.to_owned();
                        }
                    }),
                );
            },
        )));
    }
    let truncation_row = div().flex().items_center().gap_3().flex_wrap().child(truncation_modes).child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_xs().text_color(p.muted).child(tr("catalog.truncation_limit")))
            .child(Input::new(&selected.truncation_limit).w(px(130.))),
    );

    let m_par = mutate.clone();
    let m_search = mutate.clone();
    let m_verb = mutate.clone();
    let flags_row = div()
        .flex()
        .items_center()
        .gap_4()
        .flex_wrap()
        .child(
            Switch::new("cat-parallel")
                .checked(selected.supports_parallel_tool_calls)
                .label(tr("catalog.parallel_tools"))
                .on_change(cx.listener(move |this, next, window, cx| {
                    let next = *next;
                    m_par(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, _, _| {
                            if let Some(m) = cat.models.get_mut(idx) {
                                m.supports_parallel_tool_calls = next;
                            }
                        }),
                    );
                })),
        )
        .child(
            Switch::new("cat-search")
                .checked(selected.supports_search_tool)
                .label(tr("catalog.search_tool"))
                .on_change(cx.listener(move |this, next, window, cx| {
                    let next = *next;
                    m_search(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, _, _| {
                            if let Some(m) = cat.models.get_mut(idx) {
                                m.supports_search_tool = next;
                            }
                        }),
                    );
                })),
        )
        .child(
            Switch::new("cat-verbosity")
                .checked(selected.support_verbosity)
                .label(tr("catalog.verbosity"))
                .on_change(cx.listener(move |this, next, window, cx| {
                    let next = *next;
                    m_verb(
                        this,
                        window,
                        cx,
                        Box::new(move |cat, _, _| {
                            if let Some(m) = cat.models.get_mut(idx) {
                                m.support_verbosity = next;
                            }
                        }),
                    );
                })),
        );

    let mut body = container
        .child(model_header)
        .child(row_identity)
        .child(labeled_input(tr("catalog.description"), &selected.description, p))
        .child(row_windows)
        .child(field_group(tr("catalog.default_reasoning"), default_effort_row.into_any_element(), p))
        .child(field_group(tr("catalog.supported_reasoning"), supported_effort_section.into_any_element(), p))
        .child(field_group(tr("catalog.modalities"), modalities_row.into_any_element(), p))
        .child(field_group(tr("catalog.truncation_policy"), truncation_row.into_any_element(), p))
        .child(flags_row);

    if selected.support_verbosity {
        let mut verb_row = div().flex().items_center().gap_1p5();
        for level in VERBOSITY_LEVELS {
            let active = selected.default_verbosity == level;
            let m_v = mutate.clone();
            verb_row = verb_row.child(
                glass_pill_button(format!("verb-{level}"), p, PillVariant::Glass, active)
                    .child(level)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        m_v(
                            this,
                            window,
                            cx,
                            Box::new(move |cat, _, _| {
                                if let Some(m) = cat.models.get_mut(idx) {
                                    m.default_verbosity = level.to_owned();
                                }
                            }),
                        );
                    })),
            );
        }
        body = body.child(field_group(tr("catalog.default_verbosity"), verb_row.into_any_element(), p));
    }

    body.child(div().text_xs().text_color(p.muted).child(tr("catalog.common_fields_hint"))).into_any_element()
}

fn labeled_input(label: &str, input: &Entity<InputState>, p: Palette) -> gpui_kit::Div
{
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(p.muted).child(label.to_owned()))
        .child(Input::new(input).w_full())
}

fn field_group(label: &str, content: AnyElement, p: Palette) -> AnyElement
{
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().text_xs().text_color(p.muted).child(label.to_owned()))
        .child(content)
        .into_any_element()
}

fn make_input<V>(window: &mut Window, cx: &mut Context<V>, value: &str, placeholder: &str) -> Entity<InputState>
{
    let value = value.to_owned();
    let placeholder = SharedString::from(placeholder.to_owned());
    cx.new(move |cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder.clone());
        if !value.is_empty() {
            state = state.default_value(value.clone());
        }
        state
    })
}
