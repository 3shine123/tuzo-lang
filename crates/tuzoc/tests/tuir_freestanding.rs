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
    let flags = [
        "-pipeline",
        "tuir",
        "-tuir-backend",
        "llvm",
        "-ffreestanding",
        "-O2",
    ];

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
    assert!(text.contains("_main"), "{text}");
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
            .current_dir(&dir)
            .env("TUZO_CC", &wrapper)
            .args(args)
            .output()
            .unwrap();
        (output, fs::read_to_string(&log).unwrap())
    };

    let (object, object_log) = run(&[
        "-pipeline",
        "tuir",
        "-tuir-backend",
        "llvm",
        "-ffreestanding",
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
    assert!(object_log.contains("-ffreestanding"), "{object_log}");
    assert!(!object_log.contains("-nostdlib"), "{object_log}");

    // Darwin refuses an executable that does not link libSystem, so the link
    // itself may fail here; the flags it was invoked with are the contract.
    let (_, link_log) = run(&[
        "-pipeline",
        "tuir",
        "-tuir-backend",
        "llvm",
        "-ffreestanding",
        "-O2",
        "probe.tuzo",
        "-o",
        "probe",
    ]);
    assert!(link_log.contains("-ffreestanding"), "{link_log}");
    assert!(link_log.contains("-nostdlib"), "{link_log}");
    assert!(!link_log.contains("-ltuzo"), "{link_log}");
    assert!(!link_log.contains("-ltuzofoundation"), "{link_log}");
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
            "-pipeline",
            "tuir",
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
            "-pipeline",
            "tuir",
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
            "-pipeline",
            "tuir",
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
            "-pipeline",
            "tuir",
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
        assert!(
            stderr.contains("`-pipeline tuir -tuir-backend llvm`"),
            "{stderr}"
        );
    }
}
