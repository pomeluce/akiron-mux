//! Frame-level synchronization helpers for theme, tray, localized placeholders, timeline cache, diff, and images.

use std::sync::Arc;

use akmux_protocol::*;
use base64::Engine;
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffParseOptions};
use gpui_kit::*;

use super::AkironMuxApp;
use crate::browser_viewport::{bgra_bytes_to_render_image, decode_bytes_to_render_image, read_cef_shm_frame};
use crate::i18n;
use crate::theme::{self, NeutralPalette};
use crate::timeline_model::extract_user_anchors;
use crate::tray::{DesktopTrayHandle, TrayMenuSnapshot, TrayRecentThread};

impl AkironMuxApp
{
    /// Synchronizes `gpui-kit` global theme (dark/light colors, code block theme, contrast, UI & Nerd/Code fonts) (`#3`, `#13`, `#21`, `#22`, `#25`).
    pub(in crate::ui) fn sync_gpui_theme(&mut self, p: NeutralPalette, cx: &mut App)
    {
        let code_theme = self.state.preferences.code_block_theme;
        let reduce = self.state.preferences.effective_reduce_motion();
        let custom_font = self.state.preferences.ui_font_family.trim().to_owned();
        let mono_font = self.effective_code_font_family();
        let code_px = u32::from(self.state.preferences.code_font_size_px);
        let contrast = self.state.preferences.contrast_level;
        let key = (
            p.is_dark,
            code_theme,
            reduce,
            p.canvas_bg,
            p.accent_bg,
            contrast,
            custom_font.clone(),
            mono_font.clone(),
            code_px,
        );
        if self.last_theme_state.as_ref() == Some(&key) {
            return;
        }
        self.last_theme_state = Some(key);
        theme::apply_gpui_theme(
            p,
            code_theme,
            reduce,
            Some(&custom_font),
            &mono_font,
            f32::from(self.state.preferences.code_font_size_px),
            cx,
        );
    }

    pub(crate) fn set_tray_handle(&mut self, handle: DesktopTrayHandle)
    {
        self.tray_handle = handle;
        self.sync_tray_menu();
    }

    pub(crate) fn sync_tray_menu(&self)
    {
        let mut sorted: Vec<&ThreadSummary> = self.state.threads.iter().filter(|t| !t.archived && self.state.enabled_agents.contains(&t.agent)).collect();
        sorted.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let recent_threads = sorted
            .into_iter()
            .take(20)
            .map(|t| TrayRecentThread {
                id: t.id.clone(),
                title: t.title.clone(),
            })
            .collect();
        self.tray_handle.update_menu(TrayMenuSnapshot {
            language: self.state.language,
            recent_threads,
        });
    }

