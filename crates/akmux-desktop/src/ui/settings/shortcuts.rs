//! Settings → Keyboard Shortcuts (`9d`):
//! Categorized across all 9 ChatGPT sections (全部 / 聊天 / 语音 / Dot / 导航 / 浏览器 / 文档 / 编程 / 其他)
//! with live search filtering and OS-native keycaps (`Ctrl+` on Linux/Win, `⌘` on macOS).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ShortcutCategory;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

struct ShortcutEntry
{
    category: ShortcutCategory,
    zh_label: &'static str,
    en_label: &'static str,
    keys: Vec<String>,
    placeholder: bool,
}

fn build_shortcuts_catalog() -> Vec<ShortcutEntry>
{
    let m = i18n::mod_key_prefix();
    let mk = |k: &str| format!("{m}{k}");
    let mk_shift = |k: &str| format!("{m}Shift+{k}");

    vec![
        // 聊天 (Chat)
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "新建对话",
            en_label: "New chat",
            keys: vec![mk("N")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "触发指令 / 技能 / 文件 / 会话菜单",
            en_label: "Open command / skill / file / thread menu",
            keys: vec!["/".into(), "$".into(), "@".into(), "#".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "在触发弹窗中上下选择并确认",
            en_label: "Navigate & accept trigger popup item",
            keys: vec!["↑ / ↓".into(), "Tab / Enter".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "发送消息 / 换行",
            en_label: "Send message / New line",
            keys: vec!["Enter".into(), "Shift+Enter".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "任务执行中立即发送（直达当前会话）",
            en_label: "Send immediately during active turn (steer)",
            keys: vec!["Alt+M".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "撤回最近一条排队消息",
            en_label: "Recall latest queued follow-up",
            keys: vec!["Alt+↑".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "停止当前执行中的任务",
            en_label: "Stop running turn",
            keys: vec![mk(".")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Chat,
            zh_label: "重命名当前选中会话",
            en_label: "Rename active thread",
            keys: vec!["F2".into()],
            placeholder: false,
        },
        // 语音 (Voice - placeholder)
        ShortcutEntry {
            category: ShortcutCategory::Voice,
            zh_label: "开启 / 暂停语音输入（占位）",
            en_label: "Toggle voice dictation (planned)",
            keys: vec![mk_shift("V")],
            placeholder: true,
        },
        // Dot (placeholder)
        ShortcutEntry {
            category: ShortcutCategory::Dot,
            zh_label: "唤起 Dot 快捷浮窗（占位）",
            en_label: "Summon Dot quick bar (planned)",
            keys: vec!["Alt+Space".into()],
            placeholder: true,
        },
        // 导航 (Navigation)
        ShortcutEntry {
            category: ShortcutCategory::Navigation,
            zh_label: "全局快速搜索",
            en_label: "Quick search threads & projects",
            keys: vec![mk("K")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Navigation,
            zh_label: "展开 / 收起左侧边栏",
            en_label: "Toggle left sidebar",
            keys: vec![mk("B")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Navigation,
            zh_label: "打开 / 关闭设置中心",
            en_label: "Open / close Settings",
            keys: vec![mk(",")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Navigation,
            zh_label: "关闭弹窗或返回工作区",
            en_label: "Dismiss overlay or exit Settings",
            keys: vec!["Esc".into()],
            placeholder: false,
        },
        // 浏览器 (Browser)
        ShortcutEntry {
            category: ShortcutCategory::Browser,
            zh_label: "打开 / 切换内置浏览器标签页",
            en_label: "Toggle Built-in Browser tab",
            keys: vec![mk_shift("B")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Browser,
            zh_label: "地址栏回车搜索或跳转网页",
            en_label: "Search or navigate in address bar",
            keys: vec!["Enter".into()],
            placeholder: false,
        },
        // 文档 (Documents)
        ShortcutEntry {
            category: ShortcutCategory::Documents,
            zh_label: "打开 / 切换工作区文件查看器",
            en_label: "Toggle Workspace Files viewer",
            keys: vec![mk_shift("F")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Documents,
            zh_label: "刷新当前文件树 / 浏览器 / 变更视图",
            en_label: "Refresh active Files / Browser / Diff panel",
            keys: vec![mk("R"), "F5".into()],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Navigation,
            zh_label: "关闭当前右侧栏标签页",
            en_label: "Close active right sidebar tab",
            keys: vec![mk("W")],
            placeholder: false,
        },
        // 编程 (Coding)
        ShortcutEntry {
            category: ShortcutCategory::Coding,
            zh_label: "打开 / 切换 Git 变更与审查面板",
            en_label: "Toggle Git Changes & Diff panel",
            keys: vec![mk_shift("D")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Coding,
            zh_label: "打开 / 切换内置终端",
            en_label: "Toggle built-in PTY Terminal",
            keys: vec![mk("J"), mk_shift("T")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Coding,
            zh_label: "打开 / 切换侧栏副会话 (Side Chat)",
            en_label: "Toggle Side Chat panel",
            keys: vec![mk_shift("S")],
            placeholder: false,
        },
        ShortcutEntry {
            category: ShortcutCategory::Coding,
            zh_label: "终端中粘贴 / 中断命令",
            en_label: "Paste / Interrupt inside PTY Terminal",
            keys: vec![mk_shift("V"), "Ctrl+C".into()],
            placeholder: false,
        },
        // 其他 (Other)
        ShortcutEntry {
            category: ShortcutCategory::Other,
            zh_label: "双击右侧边栏分隔线重置宽度",
            en_label: "Double-click right sidebar sash to reset width",
            keys: vec!["Double-Click".into()],
            placeholder: false,
        },
    ]
}

impl AkironMuxApp
{
    pub(super) fn render_settings_shortcuts(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active_cat = self.state.shortcut_category;
        let q = self.shortcut_search_input.read(cx).value().trim().to_ascii_lowercase();

        let categories: [(ShortcutCategory, &str); 9] = [
            (ShortcutCategory::All, i18n::text(lang, "set.sc.all")),
            (ShortcutCategory::Chat, i18n::text(lang, "set.sc.chat")),
            (ShortcutCategory::Voice, i18n::text(lang, "set.sc.voice")),
            (ShortcutCategory::Dot, i18n::text(lang, "set.sc.dot")),
            (ShortcutCategory::Navigation, i18n::text(lang, "set.sc.nav")),
            (ShortcutCategory::Browser, i18n::text(lang, "set.sc.browser")),
            (ShortcutCategory::Documents, i18n::text(lang, "set.sc.docs")),
            (ShortcutCategory::Coding, i18n::text(lang, "set.sc.coding")),
            (ShortcutCategory::Other, i18n::text(lang, "set.sc.other")),
        ];

        let mut cat_bar = div().flex().flex_wrap().gap_1();
        for (cat, label) in categories {
            cat_bar = cat_bar.child(self.seg_btn(
                SharedString::from(format!("sc-cat-{cat:?}")),
                label,
                active_cat == cat,
                p,
                cx.listener(move |t, _, _, cx| {
                    t.state.shortcut_category = cat;
                    cx.notify();
                }),
            ));
        }

        let catalog = build_shortcuts_catalog();
        let mut rows = self.settings_card(p);
        let mut matched = 0usize;
        for entry in catalog {
            if active_cat != ShortcutCategory::All && entry.category != active_cat {
                continue;
            }
            let label = match lang {
                Language::ZhCn => entry.zh_label,
                Language::English => entry.en_label,
            };
            let keys_joined = entry.keys.join(" ");
            if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) && !keys_joined.to_ascii_lowercase().contains(&q) {
                continue;
            }
            matched += 1;
            let mut keycaps = div().flex().items_center().gap_1();
            let mono = self.effective_code_font_family();
            for k in entry.keys {
                keycaps = keycaps.child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .text_xs()
                        .font_family(SharedString::from(mono.clone()))
                        .text_color(rgb(p.text_primary))
                        .child(k),
                );
            }
            rows = rows.child(
                div()
                    .py_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().text_color(rgb(p.text_primary)).child(label))
                            .when(entry.placeholder, |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(rgb(p.sidebar_bg))
                                        .text_xs()
                                        .text_color(rgb(p.text_secondary))
                                        .child(match lang {
                                            Language::ZhCn => "占位",
                                            Language::English => "Planned",
                                        }),
                                )
                            }),
                    )
                    .child(keycaps),
            );
        }
        if matched == 0 {
            rows = rows.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "未找到匹配的快捷键。",
                Language::English => "No matching shortcuts found.",
            }));
        }

        let capturing = self.shortcut_capturing;
        let search_row = div()
            .px_2p5()
            .py_1()
            .rounded_xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(if capturing { rgb(p.accent_bg) } else { rgb(p.border_strong) })
            .flex()
            .items_center()
            .gap_2()
            .child(lucide(IconName::Search, 14., p.text_secondary))
            .child(div().flex_1().min_w_0().child(Input::new(&self.shortcut_search_input).bordered(false).appearance(false)))
            // Trailing key-capture search button (`#26`)
            .child(
                div()
                    .id("btn-shortcut-key-capture")
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if capturing { rgb(p.accent_bg) } else { rgb(p.secondary_btn_bg) })
                    .border_1()
                    .border_color(if capturing { rgb(p.accent_bg) } else { rgb(p.secondary_btn_border) })
                    .hover(|s| if capturing { s.bg(rgb(p.accent_bg)) } else { s.bg(rgb(p.secondary_btn_hover)) })
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if capturing { rgb(p.accent_fg) } else { rgb(p.secondary_btn_fg) })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.shortcut_capturing = !this.shortcut_capturing;
                        if this.shortcut_capturing {
                            this.focus_handle.focus(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(lucide(IconName::Keyboard, 13., if capturing { p.accent_fg } else { p.text_secondary }))
                    .child(if capturing {
                        i18n::text(lang, "set.sc.key_listening")
                    } else {
                        i18n::text(lang, "set.sc.key_capture")
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.shortcuts")),
            )
            .child(cat_bar)
            .child(search_row)
            .child(rows)
    }
}
