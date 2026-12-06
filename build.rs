use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main()
{
    println!("cargo:rerun-if-changed=assets/akiron-mux.rc");
    println!("cargo:rerun-if-changed=assets/icons/akiron-mux.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var_os("CARGO_FEATURE_GUI").is_none() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let rc_path = PathBuf::from("assets/akiron-mux.rc");
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let linked = match target_env.as_str() {
        "msvc" => {
            let res_path = out_dir.join("akiron-mux.res");
            let ok = try_compile_rc("llvm-rc", &["/I", "assets", "/fo", &res_path.to_string_lossy(), &rc_path.to_string_lossy()])
                || try_compile_rc("rc.exe", &["/nologo", "/I", "assets", "/fo", &res_path.to_string_lossy(), &rc_path.to_string_lossy()]);
            ok.then_some(res_path)
        }
        "gnu" => {
            let obj_path = out_dir.join("akiron-mux.res.o");
            let ok = try_compile_rc(
                "x86_64-w64-mingw32-windres",
                &["-I", "assets", &rc_path.to_string_lossy(), "-O", "coff", "-o", &obj_path.to_string_lossy()],
            ) || try_compile_rc("windres", &["-I", "assets", &rc_path.to_string_lossy(), "-O", "coff", "-o", &obj_path.to_string_lossy()]);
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

fn try_compile_rc(tool: &str, args: &[&str]) -> bool
{
    Command::new(tool).args(args).status().is_ok_and(|status| status.success())
}
