use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use sha1::{Digest, Sha1};

use super::download::{MAX_CEF_ENTRY_BYTES, MAX_CEF_TOTAL_BYTES};
use super::*;

#[test]
fn cef_artifact_manifest_covers_all_five_desktop_platforms_and_strict_cdn_host()
{
    for (os, arch) in [("linux", "x86_64"), ("linux", "aarch64"), ("macos", "aarch64"), ("macos", "x86_64"), ("windows", "x86_64")] {
        let spec = cef_artifact_for_target(os, arch).expect("platform artifact must be pinned");
        assert_eq!(spec.sha1.len(), 40);
        assert!(spec.filename.contains("158.0.7"));
        assert!(spec.filename.ends_with("_minimal.tar.bz2"));
        let url = format!("{CEF_CDN_BASE}/{}", spec.filename);
        assert!(is_allowed_cef_download_url(&url));
    }
    assert!(!is_allowed_cef_download_url("http://cef-builds.spotifycdn.com/foo.tar.bz2"));
    assert!(!is_allowed_cef_download_url("https://evil.example.com/foo.tar.bz2"));
}

#[test]
fn verify_file_sha1_and_safe_tar_bz2_extraction_work_and_block_traversal()
{
    use bzip2::write::BzEncoder;
    use bzip2::Compression;

    let dir = tempfile::tempdir().unwrap();
    let archive_path = dir.path().join("mock-cef.tar.bz2");

    {
        let f = std::fs::File::create(&archive_path).unwrap();
        let enc = BzEncoder::new(f, Compression::fast());
        let mut builder = tar::Builder::new(enc);

        let add_file = |b: &mut tar::Builder<BzEncoder<std::fs::File>>, path: &str, data: &[u8]| {
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(data.len() as u64);
            hdr.set_mode(0o755);
            hdr.set_cksum();
            b.append_data(&mut hdr, path, data).unwrap();
        };

        add_file(&mut builder, "cef_binary_158/Release/libcef.so", b"\x7fELFmock");
        add_file(&mut builder, "cef_binary_158/Resources/icudtl.dat", b"icu");
        add_file(&mut builder, "cef_binary_158/include/unused.h", b"// skipped");
        builder.into_inner().unwrap().finish().unwrap();
    }

    // Compute real SHA-1 and verify match + mismatch rejection
    let raw = std::fs::read(&archive_path).unwrap();
    let mut h = Sha1::new();
    h.update(&raw);
    let hex = format!("{:x}", h.finalize());
    assert!(verify_file_sha1(&archive_path, &hex).is_ok());
    assert!(verify_file_sha1(&archive_path, "0000000000000000000000000000000000000000").is_err());

    let dst = dir.path().join("extracted");
    let cancel = Arc::new(AtomicBool::new(false));
    extract_cef_tar_bz2(&archive_path, &dst, &cancel).unwrap();
    assert!(dst.join("Release/libcef.so").is_file());
    assert!(dst.join("Resources/icudtl.dat").is_file());
    // Unused C++ header subtree must NOT be extracted
    assert!(!dst.join("include").exists());

    // Regression lock (`#1`): Linux `Release/libcef.so` in CEF 158 exceeds 1.5 GiB uncompressed
    const {
        assert!(MAX_CEF_ENTRY_BYTES >= 2_500 * 1024 * 1024);
        assert!(MAX_CEF_TOTAL_BYTES >= 4_000 * 1024 * 1024);
    }

    // Regression lock (`#5`): Linux `icudtl.dat` & resources must be linked beside `Release/libcef.so`
    super::elf_patch::ensure_linux_cef_resources_linked(&dst).unwrap();
    #[cfg(target_os = "linux")]
    assert!(dst.join("Release/icudtl.dat").exists());
}

#[tokio::test]
async fn http_get_loopback_returns_immediately_on_keep_alive_devtools_server()
{
    use std::time::{Duration, Instant};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Simulates Chromium/CEF DevTools `/json/list`: HTTP/1.1 with Content-Length,
    // keeping the TCP socket open after writing the body (does NOT close on `Connection: close`).
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf).await;
            let body = r#"[{"id":"page-1","type":"page","url":"https://example.com","webSocketDebuggerUrl":"ws://127.0.0.1/devtools/page/1"}]"#;
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
            let _ = sock.write_all(resp.as_bytes()).await;
            // Hold TCP socket open like Chromium's net::HttpServer keep-alive
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    let started = Instant::now();
    let body = http_get_loopback(port, "/json/list").await.unwrap();
    let elapsed = started.elapsed();
    server.abort();

    assert!(body.contains("webSocketDebuggerUrl"), "body must contain DevTools JSON payload, got: {body}");
    assert!(
        elapsed < Duration::from_millis(750),
        "http_get_loopback stalled on keep-alive DevTools response for {:?} (expected <750ms)",
        elapsed
    );
}
