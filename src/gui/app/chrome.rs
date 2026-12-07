#[cfg(target_os = "linux")]
use akmux_core::core::model::LinuxTitlebarStyle;
use akmux_core::core::model::{Language, ToolId};
#[cfg(target_os = "linux")]
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::IconName;
#[cfg(target_os = "windows")]
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
#[cfg(target_os = "linux")]
use gpui_kit::MouseButton;
#[cfg(target_os = "macos")]
use gpui_kit::WindowControlArea;
#[cfg(target_os = "linux")]
use gpui_kit::WindowControlArea;
use gpui_kit::{div, hsla, px, AnyElement, BoxShadow, Context, FontWeight};
#[cfg(target_os = "linux")]
use gpui_kit::{App, Decorations, MouseMoveEvent, Stateful, Window, WindowButton, WindowButtonLayout, WindowDecorations};

use super::{sync_color, AkmuxApp, Panel, PendingNavigation, WorkbenchTab, RAIL_WIDTH};
use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{glass_inset_panel, glass_rail, Palette};

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinuxChromeMode
{
    Server,
    SystemFallback,
    EmbeddedLeft,
    EmbeddedRight,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
pub(super) struct LinuxWindowButtonState
{
    button: WindowButton,
    enabled: bool,
}

#[cfg(target_os = "linux")]
pub(super) struct LinuxChromeInfo
{
    pub(super) mode: LinuxChromeMode,
    pub(super) left_buttons: Vec<LinuxWindowButtonState>,
    pub(super) right_buttons: Vec<LinuxWindowButtonState>,
}

#[cfg(target_os = "linux")]
fn is_niri_compositor() -> bool
{
    if std::env::var_os("NIRI_SOCKET").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.split(':').any(|part| part.eq_ignore_ascii_case("niri")))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub(super) fn preferred_linux_decorations(style: LinuxTitlebarStyle) -> WindowDecorations
{
    // Niri draws an opaque backing box under Client-Side Decorated windows unless suppressed;
    // requesting Server decorations removes Niri's backing box while keeping full xdg-toplevel
    // window actions working for integrated GTK chrome.
    if is_niri_compositor() {
        WindowDecorations::Server
    } else {
        match style {
            LinuxTitlebarStyle::Embedded => WindowDecorations::Client,
            LinuxTitlebarStyle::System => WindowDecorations::Server,
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_buttons_with_state(buttons: [Option<WindowButton>; gpui_kit::MAX_BUTTONS_PER_SIDE], supported: gpui_kit::WindowControls) -> Vec<LinuxWindowButtonState>
{
    buttons
        .into_iter()
        .flatten()
        .map(|button| {
            let enabled = match button {
                WindowButton::Minimize => supported.minimize,
                WindowButton::Maximize => supported.maximize,
                WindowButton::Close => true,
            };
            LinuxWindowButtonState { button, enabled }
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn render_linux_window_buttons(id_prefix: &str, buttons: &[LinuxWindowButtonState], p: Palette, window: &Window, cx: &mut Context<AkmuxApp>) -> AnyElement
{
    let is_maximized = window.is_maximized();
    let btn_bg = if p.light && !p.opaque { hsla(0., 0., 1., 0.80) } else { p.inset_bg };
    let btn_border = p.divider;
    let btn_hover_border = if p.light && !p.opaque { p.divider } else { p.border_strong };

    div()
        .flex()
        .items_center()
        .gap_1p5()
        .flex_shrink_0()
        .children(buttons.iter().copied().enumerate().map(|(ix, item)| {
            let icon_name = match item.button {
                WindowButton::Minimize => IconName::WindowMinimize,
                WindowButton::Maximize if is_maximized => IconName::WindowRestore,
                WindowButton::Maximize => IconName::WindowMaximize,
                WindowButton::Close => IconName::WindowClose,
            };
            let base = div()
                .id(format!("{id_prefix}-{ix}-{}", item.button.id()))
                .size(px(24.))
                .rounded_full()
                .bg(btn_bg)
                .border_1()
                .border_color(btn_border)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                });

            if !item.enabled {
                base.opacity(0.38).cursor_default().child(icons::icon(icon_name, 11., p.muted)).into_any_element()
            } else {
                let button = item.button;
                base.cursor_pointer()
                    .hover(move |style| style.bg(p.panel_hover).border_color(btn_hover_border))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        match button {
                            WindowButton::Minimize => window.minimize_window(),
                            WindowButton::Maximize => window.zoom_window(),
                            WindowButton::Close => this.request_navigation(PendingNavigation::CloseWindow, window, cx),
                        }
                    }))
                    .child(icons::icon(icon_name, 11., p.text))
                    .into_any_element()
            }
        }))
        .into_any_element()
}

impl AkmuxApp
{
    #[cfg(target_os = "windows")]
    pub(super) fn render_windows_titlebar(&mut self, _cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        TitleBar::new()
            .h(px(42.))
            .pl(px(38.))
            .bg(hsla(0., 0., 0., 0.))
            .border_0()
            .child(self.render_topbar_brand(p))
            .into_any_element()
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    fn render_topbar_brand(&self, p: Palette) -> AnyElement
    {
        div()
            .flex()
            .items_center()
            .gap_2p5()
            .child(div().size(px(28.)).flex().items_center().justify_center().flex_shrink_0().child(icons::app_icon(26.)))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(self.tr("app.title")))
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(p.inset_bg)
                    .border_1()
                    .border_color(p.divider)
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            )
            .into_any_element()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn resolve_linux_chrome(&self, window: &Window, cx: &App) -> LinuxChromeInfo
    {
        if !is_niri_compositor() && !matches!(window.window_decorations(), Decorations::Client { .. }) {
            return LinuxChromeInfo {
                mode: LinuxChromeMode::Server,
                left_buttons: Vec::new(),
                right_buttons: Vec::new(),
            };
        }
        if is_niri_compositor() && self.config.ui.linux_titlebar == LinuxTitlebarStyle::System {
            return LinuxChromeInfo {
                mode: LinuxChromeMode::Server,
                left_buttons: Vec::new(),
                right_buttons: Vec::new(),
            };
        }
        let layout = cx.button_layout().unwrap_or_else(WindowButtonLayout::linux_default);
        let supported = window.window_controls();
        let left_buttons = linux_buttons_with_state(layout.left, supported);
        let right_buttons = linux_buttons_with_state(layout.right, supported);
        let mode = match self.config.ui.linux_titlebar {
            LinuxTitlebarStyle::System => LinuxChromeMode::SystemFallback,
            LinuxTitlebarStyle::Embedded if !left_buttons.is_empty() && right_buttons.is_empty() => LinuxChromeMode::EmbeddedLeft,
            LinuxTitlebarStyle::Embedded => LinuxChromeMode::EmbeddedRight,
        };
        LinuxChromeInfo {
            mode,
            left_buttons,
            right_buttons,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn attach_linux_drag(&self, element: Stateful<gpui_kit::Div>, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div>
    {
        element
            .window_control_area(WindowControlArea::Drag)
            .on_double_click(|_, window, _| window.zoom_window())
            .on_mouse_down(MouseButton::Right, |ev, window, _| window.show_window_menu(ev.position))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| {
                    this.drag_pending = !window.default_prevented();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.drag_pending = false;
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.drag_pending = false;
                    return;
                }
                if this.drag_pending {
                    this.drag_pending = false;
                    cx.stop_active_drag(window);
                    window.start_window_move();
                }
            }))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn render_linux_topbar(&self, chrome: &LinuxChromeInfo, p: Palette, window: &Window, cx: &mut Context<Self>) -> AnyElement
    {
        match chrome.mode {
            LinuxChromeMode::EmbeddedRight => {
                let left_cluster = if !chrome.left_buttons.is_empty() {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(render_linux_window_buttons("linux-tb-left", &chrome.left_buttons, p, window, cx))
                        .child(self.render_topbar_brand(p))
                        .into_any_element()
                } else {
                    self.render_topbar_brand(p)
                };
                let right_cluster = if !chrome.right_buttons.is_empty() {
                    render_linux_window_buttons("linux-tb-right", &chrome.right_buttons, p, window, cx)
                } else {
                    div().into_any_element()
                };
                let row = div()
                    .id("linux-embedded-topbar")
                    .h(px(42.))
                    .w_full()
                    .pl(px(if chrome.left_buttons.is_empty() { 38. } else { 14. }))
                    .pr_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(left_cluster)
                    .child(right_cluster);
                self.attach_linux_drag(row, cx).into_any_element()
            }
            LinuxChromeMode::SystemFallback => {
                let bar = div()
                    .id("linux-system-topbar")
                    .h(px(38.))
                    .w_full()
                    .px_3p5()
                    .bg(if p.opaque { p.rail_bg } else { p.panel })
                    .border_b_1()
                    .border_color(p.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(if !chrome.left_buttons.is_empty() {
                        render_linux_window_buttons("linux-fb-left", &chrome.left_buttons, p, window, cx)
                    } else {
                        div().w(px(72.)).into_any_element()
                    })
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(self.tr("app.title")))
                    .child(if !chrome.right_buttons.is_empty() {
                        render_linux_window_buttons("linux-fb-right", &chrome.right_buttons, p, window, cx)
                    } else {
                        div().w(px(72.)).into_any_element()
                    });
                self.attach_linux_drag(bar, cx).into_any_element()
            }
            LinuxChromeMode::Server | LinuxChromeMode::EmbeddedLeft => div().into_any_element(),
        }
    }

    pub(super) fn render_rail(
        &mut self,
        show_brand: bool,
        #[cfg(target_os = "linux")] left_buttons: Option<(&[LinuxWindowButtonState], &Window)>,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let overview_active = self.panel == Panel::Overview;
        let in_settings = self.panel == Panel::Settings;

        let active_bg = if p.light { p.panel_strong } else { hsla(0., 0., 1., 0.13) };
        let active_border = if p.light { p.divider } else { hsla(0., 0., 1., 0.18) };
        let active_shadow = if p.opaque {
            vec![]
        } else if p.light {
            vec![
                BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset(),
                BoxShadow::new(px(0.), px(1.), hsla(222. / 360., 0.47, 0.11, 0.08)).blur_radius(px(4.)),
            ]
        } else {
            vec![
                BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., 0.22)).blur_radius(px(0.)).inset(),
                BoxShadow::new(px(0.), px(2.), hsla(224. / 360., 0.55, 0.02, 0.22)).blur_radius(px(6.)),
            ]
        };

        let mut workspace_nav = div().flex().flex_col().gap_1p5();
        workspace_nav = workspace_nav.child(
            div()
                .id("rail-overview")
                .tab_index(0)
                .flex()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_2()
                .rounded(px(12.))
                .border_1()
                .border_color(if overview_active { active_border } else { hsla(0., 0., 0., 0.) })
                .bg(if overview_active { active_bg } else { hsla(0., 0., 0., 0.) })
                .when(overview_active, |el| el.shadow(active_shadow.clone()))
                .cursor_pointer()
                .hover(|style| style.bg(p.panel_hover))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request_navigation(PendingNavigation::ToOverview, window, cx);
                }))
                .child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(icons::icon(IconName::LayoutDashboard, 16., p.muted)),
                )
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(self.tr("nav.overview"))),
        );

        let target_snapshot = self.current_target().cloned();
        for tool in ToolId::ALL {
            let active = matches!(self.panel, Panel::Workbench { tool: t, .. } if t == tool);
            let status = self.statuses.get(&tool);
            let dot_color = status.map(|s| sync_color(p, &s.sync)).unwrap_or(p.muted);
            let subtitle = target_snapshot
                .as_ref()
                .and_then(|t| t.tool(tool).active_profile())
                .map(|prof| prof.name.clone())
                .unwrap_or_else(|| self.tr("tool.no_profile").to_owned());
            workspace_nav = workspace_nav.child(
                div()
                    .id(format!("rail-tool-{}", tool.key()))
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if active { active_border } else { hsla(0., 0., 0., 0.) })
                    .bg(if active { active_bg } else { hsla(0., 0., 0., 0.) })
                    .when(active, |el| el.shadow(active_shadow.clone()))
                    .cursor_pointer()
                    .hover(|style| style.bg(p.panel_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.request_navigation(
                            PendingNavigation::ToWorkbench {
                                tool,
                                tab: WorkbenchTab::Profiles,
                                profile_id: None,
                                reset_editor: true,
                            },
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div().flex().items_center().gap_2p5().min_w(px(0.)).child(icons::tool_badge(tool, 28., p)).child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(0.))
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(tool.display_name()))
                                .child(div().text_xs().text_color(p.muted).truncate().child(subtitle)),
                        ),
                    )
                    .child(div().size(px(7.)).rounded_full().bg(dot_color).flex_shrink_0()),
            );
        }

        let mut footer = div().flex().flex_col().gap_1p5().pt_2p5().border_t_1().border_color(p.divider);
        if !self.warnings.is_empty() {
            let total_warnings = self.warnings.len();
            let overflow = total_warnings.saturating_sub(2);
            let warnings = self.warnings.clone();
            footer = footer.child(
                glass_inset_panel(div().flex().flex_col().gap_1().p_2().mb_1(), p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(icons::icon(IconName::TriangleAlert, 12., p.warning))
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.warning).child(format!("{total_warnings}"))),
                    )
                    .children(
                        warnings
                            .into_iter()
                            .take(2)
                            .map(|w| div().text_xs().text_color(p.muted).child(i18n::localize_runtime_text(language, &w))),
                    )
                    .when(overflow > 0, |col| col.child(div().text_xs().text_color(p.muted).child(format!("+{overflow}")))),
            );
        }

        footer = footer
            .child(
                div()
                    .id("rail-refresh")
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_1p5()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(hsla(0., 0., 0., 0.))
                    .when(!self.targets_refreshing, |btn| {
                        btn.cursor_pointer()
                            .hover(|style| style.bg(p.panel_hover))
                            .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)))
                    })
                    .when(self.targets_refreshing, |btn| btn.cursor_default().opacity(0.65))
                    .child(
                        div()
                            .w(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(icons::icon(IconName::RefreshCw, 14., p.muted)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if self.targets_refreshing { p.muted } else { p.text })
                            .child(if self.targets_refreshing { self.tr("nav.refreshing") } else { self.tr("nav.refresh") }),
                    ),
            )
            .child(
                div()
                    .id("rail-language")
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(hsla(0., 0., 0., 0.))
                    .cursor_pointer()
                    .hover(|style| style.bg(p.panel_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let next = if this.language() == Language::ZhCn { Language::English } else { Language::ZhCn };
                        this.update_ui(|ui| ui.language = next, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .w(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(icons::icon(IconName::Globe, 14., p.muted)),
                            )
                            .child(div().text_xs().text_color(p.text).child(self.tr("settings.language"))),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.inset_bg)
                            .border_1()
                            .border_color(p.divider)
                            .text_xs()
                            .text_color(p.muted)
                            .child(if language == Language::ZhCn { "EN" } else { "中文" }),
                    ),
            )
            .child(
                div()
                    .id("rail-settings")
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_1p5()
                    .rounded(px(11.))
                    .border_1()
                    .border_color(if in_settings { active_border } else { hsla(0., 0., 0., 0.) })
                    .bg(if in_settings { active_bg } else { hsla(0., 0., 0., 0.) })
                    .when(in_settings, |el| el.shadow(active_shadow))
                    .cursor_pointer()
                    .hover(|style| style.bg(p.panel_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let nav = if this.panel == Panel::Settings {
                            PendingNavigation::ToOverview
                        } else {
                            PendingNavigation::ToSettings
                        };
                        this.request_navigation(nav, window, cx);
                    }))
                    .child(div().w(px(28.)).flex().items_center().justify_center().flex_shrink_0().child(icons::icon(
                        IconName::Settings,
                        14.,
                        if in_settings { p.accent } else { p.muted },
                    )))
                    .child(div().text_xs().text_color(p.text).child(self.tr("nav.settings"))),
            );

        let mut rail = glass_rail(div().w(px(RAIL_WIDTH)).h_full().flex_shrink_0().flex().flex_col().p_3().gap_3(), p);

        #[cfg(target_os = "macos")]
        {
            rail = rail.child(div().h(px(26.)).w_full().window_control_area(WindowControlArea::Drag));
        }

        #[cfg(target_os = "linux")]
        if let Some((buttons, window)) = left_buttons {
            let bar = div()
                .id("rail-linux-left-controls")
                .h(px(26.))
                .w_full()
                .px(px(13.))
                .flex()
                .items_center()
                .child(render_linux_window_buttons("linux-rail-left", buttons, p, window, cx));
            rail = rail.child(self.attach_linux_drag(bar, cx));
        }

        if show_brand {
            rail = rail.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px(px(13.))
                    .pb_2p5()
                    .border_b_1()
                    .border_color(p.divider)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(icons::app_icon(28.))
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(self.tr("app.title"))),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(p.inset_bg)
                            .border_1()
                            .border_color(p.divider)
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            );
        }

        rail.child(div().id("rail-workspace-scroll").flex_1().min_h(px(0.)).overflow_y_scroll().child(workspace_nav))
            .child(footer)
            .into_any_element()
    }
}
