//! Inline Mermaid diagram card and interactive zoomable Lightbox modal (`#2`, `#24`).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::{icons, ActiveOverlay, AkironMuxApp};
use crate::i18n::{self, Language};
use crate::mermaid::{render_mermaid_to_svg, split_markdown_mermaid_segments, MarkdownSegment};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;

#[derive(Clone)]
pub(super) struct CachedMermaidSvg
{
    pub image: Arc<Image>,
    pub width: f32,
    pub height: f32,
    pub kind_label: &'static str,
}

type MermaidSvgCacheMap = HashMap<(u64, bool), Option<CachedMermaidSvg>>;

fn mermaid_svg_cache() -> &'static Mutex<MermaidSvgCacheMap>
{
    static CACHE: OnceLock<Mutex<MermaidSvgCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hash_mermaid(src: &str) -> u64
{
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn get_or_render_mermaid(src: &str, dark: bool) -> Option<CachedMermaidSvg>
{
    let key = (hash_mermaid(src), dark);
    if let Ok(guard) = mermaid_svg_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return hit.clone();
        }
    }
    let rendered = render_mermaid_to_svg(src, dark).map(|res| CachedMermaidSvg {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, res.svg_bytes)),
        width: res.width,
        height: res.height,
        kind_label: res.kind_label,
    });
    if let Ok(mut guard) = mermaid_svg_cache().lock() {
        if guard.len() > 128 {
            guard.clear();
        }
        guard.insert(key, rendered.clone());
    }
    rendered
}

pub(super) fn clamp_mermaid_zoom(z: f32) -> f32
{
    (z * 100.0).round().clamp(25.0, 400.0) / 100.0
}

impl AkironMuxApp
{
    /// Renders Markdown with automatic inline Mermaid diagram cards (`#2`, `#24`).
    /// Falls back cleanly to a single `TextView::markdown` when no `mermaid` fence is present.
    pub(in crate::ui) fn render_rich_markdown(&self, id: SharedString, markdown: String, stream_fade: bool, p: NeutralPalette, cx: &Context<Self>) -> AnyElement
    {
        let segments = split_markdown_mermaid_segments(&markdown);
        if segments.len() == 1 {
            if let MarkdownSegment::Markdown(only_md) = &segments[0] {
                let mut tv = self.render_markdown_view(id, only_md.clone(), p, cx);
                if stream_fade {
                    tv = tv.stream_fade(true);
                }
                return tv.into_any_element();
            }
        }

        let mut col = div().w_full().min_w_0().flex().flex_col().gap_2p5();
        for (idx, seg) in segments.into_iter().enumerate() {
            match seg {
                MarkdownSegment::Markdown(chunk) => {
                    if chunk.trim().is_empty() {
                        continue;
                    }
                    let mut tv = self.render_markdown_view(SharedString::from(format!("{id}-seg-{idx}")), chunk, p, cx);
                    if stream_fade {
                        tv = tv.stream_fade(true);
                    }
                    col = col.child(tv);
                }
                MarkdownSegment::Mermaid(code) => {
                    col = col.child(self.render_mermaid_card(SharedString::from(format!("{id}-mmd-{idx}")), code, p, cx));
                }
            }
        }
        col.into_any_element()
    }

