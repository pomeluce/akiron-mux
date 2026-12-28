//! ChatGPT-style Right Sidebar New Tab Home (`2a`, `2g`, `#10`, `#11`):
//! - Search/URL input box at top (Enter navigates into Browser right in this tab)
//! - `"打开"` (`Open`) section label
//! - Project Space: 4 feature cards (`文件` / `侧边聊天` / `变更` / `终端`), collapsing to Terminal on blank sessions
//! - Session Space: `文件` (isolated per-session directory) only.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::i18n;
use crate::state::RightTabKind;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_right_home_tab(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let is_session_space = self.state.is_session_space_context();
        let is_empty_session = self.state.is_empty_session_context();

        let search_bar = div()
            .px_3()
            .py_1p5()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .flex()
            .items_center()
            .gap_2()
            .child(lucide(IconName::Search, 15., p.text_secondary))
            .child(div().flex_1().min_w_0().child(Input::new(&self.right_search_input).bordered(false).appearance(false)))
            .child(
                div()
                    .id("btn-right-home-go")
                    .w(px(26.))
                    .h(px(26.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(p.secondary_btn_bg))
                    .border_1()
                    .border_color(rgb(p.secondary_btn_border))
                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let q = this.right_search_input.read(cx).value().trim().to_owned();
                        if !q.is_empty() {
                            let _ = this.state.open_browser_from_query(q);
                            this.sync_browser_url_input_from_state(window, cx);
                            this.right_search_input.update(cx, |i, cx| i.set_value("", window, cx));
                            cx.notify();
                        }
                    }))
                    .child(lucide(IconName::ArrowRight, 13., p.text_primary)),
            );

        let mut cards = div().flex().flex_col().gap_2();
        if is_session_space {
            if self.state.active_thread.is_some() {
                cards = cards.child(self.right_home_card(
                    "rcard-files",
                    IconName::Folder,
                    i18n::text(lang, "right.files"),
                    match lang {
                        i18n::Language::ZhCn => "浏览当前会话独立文件夹中生成的脚本与文档",
                        i18n::Language::English => "Browse scripts and documents in this session's isolated folder",
                    },
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.state.transform_active_right_tab(RightTabKind::Files);
                        cx.notify();
                    }),
                ));
            } else {
                cards = cards.child(
                    div()
                        .px_3p5()
                        .py_3()
                        .rounded_xl()
                        .bg(rgb(p.card_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(match lang {
                            i18n::Language::ZhCn => "发送首条消息后，系统将为本会话自动创建独立输出文件夹，可在此直接查看生成的文档与脚本。",
                            i18n::Language::English => "An isolated output folder will be created automatically on first message; you can inspect generated files here.",
                        }),
                );
            }
        } else {
            if !is_empty_session {
                cards = cards
                    .child(self.right_home_card(
                        "rcard-files",
                        IconName::Folder,
                        i18n::text(lang, "right.files"),
                        i18n::text(lang, "right.files_desc"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.transform_active_right_tab(RightTabKind::Files);
                            cx.notify();
                        }),
                    ))
                    .child(self.right_home_card(
                        "rcard-side-chat",
                        IconName::MessageSquare,
                        i18n::text(lang, "right.side_chat"),
                        i18n::text(lang, "right.side_chat_desc"),
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.state.seed_side_chat_defaults_from_composer();
                            let tid = this.state.side_chat_thread.as_ref().map(|t| t.summary.id.clone());
                            this.state.transform_active_right_tab(RightTabKind::SideChat { thread_id: tid });
                            this.side_chat_input.update(cx, |i, cx| i.focus(window, cx));
                            cx.notify();
                        }),
                    ))
                    .child(self.right_home_card(
                        "rcard-changes",
                        IconName::Diff,
                        i18n::text(lang, "right.changes"),
                        i18n::text(lang, "right.changes_desc"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.transform_active_right_tab(RightTabKind::Changes);
                            cx.notify();
                        }),
                    ));
            }

            cards = cards.child(self.right_home_card(
                "rcard-terminal",
                IconName::SquareTerminal,
                i18n::text(lang, "right.terminal"),
                i18n::text(lang, "right.terminal_desc"),
                p,
                cx.listener(|this, _, window, cx| {
                    let pty_id = this.spawn_terminal_tab_id();
                    this.state.transform_active_right_tab(RightTabKind::Terminal { pty_id });
                    this.ensure_active_terminal_spawned(window, cx);
                    cx.notify();
                }),
            ));
        }

        div()
            .id("right-home-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_5()
            .bg(rgb(p.canvas_bg))
            .flex()
            .flex_col()
            .gap_5()
            .child(search_bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .px_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::text(lang, "right.open_label")),
                    )
                    .child(cards),
            )
    }

    fn right_home_card(
        &self,
        id: &'static str,
        icon: IconName,
        title: &'static str,
        subtitle: &'static str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id)
            .px_3p5()
            .py_3()
            .rounded_xl()
            .cursor_pointer()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .hover(|s| s.bg(rgb(p.hover_bg)).border_color(rgb(p.border_strong)))
            .flex()
            .items_center()
            .gap_3()
            .on_click(on_click)
            .child(
                div()
                    .w(px(34.))
                    .h(px(34.))
                    .rounded_lg()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lucide(icon, 16., p.text_primary)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(title))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(subtitle)),
            )
            .child(lucide(IconName::ChevronRight, 14., p.text_secondary))
    }
}
