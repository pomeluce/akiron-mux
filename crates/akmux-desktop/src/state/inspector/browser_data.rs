//! Browser extensions, password manager, and autofill contact controllers.

use akmux_protocol::*;

use crate::i18n::Language;
use crate::state::{ToastLevel, WorkspaceState};

impl WorkspaceState
{
    pub fn refresh_browser_extensions(&mut self) -> Result<Vec<BrowserExtensionEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserExtensions(list) = self.record_error(client.call(RpcRequest::ListBrowserExtensions))? {
            self.browser_extensions = list.clone();
            return Ok(list);
        }
        Ok(self.browser_extensions.clone())
    }

    fn reload_active_browser_after_extension_change(&mut self)
    {
        self.detach_stale_browser_session();
        if self.inspector_open && self.active_right_tab().is_some_and(|t| matches!(t.kind, crate::state::RightTabKind::Browser { .. })) {
            self.activate_active_browser_right_tab();
        }
    }

    pub fn install_browser_extension(&mut self, source: String) -> Result<Vec<BrowserExtensionEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserExtensions(list) = self.record_error(client.call(RpcRequest::InstallBrowserExtension { source }))? {
            self.browser_extensions = list.clone();
            self.reload_active_browser_after_extension_change();
            self.push_toast(
                ToastLevel::Success,
                match self.language {
                    Language::ZhCn => "扩展程序已安装并重新加载浏览器",
                    Language::English => "Extension installed and browser reloaded",
                },
            );
            return Ok(list);
        }
        Ok(self.browser_extensions.clone())
    }

    pub fn toggle_browser_extension(&mut self, extension_id: &str, enabled: bool) -> Result<Vec<BrowserExtensionEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserExtensions(list) = self.record_error(client.call(RpcRequest::ToggleBrowserExtension(ToggleBrowserExtensionParams {
            extension_id: extension_id.to_owned(),
            enabled,
        })))? {
            self.browser_extensions = list.clone();
            self.reload_active_browser_after_extension_change();
            return Ok(list);
        }
        Ok(self.browser_extensions.clone())
    }

    pub fn remove_browser_extension(&mut self, extension_id: &str) -> Result<Vec<BrowserExtensionEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserExtensions(list) = self.record_error(client.call(RpcRequest::RemoveBrowserExtension {
            extension_id: extension_id.to_owned(),
        }))? {
            self.browser_extensions = list.clone();
            self.reload_active_browser_after_extension_change();
            return Ok(list);
        }
        Ok(self.browser_extensions.clone())
    }

    pub fn pack_browser_extension(&mut self, source_dir: String) -> Result<BrowserDownloadEntry, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserDownload(entry) = self.record_error(client.call(RpcRequest::PackBrowserExtension { source_dir }))? {
            self.browser_downloads.insert(0, entry.clone());
            self.push_toast(
                ToastLevel::Success,
                match self.language {
                    Language::ZhCn => format!("已打包扩展程序：{}", entry.file_name),
                    Language::English => format!("Packed extension: {}", entry.file_name),
                },
            );
            return Ok(entry);
        }
        Err(RpcError::new(RpcErrorCode::Internal, "unexpected PackBrowserExtension response"))
    }

    pub fn update_browser_extensions(&mut self) -> Result<Vec<BrowserExtensionEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserExtensions(list) = self.record_error(client.call(RpcRequest::UpdateBrowserExtensions))? {
            self.browser_extensions = list.clone();
            self.reload_active_browser_after_extension_change();
            self.push_toast(
                ToastLevel::Success,
                crate::i18n::pick(self.language, "已刷新并更新所有已安装扩展程序", "Updated all installed extensions"),
            );
            return Ok(list);
        }
        Ok(self.browser_extensions.clone())
    }

    pub fn refresh_browser_passwords(&mut self) -> Result<Vec<BrowserPasswordEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserPasswords(list) = self.record_error(client.call(RpcRequest::ListBrowserPasswords))? {
            self.browser_passwords = list.clone();
            return Ok(list);
        }
        Ok(self.browser_passwords.clone())
    }

    pub fn save_browser_password(&mut self, origin: String, username: String, password: String) -> Result<Vec<BrowserPasswordEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserPasswords(list) = self.record_error(client.call(RpcRequest::SaveBrowserPassword(SaveBrowserPasswordParams { origin, username, password })))? {
            self.browser_passwords = list.clone();
            return Ok(list);
        }
        Ok(self.browser_passwords.clone())
    }

    pub fn delete_browser_password(&mut self, id: &str) -> Result<Vec<BrowserPasswordEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserPasswords(list) = self.record_error(client.call(RpcRequest::DeleteBrowserPassword { id: id.to_owned() }))? {
            self.revealed_browser_passwords.remove(id);
            self.browser_passwords = list.clone();
            return Ok(list);
        }
        Ok(self.browser_passwords.clone())
    }

    pub fn reveal_browser_password(&mut self, id: &str) -> Result<String, RpcError>
    {
        if let Some(cached) = self.revealed_browser_passwords.get(id) {
            return Ok(cached.clone());
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        match self.record_error(client.call(RpcRequest::BrowserRevealPassword { id: id.to_owned() }))? {
            RpcResponse::BrowserPasswordSecret { id: rid, password } => {
                self.revealed_browser_passwords.insert(rid, password.clone());
                Ok(password)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected BrowserRevealPassword response")),
        }
    }

    pub fn hide_browser_password(&mut self, id: &str)
    {
        self.revealed_browser_passwords.remove(id);
    }

    pub fn refresh_browser_contacts(&mut self) -> Result<Vec<BrowserContactEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserContacts(list) = self.record_error(client.call(RpcRequest::ListBrowserContacts))? {
            self.browser_contacts = list.clone();
            return Ok(list);
        }
        Ok(self.browser_contacts.clone())
    }

    pub fn save_browser_contact(&mut self, contact: BrowserContactEntry) -> Result<Vec<BrowserContactEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserContacts(list) = self.record_error(client.call(RpcRequest::SaveBrowserContact { contact }))? {
            self.browser_contacts = list.clone();
            return Ok(list);
        }
        Ok(self.browser_contacts.clone())
    }

    pub fn delete_browser_contact(&mut self, id: &str) -> Result<Vec<BrowserContactEntry>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let RpcResponse::BrowserContacts(list) = self.record_error(client.call(RpcRequest::DeleteBrowserContact { id: id.to_owned() }))? {
            self.browser_contacts = list.clone();
            return Ok(list);
        }
        Ok(self.browser_contacts.clone())
    }
}
