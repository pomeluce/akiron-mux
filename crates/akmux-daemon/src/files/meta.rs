use std::collections::HashMap;
use std::path::Path;

use akmux_protocol::WorkspaceFileGitStatus;

pub(super) fn git_status_map(root: &Path) -> HashMap<String, WorkspaceFileGitStatus>
{
    let mut map = HashMap::new();
    let clean_root = crate::storage::strip_windows_verbatim_prefix(&root.to_string_lossy());
    let Ok(out) = crate::process_util::std_background_command("git")
        .args(["status", "--porcelain", "-uall"])
        .current_dir(&clean_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    let repo_prefix = crate::process_util::std_background_command("git")
        .args(["rev-parse", "--show-prefix"])
        .current_dir(&clean_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\\', "/"))
        .unwrap_or_default();

    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let raw_path = line[3..].trim();
        let full_path = raw_path.rsplit_once(" -> ").map(|(_, dst)| dst).unwrap_or(raw_path).trim_matches('"').replace('\\', "/");
        let path = if repo_prefix.is_empty() {
            full_path
        } else if let Some(rel) = full_path.strip_prefix(&repo_prefix) {
            rel.to_owned()
        } else {
            continue;
        };
        let status = match code {
            "??" => WorkspaceFileGitStatus::Untracked,
            s if s.contains('R') => WorkspaceFileGitStatus::Renamed,
            s if s.contains('A') => WorkspaceFileGitStatus::Added,
            s if s.contains('D') => WorkspaceFileGitStatus::Deleted,
            s if s.contains('M') => WorkspaceFileGitStatus::Modified,
            _ => WorkspaceFileGitStatus::Modified,
        };
        map.insert(path, status);
    }
    map
}

pub(super) fn lookup_git_status(map: &HashMap<String, WorkspaceFileGitStatus>, rel: &str, is_dir: bool) -> WorkspaceFileGitStatus
{
    if let Some(st) = map.get(rel) {
        return *st;
    }
    if is_dir {
        let prefix = format!("{rel}/");
        if map.keys().any(|k| k.starts_with(&prefix)) {
            return WorkspaceFileGitStatus::Modified;
        }
    }
    WorkspaceFileGitStatus::None
}

pub(super) fn image_mime_for_ext(ext: &str) -> Option<&'static str>
{
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

pub(super) fn infer_language_for_file(file_name: &str, ext: &str) -> Option<String>
{
    let lower_name = file_name.to_ascii_lowercase();
    let by_name = match lower_name.as_str() {
        "dockerfile" | "containerfile" => Some("dockerfile"),
        "makefile" | "gnumakefile" | "justfile" => Some("makefile"),
        "cmakelists.txt" => Some("cmake"),
        "cargo.lock" | "flake.lock" => Some("json"),
        ".gitignore" | ".dockerignore" | ".env" | ".env.example" | ".env.local" => Some("bash"),
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" => Some("bash"),
        "gemfile" | "rakefile" | "vagrantfile" => Some("ruby"),
        _ => None,
    };
    if let Some(l) = by_name {
        return Some(l.to_owned());
    }
    let lang = match ext {
        "rs" => "rust",
        "ts" => "ts",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "py" | "pyi" => "python",
        "sh" | "bash" | "zsh" | "ksh" => "bash",
        "fish" => "fish",
        "ps1" | "psm1" => "powershell",
        "bat" | "cmd" => "batch",
        "toml" => "toml",
        "json" | "jsonl" | "jsonc" | "arb" => "json",
        "md" | "markdown" | "mdx" => "markdown",
        "diff" | "patch" => "diff",
        "yml" | "yaml" => "yaml",
        "html" | "htm" => "html",
        "xml" | "svg" | "plist" | "xhtml" => "xml",
        "css" => "css",
        "scss" => "scss",
        "sass" => "sass",
        "less" => "less",
        "vue" => "vue",
        "svelte" => "svelte",
        "astro" => "astro",
        "sql" => "sql",
        "nix" => "nix",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "cs",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "m" | "mm" => "objc",
        "rb" => "ruby",
        "php" => "php",
        "lua" => "lua",
        "zig" => "zig",
        "dart" => "dart",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "hs" => "haskell",
        "ml" | "mli" => "ocaml",
        "clj" | "cljs" => "clojure",
        "scala" | "sc" => "scala",
        "r" => "r",
        "pl" | "pm" => "perl",
        "proto" => "protobuf",
        "graphql" | "gql" => "graphql",
        "tf" | "tfvars" | "hcl" => "hcl",
        "cmake" => "cmake",
        "dockerfile" => "dockerfile",
        "ini" | "cfg" | "conf" => "ini",
        "tex" | "sty" => "latex",
        "glsl" | "vert" | "frag" => "glsl",
        "wgsl" => "wgsl",
        "asm" | "s" => "asm",
        "vim" => "viml",
        "csv" => "csv",
        _ => {
            if !ext.is_empty() && ext.len() <= 16 && ext.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '#') {
                return Some(ext.to_owned());
            }
            return None;
        }
    };
    Some(lang.to_owned())
}
