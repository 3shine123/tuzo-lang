use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "tuzoc-tuir-freestanding-{}-{id}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn tuzoc(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn object_and_assembly_output_have_no_implicit_libc_calls() {
    let dir = temp_dir();
    fs::write(dir.join("probe.tuzo"), "int main(void) { return 42; }\n").unwrap();
    let flags = ["-tuir-backend", "llvm", "-ffreestanding", "-O2"];

    let object = tuzoc(
        &dir,
        &[&flags[..], &["-c", "probe.tuzo", "-o", "probe.o"]].concat(),
    );
    assert!(
        object.status.success(),
        "{}",
        String::from_utf8_lossy(&object.stderr)
    );
    let undefined = Command::new("nm")
        .args(["-u", "probe.o"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(undefined.status.success());
    assert!(
        String::from_utf8_lossy(&undefined.stdout).trim().is_empty(),
        "{}",
        String::from_utf8_lossy(&undefined.stdout)
    );

    let assembly = tuzoc(
        &dir,
        &[&flags[..], &["-S", "probe.tuzo", "-o", "probe.s"]].concat(),
    );
    assert!(
        assembly.status.success(),
        "{}",
        String::from_utf8_lossy(&assembly.stderr)
    );
    let text = fs::read_to_string(dir.join("probe.s")).unwrap();
    let main_label = if cfg!(target_vendor = "apple") { "_main:" } else { "main:" };
    assert!(text.lines().any(|line| line.trim_start().starts_with(main_label)), "{text}");
}

#[test]
fn fixed_queue_is_freestanding_and_preserves_value_semantics() {
    let dir = temp_dir();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let include = root.join("include");
    fs::copy(
        root.join("tests/golden/67_value_methods/fixed_queue.tuzo"),
        dir.join("probe.tuzo"),
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let object = tuzoc(
            &dir,
            &[
                "-tuir-backend",
                "llvm",
                "-ffreestanding",
                opt,
                "-I",
                include.to_str().unwrap(),
                "-c",
                "probe.tuzo",
                "-o",
                "probe.o",
            ],
        );
        assert!(
            object.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&object.stderr)
        );
        let undefined = Command::new("nm")
            .current_dir(&dir)
            .args(["-u", "probe.o"])
            .output()
            .unwrap();
        assert!(undefined.status.success(), "{undefined:?}");
        assert!(
            String::from_utf8_lossy(&undefined.stdout).trim().is_empty(),
            "{opt}: {}",
            String::from_utf8_lossy(&undefined.stdout)
        );
        let link = Command::new("clang")
            .current_dir(&dir)
            .args(["probe.o", "-o", "probe"])
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{}",
            String::from_utf8_lossy(&link.stderr)
        );
        let run = Command::new(dir.join("probe")).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{opt}: {run:?}");
    }
}

