//! Embedded official Agent icons (Codex, Antigravity, Pi) and crisp Lucide SVG UI icons
//! powered by `gpui-kit`'s bundled `IconName` / `AllAssets` catalog.

use std::sync::{Arc, LazyLock};

use akmux_protocol::{AgentKind, ApprovalPermissionMode};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{img, px, rgb, AnyElement, Image, ImageFormat, IntoElement, Styled};

use crate::i18n::Language;
use crate::theme::NeutralPalette;

static ANTIGRAVITY_ICON_PNG: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../../assets/tools/antigravity.png").to_vec())));
const CODEX_ICON_SVG: &[u8] = include_bytes!("../../../../assets/tools/codex.svg");
const PI_ICON_SVG: &[u8] = include_bytes!("../../../../assets/tools/pi.svg");

/// Renders the official brand icon by `AgentDescriptor::icon_key`, with a crisp generic
/// Lucide fallback for future/remote Agents without a bundled desktop brand asset (`ADR-0001`).
pub fn agent_icon_by_key(icon_key: &str, size_px: f32, p: NeutralPalette) -> AnyElement
{
    match icon_key {
        "antigravity" => img(ANTIGRAVITY_ICON_PNG.clone()).size(px(size_px)).flex_shrink_0().into_any_element(),
        "codex" => Icon::default().data(CODEX_ICON_SVG).size(px(size_px)).text_color(rgb(p.text_primary)).into_any_element(),
        "pi" => Icon::default().data(PI_ICON_SVG).size(px(size_px)).text_color(rgb(p.text_primary)).into_any_element(),
        _ => lucide(IconName::Bot, size_px, p.text_primary),
    }
}

/// Renders the official brand icon for each supported Agent (`Codex`, `Antigravity`, `Pi`).
pub fn agent_icon(agent: AgentKind, size_px: f32, p: NeutralPalette) -> AnyElement
{
    agent_icon_by_key(agent.key(), size_px, p)
}

/// Renders a crisp vector Lucide SVG icon at the requested pixel size and RGB color.
pub fn lucide(name: IconName, size_px: f32, color: u32) -> AnyElement
{
    Icon::new(name).size(px(size_px)).text_color(rgb(color)).flex_shrink_0().into_any_element()
}

/// Shared icon + short localized label for an `ApprovalPermissionMode` pill (`C4`).
pub fn permission_mode_badge(mode: ApprovalPermissionMode, lang: Language) -> (IconName, &'static str)
{
    match (mode, lang) {
        (ApprovalPermissionMode::Plan, Language::ZhCn) => (IconName::Eye, "规划"),
        (ApprovalPermissionMode::Plan, Language::English) => (IconName::Eye, "Plan"),
        (ApprovalPermissionMode::Ask, Language::ZhCn) => (IconName::Shield, "按需审批"),
        (ApprovalPermissionMode::Ask, Language::English) => (IconName::Shield, "Ask"),
        (ApprovalPermissionMode::AutoEdit, Language::ZhCn) => (IconName::FilePen, "自动"),
        (ApprovalPermissionMode::AutoEdit, Language::English) => (IconName::FilePen, "Auto"),
        (ApprovalPermissionMode::FullAccess, Language::ZhCn) => (IconName::ShieldAlert, "完全访问"),
        (ApprovalPermissionMode::FullAccess, Language::English) => (IconName::ShieldAlert, "Full access"),
    }
}
