//! ChatGPT-style Global Settings Search Results View (`#9`).

use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::search_index::{search_settings_items, section_title};
use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_settings_search_results(&self, query: &str, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let hits = search_settings_items(query);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(match lang {
                        Language::ZhCn => format!("搜索设置：“{}”", query.trim()),
                        Language::English => format!("Search settings: \"{}\"", query.trim()),
                    }))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                        Language::ZhCn => format!("找到 {} 项匹配设置，点击即可直达对应配置页", hits.len()),
                        Language::English => format!("{} matching settings — click any result to jump straight there", hits.len()),
                    })),
            )
            .child(self.secondary_btn(
                "btn-clear-settings-search",
                i18n::pick(lang, "清除搜索", "Clear search"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.settings_search_input.update(cx, |i, cx| i.set_value("", window, cx));
                    cx.notify();
                }),
            ));

        if hits.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap_4()
                .child(header)
                .child(
                    self.settings_card(p).child(
                        div()
                            .py_8()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::Search, 20., p.text_secondary))
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                                lang,
                                "未找到匹配的设置项，请尝试其他关键词（如：权限、字体、浏览器、MCP、供应商）。",
                                "No matching settings found. Try keywords like permission, font, browser, MCP, or provider.",
                            ))),
                    ),
                )
                .into_any_element();
        }

        let mut list = div()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .flex()
            .flex_col();

        for (idx, item) in hits.into_iter().enumerate() {
            if idx > 0 {
                list = list.child(div().h(px(1.)).w_full().bg(rgb(p.border)));
            }
            let target_sec = item.section;
            let target_brw = item.browser_subpage;
            let target_plug = item.plugins_tab;
            let title = match lang {
                Language::ZhCn => item.title_zh,
                Language::English => item.title_en,
            };
            let desc = match lang {
                Language::ZhCn => item.desc_zh,
                Language::English => item.desc_en,
            };
            let sec_badge = section_title(lang, target_sec);

            list = list.child(
                div()
                    .id(SharedString::from(format!("set-hit-{idx}")))
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings_search_input.update(cx, |i, cx| i.set_value("", window, cx));
                        this.state.open_settings(Some(target_sec));
                        if let Some(sub) = target_brw {
                            this.state.set_browser_settings_subpage(sub);
                        }
                        if let Some(ptab) = target_plug {
                            this.state.plugins_tab = ptab;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded_lg()
                                    .flex_shrink_0()
                                    .bg(rgb(p.sidebar_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide(item.icon, 14., p.text_primary)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(title))
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(desc)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(rgb(p.sidebar_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_secondary))
                                    .child(sec_badge),
                            )
                            .child(lucide(IconName::ChevronRight, 13., p.text_secondary)),
                    ),
            );
        }

        div().flex().flex_col().gap_4().child(header).child(list).into_any_element()
    }
}
