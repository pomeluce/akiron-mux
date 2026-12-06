use std::sync::{Arc, LazyLock};

use akmux_core::core::model::ToolId;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{div, hsla, img, px, AnyElement, Hsla, Image, ImageFormat, IntoElement, ParentElement, Styled};

use crate::gui::theme::Palette;

static APP_ICON_PNG: LazyLock<Arc<Image>> = LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../assets/icons/128x128.png").to_vec())));
static ANTIGRAVITY_ICON_PNG: LazyLock<Arc<Image>> = LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../assets/tools/antigravity.png").to_vec())));
const CODEX_ICON_SVG: &[u8] = include_bytes!("../../assets/tools/codex.svg");
const CLAUDE_ICON_SVG: &[u8] = include_bytes!("../../assets/tools/claude.svg");

pub fn app_icon(size_px: f32) -> AnyElement
{
    img(APP_ICON_PNG.clone()).size(px(size_px)).rounded(px((size_px * 0.24).max(4.))).into_any_element()
}

pub fn icon(name: IconName, size_px: f32, color: Hsla) -> AnyElement
{
    Icon::new(name).size(px(size_px)).text_color(color).into_any_element()
}

pub fn tool_icon(tool: ToolId, size_px: f32, p: Palette) -> AnyElement
{
    match tool {
        ToolId::Antigravity => img(ANTIGRAVITY_ICON_PNG.clone()).size(px(size_px)).into_any_element(),
        ToolId::Codex => Icon::default().data(CODEX_ICON_SVG).size(px(size_px)).text_color(p.text).into_any_element(),
        ToolId::ClaudeCode => Icon::default()
            .data(CLAUDE_ICON_SVG)
            .size(px(size_px))
            .text_color(hsla(15. / 360., 0.63, 0.60, 1.))
            .into_any_element(),
    }
}

pub fn tool_badge(tool: ToolId, size_px: f32, p: Palette) -> AnyElement
{
    let bg = if p.light {
        if p.opaque {
            p.inset_bg
        } else {
            hsla(0., 0., 1., 0.84)
        }
    } else if p.opaque {
        p.panel_hover
    } else {
        hsla(220. / 360., 0.22, 0.20, 0.62)
    };
    div()
        .size(px(size_px))
        .rounded(px((size_px * 0.28).max(6.)))
        .bg(bg)
        .border_1()
        .border_color(p.divider)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(tool_icon(tool, size_px * 0.62, p))
        .into_any_element()
}
