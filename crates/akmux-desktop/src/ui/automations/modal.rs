//! Create / Edit Scheduled Task Modal — spacious fixed-height layout, crisp coordinated borders,
//! horizontal Settings-style rows, and true floating anchored dropdown menus (`#1`, `#6`, `#8`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::draft::weekday_short;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Horizontal Settings-style option row (left label + optional subtitle, right control) (`#1`).
    pub(in crate::ui) fn schedule_option_row(&self, title: &str, subtitle: Option<&str>, control: impl IntoElement, p: NeutralPalette) -> Div
    {
        div()
            .py_0p5()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(title.to_owned()))
                    .when_some(subtitle, |el, sub| el.child(div().text_xs().text_color(rgb(p.text_secondary)).child(sub.to_owned()))),
            )
            .child(div().flex_shrink_0().child(control))
    }

    /// Fixed-width dropdown trigger button — never expands inline or shifts sibling rows (`#8`).
    /// Its menu floats via `render_schedule_floating_dropdown` anchored directly to this button.
    pub(in crate::ui) fn render_schedule_select_trigger(&self, key: &'static str, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let data = self.schedule_dropdown_options(key);
        let is_open = self.schedule_ui.draft.open_picker.as_deref() == Some(key);
        let anchor_key = format!("sched-dd-anchor-{key}");

        div()
            .id(SharedString::from(format!("sched-dd-{key}")))
            .relative()
            .w(px(264.))
            .h_8()
            .px_2p5()
            .rounded_lg()
            .cursor_pointer()
            .bg(if is_open { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
            .border_1()
            .border_color(if is_open { rgb(p.accent_bg) } else { rgb(p.border_strong) })
            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .on_click(cx.listener(move |this, _, window, cx| {
                let closing = this.schedule_ui.draft.open_picker.as_deref() == Some(key);
                this.schedule_ui.draft.open_picker = if closing { None } else { Some(key.to_owned()) };
                if !closing && key == "bound_thread" {
                    let ph = i18n::pick(this.state.language, "搜索会话、项目或分组…", "Search threads, projects, or groups…");
                    this.dropdown_filter_input.update(cx, |inp, cx| {
                        inp.set_placeholder(ph, window, cx);
                        inp.set_value("", window, cx);
                        inp.focus(window, cx);
                    });
                }
                cx.notify();
            }))
            .child(self.anchor_tracker(anchor_key))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(data.current_agent_icon, |el, ag| el.child(agent_icon(ag, 14., p)))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(rgb(p.text_primary)).child(data.current_label)),
            )
            .child(lucide(IconName::ChevronDown, 12., p.text_secondary))
    }

    /// Floating `deferred` dropdown popover rendered at window root (`akmux-root`, origin `(0, 0)`)
    /// so window-space `anchor_bounds` align pixel-for-pixel directly below (or above) the trigger (`#4`, `#8`).
    pub(in crate::ui) fn render_schedule_floating_dropdown_layer(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        if self.active_overlay != ActiveOverlay::ThreadScheduleModal {
            return None;
        }
        let key = self.schedule_ui.draft.open_picker.as_deref()?;
        let data = self.schedule_dropdown_options(key);
        let anchor_key = format!("sched-dd-anchor-{key}");
        let win = self.get_window_size();
        let win_w = f32::from(win.width).max(640.);
        let win_h = f32::from(win.height).max(480.);
        let is_searchable_thread = key == "bound_thread";
        let est_h = if is_searchable_thread {
            320.0
        } else {
            (data.options.len().min(7) as f32 * 30.0 + 16.0).clamp(64.0, 224.0)
        };

        let (left, menu_w, use_bottom, pos_y, max_h) = match self.get_anchor_bounds(&anchor_key) {
            Some(b) => {
                let anchor_w = f32::from(b.size.width).max(264.0);
                let w = if is_searchable_thread { anchor_w.max(340.0) } else { anchor_w }.min((win_w - 24.0).max(180.0));
                let right_edge = f32::from(b.origin.x) + anchor_w;
                let desired_x = if is_searchable_thread { right_edge - w } else { f32::from(b.origin.x) };
                let x = desired_x.clamp(12., (win_w - w - 12.).max(12.));
                let ay = f32::from(b.origin.y);
                let ah = f32::from(b.size.height);
                let space_below = (win_h - (ay + ah + 4.) - 12.).max(0.);
                let space_above = (ay - 4. - 12.).max(0.);
                if space_below >= est_h || space_below >= space_above {
                    let top = (ay + ah + 4.).clamp(12., (win_h - 120.).max(12.));
                    (x, w, false, top, (win_h - top - 12.).max(120.))
                } else {
                    let bot = (win_h - ay + 4.).clamp(12., (win_h - 120.).max(12.));
                    (x, w, true, bot, (win_h - bot - 12.).max(120.))
                }
            }
            None => {
                let w = if is_searchable_thread { 340.0 } else { 264.0 };
                (((win_w - w) * 0.5).max(12.), w, false, 220., (win_h - 232.).max(120.))
            }
        };

        let menu_panel: AnyElement = if is_searchable_thread {
            self.render_bound_thread_dropdown_panel(menu_w, &data.current_value, p, cx).into_any_element()
        } else {
            let key_owned = key.to_owned();
            let mut list = div()
                .id(SharedString::from(format!("sched-float-list-{key}")))
                .w(px(menu_w))
                .max_h(px(max_h.min(260.)))
                .overflow_y_scroll()
                .p_1p5()
                .rounded_xl()
                .bg(rgb(p.popover_bg))
                .border_1()
                .border_color(rgb(p.border_strong))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_0p5();

            for (oi, opt) in data.options.into_iter().enumerate() {
                let selected = opt.value == data.current_value;
                let k_click = key_owned.clone();
                let val_click = opt.value;
                list = list.child(
                    div()
                        .id(SharedString::from(format!("sched-dd-{key}-{oi}")))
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
                            this.apply_schedule_select_value(&k_click, &val_click);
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
                                .when_some(opt.agent_icon, |el, ag| el.child(agent_icon(ag, 14., p)))
                                .child(div().flex_1().min_w_0().truncate().child(opt.label)),
                        )
                        .when(selected, |el| el.child(lucide(IconName::Check, 11., p.accent_bg))),
                );
            }
            list.into_any_element()
        };

        let positioned = {
            let base = div()
                .id("sched-float-stop")
                .absolute()
                .left(px(left))
                .max_h(px(max_h))
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(menu_panel);
            if use_bottom {
                base.bottom(px(pos_y))
            } else {
                base.top(px(pos_y))
            }
        };

        Some(
            deferred(
                div()
                    .id("sched-float-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.schedule_ui.draft.open_picker = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(positioned),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    /// Enhanced ChatGPT-style Create / Edit Scheduled Task Modal (`#1`, `#6`, `#8`):
    /// - Larger fixed-height dialog (`720px × clamped 540–680px`)
    /// - Crisp unified input/textarea/dropdown borders (`border_strong`)
    /// - Floating anchored dropdown menus (zero layout jump / push-down)
    /// - Flat horizontal Advanced Options section with zero separate dark card background.
    pub(in crate::ui) fn overlay_thread_schedule_modal(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let d = &self.schedule_ui.draft;
        let is_edit = d.editing_id.is_some();
        let modal_title = if is_edit {
            i18n::pick(lang, "编辑定时任务", "Edit Scheduled Task")
        } else {
            i18n::pick(lang, "新建定时任务", "New Scheduled Task")
        };

        let mut weekday_pills = div().flex().flex_wrap().justify_end().gap_1();
        for day in 1..=7u8 {
            let active = d.weekdays.contains(&day);
            weekday_pills = weekday_pills.child(self.seg_btn(
                SharedString::from(format!("sched-dow-{day}")),
                weekday_short(lang, day),
                active,
                p,
                cx.listener(move |this, _, _, cx| {
                    if this.schedule_ui.draft.weekdays.contains(&day) {
                        if this.schedule_ui.draft.weekdays.len() > 1 {
                            this.schedule_ui.draft.weekdays.retain(|&w| w != day);
                        }
                    } else {
                        this.schedule_ui.draft.weekdays.push(day);
                        this.schedule_ui.draft.weekdays.sort_unstable();
                    }
                    cx.notify();
                }),
            ));
        }

        let repeat_kind = d.repeat_kind;
        let win_h = f32::from(self.get_window_size().height).max(560.);
        let fixed_modal_h = (win_h - 88.).clamp(540., 680.);

        let form_body = div()
            .id("sched-modal-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr_2()
            .flex()
            .flex_col()
            .gap_3p5()
            // Task Name (horizontal row)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .w(px(120.))
                            .flex_shrink_0()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::pick(lang, "任务名称", "Task Name")),
                    )
                    .child(div().flex_1().min_w_0().child(Input::new(&self.schedule_ui.title_input))),
            )
            // Task Content (fixed label "任务内容", spacious tall textarea)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::pick(lang, "任务内容", "Task Content")),
                    )
                    .child(div().w_full().min_h(px(148.)).child(Textarea::new(&self.schedule_ui.prompt_input))),
            )
            .child(self.setting_divider(p))
            // Repeat (horizontal left-label right-control)
            .child(self.schedule_option_row(i18n::pick(lang, "重复", "Repeat"), None, self.render_schedule_select_trigger("repeat", p, cx), p))
            .when(matches!(repeat_kind, 0 | 2 | 3), |el| {
                el.child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "时间", "Time"), None, self.render_schedule_select_trigger("time", p, cx), p))
            })
            .when(repeat_kind == 1, |el| {
                el.child(self.setting_divider(p)).child(self.schedule_option_row(
                    i18n::pick(lang, "运行频率", "Frequency"),
                    None,
                    self.render_schedule_select_trigger("interval", p, cx),
                    p,
                ))
            })
            .when(repeat_kind == 3, |el| {
                el.child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "执行星期", "Weekdays"), None, weekday_pills, p))
            })
            .when(repeat_kind == 4, |el| {
                el.child(self.setting_divider(p)).child(self.schedule_option_row(
                    i18n::pick(lang, "Cron 表达式", "Cron Expression"),
                    Some(i18n::pick(lang, "5 位格式：分 时 日 月 周", "5-field: min hour dom mon dow")),
                    div().w(px(264.)).child(Input::new(&self.schedule_ui.cron_input)),
                    p,
                ))
            })
            // Flat Advanced Options Section (no separate dark background)
            .child(self.render_schedule_advanced_section(p, cx));

        self.modal_box(720., modal_title, p, cx).h(px(fixed_modal_h)).child(form_body).child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(rgb(p.border))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.secondary_btn(
                    "btn-sched-cancel",
                    i18n::text(lang, "action.cancel"),
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
                .child(self.primary_btn(
                    "btn-sched-save",
                    i18n::text(lang, "action.save"),
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.submit_schedule_modal(cx);
                    }),
                )),
        )
    }
}