#[test]
fn nostdlib_is_link_only_and_auto_link_is_skipped() {
    let dir = temp_dir();
    fs::write(dir.join("probe.tuzo"), "int main(void) { return 0; }\n").unwrap();
    let log = dir.join("cc.log");
    let wrapper = dir.join("cc-wrapper.sh");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec clang \"$@\"\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        fs::write(&log, "").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .current_dir(&dir)
            .env("TUZO_CC", &wrapper)
            .args(args)
            .output()
            .unwrap();
        (output, fs::read_to_string(&log).unwrap())
    };

    let (object, object_log) = run(&[
        "-tuir-backend",
        "llvm",
        "-ffreestanding",
        "-v",
        "-c",
        "probe.tuzo",
        "-o",
        "probe.o",
    ]);
    assert!(
        object.status.success(),
        "{}",
        String::from_utf8_lossy(&object.stderr)
    );
    assert!(dir.join("probe.o").is_file());
    assert!(!object_log.contains("-nostdlib"), "{object_log}");
    let object_invocation = object_log
        .lines()
        .find(|line| line.split_whitespace().any(|arg| arg == "-c"));
    // The compiler at CARGO_BIN_EXE_tuzoc can be rebuilt with different features.
    let object_stderr = String::from_utf8_lossy(&object.stderr);
    let in_process = object_stderr
        .lines()
        .any(|line| line.starts_with("[tuzoc] TUIR llvm (in-process) target "));
    if in_process {
        assert!(object_invocation.is_none(), "{object_log}");
    } else {
        assert!(
            object_invocation
                .is_some_and(|line| line.split_whitespace().any(|arg| arg == "-ffreestanding")),
            "{object_stderr}\n{object_log}"
        );
    }

    // Darwin refuses an executable that does not link libSystem, so the link
    // itself may fail here; the flags it was invoked with are the contract.
    let (link, link_log) = run(&[
        "-tuir-backend",
        "llvm",
        "-ffreestanding",
        "-O2",
        "probe.tuzo",
        "-o",
        "probe",
    ]);
    let link_invocation = link_log
        .lines()
        .find(|line| line.split_whitespace().any(|arg| arg == "-nostdlib"))
        .unwrap_or_else(|| {
            panic!(
                "missing -nostdlib link invocation\n{link_log}\n{}",
                String::from_utf8_lossy(&link.stderr)
            )
        });
    let link_args: Vec<_> = link_invocation.split_whitespace().collect();
    assert!(link_args.contains(&"-ffreestanding"), "{link_invocation}");
    assert!(!link_args.contains(&"-c"), "{link_invocation}");
    assert!(!link_args.contains(&"-ltuzo"), "{link_invocation}");
    assert!(
        !link_args.contains(&"-ltuzofoundation"),
        "{link_invocation}"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn build_freestanding_entry_objects() -> PathBuf {
    let dir = temp_dir();
    fs::write(dir.join("probe.tuzo"), "int main(void) { return 42; }\n").unwrap();
    fs::write(
        dir.join("start.s"),
        ".text\n.p2align 2\n.globl _start\n_start:\n    bl _main\n    mov x16, #1\n    svc #0x80\n    brk #0\n",
    )
    .unwrap();
    let object = tuzoc(
        &dir,
        &[
            "-tuir-backend",
            "llvm",
            "-ffreestanding",
            "-O2",
            "-c",
            "probe.tuzo",
            "-o",
            "probe.o",
        ],
    );
    assert!(
        object.status.success(),
        "{}",
        String::from_utf8_lossy(&object.stderr)
    );
    let assembler = Command::new("xcrun")
        .current_dir(&dir)
        .args([
            "--sdk", "macosx", "clang", "-arch", "arm64", "-c", "start.s", "-o", "start.o",
        ])
        .output()
        .unwrap();
    assert!(
        assembler.status.success(),
        "{}",
        String::from_utf8_lossy(&assembler.stderr)
    );
    dir
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn generated_object_links_without_libsystem() {
    let dir = build_freestanding_entry_objects();
    let link = Command::new("ld")
        .current_dir(&dir)
        .args([
            "-arch", "arm64", "-static", "-e", "_start", "-o", "probe", "start.o", "probe.o",
        ])
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn generated_object_runs_when_dynamically_linked_with_libsystem() {
    let dir = build_freestanding_entry_objects();
    let link = Command::new("xcrun")
        .current_dir(&dir)
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-arch",
            "arm64",
            "-nostdlib",
            "-Wl,-e,_start",
            "start.o",
            "probe.o",
            "-lSystem",
            "-o",
            "probe",
        ])
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );

    let dependencies = Command::new("otool")
        .current_dir(&dir)
        .args(["-L", "probe"])
        .output()
        .unwrap();
    assert!(
        dependencies.status.success(),
        "{}",
        String::from_utf8_lossy(&dependencies.stderr)
    );
    let listing = String::from_utf8_lossy(&dependencies.stdout);
    let libraries: Vec<_> = listing
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(libraries, ["/usr/lib/libSystem.B.dylib"], "{listing}");

    let run = Command::new(dir.join("probe")).output().unwrap();
    assert_eq!(run.status.code(), Some(42), "{run:?}");
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn native_freestanding_link_uses_only_explicit_libraries() {
    let compiler_deps = Command::new("otool")
        .args(["-L", env!("CARGO_BIN_EXE_tuzoc")])
        .output()
        .unwrap();
    assert!(compiler_deps.status.success(), "{compiler_deps:?}");
    let listing = String::from_utf8_lossy(&compiler_deps.stdout);
    assert!(
        listing
            .lines()
            .skip(1)
            .all(|line| line.trim_start().starts_with("/usr/lib/")),
        "unexpected non-system tuzoc dependency:\n{listing}"
    );

    let dir = temp_dir();
    fs::write(
        dir.join("probe.tuzo"),
        "#if !defined(__STDC_HOSTED__) || __STDC_HOSTED__\n#error expected a freestanding environment\n#endif\nint main(void) { return 42; }\n",
    )
    .unwrap();
    let wrapper = dir.join("unexpected-cc.sh");
    fs::write(&wrapper, "#!/bin/sh\ntouch cc-invoked\nexit 99\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["libtuzo.a", "libtuzofoundation.a"] {
        fs::write(dir.join(name), "unexpected implicit library").unwrap();
    }
    for opt in ["-O0", "-O2"] {
        let link = |flags: &[&str], output: &str| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
            command.current_dir(&dir).env("LC_ALL", "C");
            if opt == "-O0" {
                command.env("TUZO_CC", &wrapper).arg("-native-link");
            } else {
                command.env_remove("TUZO_CC").env("PATH", &dir);
            }
            let result = command
                .args(["-ffreestanding", opt, "-L", "."])
                .args(flags)
                .args(["probe.tuzo", "-o", output])
                .output()
                .unwrap();
            assert!(!dir.join("cc-invoked").exists(), "C driver was called");
            result
        };
        let missing = link(&[], "missing-system");
        let stderr = String::from_utf8_lossy(&missing.stderr);
        assert!(
            !missing.status.success() && stderr.contains("must link with libSystem"),
            "{stderr}"
        );
        assert!(!dir.join("missing-system").exists());

        for (flags, output, expected) in [
            (&["-static", "-e", "_main"][..], "static-probe", &[][..]),
            (
                &["-lSystem"][..],
                "dynamic-probe",
                &["/usr/lib/libSystem.B.dylib"][..],
            ),
        ] {
            let result = link(flags, output);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let deps = Command::new("otool")
                .current_dir(&dir)
                .args(["-L", output])
                .output()
                .unwrap();
            assert!(deps.status.success(), "{deps:?}");
            let listing = String::from_utf8_lossy(&deps.stdout);
            let libraries: Vec<_> = listing
                .lines()
                .skip(1)
                .filter_map(|line| line.split_whitespace().next())
                .collect();
            assert_eq!(libraries, expected, "{listing}");
        }
        let run = Command::new(dir.join("dynamic-probe")).output().unwrap();
        assert_eq!(run.status.code(), Some(42), "{run:?}");
    }
}

