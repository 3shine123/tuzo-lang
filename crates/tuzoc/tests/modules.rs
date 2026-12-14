use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tuzoc::pipeline::Pipeline;

fn write(root: &Path, path: &str, source: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, source).unwrap();
    path
}

fn successful(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn modules_link_explicit_sources_and_exchange_c_calls() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-abi-{}", std::process::id()));
    let root = dir.as_path();
    let dependency = write(
        root,
        "Support/Values.tuzom",
        "\
@module Support.Values;
@namespace Support
@export int value(void) { return 42; }
@endns
",
    );
    let module = write(
        root,
        "Hello/World.tuzom",
        "\
@module Hello.World;
@import Support.Values;
@namespace Hello::World
int hidden(void) { return 99; }
@export int greet(void) { return Support::value(); }
extern \"C\" {
    @export int plus(int a, int b);
    @export int tuzo_twice(int n);
}
int tuzo_twice(int n) { return plus(n, n); }
@endns
",
    );
    let source = "\
@import Hello.World;
@import Hello.World;
extern int c_calls_tuzo(void);
int main(void) {
    int (*add)(int, int) = Hello::World::plus;
    int (*greet_fn)(void) = Hello::World::greet;
    return Hello::World::greet() != 42 || greet_fn() != 42 || add(20, 22) != 42 || c_calls_tuzo() != 42;
}
";
    let client = write(root, "client.tuzo", source);
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let c = root.join("client.c");
    successful(
        Command::new(compiler)
            .env("LC_ALL", "C")
            .args(["-rewrite-tuzo"])
            .arg(&client)
            .arg("-o")
            .arg(&c)
            .output()
            .unwrap(),
    );
    let generated = fs::read_to_string(c).unwrap();
    assert_eq!(generated.matches("int N_Hello$N_World$F_greet(").count(), 1);
    assert!(generated.contains("int plus("));
    assert!(!generated.contains("Support$F_value"));
    assert!(!generated.contains("F_hidden"));

    let oracle = write(
        root,
        "oracle.c",
        "\
int tuzo_twice(int n);
int plus(int a, int b) { return a + b; }
int c_calls_tuzo(void) { return tuzo_twice(21); }
",
    );
    let object = root.join("oracle.o");
    successful(
        Command::new("clang")
            .arg("-c")
            .arg(oracle)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap(),
    );
    let executable = root.join("app");
    successful(
        Command::new(compiler)
            .env("LC_ALL", "C")
            .args([&client, &module, &dependency, &object])
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
    );
    successful(Command::new(executable).output().unwrap());

    let llvm = ["-tuir-backend", "llvm"];
    let multi = root.join("llvm-multi-app");
    let archive = root.join("liboracle.a");
    successful(
        Command::new("ar")
            .arg("rcs")
            .arg(&archive)
            .arg(&object)
            .output()
            .unwrap(),
    );
    for binary_input in [&object, &archive] {
        successful(
            Command::new(compiler)
                .env("LC_ALL", "C")
                .args(llvm)
                .args([&client, &module, &dependency, binary_input])
                .arg("-o")
                .arg(&multi)
                .output()
                .unwrap(),
        );
        successful(Command::new(&multi).output().unwrap());
    }
    let original = fs::read(&multi).unwrap();
    let failed = Command::new(compiler)
        .env("LC_ALL", "C")
        .args(llvm)
        .args([&client, &module, &dependency])
        .arg("-o")
        .arg(&multi)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("error: linking failed"), "{stderr}");
    assert_eq!(fs::read(&multi).unwrap(), original);

    let llvm_module = root.join("world.llvm.o");
    let llvm_dependency = root.join("values.llvm.o");
    for (source, output) in [(&module, &llvm_module), (&dependency, &llvm_dependency)] {
        successful(
            Command::new(compiler)
                .env("LC_ALL", "C")
                .args(llvm)
                .arg("-c")
                .arg(source)
                .arg("-o")
                .arg(output)
                .output()
                .unwrap(),
        );
    }
    let executable = root.join("llvm-app");
    successful(
        Command::new(compiler)
            .env("LC_ALL", "C")
            .args(llvm)
            .args([&client, &llvm_module, &llvm_dependency, &object])
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
    );
    successful(Command::new(executable).output().unwrap());

    let executable = root.join("mixed-app");
    successful(
        Command::new(compiler)
            .env("LC_ALL", "C")
            .args([&client, &llvm_module, &dependency, &object])
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
    );
    successful(Command::new(executable).output().unwrap());

    let ir = root.join("client.tuir");
    successful(
        Command::new(compiler)
            .env("LC_ALL", "C")
            .args(["-S", "-emit-tuir"])
            .arg(&client)
            .arg("-o")
            .arg(&ir)
            .output()
            .unwrap(),
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(ir.contains("N_Hello$N_World$F_greet"), "{ir}");
    assert!(!ir.contains("N_Support$F_value"), "{ir}");
    assert!(!ir.contains("F_hidden"), "{ir}");

    let result = Command::new(compiler)
        .env("LC_ALL", "C")
        .args(["-tuir-backend", "c", "-emit-c"])
        .arg(&client)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(stderr.contains("World.tuzom:5:"), "{stderr}");
    assert!(
        stderr.contains("qualified module functions require TUIR LLVM"),
        "{stderr}"
    );

    for name in ["Hello::World::hidden", "Support::value", "greet"] {
        let source = format!("@import Hello.World;\nint main(void) {{ return {name}(); }}");
        let analysis = Pipeline::new().analyze_document(&source, client.to_str().unwrap());
        assert!(analysis.diagnostics.iter().any(|diag| diag
            .message
            .contains(&format!("undeclared function '{name}'"))));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn foundation_module_preserves_header_context() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-foundation-{}", std::process::id()));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = r#"
@import Foundation;
@import   Foundation ; // Repeated import.
#import <Foundation/Foundation.htu>
int main(void) {
    NPStringEncoding encoding = NPStringEncodingUTF8;
    NPString string = [NPString stringWithUTF8String:"hello"];
    NPAssert([string length] == 5, "length");
    return encoding != 4;
}
"#;
    let mut pipeline = Pipeline::new();
    pipeline.search_dirs = vec![root.join("include").to_string_lossy().into_owned()];
    let client = write(&dir, "client.tuzo", source);
    let analysis = pipeline.analyze_document(source, client.to_str().unwrap());
    assert!(analysis.ast.is_some());
    assert!(
        analysis
            .diagnostics
            .iter()
            .all(|diagnostic| !matches!(diagnostic.severity, cst::diagnostic::Severity::Error)),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis
        .source_map
        .registry()
        .files
        .iter()
        .any(|file| file.path.ends_with("Foundation/NPString.htu")));

    if root.join("target/foundation/libtuzofoundation.a").is_file() {
        let compiler = env!("CARGO_BIN_EXE_tuzoc");
        let executable = dir.join("app");
        successful(
            Command::new(compiler)
                .env("LC_ALL", "C")
                .env("TUZO_HOME", &root)
                .arg(&client)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap(),
        );
        successful(Command::new(&executable).output().unwrap());
        let module_only = source.replace("#import <Foundation/Foundation.htu>\n", "");
        fs::write(&client, module_only).unwrap();
        successful(
            Command::new(compiler)
                .env("LC_ALL", "C")
                .env("TUZO_HOME", &root)
                .arg(&client)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap(),
        );
        successful(Command::new(&executable).output().unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_diagnostics_preserve_file_and_line() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-diags-{}", std::process::id()));
    let root = dir.as_path();
    write(root, "Nameless.tuzom", "int f(void);");
    write(
        root,
        "Static.tuzom",
        "@module Static; static int f(void); @export int f(void);",
    );
    write(root, "Wrong.tuzom", "@module Other;");
    write(root, "Cycle.tuzom", "@module Cycle;\n@import Cycle;");
    write(
        root,
        "Private.tuzom",
        "@module Private;\ntypedef int Secret;\n@export int api(Secret value);",
    );
    write(root, "Pretender.htu", "@module Pretender;");
    let client = root.join("client.tuzo");
    for (source, path, line, message) in [
        (
            "@import Missing;",
            "client.tuzo",
            1,
            "cannot find module 'Missing'",
        ),
        (
            "@import Nameless;",
            "client.tuzo",
            1,
            "module 'Nameless' declares '<missing>'",
        ),
        (
            "@import Static;",
            "Static.tuzom",
            1,
            "static declaration of 'f' conflicts with its external linkage",
        ),
        (
            "@import Wrong;",
            "client.tuzo",
            1,
            "module 'Wrong' declares 'Other'",
        ),
        (
            "@import Cycle;",
            "Cycle.tuzom",
            2,
            "cyclic import of module 'Cycle'",
        ),
        (
            "@import Private;",
            "Private.tuzom",
            3,
            "exposes a type unavailable to the importer",
        ),
        (
            "#import \"Pretender.htu\"\n",
            "Pretender.htu",
            1,
            "requires the primary .tuzom file",
        ),
        (
            "@export int f(void);",
            "client.tuzo",
            1,
            "requires a named module interface",
        ),
    ] {
        let analysis = Pipeline::new().analyze_document(source, client.to_str().unwrap());
        assert!(
            analysis.diagnostics.iter().any(|diag| {
                diag.file.ends_with(path) && diag.line == line && diag.message.contains(message)
            }),
            "{source}: {:?}",
            analysis.diagnostics
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn exported_namespace_shares_class_layout_and_nested_functions() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-namespace-{}", std::process::id()));
    let module = write(
        &dir,
        "GameEngine.tuzom",
        r#"
@module GameEngine;
#import <Foundation/Foundation.htu>
@export @namespace Game
    @interface Player : NPObject {
        int health;
    }
    - (int)healthValue;
    @end

    @implementation Player
    - (int)healthValue { return 42; }
    @end

    @namespace Scoring
        int bonus(void) { return 2; }
    @endns

    static int normalize(int score) { return score; }
    @export int calculateScore(int score) { return normalize(score) + Game::Scoring::bonus(); }
@endns

@namespace Game
    int hidden(void) { return 0; }
@endns
@namespace GameInternal
    int normalize(int value) { return value; }
@endns
"#,
    );
    let client = write(
        &dir,
        "client.tuzo",
        r#"
#import <Foundation/Foundation.htu>
@import GameEngine;
int main(void) {
    Game::Player player = [[Game::Player alloc] init];
    return [player healthValue] != 42 || Game::calculateScore(40) != 42
        || Game::Scoring::bonus() != 2;
}
"#,
    );
    let executable = dir.join("app");
    successful(
        Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .args([&client, &module])
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
    );
    successful(Command::new(executable).output().unwrap());

    for name in ["Game::normalize", "Game::hidden", "GameInternal::normalize"] {
        let source = format!("@import GameEngine;\nint main(void) {{ return {name}(0); }}");
        let analysis = Pipeline::new().analyze_document(&source, client.to_str().unwrap());
        assert!(
            analysis.diagnostics.iter().any(|diag| {
                diag.message
                    .contains(&format!("undeclared function '{name}'"))
            }),
            "{name}: {:?}",
            analysis.diagnostics
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
