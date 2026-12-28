//! File-link destination formatting, filename extraction, URI decoding, and safe click target parsing (`#1`, `#9`).

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedLinkTarget
{
    Web
    {
        url: String,
        is_local: bool,
    },
    Mailto(String),
    FilePath
    {
        path: String,
        line: Option<u32>,
    },
    Ignored,
}

pub(super) fn is_file_link_destination(dest: &str) -> bool
{
    let d = split_destination_title(dest.trim()).0;
    if d.is_empty() {
        return false;
    }
    if d.starts_with("file://") {
        return true;
    }
    if d.starts_with("http://") || d.starts_with("https://") || d.starts_with("mailto:") || d.starts_with('#') || d.contains("://") {
        return false;
    }
    if d.starts_with('/') && !d.starts_with("//") {
        let core = strip_path_locators(d);
        return core.rsplit('/').next().is_some_and(|seg| !seg.is_empty() && seg.contains('.'));
    }
    if d.len() >= 3 && d.as_bytes()[0].is_ascii_alphabetic() && d.as_bytes()[1] == b':' && matches!(d.as_bytes()[2], b'/' | b'\\') {
        return true;
    }
    if d.contains('/') && !d.starts_with("//") {
        let core = strip_path_locators(d);
        return core.rsplit('/').next().is_some_and(|seg| seg.contains('.') && !seg.starts_with('.') && !seg.ends_with('.'));
    }
    false
}

fn split_destination_title(dest: &str) -> (&str, Option<&str>)
{
    let trimmed = dest.trim();
    for quote in ['"', '\''] {
        if let Some(without_end) = trimmed.strip_suffix(quote) {
            if let Some(pos) = without_end.rfind(&format!(" {quote}")) {
                let url_part = without_end[..pos].trim_end();
                if !url_part.is_empty() {
                    return (url_part, Some(&trimmed[pos + 1..]));
                }
            }
        }
    }
    (trimmed, None)
}

pub(super) fn format_file_md_link(raw_label: &str, raw_dest: &str) -> String
{
    let (url_part, title_opt) = split_destination_title(raw_dest);
    let clean_dest = encode_file_link_destination(url_part);
    let display = resolve_file_link_display_label(raw_label, url_part);
    match title_opt {
        Some(title) => format!("[{display}]({clean_dest} {title})"),
        None => format!("[{display}]({clean_dest})"),
    }
}

fn resolve_file_link_display_label(raw_label: &str, raw_dest: &str) -> String
{
    let mut unquoted = raw_label.trim();
    for (open, close) in [("`", "`"), ("**", "**"), ("__", "__"), ("*", "*")] {
        if let Some(inner) = unquoted.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            if !inner.is_empty() {
                unquoted = inner.trim();
            }
        }
    }

    let label_is_path = unquoted.is_empty() || unquoted.starts_with("file://") || unquoted.contains('/') || unquoted.contains('\\');
    if !label_is_path {
        return escape_md_link_label(unquoted);
    }

    let (label_core, label_line_suffix) = split_trailing_line_suffix(unquoted);
    let from_label = basename_from_path(label_core);
    let base = from_label
        .or_else(|| {
            let decoded_dest = percent_decode_uri(strip_path_locators(
                raw_dest.strip_prefix("file://localhost").or_else(|| raw_dest.strip_prefix("file://")).unwrap_or(raw_dest),
            ));
            basename_from_path(&decoded_dest)
        })
        .unwrap_or_else(|| if unquoted.is_empty() { raw_dest.to_owned() } else { unquoted.to_owned() });

    let combined = match label_line_suffix {
        Some(suf) => format!("{base}{suf}"),
        None => base,
    };
    escape_md_link_label(&combined)
}

fn basename_from_path(raw: &str) -> Option<String>
{
    let clean = strip_path_locators(raw).trim_end_matches(['/', '\\']);
    let name = Path::new(clean).file_name().and_then(|s| s.to_str()).map(str::trim)?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn split_trailing_line_suffix(s: &str) -> (&str, Option<&str>)
{
    let without_frag = s.split('#').next().unwrap_or(s);
    if let Some((head, tail)) = without_frag.rsplit_once(':') {
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit() || b == b'-') && !head.is_empty() {
            if let Some((head2, tail2)) = head.rsplit_once(':') {
                if !tail2.is_empty() && tail2.bytes().all(|b| b.is_ascii_digit()) && !head2.is_empty() {
                    return (head2, Some(&without_frag[head2.len()..]));
                }
            }
            return (head, Some(&without_frag[head.len()..]));
        }
    }
    (s, None)
}

fn escape_md_link_label(label: &str) -> String
{
    label.replace('[', r"\[").replace(']', r"\]")
}

fn encode_file_link_destination(dest: &str) -> String
{
    let mut out = String::with_capacity(dest.len() + 8);
    for ch in dest.chars() {
        match ch {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(ch),
        }
    }
    out
}

fn strip_path_locators(raw: &str) -> &str
{
    let no_frag = raw.split('#').next().unwrap_or(raw);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    split_trailing_line_suffix(no_query).0
}