#[test]
fn non_host_target_is_rejected_before_ir_emission() {
    // TUIR emits for the toolchain's host target only (Darwin LP64 today).
    // A bare-metal i386 target like examples/04_soma-kernel must stay on the
    // legacy generated-C pipeline; it is never approximated with host ABI.
    let dir = temp_dir();
    fs::write(dir.join("probe.tuzo"), "int main(void) { return 0; }\n").unwrap();
    let output = tuzoc(
        &dir,
        &[
            "-tuir-backend",
            "llvm",
            "-ffreestanding",
            "-c",
            "-target",
            "i386-unknown-none-elf",
            "probe.tuzo",
            "-o",
            "probe.o",
        ],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("requires toolchain target")
            || stderr.contains("unsupported TUIR scalar target"),
        "{stderr}"
    );
    assert!(
        !dir.join("probe.o").exists(),
        "target rejection leaked an object"
    );
}

#[test]
fn freestanding_rejects_async_main_for_tuir() {
    let dir = temp_dir();
    fs::write(
        dir.join("probe.tuzo"),
        "async int main(void) { return 0; }\n",
    )
    .unwrap();
    let output = tuzoc(
        &dir,
        &[
            "-tuir-backend",
            "llvm",
            "-ffreestanding",
            "probe.tuzo",
            "-o",
            "probe",
        ],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("async main requires the hosted runtime"),
        "{stderr}"
    );
    assert!(stderr.contains("probe.tuzo:1:1"), "{stderr}");
}

#[test]
fn freestanding_rejects_the_tuir_c_adapter() {
    let dir = temp_dir();
    fs::write(dir.join("probe.tuzo"), "int main(void) { return 0; }\n").unwrap();
    for args in [
        &["-emit-c", "-ffreestanding", "probe.tuzo", "-o", "probe.c"][..],
        &[
            "-tuir-backend",
            "c",
            "-ffreestanding",
            "probe.tuzo",
            "-o",
            "probe",
        ][..],
    ] {
        let output = tuzoc(&dir, args);
        assert!(!output.status.success(), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("-ffreestanding requires the TUIR LLVM backend"),
            "{stderr}"
        );
        assert!(stderr.contains("`-tuir-backend llvm`"), "{stderr}");
    }
}

#[test]
fn aarch64_bare_metal_emits_elf_only_in_freestanding_object_mode() {
    let dir = temp_dir();
    fs::write(
        dir.join("probe.tuzo"),
        "#ifndef __ELF__\n#error expected ELF predefines\n#endif\nint probe(char c) { return c; }\n",
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let result = tuzoc(
            &dir,
            &["-target", "aarch64-none-elf", "-ffreestanding", opt, "-c", "probe.tuzo", "-o", "probe.o"],
        );
        assert!(result.status.success(), "{opt}: {result:?}");
        let object = fs::read(dir.join("probe.o")).unwrap();
        assert_eq!(&object[..6], b"\x7fELF\x02\x01");
        assert_eq!(u16::from_le_bytes(object[16..18].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(object[18..20].try_into().unwrap()), 183);
    }
    for flags in [&["-c"][..], &["-ffreestanding"][..], &["-ffreestanding", "-S"][..]] {
        let result = tuzoc(
            &dir,
            &[&["-target", "aarch64-none-elf"][..], flags, &["probe.tuzo", "-o", "rejected"][..]].concat(),
        );
        assert!(!result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("requires LLVM source compilation with -ffreestanding -c"));
        assert!(!dir.join("rejected").exists());
    }
}
