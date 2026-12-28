use super::*;

#[cfg(target_os = "linux")]
#[test]
fn decodes_desktop_tray_app_icons_without_black_fallback()
{
    let (w, h, buf) = linux_sni::decode_icon_argb32(linux_sni::TRAY_PNG_32).expect("32x32 app icon decodes");
    assert_eq!((w, h), (32, 32));
    assert_eq!(buf.len(), 32 * 32 * 4);
    assert!(buf.as_chunks::<4>().0.iter().any(|px| px[0] > 0 && (px[1] > 40 || px[2] > 40 || px[3] > 40)));

    let (w2, h2, buf2) = linux_sni::decode_icon_argb32(linux_sni::TRAY_PNG_128).expect("128x128 app icon decodes");
    assert_eq!((w2, h2), (128, 128));
    assert_eq!(buf2.len(), 128 * 128 * 4);
}

#[test]
fn tray_menu_is_strictly_localized_and_splits_recent_chats_with_more_submenu()
{
    let threads: Vec<TrayRecentThread> = (1..=6)
        .map(|i| TrayRecentThread {
            id: format!("t-{i}"),
            title: format!("Thread {i}"),
        })
        .collect();

    let zh = build_tray_menu_model(&TrayMenuSnapshot {
        language: Language::ZhCn,
        recent_threads: threads.clone(),
    });
    assert_eq!(zh[0].label, "最近聊天");
    assert!(!zh[0].enabled);
    assert_eq!(zh[1].thread_id.as_deref(), Some("t-1"));
    assert_eq!(zh[4].thread_id.as_deref(), Some("t-4"));
    assert_eq!(zh[5].label, "更多");
    assert_eq!(zh[5].children.len(), 2);
    assert_eq!(zh[5].children[0].thread_id.as_deref(), Some("t-5"));
    assert!(zh.iter().any(|e| e.label == "新聊天" && e.id == 11));
    assert!(zh.iter().any(|e| e.label == "显示界面" && e.id == 12));
    assert!(zh.iter().any(|e| e.label == "退出程序" && e.id == 14));
    // Zero mixed bilingual labels!
    assert!(zh.iter().all(|e| !e.label.contains("Show AkironMux") && !e.label.contains("Quit AkironMux")));

    let en = build_tray_menu_model(&TrayMenuSnapshot {
        language: Language::English,
        recent_threads: threads,
    });
    assert_eq!(en[0].label, "Recent Chats");
    assert_eq!(en[5].label, "More");
    assert!(en.iter().any(|e| e.label == "New Chat" && e.id == 11));
    assert!(en.iter().any(|e| e.label == "Show Window" && e.id == 12));
    assert!(en.iter().any(|e| e.label == "Quit" && e.id == 14));
    assert!(en.iter().all(|e| !e.label.contains("显示") && !e.label.contains("退出")));
}
