use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-async-main-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn tuzoc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn write_source(dir: &Path, source: &str) -> &'static str {
    fs::write(dir.join("probe.tuzo"), source).unwrap();
    "probe.tuzo"
}

fn build_and_run(dir: &Path, source: &str, pipeline: &[&str], level: &str) -> i32 {
    let input = write_source(dir, source);
    let output = tuzoc(dir, &[pipeline, &[level], &[input, "-o", "probe"]].concat());
    assert!(
        output.status.success(),
        "tuzoc failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Command::new(dir.join("probe"))
        .status()
        .unwrap()
        .code()
        .expect("terminated by signal")
}

#[test]
fn async_main_awaits_chain_and_returns_int_exit() {
    let dir = temp_dir();
    let source = r#"
async int leaf(void) { return 41; }
async int middle(void) { int v = await leaf(); return v + 1; }
async int main(void) { int v = await middle(); return v + 1; }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(
            build_and_run(
                &dir,
                source,
                &["-pipeline", "tuir", "-tuir-backend", "llvm"],
                level
            ),
            43,
            "{level}"
        );
        let input = write_source(&dir, source);
        let ir = tuzoc(
            &dir,
            &[
                "-pipeline",
                "tuir",
                "-tuir-backend",
                "llvm",
                "-emit-llvm",
                level,
                input,
                "-o",
                "probe.ll",
            ],
        );
        assert!(
            ir.status.success(),
            "{}",
            String::from_utf8_lossy(&ir.stderr)
        );
        let text = fs::read_to_string(dir.join("probe.ll")).unwrap();
        assert!(text.contains("define i32 @main()"), "{text}");
        assert!(!text.contains("define ptr @main("), "{text}");
        assert!(text.contains("@tuzo_async_state___function_main"), "{text}");
        assert!(text.contains("@tuzo_task_await_consume"), "{text}");
    }
}

#[test]
fn sync_main_entry_keeps_fallthrough_and_exit_code() {
    let dir = temp_dir();
    for (source, expected) in [
        ("int main(void) { return 37; }\n", 37),
        ("int main(void) { }\n", 0),
        ("int main(int argc, char **argv) { return argc; }\n", 1),
    ] {
        assert_eq!(
            build_and_run(
                &dir,
                source,
                &["-pipeline", "tuir", "-tuir-backend", "llvm"],
                "-O0"
            ),
            expected,
            "{source}"
        );
    }
}

#[test]
fn async_main_fallthrough_and_explicit_exit_code() {
    let dir = temp_dir();
    let pipeline = ["-pipeline", "tuir", "-tuir-backend", "llvm"];
    assert_eq!(
        build_and_run(&dir, "async int main(void) { }\n", &pipeline, "-O0"),
        0
    );
    assert_eq!(
        build_and_run(
            &dir,
            "async int main(void) { return -1; }\n",
            &pipeline,
            "-O0"
        ),
        255
    );
    assert_eq!(
        build_and_run(
            &dir,
            "async int main(void) { return 9; }\n",
            &pipeline,
            "-O2"
        ),
        9
    );
}

