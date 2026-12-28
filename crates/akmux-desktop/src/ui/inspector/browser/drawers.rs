//! Built-in Browser collapsible bottom drawers: Console, Downloads, and History (`2b`).

use akmux_protocol::BrowserConsoleLevel;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n;
use crate::state::{BrowserConsoleFilter, BrowserDrawerKind};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

fn format_dl_bytes(bytes: u64) -> String
{
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_browser_drawer(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");

        match self.state.browser_drawer {
            BrowserDrawerKind::None => None,
            BrowserDrawerKind::Console => {
                let filter = self.state.browser_console_filter;
                let mut entries_col = div().id("brw-console-scroll").h(px(160.)).overflow_y_scroll().p_2().flex().flex_col().gap_1();
                for c in self.state.browser_console_entries.iter().rev().filter(|c| match filter {
                    BrowserConsoleFilter::All => true,
                    BrowserConsoleFilter::Error => c.level == BrowserConsoleLevel::Error,
                    BrowserConsoleFilter::Warning => c.level == BrowserConsoleLevel::Warning,
                    BrowserConsoleFilter::Log => matches!(c.level, BrowserConsoleLevel::Log | BrowserConsoleLevel::Info | BrowserConsoleLevel::Debug),
                }) {
                    let col = match c.level {
                        BrowserConsoleLevel::Error => p.status_error,
                        BrowserConsoleLevel::Warning => p.status_warn,
                        _ => p.text_secondary,
                    };
                    entries_col = entries_col.child(
                        div()
                            .text_xs()
                            .text_color(rgb(col))
                            .child(format!("[{}] {}", i18n::console_level_label(lang, c.level), c.message)),
                    );
                }
                for n in &self.state.browser_network_errors {
                    entries_col = entries_col.child(div().text_xs().text_color(rgb(p.status_error)).child(format!("[network] {n}")));
                }
                Some(
                    div()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.sidebar_bg))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_2p5()
                                .py_1p5()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(self.console_filter_pill("cf-all", i18n::text(lang, "browser.filter_all"), BrowserConsoleFilter::All, filter, p, cx))
                                        .child(self.console_filter_pill("cf-err", i18n::text(lang, "browser.filter_err"), BrowserConsoleFilter::Error, filter, p, cx))
                                        .child(self.console_filter_pill("cf-warn", i18n::text(lang, "browser.filter_warn"), BrowserConsoleFilter::Warning, filter, p, cx))
                                        .child(self.console_filter_pill("cf-log", i18n::text(lang, "browser.filter_log"), BrowserConsoleFilter::Log, filter, p, cx)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .id("btn-browser-send-errors")
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(rgb(p.primary_btn_bg))
                                                .text_color(rgb(p.primary_btn_fg))
                                                .text_xs()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let _ = this.state.send_browser_errors_to_agent();
                                                    cx.notify();
                                                }))
                                                .child(i18n::text(lang, "browser.send_errors")),
                                        )
                                        .child(
                                            div()
                                                .id("btn-drawer-close-console")
                                                .p_1()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.state.toggle_browser_drawer(BrowserDrawerKind::None);
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::X, 12., p.text_secondary)),
                                        ),
                                ),
                        )
                        .child(entries_col)
                        .into_any_element(),
                )
            }
            BrowserDrawerKind::Downloads => {
                let mut rows = div().id("brw-downloads-scroll").h(px(170.)).overflow_y_scroll().p_2().flex().flex_col().gap_1();
                if self.state.browser_downloads.is_empty() {
                    rows = rows.child(div().p_2().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "browser.downloads_empty")));
                } else {
                    for (idx, dl) in self.state.browser_downloads.iter().enumerate() {
                        let dl_path = dl.path.clone();
                        rows = rows.child(
                            div()
                                .id(SharedString::from(format!("brw-dl-{idx}")))
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(rgb(p.card_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().text_xs().text_color(rgb(p.text_primary)).truncate().child(dl.file_name.clone()))
                                        .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(format_dl_bytes(dl.size_bytes))),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("brw-dl-copy-{idx}")))
                                        .p_1()
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_to_clipboard(dl_path.clone(), copied_msg, cx);
                                        }))
                                        .child(lucide(IconName::Copy, 12., p.text_secondary)),
                                ),
                        );
                    }
                }
                Some(self.browser_drawer_shell(i18n::text(lang, "browser.downloads"), rows, p, cx))
            }
            BrowserDrawerKind::History => {
                let mut rows = div().id("brw-history-scroll").h(px(170.)).overflow_y_scroll().p_2().flex().flex_col().gap_1();
                if self.state.browser_history.is_empty() {
                    rows = rows.child(div().p_2().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "browser.history_empty")));
                } else {
                    for (idx, h) in self.state.browser_history.iter().enumerate() {
                        let url_go = h.url.clone();
                        rows = rows.child(
                            div()
                                .id(SharedString::from(format!("brw-hist-{idx}")))
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .flex_col()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let _ = this.state.navigate_browser(url_go.clone());
                                    this.sync_browser_url_input_from_state(window, cx);
                                    cx.notify();
                                }))
                                .child(div().text_xs().text_color(rgb(p.text_primary)).truncate().child(h.title.clone()))
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(h.url.clone())),
                        );
                    }
                }
                Some(self.browser_drawer_shell(i18n::text(lang, "browser.history"), rows, p, cx))
            }
        }
    }

    fn browser_drawer_shell(&self, title: &'static str, body: impl IntoElement, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        div()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.sidebar_bg))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(title))
                    .child(
                        div()
                            .id("btn-drawer-close-generic")
                            .p_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.browser_drawer = BrowserDrawerKind::None;
                                this.state.browser_console_open = false;
                                cx.notify();
                            }))
                            .child(lucide(IconName::X, 12., p.text_secondary)),
                    ),
            )
            .child(body)
            .into_any_element()
    }

    fn console_filter_pill(
        &self,
        id: &'static str,
        label: &'static str,
        f: BrowserConsoleFilter,
        current: BrowserConsoleFilter,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let active = f == current;
        div()
            .id(id)
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .bg(if active { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
            .text_xs()
            .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.browser_console_filter = f;
                cx.notify();
            }))
            .child(label)
    }
}
