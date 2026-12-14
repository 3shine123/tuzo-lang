fn main() {
    println!("cargo:rerun-if-env-changed=LLVM_CONFIG");
    #[cfg(feature = "in-process-llvm")]
    if std::env::var("TARGET").as_deref() == Ok("aarch64-apple-darwin") {
        configure_llvm();
    }
}

#[cfg(feature = "in-process-llvm")]
fn configure_llvm() {
    use std::{env, path::Path, process::Command};

    assert!(
        env::var("TARGET").as_deref() == Ok("aarch64-apple-darwin")
            && env::var("HOST").as_deref() == Ok("aarch64-apple-darwin"),
        "in-process-llvm requires a native macOS arm64 build"
    );
    println!("cargo:rerun-if-env-changed=PATH");
    let config = env::var_os("LLVM_CONFIG").unwrap_or_else(|| {
        let homebrew = Path::new("/opt/homebrew/opt/llvm@23/bin/llvm-config");
        if homebrew.is_file() {
            homebrew.as_os_str().to_owned()
        } else {
            "llvm-config".into()
        }
    });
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
    let include_dir = query(&["--includedir"]);
    println!("cargo:rerun-if-changed=src/target_options.cpp");
    println!("cargo:rerun-if-changed={include_dir}/llvm/Target/TargetMachine.h");
    cc::Build::new()
        .cpp(true)
        .warnings(false)
        .std("c++17")
        .include(include_dir)
        .file("src/target_options.cpp")
        .compile("tuzo_llvm_target_options");
    let lib_dir = query(&["--libdir"]);
    println!("cargo:rustc-link-search=native={lib_dir}");
    let archives = query(&["--link-static", "--libnames", "all"]);
    assert!(
        !archives.is_empty(),
        "llvm-config returned no LLVM archives"
    );
    for archive in archives.split_whitespace() {
        let path = Path::new(&lib_dir).join(archive);
        let library = archive
            .strip_prefix("lib")
            .and_then(|name| name.strip_suffix(".a"))
            .filter(|_| path.is_file())
            .unwrap_or_else(|| panic!("expected LLVM static archive at {}", path.display()));
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-link-lib=static:-bundle={library}");
    }
    let system_libs = query(&["--link-static", "--system-libs", "all"]);
    for arg in system_libs.split_whitespace() {
        match arg {
            "-lm" | "-lz" | "-lxml2" => println!("cargo:rustc-link-lib={}", &arg[2..]),
            "-lzstd" => {
                println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
                let output = Command::new("pkg-config")
                    .args(["--variable=libdir", "libzstd"])
                    .output()
                    .expect("pkg-config is required to locate the static zstd archive");
                assert!(
                    output.status.success(),
                    "pkg-config could not locate libzstd"
                );
                let dir = String::from_utf8(output.stdout).unwrap();
                let archive = Path::new(dir.trim()).join("libzstd.a");
                assert!(archive.is_file(), "missing {}", archive.display());
                println!("cargo:rerun-if-changed={}", archive.display());
                println!("cargo:rustc-link-search=native={}", dir.trim());
                println!("cargo:rustc-link-lib=static=zstd");
            }
            // The selected LLVM components don't use the optional Z3 solver.
            arg if arg == "-lz3" || arg.ends_with("/libz3.dylib") => {}
            arg if arg.ends_with(".a") => {
                let path = Path::new(arg);
                assert!(
                    path.is_absolute() && path.is_file(),
                    "invalid LLVM dependency archive: {arg}"
                );
                println!("cargo:rerun-if-changed={arg}");
                println!(
                    "cargo:rustc-link-search=native={}",
                    path.parent().unwrap().display()
                );
                println!(
                    "cargo:rustc-link-lib=static:+verbatim={}",
                    path.file_name().unwrap().to_str().unwrap()
                );
            }
            _ => panic!("unsupported LLVM system library argument: {arg}"),
        }
    }
}
