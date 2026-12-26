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
fn module_map_imports_public_headers_and_preserves_source_namespaces() {
    let dir = std::env::temp_dir().join(format!("tuzo-module-map-{}", std::process::id()));
    let root = dir.as_path();
    write(root, "Game.tuzomodmap", r#"package Game {
        module Core {
            header "Core/API.htu"
            source "Core/Impl.tuzo"
            export *
        }
    }"#);
    write(root, "Core/API.htu", "@namespace Engine\nint answer(void);\n@endns\n");
    write(root, "Core/Impl.tuzo", "@namespace Engine\nint answer(void) { return 42; }\n@endns\n");
    let client = write(root, "client.tuzo", "@import Game.Core;\nint main(void) { return Engine::answer() != 42; }\n");
    let analysis = Pipeline::new().analyze_document(&fs::read_to_string(&client).unwrap(), client.to_str().unwrap());
    assert!(analysis.ast.is_some(), "{:?}", analysis.diagnostics);
    assert!(analysis.diagnostics.iter().all(|diagnostic| diagnostic.severity != cst::diagnostic::Severity::Error), "{:?}", analysis.diagnostics);
    let executable = root.join("module-map-app");
    successful(
        Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .arg(&client)
            .arg(root.join("Core/Impl.tuzo"))
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
    );
    successful(Command::new(executable).output().unwrap());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn modules_link_explicit_sources_and_exchange_c_calls() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-abi-{}", std::process::id()));
    let root = dir.as_path();
    write(root, "modules.tuzomodmap", r#"package Support {
        module Values {
            header "Support/Values.htu"
            source "Support/Values.tuzo"
        }
    }
    package Hello {
        module World {
            header "Hello/World.htu"
            source "Hello/World.tuzo"
            use Support.Values
            export *
        }
    }"#);
    let dependency = write(
        root,
        "Support/Values.tuzo",
        "@namespace Support\nint value(void) { return 42; }\n@endns\n",
    );
    write(root, "Support/Values.htu", "@namespace Support\nint value(void);\n@endns\n");
    let module = write(
        root,
        "Hello/World.tuzo",
        "@import Support.Values;\n@namespace Hello::World\nint hidden(void) { return 99; }\nint greet(void) { return Support::value(); }\nextern \"C\" { int plus(int a, int b); int tuzo_twice(int n); }\nint tuzo_twice(int n) { return plus(n, n); }\n@endns\n",
    );
    write(root, "Hello/World.htu", "@namespace Hello::World\nint greet(void);\nextern \"C\" { int plus(int a, int b); int tuzo_twice(int n); }\n@endns\n");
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
    assert!(generated.contains("Support$F_value"));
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
        .arg(&client)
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
            .args([&client, &llvm_module, &llvm_dependency, &object])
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
    assert!(ir.contains("N_Support$F_value"), "{ir}");
    assert!(!ir.contains("F_hidden"), "{ir}");

    let result = Command::new(compiler)
        .env("LC_ALL", "C")
        .args(["-tuir-backend", "c", "-emit-c"])
        .arg(&client)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(stderr.contains("Hello/World.htu:2:1:"), "{stderr}");
    assert!(stderr.contains("Support/Values.htu:2:1:"), "{stderr}");
    assert!(
        stderr.contains("qualified module functions require TUIR LLVM"),
        "{stderr}"
    );

    let reexported = "@import Hello.World;\nint test(void) { return Support::value(); }";
    let analysis = Pipeline::new().analyze_document(reexported, client.to_str().unwrap());
    assert!(analysis.diagnostics.iter().all(|diag| diag.severity != cst::diagnostic::Severity::Error), "{:?}", analysis.diagnostics);

    for name in ["Hello::World::hidden", "greet"] {
        let source = format!("@import Hello.World;\nint main(void) {{ return {name}(); }}");
        let analysis = Pipeline::new().analyze_document(&source, client.to_str().unwrap());
        assert!(analysis.diagnostics.iter().any(|diag| diag
            .message
            .contains(&format!("undeclared function '{name}'"))));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_map_imports_all_public_headers_but_not_private_headers() {
    let dir = std::env::temp_dir().join(format!("tuzo-module-headers-{}", std::process::id()));
    let root = dir.as_path();
    write(root, "module.tuzomodmap", r#"package Game {
        module API {
            header "API/First.htu"
            header "API/Second.htu"
            private header "API/Internal.htu"
        }
    }"#);
    write(root, "API/First.htu", "int first(void);\n");
    write(root, "API/Second.htu", "int second(void);\n");
    write(root, "API/Internal.htu", "int hidden(void);\n");
    let client = write(root, "client.tuzo", "");
    let analyze = |source: &str| Pipeline::new().analyze_document(source, client.to_str().unwrap());
    let public = analyze("@import Game.API;\nint test(void) { return first() + second(); }");
    assert!(public.diagnostics.iter().all(|diag| diag.severity != cst::diagnostic::Severity::Error), "{:?}", public.diagnostics);
    let hidden = analyze("@import Game.API;\nint test(void) { return hidden(); }");
    assert!(hidden.diagnostics.iter().any(|diag| diag.message.contains("undeclared function 'hidden'")), "{:?}", hidden.diagnostics);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_map_use_is_not_reexported_but_export_edges_are_transitive() {
    let dir = std::env::temp_dir().join(format!("tuzo-module-reexports-{}", std::process::id()));
    let root = dir.as_path();
    write(root, "Game.tuzomodmap", r#"package Game {
        module Base { header "Base/API.htu" }
        module NonReexport { header "NonReexport/API.htu" use Base }
        module Middle { header "Middle/API.htu" use Base export Base }
        module Public { header "Public/API.htu" use Middle export Middle }
    }"#);
    write(root, "Base/API.htu", "@namespace Game\nint baseValue(void);\n@endns\n");
    write(root, "NonReexport/API.htu", "@namespace Game\nint nonReexportValue(void);\n@endns\n");
    write(root, "Middle/API.htu", "@namespace Game\nint middleValue(void);\n@endns\n");
    write(root, "Public/API.htu", "@namespace Game\nint publicValue(void);\n@endns\n");
    let client = write(root, "client.tuzo", "");
    let check = |source: &str| {
        Pipeline::new().analyze_document(source, client.to_str().unwrap()).diagnostics
            .into_iter().filter(|diagnostic| diagnostic.severity == cst::diagnostic::Severity::Error)
            .collect::<Vec<_>>()
    };
    let use_only = "@import Game.NonReexport;\nint test(void) { return Game::baseValue() + Game::nonReexportValue(); }";
    let use_errors = check(use_only);
    assert_eq!(use_errors.len(), 1, "{use_errors:?}");
    assert!(use_errors[0].message.contains("undeclared function 'Game::baseValue'"));
    let reexported = "@import Game.Public;\nint test(void) { return Game::middleValue() + Game::baseValue(); }";
    assert!(check(reexported).is_empty(), "{:?}", check(reexported));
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
fn object_members_respect_module_and_package_boundaries() {
    let dir = std::env::temp_dir().join(format!("tuzo-member-domains-{}", std::process::id()));
    let interface = r#"@interface Widget : tuzo_root {
@internal
    int count;
@public
    int exposed;
}
@internal
- (int)readInternal;
+ (int)classInternal;
@package
- (int)readPackage;
+ (int)classPackage;
@end
"#;
    let implementation = r#"@implementation Widget
- (int)readInternal { return count; }
+ (int)classInternal { return 1; }
- (int)readPackage { return 2; }
+ (int)classPackage { return 3; }
@end
int local(Widget widget) {
    widget->count = [Widget classInternal];
    int *address = &widget->count;
    return *address + [widget readInternal] + [widget readPackage];
}
"#;
    let module_source = format!("{}\n{implementation}", interface);
    write(&dir, "Components.htu", interface);
    let module = write(&dir, "Components.tuzo", &module_source);
    let client = write(&dir, "Client.tuzo", "");
    let set_client_package = |package: &str| {
        let client_module = r#"module Client {
    source "Client.tuzo"
}"#;
        let sibling = if package == "Acme" { client_module } else { "" };
        let external = if package.is_empty() || package == "Acme" {
            String::new()
        } else {
            format!("package {package} {{\n{client_module}\n}}")
        };
        let map = format!(r#"package Acme {{
    module Runtime {{
        header "Components.htu"
        source "Components.tuzo"
    }}
    {sibling}
}}
{external}"#);
        write(&dir, "module.tuzomodmap", &map);
    };
    set_client_package("Acme");
    let check = |source: &str, path: &Path| {
        Pipeline::new()
            .analyze_document(source, path.to_str().unwrap())
            .diagnostics
            .into_iter()
            .filter(|diagnostic| diagnostic.severity == cst::diagnostic::Severity::Error)
            .collect::<Vec<_>>()
    };
    let local = check(&module_source, &module);
    assert!(local.is_empty(), "{local:?}");
    let sibling = r#"@import Acme.Runtime;
int test(Widget widget) {
    widget->count = [Widget classInternal];
    int *address = &widget->count;
    return *address + [widget readInternal] + [widget readPackage] + [Widget classPackage] + widget->exposed;
}
"#;
    for (package, package_errors) in [("Acme", 0), ("acme", 2), ("Other", 2), ("", 2)] {
        set_client_package(package);
        let errors = check(sibling, &client);
        for (text, count) in [
            ("@internal instance variable 'Widget.count'", 2),
            ("@internal method '+[Widget classInternal]'", 1),
            ("@internal method '-[Widget readInternal]'", 1),
            ("@package method", package_errors),
        ] {
            assert_eq!(errors.iter().filter(|error| error.message.contains(text)).count(), count, "package {package:?}: {errors:?}");
        }
        assert_eq!(errors.len(), 4 + package_errors, "{errors:?}");
    }
    let unmapped = write(&dir, "Unmapped.tuzo", interface);
    let errors = check(interface, &unmapped);
    assert!(errors.iter().any(|error| error.message.contains("require an explicit package declaration")), "{errors:?}");

    set_client_package("Acme");
    let inherited = r#"@import Acme.Runtime;
@interface Child : Widget
@end
@implementation Child
- (int)readInherited { return count + self->count + [super readInternal]; }
@end
"#;
    let errors = check(inherited, &client);
    assert_eq!(errors.iter().filter(|error| error.message.contains("@internal instance variable 'Widget.count'")).count(), 2, "{errors:?}");
    assert!(errors.iter().any(|error| error.message.contains("@internal method '-[Widget readInternal]'")), "{errors:?}");

    let category = r#"@import Acme.Runtime;
@implementation Widget (Probe)
- (int)checkInternal { return count + [self readInternal]; }
@end
"#;
    let errors = check(category, &client);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|error| error.message.contains("@internal")), "{errors:?}");

    let package_free = interface.replace("@package\n", "@public\n");
    let errors = check(&package_free, &unmapped);
    assert!(errors.is_empty(), "{errors:?}");

    for (package, rejected) in [("Acme", 1), ("Other", 2)] {
        set_client_package(package);
        let erased = "@import Acme.Runtime;\nint test(id widget) { return [widget readInternal] + [widget readPackage]; }";
        let errors = check(erased, &client);
        assert_eq!(errors.len(), rejected, "{errors:?}");
        assert!(errors.iter().all(|error| error.message.contains("requires a typed receiver")), "{errors:?}");
    }

    let executable = dir.join("app");
    set_client_package("Acme");
    let caller = write(&dir, "Client.tuzo", r#"@import Acme.Runtime;
int main(void) { return [Widget classPackage] != 3; }
"#);
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let compile_and_run = || {
        successful(Command::new(compiler)
            .env("LC_ALL", "C")
            .args(["-tuir-backend", "llvm"])
            .args([&caller, &module])
            .arg("-o").arg(&executable).output().unwrap());
        successful(Command::new(&executable).output().unwrap());
    };
    let emit_llvm = |source: &Path| {
        let output = dir.join("visibility.ll");
        successful(
            Command::new(compiler)
                .env("LC_ALL", "C")
                .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
                .arg(source)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap(),
        );
        fs::read_to_string(output).unwrap()
    };
    compile_and_run();
    let owner_ir = emit_llvm(&module);
    let caller_ir = emit_llvm(&caller);
    let public_interface = interface
        .replace("@internal\n", "@public\n")
        .replace("@package\n", "@public\n");
    write(&dir, "Components.htu", &public_interface);
    compile_and_run();
    assert!(owner_ir == emit_llvm(&module), "visibility changed owner LLVM IR");
    assert!(caller_ir == emit_llvm(&caller), "visibility changed caller LLVM IR");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn namespaced_generic_members_keep_their_package_through_direct_imports() {
    let dir = std::env::temp_dir().join(format!("tuzo-generic-member-domains-{}", std::process::id()));
    write(&dir, "Library.htu", r#"@namespace Api
@interface Widget<T> : tuzo_root {
@internal
    int count;
}
@package
- (int)shared;
@end
@endns
"#);
    write(&dir, "Wrapper.htu", "int wrapper(void);\n");
    write(&dir, "module.tuzomodmap", r#"package Acme {
    module Library { header "Library.htu" }
    module Client { source "sibling.tuzo" }
}
package Facade {
    module Wrapper {
        header "Wrapper.htu"
        use Acme.Library
    }
}"#);
    let sibling = write(&dir, "sibling.tuzo", "");
    let outsider = write(&dir, "main.tuzo", "");
    let check = |source: &str, path: &Path| {
        Pipeline::new().analyze_document(source, path.to_str().unwrap()).diagnostics
            .into_iter().filter(|diagnostic| diagnostic.severity == cst::diagnostic::Severity::Error)
            .collect::<Vec<_>>()
    };
    let source = "@import Facade.Wrapper;\n@import Acme.Library;\nApi::Widget<int> make(void);\nint use(void) { return [make() shared]; }\n";
    let errors = check(source, &sibling);
    assert!(errors.is_empty(), "{errors:?}");
    let errors = check(source, &outsider);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("@package method '-[Api::Widget shared]'"), "{errors:?}");
    let errors = check(&source.replace("[make() shared]", "make()->count"), &sibling);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("@internal instance variable 'Api::Widget.count'"), "{errors:?}");
    let errors = check(&source.replace("@import Acme.Library;\n", ""), &sibling);
    assert!(!errors.is_empty(), "Wrapper unexpectedly re-exported Library");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn package_identity_requires_physical_source_spelling() {
    let dir = std::env::temp_dir().join(format!("tuzo-package-spelling-{}", std::process::id()));
    write(&dir, "module.tuzomodmap", r#"package Acme {
    module Library { header "Library.htu" }
    module Client { source "owned.tuzo" }
}"#);
    write(&dir, "Library.htu", "@interface Widget : tuzo_root\n@package\n- (int)shared;\n@end\n");
    let body = "@import Acme.Library;\nint probe(Widget widget) { return [widget shared]; }\n";
    let owned = write(&dir, "owned.tuzo", body);
    let client = write(&dir, "client.tuzo", "");
    write(&dir, "forward.htu", &format!("#line 1 \"{}\"\n{body}", owned.display()));
    let check = |source: &str, path: &Path| {
        Pipeline::new().analyze_document(source, path.to_str().unwrap()).diagnostics
    };
    let errors = check(body, &owned);
    assert!(errors.is_empty(), "{errors:?}");
    for source in [
        body.to_owned(),
        format!("#line 1 \"{}\"\n{body}", owned.display()),
        "#import \"forward.htu\"\n".to_owned(),
    ] {
        let errors = check(&source, &client);
        assert!(errors.iter().any(|diag| diag.message.contains("@package method '-[Widget shared]'")), "{source}: {errors:?}");
    }

    // Removed file-level syntax cannot grant ownership, even via preprocessing.
    write(&dir, "package.htu", "@package Acme;\n");
    write(&dir, "spoof.htu", &format!("#line 1 \"{}\"\n@package Acme;\n", owned.display()));
    for prefix in [
        "#import \"package.htu\"\n",
        "#import \"spoof.htu\"\n",
        "#define PACKAGE @package Acme;\nPACKAGE\n",
        "#define NAME Acme\n@package NAME;\n",
        "#define SEMI ;\n@package Acme SEMI\n",
    ] {
        let source = format!("{prefix}{body}");
        let errors = check(&source, &client);
        assert!(errors.iter().any(|diag| diag.message.contains("file-level '@package' was removed")), "{source}: {errors:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_diagnostics_preserve_file_and_line() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-diags-{}", std::process::id()));
    let root = dir.as_path();
    let map = write(root, "module.tuzomodmap", r#"package Fixture {
    module Static { header "Static.htu" }
    module Cycle { header "Cycle.htu" }
    module Private {
        private header "Private.htu"
        header "Public.htu"
    }
}"#);
    write(root, "Static.htu", "\nstatic int f(void);\nint f(void);\n");
    write(root, "Cycle.htu", "\n@import Fixture.Cycle;\n");
    write(root, "Private.htu", "typedef int Secret;\n");
    write(root, "Public.htu", "#import \"Private.htu\"\n\nint api(Secret value);\n");
    write(root, "Pretender.htu", "@module Pretender;\n");
    let client = write(root, "client.tuzo", "");
    let check = |source: &str, path: &str, line: usize, message: &str| {
        let analysis = Pipeline::new().analyze_document(source, client.to_str().unwrap());
        assert!(
            analysis.diagnostics.iter().any(|diag| {
                diag.file.ends_with(path) && diag.line == line && diag.message.contains(message)
            }),
            "{source}: {:?}",
            analysis.diagnostics
        );
    };
    for (source, path, line, message) in [
        ("\n@import Fixture.Missing;", "client.tuzo", 2, "cannot find module 'Fixture.Missing'"),
        ("@import Fixture.Static;", "Static.htu", 2, "static declaration of 'f' conflicts with its external linkage"),
        ("@import Fixture.Cycle;", "Cycle.htu", 2, "cyclic import of module 'Fixture.Cycle'"),
        ("@import Fixture.Private;", "Public.htu", 3, "exposes a type unavailable to the importer"),
        ("#import \"Pretender.htu\"\n", "Pretender.htu", 1, "'@module' was removed"),
        ("@export int f(void);", "client.tuzo", 1, "'@export' was removed"),
    ] {
        check(source, path, line, message);
    }
    fs::write(&map, "package Fixture {\n    module Repeated {}\n    module Repeated {}\n}\n").unwrap();
    check("", "module.tuzomodmap", 3, "duplicate module 'Fixture.Repeated'");
    fs::write(&map, r#"package Fixture {
    module MissingPath {
        header extra
    }
}"#).unwrap();
    check("", "module.tuzomodmap", 3, "expected header path");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn exported_namespace_shares_class_layout_and_nested_functions() {
    let dir = std::env::temp_dir().join(format!("tuzo-modules-namespace-{}", std::process::id()));
    write(&dir, "module.tuzomodmap", r#"package GameEngine {
    module Gameplay {
        header "GameEngine.htu"
        source "GameEngine.tuzo"
    }
}"#);
    write(&dir, "GameEngine.htu", r#"#import <Foundation/Foundation.htu>
@namespace Game
    @interface Player : NPObject {
        int health;
    }
    - (int)healthValue;
    @end

    @namespace Scoring
        int bonus(void);
    @endns
    int calculateScore(int score);
@endns
"#);
    let module = write(
        &dir,
        "GameEngine.tuzo",
        r#"#import "GameEngine.htu"
@namespace Game
    @implementation Player
    - (int)healthValue { return 42; }
    @end

    @namespace Scoring
        int bonus(void) { return 2; }
    @endns

    static int normalize(int score) { return score; }
    int calculateScore(int score) { return normalize(score) + Game::Scoring::bonus(); }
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
@import GameEngine.Gameplay;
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
        let source = format!("@import GameEngine.Gameplay;\nint main(void) {{ return {name}(0); }}");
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