/// Parses a clicked Markdown link URL strictly into a safe web, mailto, or local file path target (`#1`, `#9`, `P0-4`).
pub fn parse_clicked_link_target(raw_url: &str) -> ParsedLinkTarget
{
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return ParsedLinkTarget::Ignored;
    }

    if let Ok(parsed) = url::Url::parse(trimmed) {
        match parsed.scheme() {
            "http" | "https" => {
                let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
                let is_local = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.starts_with("127.");
                return ParsedLinkTarget::Web {
                    url: parsed.as_str().to_owned(),
                    is_local,
                };
            }
            "mailto" => return ParsedLinkTarget::Mailto(parsed.as_str().to_owned()),
            "file" => {
                let line = extract_line_number(trimmed);
                let raw_path = parsed.to_file_path().ok().map(|p| p.to_string_lossy().into_owned()).or_else(|| {
                    let without_frag = trimmed.split('#').next().unwrap_or(trimmed).split('?').next().unwrap_or(trimmed);
                    without_frag
                        .strip_prefix("file://localhost")
                        .or_else(|| without_frag.strip_prefix("file://"))
                        .map(percent_decode_uri)
                });
                if let Some(fp) = raw_path {
                    let (clean, line_from_suffix) = strip_colon_line_suffix(&fp);
                    return ParsedLinkTarget::FilePath {
                        path: clean.replace('\\', "/"),
                        line: line.or(line_from_suffix),
                    };
                }
                return ParsedLinkTarget::Ignored;
            }
            scheme if scheme.len() == 1 && trimmed.as_bytes().get(2).is_some_and(|b| *b == b'/' || *b == b'\\') => {}
            // Do not misclassify `filename.ext:42` or `filename.ext:42:10` as an RFC 3986 URI scheme
            scheme if scheme.contains('.') && trimmed.get(scheme.len() + 1..).is_some_and(|rest| rest.bytes().next().is_some_and(|b| b.is_ascii_digit())) => {}
            _ => return ParsedLinkTarget::Ignored,
        }
    }

    let line = extract_line_number(trimmed);
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed).split('?').next().unwrap_or(trimmed);
    let decoded = percent_decode_uri(without_frag);
    let (clean, line_from_suffix) = strip_colon_line_suffix(&decoded);

    let first_seg = clean.split(['/', '\\']).next().unwrap_or("");
    if first_seg.contains(':') && !(first_seg.len() == 2 && first_seg.as_bytes()[0].is_ascii_alphabetic() && first_seg.as_bytes()[1] == b':') {
        return ParsedLinkTarget::Ignored;
    }

    ParsedLinkTarget::FilePath {
        path: clean.replace('\\', "/"),
        line: line.or(line_from_suffix),
    }
}

fn extract_line_number(raw: &str) -> Option<u32>
{
    let frag = raw.split_once('#')?.1;
    let rest = frag.strip_prefix('L').or_else(|| frag.strip_prefix('l')).unwrap_or(frag);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().ok()
}

fn strip_colon_line_suffix(path: &str) -> (String, Option<u32>)
{
    let (head, suf) = split_trailing_line_suffix(path);
    let line = suf.and_then(|s| s.trim_start_matches(':').split([':', '-']).next()).and_then(|n| n.parse::<u32>().ok());
    (head.to_owned(), line)
}

pub fn percent_decode_uri(input: &str) -> String
{
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests
{
    use super::super::normalize_markdown_file_links;
    use super::*;

    #[test]
    fn normalizes_backtick_wrapped_path_labeled_and_bare_file_links_to_filename_only()
    {
        let input = "修改了 `[lsp.lua](file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua)` 和 [lua/plugins/lsp.lua](file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua) 以及 [/home/marcus/devspace/repos/nvim/init.lua](file:///home/marcus/devspace/repos/nvim/init.lua)。";
        let got = normalize_markdown_file_links(input);
        assert_eq!(
            got,
            "修改了 [lsp.lua](file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua) 和 [lsp.lua](file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua) 以及 [init.lua](file:///home/marcus/devspace/repos/nvim/init.lua)。"
        );

        let bare = "查看 file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua。";
        assert_eq!(
            normalize_markdown_file_links(bare),
            "查看 [lsp.lua](file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua)。"
        );

        let spaced = r"\[my config.lua\](file:///home/marcus/my repo (1)/my config.lua)";
        assert_eq!(
            normalize_markdown_file_links(spaced),
            "[my config.lua](file:///home/marcus/my%20repo%20%281%29/my%20config.lua)"
        );

        let relative_and_bold = "编辑 [**lua/plugins/lsp.lua:42**](lua/plugins/lsp.lua:42) 和 <leader> 映射";
        assert_eq!(
            normalize_markdown_file_links(relative_and_bold),
            "编辑 [lsp.lua:42](lua/plugins/lsp.lua:42) 和 <leader> 映射"
        );

        let setext = "Title\n===\n---\nNext";
        assert_eq!(normalize_markdown_file_links(setext), "Title\n===\n\n---\nNext");
    }

    #[test]
    fn preserves_fenced_code_blocks_and_normal_inline_code()
    {
        let input = "```md\n[lsp.lua](file:///home/marcus/lsp.lua)\n```\n普通代码 `foo(bar)` 和 `[doc](https://example.com)` 不变。";
        assert_eq!(normalize_markdown_file_links(input), input);
    }

    #[test]
    fn parses_file_links_with_line_fragments_and_colon_suffixes_and_blocks_xss()
    {
        assert_eq!(
            parse_clicked_link_target("file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua#L10-L20"),
            ParsedLinkTarget::FilePath {
                path: "/home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua".into(),
                line: Some(10),
            }
        );
        assert_eq!(
            parse_clicked_link_target("file:///home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua:42:8"),
            ParsedLinkTarget::FilePath {
                path: "/home/marcus/devspace/repos/nvim/lua/plugins/lsp.lua".into(),
                line: Some(42),
            }
        );
        assert_eq!(
            parse_clicked_link_target("lsp.lua:42"),
            ParsedLinkTarget::FilePath {
                path: "lsp.lua".into(),
                line: Some(42),
            }
        );
        assert_eq!(parse_clicked_link_target("javascript:alert(1)"), ParsedLinkTarget::Ignored);
        assert_eq!(parse_clicked_link_target("data:text/html,hi"), ParsedLinkTarget::Ignored);
    }
}