    /// Refreshes live input placeholders immediately when the user switches UI language (`D2`).
    pub(in crate::ui) fn sync_localized_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        if self.last_language == lang {
            return;
        }
        self.last_language = lang;
        self.composer_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "composer.placeholder"), window, cx));
        self.message_edit_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "timeline.edit_placeholder"), window, cx));
        self.search_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "nav.search_placeholder"), window, cx));
        self.model_search_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "composer.model_filter"), window, cx));
        self.files_search_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "inspector.files_search"), window, cx));
        self.right_search_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "right.search_placeholder"), window, cx));
        self.side_chat_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "side_chat.placeholder"), window, cx));
        self.browser_url_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "browser.url_placeholder"), window, cx));
        self.browser_find_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "browser.find_placeholder"), window, cx));
        self.commit_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "inspector.commit_placeholder"), window, cx));
        self.review_input
            .update(cx, |i, cx| i.set_placeholder(i18n::text(lang, "inspector.review_placeholder"), window, cx));
        self.settings_search_input
            .update(cx, |i, cx| i.set_placeholder(i18n::pick(lang, "搜索设置…", "Search settings…"), window, cx));
    }

    /// Memoizes `build_thread_display_blocks` & user minimap anchors so scroll/hover frames do zero rebuilding (`#11`).
    pub(in crate::ui) fn sync_timeline_blocks_cache(&mut self)
    {
        let lang = self.state.language;
        let mode = self.state.preferences.activity_display_mode;
        let Some(thread) = self.state.active_thread.as_ref() else {
            if !self.cached_timeline_blocks.is_empty() {
                self.cached_timeline_blocks.clear();
                self.cached_timeline_anchors.clear();
                self.cached_timeline_key = None;
                self.streaming_reveal.deactivate();
            }
            self.last_timeline_thread_id = None;
            self.last_timeline_block_count = 0;
            return;
        };
        if self.streaming_reveal.active_thread_id() != Some(thread.summary.id.as_str()) {
            self.streaming_reveal.snap_to_thread(&thread.summary.id, &thread.turns);
        }
        let turns_sig = compute_turns_signature(&thread.turns);
        let reveal_sig = self.streaming_reveal.signature();
        let key = (thread.summary.id.clone(), turns_sig, reveal_sig, mode, lang);
        if self.cached_timeline_key.as_ref() == Some(&key) {
            return;
        }
        let blocks = self.streaming_reveal.build_display_blocks(&thread.turns, mode, lang);
        let new_len = blocks.len();
        // Keep `window_start` pinned while the active thread appends new messages/blocks so
        // earlier blocks are never evicted from the top of the scroll container mid-conversation.
        if self.last_timeline_thread_id.as_deref() == Some(thread.summary.id.as_str()) && new_len > self.last_timeline_block_count && new_len > self.timeline_visible_tail_limit {
            self.timeline_visible_tail_limit = self.timeline_visible_tail_limit.saturating_add(new_len - self.last_timeline_block_count);
        }
        self.last_timeline_thread_id = Some(thread.summary.id.clone());
        self.last_timeline_block_count = new_len;
        let anchors = extract_user_anchors(&blocks);
        self.cached_timeline_blocks = blocks;
        self.cached_timeline_anchors = anchors;
        self.cached_timeline_key = Some(key);
    }

    pub(in crate::ui) fn sync_workspace_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.ws_inputs_synced_host == self.state.active_host_id {
            return;
        }
        self.ws_inputs_synced_host = self.state.active_host_id.clone();
        let ws = self.state.host_workspace_settings.clone();
        self.ws_general_dir_input.update(cx, |i, cx| i.set_value(ws.general_root_dir, window, cx));
        self.ws_wt_prefix_input.update(cx, |i, cx| i.set_value(ws.worktree_branch_prefix, window, cx));
        self.ws_chromium_path_input
            .update(cx, |i, cx| i.set_value(ws.chromium_path_override.unwrap_or_default(), window, cx));
        self.ws_browser_proxy_input
            .update(cx, |i, cx| i.set_value(ws.browser_proxy_url.unwrap_or_default(), window, cx));
        self.ws_push_bridge_input
            .update(cx, |i, cx| i.set_value(ws.push_bridge_url.unwrap_or_default(), window, cx));
        self.review_guidelines_input.update(cx, |i, cx| i.set_value(ws.code_review_guidelines, window, cx));
    }

    pub(in crate::ui) fn sync_diff_state(&mut self, cx: &mut Context<Self>)
    {
        if self.last_synced_patch == self.state.diff_patch && self.last_diff_selected_file == self.state.diff_selected_file {
            return;
        }
        self.last_synced_patch = self.state.diff_patch.clone();
        self.last_diff_selected_file = self.state.diff_selected_file.clone();
        let mut files = parse_diff_files_resilient(&self.state.diff_patch);
        if let Some(sel) = &self.state.diff_selected_file {
            let sel_norm = normalize_diff_rel_path(sel);
            let exact: Vec<DiffFile> = files.iter().filter(|f| normalize_diff_rel_path(f.path().as_ref()) == sel_norm).cloned().collect();
            if !exact.is_empty() {
                files = exact;
            } else {
                let suffix: Vec<DiffFile> = files
                    .iter()
                    .filter(|f| {
                        let p = normalize_diff_rel_path(f.path().as_ref());
                        p.ends_with(&format!("/{sel_norm}")) || sel_norm.ends_with(&format!("/{p}"))
                    })
                    .cloned()
                    .collect();
                if !suffix.is_empty() {
                    files = suffix;
                }
            }
        }
        let mode = if self.state.diff_split_mode { DiffMode::Split } else { DiffMode::Unified };
        self.diff_state.update(cx, |ds, cx| {
            ds.set_files(files, cx);
            ds.set_mode(mode, cx);
        });
    }

    pub(in crate::ui) fn sync_browser_image(&mut self, window: &mut Window)
    {
        // 1. Primary path for Local Host CEF 158 sessions: 60 FPS zero-JPEG raw BGRA8888 SHM frame!
        let local_host = self.state.active_host_info().is_none_or(|h| h.kind == HostKind::Local);
        if local_host {
            if let Some(shm_path_str) = self.state.browser_session.as_ref().and_then(|s| s.shm_path.as_deref()) {
                if self.cached_cef_shm_path.as_deref() != Some(shm_path_str) {
                    self.cached_cef_shm_path = Some(shm_path_str.to_owned());
                    self.cached_cef_shm_seq = 0;
                }
                let shm_path = std::path::Path::new(shm_path_str);
                if shm_path.is_file() {
                    if let Some(frame) = read_cef_shm_frame(shm_path, self.cached_cef_shm_seq) {
                        if let Ok(render_img) = bgra_bytes_to_render_image(frame.width, frame.height, frame.bgra_pixels) {
                            self.cached_cef_shm_seq = frame.seq;
                            if let Some(old) = self.cached_browser_render_image.replace(render_img) {
                                let _ = window.drop_image(old);
                            }
                        }
                    }
                    return;
                }
            }
        }
        self.cached_cef_shm_path = None;
        self.cached_cef_shm_seq = 0;

        // 2. Remote / WSL / Chromium-override fallback: CDP screencast canvas
        let Some(b64) = self.state.browser_latest_frame_base64.as_deref() else {
            if let Some(old) = self.cached_browser_render_image.take() {
                let _ = window.drop_image(old);
            }
            self.cached_browser_frame_sig = (0, 0);
            return;
        };
        let sig = (b64.len(), quick_bytes_hash(b64.as_bytes()));
        if self.cached_browser_frame_sig == sig && self.cached_browser_render_image.is_some() {
            return;
        }
        self.cached_browser_frame_sig = sig;
        if let Ok(decoded) = self.browser_backend.decode_screencast_frame(b64) {
            if let Ok(render_img) = decode_bytes_to_render_image(&decoded.raw_bytes) {
                if let Some(old) = self.cached_browser_render_image.replace(render_img) {
                    let _ = window.drop_image(old);
                }
            }
        }
    }

    pub(in crate::ui) fn sync_file_preview_image(&mut self)
    {
        let Some(preview) = &self.state.workspace_file_preview else {
            self.cached_file_image = None;
            self.cached_file_preview_key.clear();
            return;
        };
        if preview.kind != WorkspaceFileContentKind::Image {
            self.cached_file_image = None;
            self.cached_file_preview_key.clear();
            return;
        }
        let key = format!("{}:{}", preview.rel_path, preview.size_bytes);
        if self.cached_file_preview_key == key && self.cached_file_image.is_some() {
            return;
        }
        self.cached_file_preview_key = key;
        if let Some(b64) = &preview.base64_data {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                let fmt = match preview.mime_type.as_deref() {
                    Some("image/jpeg") => ImageFormat::Jpeg,
                    Some("image/webp") => ImageFormat::Webp,
                    Some("image/gif") => ImageFormat::Gif,
                    Some("image/svg+xml") => ImageFormat::Svg,
                    Some("image/bmp") | Some("image/x-icon") => {
                        if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                            let mut png_buf = std::io::Cursor::new(Vec::new());
                            if dyn_img.write_to(&mut png_buf, image::ImageFormat::Png).is_ok() {
                                self.cached_file_image = Some(Arc::new(Image::from_bytes(ImageFormat::Png, png_buf.into_inner())));
                                return;
                            }
                        }
                        ImageFormat::Png
                    }
                    _ => ImageFormat::Png,
                };
                self.cached_file_image = Some(Arc::new(Image::from_bytes(fmt, bytes)));
            }
        }
    }

    /// Synchronizes the read-only line-numbered code viewer whenever the selected text file changes.
    pub(in crate::ui) fn sync_file_preview_editor(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let Some(preview) = self.state.workspace_file_preview.as_ref() else {
            if self.last_file_preview_code_key.take().is_some() {
                self.file_preview_editor.update(cx, |ed, cx| {
                    ed.set_highlighter("plaintext", cx);
                    ed.set_value("", window, cx);
                });
            }
            return;
        };
        let is_svg_text = preview.kind == WorkspaceFileContentKind::Image && preview.mime_type.as_deref() == Some("image/svg+xml");
        if preview.kind != WorkspaceFileContentKind::Text && !is_svg_text {
            if self.last_file_preview_code_key.take().is_some() {
                self.file_preview_editor.update(cx, |ed, cx| {
                    ed.set_highlighter("plaintext", cx);
                    ed.set_value("", window, cx);
                });
            }
            return;
        }
        let content = preview.text.as_deref().unwrap_or("");
        let lang_tag = super::inspector::files::preview::resolve_preview_editor_language(&preview.rel_path, preview.language.as_deref());
        let key = (
            preview.rel_path.clone(),
            preview.size_bytes,
            preview.line_count,
            quick_bytes_hash(content.as_bytes()),
            lang_tag.clone(),
        );
        if self.last_file_preview_code_key.as_ref() == Some(&key) {
            return;
        }
        self.last_file_preview_code_key = Some(key);
        let text_owned = content.to_owned();
        self.file_preview_editor.update(cx, |ed, cx| {
            ed.set_highlighter(lang_tag, cx);
            ed.set_value(text_owned, window, cx);
        });
    }
}

