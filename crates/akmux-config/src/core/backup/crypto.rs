use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use std::path::{Component, Path};

use crate::core::error::{Error, Result};
use crate::core::model::{slug, ToolId};

pub(super) const MAGIC_V1: &[u8; 8] = b"AKMUXB1\n";
pub(super) const MAGIC_V2: &[u8; 8] = b"AKMUXB2\n";

pub(super) fn valid_id(id: &str) -> bool
{
    !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

pub(super) fn safe_slug_component(value: &str) -> Result<String>
{
    let component = slug(value);
    let mut comps = Path::new(&component).components();
    if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
        return Err(Error::Backup(format!("invalid backup path component derived from {value}")));
    }
    Ok(component)
}

pub(super) fn backup_aad(schema_version: u32, id: &str, target_id: &str, tool: ToolId, logical_name: &str) -> Vec<u8>
{
    format!("{schema_version}\0{id}\0{target_id}\0{}\0{logical_name}", tool.key()).into_bytes()
}

pub(super) fn encrypt(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>>
{
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|error| Error::Backup(format!("OS random source failed: {error}")))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: plaintext, aad })
        .map_err(|_| Error::Backup("could not encrypt backup file".to_owned()))?;
    let mut output = Vec::with_capacity(MAGIC_V2.len() + nonce.len() + ciphertext.len());
    output.extend_from_slice(MAGIC_V2);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

pub(super) fn decrypt_v2(key: &[u8; 32], aad: &[u8], bytes: &[u8]) -> Result<Vec<u8>>
{
    if bytes.len() < MAGIC_V2.len() + 12 || !bytes.starts_with(MAGIC_V2) {
        return Err(Error::Backup("backup file has an invalid encrypted header".to_owned()));
    }
    let nonce = &bytes[MAGIC_V2.len()..MAGIC_V2.len() + 12];
    let ciphertext = &bytes[MAGIC_V2.len() + 12..];
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ciphertext, aad })
        .map_err(|_| Error::Backup("could not decrypt backup file".to_owned()))
}

pub(super) fn decrypt_v1(key: &[u8; 32], bytes: &[u8]) -> Result<Vec<u8>>
{
    if bytes.len() < MAGIC_V1.len() + 12 || !bytes.starts_with(MAGIC_V1) {
        return Err(Error::Backup("backup file has an invalid encrypted header".to_owned()));
    }
    let nonce = &bytes[MAGIC_V1.len()..MAGIC_V1.len() + 12];
    let ciphertext = &bytes[MAGIC_V1.len() + 12..];
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| Error::Backup("could not decrypt backup file".to_owned()))
}
