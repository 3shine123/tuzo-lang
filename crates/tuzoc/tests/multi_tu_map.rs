//! Native multi-input builds write one source-map sidecar per translated TU.

use std::process::Command;

#[test]
fn every_input_tu_gets_a_sidecar() {
    let dir = std::env::temp_dir().join(format!("tuzo-mtu-map-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let main = dir.join("main.tuzo");
    let lib = dir.join("lib.tuzo");
    std::fs::write(
        &main,
        "int helper(int x);\n\nint main(void) {\n    return helper(41) == 42 ? 0 : 1;\n}\n",
    )
    .expect("write main TU");
    std::fs::write(&lib, "int helper(int x) {\n    return x + 1;\n}\n").expect("write lib TU");

    let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .arg(&main)
        .arg(&lib)
        .args(["-pipeline", "legacy", "-g", "-np-map", "-o"])
        .arg(dir.join("app"))
        .output()
        .expect("tuzoc runs");
    assert!(
        output.status.success(),
        "tuzoc failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.join("main.tuzo.map").is_file(), "main sidecar missing");
    assert!(dir.join("lib.tuzo.map").is_file(), "lib sidecar missing");

    std::fs::remove_dir_all(&dir).ok();
}
