//! Browser extension installation (CWS, HTTPS, local CRX/ZIP, unpacked dir), removal, syncing, and packing.

use std::path::{Path, PathBuf};

use akmux_protocol::*;

use super::BrowserManager;
use crate::browser_runtime::{ensure_private_dir, extract_chrome_web_store_id, find_extension_manifest_dir, read_extension_manifest_meta, validate_extension_dir};
use crate::storage::now_rfc3339;

impl BrowserManager
{
    /// Installs a Chromium extension from a Chrome Web Store URL, 32-char Extension ID,
    /// local `.crx` / `.zip` archive, or unpacked extension directory (`#12`).
    pub fn install_extension(&self, source: &str) -> Result<BrowserExtensionEntry, RpcError>
    {
        let src = source.trim();
        if src.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "extension source cannot be empty"));
        }
        let ext_root = self
            .inner
            .profiles_root
            .parent()
            .map(|p| p.join("browser-extensions"))
            .unwrap_or_else(|| self.inner.profiles_root.join("extensions"));
        std::fs::create_dir_all(&ext_root).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;

        // 1. Chrome Web Store URL or 32-letter extension ID (`a`..=`p`)
        if let Some(cws_id) = extract_chrome_web_store_id(src) {
            let crx_url = format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D{cws_id}%26uc");
            let bytes = crate::archive::download_https_bytes(&crx_url, crate::archive::MAX_ARCHIVE_BYTES)?;
            let dst = ext_root.join(&cws_id);
            if dst.exists() {
                let _ = std::fs::remove_dir_all(&dst);
            }
            if let Err(err) = crate::archive::extract_zip_or_crx_bytes(&bytes, &dst) {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(err);
            }
            let manifest_dir = find_extension_manifest_dir(&dst).unwrap_or_else(|| dst.clone());
            let Some(meta) = read_extension_manifest_meta(&manifest_dir) else {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "downloaded Chrome Web Store package does not contain a valid manifest.json",
                ));
            };
            let options_url = meta.options_page.map(|pg| format!("chrome-extension://{cws_id}/{pg}"));
            let entry = BrowserExtensionEntry {
                id: cws_id.clone(),
                name: meta.name,
                version: meta.version,
                path: manifest_dir.to_string_lossy().into_owned(),
                source_url: Some(format!("https://chromewebstore.google.com/detail/{cws_id}")),
                enabled: true,
                description: meta.description,
                options_url,
            };
            self.add_extension_dir_runtime(manifest_dir);
            return Ok(entry);
        }

        // 2. Direct HTTPS `.crx` or `.zip` URL
        if src.starts_with("https://") || src.starts_with("http://") {
            let bytes = crate::archive::download_https_bytes(src, crate::archive::MAX_ARCHIVE_BYTES)?;
            let ext_id = format!("ext-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
            let dst = ext_root.join(&ext_id);
            if let Err(err) = crate::archive::extract_zip_or_crx_bytes(&bytes, &dst) {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(err);
            }
            let manifest_dir = find_extension_manifest_dir(&dst).unwrap_or_else(|| dst.clone());
            let Some(meta) = read_extension_manifest_meta(&manifest_dir) else {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive does not contain a valid manifest.json"));
            };
            let entry = BrowserExtensionEntry {
                id: ext_id,
                name: meta.name,
                version: meta.version,
                path: manifest_dir.to_string_lossy().into_owned(),
                source_url: Some(src.to_owned()),
                enabled: true,
                description: meta.description,
                options_url: meta.options_page,
            };
            self.add_extension_dir_runtime(manifest_dir);
            return Ok(entry);
        }

        // 3. Local `.crx` / `.zip` archive or unpacked directory
        let local = std::fs::canonicalize(Path::new(src)).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("extension source `{src}` not found: {e}")))?;
        if local.is_file() {
            let ext = local.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "crx" && ext != "zip" {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "extension file must be a .crx/.zip archive or an unpacked directory",
                ));
            }
            let meta_fs = std::fs::metadata(&local).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            if meta_fs.len() > crate::archive::MAX_ARCHIVE_BYTES as u64 {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "extension archive exceeds maximum allowed size"));
            }
            let bytes = std::fs::read(&local).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            let ext_id = format!("ext-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
            let dst = ext_root.join(&ext_id);
            if let Err(err) = crate::archive::extract_zip_or_crx_bytes(&bytes, &dst) {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(err);
            }
            let manifest_dir = find_extension_manifest_dir(&dst).unwrap_or_else(|| dst.clone());
            let Some(meta) = read_extension_manifest_meta(&manifest_dir) else {
                let _ = std::fs::remove_dir_all(&dst);
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive does not contain a valid manifest.json"));
            };
            let entry = BrowserExtensionEntry {
                id: ext_id,
                name: meta.name,
                version: meta.version,
                path: manifest_dir.to_string_lossy().into_owned(),
                source_url: None,
                enabled: true,
                description: meta.description,
                options_url: meta.options_page,
            };
            self.add_extension_dir_runtime(manifest_dir);
            return Ok(entry);
        }

        let validated = validate_extension_dir(src)?;
        let (name, version, description, options_url) = match read_extension_manifest_meta(&validated) {
            Some(m) => (m.name, m.version, m.description, m.options_page),
            None => (validated.file_name().and_then(|s| s.to_str()).unwrap_or("extension").to_owned(), "local".into(), None, None),
        };
        let ext_id = format!("local-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let entry = BrowserExtensionEntry {
            id: ext_id,
            name,
            version,
            path: validated.to_string_lossy().into_owned(),
            source_url: None,
            enabled: true,
            description,
            options_url,
        };
        self.add_extension_dir_runtime(validated);
        Ok(entry)
    }

    /// Safely removes an extracted extension directory ONLY if it canonically resides
    /// inside this daemon's own managed `browser-extensions/` folder (removing the direct
    /// managed child directory so nested wrapper folders don't leak, and never touching user source dirs).
    pub fn remove_managed_extension_dir(&self, path: &str)
    {
        let managed_root = self
            .inner
            .profiles_root
            .parent()
            .map(|p| p.join("browser-extensions"))
            .unwrap_or_else(|| self.inner.profiles_root.join("extensions"));
        let Ok(canon_root) = std::fs::canonicalize(&managed_root) else {
            return;
        };
        let Ok(canon_target) = std::fs::canonicalize(Path::new(path)) else {
            return;
        };
        let Ok(rel) = canon_target.strip_prefix(&canon_root) else {
            return;
        };
        if let Some(std::path::Component::Normal(top_dir)) = rel.components().next() {
            let owned_dir = canon_root.join(top_dir);
            if owned_dir != canon_root && owned_dir.starts_with(&canon_root) {
                let _ = std::fs::remove_dir_all(&owned_dir);
            }
        }
    }

    pub fn sync_extension_dirs(&self, dirs: Vec<PathBuf>)
    {
        if let Ok(mut g) = self.inner.extensions_dirs.lock() {
            *g = dirs;
        }
    }

    fn add_extension_dir_runtime(&self, dir: PathBuf)
    {
        if let Ok(mut g) = self.inner.extensions_dirs.lock() {
            if !g.contains(&dir) {
                g.push(dir);
            }
        }
    }

    /// Packages an unpacked browser extension directory (containing `manifest.json`) into a standard
    /// re-importable `.zip` archive in the browser downloads directory (`#3`).
    pub fn pack_extension_dir(&self, source_dir: &str) -> Result<BrowserDownloadEntry, RpcError>
    {
        let valid_dir = validate_extension_dir(source_dir)?;
        let meta = read_extension_manifest_meta(&valid_dir).ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "extension directory must contain a valid manifest.json"))?;
        let dl_root = self
            .inner
            .downloads_root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| self.inner.profiles_root.join("downloads"));
        ensure_private_dir(&dl_root).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;

        let slug: String = meta
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches('-')
            .chars()
            .take(48)
            .collect();
        let ver: String = meta
            .version
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '.' | '-' | '_'))
            .take(20)
            .collect();
        let file_name = format!("{}-{}.zip", if slug.is_empty() { "extension" } else { &slug }, if ver.is_empty() { "1.0" } else { &ver });
        let dst = dl_root.join(&file_name);
        let size_bytes = crate::archive::create_zip_from_dir(&valid_dir, &dst)?;
        let entry = BrowserDownloadEntry {
            id: format!("pack-{}", uuid::Uuid::new_v4().simple()),
            file_name,
            path: dst.to_string_lossy().into_owned(),
            size_bytes,
            created_at: now_rfc3339(),
        };
        if let Ok(mut list) = self.inner.downloads.lock() {
            list.push(entry.clone());
        }
        Ok(entry)
    }
}