fn compute_turns_signature(turns: &[Turn]) -> u64
{
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    turns.len().hash(&mut h);
    for turn in turns {
        turn.id.hash(&mut h);
        turn.parent_turn_id.hash(&mut h);
        if let Some(ref bi) = turn.branch_info {
            1u8.hash(&mut h);
            bi.sibling_index.hash(&mut h);
            bi.sibling_count.hash(&mut h);
            bi.prev_turn_id.hash(&mut h);
            bi.next_turn_id.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        (turn.status as u8).hash(&mut h);
        turn.error.hash(&mut h);
        turn.items.len().hash(&mut h);
        for item in &turn.items {
            item.id().hash(&mut h);
            match item {
                CanonicalTimelineItem::UserMessage {
                    text,
                    attachments,
                    browser_annotations,
                    ..
                } => {
                    1u8.hash(&mut h);
                    text.len().hash(&mut h);
                    attachments.len().hash(&mut h);
                    browser_annotations.len().hash(&mut h);
                }
                CanonicalTimelineItem::Reasoning { summary, content_markdown, .. } => {
                    2u8.hash(&mut h);
                    summary.len().hash(&mut h);
                    content_markdown.len().hash(&mut h);
                }
                CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => {
                    3u8.hash(&mut h);
                    markdown.len().hash(&mut h);
                }
                CanonicalTimelineItem::ToolCall { status, output, duration_ms, .. } => {
                    4u8.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    output.len().hash(&mut h);
                    duration_ms.hash(&mut h);
                }
                CanonicalTimelineItem::FileDiff { path, additions, deletions, .. } => {
                    5u8.hash(&mut h);
                    path.hash(&mut h);
                    additions.hash(&mut h);
                    deletions.hash(&mut h);
                }
                CanonicalTimelineItem::ApprovalRequest { resolution, .. } => {
                    6u8.hash(&mut h);
                    resolution.is_some().hash(&mut h);
                }
                CanonicalTimelineItem::SubagentRun { status, summary, .. } => {
                    7u8.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    summary.len().hash(&mut h);
                }
                CanonicalTimelineItem::BrowserSnapshot { url, console_errors_count, .. } => {
                    8u8.hash(&mut h);
                    url.len().hash(&mut h);
                    console_errors_count.hash(&mut h);
                }
                CanonicalTimelineItem::SystemNotice { level, message, .. } => {
                    9u8.hash(&mut h);
                    (*level as u8).hash(&mut h);
                    message.len().hash(&mut h);
                }
                CanonicalTimelineItem::ContextCompaction {
                    status,
                    tokens_before,
                    tokens_after,
                    error,
                    ..
                } => {
                    10u8.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    tokens_before.hash(&mut h);
                    tokens_after.hash(&mut h);
                    error.hash(&mut h);
                }
                CanonicalTimelineItem::UserQuestionRequest {
                    question_request_id,
                    questions,
                    resolution,
                    ..
                } => {
                    11u8.hash(&mut h);
                    question_request_id.hash(&mut h);
                    questions.len().hash(&mut h);
                    resolution.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

fn normalize_diff_rel_path(raw: &str) -> String
{
    let norm = raw.replace('\\', "/");
    let stripped = norm.trim_start_matches("./");
    stripped.strip_prefix("a/").or_else(|| stripped.strip_prefix("b/")).unwrap_or(stripped).to_owned()
}

/// Parses a multi-file Git unified patch tolerating truncated hunks and isolating any single
/// malformed chunk so newly added or modified files in the same diff still render cleanly.
pub(crate) fn parse_diff_files_resilient(patch: &str) -> Vec<DiffFile>
{
    if patch.trim().is_empty() {
        return Vec::new();
    }
    let opts = DiffParseOptions::new().truncated_hunks(true);
    if let Ok(files) = DiffFile::parse_with(patch, opts) {
        return files;
    }
    let mut out = Vec::new();
    let mut chunk_start = 0usize;
    let mut seen_header = false;
    let mut offset = 0usize;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if seen_header {
                if let Ok(parsed) = DiffFile::parse_with(&patch[chunk_start..offset], opts) {
                    out.extend(parsed);
                }
            }
            chunk_start = offset;
            seen_header = true;
        }
        offset += line.len();
    }
    if seen_header && chunk_start < patch.len() {
        if let Ok(parsed) = DiffFile::parse_with(&patch[chunk_start..], opts) {
            out.extend(parsed);
        }
    }
    out
}

fn quick_bytes_hash(bytes: &[u8]) -> u64
{
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(bytes);
    h.finish()
}
