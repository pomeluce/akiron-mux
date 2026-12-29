use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main()
{
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"));
    let assets_dir = manifest_dir.join("../../assets");
    let rc_path = assets_dir.join("akiron-mux.rc");
    let ico_path = assets_dir.join("icons/akiron-mux.ico");

    println!("cargo:rerun-if-changed={}", rc_path.display());
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var_os("CARGO_FEATURE_GUI").is_none() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".to_owned());
    let assets_arg = assets_dir.to_string_lossy().into_owned();
    let rc_arg = rc_path.to_string_lossy().into_owned();

    let linked = match target_env.as_str() {
        "msvc" => {
            let res_path = out_dir.join("akiron-mux.res");
            let res_arg = res_path.to_string_lossy().into_owned();
            let ok = find_msvc_llvm_rc_candidates()
                .iter()
                .any(|tool| try_compile_rc(tool, &["/I", &assets_arg, "/fo", &res_arg, &rc_arg]))
                || find_windows_sdk_rc_candidates(&target_arch)
                    .iter()
                    .any(|tool| try_compile_rc(tool, &["/nologo", "/I", &assets_arg, "/fo", &res_arg, &rc_arg]));
            ok.then_some(res_path)
        }
        "gnu" => {
            let obj_path = out_dir.join("akiron-mux.res.o");
            let obj_arg = obj_path.to_string_lossy().into_owned();
            let ok = try_compile_rc("x86_64-w64-mingw32-windres", &["-I", &assets_arg, &rc_arg, "-O", "coff", "-o", &obj_arg])
                || try_compile_rc("windres", &["-I", &assets_arg, &rc_arg, "-O", "coff", "-o", &obj_arg]);
            ok.then_some(obj_path)
        }
        _ => None,
    };

    if let Some(artifact) = linked {
        println!("cargo:rustc-link-arg-bin=akmux={}", artifact.display());
    } else {
        println!("cargo:warning=No compatible Windows resource compiler found for {target_env}; skipping akiron-mux.ico embedding");
    }
}

fn find_msvc_llvm_rc_candidates() -> Vec<String>
{
    let mut out = vec!["llvm-rc".to_owned()];
    if let Ok(pf) = env::var("ProgramFiles") {
        let candidate = PathBuf::from(pf).join("LLVM").join("bin").join("llvm-rc.exe");
        if candidate.is_file() {
            out.push(candidate.to_string_lossy().into_owned());
        }
    }
    out
}

fn find_windows_sdk_rc_candidates(target_arch: &str) -> Vec<String>
{
    let mut out = vec!["rc.exe".to_owned()];
    let sdk_arch = match target_arch {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    let mut roots = Vec::new();
    if let Ok(pf86) = env::var("ProgramFiles(x86)") {
        roots.push(PathBuf::from(pf86).join("Windows Kits").join("10").join("bin"));
    }
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"));
    let mut found = Vec::new();
    for root in roots {
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                let candidate = entry.path().join(sdk_arch).join("rc.exe");
                if candidate.is_file() {
                    found.push(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    found.sort();
    found.reverse();
    out.extend(found);
    out
}

fn try_compile_rc(tool: &str, args: &[&str]) -> bool
{
    Command::new(tool).args(args).status().is_ok_and(|status| status.success())
}
