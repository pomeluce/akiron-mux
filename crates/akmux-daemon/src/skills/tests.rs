use std::fs;

use super::*;

#[test]
fn skill_manager_respects_enabled_agents_dedups_symlinks_and_toggles_without_breaking_links()
{
    let home = tempfile::tempdir().unwrap();
    let shared = home.path().join(".agents/skills");
    let codex_home = home.path().join(".codex");
    let agy_home = home.path().join(".gemini/antigravity-cli");
    let pi_home = home.path().join(".pi/agent");
    fs::create_dir_all(shared.join("tdd")).unwrap();
    fs::create_dir_all(codex_home.join("skills/.system/built")).unwrap();
    fs::create_dir_all(&agy_home).unwrap();
    fs::create_dir_all(pi_home.join("skills/pi-only")).unwrap();

    fs::write(shared.join("tdd/SKILL.md"), "---\nname: tdd\ndescription: Test-driven workflow\n---\n\n# TDD\n").unwrap();
    fs::write(codex_home.join("skills/.system/built/SKILL.md"), "---\nname: built\ndescription: Builtin\n---\n").unwrap();
    fs::write(pi_home.join("skills/pi-only/SKILL.md"), "---\nname: pi-only\ndescription: Pi skill\n---\n").unwrap();
    fs::write(codex_home.join("config.toml"), "model = \"gpt-5.4\"\n").unwrap();

    // Symlink Antigravity skills dir to ~/.agents/skills (exact setup on real user host!)
    #[cfg(unix)]
    std::os::unix::fs::symlink(&shared, agy_home.join("skills")).unwrap();

    let mgr = SkillManager::new(SkillRoots {
        shared_global: shared.clone(),
        codex_home: codex_home.clone(),
        agy_home: agy_home.clone(),
        pi_home: pi_home.clone(),
    });

    // Only Codex & Antigravity enabled -> Pi-only skill MUST NOT appear!
    let list = mgr.list_skills(&[AgentKind::Codex, AgentKind::Antigravity], None);
    assert!(list.iter().any(|s| s.name == "tdd" && s.scope == SkillScope::SharedGlobal));
    assert_eq!(list.iter().filter(|s| s.name == "tdd").count(), 1, "symlinked dir must dedup to 1 entry");
    assert!(list.iter().all(|s| s.name != "pi-only"), "disabled Pi agent skills must be hidden");
    assert!(list.iter().any(|s| s.name == "built" && s.read_only));

    // Toggle tdd OFF for Codex only -> symlink untouched, unmanaged config.toml preserved!
    let tdd_path = list.iter().find(|s| s.name == "tdd").unwrap().path.clone();
    mgr.set_skill_agent_enabled(&tdd_path, AgentKind::Codex, false, &[]).unwrap();
    #[cfg(unix)]
    assert!(fs::symlink_metadata(agy_home.join("skills")).unwrap().file_type().is_symlink());
    let toml = fs::read_to_string(codex_home.join("config.toml")).unwrap();
    assert!(toml.contains("model = \"gpt-5.4\""));
    assert!(toml.contains("enabled = false"));

    let list2 = mgr.list_skills(&[AgentKind::Codex, AgentKind::Antigravity], None);
    let tdd2 = list2.iter().find(|s| s.name == "tdd").unwrap();
    assert!(!tdd2.enabled_for_agents.contains(&AgentKind::Codex));
    assert!(tdd2.enabled_for_agents.contains(&AgentKind::Antigravity));

    // Create & delete user skill + verify arbitrary external file read/write is blocked (`H1`)
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("SKILL.md"), "secret").unwrap();
    assert!(mgr.read_skill_markdown(&outside.path().to_string_lossy(), &[]).is_err());
    assert!(mgr
        .save_skill("x", "d", "hack", SkillScope::SharedGlobal, None, None, Some(&outside.path().to_string_lossy()), &[])
        .is_err());

    let created = mgr
        .save_skill("my-custom", "My helper skill", "# Steps", SkillScope::SharedGlobal, None, None, None, &[])
        .unwrap();
    assert!(created.join("SKILL.md").is_file());
    mgr.delete_skill(&created.to_string_lossy(), &[]).unwrap();
    assert!(!created.exists());

    // Project-scope skill delete works when registered project root is provided (`H1`)
    let proj = tempfile::tempdir().unwrap();
    let proj_skill = mgr
        .save_skill(
            "proj-helper",
            "Project skill",
            "# Steps",
            SkillScope::Project,
            None,
            Some(proj.path()),
            None,
            &[proj.path().to_path_buf()],
        )
        .unwrap();
    mgr.delete_skill(&proj_skill.to_string_lossy(), &[proj.path().to_path_buf()]).unwrap();
    assert!(!proj_skill.exists());

    // Cannot delete built-in skill
    let built_path = list.iter().find(|s| s.name == "built").unwrap().path.clone();
    assert!(mgr.delete_skill(&built_path, &[]).is_err());

    // Multi-file skill package CRUD + local ZIP import (`#17`)
    let pkg_dir = mgr
        .save_skill_package(
            "multi-pkg",
            "Multi-file helper",
            SkillScope::SharedGlobal,
            None,
            None,
            None,
            &[
                SkillPackageFile {
                    rel_path: "SKILL.md".into(),
                    content: "# Multi\nRun scripts/check.sh\n".into(),
                },
                SkillPackageFile {
                    rel_path: "scripts/check.sh".into(),
                    content: "#!/usr/bin/env bash\necho ok\n".into(),
                },
                SkillPackageFile {
                    rel_path: "references/guide.md".into(),
                    content: "# Reference\nDetails\n".into(),
                },
            ],
            &[],
        )
        .unwrap();
    let pkg_str = pkg_dir.to_string_lossy().into_owned();
    let (_, ro, files) = mgr.list_skill_files(&pkg_str, &[]).unwrap();
    assert!(!ro);
    assert_eq!(files.len(), 3);
    let (_, script_body, _) = mgr.read_skill_file(&pkg_str, "scripts/check.sh", &[]).unwrap();
    assert!(script_body.contains("echo ok"));
    mgr.save_skill_file(&pkg_str, "scripts/extra.py", "print(1)\n", &[]).unwrap();
    mgr.delete_skill_file(&pkg_str, "scripts/extra.py", &[]).unwrap();
    assert!(mgr.delete_skill_file(&pkg_str, "SKILL.md", &[]).is_err());
    assert!(mgr.save_skill_file(&pkg_str, "../escape.txt", "no", &[]).is_err());
}
