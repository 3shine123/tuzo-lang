use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> std::path::PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-tuir-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn scalar_source_runs_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("choose.tuzo");
    fs::write(&input, "int choose(int a, int b) {\n  int x = a + b;\n  { int x = 99; x = x - 1; }\n  if (x < 10) { int y = x - 1; x = y; } else { x = 10; }\n  if (true) { return x; } else { return 99; }\n}\n").unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("--emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let harness = dir.join("harness.c");
    fs::write(&harness, "extern int choose(int, int);\nint main(void) { return choose(2, 3) != 4 || choose(8, 3) != 10 || choose(-7, 2) != -6; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [
        ("choose.c", tuzo_c_backend::emit_c(&module).unwrap()),
        (
            "choose.ll",
            tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap(),
        ),
    ] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = Command::new(&compiler)
                .arg(optimization)
                .arg(&path)
                .arg(&harness)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            assert!(
                Command::new(&executable).status().unwrap().success(),
                "{name} {optimization}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn emit_tuir_writes_default_suffix_and_rejects_unsupported_source() {
    let dir = temp_dir();
    let input = dir.join("scalar.tuzo");
    fs::write(
        &input,
        "int add(int a, int b) { return a + b; }\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .status()
        .unwrap();
    assert!(status.success());

    let output = input.with_extension("tuir");
    let text = fs::read_to_string(&output).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    assert!(parsed.module.verify().is_ok());
    assert!(text.contains("add %v0, %v1"));
    let main = parsed
        .module
        .functions
        .iter()
        .find(|f| f.name == "main")
        .unwrap();
    assert!(main.signature.params.is_empty());
    assert!(main.params.is_empty());

    let unsupported = dir.join("unsupported.tuzo");
    fs::write(
        &unsupported,
        "int main(void) { puts(\"hello\"); return 0; }\n",
    )
    .unwrap();
    let output = unsupported.with_extension("tuir");
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&unsupported)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!output.exists());

    fs::remove_dir_all(dir).unwrap();
}
