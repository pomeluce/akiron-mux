//! Typed GPUI drag payloads and floating ghost chip for left sidebar drag-and-drop reordering (`#26`).

use akmux_protocol::ThreadSpace;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;

#[derive(Clone, Debug)]
pub(super) struct DraggedThread
{
    pub thread_id: String,
    pub space: ThreadSpace,
    pub project_id: Option<String>,
    pub title: String,
}

#[derive(Clone, Debug)]
pub(super) struct DraggedProject
{
    pub project_id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub(super) struct DraggedGroup
{
    pub group_id: String,
    pub title: String,
}

pub(super) struct SidebarDragGhost
{
    label: String,
    icon: IconName,
    p: NeutralPalette,
}

impl SidebarDragGhost
{
    pub(super) fn new(label: impl Into<String>, icon: IconName, p: NeutralPalette) -> Self
    {
        Self { label: label.into(), icon, p }
    }
}

impl Render for SidebarDragGhost
{
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement
    {
        let p = self.p;
        div()
            .px_2p5()
            .py_1()
            .max_w(px(220.))
            .rounded_lg()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.accent_bg))
            .shadow_md()
            .opacity(0.94)
            .flex()
            .items_center()
            .gap_1p5()
            .child(lucide(self.icon, 13., p.accent_bg))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text_primary))
                    .truncate()
                    .child(self.label.clone()),
            )
    }
}
