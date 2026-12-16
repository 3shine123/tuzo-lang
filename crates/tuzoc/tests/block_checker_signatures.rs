//! End-to-end checker coverage for Block signatures using real Tuzo source.

use cst::Severity;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use tuzoc::pipeline::Pipeline;

static CWD_LOCK: Mutex<()> = Mutex::new(());

fn with_project_root<T>(f: impl FnOnce() -> T) -> T {
    let _guard = CWD_LOCK.lock().expect("cwd lock");
    let original = std::env::current_dir().expect("current directory");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::env::set_current_dir(root).expect("set project root");
    let result = f();
    std::env::set_current_dir(original).expect("restore current directory");
    result
}

fn project_file(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn error_messages(src: &str, name: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, name)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect()
}

#[test]
fn real_source_rejects_direct_block_arity_and_type() {
    with_project_root(|| {
        let arity = error_messages(
            &project_file("negative/block_direct_arity.tuzo"),
            "block_direct_arity.tuzo",
        );
        assert!(
            arity
                .iter()
                .any(|m| m.contains("block call expects 1 arguments")),
            "{arity:?}"
        );

        let ty = error_messages(
            &project_file("negative/block_direct_type.tuzo"),
            "block_direct_type.tuzo",
        );
        assert!(
            ty.iter()
                .any(|m| m.contains("argument 1 to block call has incompatible type")),
            "{ty:?}"
        );
    });
}

#[test]
fn real_source_rejects_typedef_block_arity() {
    with_project_root(|| {
        let errors = error_messages(
            &project_file("negative/block_typedef_arity.tuzo"),
            "block_typedef_arity.tuzo",
        );
        assert!(
            errors
                .iter()
                .any(|m| m.contains("block call expects 2 arguments")),
            "{errors:?}"
        );
    });
}

#[test]
fn real_source_accepts_scalar_conversion_and_block_return_subtype() {
    with_project_root(|| {
        let src = project_file("standalone/block_checker_signature_test.tuzo");
        let errors = error_messages(&src, "block_checker_signature_test.tuzo");
        assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");

        let c = Pipeline::new()
            .transpile(&src, "block_checker_signature_test.tuzo")
            .expect("transpile real Block signature fixture");
        assert!(
            c.contains("apply_direct"),
            "direct Block call was not emitted:\n{c}"
        );
        assert!(
            c.contains("apply_typedef"),
            "typedef Block call was not emitted:\n{c}"
        );
    });
}