    fn render_mermaid_card(&self, id: SharedString, code: String, p: NeutralPalette, cx: &Context<Self>) -> AnyElement
    {
        let hash = hash_mermaid(&code);
        let show_source = self.mermaid_source_toggles.contains(&hash);
        let rendered = get_or_render_mermaid(&code, p.is_dark);
        let lang = self.state.language;
        let weak_toggle = cx.entity().downgrade();
        let weak_copy = cx.entity().downgrade();
        let weak_zoom_btn = cx.entity().downgrade();
        let weak_zoom_body = cx.entity().downgrade();
        let code_copy = code.clone();
        let code_zoom_btn = code.clone();
        let code_zoom_body = code.clone();
        let copied_toast = i18n::text(lang, "toast.copied");

        if !show_source && rendered.is_none() {
            let fallback_md = format!("```mermaid\n{code}\n```");
            return self.render_markdown_view(id, fallback_md, p, cx).into_any_element();
        }

        let kind_label = rendered.as_ref().map(|r| r.kind_label).unwrap_or("Diagram");
        let kind_zoom_btn = kind_label.to_owned();
        let kind_zoom_body = kind_label.to_owned();
        let toggle_lbl = match (lang, show_source) {
            (Language::ZhCn, false) => "源码",
            (Language::ZhCn, true) => "图表",
            (Language::English, false) => "Source",
            (Language::English, true) => "Diagram",
        };
        let zoom_lbl = match lang {
            Language::ZhCn => "放大",
            Language::English => "Zoom",
        };
        let copy_lbl = i18n::text(lang, "code.copy");

        let body: AnyElement = if !show_source {
            let svg = rendered.expect("checked rendered.is_some() above");
            let disp_w = svg.width.max(180.0);
            let disp_h = svg.height.clamp(96.0, 620.0);
            let diagram_bg = if p.is_dark { rgb(0x1B1C20) } else { rgb(0xFFFFFF) };
            div()
                .id(SharedString::from(format!("{id}-scroll")))
                .w_full()
                .overflow_x_scroll()
                .bg(diagram_bg)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = weak_zoom_body.update(cx, |this, cx| {
                        this.mermaid_zoom = 1.0;
                        this.mermaid_lightbox_show_source = false;
                        this.active_overlay = ActiveOverlay::MermaidLightbox {
                            code: code_zoom_body.clone(),
                            kind_label: kind_zoom_body.clone(),
                        };
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .min_w_full()
                        .p_4()
                        .flex()
                        .justify_center()
                        .child(img(svg.image).w(px(disp_w)).h(px(disp_h)).flex_shrink_0().object_fit(ObjectFit::Contain)),
                )
                .into_any_element()
        } else {
            let src_md = format!("```mermaid\n{code}\n```");
            div()
                .w_full()
                .p_2()
                .child(self.render_markdown_view(SharedString::from(format!("{id}-src")), src_md, p, cx))
                .into_any_element()
        };

        div()
            .w_full()
            .min_w_0()
            .rounded_xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.sidebar_bg))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_secondary))
                            .child(icons::lucide(IconName::GitBranch, 12., p.text_secondary))
                            .child(format!("Mermaid · {kind_label}")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id}-zoom")))
                                    .h(px(22.))
                                    .px_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_primary))
                                    .on_click(move |_, _, cx| {
                                        let _ = weak_zoom_btn.update(cx, |this, cx| {
                                            this.mermaid_zoom = 1.0;
                                            this.mermaid_lightbox_show_source = false;
                                            this.active_overlay = ActiveOverlay::MermaidLightbox {
                                                code: code_zoom_btn.clone(),
                                                kind_label: kind_zoom_btn.clone(),
                                            };
                                            cx.notify();
                                        });
                                    })
                                    .child(icons::lucide(IconName::Maximize2, 11., p.text_secondary))
                                    .child(zoom_lbl),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id}-toggle")))
                                    .h(px(22.))
                                    .px_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_primary))
                                    .on_click(move |_, _, cx| {
                                        let _ = weak_toggle.update(cx, |this, cx| {
                                            if !this.mermaid_source_toggles.remove(&hash) {
                                                this.mermaid_source_toggles.insert(hash);
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .child(toggle_lbl),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id}-copy")))
                                    .h(px(22.))
                                    .px_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_secondary))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(code_copy.clone()));
                                        let _ = weak_copy.update(cx, |this, cx| {
                                            this.state.push_toast(ToastLevel::Success, copied_toast);
                                            cx.notify();
                                        });
                                    })
                                    .child(icons::lucide(IconName::Copy, 11., p.text_secondary))
                                    .child(copy_lbl),
                            ),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}
