use std::{env, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=LLVM_CONFIG");
    if env::var_os("CARGO_FEATURE_IN_PROCESS_LLVM").is_none() {
        return;
    }
    assert!(
        env::var("TARGET").as_deref() == Ok("aarch64-apple-darwin")
            && env::var("HOST").as_deref() == Ok("aarch64-apple-darwin"),
        "in-process-llvm requires a native macOS arm64 build"
    );
    let config = env::var_os("LLVM_CONFIG").unwrap_or_else(|| "llvm-config".into());
    let query = |args: &[&str]| {
        let output = Command::new(&config)
            .args(args)
            .output()
            .unwrap_or_else(|e| {
                panic!("cannot run {config:?}: {e}; set LLVM_CONFIG to an LLVM 23 llvm-config")
            });
        assert!(
            output.status.success(),
            "{config:?} {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let version = query(&["--version"]);
    assert!(
        version.starts_with("23."),
        "in-process-llvm requires LLVM 23; {config:?} reports {version}"
    );
    let lib_path = query(&[
        "--link-shared",
        "--libfiles",
        "core",
        "irreader",
        "passes",
        "aarch64codegen",
    ]);
    let path = Path::new(&lib_path);
    let library = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("lib"))
        .and_then(|name| name.strip_suffix(".dylib"))
        .filter(|_| path.is_absolute() && path.is_file())
        .unwrap_or_else(|| panic!("expected one shared LLVM dylib, got {lib_path:?}"));
    println!("cargo:rerun-if-changed={lib_path}");
    println!(
        "cargo:rustc-link-search=native={}",
        path.parent().unwrap().display()
    );
    println!("cargo:rustc-link-lib=dylib={library}");
}
