//! Settings → Browser → Site Settings & Agent Permissions secondary sub-page (`#7`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

fn site_perm_label(lang: Language, perm: BrowserSitePermission) -> &'static str
{
    match (lang, perm) {
        (Language::ZhCn, BrowserSitePermission::Ask) => "每次询问",
        (Language::ZhCn, BrowserSitePermission::Allow) => "允许",
        (Language::ZhCn, BrowserSitePermission::Block) => "阻止",
        (Language::English, BrowserSitePermission::Ask) => "Ask",
        (Language::English, BrowserSitePermission::Allow) => "Allow",
        (Language::English, BrowserSitePermission::Block) => "Block",
    }
}

impl AkironMuxApp
{
    pub(super) fn render_browser_permissions_page(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let sp = &ws.browser_site_permissions;

        let perm_label = match ws.browser_permission_mode {
            BrowserAgentPermissionMode::LocalhostOnly => i18n::text(lang, "set.brw.perm_localhost"),
            BrowserAgentPermissionMode::AskEveryTime => i18n::text(lang, "set.brw.perm_ask"),
            BrowserAgentPermissionMode::Allowlist => i18n::text(lang, "set.brw.perm_allowlist"),
        };

        let mut origins_list = div().flex().flex_wrap().gap_1();
        for (idx, origin) in ws.browser_allowed_origins.iter().enumerate() {
            let orig_rm = origin.clone();
            origins_list = origins_list.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .child(origin.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("ws-rm-orig-{idx}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut next = this.state.host_workspace_settings.clone();
                                next.browser_allowed_origins.retain(|o| o != &orig_rm);
                                let _ = this.state.save_host_workspace_settings(next);
                                cx.notify();
                            }))
                            .child(lucide(IconName::X, 11., p.status_error)),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.browser_subpage_header(
                match lang {
                    Language::ZhCn => "网站设置与 Agent 权限",
                    Language::English => "Site Settings & Agent Permissions",
                },
                match lang {
                    Language::ZhCn => "控制 Agent 自动化访问策略以及网页设备/隐私权限",
                    Language::English => "Control Agent browser automation policies and per-capability site permissions",
                },
                p,
                cx,
            ))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "默认网站工具",
                            Language::English => "Default Site Tools",
                        },
                        match lang {
                            Language::ZhCn => "允许 Agent 自动读取当前打开网页的 DOM 与控制台信息",
                            Language::English => "Allow Agents to inspect active page DOM and console automatically",
                        },
                        self.toggle_btn(
                            "tg-brw-site-tools",
                            ws.browser_default_site_tools,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.browser_default_site_tools = !next.browser_default_site_tools;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.brw.perm_mode"),
                        i18n::text(lang, "set.brw.perm_mode_desc"),
                        self.dropdown_trigger("dd-brw-perm", "browser_permission", perm_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.allow_eval"),
                        i18n::text(lang, "set.ws.allow_eval_desc"),
                        self.toggle_btn(
                            "tg-allow-eval",
                            ws.browser_allow_eval,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.browser_allow_eval = !next.browser_allow_eval;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "网站能力权限",
                    Language::English => "Site Capability Permissions",
                },
                p,
            ))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "摄像头权限",
                            Language::English => "Camera",
                        },
                        "",
                        self.dropdown_trigger("dd-sp-cam", "browser_site_camera", site_perm_label(lang, sp.camera).to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "麦克风权限",
                            Language::English => "Microphone",
                        },
                        "",
                        self.dropdown_trigger("dd-sp-mic", "browser_site_mic", site_perm_label(lang, sp.microphone).to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "位置信息权限",
                            Language::English => "Location",
                        },
                        "",
                        self.dropdown_trigger("dd-sp-loc", "browser_site_location", site_perm_label(lang, sp.location).to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "网站通知权限",
                            Language::English => "Notifications",
                        },
                        "",
                        self.dropdown_trigger(
                            "dd-sp-not",
                            "browser_site_notifications",
                            site_perm_label(lang, sp.notifications).to_owned(),
                            None,
                            false,
                            p,
                            cx,
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "剪贴板权限",
                            Language::English => "Clipboard",
                        },
                        "",
                        self.dropdown_trigger("dd-sp-clp", "browser_site_clipboard", site_perm_label(lang, sp.clipboard).to_owned(), None, false, p, cx),
                        p,
                    )),
            )
            .child(self.settings_section_heading(i18n::text(lang, "set.ws.allowed_origins"), p))
            .child(
                self.settings_card(p).child(origins_list).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.ws_allowed_origin_input)))
                        .child(self.secondary_btn(
                            "btn-add-origin",
                            i18n::text(lang, "set.ws.add_origin"),
                            p,
                            cx.listener(|this, _, window, cx| {
                                let raw = this.ws_allowed_origin_input.read(cx).value().trim().to_owned();
                                if !akmux_protocol::validate_origin_url(&raw) {
                                    let msg = i18n::text(this.state.language, "toast.invalid_origin").to_owned();
                                    this.state.push_toast(ToastLevel::Warning, msg);
                                    cx.notify();
                                    return;
                                }
                                let mut next = this.state.host_workspace_settings.clone();
                                if !next.browser_allowed_origins.contains(&raw) {
                                    next.browser_allowed_origins.push(raw);
                                }
                                if this.state.save_host_workspace_settings(next).is_ok() {
                                    this.ws_allowed_origin_input.update(cx, |i, cx| i.set_value("", window, cx));
                                }
                                cx.notify();
                            }),
                        )),
                ),
            )
    }
}
