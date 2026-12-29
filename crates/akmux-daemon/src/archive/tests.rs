use std::fs;
use std::io::Write;

use flate2::write::DeflateEncoder;
use flate2::Compression;

use super::*;

fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8>
{
    let mut buf = Vec::new();
    let mut cd = Vec::new();
    for &(name, content, deflate) in entries {
        let local_off = buf.len() as u32;
        let (method, payload): (u16, Vec<u8>) = if deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(content).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, content.to_vec())
        };
        // Local file header
        buf.extend_from_slice(b"PK\x03\x04");
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&method.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // time/date
        buf.extend_from_slice(&0u32.to_le_bytes()); // crc
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(content.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(&payload);

        // Central directory header
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = buf.len() as u32;
    let cd_len = cd.len() as u32;
    buf.extend_from_slice(&cd);
    // EOCD
    buf.extend_from_slice(b"PK\x05\x06");
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    buf.extend_from_slice(&cd_len.to_le_bytes());
    buf.extend_from_slice(&cd_off.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

#[test]
fn extracts_stored_deflate_and_crx3_and_blocks_zip_slip()
{
    let zip = build_test_zip(&[
        ("my-skill/SKILL.md", b"---\nname: my-skill\ndescription: demo\n---\n# Hi", true),
        ("my-skill/scripts/run.sh", b"#!/bin/sh\necho ok\n", false),
    ]);
    let dst = tempfile::tempdir().unwrap();
    let count = extract_zip_or_crx_bytes(&zip, dst.path()).unwrap();
    assert_eq!(count, 2);
    assert!(dst.path().join("my-skill/SKILL.md").is_file());
    assert!(dst.path().join("my-skill/scripts/run.sh").is_file());

    // Wrap in synthetic CRX3 header
    let mut crx3 = Vec::new();
    crx3.extend_from_slice(b"Cr24");
    crx3.extend_from_slice(&3u32.to_le_bytes());
    crx3.extend_from_slice(&4u32.to_le_bytes());
    crx3.extend_from_slice(&[0u8; 4]);
    crx3.extend_from_slice(&zip);
    let dst_crx = tempfile::tempdir().unwrap();
    assert_eq!(extract_zip_or_crx_bytes(&crx3, dst_crx.path()).unwrap(), 2);

    // Zip-slip MUST fail
    let bad_zip = build_test_zip(&[("../evil.txt", b"pwned", false)]);
    let dst_bad = tempfile::tempdir().unwrap();
    assert!(extract_zip_or_crx_bytes(&bad_zip, dst_bad.path()).is_err());
}

#[test]
fn create_zip_from_dir_roundtrips_and_skips_git_metadata()
{
    let src = tempfile::tempdir().unwrap();
    fs::write(src.path().join("manifest.json"), br#"{"manifest_version":3,"name":"Demo","version":"1.2.3"}"#).unwrap();
    fs::create_dir_all(src.path().join("js")).unwrap();
    fs::write(src.path().join("js/bg.js"), b"console.log('ok');").unwrap();
    fs::create_dir_all(src.path().join(".git")).unwrap();
    fs::write(src.path().join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();

    let out_dir = tempfile::tempdir().unwrap();
    let out_zip = out_dir.path().join("demo.zip");
    let size = create_zip_from_dir(src.path(), &out_zip).unwrap();
    assert!(size > 64);

    let bytes = fs::read(&out_zip).unwrap();
    let extracted = tempfile::tempdir().unwrap();
    let count = extract_zip_or_crx_bytes(&bytes, extracted.path()).unwrap();
    assert_eq!(count, 2);
    assert!(extracted.path().join("manifest.json").is_file());
    assert_eq!(fs::read_to_string(extracted.path().join("js/bg.js")).unwrap(), "console.log('ok');");
    assert!(!extracted.path().join(".git").exists());
}
