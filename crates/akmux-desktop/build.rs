use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main()
{
    let assets_dir = PathBuf::from("../../assets");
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
    let assets_arg = assets_dir.to_string_lossy().into_owned();
    let rc_arg = rc_path.to_string_lossy().into_owned();

    let linked = match target_env.as_str() {
        "msvc" => {
            let res_path = out_dir.join("akiron-mux.res");
            let res_arg = res_path.to_string_lossy().into_owned();
            let ok =
                try_compile_rc("llvm-rc", &["/I", &assets_arg, "/fo", &res_arg, &rc_arg]) || try_compile_rc("rc.exe", &["/nologo", "/I", &assets_arg, "/fo", &res_arg, &rc_arg]);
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

fn try_compile_rc(tool: &str, args: &[&str]) -> bool
{
    Command::new(tool).args(args).status().is_ok_and(|status| status.success())
}
