//! Harmonious Fluent / Vibrancy translucent surface tokens for the left sidebar (`#38`).
//!
//! Over native Windows Mica/Acrylic or macOS/Linux vibrancy, opaque gray fills (`#EAEAEA`, `#383838`)
//! look muddy and detached. This module resolves pure alpha-blended glass tints when `translucent_sidebar`
//! is enabled while preserving exact solid palette tokens when disabled.

use gpui_kit::{rgb, rgba, Rgba};

use crate::theme::NeutralPalette;

#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct SidebarSurface
{
    pub hover_bg: Rgba,
    pub active_bg: Rgba,
    pub active_border: Rgba,
    pub icon_hover_bg: Rgba,
    pub pill_bg: Rgba,
    pub pill_border: Rgba,
    pub pill_text: Rgba,
    pub host_pill_bg: Rgba,
    pub host_pill_border: Rgba,
    pub card_bg: Rgba,
    pub divider: Rgba,
    pub text_secondary: Rgba,
}

impl SidebarSurface
{
    pub(in crate::ui) fn resolve(p: NeutralPalette, translucent: bool) -> Self
    {
        if !translucent {
            return Self {
                hover_bg: rgb(p.hover_bg),
                active_bg: rgb(p.active_bg),
                active_border: rgba(0x00000000),
                icon_hover_bg: rgb(p.active_bg),
                pill_bg: rgb(p.active_bg),
                pill_border: rgb(p.border),
                pill_text: rgb(p.text_secondary),
                host_pill_bg: rgb(p.card_bg),
                host_pill_border: rgb(p.border),
                card_bg: rgb(p.card_bg),
                divider: rgb(p.border),
                text_secondary: rgb(p.text_secondary),
            };
        }

        if p.is_dark {
            // Dark glass (Win11 Dark Mica/Acrylic & macOS Dark Vibrancy): crisp luminous white-alpha lifts
            Self {
                hover_bg: rgba(0xFFFFFF10),
                active_bg: rgba(0xFFFFFF1D),
                active_border: rgba(0xFFFFFF18),
                icon_hover_bg: rgba(0xFFFFFF1A),
                pill_bg: rgba(0xFFFFFF14),
                pill_border: rgba(0xFFFFFF22),
                pill_text: rgba(0xF3F4F6CC),
                host_pill_bg: rgba(0xFFFFFF12),
                host_pill_border: rgba(0xFFFFFF1E),
                card_bg: rgba(0xFFFFFF10),
                divider: rgba(0xFFFFFF16),
                text_secondary: rgba((p.text_primary << 8) | 0xA8),
            }
        } else {
            // Light glass (Win11 Light Mica/Acrylic & macOS Light Vibrancy): clean frosted white cards + ink hover
            Self {
                hover_bg: rgba(0x0000000B),
                active_bg: rgba(0xFFFFFFBA),
                active_border: rgba(0x00000014),
                icon_hover_bg: rgba(0x00000012),
                pill_bg: rgba(0xFFFFFF9E),
                pill_border: rgba(0x00000016),
                pill_text: rgba(0x1F2937CC),
                host_pill_bg: rgba(0xFFFFFFAE),
                host_pill_border: rgba(0x00000016),
                card_bg: rgba(0xFFFFFFBA),
                divider: rgba(0x00000014),
                text_secondary: rgba((p.text_primary << 8) | 0xA4),
            }
        }
    }
}