#[test]
fn async_main_signature_rejections_are_source_located() {
    let dir = temp_dir();
    let pipeline = ["-pipeline", "tuir", "-tuir-backend", "llvm"];
    for (source, expected) in [
        (
            "async void main(void) { }\n",
            "async main must return 'int'",
        ),
        (
            "async unsigned int main(void) { return 0; }\n",
            "async main must return 'int'",
        ),
        (
            "async int *main(void) { return 0; }\n",
            "async main must return 'int'",
        ),
        (
            "async int main(long argc, char **argv) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, char *argv) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, char **argv, int extra) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int, char **) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, ...) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(void) throws (NPObject *) { return 0; }\n",
            "async main cannot declare 'throws'",
        ),
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(&dir, &[&pipeline[..], &[input, "-o", "probe"]].concat());
        assert!(!output.status.success(), "unexpected success: {source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "missing `{expected}`:\n{stderr}");
        assert!(
            stderr.contains("probe.tuzo:"),
            "not source located:\n{stderr}"
        );
    }
}

#[test]
fn async_main_forwards_argc_and_argv_to_the_root_task() {
    let dir = temp_dir();
    let source = r#"
int first_len = -1;
int seen_argc = -1;
async int note(int argc, char **argv) {
    seen_argc = argc;
    first_len = 0;
    if (argc > 1) { while (argv[1][first_len]) { first_len = first_len + 1; } }
    return argc;
}
async int main(int argc, char **argv) {
    int v = await note(argc, argv);
    if (seen_argc != argc) { return 91; }
    if (argv[argc] != 0) { return 92; }
    return v * 10 + first_len;
}
"#;
    for (pipeline, level) in [
        (&["-pipeline", "tuir", "-tuir-backend", "llvm"][..], "-O0"),
        (&["-pipeline", "tuir", "-tuir-backend", "llvm"][..], "-O2"),
        (&["-pipeline", "legacy"][..], "-O0"),
        (&["-pipeline", "legacy"][..], "-O2"),
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(
            &dir,
            &[pipeline, &[level], &[input, "-o", "probe"]].concat(),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let code = Command::new(dir.join("probe"))
            .arg("hello")
            .arg("bigger")
            .status()
            .unwrap()
            .code()
            .unwrap();
        assert_eq!(code, 3 * 10 + 5, "{pipeline:?} {level}");
    }

    let array_spelling = r#"
async int main(int argc, char *argv[]) {
    int v = 0;
    if (argc > 1) { while (argv[1][v]) { v = v + 1; } }
    if (argv[argc] != 0) { return 92; }
    return v;
}
"#;
    for (pipeline, level) in [
        (&["-pipeline", "tuir", "-tuir-backend", "llvm"][..], "-O0"),
        (&["-pipeline", "tuir", "-tuir-backend", "llvm"][..], "-O2"),
        (&["-pipeline", "legacy"][..], "-O0"),
        (&["-pipeline", "legacy"][..], "-O2"),
    ] {
        let input = write_source(&dir, array_spelling);
        let output = tuzoc(
            &dir,
            &[pipeline, &[level], &[input, "-o", "probe"]].concat(),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let code = Command::new(dir.join("probe"))
            .arg("xyz")
            .status()
            .unwrap()
            .code()
            .unwrap();
        assert_eq!(code, 3, "{pipeline:?} {level}");
    }
}

#[test]
fn duplicate_entry_points_are_reported_before_any_synth_state() {
    let dir = temp_dir();
    let pipeline = ["-pipeline", "tuir", "-tuir-backend", "llvm"];
    for source in [
        "async int main(void) { return 0; }\nasync int main(void) { return 1; }\n",
        "int main(void) { return 0; }\nasync int main(void) { return 1; }\n",
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(&dir, &[&pipeline[..], &[input, "-o", "probe"]].concat());
        assert!(!output.status.success(), "unexpected success: {source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("probe.tuzo:2:1: error: main: duplicate definition of the entry point"),
            "{stderr}"
        );
        assert!(
            stderr.contains(
                "probe.tuzo:1:1: error: main: previous definition of the entry point is here"
            ),
            "{stderr}"
        );
        assert!(
            !stderr.contains("tuzo_async_state___function_main"),
            "{stderr}"
        );
        assert!(
            !stderr.contains("duplicate TUIR function definition"),
            "{stderr}"
        );
    }
}

#[test]
fn unsupported_paths_name_the_llvm_pipeline() {
    let dir = temp_dir();
    let input = write_source(&dir, "async int main(void) { return 0; }\n");
    let adapter = tuzoc(&dir, &["-emit-c", input, "-o", "probe.c"]);
    assert!(!adapter.status.success());
    let stderr = String::from_utf8_lossy(&adapter.stderr);
    assert!(
        stderr.contains("async main requires the TUIR LLVM backend"),
        "{stderr}"
    );
    assert!(
        stderr.contains("`-pipeline tuir -tuir-backend llvm`"),
        "{stderr}"
    );

    let input = write_source(
        &dir,
        "async int leaf(void) { return 0; }\nint main(void) { return 0; }\n",
    );
    let adapter = tuzoc(&dir, &["-emit-c", input, "-o", "probe.c"]);
    assert!(!adapter.status.success());
    let stderr = String::from_utf8_lossy(&adapter.stderr);
    assert!(
        stderr.contains("async functions are not supported by the TUIR C adapter"),
        "{stderr}"
    );
    assert!(
        stderr.contains("`-pipeline tuir -tuir-backend llvm`"),
        "{stderr}"
    );

    let input = write_source(&dir, "async int main(void) { return 0; }\n");
    let freestanding = tuzoc(
        &dir,
        &[
            "-pipeline",
            "legacy",
            "-ffreestanding",
            input,
            "-o",
            "probe",
        ],
    );
    assert!(!freestanding.status.success());
    let stderr = String::from_utf8_lossy(&freestanding.stderr);
    assert!(
        stderr.contains("async main requires the hosted runtime"),
        "{stderr}"
    );
}

#[test]
fn legacy_pipeline_still_supports_async_main() {
    let dir = temp_dir();
    let source = r#"
async int leaf(void) { return 41; }
async int middle(void) { int v = await leaf(); return v + 1; }
async int main(void) { int v = await middle(); return v; }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(
            build_and_run(&dir, source, &["-pipeline", "legacy"], level),
            42,
            "{level}"
        );
    }
}
