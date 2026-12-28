//! Settings → Browser → Password Manager & Autofill (`#2`, `#7`).
//!
//! Clean in-app vault-encrypted password & autofill manager with uniform `h_8()` input/button
//! alignment and zero external native Chromium manager links.

use akmux_protocol::BrowserContactEntry;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_browser_passwords_page(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.browser_ui.pwd_search_input.read(cx).value().trim().to_ascii_lowercase();
        let copied_msg = i18n::text(lang, "toast.copied");

        let filtered_pwds: Vec<_> = self
            .state
            .browser_passwords
            .iter()
            .filter(|pw| query.is_empty() || pw.origin.to_ascii_lowercase().contains(&query) || pw.username.to_ascii_lowercase().contains(&query))
            .cloned()
            .collect();

        let mut pwd_list = div().flex().flex_col().gap_1p5();
        if filtered_pwds.is_empty() {
            pwd_list = pwd_list.child(
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(if self.state.browser_passwords.is_empty() {
                        i18n::pick(lang, "暂无已保存的密码，可在上方添加网站凭据。", "No saved passwords yet. Add credentials above.")
                    } else {
                        i18n::pick(lang, "未找到匹配的网站或用户名", "No matching sites or usernames")
                    }),
            );
        } else {
            for (idx, pw) in filtered_pwds.iter().enumerate() {
                let id_eye = pw.id.clone();
                let id_copy = pw.id.clone();
                let id_del = pw.id.clone();
                let revealed = self.state.revealed_browser_passwords.get(&pw.id).cloned();
                let is_revealed = revealed.is_some();
                let display_secret = revealed.unwrap_or_else(|| "••••••••••••".to_owned());

                pwd_list = pwd_list.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div().flex().items_center().gap_2().child(lucide(IconName::Lock, 12., p.text_secondary)).child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text_primary))
                                            .truncate()
                                            .child(pw.origin.clone()),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(pw.username.clone())
                                        .child("·")
                                        .child(
                                            div()
                                                .text_color(if is_revealed { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                                .child(display_secret),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("brw-pw-eye-{idx}")))
                                        .w(px(28.))
                                        .h(px(28.))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if is_revealed {
                                                this.state.hide_browser_password(&id_eye);
                                            } else {
                                                let _ = this.state.reveal_browser_password(&id_eye);
                                            }
                                            cx.notify();
                                        }))
                                        .child(lucide(if is_revealed { IconName::EyeOff } else { IconName::Eye }, 13., p.text_secondary)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("brw-pw-copy-{idx}")))
                                        .w(px(28.))
                                        .h(px(28.))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Ok(secret) = this.state.reveal_browser_password(&id_copy) {
                                                this.copy_to_clipboard(secret, copied_msg, cx);
                                                if !is_revealed {
                                                    this.state.hide_browser_password(&id_copy);
                                                }
                                            }
                                        }))
                                        .child(lucide(IconName::Copy, 13., p.text_secondary)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("brw-pw-del-{idx}")))
                                        .w(px(28.))
                                        .h(px(28.))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let _ = this.state.delete_browser_password(&id_del);
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::Trash, 13., p.status_error)),
                                ),
                        ),
                );
            }
        }

        let mut contacts_list = div().flex().flex_col().gap_1p5();
        if self.state.browser_contacts.is_empty() {
            contacts_list = contacts_list.child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                lang,
                "暂无自动填充联系信息",
                "No saved autofill contact info",
            )));
        } else {
            for (idx, c) in self.state.browser_contacts.iter().enumerate() {
                let id_del = c.id.clone();
                let line = [c.full_name.as_str(), c.email.as_str(), c.phone.as_str(), c.address.as_str()]
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                contacts_list = contacts_list.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(div().flex_1().min_w_0().truncate().text_color(rgb(p.text_primary)).child(line))
                        .child(
                            div()
                                .id(SharedString::from(format!("brw-ct-del-{idx}")))
                                .w(px(26.))
                                .h(px(26.))
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.state.delete_browser_contact(&id_del);
                                    cx.notify();
                                }))
                                .child(lucide(IconName::Trash, 12., p.status_error)),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.browser_subpage_header(
                i18n::pick(lang, "密码管理器与自动填充", "Password Manager & Autofill"),
                i18n::pick(
                    lang,
                    "密码密文保存在本机 Host 密钥库中；离开此页面后会自动重新隐藏明文",
                    "Secrets are encrypted in the local Host vault and re-masked automatically when leaving this page",
                ),
                p,
                cx,
            ))
            // Add Password Card (uniform `h_8()` + `items_center()`, `#2`)
            .child(self.settings_section_heading(i18n::pick(lang, "添加密码", "Add Password"), p))
            .child(
                self.settings_card(p).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Input::new(&self.browser_ui.pwd_origin_input)))
                        .child(div().w(px(160.)).child(Input::new(&self.browser_ui.pwd_user_input)))
                        .child(div().w(px(150.)).child(Input::new(&self.browser_ui.pwd_pass_input)))
                        .child(self.primary_btn(
                            "btn-brw-pwd-add",
                            i18n::text(lang, "action.save"),
                            p,
                            cx.listener(|this, _, window, cx| {
                                let origin = this.browser_ui.pwd_origin_input.read(cx).value().trim().to_owned();
                                let user = this.browser_ui.pwd_user_input.read(cx).value().trim().to_owned();
                                let pass = this.browser_ui.pwd_pass_input.read(cx).value().to_string();
                                if !origin.is_empty() && !user.is_empty() && this.state.save_browser_password(origin, user, pass).is_ok() {
                                    this.browser_ui.pwd_origin_input.update(cx, |i, cx| i.set_value("", window, cx));
                                    this.browser_ui.pwd_user_input.update(cx, |i, cx| i.set_value("", window, cx));
                                    this.browser_ui.pwd_pass_input.update(cx, |i, cx| i.set_value("", window, cx));
                                }
                                cx.notify();
                            }),
                        )),
                ),
            )
            // Saved Passwords Search + List
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_secondary)).child(match lang {
                        Language::ZhCn => format!("已保存的密码 ({})", self.state.browser_passwords.len()),
                        Language::English => format!("Saved Passwords ({})", self.state.browser_passwords.len()),
                    }))
                    .child(div().w(px(260.)).child(Input::new(&self.browser_ui.pwd_search_input))),
            )
            .child(pwd_list)
            // Autofill Contacts (clean 2-row aligned grid instead of cramped 5-column row, `#2`)
            .child(self.settings_section_heading(i18n::pick(lang, "联系信息（自动填充）", "Contact Info (Autofill)"), p))
            .child(
                self.settings_card(p)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().child(Input::new(&self.browser_ui.contact_name_input)))
                                    .child(div().flex_1().min_w_0().child(Input::new(&self.browser_ui.contact_email_input))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(180.)).child(Input::new(&self.browser_ui.contact_phone_input)))
                                    .child(div().flex_1().min_w_0().child(Input::new(&self.browser_ui.contact_addr_input)))
                                    .child(self.secondary_btn(
                                        "btn-brw-ct-add",
                                        i18n::text(lang, "action.save"),
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            let name = this.browser_ui.contact_name_input.read(cx).value().trim().to_owned();
                                            let email = this.browser_ui.contact_email_input.read(cx).value().trim().to_owned();
                                            let phone = this.browser_ui.contact_phone_input.read(cx).value().trim().to_owned();
                                            let addr = this.browser_ui.contact_addr_input.read(cx).value().trim().to_owned();
                                            if name.is_empty() && email.is_empty() {
                                                return;
                                            }
                                            let entry = BrowserContactEntry {
                                                id: String::new(),
                                                full_name: name,
                                                email,
                                                phone,
                                                address: addr,
                                            };
                                            if this.state.save_browser_contact(entry).is_ok() {
                                                this.browser_ui.contact_name_input.update(cx, |i, cx| i.set_value("", window, cx));
                                                this.browser_ui.contact_email_input.update(cx, |i, cx| i.set_value("", window, cx));
                                                this.browser_ui.contact_phone_input.update(cx, |i, cx| i.set_value("", window, cx));
                                                this.browser_ui.contact_addr_input.update(cx, |i, cx| i.set_value("", window, cx));
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(contacts_list),
            )
    }
}
