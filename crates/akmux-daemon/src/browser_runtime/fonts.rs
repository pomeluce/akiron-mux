//! Bundled Maple Mono NF CN font provisioning and non-destructive Fontconfig generation
//! for headless Linux / WSL browser processes (`akmux-cef-host` and fallback Chromium).

#[cfg(any(target_os = "linux", test))]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(any(target_os = "linux", test))]
pub(crate) const BUNDLED_BROWSER_FONT_FAMILY: &str = "Maple Mono Normal NL NF CN";
#[cfg(target_os = "linux")]
const BUNDLED_FONT_FILENAME: &str = "MapleMonoNormalNL-NF-CN-Regular.ttf";
#[cfg(target_os = "linux")]
const BUNDLED_FONT_STAMP: &str = "maple-mono-normal-nl-nf-cn-7.9";
#[cfg(target_os = "linux")]
const BUNDLED_FONT_GZ: &[u8] = include_bytes!("../../../../assets/fonts/MapleMonoNormalNL-NF-CN-Regular.ttf.gz");

#[cfg(any(target_os = "linux", test))]
fn escape_xml(raw: &str) -> String
{
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Generates a Fontconfig XML that preserves existing system fonts (if any) while registering
/// AkironMux's bundled `Maple Mono Normal NL NF CN` directory and fallback aliases so headless
/// WSL / minimal Linux Chromium never renders CJK or Nerd Font symbols as tofu (`□`).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn build_browser_fontconfig_xml(system_conf: Option<&Path>, fonts_dir: &Path, cache_dir: &Path) -> String
{
    let include_line = system_conf
        .map(|p| format!("  <include ignore_missing=\"yes\">{}</include>\n", escape_xml(&p.to_string_lossy())))
        .unwrap_or_else(|| "  <include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>\n".to_owned());
    let fonts_esc = escape_xml(&fonts_dir.to_string_lossy());
    let cache_esc = escape_xml(&cache_dir.to_string_lossy());
    let fam = escape_xml(BUNDLED_BROWSER_FONT_FAMILY);

    format!(
        "<?xml version=\"1.0\"?>\n\
<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n\
<fontconfig>\n\
{include_line}\
  <dir>{fonts_esc}</dir>\n\
  <cachedir>{cache_esc}</cachedir>\n\
  <alias><family>sans-serif</family><accept><family>{fam}</family></accept></alias>\n\
  <alias><family>serif</family><accept><family>{fam}</family></accept></alias>\n\
  <alias><family>monospace</family><accept><family>{fam}</family></accept></alias>\n\
  <alias><family>system-ui</family><accept><family>{fam}</family></accept></alias>\n\
  <alias><family>ui-sans-serif</family><accept><family>{fam}</family></accept></alias>\n\
  <alias><family>ui-monospace</family><accept><family>{fam}</family></accept></alias>\n\
</fontconfig>\n"
    )
}

/// Materializes the bundled Maple Mono NF CN font and Fontconfig wrapper once per host on Linux/WSL,
/// returning the generated `fonts.conf` path to pass via `FONTCONFIG_FILE`.
#[cfg(target_os = "linux")]
pub(crate) fn ensure_linux_browser_fontconfig() -> Option<PathBuf>
{
    let base_data = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("akmux");
    let fonts_dir = base_data.join("fonts");
    let cache_dir = dirs::cache_dir().unwrap_or_else(|| base_data.clone()).join("akmux").join("fontconfig");
    ensure_linux_browser_fontconfig_in(&fonts_dir, &cache_dir).ok()
}

#[cfg(target_os = "linux")]
fn ensure_linux_browser_fontconfig_in(fonts_dir: &Path, cache_dir: &Path) -> std::io::Result<PathBuf>
{
    use std::io::Read;

    std::fs::create_dir_all(fonts_dir)?;
    std::fs::create_dir_all(cache_dir)?;

    let ttf_path = fonts_dir.join(BUNDLED_FONT_FILENAME);
    let stamp_path = fonts_dir.join(".bundled-font-version");
    let up_to_date = ttf_path.is_file()
        && std::fs::metadata(&ttf_path).map(|m| m.len() > 0).unwrap_or(false)
        && std::fs::read_to_string(&stamp_path).map(|s| s.trim() == BUNDLED_FONT_STAMP).unwrap_or(false);

    if !up_to_date {
        let mut decoder = flate2::read::GzDecoder::new(BUNDLED_FONT_GZ);
        let mut ttf_bytes = Vec::new();
        decoder.read_to_end(&mut ttf_bytes)?;
        let tmp_path = fonts_dir.join(format!(".{BUNDLED_FONT_FILENAME}.tmp-{}", std::process::id()));
        std::fs::write(&tmp_path, &ttf_bytes)?;
        std::fs::rename(&tmp_path, &ttf_path)?;
        let _ = std::fs::write(&stamp_path, BUNDLED_FONT_STAMP);
    }

    let conf_path = fonts_dir.join("fonts.conf");
    let inherited_conf = std::env::var_os("FONTCONFIG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p != &conf_path);
    let xml = build_browser_fontconfig_xml(inherited_conf.as_deref(), fonts_dir, cache_dir);
    let should_write = std::fs::read_to_string(&conf_path).map(|existing| existing != xml).unwrap_or(true);
    if should_write {
        let tmp_conf = fonts_dir.join(format!(".fonts.conf.tmp-{}", std::process::id()));
        std::fs::write(&tmp_conf, &xml)?;
        std::fs::rename(&tmp_conf, &conf_path)?;
    }
    Ok(conf_path)
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn browser_fontconfig_xml_escapes_paths_and_includes_fallback_aliases()
    {
        let xml = build_browser_fontconfig_xml(
            Some(Path::new("/nix/store/abc&def/fonts.conf")),
            Path::new("/home/a&b/akmux/fonts"),
            Path::new("/tmp/akmux<cache>"),
        );
        assert!(xml.contains("<include ignore_missing=\"yes\">/nix/store/abc&amp;def/fonts.conf</include>"));
        assert!(xml.contains("<dir>/home/a&amp;b/akmux/fonts</dir>"));
        assert!(xml.contains("<cachedir>/tmp/akmux&lt;cache&gt;</cachedir>"));
        assert!(xml.contains("<family>sans-serif</family><accept><family>Maple Mono Normal NL NF CN</family></accept>"));
        assert!(xml.contains("<family>monospace</family><accept><family>Maple Mono Normal NL NF CN</family></accept>"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_browser_fontconfig_materializes_ttf_and_conf_idempotently()
    {
        let tmp = tempfile::tempdir().unwrap();
        let fonts_dir = tmp.path().join("fonts");
        let cache_dir = tmp.path().join("cache");
        let conf_path = ensure_linux_browser_fontconfig_in(&fonts_dir, &cache_dir).expect("materialize fontconfig");
        assert!(conf_path.is_file());
        let ttf = fonts_dir.join(BUNDLED_FONT_FILENAME);
        assert!(ttf.is_file());
        let len1 = std::fs::metadata(&ttf).unwrap().len();
        assert!(len1 > 1_000_000, "expected full CN TTF font, got {len1} bytes");

        // Second call hits stamp fast-path cleanly without corrupting files.
        let conf_path2 = ensure_linux_browser_fontconfig_in(&fonts_dir, &cache_dir).expect("idempotent second call");
        assert_eq!(conf_path, conf_path2);
        assert_eq!(std::fs::metadata(&ttf).unwrap().len(), len1);
    }
}
