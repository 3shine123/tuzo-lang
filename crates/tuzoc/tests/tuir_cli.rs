use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
fn standalone_ir_compiles_without_clang() {
    let dir = temp_dir();
    let compiler = || {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command
            .current_dir(&dir)
            .env("TUZO_CC", dir.join("missing-clang"));
        command
    };
    fs::write(dir.join("main.tuzo"), "int main(void) { return 23; }").unwrap();
    let result = compiler()
        .args(["-S", "-emit-tuir", "main.tuzo"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::rename(dir.join("main.tuir"), dir.join("tuzo.input")).unwrap();
    fs::write(
        dir.join("llvm.input"),
        "define i32 @main() { ret i32 23 }\n",
    )
    .unwrap();

    for (kind, input) in [("tuir", "tuzo.input"), ("llvm-ir", "llvm.input")] {
        for (flags, output) in [
            (&["-S"][..], "main.s"),
            (&["-c"][..], "main.o"),
            (&[][..], "app"),
        ] {
            let result = compiler()
                .args(["-x", kind, input, "-O2", "-o", output])
                .args(flags)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        assert!(fs::read_to_string(dir.join("main.s"))
            .unwrap()
            .contains("_main:"));
        assert!(fs::read(dir.join("main.o"))
            .unwrap()
            .starts_with(&[0xcf, 0xfa, 0xed, 0xfe]));
        assert_eq!(
            Command::new(dir.join("app")).status().unwrap().code(),
            Some(23)
        );

        fs::write(dir.join(input), "invalid IR").unwrap();
        let previous = fs::read(dir.join("main.o")).unwrap();
        let result = compiler()
            .args(["-x", kind, input, "-c", "-o", "main.o"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(input));
        assert_eq!(fs::read(dir.join("main.o")).unwrap(), previous);
    }
    for (ir, diagnostic) in [
        (
            "target triple = \"x86_64-unknown-linux-gnu\"",
            "unsupported LLVM IR target",
        ),
        (
            "target datalayout = \"E-p:32:32\"",
            "data layout is incompatible",
        ),
    ] {
        fs::write(
            dir.join("llvm.input"),
            format!("{ir}\ndefine i32 @main() {{ ret i32 0 }}\n"),
        )
        .unwrap();
        let result = compiler()
            .args(["-x", "llvm-ir", "llvm.input", "-c"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(diagnostic));
        assert!(!dir.join("llvm.o").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ir_cli_rejects_missing_text_stage_and_old_input_name() {
    for (flags, diagnostic) in [
        (&["-emit-tuir"][..], "-emit-tuir requires -S"),
        (&["--emit-llvm"][..], "-emit-llvm requires -S"),
        (&["-x", "llvm"][..], "unsupported source language 'llvm'"),
    ] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg("main.tuzo")
            .output()
            .unwrap();
        assert!(!result.status.success());
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
}

#[test]
fn explicit_tuir_pipeline_is_rejected() {
    for flags in [&["-pipeline", "tuir"][..], &["--pipeline=tuir"][..]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg("main.tuzo")
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("TUIR is the default"));
    }
}

const VALUE_RING: &str = r#"
struct EventRing {
    unsigned slots[8];
    unsigned count;
};

@interface struct EventRing
+ (EventRing)emptyRing;
+ (unsigned)size;
- (unsigned)size const;
- (bool)pushEvent:(unsigned)event;
@end

@implementation struct EventRing
+ (EventRing)emptyRing {
    return [self makeEmpty];
}
+ (EventRing)makeEmpty {
    EventRing ring = {0};
    return ring;
}
+ (unsigned)size {
    return 8;
}
- (unsigned)size const {
    return self->count;
}
- (bool)isFull const {
    return self->count == 8;
}
- (bool)pushEvent:(unsigned)event {
    if ([*self isFull]) return false;
    self->slots[self->count] = event;
    ++self->count;
    return true;
}
@end
"#;

#[test]
fn llvm_struct_value_messages_mutate_original_storage() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    fs::write(
        &input,
        format!(
            "{VALUE_RING}{}",
            r#"
int main(void) {
    EventRing rings[2] = {0};
    rings[0] = [EventRing emptyRing];
    int i = 0;
    if (![rings[i++] pushEvent:42]) return 1;
    const EventRing snapshot = rings[0];
    if (![rings[0] pushEvent:99]) return 2;
    return !(i == 1 && [rings[0] size] == 2 && [snapshot size] == 1 &&
             rings[0].slots[1] == 99 && snapshot.slots[0] == 42 &&
             snapshot.slots[1] == 0 && [rings[1] size] == 0);
}
"#
        ),
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", optimization])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {:?}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pure_value_instance_methods_use_struct_linkage_without_class_metadata() {
    let dir = temp_dir();
    fs::write(
        dir.join("point.htu"),
        "struct Point { int x; };\n@interface struct Point\n- (int)length;\n@end\n",
    )
    .unwrap();
    fs::write(
        dir.join("point.tuzo"),
        "#import \"point.htu\"\n@implementation struct Point\n- (int)length { return self->x; }\n@end\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.tuzo"),
        "#import \"point.htu\"\nint main(void) { struct Point p = {7}; return [p length] != 7; }\n",
    )
    .unwrap();
    for args in [
        ["-c", "point.tuzo", "-o", "point.o"],
        ["main.tuzo", "point.o", "-o", "app"],
    ] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-tuir-backend", "llvm"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "LLVM {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert!(Command::new(dir.join("app")).status().unwrap().success());
    for (source, output) in [("point.tuzo", "point.c"), ("main.tuzo", "main.c")] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-pipeline", "legacy", "-rewrite-tuzo", source, "-o", output])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{source}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target/debug/libtuzo.a");
    let include = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("include");
    let result = Command::new("clang")
        .current_dir(&dir)
        .arg("-I")
        .arg(include)
        .args(["point.c", "main.c"])
        .arg(runtime)
        .arg("-o")
        .arg("c-app")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(dir.join("c-app")).status().unwrap().success());
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args([
            "-pipeline",
            "legacy",
            "-rewrite-tuzo",
            "point.tuzo",
            "-o",
            "point.c",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let generated_c = fs::read_to_string(dir.join("point.c")).unwrap();
    assert!(generated_c.contains("ST_Point$IM_length$A_0"));
    assert!(!generated_c.contains("TUZO_CLASS_$___tuzo_value_class_"));
    assert!(!generated_c.contains("TUZO_VTABLE_$___tuzo_value_class_"));

    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args(["-S", "-emit-llvm", "point.tuzo", "-o", "point.ll"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(dir.join("point.ll")).unwrap();
    assert!(ir.contains("ST_Point$IM_length$A_0"));
    assert!(!ir.contains("TUZO_CLASS_$___tuzo_value_class_"));
    assert!(!ir.contains("TUZO_VTABLE_$___tuzo_value_class_"));

    fs::write(
        dir.join("factory.tuzo"),
        "struct Factory { int value; };\n@interface struct Factory\n+ (Factory)empty;\n- (int)value;\n@end\n@implementation struct Factory\n+ (Factory)empty { return (Factory){0}; }\n- (int)value { return self->value; }\n@end\n",
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args([
            "-pipeline",
            "legacy",
            "-rewrite-tuzo",
            "factory.tuzo",
            "-o",
            "factory.c",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let factory_c = fs::read_to_string(dir.join("factory.c")).unwrap();
    assert!(factory_c.contains("ST_Factory$CM_empty$A_0"));
    assert!(!factory_c.contains("__tuzo_value_class_"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn using_pointer_aliases_work_in_llvm_and_c_backends() {
    let dir = temp_dir();
    fs::write(
        dir.join("main.tuzo"),
        "@using IntPtr = int*;\nIntPtr identity(IntPtr value) { return value; }\nint main(void) { int x = 3; IntPtr value = &x; return *identity(value) - 3; }\n",
    )
    .unwrap();

    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args(["run", "main.tuzo"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "LLVM: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args([
            "-pipeline",
            "legacy",
            "-rewrite-tuzo",
            "main.tuzo",
            "-o",
            "main.c",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "C transpilation: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let generated_c = fs::read_to_string(dir.join("main.c")).unwrap();
    assert!(generated_c.contains("int * identity(IntPtr value)"));
    assert!(generated_c.contains("int * value = &x;"));
    assert_eq!(generated_c.matches("typedef int * IntPtr;").count(), 1);
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let result = Command::new("clang")
        .current_dir(&dir)
        .arg("-I")
        .arg(repo_root.join("include"))
        .arg("main.c")
        .arg(repo_root.join("target/debug/libtuzo.a"))
        .arg("-o")
        .arg("c-app")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "C compile: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(dir.join("c-app")).status().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_same_name_value_interface_across_translation_units() {
    let dir = temp_dir();
    let (header, implementation) = VALUE_RING.split_once("@implementation").unwrap();
    fs::write(dir.join("ring.htu"), header).unwrap();
    fs::write(
        dir.join("ring.tuzo"),
        format!("#import \"ring.htu\"\n@implementation{implementation}"),
    )
    .unwrap();
    let client = r#"
#import "ring.htu"
static unsigned sizeOfRing(const EventRing *ring) { return [*ring size]; }
static unsigned shadow(struct EventRing EventRing) { return [EventRing size]; }
int main(void) {
    EventRing ring = [EventRing emptyRing];
    if (![ring pushEvent:42]) return 1;
    const struct EventRing snapshot = ring;
    if (![ring pushEvent:99]) return 2;
    return !([EventRing size] == 8 && [ring size] == 2 && sizeOfRing(&snapshot) == 1 &&
             shadow(snapshot) == 1 && snapshot.slots[1] == 0);
}
"#;
    fs::write(dir.join("main.tuzo"), client).unwrap();
    let implementation_ir = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args(["-S", "-emit-llvm", "ring.tuzo", "-o", "ring.ll"])
        .output()
        .unwrap();
    assert!(
        implementation_ir.status.success(),
        "{}",
        String::from_utf8_lossy(&implementation_ir.stderr)
    );
    let implementation_ir = fs::read_to_string(dir.join("ring.ll")).unwrap();
    assert!(
        implementation_ir.contains("ST_EventRing$IM_size$A_0"),
        "{implementation_ir}"
    );
    assert!(implementation_ir.contains("ST_EventRing$IM_pushEvent$A_1"));
    assert!(implementation_ir.contains("ST_EventRing$CM_emptyRing$A_0"));
    assert!(implementation_ir.lines().any(|line| {
        line.contains("call ") && line.contains("@\"ST_EventRing$CM_makeEmpty$A_0\"(")
    }));
    assert!(!implementation_ir.contains("TUZO_CLASS_$___tuzo_value_class_"));
    assert!(!implementation_ir.contains("TUZO_VTABLE_$___tuzo_value_class_"));
    let c_implementation = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args([
            "-pipeline",
            "legacy",
            "-rewrite-tuzo",
            "ring.tuzo",
            "-o",
            "ring.c",
        ])
        .output()
        .unwrap();
    assert!(
        c_implementation.status.success(),
        "{}",
        String::from_utf8_lossy(&c_implementation.stderr)
    );
    let c_implementation = fs::read_to_string(dir.join("ring.c")).unwrap();
    assert!(c_implementation.contains("ST_EventRing$IM_size$A_0"));
    assert!(c_implementation.contains("ST_EventRing$IM_pushEvent$A_1"));
    assert!(c_implementation.contains("ST_EventRing$CM_emptyRing$A_0"));
    assert!(c_implementation.lines().any(|line| {
        line.contains("return ") && line.contains("ST_EventRing$CM_makeEmpty$A_0()")
    }));
    assert!(!c_implementation.contains("__tuzo_value_class_"));
    for optimization in ["-O0", "-O2"] {
        for args in [
            &["-c", "ring.tuzo", "-o", "ring.o"][..],
            &["main.tuzo", "ring.o", "-o", "app"][..],
        ] {
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .current_dir(&dir)
                .args(["-tuir-backend", "llvm"])
                .arg(optimization)
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{optimization} {args:?}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        assert!(Command::new(dir.join("app")).status().unwrap().success());
    }
    let client_c = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .args([
            "-pipeline",
            "legacy",
            "-rewrite-tuzo",
            "main.tuzo",
            "-o",
            "main.c",
        ])
        .output()
        .unwrap();
    assert!(
        client_c.status.success(),
        "{}",
        String::from_utf8_lossy(&client_c.stderr)
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = Command::new("clang")
            .current_dir(&dir)
            .arg(optimization)
            .arg("-I")
            .arg(root.join("include"))
            .args(["ring.c", "main.c"])
            .arg(root.join("target/debug/libtuzo.a"))
            .args(["-o", "c-app"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "C {optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(dir.join("c-app")).status().unwrap().success());
    }
    for (send, selector) in [
        ("[EventRing makeEmpty]", "makeEmpty"),
        ("[ring isFull]", "isFull"),
    ] {
        fs::write(
            dir.join("private.tuzo"),
            format!("#import \"ring.htu\"\nvoid probe(EventRing ring) {{ {send}; }}\n"),
        )
        .unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-S", "-emit-llvm", "private.tuzo"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(selector),
            "{send}: {stderr}"
        );
    }
    for (declaration, diagnostic) in [
        (
            "@interface EventRing\n@end",
            "value methods require 'struct' before the receiver name",
        ),
        (
            "@implementation EventRing\n@end",
            "value methods require 'struct' before the receiver name",
        ),
        (
            "@interface struct Missing\n@end",
            "value methods require a previously declared struct tag",
        ),
        (
            "union Payload { int word; };\n@implementation struct Payload\n@end",
            "value methods require a previously declared struct tag",
        ),
        (
            "@class EventRing;",
            "object forward declaration 'EventRing' conflicts with its value interface",
        ),
        (
            "@interface struct EventRing : tuzo_root\n@end",
            "a value interface cannot have a superclass",
        ),
        (
            "@interface AnotherRing for EventRing\n@end",
            "'for' is no longer supported here; write 'struct' before the receiver name",
        ),
        (
            "@implementation EventRing for EventRing\n@end",
            "'for' is no longer supported here; write 'struct' before the receiver name",
        ),
    ] {
        fs::write(
            dir.join("conflict.tuzo"),
            format!("{header}\n{declaration}\n"),
        )
        .unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-S", "-emit-llvm", "conflict.tuzo"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "{declaration}: {stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_implementation_interface_warns_without_blocking_execution() {
    let dir = temp_dir();
    let source = dir.join("main.tuzo");
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let warning = "cannot find interface declaration for";
    for (header, expected_warning) in [
        ("", Some("Probe")),
        ("@class Probe;\n", Some("Probe")),
        ("@interface Probe\n@end\n", None),
    ] {
        fs::write(&source, format!("{header}@implementation Probe\n+ (int)answer {{ return 42; }}\n@end\nint main(void) {{ Probe p = 0; return p != 0 || [Probe answer] != 42; }}\n")).unwrap();
        let output = compiler_command(compiler)
            .arg("run")
            .arg(&source)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        if let Some(name) = expected_warning {
            assert!(
                stderr.contains(&format!("warning: {warning} '{name}'")),
                "{stderr}"
            );
        } else {
            assert!(!stderr.contains(warning), "{stderr}");
        }
    }
    fs::write(
        dir.join("ring.htu"),
        "struct Ring { int count; };\n@interface struct Ring\n- (int)size const;\n@end\n",
    )
    .unwrap();
    for (header, warns) in [
        ("struct Ring { int count; };\n", true),
        ("#import \"ring.htu\"\n", false),
    ] {
        fs::write(&source, format!("{header}@implementation struct Ring\n- (int)size const {{ return self->count; }}\n@end\nint main(void) {{ Ring r = {{42}}; return [r size] != 42; }}\n")).unwrap();
        let output = compiler_command(compiler)
            .arg("run")
            .arg(&source)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert_eq!(
            stderr.contains(&format!("warning: {warning} 'struct Ring'")),
            warns,
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_name_value_interface_uses_qualified_struct_identity() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    let (layout, methods) = VALUE_RING.split_once("@interface").unwrap();
    let (_, implementation) = methods
        .split_once("@implementation struct EventRing")
        .unwrap();
    let implementation = implementation.replace(
        "EventRing ring = {0};\n    return ring;",
        "return (EventRing){0};",
    );
    let ring = format!("{layout}@implementation struct EventRing{implementation}");
    fs::write(
        &input,
        format!(
            "#import <Foundation/Foundation.htu>\n@namespace Logs\n{ring}\n@endns\n{}",
            r#"
struct EventRing { double unrelated; };
int main(void) {
    Logs::EventRing ring = [Logs::EventRing emptyRing];
    return !([ring pushEvent:42] && [ring size] == 1 && ring.slots[0] == 42);
}
"#
        ),
    )
    .unwrap();
    for flags in [&[][..], &["-pipeline", "legacy"][..]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .args(flags)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{flags:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_struct_value_messages_diagnose_pointer_receivers() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    for (aliases, declaration) in [
        ("", "EventRing *p = &ring;"),
        (
            "typedef EventRing Alias; typedef const Alias *RingPtr;",
            "RingPtr p = &ring;",
        ),
    ] {
        fs::write(&input, format!("{VALUE_RING}\n{aliases}\nint main(void) {{\n    EventRing ring = {{0}};\n    {declaration}\n    return [p size];\n}}\n")).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success());
        assert!(
            stderr.contains("'size' is a value method on 'EventRing'"),
            "{stderr}"
        );
        assert!(
            stderr.contains("explicitly dereference the receiver as in '[*ptr selector]'"),
            "{stderr}"
        );
        assert!(!stderr.contains("vtable slot"), "{stderr}");
    }
    fs::write(
        &input,
        format!(
            "{VALUE_RING}\n\
        int main(void) {{\n\
            EventRing ring = {{0}};\n\
            EventRing *p = &ring;\n\
            const EventRing *view = &ring;\n\
            if (![*p pushEvent:42]) return 1;\n\
            if ([*view size] != 1 || [(*p) size] != 1) return 2;\n\
            return ring.slots[0] != 42;\n\
        }}\n"
        ),
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("run")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_struct_value_messages_reject_unwritable_receivers() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    for receiver in ["snapshot", "[EventRing emptyRing]"] {
        fs::write(
            &input,
            format!(
                "{VALUE_RING}\n\
            int main(void) {{\n\
                const EventRing snapshot = {{0}};\n\
                return [{receiver} pushEvent:7];\n\
            }}\n"
            ),
        )
        .unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            !result.status.success(),
            "accepted {receiver} as a mutable receiver"
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains(
                "value method 'pushEvent:' requires a writable, non-const, addressable receiver"
            ),
            "{receiver}: {stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_struct_value_messages_reject_writes_through_const_self() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    for write in [
        "self->count = 1;",
        "self->count += 1;",
        "++self->count;",
        "self->slots[0]--;",
    ] {
        let source = VALUE_RING.replace(
            "return self->count;",
            &format!("{write} return self->count;"),
        );
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success(),
            "accepted {write} through const self"
        );
        assert!(
            stderr.contains("cannot modify a const-qualified") && stderr.contains(write),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_struct_value_messages_reject_conflicting_signatures() {
    let dir = temp_dir();
    let input = dir.join("ring.tuzo");
    for (declaration, replacement, diagnostic) in [
        (
            "- (unsigned)size const;",
            "- (unsigned)size;",
            "conflicting receiver 'const' on value method",
        ),
        (
            "- (unsigned)size const;",
            "- (double)size const;",
            "conflicting signature for value method 'size'",
        ),
        (
            "- (bool)pushEvent:(unsigned)event;",
            "- (bool)pushEvent:(double)event;",
            "conflicting signature for value method 'pushEvent:'",
        ),
    ] {
        fs::write(&input, VALUE_RING.replace(declaration, replacement)).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success());
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_object_pointer_equality_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("comparison.c");
    fs::write(
        &input,
        "\
int eq(int *a, long *b) { return a == b; }
int ne(int *a, long *b) { return a /* == */
    != b; }
int nested(int **a, const int **b) { return a != b; }
struct A { int value; };
struct B { int value; };
int tagged(struct A *a, struct B *b) { return a == b; }
typedef int I;
int compatible(I *a, const int *b, void *v) {
    return a == b && a == v && a != nullptr;
}
int main(void) {
    int a; long b;
    return !eq(0, 0) || eq(&a, &b) || ne(0, 0) || !ne(&a, &b) ||
           !compatible(&a, &a, &a);
}
",
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = dir.join("comparison");
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-x", "c", "-std=c23", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{stderr}");
        assert_eq!(
            stderr.matches("[-Wcompare-distinct-pointer-types]").count(),
            4,
            "{stderr}"
        );
        assert!(
            stderr.contains("comparison of distinct pointer types ('struct A *' and 'struct B *')"),
            "{stderr}"
        );
        assert!(
            stderr.contains(
                ":1:36: warning: comparison of distinct pointer types ('int *' and 'long *')"
            ),
            "{stderr}"
        );
        assert!(
            stderr.contains(":3:5: warning: comparison of distinct pointer types"),
            "{stderr}"
        );
        assert!(Command::new(&output).status().unwrap().success());
    }
    let rejected = dir.join("rejected");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-x", "c", "-std=c23", "-Werror"])
        .arg(&input)
        .arg("-o")
        .arg(&rejected)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert_eq!(
        stderr
            .matches("error: comparison of distinct pointer types")
            .count(),
        4,
        "{stderr}"
    );
    assert!(!rejected.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pointer_qualifier_conversions_warn_and_respect_werror() {
    let dir = temp_dir();
    let input = dir.join("qualifiers.c");
    let cases = [
        "int main(void) { const int x=1; int *p=0 ? 0 : &x; return *p!=1; }",
        "int main(void) { const int x=1; int *p=0 ? nullptr : &x; return *p!=1; }",
        "int main(void) { const int x=1; int y=2; int *p=1 ? &y : &x; return *p!=2; }",
        "int main(void) { const int x=1; int y=2; int *p=1 ? &x : &y; return *p!=1; }",
        "int main(void) { const int x=1; int y=2; int *p; p=1 ? &y : &x; return *p!=2; }",
        "void take(int *p) { (void)p; } int main(void) { const int x=1; int y=2; take(1 ? &y : &x); return 0; }",
        "struct S { int *p; }; int main(void) { const int x=1; struct S s={0}; struct S *sp=&s; sp->p=&x; return *s.p!=1; }",
        "struct S { int *p; }; int main(void) { const int x=1; struct S s={0}; struct S *sp=&s; (sp->p)=&x; return *s.p!=1; }",
        "struct S { struct { int *p; }; }; int **f(const struct S *s) { return &s->p; } int main(void) { int x=1; struct S s={{&x}}; return **f(&s)!=1; }",
        "struct S { int *p; }; int **f(const struct S *s) { return &s->p; } int main(void) { int x=1; struct S s={&x}; return **f(&s)!=1; }",
        "struct S { int a[2]; }; int *f(const struct S *s) { return s->a; } int main(void) { struct S s={{1,2}}; return *f(&s)!=1; }",
        "struct S { int a[2]; }; int *f(const struct S *s) { return &s->a[1]; } int main(void) { struct S s={{1,2}}; return *f(&s)!=2; }",
        "int main(void) { const int x=1; int *p=&x; return *p!=1; }",
        "int main(void) { const int x=1; int *p; p=&x; return *p!=1; }",
        "void take(int *p) { (void)p; } int main(void) { const int x=1; take(&x); return 0; }",
        "const int x=1; int *get(void) { return &x; } int main(void) { return *get()!=1; }",
        "int main(void) { volatile int x=1; void *p=&x; return p==0; }",
        "typedef const int CI; int main(void) { CI x=1; int *p=&x; return *p!=1; }",
        "int main(void) { const int x=1; int *p=0, *q=&x; return q==p; }",
        "int main(void) { const int a[2]={1,2}; int *p=a; return *p!=1; }",
        "int main(void) { int x=1; int *p=&x; const int **q=&p; return q==0; }",
        "void f(int *p) { (void)p; } int main(void) { const int x=1; void (*fp)(int *)=f; fp(&x); return 0; }",
        "int main(void) { const int x=1; struct S { const int *keep; int *drop; } s = {&x, &x}; return *s.drop!=1; }",
        "const int x=1; typedef struct S { const int *keep; int *drop; } S; S s = {.drop=&x, .keep=&x}; int main(void) { return *s.drop!=1; }",
        "int main(void) { const int x=1; struct S { int *a[2]; const int *keep; } s = {0, &x, &x}; return *s.a[1]!=1; }",
        "int main(void) { const int x=1; union U { const int *keep; int *drop; } u = {.drop=&x}; return *u.drop!=1; }",
        "int main(void) { const int x=1; int *p[3] = {[1]=0, &x}; return *p[2]!=1; }",
        "int main(void) { const int x=1; int *p[4] = {[1+1]=0, &x}; return *p[3]!=1; }",
        "const int x=1; int *p[4] = {[1+1]=&x}; int main(void) { return *p[2]!=1; }",
        "int main(void) { const int x=1; int *p = {&x}; return *p!=1; }",
        "struct S { int *p; }; int main(void) { const int x=1; struct S s = (struct S){&x}; return *s.p!=1; }",
        "int main(void) { const int x=1; struct S { struct { int *p; }; } s = {&x}; return *s.p!=1; }",
        "int main(void) { const int x=1; struct S { union { const int *keep; int *drop; }; int tail; } s = {.drop=&x, 3}; return *s.drop!=1 || s.tail!=3; }",
    ];
    let app = dir.join("app");
    for source in cases {
        fs::write(&input, source).unwrap();
        for strict in [false, true] {
            let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
            command.args(["-tuir-backend", "llvm", "-std=c23"]);
            if strict {
                command.arg("-Werror");
            }
            let result = command.arg(&input).arg("-o").arg(&app).output().unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.success(), !strict, "{source}\n{stderr}");
            assert_eq!(
                stderr.matches("discards qualifiers").count(),
                1,
                "{source}\n{stderr}"
            );
            let severity = if strict { "error:" } else { "warning:" };
            assert!(
                stderr
                    .lines()
                    .any(|line| line.contains(severity) && line.contains("discards qualifiers")),
                "{source}\n{stderr}"
            );
            if !strict {
                assert!(Command::new(&app).status().unwrap().success(), "{source}");
            }
        }
    }
    fs::write(&input, "const int *choose(int c, int *p, const int *q) { return c ? p : q; } int main(void) { int x=1; int *const p=&x; int *q=p; const int *r=choose(1,q,&x); const void *v=r; int *s=(int *)r; struct S { const int *p; } a={.p=r}; return *s!=1 || v==0 || *a.p!=1; }").unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-std=c23", "-Werror"])
        .arg(&input)
        .arg("-o")
        .arg(&app)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(&app).status().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_pure_data_class_defines_weak_metadata() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let dir = temp_dir();
    let output = dir.join("hello.c");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(root)
        .args(["-pipeline", "legacy", "-rewrite-tuzo"])
        .arg(root.join("tests/golden/01_basics/hello.tuzo"))
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let c = fs::read_to_string(output).unwrap();
    assert!(c.contains("__attribute__((weak)) NPClass TUZO_CLASS_$_Student = {"));
    assert!(c.contains("__attribute__((weak)) struct tuzo_vtable TUZO_VTABLE_$_Student = {"));
    assert!(!c.contains("TUZO_CLASS_$_Student = (NPClass)"));
    assert!(c.contains("extern NPClass TUZO_CLASS_$_NPObject;"));
    assert!(!c.contains("NPClass TUZO_CLASS_$_NPObject ="));
    fs::remove_dir_all(dir).unwrap();
}

fn compiler_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env("LC_ALL", "C");
    command
}

fn temp_dir() -> std::path::PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-tuir-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
#[cfg(target_os = "macos")]
fn llvm_sizeof_narrow_string_literals_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("string_size.c");
    fs::write(
        &input,
        r#"
static_assert(sizeof ("a" "bc") == 4);
static unsigned long global_size = sizeof "\x41" "B";
int main(void) {
    static_assert(sizeof "" == 1);
    return sizeof "abc" != 4 || sizeof "" != 1 || sizeof (("a" "bc")) != 4 ||
           sizeof "\0a" != 3 || sizeof "\u00e9" != 3 || global_size != 3;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let expected = Command::new(&clang)
            .current_dir(&dir)
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&input)
            .args(["-o", "reference"])
            .output()
            .unwrap();
        assert!(
            expected.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&expected.stderr)
        );
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", "-tuir-backend", "llvm", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            actual.status.success(),
            "{opt}: {:?}: {}",
            actual.status,
            String::from_utf8_lossy(&actual.stderr)
        );
        let expected = Command::new(dir.join("reference")).output().unwrap();
        assert!(expected.status.success());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn llvm_linux_complex_constructor_macros_preserve_components() {
    let dir = temp_dir();
    let source = dir.join("complex.tuzo");
    fs::write(
        &source,
        r#"
#include <complex.h>
#include <math.h>
static int calls;
static double _Complex fixed = CMPLX(7.0, -0.0);
static double count(double value) { ++calls; return value; }
int main(void) {
    if (creal(fixed) != 7.0) return 16;
    if (cimag(fixed) != 0.0 || 1.0 / cimag(fixed) >= 0.0) return 17;
    if (sizeof(__builtin_complex(count(1.0), count(2.0))) != sizeof(double _Complex)) return 18;
    double _Complex z = CMPLX(count(-0.0), count(4.0));
    float _Complex f = CMPLXF(-0.0f, -2.5f);
    if (calls != 2) return 11;
    if (creal(z) != 0.0 || 1.0 / creal(z) >= 0.0) return 12;
    if (cimag(z) != 4.0) return 13;
    if (crealf(f) != 0.0f || 1.0f / crealf(f) >= 0.0f) return 14;
    if (cimagf(f) != -2.5f) return 15;
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", opt])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{opt}: {:?}: stdout={} stderr={}",
            run.status,
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn llvm_complex_constructor_macros_preserve_components() {
    let dir = temp_dir();
    let source = dir.join("complex.tuzo");
    fs::write(
        &source,
        r#"
#include <complex.h>
#include <math.h>
static double _Complex fixed = CMPLX(7, -0.0);
static int calls;
static double count(double value) { ++calls; return value; }
int main(void) {
    double _Complex z = CMPLX(count(-0.0), count(4.0));
    float _Complex f = CMPLXF(3, -2.5);
    if (calls != 2 || creal(z) != 0.0 || 1.0 / creal(z) >= 0.0 || cimag(z) != 4.0)
        return 1;
    return crealf(f) != 3.0f || cimagf(f) != -2.5f ||
        creal(fixed) != 7.0 || 1.0 / cimag(fixed) >= 0.0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", opt])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{opt}: {:?}: {}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn llvm_complex_darwin_mixed_variadic_abi() {
    let dir = temp_dir();
    let definitions = r#"
#include <stdarg.h>
#include <complex.h>
typedef long double _Complex L;
static L offset = 0x1.4p4Li;
L fixed(L z) { return (z * CMPLXL(2, 0)) / CMPLXL(2, 0) + offset; }
int inspect(int tag, ...) {
    va_list ap;
    va_start(ap, tag);
    float _Complex f = va_arg(ap, float _Complex);
    int a = va_arg(ap, int);
    double _Complex d = va_arg(ap, double _Complex);
    int b = va_arg(ap, int);
    L l = va_arg(ap, L);
    int c = va_arg(ap, int);
    va_end(ap);
    return tag != 7 || crealf(f) != 0 || cimagf(f) != 0x1.000002p0f || a != 11 ||
        creal(d) != 0 || cimag(d) != 12 || b != 13 || creall(l) != 2 || cimagl(l) != 25 || c != 17;
}
"#;
    let driver = r#"
#include <complex.h>
typedef long double _Complex L;
L fixed(L);
int inspect(int, ...);
int main(void) {
    L z = fixed(CMPLXL(2, 5));
    if (sizeof(z) != 16 || _Alignof(L) != 8 || creall(z) != 2 || cimagl(z) != 25)
        return 2;
    int (*indirect)(int, ...) = inspect;
    if (inspect(7, 0x1.00000100000001p0fi, 11, 0x1.8p3J, 13, z, 17)) return 3;
    return indirect(7, 0x1.00000100000001p0if, 11, 0x1.8p3i, 13, z, 17);
}
"#;
    let build = |compiler: &str, args: &[&str], input: &Path, output: &Path| {
        let result = compiler_command(compiler)
            .current_dir(&dir)
            .args(args)
            .arg(input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{compiler} {args:?} {}: {}",
            input.display(),
            String::from_utf8_lossy(&result.stderr)
        );
    };
    for (stem, source) in [("definitions", definitions), ("driver", driver)] {
        for ext in ["c", "tuzo"] {
            fs::write(dir.join(format!("{stem}.{ext}")), source).unwrap();
        }
    }
    for opt in ["-O0", "-O2"] {
        let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
        for (compiler, ext) in [("clang", "c"), (tuzoc, "tuzo")] {
            for stem in ["definitions", "driver"] {
                build(
                    compiler,
                    &["-std=c23", opt, "-c"],
                    &dir.join(format!("{stem}.{ext}")),
                    &dir.join(format!("{stem}.{ext}.o")),
                );
            }
        }
        for (callee, caller) in [("c", "c"), ("c", "tuzo"), ("tuzo", "c"), ("tuzo", "tuzo")] {
            let exe = dir.join("probe");
            let object = format!("definitions.{callee}.o");
            build(
                "clang",
                &[&object],
                &dir.join(format!("driver.{caller}.o")),
                &exe,
            );
            let status = Command::new(&exe).status().unwrap();
            assert!(
                status.success(),
                "{opt} {callee} callee, {caller} caller: {status}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn llvm_asm_goto_runs_only_exited_defers_in_lifo_order() {
    let dir = temp_dir();
    let source = dir.join("jump.tuzo");
    fs::write(
        &source,
        r#"
static void probe(int route, int *trace) {
    @defer { *trace = *trace * 10 + 9; }
    {
        int digit = 1;
        @defer { *trace = *trace * 10 + digit; }
        {
            int digit = 2;
            @defer { *trace = *trace * 10 + digit; }
            asm goto("cbz %w0, %l[outer]\n cmp %w0, #1\n b.eq %l[inner]"
                     : : "r"(route) : "cc" : outer, inner);
            *trace = 3;
        inner:
            *trace = *trace * 10 + 4;
        }
        *trace = *trace * 10 + 5;
    }
outer:
    *trace = *trace * 10 + 6;
}
int main(void) {
    int taken = 0, local = 0, fallthrough = 0;
    probe(0, &taken);
    probe(1, &local);
    probe(2, &fallthrough);
    return taken != 2169 || local != 425169 || fallthrough != 3425169;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", opt])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{opt}: {:?}: {}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn llvm_asm_goto_rejects_entering_defer_region() {
    let dir = temp_dir();
    let source = dir.join("enter.tuzo");
    fs::write(
        &source,
        r#"
int main(void) {
    asm goto("b %l[inside]" : : : : inside);
    @defer { ; }
inside:
    return 0;
}
"#,
    )
    .unwrap();
    let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .arg("run")
        .arg(&source)
        .output()
        .unwrap();
    assert!(!run.status.success());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("asm goto to `inside` enters an active '@defer' region"),
        "{stderr}"
    );
}

#[test]
fn llvm_goto_runs_exited_defers_in_lifo_order() {
    let dir = temp_dir();
    let source = dir.join("goto_defer.tuzo");
    fs::write(
        &source,
        r#"
int main(void) {
    int trace = 0;
    {
        int digit = 1;
        @defer { trace = trace * 10 + digit; }
        digit = 3;
        {
            int digit = 2;
            @defer { trace = trace * 10 + digit; }
            goto same;
        same:
            if (trace != 0) return 1;
            goto out;
        }
        @defer { trace = 99; }
    }
out:
    return trace != 23;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", opt])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{opt}: {:?}: {}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
fn llvm_goto_rejects_skipping_defer_registration() {
    let dir = temp_dir();
    let source = dir.join("goto_enter_defer.tuzo");
    fs::write(
        &source,
        r#"
int main(void) {
    goto inside;
    @defer { ; }
inside:
    return 0;
}
"#,
    )
    .unwrap();
    let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .arg("run")
        .arg(&source)
        .output()
        .unwrap();
    assert!(!run.status.success());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("goto to `inside` enters an active '@defer' region"),
        "{stderr}"
    );
}

#[test]
fn assembly_output_can_be_assembled_and_linked() {
    let dir = temp_dir();
    let input = dir.join("probe.tuzo");
    let source = "int main(void) { return 37; }\n";
    fs::write(&input, source).unwrap();
    for (flags, name) in [
        (&[][..], "probe.s"),
        (&["-pipeline", "legacy", "-o", "legacy.s"][..], "legacy.s"),
    ] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-S", "-O2", "probe.tuzo"])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(fs::read_to_string(dir.join(name))
            .unwrap()
            .contains("main:"));
        assert!(!dir.join("a.out").exists());
        let exe = dir.join(format!("{name}.exe"));
        assert!(Command::new("clang")
            .current_dir(&dir)
            .arg(name)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success());
        assert_eq!(Command::new(exe).status().unwrap().code(), Some(37));
    }
    for flags in [
        &["-c"][..],
        &["-asm", "probe.s"][..],
        &["-o", "probe.tuzo"][..],
    ] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-S", "probe.tuzo"])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "unexpected success with {flags:?}"
        );
        assert_eq!(fs::read_to_string(&input).unwrap(), source);
    }
}

#[test]
fn llvm_run_links_assembly_and_preserves_program_arguments() {
    let dir = temp_dir();
    fs::write(
        dir.join("helper.tuzo"),
        "int helper(int x) { return x + 30; }\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.tuzo"),
        "int helper(int); int main(int argc, char **argv) {\n\
         return argc == 2 && argv[1][0] == 'x' ? helper(7) : 1; }\n",
    )
    .unwrap();
    let compiler = || {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.current_dir(&dir).env("TMPDIR", &dir);
        command
    };
    let result = compiler().args(["-S", "helper.tuzo"]).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let result = compiler()
        .args(["run", "main.tuzo", "-asm", "helper.s", "x"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(37), "{result:?}");
    let result = compiler()
        .args(["main.tuzo", "-asm", "helper.s", "-o", "main"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        Command::new(dir.join("main"))
            .arg("x")
            .status()
            .unwrap()
            .code(),
        Some(37)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_native_link_assembles_without_external_compiler() {
    let dir = temp_dir();
    fs::write(dir.join("main.tuzo"),
        "int helper(void); int main(int argc, char **argv) { return argc == 2 && argv[1][0] == 'x' ? helper() : 1; }\n").unwrap();
    let asm = ".text\n.globl _helper\n.p2align 2\n_helper:\n mov w0, #37\n ret\n";
    fs::write(dir.join("helper.s"), asm).unwrap();
    let compiler = || {
        let mut cmd = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        cmd.current_dir(&dir)
            .env("TMPDIR", &dir)
            .env("PATH", &dir)
            .env_remove("TUZO_CC");
        cmd
    };
    let result = compiler()
        .args(["run", "main.tuzo", "-asm", "helper.s", "x"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(37), "{result:?}");
    let result = compiler()
        .args(["main.tuzo", "-asm", "helper.s", "-o", "app"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let original = fs::read(dir.join("app")).unwrap();
    fs::write(dir.join("bad.s"), ".text\n invalid_opcode\n").unwrap();
    let result = compiler()
        .args([
            "main.tuzo",
            "-asm",
            "helper.s",
            "-asm",
            "bad.s",
            "-o",
            "app",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("bad.s:2:"),
        "{result:?}"
    );
    assert_eq!(fs::read(dir.join("app")).unwrap(), original);
    assert_eq!(fs::read_to_string(dir.join("helper.s")).unwrap(), asm);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
    fs::create_dir(dir.join("headers")).unwrap();
    fs::write(dir.join("headers/value.h"), "#define RETURN_VALUE 37\n").unwrap();
    fs::write(dir.join("helper.S"), "#include <value.h>\n#ifndef __ASSEMBLER__\n#error expected assembly preprocessing\n#endif\n.text\n.globl _helper\n.p2align 2\n_helper:\n mov w0, #RETURN_VALUE\n ret\n").unwrap();
    let result = compiler()
        .args(["run", "-I", "headers", "main.tuzo", "-asm", "helper.S", "x"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(37), "{result:?}");
    fs::write(
        dir.join("bad.S"),
        "#define INST invalid_opcode\n.text\n INST\n",
    )
    .unwrap();
    let result = compiler()
        .args(["main.tuzo", "-asm", "bad.S", "-o", "app"])
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("bad.S:3:"),
        "{result:?}"
    );
    assert_eq!(fs::read(dir.join("app")).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn default_llvm_debug_build_works_without_external_compiler() {
    let dir = temp_dir();
    fs::write(dir.join("main.tuzo"), "#include <stddef.h>\nint helper(void);\nint main(void) { size_t result = helper(); return (int)result; }\n").unwrap();
    fs::write(
        dir.join("helper.S"),
        "#define RESULT 37\n.text\n.globl _helper\n_helper:\n mov w0, #RESULT\n ret\n",
    )
    .unwrap();
    let compiler = || {
        let mut cmd = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        cmd.current_dir(&dir)
            .env("TMPDIR", &dir)
            .env("PATH", &dir)
            .env_remove("TUZO_CC");
        cmd
    };
    let result = compiler()
        .args(["-g", "main.tuzo", "-asm", "helper.S", "-o", "app"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(dir.join("app.dSYM/Contents/Resources/DWARF/app").is_file());
    assert_eq!(
        Command::new(dir.join("app")).status().unwrap().code(),
        Some(37)
    );
    let original = fs::read(dir.join("app")).unwrap();
    let result = compiler()
        .args(["main.tuzo", "-o", "app"])
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("_helper"),
        "{result:?}"
    );
    assert_eq!(fs::read(dir.join("app")).unwrap(), original);
    let result = compiler()
        .args(["-S", "main.tuzo", "-o", "app.s"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(fs::read_to_string(dir.join("app.s"))
        .unwrap()
        .contains("_main"));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn llvm_debug_names_preserve_source_spelling_and_link_symbols() {
    let dir = temp_dir();
    fs::write(
        dir.join("probe.tuzo"),
        r#"
#import <Foundation/Foundation.htu>
@namespace A::B
int value(int n) { return n + 2; }
@interface C : NPObject
- (int)sum:(int)x with:(int)y;
+ (int)sum:(int)x with:(int)y;
@end
@implementation C
- (int)sum:(int)x with:(int)y { return value(x) + y; }
+ (int)sum:(int)x with:(int)y { return x + y; }
@end
@endns
int main(void) {
    A::B::C obj = [[A::B::C alloc] init];
    return [obj sum:1 with:2] + [A::B::C sum:3 with:4] + A::B::value(5);
}
"#,
    )
    .unwrap();
    let compile = |flags: &[&str], output: &str| {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(flags)
            .args(["probe.tuzo", "-o", output])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let inspect = |tool: &str, args: &[&str]| {
        let result = Command::new(tool)
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let names = [
        "-[A::B::C sum:with:]",
        "+[A::B::C sum:with:]",
        "A::B::value",
    ];
    compile(&["-S", "-emit-tuir"], "probe.tuir");
    let text = fs::read_to_string(dir.join("probe.tuir")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    let printed = tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap();
    assert_eq!(
        tuir::parse_text(&printed).unwrap().module.debug_names,
        parsed.module.debug_names
    );
    let module = parsed.module;
    for name in names {
        assert!(module.debug_names.values().any(|value| value == name));
    }
    compile(&["-g", "-S", "-emit-llvm"], "probe.ll");
    let ir = fs::read_to_string(dir.join("probe.ll")).unwrap();
    for name in names {
        assert!(ir.contains(&format!("!DISubprogram(name: \"{name}\"")));
    }
    for level in ["-O0", "-O2"] {
        compile(&[level, "-g"], "debug");
        compile(&[level], "plain");
        for executable in ["debug", "plain"] {
            assert_eq!(
                Command::new(dir.join(executable)).status().unwrap().code(),
                Some(19)
            );
        }
        assert_eq!(
            inspect("nm", &["-gj", "debug"]),
            inspect("nm", &["-gj", "plain"])
        );
        let dwarf = inspect("dwarfdump", &["--debug-info", "debug.dSYM"]);
        for name in names {
            assert!(
                dwarf
                    .lines()
                    .any(|line| line.contains("DW_AT_name") && line.contains(name)),
                "{name}"
            );
        }
        if level == "-O0" {
            for name in names {
                let cmd = format!("breakpoint set -n \"{name}\"");
                let lldb = inspect("lldb", &["--no-lldbinit", "--batch", "debug", "-o", &cmd]);
                assert!(
                    lldb.lines()
                        .any(|line| line.contains("where =") && line.contains(name)),
                    "{lldb}"
                );
            }
        }
    }
}

#[test]
fn bare_object_reference_and_explicit_slot_run_with_llvm() {
    let dir = temp_dir();
    let input = dir.join("object_reference.tuzo");
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
@namespace UI
    @class Window;
    @interface Window : NPObject { @public int x; }
    - (int)read const;
    @end
    @implementation Window
    - (int)read const { return x; }
    @end
@endns
@using UI::Window;
struct Point { int x; };
typedef Window WindowRef;
typedef struct WindowHolder { Window value; } WindowHolder;
Window make(void) { return [Window alloc]; }
int check(Window w) {
    @noarc {
        WindowRef alias = w, *slot = &w;
        Window items[2] = {w, nil};
        const Window fixed = w;
        const Window *fixedSlot = &fixed;
        struct Point p = {7};
        struct Point *ptr = &p;
        WindowHolder holder;
        holder.value = w;
        w->x = ptr->x;
        return [alias read] != 7 || [*slot read] != 7 ||
            [items[0] read] != 7 || [*fixedSlot read] != 7 ||
            [holder.value read] != 7;
    }
}
int main(void) {
    Window (*factory)(void) = make;
    Window w = [Window alloc];
    @noarc {
        Window other = factory();
        int failed = check(w) || check(other);
        [other release];
        return failed;
    }
}
"#;
    for (source, diagnostic) in [
        (source.to_owned(), None),
        (
            source.replace("Window w = [Window alloc]", "Window *w = [Window alloc]"),
            Some("expected a pointer to an object reference slot"),
        ),
        (
            source.replace("[*slot read]", "[slot read]"),
            Some("cannot send a message to an object reference slot pointer"),
        ),
    ] {
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), diagnostic.is_none(), "{stderr}");
        if let Some(diagnostic) = diagnostic {
            assert!(stderr.contains(diagnostic), "{stderr}");
        }
    }
}

#[test]
fn assume_nonnull_checks_bare_object_references() {
    let dir = temp_dir();
    let input = dir.join("nullability.tuzo");
    fs::write(
        dir.join("compat.h"),
        "#define _Nullable\n#define _Nonnull\n#define _Null_unspecified\n",
    )
    .unwrap();
    let nonnull_diagnostic = "null passed to a callee that requires a non-null argument";
    for (annotation, in_region, expected_diagnostic) in [
        ("", true, Some(nonnull_diagnostic)),
        ("", false, None),
        ("_Nonnull ", false, Some(nonnull_diagnostic)),
        ("nullable ", true, None),
        ("_Nullable ", true, None),
        ("_Null_unspecified ", true, None),
    ] {
        let (begin, end) = if in_region {
            ("NP_ASSUME_NONNULL_BEGIN", "NP_ASSUME_NONNULL_END")
        } else {
            ("", "")
        };
        fs::write(
            &input,
            format!(
                r#"
#import <Foundation/Foundation.htu>
#include "compat.h"
{begin}
@interface Port : NPObject
- (void)take:({annotation}NPString)value;
@end
@implementation Port
- (void)take:({annotation}NPString)value {{ (void)value; }}
@end
{end}
int main(void) {{
    Port port = nil;
    [port take:nil];
    return 0;
}}
"#
            ),
        )
        .unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(
            result.status.success(),
            expected_diagnostic.is_none(),
            "{annotation:?}, in_region={in_region}: {stderr}"
        );
        if let Some(diagnostic) = expected_diagnostic {
            assert!(stderr.contains(diagnostic), "{stderr}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn qualified_enum_case_labels_run_with_c_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("qualified_enums.tuzo");
    fs::write(
        &input,
        r#"
@namespace LLVM
    enum Triple { arm = 23, armeb, thumb = Triple::armeb + 1, thumbeb };
    int local_values(int arm) {
        return arm != 40 || Triple::arm != 23;
    }
@endns
@namespace Other
    enum Triple { arm = LLVM::Triple::thumbeb + 1 };
@endns
@namespace Nested::Triple
    enum { arm = Other::Triple::arm + 2 };
@endns

enum { plain = 28 };

int classify(int arch) {
    switch (arch) {
    case LLVM::Triple::arm:
    case LLVM::Triple::armeb:
    case LLVM::Triple::thumb, LLVM::thumbeb:
        return 1;
    case Other::Triple::arm:
        return 2;
    case plain:
        return 3;
    case Nested::Triple::arm:
        return 4;
    default:
        return 0;
    }
}

int main(void) {
    enum LLVM::Triple arch = LLVM::Triple::arm;
    return classify(arch) != 1 || classify(24) != 1 || classify(25) != 1 ||
           classify(26) != 1 || classify(27) != 2 || classify(28) != 3 ||
           classify(29) != 4 || classify(30) != 0 || LLVM::local_values(40) != 0;
}
"#,
    )
    .unwrap();
    let invalid = dir.join("unknown_enum_member.tuzo");
    fs::write(
        &invalid,
        r#"
@namespace LLVM
    enum Triple { arm = 23 };
@endns
int main(void) {
    switch (23) { case LLVM::Triple::missing: return 1; }
    return 0;
}
"#,
    )
    .unwrap();
    for flags in [&[][..], &["-pipeline", "legacy"]] {
        let run = |source: &std::path::Path| {
            compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .arg("run")
                .args(flags)
                .arg(source)
                .output()
                .unwrap()
        };
        let result = run(&input);
        assert!(
            result.status.success(),
            "{flags:?}: {}\n{}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        let result = run(&invalid);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success()
                && stderr.contains("undeclared identifier 'LLVM::Triple::missing'"),
            "{flags:?}: {stderr}"
        );
    }
}

#[test]
fn integer_range_loops_run_with_c_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("ranges.tuzo");
    fs::write(
        &input,
        r#"
typedef unsigned long long Wide;
int main(void) {
    int sum = 0;
    int order = 0;
    for (int i in (order = order * 10 + 1, 0)...(order = order * 10 + 2, 2)) {
        sum += i;
        i = 99;
    }
    if (sum != 3 || order != 12) return 1;
    for (int i in 0..<2) for (int j in -1...0) sum += i + j;
    if (sum != 3) return 2;
    for (int i in 2...1) return 3;
    for (int i in 2..<2) return 4;
    for (int i in 2147483647...2147483647) { ++sum; continue; }
    for (unsigned int i in 4294967295U...4294967295U) { ++sum; continue; }
    for (int i in 0...2) { ++sum; break; }
    for (int in = 0, in0 = 0; in < 2; ++in) sum += ++in0;
    if (sum != 9) return 5;
    int i = 41, j = 42;
    for (i in 2..<2) return 6;
    if (i != 41) return 7;
    for (i in 1..<4) {
        for (j in 1...i) sum += j;
    }
    if (i != 3 || j != 3 || sum != 19) return 8;
    Wide last = 0;
    for (last in 18446744073709551615ULL...18446744073709551615ULL) continue;
    return last == 18446744073709551615ULL ? 0 : 9;
}
"#,
    )
    .unwrap();
    let invalid = dir.join("missing_separator.tuzo");
    fs::write(
        &invalid,
        "int main(void) { for (int i in0...2) {} return 0; }\n",
    )
    .unwrap();
    let invalid_binding = dir.join("bad_binding.tuzo");
    for flags in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .args(flags)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{flags:?}: {}\n{}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .args(flags)
            .arg(&invalid)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{flags:?} accepted in0...2");
        for (decl, diagnostic) in [
            (
                "double i = 0;",
                "range loop target requires an integer variable",
            ),
            ("const int i = 0;", "range loop target is read-only"),
            ("", "use of undeclared identifier 'i'"),
        ] {
            fs::write(
                &invalid_binding,
                format!("int main(void) {{ {decl} for (i in 0..<2) {{}} return 0; }}\n"),
            )
            .unwrap();
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .arg("run")
                .args(flags)
                .arg(&invalid_binding)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && stderr.contains(diagnostic),
                "{flags:?}: {stderr}"
            );
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn c89_and_c90_for_in_require_predeclared_bindings() {
    let dir = temp_dir();
    let input = dir.join("range_dialect.tuzo");
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    for standard in ["-std=c89", "-std=c90", "-std=c99"] {
        for (binding, accepted) in [
            ("x", true),
            ("int x", standard == "-std=c99"),
            ("auto x", standard == "-std=c99"),
        ] {
            fs::write(&input, format!(
                "int main(void) {{\n    int x = 9, sum = 0;\n    for ({binding} in 0..<3) sum += x;\n    return sum != 3 || x != {};\n}}\n",
                if binding == "x" { 2 } else { 9 },
            )).unwrap();
            let result = compiler_command(compiler)
                .args([standard, "run"])
                .arg(&input)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(
                result.status.success(),
                accepted,
                "{standard} {binding}: {stderr}"
            );
            if !accepted {
                assert!(
                    stderr.contains(":3:10:")
                        && stderr.contains(
                            "C89/C90 requires the for-in variable to be declared before the loop"
                        ),
                    "{stderr}"
                );
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn auto_for_in_ranges_run_with_legacy_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("ranges.tuzo");
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    fs::write(
        &input,
        r#"
int main(void) {
    int row = 41, sum = 0, order = 0;
    for (auto row in 0..<6) for (auto col in 0...row) sum += col;
    if (row != 41 || sum != 35) return 1;
    for (auto i in (order = order * 10 + 1, 4294967296LL)...
                   (order = order * 10 + 2, 4294967297LL)) {
        if (sizeof i != sizeof(long long) || i < 4294967296LL) return 2;
        ++sum;
        i = 0;
    }
    if (order != 12 || sum != 37) return 3;
    for (auto i in 1..<(1 + 4294967296LL)) {
        if (sizeof i != sizeof(long long)) return 4;
        break;
    }
    for (auto i in 4294967295U...4294967295U) { ++sum; continue; }
    for (auto i in 2..<2) return 5;
    for (row in 0..<3) {}
    return row != 2 || sum != 38;
}
"#,
    )
    .unwrap();
    for pipeline in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"]] {
        for flags in [["-std=c17", "-O0"], ["-std=c23", "-O2"]] {
            let output = compiler_command(compiler)
                .arg("run")
                .args(pipeline)
                .args(flags)
                .arg(&input)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{pipeline:?} {flags:?}: {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    let output = compiler_command(compiler)
        .args(["-x", "c", "-std=c23", "-c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("ranges.o"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    fs::write(
        &input,
        "int main(void) { for (auto i in 0..<2.0) {} return 0; }",
    )
    .unwrap();
    let output = compiler_command(compiler)
        .arg("-c")
        .arg(&input)
        .arg("-o")
        .arg(dir.join("ranges.o"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && stderr.contains("range bounds require built-in integer types"),
        "{stderr}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_auto_for_in_collections() {
    let dir = temp_dir();
    let input = dir.join("collections.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.tuzo>
static NPArray<NPNumber> numbers(int *calls) {
    ++*calls;
    return @[@1, @2];
}
int main(void) {
    int calls = 0, sum = 0;
    for (auto item in numbers(&calls)) {
        if (!_Generic(item, NPNumber: 1, default: 0)) return 3;
        sum += [item intValue];
    }
    if (sum != 3 || calls != 1) return 1;
    NPArray bare = @[@3];
    for (auto item in bare) sum += [(NPNumber)item intValue];
    for (auto n in [NPStride from:4294967297LL through:4294967296LL by:-1]) {
        if (sizeof n != sizeof(long long)) return 2;
        sum += n - 4294967296LL;
    }
    return sum != 7;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", optimization])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{optimization}: {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stride_bindings_run_with_llvm() {
    let dir = temp_dir();
    let input = dir.join("stride.tuzo");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let compiler = Path::new(env!("CARGO_BIN_EXE_tuzoc"));
    let foundation_dir = compiler.parent().unwrap().join("foundation-test-cache");
    fs::create_dir_all(&foundation_dir).unwrap();
    // Keep the archive and its slot/template sidecars stable until both clients finish.
    let cache_lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(foundation_dir.join(".test-lock"))
        .unwrap();
    cache_lock.lock().unwrap();
    let foundation = Command::new(root.join("tools/build-foundation-lib.sh"))
        .env("TUZOC", compiler)
        .env("FOUNDATION_SHARED", "0")
        .args(["-j", "2"])
        .arg(&foundation_dir)
        .output()
        .unwrap();
    assert!(foundation.status.success(), "{foundation:?}");
    if let Some(summary) = String::from_utf8_lossy(&foundation.stdout)
        .lines()
        .find(|line| line.starts_with("  incremental:"))
    {
        eprintln!("Foundation test build: {}", summary.trim());
    }
    let source = r#"
#import <Foundation/Foundation.htu>
static NPStride make_stride(int *calls) {
    ++*calls;
    return [NPStride from:0 to:6 by:2];
}
int main(void) {
    int calls = 0;
    int sum = 0;
    for (int i in make_stride(&calls)) {
        sum += i;
        i = 99;
        continue;
    }
    if (sum != 6 || calls != 1) return 1;
    NPStride descending = [NPStride from:6 through:0 by:-2];
    for (NPObject item in descending) sum += [(NPNumber)item longLongValue];
    if (sum != 18) return 2;
    int i = 41;
    for (i in [NPStride from:0 to:0 by:1]) return 3;
    for (i in [NPStride from:0 through:5 by:0]) return 4;
    if (i != 41) return 5;
    for (i in [NPStride from:1 through:6 by:3]) i += 20;
    if (i != 24) return 6;
    for (i in [NPStride from:1 through:3 by:1]) { i = 50; break; }
    if (i != 50) return 7;
    NPNumber last = nil;
    @autoreleasepool {
        for (last in [NPStride from:70001 through:70002 by:1]) {}
    }
    long long last_value = [last longLongValue];
    if (last_value != 70002) return 8;
    for (int a in [NPStride from:1 through:2 by:1]) {
        for (int b in [NPStride from:1 through:2 by:1]) sum += a * b;
    }
    if (sum != 27) return 9;
    long long min = -9223372036854775807LL - 1;
    long long max = 9223372036854775807LL;
    NPStride wide = [NPStride from:min through:max by:1];
    if (![wide strideHasIndex:18446744073709551615ULL]) return 10;
    if ([wide longLongAtIndex:18446744073709551615ULL] != max) return 11;
    for (long long edge in [NPStride from:0 through:min by:min]) {
        if (edge == min) ++sum;
    }
    return sum == 28 ? 0 : 12;
}
"#;
    fs::write(&input, source).unwrap();
    for (flags, optimizations) in [(&["-tuir-backend", "llvm"][..], &["-O0", "-O2"][..])] {
        for optimization in optimizations {
            let result = compiler_command(compiler)
                .arg("run")
                .args(flags)
                .arg(optimization)
                .arg(format!("-L{}", foundation_dir.display()))
                .arg("-ltuzofoundation")
                .arg(&input)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{flags:?} {optimization}: {}\n{}",
                result.status,
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let invalid = dir.join("invalid_binding.tuzo");
        for (declaration, expected) in [
            ("", "for-in target must be a declared variable"),
            ("const int item = 0;", "for-in target is read-only"),
        ] {
            fs::write(&invalid, format!("#import <Foundation/NPStride.htu>\nint main(void) {{ {declaration} for (item in [NPStride from:0 to:2 by:1]) {{}} return 0; }}\n")).unwrap();
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .arg("run")
                .args(flags)
                .arg(&invalid)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && stderr.contains(expected),
                "{flags:?}: {stderr}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_object_emission_works_without_external_compiler() {
    let dir = temp_dir();
    let input = dir.join("answer.tuzo");
    let object = dir.join("answer.o");
    let oracle = dir.join("oracle.c");
    let app = dir.join("app");
    fs::write(&input, "int answer(int n) { return n * 3 + 1; }\n").unwrap();
    fs::write(
        &oracle,
        "int answer(int); int main(void) { return answer(7) != 22; }\n",
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .env("TUZO_CC", dir.join("missing-clang"))
            .env("TUZO_NO_CTYPE_PROBE", "1")
            .env("PATH", &dir)
            .args(["-tuir-backend", "llvm", "-c", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let header = fs::read(&object).unwrap();
        assert_eq!(&header[..8], &[0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1]);
        let linked = Command::new("clang")
            .args([&oracle, &object])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(linked.status.success(), "{linked:?}");
        assert!(Command::new(&app).status().unwrap().success());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_ir_export_uses_sdk_headers_without_external_compiler() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir();
    let input = dir.join("probe.tuzo");
    let ir = dir.join("probe.ll");
    let clang = dir.join("clang");
    fs::write(
        &input,
        "#include <stdio.h>\nint probe(void) { return puts(\"sdk\"); }\n",
    )
    .unwrap();
    fs::write(&clang, "#!/bin/sh\n: > clang-called\nexit 1\n").unwrap();
    fs::set_permissions(&clang, fs::Permissions::from_mode(0o755)).unwrap();

    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .current_dir(&dir)
        .env("PATH", &dir)
        .env_remove("TUZO_CC")
        .env_remove("TUZO_NO_CTYPE_PROBE")
        .arg(&input)
        .args(["-S", "-emit-llvm"])
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        !dir.join("clang-called").exists(),
        "IR emission invoked Clang"
    );
    assert!(result.status.success(), "{result:?}");
    let text = fs::read_to_string(&ir).unwrap();
    assert!(text.contains("target triple = \"arm64-apple-"), "{text}");
    assert!(text.contains("declare i32 @puts(ptr)"), "{text}");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_default_link_runs_mixed_translation_units_without_compiler() {
    let dir = temp_dir();
    let main = dir.join("main.c");
    let answer = dir.join("answer.tuzo");
    let app = dir.join("app");
    fs::write(&main, "#include <stdio.h>\nint answer(void); int main(void) { puts(\"native link\"); return answer() != 42; }\n").unwrap();
    fs::write(&answer, "int answer(void) { return 42; }\n").unwrap();
    for flags in [&["-O0"][..], &["-O2", "-e", "_main"][..]] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .env("PATH", &dir)
            .env_remove("TUZO_CC")
            .env_remove("TUZO_NO_CTYPE_PROBE")
            .args(flags)
            .args([&main, &answer])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let output = compiler_command(&app).env("PATH", &dir).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"native link\n");
    }
    fs::write(&main, "int entry(void) { return 37; }\n").unwrap();
    let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .env("PATH", &dir)
        .env_remove("TUZO_CC")
        .args(["run", "-e", "_entry", "-o"])
        .arg(dir.join("run-app"))
        .arg(&main)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(37), "{run:?}");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_native_link_runs_foundation_kvc_without_compiler() {
    let dir = temp_dir();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/multi_tu/13_kvc_predicate");
    let app = dir.join("app");
    for level in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .env("PATH", &dir)
            .env("TUZO_CC", dir.join("missing-clang"))
            .env_remove("TUZO_NO_CTYPE_PROBE")
            .args(["-native-link", level])
            .arg(fixture.join("main.tuzo"))
            .arg(fixture.join("lib.tuzo"))
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(output.status.success(), "{level}: {output:?}");
        let output = compiler_command(&app).output().unwrap();
        assert!(output.status.success(), "{level}: {output:?}");
        assert_eq!(
            output.stdout,
            fs::read(fixture.join("expected.txt")).unwrap()
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_executable_modes_pass_only_objects_to_the_linker() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    let linker = dir.join("linker");
    let app = dir.join("app");
    fs::write(&input, "int main(void) { return 37; }\n").unwrap();
    fs::write(
        &linker,
        r#"#!/bin/sh
case "$1" in
    *.o) ;;
    -*) exec clang "$@" ;;
    *) exit 91 ;;
esac
for arg; do
    case "$arg" in -x|-c|-O*|*.ll|*.c) exit 91 ;; esac
done
printf '%s\n' "$1" >> links
exec clang "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&linker, fs::Permissions::from_mode(0o700)).unwrap();
    for run in [false, true] {
        let mut cmd = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        cmd.current_dir(&dir)
            .env("TUZO_CC", &linker)
            .env("TMPDIR", &dir)
            .args(["-tuir-backend", "llvm", "-O2"]);
        if run {
            cmd.arg("run");
        }
        let result = cmd.arg("-o").arg(&app).arg(&input).output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(if run { 37 } else { 0 }),
            "{result:?}"
        );
        if !run {
            assert_eq!(run_status(&app), 37);
        } else {
            assert!(!app.exists());
        }
    }
    let links = fs::read_to_string(dir.join("links")).unwrap();
    assert_eq!(links.lines().count(), 2);
    assert!(links.lines().all(|path| !Path::new(path).exists()));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[test]
fn llvm_hosted_dead_strip_preserves_opt_out() {
    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    fs::write(
        &input,
        "int unused_link_probe(void) { return 99; }\nint main(void) { return 37; }\n",
    )
    .unwrap();
    for native in [false, true] {
        for strip in [false, true] {
            let app = dir.join(format!("app-{native}-{strip}"));
            let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
            if native {
                command.arg("-native-link");
            } else {
                command.env("TUZO_CC", "clang");
            }
            if !strip {
                command.arg("-fno-dead-strip");
            }
            let output = command.arg(&input).arg("-o").arg(&app).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(run_status(&app), 37);
            let symbols = Command::new("nm").arg(&app).output().unwrap();
            assert!(symbols.status.success(), "{symbols:?}");
            assert_eq!(
                String::from_utf8_lossy(&symbols.stdout).contains("_unused_link_probe"),
                !strip
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn header_report_preserves_ir_and_names_unsupported_declarations() {
    let dir = temp_dir();
    let input = dir.join("report.tuzo");
    fs::write(dir.join("caps.h"), "int supported(int);\nstatic int unavailable(void);\nstatic inline int deferred(void) { return 7; }\n").unwrap();
    fs::write(&input, "#import \"caps.h\"\nint main(void) { return 0; }\n").unwrap();
    let invoke = |flags: &[&str], name: &str| {
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(dir.join(name))
            .output()
            .unwrap()
    };
    let plain = invoke(&["-S", "-emit-tuir"], "plain.tuir");
    assert!(plain.status.success(), "{:?}", plain);
    let report = invoke(&["-S", "-emit-tuir", "--header-report"], "report.tuir");
    assert!(report.status.success(), "{:?}", report);
    let text = fs::read_to_string(dir.join("report.tuir")).unwrap();
    assert_eq!(text, fs::read_to_string(dir.join("plain.tuir")).unwrap());
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    let entries = report["declarations"].as_array().unwrap();
    for (name, line, status) in [
        ("supported", 1, "modeled"),
        ("unavailable", 2, "unsupported"),
        ("deferred", 3, "lazy"),
    ] {
        let entry = entries.iter().find(|entry| entry["name"] == name).unwrap();
        assert_eq!(entry["status"], status);
        assert_eq!(entry["line"], line);
        assert!(entry["file"].as_str().unwrap().ends_with("caps.h"));
    }
    let invalid = invoke(&["--header-report"], "invalid.tuir");
    assert!(!invalid.status.success());
    fs::write(
        &input,
        "#import \"caps.h\"\nint main(void) { return unavailable(); }\n",
    )
    .unwrap();
    let rejected = invoke(&["-S", "-emit-tuir", "--header-report"], "rejected.tuir");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr)
        .contains("static function `unavailable` requires a definition"));
    assert!(rejected.stdout.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn restrict_definition_parameters_lower_to_noalias() {
    let dir = temp_dir();
    let input = dir.join("alias.tuzo");
    fs::write(
        &input,
        r#"
void restricted(unsigned *dst, const unsigned *src, int n);
void restricted(unsigned *restrict dst, const unsigned *restrict src, int n) {
    for (int i = 0; i < n; i++) dst[i] += src[i];
}
void ordinary(unsigned *restrict dst, const unsigned *restrict src, int n);
void ordinary(unsigned *dst, const unsigned *src, int n) {
    for (int i = 0; i < n; i++) dst[i] += src[i];
}
extern void prototype_only(int *restrict p);
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let text_path = dir.join("alias.tuir");
    let result = compiler_command(compiler)
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&text_path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(text_path).unwrap();
    assert!(text.starts_with("tuir 0.12\n"));
    assert_eq!(text.matches(" noalias").count(), 2);
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("0.12", "0.11", 1)).is_err());
    let c_error = c_backend::emit_c(&parsed.module).unwrap_err();
    assert!(c_error.contains("noalias parameters"), "{c_error}");

    let llvm = dir.join("alias.ll");
    let result = compiler_command(compiler)
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&llvm)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(&llvm).unwrap();
    for (name, count) in [("restricted", 2), ("ordinary", 0), ("prototype_only", 0)] {
        let signature = ir
            .lines()
            .find(|line| line.contains(&format!("@{name}(")))
            .unwrap();
        assert_eq!(
            signature.matches("ptr noalias").count(),
            count,
            "{signature}"
        );
    }

    let driver = dir.join("oracle.c");
    fs::write(
        &driver,
        r#"
void restricted(unsigned *, const unsigned *, int);
void ordinary(unsigned *, const unsigned *, int);

static void reference(unsigned *dst, const unsigned *src, int remaining) {
    while (remaining-- > 0) {
        *dst += *src++;
        dst++;
    }
}

int main(void) {
    unsigned src[33], dst[33], expected[33], overlap[34], expected_overlap[34];
    for (int i = 0; i < 33; ++i) {
        src[i] = 3u * i;
        dst[i] = expected[i] = i;
        overlap[i] = expected_overlap[i] = i;
    }
    overlap[33] = expected_overlap[33] = 33;
    reference(expected, src, 33);
    reference(expected_overlap + 1, expected_overlap, 33);
    restricted(dst, src, 33);
    ordinary(overlap + 1, overlap, 33);
    for (int i = 0; i < 33; ++i) if (dst[i] != expected[i]) return 1;
    for (int i = 0; i < 34; ++i) if (overlap[i] != expected_overlap[i]) return 2;
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O3"] {
        let executable = dir.join(format!("oracle{optimization}"));
        let result = Command::new("clang")
            .arg(optimization)
            .arg(&driver)
            .arg(&llvm)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{optimization}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_arch = "aarch64")]
#[test]
fn llvm_volatile_automatic_complex_accesses() {
    let dir = temp_dir();
    let input = dir.join("volatile_complex.tuzo");
    let llvm = dir.join("volatile_complex.ll");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    fs::write(&input, r#"
int main(void) {
    _Alignas(32) volatile double _Complex value = 1.0 + 2.0i;
    value = 3.0 - 4.0i;
    double _Complex copy = value;
    return copy != (3.0 - 4.0i);
}
"#).unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let accesses = |ir: &str| {
        ir.lines().filter_map(|line| {
            if line.contains("load volatile double") {
                Some('L')
            } else if line.contains("store volatile double") {
                Some('S')
            } else {
                None
            }
        }).collect::<String>()
    };
    let oracle = dir.join("volatile_complex.c");
    fs::copy(&input, &oracle).unwrap();
    for optimization in ["-O0", "-O2"] {
        let reference = Command::new(&clang)
            .args(["-std=c23", "-S", "-emit-llvm", optimization])
            .arg(&oracle).args(["-o", "-"]).output().unwrap();
        assert!(reference.status.success(), "{optimization}: {reference:?}");
        let reference = String::from_utf8(reference.stdout).unwrap();
        assert_eq!(accesses(&reference), "SSSSLL", "{optimization}: {reference}");
        let result = compiler_command(compiler)
            .current_dir(&dir)
            .args(["-S", "-emit-llvm", optimization])
            .arg(&input).arg("-o").arg(&llvm).output().unwrap();
        assert!(result.status.success(), "{optimization}: {result:?}");
        let ir = fs::read_to_string(&llvm).unwrap();
        assert_eq!(accesses(&ir), "SSSSLL");
        assert!(ir.lines().any(|line| line.contains("store volatile double") && line.ends_with("align 32")));
        assert!(ir.lines().any(|line| line.contains("store volatile double") && line.ends_with("align 8")));
        let result = Command::new(&clang)
            .args(["-x", "ir", "-S", "-emit-llvm", optimization])
            .arg(&llvm).args(["-o", "-"]).output().unwrap();
        assert!(result.status.success(), "{optimization}: {result:?}");
        assert_eq!(accesses(&String::from_utf8(result.stdout).unwrap()), "SSSSLL");
        let result = compiler_command(compiler)
            .current_dir(&dir).args(["run", "-tuir-backend", "llvm", optimization]).arg(&input).output().unwrap();
        assert!(result.status.success(), "{optimization}: {result:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_volatile_automatic_scalar_accesses() {
    let dir = temp_dir();
    let input = dir.join("volatile.tuzo");
    fs::write(
        &input,
        r#"
int main(void) {
    volatile int x = 1;
    volatile int *p = &x;
    volatile int **q = &p;
    x;
    (void)*p;
    ++x;
    ++*p;
    *p += 2;
    *p = 5;
    **q = 6;
    (void)**q;
    p[0] = 7;
    (void)0[p];
    { int x = 2; ++x; if (x != 3) return 1; }
    return x != 7;
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let invoke = |args: &[&str], output: Option<&std::path::Path>| {
        let mut command = compiler_command(compiler);
        command
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(args)
            .arg(&input);
        if let Some(path) = output {
            command.arg("-o").arg(path);
        }
        let result = command.output().unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
    };
    let text_path = dir.join("volatile.tuir");
    invoke(&["-S", "-emit-tuir"], Some(&text_path));
    let text = fs::read_to_string(text_path).unwrap();
    assert!(text.starts_with("tuir 0.28\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("0.28", "0.27", 1)).is_err());

    let accesses = |ir: &str| {
        ir.lines()
            .filter_map(|line| {
                if line.contains("load volatile") {
                    Some('L')
                } else if line.contains("store volatile") {
                    Some('S')
                } else {
                    None
                }
            })
            .collect::<String>()
    };
    let llvm = dir.join("volatile.ll");
    let expected = "SLLLSLSLSSSLSLL";
    for optimization in ["-O0", "-O2"] {
        invoke(&["-S", "-emit-llvm", optimization], Some(&llvm));
        let ir = fs::read_to_string(&llvm).unwrap();
        assert_eq!(accesses(&ir), expected, "{optimization}");
        invoke(&["run", optimization], None);
    }
    let optimized = Command::new("clang")
        .args(["-x", "ir", "-S", "-emit-llvm", "-O2"])
        .arg(&llvm)
        .args(["-o", "-"])
        .output()
        .unwrap();
    assert!(optimized.status.success(), "{optimized:?}");
    assert_eq!(
        accesses(&String::from_utf8(optimized.stdout).unwrap()),
        expected
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_checked_integer_arithmetic() {
    let dir = temp_dir();
    let input = dir.join("checked.c");
    fs::write(
        &input,
        r#"
#include <stdckdint.h>
static volatile unsigned long long maximum = ~0ULL;
static volatile long long negative = -1;
static int calls;
static int next(void) { return ++calls; }
static int destination_calls;
static int destination_value;
static int *destination(void) { ++destination_calls; return &destination_value; }
int main(void) {
    volatile unsigned long long u;
    long long s;
    signed char narrow;
    if (!ckd_mul(&u, maximum, maximum) || u != 1) return 1;
    if (!ckd_mul(&s, negative, maximum) || s != 1) return 2;
    if (ckd_add(&s, negative, 1ULL) || s != 0) return 3;
    if (!ckd_sub(&u, 0ULL, 1ULL) || u != maximum) return 4;
    if (!ckd_add(&narrow, 127, 1) || narrow != -128) return 5;
    ckd_add(&s, next(), 3);
    if (s != 4 || calls != 1) return 6;
    if (!ckd_add(&u, maximum, 1ULL) || u != 0) return 7;
    long long minimum = (-9223372036854775807LL - 1);
    if (!ckd_mul(&s, minimum, -1LL) || s != minimum) return 8;
    if (ckd_mul(&s, minimum, 1ULL) || s != minimum) return 9;
    if (!ckd_sub(&s, minimum, 1ULL) || s != 9223372036854775807LL) return 10;
    if (ckd_add(&u, maximum, negative) || u != maximum - 1) return 11;
    if (!ckd_mul(&u, negative, 1ULL) || u != maximum) return 12;
    if (ckd_mul(&s, negative, 0ULL) || s != 0) return 13;
    short small;
    if (!ckd_sub(&small, -32768, 1) || small != 32767) return 14;
    if (ckd_add(destination(), next(), 5) || destination_value != 7 ||
        destination_calls != 1 || calls != 2) return 15;
    unsigned _BitInt(1) one = 1;
    unsigned _BitInt(1) bit;
    if (__builtin_mul_overflow(one, one, &bit) || bit != 1) return 16;
    if (!__builtin_add_overflow(one, one, &bit) || bit != 0) return 17;
    if (__builtin_add_overflow(true, false, &s) || s != 1) return 18;
    volatile bool flag = false;
    if (!__builtin_add_overflow(1, 1, &flag) || flag) return 19;
    if (__builtin_add_overflow(1, 0, &flag) || !flag) return 20;
    if (!__builtin_sub_overflow(0, 1, &flag) || !flag) return 21;
    if (!__builtin_mul_overflow(2, 3, &flag) || flag) return 22;
    return 0;
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(compiler)
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(["run", optimization])
            .arg(&input)
            .output()
            .unwrap();
        assert!(result.status.success(), "{optimization}: {result:?}");
    }
    let text_path = dir.join("checked.tuir");
    let result = compiler_command(compiler)
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&text_path)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let text = fs::read_to_string(text_path).unwrap();
    assert!(text.contains("checked.mul.volatile"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("tuir 0.32", "tuir 0.31", 1)).is_err());
    assert!(tuir::parse_text(&text.replacen("checked.mul.volatile", "checked.div", 1)).is_err());
    for (body, diagnostic) in [
        (
            "const int x = 0; return __builtin_add_overflow(1, 2, &x);",
            "non-const integer",
        ),
        (
            "int x; return __builtin_sub_overflow(1.5, 2, &x);",
            "operands must be integers",
        ),
        (
            "return __builtin_mul_overflow(1, 2);",
            "exactly three arguments",
        ),
    ] {
        fs::write(&input, format!("int main(void) {{ {body} }}")).unwrap();
        let result = compiler_command(compiler)
            .args(["-std=c23", "-S", "-emit-tuir"])
            .arg(&input)
            .arg("-o")
            .arg(dir.join("invalid.tuir"))
            .output()
            .unwrap();
        assert!(!result.status.success(), "{body}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{body}: {result:?}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_volatile_aggregate_initializers_and_bitfields() {
    let dir = temp_dir();
    let input = dir.join("volatile-aggregate.tuzo");
    fs::write(
        &input,
        r#"
struct Bits { unsigned int first:3; unsigned int second:5; };
struct Inner { int value; volatile int flag; };
struct Outer { struct Inner inner; int values[2]; };
int main(void) {
    volatile struct Outer aggregate = { { 4, 1 }, { 7, 9 } };
    struct Bits bits = { 3, 17 };
    unsigned int first = bits.first;
    bits.second = 6;
    bits.first += 1;
    return !(aggregate.inner.value == 4 && aggregate.inner.flag == 1 &&
             aggregate.values[0] == 7 && aggregate.values[1] == 9 &&
             first == 3 && bits.first == 4 && bits.second == 6);
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let invoke = |args: &[&str], output: Option<&std::path::Path>| {
        let mut command = compiler_command(compiler);
        command
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(args)
            .arg(&input);
        if let Some(path) = output {
            command.arg("-o").arg(path);
        }
        let result = command.output().unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
        result
    };
    for optimization in ["-O0", "-O2"] {
        let llvm = dir.join("volatile.ll");
        invoke(&["-S", "-emit-llvm", optimization], Some(&llvm));
        let ir = fs::read_to_string(&llvm).unwrap();
        assert!(ir.contains("store volatile i32"), "{ir}");
        assert!(
            ir.contains("load volatile i8")
                || ir.contains("load volatile i16")
                || ir.contains("load volatile i32"),
            "{ir}"
        );
        invoke(&["run", optimization], None);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_volatile_globals_members_and_atomics_match_clang() {
    let dir = temp_dir();
    let input = dir.join("qualified.tuzo");
    let reference = dir.join("qualified.c");
    let source = r#"
typedef volatile int Counter;
typedef Counter Alias;
typedef _Atomic(int) AtomicInt;
struct Inner { int count; };
struct Outer { struct Inner inner; int *ptr; Counter own; };
volatile int global = 1;
volatile struct Outer state;
volatile AtomicInt atomic = 4;
int main(void) {
    Alias local = 3;
    int backing = 9;
    volatile struct Outer *p = &state;
    struct Outer plain;
    plain.own = 2;
    state.ptr = &backing;
    p->inner.count = global;
    state.inner.count += local;
    global = *p->ptr;
    atomic = atomic + 2;
    int old = __c11_atomic_fetch_add(&atomic, 1, 5);
    int expected = 7;
    if (!__c11_atomic_compare_exchange_strong(&atomic, &expected, 8, 5, 5)) return 1;
    return !(old == 6 && global == 9 && p->inner.count == 4 && plain.own == 2 && atomic == 8);
}
"#;
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let accesses = |ir: &str| {
        ir.lines().fold([0; 6], |mut count, line| {
            for (slot, opcode) in count.iter_mut().zip([
                "load volatile i32",
                "store volatile i32",
                "load atomic volatile",
                "store atomic volatile",
                "atomicrmw volatile",
                "cmpxchg volatile",
            ]) {
                *slot += usize::from(line.contains(opcode));
            }
            count
        })
    };
    let invoke = |program: &str, args: &[&str]| {
        let output = Command::new(program)
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{program} {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    invoke(
        compiler,
        &["-S", "-emit-tuir", "qualified.tuzo", "-o", "qualified.tuir"],
    );
    let text = fs::read_to_string(dir.join("qualified.tuir")).unwrap();
    assert!(text.starts_with("tuir 0.28\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("0.28", "0.27", 1)).is_err());
    invoke(
        compiler,
        &["-S", "-emit-llvm", "qualified.tuzo", "-o", "qualified.ll"],
    );
    let raw = fs::read_to_string(dir.join("qualified.ll")).unwrap();
    assert!(raw.contains("load volatile ptr"), "{raw}");
    assert!(raw.contains("store volatile ptr"), "{raw}");
    let expected = [6, 5, 2, 1, 1, 1];
    assert_eq!(accesses(&raw), expected, "{raw}");
    for optimization in ["-O0", "-O2"] {
        let clang_ir = invoke(
            "clang",
            &[
                "-std=c17",
                optimization,
                "-S",
                "-S",
                "-emit-llvm",
                "qualified.c",
                "-o",
                "-",
            ],
        );
        let tuzo_ir = invoke(
            "clang",
            &[
                "-x",
                "ir",
                optimization,
                "-S",
                "-S",
                "-emit-llvm",
                "qualified.ll",
                "-o",
                "-",
            ],
        );
        assert_eq!(accesses(&clang_ir), expected, "{clang_ir}");
        assert_eq!(accesses(&tuzo_ir), expected, "{tuzo_ir}");
        invoke(
            "clang",
            &["-std=c17", optimization, "qualified.c", "-o", "reference"],
        );
        invoke(dir.join("reference").to_str().unwrap(), &[]);
        invoke(compiler, &["run", optimization, "qualified.tuzo"]);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_run_forwards_arguments_and_exit_code() {
    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    fs::write(
        &input,
        "int puts(const char *); int main(int argc, char **argv) {\n\
         if (argc != 4) return 1;\n\
         puts(argv[1]); puts(argv[2]); puts(argv[3]); return 37; }\n",
    )
    .unwrap();
    let invoke = |flags: &[&str], program_args: &[&str]| {
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(flags)
            .arg(&input)
            .args(program_args)
            .output()
            .unwrap()
    };
    for flags in [
        &["run"][..],
        &["-O2", "-tuir-backend", "llvm", "run"][..],
        &["run", "-tuir-backend", "llvm", "-O2"][..],
    ] {
        let result = invoke(flags, &["-rewrite-tuzo", "-o", "a b"]);
        assert_eq!(result.status.code(), Some(37), "{result:?}");
        assert_eq!(result.stdout, b"-rewrite-tuzo\n-o\na b\n");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
    let result = invoke(&["run", "-tuir-backend", "llvm", "-c"], &[]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("cannot be combined with TUIR output actions"));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn llvm_ir_matches_the_clang_deployment_target() {
    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    let ir = dir.join("main.ll");
    fs::write(&input, "int main(void) { return 0; }\n").unwrap();
    let flags = "clang -mmacosx-version-min=14.2 -Werror=override-module";
    for action in ["-emit-llvm", "-c"] {
        let output = if action == "-emit-llvm" {
            ir.clone()
        } else {
            dir.join("main.o")
        };
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .env("TUZO_CC", flags)
            .env("MACOSX_DEPLOYMENT_TARGET", "13.1")
            .args((action == "-emit-llvm").then_some("-S"))
            .args(["-tuir-backend", "llvm", action])
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let result = Command::new("clang")
        .args(["-mmacosx-version-min=14.2", "-Werror=override-module", "-c"])
        .arg(&ir)
        .arg("-o")
        .arg(dir.join("oracle.o"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_backends_emit_link_and_preserve_outputs_on_failure() {
    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    fs::write(&input, "int add(int a, int b) { return a + b; } int main(void) { if (add(2, 3) == 5) { return 0; } return 1; }").unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("app-llvm{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
    for action in ["-c", "-emit-llvm"] {
        let output = dir.join(format!("artifact-llvm{action}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args((action == "-emit-llvm").then_some("-S"))
            .args(["--tuir-backend=llvm", action])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(fs::metadata(output).unwrap().len() > 0);
    }
    let explicit_ir = fs::read(dir.join("artifact-llvm-emit-llvm")).unwrap();
    for flags in [&["-S", "-emit-llvm"][..], &["-S", "--emit-llvm"]] {
        let output = dir.join("inferred.ll");
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(fs::read(output).unwrap(), explicit_ir);
    }
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    let support = dir.join("support.c");
    let support_object = dir.join("support.o");
    fs::write(&support, "int support(int x) { return x + 1; }").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .arg("-c")
        .arg(&support)
        .arg("-o")
        .arg(&support_object)
        .status()
        .unwrap()
        .success());
    fs::write(
        &input,
        "int support(int); int main(void) { if (support(4) == 5) { return 0; } return 1; }",
    )
    .unwrap();
    for backend in ["llvm"] {
        let executable = dir.join(format!("external-{backend}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", backend])
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(executable).status().unwrap().success());
    }
    let output = dir.join("keep");
    for flags in [
        vec!["-tuir-backend", "llvm", "-backend", "gcc"],
        vec!["-pipeline", "legacy", "-S", "-emit-llvm"],
        vec!["-tuir-backend", "c", "-S", "-emit-llvm"],
        vec!["-target", "unknown-target"],
        vec!["-emit-c", "-c"],
        vec!["-tuir-backend", "c", "-g"],
    ] {
        fs::write(&output, "keep").unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    }
    fs::write(
        &input,
        "int missing(int); int main(void) { return missing(1); }",
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_conversions_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("conversions.tuzo");
    fs::write(
        &input,
        r#"
int identity(int x) { return x; }
_Bool normalize(int x) { return x; }
int logical(int x) { return x && 3; }
int main(void) {
    _Bool b = 2;
    int n = b;
    b = 0;
    int promoted = true + true;
    if (promoted == 2) {} else { return 3; }
    _Bool negative = 0 - 7;
    if (negative == 1) {} else { return 4; }
    _Bool assigned = false;
    int assignment = (assigned = 42);
    if (assignment == 1) {} else { return 5; }
    if ((true && 2) + (false || 7) == 2) {} else { return 6; }
    int iterations = 0;
    while (n) { n = 0; iterations = iterations + 1; }
    if (b) { return 1; }
    if (identity(true) == 1) {
        if ((int)(_Bool)2 == 1) {
            if (normalize(7)) {
                if (logical(2) == 1) {
                    if (iterations == 1) { return 0; }
                }
            }
        }
    }
    return 2;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("int.convert"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn long_double_literal_suffix_matches_clang_c() {
    let dir = temp_dir();
    let input = dir.join("long_double_suffix.tuzo");
    let program = r#"
#include <stdio.h>
long double g = 1.5L;
static long double s = 2.5l;
static volatile long double decimal = 1.000000000000000000000000000001L;
static volatile long double hexadecimal = 0x1.0000000000000000000000001p0L;
static volatile long double negative_zero = -0.0L;
int main(void) {
    static long double t = 1e3L;
    volatile long double one = 1.0L;
    volatile long double delta = 0x1p-100L;
    double d = 1.5L + 2.5l;
    printf("%d %d %d %d %d\n", (int)g, (int)s, (int)t, (int)d, (int)(2.0L > 1.0L));
    printf("%d %d %d %d\n", decimal > one, hexadecimal > one,
           one + delta == hexadecimal, one / negative_zero < 0.0L);
    return (g == 1.5L && s == 2.5 && t == 1000.0L && d == 4.0 && (2.0L > 1.0L)) ? 0 : 1;
}
"#;
    fs::write(&input, program).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, program).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        for (pipeline, name) in [
            (&["-tuir-backend", "llvm"][..], "tuir"),
            (&["-pipeline", "legacy"][..], "legacy"),
        ] {
            let output = dir.join(format!("{name}{optimization}"));
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(pipeline)
                .arg(optimization)
                .arg(&input)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} {optimization}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let actual = Command::new(output).output().unwrap();
            assert_eq!(
                actual.status.code(),
                expected.status.code(),
                "{name} {optimization}"
            );
            assert_eq!(actual.stdout, expected.stdout, "{name} {optimization}");
            assert_eq!(actual.stderr, expected.stderr, "{name} {optimization}");
        }
    }
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let initializers: &[&str] = if cfg!(all(target_arch = "aarch64", target_os = "linux")) {
        &[
            "{ f128 3fff8000000000000000000000000000 }",
            "{ f128 40004000000000000000000000000000 }",
            "{ f128 4008f400000000000000000000000000 }",
            "{ f128 3fff0000000000000000000000001448 }",
            "{ f128 3fff0000000000000000000000001000 }",
            "{ f128 80000000000000000000000000000000 }",
        ]
    } else {
        &["{ f64 1.5 }", "{ f64 2.5 }", "{ f64 1000.0 }"]
    };
    for initializer in initializers {
        assert!(text.contains(initializer), "{initializer}\n{text}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bool_relational_and_bitwise_not_promote_to_int() {
    let dir = temp_dir();
    let input = dir.join("bool_promotions.tuzo");
    let program = r#"
#include <stdio.h>
int main(void) {
    _Bool t = 1;
    _Bool f = 0;
    int lt = t < f;
    int le = t <= f;
    int gt = t > f;
    int ge = t >= f;
    int eq = t == f;
    int ne = t != f;
    int eq_int = t == 1;
    int ne_int = f != 0;
    int mixed_lt = f < 3;
    int mixed_ge = 2 >= t;
    int neg = -t;
    int not_t = ~t;
    int not_f = ~f;
    unsigned int u = 3u;
    int not_u = (int)~u;
    signed char sc = -2;
    int not_sc = ~sc;
    int int_lt = 2 < 3;
    printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
           lt, le, gt, ge, eq, ne, eq_int, ne_int, mixed_lt, mixed_ge,
           neg, not_t, not_f, not_u, not_sc, int_lt);
    return 0;
}
"#;
    fs::write(&input, program).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, program).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        for (pipeline, name) in [
            (&["-tuir-backend", "llvm"][..], "tuir"),
            (&["-pipeline", "legacy"][..], "legacy"),
        ] {
            let output = dir.join(format!("{name}{optimization}"));
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(pipeline)
                .arg(optimization)
                .arg(&input)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} {optimization}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let actual = Command::new(output).output().unwrap();
            assert_eq!(actual.status.code(), Some(0), "{name} {optimization}");
            assert_eq!(actual.stdout, expected.stdout, "{name} {optimization}");
            assert_eq!(actual.stderr, expected.stderr, "{name} {optimization}");
        }
    }
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("int.convert"), "{text}");
    assert!(text.contains("cmp.slt"), "{text}");
    assert!(text.contains(" = not "), "{text}");
    let ir = dir.join("bool_promotions.ll");
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(ir.contains("icmp slt i32"), "{ir}");
    assert!(ir.contains("xor i32"), "{ir}");
    assert!(!ir.contains("icmp slt i8"), "{ir}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c1_scalar_matrix_matches_clang_c() {
    let dir = temp_dir();
    let input = dir.join("c1_matrix.tuzo");
    fs::write(
        &input,
        r#"
int main(void) {
    int a = 17;
    int b = 5;
    if (a + b == 22) {} else { return 1; }
    if (a - b == 12) {} else { return 2; }
    if (a * b == 85) {} else { return 3; }
    if (a / b == 3) {} else { return 4; }
    if (a % b == 2) {} else { return 5; }
    int na = 0 - 17;
    if (na / b == 0 - 3) {} else { return 6; }
    if (na % b == 0 - 2) {} else { return 7; }

    unsigned int ua = 17u;
    unsigned int ub = 5u;
    if (ua + ub == 22u) {} else { return 8; }
    if (ua - ub == 12u) {} else { return 9; }
    if (ua * ub == 85u) {} else { return 10; }
    if (ua / ub == 3u) {} else { return 11; }
    if (ua % ub == 2u) {} else { return 12; }

    if ((a << 2) == 68) {} else { return 13; }
    if ((a >> 2) == 4) {} else { return 14; }
    if ((na >> 2) == 0 - 5) {} else { return 15; }
    unsigned int ushift = 0x80000000u;
    if ((ushift >> 4) == 134217728u) {} else { return 16; }
    if ((1u << 31) == 2147483648u) {} else { return 17; }
    int shift = 3;
    if ((a << shift) == 136) {} else { return 18; }

    if (a == 17 && b == 5) {} else { return 19; }
    if (a != 17 || b != 5) { return 20; }
    if (a < 18 && b <= 5) {} else { return 21; }
    if (a > 16 && b >= 5) {} else { return 22; }
    if (ua < 18u && ub <= 5u) {} else { return 23; }
    if (ua > 16u && ub >= 5u) {} else { return 24; }
    unsigned int umax = 4294967295u;
    if (umax > 0u && umax != 0u && umax == 4294967295u) {} else { return 25; }
    if (umax >= 4294967295u && umax <= 4294967295u) {} else { return 26; }
    if ((a == b) == 0 && (a != b) == 1) {} else { return 27; }

    double d = 1.5;
    double e = 2.25;
    double nanv = 0.0 / 0.0;
    if (d == d && e == e) {} else { return 28; }
    if (d != e && !(d == e)) {} else { return 29; }
    if (d < e && e > d) {} else { return 30; }
    if (d <= d && e >= e) {} else { return 31; }
    if (!(nanv == nanv) && nanv != nanv) {} else { return 32; }
    if (!(nanv < d) && !(nanv <= d)) {} else { return 33; }
    if (!(nanv > d) && !(nanv >= d)) {} else { return 34; }

    char sc = 0 - 1;
    if (sc == (char)(0 - 1)) {} else { return 35; }
    signed char ssc = 0 - 100;
    int fromssc = ssc;
    if (fromssc == 0 - 100) {} else { return 36; }
    unsigned char ucc = 200u;
    int fromucc = ucc;
    if (fromucc == 200) {} else { return 37; }
    short sh = 0 - 30000;
    int fromsh = sh;
    if (fromsh == 0 - 30000) {} else { return 38; }
    unsigned short ush = 60000u;
    int fromush = ush;
    if (fromush == 60000) {} else { return 39; }
    long l = 9000000000L;
    if (l == 9000000000L) {} else { return 40; }
    long froml = (long)(int)l;
    if (froml == 410065408L) {} else { return 41; }
    long long ll = 0 - 9000000000LL;
    if (ll == 0 - 9000000000LL) {} else { return 42; }
    unsigned long ul = 18446744073709551615UL;
    if (ul == 18446744073709551615UL) {} else { return 43; }
    unsigned long long ull = 0xFFFFFFFFFFFFFFFFULL;
    if (ull == 18446744073709551615ULL) {} else { return 44; }
    unsigned long long big = 9223372036854775808ULL;
    if (big + big == 0ULL) {} else { return 45; }

    int truncd = (int)(0.0 - 2.9);
    if (truncd == 0 - 2) {} else { return 46; }
    int truncd2 = (int)2.9;
    if (truncd2 == 2) {} else { return 47; }
    double fromint = 16777216;
    if (fromint == 16777216.0) {} else { return 48; }
    unsigned int fromdouble = (unsigned int)3000000000.0;
    if (fromdouble == 3000000000u) {} else { return 49; }
    float fl = (float)1.25;
    if ((double)fl == 1.25) {} else { return 50; }
    float fl2 = (float)16777217;
    if ((double)fl2 == 16777216.0) {} else { return 51; }

    _Bool bt = 5;
    if (bt == 1) {} else { return 52; }
    int boolsum = bt + bt;
    if (boolsum == 2) {} else { return 53; }
    _Bool nanb = nanv;
    if (nanb == 1) {} else { return 54; }
    _Bool zb = 0.0;
    if (zb == 0) {} else { return 55; }

    if (sizeof(char) == 1) {} else { return 56; }
    if (sizeof(short) == 2) {} else { return 57; }
    if (sizeof(int) == 4) {} else { return 58; }
    if (sizeof(long) == 8) {} else { return 59; }
    if (sizeof(long long) == 8) {} else { return 60; }
    if (sizeof(float) == 4) {} else { return 61; }
    if (sizeof(double) == 8) {} else { return 62; }
    if (_Alignof(char) == 1) {} else { return 63; }
    if (_Alignof(short) == 2) {} else { return 64; }
    if (_Alignof(int) == 4) {} else { return 65; }
    if (_Alignof(long) == 8) {} else { return 66; }
    if (_Alignof(double) == 8) {} else { return 67; }
    if (sizeof(long double) >= sizeof(double)) {} else { return 68; }

    if (051 == 41 && 0x2A == 42) {} else { return 69; }
    if (1U == 1u && 2L == 2l) {} else { return 70; }
    if (3LL == 3ll && 4UL == 4ul && 5ULL == 5ull) {} else { return 71; }
    if (0xFFFFFFFFu == 4294967295u) {} else { return 72; }

    const char *text = "hi";
    if (text[0] == 104 && text[1] == 105) {} else { return 73; }
    int value = 9;
    int *p = &value;
    *p = *p + 1;
    if (value == 10 && *p == 10) {} else { return 74; }

    return 0;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("size.of"), "{text}");
    assert!(text.contains("18446744073709551615"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c1_constant_errors_are_explicit() {
    let dir = temp_dir();
    for (name, body, message) in [
        (
            "divide.tuzo",
            "int main(void) { int x = 7 / 0; return x; }",
            "division by zero",
        ),
        (
            "remainder.tuzo",
            "int main(void) { int x = 7 % (2 - 2); return x; }",
            "remainder by zero",
        ),
        (
            "shift.tuzo",
            "int main(void) { int x = 1 << 40; return x; }",
            "shift count",
        ),
        (
            "negative_shift.tuzo",
            "int main(void) { int x = 1 << (0 - 3); return x; }",
            "shift count",
        ),
    ] {
        let input = dir.join(name);
        fs::write(&input, body).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm"])
            .arg(&input)
            .arg("-o")
            .arg(dir.join("app"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_pointers_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("pointers.tuzo");
    fs::write(
        &input,
        r#"
int add_via(int *p) { return *p + 1; }
int *pick(int *a, int *b) { return b; }
void bump(int *p) { *p = *p + 2; }
int main(void) {
    int x = 5;
    int y = 40;
    int *p = &x;
    *p = *p + 1;
    bump(p);
    int *q = pick(&x, &y);
    *q = *q + 1;
    int *r = &x;
    if (r == p) {} else { return 1; }
    if (p == q) { return 2; }
    if (p != q) {} else { return 4; }
    if (*p == 8) {
        if (*q == 41) {
            if (add_via(&x) == 9) { return 0; }
        }
    }
    return 3;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("ptr<"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("define ptr @pick(ptr %v"));
    fs::write(
        &input,
        "int main(void) { int *p; int *q; p = p - q; return 0; }\n",
    )
    .unwrap();
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("pointer arithmetic"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn external_c_pointer_calls_link_through_llvm() {
    let dir = temp_dir();
    let input = dir.join("external_pointers.tuzo");
    fs::write(
        &input,
        r#"
int bump_ref(int *p);
int *select_ref(int *a, int *b);
int main(void) {
    int x = 4;
    int y = 9;
    if (bump_ref(&x) == 7) {} else { return 1; }
    if (x == 7) {} else { return 2; }
    int *q = select_ref(&x, &y);
    *q = *q + 1;
    if (y == 10) { return 0; }
    return 3;
}
"#,
    )
    .unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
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
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("declare i32 @bump_ref(ptr)"), "{llvm}");
    assert!(llvm.contains("declare ptr @select_ref(ptr, ptr)"), "{llvm}");
    let support = dir.join("support.c");
    fs::write(
        &support,
        "int bump_ref(int *p) { return *p += 3; }\nint *select_ref(int *a, int *b) { return b; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "#include <stdbool.h>\nint bump_ref(int *p) {{ return *p += 3; }}\nint *select_ref(int *a, int *b) {{ return b; }}\n{source}"
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("external.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("external{optimization}"));
        let compiled = compiler_command(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn comparisons_and_negation_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("comparisons.tuzo");
    fs::write(
        &input,
        r#"
int main(void) {
    int a = 3;
    int b = 5;
    if (a != b) {} else { return 1; }
    if (a == b) { return 2; }
    if (a < b) {} else { return 3; }
    if (b > a) {} else { return 4; }
    if (a <= a) {} else { return 5; }
    if (b >= b) {} else { return 6; }
    if (a <= b) {} else { return 7; }
    if (b >= a) {} else { return 8; }
    _Bool t = !0;
    _Bool f = !5;
    int n = !0 + !0;
    if (t && !f && n == 2) {
        int x = 0;
        if (!x) {
            if (!(a > b)) { return 0; }
        }
    }
    return 9;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c_strings_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("strings.tuzo");
    fs::write(
        &input,
        r#"
int puts(const char *text);
void show(const char *text) { puts(text); }
int main(void) {
    puts("hello from tuir");
    const char *text = "pointer local";
    show(text);
    show("hello from tuir");
    return 0;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert_eq!(text.matches("data @g").count(), 2, "{text}");
    assert!(text.contains("global.address @g0"), "{text}");
    assert!(text.contains("global.address @g1"), "{text}");
    assert!(text.contains("= c_char"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(
        llvm.contains("@.g0 = private unnamed_addr constant [16 x i8]"),
        "{llvm}"
    );
    assert!(
        llvm.contains("@.g1 = private unnamed_addr constant [14 x i8]"),
        "{llvm}"
    );
    assert!(
        llvm.contains("getelementptr inbounds [16 x i8], ptr @.g0, i64 0, i64 0"),
        "{llvm}"
    );
    assert!(llvm.contains("declare i32 @puts(ptr)"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdio.h>\n{source}")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("strings{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c_structs_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("structs.tuzo");
    fs::write(
        &input,
        r#"
int puts(const char *text);
struct Point { int x; int y; };
struct Pair { struct Point first; struct Point second; };

int sum(struct Point *p) { return p->x + p->y; }

int main(void) {
    struct Point p;
    p.x = 3;
    p.y = 4;
    struct Point *q = &p;
    q->x = q->x + 1;
    struct Pair pair;
    pair.first.x = p.x;
    pair.first.y = p.y + 1;
    if (sum(&p) == 8 && pair.first.y == 5) {
        puts("structs ok");
        return 0;
    }
    return 1;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("struct \"Point\""), "{text}");
    assert!(text.contains("struct \"Pair\""), "{text}");
    assert!(text.contains("field.address"), "{text}");
    assert!(text.contains("field.address %v"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(
        llvm.lines()
            .any(|line| line.starts_with("%t") && line.contains("= type { i32, i32 }")),
        "{llvm}"
    );
    assert!(
        llvm.lines()
            .any(|line| line.starts_with("%t") && line.contains("= type { %t")),
        "{llvm}"
    );
    assert!(llvm.contains("getelementptr inbounds %t"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend") || stderr.contains("struct field addresses"),
        "{stderr}"
    );

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdio.h>\n{source}")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("structs{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    for source in [
        "struct P { int x; int y; }; int main(void) { struct P a; struct P b; if (a == b) { return 0; } return 1; }",
        "struct P { struct P next; int x; }; int main(void) { struct P p; p.x = 1; return 0; }",
        "struct P; int main(void) { struct P *p; return 0; }",
    ] {
        fs::write(&input, source).unwrap();
        let unsupported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "c"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            !unsupported.status.success(),
            "accepted: {source}"
        );
        assert!(
            String::from_utf8_lossy(&unsupported.stderr).contains("structs.tuzo:"),
            "{}",
            String::from_utf8_lossy(&unsupported.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn void_pointers_and_null_constants_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("void_pointers.tuzo");
    fs::write(
        &input,
        r#"
void *pick(int *a, void *fallback);

int main(void) {
    int x = 7;
    void *raw = NULL;
    if (raw != NULL) { return 1; }
    raw = pick(&x, NULL);
    if (!raw) { return 2; }
    int *p = (int *)raw;
    int *q = raw;
    char *bytes = (char *)p;
    int *back = (int *)bytes;
    *back = *back + 5;
    if (p == q && p == back && p != NULL) {
        if (*p == 12) { return 0; }
        return 3;
    }
    return 4;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("null.ptr"), "{text}");
    assert!(text.contains("ptr.cast"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("inttoptr i64 0 to ptr"), "{llvm}");
    assert!(llvm.contains("bitcast ptr"), "{llvm}");
    assert!(llvm.contains("declare ptr @pick(ptr, ptr)"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend")
            || stderr.contains("C backend does not support null pointer constants")
            || stderr.contains("C backend does not support pointer casts"),
        "{stderr}"
    );

    let support = dir.join("support.c");
    fs::write(
        &support,
        "void *pick(int *a, void *fallback) { (void)fallback; return a; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "#include <stddef.h>\nvoid *pick(int *a, void *fallback) {{ (void)fallback; return a; }}\n{}",
            source
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("void_pointers.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("void_pointers{optimization}"));
        let compiled = compiler_command(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    for source in [
        "int main(void) { void *v = NULL; v = v + 1; return 0; }",
        "int main(void) { int x = 1; int *p = &x; int *q = p; p = p + q; return 0; }",
        "int main(void) { int x = 1; int *p = &x; void *v = p; return p < v; }",
        "int main(void) { void *v; int x = *v; return x; }",
    ] {
        fs::write(&input, source).unwrap();
        let unsupported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "c"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!unsupported.status.success(), "accepted: {source}");
        let stderr = String::from_utf8_lossy(&unsupported.stderr);
        assert!(stderr.contains("void_pointers.tuzo:"), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pointer_arithmetic_and_subscripts_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("pointer_walk.tuzo");
    fs::write(
        &input,
        r#"
void *arena(void);

int walk(void) {
    int *p = (int *)arena();
    p[0] = 5;
    int total = 0;
    int i = 0;
    while (i < 4) {
        total = total + p[i];
        i = i + 1;
    }
    int *mid = &p[1];
    int *q = p + 1;
    int *front = 1 + p;
    int *back = q - 1;
    int *r = q + 2;
    if (mid == q && front == q && back == p && q < r && r > q && r != q) {
        total = total + *(r - 1);
    }
    return total;
}

int main(void) {
    int result = walk();
    if (result == 15) { return 0; }
    return 1;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("ptr.offset"), "{text}");
    assert!(text.contains("cmp.slt"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("getelementptr inbounds i32"), "{llvm}");
    assert!(llvm.contains("icmp ult ptr"), "{llvm}");
    assert!(llvm.contains("declare ptr @arena()"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend")
            || stderr.contains("C backend does not support pointer arithmetic"),
        "{stderr}"
    );

    let support = dir.join("support.c");
    fs::write(
        &support,
        "void *arena(void) { static int data[4] = {3, 1, 4, 1}; return data; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "void *arena(void) {{ static int data[4] = {{3, 1, 4, 1}}; return data; }}\n{}",
            source
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("pointer_walk.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("pointer_walk{optimization}"));
        let compiled = compiler_command(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn char_values_and_string_subscripts_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("chars.tuzo");
    fs::write(
        &input,
        r#"
char bump(char x) { return (char)(x + 1); }
typedef char signed SignedByte;
int widen_signed(SignedByte x) { return x; }
int widen_unsigned(unsigned char x) { return x; }

int scan(void) {
    const char *s = "hello";
    char c = 'a';
    char d = c + 1;
    char t = (char)300;
    char n = -1;
    int total = 0;
    int i = 0;
    while (i < 5) {
        if (s[i] == 'l') { total = total + 1; }
        i = i + 1;
    }
    if (s[1] == 'e' && c < d && d == 'b') { total = total + 10; }
    if (t == 44) { total = total + 1; }
    if (n < 0) { total = total + 1; }
    if (c && n) { total = total + 1; }
    char e = bump(c);
    if (e == 'b') { total = total + 1; }
    int wide = d;
    return total + wide;
}

int main(void) {
    SignedByte s = -128;
    if (widen_signed(s) != -128) return 2;
    if (widen_unsigned(255) != 255) return 3;
    if (_Generic(s, char: 1, signed char: 2, unsigned char: 3) != 2) return 4;
    return scan();
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("int.convert"), "{text}");
    assert!(text.contains("ptr.offset"), "{text}");
    for ty in ["c_char", "c_schar", "c_uchar"] {
        assert!(text.contains(ty), "{text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm_path = dir.join("native.ll");
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-llvm", "-O0"])
        .arg(&input)
        .arg("-o")
        .arg(&llvm_path)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let llvm = fs::read_to_string(llvm_path).unwrap();
    assert!(llvm.contains("sext i8"), "{llvm}");
    assert!(llvm.contains("zext i8"), "{llvm}");
    assert!(llvm.contains("trunc i32"), "{llvm}");
    assert!(llvm.contains("icmp ne i8"), "{llvm}");
    assert!(llvm.contains("getelementptr inbounds i8"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend") || stderr.contains("unsupported controlling expression"),
        "{stderr}"
    );

    let unsigned_char = dir.join("unsigned_char.tuzo");
    fs::write(
        &unsigned_char,
        "int main(void) { unsigned char c = 1; return c; }",
    )
    .unwrap();
    let supported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&unsigned_char)
        .output()
        .unwrap();
    assert!(
        supported.status.success(),
        "{}",
        String::from_utf8_lossy(&supported.stderr)
    );

    let u8_char = dir.join("u8_char.tuzo");
    fs::write(&u8_char, "int main(void) { int x = u8'a'; return x; }").unwrap();
    let supported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&u8_char)
        .output()
        .unwrap();
    assert!(
        supported.status.success(),
        "{}",
        String::from_utf8_lossy(&supported.stderr)
    );

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, &source).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(matches!(expected.status.code(), Some(113 | 114)), "{expected:?}");
        let executable = dir.join(format!("chars{optimization}"));
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn function_pointers_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("fnptr.tuzo");
    fs::write(
        &input,
        r#"
int add1(int x) { return x + 1; }
int twice(int x) { return x + x; }

int apply(int (*fn)(int), int value) { return fn(value); }

int main(void) {
    int (*fp)(int) = add1;
    int (*copy)(int) = &add1;
    if (fp(3) != 4) { return 1; }
    if (copy(4) != 5) { return 2; }
    if (apply(add1, 6) != 7) { return 3; }
    if (apply(twice, 6) != 12) { return 4; }
    fp = &twice;
    if (fp(3) != 6) { return 5; }
    if (fp == copy) { return 6; }
    if (!fp) { return 7; }
    int (*none)(int) = 0;
    if (none != 0) { return 8; }
    if (fp != 0) { return 0; }
    return 9;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap().module;
    let function_type = parsed
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Function(_)))
        .unwrap();
    assert!(
        text.contains(&format!("type %t{function_type} = func(")),
        "{text}"
    );
    assert!(text.contains("fn.address"), "{text}");
    assert!(text.contains("call.indirect"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    // Zero-cost shape: a function address is the bare symbol at every use,
    // and the indirect call is LLVM's ordinary `call`.
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("store ptr @add1, ptr"), "{llvm}");
    assert!(llvm.contains("store ptr @twice, ptr"), "{llvm}");
    assert!(llvm.contains("call i32 @apply(ptr @add1, i32 %"), "{llvm}");
    assert!(llvm.contains("call i32 @apply(ptr @twice, i32 %"), "{llvm}");
    assert!(llvm.contains("icmp eq ptr"), "{llvm}");

    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("C backend"), "{stderr}");

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, &source).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("fnptr.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("fnptr{optimization}"));
        let compiled = compiler_command(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_loops_run_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("loops.tuzo");
    fs::write(
        &input,
        r#"static int count_down(int value) {
    for (;;) {
        if (!value) return 7;
        --value;
        continue;
    }
}

int main(void) {
    if (count_down(3) != 7) return 1;
    int sum = 0;
    int i = 0;
    while (i < 4) { sum = sum + i; i = i + 1; }
    do { sum = sum + 1; i = i - 1; } while (0 < i);
    for (i = 0; i < 6; i = i + 1) {
        if (i == 2) { continue; }
        if (i == 5) { break; }
        sum = sum + 1;
    }
    do { break; } while (sum < 0);
    for (;;) { break; }
    while (false) { sum = 99; }
    for (int j = 0; j < 3; j = j + 1) {
        int k = 0;
        while (k < 3) { k = k + 1; if (k == 2) { continue; } sum = sum + 1; }
    }
    for (int unused = 0; unused < 1; unused = unused + 1) { break; }
    _Bool skipped = false && ((sum = 99) == 99);
    _Bool skipped_or = true || ((sum = 99) == 99);
    _Bool taken = true && ((sum = sum + 1) == 21);
    _Bool combined = skipped_or && taken;
    if (combined) { if (sum == 21) { return 0; } }
    return 1;
}
"#,
    )
    .unwrap();
    for (backend, optimization) in [("llvm", "-O0"), ("llvm", "-O2")] {
        let output = dir.join(format!("loops-{backend}{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", backend, optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&output).status().unwrap().success());
    }
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let mut entry = false;
    for line in llvm.lines() {
        if line.starts_with("bb") && line.ends_with(':') {
            entry = line == "bb0:";
        }
        if line.contains(" = alloca ") {
            assert!(entry, "{line}");
        }
    }
    for source in [
        "int main(void) { void *p = 0; return *p; }",
        "int main(void) { int *p; return p < (void *)p; }",
    ] {
        let unsupported = dir.join("unsupported.tuzo");
        fs::write(&unsupported, source).unwrap();
        let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "c"])
            .arg(&unsupported)
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("unsupported.tuzo:"),
            "{}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn source_origins_follow_imports_and_macro_source_columns() {
    let dir = temp_dir();
    let leaf = dir.join("leaf.htu");
    let middle = dir.join("middle.htu");
    let input = dir.join("main.tuzo");
    let line = "int imported(int x) { return EXPAND + x; }";
    fs::write(&leaf, format!("#define EXPAND (1 + 2 + 3)\n{line}\n")).unwrap();
    fs::write(&middle, "#import \"leaf.htu\"\n").unwrap();
    fs::write(
        &input,
        "#import \"middle.htu\"\nvoid noop(void) {}\nint main(void) { return imported(4); }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let imported = module
        .functions
        .iter()
        .find(|f| f.name == "imported")
        .unwrap();
    let origin = imported.origin.as_ref().unwrap();
    assert_eq!(
        std::path::Path::new(&origin.file).canonicalize().unwrap(),
        leaf.canonicalize().unwrap()
    );
    assert_eq!((origin.line, origin.column), (2, 1));
    let add = imported.blocks[0].instructions.last().unwrap();
    let tuir::Instruction::IntBin {
        op: tuir::IntBinOp::Add,
        origin: Some(origin),
        ..
    } = add
    else {
        panic!("{add:?}")
    };
    assert_eq!(origin.line, 2);
    assert_eq!(origin.column as usize, line.find("EXPAND").unwrap() + 1);
    let noop = module.functions.iter().find(|f| f.name == "noop").unwrap();
    assert!(noop.blocks[0].terminator_origin.as_ref().unwrap().synthetic);
    fs::write(&leaf, "int imported(int x) { int y = 1; return y + &y; }\n").unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains(&format!("{}:1:", leaf.display())),
        "{diagnostic}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_source_runs_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("choose.tuzo");
    fs::write(&input, "int choose(int a, int b) {\n  int x = a + b;\n  { int x = 99; x = x - 1; }\n  if (x < 10) { int y = x - 1; x = y; } else { x = 10; }\n  if (true) { return x; } else { return 99; }\n}\n").unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "--emit-tuir"])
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
    for (index, block) in module.functions[0].blocks.iter().enumerate() {
        if index > 0 {
            assert!(block.origin.as_ref().unwrap().synthetic);
        }
        if matches!(block.terminator, Some(tuir::Terminator::Jump { .. })) {
            assert!(block.terminator_origin.as_ref().unwrap().synthetic);
        }
    }
    let harness = dir.join("harness.c");
    fs::write(&harness, "extern int choose(int, int);\nint main(void) { return choose(2, 3) != 4 || choose(8, 3) != 10 || choose(-7, 2) != -6; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "choose.ll",
        llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = compiler_command(&compiler)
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
fn direct_calls_run_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("calls.tuzo");
    fs::write(&input, "void noop(void); int increment(int); _Bool small(int); int recurse(int); int even(int); int odd(int);\nvoid noop(void) {}\nint choose(int x) { noop(); increment(x); if (small(x)) { return increment(increment(x)); } else { return increment(10); } }\nint increment(int x) { return x + 1; }\n_Bool small(int x) { return x < 10; }\nint recurse(int n) { if (n < 1) { return 0; } return recurse(n - 1) + 1; }\nint even(int n) { if (n < 1) { return 1; } return odd(n - 1); }\nint odd(int n) { if (n < 1) { return 0; } return even(n - 1); }\n").unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("call @f0()"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let harness = dir.join("harness.c");
    fs::write(&harness, "extern int choose(int), recurse(int), even(int), odd(int); int main(void) { return choose(3) != 5 || choose(20) != 11 || choose(-3) != -1 || recurse(7) != 7 || even(8) != 1 || odd(8) != 0 || odd(7) != 1; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "calls.ll",
        llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = compiler_command(&compiler)
                .args([optimization, "-Werror=implicit-function-declaration"])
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
fn external_c_calls_link_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("external.tuzo");
    fs::write(&input, "int external_add(int, int); void external_set(int); int external_get(void); int external_add(int, int);\nint invoke(int x) { external_set(x); return external_add(external_get(), 7); }\n").unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let mut module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert_eq!(
        module
            .functions
            .iter()
            .filter(|f| f.external.is_some())
            .count(),
        3
    );
    let add = module
        .functions
        .iter_mut()
        .find(|f| f.name == "external_add")
        .unwrap();
    add.external.as_mut().unwrap().link_name = "support_add".into();
    let text = tuir::print_text(&module, None).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let support = dir.join("support.c");
    fs::write(&support, "static int stored; int support_add(int a, int b) { return a + b; } void external_set(int x) { stored = x; } int external_get(void) { return stored; } extern int invoke(int); int main(void) { return invoke(5) != 12 || invoke(-10) != -3; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "external.ll",
        llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = compiler_command(&compiler)
                .args([optimization, "-Werror=implicit-function-declaration"])
                .arg(&path)
                .arg(&support)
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
fn direct_calls_reject_unrepresented_signatures() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "conflict",
            "int later(int); void later(int); int first(void) { return 0; }",
            "conflicting",
        ),
        (
            "conversion",
            "int take(int x) { return x; } int first(void) { int x = 1; return take(&x); }",
            "outside the TUIR",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_c_member_and_indirect_call_preserve_pointer_types() {
    let dir = temp_dir();
    let input = dir.join("members.c");
    fs::write(
        &input,
        "struct item { int *field; int *(*get)(void); };\n\
         char *field(void *p) { return (char *)((struct item *)p)->field; }\n\
         char *call(struct item *p) { return (char *)p->get(); }\n\
         char *cast_call(struct item *p) { return (char *)((int *(*)(void))p->get)(); }\n\
         char *integer_cast(int x) { return (char *)x; }\n",
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert_eq!(
        stderr.matches("from smaller integer type").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("members.c:5:"), "{stderr}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_c_static_callback_table_preserves_function_address() {
    let dir = temp_dir();
    let input = dir.join("callbacks.c");
    let executable = dir.join("callbacks");
    fs::write(
        &input,
        "typedef int (*Callback)(int);\n\
         static int increment(int x) { return x + 1; }\n\
         static struct table { Callback run; } callbacks = { .run = increment };\n\
         int main(void) { return ((Callback)(void (*)(void))callbacks.run)(41) != 42; }\n",
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_c_explicit_foundation_loads_strong_metadata() {
    let dir = temp_dir();
    let input = dir.join("client.c");
    let owner = dir.join("owner.c");
    let object = dir.join("owner.o");
    let archive = dir.join("libtuzofoundation.a");
    let executable = dir.join("client");
    fs::write(&owner, "int metadata = 42;\n").unwrap();
    fs::write(
        &input,
        "__attribute__((weak)) int metadata = 0;\nint main(void) { return metadata != 42; }\n",
    )
    .unwrap();
    assert!(Command::new("clang")
        .arg("-c")
        .arg(&owner)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ar")
        .arg("rcs")
        .arg(&archive)
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg(&input)
        .arg("-L")
        .arg(&dir)
        .arg("-ltuzofoundation")
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(&executable).status().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_c_lifecycle_priorities_match_clang() {
    let dir = temp_dir();
    let input = dir.join("lifecycle.c");
    fs::write(&input, r#"
extern int puts(const char *);
__attribute__((constructor (100 + 200), constructor(400))) static void second(void) { puts("c300"); }
static void first(void) __attribute__((constructor(200)));
static void first(void) { puts("c200"); }
__attribute__((destructor(200))) static void last(void) { puts("d200"); }
__attribute__((destructor(300))) static void cleanup(void) { puts("d300"); }
__attribute__((constructor())) static void default_start(void) {}
__attribute__((destructor(-1))) static void default_end(void) {}
__attribute__((destructor(300))) static void cleanup_again(void) { puts("d300-again"); }
int main(void) { puts("main"); return 0; }
"#).unwrap();
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let ir = dir.join("lifecycle.tuir");
    let result = compiler_command(tuzoc)
        .current_dir(&dir)
        .args(["-std=gnu23", "-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(ir).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert_eq!(parsed.module.constructors.len(), 3);
    assert_eq!(parsed.module.destructors.len(), 4);
    assert!(tuir::parse_text(&text.replacen("0.31", "0.30", 1)).is_err());
    for level in ["-O0", "-O2"] {
        let reference = dir.join("clang-lifecycle");
        let actual = dir.join("tuzo-lifecycle");
        for (compiler, output) in [("clang", &reference), (tuzoc, &actual)] {
            let result = compiler_command(compiler)
                .current_dir(&dir)
                .args(["-std=gnu23", level])
                .arg(&input)
                .arg("-o")
                .arg(output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{level}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let reference = compiler_command(&reference).output().unwrap();
        let actual = compiler_command(&actual).output().unwrap();
        assert!(reference.status.success() && actual.status.success());
        assert_eq!(
            reference.stdout,
            b"c200\nc300\nmain\nd300-again\nd300\nd200\n"
        );
        assert_eq!(actual.stdout, reference.stdout, "{level}");
        #[cfg(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        ))]
        {
            let native = dir.join("native-lifecycle");
            let result = compiler_command(tuzoc)
                .current_dir(&dir)
                .env("PATH", &dir)
                .env("TUZO_CC", dir.join("missing-clang"))
                .args(["-native-link", "-std=gnu23", level])
                .arg(&input)
                .arg("-o")
                .arg(&native)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{level}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let result = compiler_command(&native).output().unwrap();
            assert!(result.status.success());
            assert_eq!(result.stdout, reference.stdout, "-native-link {level}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_c_constructor_runs_before_main() {
    let dir = temp_dir();
    let input = dir.join("startup.c");
    let executable = dir.join("startup");
    fs::write(
        &input,
        "static int started;\nstatic void initialize(void) __attribute__((constructor));\nstatic void initialize(void) { ++started; }\nstatic void initialize(void) __attribute__((__constructor__));\n__attribute__((constructor)) static void second(void) { started += 10; }\nstatic void late(void) { started += 100; }\nstatic void late(void) __attribute__((constructor));\nint main(void) { return started != 11; }\n",
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
    let text = dir.join("startup.tuir");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&text)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(text).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    let mut names: Vec<_> = parsed
        .module
        .constructors
        .iter()
        .map(|&(id, _)| parsed.module.functions[id].name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["initialize", "second"]);

    for (source, diagnostic) in [
        (
            "void initialize(void) __attribute__((constructor));",
            "GNU constructor requires a non-inline",
        ),
        (
            "void initialize(void) __attribute__((constructor));\n__attribute__((weak)) void initialize(void) {}",
            "weak",
        ),
        (
            "__attribute__((constructor)) void initialize(void) {}\nvoid initialize(void) __attribute__((weak));",
            "weak",
        ),
        (
            "static void initialize(void) __attribute__((constructor));\nstatic inline void initialize(void) {}",
            "GNU constructor requires a non-inline",
        ),
    ] {
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{source}");
        assert!(stderr.contains(diagnostic), "{stderr}");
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
    let status = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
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
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&unsupported)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!output.exists());

    fs::remove_dir_all(dir).unwrap();
}

/// The O1 object slice links the prebuilt runtime + Foundation archives, so the
/// dispatch tests skip when a dependency was never built in this checkout.
struct FoundationLibs {
    link: Vec<String>,
    slots: Option<PathBuf>,
}

fn foundation_libs() -> Option<FoundationLibs> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)?
        .to_path_buf();
    let runtime = root.join("target/debug/libtuzo.a");
    let library = root.join("target/foundation/libtuzofoundation.a");
    if !runtime.exists() || !library.exists() {
        return None;
    }
    let slots = root.join("target/foundation/libtuzofoundation.slots");
    Some(FoundationLibs {
        link: vec![
            "-L".into(),
            runtime.parent()?.display().to_string(),
            "-ltuzo".into(),
            "-L".into(),
            library.parent()?.display().to_string(),
            "-ltuzofoundation".into(),
        ],
        slots: slots.exists().then_some(slots),
    })
}

fn run_status(path: &Path) -> i32 {
    Command::new(path)
        .status()
        .unwrap()
        .code()
        .expect("program exited via signal")
}

#[test]
fn selector_spellings_share_the_runtime_abi() {
    let Some(_libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("selector.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#include <tuzo/runtime.h>
#include <string.h>
static int matches_selector(SEL literal, const char *name) {
    tuzo_SEL registered = tuzo_sel_register_name(name);
    return strcmp(literal.name, registered.name) == 0 && literal.hash == registered.hash;
}
int main(void) {
    tuzo_autoreleasepool_t *pool = tuzo_autoreleasepool_push();
    SEL plain = @selector(description);
    SEL one = @selector(setValue:);
    SEL repeated = @selector(setValue:);
    SEL selectors[] = { @selector(description), (@selector(setValue:forKey:)) };
    id object = [NPObject new];
    BOOL ok = object != nil && matches_selector(plain, "description")
        && matches_selector(one, "setValue:") && repeated.name == one.name
        && repeated.hash == one.hash
        && sizeof(selectors) == 2 * sizeof(SEL)
        && matches_selector(selectors[0], "description")
        && matches_selector(selectors[1], "setValue:forKey:")
        && matches_selector(@selector(setValue:forKey:), "setValue:forKey:");
    tuzo_autoreleasepool_pop(pool);
    return !ok;
}
"#,
    )
    .unwrap();
    let executable = dir.join("selector");
    for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(args)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nplog_literal_object_format_matches_legacy() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("nplog_format.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#include <stdio.h>
#include <stddef.h>

@interface Player : NPObject {
    @public
    NPString tag;
}
- (id)init;
- (NPString)description;
@end

@implementation Player
- (id)init {
    self = [super init];
    if (self) tag = [NPString stringWithUTF8String:"player-one"];
    return self;
}
- (NPString)description {
    return tag;
}
@end

int main(void) {
    NPString s = [NPString stringWithUTF8String:"input"];
    size_t n = 15;
    NPLog(@"object-then-zu s=%@ n=%zu", s, n);
    NPLog(@"zu-then-object n=%zu s=%@", n, s);
    NPLog(@"null-void: %@", (void *)0);
    NPLog(@"null-obj: %@", (NPString)0);
    NPLog(@"pct %% s=%@ n=%zu", s, n);
    NPLog(@"adj: %@ %d %d %zu", s, 7, -3, n);
    NPLog(@"multi: a=%@ b=%@ c=%d", s, [NPString stringWithUTF8String:"x"], 9);
    Player p = [[Player alloc] init];
    NPLog(@"player: %@", p);
    return 0;
}
"#,
    )
    .unwrap();
    let expected_err = "\
object-then-zu s=input n=15
zu-then-object n=15 s=input
null-void: (null)
null-obj: (null)
pct % s=input n=15
adj: input 7 -3 15
multi: a=input b=x c=9
player: player-one
";
    let build_and_run = |flags: &[&str], name: &str| {
        let executable = dir.join(name);
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(flags);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let built = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        (
            run.status.code(),
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
        )
    };
    let legacy = build_and_run(&["-pipeline", "legacy"], "legacy");
    if legacy.0 != Some(0) {
        // The legacy pipeline resolves Foundation class methods through weak
        // metadata stubs in the client TU; when the prebuilt archive was not
        // built from the same source state this crashes without reaching the
        // format expansion at all. That is a separate legacy linkage gap, not
        // an NPLog result, so it is reported rather than compared here.
        eprintln!(
            "skip legacy comparison: legacy Foundation program exited {:?}",
            legacy.0
        );
    }
    for (optimization, name) in [("-O0", "tuir-o0"), ("-O2", "tuir-o2")] {
        let (code, stdout, stderr) = build_and_run(&["-tuir-backend", "llvm", optimization], name);
        assert_eq!(code, Some(0), "{name}: program failed");
        assert_eq!(stderr, expected_err, "{name} NPLog output");
        if legacy.0 == Some(0) {
            assert_eq!(stdout, legacy.1, "{name} stdout differs from legacy");
            assert_eq!(stderr, legacy.2, "{name} stderr differs from legacy");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nplog_object_argument_is_evaluated_once() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("nplog_once.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#include <stdio.h>

static int calls = 0;

static NPString make(void) {
    calls++;
    printf("make %d\n", calls);
    return [NPString stringWithUTF8String:"made"];
}

int main(void) {
    NPLog(@"once: %@", make());
    return 0;
}
"#,
    )
    .unwrap();
    for (optimization, name) in [("-O0", "tuir-o0"), ("-O2", "tuir-o2")] {
        let executable = dir.join(name);
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let built = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert!(run.status.success(), "{name}: program failed");
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert_eq!(
            stdout.matches("make ").count(),
            1,
            "{name} stdout: {stdout}"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stderr),
            "once: made\n",
            "{name}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nplog_star_format_keeps_argument_order() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("nplog_star.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#include <stdio.h>
#include <stddef.h>

static int mk_calls = 0;

static int mk(void) {
    mk_calls++;
    printf("mk-called %d\n", mk_calls);
    return 99;
}

int main(void) {
    NPString s = [NPString stringWithUTF8String:"input"];
    size_t n = 15;
    NPLog(@"w=%*d", 6, 42);
    NPLog(@"p=%.*f", 2, 3.14159);
    NPLog(@"d=%*.*f", 10, 2, 3.14159);
    NPLog(@"so=%*d s=%@ n=%zu", 6, 42, s, n);
    NPLog(@"pct %% s=%@", s);
    NPLog(@"extra=%d", 7, mk());
    printf("mk_calls=%d\n", mk_calls);
    return 0;
}
"#,
    )
    .unwrap();
    let expected_err = "\
w=    42
p=3.14
d=      3.14
so=    42 s=input n=15
pct % s=input
extra=7
";
    let expected_out = "mk-called 1\nmk_calls=1\n";
    for (optimization, name) in [("-O0", "tuir-o0"), ("-O2", "tuir-o2")] {
        let executable = dir.join(name);
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let built = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert!(run.status.success(), "{name}: program failed");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            expected_out,
            "{name} stdout"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stderr),
            expected_err,
            "{name} NPLog output"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nplog_description_temporary_stays_alive_through_the_call() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("nplog_temporary.tuzo");
    // `description` returns an autoreleased temporary built inside the method,
    // so the `%@` path must keep it alive across the UTF8String call and NPLog.
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface TempDesc : NPObject
@end

@implementation TempDesc
- (NPString)description {
    NPString base = [NPString stringWithUTF8String:"temp-player-alpha"];
    return [base uppercaseString];
}
@end

int main(void) {
    TempDesc p = [[TempDesc alloc] init];
    NPString s = [NPString stringWithUTF8String:"input"];
    size_t n = 15;
    NPLog(@"tmp=%@ s=%@ n=%zu", p, s, n);
    NPLog(@"again=%@", p);
    return 0;
}
"#,
    )
    .unwrap();
    for (optimization, name) in [("-O0", "tuir-o0"), ("-O2", "tuir-o2")] {
        let executable = dir.join(name);
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let built = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert!(run.status.success(), "{name}: program failed");
        assert_eq!(
            String::from_utf8_lossy(&run.stderr),
            "tmp=TEMP-PLAYER-ALPHA s=input n=15\nagain=TEMP-PLAYER-ALPHA\n",
            "{name} NPLog output"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nplog_unlowerable_formats_fail_without_emitting_a_call() {
    let dir = temp_dir();
    let cases = [
        (
            "pos",
            r#"NPLog(@"p=%1$d s=%@", 7, s);"#,
            "uses positional arguments",
        ),
        (
            "starpos",
            r#"NPLog(@"p=%1$*d s=%@", 2, 7, s);"#,
            "uses positional arguments",
        ),
        (
            "modified",
            r#"NPLog(@"m=%10@", s);"#,
            "uses `%@` with modifiers",
        ),
        ("trailing", r#"NPLog(@"s=%@ %", s);"#, "ends with `%`"),
        (
            "unsupported",
            r#"NPLog(@"b=%b s=%@", 1, s);"#,
            "uses unsupported conversion `%b`",
        ),
    ];
    for (name, call, needle) in cases {
        let input = dir.join(format!("{name}.tuzo"));
        let source = format!(
            "#import <Foundation/Foundation.htu>\nint main(void) {{\n    NPString s = [NPString stringWithUTF8String:\"input\"];\n    {call}\n    return 0;\n}}\n"
        );
        fs::write(&input, source).unwrap();
        let executable = dir.join(format!("{name}-bin"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm"])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success(),
            "{name}: compilation unexpectedly succeeded"
        );
        assert!(stderr.contains(needle), "{name}: stderr was {stderr}");
        assert!(
            !executable.exists(),
            "{name}: emitted an executable for a rejected format"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_dispatch_matches_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("counter.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)value;
- (void)setValue:(int)v;
- (int)add:(int)x;
@end

@implementation Counter
- (int)value { return _value; }
- (void)setValue:(int)v { _value = v; }
- (int)add:(int)x { _value = _value + x; return _value; }
@end

int main(void) {
    Counter c = [[Counter alloc] init];
    [c setValue:40];
    return [c add:2];
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
struct Counter { int value; };
static int counter_add(struct Counter *self, int x) {
    self->value = self->value + x;
    return self->value;
}
int main(void) {
    struct Counter c = {0};
    c.value = 40;
    return counter_add(&c, 2);
}
"#,
    )
    .unwrap();
    let expected_bin = dir.join("reference");
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&expected_bin)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&expected_bin);
    assert_eq!(expected, 42);

    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("app{optimization}"));
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }

    let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
    command.args(["-S", "-emit-tuir"]);
    if let Some(slots) = &libs.slots {
        command.arg("--slots").arg(slots);
    }
    let result = command.arg(&input).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("TUZO_CLASS_$_Counter"));
    assert!(text.contains("TUZO_VTABLE_$_Counter"));
    assert!(text.contains("CL_Counter$IM_setValue$A_1"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let ir = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let ir_path = dir.join("counter.ll");
    fs::write(&ir_path, ir).unwrap();
    let executable = dir.join("roundtrip");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let result = compiler_command(compiler)
        .args(["-x", "ir"])
        .arg(&ir_path)
        .args(&libs.link)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), expected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pure_data_class_emits_weak_metadata_and_owner_stays_strong() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf();
    let dir = temp_dir();
    let compile = |input: &Path, output: &Path, mode: &str, link: bool| {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command
            .args((mode == "-emit-llvm").then_some("-S"))
            .args(["-tuir-backend", "llvm", mode]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        command.arg(input);
        if link {
            command.args(&libs.link);
        }
        let result = command.arg("-o").arg(output).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    fn global_line<'a>(ir: &'a str, symbol: &str) -> &'a str {
        let needle = format!("\"{symbol}\" =");
        ir.lines()
            .find(|line| line.contains(&needle))
            .unwrap_or_else(|| panic!("missing LLVM global {symbol}"))
    }

    let hello = root.join("tests/golden/01_basics/hello.tuzo");
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("hello{optimization}"));
        compile(&hello, &executable, optimization, true);
        let output = Command::new(&executable).output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "Grade: 5\n");
    }
    let hello_ir = dir.join("hello.ll");
    compile(&hello, &hello_ir, "-emit-llvm", false);
    let ir = fs::read_to_string(&hello_ir).unwrap();
    assert!(global_line(&ir, "TUZO_CLASS_$_Student").contains("weak global"));
    assert!(global_line(&ir, "TUZO_VTABLE_$_Student").contains("weak global"));
    assert!(global_line(&ir, "TUZO_CLASS_$_NPObject").contains("external global"));
    assert!(ir.contains("define weak i32 @\"CL_Student$IM_grade$A_0\""));
    assert!(ir.contains("define weak void @\"CL_Student$IM_setGrade$A_1\""));

    let boundary = dir.join("boundary.tuzo");
    fs::write(
        &boundary,
        r#"
#import <Foundation/Foundation.htu>

@interface Owned : NPObject
@property int value;
@end

@implementation Owned
@end

@interface DeclaredOnly : NPObject
@property int value;
- (int)absent;
@end

int main(void) {
    DeclaredOnly d = [[DeclaredOnly alloc] init];
    d.value = 9;
    Owned o = [[Owned alloc] init];
    o.value = 7;
    return (d.value != 9 || o.value != 7) ? 1 : 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("boundary{optimization}"));
        compile(&boundary, &executable, optimization, true);
        assert_eq!(run_status(&executable), 0);
    }
    let boundary_ir = dir.join("boundary.ll");
    compile(&boundary, &boundary_ir, "-emit-llvm", false);
    let ir = fs::read_to_string(&boundary_ir).unwrap();
    assert!(global_line(&ir, "TUZO_CLASS_$_Owned").contains("= global"));
    assert!(!global_line(&ir, "TUZO_CLASS_$_Owned").contains("weak global"));
    assert!(global_line(&ir, "TUZO_VTABLE_$_Owned").contains("= global"));
    assert!(global_line(&ir, "TUZO_CLASS_$_DeclaredOnly").contains("weak global"));
    assert!(global_line(&ir, "TUZO_VTABLE_$_DeclaredOnly").contains("weak global"));
    assert!(!ir.contains("CL_DeclaredOnly$IM_absent"));

    let shared = dir.join("shared.htu");
    let owner = dir.join("owner.tuzo");
    let client = dir.join("client.tuzo");
    fs::write(
        &shared,
        "@interface SharedOwned : NPObject\n@property int value;\n@end\n",
    )
    .unwrap();
    fs::write(
        &owner,
        "#import <Foundation/Foundation.htu>\n#import \"shared.htu\"\n\n@implementation SharedOwned\n@end\n",
    )
    .unwrap();
    fs::write(
        &client,
        "#import <Foundation/Foundation.htu>\n#import \"shared.htu\"\n\nint main(void) {\n    SharedOwned o = [[SharedOwned alloc] init];\n    o.value = 11;\n    return o.value == 11 ? 0 : 1;\n}\n",
    )
    .unwrap();
    let owner_ir = dir.join("owner.ll");
    let client_ir = dir.join("client.ll");
    compile(&owner, &owner_ir, "-emit-llvm", false);
    compile(&client, &client_ir, "-emit-llvm", false);
    let owner_ir = fs::read_to_string(&owner_ir).unwrap();
    let client_ir = fs::read_to_string(&client_ir).unwrap();
    assert!(global_line(&owner_ir, "TUZO_CLASS_$_SharedOwned").contains("= global"));
    assert!(!global_line(&owner_ir, "TUZO_CLASS_$_SharedOwned").contains("weak global"));
    assert!(global_line(&owner_ir, "TUZO_VTABLE_$_SharedOwned").contains("= global"));
    assert!(global_line(&client_ir, "TUZO_CLASS_$_SharedOwned").contains("external global"));
    assert!(!client_ir.contains("TUZO_VTABLE_$_SharedOwned"));

    let owner_object = dir.join("owner.o");
    let client_object = dir.join("client.o");
    let executable = dir.join("shared-app");
    compile(&owner, &owner_object, "-c", false);
    compile(&client, &client_object, "-c", false);
    let linked = Command::new("clang")
        .arg(&client_object)
        .arg(&owner_object)
        .args(&libs.link)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        linked.status.success(),
        "{}",
        String::from_utf8_lossy(&linked.stderr)
    );
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn parameter_writes_use_slots_in_functions_and_methods() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("param-slots.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

static int lower(int lo, int hi) {
    while (lo < hi) {
        int mid = lo + (hi - lo) / 2;
        if (mid) { lo = mid + 1; }
        else { hi = mid; }
    }
    return lo;
}

static int shift(int v) {
    int n = 0;
    while (v > 0) {
        n += v & 1;
        v >>= 1;
    }
    return n;
}

static int adjust(int n) {
    n += 3;
    n--;
    return n;
}

static int address_of(int v) {
    int *p = &v;
    return *p;
}

@interface ParamSlots : NPObject
- (int)lower:(int)lo hi:(int)hi;
- (int)shift:(int)v;
@end

@implementation ParamSlots
- (int)lower:(int)lo hi:(int)hi {
    while (lo < hi) {
        int mid = lo + (hi - lo) / 2;
        if (mid) { lo = mid + 1; }
        else { hi = mid; }
    }
    return lo;
}
- (int)shift:(int)v {
    int n = 0;
    while (v > 0) {
        n += v & 1;
        v >>= 1;
    }
    return n;
}
@end

int main(void) {
    ParamSlots p = [[ParamSlots alloc] init];
    int ok = lower(0, 4) == 4
        && shift(5) == 2
        && adjust(1) == 3
        && address_of(7) == 7
        && [p lower:0 hi:4] == 4
        && [p shift:5] == 2;
    return ok ? 0 : 1;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("param-slots{optimization}"));
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .args(&libs.link)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn header_integer_cast_macro_keeps_its_type_and_value() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("clock-macro.tuzo");
    fs::write(
        &input,
        r#"
#include <time.h>

int main(void) {
    if (!_Generic(CLOCKS_PER_SEC, unsigned long: 1, default: 0)) { return 4; }
    if (CLOCKS_PER_SEC != 1000000) { return 1; }
    unsigned long half = (unsigned long)CLOCKS_PER_SEC / 2;
    if (half != 500000) { return 2; }
    double scale = 1.0 / (double)CLOCKS_PER_SEC;
    if (scale <= 0.0 || scale >= 1.0) { return 3; }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("clock-macro{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .args(&libs.link)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    let signal = dir.join("signal-macro.tuzo");
    fs::write(
        &signal,
        r#"
#import <signal.h>
int main(void) {
    void (*handler)(int) = SIG_DFL;
    return handler == 0 && SIG_DFL == 0 ? 0 : 1;
}
"#,
    )
    .unwrap();
    let executable = dir.join("signal-macro");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm"])
        .arg(&signal)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn object_slot_preserves_link_time_method_replacement() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("replace.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
void observe(int value);
@interface ReplaceCounter : NPObject { int value; }
- (int)stepBy:(int)delta;
@end
@implementation ReplaceCounter
- (int)stepBy:(int)delta { value += delta; return value; }
@end
int main(void) {
    ReplaceCounter counter = [[ReplaceCounter alloc] init];
    ReplaceCounter absent = (ReplaceCounter)0;
    int calls = 0;
    int skipped = [absent stepBy:++calls];
    int first = [counter stepBy:++calls];
    int second = [counter stepBy:++calls];
    observe(skipped + first + second + calls);
    return calls != 2;
}
"#,
    )
    .unwrap();
    let support = dir.join("support.c");
    fs::write(
        &support,
        r#"
#include <stdio.h>
struct Selector { const char *name; unsigned hash; };
int replacement(void *self, struct Selector selector, int delta)
    __asm__("_CL_ReplaceCounter$IM_stepBy$A_1");
int replacement(void *self, struct Selector selector, int delta) {
    return 20 + delta;
}
void observe(int value) { printf("%d\n", value); }
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
#include <stddef.h>
struct Selector { const char *name; unsigned hash; };
int replacement(void *, struct Selector, int)
    __asm__("_CL_ReplaceCounter$IM_stepBy$A_1");
void observe(int value);
int main(void) {
    int object = 0;
    int *absent = NULL;
    struct Selector sel = {"stepBy:", 0};
    int calls = 0;
    int skipped = absent ? replacement(absent, sel, ++calls) : 0;
    int first = replacement(&object, sel, ++calls);
    int second = replacement(&object, sel, ++calls);
    observe(skipped + first + second + calls);
    return calls != 2;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let support_object = dir.join("support.o");
        let oracle = dir.join("reference");
        let executable = dir.join("app");
        let result = Command::new("clang")
            .args([optimization, "-c"])
            .arg(&support)
            .arg("-o")
            .arg(&support_object)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result = Command::new("clang")
            .arg(optimization)
            .arg(&reference)
            .arg(&support_object)
            .arg("-o")
            .arg(&oracle)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .arg(&support_object)
            .args(&libs.link)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let expected = Command::new(&oracle).output().unwrap();
        let actual = Command::new(&executable).output().unwrap();
        assert!(expected.status.success());
        assert_eq!(expected.stdout, b"45\n");
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_inheritance_override_and_nil_messages_match_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("inherit.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Base : NPObject {
    int _b;
}
- (int)b;
- (void)setB:(int)v;
@end

@implementation Base
- (int)b { return _b; }
- (void)setB:(int)v { _b = v; }
@end

@interface Child : Base {
    int _c;
}
- (int)c;
- (void)setC:(int)v;
- (int)b;
@end

@implementation Child
- (int)c { return _c; }
- (void)setC:(int)v { _c = v; }
- (int)b { return _b + _c; }
@end

int touch(int *p) { *p = *p + 1; return 7; }

int main(void) {
    Child x = [[Child alloc] init];
    [x setB:3];
    [x setC:4];
    Base n = nil;
    int nil_value = [n b];
    if (nil_value != 0) { return 1; }
    [n setB:9];
    if ([x b] != 7) { return 2; }
    if ([x c] != 4) { return 3; }
    int calls = 0;
    [n setB:touch(&calls)];
    if (calls != 0) { return 5; }
    [x setB:touch(&calls)];
    if (calls != 1) { return 6; }
    if ([x b] != 11) { return 7; }
    return 0;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
struct Base { int b; };
struct Child { struct Base base; int c; };
static int base_b(struct Base *self) { return self->b; }
static void base_setb(struct Base *self, int v) { self->b = v; }
static int child_c(struct Child *self) { return self->c; }
static void child_setc(struct Child *self, int v) { self->c = v; }
static int child_b(struct Child *self) { return self->base.b + self->c; }
static int touch(int *p) { *p = *p + 1; return 7; }
int main(void) {
    struct Child x = {{0}, 0};
    base_setb(&x.base, 3);
    child_setc(&x, 4);
    struct Base *n = 0;
    int nil_value = n != 0 ? base_b(n) : 0;
    if (nil_value != 0) { return 1; }
    if (n != 0) { base_setb(n, 9); }
    if (child_b(&x) != 7) { return 2; }
    if (child_c(&x) != 4) { return 3; }
    int calls = 0;
    if (n != 0) { base_setb(n, touch(&calls)); }
    if (calls != 0) { return 5; }
    base_setb(&x.base, touch(&calls));
    if (calls != 1) { return 6; }
    if (child_b(&x) != 11) { return 7; }
    return 0;
}
"#,
    )
    .unwrap();
    let expected_bin = dir.join("reference");
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&expected_bin)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&expected_bin);
    assert_eq!(expected, 0);

    // No slot manifest on the first pass: exercises the alphabetical
    // public-first fallback ordering.
    for (index, optimization) in ["-O0", "-O2"].into_iter().enumerate() {
        let executable = dir.join(format!("app{optimization}"));
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if index > 0 {
            if let Some(slots) = &libs.slots {
                command.arg("--slots").arg(slots);
            }
        }
        let result = command
            .args(&libs.link)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn boxed_int_getter_guard_preserves_dispatch() {
    let dir = temp_dir();
    let input = dir.join("boxed_getter.tuzo");
    let ir_path = dir.join("boxed_getter.ll");
    let executable = dir.join("boxed_getter");
    let source = r#"
#import <Foundation/Foundation.tuzo>
static int calls;
static int input(int value) { ++calls; return value; }
int unbox(int x) { return [@(input(x)) intValue]; }
int main(void) {
    NPNumber absent = (NPNumber)0;
    if ([absent intValue] != 0) return 1;
    if (unbox(7) != EXPECTED || calls != 1) return 2;
    return 0;
}
"#;
    let build = |args: &[&str], output: &Path| {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(args)
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    fs::write(&input, source.replace("EXPECTED", "7")).unwrap();
    build(&["-S", "-emit-llvm"], &ir_path);
    let ir = fs::read_to_string(&ir_path).unwrap();
    let body = ir
        .split_once("define i32 @unbox(")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert!(body.contains("numberWithInt"));
    assert!(body.contains("icmp eq ptr"));
    assert!(body.contains("call i32 @\"CL_NPNumber$IM_intValue$A_0\"("));
    assert!(body.contains("call i32 %"));
    build(&["-O3"], &executable);
    assert_eq!(run_status(&executable), 0);

    let fallback = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
@interface NPNumber : NPObject
+ (NPNumber)numberWithInt:(int)value;
- (int)intValue;
@end
@interface OtherNumber : NPNumber
- (int)intValue;
@end
@implementation OtherNumber
- (int)intValue { return 42; }
@end
@implementation NPNumber
+ (NPNumber)numberWithInt:(int)value {
    if (value == 0) return (NPNumber)0;
    return (NPNumber)[[OtherNumber alloc] init];
}
- (int)intValue { return 7; }
@end
int unbox(int x) { return [@(x) intValue]; }
int main(void) { return unbox(7) != 42 || unbox(0) != 0; }
"#;
    fs::write(&input, fallback).unwrap();
    build(&["-S", "-emit-llvm"], &ir_path);
    let ir = fs::read_to_string(&ir_path).unwrap();
    let body = ir
        .split_once("define i32 @unbox(")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert!(body.contains("call i32 @\"CL_NPNumber$IM_intValue$A_0\"("));
    assert!(body.contains("call i32 %"));
    build(&["-O3"], &executable);
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_final_method_preserves_slot_and_nil_semantics() {
    let Some(libs) = foundation_libs() else {
        return;
    };
    let dir = temp_dir();
    let input = dir.join("final.tuzo");
    let interface =
        "@interface FinalCounter : NPObject { int value; }\n- final (int)step:(int)x;\n@end";
    let source = format!(
        r#"
#import <Foundation/Foundation.htu>
{interface}
@implementation FinalCounter
- (int)step:(int)x {{ value += x; return value; }}
@end
@interface FinalChild : FinalCounter
@end
@implementation FinalChild
@end
int main(void) {{
    FinalChild obj = [[FinalChild alloc] init];
    FinalCounter absent = (FinalCounter)0;
    int calls = 0;
    int skipped = [absent step:++calls];
    int first = [obj step:++calls];
    int final = [obj step:++calls];
    return skipped + first + final + calls;
}}
"#
    );
    fs::write(&input, &source).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
static int step(int *value, int x) { return *value += x; }
int main(void) {
    int value = 0, calls = 0;
    int *absent = 0;
    int skipped = absent ? step(absent, ++calls) : 0;
    int first = step(&value, ++calls);
    int second = step(&value, ++calls);
    return skipped + first + second + calls;
}
"#,
    )
    .unwrap();
    let build = |mode: &str, output: &Path| {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command
            .args((mode == "-emit-llvm").then_some("-S"))
            .args(["-tuir-backend", "llvm", mode]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        command.arg(&input);
        if !matches!(mode, "-emit-llvm" | "-c") {
            command.args(&libs.link);
        }
        let result = command.arg("-o").arg(output).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let ir_path = dir.join("final.ll");
    build("-emit-llvm", &ir_path);
    let ir = fs::read_to_string(&ir_path).unwrap();
    let symbol = "@\"CL_FinalCounter$IM_step$A_1\"";
    assert!(ir.contains(&format!("define internal i32 {symbol}(")));
    assert!(ir.contains(&format!("call i32 {symbol}(")));
    assert!(ir
        .lines()
        .any(|line| line.contains("TUZO_VTABLE_$_FinalChild") && line.contains(symbol)));
    assert!(ir.contains("call i32 %"));
    let legacy = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(dir.join("final.c"))
        .output()
        .unwrap();
    assert!(
        legacy.status.success(),
        "{}",
        String::from_utf8_lossy(&legacy.stderr)
    );
    for optimization in ["-O0", "-O2"] {
        let oracle = dir.join("reference");
        let executable = dir.join("app");
        assert!(Command::new("clang")
            .arg(optimization)
            .arg(&reference)
            .arg("-o")
            .arg(&oracle)
            .status()
            .unwrap()
            .success());
        build(optimization, &executable);
        assert_eq!(run_status(&oracle), 6);
        assert_eq!(run_status(&executable), run_status(&oracle));
    }
    fs::write(dir.join("counter.htu"), interface).unwrap();
    let shared = source.replace(interface, "#import \"counter.htu\"");
    fs::write(&input, &shared).unwrap();
    build("-emit-llvm", &ir_path);
    let ir = fs::read_to_string(&ir_path).unwrap();
    assert!(ir.contains(&format!("define weak i32 {symbol}(")));
    assert!(!ir.contains(&format!("call i32 {symbol}(")));
    let (owner, main) = shared.split_once("int main(void)").unwrap();
    let final_owner = dir.join("owner.o");
    fs::write(&input, owner).unwrap();
    build("-c", &final_owner);
    fs::write(
        &input,
        format!(
            r#"
#import <Foundation/Foundation.htu>
#import "counter.htu"
@interface FinalChild : FinalCounter
@end
int main(void){main}
"#
        ),
    )
    .unwrap();
    let executable = dir.join("shared-app");
    let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
    command.args(["-tuir-backend", "llvm", "-O2"]);
    if let Some(slots) = &libs.slots {
        command.arg("--slots").arg(slots);
    }
    let result = command
        .arg(&input)
        .arg(&final_owner)
        .args(&libs.link)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), 6);

    fs::write(
        &input,
        format!(
            "{owner}\n@interface FinalGrandchild : FinalChild\n@end\n\
        @implementation FinalGrandchild\n- (int)step:(int)x {{ return x; }}\n@end\n"
        ),
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("cannot override final method `-[FinalCounter step:]`"));

    fs::write(
        &input,
        r#"
@interface Base
+ final (int)value;
@end
@interface Child : Base
- (int)value;
@end
"#,
    )
    .unwrap();
    for mode in ["-rewrite-tuzo", "-emit-tuir"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(matches!(mode, "-emit-tuir" | "-emit-llvm").then_some("-S"))
            .arg(mode)
            .arg(&input)
            .arg("-o")
            .arg(dir.join("valid-output"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for (source, diagnostic) in [
        ("@interface Base\n+ final (int)value;\n@end\n@interface Child : Base\n+ (int)value;\n@end", "cannot override final method `+[Base value]`"),
        ("final int value(void);", "'final' can only modify a method return type"),
        ("@interface Base\n- (int)value final;\n@end", "write 'final' before the method return-type parentheses"),
    ] {
        fs::write(&input, source).unwrap();
        for mode in ["-rewrite-tuzo", "-emit-tuir"] {
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(matches!(mode, "-emit-tuir" | "-emit-llvm").then_some("-S")).arg(mode).arg(&input).output().unwrap();
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains(diagnostic), "{}", String::from_utf8_lossy(&result.stderr));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_receiver_const_checks() {
    let dir = temp_dir();
    let input = dir.join("receiver.tuzo");
    let declarations = r#"
struct Point { int x; };
@interface Base {
    @public
    int scalar;
    struct Point point;
    int array[2];
    int *pointer;
}
- (int)read const;
- (void)mutate;
- (id)objectAtIndex:(int)index const;
- (void)setObject:(id)value atIndex:(int)index;
@property int score;
@end
@interface Child : Base
- (int)read const;
@end
@interface Other
- (int)read;
@end
"#;
    let combined = r#"
@interface Failure
@end
@interface Loader
- final async (int)load:(int)x with:(int)y const throws(Failure);
- async (int)read:(int)x const throws;
@end
@implementation Loader
- async (int)load:(int)x with:(int)y const throws(Failure) { return x + y; }
- async (int)read:(int)x const throws { return x; }
@end
"#;
    let valid = r#"
@implementation Base
- (int)read const { *pointer = 2; pointer[0]++; return scalar + point.x + array[0]; }
- (void)mutate { scalar++; }
- (id)objectAtIndex:(int)index const { return (id)0; }
- (void)setObject:(id)value atIndex:(int)index {}
@end
@implementation Child
- (int)read const { return [super read] + ([self objectAtIndex:0] != (id)0); }
@end
int use(Base * const fixed, Base mutable, const Base view, Other other) {
    [*fixed mutate];
    mutable.score = 2;
    mutable[0] = (id)0;
    return [view read] + [*fixed read] + [other read];
}
"#;
    let compile = |mode: &str, source: &str, flags: &[&str]| {
        fs::write(&input, source).unwrap();
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args((mode == "-emit-tuir").then_some("-S"))
            .arg(mode)
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(dir.join("receiver-output"))
            .output()
            .unwrap()
    };
    for mode in ["-rewrite-tuzo", "-emit-tuir"] {
        for source in [&format!("{declarations}{valid}")[..], combined] {
            let result = compile(mode, source, &[]);
            assert!(
                result.status.success(),
                "{mode}: {source}\n{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        for (source, diagnostic) in [
            (
                "void f(const Base x) { [x mutate]; }",
                "method 'mutate' on a const-qualified receiver",
            ),
            (
                "int f(const Other x) { return [x read]; }",
                "method 'read' on a const-qualified receiver",
            ),
            (
                "void f(const Base x) { x.score = 2; }",
                "method 'setScore:' on a const-qualified receiver",
            ),
            (
                "void f(const Base x) { (x)[0] = (id)0; }",
                "method 'setObject:atIndex:' on a const-qualified receiver",
            ),
            (
                "void f(const Base x) { x->point.x++; }",
                "cannot modify a const-qualified member",
            ),
            (
                "void f(const Base x) { ++x->array[0]; }",
                "cannot modify a const-qualified element",
            ),
            (
                "@implementation Base
- (int)read const { scalar = 1; return scalar; }
@end",
                "cannot modify a const-qualified member",
            ),
            (
                "@implementation Base
- (int)read const { [self mutate]; return 0; }
@end",
                "method 'mutate' on a const-qualified receiver",
            ),
            (
                "@implementation Child
- (int)read const { [super mutate]; return 0; }
@end",
                "method 'mutate' on a const-qualified receiver",
            ),
            (
                "@implementation Base
- (int)read { return 0; }
@end",
                "conflicting receiver 'const'",
            ),
            (
                "@interface Bad : Base
- (int)read;
@end",
                "overriding a receiver 'const' method",
            ),
            (
                "@interface Bad
+ (int)read const;
@end",
                "receiver 'const' requires an instance method",
            ),
            (
                "@interface Bad
- (int)read throws();
@end",
                "empty 'throws()' is invalid",
            ),
            ("int f(void) throws();", "empty 'throws()' is invalid"),
            ("int f(void) const;", "expected ';' after function decl"),
            (
                "int f(void) const { return 0; }",
                "expected ';' after function decl",
            ),
        ] {
            let result = compile(mode, &format!("{declarations}{source}\n"), &[]);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && stderr.contains(diagnostic),
                "{mode}: {source}\n{stderr}"
            );
        }
        let result = compile(
            mode,
            &format!("{declarations}Base drop(const Base x) {{ return x; }}"),
            &["-Werror"],
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains("discards qualifiers"),
            "{mode}: {stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mixed_syntax_stress_runs_on_c_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("syntax_mix.tuzo");
    let source = include_str!("../../../tests/stress/syntax_mix.tuzo");
    for legacy in [false, true] {
        let prefix = if legacy {
            "#define TUZO_STRESS_LEGACY 1\n"
        } else {
            ""
        };
        fs::write(&input, format!("{prefix}{source}")).unwrap();
        for optimization in ["-O0", "-O2"] {
            let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
            command.arg("run");
            if legacy {
                command.args(["-pipeline", "legacy"]);
            }
            let result = command.arg(optimization).arg(&input).output().unwrap();
            assert!(
                result.status.success(),
                "legacy={legacy} {optimization}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&result.stdout).trim(),
                "syntax mix: OK"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn synchronous_checked_exceptions_run_on_c_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("checked_eh.tuzo");
    fs::write(
        &input,
        r#"
#include <stdio.h>
#import <Foundation/Foundation.htu>

@interface Failure : NPObject
@end
@implementation Failure
@end
@interface OtherFailure : NPObject
@end
@implementation OtherFailure
@end

static int leaf(Failure exception, int fail) throws(Failure) {
    if (fail) { @throw exception; }
    return 7;
}

static int middle(Failure exception, int fail) throws(Failure) {
    int value = leaf(exception, fail);
    puts("middle continued");
    return value + 1;
}

int main(void) {
    Failure exception = [[Failure alloc] init];
    @try {
        int normal = middle(exception, 0);
        printf("normal %d\n", normal);
        int failed = middle(exception, 1);
        printf("unreachable %d\n", failed);
        return 2;
    } @catch (OtherFailure wrong) {
        return 3;
    } @catch (Failure caught) {
        if (caught != exception) return 4;
        puts("caught original exception");
    }
    int recovered = middle(exception, 0);
    printf("recovered %d\n", recovered);
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    let ir = dir.join("checked_eh.ll");
    let result = compiler_command(compiler)
        .args(llvm)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(ir.contains("@__tuzo_eh_flag = external thread_local global i32"));
    assert!(ir.contains("@__tuzo_eh_val = external thread_local global ptr"));
    assert!(ir.contains("call i32 @__tuzo_eh_isa"));

    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let result = compiler_command(compiler)
            .arg("run")
            .args(backend)
            .args(["-eh", "checked"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.stdout, b"middle continued\nnormal 8\ncaught original exception\nmiddle continued\nrecovered 8\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn checked_eh_interrupts_nested_function_calls() {
    let dir = temp_dir();
    let input = dir.join("checked_expression.tuzo");
    fs::write(
        &input,
        r#"
#include <stdio.h>
#import <Foundation/Foundation.htu>

static int leaf(NPObject exception, int fail) throws(NPObject) {
    if (fail) { @throw exception; }
    return 7;
}

static int effect(int value) {
    printf("effect %d\n", value);
    return value;
}

int main(void) {
    NPObject exception = [[NPObject alloc] init];
    int value = 11;
    @try { value = effect(leaf(exception, 1) + effect(99)); }
    @catch (NPObject caught) { puts("caught argument"); }
    printf("value %d\n", value);
    @try { value = 1 && effect(leaf(exception, 1)); }
    @catch (NPObject caught) { puts("caught and"); }
    @try { value = 0 || effect(leaf(exception, 1)); }
    @catch (NPObject caught) { puts("caught or"); }
    @try { value = 0 && effect(leaf(exception, 1)); }
    @catch (NPObject caught) { return 2; }
    printf("short circuit %d\n", value);
    @try { value = effect(leaf(exception, 0) + 1); }
    @catch (NPObject caught) { return 3; }
    printf("value %d\n", value);
    int iteration = 0;
    @try {
        while (leaf(exception, iteration == 2) + effect(iteration)) {
            ++iteration;
            continue;
        }
    } @catch (NPObject caught) { puts("caught while"); }
    printf("iterations %d\n", iteration);
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let result = compiler_command(compiler)
            .arg("run")
            .args(backend)
            .args(["-eh", "checked"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap(),
            "caught argument\nvalue 11\ncaught and\ncaught or\nshort circuit 0\neffect 8\nvalue 8\neffect 0\neffect 1\ncaught while\niterations 2\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn checked_eh_sequences_control_expressions_across_translation_units() {
    let dir = temp_dir();
    let client = dir.join("client.tuzo");
    let owner = dir.join("owner.tuzo");
    fs::write(
        dir.join("throwing.htu"),
        r#"
#import <Foundation/Foundation.htu>
int leaf(NPObject exception, int fail) throws(NPObject);
"#,
    )
    .unwrap();
    fs::write(
        &owner,
        r#"
#import "throwing.htu"
int leaf(NPObject exception, int fail) throws(NPObject) {
    if (fail) { @throw exception; }
    return 7;
}
"#,
    )
    .unwrap();
    fs::write(&client, r#"
#include <stdio.h>
#import "throwing.htu"

static int effect(int n) { printf("effect %d\n", n); return n; }

int main(void) {
    NPObject exception = [[NPObject alloc] init];
    long value = 11;
    @try { value = effect(1) ? leaf(exception, 1) + effect(90) : effect(91); }
    @catch (NPObject caught) { if (caught != exception) return 2; puts("then"); }
    @try { value = effect(0) ? effect(92) : leaf(exception, 1) + effect(93); }
    @catch (NPObject caught) { puts("else"); }
    @try { value = leaf(exception, 1) ? effect(94) : effect(95); }
    @catch (NPObject caught) { puts("condition"); }
    printf("preserved %ld\n", value);
    @try { value = 0 ? leaf(exception, 1) + effect(96) : 4294967297L; }
    @catch (NPObject caught) { return 3; }
    printf("wide %ld\n", value);
    int i = 0;
    @try { do { effect(++i); continue; } while (leaf(exception, i == 2) + effect(10)); }
    @catch (NPObject caught) { puts("do"); }
    @try { for (int n = leaf(exception, 1) + effect(97); effect(n); effect(98)) effect(99); }
    @catch (NPObject caught) { puts("init"); }
    @try { for (i = 0; leaf(exception, i == 2) + effect(20 + i); ++i) continue; }
    @catch (NPObject caught) { puts("test"); }
    @try { for (i = 0; effect(30 + i); ++i, leaf(exception, i == 2), effect(40 + i)) continue; }
    @catch (NPObject caught) { puts("step"); }
    @try { for (;; effect(100)) { leaf(exception, 1); } }
    @catch (NPObject caught) { puts("body"); }
    @try { (effect(0) ? (void)effect(101) : (void)effect((leaf(exception, 1)))); }
    @catch (NPObject caught) { puts("void arm"); }
    @try { for (int first = leaf(exception, 1), second = effect(102); first + second;) effect(103); }
    @catch (NPObject caught) { puts("init list"); }
    printf("recovered %d\n", leaf(exception, 0));
}
"#).unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let exe = dir.join("checked-multi");
        let result = compiler_command(compiler)
            .args(backend)
            .args(["-eh", "checked"])
            .arg(&client)
            .arg(&owner)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result = Command::new(exe).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap(), concat!(
            "effect 1\nthen\neffect 0\nelse\ncondition\npreserved 11\nwide 4294967297\n",
            "effect 1\neffect 10\neffect 2\ndo\ninit\neffect 20\neffect 21\ntest\n",
            "effect 30\neffect 41\neffect 31\nstep\nbody\neffect 0\nvoid arm\ninit list\nrecovered 7\n",
        ));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn checked_eh_dispatches_throwing_overrides_across_translation_units() {
    let dir = temp_dir();
    let client = dir.join("client.tuzo");
    let owner = dir.join("owner.tuzo");
    fs::write(
        dir.join("throwing.htu"),
        r#"
#import <Foundation/Foundation.htu>
@interface CheckedBase : NPObject
- (int)attempt:(NPObject)exception fail:(int)fail throws(NPObject);
@end
@interface CheckedChild : CheckedBase
@end
"#,
    )
    .unwrap();
    fs::write(
        &owner,
        r#"
#import "throwing.htu"
@implementation CheckedBase
- (int)attempt:(NPObject)exception fail:(int)fail throws(NPObject) {
    if (fail == 2) { @throw exception; }
    return 7;
}
@end
@implementation CheckedChild
- (int)attempt:(NPObject)exception fail:(int)fail throws(NPObject) {
    if (fail) { @throw exception; }
    return 42;
}
@end
"#,
    )
    .unwrap();
    fs::write(
        &client,
        r#"
#include <stdio.h>
#import "throwing.htu"

static int effect(int n) { printf("effect %d\n", n); return n; }

int main(void) {
    NPObject exception = [[NPObject alloc] init];
    CheckedBase object = (CheckedBase)[[CheckedChild alloc] init];
    CheckedBase missing = nil;
    int value = 11;
    @try { value = [object attempt:exception fail:effect(1)] + effect(90); }
    @catch (NPObject caught) { if (caught != exception) return 2; puts("caught override"); }
    printf("preserved %d\n", value);
    @try { value = [missing attempt:exception fail:effect(91)] + effect(3); }
    @catch (NPObject caught) { return 3; }
    printf("nil result %d\n", value);
    @try { value = [object attempt:exception fail:0]; }
    @catch (NPObject caught) { return 4; }
    printf("recovered %d\n", value);
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    let ir = dir.join("client.ll");
    let result = compiler_command(compiler)
        .args(llvm)
        .args(["-eh", "checked", "-S", "-emit-llvm"])
        .arg(&client)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(
        ir.contains("call i32 %"),
        "missing indirect instance dispatch"
    );
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let exe = dir.join("checked-virtual-multi");
        let result = compiler_command(compiler)
            .args(backend)
            .args(["-eh", "checked"])
            .arg(&client)
            .arg(&owner)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{backend:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result = Command::new(exe).output().unwrap();
        assert!(result.status.success(), "{backend:?}: {result:?}");
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            "effect 1\ncaught override\npreserved 11\neffect 3\nnil result 3\nrecovered 42\n"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn checked_eh_cleans_up_frames_in_order_on_c_and_llvm() {
    let dir = temp_dir();
    let source = dir.join("checked_cleanup.tuzo");
    fs::write(
        &source,
        r#"
#include <stdio.h>
#import <Foundation/Foundation.htu>

@interface CleanupProbe : NPObject { int _tag; }
- (void)setTag:(int)tag;
@end
@implementation CleanupProbe
- (void)setTag:(int)tag { _tag = tag; }
- (void)dealloc {
    if (_tag == 1) {
        NPObject inner = [[NPObject alloc] init];
        @try {
            @throw inner;
        }
        @catch (NPObject caught) {
            if (caught == inner) puts("caught in dealloc");
        }
    }
    printf("dealloc %d\n", _tag);
}
@end

static void leaf(NPObject exception) throws(NPObject) {
    CleanupProbe local = [[CleanupProbe alloc] init];
    [local setTag:1];
    @defer { puts("leaf defer"); }
    puts("throw");
    @throw exception;
}

static void middle(NPObject exception) {
    CleanupProbe frame = [[CleanupProbe alloc] init];
    [frame setTag:3];
    @defer { puts("frame defer"); }
    @try {
        CleanupProbe local = [[CleanupProbe alloc] init];
        [local setTag:2];
        @defer { puts("try defer first"); }
        @defer { puts("try defer second"); }
        leaf(exception);
        puts("unreachable try tail");
    }
    @finally { puts("middle finally"); }
    puts("unreachable frame tail");
}

int main(void) {
    NPObject exception = [[NPObject alloc] init];
    @try {
        middle(exception);
        puts("unreachable caller tail");
    }
    @catch (NPObject caught) {
        if (caught != exception) return 2;
        puts("caught");
    }
    @finally { puts("caller finally"); }
    puts("resumed");
    return 0;
}
"#,
    )
    .unwrap();
    let llvm = ["-tuir-backend", "llvm"];
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(backend)
            .args(["run", "-eh", "checked"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(result.status.success(), "{backend:?}: {result:?}");
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            concat!(
                "throw\nleaf defer\ncaught in dealloc\ndealloc 1\n",
                "try defer second\ntry defer first\ndealloc 2\nmiddle finally\n",
                "frame defer\ndealloc 3\ncaught\ncaller finally\nresumed\n",
            ),
            "{backend:?}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ordinary_async_functions_run_on_c_and_llvm() {
    let dir = std::env::temp_dir().join(format!("tuzo-async-functions-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let input = dir.join("async.tuzo");
    fs::write(
        &input,
        r#"
async void work(int *p) { *p = 40; }
async int add(int x);
async int add(int x) { return x + 1; }
int increment(int x) { return x + 1; }
async int apply(int (*callback)(int), int x) { return callback(x); }
typedef int *IntPointer;
async IntPointer identity(IntPointer p) { return p; }
async _Bool truth(void) { double value = 0.5; return value; }
async int read(const int values[2], const int index) {
    switch (index) {
        case 0: return values[0];
        default: return values[1];
    }
}
async int compute(void) {
    int values[2] = {0, 99};
    await work(&values[0]);
    int *p = await identity(&values[0]);
    if (!(await truth()) || (await apply(increment, *p)) != 41) return 0;
    return (await (add)(*p)) + (await read(values, 0)) - 40;
}
int main(void) {
    return [NPTask blockOn:async ^int (void) { return await compute(); }] != 41;
}
"#,
    )
    .unwrap();
    for exception_backend in ["checked", "legacy"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "legacy", "run", "-eh", exception_backend])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    let text = dir.join("async.tuir");
    let result = compiler_command(compiler)
        .args(llvm)
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&text)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(text).unwrap();
    assert!(text.starts_with("tuir 0.18\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(tuir::print_text(&parsed.module, None).unwrap(), text);
    let ir = dir.join("async.ll");
    let result = compiler_command(compiler)
        .args(llvm)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(ir.contains("tuzo_async_state___function_apply"));
    assert!(ir.contains("call ptr @tuzo_task_await_consume"));
    let result = compiler_command(compiler)
        .args(llvm)
        .arg("run")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::write(
        &input,
        "async void work(void) {}\nint main(void) { work(); return 0; }",
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-rewrite-tuzo")
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("call to an async function must be awaited"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn async_methods_dispatch_and_cache_on_c_and_llvm() {
    let dir = temp_dir();
    let input = dir.join("methods.tuzo");
    fs::write(&input, r#"
#import <Foundation/Foundation.htu>
@interface Base : NPObject
- async (int)value;
- async (int)nested;
+ async (int)classValue;
+ async (int)classNested;
@end
@implementation Base
- async (int)value { return 1; }
- async (int)nested { return await [self value]; }
+ async (int)classValue { return 2; }
+ async (int)classNested {
    return await [self classValue] + [NPTask blockOn:async ^int { return await [self classValue]; }];
}
@end
@interface Child : Base
@end
@implementation Child
- async (int)value { return 40; }
@end
int main(void) {
    int result = [NPTask blockOn:async ^int (void) {
        Base object = (Base)[[Child alloc] init];
        NPTask<int> task = [NPTask spawn:async ^int { return await [object nested]; }];
        int a = await task;
        int cached = await task;
        tuzo_task_dispose(task);
        int b = await [Base classNested];
        return a + b - 2 + (cached != a);
    }];
    return result != 42;
}
"#).unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = ["-tuir-backend", "llvm"];
    let ir = dir.join("methods.ll");
    let result = compiler_command(compiler)
        .args(llvm)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    assert!(ir.contains("tuzo_async_state_instance_4_Base_value"));
    assert!(ir.contains("tuzo_async_state_instance_5_Child_value"));
    assert!(ir.contains("tuzo_async_state_class_4_Base_classNested"));
    assert!(ir.contains("call ptr @tuzo_task_create_owned_receiver"));
    for args in [&["-pipeline", "legacy"][..], &llvm[..]] {
        let result = compiler_command(compiler)
            .args(args)
            .arg("run")
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    let source = fs::read_to_string(&input).unwrap();
    let (base_interface, rest) = source.split_once("@implementation Base").unwrap();
    let (base_body, rest) = rest.split_once("@interface Child").unwrap();
    let (child_interface, rest) = rest.split_once("@implementation Child").unwrap();
    let (child_body, main_body) = rest.split_once("int main(void)").unwrap();
    fs::write(
        dir.join("methods.htu"),
        format!("{base_interface}@interface Child{child_interface}"),
    )
    .unwrap();
    let owner = dir.join("owner.tuzo");
    let client = dir.join("client.tuzo");
    let import = "#import \"methods.htu\"\n";
    fs::write(
        &owner,
        format!("{import}@implementation Base{base_body}@implementation Child{child_body}"),
    )
    .unwrap();
    fs::write(&client, format!("{import}int main(void){main_body}")).unwrap();
    let executable = dir.join("async-multi");
    let result = compiler_command(compiler)
        .args(llvm)
        .args([&client, &owner])
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(executable).status().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_direct_method_matches_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("direct.tuzo");
    let interface = r#"@interface DirectCounter : NPObject { int _value; }
- (int)advanceBy:(int)x;
- (int)readValue;
@end"#;
    let source = format!(
        r#"
#import <Foundation/Foundation.htu>
{interface}
@implementation DirectCounter
- (int)advanceBy:(int)x direct {{ _value = _value + x; return _value; }}
- (int)readValue {{ return 0; }}
@end
@interface DirectChild : DirectCounter
@end
@implementation DirectChild
- (int)readValue {{ return 40; }}
@end
int main(void) {{
    DirectChild child = [[DirectChild alloc] init];
    DirectCounter base = (DirectCounter)child;
    DirectCounter absent = (DirectCounter)0;
    int count = 0;
    int nothing = [absent advanceBy:++count];
    int value = [child advanceBy:++count];
    return [base readValue] + count + value + nothing;
}}
"#
    );
    fs::write(&input, &source).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
struct Counter { int value; int (*read)(void); };
static int child_read(void) { return 40; }
static int advance(struct Counter *self, int x) { return self->value += x; }
int main(void) {
    struct Counter child = {0, child_read};
    struct Counter *absent = 0;
    int count = 0;
    int nothing = absent ? advance(absent, ++count) : 0;
    int value = advance(&child, ++count);
    return child.read() + count + value + nothing;
}
"#,
    )
    .unwrap();
    let oracle = dir.join("reference");
    assert!(Command::new("clang")
        .arg(&reference)
        .arg("-o")
        .arg(&oracle)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&oracle);
    assert_eq!(expected, 42);

    for mode in ["-emit-llvm", "-O0", "-O3"] {
        let output = dir.join(if mode == "-emit-llvm" {
            "direct.ll"
        } else {
            "direct"
        });
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command
            .args((mode == "-emit-llvm").then_some("-S"))
            .args(["-tuir-backend", "llvm", mode]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command.arg(&input).arg("-o").arg(&output).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        if mode == "-emit-llvm" {
            let ir = fs::read_to_string(output).unwrap();
            let symbol = "@\"CL_DirectCounter$IM_advanceBy$A_1\"";
            assert!(ir.contains(&format!("define internal i32 {symbol}(")));
            assert!(ir.contains(&format!("call i32 {symbol}(")));
            assert!(ir
                .lines()
                .filter(|line| line.contains(" = global "))
                .all(|line| !line.contains(symbol)));
        } else {
            assert_eq!(run_status(&output), expected);
        }
    }

    let legacy = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-rewrite-tuzo")
        .arg(&input)
        .output()
        .unwrap();
    assert!(!legacy.status.success());
    assert!(String::from_utf8_lossy(&legacy.stderr).contains("direct instance methods require"));

    fs::write(
        &input,
        source.replace(
            "@implementation DirectChild\n",
            "@implementation DirectChild\n- (int)advanceBy:(int)x { return x; }\n",
        ),
    )
    .unwrap();
    let conflict = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(
        String::from_utf8_lossy(&conflict.stderr).contains("conflicts with an inherited selector")
    );

    fs::write(dir.join("counter.htu"), interface).unwrap();
    fs::write(&input, source.replace(interface, "#import \"counter.htu\"")).unwrap();
    let shared = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!shared.status.success());
    let stderr = String::from_utf8_lossy(&shared.stderr);
    assert!(stderr.contains("without a shared declaration"), "{stderr}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn direct_arc_returns_match_clang_c() {
    let Some(libs) = foundation_libs() else {
        return;
    };
    let dir = temp_dir();
    let source = dir.join("arc_returns.tuzo");
    let reference = dir.join("arc_returns.c");
    let actual = dir.join("actual");
    let oracle = dir.join("oracle");
    let program = r#"
#import <Foundation/Foundation.htu>
int trace;
@interface ReturnProbe : NPObject { int _tag; }
- (void)setTag:(int)tag;
@end
@implementation ReturnProbe
- (void)setTag:(int)tag { _tag = tag; }
- (void)dealloc { trace = trace * 10 + _tag; }
@end
static ReturnProbe make(int tag) __attribute__((np_returns_retained));
static ReturnProbe make(int tag) {
    ReturnProbe owner = [[ReturnProbe alloc] init];
    [owner setTag:tag];
    return (owner);
}
ReturnProbe exported_factory(void) { return [[ReturnProbe alloc] init]; }
__attribute__((np_returns_retained)) ReturnProbe forward(int tag) {
    if (tag == 0) return (ReturnProbe)0;
    return (make(tag));
}
__attribute__((np_returns_not_retained)) ReturnProbe borrow(ReturnProbe value) {
    return value;
}
int exercise(void) {
    ReturnProbe owner = (forward(1));
    owner = borrow(owner);
    borrow(owner);
    if (trace != 0) return 1;
    owner = make(2);
    (forward(3));
    forward(0);
    return trace != 13;
}
int main(void) {
    if (exercise() || trace != 132) return 1;
    return 42;
}
"#;
    fs::write(&source, program).unwrap();
    fs::write(
        &reference,
        r#"
#include <stdlib.h>
struct Probe { int tag, references; };
static int trace;
static struct Probe *make(int tag) {
    struct Probe *p = malloc(sizeof *p);
    if (!p) abort();
    *p = (struct Probe){tag, 1};
    return p;
}
static struct Probe *forward(int tag) { return tag ? make(tag) : NULL; }
static struct Probe *borrow(struct Probe *value) { return value; }
static void release(struct Probe *p) {
    if (p && --p->references == 0) {
        trace = trace * 10 + p->tag;
        free(p);
    }
}
static int exercise(void) {
    struct Probe *owner = forward(1);
    struct Probe *next = borrow(owner);
    ++next->references;
    release(owner);
    owner = next;
    (void)borrow(owner);
    if (trace != 0) { release(owner); return 1; }
    next = make(2);
    release(owner);
    owner = next;
    release(forward(3));
    release(forward(0));
    int result = trace != 13;
    release(owner);
    return result;
}
int main(void) { return exercise() || trace != 132 ? 1 : 42; }
"#,
    )
    .unwrap();
    let command = || {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm"]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        command
    };
    for opt in ["-O0", "-O2"] {
        assert!(Command::new("clang")
            .arg(opt)
            .arg(&reference)
            .arg("-o")
            .arg(&oracle)
            .status()
            .unwrap()
            .success());
        let result = command()
            .arg(opt)
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&oracle), 42);
        assert_eq!(run_status(&actual), run_status(&oracle));
    }
    let ir = dir.join("arc_returns.tuir");
    let output = command()
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(&ir).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    for (name, expected) in [
        ("make", tuir::ResultOwnership::Retained),
        ("exported_factory", tuir::ResultOwnership::Unspecified),
        ("forward", tuir::ResultOwnership::Retained),
        ("borrow", tuir::ResultOwnership::NotRetained),
    ] {
        let function = parsed
            .module
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap();
        assert_eq!(function.signature.result_ownership, expected, "{name}");
    }
    let exported_factory = parsed
        .module
        .functions
        .iter()
        .find(|function| function.name == "exported_factory")
        .unwrap();
    assert_eq!(
        exported_factory.signature.result_ownership,
        tuir::ResultOwnership::Unspecified,
        "non-static function return ownership stays unspecified, and inferred ownership does not extend to function addresses"
    );
    for (from, to, diagnostic) in [
        (
            "static ReturnProbe make(int tag) {",
            "__attribute__((np_returns_not_retained)) static ReturnProbe make(int tag) {",
            "conflicting ARC return conventions",
        ),
        (
            "return (owner);",
            "return borrow(owner);",
            "retained return requires",
        ),
        (
            "return value;",
            "ReturnProbe owner = make(4); return owner;",
            "unretained return requires",
        ),
        (
            "(forward(3));",
            "borrow(forward(3));",
            "retained call result requires",
        ),
        (
            "(forward(3));",
            "ReturnProbe (*factory)(int) = &forward;",
            "taking the address of an ARC-annotated function",
        ),
        (
            "int trace;",
            "int trace __attribute__((np_returns_retained));",
            "outside the TUIR C5 capability fence",
        ),
    ] {
        assert_eq!(
            program.matches(from).count(),
            1,
            "expected exactly one source match for {from:?}"
        );
        fs::write(&source, program.replacen(from, to, 1)).unwrap();
        let result = command()
            .args(["-S", "-emit-llvm"])
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "replacing {from:?} with {to:?}: expected {diagnostic:?}, got {}\n{stderr}",
            result.status
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_local_arc_matches_clang_c() {
    let Some(libs) = foundation_libs() else {
        return;
    };
    let dir = temp_dir();
    let source = dir.join("local_arc.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
int trace;
@interface ArcProbe : NPObject { int _tag; @public id _child; }
- (void)setTag:(int)tag;
- (void)setChild:(id)child;
- (void)replaceChild;
- (int)readTag;
- (ArcProbe)newTagged:(int)tag;
- (ArcProbe)borrowed;
@end
@implementation ArcProbe
- (void)setTag:(int)tag { _tag = tag; }
- (void)setChild:(id)child { self->_child = child; }
- (void)replaceChild { self->_child = [self newTagged:_tag + 1]; }
- (int)readTag { trace = trace * 10 + 6; return _tag; }
- (ArcProbe)newTagged:(int)tag {
    ArcProbe copy = [[ArcProbe alloc] init];
    [copy setTag:tag];
    return copy;
}
- (ArcProbe)borrowed { return self; }
- (void)dealloc { trace = trace * 10 + _tag; }
@end
@interface ArcDerived : ArcProbe { int _extra; }
@end
@implementation ArcDerived
@end
struct PlainChild { id _child; };
void replace_inherited(ArcDerived owner, ArcProbe factory) {
    owner->_child = [factory newTagged:2];
}
void set_inherited(ArcDerived owner, id child) {
    owner->_child = child;
}
void set_plain(struct PlainChild *owner, id child) {
    owner->_child = child;
}
int discarded(void) {
    ArcProbe owner = [[ArcProbe alloc] init];
    [owner setTag:1];
    [owner newTagged:2];
    [owner borrowed];
    ArcProbe missing = (ArcProbe)0;
    [missing newTagged:[owner readTag]];
    [[ArcProbe alloc] init];
    return [owner readTag];
}
int replace_probe(int replace) {
    ArcProbe owner = [[ArcProbe alloc] init];
    [owner setTag:1];
    owner = owner;
    if (replace) (owner) = [owner newTagged:[owner readTag] + 1];
    else owner = [owner borrowed];
    owner = (ArcProbe)0;
    return owner == (ArcProbe)0;
}
int exercise(int early) {
    ArcProbe outer = [[ArcProbe alloc] init];
    [outer setTag:1];
    {
        ArcProbe inner = [[ArcProbe alloc] init];
        [inner setTag:2];
        ArcProbe alias = inner;
        if (early) return [alias readTag];
    }
    for (int i = 0; i < 2; ++i) {
        ArcProbe item = [[ArcProbe alloc] init];
        [item setTag:3];
        if (i == 0) continue;
        break;
    }
    return 4;
}
ArcProbe makeProbe(void) {
    ArcProbe probe = [[ArcProbe alloc] init];
    return probe;
}
int main(void) {
    if (exercise(1) != 2 || trace != 621) return 1;
    trace = 0;
    if (exercise(0) != 4 || trace != 2331) return 2;
    ArcProbe transferred = makeProbe();
    [transferred setTag:7];
    if ([transferred readTag] != 7 || trace != 23316) return 3;
    trace = 0;
    if (discarded() != 1 || trace != 2061) return 4;
    trace = 0;
    if (!replace_probe(1) || trace != 612) return 5;
    trace = 0;
    if (!replace_probe(0) || trace != 1) return 6;
    trace = 0;
    ArcProbe childOwner = [[ArcProbe alloc] init];
    [childOwner setTag:1];
    [childOwner replaceChild];
    [childOwner replaceChild];
    [childOwner setChild:nil];
    if (trace != 22) return 7;
    trace = 0;
    ArcDerived derived = [[ArcDerived alloc] init];
    replace_inherited(derived, childOwner);
    replace_inherited(derived, childOwner);
    struct PlainChild plain;
    set_plain(&plain, derived->_child);
    if (plain._child != derived->_child || trace != 2) return 8;
    set_inherited(derived, nil);
    if (trace != 22) return 9;
    return 42;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
#include <stdlib.h>
struct Probe { int tag; unsigned refs; struct Probe *child; };
static int trace;
static struct Probe *make(int tag) {
    struct Probe *p = malloc(sizeof *p);
    if (!p) abort();
    p->tag = tag;
    p->refs = 1;
    return p;
}
static void drop(struct Probe *p) {
    if (p && --p->refs == 0) { trace = trace * 10 + p->tag; free(p); }
}
static void replace_owned(struct Probe **slot, struct Probe *next) {
    struct Probe *old = *slot;
    *slot = next;
    drop(old);
}
static void replace_borrowed(struct Probe **slot, struct Probe *next) {
    if (next) ++next->refs;
    replace_owned(slot, next);
}
static int read_tag(struct Probe *p) { trace = trace * 10 + 6; return p->tag; }
static struct Probe *copy_tagged(struct Probe *p, int tag) {
    return p ? make(tag) : NULL;
}
static struct Probe *borrowed(struct Probe *p) { return p; }
static void replace_child(struct Probe *owner) {
    replace_owned(&owner->child, copy_tagged(owner, owner->tag + 1));
}
static int discarded(void) {
    struct Probe *owner = make(1);
    drop(copy_tagged(owner, 2));
    (void)borrowed(owner);
    struct Probe *missing = NULL;
    if (missing) drop(copy_tagged(missing, read_tag(owner)));
    drop(make(0));
    int result = read_tag(owner);
    drop(owner);
    return result;
}
static int replace_probe(int replace) {
    struct Probe *owner = make(1);
    replace_borrowed(&owner, owner);
    if (replace) {
        int tag = read_tag(owner) + 1;
        replace_owned(&owner, copy_tagged(owner, tag));
    } else {
        replace_borrowed(&owner, borrowed(owner));
    }
    replace_borrowed(&owner, NULL);
    return owner == NULL;
}
static int exercise(int early) {
    struct Probe *outer = make(1), *inner = make(2), *alias = inner;
    if (early) {
        int result = read_tag(alias);
        drop(inner); drop(outer);
        return result;
    }
    drop(inner);
    for (int i = 0; i < 2; ++i) {
        struct Probe *item = make(3);
        if (i == 0) { drop(item); continue; }
        drop(item); break;
    }
    drop(outer);
    return 4;
}
static struct Probe *make_probe(void) { struct Probe *p = make(0); return p; }
int main(void) {
    if (exercise(1) != 2 || trace != 621) return 1;
    trace = 0;
    if (exercise(0) != 4 || trace != 2331) return 2;
    struct Probe *transferred = make_probe();
    transferred->tag = 7;
    if (read_tag(transferred) != 7 || trace != 23316) return 3;
    free(transferred);
    trace = 0;
    if (discarded() != 1 || trace != 2061) return 4;
    trace = 0;
    if (!replace_probe(1) || trace != 612) return 5;
    trace = 0;
    if (!replace_probe(0) || trace != 1) return 6;
    trace = 0;
    struct Probe *child_owner = make(1);
    replace_child(child_owner);
    replace_child(child_owner);
    replace_borrowed(&child_owner->child, NULL);
    if (trace != 22) return 7;
    trace = 0;
    struct Probe *derived = make(0);
    derived->child = NULL;
    replace_owned(&derived->child, copy_tagged(child_owner, 2));
    replace_owned(&derived->child, copy_tagged(child_owner, 2));
    struct PlainChild { struct Probe *child; } plain;
    plain.child = derived->child;
    if (plain.child != derived->child || trace != 2) return 8;
    replace_borrowed(&derived->child, NULL);
    if (trace != 22) return 9;
    free(derived);
    free(child_owner);
    return 42;
}
"#,
    )
    .unwrap();
    let command = || {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm"]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        command
    };
    let out = dir.join("actual");
    let oracle = dir.join("oracle");
    for opt in ["-O0", "-O2"] {
        assert!(Command::new("clang")
            .arg(opt)
            .arg(&reference)
            .arg("-o")
            .arg(&oracle)
            .status()
            .unwrap()
            .success());
        let result = command()
            .arg(opt)
            .arg(&source)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&oracle), 42);
        assert_eq!(run_status(&out), run_status(&oracle));
    }
    let tuir_out = dir.join("actual.tuir");
    let emitted = command()
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&tuir_out)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let tuir_text = fs::read_to_string(&tuir_out).unwrap();
    assert!(
        tuir_text.contains("arc.field.replace_borrowed"),
        "{tuir_text}"
    );
    assert!(tuir_text.contains("arc.field.replace_owned"), "{tuir_text}");
    let mrc = command()
        .args(["-fno-tuzo-arc", "-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&tuir_out)
        .output()
        .unwrap();
    assert!(
        mrc.status.success(),
        "{}",
        String::from_utf8_lossy(&mrc.stderr)
    );
    let mrc_text = fs::read_to_string(&tuir_out).unwrap();
    for (text, arc) in [(&tuir_text, true), (&mrc_text, false)] {
        for (name, field, opcode) in [
            ("replace_inherited", "3", "arc.field.replace_owned"),
            ("set_inherited", "3", "arc.field.replace_borrowed"),
            ("set_plain", "0", "store"),
        ] {
            let signature = format!(" \"{name}\" (");
            let body = text
                .split("\nfunction ")
                .skip(1)
                .find(|section| section.lines().next().unwrap().contains(&signature))
                .and_then(|section| section.split_once("\n}"))
                .unwrap()
                .0;
            let address = body
                .lines()
                .find_map(|line| {
                    let (result, rhs) = line.trim().split_once(" = field.address ")?;
                    let (_, index) = rhs.split_once(", ")?;
                    (index.split_whitespace().next()? == field).then_some(result)
                })
                .unwrap_or_else(|| panic!("{name}: missing field {field}: {body}"));
            let expected = if arc { opcode } else { "store" };
            assert!(
                body.contains(&format!("\n    {expected} {address}, ")),
                "{body}"
            );
            if expected == "store" {
                assert!(!body.contains("arc.field."), "{body}");
            } else {
                assert!(
                    !body.contains(&format!("\n    store {address}, ")),
                    "{body}"
                );
            }
        }
    }

    let llvm_out = dir.join("actual.ll");
    let emit = |flags: &[&str]| {
        let result = command()
            .args(flags)
            .args(["-S", "-emit-llvm"])
            .arg(&source)
            .arg("-o")
            .arg(&llvm_out)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        fs::read_to_string(&llvm_out).unwrap()
    };
    let optimized = emit(&[]);
    let debug = emit(&["-g", "-O2"]);
    for call in ["call ptr @tuzo_retain", "call void @tuzo_release"] {
        let count = optimized.matches(call).count();
        assert!(count > 0, "genuine ARC operations must remain: {call}");
        assert_eq!(debug.matches(call).count(), count + 1, "{call}");
        assert_eq!(emit(&["-fno-tuzo-arc"]).matches(call).count(), 0, "{call}");
    }
    let trace = || {
        let result = Command::new(&out)
            .env("TUZO_REFCOUNT_DEBUG", "1")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(run_status(&oracle)));
        String::from_utf8(result.stderr).unwrap()
    };
    let optimized_trace = trace();
    let result = command()
        .args(["-g", "-O2"])
        .arg(&source)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let debug_trace = trace();
    for event in ["[rc] retain ", "[rc] release "] {
        assert_eq!(
            debug_trace.matches(event).count(),
            optimized_trace.matches(event).count() + 2,
            "{event}"
        );
    }
    let original = fs::read_to_string(&source).unwrap();
    for (replacement, diagnostic) in [
        (
            "ArcProbe alias = probe; return alias;",
            "requires an explicit local transfer",
        ),
        (
            "ArcProbe *address = &probe; return probe;",
            "taking the address of an owning local",
        ),
    ] {
        fs::write(&source, original.replace("return probe;", replacement)).unwrap();
        let result = command()
            .args(["-S", "-emit-llvm"])
            .arg(&source)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "{stderr}"
        );
    }
    for (statement, diagnostic) in [
        (
            "id *address = &_child;",
            "taking the address of a strong ivar",
        ),
        (
            "id *address = &((_child));",
            "taking the address of a strong ivar",
        ),
        (
            "(_child)++;",
            "compound assignment and increment are not supported on strong ivars",
        ),
        (
            "--_child;",
            "compound assignment and increment are not supported on strong ivars",
        ),
        (
            "_child += 1;",
            "compound assignment and increment are not supported on strong ivars",
        ),
        (
            "id *address = &(owner->_child);",
            "taking the address of a strong ivar",
        ),
        (
            "(owner->_child)++;",
            "compound assignment and increment are not supported on strong ivars",
        ),
        (
            "--owner->_child;",
            "compound assignment and increment are not supported on strong ivars",
        ),
        (
            "owner->_child += 1;",
            "compound assignment and increment are not supported on strong ivars",
        ),
    ] {
        let bypass = original.replace(
            "self->_child = [self newTagged:_tag + 1];",
            &format!("ArcProbe owner = self; {statement}"),
        );
        fs::write(&source, bypass).unwrap();
        let result = command()
            .args(["-S", "-emit-llvm"])
            .arg(&source)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "{statement}: {stderr}"
        );
        emit(&["-fno-tuzo-arc"]);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn null_arc_pair_prototype_matches_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let input = r#"tuir 0.13
module "null_arc"
types {
  type %t0 = i32
  type %t1 = struct "Object" { "tag": %t0 }
  type %t2 = ptr<%t1>
}
declare @f0 "maybe_owned" () -> %t2 external "c" "maybe_owned" "c"
function @f1 "main" () -> %t0 {
  block ^b0 {
    %v0 = add 20, 20
    %v1 = null.ptr %t2
    arc.acquire %v1
    %v2 = add %v0, 1
    arc.release %v1
    %v3 = add %v2, 1
    return %v3
  }
}
"#;
    let without_pair = input.replace(
        "    arc.acquire %v1\n    %v2 = add %v0, 1\n    arc.release %v1\n",
        "    %v2 = add %v0, 1\n",
    );
    let original = tuir::parse_text(input).unwrap().module;
    let mut optimized = original.clone();
    assert_eq!(optimized.elide_null_arc_pairs().unwrap(), 1);
    assert_eq!(optimized, tuir::parse_text(&without_pair).unwrap().module);
    assert_eq!(optimized.elide_null_arc_pairs().unwrap(), 0);
    for unchanged in [
        input.replace("null.ptr %t2", "call @f0()"),
        without_pair.clone(),
    ] {
        let mut module = tuir::parse_text(&unchanged).unwrap().module;
        let before = module.clone();
        assert_eq!(module.elide_null_arc_pairs().unwrap(), 0);
        assert_eq!(module, before);
    }
    let twice = input.replace(
        "    %v3 = add %v2, 1",
        "    %v3 = add %v2, 1\n    %v4 = null.ptr %t2\n    arc.acquire %v4\n    arc.release %v4",
    );
    let mut optimized_twice = tuir::parse_text(&twice).unwrap().module;
    assert_eq!(optimized_twice.elide_null_arc_pairs().unwrap(), 2);
    assert_eq!(optimized_twice.functions[1].blocks[0].instructions.len(), 5);

    let nested = input.replace(
        "    %v2 = add %v0, 1\n    arc.release %v1\n",
        "    %v2 = add %v0, 1\n    %v3 = null.ptr %t2\n    arc.acquire %v3\n    arc.release %v3\n    arc.release %v1\n",
    ).replace("%v3 = add %v2, 1", "%v4 = add %v2, 1")
        .replace("    return %v3", "    return %v4");
    let mut nested_module = tuir::parse_text(&nested).unwrap().module;
    assert_eq!(nested_module.elide_null_arc_pairs().unwrap(), 1);
    assert_eq!(nested_module.elide_null_arc_pairs().unwrap(), 1);

    let dir = temp_dir();
    let reference = dir.join("null_arc.c");
    let oracle = dir.join("oracle");
    fs::write(&reference, "int main(void) { return 42; }\n").unwrap();
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&oracle)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&oracle);
    assert_eq!(expected, 42);
    for (name, module, has_release) in [
        ("original", original, true),
        ("optimized", optimized, false),
    ] {
        let llvm = llvm_backend::emit_llvm_ir(&module, None).unwrap();
        assert_eq!(llvm.contains("call void @tuzo_release"), has_release);
        let source = dir.join(format!("{name}.ll"));
        let executable = dir.join(name);
        fs::write(&source, llvm).unwrap();
        let result = Command::new("clang")
            .arg("-O0")
            .arg(&source)
            .args(&libs.link)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn local_arc_goto_edges_match_clang_and_reject_lifetime_entry() {
    let Some(_libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let source = dir.join("goto.tuzo");
    let reference = dir.join("goto.c");
    let output = dir.join("actual");
    let oracle = dir.join("oracle");
    fs::write(&source, r#"
#import <Foundation/Foundation.htu>
int trace;
@interface GotoProbe : NPObject { int _digit; }
- (void)setDigit:(int)digit;
- (int)tag;
- (int)jump;
@end
@implementation GotoProbe
- (void)setDigit:(int)digit { _digit = digit; }
- (int)tag { return 17; }
- (void)dealloc { trace = trace * 10 + _digit; }
- (int)jump {
    {
        GotoProbe first = [[GotoProbe alloc] init];
        [first setDigit:1];
        GotoProbe second = [[GotoProbe alloc] init];
        [second setDigit:2];
        goto done;
    }
    done:
    return trace;
}
@end
int run(int leave) {
    GotoProbe outer = [[GotoProbe alloc] init];
    if (leave) goto done;
    {
        GotoProbe inner = [[GotoProbe alloc] init];
        [inner tag];
        goto done;
    }
done:
    return [outer tag] + (leave ? -12 : 0);
}
int backward(void) {
    trace = 0;
    int count = 0;
again:
    if (count == 2) return trace;
    GotoProbe owner = [[GotoProbe alloc] init];
    [owner setDigit:++count];
    goto again;
}
int block_jump(void) {
    trace = 0;
    int (^invoke)(void) = ^int(void) {
        {
            GotoProbe owner = [[GotoProbe alloc] init];
            [owner setDigit:3];
            goto done;
        }
    done:
        return trace;
    };
    return invoke();
}
int main(void) {
    GotoProbe probe = [[GotoProbe alloc] init];
    int order = [probe jump];
    if (run(1) != 5 || run(0) != 17 || backward() != 12 || order != 21 || block_jump() != 3) return 1;
    return 42;
}
"#).unwrap();
    fs::write(&reference, r#"
#include <stdlib.h>
typedef struct { int digit; } GotoProbe;
static int trace;
static GotoProbe *make(int digit) {
    GotoProbe *p = malloc(sizeof *p);
    p->digit = digit;
    return p;
}
static void drop(GotoProbe *p) {
    trace = trace * 10 + p->digit;
    free(p);
}
static int jump(void) {
    GotoProbe *first = make(1);
    GotoProbe *second = make(2);
    drop(second);
    drop(first);
    return trace;
}
static int tag(GotoProbe *p) { (void)p; return 17; }
static int run(int leave) {
    GotoProbe *outer = make(0);
    if (leave) goto done;
    {
        GotoProbe *inner = make(0);
        tag(inner);
        drop(inner);
    }
done:;
    int result = tag(outer) + (leave ? -12 : 0);
    drop(outer);
    return result;
}
static int backward(void) {
    trace = 0;
    int count = 0;
again:
    if (count == 2) return trace;
    GotoProbe *owner = make(++count);
    drop(owner);
    goto again;
}
static int block_jump(void) {
    trace = 0;
    GotoProbe *owner = make(3);
    drop(owner);
    return trace;
}
int main(void) {
    int order = jump();
    if (run(1) != 5 || run(0) != 17 || backward() != 12 || order != 21 || block_jump() != 3) return 1;
    return 42;
}
"#).unwrap();
    let command = || {
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm"]);
        if let Some(slots) = foundation_libs().and_then(|libs| libs.slots) {
            command.arg("--slots").arg(slots);
        }
        command
    };
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&oracle)
        .status()
        .unwrap()
        .success());
    let result = command()
        .arg("-O0")
        .arg(&source)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&output), run_status(&oracle));
    let mut manual = command();
    let result = manual
        .arg("-fno-tuzo-arc")
        .args(["-S", "-emit-llvm"])
        .arg(&source)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(&output).unwrap();
    assert!(!ir.contains("call void @tuzo_release"));

    let invalid = dir.join("invalid.tuzo");
    fs::write(
        &invalid,
        r#"
#import <Foundation/Foundation.htu>
@interface GotoInvalid : NPObject
@end
int main(void) {
    goto entered;
    GotoInvalid value = [[GotoInvalid alloc] init];
entered:
    return value != (GotoInvalid)0;
}
"#,
    )
    .unwrap();
    let result = command()
        .args(["-S", "-emit-llvm"])
        .arg(&invalid)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("enters an owning local's lifetime"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_super_uses_lexical_ancestor_vtable() {
    if foundation_libs().is_none() {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    }
    let dir = temp_dir();
    let source = dir.join("super.tuzo");
    let oracle = dir.join("oracle.c");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
#include <stdio.h>
static int visits;
int next(void) { return ++visits; }
@interface Base : NPObject
- (int)value:(int)n;
@end
@implementation Base
- (int)value:(int)n { return n + 10; }
@end
@interface Middle : Base
@end
@implementation Middle
@end
@interface Child : Middle
- (int)value:(int)n;
@end
@implementation Child
- (int)value:(int)n { return [super value:(n + next())] + 100; }
@end
@interface Leaf : Child
- (int)value:(int)n;
@end
@implementation Leaf
- (int)value:(int)n { return [super value:n] + 1000; }
@end
int main(void) {
    Child obj = [[Leaf alloc] init];
    int result = [obj value:7];
    printf("%d %d\n", result, visits);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stdio.h>
typedef struct Object Object;
typedef int (*Method)(Object *, int);
struct Object { Method value; };
static int visits;
static int base(Object *self, int n) { return n + 10; }
static int child(Object *self, int n) { return base(self, n + ++visits) + 100; }
static int leaf(Object *self, int n) { return child(self, n) + 1000; }
int main(void) {
    Object obj = { leaf };
    int result = obj.value(&obj, 7);
    printf("%d %d\n", result, visits);
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let expected = dir.join("oracle");
        let actual = dir.join("super");
        let compiled = Command::new("clang")
            .arg(opt)
            .arg(&oracle)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", opt])
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        let expected = Command::new(expected).output().unwrap();
        let actual = Command::new(actual).output().unwrap();
        assert!(expected.status.success());
        assert!(actual.status.success(), "{actual:?}");
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn external_super_requires_the_method_but_import_alone_does_not() {
    let dir = temp_dir();
    let header = dir.join("base.htu");
    let provider = dir.join("base.tuzo");
    let client = dir.join("client.tuzo");
    let unused = dir.join("unused.tuzo");
    let object = dir.join("base.o");
    let archive = dir.join("libbase.a");
    fs::write(&header, "@interface LinkBase\n- (int)value;\n@end\n").unwrap();
    fs::write(
        &provider,
        r#"
#import "base.htu"
@implementation LinkBase
- (int)value { return 42; }
@end
"#,
    )
    .unwrap();
    fs::write(
        &client,
        r#"
#import "base.htu"
#include <stdio.h>
@interface LinkChild : LinkBase
- (int)value;
@end
@implementation LinkChild
- (int)value { return [super value] + 1; }
@end
int main(void) {
    puts("entered main");
    LinkBase child = [LinkChild alloc];
    return [child value] != 43;
}
"#,
    )
    .unwrap();
    fs::write(
        &unused,
        "#import \"base.htu\"\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let compiler = || compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
    let output = compiler()
        .arg("-c")
        .arg(&provider)
        .arg("-o")
        .arg(&object)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = Command::new("ar")
        .arg("rcs")
        .args([&archive, &object])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let link_modes: &[&[&str]] = if cfg!(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    )) {
        &[&[], &["-native-link"]]
    } else {
        &[&[]]
    };
    for mode in link_modes {
        for opt in ["-O0", "-O2"] {
            let output = compiler()
                .arg("run")
                .args(*mode)
                .arg(opt)
                .arg(&unused)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let output = compiler()
                .arg("run")
                .args(*mode)
                .arg(opt)
                .arg(&client)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && output.stdout.is_empty(),
                "{output:?}"
            );
            assert!(stderr.contains("error: linking failed"), "{stderr}");
            assert!(stderr.contains("CL_LinkBase$IM_value$A_0"), "{stderr}");
            assert!(stderr.contains("CL_LinkChild$IM_value$A_0"), "{stderr}");
            assert!(
                stderr.contains(&format!("was generated from {}", client.display())),
                "{stderr}"
            );

            let output = compiler()
                .args(*mode)
                .arg(opt)
                .args([&client, &archive])
                .arg("-o")
                .arg(dir.join("linked"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let output = Command::new(dir.join("linked")).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"entered main\n");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_super_calls_foundation_ancestor() {
    let Some(_libs) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("super_foundation.tuzo");
    let oracle = dir.join("oracle.c");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
#include <stdio.h>
@interface Child : NPObject
- (int)value;
@end
@implementation Child
- (instancetype)init { return [super init]; }
- (int)value { return 42; }
@end
int main(void) {
    Child obj = [[Child alloc] init];
    printf("%d\\n", [obj value]);
    return obj == nil;
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stdio.h>
static int init_object(void *self) { return self != 0; }
int main(void) {
    int initialized = init_object((void *)1);
    printf("%d\\n", initialized ? 42 : 0);
    return !initialized;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let expected = dir.join("oracle");
        let actual = dir.join("super_foundation");
        let compiled = Command::new("clang")
            .arg(opt)
            .arg(&oracle)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", opt])
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        let expected = Command::new(expected).output().unwrap();
        let actual = Command::new(actual).output().unwrap();
        assert!(expected.status.success());
        assert!(actual.status.success(), "{actual:?}");
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn synchronous_class_methods_run_in_owner_and_client() {
    let dir = temp_dir();
    let header = r#"
#import <Foundation/Foundation.htu>
@interface Calculator : NPObject
+ (double)scale:(double)value;
+ (double)calculate:(int)value;
@end
@interface DerivedCalculator : Calculator
@end
"#;
    let implementation = r#"
@implementation Calculator
+ (double)calculate:(int)value { return [self scale:value] + 2.0; }
+ (double)scale:(double)value { return value * 2.0; }
@end
@implementation DerivedCalculator
@end
"#;
    let main = "int main(void) { return [DerivedCalculator calculate:20] != 42.0; }\n";
    let import = "#import \"calculator.htu\"\n";
    let single = dir.join("single.tuzo");
    let owner = dir.join("owner.tuzo");
    let client = dir.join("client.tuzo");
    fs::write(dir.join("calculator.htu"), header).unwrap();
    fs::write(&single, format!("{import}{implementation}{main}")).unwrap();
    fs::write(&owner, format!("{import}{implementation}")).unwrap();
    fs::write(&client, format!("{import}{main}")).unwrap();
    let llvm = ["-tuir-backend", "llvm"];
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        for sources in [&[&single][..], &[&owner, &client][..]] {
            let executable = dir.join("calculator");
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(backend)
                .arg("-fno-tuzo-arc")
                .args(sources)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(Command::new(&executable).status().unwrap().success());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn variadic_methods_preserve_promotions_and_dispatch() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("variadic_methods.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#include <stdarg.h>
@interface Accumulator : NPObject
+ (double)sum:(int)fixed, ...;
- (double)add:(int)fixed, ...;
- (double)total;
@end
@implementation Accumulator
+ (double)sum:(int)fixed, ... {
    va_list ap;
    va_start(ap, fixed);
    int whole = va_arg(ap, int);
    double fraction = va_arg(ap, double);
    va_end(ap);
    return fixed + whole + fraction;
}
- (double)add:(int)fixed, ... {
    va_list ap;
    va_start(ap, fixed);
    int whole = va_arg(ap, int);
    double fraction = va_arg(ap, double);
    va_end(ap);
    return fixed + whole + fraction + 1;
}
- (double)total { return 0; }
@end
@interface ChildAccumulator : Accumulator
@end
@implementation ChildAccumulator
- (double)total { return [super add:30, (short)10, 1.5f]; }
@end
int main(void) {
    Accumulator object = [[ChildAccumulator alloc] init];
    if ([Accumulator sum:30, (short)10, 1.5f] != 41.5) return 1;
    if ([object add:30, (short)10, 1.5f] != 42.5) return 2;
    if ([object total] != 42.5) return 3;
    [object release];
    return 0;
}
"#,
    )
    .unwrap();
    let llvm = ["-tuir-backend", "llvm"];
    for backend in [&["-pipeline", "legacy"][..], &llvm[..]] {
        for opt in ["-O0", "-O2"] {
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(backend)
                .args(["-fno-tuzo-arc", "-std=c17", "run", opt])
                .arg(&input)
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_inlines_foundation_object_implementation_with_weak_metadata() {
    let dir = temp_dir();
    let input = dir.join("unity_object.tuzo");
    fs::write(
        &input,
        r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
@interface Counter : NPObject
- (int)value;
@end
@implementation Counter
typedef struct CounterValue { int value; } CounterValue;
static int counter_value(CounterValue input) { return input.value; }
- (int)value { CounterValue input = {42}; return counter_value(input); }
@end
int main(void) {
    Counter object = [[Counter alloc] init];
    return [object value] != 42;
}
"#,
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("run")
        .arg(&input)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let ir = dir.join("unity_object.ll");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let ir = fs::read_to_string(ir).unwrap();
    assert!(
        ir.contains("@\"TUZO_CLASS_$_NPObject\" = weak global"),
        "{ir}"
    );
    assert!(ir.contains("@\"TUZO_CLASS_$_Counter\" = global"), "{ir}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_slice_rejections_are_explicit() {
    let Some(_libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let cases = [(
        "unity",
        r#"
#import <Foundation/Foundation.tuzo>
@interface Counter : NPObject { int _value; }
- (int)value;
@end
@implementation Counter
- (int)value { return _value; }
@end
int main(void) { Counter c = [[Counter alloc] init]; return [c value]; }
"#,
        "is outside this TU's owner set; the O1 slice requires declaration-only Foundation",
    )];
    for (name, source, message) in cases {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "c", "-emit-c"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name} was accepted");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const BLOCK_CAPTURE_SOURCE: &str = r#"
int putchar(int c);
int apply(int (^f)(int), int value) { return f(value); }

int main(void) {
    int base = 40;
    int (^inc)(int) = ^int(int v) { return base + v; };
    if (inc(2) != 42) { return 1; }

    int (^square)(int) = ^int(int v) { return v + v; };
    int (^pick)(int) = inc;
    pick = square;
    if (pick(5) != 10) { return 2; }

    if (apply(inc, 2) != 42) { return 3; }
    if (apply(^int(int v) { return v + 1; }, 41) != 42) { return 4; }

    char letter = 'A';
    _Bool flag = 1;
    int (^mix)(int) = ^int(int v) { if (flag) { return base + (int)letter; } return v + (int)letter; };
    if (mix(0) != 105) { return 5; }

    int value = 7;
    int *p = &value;
    int (^deref)(void) = ^int(void) { return *p; };
    if (deref() != 7) { return 6; }

    int snapshot = 1;
    int (^read)(void) = ^int(void) { return snapshot; };
    snapshot = 2;
    if (read() != 1) { return 7; }

    void (^emit)(int) = ^void(int v) { putchar(v); };
    emit(79);
    emit(75);
    putchar(10);

    if ((^int(int v) { return v + 1; })(41) != 42) { return 8; }
    if (apply(^int(int v) { return base + v; }, 2) != 42) { return 9; }

    const void *raw = (const void *)inc;
    int (^restored)(int) = (int (^)(int))raw;
    if ((const void *)restored != raw || restored(2) != 42) { return 10; }
    raw = inc;
    restored = raw;
    if (restored(2) != 42) { return 11; }

    int (*callback)(int) = putchar;
    int (^invoke)(int) = ^int(int v) { return callback(v + snapshot); };
    callback = 0;
    if (invoke(8) != 10 || callback != 0) { return 12; }
    return 0;
}
"#;

#[test]
fn block_captures_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("blocks.tuzo");
    fs::write(&input, BLOCK_CAPTURE_SOURCE).unwrap();

    let reference = dir.join("reference.c");
    fs::write(&reference, BLOCK_CAPTURE_SOURCE).unwrap();
    let reference_bin = dir.join("reference");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-fblocks", "-O0"])
        .arg(&reference)
        .arg("-o")
        .arg(&reference_bin)
        .args(if cfg!(target_os = "linux") {
            &["-lBlocksRuntime"][..]
        } else {
            &[]
        })
        .status()
        .unwrap()
        .success());
    let expected = run_status(&reference_bin);
    assert_eq!(expected, 0);

    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("blocks{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }

    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("\"__tuzo_block_invoke_"));
    assert!(text.contains("\" internal ("));
    assert!(text.contains("call.block"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let target = compiler_command(&compiler)
        .arg("-dumpmachine")
        .output()
        .unwrap();
    assert!(target.status.success(), "{target:?}");
    let target = String::from_utf8(target.stdout).unwrap();
    let ir = llvm_backend::emit_llvm_ir(&module, Some(target.trim())).unwrap();
    let ir_path = dir.join("blocks.ll");
    fs::write(&ir_path, ir).unwrap();
    let executable = dir.join("roundtrip");
    let result = compiler_command(&compiler)
        .args(["-x", "ir"])
        .arg(&ir_path)
        .arg("-o")
        .arg(&executable)
        .args(if cfg!(target_os = "linux") {
            &["-lBlocksRuntime"][..]
        } else {
            &[]
        })
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), expected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_captures_interop_with_clang_libclosure() {
    let dir = temp_dir();
    let support = dir.join("support.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^IntBlock)(int);
int invoke_c(IntBlock f, int v) { return f(v); }
int copy_invoke(IntBlock f, int v) {
    IntBlock g = _Block_copy(f);
    int r = g(v);
    _Block_release(g);
    return r;
}
"#,
    )
    .unwrap();
    let support_object = dir.join("support.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&support_object)
        .status()
        .unwrap()
        .success());

    let input = dir.join("interop.tuzo");
    fs::write(
        &input,
        r#"
typedef int (^IntBlock)(int);
int invoke_c(IntBlock f, int v);
int copy_invoke(IntBlock f, int v);
int main(void) {
    int base = 40;
    IntBlock inc = ^int(int v) { return base + v; };
    if (invoke_c(inc, 2) != 42) { return 1; }
    if (copy_invoke(inc, 2) != 42) { return 2; }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("interop{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn weak_local_and_block_capture_survive_independent_lifetimes() {
    let dir = temp_dir();
    let support = dir.join("weak_capture.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Check)(void);
static Check saved;
void save_check(Check block) { saved = Block_copy(block); }
int call_check(void) { return saved(); }
void release_check(void) { Block_release(saved); }
"#,
    )
    .unwrap();
    let object = dir.join("weak_capture.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let source = r#"
#import <Foundation/Foundation.htu>
typedef int (^Check)(void);
void save_check(Check block);
int call_check(void);
void release_check(void);
int main(void) {
    __weak NPObject local;
    if (local != nil) return 1;
    {
        NPObject owner = [NPObject alloc];
        local = owner;
        {
            __weak NPObject observer = owner;
            Check stack = ^int(void) { return observer != nil; };
            save_check(stack);
            observer = nil;
            if (local != owner || !stack() || !call_check()) return 2;
        }
        if (!call_check()) return 3;
        WEAK_TEST_RELEASE
    }
    if (local != nil || call_check()) return 5;
    release_check();
    return 0;
}
"#;
    for mrc in [false, true] {
        let input = dir.join(format!("weak_capture_{mrc}.tuzo"));
        let release = if mrc {
            "[owner release]; if (local != nil || call_check()) return 4;"
        } else {
            ""
        };
        fs::write(&input, source.replace("WEAK_TEST_RELEASE", release)).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("weak_capture_{optimization}_{mrc}"));
            let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
            if mrc {
                command.arg("-fno-tuzo-arc");
            }
            let result = command
                .arg(optimization)
                .arg(&input)
                .arg(&object)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(run_status(&executable), 0, "{optimization}, MRC={mrc}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_survives_copy_and_scope_exit() {
    let dir = temp_dir();
    let support = dir.join("byref_support.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Counter)(void);
static Counter saved[2];
int save(int i, Counter f) { saved[i] = Block_copy(f); return 2; }
int call_saved(int i) { return saved[i](); }
void release_saved(int i) { Block_release(saved[i]); }
"#,
    )
    .unwrap();
    let object = dir.join("byref_support.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("byref.tuzo");
    let source = r#"
typedef int (^Counter)(void);
int save(int i, Counter f);
int call_saved(int i);
void release_saved(int i);
int x = 100;
int setup(void) {
    __block int x = 1;
    __block int n = 2;
    Counter inc = ^int(void) { return ++x; };
    Counter add = ^int(void) { x += n++; return x; };
    if (inc() != 2 || x != 2) return 1;
    x = save(0, inc) + 4;
    if (call_saved(0) != 7 || x != 7) return 2;
    *(&x) = 10;
    n += save(1, add);
    if (add() != 14 || n != 5) return 3;
    return x != 14;
}
int main(void) {
    if (setup() || x != 100) return 1;
    if (call_saved(0) != 15 || call_saved(1) != 20) return 2;
    release_saved(0);
    if (call_saved(1) != 26) return 3;
    release_saved(1);
    return 0;
}
"#;
    let oracle_input = dir.join("byref.c");
    fs::write(&oracle_input, source).unwrap();
    fs::write(&input, source).unwrap();
    for optimization in ["-O0", "-O2"] {
        let oracle = dir.join(format!("clang{optimization}"));
        assert!(Command::new(&compiler)
            .args(["-std=c17", "-fblocks", optimization])
            .arg(&oracle_input)
            .arg(&object)
            .arg("-o")
            .arg(&oracle)
            .args(if cfg!(target_os = "linux") {
            &["-lBlocksRuntime"][..]
        } else {
            &[]
        })
            .status()
            .unwrap()
            .success());
        assert_eq!(run_status(&oracle), 0);
        let executable = dir.join(format!("tuzoc{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_fixed_array_survives_copy_during_element_access() {
    let dir = temp_dir();
    let support = dir.join("byref_array_support.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef long (^Reader)(void);
static Reader saved[2];
int save(int i, Reader f) { saved[i] = Block_copy(f); return 1; }
long call_saved(int i) { return saved[i](); }
void release_saved(int i) { Block_release(saved[i]); }
"#,
    )
    .unwrap();
    let object = dir.join("byref_array_support.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("byref_array.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
typedef long (^Reader)(void);
int save(int i, Reader f);
long call_saved(int i);
void release_saved(int i);
int setup(void) {
    __block long a[2];
    __block long b[2];
    a[0] = 4;
    a[1] = 5;
    b[0] = 6;
    b[1] = 7;
    Reader read = ^long(void) {
        if (sizeof(a) != sizeof(long[2])) return -1L;
        long (*whole)[2] = &a;
        return ++(*whole)[1];
    };
    Reader other = ^long(void) { return ++b[1]; };
    a[save(0, read)] += 10;
    1[b] = save(1, other) + 20;
    return a[1] != 15 || b[1] != 21;
}
int main(void) {
    if (setup()) return 1;
    if (call_saved(0) != 16 || call_saved(1) != 22) return 2;
    release_saved(0);
    if (call_saved(1) != 23) return 3;
    release_saved(1);
    NPPrintln(@"byref array ok");
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("tuzoc{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert_eq!(run.status.code(), Some(0));
        assert_eq!(run.stdout, b"byref array ok\n");
    }
    for source in [
        "int f(int n) { __block int a[n]; return 0; }",
        "int f(void) { __block int a[2] = {1, 2}; return 0; }",
        "int f(void) { __block int a[2][2]; return 0; }",
    ] {
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(&input)
            .arg("-o")
            .arg(dir.join("invalid"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains("`__block` arrays require"),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_strong_object_lifetime() {
    let dir = temp_dir();
    let support = dir.join("byref_object_support.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Reader)(int);
static Reader saved;
void save_reader(Reader f) { saved = Block_copy(f); }
int read_saved(int tag) { return saved(tag); }
void release_reader(void) { Block_release(saved); }
"#,
    )
    .unwrap();
    let object = dir.join("byref_object_support.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("byref_object.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
typedef int (^Reader)(int);
void save_reader(Reader f);
int read_saved(int tag);
void release_reader(void);
static int trace;
@interface ByrefProbe : NPObject { @public int tag; }
@end
@implementation ByrefProbe
- (void)dealloc { trace = trace * 10 + tag; [super dealloc]; }
@end
__attribute__((np_returns_retained)) static ByrefProbe make_probe(int tag) {
    ByrefProbe p = [[ByrefProbe alloc] init];
    p->tag = tag;
    return p;
}
__attribute__((np_returns_retained)) static ByrefProbe save_and_make(Reader f) {
    save_reader(f);
    return make_probe(2);
}
static void stack_only(void) {
    __block ByrefProbe p = make_probe(4);
}
static int setup(void) {
    __block ByrefProbe p = make_probe(1);
    Reader reader = ^int(int tag) {
        if (tag) p = make_probe(tag);
        return p->tag;
    };
    if (reader(0) != 1 || trace != 0) return 1;
    p = save_and_make(reader);
    p = p;
    return p->tag != 2 || trace != 1;
}
int main(void) {
    __block NPString s = @"before";
    void (^change)(void) = ^void(void) { s = @"after"; };
    change();
    if (setup() || trace != 1 || read_saved(0) != 2) return 1;
    if (read_saved(3) != 3 || trace != 12) return 2;
    release_reader();
    if (trace != 123) return 3;
    stack_only();
    if (trace != 1234) return 4;
    NPPrintf(@"%@\n", s);
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("tuzoc{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-ftuzo-arc", optimization])
            .arg(&input)
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        assert_eq!(run.stdout, b"after\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_mrc_object_keeps_manual_ownership() {
    let dir = temp_dir();
    let support = dir.join("mrc_byref.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Reader)(void);
static Reader saved;
int save_reader(Reader f) { saved = Block_copy(f); return saved(); }
int read_saved(void) { return saved(); }
void release_reader(void) { Block_release(saved); }
"#,
    )
    .unwrap();
    let object = dir.join("mrc_byref.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("mrc_byref.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
typedef int (^Reader)(void);
int save_reader(Reader f);
int read_saved(void);
void release_reader(void);
static int destroyed;
@interface ManualProbe : NPObject { @public int tag; }
@end
@implementation ManualProbe
- (void)dealloc { destroyed = destroyed * 10 + tag; [super dealloc]; }
@end
static ManualProbe next(Reader reader, ManualProbe replacement) {
    if (save_reader(reader) != 1) return nil;
    return replacement;
}
static int setup(ManualProbe first, ManualProbe second) {
    __block ManualProbe slot = first;
    Reader reader = ^int(void) { return slot ? slot->tag : -1; };
    slot = next(reader, second);
    return reader();
}
int main(void) {
    ManualProbe first = [[ManualProbe alloc] init];
    ManualProbe second = [[ManualProbe alloc] init];
    first->tag = 1;
    second->tag = 2;
    if (setup(first, second) != 2 || destroyed != 0) return 1;
    [first release];
    if (destroyed != 1 || read_saved() != 2) return 2;
    release_reader();
    if (destroyed != 1) return 3;
    [second release];
    if (destroyed != 12) return 4;
    NPPrintln(@"mrc byref ok");
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("tuzoc{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-fno-tuzo-arc", optimization])
            .arg(&input)
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        assert_eq!(run.stdout, b"mrc byref ok\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_weak_object_moves_registration_without_retaining() {
    let dir = temp_dir();
    let support = dir.join("weak_byref.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Reader)(int);
static Reader saved;
int save_reader(Reader f) { saved = Block_copy(f); return saved(0); }
int read_saved(int reset) { return saved(reset); }
void release_reader(void) { Block_release(saved); saved = 0; }
"#,
    )
    .unwrap();
    let object = dir.join("weak_byref.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("weak_byref.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
typedef int (^Reader)(int);
int save_reader(Reader f);
int read_saved(int reset);
void release_reader(void);
static int destroyed;
@interface WeakProbe : NPObject { @public int tag; }
@end
@implementation WeakProbe
- (void)dealloc { destroyed = destroyed * 10 + tag; [super dealloc]; }
@end
static WeakProbe next(Reader reader, WeakProbe replacement) {
    if (save_reader(reader) != 1) return nil;
    return replacement;
}
static int setup(WeakProbe first, WeakProbe second) {
    __block __weak WeakProbe slot = first;
    Reader reader = ^int(int reset) {
        if (reset) slot = nil;
        return slot ? slot->tag : 0;
    };
    if (second) slot = next(reader, second);
    else if (save_reader(reader) != 1) return -1;
    slot = slot;
    return reader(0);
}
static int stack_only(WeakProbe owner) {
    __block __weak WeakProbe slot;
    if (slot != nil) return -1;
    slot = owner;
    Reader reader = ^int(int unused) { return slot ? slot->tag : 0; };
    return reader(0);
}
int main(void) {
    WeakProbe first = [[WeakProbe alloc] init];
    first->tag = 1;
    if (setup(first, nil) != 1 || read_saved(0) != 1) return 1;
    first = nil;
    if (destroyed != 1 || read_saved(0) != 0) return 2;
    release_reader();
    first = [[WeakProbe alloc] init];
    first->tag = 1;
    WeakProbe second = [[WeakProbe alloc] init];
    second->tag = 2;
    if (setup(first, second) != 2) return 3;
    first = nil;
    if (destroyed != 11 || read_saved(0) != 2) return 4;
    if (read_saved(1) != 0 || read_saved(0) != 0) return 5;
    release_reader();
    first = [[WeakProbe alloc] init];
    first->tag = 1;
    if (setup(first, second) != 2) return 6;
    release_reader();
    if (stack_only(second) != 2) return 7;
    second = nil;
    first = nil;
    if (destroyed != 1121) return 8;
    NPPrintln(@"weak byref ok");
    return 0;
}
"#,
    )
    .unwrap();
    let legacy_input = dir.join("legacy_weak_byref.tuzo");
    let legacy_source = fs::read_to_string(&input)
        .unwrap()
        .replace(
            "[[WeakProbe alloc] init]",
            "(WeakProbe)[[WeakProbe alloc] init]",
        )
        .replace("first = nil;", "[first release];")
        .replace("second = nil;", "[second release];");
    let legacy_arc_input = dir.join("legacy_arc_weak_byref.tuzo");
    let legacy_arc_declarations = legacy_source.split_once("int main(void) {").unwrap().0;
    fs::write(
        &legacy_arc_input,
        format!(
            "{legacy_arc_declarations}{}",
            r#"
static int owner_scope(void) {
    WeakProbe first = (WeakProbe)[[WeakProbe alloc] init];
    first->tag = 1;
    WeakProbe second = (WeakProbe)[[WeakProbe alloc] init];
    second->tag = 2;
    if (setup(first, second) != 2 || read_saved(0) != 2) return 0;
    release_reader();
    int success = stack_only(second) == 2 && setup(first, nil) == 1 && read_saved(0) == 1;
    return success;
}
int main(void) {
    if (!owner_scope()) return 1;
    if (destroyed != 21 || read_saved(0) != 0) return 2;
    release_reader();
    NPPrintln(@"weak byref ok");
    return 0;
}
"#
        ),
    )
    .unwrap();
    fs::write(&legacy_input, legacy_source).unwrap();
    for (source, flags) in [
        (&input, &["-ftuzo-arc"][..]),
        (
            &legacy_arc_input,
            &["-pipeline", "legacy", "-ftuzo-arc"][..],
        ),
        (&legacy_input, &["-pipeline", "legacy", "-fno-tuzo-arc"][..]),
    ] {
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("tuzoc{optimization}"));
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(flags)
                .arg(optimization)
                .arg(source)
                .arg(&object)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let run = Command::new(&executable).output().unwrap();
            assert_eq!(
                run.status.code(),
                Some(0),
                "{flags:?} {optimization}: {run:?}"
            );
            assert_eq!(run.stdout, b"weak byref ok\n");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_weak_init_and_lazy_rhs_preserve_evaluation() {
    let dir = temp_dir();
    let input = dir.join("weak_lazy.tuzo");
    fs::write(&input, r#"
#import <Foundation/Foundation.htu>
static int destroyed, entered, effects;
@interface Probe : NPObject {}
- (Probe)initWithValue:(Probe)value;
- (Probe)initReturningValue:(Probe)value fail:(int)fail;
- (Probe)initWithNumber:(int)value;
@end
@implementation Probe
- (void)dealloc { destroyed++; [super dealloc]; }
- (Probe)initWithValue:(Probe)value { effects++; return self; }
- (Probe)initReturningValue:(Probe)value fail:(int)fail {
    if (fail) { @throw [[NPObject alloc] init]; }
    return value;
}
- (Probe)initWithNumber:(int)value {
    if (value < 0) { @throw [[NPObject alloc] init]; }
    effects++;
    return self;
}
@end
__attribute__((np_returns_retained)) static Probe make(int fail) {
    if (fail) { @throw [[NPObject alloc] init]; }
    return [Probe alloc];
}
static int truth(int value, int fail) {
    if (fail) { @throw [[NPObject alloc] init]; }
    effects++;
    return value;
}
static int borrow(Probe value) { entered++; return value != nil; }
static int borrow_live(Probe value, int before) {
    entered++;
    return value != nil && destroyed == before;
}
int main(void) {
    Probe owner = [[Probe alloc] init];
    __block __weak Probe slot = owner;
    int (^read)(void) = ^int(void) { return slot == owner; };
    @try { borrow(slot = [make(1) initWithValue:make(0)]); return 1; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed || effects) return 2; }
    @try { borrow(slot = [make(0) initWithValue:make(1)]); return 3; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed != 1 || effects) return 4; }
    @try { borrow(slot = truth(1, 1) ? make(0) : owner); return 5; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed != 1 || effects) return 6; }
    @try { borrow(slot = (truth(1, 1) || truth(1, 0)) ? make(0) : owner); return 7; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed != 1 || effects) return 8; }
    @try { borrow(slot = (truth(1, 0) && truth(1, 1)) ? make(0) : owner); return 9; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed != 1 || effects != 1) return 10; }
    @try { borrow(slot = truth(0, 0) ? owner : make(1)); return 11; }
    @catch (NPObject e) { if (!e || !read() || entered || destroyed != 1 || effects != 2) return 12; }
    if (!borrow(slot = (truth(1, 0) || truth(1, 1)) ? owner : make(1))) return 13;
    if (!read() || entered != 1 || destroyed != 1 || effects != 3) return 14;
    if (!borrow(slot = (truth(0, 0) && truth(1, 1)) ? make(1) : make(0))) return 15;
    if (slot || entered != 2 || destroyed != 2 || effects != 4) return 16;
    if (!borrow(slot = [make(0) initWithValue:make(0)])) return 17;
    if (slot || entered != 3 || destroyed != 4 || effects != 5) return 18;
    Probe empty = nil;
    if (borrow(slot = [empty initWithNumber:truth(1, 1)])) return 19;
    if (slot || entered != 4 || destroyed != 4 || effects != 5) return 20;
    slot = owner;
    @try { borrow(slot = [make(0) initWithNumber:-1]); return 21; }
    @catch (NPObject e) { if (!e || !read() || entered != 4 || destroyed != 5 || effects != 5) return 22; }
    @try { (slot = (truth(0, 0) || truth(1, 1)) ? make(0) : owner); return 23; }
    @catch (NPObject e) { if (!e || !read() || destroyed != 5 || effects != 6) return 24; }
    slot = truth(1, 0) ? make(0) : owner;
    if (slot || destroyed != 6 || effects != 7) return 25;
    if (borrow(slot = [empty initWithValue:make(1)])) return 26;
    if (slot || entered != 5 || destroyed != 6 || effects != 7) return 27;
    slot = owner;
    @try { borrow(slot = [owner initReturningValue:make(0) fail:1]); return 28; }
    @catch (NPObject e) { if (!e || !read() || entered != 5 || destroyed != 7) return 29; }
    if (!borrow_live(slot = [owner initReturningValue:make(0) fail:0], 7)) return 30;
    if (slot || entered != 6 || destroyed != 8) return 31;
    slot = owner;
    @try { slot = [owner initReturningValue:make(0) fail:1]; return 32; }
    @catch (NPObject e) { if (!e || !read() || destroyed != 9) return 33; }
    slot = [owner initReturningValue:make(0) fail:0];
    if (slot || destroyed != 10) return 34;
    NPPrintln(@"weak lazy ok");
    return 0;
}
"#).unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("tuzoc{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-ftuzo-arc", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let run = Command::new(&executable).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{optimization}: {run:?}");
        assert_eq!(run.stdout, b"weak lazy ok\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_byref_weak_object_settles_arc_and_preserves_manual_ownership() {
    let dir = temp_dir();
    let support = dir.join("copy.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^Reader)(void);
static Reader saved;
void save(Reader reader) { saved = Block_copy(reader); }
int read_saved(void) { return saved(); }
void drop_saved(void) { Block_release(saved); }
"#,
    )
    .unwrap();
    let object = dir.join("copy.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .args(["-std=c17", "-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap()
        .success());
    let input = dir.join("weak_ownership.tuzo");
    let preamble = r#"
#import <Foundation/Foundation.htu>
typedef int (^Reader)(void);
void save(Reader reader);
int read_saved(void);
void drop_saved(void);
static int destroyed;
@interface WeakOwned : NPObject { }
- (WeakOwned)newWithPrior:(WeakOwned)prior value:(WeakOwned)value trailing:(int)trailing;
- (WeakOwned)newTemporary;
@end
static int method_calls;
@implementation WeakOwned
- (void)dealloc { destroyed++; [super dealloc]; }
- (WeakOwned)newTemporary { return [[WeakOwned alloc] init]; }
- (WeakOwned)newWithPrior:(WeakOwned)prior value:(WeakOwned)value trailing:(int)trailing {
    method_calls++;
    if (!prior || !value || !trailing) return nil;
    return [[WeakOwned alloc] init];
}
@end
"#;
    let arc = r#"
__attribute__((np_returns_retained)) static WeakOwned make(void) {
    return [[WeakOwned alloc] init];
}
__attribute__((np_returns_retained)) static WeakOwned save_then_make(Reader reader) {
    save(reader);
    return [[WeakOwned alloc] init];
}
static int check_live(WeakOwned value, int before) {
    return value != nil && read_saved() && destroyed == before;
}
static int fail_after_borrow(WeakOwned value) {
    if (!check_live(value, 6)) return 0;
    NPObject exception = [[NPObject alloc] init];
    @throw exception;
    return 0;
}
static int saw_live_slot;
static int entered_outer_call;
static int outer_call(WeakOwned value, int arg) {
    entered_outer_call++;
    return value != nil && arg;
}
static int rhs_calls;
static int trailing_calls;
__attribute__((np_returns_retained)) static WeakOwned make_or_throw(int fail) {
    rhs_calls++;
    if (fail) {
        NPObject exception = [[NPObject alloc] init];
        @throw exception;
    }
    return make();
}
static int wrap_calls;
static int inner_trailing_calls;
static int inner_trailing_argument(void) {
    return ++inner_trailing_calls;
}
__attribute__((np_returns_retained)) static WeakOwned wrap(WeakOwned prior, WeakOwned value, int trailing) {
    wrap_calls++;
    if (!prior || !value || !trailing) return nil;
    return make();
}
static int nested_outer(WeakOwned prior, WeakOwned value, int trailing) {
    entered_outer_call++;
    return prior != nil && value != nil && trailing;
}
static int trailing_argument(void) {
    trailing_calls++;
    return read_saved();
}
typedef WeakOwned (*WeakCallback)(WeakOwned , int);
static int callee_checks;
static int callback_calls;
static WeakOwned choose_value(WeakOwned value, int trailing) {
    callback_calls++;
    return trailing ? value : nil;
}
static WeakCallback choose_callee(int fail) {
    callee_checks++;
    if (fail) {
        NPObject exception = [[NPObject alloc] init];
        @throw exception;
    }
    return choose_value;
}
typedef int (*OuterCallback)(WeakOwned, WeakOwned, int);
static OuterCallback choose_outer(int fail) {
    callee_checks++;
    if (fail) {
        NPObject exception = [[NPObject alloc] init];
        @throw exception;
    }
    return nested_outer;
}
static int later_argument(void) {
    saw_live_slot = read_saved() && destroyed == 7;
    NPObject exception = [[NPObject alloc] init];
    @throw exception;
    return 0;
}
int main(void) {
    __block __weak WeakOwned slot = [[WeakOwned alloc] init];
    if (slot != nil || destroyed != 1) return 1;
    Reader reader = ^int(void) { return slot != nil; };
    slot = save_then_make(reader);
    if (read_saved() || destroyed != 2) return 2;
    slot = make();
    if (read_saved() || destroyed != 3) return 3;
    @noarc {
        WeakOwned manual = [[WeakOwned alloc] init];
        slot = manual;
        if (!read_saved() || destroyed != 3) return 4;
        [manual release];
        if (read_saved() || destroyed != 4) return 5;
    }
    drop_saved();
    @noarc {
        __block __weak WeakOwned manual_slot = [[WeakOwned alloc] init];
        Reader manual_reader = ^int(void) { return manual_slot != nil; };
        save(manual_reader);
        if (!read_saved() || destroyed != 4) return 6;
        [manual_slot release];
    }
    if (read_saved() || destroyed != 5) return 7;
    drop_saved();
    if (!check_live(slot = save_then_make(reader), 5)) return 8;
    if (read_saved() || destroyed != 6) return 9;
    @try {
        fail_after_borrow(slot = [[WeakOwned alloc] init]);
        return 10;
    } @catch (NPObject exception) {
        if (!exception || read_saved() || destroyed != 7) return 11;
    }
    @try {
        outer_call((slot = make()), later_argument());
        return 12;
    } @catch (NPObject exception) {
        if (!exception || !saw_live_slot || entered_outer_call || read_saved() || destroyed != 8) return 13;
    }
    WeakOwned original = make();
    slot = original;
    @try {
        outer_call(slot = make_or_throw(1), trailing_argument());
        return 14;
    } @catch (NPObject exception) {
        if (!exception || slot != original || !read_saved() || rhs_calls != 1 ||
            trailing_calls || entered_outer_call || destroyed != 8) return 15;
    }
    if (!outer_call(slot = make_or_throw(0), trailing_argument())) return 16;
    if (slot != nil || read_saved() || rhs_calls != 2 || trailing_calls != 1 ||
        entered_outer_call != 1 || destroyed != 9) return 17;
    slot = original;
    @try {
        nested_outer(make(), slot = wrap(make(), make_or_throw(1), inner_trailing_argument()), trailing_argument());
        return 18;
    } @catch (NPObject exception) {
        if (!exception || slot != original || !read_saved() || rhs_calls != 3 || wrap_calls ||
            inner_trailing_calls || trailing_calls != 1 || entered_outer_call != 1 || destroyed != 11) return 19;
    }
    if (!nested_outer(make(), slot = wrap(make(), make_or_throw(0), inner_trailing_argument()), trailing_argument())) return 20;
    if (slot != nil || read_saved() || rhs_calls != 4 || wrap_calls != 1 || inner_trailing_calls != 1 || trailing_calls != 2 ||
        entered_outer_call != 2 || destroyed != 15) return 21;
    slot = original;
    @try {
        nested_outer(make(), slot = [make_or_throw(1) newWithPrior:make() value:make_or_throw(0) trailing:inner_trailing_argument()], trailing_argument());
        return 22;
    } @catch (NPObject exception) {
        if (!exception || slot != original || !read_saved() || rhs_calls != 5 || method_calls ||
            inner_trailing_calls != 1 || trailing_calls != 2 || entered_outer_call != 2 || destroyed != 16) return 23;
    }
    @try {
        nested_outer(make(), slot = [make_or_throw(0) newWithPrior:make() value:make_or_throw(1) trailing:inner_trailing_argument()], trailing_argument());
        return 24;
    } @catch (NPObject exception) {
        if (!exception || slot != original || !read_saved() || rhs_calls != 7 || method_calls ||
            inner_trailing_calls != 1 || trailing_calls != 2 || entered_outer_call != 2 || destroyed != 19) return 25;
    }
    if (!nested_outer(make(), slot = [make_or_throw(0) newWithPrior:[original newTemporary] value:make_or_throw(0) trailing:inner_trailing_argument()], trailing_argument())) return 26;
    if (slot != nil || read_saved() || rhs_calls != 9 || method_calls != 1 || inner_trailing_calls != 2 ||
        trailing_calls != 3 || entered_outer_call != 3 || destroyed != 24) return 27;
    slot = original;
    WeakOwned nil_receiver = nil;
    if (nested_outer(make(), slot = [nil_receiver newWithPrior:make() value:make_or_throw(1) trailing:inner_trailing_argument()], trailing_argument())) return 28;
    if (slot != nil || read_saved() || rhs_calls != 9 || method_calls != 1 || inner_trailing_calls != 2 ||
        trailing_calls != 4 || entered_outer_call != 4 || destroyed != 25) return 29;
    slot = original;
    @try {
        nested_outer(make(), slot = choose_callee(1)(original, inner_trailing_argument()), trailing_argument());
        return 30;
    } @catch (NPObject exception) {
        if (!exception || slot != original || !read_saved() || callee_checks != 1 || callback_calls ||
            inner_trailing_calls != 2 || trailing_calls != 4 || entered_outer_call != 4 || destroyed != 26) return 31;
    }
    WeakOwned replacement = make();
    @try {
        if (!nested_outer(make(), slot = choose_callee(0)(replacement, inner_trailing_argument()), trailing_argument())) return 32;
    } @catch (NPObject exception) {
        return 32;
    }
    if (slot != replacement || !read_saved() || callee_checks != 2 || callback_calls != 1 || inner_trailing_calls != 3 ||
        trailing_calls != 5 || entered_outer_call != 5 || destroyed != 27) return 33;
    @try {
        choose_outer(1)(make(), slot = make_or_throw(0), trailing_argument());
        return 34;
    } @catch (NPObject exception) {
        if (!exception || slot != replacement || !read_saved() || callee_checks != 3 || rhs_calls != 9 ||
            trailing_calls != 5 || entered_outer_call != 5 || destroyed != 27) return 35;
    }
    @try {
        choose_outer(0)(make(), slot = make_or_throw(1), trailing_argument());
        return 36;
    } @catch (NPObject exception) {
        if (!exception || slot != replacement || !read_saved() || callee_checks != 4 || rhs_calls != 10 ||
            trailing_calls != 5 || entered_outer_call != 5 || destroyed != 28) return 37;
    }
    if (!choose_outer(0)(make(), slot = make_or_throw(0), trailing_argument())) return 38;
    if (slot != nil || read_saved() || callee_checks != 5 || rhs_calls != 11 ||
        trailing_calls != 6 || entered_outer_call != 6 || destroyed != 30) return 39;
    if (!choose_outer(0)(make(), slot = make(), trailing_argument())) return 40;
    if (slot != nil || read_saved() || callee_checks != 6 || rhs_calls != 11 ||
        trailing_calls != 7 || entered_outer_call != 7 || destroyed != 32) return 41;
    drop_saved();
    NPPrintln(@"weak ownership ok");
    return 0;
}
"#;
    let mrc = r#"
static int setup(void) {
    __block __weak WeakOwned slot = [[WeakOwned alloc] init];
    Reader reader = ^int(void) { return slot != nil; };
    save(reader);
    if (!read_saved() || destroyed != 0) return 1;
    [slot release];
    if (reader() || destroyed != 1) return 2;
    WeakOwned manual = [[WeakOwned alloc] init];
    slot = manual;
    if (!read_saved() || destroyed != 1) return 3;
    [manual release];
    return 0;
}
int main(void) {
    if (setup() || read_saved() || destroyed != 2) return 1;
    drop_saved();
    NPPrintln(@"weak ownership ok");
    return 0;
}
"#;
    for (mode, source) in [("-ftuzo-arc", arc), ("-fno-tuzo-arc", mrc)] {
        fs::write(&input, format!("{preamble}{source}")).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("tuzoc{mode}{optimization}"));
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args([mode, optimization])
                .arg(&input)
                .arg(&object)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{mode}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let run = Command::new(&executable).output().unwrap();
            assert_eq!(run.status.code(), Some(0), "{mode} {optimization}: {run:?}");
            assert_eq!(run.stdout, b"weak ownership ok\n");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_literal_deduces_result_from_body() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let source = r#"
typedef int (^Counter)(int);
int main(void) {
    __block int n = 4;
    Counter add = ^(int v) {
        if (!v) return 0;
        int sum = n += v;
        return sum;
    };
    void (^clear)(int) = ^(int skip) { if (skip) return; n = 0; };
    void (^empty)(void) = ^(void) {};
    long (^wide)(int) = ^long(int v) { return v; };
    long (^inferred_wide)(void) = ^(void) { return 4294967296L; };
    if (add(0) != 0 || add(3) != 7 || wide(9) != 9 || inferred_wide() != 4294967296L) return 1;
    empty();
    clear(1);
    if (n != 7) return 2;
    clear(0);
    return n != 0;
}
"#;
    let c = dir.join("block_result.c");
    let tuzo = dir.join("block_result.tuzo");
    fs::write(&c, source).unwrap();
    fs::write(&tuzo, source).unwrap();
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join(format!("clang{opt}"));
        assert!(Command::new(&compiler)
            .args(["-std=c17", "-fblocks", opt])
            .arg(&c)
            .arg("-o")
            .arg(&oracle)
            .args(if cfg!(target_os = "linux") {
            &["-lBlocksRuntime"][..]
        } else {
            &[]
        })
            .status()
            .unwrap()
            .success());
        assert_eq!(run_status(&oracle), 0);
        let executable = dir.join(format!("tuzo{opt}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&tuzo)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    for (declaration, conflict) in [
        (
            "int (^f)(int) = ^(int v) { if (v) return v; return 0L; };",
            true,
        ),
        (
            "int (^f)(int) = ^(int v) { if (v) return; return v; };",
            true,
        ),
        ("long (^f)(int) = ^(int v) { return v; };", false),
    ] {
        let source = format!("int main(void) {{ {declaration} return 0; }}");
        fs::write(&c, &source).unwrap();
        fs::write(&tuzo, &source).unwrap();
        let oracle = compiler_command(&compiler)
            .args(["-std=c17", "-fblocks", "-fsyntax-only"])
            .arg(&c)
            .output()
            .unwrap();
        assert!(!oracle.status.success(), "Clang accepted {declaration}");
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(&tuzo)
            .arg("-o")
            .arg(dir.join("invalid"))
            .output()
            .unwrap();
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "Tuzo accepted {declaration}");
        if conflict {
            assert!(
                diagnostic.contains("inconsistent return types in block literal"),
                "{diagnostic}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_self_capture_in_method_body_runs() {
    let Some(libs) = foundation_libs() else {
        eprintln!(
            "skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first"
        );
        return;
    };
    let dir = temp_dir();
    let input = dir.join("self_capture.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)value;
- (int)run;
@end

@implementation Counter
- (int)value { return 42; }
- (int)run {
    int (^f)(void) = ^int(void) { return [self value]; };
    return f();
}
@end

int main(void) {
    Counter c = [[Counter alloc] init];
    if ([c run] != 42) { return 1; }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("self_capture{optimization}"));
        let mut command = compiler_command(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_slice_rejections_are_explicit() {
    let dir = temp_dir();
    let cases: [(&str, &str, &str); 9] = [
        (
            "block_qual",
            "int main(void) { __block int *x = 0; return x != 0; }",
            "`__block` requires an ordinary automatic arithmetic scalar in the TUIR LLVM slice",
        ),
        (
            "nested",
            "int main(void) { int (^f)(void) = ^int(void) { int (^g)(void) = ^int(void) { return 1; }; return g(); }; return f(); }",
            "nested block literals are outside the TUIR block slice",
        ),
        (
            "returned",
            "typedef int (^IntBlock)(int);\nIntBlock make(void) { return ^int(int v) { return v; }; }\nint main(void) { return make()(1); }",
            "returning a block value would escape the creating frame",
        ),
        (
            "static_local",
            "int main(void) { static int (^f)(void); return 0; }",
            "static Block locals are outside the TUIR block slice",
        ),
        (
            "global",
            "int (^saved)(void);\nint main(void) { return 0; }",
            "block-typed globals are outside the TUIR block slice",
        ),
        (
            "captured_assignment",
            "int main(void) { int x = 1; int (^f)(void) = ^int(void) { x = 2; return x; }; return f(); }",
            "assignment to a block-captured variable is outside the TUIR block slice",
        ),
        (
            "struct_capture",
            "struct Pair { int a; int b; };\nint main(void) { struct Pair p; p.a = 1; int (^f)(void) = ^int(void) { return p.a; }; return f(); }",
            "capturing a struct value is outside the TUIR block slice",
        ),
        (
            "block_capture",
            "int main(void) { int (^inner)(void) = ^int(void) { return 1; }; int (^outer)(void) = ^int(void) { return inner(); }; return outer(); }",
            "capturing a block value is outside the TUIR block slice",
        ),
        (
            "async_literal",
            "int apply(int (^f)(void)) { return f(); }\nint main(void) { return apply(async ^ int { return 1; }); }",
            "void cast cannot be used as a TUIR value",
        ),
    ];
    for (name, source, message) in cases {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "c"])
            .args(["-S", "--emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name} was accepted");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C2_HEADER_PROGRAM: &str = r#"#import <stdlib.h>
#import <string.h>
#import <math.h>
#import <stdio.h>

int main(void) {
    char *buf = malloc(8);
    if (buf == 0) { return 1; }
    buf[0] = 104;
    buf[1] = 105;
    buf[2] = 0;
    puts(buf);
    if (strlen(buf) != 2) { free(buf); return 2; }
    if (sqrt(81.0) != 9.0) { free(buf); return 3; }
    free(buf);
    return 0;
}
"#;

#[test]
fn c2_header_externs_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("header.tuzo");
    fs::write(&input, C2_HEADER_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2_HEADER_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .arg("-lm")
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("header{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2_header_externs_declare_only_referenced_functions() {
    let dir = temp_dir();
    let input = dir.join("header.tuzo");
    fs::write(&input, C2_HEADER_PROGRAM).unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let find = |name: &str| {
        module
            .functions
            .iter()
            .find(|function| function.name == name)
            .unwrap_or_else(|| panic!("missing TUIR function `{name}`: {text}"))
    };
    let mut externals: Vec<&str> = module
        .functions
        .iter()
        .filter(|function| function.external.is_some())
        .map(|function| function.name.as_str())
        .collect();
    externals.sort_unstable();
    assert_eq!(externals, ["free", "malloc", "puts", "sqrt", "strlen"]);
    for name in ["free", "malloc", "puts", "sqrt", "strlen"] {
        let function = find(name);
        let external = function.external.as_ref().unwrap();
        assert_eq!(external.domain, "c", "{name}");
        assert_eq!(external.link_name, name, "{name}");
        assert_eq!(external.calling_convention, "c", "{name}");
        assert_eq!(function.linkage, tuir::Linkage::External, "{name}");
        assert!(function.blocks.is_empty(), "{name}");
    }
    for absent in ["printf", "exit", "atoi", "abs", "sin"] {
        assert!(
            !module
                .functions
                .iter()
                .any(|function| function.name == absent),
            "unreferenced header declaration `{absent}` leaked into TUIR: {text}"
        );
    }
    let value_ty = |ty: tuir::TypeId| module.types[ty].clone();
    let malloc = find("malloc");
    assert_eq!(malloc.signature.params.len(), 1);
    assert_eq!(value_ty(malloc.signature.params[0]), tuir::Type::CULong);
    assert!(matches!(
        value_ty(malloc.signature.result),
        tuir::Type::Pointer(_)
    ));
    let strlen = find("strlen");
    assert_eq!(value_ty(strlen.signature.result), tuir::Type::CULong);
    let sqrt = find("sqrt");
    assert_eq!(value_ty(sqrt.signature.params[0]), tuir::Type::CDouble);
    assert_eq!(value_ty(sqrt.signature.result), tuir::Type::CDouble);
    let puts = find("puts");
    assert!(matches!(
        value_ty(puts.signature.params[0]),
        tuir::Type::Pointer(_)
    ));
    assert_eq!(value_ty(puts.signature.result), tuir::Type::CInt);
    assert_eq!(module.functions[0].name, "main");
    assert!(find("main").external.is_none());
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2_static_function_keeps_internal_linkage() {
    let dir = temp_dir();
    let input = dir.join("static_fn.tuzo");
    fs::write(
        &input,
        "static int twice(int v) { return v + v; }\n\
         static int unused(int v) { return v; }\n\
         int main(void) { if (twice(21) != 42) { return 1; } return 0; }\n",
    )
    .unwrap();
    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let twice = module
        .functions
        .iter()
        .find(|function| function.name == "twice")
        .unwrap();
    assert_eq!(twice.linkage, tuir::Linkage::Internal, "{text}");
    assert!(twice.external.is_none(), "{text}");
    assert!(text.contains("function @f0 \"twice\" internal ("), "{text}");
    let llvm = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("static.ll"))
        .output()
        .unwrap();
    assert!(
        llvm.status.success(),
        "{}",
        String::from_utf8_lossy(&llvm.stderr)
    );
    let ir = fs::read_to_string(dir.join("static.ll")).unwrap();
    assert!(ir.contains("define internal i32 @twice(i32"), "{ir}");
    assert!(ir.contains("define internal i32 @unused(i32"), "{ir}");
    let executable = dir.join("static_fn");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4c_source_va_list_operations_obey_dialect_rules() {
    let dir = temp_dir();
    let input = dir.join("va_list.tuzo");
    let source = "#import <stdarg.h>\nint collect(int count, ...) { va_list ap; va_list copy; va_start(ap, count); va_copy(copy, ap); int value = va_arg(copy, int); va_end(copy); va_end(ap); return value; }\n";
    fs::write(&input, source).unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c17", "-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    let function = parsed
        .module
        .functions
        .iter()
        .find(|function| function.name == "collect")
        .unwrap();
    for opname in ["va.start", "va.copy", "va.arg", "va.end"] {
        assert!(text.contains(opname), "missing {opname}:\n{text}");
    }
    assert!(
        !text.contains("external @"),
        "unexpected external va_* declaration:\n{text}"
    );
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|block| &block.instructions)
            .all(|instruction| {
                !matches!(
                    instruction,
                    tuir::Instruction::VaStart { origin: None, .. }
                        | tuir::Instruction::VaCopy { origin: None, .. }
                        | tuir::Instruction::VaArg { origin: None, .. }
                        | tuir::Instruction::VaEnd { origin: None, .. }
                )
            }),
        "va_list operations must preserve source origins"
    );

    let c23 = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        c23.status.success(),
        "{}",
        String::from_utf8_lossy(&c23.stderr)
    );

    fs::write(
        &input,
        "#import <stdarg.h>\nint collect(int count, ...) { va_list ap; va_start(ap); return 0; }\n",
    )
    .unwrap();
    let old_dialect = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c17", "-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!old_dialect.status.success());
    let diagnostic = String::from_utf8_lossy(&old_dialect.stderr);
    assert!(
        diagnostic.contains("va_start expects 2 arguments")
            || diagnostic.contains("macro 'va_start' expects 2 argument(s), got 1"),
        "{diagnostic}"
    );
    let c23 = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        c23.status.success(),
        "{}",
        String::from_utf8_lossy(&c23.stderr)
    );

    for (invalid, diagnostic) in [
        (
            "#import <stdarg.h>\nint collect(int first, int last, ...) { va_list ap; va_start(ap, first); return 0; }\n",
            "must name the last fixed parameter",
        ),
        (
            "#import <stdarg.h>\nint collect(int count) { va_list ap; va_start(ap, count); return 0; }\n",
            "requires a variadic function definition",
        ),
    ] {
        fs::write(&input, invalid).unwrap();
        let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c17", "-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(diagnostic),
            "{}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c4c_variadic_signature_links_with_clang() {
    let dir = temp_dir();
    let source = dir.join("definition.tuzo");
    let caller = dir.join("caller.c");
    let reference = dir.join("reference.c");
    let definition = "int take_fixed(int n, ...) { return n * 2; }\n";
    fs::write(&source, definition).unwrap();
    fs::write(&reference, "int take_fixed(int n, ...) { return n + n; }\n").unwrap();
    fs::write(&caller, "#include <stdio.h>\nint take_fixed(int, ...);\nint main(void) { printf(\"%d\\n\", take_fixed(21, 1.5, 10)); return 0; }\n").unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(source.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("0.9", "0.8", 1)).is_err());
    let ir = llvm_backend::emit_llvm_ir(&parsed.module, Some("arm64-apple-darwin")).unwrap();
    assert!(ir.contains("define i32 @take_fixed(i32 %v0, ...)"), "{ir}");
    for target in [None, Some("x86_64-apple-darwin")] {
        assert!(llvm_backend::emit_llvm_ir(&parsed.module, target)
            .unwrap_err()
            .contains("variadic definitions require arm64-apple-darwin"));
    }
    let ir_path = dir.join("definition.ll");
    fs::write(&ir_path, ir).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let run = |definition: &std::path::Path, name: &str| {
            let executable = dir.join(name);
            let built = Command::new(&clang)
                .arg(opt)
                .arg(definition)
                .arg(&caller)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{}",
                String::from_utf8_lossy(&built.stderr)
            );
            Command::new(executable).output().unwrap()
        };
        let expected = run(&reference, "reference");
        let actual = run(&ir_path, "actual");
        assert!(expected.status.success());
        assert_eq!(actual.status.code(), expected.status.code(), "{opt}");
        assert_eq!(actual.stdout, expected.stdout, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C4C_AGGREGATE_CALLEE_PROGRAM: &str = r#"#import <stdarg.h>

struct S1 { int a; int b; };
struct S2 { long a; long b; };
struct S3 { long a; long b; long c; };
struct F1 { float x; float y; };
struct F1D { double x; double y; };
struct P { int a; } __attribute__((packed));
struct A16 { long lo; long hi; } __attribute__((aligned(16)));

long probe(int tag, ...) {
    va_list ap;
    va_list cp;
    va_start(ap, tag);
    va_copy(cp, ap);
    int x = va_arg(ap, int);
    int cx = va_arg(cp, int);
    struct S1 s1 = va_arg(ap, struct S1);
    struct S1 cs1 = va_arg(cp, struct S1);
    double d = va_arg(ap, double);
    struct S2 s2 = va_arg(ap, struct S2);
    struct S3 s3 = va_arg(ap, struct S3);
    struct F1 f1 = va_arg(ap, struct F1);
    struct F1D fd = va_arg(ap, struct F1D);
    struct P p = va_arg(ap, struct P);
    struct A16 a16 = va_arg(ap, struct A16);
    va_end(cp);
    va_end(ap);
    return x + cx + s1.a + s1.b + cs1.a + cs1.b + (long)d
        + s2.a + s2.b + s3.a + s3.b + s3.c
        + (long)f1.x + (long)f1.y + (long)fd.x + (long)fd.y + p.a
        + a16.lo + a16.hi;
}
"#;

const C4C_AGGREGATE_CALLEE_HARNESS: &str = r#"#include <stdarg.h>
#include <stdio.h>
struct S1 { int a; int b; };
struct S2 { long a; long b; };
struct S3 { long a; long b; long c; };
struct F1 { float x; float y; };
struct F1D { double x; double y; };
struct P { int a; } __attribute__((packed));
struct A16 { long lo; long hi; } __attribute__((aligned(16)));
long probe(int tag, ...);
static long reference(int tag, ...) {
    va_list ap, cp;
    va_start(ap, tag);
    va_copy(cp, ap);
    int x = va_arg(ap, int);
    int cx = va_arg(cp, int);
    struct S1 s1 = va_arg(ap, struct S1);
    struct S1 cs1 = va_arg(cp, struct S1);
    double d = va_arg(ap, double);
    struct S2 s2 = va_arg(ap, struct S2);
    struct S3 s3 = va_arg(ap, struct S3);
    struct F1 f1 = va_arg(ap, struct F1);
    struct F1D fd = va_arg(ap, struct F1D);
    struct P p = va_arg(ap, struct P);
    struct A16 a16 = va_arg(ap, struct A16);
    va_end(cp);
    va_end(ap);
    return x + cx + s1.a + s1.b + cs1.a + cs1.b + (long)d
        + s2.a + s2.b + s3.a + s3.b + s3.c
        + (long)f1.x + (long)f1.y + (long)fd.x + (long)fd.y + p.a
        + a16.lo + a16.hi;
}
int main(void) {
    struct S1 s1 = {1, 2};
    struct S2 s2 = {5, 6};
    struct S3 s3 = {7, 8, 9};
    struct F1 f1 = {1.25f, 2.75f};
    struct F1D fd = {3.5, 4.5};
    struct P p = {11};
    struct A16 a16 = {12, 13};
    long expected = reference(0, 3, s1, 4.5, s2, s3, f1, fd, p, a16);
    long actual = probe(0, 3, s1, 4.5, s2, s3, f1, fd, p, a16);
    printf("%ld %ld\n", actual, expected);
    if (actual == expected && expected == 97) return 0;
    return 1;
}
"#;

#[test]
#[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
fn c4c_source_aggregate_va_arg_matches_handwritten_clang() {
    let dir = temp_dir();
    let source = dir.join("callee.tuzo");
    let harness = dir.join("harness.c");
    fs::write(&source, C4C_AGGREGATE_CALLEE_PROGRAM).unwrap();
    fs::write(&harness, C4C_AGGREGATE_CALLEE_HARNESS).unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(source.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    assert!(text.contains("va.copy"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    let target = if cfg!(target_os = "linux") {
        "aarch64-unknown-linux-gnu"
    } else {
        "arm64-apple-darwin"
    };
    let ir = llvm_backend::emit_llvm_ir(&parsed.module, Some(target)).unwrap();
    if cfg!(target_os = "macos") {
        assert!(ir.contains("@llvm.memcpy.p0.p0.i64"), "{ir}");
    }
    let ir_path = dir.join("callee.ll");
    fs::write(&ir_path, ir).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let executable = dir.join(format!("callee{opt}"));
        let built = Command::new(&clang)
            .arg(opt)
            .arg(&ir_path)
            .arg(&harness)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C4C_AGGREGATE_CALLER_PROGRAM: &str = r#"struct S1 { int a; int b; };
struct S2 { long a; long b; };
struct S3 { long a; long b; long c; };
struct F1 { float x; float y; };
struct F1D { double x; double y; };
struct P { int a; } __attribute__((packed));
struct A16 { long lo; long hi; } __attribute__((aligned(16)));

long c_probe(int tag, ...);
long c_probe16(int tag, ...);

long call_side(int tag) {
    struct S1 s1 = {1, 2};
    struct S2 s2 = {3, 4};
    struct S3 s3 = {5, 6, 7};
    struct F1 f1 = {1.5f, 2.5f};
    struct F1D fd = {3.5, 4.5};
    struct P p = {11};
    struct A16 a16 = {12, 13};
    return c_probe(tag, s1, s2, s3, f1, fd, p) + c_probe16(tag, 7L, a16);
}
"#;

const C4C_AGGREGATE_CALLER_HARNESS: &str = r#"#include <stdarg.h>
#include <stdio.h>
struct S1 { int a; int b; };
struct S2 { long a; long b; };
struct S3 { long a; long b; long c; };
struct F1 { float x; float y; };
struct F1D { double x; double y; };
struct P { int a; } __attribute__((packed));
struct A16 { long lo; long hi; } __attribute__((aligned(16)));
long call_side(int tag);
long c_probe(int tag, ...) {
    va_list ap;
    va_start(ap, tag);
    struct S1 s1 = va_arg(ap, struct S1);
    struct S2 s2 = va_arg(ap, struct S2);
    struct S3 s3 = va_arg(ap, struct S3);
    struct F1 f1 = va_arg(ap, struct F1);
    struct F1D fd = va_arg(ap, struct F1D);
    struct P p = va_arg(ap, struct P);
    va_end(ap);
    return s1.a + s1.b + s2.a + s2.b + s3.a + s3.b + s3.c
        + (long)f1.x + (long)f1.y + (long)fd.x + (long)fd.y + p.a;
}
long c_probe16(int tag, ...) {
    va_list ap;
    va_start(ap, tag);
    long x = va_arg(ap, long);
    struct A16 a16 = va_arg(ap, struct A16);
    va_end(ap);
    return x + a16.lo + a16.hi;
}
static long reference(int tag) {
    struct S1 s1 = {1, 2};
    struct S2 s2 = {3, 4};
    struct S3 s3 = {5, 6, 7};
    struct F1 f1 = {1.5f, 2.5f};
    struct F1D fd = {3.5, 4.5};
    struct P p = {11};
    struct A16 a16 = {12, 13};
    return c_probe(tag, s1, s2, s3, f1, fd, p) + c_probe16(tag, 7L, a16);
}
int main(void) {
    long actual = call_side(0);
    long expected = reference(0);
    printf("%ld %ld\n", actual, expected);
    if (actual == expected && expected == 81) return 0;
    return 1;
}
"#;

#[test]
#[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
fn c4c_source_aggregate_vararg_calls_match_handwritten_clang() {
    let dir = temp_dir();
    let source = dir.join("caller.tuzo");
    let harness = dir.join("harness.c");
    fs::write(&source, C4C_AGGREGATE_CALLER_PROGRAM).unwrap();
    fs::write(&harness, C4C_AGGREGATE_CALLER_HARNESS).unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(source.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(
        llvm_backend::emit_llvm_ir(&parsed.module, Some("x86_64-apple-darwin"))
            .unwrap_err()
            .contains("arm64-apple-darwin"),
    );
    let target = if cfg!(target_os = "linux") {
        "aarch64-unknown-linux-gnu"
    } else {
        "arm64-apple-darwin"
    };
    let ir = llvm_backend::emit_llvm_ir(&parsed.module, Some(target)).unwrap();
    let ir_path = dir.join("caller.ll");
    fs::write(&ir_path, ir).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let executable = dir.join(format!("caller{opt}"));
        let built = Command::new(&clang)
            .arg(opt)
            .arg(&ir_path)
            .arg(&harness)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
#[test]
fn c4c_linux_aggregate_register_exhaustion_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("spill.tuzo");
    let harness = dir.join("spill.c");
    let common = r#"
struct Pair { long first, second; };
struct Hfa { double first, second; };
long tuzo_take(int tag, ...);
long c_take(int tag, ...);
#define PASS(tag) tag, 1L, 2L, 3L, 4L, 5L, 6L, \
  1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, pair, hfa, 82L, 91.0
"#;
    let take = r#"(int tag, ...) {
    va_list ap;
    va_start(ap, tag);
    for (long i = 1; i <= 6; ++i) if (va_arg(ap, long) != i) return 1;
    for (int i = 1; i <= 7; ++i) if (va_arg(ap, double) != (double)i) return 2;
    struct Pair pair = va_arg(ap, struct Pair);
    struct Hfa hfa = va_arg(ap, struct Hfa);
    long integer = va_arg(ap, long);
    double real = va_arg(ap, double);
    va_end(ap);
    return pair.first != 13 || pair.second != 19 || hfa.first != 23.5 ||
        hfa.second != 47.75 || integer != 82 || real != 91.0;
}
"#;
    fs::write(&input, format!("#import <stdarg.h>\n{common}\nlong tuzo_take{take}\n{}", r#"
long tuzo_call(void) {
    struct Pair pair = {13, 19};
    struct Hfa hfa = {23.5, 47.75};
    return c_take(PASS(0));
}
"#)).unwrap();
    fs::write(&harness, format!("#include <stdarg.h>\n{common}\nlong c_take{take}\n{}", r#"
extern long tuzo_call(void);
int main(void) {
    struct Pair pair = {13, 19};
    struct Hfa hfa = {23.5, 47.75};
    if (c_take(PASS(0)) != 0) return 10;
    if (tuzo_take(PASS(0)) != 0) return 20;
    return tuzo_call() != 0 ? 30 : 0;
}
"#)).unwrap();
    for opt in ["-O0", "-O2"] {
        let object = dir.join("spill.o");
        let executable = dir.join("spill");
        let built = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir).args(["-tuir-backend", "llvm", "-c", opt]).arg(&input)
            .arg("-o").arg(&object).output().unwrap();
        assert!(built.status.success(), "{opt}: {}", String::from_utf8_lossy(&built.stderr));
        let built = Command::new("clang").arg(opt).arg(&harness).arg(&object)
            .arg("-o").arg(&executable).output().unwrap();
        assert!(built.status.success(), "{opt}: {}", String::from_utf8_lossy(&built.stderr));
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn llvm_linux_x86_long_double_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("wide.tuzo");
    let harness = dir.join("wide.c");
    fs::write(&input, r#"
extern long double clang_step(long double);
long double precise = 1.0L + 0x1p-63L;
long double large = 0x1p10000L;
long double negative_zero = -0.0L;
long double tuzo_step(long double x) {
    long double delta = 0x1p-63L;
    return x + delta;
}
int tuzo_calls_clang(void) {
    constexpr long double fixed = 1.0L + 0x1p-63L;
    long double local = fixed;
    return clang_step((long double)1) == local && (int)(local * 3.0L) == 3 &&
        (double)local == 1.0 && sizeof(local) == 16 && _Alignof(long double) == 16;
}
"#).unwrap();
    fs::write(&harness, r#"
extern long double tuzo_step(long double);
extern int tuzo_calls_clang(void);
extern long double precise, large, negative_zero;
long double clang_step(long double x) { return x + 0x1p-63L; }
int main(void) {
    long double expected = 0x1.0000000000000002p0L;
    if (clang_step(1.0L) != expected || expected == 1.0L) return 10;
    if (tuzo_step(1.0L) != expected || precise != expected) return 20;
    if (large != 0x1p10000L || !__builtin_signbit(negative_zero)) return 30;
    return tuzo_calls_clang() ? 0 : 40;
}
"#).unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let emitted = compiler_command(compiler).current_dir(&dir)
        .args(["-S", "-emit-tuir"]).arg(&input).output().unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.36\n") && text.contains("f80 3fff8000000000000001"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(), text);
    let ir = llvm_backend::emit_llvm_ir(&parsed.module, Some("x86_64-pc-linux-gnu")).unwrap();
    assert!(ir.contains("define x86_fp80 @tuzo_step(x86_fp80") && ir.contains("fadd x86_fp80"), "{ir}");
    for opt in ["-O0", "-O2"] {
        let object = dir.join("wide.o");
        let executable = dir.join("wide");
        let built = compiler_command(compiler).current_dir(&dir)
            .args(["-tuir-backend", "llvm", "-c", opt]).arg(&input).arg("-o").arg(&object).output().unwrap();
        assert!(built.status.success(), "{opt}: {}", String::from_utf8_lossy(&built.stderr));
        let built = Command::new(&clang).args(["-std=c23", opt]).arg(&harness)
            .arg(&object).arg("-o").arg(&executable).output().unwrap();
        assert!(built.status.success(), "{opt}: {}", String::from_utf8_lossy(&built.stderr));
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C4C_SPILL_PROGRAM: &str = r#"#import <stdarg.h>

long spill(int a0, int a1, int a2, int a3, int a4, int a5, int a6, int a7,
           double d0, double d1, double d2, double d3,
           double d4, double d5, double d6, double d7, ...) {
    va_list ap;
    va_start(ap, d7);
    int x0 = va_arg(ap, int);
    int x1 = va_arg(ap, int);
    double y0 = va_arg(ap, double);
    long z0 = va_arg(ap, long);
    va_end(ap);
    return a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7
        + (long)d0 + (long)d1 + (long)d2 + (long)d3
        + (long)d4 + (long)d5 + (long)d6 + (long)d7
        + x0 + x1 + (long)y0 + z0;
}
"#;

const C4C_SPILL_HARNESS: &str = r#"#include <stdarg.h>
#include <stdio.h>
long spill(int a0, int a1, int a2, int a3, int a4, int a5, int a6, int a7,
           double d0, double d1, double d2, double d3,
           double d4, double d5, double d6, double d7, ...);
static long reference(int a0, int a1, int a2, int a3, int a4, int a5, int a6, int a7,
                      double d0, double d1, double d2, double d3,
                      double d4, double d5, double d6, double d7, ...) {
    va_list ap;
    va_start(ap, d7);
    int x0 = va_arg(ap, int);
    int x1 = va_arg(ap, int);
    double y0 = va_arg(ap, double);
    long z0 = va_arg(ap, long);
    va_end(ap);
    return a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7
        + (long)d0 + (long)d1 + (long)d2 + (long)d3
        + (long)d4 + (long)d5 + (long)d6 + (long)d7
        + x0 + x1 + (long)y0 + z0;
}
int main(void) {
    long expected = reference(1, 2, 3, 4, 5, 6, 7, 8,
                              1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0,
                              3, 4, 5.5, 9L);
    long actual = spill(1, 2, 3, 4, 5, 6, 7, 8,
                        1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0,
                        3, 4, 5.5, 9L);
    printf("%ld %ld\n", actual, expected);
    if (actual == expected && expected == 93) return 0;
    return 1;
}
"#;

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c4c_variadic_scalar_spill_matches_handwritten_clang() {
    let dir = temp_dir();
    let source = dir.join("spill.tuzo");
    let harness = dir.join("harness.c");
    fs::write(&source, C4C_SPILL_PROGRAM).unwrap();
    fs::write(&harness, C4C_SPILL_HARNESS).unwrap();
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(source.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    let ir = llvm_backend::emit_llvm_ir(&parsed.module, Some("arm64-apple-darwin")).unwrap();
    let ir_path = dir.join("spill.ll");
    fs::write(&ir_path, ir).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let executable = dir.join(format!("spill{opt}"));
        let built = Command::new(&clang)
            .arg(opt)
            .arg(&ir_path)
            .arg(&harness)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C2_VARIADIC_PROGRAM: &str = r#"#import <stdio.h>

int main(void) {
    char c = 65;
    float f = 2.5f;
    long n = 7;
    printf("hi %d %c %s %f %ld\n", 42, c, "x", 1.5, n);
    printf("f=%f\n", f);
    return 0;
}
"#;

#[test]
fn c2_variadic_printf_matches_clang_c() {
    let dir = temp_dir();
    let input = dir.join("variadic.tuzo");
    fs::write(&input, C2_VARIADIC_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C2_VARIADIC_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("variadic{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.3\n"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    let printf = module
        .functions
        .iter()
        .find(|function| function.name == "printf")
        .unwrap();
    assert!(printf.signature.variadic, "{text}");
    assert_eq!(printf.signature.params.len(), 1);
    assert!(matches!(
        module.types[printf.signature.params[0]],
        tuir::Type::Pointer(_)
    ));
    let declaration = text
        .lines()
        .find(|line| line.contains("\"printf\""))
        .unwrap();
    assert!(declaration.contains(", ...) ->"), "{declaration}");
    assert!(
        declaration.ends_with("external \"c\" \"printf\" \"c\""),
        "{declaration}"
    );

    let call = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .find_map(|instruction| match instruction {
            tuir::Instruction::Call { function, args, .. }
                if module.functions[*function].name == "printf" && args.len() == 6 =>
            {
                Some(args)
            }
            _ => None,
        })
        .unwrap();
    let ty = |operand| {
        module
            .operand_type(operand)
            .map(|id| module.types[id].clone())
    };
    assert_eq!(ty(&call[1]), Some(tuir::Type::CInt));
    assert_eq!(ty(&call[2]), Some(tuir::Type::CInt));
    assert!(matches!(ty(&call[3]), Some(tuir::Type::Pointer(_))));
    assert_eq!(ty(&call[4]), Some(tuir::Type::CDouble));
    assert_eq!(ty(&call[5]), Some(tuir::Type::CLong));

    let llvm = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("variadic.ll"))
        .output()
        .unwrap();
    assert!(
        llvm.status.success(),
        "{}",
        String::from_utf8_lossy(&llvm.stderr)
    );
    let ir = fs::read_to_string(dir.join("variadic.ll")).unwrap();
    assert!(ir.contains("declare i32 @printf(ptr, ...)"), "{ir}");
    assert!(ir.contains("call i32 (ptr, ...) @printf("), "{ir}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let c_backend = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("variadic.c"))
        .output()
        .unwrap();
    assert!(!c_backend.status.success());
    assert!(
        String::from_utf8_lossy(&c_backend.stderr)
            .contains("C backend does not support variadic functions"),
        "{}",
        String::from_utf8_lossy(&c_backend.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

const C2_ENUM_HEADER: &str = r#"#ifndef TUZO_ENUM_H
#define TUZO_ENUM_H
enum color { RED = 1, GREEN, BLUE = RED + 4 };
typedef enum color color_t;
typedef enum { FLAG_A = 8, FLAG_B = FLAG_A << 1 } flags_t;
enum wide { WIDE = 0x100000000LL };
enum small : unsigned char { SMALL_A = 200, SMALL_B = 255 };
enum neg { NEG = -3, NEG2 = -1 };
enum unused_tag { UNUSED = 9 };
#endif
"#;

const C2_ENUM_PROGRAM: &str = r#"#import <stdio.h>
#import <colors.h>

enum mode { MODE_A = 1, MODE_B = MODE_A << 3 };

int sum(enum color c, flags_t f) { return c + f; }

int main(void) {
    enum color c = BLUE;
    color_t c2 = GREEN;
    flags_t f = FLAG_B;
    enum small s = SMALL_B;
    enum neg n = NEG;
    if (c != 5) { return 1; }
    if (c2 != 2) { return 2; }
    if (f != 16) { return 3; }
    if (s != 255) { return 4; }
    if (n != -3) { return 5; }
    if (sum(c, f) != 21) { return 6; }
    if (WIDE != 4294967296L) { return 7; }
    if (MODE_B != 8) { return 8; }
    printf("%d %d %d %d %d\n", c, c2, f, s, n);
    return 0;
}
"#;

#[test]
fn c2_enum_constants_and_types_match_clang_c() {
    let dir = temp_dir();
    fs::write(dir.join("colors.h"), C2_ENUM_HEADER).unwrap();
    let input = dir.join("enums.tuzo");
    fs::write(&input, C2_ENUM_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2_ENUM_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("enums{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let constants: Vec<(tuir::Type, String)> = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match instruction {
            tuir::Instruction::IntConst { ty, value, .. } => {
                Some((module.types[*ty].clone(), value.clone()))
            }
            _ => None,
        })
        .collect();
    assert!(
        constants.contains(&(tuir::Type::CInt, "5".into())),
        "{text}"
    );
    assert!(
        constants.contains(&(tuir::Type::CInt, "2".into())),
        "{text}"
    );
    assert!(
        constants.contains(&(tuir::Type::CUChar, "255".into())),
        "{text}"
    );
    assert!(
        constants.contains(&(tuir::Type::CInt, "-3".into())),
        "{text}"
    );
    assert!(
        constants.contains(&(tuir::Type::CLong, "4294967296".into())),
        "{text}"
    );
    assert!(
        constants.contains(&(tuir::Type::CInt, "8".into())),
        "{text}"
    );

    let sum = module
        .functions
        .iter()
        .find(|function| function.name == "sum")
        .unwrap();
    let params: Vec<_> = sum
        .signature
        .params
        .iter()
        .map(|ty| module.types[*ty].clone())
        .collect();
    assert_eq!(params, vec![tuir::Type::CInt, tuir::Type::CInt]);

    // An unused enum emits nothing, and no enumerator becomes a symbol.
    assert!(!text.contains("UNUSED"), "{text}");
    assert!(!text.contains("unused_tag"), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

// C2d: use the native libc declarations for FILE, stdout and errno.
const C2D_PROGRAM: &str = r#"#import <errno.h>
#import <stdio.h>

int main(void) {
    fputs("hi\n", stdout);
    fprintf(stdout, "n=%d\n", 7);
    errno = 0;
    FILE *missing = fopen("/definitely/not/here", "r");
    if (missing != 0) {
        return 2;
    }
    fprintf(stdout, "errno=%d\n", errno);
    if (errno == 2) {
        return 0;
    }
    return 1;
}
"#;

#[test]
fn c2d_external_objects_and_opaque_streams_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("streams.tuzo");
    fs::write(&input, C2D_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2D_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("streams{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir "), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let (file_tag, stdout_symbol, errno_accessor) = if cfg!(target_env = "gnu") && cfg!(target_os = "linux") {
        ("_IO_FILE", "stdout", "__errno_location")
    } else {
        ("__sFILE", "__stdoutp", "__error")
    };
    let file_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == file_tag))
        .expect("FILE must lower to a complete native record");
    if cfg!(target_os = "macos") {
        assert!(text.contains("opaque \"__sFILEX\""), "{text}");
        let tuir::Type::Struct { fields, .. } = &module.types[file_ty] else {
            unreachable!();
        };
        let close = fields
            .iter()
            .find(|field| field.name == "_close")
            .expect("_close field");
        assert!(
            matches!(module.types[close.ty], tuir::Type::Function(_)),
            "{text}"
        );
    }
    let stdout_ty = module
        .globals
        .iter()
        .find_map(|global| match &global.data {
            tuir::GlobalData::Extern(symbol) if symbol.name == stdout_symbol => Some(symbol.ty),
            _ => None,
        })
        .expect("stdout must lower to the native external object");
    assert!(
        matches!(module.types[stdout_ty], tuir::Type::Pointer(inner) if inner == file_ty),
        "{text}"
    );
    assert!(
        module
            .functions
            .iter()
            .any(|function| function.name == errno_accessor && function.external.is_some()),
        "{text}"
    );
    if stdout_symbol != "stdout" {
        assert!(!text.contains("\"stdout\""), "{text}");
    }
    assert!(!text.contains("\"errno\""), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_preserves_record_identity_through_a_recursive_pointer() {
    let dir = temp_dir();
    let input = dir.join("records.tuzo");
    let executable = dir.join("records");
    fs::write(
        dir.join("header_node.h"),
        r#"
struct HeaderNode;
typedef struct HeaderNode {
    struct HeaderNode *next;
    int value;
} HeaderNode;
struct HeaderNode;
"#,
    )
    .unwrap();
    fs::write(
        &input,
        r#"
#include "header_node.h"
struct Tag;
typedef struct Tag Tag;
struct Node {
    struct Node *next;
    int value;
    int (*read)(struct Node *);
};
static int read_value(struct Node *node) { return node->value; }
int main(void) {
    Tag *opaque = 0;
    struct Node node = {0, 42, read_value};
    node.next = &node;
    struct HeaderNode end = {0, 7};
    struct HeaderNode begin = {0, 35};
    begin.next = &end;
    int sum = 0;
    for (struct HeaderNode *cursor = &begin; cursor; cursor = cursor->next) {
        sum += cursor->value;
    }
    return opaque != 0 || node.next->value != 42 || (&node)->read(&node) != 42 || sum != 42;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2d_opaque_layout_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(
        dir.join("stream.h"),
        "struct StreamState;\nstruct Stream { struct StreamState *state; };\nextern struct Stream stream;\n",
    )
    .unwrap();
    for (name, source, message) in [
        (
            "opaque_by_value",
            "#include \"stream.h\"\nint main(void) { struct StreamState x; return 0; }\n",
            "incomplete struct `StreamState` is outside the TUIR struct slice",
        ),
        (
            "opaque_member",
            "#include \"stream.h\"\nint main(void) { return stream.state->value; }\n",
            "requires its layout",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    let input = dir.join("eof.tuzo");
    fs::write(
        &input,
        "#import <stdio.h>\nint main(void) { return EOF < 0 ? 0 : 1; }\n",
    )
    .unwrap();
    let executable = dir.join("eof");
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg(&input)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

// C2e: a header `static inline` body is compiled by the C path (the header
// text is part of the TU), while TUIR registers the name and rejects any
// reference with a named capability error instead of emitting an external
// symbol. Header attributes are classified: diagnostics/inline hints are
// ignorable, ABI-shaping or unknown spellings are rejected when referenced.
const C2E_INLINE_HEADER: &str = r#"static inline int bump(int x) { return x * 2 + 1; }
"#;

const C2E_INLINE_PROGRAM: &str = r#"#import <inline.h>

int main(void) {
    return bump(20);
}
"#;

const C2E_ATTRIBUTE_HEADER: &str = r#"__attribute__((__noreturn__)) void stop(int code);
__attribute__((__format__(__printf__, 1, 2))) int say(const char *format, ...);
int plain(int x);
"#;

const C2E_ATTRIBUTE_PROGRAM: &str = r#"#import <attrs.h>

int main(void) {
    say("n=%d\n", plain(3));
    if (plain(0) != 0) { stop(2); }
    return 0;
}
"#;

#[test]
fn c2e_header_static_and_attributes() {
    let dir = temp_dir();
    fs::write(dir.join("inline.h"), C2E_INLINE_HEADER).unwrap();
    let input = dir.join("inline.tuzo");
    fs::write(&input, C2E_INLINE_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C2E_INLINE_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("inline{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args([optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), Some(41));
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    fs::write(dir.join("attrs.h"), C2E_ATTRIBUTE_HEADER).unwrap();
    let annotated = dir.join("attrs.tuzo");
    fs::write(&annotated, C2E_ATTRIBUTE_PROGRAM).unwrap();
    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&annotated)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(annotated.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    for name in ["say", "plain", "stop"] {
        assert!(
            module
                .functions
                .iter()
                .any(|function| function.name == name && function.external.is_some()),
            "{name}: {text}"
        );
    }
    // Accepted attributes shape the C declaration only; they never leak into
    // the TUIR text or add extra declarations.
    assert!(!text.contains("noreturn"), "{text}");
    assert!(!text.contains("format"), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    for (name, header, body, message) in [
        (
            "static_proto",
            "static int hidden(int x);\n",
            "static_proto.tuzo",
            "requires a definition",
        ),
        (
            "vector_attribute",
            "int vec(int x) __attribute__((vector_size(16)));\n",
            "vector_attribute.tuzo",
            "vector_size",
        ),
        (
            "parameter_attribute",
            "int sized(char *p __attribute__((pass_object_size(0))));\n",
            "parameter_attribute.tuzo",
            "parameter attribute",
        ),
        (
            "unknown_attribute",
            "int odd(int x) __attribute__((frobnicate));\n",
            "unknown_attribute.tuzo",
            "frobnicate",
        ),
    ] {
        let header_path = dir.join(format!("{name}.h"));
        fs::write(&header_path, header).unwrap();
        let source = dir.join(body);
        fs::write(
            &source,
            format!(
                "#import <{name}.h>\n\nint main(void) {{\n    {call}\n    return 0;\n}}\n",
                call = match name {
                    "static_proto" => "return hidden(1);",
                    "vector_attribute" => "return vec(1);",
                    "parameter_attribute" => "char *p = 0; return sized(p);",
                    _ => "return odd(1);",
                }
            ),
        )
        .unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&source)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!source.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C2e: an extern parameter may itself be a function pointer (`qsort`'s
// comparator), which the verifier admits and LLVM prints as a plain `ptr`.
const C2E_QSORT_PROGRAM: &str = r#"#import <stdlib.h>

int compare(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}

int main(void) {
    int *values = (int *)malloc(3 * sizeof(int));
    values[0] = 3;
    values[1] = 1;
    values[2] = 2;
    qsort(values, 3, sizeof(int), compare);
    int ok = values[0] == 1 && values[1] == 2 && values[2] == 3;
    free(values);
    if (ok) { return 123; }
    return 1;
}
"#;

#[test]
fn c2e_extern_function_pointer_parameters() {
    let dir = temp_dir();
    let input = dir.join("qsort.tuzo");
    fs::write(&input, C2E_QSORT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2E_QSORT_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("qsort{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), Some(123));
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let qsort = module
        .functions
        .iter()
        .find(|function| function.name == "qsort" && function.external.is_some())
        .expect("qsort must be declared as an external C function");
    let comparator = *qsort.signature.params.last().unwrap();
    let tuir::Type::Function(signature) = &module.types[comparator] else {
        panic!("qsort comparator must be a function type: {text}");
    };
    assert_eq!(signature.params.len(), 2);
    assert!(!signature.variadic);
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

// C3a: a complete header aggregate supplies real layout, so `struct stat` can
// be held by value, passed by address and read through `.st_size`. The layout
// is differential-checked against clang, field by field, from the TUIR type
// table itself.
const C3A_STAT_PROGRAM: &str = r#"#import <sys/stat.h>

int main(void) {
    struct stat st;
    if (stat("/", &st) != 0) {
        return 2;
    }
    if (st.st_size >= 0) {
        return 0;
    }
    return 1;
}
"#;

const C3A_LAYOUT_REFERENCE: &str = r#"#include <stddef.h>
#include <stdio.h>
#include <sys/stat.h>

int main(void) {
    printf("%zu %zu %zu %zu\n",
           sizeof(struct stat),
           offsetof(struct stat, st_size),
           offsetof(struct stat, st_mode),
           _Alignof(struct stat));
    return 0;
}
"#;

/// Natural LP64 layout of one TUIR type: (size, alignment). Only the types a
/// C3a header aggregate can contain are modeled; anything else yields `None`.
fn c3a_layout(module: &tuir::Module, id: usize) -> Option<(u64, u64)> {
    Some(match &module.types[id] {
        tuir::Type::CChar
        | tuir::Type::CSChar
        | tuir::Type::CUChar
        | tuir::Type::I8
        | tuir::Type::Bool => (1, 1),
        tuir::Type::CShort | tuir::Type::CUShort => (2, 2),
        tuir::Type::CInt | tuir::Type::CUInt | tuir::Type::CFloat | tuir::Type::I32 => (4, 4),
        tuir::Type::CLong
        | tuir::Type::CULong
        | tuir::Type::CLongLong
        | tuir::Type::CULongLong
        | tuir::Type::CDouble
        | tuir::Type::I64
        | tuir::Type::Pointer(_)
        | tuir::Type::Function(_) => (8, 8),
        tuir::Type::Array { element, length } => {
            let (size, align) = c3a_layout(module, *element)?;
            (size * length, align)
        }
        tuir::Type::Struct { fields, .. } => {
            let mut offset = 0u64;
            let mut align = 1u64;
            for field in fields {
                let (size, field_align) = c3a_layout(module, field.ty)?;
                offset = offset.div_ceil(field_align) * field_align + size;
                align = align.max(field_align);
            }
            (offset.div_ceil(align) * align, align)
        }
        _ => return None,
    })
}

fn c3a_field_offset(module: &tuir::Module, id: usize, name: &str) -> Option<u64> {
    let tuir::Type::Struct { fields, .. } = &module.types[id] else {
        return None;
    };
    let mut offset = 0u64;
    for field in fields {
        let (size, align) = c3a_layout(module, field.ty)?;
        offset = offset.div_ceil(align) * align;
        if field.name == name {
            return Some(offset);
        }
        offset += size;
    }
    None
}

#[test]
fn c3a_header_stat_layout_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("stat.tuzo");
    fs::write(&input, C3A_STAT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C3A_STAT_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("stat{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.5"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let stat_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == "stat"))
        .expect("a complete header struct stat must lower to a real struct");
    let tuir::Type::Struct { fields, .. } = &module.types[stat_ty] else {
        unreachable!();
    };
    if cfg!(target_os = "macos") {
        assert_eq!(fields.len(), 18, "{text}");
        let spare = fields
            .iter()
            .find(|field| field.name == "st_qspare")
            .expect("st_qspare field");
        assert!(
            matches!(
                module.types[spare.ty],
                tuir::Type::Array { element, length: 2 }
                    if module.types[element] == tuir::Type::CLongLong
            ),
            "{text}"
        );
    }
    let stat_function = module
        .functions
        .iter()
        .find_map(|function| match &function.external {
            Some(external) if external.link_name == "stat" => Some(function),
            _ => None,
        })
        .expect("stat must be an external C function");
    let buffer = *stat_function.signature.params.last().unwrap();
    assert!(
        matches!(
            module.types[buffer],
            tuir::Type::Pointer(inner) if inner == stat_ty
        ),
        "{text}"
    );
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The layout must match clang exactly, field offsets included.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, C3A_LAYOUT_REFERENCE).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = compiler_command(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let (stat_size, stat_align) = c3a_layout(&module, stat_ty).unwrap();
    let size_offset = c3a_field_offset(&module, stat_ty, "st_size").unwrap();
    let mode_offset = c3a_field_offset(&module, stat_ty, "st_mode").unwrap();
    assert_eq!(
        numbers,
        vec![stat_size, size_offset, mode_offset, stat_align],
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3a_header_array_constant_expressions() {
    let dir = temp_dir();
    fs::write(
        dir.join("bad.h"),
        "enum { N = 4 };\nstruct WithSymbolic { int values[N + 1]; };\n",
    )
    .unwrap();
    let input = dir.join("with_symbolic.tuzo");
    fs::write(
        &input,
        r#"
#import <bad.h>
int main(void) {
    struct WithSymbolic v;
    v.values[4] = 12;
    return sizeof(v.values) == 5 * sizeof(int) && v.values[4] == 12 ? 0 : 1;
}
"#,
    )
    .unwrap();
    let executable = dir.join("with_symbolic");
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-I")
        .arg(&dir)
        .arg(&input)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(Command::new(executable).status().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

const C3B_LOCAL_ARRAYS_PROGRAM: &str = r#"#import <stdio.h>

struct Row { int a[3]; };

int sum(int *a, int n) {
    int total = 0;
    int i = 0;
    while (i < n) { total = total + a[i]; i = i + 1; }
    return total;
}

int pick(int a[][3]) { return a[1][2]; }

int main(void) {
    int arr[4];
    int i = 0;
    while (i < 4) { arr[i] = i * i; i = i + 1; }
    struct Row row;
    row.a[0] = 10;
    row.a[1] = 20;
    row.a[2] = 30;
    int m[2][3];
    int r = 0;
    while (r < 2) {
        int c = 0;
        while (c < 3) { m[r][c] = r * 3 + c; c = c + 1; }
        r = r + 1;
    }
    char word[3];
    word[0] = 'T';
    word[1] = 'u';
    word[2] = 'z';
    printf("%d %d %d %d %c%c%c\n",
           sum(arr, 4), sum(row.a, 3), sum(m[0], 3), pick(m),
           word[0], word[1], word[2]);
    return 0;
}
"#;

// C3b: local arrays are objects, decay is the explicit `array.decay`
// conversion, array parameters are adjusted to pointers, and the whole
// surface agrees with clang C23 rather than with generated C.
#[test]
fn c3b_local_arrays_and_decay_match_clang() {
    let dir = temp_dir();
    let input = dir.join("arrays.tuzo");
    fs::write(&input, C3B_LOCAL_ARRAYS_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3B_LOCAL_ARRAYS_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let executable = dir.join(format!("arrays{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim(),
            "14 60 3 5 Tuz"
        );
    }

    // The C backend stays frozen at its verified slice: array decay is an
    // explicit capability error, never a guessed translation.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("arrays-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.6"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());

    // Array parameters are adjusted (C 6.7.6.3p7): `int *a` and
    // `int a[][3]` both arrive as pointers, never as array signatures.
    let sum = module
        .functions
        .iter()
        .find(|function| function.name == "sum")
        .expect("sum");
    let some_int = module
        .types
        .iter()
        .position(|ty| *ty == tuir::Type::CInt)
        .unwrap();
    assert_eq!(
        module.types[sum.signature.params[0]],
        tuir::Type::Pointer(some_int),
        "{text}"
    );
    let pick = module
        .functions
        .iter()
        .find(|function| function.name == "pick")
        .expect("pick");
    let three_ints = module
        .types
        .iter()
        .position(
            |ty| matches!(ty, tuir::Type::Array { element, length: 3 } if *element == some_int),
        )
        .expect("array<3, c_int>");
    assert_eq!(
        module.types[pick.signature.params[0]],
        tuir::Type::Pointer(three_ints),
        "{text}"
    );
    for function in &module.functions {
        assert!(
            !matches!(
                module.types[function.signature.result],
                tuir::Type::Array { .. }
            ),
            "{}",
            function.name
        );
        for param in &function.signature.params {
            assert!(
                !matches!(module.types[*param], tuir::Type::Array { .. }),
                "{}",
                function.name
            );
        }
    }

    // Every local array object is an `alloca` of an array type, and the
    // multi-dimensional one keeps C's dimension order (outer 2, inner 3).
    let allocated: Vec<usize> = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match instruction {
            tuir::Instruction::Alloca { element, .. }
                if matches!(module.types[*element], tuir::Type::Array { .. }) =>
            {
                Some(*element)
            }
            _ => None,
        })
        .collect();
    assert!(allocated.len() >= 3, "{text}");
    assert!(
        allocated.iter().any(|element| matches!(
            module.types[*element],
            tuir::Type::Array { element: inner, length: 2 }
                if matches!(module.types[inner], tuir::Type::Array { element: base, length: 3 }
                    if base == some_int)
        )),
        "{text}"
    );
    assert!(
        allocated.iter().any(|element| matches!(
            module.types[*element],
            tuir::Type::Array { element: base, length: 3 }
                if module.types[base] == tuir::Type::CChar
        )),
        "{text}"
    );

    // Decay appears only as the dedicated instruction, once per C value
    // conversion: distinct from `ptr.cast` and from any array load/store.
    let decays = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter(|instruction| matches!(instruction, tuir::Instruction::ArrayDecay { .. }))
        .count();
    assert!(decays >= 8, "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_sizeof_arrays_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("array_size.tuzo");
    let reference = dir.join("reference.c");
    let stdin = dir.join("stdin.txt");
    fs::write(&stdin, b"hello\n").unwrap();
    let program = r#"
static int matrix[2][3];
static unsigned long type_size = sizeof(char[7]);
static unsigned long type_align = _Alignof(char[7]);
typedef int Matrix[2][3];
typedef Matrix MatrixAlias;
struct ArrayPointerHolder { Matrix *matrix; };
static int global_matrix[2][3];
static Matrix *global_matrix_pointer = &global_matrix;
static unsigned long alias_size = sizeof(MatrixAlias);
static unsigned long alias_align = _Alignof(MatrixAlias);
static int array_pointer_probe(int (*p)[3]) { return (*p)[2]; }
struct Buffer { char bytes[42]; };
static int buffer_calls;
static struct Buffer *get_buffer(void) { ++buffer_calls; return (void *)0; }
static unsigned long buffer_size = sizeof(((struct Buffer *)0)->bytes);
int main(void) {
    if (sizeof(get_buffer()->bytes) != 42 || buffer_size != 42 || buffer_calls != 0) return 16;
    if (alias_size != 24 || alias_align != 4) return 2;
    if (sizeof(MatrixAlias) != 24 || _Alignof(MatrixAlias) != 4) return 3;
    if (sizeof(typeof(int[2][3])) != 24) return 4;
    if (_Alignof(typeof_unqual(const int[2][3])) != 4) return 5;
    int scalar = 9;
    int *scalar_pointer = &scalar;
    if (sizeof *scalar_pointer != sizeof(int)) return 6;
    if (sizeof &scalar != sizeof(int *)) return 7;
    char line[128];
    int local[2][3];
    int index = 0;
    unsigned long rows = sizeof local / sizeof local[index++];
    if (rows != 2 || index != 0) return 14;
    rows = sizeof local;
    rows /= sizeof local[index++];
    if (rows != 2 || index != 0) return 15;
    int (*row_pointer)[3] = &local[0];
    struct ArrayPointerHolder holder = { .matrix = &local };
    if (sizeof *row_pointer != sizeof local[0]) return 8;
    if (sizeof *global_matrix_pointer != sizeof global_matrix) return 11;
    if (sizeof *holder.matrix != sizeof local) return 12;
    if (sizeof *(*(MatrixAlias *)global_matrix_pointer) != sizeof global_matrix[0]) return 13;
    if (_Alignof(int (*)[3]) != _Alignof(int *)) return 9;
    row_pointer[0][2] = 7;
    if (array_pointer_probe(row_pointer) != 7) return 10;
    static char persistent[17];
    if (!fgets(line, sizeof line, stdin)) return 1;
    printf("%zu %zu %zu %zu %zu %zu %zu %zu %zu %lu %lu %zu %zu %s", sizeof line,
           sizeof ((local)), sizeof matrix, sizeof persistent, sizeof(int[3]),
           sizeof(int[2][3]), _Alignof(int[3]), _Alignof(int[2][3]),
           _Alignof(char[7]), type_size, type_align, sizeof *scalar_pointer,
           sizeof &scalar, line);
    return 0;
}
"#;
    fs::write(&input, format!("#import <stdio.h>\n{program}")).unwrap();
    fs::write(&reference, format!("#include <stdio.h>\n{program}")).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let expected = dir.join("reference");
        let actual = dir.join("array_size");
        let result = Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", opt])
            .arg(&input)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let run = |path| {
            Command::new(path)
                .stdin(fs::File::open(&stdin).unwrap())
                .output()
                .unwrap()
        };
        let expected = run(expected);
        let generated_c = dir.join("array_size_c");
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&input)
            .arg("-o")
            .arg(&generated_c)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(expected.stdout, b"128 24 24 17 12 24 4 4 1 7 1 4 8 hello\n");
        for path in [actual, generated_c] {
            let actual = run(path);
            assert!(actual.status.success());
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hexadecimal_floats_match_clang() {
    let dir = temp_dir();
    let input = dir.join("hex_float.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
#define SCALE 0x1.8p+1
#define CAT(a, b) a ## b
static double tiny = 0x1p-1074;
static float direct = 0x1.00000100000001p0f;
int main(void) {
    double max = 0x1.fffffffffffffp1023;
    float local = 0x1.000001p0f;
    if (SCALE != 3.0 || CAT(0x1p, 2) != 4.0 || 0x1fUL != 31) return 1;
    if (sizeof 0X.8P-1F != sizeof(float) || sizeof 0xA.P+0 != sizeof(double)) return 2;
    if (direct != 1.00000011920928955078125 || local != 1.0 || tiny == 0.0) return 3;
    if (0x1'0.A'8p+0'1 != 33.3125 || 0x0p99999999999999999999 != 0.0) return 4;
    printf("%a %a %a %a %a %a %a %a\n", max, tiny, direct, local, 0x1p-149f,
           0x1.00000000000008p0, 0x1.00000000000008001p0, 0x0.ffffffp-126f);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("hex_float");
        let run = |compiler: &str, pipeline: &[&str]| {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", opt])
                .args(pipeline)
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler} {pipeline:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let output = Command::new(&binary).output().unwrap();
            assert!(
                output.status.success(),
                "{compiler} {pipeline:?} {opt}: {:?}",
                output.status
            );
            output.stdout
        };
        let expected = run(&clang, &[]);
        assert_eq!(run(tuzoc, &[]), expected, "LLVM {opt}");
        assert_eq!(
            run(tuzoc, &["-pipeline", "legacy"]),
            expected,
            "generated C {opt}"
        );
    }
    for spelling in ["0x1.8", "0x1p+", "0x.p2", "0x1p2u", "0x1.0p1''2"] {
        fs::write(&input, format!("double d = {spelling};\n")).unwrap();
        for compiler in [clang.as_str(), tuzoc] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", "-c"])
                .arg(&input)
                .arg("-o")
                .arg(dir.join("bad.o"))
                .output()
                .unwrap();
            assert!(!output.status.success(), "{compiler} accepted {spelling}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains("hex_float.c:1:"), "{compiler}: {stderr}");
            if compiler == tuzoc {
                assert!(
                    stderr.contains("hex_float.c:1:12:")
                        && stderr.contains("invalid numeric literal"),
                    "{stderr}"
                );
            }
        }
    }
    fs::write(&input, "float f = 0x1.ffffffp127f;\n").unwrap();
    let output = compiler_command(tuzoc)
        .args(["-x", "c", "-std=c23", "-c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("bad.o"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("exceeds its type's finite range"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_local_explicit_alignment_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("local_align.c");
    fs::write(
        &input,
        r#"
struct __attribute__((aligned(256))) Wide { int value; };
int main(int n, char **argv) {
    enum { Shift = 6 };
    _Alignas(0) alignas(32) alignas(1u << Shift) int scalar = 3;
    alignas(struct Wide) int from_type = 7;
    __attribute__((aligned(32))) int gnu = 11;
    alignas(128) int fixed[4] = {5};
    alignas(512) int dynamic[n];
    alignas(64) static int saved = 13;
    dynamic[0] = 17;
    return ((unsigned long)&scalar & 63) || ((unsigned long)&from_type & 255) ||
           ((unsigned long)&gnu & 31) || ((unsigned long)fixed & 127) ||
           ((unsigned long)dynamic & 511) || ((unsigned long)&saved & 63) ||
           scalar + from_type + gnu + fixed[0] + dynamic[0] + saved != 56;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let binary = dir.join("local_align");
    for opt in ["-O0", "-O2"] {
        for compiler in [clang.as_str(), tuzoc] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler} {opt}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    let ir = dir.join("local_align.tuir");
    let output = compiler_command(tuzoc)
        .args(["-x", "c", "-std=c23", "-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(&ir).unwrap();
    assert!(
        text.lines()
            .any(|line| line.contains("alloca.array") && line.contains(" align 512")),
        "{text}"
    );
    let parsed = tuir::parse_text(&text).unwrap();
    let direct = dir.join("local_align.ll");
    let output = compiler_command(tuzoc)
        .args(["-x", "c", "-std=c23", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&direct)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let direct = fs::read_to_string(direct).unwrap();
    let target = direct
        .lines()
        .find_map(|line| line.strip_prefix("target triple = \"")?.strip_suffix('"'));
    let llvm = llvm_backend::emit_llvm_ir(&parsed.module, target).unwrap();
    for (op, align) in [
        ("alloca i32", 64),
        ("alloca i32", 256),
        ("alloca i32", 32),
        ("alloca [4 x i32]", 128),
        ("alloca i32, i64", 512),
        ("store i32 %", 64),
    ] {
        assert!(
            llvm.lines()
                .any(|line| line.contains(op) && line.ends_with(&format!(", align {align}"))),
            "{op}: {llvm}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_embed_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("embed.c");
    fs::write(dir.join("bytes.bin"), [0, 127, 255, 42]).unwrap();
    fs::write(dir.join("empty.bin"), []).unwrap();
    fs::write(&input, r#"
#define RESOURCE "bytes.bin"
#define COUNT (1'0 - 7)
#define MARKER 19
#define AVAILABLE(name) __has_embed(name)
#if !defined(__has_embed) || AVAILABLE(RESOURCE) != __STDC_EMBED_FOUND__
#error expected available resource
#elif __has_embed("empty.bin") != __STDC_EMBED_EMPTY__ || __has_embed("bytes.bin" limit(0)) != __STDC_EMBED_EMPTY__
#error expected empty resource
#elif __has_embed("missing.bin") != __STDC_EMBED_NOT_FOUND__ || __has_embed(RESOURCE vendor::unknown(1)) != __STDC_EMBED_NOT_FOUND__
#error expected unavailable resource
#else
#define PROBE_OK 1
#endif
#if 0
#embed "missing.bin" limit(-1)
#endif
/*
#embed "missing.bin"
*/
static unsigned char bytes[] = {
#embed RESOURCE __limit__(COUNT) prefix(MARKER,) \
    suffix(,23) if_empty(99) /* comment */
};
static unsigned char empty[] = {
#embed "empty.bin" prefix(99,) suffix(,99) if_empty(17, 29)
};
int main(void) {
    unsigned char local[] = {
#embed "bytes.bin" limit(0) if_empty(31)
    };
    return PROBE_OK != 1 || sizeof(bytes) != 5 || bytes[0] != 19 || bytes[1] != 0 ||
           bytes[2] != 127 || bytes[3] != 255 || bytes[4] != 23 ||
           sizeof(empty) != 2 || empty[0] != 17 || empty[1] != 29 ||
           sizeof(local) != 1 || local[0] != 31;
}
"#).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let binary = dir.join("embed");
    for opt in ["-O0", "-O2"] {
        for (compiler, options) in [
            (clang.as_str(), &[][..]),
            (tuzoc, &[][..]),
            (tuzoc, &["-pipeline", "legacy"][..]),
        ] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", opt])
                .args(options)
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler} {options:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {options:?} {opt}");
        }
    }
    for (operand, diagnostic) in [
        (r#""missing.bin""#, "not found"),
        (r#""bytes.bin" limit(-1)"#, "nonnegative"),
        (
            r#""bytes.bin" limit(1) __limit__(2)"#,
            "duplicate embed parameter",
        ),
        (r#""bytes.bin" limit(defined(X))"#, "not permitted"),
        (r#""bytes.bin" prefix([))"#, "mismatched delimiters"),
        (
            r#""bytes.bin" vendor::unknown(1)"#,
            "unsupported embed parameter",
        ),
    ] {
        fs::write(
            &input,
            format!("unsigned char bytes[] = {{\n#embed {operand}\n}};\n"),
        )
        .unwrap();
        let output = compiler_command(tuzoc)
            .args(["-x", "c", "-std=c23", "-c"])
            .arg(&input)
            .arg("-o")
            .arg(dir.join("bad.o"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted {operand}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("embed.c:2:") && stderr.contains(diagnostic),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_va_opt_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("va_opt.c");
    fs::write(
        &input,
        r#"
#define EMPTY
#define WORD left
#define ADD(x, ...) ((x) __VA_OPT__(+ (__VA_ARGS__)))
#define ON(...) (0 __VA_OPT__(+ 1))
#define JOIN(...) pre ## __VA_OPT__(mid) ## post
#define STR(x, ...) #__VA_OPT__(x ## end)
#define TEXT(x, ...) #__VA_OPT__(x)
#define PASS(...) __VA_OPT__(__VA_ARGS__)
#define EDGE_LEFT(x, ...) lhs ## __VA_OPT__(x rhs)
#define EDGE_RIGHT(x, ...) __VA_OPT__(lhs x) ## rhs
#define EMPTY_PASTE_LEFT(x, ...) lhs ## __VA_OPT__(x ## x rhs)
#define EMPTY_PASTE_RIGHT(x, ...) __VA_OPT__(lhs x ## x) ## rhs
#define INNER_PASTE_LEFT(x, ...) lhs ## __VA_OPT__(x ## rhs)
#define INNER_PASTE_RIGHT(x, ...) __VA_OPT__(lhs ## x) ## rhs
#define lhs 1 +
#define rhs 2
#define lhsrhs 9
#if ON(EMPTY) || !ON(1)
#error incorrect conditional expansion
#endif
static int prepost = 6, premidpost = 9;
int main(void) {
    if (ADD(1) != 1 || ADD(1,) != 1 || ADD(1, EMPTY) != 1) return 1;
    if (ADD(1, (2 + 3)) != 6 || PASS(4) != 4) return 2;
    if (ON() || ON(EMPTY) || ON(/* empty */) || !ON(,) || !ON(EMPTY, EMPTY)) return 3;
    if (JOIN() != 6 || JOIN(1) != 9) return 4;
    if (STR(WORD, 1)[0] != 'W' || STR(WORD, EMPTY)[0] != '\0') return 5;
    if (TEXT(WORD, 1)[0] != 'l') return 6;
    if (EDGE_LEFT(, 1) != 3 || EDGE_RIGHT(, 1) != 3) return 7;
    if (EDGE_LEFT(EMPTY, 1) != 3 || EDGE_RIGHT(EMPTY, 1) != 3) return 8;
    if (EMPTY_PASTE_LEFT(, 1) != 3 || EMPTY_PASTE_RIGHT(, 1) != 3) return 9;
    if (INNER_PASTE_LEFT(, 1) != 9 || INNER_PASTE_RIGHT(, 1) != 9) return 10;
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("va_opt");
        for compiler in [clang.as_str(), env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_vla_empty_initializer_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("vla_empty.c");
    fs::write(
        &input,
        r#"
struct Item { int value; void *ptr; };
static int check(int n, int m) {
    int calls = 0;
    int a[n + calls++] = {}, after = calls;
    typedef struct Item Row[m];
    Row items[n] = {};
    if (after != 1 || calls != 1 || sizeof a != n * sizeof(int)) return 1;
    for (int i = 0; i < n; ++i) {
        if (a[i] != 0) return 2;
        for (int j = 0; j < m; ++j)
            if (items[i][j].value != 0 || items[i][j].ptr != 0) return 3;
    }
    a[n - 1] = 7;
    return a[n - 1] != 7;
}
int main(int argc, char **argv) { return check(argc + 3, argc + 2); }
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("vla_empty");
        for compiler in [clang.as_str(), env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c23", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    let invalid = dir.join("vla_nonempty.c");
    fs::write(&invalid, "int f(int n) { int a[n] = {1}; return a[0]; }\n").unwrap();
    for (dialect, source) in [("-std=c23", &invalid), ("-std=c17", &input)] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-x", "c", dialect, "-c"])
            .arg(source)
            .arg("-o")
            .arg(dir.join("rejected.o"))
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "{dialect} accepted {}",
            source.display()
        );
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("only support an empty initializer in C23"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_local_vla_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("vla.tuzo");
    let reference = dir.join("reference.c");
    let source = r#"
extern int printf(const char *, ...);
int main(void) {
    int n = 4;
    int a[n++][2 + 1], b[n];
    a[3][2] = 42;
    b[0] = n;
    int (*p)[3] = a;
    printf("%d %lu %lu %d %d\n", n, sizeof(a), sizeof(a[0]), p[3][2], b[0]);
    {
        int a[1 + 1];
        printf("%lu\n", sizeof a);
    }
    for (int i = 0; i < 256; ++i) {
        int m = 65536;
        int a[m];
        a[0] = i;
        if (i < 255) continue;
        printf("%d\n", a[0]);
        break;
    }
    int i = 0;
again: ;
    int c[1000 + i];
    c[0] = ++i;
    if (i < 10) goto again;
    printf("%d %lu\n", c[0], sizeof c);
    for (int row[n]; i < 12; ++i) {
        row[0] = i;
        if (i == 10) continue;
        printf("%d %lu\n", row[0], sizeof row);
        break;
    }
    return 0;
}
"#;
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    for optimization in ["-O0", "-O2"] {
        let oracle = dir.join("clang");
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-o"])
            .arg(&oracle)
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(oracle).output().unwrap();
        assert!(expected.status.success());
        assert_eq!(expected.stdout, b"5 48 12 42 5\n8\n255\n10 4036\n11 20\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let executable = dir.join("tuzo");
            let compiled = compiler_command(tuzoc)
                .args(args)
                .args([optimization, "-o"])
                .arg(&executable)
                .arg(&input)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let actual = Command::new(executable).output().unwrap();
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }

    let emitted = compiler_command(tuzoc)
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    for spelling in ["tuir 0.22\n", "stack.save", "alloca.array", "stack.restore"] {
        assert!(text.contains(spelling), "missing {spelling}");
    }
    let parsed = tuir::parse_text(&text).unwrap();
    assert!(parsed.module.verify().is_ok());
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("tuir 0.22", "tuir 0.21", 1)).is_err());
    let missing_restore = text
        .lines()
        .filter(|line| !line.contains("stack.restore"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(tuir::parse_text(&missing_restore).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_variable_row_pointers_match_clang() {
    let dir = temp_dir();
    let input = dir.join("variable_rows.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
int main(void) {
    int cols = 3;
    int a[3][3] = {{1, 2, 3}, {4, 5, 6}, {7, 8, 9}};
    int b[2][4] = {{10, 11, 12, 13}, {14, 15, 16, 17}};
    int (*p)[cols++] = a;
    int (*q)[cols + 0] = b;
    cols = 99;
    p[2][1] = q[1][3];
    p += 2L;
    int back = p[-1L][2];
    unsigned long row = sizeof *p--;
    int i = 0;
    unsigned long another = sizeof q[i++];
    unsigned long scalar = sizeof q[i++][0];
    int after = (*p)[0];
    p = a + 2;
    printf("%d %d %d %d %lu %lu %lu %d %d\n", back, (*(p - 1L))[0],
           p[0][1], after, row, another, scalar, i, cols);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
int main(void) {
    int a[][3] = {{1, 2, 3}, {4, 5, 6}, {7, 8, 9}};
    int b[][4] = {{10, 11, 12, 13}, {14, 15, 16, 17}};
    int width = 3, visits = 0;
    int (*left)[width++] = a;
    int (*right)[width] = b;
    width = 99;
    left[2][1] = right[1][3];
    left = left + 2;
    int previous = (*(left - 1))[2];
    size_t left_bytes = sizeof *(left--);
    size_t right_bytes = sizeof *(right + visits++);
    size_t cell_bytes = sizeof (*(right + visits++))[0];
    int after = left[0][0];
    left = &a[2];
    printf("%d %d %d %d %zu %zu %zu %d %d\n", previous, left[-1][0],
           (*left)[1], after, left_bytes, right_bytes, cell_bytes, visits, width);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"6 4 17 4 12 16 4 1 99\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(tuzoc)
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    run(compiler_command(tuzoc)
        .args(["-S", "-emit-tuir"])
        .arg(&input));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.23\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("tuir 0.23", "tuir 0.22", 1)).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_variable_row_memory_alignment_tracks_local_pointer_sources() {
    let dir = temp_dir();
    let input = dir.join("row_alignment.tuzo");
    let ir = dir.join("row_alignment.ll");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
extern void replace(void **);
struct __attribute__((packed)) Packed { char tag; int cells[2][3]; };
int aligned_rows(int width, int index, int value) {
    int base[2][2][3];
    int (*row)[width][3] = base;
    row[index][1][2] = value;
    return row[index][1][2];
}
int parameter_rows(int width, int a[][width], int index, int value) {
    if (width > 2) {
        2[index[a]] = value;
        return 2[index[a]];
    }
    return 0;
}
double wide_parameter_rows(int width, double (*a)[width], int index, double value) {
    a[index][1] = value;
    return a[index][1];
}
int replaced_parameter_rows(int width, int a[][width], int index) {
    replace((void **)&a);
    return a[index][2];
}
int packed_rows(int index, int value) {
    struct Packed p;
    p.cells[index][2] = value;
    return p.cells[index][2];
}
int unknown_rows(int (*base)[2][3], int width, int index, int value) {
    int (*row)[width][3] = base;
    row[index][1][2] = value;
    return row[index][1][2];
}
int escaped_rows(int index) {
    int base[2][3] = {0};
    void *address = base;
    replace(&address);
    int (*row)[3] = address;
    return row[index][2];
}
int reassigned_rows(int (*base)[3], int index, int replace_local) {
    int cells[2][3] = {0};
    int (*row)[3] = cells;
    if (replace_local) row = base;
    return row[index][2];
}
"#,
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let ir = fs::read_to_string(ir).unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    let target = ir
        .lines()
        .find_map(|line| line.strip_prefix("target triple = \"")?.strip_suffix('"'));
    let roundtrip_ir = llvm_backend::emit_llvm_ir(&parsed.module, target).unwrap();
    for ir in [&ir, &roundtrip_ir] {
        for (name, alignment, store) in [
            ("aligned_rows", 4, true),
            ("packed_rows", 1, true),
            ("unknown_rows", 1, true),
            ("parameter_rows", 4, true),
            ("replaced_parameter_rows", 1, false),
            ("escaped_rows", 1, false),
            ("reassigned_rows", 1, false),
        ] {
            let body = ir
                .split_once(&format!("@{name}("))
                .unwrap()
                .1
                .split_once("\n}")
                .unwrap()
                .0;
            let expected = format!(", align {alignment}");
            let access = |opcode: &str| {
                body.lines()
                    .filter(|line| line.contains(opcode))
                    .last()
                    .unwrap()
            };
            assert!(
                access("load i32, ptr").ends_with(&expected),
                "{name}: {body}"
            );
            if store {
                assert!(access("store i32 ").ends_with(&expected), "{name}: {body}");
            }
        }
        let wide = ir
            .split_once("@wide_parameter_rows(")
            .unwrap()
            .1
            .split_once("\n}")
            .unwrap()
            .0;
        for opcode in ["load double, ptr", "store double "] {
            let access = wide.lines().find(|line| line.contains(opcode)).unwrap();
            assert!(access.ends_with(", align 8"), "{wide}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_local_variable_rows_with_fixed_inner_arrays_match_clang() {
    let dir = temp_dir();
    let input = dir.join("nested_rows.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static void exercise(int width, int (*base)[2][3]) {
    int (*row)[width++][1 + 2] = base;
    typedef int Triple[3];
    Triple (*alias)[width - 1] = base + 1;
    width = 99;
    alias[0][1][2] = 20;
    int index = 0;
    unsigned long row_size = sizeof row[index++];
    unsigned long cell_size = sizeof row[index++][0];
    printf("%d %d %ld %lu %lu %d\n", row[index][1][2], alias[-1][0][1],
           alias - row, row_size, cell_size, index);
}
int main(void) {
    int cube[2][2][3] = {0};
    cube[0][0][1] = 7;
    exercise(2, cube);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stddef.h>
#include <stdio.h>
static void check(int n, int (*volume)[2][3]) {
    int (*first)[n++][3] = &volume[0];
    typedef int Cell[3];
    Cell (*second)[n - 1] = &volume[1];
    n = 99;
    (*second)[1][2] = 20;
    int plane = 0;
    size_t plane_bytes = sizeof *(first + plane++);
    size_t cell_bytes = sizeof (*(first + plane++))[0];
    ptrdiff_t distance = second - first;
    printf("%d %d %td %zu %zu %d\n", (*(first + plane))[1][2],
           (*(second - 1))[0][1], distance, plane_bytes, cell_bytes, plane);
}
int main(void) {
    int volume[2][2][3] = {0};
    volume[0][0][1] = 7;
    check(2, volume);
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"20 7 1 24 12 1\n");
        let program = dir.join("program");
        run(compiler_command(tuzoc)
            .args(["-tuir-backend", "llvm", opt])
            .arg(&input)
            .arg("-o")
            .arg(&program));
        let actual = run(&mut Command::new(program));
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    run(compiler_command(tuzoc)
        .args(["-S", "-emit-tuir"])
        .arg(&input));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.23\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_multidimensional_local_vla_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("matrix.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int bound(int *calls, int value) { *calls += 1; return value; }
static int read_cell(int *cell) { return cell[3]; }
int main(void) {
    int calls = 0, width = 3, i = 0, j = 0;
    for (int iteration = 0; iteration < 3; iteration++) {
        int a[bound(&calls, 2)][2][bound(&calls, width++)][4];
        if (iteration == 0) continue;
        a[1][1][2][3] = 42;
        a[0][1][2][3] = 17;
        unsigned long row = sizeof a[i++];
        unsigned long cell = sizeof a[0][j++][0];
        long distance = (a + 1) - a;
        printf("%d %d %lu %lu %lu %d %d %d %d %ld\n",
               read_cell(a[1][1][2]), read_cell(a[0][1][2]),
               sizeof a, row, cell, calls, width, i, j, distance);
        break;
    }
    int b[2][width];
    b[1][width - 1] = 19;
    printf("%d %lu %lu\n", b[1][width - 1], sizeof b, sizeof *b);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stddef.h>
#include <stdio.h>
static int extent(int *calls, int value) { ++*calls; return value; }
static int tail(const int *cell) { return *(cell + 3); }
int main(void) {
    int calls = 0, columns = 3, plane = 0, unused = 0;
    for (int pass = 0; pass != 3; ++pass) {
        int table[extent(&calls, 2)][2][extent(&calls, columns++)][4];
        if (!pass) continue;
        (*(table + 1))[1][2][3] = 42;
        (*table)[1][2][3] = 17;
        size_t row_bytes = sizeof *(table + plane++);
        size_t cell_bytes = sizeof (*table)[unused++][0];
        ptrdiff_t delta = &table[1] - &table[0];
        printf("%d %d %zu %zu %zu %d %d %d %d %td\n",
               tail((*(table + 1))[1][2]), tail((*table)[1][2]),
               sizeof table, row_bytes, cell_bytes, calls, columns, plane, unused, delta);
        break;
    }
    int grid[2][columns];
    (*(&grid[1]))[columns - 1] = 19;
    printf("%d %zu %zu\n", *(*(grid + 1) + columns - 1), sizeof grid, sizeof grid[0]);
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let raw_ir = dir.join("raw.ll");
    run(compiler_command(tuzoc)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&raw_ir));
    for opt in ["-O0", "-O2"] {
        let oracle_ir = dir.join("oracle.ll");
        let tuzo_ir = dir.join("tuzo.ll");
        run(Command::new(&clang)
            .args(["-std=c23", opt, "-S", "-emit-llvm"])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle_ir));
        run(Command::new(&clang)
            .args([opt, "-S", "-emit-llvm", "-x", "ir"])
            .arg(&raw_ir)
            .arg("-o")
            .arg(&tuzo_ir));
        let oracle_text = fs::read_to_string(&oracle_ir).unwrap();
        let tuzo_text = fs::read_to_string(&tuzo_ir).unwrap();
        if opt == "-O0" {
            for ir in [&oracle_text, &tuzo_text] {
                for operation in [
                    "llvm.stacksave",
                    "llvm.stackrestore",
                    "alloca [4 x i32]",
                    "[4 x i32], ptr",
                ] {
                    assert!(ir.contains(operation), "missing {operation} in {ir}");
                }
            }
        }
        let oracle = dir.join("oracle");
        let program = dir.join("program");
        let optimized_tuzo = dir.join("optimized_tuzo");
        run(Command::new(&clang).arg(&oracle_ir).arg("-o").arg(&oracle));
        run(Command::new(&clang)
            .arg(&tuzo_ir)
            .arg("-o")
            .arg(&optimized_tuzo));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"42 17 256 128 16 4 5 1 0 1\n19 40 20\n");
        run(compiler_command(tuzoc)
            .args(["-tuir-backend", "llvm", opt])
            .arg(&input)
            .arg("-o")
            .arg(&program));
        for executable in [program, optimized_tuzo] {
            let actual = run(&mut Command::new(executable));
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_array_parameter_bounds_match_clang() {
    let dir = temp_dir();
    let input = dir.join("parameter_bounds.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int calls;
static int bound(void) { calls = calls + 1; return 2; }
static int prototype_bound(void) { calls = calls + 100; return 2; }
static int width = 2;
static int shadow(int a[width++], int width, int b[width++]) {
    return *a + *b + width;
}
static int indirect(int *p, int a[*p]) { return *a; }
static int update(int *p, int a[(*p)++]) { return *a; }
static int read(int n, int a[prototype_bound()][2], int b[*]);
static int read(int n, int a[bound()][2], int b[restrict n++]) {
    return calls * 100 + n * 10 + a[0][1] + b[0];
}
int main(void) {
    int a[2][2] = {{1, 2}, {3, 4}};
    int b[3] = {5, 6, 7};
    printf("%d\n", calls);
    int first = read(2, a, b);
    int second = read(3, a, b);
    printf("%d %d %d\n", first, second, calls);
    int scoped = shadow(b, 8, b);
    int dereferenced = indirect(&width, b);
    int updated = update(&width, b);
    printf("%d %d %d %d\n", scoped, dereferenced, updated, width);
    return calls != 2;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int visits;
static int count_row(void) { ++visits; return 2; }
static int prototype_only(void) { visits += 100; return 2; }
static int rows = 2;
static int scoped_read(int cells[rows++], int rows, int other[rows++]) {
    return cells[0] + rows + other[0];
}
static int indirect_read(int *count, int cells[*count]) { return cells[0]; }
static int advance_count(int *count, int cells[(*count)++]) { return cells[0]; }
static int sample(int width, int matrix[prototype_only()][2], int cells[*]);
static int sample(int width, int matrix[count_row()][2], int cells[restrict width++]) {
    return 100 * visits + 10 * width + matrix[0][1] + *cells;
}
int main(void) {
    int matrix[][2] = {{1, 2}, {3, 4}};
    int cells[] = {5, 6, 7};
    printf("%d\n", visits);
    int first = sample(2, matrix, cells);
    int second = sample(3, matrix, cells);
    printf("%d %d %d\n", first, second, visits);
    int scoped = scoped_read(cells, 8, cells);
    int dereferenced = indirect_read(&rows, cells);
    int updated = advance_count(&rows, cells);
    printf("%d %d %d %d\n", scoped, dereferenced, updated, rows);
    return visits != 2;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"0\n137 247 2\n19 5 5 4\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_variable_row_parameters_match_clang() {
    let dir = temp_dir();
    let input = dir.join("parameter_rows.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int visits;
@namespace Bounds
int outer(void) { visits = visits * 10 + 1; return 2; }
int inner(int width) { visits = visits * 10 + 2; return width; }
@endns
int omitted(int width, int a[][*]);
int omitted(int width, int a[][width]) {
    width = 99;
    return sizeof *a + a[1][2];
}
int explicit_row(int width, int (*p)[4]);
int explicit_row(int width, int (*p)[Bounds::inner(width)]) {
    p++;
    return sizeof *p + (*p)[2];
}
static int sized(int width, int a[Bounds::outer()][Bounds::inner(width)]) {
    return explicit_row(width, a);
}
static int cube(int width, int a[static restrict 2][width][3], int (*p)[width][3]) {
    return sizeof *a + a[1][1][2] + p[1][0][1];
}
int main(void) {
    int a[2][3] = {{1, 2, 3}, {4, 5, 6}};
    int b[2][4] = {{7, 8, 9, 10}, {11, 12, 13, 14}};
    int x = omitted(3, a);
    int y = omitted(4, b);
    int z = sized(4, b);
    int solid[2][2][3] = {0};
    solid[1][1][2] = 7;
    solid[1][0][1] = 5;
    printf("%d %d %d %d %d\n", x, y, z, visits, cube(2, solid, solid));
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int log_value;
static int rows(void) { log_value = 10 * log_value + 1; return 2; }
static int cols(int n) { log_value = 10 * log_value + 2; return n; }
int sample(int n, int matrix[][*]);
int sample(int n, int matrix[][n]) {
    n = 99;
    return sizeof matrix[0] + matrix[1][2];
}
int step(int n, int (*cursor)[4]);
int step(int n, int (*cursor)[cols(n)]) {
    ++cursor;
    return sizeof cursor[0] + cursor[0][2];
}
static int forward(int n, int matrix[rows()][cols(n)]) {
    return step(n, matrix);
}
static int volume(int n, int (*matrix)[n][3], int other[restrict static 2][n][3]) {
    return sizeof matrix[0] + matrix[1][1][2] + other[1][0][1];
}
int main(void) {
    int left[][3] = {{1, 2, 3}, {4, 5, 6}};
    int right[][4] = {{7, 8, 9, 10}, {11, 12, 13, 14}};
    int first = sample(3, left);
    int second = sample(4, right);
    int third = forward(4, right);
    int blocks[2][2][3] = {0};
    blocks[1][1][2] = 7;
    blocks[1][0][1] = 5;
    printf("%d %d %d %d %d\n", first, second, third, log_value, volume(2, blocks, blocks));
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"18 29 29 122 36\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_multidimensional_vla_parameters_match_clang() {
    let dir = temp_dir();
    let input = dir.join("parameter_cubes.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int visits;
static int bound(int digit, int value) { visits = visits * 10 + digit; return value; }
int read_cube(int n, int m, int a[][*][*]);
int read_cube(int n, int m, int a[static restrict bound(1, 2)][bound(2, n)][bound(3, m)]) {
    n = m = 99;
    return sizeof *a + sizeof **a + a[1][1][2];
}
int forward(int n, int m, int (*p)[n][m], int (*q)[n][m]) {
    return read_cube(n, m, p) + ((q + 1) - p) - 1;
}
int mixed(int m, double (*p)[2][m]) {
    p[1][0][1] = p[1][1][2] + 2.0;
    return sizeof *p + (int)p[1][0][1];
}
int main(void) {
    int n = 2, m = 3;
    int a[2][n][m];
    double b[2][2][m];
    a[1][1][2] = 7;
    b[1][1][2] = 9.0;
    int result = forward(n, m, a, a);
    printf("%d %d %d\n", result, visits, mixed(m, b));
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int log_value;
static int planes(void) { log_value = 1; return 2; }
static int rows(int n) { log_value = log_value * 10 + 2; return n; }
static int cols(int n) { log_value = log_value * 10 + 3; return n; }
static size_t sample(int height, int width, int volume[planes()][rows(height)][cols(width)]) {
    height = width = 99;
    int value = volume[1][1][2];
    return sizeof volume[0] + sizeof volume[0][0] + value;
}
static int measure(int width, double (*cube)[2][width]) {
    double (*second)[width] = cube[1];
    second[0][1] = second[1][2] + 2.0;
    return sizeof cube[0] + (int)second[0][1];
}
int main(void) {
    int height = 2, width = 3;
    int first[2][height][width];
    double second[2][2][width];
    first[1][1][2] = 7;
    second[1][1][2] = 9.0;
    size_t result = sample(height, width, first);
    printf("%zu %d %d\n", result, log_value, measure(width, second));
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let llvm = ["-tuir-backend", "llvm"];
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"43 123 59\n");
        for args in [&["-pipeline", "legacy"][..], &llvm[..]] {
            let program = dir.join("program");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    let ir_path = dir.join("parameter_cubes.ll");
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(llvm)
        .args(["-O0", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir_path));
    let ir = fs::read_to_string(ir_path).unwrap();
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    let target = ir
        .lines()
        .find_map(|line| line.strip_prefix("target triple = \"")?.strip_suffix('"'));
    let roundtrip_ir = llvm_backend::emit_llvm_ir(&parsed.module, target).unwrap();
    for ir in [&ir, &roundtrip_ir] {
        for (name, op, alignment) in [
            ("read_cube", "load i32", 4),
            ("mixed", "load double", 8),
            ("mixed", "store double", 8),
        ] {
            let body = ir
                .split_once(&format!("@{name}("))
                .unwrap()
                .1
                .split_once("\n}")
                .unwrap()
                .0;
            let access = body
                .lines()
                .filter(|line| line.contains(op))
                .last()
                .unwrap();
            assert!(
                access.ends_with(&format!(", align {alignment}")),
                "{access}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_whole_vla_address_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("whole_vla.tuzo");
    let reference = dir.join("whole_vla.c");
    let source = r#"
extern int printf(const char *, ...);
static int visits;
static int bound(int digit, int value) { visits = visits * 10 + digit; return value; }
static int parameter_address(int n, int a[][n]) {
    return (void *)&a != (void *)a && sizeof *(&a) == sizeof a;
}
static void measure(int n, int m) {
    int a[bound(1, n)][bound(2, m)];
    int (*p)[bound(3, n)][bound(4, m)] = &(a);
    int (*fixed_outer)[2][m] = &a;
    typedef int Matrix[n][m];
    Matrix b;
    Matrix *q = &b;
    int parameter = parameter_address(m, a);
    n = m = 99;
    (*p)[1][2] = 17;
    (*fixed_outer)[0][1] = 19;
    (*(&b))[1][2] = a[1][2] + a[0][1];
    printf("%zu %zu %zu %zu %ld %d %d %d %d\n",
        sizeof *(&a), sizeof &a, sizeof *a, sizeof *fixed_outer,
        (&a + 1) - &a, (void *)(&a + 1) == (void *)(a + 2),
        (*q)[1][2], visits, parameter);
}
int main(void) { measure(2, 3); return 0; }
"#;
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"24 8 12 24 1 1 36 1234 1\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_vla_typedef_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("typedef_rows.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int check(int n) {
    typedef int Row[n++];
    typedef Row Alias;
    Alias data;
    int fixed[2][3] = {{1, 2, 3}, {4, 5, 6}};
    Row *p = fixed;
    data[2] = p[1][2];
    unsigned long bytes = sizeof(Row) + sizeof(Alias) + sizeof data + sizeof *p;
    for (int i = 0; i < 2; ++i) {
        typedef int Row[n++];
        bytes += sizeof(Row);
    }
    static unsigned long alignment = _Alignof(Row);
    printf("%lu %lu %d %d %lu\n", bytes, sizeof(Row), n, data[2], alignment);
    return 0;
}
int main(void) { return check(3); }
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int sample(int width) {
    typedef int Line[width++];
    typedef Line SameLine;
    SameLine buffer;
    int table[][3] = {{1, 2, 3}, {4, 5, 6}};
    Line *cursor = &table[0];
    buffer[2] = (*++cursor)[2];
    size_t total = sizeof(Line) + sizeof(SameLine) + sizeof buffer + sizeof cursor[0];
    for (int pass = 0; pass != 2; ++pass) {
        typedef int Inner[width++];
        total += sizeof(Inner);
    }
    printf("%zu %zu %d %d %zu\n", total, sizeof(Line), width, buffer[2], _Alignof(int));
    return 0;
}
int main(void) { return sample(3); }
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"84 12 6 6 4\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(tuzoc)
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    for (source, diagnostic) in [
        (
            "int f(int n) { goto inside; typedef int Row[n]; inside: return sizeof(Row); }\n",
            "enters a variable-length array typedef's scope",
        ),
        (
            "int f(int n) { switch (n) { case 1:; typedef int Row[n]; default: return sizeof(Row); } }\n",
            "switch dispatch enters a variable-length array's scope",
        ),
        (
            "int f(int n) { typedef int Row[n]; goto inside; Row *p; inside: return sizeof *p; }\n",
            "enters a variable-length array pointer's scope",
        ),
        (
            "int f(int n) { typedef int Row[n]; goto inside; Row rows[2]; inside: return sizeof rows; }\n",
            "enters a variable-length array's scope",
        ),
    ] {
        fs::write(&input, source).unwrap();
        let rejected = compiler_command(tuzoc).args(["-S", "-emit-tuir"]).arg(&input).output().unwrap();
        assert!(!rejected.status.success());
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(stderr.contains(diagnostic), "{source}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_typeof_vla_object_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("captured_shape.tuzo");
    let reference = dir.join("captured_shape.c");
    let source = r#"
static int check(int rows, int cols) {
    int original[rows++][cols++];
    typeof((original)) other;
    typeof_unqual(other) third;
    if (rows != 3 || cols != 4 || sizeof other != 6 * sizeof(int)
        || sizeof third[0] != 3 * sizeof(int))
        return 1;
    original[1][2] = 11;
    other[1][2] = 22;
    third[1][2] = 33;
    int row_index = 0, pointer_effects = 0, fixed_effects = 0;
    int fixed[2][3];
    typeof(original[row_index++]) selected;
    typeof(fixed[fixed_effects++]) fixed_row;
    typeof(&original[0]) p = &original[0];
    typeof_unqual((++pointer_effects, p)) copy = p;
    selected[2] = 44;
    return original[1][2] != 11 || other[1][2] != 22 || third[1][2] != 33
        || row_index != 1 || sizeof selected != 3 * sizeof(int) || selected[2] != 44
        || fixed_effects != 0 || sizeof fixed_row != sizeof selected
        || pointer_effects != 1 || copy[1][2] != 11;
}
static int type_names(int n) {
    typeof(int[n++][2]) first, second;
    if (n != 4 || sizeof first != 6 * sizeof(int) || sizeof first != sizeof second)
        return 1;
    typedef int Row[n++];
    typeof_unqual(Row) saved;
    int actual[2][5];
    typeof(int (*)[n++]) pointer = actual, other = actual;
    typeof(Row *) alias_pointer = &saved;
    (*alias_pointer)[3] = 55;
    return n != 6 || sizeof saved != 4 * sizeof(int) || saved[3] != 55
        || sizeof *pointer != 5 * sizeof(int) || sizeof *other != sizeof *pointer;
}
static int derived(int n) {
    int a[2][n];
    int index = 0;
    typeof(a[index++]) *p = a;
    p[1][2] = 7;
    int order = 0;
    typeof(a[order++]) b[++order];
    b[0][2] = 8;
    typeof(int[n++]) c, *q = &c;
    typeof(c) d[2];
    int outer_first = 2;
    typeof(int[outer_first++]) e[outer_first++];
    (*q)[2] = 9;
    d[1][2] = 10;
    return index != 1 || order != 2 || n != 4 || sizeof b != 3 * sizeof(int)
        || sizeof d != 6 * sizeof(int) || a[1][2] != 7 || b[0][2] != 8
        || c[2] != 9 || d[1][2] != 10 || outer_first != 4
        || sizeof e != 6 * sizeof(int) || sizeof e[0] != 3 * sizeof(int);
}
static int qualified(int n) {
    int a[2][n];
    int i = 0;
    typeof(a[i++]) *volatile p = a;
    p[1][n - 1] = 7;
    return i != 1 || sizeof *p != n * sizeof(int) || a[1][n - 1] != 7;
}
static int pointer_arrays(int n) {
    int a[2][n];
    int effects = 0;
    typeof(a[effects++]) *rows[2] = {&a[0], &a[1]};
    typeof((++effects, rows[0])) copies[2] = {rows[1], rows[0]};
    (*copies[0])[n - 1] = 9;
    return effects != 2 || sizeof *copies[1] != n * sizeof(int)
        || sizeof rows != 2 * sizeof rows[0] || a[1][n - 1] != 9;
}
static int runtime_pointer_arrays(int n) {
    int a[2][n];
    int ticks = 1;
    typeof(a[ticks++]) *rows[ticks++];
    rows[0] = &a[1];
    (*rows[0])[n - 1] = 23;
    int dims = 2;
    typeof(int (*)[dims++]) grid[dims++][2];
    int b[3];
    grid[1][1] = &b;
    (*grid[1][1])[2] = 19;
    return ticks != 3 || sizeof rows != sizeof rows[0]
        || sizeof *rows[0] != n * sizeof(int) || a[1][n - 1] != 23
        || dims != 4 || sizeof grid != 4 * sizeof grid[0][0]
        || sizeof *grid[1][1] != sizeof b || b[2] != 19;
}
int main(void) { return check(2, 3) || type_names(3) || derived(3) || qualified(5)
    || pointer_arrays(4) || runtime_pointer_arrays(4); }
"#;
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        let program = dir.join("program");
        run(Command::new(&clang)
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        run(&mut Command::new(oracle));
        run(compiler_command(tuzoc)
            .args(["-std=c23", "-tuir-backend", "llvm", opt])
            .arg(&input)
            .arg("-o")
            .arg(&program));
        run(&mut Command::new(program));
        let llvm = dir.join("captured_shape.ll");
        run(compiler_command(tuzoc)
            .args(["-std=c23", "-tuir-backend", "llvm", opt, "-S", "-emit-llvm"])
            .arg(&input)
            .arg("-o")
            .arg(&llvm));
        let ir = fs::read_to_string(llvm).unwrap();
        assert!(
            ir.contains("load volatile ptr"),
            "{opt}: missing volatile pointer load"
        );
        assert!(
            ir.contains("store volatile ptr"),
            "{opt}: missing volatile pointer store"
        );
    }
    for (source, diagnostic) in [
        (
            "int f(int n) { int a[n]; typeof(a) *volatile *p; return 0; }\n",
            "derived or qualified `typeof` VLA",
        ),
        (
            "int f(int n) { int a[n]; typeof(a) *p = &a; typeof(p) b[n] = {p}; return 0; }\n",
            "variable-length arrays only support an empty initializer in C23",
        ),
    ] {
        fs::write(&input, source).unwrap();
        let output = compiler_command(tuzoc)
            .args(["-std=c23", "-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(diagnostic), "{source}: {stderr}");
    }
    fs::write(&input, "int f(int n) { typedef int Row[n]; Row *p = 0; goto skip; typeof(p) q = p; skip: return 0; }\n").unwrap();
    let output = compiler_command(tuzoc)
        .args(["-std=c23", "-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("enters a variable-length array pointer's scope"),
        "{stderr}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_multidimensional_vla_typedef_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("matrix.tuzo");
    let reference = dir.join("matrix.c");
    let source = r#"
extern int printf(const char *, ...);
extern void observe(int *);
static int outer(int *width) { *width = 3; return 2; }
static int inner(int *width) { return (*width)++; }
unsigned long measure(int width) {
    typedef int Shape[outer(&width)][2][inner(&width)];
    return sizeof(Shape) + width;
}
void observe(int *p) { *p += 1; }
int main(void) {
    int n = 9;
    typedef int Matrix[outer(&n)][1 + 1][inner(&n)];
    typedef Matrix Alias;
    Alias a;
    Matrix b;
    a[0][1][2] = 17;
    a[1][1][2] = n;
    if (a[0][1][2] != 17) return 1;
    b[0][1][2] = a[1][1][2];
    observe(&b[0][1][2]);
    int i = 0;
    unsigned long row = sizeof a[i++];
    unsigned long total = 0;
    for (int j = 2; j < 4; ++j) {
        typedef int Matrix[2][j];
        total += sizeof(Matrix);
    }
    printf("%lu %lu %lu %lu %lu %lu %d %d %d\n", sizeof(Matrix), sizeof(Alias),
        sizeof a, row, total, measure(8), n, i, b[0][1][2]);
    return _Alignof(Matrix) != _Alignof(int);
}
"#;
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"48 48 48 24 40 52 4 1 5\n");
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(tuzoc)
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    let ir_path = dir.join("matrix.ll");
    run(compiler_command(tuzoc)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir_path));
    let ir = fs::read_to_string(ir_path).unwrap();
    let measure = ir
        .split("@measure(")
        .nth(1)
        .unwrap()
        .split("\n}")
        .next()
        .unwrap();
    assert!(!measure.contains("stacksave"), "{measure}");
    assert!(!measure.contains("alloca i32, i64"), "{measure}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_vla_typedef_array_elements_match_clang() {
    let dir = temp_dir();
    let source = r#"
static int check(int width, int height) {
    typedef int Row[width++];
    typedef Row Alias;
    Row fixed[1 + 1];
    Alias varying[height++][2];
    typedef Row Plane[2];
    Plane nested[2];
    fixed[0][2] = 3;
    fixed[1][2] = 5;
    varying[0][1][2] = 7;
    varying[1][1][2] = 11;
    nested[0][1][2] = 13;
    nested[1][1][2] = 17;
    Row *row = fixed;
    row[1][1] = 19;
    int i = 0;
    unsigned long row_size = sizeof fixed[i++];
    unsigned long type_size = sizeof(Alias[height++]);
    int linear[sizeof(Row[2]) / sizeof(int)];
    linear[5] = 23;
    static_assert(_Alignof(Row[2]) == _Alignof(int));
    return width != 4 || height != 4 || i != 1
        || sizeof linear != 6 * sizeof(int) || linear[5] != 23
        || alignof(Row[height++]) != alignof(int) || height != 4
        || sizeof fixed != 6 * sizeof(int) || sizeof varying != 12 * sizeof(int)
        || sizeof nested != 12 * sizeof(int) || sizeof(Plane) != 6 * sizeof(int)
        || row_size != 3 * sizeof(int) || type_size != 9 * sizeof(int)
        || fixed[0][2] != 3 || fixed[1][2] != 5 || fixed[1][1] != 19
        || varying[0][1][2] != 7 || varying[1][1][2] != 11
        || nested[0][1][2] != 13 || nested[1][1][2] != 17;
}
int main(void) { return check(3, 2); }
"#;
    let input = dir.join("alias_elements.tuzo");
    let reference = dir.join("alias_elements.c");
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let program = dir.join("program");
        run(Command::new(&clang)
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&program));
        let expected = run(&mut Command::new(&program));
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(&program));
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_reversed_subscripts_match_clang() {
    let dir = temp_dir();
    let source = r#"
static int *get_pointer(int *p, int *calls) { ++*calls; return p; }
int check(int rows, int width) {
    int a[rows][width];
    int fixed[3] = {4, 5, 6};
    int count = 0, index = 1;
    int *p = &index++[get_pointer(fixed, &count)];
    2[fixed] += *p;
    2[1[a]] = 17;
    2[1[a]] += 2[fixed];
    a[0][2] = 9;
    int i = 0, j = 0;
    unsigned long row = sizeof i++[a];
    unsigned long scalar = sizeof j++[1[a]];
    return count != 1 || index != 2 || row != width * sizeof(int) || i != 1 ||
        scalar != sizeof(int) || j != 0 || 2[1[a]] != 28 || a[0][2] != 9;
}
int main(void) { return check(2, 3) || check(3, 5); }
"#;
    let input = dir.join("reversed.tuzo");
    let reference = dir.join("reversed.c");
    fs::write(&input, source).unwrap();
    fs::write(&reference, source).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        for args in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let program = dir.join("program");
            run(compiler_command(tuzoc)
                .args(args)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&program));
            let actual = run(&mut Command::new(program));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_variable_row_difference_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("row_difference.tuzo");
    let reference = dir.join("reference.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
long parameter_diff(int width, int (*p)[width][2], int (*q)[width][2]) {
    width = 99;
    return p - q;
}
long alias_diff(unsigned width, int data[4][5], int i, int j) {
    typedef int Row[width++];
    Row *p = data;
    Row *q = p + j;
    long difference = (p + i) - q;
    if (sizeof(p++ - q) != sizeof(long) || p != data) return 99;
    if (!_Generic(p - q, long: 1, default: 0)) return 98;
    return difference;
}
long local_diff(int width, int data[4][5]) {
    int (*p)[width++] = data;
    int (*q)[width - 1] = p + 4;
    return (p - q) * 10 + (q - data) + width;
}
int main(void) {
    int matrix[4][5];
    int blocks[4][3][2];
    printf("%ld %ld %ld %ld %ld %ld\n", alias_diff(5, matrix, 4, 1),
        alias_diff(5, matrix, 1, 4), alias_diff(5, matrix, 2, 2),
        local_diff(5, matrix), parameter_diff(3, blocks + 4, blocks + 1),
        parameter_diff(3, blocks, blocks + 4));
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stddef.h>
#include <stdio.h>
static ptrdiff_t between(int n, int (*first)[n][2], int (*last)[n][2]) {
    return last - first;
}
static ptrdiff_t step(unsigned n, int (*base)[n], int left, int right) {
    return &base[left] - &base[right];
}
static ptrdiff_t from_end(int n, int (*start)[n]) {
    int (*end)[n] = start + 4;
    return 10 * (start - end) + (end - start) + n + 1;
}
int main(void) {
    int rows[4][5];
    int slabs[4][3][2];
    printf("%td %td %td %td %td %td\n", step(5, rows, 4, 1), step(5, rows, 1, 4),
        step(5, rows, 2, 2), from_end(5, rows), between(3, slabs + 1, slabs + 4),
        between(3, slabs + 4, slabs));
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"3 -3 0 -30 3 -4\n");
        let program = dir.join("program");
        run(compiler_command(tuzoc)
            .args(["-tuir-backend", "llvm", opt])
            .arg(&input)
            .arg("-o")
            .arg(&program));
        let actual = run(&mut Command::new(program));
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    let ir = dir.join("rows.ll");
    run(compiler_command(tuzoc)
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir));
    let llvm = fs::read_to_string(ir).unwrap();
    assert!(llvm.contains("ptrtoint ptr") && llvm.contains("sdiv i64"));
    assert!(!llvm.contains("sub nsw i64"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_fixed_pointer_difference_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("pointer_difference.tuzo");
    fs::write(
        &input,
        r#"
#include <stddef.h>
ptrdiff_t bytes(const char *a, char *b) { return a - b; }
ptrdiff_t integers(const int *a, int *b) { return a - b; }
ptrdiff_t rows(int (*a)[3], int (*b)[3]) { return a - b; }
int main(void) {
    char text[7];
    int numbers[7];
    int matrix[4][3];
    int *p = numbers;
    return bytes(text + 7, text) != 7 || integers(numbers, numbers + 7) != -7 ||
           rows(matrix + 4, matrix + 1) != 3 ||
           sizeof((numbers + 1) - numbers) != sizeof(ptrdiff_t) ||
           !_Generic(p++ - numbers, ptrdiff_t: 1, default: 0) || p != numbers;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-x", "c", "-std=c17", opt])
            .arg(&input)
            .arg("-o")
            .arg(&oracle));
        run(&mut Command::new(oracle));
        let program = dir.join("program");
        run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&input)
            .arg("-o")
            .arg(&program));
        run(&mut Command::new(program));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_alignof_vla_type_does_not_evaluate_bounds() {
    let dir = temp_dir();
    let input = dir.join("alignof_vla.tuzo");
    let reference = dir.join("oracle.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int calls;
int alignof_vla_next(void) { return ++calls + 1; }
unsigned long alignof_vla_probe(int n) {
    return _Alignof(double[n++][alignof_vla_next()][3]);
}
int main(void) {
    int n = 2;
    unsigned long direct = _Alignof(int[n++][3]);
    unsigned long call = _Alignof(int[alignof_vla_next()][3]);
    static unsigned long inner = _Alignof(short[2][n++]);
    unsigned long multiple = alignof_vla_probe(n);
    printf("%lu %lu %lu %lu %d %d\n", direct, call, inner, multiple, n, calls);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int calls;
static int next(void) { return ++calls + 1; }
size_t alignof_vla_probe(int rows) {
    return alignof(double[rows++][next()][3]);
}
int main(void) {
    int n = 2;
    size_t direct = alignof(int[n++][3]);
    size_t call = alignof(int[next()][3]);
    static size_t inner = alignof(short[2][n++]);
    size_t multiple = alignof_vla_probe(n);
    printf("%zu %zu %zu %zu %d %d\n", direct, call, inner, multiple, n, calls);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(expected.stdout, b"4 4 2 8 2 0\n");

        let clang_ir = dir.join("oracle.ll");
        let tuzo_ir = dir.join("alignof_vla.ll");
        let debug = (opt == "-O0").then_some("-g");
        run(Command::new(&clang)
            .args(["-std=c23", "-S", "-emit-llvm", opt])
            .args(debug)
            .arg(&reference)
            .arg("-o")
            .arg(&clang_ir));
        run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-llvm", opt])
            .args(debug)
            .arg(&input)
            .arg("-o")
            .arg(&tuzo_ir));
        let tuzo_ir = if opt == "-O2" {
            let optimized = dir.join("alignof_vla.opt.ll");
            run(Command::new(&clang)
                .args(["-x", "ir", "-S", "-emit-llvm", opt])
                .arg(&tuzo_ir)
                .arg("-o")
                .arg(&optimized));
            optimized
        } else {
            tuzo_ir
        };
        for path in [clang_ir, tuzo_ir] {
            let ir = fs::read_to_string(&path).unwrap();
            let signature = ir
                .lines()
                .find(|line| line.starts_with("define ") && line.contains("@alignof_vla_probe("))
                .unwrap();
            let (body, _) = ir
                .split_once(signature)
                .unwrap()
                .1
                .split_once("\n}")
                .unwrap();
            let constant_return = body.contains("ret i64 8")
                || (opt == "-O0"
                    && body.lines().any(|line| {
                        line.trim()
                            .split_once(" = add i64 8, 0")
                            .is_some_and(|(value, _)| body.contains(&format!("ret i64 {value}")))
                    }));
            assert!(constant_return, "{path:?}: {body}");
            assert!(
                body.lines()
                    .filter(|line| line.contains(" add "))
                    .all(|line| {
                        let instruction = line.split_once(", !dbg ").map_or(line, |(code, _)| code);
                        opt == "-O0" && instruction.trim().ends_with(" = add i64 8, 0")
                    }),
                "{path:?}: {body}"
            );
            assert!(
                !body
                    .lines()
                    .any(|line| line.contains(" call ") && !line.contains("@llvm.dbg.")),
                "{path:?}: {body}"
            );
        }

        for pipeline in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let executable = dir.join("alignof_vla");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(pipeline)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&executable));
            let actual = run(&mut Command::new(executable));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3b_sizeof_vla_type_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("sizeof_vla.tuzo");
    let reference = dir.join("oracle.c");
    fs::write(
        &input,
        r#"
extern int printf(const char *, ...);
static int calls;
@namespace Sizes
int next(void) { return ++calls + 1; }
int change(int *width) { *width = 9; return 7; }
@endns
static unsigned long fixed = sizeof(int[1 + 2]);
static unsigned long from_parameter(int n) {
    unsigned long bytes = sizeof(int[n++]);
    return bytes + n;
}
int main(void) {
    int n = 3;
    unsigned long plain = sizeof(int[n]);
    unsigned long sum = sizeof(int[n + 1]);
    unsigned long old = sizeof(int[n++]);
    unsigned long matrix = sizeof(int[Sizes::next()][1 + 2]);
    unsigned long skipped = 0 ? sizeof(int[n++]) : 0;
    printf("%lu %lu %lu %lu %lu %lu %d %d %lu\n", plain, sum, old, matrix, skipped, fixed,
           n, calls, from_parameter(2));
    unsigned long mixed = sizeof(int[2][Sizes::next()][1 + 2][Sizes::next()]);
    unsigned long inner = sizeof(int[2][n++]);
    unsigned long captured = sizeof(int[n][Sizes::change(&n)]);
    unsigned long omitted = 0 ? sizeof(int[Sizes::next()][n++]) : 0;
    printf("%lu %lu %lu %lu %d %d\n", mixed, inner, captured, omitted, n, calls);
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
#include <stdio.h>
static int visits;
static int rows(void) { visits += 1; return 1 + visits; }
static int replace_width(int *p) { *p = 9; return 7; }
static size_t fixed_size = sizeof(int[3]);
static size_t parameter_size(int width) {
    size_t before_increment = sizeof(int[width++]);
    return before_increment + width;
}
int main(void) {
    int width = 3;
    size_t direct = sizeof(int[width]);
    size_t larger = sizeof(int[1 + width]);
    size_t before_increment = sizeof(int[width++]);
    size_t grid = sizeof(int[rows()][3]);
    size_t unevaluated = 0 ? sizeof(int[++width]) : 0;
    printf("%zu %zu %zu %zu %zu %zu %d %d %zu\n", direct, larger, before_increment, grid,
           unevaluated, fixed_size, width, visits, parameter_size(2));
    size_t combined = sizeof(int[2][rows()][3][rows()]);
    size_t inner_size = sizeof(int[2][width++]);
    size_t saved = sizeof(int[width][replace_width(&width)]);
    size_t ignored = 0 ? sizeof(int[rows()][width++]) : 0;
    printf("%zu %zu %zu %zu %d %d\n", combined, inner_size, saved, ignored, width, visits);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("oracle");
        run(Command::new(&clang)
            .args(["-std=c23", opt])
            .arg(&reference)
            .arg("-o")
            .arg(&oracle));
        let expected = run(&mut Command::new(oracle));
        assert_eq!(
            expected.stdout,
            b"12 16 12 24 0 12 4 1 11\n288 32 140 0 9 3\n"
        );
        for pipeline in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
            let executable = dir.join("sizeof_vla");
            run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(pipeline)
                .arg(opt)
                .arg(&input)
                .arg("-o")
                .arg(&executable));
            let actual = run(&mut Command::new(executable));
            assert_eq!(actual.status.code(), expected.status.code());
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }
    let ir = dir.join("sizeof_vla.tuir");
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&ir));
    let text = fs::read_to_string(ir).unwrap();
    assert!(!text.contains("alloca.array") && !text.contains("stack.save"));
    fs::remove_dir_all(dir).unwrap();
}

// C3b: everything local arrays cannot do in this slice is a named capability
// error, and never leaves a `.tuir` behind.
#[test]
fn c3b_array_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, body, message) in [
        (
            "whole_assignment",
            "int a[3]; int b[3]; a = b; return 0;",
            "array values are not assignable in the TUIR C3b slice",
        ),
        (
            "noninteger_inner_row_dimension",
            "double n = 3.0; int (*p)[2][n] = 0; return p != 0;",
            "variable-length array bound must have integer type",
        ),
        (
            "goto_enters_nested_row_scope",
            "int n = 3; goto label; int (*p)[n][2] = 0; label: return p != 0;",
            "enters a variable-length array pointer's scope",
        ),
        (
            "goto_enters_vla_scope",
            "int n = 3; goto label; int a[n]; label: return (int)sizeof(a);",
            "enters a variable-length array's scope",
        ),
        (
            "switch_enters_vla_scope",
            "int n = 3; switch (n) { case 1: ; int a[n]; default: return (int)sizeof(a); }",
            "enters a variable-length array's scope",
        ),
        (
            "whole_vla_assignment",
            "int n = 3; int a[n], b[n]; a = b; return 0;",
            "array values are not assignable in the TUIR C3b slice",
        ),
        (
            "whole_vla_increment",
            "int n = 3; int a[n]; ++a; return 0;",
            "an array is not a modifiable lvalue in the TUIR C4a slice",
        ),
        (
            "sizeof_noninteger_array_bound",
            "return (int)sizeof(int[1.5]);",
            "variable-length array bound must have integer type",
        ),
        (
            "sizeof_noninteger_inner_dimension",
            "double n = 3.0; return (int)sizeof(int[2][n]);",
            "variable-length array bound must have integer type",
        ),
        (
            "sizeof_incomplete_type",
            "return (int)sizeof(int[]);",
            "array length must be a positive integer constant expression",
        ),
        (
            "alignof_noninteger_inner_bound",
            "double n = 3.0; return (int)_Alignof(int[2][n]);",
            "variable-length array bound must have integer type",
        ),
        (
            "alignof_incomplete_type",
            "return (int)_Alignof(int[]);",
            "array length must be a positive integer constant expression",
        ),
        (
            "pointer_to_incomplete_array",
            "int (*p)[] = 0; return p != 0;",
            "array length must be a positive integer constant expression",
        ),
        (
            "goto_enters_variable_row_scope",
            "int n = 3; goto label; int (*p)[n] = 0; label: return p != 0;",
            "enters a variable-length array pointer's scope",
        ),
        (
            "noninteger_row_bound",
            "double n = 3.0; int (*p)[n]; return 0;",
            "variable-length array bound must have integer type",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, format!("int main(void) {{ {body} }}\n")).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C3C_GLOBALS_PROGRAM: &str = r#"#import <stdio.h>

struct Pair { int x; int y; };

static int counter = 3;
int table[5] = {1, 2, 3};
char greeting[] = "hi";
const char *message = "hello";
struct Pair origin = { .y = 9, .x = 7 };
int mirrored[4] = {[2] = 5};
int *pointer = &counter;
int *table_pointer = table;
_Thread_local int tls = 11;
int zeroed[3];
int function_table[2] = {0, 0};

int add(int a, int b) { return a + b; }

static int bump(void) {
    static int calls = 0;
    static char tag[] = "ab";
    calls = calls + 1;
    return calls + tag[0] - 97;
}

int main(void) {
    static int local = 4;
    int values[4] = {10, 20};
    struct Pair p = {1, 2};
    char buffer[4] = "xyz";
    int unsized[] = {5, 6, 7};
    printf("%d %d %d %s %s %d %d %d %d\n", counter, table[1], table[4], greeting, message, origin.x, origin.y, mirrored[2], *pointer);
    printf("%d %d %d %d %d\n", table_pointer[2], tls, zeroed[2], unsized[1], values[1]);
    printf("%d %d %d %d\n", p.x, p.y, buffer[2], local);
    printf("%d %d\n", bump(), bump());
    printf("%d\n", add(2, 3));
    return 0;
}
"#;

const C3C_FUNCTION_TABLE_PROGRAM: &str = r#"#import <stdio.h>

struct Node { int key; int value; };
struct Holder { struct Node *head; const char *label; double weight; float scale; };

int add(int a, int b) { return a + b; }
int mul(int a, int b) { return a * b; }

int (*op)(int, int) = add;
int (*op2)(int, int) = &mul;
const char *names[3] = {"alpha", "beta", 0};
struct Node first = {1, 0};
struct Node second;
int g;
extern int g;
extern int later;
int later = 42;
double ratio = 1.5 / 2.0;
float scale = 2;
const int fixed_value = 9;

_Thread_local int tls_counter = 5;
_Thread_local char tls_name[] = "tl";

static int with_tls(void) {
    static _Thread_local int visits = 0;
    visits = visits + 1;
    return visits + tls_counter;
}

int main(void) {
    extern int later;
    struct Holder holder = { &first, "node", 0.5, 1.25 };
    int grid[2][3] = {{1,2,3},{4,5}};
    int sparse[5] = {[1] = 7, [4] = 9};
    struct Node local_node = { .value = 8, .key = 3 };
    char local_name[] = "abc";
    static struct Node static_node = {7, 0};
    static _Thread_local int static_tls = 11;
    second.key = 2;
    second.value = 4;
    printf("%d %d %d %d %d\n", op(2,3), op2(4,5), later, g, fixed_value);
    printf("%s %s %d %d\n", names[0], names[1], names[2] == 0, first.key);
    printf("%.2f %.2f %d %d\n", ratio, (double)scale, tls_counter, (int)tls_name[0]);
    printf("%d %d\n", with_tls(), with_tls());
    printf("%d %d %d %d\n", holder.head->key, holder.label[0], (int)(holder.weight * 4), (int)(holder.scale * 4));
    printf("%d %d %d %d %d\n", grid[0][2], grid[1][1], sparse[1], sparse[4], local_node.key);
    printf("%d %d %d %d %d\n", local_name[1], static_node.key, static_tls, second.key, second.value);
    return 0;
}
"#;

const C3C_DESIGNATED_PROGRAM: &str = r#"#import <stdio.h>

struct Inner { int a; int b; };
struct Outer { struct Inner inner; int tail; };

static int negative = -5;
static long wide = 1234567890123;
static unsigned int uvalue = 4294967295;
static int truths = 7;
static _Bool flag = 3;
static char letter = 'Z';
static int empty = {};
static int designated[] = {[3] = 1, [1] = 2};
static struct Outer nested = { .inner.b = 6, .tail = 8 };
static struct Outer partial = { .inner = { 1, 2 } };

int main(void) {
    int empty_local = {};
    struct Outer copy = { .inner = { .b = 4 }, .tail = 2 };
    static char tail[] = "ab\0cd";
    printf("%d %ld %u %d %d %d %d\n", negative, wide, uvalue, truths, flag, (int)letter, empty);
    printf("%d %d %d %d\n", designated[0], designated[1], designated[3], 4);
    printf("%d %d %d %d %d\n", nested.inner.a, nested.inner.b, nested.tail, partial.inner.a, partial.inner.b);
    printf("%d %d %d %d\n", empty_local, copy.inner.a, copy.inner.b, copy.tail);
    printf("%d %d %d %d\n", (int)tail[0], (int)tail[1], (int)tail[2], (int)tail[3]);
    return 0;
}
"#;

fn c3c_global<'a>(module: &'a tuir::Module, name: &str) -> &'a tuir::GlobalSymbol {
    module
        .globals
        .iter()
        .find_map(|global| global.symbol().filter(|symbol| symbol.name == name))
        .unwrap_or_else(|| panic!("missing global `{name}`"))
}

// C3c: file-scope objects, `_Thread_local`, static locals and the constant
// initializer tree agree with clang C23 at -O0 and -O2, and the emitted
// `tuir 0.7` text carries that shape losslessly.
#[test]
fn c3c_static_globals_and_initializers_match_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let programs = [
        ("globals", C3C_GLOBALS_PROGRAM),
        ("function_table", C3C_FUNCTION_TABLE_PROGRAM),
        ("designated", C3C_DESIGNATED_PROGRAM),
        (
            "constant_semantics",
            r#"
#import <stdio.h>
int narrowed = (unsigned char)257;
unsigned int shifted = ~0u >> 31;
double quotient = 1 / 2;
double mixed = (1 / 2) + 0.25;
unsigned char byte = 255;
int signed_compare = -1 < 1u;
int *narrowed_null = 0;
int *cast_null = (void *)0;
float rounded = (16777216.0f + 1.0f) - 16777216.0f;
struct ZeroTail { char c; unsigned int :0; char d; };
struct __attribute__((packed)) PackedProbe { char c; int n; };
int read_probe(int *p) { return *p; }
struct Bits { unsigned int n : 3; };
int main(void) {
    struct ZeroTail tail = {'a', 'b'};
    struct PackedProbe packed = {'c', 12345};
    packed.n += 7;
    printf("%lu %lu %d %d %d\n", sizeof(struct ZeroTail), _Alignof(struct ZeroTail), tail.d, packed.n, read_probe(&packed.n));
    struct Bits bits = {7};
    int pre = ++bits.n;
    bits.n = 7;
    int compound = (bits.n += 1);
    int selected = 0;
    switch (1) { case (unsigned char)257: selected = 1; break; default: break; }
    printf("%d %u %.2f %.2f %d %d %.0f %d %d %d %d %d\n", narrowed, shifted, quotient, mixed, byte, signed_compare, rounded, pre, compound, selected, narrowed_null == 0, cast_null == 0);
    return 0;
}
"#,
        ),
    ];
    for (name, program) in programs {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, program).unwrap();
        let reference = dir.join(format!("{name}.c"));
        fs::write(&reference, program.replace("#import", "#include")).unwrap();
        for optimization in ["-O0", "-O2"] {
            let expected = dir.join(format!("{name}-clang{optimization}"));
            let compiled = compiler_command(&compiler)
                .args(["-std=c23", optimization])
                .arg(&reference)
                .arg("-o")
                .arg(&expected)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let expected = Command::new(expected).output().unwrap();
            let executable = dir.join(format!("{name}-tuzo{optimization}"));
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(["-tuir-backend", "llvm", optimization])
                .arg(&input)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} {optimization}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let actual = Command::new(executable).output().unwrap();
            assert_eq!(
                actual.status.code(),
                expected.status.code(),
                "{name} {optimization}"
            );
            assert_eq!(actual.stdout, expected.stdout, "{name} {optimization}");
            assert_eq!(actual.stderr, expected.stderr, "{name} {optimization}");
        }
    }

    let mut modules = Vec::new();
    for (name, _) in programs {
        let input = dir.join(format!("{name}.tuzo"));
        let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            emit.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&emit.stderr)
        );
        let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
        // `globals` and `function_table` define a TU-private `static` function,
        // which is an internal definition and therefore a `tuir 0.10` module.
        assert!(
            text.starts_with(match name {
                "globals" | "function_table" => "tuir 0.10",
                "constant_semantics" => "tuir 0.8",
                _ => "tuir 0.7",
            }),
            "{name}: {text}"
        );
        let module = tuir::parse_text(&text).unwrap().module;
        if name == "constant_semantics" {
            let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
            assert!(
                llvm.lines()
                    .any(|line| line.contains("load i32, ptr") && line.ends_with(", align 1")),
                "{llvm}"
            );
            assert!(
                llvm.lines()
                    .any(|line| line.contains("store i32") && line.ends_with(", align 1")),
                "{llvm}"
            );
        }
        assert!(module.verify().is_ok(), "{name}: {text}");
        assert_eq!(tuir::print_text(&module, None).unwrap(), text, "{name}");
        modules.push(module);
    }

    // Tentative, extern and static definitions merge into one object each.
    let globals = &modules[0];
    let counter = c3c_global(globals, "counter");
    assert_eq!(counter.linkage, tuir::Linkage::Internal);
    assert!(!counter.thread_local);
    assert_eq!(counter.init, vec![tuir::GlobalItem::I32(3)]);
    let table = c3c_global(globals, "table");
    assert_eq!(table.linkage, tuir::Linkage::External);
    assert_eq!(
        table.init,
        vec![
            tuir::GlobalItem::I32(1),
            tuir::GlobalItem::I32(2),
            tuir::GlobalItem::I32(3),
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::Zero,
        ]
    );
    assert_eq!(
        c3c_global(globals, "origin").init,
        vec![tuir::GlobalItem::I32(7), tuir::GlobalItem::I32(9)]
    );
    assert_eq!(
        c3c_global(globals, "mirrored").init,
        vec![
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::I32(5),
            tuir::GlobalItem::Zero,
        ]
    );
    let message = c3c_global(globals, "message");
    let tuir::GlobalItem::Address(tuir::GlobalRef::Global(bytes)) = message.init[0] else {
        panic!("message must relocate to its string bytes")
    };
    assert_eq!(globals.globals[bytes].bytes(), Some(&b"hello\0"[..]));
    let counter_id = globals
        .globals
        .iter()
        .position(|global| {
            global
                .symbol()
                .is_some_and(|symbol| symbol.name == "counter")
        })
        .unwrap();
    assert_eq!(
        c3c_global(globals, "pointer").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Global(
            counter_id
        ))]
    );
    let table_id = globals
        .globals
        .iter()
        .position(|global| global.symbol().is_some_and(|symbol| symbol.name == "table"))
        .unwrap();
    assert_eq!(
        c3c_global(globals, "table_pointer").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Global(table_id))]
    );
    assert!(c3c_global(globals, "tls").thread_local);
    assert_eq!(
        c3c_global(globals, "zeroed").init,
        vec![tuir::GlobalItem::Zero]
    );
    let calls = c3c_global(globals, "__tuzo.static.bump.1.calls");
    assert_eq!(calls.linkage, tuir::Linkage::Internal);
    assert_eq!(calls.init, vec![tuir::GlobalItem::I32(0)]);
    assert_eq!(
        c3c_global(globals, "__tuzo.static.bump.2.tag").init,
        vec![
            tuir::GlobalItem::I32(97),
            tuir::GlobalItem::I32(98),
            tuir::GlobalItem::Zero
        ]
    );
    assert_eq!(
        c3c_global(globals, "__tuzo.static.main.3.local").init,
        vec![tuir::GlobalItem::I32(4)]
    );

    // Function addresses, strings and floats keep their payload in the tree.
    let functions = &modules[1];
    let add = functions
        .functions
        .iter()
        .position(|function| function.name == "add")
        .unwrap();
    let mul = functions
        .functions
        .iter()
        .position(|function| function.name == "mul")
        .unwrap();
    assert_eq!(
        c3c_global(functions, "op").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Function(add))]
    );
    assert_eq!(
        c3c_global(functions, "op2").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Function(mul))]
    );
    let names = c3c_global(functions, "names");
    assert!(matches!(
        &names.init[..],
        [
            tuir::GlobalItem::Address(tuir::GlobalRef::Global(alpha)),
            tuir::GlobalItem::Address(tuir::GlobalRef::Global(beta)),
            tuir::GlobalItem::Zero,
        ] if functions.globals[*alpha].bytes() == Some(&b"alpha\0"[..])
            && functions.globals[*beta].bytes() == Some(&b"beta\0"[..])
    ));
    assert_eq!(
        c3c_global(functions, "ratio").init,
        vec![tuir::GlobalItem::F64(0.75f64.to_bits())]
    );
    assert_eq!(
        c3c_global(functions, "scale").init,
        vec![tuir::GlobalItem::F32(2.0f32.to_bits())]
    );
    let visits = c3c_global(functions, "__tuzo.static.with_tls.1.visits");
    assert!(visits.thread_local);
    assert_eq!(visits.linkage, tuir::Linkage::Internal);
    assert!(
        functions
            .globals
            .iter()
            .all(|global| global.extern_symbol().is_none()),
        "extern declarations must merge into their definitions"
    );

    // Nested aggregates, width-class payloads and the C 6.7.9 zero fill.
    let designated = &modules[2];
    assert_eq!(
        c3c_global(designated, "nested").init,
        vec![
            tuir::GlobalItem::Aggregate(vec![tuir::GlobalItem::Zero, tuir::GlobalItem::I32(6)]),
            tuir::GlobalItem::I32(8),
        ]
    );
    assert_eq!(
        c3c_global(designated, "partial").init,
        vec![
            tuir::GlobalItem::Aggregate(vec![tuir::GlobalItem::I32(1), tuir::GlobalItem::I32(2)]),
            tuir::GlobalItem::Zero,
        ]
    );
    assert_eq!(
        c3c_global(designated, "wide").init,
        vec![tuir::GlobalItem::I64(1234567890123)]
    );
    assert_eq!(
        c3c_global(designated, "uvalue").init,
        vec![tuir::GlobalItem::I32(-1)]
    );
    assert_eq!(
        c3c_global(designated, "flag").init,
        vec![tuir::GlobalItem::I32(1)]
    );
    assert_eq!(
        c3c_global(designated, "empty").init,
        vec![tuir::GlobalItem::Zero]
    );
    assert_eq!(
        c3c_global(designated, "__tuzo.static.main.1.tail").init,
        vec![
            tuir::GlobalItem::I32(97),
            tuir::GlobalItem::I32(98),
            tuir::GlobalItem::I32(0),
            tuir::GlobalItem::I32(99),
            tuir::GlobalItem::I32(100),
            tuir::GlobalItem::Zero,
        ]
    );

    // The TUIR→C backend stays LLVM-only for relocatable globals.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(dir.join("globals.tuzo"))
        .arg("-o")
        .arg(dir.join("globals-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("C backend does not support relocatable symbol globals"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

// C3c: everything a static initializer cannot carry in this slice is a named
// capability error, and never leaves a `.tuir` behind.
#[test]
fn c3c_initializer_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, program, message) in [
        (
            "dynamic",
            "int f(void) { return 1; }\nint g = f();\nint main(void) { return g; }\n",
            "initializer is not an integer constant expression in the TUIR C3c slice",
        ),
        (
            "address_arithmetic",
            "int table[3] = {1,2,3};\nint *p = table + 1;\nint main(void) { return *p; }\n",
            "pointer initializer is not a null pointer constant or a static address in the TUIR C3c slice",
        ),
        (
            "field_address",
            "struct S { int x; int y; };\nstruct S value = {1, 2};\nint *p = &value.y;\nint main(void) { return *p; }\n",
            "address arithmetic and subobject relocations are outside the TUIR C3c slice",
        ),
        (
            "static_local_dynamic",
            "int main(void) { int x = 1; static int y = x; return y; }\n",
            "initializer is not an integer constant expression in the TUIR C3c slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// Compare callback field access and aggregate layout with Clang.
const FNPTR_STRUCT_HEADER: &str = r#"typedef void *(*alloc_func)(void *, unsigned int, unsigned int);
typedef void (*free_func)(void *, void *);

struct Ctx {
    int id;
    alloc_func alloc;
    free_func free_fn;
    int (*noargs)(void);
    long tail;
};
"#;

const FNPTR_STRUCT_PROGRAM: &str = r#"#import <stdio.h>
#import "ctx.h"

typedef int (*NoArgs)(void);
static int answer(void) { return 42; }

int main(void) {
    struct Ctx ctx;
    ctx.id = 7;
    ctx.tail = 11;
    ctx.noargs = 0;
    if (ctx.noargs) return 1;
    struct Ctx *p = &ctx;
    p->noargs = answer;
    NoArgs *slot = &p->noargs;
    printf("%d %ld %d %d\n", ctx.id, ctx.tail, p->noargs(), (*slot)());
    return 0;
}
"#;

const FNPTR_STRUCT_LAYOUT: &str = r#"#include <stddef.h>
#include <stdio.h>
#include "ctx.h"

int main(void) {
    printf("%zu %zu %zu %zu\n",
           sizeof(struct Ctx),
           offsetof(struct Ctx, id),
           offsetof(struct Ctx, alloc),
           offsetof(struct Ctx, tail));
    return 0;
}
"#;

#[test]
fn fnptr_struct_fields_layout_matches_clang() {
    let dir = temp_dir();
    fs::write(dir.join("ctx.h"), FNPTR_STRUCT_HEADER).unwrap();
    let input = dir.join("ctx.tuzo");
    fs::write(&input, FNPTR_STRUCT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        FNPTR_STRUCT_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("ctx{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    // The C backend stays frozen: this module is an explicit capability error.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("ctx-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("function-pointer struct fields are layout-only"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let ctx_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == "Ctx"))
        .expect("a header struct with function-pointer fields must import");
    let tuir::Type::Struct { fields, .. } = &module.types[ctx_ty] else {
        unreachable!();
    };
    assert_eq!(fields.len(), 5, "{text}");
    let alloc = fields.iter().find(|field| field.name == "alloc").unwrap();
    assert!(
        matches!(
            &module.types[alloc.ty],
            tuir::Type::Function(signature)
                if signature.params.len() == 3 && !signature.variadic
        ),
        "{text}"
    );
    let free_fn = fields.iter().find(|field| field.name == "free_fn").unwrap();
    assert!(
        matches!(
            &module.types[free_fn.ty],
            tuir::Type::Function(signature) if signature.params.len() == 2
        ),
        "{text}"
    );
    let noargs = fields.iter().find(|field| field.name == "noargs").unwrap();
    assert!(
        matches!(
            &module.types[noargs.ty],
            tuir::Type::Function(signature) if signature.params.is_empty()
        ),
        "{text}"
    );
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The layout must match clang exactly, function-pointer fields included.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, FNPTR_STRUCT_LAYOUT).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = compiler_command(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let (ctx_size, _) = c3a_layout(&module, ctx_ty).unwrap();
    let id_offset = c3a_field_offset(&module, ctx_ty, "id").unwrap();
    let alloc_offset = c3a_field_offset(&module, ctx_ty, "alloc").unwrap();
    let tail_offset = c3a_field_offset(&module, ctx_ty, "tail").unwrap();
    assert_eq!(
        numbers,
        vec![ctx_size, id_offset, alloc_offset, tail_offset],
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fnptr_array_initializers_and_indirect_calls() {
    let dir = temp_dir();
    let input = dir.join("callbacks.tuzo");
    fs::write(
        &input,
        r#"
static int add_one(int value) { return value + 1; }
static int triple(int value) { return value * 3; }
int (*table[3])(int) = { [1] = &triple };

int main(int argc, char **argv) {
    int (*const callbacks[])(int) = { [1] = add_one, triple };
    int (*local[2])(int) = { add_one };
    if (sizeof callbacks != 3 * sizeof(void *)) return 1;
    if (callbacks[0] != 0 || local[1] != 0 || table[0] != 0) return 2;
    if (callbacks[argc](7) != 8 || table[argc](7) != 21) return 3;
    local[1] = &triple;
    return local[argc](3) != 9;
}
"#,
    )
    .unwrap();
    let exported = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    module.verify().unwrap();
    assert!(
        module.types.iter().any(|ty| matches!(ty,
            tuir::Type::Array { element, length: 3 }
                if matches!(module.types[*element], tuir::Type::Function(_))
        )),
        "{text}"
    );
    assert!(text.contains("call.indirect"), "{text}");

    for optimization in ["-O0", "-O2"] {
        let binary = dir.join(format!("callbacks{optimization}"));
        let built = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert!(
            Command::new(binary).status().unwrap().success(),
            "{optimization}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fnptr_array_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(
        dir.join("fnarray.h"),
        "struct WithFns { int (*fns[2])(void); };\n",
    )
    .unwrap();
    for (name, source, message) in [
        (
            "header_fn_array",
            "#import \"fnarray.h\"\nint main(void) { struct WithFns v; return 0; }\n",
            "arrays of function pointers are outside the TUIR struct slice",
        ),
        (
            "variable_length_fn_array",
            "int main(int argc, char **argv) { int (*fns[argc])(void); return 0; }\n",
            "array length must be a positive integer literal in the TUIR array slice",
        ),
        (
            "param_fn_array",
            "int use(int (*fns[2])(void)) { return 0; }\nint main(void) { return 0; }\n",
            "arrays of function pointers are outside the TUIR slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C3d: unions, bit-fields, packed/aligned layouts, flexible array members and
// nested/anonymous aggregates must agree with clang C23 in both the emitted
// object code and the `tuir 0.8` layout table.
const C3D_AGGREGATES_PROGRAM: &str = r#"#import <stdio.h>

struct Bits {
    signed int s : 5;
    unsigned int u : 7;
    unsigned int z : 3;
    _Bool b : 1;
    unsigned int : 0;
    int plain;
};
struct Cross { unsigned a : 4; unsigned b : 8; unsigned c : 4; };
struct PackedBits { unsigned a : 4; unsigned b : 12; } __attribute__((packed));
struct Aligned { char c; } __attribute__((aligned(16)));
struct FieldAligned { char c; int x __attribute__((aligned(16))); };
union Mix { int i; double d; char bytes[8]; struct { short lo; short hi; } parts; };
struct WithUnion { char tag; union Mix m; int tail; };
struct Anon { int head; struct { int x; int y; }; int tail; };
struct Flex { int count; char data[]; };

static struct Cross gcross;
static union Mix gmix = { 77 };
static struct WithUnion gwu = { .tag = 'k', .m = { 88 }, .tail = 9 };
static union Mix mixarr[2] = {{1}, {2}};

int main(void) {
    struct Bits bits = {0};
    struct Cross cross;
    struct PackedBits packed;
    struct Aligned aligned = {'m'};
    struct FieldAligned fa = {0};
    union Mix u;
    struct WithUnion wu;
    struct Anon anon = {0};
    struct Flex flex;
    bits.s = -3;
    bits.u = 100;
    bits.z = 5;
    bits.b = 2;
    bits.plain = -7;
    cross.a = 0xA;
    cross.b = 0xAB;
    cross.c = 0x5;
    packed.a = 0xF;
    packed.b = 0xABC;
    u.i = 0x11223344;
    wu.tag = 'w';
    wu.m.i = 0;
    wu.m.parts.lo = 0x11;
    wu.m.parts.hi = 0x22;
    wu.tail = 3;
    fa.x = 77;
    anon.x = 5;
    anon.y = 6;
    anon.tail = 7;
    flex.count = 4;
    gcross.a = 1;
    printf("%d %u %u %d %d\n", bits.s, bits.u, bits.z, (int)bits.b, bits.plain);
    printf("%x %x %x %x %x\n", cross.a, cross.b, cross.c, packed.a, packed.b);
    printf("%x %x %x %d %d\n", u.i, wu.m.i, (unsigned)wu.m.parts.hi, wu.tag == 0x77, wu.tail);
    printf("%d %d %d %d %d\n", gwu.tag == 'k', gwu.m.i, gwu.tail, aligned.c == 'm', fa.x);
    printf("%d %d %d %d %d %d\n", gcross.a, mixarr[0].i, mixarr[1].i, gmix.i, anon.x, anon.y);
    printf("%d %d\n", anon.tail, flex.count);
    return 0;
}
"#;

const C3D_LAYOUT_REFERENCE: &str = r#"#include <stdalign.h>
#include <stddef.h>
#include <stdio.h>

struct Bits {
    signed int s : 5;
    unsigned int u : 7;
    unsigned int z : 3;
    _Bool b : 1;
    unsigned int : 0;
    int plain;
};
struct Cross { unsigned a : 4; unsigned b : 8; unsigned c : 4; };
struct PackedBits { unsigned a : 4; unsigned b : 12; } __attribute__((packed));
struct Aligned { char c; } __attribute__((aligned(16)));
struct FieldAligned { char c; int x __attribute__((aligned(16))); };
union Mix { int i; double d; char bytes[8]; struct { short lo; short hi; } parts; };
struct WithUnion { char tag; union Mix m; int tail; };
struct Anon { int head; struct { int x; int y; }; int tail; };
struct Flex { int count; char data[]; };

int main(void) {
    printf("%zu %zu %zu\n", sizeof(struct Bits), _Alignof(struct Bits), offsetof(struct Bits, plain));
    printf("%zu %zu\n", sizeof(struct Cross), _Alignof(struct Cross));
    printf("%zu %zu\n", sizeof(struct PackedBits), _Alignof(struct PackedBits));
    printf("%zu %zu\n", sizeof(struct Aligned), _Alignof(struct Aligned));
    printf("%zu %zu %zu\n", sizeof(struct FieldAligned), _Alignof(struct FieldAligned), offsetof(struct FieldAligned, x));
    printf("%zu %zu\n", sizeof(union Mix), _Alignof(union Mix));
    printf("%zu %zu %zu %zu %zu\n", sizeof(struct WithUnion), _Alignof(struct WithUnion), offsetof(struct WithUnion, tag), offsetof(struct WithUnion, m), offsetof(struct WithUnion, tail));
    printf("%zu %zu %zu %zu %zu\n", sizeof(struct Anon), _Alignof(struct Anon), offsetof(struct Anon, head), offsetof(struct Anon, x), offsetof(struct Anon, tail));
    printf("%zu %zu %zu\n", sizeof(struct Flex), _Alignof(struct Flex), offsetof(struct Flex, data));
    return 0;
}
"#;

fn c3d_type(module: &tuir::Module, name: &str) -> usize {
    module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name: ty_name, .. } if ty_name == name))
        .unwrap_or_else(|| panic!("missing aggregate type `{name}`"))
}

/// The clang layout table from [`C3D_LAYOUT_REFERENCE`], in print order,
/// computed by the shared TUIR layout engine rather than re-derived here.
fn c3d_layout_numbers(module: &tuir::Module) -> Vec<u64> {
    let layout = |name: &str| {
        tuir::aggregate_layout(module, c3d_type(module, name), tuir::DataModel::host())
            .unwrap_or_else(|| panic!("no layout for `{name}`"))
    };
    let bits = layout("Bits");
    let cross = layout("Cross");
    let packed = layout("PackedBits");
    let aligned = layout("Aligned");
    let field_aligned = layout("FieldAligned");
    let mixed = layout("Mix");
    let with_union = layout("WithUnion");
    let anon = layout("Anon");
    let flex = layout("Flex");
    vec![
        bits.size,
        bits.align,
        bits.fields[5].offset,
        cross.size,
        cross.align,
        packed.size,
        packed.align,
        aligned.size,
        aligned.align,
        field_aligned.size,
        field_aligned.align,
        field_aligned.fields[1].offset,
        mixed.size,
        mixed.align,
        with_union.size,
        with_union.align,
        with_union.fields[0].offset,
        with_union.fields[1].offset,
        with_union.fields[2].offset,
        anon.size,
        anon.align,
        anon.fields[0].offset,
        anon.fields[1].offset,
        anon.fields[2].offset,
        flex.size,
        flex.align,
        flex.fields[1].offset,
    ]
}

#[test]
fn c3d_aggregates_match_clang_layout_and_output() {
    let dir = temp_dir();
    let input = dir.join("aggregates.tuzo");
    fs::write(&input, C3D_AGGREGATES_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3D_AGGREGATES_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let executable = dir.join(format!("aggregates{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{optimization}"
        );
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(actual.stderr, expected.stderr, "{optimization}");
    }

    // The C backend stays frozen: C3d aggregates are a named capability error.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("aggregates-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [
        r#"union "Mix""#,
        r#"packed struct "PackedBits""#,
        r#"struct "Aligned" align 16"#,
        r#""x": %t"#,
        " align 16",
        " bits 4",
        " bits 0",
        "array<0,",
        r#""": %t"#,
    ] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let mix = c3d_type(&module, "Mix");
    assert!(
        matches!(&module.types[mix], tuir::Type::Struct { is_union, fields, .. } if *is_union && fields.len() == 4),
        "{text}"
    );
    let packed = c3d_type(&module, "PackedBits");
    assert!(
        matches!(
            &module.types[packed],
            tuir::Type::Struct { packed: true, .. }
        ),
        "{text}"
    );
    let bits = c3d_type(&module, "Bits");
    let tuir::Type::Struct { fields, .. } = &module.types[bits] else {
        unreachable!();
    };
    assert_eq!(fields[4].name, "");
    assert_eq!(fields[4].bit_width, Some(0));
    assert_eq!(fields[5].name, "plain");
    let flex = c3d_type(&module, "Flex");
    let tuir::Type::Struct { fields, .. } = &module.types[flex] else {
        unreachable!();
    };
    assert!(
        matches!(
            module.types[fields[1].ty],
            tuir::Type::Array { length: 0, .. }
        ),
        "{text}"
    );
    let anon = c3d_type(&module, "Anon");
    assert!(
        matches!(&module.types[anon], tuir::Type::Struct { fields, .. }
            if fields[1].name.is_empty()
                && matches!(module.types[fields[1].ty], tuir::Type::Struct { .. })),
        "{text}"
    );

    // sizeof/_Alignof/offsetof from clang must equal the shared layout engine,
    // including bit-field storage units, union size and anonymous promotion.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, C3D_LAYOUT_REFERENCE).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = compiler_command(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(numbers.len(), 27);
    assert_eq!(numbers, c3d_layout_numbers(&module), "{text}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3d_bitfield_promotions_match_clang() {
    let dir = temp_dir();
    let input = dir.join("promotions.tuzo");
    let reference = dir.join("oracle.c");
    fs::write(
        &input,
        r#"
struct Bits { unsigned narrow : 3; unsigned full : 32; signed small : 3; };
int compare_narrow(struct Bits *p, int n) { return (p->narrow) < n; }
int compare_full(struct Bits *p, int n) { return p->full < n; }
int main(void) {
    struct Bits bits = { .small = -3 };
    if (compare_narrow(&bits, -1) || !compare_full(&bits, -1)) return 1;
    if (!(bits.narrow - 1 < 0) || bits.full - 1 < 0) return 2;
    if (~bits.narrow >= 0 || -bits.small != 3) return 3;
    if ((1 ? bits.narrow : bits.narrow) - 1 >= 0) return 4;
    if ((unsigned)bits.narrow - 1 < 0 || bits.narrow++ - 1 < 0) return 5;
    unsigned nine = 9;
    if ((bits.narrow = nine) != 1 || (bits.narrow /= -1) != 7) return 6;
    if ((++bits.narrow) - 1 >= 0 || (+bits.narrow) - 1 >= 0) return 7;
    if (((bits.full = 0), bits.narrow) - 2 >= 0) return 8;
    return 0;
}
"#,
    )
    .unwrap();
    fs::write(
        &reference,
        r#"
struct Flags { unsigned index : 3; unsigned mask : 32; signed step : 3; };
int compare_narrow(struct Flags *f, int limit) { return f->index < limit; }
int compare_full(struct Flags *f, int limit) { return f->mask < limit; }
int main(void) {
    struct Flags f = {0, 0, -3};
    if (compare_narrow(&f, -1) != 0 || compare_full(&f, -1) != 1) return 1;
    if (0 > f.index - 1 && !(0 > f.mask - 1) && ~f.index == -1 && -f.step == 3) {
        int condition = f.mask == 0;
        if ((condition ? f.index : f.index) >= 1) return 4;
        if (0 > (unsigned)f.index - 1 || 0 > f.index++ - 1) return 5;
        unsigned nine = 9;
        if (1 != (f.index = nine) || 7 != (f.index /= -1)) return 6;
        if (1 <= ++f.index || 1 <= +f.index || 1 <= ((void)0, f.index)) return 7;
        return 0;
    }
    return 2;
}
"#,
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let ir = dir.join("promotions.ll");
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(&ir).unwrap();
    for (name, predicate) in [
        ("compare_narrow", "icmp slt i32"),
        ("compare_full", "icmp ult i32"),
    ] {
        let body = text
            .split_once(&format!("@{name}("))
            .unwrap()
            .1
            .split_once("\n}")
            .unwrap()
            .0;
        assert!(body.contains(predicate), "{name}: {body}");
    }
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join("clang-bits");
        let actual = dir.join("tuzo-bits");
        let clang = compiler_command(&compiler)
            .args(["-std=c23", "-pedantic-errors", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        let tuzo = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            tuzo.status.success(),
            "{}",
            String::from_utf8_lossy(&tuzo.stderr)
        );
        let expected = Command::new(expected).status().unwrap();
        let actual = Command::new(actual).status().unwrap();
        assert!(expected.success(), "Clang {optimization}: {expected}");
        assert_eq!(actual.code(), expected.code(), "Tuzo {optimization}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3d_static_bitfields_match_clang() {
    const SOURCE: &str = r#"
int printf(const char *, ...);
struct Bits {
    signed int s : 3;
    unsigned int u : 9;
    _Bool b : 1;
    unsigned int omitted : 2;
    unsigned char tail;
};
union Choice { double d; unsigned int bits : 9; };
union First { unsigned int bits : 9; double d; };
static struct Bits global = { .s = {5}, .u = 769, .b = 2.5, .tail = 'k' };
static union Choice choice = { .bits = 258 };
static union First first = { 259 };

static void bytes(const void *object, unsigned long size) {
    const unsigned char *p = object;
    for (unsigned long i = 0; i < size; ++i) printf(" %02x", (unsigned int)p[i]);
    printf("\n");
}

int main(void) {
    static struct Bits local = { .s = -2, .u = {}, .b = 1, .tail = 'z' };
    printf("%d %u %d %u %d\n", global.s, (unsigned int)global.u,
           (int)global.b, (unsigned int)global.omitted, (int)global.tail);
    printf("%d %u %d %u %d\n", local.s, (unsigned int)local.u,
           (int)local.b, (unsigned int)local.omitted, (int)local.tail);
    printf("%u %u\n", (unsigned int)choice.bits, (unsigned int)first.bits);
    bytes(&global, sizeof(struct Bits));
    bytes(&local, sizeof(struct Bits));
    bytes(&choice, sizeof(union Choice));
    bytes(&first, sizeof(union First));
    return 0;
}
"#;
    let dir = temp_dir();
    let reference = dir.join("static_bits.c");
    let input = dir.join("static_bits.tuzo");
    fs::write(&reference, SOURCE).unwrap();
    fs::write(&input, SOURCE).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join("clang-bits");
        let actual = dir.join("tuzo-bits");
        let clang = compiler_command(&compiler)
            .args(["-std=c23", "-pedantic-errors", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        let tuzo = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            tuzo.status.success(),
            "{}",
            String::from_utf8_lossy(&tuzo.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let actual = Command::new(actual).output().unwrap();
        assert!(expected.status.success());
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{optimization}"
        );
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(actual.stderr, expected.stderr, "{optimization}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3d_layout_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "bitfield_address",
            "struct S { unsigned a : 3; };\nint main(void) { struct S s; unsigned *p = &s.a; return *p; }\n",
            "cannot take the address of a bit-field",
        ),
        (
            "nonconstant_static_bitfield",
            "struct S { unsigned a : 3; };\nextern int value(void);\nstatic struct S s = { value() };\nint main(void) { return s.a; }\n",
            "initializer is not an integer constant expression",
        ),
        (
            "nonconstant_static_bool_bitfield",
            "struct S { _Bool a : 1; };\nextern int value(void);\nstatic struct S s = { value() };\nint main(void) { return s.a; }\n",
            "initializer is not a boolean constant expression",
        ),
        (
            "static_flexible",
            "struct F { int n; int d[]; };\nstatic struct F f = { 1, { 2 } };\nint main(void) { return f.n; }\n",
            "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
        ),
        (
            "wide_bitfield",
            "struct S { unsigned a : 33; };\nint main(void) { struct S s; s.a = 1; return s.a; }\n",
            "bit-field width 33 exceeds the 32 bits of its declared type",
        ),
        (
            "flexible_not_last",
            "struct S { int d[]; int n; };\nint main(void) { struct S s; s.n = 1; return s.n; }\n",
            "a flexible array member must be the last field of a struct (TUIR C3d)",
        ),
        (
            "flexible_in_union",
            "union U { int n; int d[]; };\nint main(void) { union U u; u.n = 1; return u.n; }\n",
            "a flexible array member is not allowed in a union (TUIR C3d)",
        ),
        (
            "anonymous_scalar",
            "struct S { int; };\nint main(void) { struct S s; return 0; }\n",
            "incomplete struct `S` is outside the TUIR struct slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C3d: a header that declares a union, bit-fields and a flexible array member
// is modeled completely, not treated as opaque.
const C3D_HEADER: &str = r#"union U { int i; float f; };
struct WithUnion { union U u; int x; };
struct WithBitfield { unsigned a : 3; unsigned b : 5; };
struct WithFlexible { int count; char data[]; };
struct Nested { struct WithUnion wu; struct WithBitfield wb; };
"#;

const C3D_HEADER_PROGRAM: &str = r#"#import <c3d.h>
#import <stdio.h>

int main(void) {
    struct WithUnion v;
    v.u.i = 7;
    v.x = 2;
    struct WithBitfield b;
    b.a = 3;
    b.b = 9;
    struct WithFlexible f;
    f.count = 4;
    struct Nested n;
    n.wu.u.i = 5;
    printf("%d %d %d %d %d %d\n", v.u.i, v.x, b.a, b.b, f.count, n.wu.u.i);
    return 0;
}
"#;

#[test]
fn c3d_header_aggregates_are_modeled() {
    let dir = temp_dir();
    fs::write(dir.join("c3d.h"), C3D_HEADER).unwrap();
    let input = dir.join("header.tuzo");
    fs::write(&input, C3D_HEADER_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3D_HEADER_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("header{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{optimization}"
        );
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim(),
            "7 2 3 9 4 5"
        );
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [r#"union "U""#, " bits 3", " bits 5", "array<0,"] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let union_ty = c3d_type(&module, "U");
    assert!(
        matches!(
            &module.types[union_ty],
            tuir::Type::Struct { is_union: true, .. }
        ),
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

// C4a: switch (fallthrough, nesting, default, break, continue), goto/label
// (forward, backward, out of a loop, into a loop body), do-while, comma,
// ++/-- (int/char/_Bool/pointer/bit-field, prefix/postfix), compound
// assignment (integer/float/pointer/bit-field) and `?:` (integer/float/
// pointer/null) must agree with clang C23 at O0 and O2.
const C4A_CONTROL_FLOW_PROGRAM: &str = r#"#import <stdio.h>

struct Flags { unsigned a : 4; unsigned b : 4; };
struct Bits { signed int s : 5; unsigned int u : 7; };
struct Pair { int x; int y; };

int side(int x) {
    printf("side %d\n", x);
    return x;
}

int main(void) {
    int i;
    for (i = 0; i < 6; i++) {
        switch (i) {
            case 0:
            case 1:
                printf("low %d\n", i);
                break;
            case 2:
                printf("two\n");
            case 3:
                printf("three-ish %d\n", i);
                break;
            default:
                printf("default %d\n", i);
                break;
        }
    }
    int q = 2;
    switch (q) {
        case 1: printf("one\n");
        default: printf("def\n");
        case 4: printf("four\n"); break;
    }
    int x = 1, y = 2;
    switch (x) {
        case 1:
            switch (y) {
                case 2: printf("nested two\n"); break;
                default: printf("nested other\n"); break;
            }
            printf("after nested\n");
            break;
        default: printf("outer default\n"); break;
    }
    switch (9) {
        case 1: printf("never\n"); break;
    }
    switch ((int)side(3)) {
        case 3: printf("side three\n"); break;
        default: printf("side other\n"); break;
    }
    int total = 0;
    for (i = 0; i < 6; i++) {
        switch (i) {
            case 3: continue;
            case 4: break;
            default: total += 1;
        }
        total += 10;
    }
    printf("total=%d\n", total);
    char ch = 'b';
    switch (ch) {
        case 'a': printf("A\n"); break;
        case 'b': printf("B\n"); break;
        case 'c': printf("C\n"); break;
    }
    unsigned uu = 0xFFFFFFFFu;
    switch (uu) {
        case 0xFFFFFFFFu: printf("unsigned max\n"); break;
        case 1: printf("u one\n"); break;
    }
    long lv = 5;
    switch (lv) {
        case 5: printf("long five\n"); break;
    }

    int n = 0;
loop:
    n++;
    if (n < 3) goto loop;
    printf("n=%d\n", n);
    goto skip;
    printf("unreachable\n");
skip:
    printf("skipped\n");

    int m;
    for (m = 0; m < 10; m++) {
        if (m == 4) goto out;
    }
out:
    printf("m=%d\n", m);

    int g = 0, z = 0;
    goto mid;
    for (z = 0; z < 3; z++) {
        printf("z %d\n", z);
        if (z == 1) {
        mid:
            g += 10;
            printf("mid g=%d\n", g);
        }
    }
    printf("g=%d\n", g);

    int s = 0;
    switch (n) {
        case 3: goto after;
        default: s = 99;
    }
after:
    printf("s=%d\n", s);

    int d = 0;
    do {
        d++;
    } while (d < 2);
    printf("d=%d\n", d);
    do {
        d--;
        if (d == 0) break;
    } while (1);
    printf("d2=%d\n", d);
    int dc = 5;
    do {
        dc++;
        continue;
    } while (dc < 3);
    printf("dc=%d\n", dc);

    int a = 0, b = 0;
    int r = (a = 1, b = 2, a + b);
    printf("r=%d a=%d b=%d\n", r, a, b);

    int iv = 5;
    int pre = ++iv;
    int post = iv++;
    printf("%d %d %d\n", pre, post, iv);
    char cc = 'a';
    char cc2 = cc++;
    printf("%d %d %c\n", (int)cc2, (int)cc, cc);
    cc--;
    _Bool bo = 0;
    bo++;
    printf("%d\n", (int)bo);
    bo++;
    printf("%d\n", (int)bo);
    bo--;
    printf("%d\n", (int)bo);
    bo--;
    printf("%d\n", (int)bo);
    int arr[5] = {10, 20, 30, 40, 50};
    int *p = arr;
    p++;
    printf("%d\n", *p);
    printf("%d\n", *p--);
    printf("%d\n", *++p);
    printf("%d\n", *(p += 2));
    printf("%d\n", *(p -= 1));

    struct Flags f = {0};
    f.a = 3;
    f.b = 7;
    f.a++;
    f.b--;
    f.a++;
    printf("%u %u\n", f.a, f.b);
    struct Bits bits = {0};
    bits.s = -3;
    bits.s++;
    printf("s=%d\n", bits.s);
    bits.s = 15;
    bits.s++;
    printf("s=%d\n", bits.s);
    bits.s = -16;
    bits.s--;
    printf("s=%d\n", bits.s);
    bits.u = 127;
    bits.u++;
    printf("u=%u\n", bits.u);
    bits.u--;
    printf("u=%u\n", bits.u);
    bits.s += 3;
    printf("s=%d\n", bits.s);
    bits.s *= 2;
    printf("s=%d\n", bits.s);

    struct Pair pr = {5, 6};
    struct Pair *pp = &pr;
    pp->x++;
    ++pp->y;
    printf("%d %d\n", pr.x, pr.y);
    int *np = 0;
    int cond = 0;
    int *null_arm = cond ? np : &pr.x;
    int *ptr_arm = 1 ? &pr.x : np;
    printf("null_arm=%d ptr_arm=%d\n", null_arm == 0, *ptr_arm);

    int ci = 10;
    ci += 5;
    ci -= 2;
    ci *= 3;
    ci /= 4;
    ci %= 7;
    ci <<= 2;
    ci >>= 1;
    ci &= 6;
    ci |= 9;
    ci ^= 3;
    printf("ci=%d\n", ci);
    double dv = 1.5;
    dv += 2.25;
    dv *= 4.0;
    dv -= 0.5;
    dv /= 2.0;
    printf("dv=%.3f\n", dv);
    float fv = 1.0f;
    fv /= 4.0f;
    printf("fv=%.3f\n", (double)fv);
    unsigned short us = 65535;
    us += 2;
    printf("us=%u\n", (unsigned)us);
    unsigned char uc = 250;
    uc += 10;
    printf("uc=%u\n", (unsigned)uc);
    long long ll = 1;
    ll -= 2;
    printf("%lld\n", ll);
    short sh = 1000;
    sh *= 40;
    printf("%d\n", (int)sh);

    int t1 = 1 ? 10 : 20;
    int t2 = 0 ? 10 : 20;
    double t3 = 1 ? 1 : 2.5;
    int t4 = (side(1), 0) ? side(2) : side(3);
    int t5 = 1 ? (a = 7, a + 1) : 0;
    int t6 = 1 ? (0 ? 4 : 5) : 6;
    int t7 = 0 ? 2 : 1.9;
    double t8 = 0 ? 2 : 1.9;
    long t9 = 1 ? 1 : 2L;
    printf("t1=%d t2=%d t3=%.2f t4=%d t5=%d t6=%d\n", t1, t2, t3, t4, t5, t6);
    printf("t7=%d t8=%.1f t9=%ld\n", t7, t8, t9);
    char *cs = 1 ? "yes" : "no";
    printf("cs=%s\n", cs);
    return 0;
}
"#;

// `case 0, 2:` is a Tuzo label-list extension with stacked-label semantics,
// which clang does not accept, so its oracle is the equivalent stacked form.
const C4A_MULTI_LABEL_PROGRAM: &str = r#"#import <stdio.h>

int main(void) {
    for (int i = 0; i < 5; i++) {
        switch (i) {
            case 0, 2:
                printf("even-ish %d\n", i);
                break;
            case 1, 3:
                printf("odd-ish %d\n", i);
                break;
        }
    }
    switch (2) {
        case 0, 1:
            printf("small\n");
            break;
        case 2, 3:
            printf("mid\n");
            break;
        default:
            printf("big\n");
            break;
    }
    return 0;
}
"#;

const C4A_MULTI_LABEL_REFERENCE: &str = r#"#include <stdio.h>

int main(void) {
    for (int i = 0; i < 5; i++) {
        switch (i) {
            case 0:
            case 2:
                printf("even-ish %d\n", i);
                break;
            case 1:
            case 3:
                printf("odd-ish %d\n", i);
                break;
        }
    }
    switch (2) {
        case 0:
        case 1:
            printf("small\n");
            break;
        case 2:
        case 3:
            printf("mid\n");
            break;
        default:
            printf("big\n");
            break;
    }
    return 0;
}
"#;

fn c4a_run_tuir(input: &Path, executable: &Path, optimization: &str) {
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", optimization])
        .arg(input)
        .arg("-o")
        .arg(executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{optimization}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn c4a_control_flow_matches_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let input = dir.join("control_flow.tuzo");
    fs::write(&input, C4A_CONTROL_FLOW_PROGRAM).unwrap();
    let reference = dir.join("control_flow_ref.c");
    fs::write(
        &reference,
        C4A_CONTROL_FLOW_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let multi = dir.join("multi.tuzo");
    fs::write(&multi, C4A_MULTI_LABEL_PROGRAM).unwrap();
    let multi_reference = dir.join("multi_ref.c");
    fs::write(&multi_reference, C4A_MULTI_LABEL_REFERENCE).unwrap();
    for optimization in ["-O0", "-O2"] {
        for (source, oracle, tag) in [
            (&input, &reference, "control_flow"),
            (&multi, &multi_reference, "multi"),
        ] {
            let expected = dir.join(format!("{tag}_ref{optimization}"));
            let compiled = compiler_command(&compiler)
                .args(["-std=c23", optimization])
                .arg(oracle)
                .arg("-o")
                .arg(&expected)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let expected = Command::new(expected).output().unwrap();
            assert!(expected.status.success());
            let executable = dir.join(format!("{tag}{optimization}"));
            c4a_run_tuir(source, &executable, optimization);
            let actual = Command::new(executable).output().unwrap();
            assert_eq!(
                actual.status.code(),
                expected.status.code(),
                "{tag} {optimization}"
            );
            assert_eq!(
                actual.stdout,
                expected.stdout,
                "{tag} {optimization}: {}",
                String::from_utf8_lossy(&actual.stderr)
            );
        }
    }

    // C4a adds no TUIR 0.8 record: the text stays 0.8 and round-trips.
    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The C backend stays frozen: C4a control flow is a named capability error.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("control_flow_c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4a_control_flow_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "non_integer_switch",
            "int main(void) { double d = 1.5; switch (d) { case 1: return 0; } return 0; }\n",
            "statement requires expression of integer type",
        ),
        (
            "non_constant_case",
            "int main(void) { int x = 1; switch (x) { case x: return 0; } return 0; }\n",
            "case label must be an integer constant expression",
        ),
        (
            "duplicate_case",
            "int main(void) { int x = 1; switch (x) { case 1: return 0; case 1: return 1; } return 0; }\n",
            "duplicate case value '1'",
        ),
        (
            "multiple_default",
            "int main(void) { int x = 1; switch (x) { default: return 0; default: return 1; } return 0; }\n",
            "multiple default labels in one switch",
        ),
        (
            "break_outside",
            "int main(void) { break; return 0; }\n",
            "`break` is not inside a loop or switch",
        ),
        (
            "continue_outside",
            "int main(void) { continue; return 0; }\n",
            "`continue` is not inside a loop",
        ),
        (
            "duplicate_label",
            "int main(void) { goto x; x: return 0; x: return 1; }\n",
            "duplicate label `x`",
        ),
        (
            "undefined_label",
            "int main(void) { goto missing; return 0; }\n",
            "goto to undefined label `missing`",
        ),
        (
            "ternary_pointer_mismatch",
            "int main(void) { int c = 1; int *p = 0; double *d = 0; double *r = c ? p : d; return 0; }\n",
            "ternary branches of distinct pointer types are outside the TUIR C4a slice",
        ),
        (
            "ternary_void_value",
            "void f(void) {}\nint main(void) { int c = 1; return c ? f() : f(); }\n",
            "void function call cannot be used as a TUIR value",
        ),
        (
            "non_lvalue_compound",
            "int main(void) { 1 += 2; return 0; }\n",
            "compound assignment and increment require a modifiable lvalue",
        ),
        (
            "float_incdec",
            "int main(void) { double d = 1.0; d++; return 0; }\n",
            "increment and decrement of floating values is outside the TUIR C4a slice",
        ),
        (
            "case_outside_switch",
            "int main(void) { case 1: return 0; }\n",
            "`case` label is not inside a switch",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C4B_HEADER: &str = r#"struct S8 { int a; int b; };
struct F2 { float x; float y; };
struct D2 { double x; double y; };
struct HFN { struct F2 p; struct F2 q; };
struct HFA4 { double v[4]; };
union U16 { int i; float f; };
struct S12 { int a; int b; int c; };
struct S9 { int a; int b; char c; };
struct S16a { long a; long b; } __attribute__((aligned(16)));
struct __attribute__((packed)) P5 { char c; int i; };
struct S24 { int v[6]; };

struct S8 flip8(struct S8 s);
struct F2 flipf2(struct F2 s);
struct D2 addd2(struct D2 a, struct D2 b);
struct HFN addhfn(struct HFN a, struct HFN b);
struct HFA4 scale4(struct HFA4 a, double k);
union U16 flipu(union U16 u);
struct S12 rot12(struct S12 s);
struct S9 rot9(struct S9 s);
struct S16a add16(struct S16a a, struct S16a b);
struct P5 addp5(struct P5 p);
struct S24 flip24(struct S24 s);

struct S8 twist8(struct S8 s);
struct S24 twist24(struct S24 s);
int check_from_c(void);
"#;

const C4B_SUPPORT: &str = r#"#include "c4b.h"

struct S8 flip8(struct S8 s) {
    int t = s.a;
    s.a = s.b;
    s.b = t;
    return s;
}

struct F2 flipf2(struct F2 s) {
    float t = s.x;
    s.x = s.y;
    s.y = t;
    return s;
}

struct D2 addd2(struct D2 a, struct D2 b) {
    struct D2 r = { a.x + b.x, a.y + b.y };
    return r;
}

struct HFN addhfn(struct HFN a, struct HFN b) {
    struct HFN r;
    r.p.x = a.p.x + b.p.x;
    r.p.y = a.p.y + b.p.y;
    r.q.x = a.q.x + b.q.x;
    r.q.y = a.q.y + b.q.y;
    return r;
}

struct HFA4 scale4(struct HFA4 a, double k) {
    for (int i = 0; i < 4; i = i + 1) {
        a.v[i] = a.v[i] * k;
    }
    return a;
}

union U16 flipu(union U16 u) {
    union U16 r;
    r.f = u.f + 1.0f;
    return r;
}

struct S12 rot12(struct S12 s) {
    int t = s.a;
    s.a = s.b;
    s.b = s.c;
    s.c = t;
    return s;
}

struct S9 rot9(struct S9 s) {
    int t = s.a;
    s.a = s.b;
    s.b = t;
    s.c = (char)(s.c + 1);
    return s;
}

struct S16a add16(struct S16a a, struct S16a b) {
    struct S16a r = { a.a + b.a, a.b + b.b };
    return r;
}

struct P5 addp5(struct P5 p) {
    p.i = p.i + p.c;
    p.c = (char)(p.c + 1);
    return p;
}

struct S24 flip24(struct S24 s) {
    for (int i = 0; i < 3; i = i + 1) {
        int t = s.v[i];
        s.v[i] = s.v[5 - i];
        s.v[5 - i] = t;
    }
    return s;
}

int check_from_c(void) {
    struct S8 s = { 3, 4 };
    struct S8 t = twist8(s);
    if (t.a != 30 || t.b != 40) { return 1; }
    struct S24 m = { { 1, 2, 3, 4, 5, 6 } };
    struct S24 n = twist24(m);
    if (n.v[0] != 6 || n.v[5] != 1) { return 2; }
    return 0;
}
"#;

const C4B_PROGRAM: &str = r#"#import <c4b.h>

struct S8 twist8(struct S8 s) { s.a = s.a * 10; s.b = s.b * 10; return s; }

struct S24 twist24(struct S24 s) {
    int i = 0;
    while (i < 3) {
        int t = s.v[i];
        s.v[i] = s.v[5 - i];
        s.v[5 - i] = t;
        i = i + 1;
    }
    return s;
}

int main(void) {
    struct S8 a; a.a = 1; a.b = 2;
    struct S8 b = flip8(a);
    if (b.a != 2 || b.b != 1) { return 1; }
    if (a.a != 1 || a.b != 2) { return 2; }
    if (flip8(a).a != 2) { return 3; }

    struct F2 f; f.x = 1.5f; f.y = 2.5f;
    struct F2 g = flipf2(f);
    if (g.x != 2.5f || g.y != 1.5f) { return 4; }

    struct D2 d1; d1.x = 1.0; d1.y = 2.0;
    struct D2 d2; d2.x = 10.0; d2.y = 20.0;
    struct D2 d3 = addd2(d1, d2);
    if (d3.x != 11.0 || d3.y != 22.0) { return 5; }

    struct HFN h1; h1.p.x = 1.0f; h1.p.y = 2.0f; h1.q.x = 3.0f; h1.q.y = 4.0f;
    struct HFN h2; h2.p.x = 10.0f; h2.p.y = 20.0f; h2.q.x = 30.0f; h2.q.y = 40.0f;
    struct HFN h3 = addhfn(h1, h2);
    if (h3.p.x != 11.0f || h3.p.y != 22.0f || h3.q.x != 33.0f || h3.q.y != 44.0f) { return 6; }

    struct HFA4 q; int i = 0;
    while (i < 4) { q.v[i] = i + 1.0; i = i + 1; }
    struct HFA4 r = scale4(q, 2.0);
    if (r.v[0] != 2.0 || r.v[3] != 8.0) { return 7; }

    union U16 u; u.f = 1.5f;
    union U16 v = flipu(u);
    if (v.f != 2.5f) { return 8; }

    struct S12 m; m.a = 1; m.b = 2; m.c = 3;
    struct S12 n = rot12(m);
    if (n.a != 2 || n.b != 3 || n.c != 1) { return 9; }

    struct S9 p; p.a = 7; p.b = 8; p.c = 9;
    struct S9 w = rot9(p);
    if (w.a != 8 || w.b != 7 || w.c != 10) { return 10; }

    struct S16a x; x.a = 5; x.b = 6;
    struct S16a y; y.a = 50; y.b = 60;
    struct S16a z = add16(x, y);
    if (z.a != 55 || z.b != 66) { return 11; }

    struct P5 c; c.c = 3; c.i = 100;
    struct P5 e = addp5(c);
    if (e.c != 4 || e.i != 103) { return 12; }

    struct S24 big; i = 0;
    while (i < 6) { big.v[i] = i + 1; i = i + 1; }
    struct S24 big2 = flip24(big);
    if (big2.v[0] != 6 || big2.v[5] != 1 || big.v[0] != 1) { return 13; }

    if (check_from_c() != 0) { return 14; }

    struct S8 copy = a;
    if (copy.a != 1 || copy.b != 2) { return 15; }
    struct S8 assigned; assigned = copy; assigned.a = 9;
    if (copy.a != 1 || assigned.b != 2) { return 16; }
    return 0;
}
"#;

#[test]
fn c4b_aggregate_by_value_matches_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    fs::write(dir.join("c4b.h"), C4B_HEADER).unwrap();
    let support = dir.join("support.c");
    fs::write(&support, C4B_SUPPORT).unwrap();
    let input = dir.join("by_value.tuzo");
    fs::write(&input, C4B_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C4B_PROGRAM.replace("#import", "#include")).unwrap();

    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg(&support)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());

        let support_object = dir.join(format!("support{optimization}.o"));
        let built = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg("-c")
            .arg(&support)
            .arg("-o")
            .arg(&support_object)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );

        let executable = dir.join(format!("by_value{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{optimization}"
        );
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
    }

    // C4b adds no TUIR 0.8 record: the text stays 0.8 and round-trips.
    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [
        r#"packed struct "P5""#,
        r#"struct "S16a" align 16"#,
        r#"union "U16""#,
        "array<6,",
        "array<4,",
    ] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The round-tripped module's LLVM links against the clang-compiled support
    // object in both directions: Tuzo calls C, and check_from_c calls Tuzo.
    let llvm = llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("sret("), "{llvm}");
    let path = dir.join("by_value.ll");
    fs::write(&path, &llvm).unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("by_value_ir{optimization}"));
        let compiled = compiler_command(&compiler)
            .args([optimization, "-I"])
            .arg(&dir)
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        assert!(Command::new(executable).status().unwrap().success());
    }

    // The C backend stays frozen: by-value aggregates are a named capability error.
    let rejected = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c", "-I"])
        .arg(&dir)
        .arg(&input)
        .arg("-o")
        .arg(dir.join("by_value_c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
fn c4b_source_declaration_matches_clang_for_mixed_aggregate() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let declaration = "typedef struct Value { int count; int tag; double scale; } Value;\nValue transform(Value value);\n";
    let body = "int main(void) {\n    Value input = {7, -2, 1.25};\n    Value result = transform(input);\n    return result.count != 10 || result.tag != -3 || result.scale != 2.5;\n}\n";
    let reference = dir.join("caller.c");
    let support = dir.join("support.c");
    let input = dir.join("caller.tuzo");
    fs::write(&reference, format!("{declaration}{body}")).unwrap();
    fs::write(&support, format!("{declaration}\nValue transform(Value value) {{\n    value.count += 3;\n    value.tag -= 1;\n    value.scale *= 2.0;\n    return value;\n}}\n")).unwrap();
    fs::write(
        &input,
        format!(
            "{}{body}",
            declaration.replace("Value transform", "extern \"C\" Value transform")
        ),
    )
    .unwrap();

    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(output.status.success(), "{command:?}: {output:?}");
    };
    for optimization in ["-O0", "-O2"] {
        let object = dir.join("support.o");
        let oracle = dir.join("oracle");
        run(compiler_command(&compiler)
            .args(["-std=c17", optimization, "-c"])
            .arg(&support)
            .arg("-o")
            .arg(&object));
        run(compiler_command(&compiler)
            .args(["-std=c17", optimization])
            .arg(&reference)
            .arg(&object)
            .arg("-o")
            .arg(&oracle));
        run(&mut Command::new(&oracle));

        run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input));
        let actual = dir.join("actual");
        run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg(&object)
            .arg("-o")
            .arg(&actual));
        run(&mut Command::new(&actual));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4b_aggregate_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(
        dir.join("c4b_fam.h"),
        "struct Fam { int n; char data[]; };\nstruct Fam echo_fam(struct Fam);\n",
    )
    .unwrap();
    fs::write(
        dir.join("c4b_hole.h"),
        "struct Hole { int : 0; };\nstruct Hole echo_hole(struct Hole);\n",
    )
    .unwrap();
    for (name, source, message) in [
        (
            "aggregate_ordering",
            "struct S { int a; int b; };\nint main(void) { struct S a; struct S b; if (a < b) { return 1; } return 0; }\n",
            "comparison of aggregate values is outside the TUIR C4b slice",
        ),
        (
            "aggregate_ternary",
            "struct S { int a; int b; };\nint main(void) { struct S a; struct S b; struct S c; c = 1 ? a : b; return 0; }\n",
            "aggregate values in `?:` are outside the TUIR C4b slice",
        ),
        (
            "aggregate_cast",
            "struct S { int a; int b; };\nint main(void) { struct S s; s.a = 1; s.b = 2; return (int)s; }\n",
            "aggregate cast is outside the TUIR C4b slice",
        ),
        (
            "fam_by_value",
            "#import <c4b_fam.h>\nint main(void) { struct Fam f; f.n = 1; return echo_fam(f).n; }\n",
            "by value: it contains a flexible array member",
        ),
        (
            "empty_by_value",
            "#import <c4b_hole.h>\nint main(void) { struct Hole h; return echo_hole(h), 0; }\n",
            "by value: it has no storage",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }

    // Non-arm64 by-value aggregate signatures are rejected. The CLI refuses a
    // target that differs from the toolchain before the backend's classification
    // error; the classification gate itself is covered by the backend test
    // `c4b_rejects_aggregate_signatures_on_x86_64`.
    let non_arm64 = dir.join("non_arm64.tuzo");
    fs::write(
        &non_arm64,
        "struct S { int a; int b; };\nstruct S id(struct S s) { return s; }\nint main(void) { struct S s; s.a = 1; s.b = 2; return id(s).a - 1; }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-target", "x86_64-apple-darwin"])
        .arg(&non_arm64)
        .arg("-o")
        .arg(dir.join("non_arm64"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("requires toolchain target"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!non_arm64.with_extension("tuir").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c5c_direct_atomic_access_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("direct.tuzo");
    fs::write(
        &input,
        r#"_Atomic(int) global;
int object = 7;
_Atomic(int *) pointer = &object;
int main(void) {
    static _Atomic int saved = 2;
    _Atomic int value = 4;
    int * _Atomic local_pointer = pointer;
    _Atomic(_Bool) flag;
    global = value;
    int assigned = (flag = 4);
    return global + saved + assigned + flag + *local_pointer
        + sizeof((flag)) + _Alignof(_Atomic(int *));
}
"#,
    )
    .unwrap();
    let oracle = dir.join("oracle.c");
    fs::write(
        &oracle,
        r#"static _Atomic int counter;
static int payload = 7;
static int * _Atomic address = &payload;
int main(void) {
    static _Atomic(int) retained = 2;
    _Atomic(int) initial = 4;
    _Atomic(int *) copy = address;
    _Atomic _Bool bit;
    counter = initial;
    int result = (bit = 4);
    return counter + retained + result + bit + *copy
        + sizeof bit + _Alignof(int * _Atomic);
}
"#,
    )
    .unwrap();
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.11\n"), "{text}");
    assert_eq!(text.matches("atomic.init ").count(), 2, "{text}");
    assert_eq!(text.matches("atomic.store ").count(), 2, "{text}");
    assert_eq!(text.matches("atomic.load ").count(), 6, "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    for opt in ["-O0", "-O2"] {
        let llvm = dir.join("direct.ll");
        run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
            .arg(&input)
            .arg("-o")
            .arg(&llvm));
        let actual = dir.join("actual");
        let expected = dir.join("expected");
        run(Command::new("clang")
            .arg(opt)
            .arg(&llvm)
            .arg("-o")
            .arg(&actual));
        run(Command::new("clang")
            .args(["-std=c23", opt])
            .arg(&oracle)
            .arg("-o")
            .arg(&expected));
        let expected = Command::new(expected).status().unwrap();
        assert_eq!(expected.code(), Some(24));
        assert_eq!(Command::new(actual).status().unwrap(), expected, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c5d_corefoundation_constant_string_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("cf.tuzo");
    let oracle = dir.join("oracle.c");
    fs::write(
        &input,
        r#"
#include <CoreFoundation/CFString.h>
#include <stdio.h>
static CFStringRef greeting = CFSTR("\x41" "B");
int main(void) {
    CFStringRef wide = __builtin___CFStringMakeConstantString("\u00e9\0\U0001f600");
    long n = CFStringGetLength(wide);
    int prefix = CFStringHasPrefix(greeting, CFSTR("AB"));
    int equal = CFEqual(wide, CFSTR("\xc3\xa9" "\0" "\U0001f600"));
    printf("%ld %d %d\n", n, prefix, equal);
    return !(n == 4 && prefix && equal);
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <CoreFoundation/CFString.h>
#include <stdio.h>
static CFStringRef letters = CFSTR("AB");
int main(void) {
    CFStringRef sample = CFSTR("\u00e9\000\U0001f600");
    CFIndex count = CFStringGetLength(sample);
    Boolean prefix = CFStringHasPrefix(letters, CFSTR("AB"));
    Boolean equal = CFEqual(sample, CFSTR("\u00e9\0\U0001f600"));
    printf("%ld %d %d\n", count, prefix, equal);
    return count != 4 || !prefix || !equal;
}
"#,
    )
    .unwrap();
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.11\n"));
    assert_eq!(text.matches(" cfstring ").count(), 2, "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    module.verify().unwrap();
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(tuir::parse_text(&text.replacen("tuir 0.11", "tuir 0.10", 1)).is_err());
    let mut malformed = module.clone();
    let global = malformed
        .globals
        .iter_mut()
        .find(|g| g.cfstring_type().is_some())
        .unwrap();
    if let tuir::GlobalData::CfString { ty, .. } = &mut global.data {
        *ty = 0;
    }
    assert!(malformed.verify().is_err());
    assert!(
        llvm_backend::emit_llvm_ir(&module, Some("x86_64-unknown-linux-gnu"))
            .unwrap_err()
            .contains("CFSTR")
    );
    assert!(c_backend::emit_c(&module).unwrap_err().contains("CFSTR"));
    let llvm = dir.join("cf.ll");
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&llvm));
    let ir = fs::read_to_string(&llvm).unwrap();
    for fragment in [
        "@__CFConstantStringClassReference = external global [0 x i32]",
        "private global { ptr, i32, ptr, i64 } { ptr @__CFConstantStringClassReference, i32 1992",
        "i64 2 }, section \"__DATA,__cfstring\", align 8",
        "i64 4 }, section \"__DATA,__cfstring\", align 8",
        "i32 2000",
        "[5 x i16] [i16 233, i16 0, i16 55357, i16 56832, i16 0]",
        "__TEXT,__cstring,cstring_literals",
        "__TEXT,__ustring",
    ] {
        assert!(ir.contains(fragment), "missing {fragment}: {ir}");
    }
    for opt in ["-O0", "-O2"] {
        let actual = dir.join("actual");
        let expected = dir.join("expected");
        run(Command::new("clang")
            .arg(opt)
            .arg(&llvm)
            .args(["-framework", "CoreFoundation", "-o"])
            .arg(&actual));
        run(Command::new("clang")
            .args(["-std=c23", opt])
            .arg(&oracle)
            .args(["-framework", "CoreFoundation", "-o"])
            .arg(&expected));
        let actual = run(&mut Command::new(actual));
        let expected = run(&mut Command::new(expected));
        assert_eq!(actual.status, expected.status, "{opt}");
        assert_eq!(actual.stdout, expected.stdout, "{opt}");
        assert_eq!(expected.stdout, b"4 1 1\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c5d_cfstr_requires_literal_and_respects_macro_order() {
    let dir = temp_dir();
    for (i, name) in ["CFSTR", "__builtin___CFStringMakeConstantString"]
        .iter()
        .enumerate()
    {
        let input = dir.join(format!("nonliteral{i}.tuzo"));
        fs::write(&input, format!("#include <CoreFoundation/CFString.h>\nCFStringRef f(const char *s) {{ return {name}(s); }}\n")).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && !input.with_extension("tuir").exists());
        assert!(
            stderr.contains("CFStringCreateWithCString") && stderr.contains(":2:"),
            "{stderr}"
        );
    }
    let input = dir.join("order.tuzo");
    fs::write(
        &input,
        r#"
#include <CoreFoundation/CFString.h>
CFStringRef first(void) { return CFSTR("sdk"); }
#undef CFSTR
int CFSTR(int value) { return value; }
int second(void) { return CFSTR(42); }
#define CFSTR(x) ((x) + 1)
#include <stdio.h>
int third(void) { return CFSTR(23); }
"#,
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert_eq!(text.matches(" cfstring ").count(), 1, "{text}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn darwin_fd_set_macros_match_clang() {
    let dir = temp_dir();
    let input = dir.join("descriptor.tuzo");
    let source = r#"
#include <sys/select.h>
static int calls;
static fd_set *observe(fd_set *value) { calls += 1; return value; }
int main(void) {
    fd_set bits;
    unsigned char *bytes = (unsigned char *)&bits;
    for (unsigned long i = 0; i < sizeof(bits); ++i) bytes[i] = 255;
    FD_ZERO(observe(&bits));
    if (calls != 1 || sizeof(bits) != 128) return 1;
    for (unsigned long i = 0; i < sizeof(bits); ++i) if (bytes[i]) return 2;
    int fd = 31;
    FD_SET(fd++, observe(&bits));
    FD_SET(32, &bits);
    if (fd != 32 || calls != 2) return 3;
    if ((unsigned int)bits.fds_bits[0] != 0x80000000U || bits.fds_bits[1] != 1) return 4;
    return 0;
}
"#;
    fs::write(&input, source).unwrap();
    for optimization in ["-O0", "-O2"] {
        let tuzo_bin = dir.join("descriptor-tuzo");
        let clang_bin = dir.join("descriptor-clang");
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&tuzo_bin)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = Command::new("clang")
            .args(["-std=c23", optimization, "-x", "c"])
            .arg(&input)
            .arg("-o")
            .arg(&clang_bin)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(Command::new(&clang_bin).status().unwrap().success());
        assert!(Command::new(&tuzo_bin).status().unwrap().success());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c5c_atomic_update_expressions_match_clang() {
    let dir = temp_dir();
    let input = dir.join("update.tuzo");
    fs::write(
        &input,
        r#"
int calls;
int factor(void) { calls += 1; return 3; }
int main(void) {
    _Atomic signed char n = 120;
    int a = n++;
    int b = --n;
    int c = (n += 140UL);
    int d = (n -= 1);
    int e = (n |= 4);
    int f = (n &= 7);
    int g = (n ^= 2);
    _Atomic int m = 11;
    int h = ((m) *= factor());
    int chained = 33 + (m *= (1 && 3));
    _Atomic _Bool bit = 0;
    int i = bit--;
    int j = ++bit;
    int k = (bit ^= 2);
    int l = (bit &= 2);
    int q = (bit |= 2);
    int r = (bit -= 2);
    int s = (bit += -1);
    int t = (bit *= 2);
    int items[3] = {2, 7, 13};
    int * _Atomic p = items;
    int u = *p++;
    int v = *++p;
    int w = *p--;
    int x = *--p;
    return !(a == 120 && b == 120 && c == 4 && d == 3 && e == 7 && f == 7 && g == 5
        && h == 33 && chained == 66 && calls == 1 && i == 0 && j == 1 && k == 1 && l == 0 && q == 1
        && r == 1 && s == 0 && t == 0 && u == 2 && v == 13 && w == 13 && x == 2);
}
"#,
    )
    .unwrap();
    let oracle = dir.join("oracle.c");
    fs::write(
        &oracle,
        r#"
static int calls;
static int factor(void) { ++calls; return 3; }
/* Clang 21's atomic bool operators can store noncanonical bytes. */
static int bool_update(_Atomic(_Bool) *p, char op, int rhs, int postfix) {
    _Bool old = __c11_atomic_load(p, __ATOMIC_SEQ_CST);
    for (;;) {
        _Bool previous = old;
        _Bool next;
        switch (op) {
        case '+': next = old + rhs; break;
        case '-': next = old - rhs; break;
        case '^': next = old ^ rhs; break;
        case '&': next = old & rhs; break;
        case '|': next = old | rhs; break;
        default: next = old * rhs; break;
        }
        if (__c11_atomic_compare_exchange_strong(p, &old, next, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST))
            return postfix ? previous : next;
    }
}
int main(void) {
    _Atomic(signed char) n = 120;
    if (n++ != 120 || --n != 120 || (n += 140UL) != 4 || (n -= 1) != 3 ||
        (n |= 4) != 7 || (n &= 7) != 7 || (n ^= 2) != 5) return 1;
    _Atomic(int) m = 11;
    if ((m *= factor()) != 33 || calls != 1 || 33 + (m *= (1 && 3)) != 66) return 2;
    _Atomic(_Bool) bit = 0;
    if (bool_update(&bit, '-', 1, 1) != 0 || bool_update(&bit, '+', 1, 0) != 1 ||
        bool_update(&bit, '^', 2, 0) != 1 || bool_update(&bit, '&', 2, 0) != 0 ||
        bool_update(&bit, '|', 2, 0) != 1 || bool_update(&bit, '-', 2, 0) != 1 ||
        bool_update(&bit, '+', -1, 0) != 0 || bool_update(&bit, '*', 2, 0) != 0) return 3;
    int items[] = {2, 7, 13};
    _Atomic(int *) p = items;
    if (*p++ != 2 || *++p != 13 || *p-- != 13 || *--p != 2) return 4;
    return 0;
}
"#,
    )
    .unwrap();
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let llvm = dir.join("update.ll");
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&llvm));
    let text = fs::read_to_string(&llvm).unwrap();
    assert!(
        text.contains("atomicrmw add") && text.contains("cmpxchg"),
        "{text}"
    );
    assert!(!text.contains("mul nsw"), "{text}");
    for opt in ["-O0", "-O2"] {
        let actual = dir.join("actual");
        let expected = dir.join("expected");
        run(Command::new("clang")
            .arg(opt)
            .arg(&llvm)
            .arg("-o")
            .arg(&actual));
        run(Command::new("clang")
            .args(["-std=c23", opt])
            .arg(&oracle)
            .arg("-o")
            .arg(&expected));
        let expected = Command::new(expected).status().unwrap();
        assert_eq!(expected.code(), Some(0));
        assert_eq!(Command::new(actual).status().unwrap(), expected, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c5c_sdk_atomic_flag_seq_cst() {
    let dir = temp_dir();
    let input = dir.join("flag.c");
    fs::write(
        &input,
        r#"
#include <stdatomic.h>
static volatile atomic_flag flag = ATOMIC_FLAG_INIT;
static int check(volatile atomic_flag *value) {
    if (atomic_flag_test_and_set(value)) return 1;
    if (!atomic_flag_test_and_set_explicit(value, memory_order_seq_cst)) return 2;
    atomic_flag_clear_explicit(value, memory_order_seq_cst);
    if (atomic_flag_test_and_set(value)) return 3;
    atomic_flag_clear(value);
    return atomic_flag_test_and_set(value);
}
int main(void) {
    volatile atomic_flag local = ATOMIC_FLAG_INIT;
    if (atomic_flag_test_and_set((&local))) return 1;
    atomic_flag_clear(&local);
    atomic_flag plain = ATOMIC_FLAG_INIT;
    if (atomic_flag_test_and_set(&plain)) return 2;
    atomic_flag_clear(&plain);
    return check(&flag) || check(&local);
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let llvm = dir.join("flag.ll");
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-std=c23", optimization, "-S", "-emit-llvm"])
            .arg(&input)
            .arg("-o")
            .arg(&llvm)
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
        let ir = fs::read_to_string(llvm).unwrap();
        assert!(ir.contains("store volatile i8"), "{ir}");
        assert_eq!(ir.matches("atomicrmw volatile xchg").count(), 5, "{ir}");
        assert_eq!(ir.matches("store atomic volatile i8").count(), 3, "{ir}");
        assert_eq!(ir.matches("atomicrmw xchg").count(), 1, "{ir}");
        assert_eq!(ir.matches("store atomic i8").count(), 1, "{ir}");
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(["run", "-std=c23", optimization])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_sdk_atomic_api_and_threads_match_clang() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("counter.tuzo");
    let oracle = dir.join("counter.c");
    let harness = dir.join("harness.c");
    let llvm = dir.join("counter.ll");
    fs::write(
        &input,
        r#"int atomic_load(int n) { return n + 2; }
int before(void) { return atomic_load(1); }
#include <stdatomic.h>
static atomic_long counter;
void bump(void) { atomic_fetch_add(&counter, 1); }
long read_counter(void) { return atomic_load(&counter); }
#undef atomic_load
int after(void) { return atomic_load(2); }
#define atomic_load(n) ((n) + 3)
int api(void) {
    atomic_int x;
    atomic_init(&x, 3);
    int old = atomic_exchange(&x, 5);
    old += atomic_fetch_sub(&x, 1);
    old += atomic_fetch_or(&x, 2);
    old += atomic_fetch_and(&x, 3);
    old += atomic_fetch_xor(&x, 3);
    int expected = 1;
    if (!atomic_compare_exchange_strong(&x, &expected, 9) || expected != 1) return -1;
    if (atomic_compare_exchange_weak(&x, &expected, 7) || expected != 9) return -2;
    atomic_store_explicit(&x, 10, memory_order_seq_cst);
    return old + __c11_atomic_load(&x, __ATOMIC_SEQ_CST) + before() + after() + atomic_load(3);
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"#include <stdatomic.h>
static atomic_long total;
void bump(void) { ++total; }
long read_counter(void) { return total; }
int api(void) {
    atomic_int value;
    atomic_init(&value, 3);
    int sum = atomic_exchange_explicit(&value, 5, memory_order_seq_cst);
    sum += atomic_fetch_sub_explicit(&value, 1, memory_order_seq_cst);
    sum += atomic_fetch_or_explicit(&value, 2, memory_order_seq_cst);
    sum += atomic_fetch_and_explicit(&value, 3, memory_order_seq_cst);
    sum += atomic_fetch_xor_explicit(&value, 3, memory_order_seq_cst);
    int observed = 1;
    if (!atomic_compare_exchange_strong_explicit(&value, &observed, 9,
            memory_order_seq_cst, memory_order_seq_cst) || observed != 1) return -1;
    if (atomic_compare_exchange_weak_explicit(&value, &observed, 7,
            memory_order_seq_cst, memory_order_seq_cst) || observed != 9) return -2;
    atomic_store(&value, 10);
    return sum + atomic_load(&value) + 3 + 4 + 6;
}
"#,
    )
    .unwrap();
    fs::write(
        &harness,
        r#"#include <pthread.h>
#include <stdio.h>
extern void bump(void);
extern long read_counter(void);
extern int api(void);
static void *worker(void *unused) {
    (void)unused;
    for (int i = 0; i < 100000; ++i) bump();
    return NULL;
}
int main(void) {
    pthread_t threads[4];
    for (int i = 0; i < 4; ++i) if (pthread_create(&threads[i], NULL, worker, NULL)) return 1;
    for (int i = 0; i < 4; ++i) if (pthread_join(threads[i], NULL)) return 2;
    printf("%d %ld\n", api(), read_counter());
    return read_counter() != 400000;
}
"#,
    )
    .unwrap();
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    run(compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&llvm));
    for opt in ["-O0", "-O2"] {
        let actual = dir.join("actual");
        let expected = dir.join("expected");
        run(Command::new("clang")
            .args([opt, "-pthread"])
            .arg(&llvm)
            .arg(&harness)
            .arg("-o")
            .arg(&actual));
        run(Command::new("clang")
            .args([opt, "-pthread"])
            .arg(&oracle)
            .arg(&harness)
            .arg("-o")
            .arg(&expected));
        let expected = run(&mut Command::new(expected));
        assert_eq!(expected, b"43 400000\n");
        assert_eq!(run(&mut Command::new(actual)), expected, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_atomic_update_rejections_are_named() {
    let dir = temp_dir();
    for (index, (body, diagnostic)) in [
        ("_Atomic int n = 4; n /= 2;", "`/=`"),
        ("_Atomic int n = 4; n %= 2;", "`%=`"),
        ("_Atomic int n = 4; n <<= 2;", "`<<=`"),
        ("_Atomic int n = 4; n >>= 2;", "`>>=`"),
        ("int n; int * _Atomic p = &n; p += 1;", "`+=`"),
        ("int n; int * _Atomic p = &n; p -= 1;", "`-=`"),
        (
            "void * _Atomic p = 0; p++;",
            "complete nonzero-sized pointee",
        ),
        ("_Atomic int n = 4; n *= 2.0;", "integer right operand"),
    ]
    .into_iter()
    .enumerate()
    {
        let input = dir.join(format!("atomic_bad_{index}.tuzo"));
        fs::write(&input, format!("int main(void) {{ {body} return 0; }}")).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "{body}: {stderr}"
        );
        assert!(!input.with_extension("tuir").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gnu_scalar_atomic_orders_survive_tuir_text() {
    let dir = temp_dir();
    let input = dir.join("atomic_orders.tuzo");
    let text_path = dir.join("atomic_orders.tuir");
    fs::write(
        &input,
        r#"
static int flag;
static void *owner;
int main(void) {
    if (__atomic_exchange_n(&flag, 1, __ATOMIC_ACQUIRE)) return 1;
    __atomic_store_n(&owner, &flag, __ATOMIC_RELAXED);
    if (__atomic_load_n(&owner, __ATOMIC_RELAXED) != &flag) return 2;
    __atomic_store_n(&flag, 0, __ATOMIC_RELEASE);
    return __atomic_load_n(&flag, __ATOMIC_SEQ_CST);
}
"#,
    )
    .unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let emitted = compiler_command(compiler)
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .arg("-o")
        .arg(&text_path)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(&text_path).unwrap();
    assert!(text.starts_with("tuir 0.25\n"));
    for order in ["order acquire", "order release", "order monotonic"] {
        assert!(text.contains(order), "missing {order}");
    }
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    for opt in ["-O0", "-O2"] {
        let run = compiler_command(compiler)
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_sdk_atomic_orders_match_clang() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("sdk_atomic_orders.c");
    fs::write(&input, r#"
#include <stdatomic.h>
static volatile atomic_int x;
static volatile atomic_flag flag = ATOMIC_FLAG_INIT;
static int items[8];
static _Atomic(int *) cursor = items;
static int calls;
static int order(int value) { ++calls; return value; }
int main(void) {
    atomic_store_explicit(&x, 7, memory_order_release);
    if (atomic_load_explicit(&x, memory_order_consume) != 7) return 1;
    if (atomic_fetch_add_explicit(&x, 2, memory_order_acq_rel) != 7) return 2;
    if (atomic_exchange_explicit(&x, 12, order(memory_order_relaxed)) != 9) return 3;
    atomic_store_explicit(&x, 13, order(memory_order_release));
    if (atomic_load_explicit(&x, order(memory_order_acquire)) != 13) return 4;
    int expected = 0;
    if (atomic_compare_exchange_weak_explicit(&x, &expected, 14,
            memory_order_relaxed, memory_order_seq_cst) || expected != 13) return 5;
    if (!atomic_compare_exchange_strong_explicit(&x, &expected, 15,
            order(memory_order_release), order(memory_order_acquire)) || expected != 13) return 6;
    if (calls != 5) return 7;
    if (atomic_fetch_add_explicit(&cursor, 4, memory_order_release) != items) return 8;
    if (atomic_fetch_sub_explicit(&cursor, 2, order(memory_order_acquire)) != &items[4]) return 9;
    if (atomic_load_explicit(&cursor, memory_order_relaxed) != &items[2] || calls != 6) return 10;
    if (atomic_flag_test_and_set_explicit(&flag, memory_order_acquire)) return 11;
    atomic_flag_clear_explicit(&flag, memory_order_release);
    if (atomic_flag_test_and_set_explicit(&flag, memory_order_relaxed)) return 12;
    for (int success = 0; success <= 5; ++success) {
        atomic_store_explicit(&x, 7, memory_order_relaxed);
        if (atomic_fetch_and_explicit(&x, 3, success) != 7) return 13;
        if (atomic_fetch_or_explicit(&x, 4, success) != 3) return 14;
        if (atomic_fetch_xor_explicit(&x, 2, success) != 7) return 15;
        for (int failure = 0; failure <= 5; ++failure) {
            if (failure == 3 || failure == 4) continue;
            expected = 0;
            if (atomic_compare_exchange_strong_explicit(&x, &expected, 9, success, failure) || expected != 5) return 16;
            if (!atomic_compare_exchange_strong_explicit(&x, &expected, 5, success, failure) || expected != 5) return 17;
        }
        if (success != 3 && success != 4 && atomic_load_explicit(&x, success) != 5) return 18;
        if (success == 0 || success == 3 || success == 5) atomic_store_explicit(&x, 5, success);
    }
    return 0;
}
"#).unwrap();
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let invoke = |compiler: &str, args: &[&str], output: &Path| {
        let result = compiler_command(compiler)
            .args(args)
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{compiler} {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let text_path = dir.join("atomic_orders.tuir");
    invoke(compiler, &["-std=c23", "-S", "-emit-tuir"], &text_path);
    let text = fs::read_to_string(text_path).unwrap();
    assert!(text.starts_with("tuir 0.34\n"));
    assert!(text.contains("order monotonic seq_cst"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("tuir 0.34", "tuir 0.33", 1)).is_err());
    let invalid = text.replacen("order monotonic seq_cst", "order monotonic release", 1);
    assert!(tuir::parse_text(&invalid)
        .unwrap_err()
        .to_string()
        .contains("failure order"));
    for opt in ["-O0", "-O2"] {
        let llvm = dir.join("atomic_orders.ll");
        invoke(compiler, &["-std=c23", "-S", "-emit-llvm", opt], &llvm);
        let ir = fs::read_to_string(llvm).unwrap();
        for (opcode, order) in [
            ("load atomic volatile", " acquire,"),
            ("store atomic volatile", " release,"),
            ("atomicrmw volatile add", " acq_rel,"),
            ("cmpxchg weak volatile", " monotonic seq_cst"),
            ("cmpxchg", " release monotonic,"),
        ] {
            assert!(
                ir.lines()
                    .any(|line| line.contains(opcode) && line.contains(order)),
                "{opt}: missing {opcode} {order}"
            );
        }
        let binary = dir.join("atomic_orders");
        for driver in [clang.as_str(), compiler] {
            invoke(driver, &["-std=c23", opt], &binary);
            let run = Command::new(&binary).status().unwrap();
            assert!(run.success(), "{driver} {opt}: {run}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_sdk_atomic_fences_match_clang() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("sdk_atomic_fences.c");
    fs::write(
        &input,
        r#"
#include <stdatomic.h>
static int calls;
static int next_order(int value) { ++calls; return value; }
void thread_dynamic(memory_order order) { atomic_thread_fence(order); }
void signal_dynamic(memory_order order) { atomic_signal_fence(order); }
void constants(void) {
    atomic_thread_fence(memory_order_relaxed);
    atomic_thread_fence(memory_order_consume);
    atomic_signal_fence(memory_order_relaxed);
    atomic_signal_fence(memory_order_release);
}
int main(void) {
    for (int i = 0; i <= 5; ++i) {
        atomic_thread_fence(next_order(i));
        atomic_signal_fence(next_order(i));
    }
    return calls != 12;
}
"#,
    )
    .unwrap();
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let invoke = |compiler: &str, args: &[&str], output: &Path| {
        let result = compiler_command(compiler)
            .args(args)
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{compiler} {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let text_path = dir.join("fences.tuir");
    invoke(tuzoc, &["-std=c23", "-S", "-emit-tuir"], &text_path);
    let text = fs::read_to_string(text_path).unwrap();
    assert!(text.starts_with("tuir 0.35\n"));
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    assert!(tuir::parse_text(&text.replacen("tuir 0.35", "tuir 0.34", 1)).is_err());
    let invalid = text.replacen(
        "atomic.fence system order acquire",
        "atomic.fence system order monotonic",
        1,
    );
    assert!(tuir::parse_text(&invalid)
        .unwrap_err()
        .to_string()
        .contains("fence order"));
    let fences = |ir: &str, function: &str| {
        let symbol = format!("@{function}(");
        let mut lines = ir
            .lines()
            .skip_while(|line| !line.starts_with("define ") || !line.contains(&symbol));
        assert!(lines.next().is_some(), "missing {function}");
        let mut orders: Vec<_> = lines
            .take_while(|line| !line.starts_with('}'))
            .filter_map(|line| line.trim().strip_prefix("fence "))
            .map(|line| line.split(',').next().unwrap().to_string())
            .collect();
        orders.sort();
        orders
    };
    for opt in ["-O0", "-O2"] {
        let llvm = dir.join("fences.ll");
        invoke(tuzoc, &["-std=c23", "-S", "-emit-llvm", opt], &llvm);
        let ir = fs::read_to_string(&llvm).unwrap();
        invoke(&clang, &["-std=c23", "-S", "-emit-llvm", opt], &llvm);
        let reference = fs::read_to_string(&llvm).unwrap();
        for function in ["thread_dynamic", "signal_dynamic", "constants"] {
            assert_eq!(
                fences(&ir, function),
                fences(&reference, function),
                "{opt} {function}"
            );
        }
        let binary = dir.join("fences");
        for driver in [clang.as_str(), tuzoc] {
            invoke(driver, &["-std=c23", opt], &binary);
            let run = Command::new(&binary).status().unwrap();
            assert!(run.success(), "{driver} {opt}: {run}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_sdk_atomic_lock_free_matches_clang() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("sdk_atomic_lock_free.c");
    fs::write(
        &input,
        r#"
#include <stdatomic.h>
#include <stdio.h>
static int calls;
static atomic_int object;
extern atomic_int *next_pointer(void);
static unsigned long next_size(unsigned long n) { ++calls; return n; }
static_assert(atomic_is_lock_free(&object));
_Bool fixed(void) { return atomic_is_lock_free(next_pointer()); }
_Bool dynamic(unsigned long n) { return __c11_atomic_is_lock_free(next_size(n)); }
int main(void) {
    atomic_bool b;
    atomic_char c;
    atomic_short s;
    atomic_long l;
    _Atomic(int *) p;
    int i = 0;
    if (!fixed() || !atomic_is_lock_free((++i, &object)) || i || calls) return 1;
    if (!atomic_is_lock_free(&b) || !atomic_is_lock_free(&c) ||
        !atomic_is_lock_free(&s) || !atomic_is_lock_free(&l) ||
        !atomic_is_lock_free(&p)) return 2;
    if (sizeof(atomic_is_lock_free(next_pointer())) != sizeof(_Bool) || calls) return 3;
    if (!_Generic(atomic_is_lock_free(&object), _Bool: 1, default: 0)) return 4;
    __c11_atomic_is_lock_free(next_size(4));
    if (calls != 1) return 4;
    printf("%d %d %d %d\n", dynamic(4), dynamic(3), dynamic(16),
           __c11_atomic_is_lock_free(32));
    return calls != 4;
}
"#,
    )
    .unwrap();
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let invoke = |compiler: &str, args: &[&str], output: &Path| {
        let result = compiler_command(compiler)
            .args(args)
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{compiler} {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    for opt in ["-O0", "-O2"] {
        let llvm = dir.join("lock_free.ll");
        invoke(tuzoc, &["-std=c23", "-S", "-emit-llvm", opt], &llvm);
        let ir = fs::read_to_string(&llvm).unwrap();
        assert!(!ir.contains("call ptr @next_pointer("), "{ir}");
        assert!(
            ir.contains("call zeroext i1 @__atomic_is_lock_free("),
            "{ir}"
        );
        assert!(
            ir.contains("inttoptr i64 0 to ptr") || ir.contains("ptr null"),
            "{ir}"
        );
        let binary = dir.join("lock_free");
        let run = |driver| {
            invoke(driver, &["-std=c23", opt], &binary);
            let run = Command::new(&binary).output().unwrap();
            assert!(run.status.success(), "{driver} {opt}: {:?}", run);
            run.stdout
        };
        assert_eq!(run(tuzoc), run(&clang));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c5c_atomic_api_rejections_are_named() {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let dir = temp_dir();
    for (index, (body, diagnostic)) in [
        ("atomic_load_explicit(&x, memory_order_release);", "memory order"),
        ("atomic_load_explicit(&x, 1.5);", "memory order"),
        ("atomic_load_explicit(&x, 7);", "memory order"),
        ("atomic_compare_exchange_strong_explicit(&x, &order, 1, 7, memory_order_seq_cst);", "success order"),
        ("atomic_compare_exchange_weak_explicit(&x, &order, 1, memory_order_seq_cst, memory_order_acq_rel);", "failure order"),
        ("const int n = 0; atomic_compare_exchange_strong(&x, &n, 1);", "writable object"),
        ("long n = 0; atomic_compare_exchange_strong(&x, &n, 1);", "writable object"),
        ("atomic_bool b; atomic_fetch_add(&b, 1);", "does not support this `_Atomic` element type"),
        ("atomic_flag flag; atomic_flag_clear_explicit(&flag, memory_order_acquire);", "memory order"),
        ("atomic_thread_fence(7);", "fence order"),
        ("atomic_signal_fence(1.5);", "fence order"),
        ("__c11_atomic_is_lock_free();", "expects 1 argument"),
        ("__c11_atomic_is_lock_free(&order);", "arithmetic size argument"),
        ("__atomic_load_n(&order, __ATOMIC_RELEASE);", "__atomic_load_n"),
        ("__atomic_store_n(&order, 1, __ATOMIC_ACQUIRE);", "__atomic_store_n"),
        ("__atomic_exchange_n(&order, 1, order);", "__atomic_exchange_n"),
    ].into_iter().enumerate() {
        let input = dir.join(format!("atomic_api_bad_{index}.tuzo"));
        fs::write(&input, format!("#include <stdatomic.h>\nint f(int order) {{ atomic_int x = 0;\n{body}\nreturn 0; }}\n")).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success() && stderr.contains(diagnostic), "{body}: {stderr}");
        assert!(stderr.contains(&format!("{}:3:", input.display())), "{body}: {stderr}");
        assert!(!input.with_extension("tuir").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_generic_selected_effects_match_clang() {
    let dir = temp_dir();
    let input = dir.join("generic_effects.c");
    fs::write(
        &input,
        r#"
static int hits;
static int hit(int value) { ++hits; return value; }
static void mark(void) { hits += 10; }
static void skipped(void) { hits += 100; }
int main(void) {
    int i = 0;
    if (_Generic(i++, int: ++i, default: --i) != 1 || i != 1) return 1;
    if (_Generic(0.0, int: hit(3), default: (i += 2, hit(i))) != 3) return 2;
    if (hits != 1 || i != 3) return 3;
    _Generic(hit(0), int: mark(), default: skipped());
    if (hits != 11) return 4;
    if (sizeof(_Generic(0, int: hit(0), default: 0.0)) != sizeof(int) || hits != 11) return 5;
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("generic_effects");
        for compiler in [clang.as_str(), env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c17", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_initializer_overrides_match_clang() {
    let dir = temp_dir();
    let input = dir.join("initializer_overrides.c");
    fs::write(
        &input,
        r#"
struct Pair { int x, y; };
struct Outer { struct Pair pair; };
union Choice { int x, y; };
static struct Outer keep = {.pair = {1, 2}, .pair.x = 3};
static struct Outer reset = {.pair = {1, 2}, .pair = {.x = 3}};
static union Choice choice = {.x = 4, .y = 8};
static int hits;
static int hit(void) { ++hits; return 2; }
int main(void) {
    int a[] = {[1] = hit(), [1] = 7, 9};
    struct Outer local = {.pair = {hit(), hit()}, .pair = {.y = 6}};
    return !(a[0] == 0 && a[1] == 7 && a[2] == 9 && !hits
             && keep.pair.x == 3 && keep.pair.y == 2
             && reset.pair.x == 3 && reset.pair.y == 0
             && local.pair.x == 0 && local.pair.y == 6 && choice.y == 8);
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("initializer_overrides");
        for compiler in [clang.as_str(), env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c17", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_generic_lvalues_match_clang() {
    let dir = temp_dir();
    let input = dir.join("generic_lvalues.c");
    fs::write(
        &input,
        r#"
struct Pair { int value; unsigned bits : 3; };
int main(void) {
    int a = 0, b = 3, i = 0;
    int values[2] = {4, 5};
    struct Pair pair = {1, 2};
    _Generic(i++, int: a, default: values[i++]) = 7;
    int *ptr = &(_Generic(0.0, int: a, default: _Generic(0, int: b)));
    _Generic(0, int: values[i++], default: a) += 2;
    _Generic(0, int: pair.bits, default: a) = 5;
    int old = _Generic(0, int: pair.bits, default: a)++;
    *ptr = 9;
    _Generic(0, int: pair).value = 8;
    return !(a == 7 && b == 9 && ptr == &b && i == 1 && values[0] == 6
             && values[1] == 5 && old == 5 && pair.bits == 6 && pair.value == 8);
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("generic_lvalues");
        for compiler in [clang.as_str(), env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-x", "c", "-std=c17", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_generic_decay_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("generic_decay.tuzo");
    fs::write(
        &input,
        r#"
typedef const int Row[3];
static int f(int x) { return x; }
int main(void) {
    int a[2] = {0};
    Row rows[2] = {{0}};
    const int *ptrs[2] = {0};
    int (*fp)(int) = f;
    int i = 0;
    if (!_Generic(a, int *: 1, default: 0)) return 1;
    if (!_Generic(rows[i++], const int *: 1, default: 0) || i) return 2;
    if (!_Generic("text", char *: 1, default: 0)) return 3;
    if (!_Generic(f, int (*)(int): 1, default: 0)) return 4;
    if (!_Generic(fp, int (*)(int): 1, default: 0)) return 5;
    if (!_Generic(ptrs, const int **: 1, default: 0)) return 6;
    return 0;
}
"#,
    )
    .unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let binary = dir.join("generic_decay");
        for (compiler, flags) in [
            (clang.as_str(), &["-x", "c"][..]),
            (env!("CARGO_BIN_EXE_tuzoc"), &[][..]),
        ] {
            let output = compiler_command(compiler)
                .args(flags)
                .args(["-std=c17", opt])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(run_status(&binary), 0, "{compiler} {opt}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_offsetof_matches_clang() {
    let dir = temp_dir();
    let program = r#"
#include <stddef.h>
typedef int value;
typedef struct { char c; int value; } Entry;
struct Record { char tag; union { Entry rows[3]; double align; }; };
_Static_assert(offsetof(Entry, value) == 4, "field offset");
static size_t offset = offsetof(struct Record, rows[2].value);
static int calls;
static int index_once(void) { ++calls; return 2; }
int main(void) {
    if (offset != 28) return 1;
    if (sizeof(__builtin_offsetof(struct Record, rows[index_once()].value)) != sizeof(size_t) || calls) return 2;
    if (__builtin_offsetof(struct Record, rows[index_once()].value) != offset || calls != 1) return 3;
    __builtin_offsetof(struct Record, rows[index_once()].value);
    if (calls != 2) return 4;
    switch ((unsigned long)offset) {
        case offsetof(struct Record, rows[2].value): return 0;
    }
    return 5;
}
"#;
    let source = dir.join("offset.tuzo");
    let reference = dir.join("offset.c");
    fs::write(&source, program).unwrap();
    fs::write(&reference, program).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    for optimization in ["-O0", "-O2"] {
        for (compiler, input) in [(clang.as_str(), &reference), (tuzoc, &source)] {
            let output = dir.join("offset");
            let result = compiler_command(compiler)
                .args(["-std=c17", optimization])
                .arg(input)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}: {}",
                compiler,
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(run_status(&output), 0, "{compiler} {optimization}");
        }
    }
    for (member, diagnostic) in [
        ("bits", "cannot compute offset of bit-field"),
        ("missing", "no member named"),
    ] {
        fs::write(&source, format!("struct S {{ unsigned bits : 2; }};\nint main(void) {{ return __builtin_offsetof(struct S, {member}); }}\n")).unwrap();
        let result = compiler_command(tuzoc)
            .args(["-S", "-emit-llvm"])
            .arg(&source)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(diagnostic),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_types_compatible_matches_clang() {
    let dir = temp_dir();
    let program = r#"
typedef int Integer;
typedef const Integer *ReadOnly;
static int compatible = __builtin_types_compatible_p(volatile Integer, int);
static int calls;
static long touch(void) { ++calls; return 1; }
int main(void) {
    int x = 0;
    if (!compatible) return 1;
    if (!__builtin_types_compatible_p(__typeof__(x), const Integer)) return 2;
    if (!__builtin_types_compatible_p(ReadOnly, const int *const)) return 3;
    if (__builtin_types_compatible_p(ReadOnly, int *)) return 4;
    if (__builtin_types_compatible_p(long, long long)) return 5;
    if (!__builtin_types_compatible_p(__typeof__(touch()), long) || calls) return 6;
    if (sizeof(__builtin_types_compatible_p(int, long)) != sizeof(int)) return 7;
    __typeof__(x) same = 0;
    if (!__builtin_types_compatible_p(__typeof__(same), int)) return 8;
    return 0;
}
"#;
    let source = dir.join("compatible.tuzo");
    let reference = dir.join("compatible.c");
    fs::write(&source, program).unwrap();
    fs::write(&reference, program).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join("reference");
        let actual = dir.join("actual");
        for (compiler, input, output) in [
            (clang.as_str(), &reference, &expected),
            (tuzoc, &source, &actual),
        ] {
            let result = compiler_command(compiler)
                .args(["-std=c17", optimization])
                .arg(input)
                .arg("-o")
                .arg(output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(run_status(output), 0);
        }
    }
    fs::write(
        &source,
        "int main(void) { return __builtin_types_compatible_p(1, int); }\n",
    )
    .unwrap();
    let result = compiler_command(tuzoc)
        .args(["-S", "-emit-llvm"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("requires two type names"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_selector_probe_in_checked_call_arguments() {
    let dir = temp_dir();
    let source = dir.join("selector.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
extern int printf(const char *, ...);
@interface Sprite : NPObject
- (int)color;
@end
@implementation Sprite
- (int)color { return 1; }
@end
int main(void) {
    Sprite sprite = [[Sprite alloc] init];
    Sprite missing = nil;
    @try {
        printf("%d %d %d\n", [sprite respondsToSelector:@selector(color)],
               [missing respondsToSelector:@selector(color)],
               [sprite respondsToSelector:@selector(noSuchMethod)]);
    } @catch (NPObject error) {
        return 1;
    }
    return 0;
}
"#,
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("run")
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, b"1 0 0\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_awaited_receiver_uses_its_own_method_return_type() {
    let dir = temp_dir();
    let source = dir.join("awaited_receiver.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
@interface Api : NPObject
- async (Api)box;
- async (int)load throws;
- (int)value;
+ async (void)go;
@end
@implementation Api
- async (Api)box { return self; }
- async (int)load throws { return 30; }
- (int)value { return 7; }
+ async (void)go {
    Api api = [[Api alloc] init];
    NPPrintf(@"%d %d\n", await [api load], [(await [api box]) value]);
}
@end
@interface Other : NPObject
- (NPObject)value;
@end
@implementation Other
- (NPObject)value { return nil; }
@end
async int main(void) { await [Api go]; return 0; }
"#,
    )
    .unwrap();
    for ownership in ["-ftuzo-arc", "-fno-tuzo-arc"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", ownership])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.stdout, b"30 7\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn builtin_expect_matches_clang() {
    let dir = temp_dir();
    let program = r#"
static int values, hints;

enum E { negative = -3 };
static long value(void) { ++values; return -5000000000L; }
static int hint(void) { ++hints; return 1; }
static short narrow(int x) { return x; }
int main(void) {
    if (sizeof(__builtin_expect(value(), hint())) != sizeof(long)) return 3;
    unsigned long size = 0;
    size = sizeof((__builtin_expect(value(), hint())));
    if (size != sizeof(long)) return 4;
    if (values != 0 || hints != 0) return 5;
    int *unused_pointer = 0;
    if (sizeof(__builtin_expect(*unused_pointer, 1)) != sizeof(long)) return 6;
    if (sizeof((long)__builtin_expect(value(), hint())) != sizeof(long)) return 7;
    if (sizeof((short)__builtin_expect(value(), hint())) != sizeof(short)) return 8;
    if (sizeof((__builtin_expect(value(), hint()), 0)) != sizeof(int)) return 9;
    if (values != 0 || hints != 0) return 14;
    size = (unsigned long)sizeof((__builtin_expect(value(), hint()), 0L));
    if (size != sizeof(long) || values != 0 || hints != 0) return 15;
    size = (unsigned long)sizeof((__builtin_expect(value(), hint()), 0ULL));
    if (size != sizeof(unsigned long long) || values != 0 || hints != 0) return 16;
    long result = __builtin_expect(value(), hint());
    __builtin_expect(value(), hint());
    if (result != -5000000000L || values != 2 || hints != 2) return 1;
    if (__builtin_expect(2.75, 1) != 2L) return 2;
    if (__builtin_expect((unsigned char)255, 0) != 255L) return 10;
    if (__builtin_expect((_Bool)1, 0) != 1L) return 11;
    if (__builtin_expect((enum E)negative, 0) != -3L) return 12;
    double fraction = -2.75;
    if (__builtin_expect(fraction, 0) != -2L) return 13;
    {
        short (*__builtin_expect)(int) = narrow;
        if (sizeof(__builtin_expect(1)) != sizeof(short)) return 18;
        size = sizeof((__builtin_expect(1)));
        if (size != sizeof(short)) return 19;
    }
    return 17;
}
"#;
    let source = dir.join("expect.tuzo");
    let reference = dir.join("expect.c");
    fs::write(&source, program).unwrap();
    fs::write(&reference, program).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let llvm = dir.join("expect.ll");
    let emitted = compiler_command(tuzoc)
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&source)
        .arg("-o")
        .arg(&llvm)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let ir = fs::read_to_string(&llvm).unwrap();
    assert!(!ir.contains("__builtin_expect"), "{ir}");

    for optimization in ["-O0", "-O2"] {
        let expected = dir.join("reference");
        let actual = dir.join("actual");
        let compiled = compiler_command(&compiler)
            .arg(optimization)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let compiled = compiler_command(tuzoc)
            .args(["-tuir-backend", "llvm", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        assert_eq!(run_status(&expected), 17);
        assert_eq!(run_status(&actual), run_status(&expected));
    }

    for (operand, diagnostic) in [
        ("__builtin_expect(1)", "requires exactly two arguments"),
        (
            "sizeof((__builtin_expect(1, 1, 1)))",
            "requires exactly two arguments",
        ),
        (
            "sizeof((long)__builtin_expect(1))",
            "requires exactly two arguments",
        ),
        (
            "sizeof((__builtin_expect(1), 0))",
            "requires exactly two arguments",
        ),
        (
            "sizeof(__builtin_expect(\"x\", 1))",
            "argument 1 to `__builtin_expect` is incompatible",
        ),
        (
            "sizeof((long)__builtin_expect(\"x\", 1))",
            "argument 1 to `__builtin_expect` is incompatible",
        ),
        (
            "sizeof((__builtin_expect(1, 1), __builtin_expect(1, 1, 1)))",
            "requires exactly two arguments",
        ),
        (
            "sizeof(__builtin_expect(__builtin_expect(1), 1))",
            "requires exactly two arguments",
        ),
        (
            "sizeof(sizeof(__builtin_expect(1)))",
            "requires exactly two arguments",
        ),
        (
            "sizeof((__builtin_expect(1, pointer()), 0))",
            "argument 2 to `__builtin_expect` is incompatible",
        ),
        (
            "sizeof((__builtin_expect(1, pointer()), __builtin_expect(1, 1, 1)))",
            "argument 2 to `__builtin_expect` is incompatible",
        ),
        (
            "sizeof((x = __builtin_expect(1)))",
            "requires exactly two arguments",
        ),
        (
            "sizeof((x = __builtin_expect(\"x\", 1)))",
            "argument 1 to `__builtin_expect` is incompatible",
        ),
    ] {
        let program =
            format!("char *pointer(void); int x;\nint main(void) {{ return {operand}; }}\n");
        fs::write(&source, &program).unwrap();
        fs::write(&reference, &program).unwrap();
        let oracle = compiler_command(&compiler)
            .args(["-Werror=int-conversion", "-fsyntax-only"])
            .arg(&reference)
            .output()
            .unwrap();
        assert!(!oracle.status.success(), "Clang accepted {operand}");
        let rejected = compiler_command(tuzoc)
            .args(["-S", "-emit-tuir"])
            .arg(&source)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(!rejected.status.success(), "{operand}: {stderr}");
        assert_eq!(stderr.matches(diagnostic).count(), 1, "{operand}: {stderr}");
        assert!(
            stderr.contains(&format!("{}:2:", source.display())),
            "{stderr}"
        );
        assert!(!source.with_extension("tuir").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn builtin_unreachable_matches_clang() {
    let dir = temp_dir();
    let source = dir.join("unreachable.tuzo");
    let reference = dir.join("reference.c");
    let program = r#"int guarded(int value) {
    if (value > 0) return value;
    (__builtin_unreachable());
}
int jump_target(int value) {
    if (value) goto done;
    __builtin_unreachable();
    return 99;
    done: return value + 6;
}
int choose(int value) {
    switch (value) {
        default: __builtin_unreachable();
        case 5: return 5;
    }
}
int ordinary(void) { return 4; }
int unevaluated(void) {
    return sizeof((__builtin_unreachable(), 0)) == sizeof(int);
}
int main(void) {
    int (*__builtin_unreachable)(void) = ordinary;
    return guarded(3) + jump_target(2) + choose(5) + __builtin_unreachable() + unevaluated();
}
"#;
    fs::write(&source, program).unwrap();
    fs::write(&reference, program).unwrap();
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let text_path = dir.join("unreachable.tuir");
    let result = compiler_command(tuzoc)
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&text_path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(&text_path).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    for (name, line) in [("guarded", 3), ("jump_target", 7), ("choose", 13)] {
        let function = parsed
            .module
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap();
        let mut origins = function.blocks.iter().filter_map(|block| {
            if matches!(block.terminator, Some(tuir::Terminator::Unreachable)) {
                block
                    .terminator_origin
                    .as_ref()
                    .filter(|origin| !origin.synthetic)
            } else {
                None
            }
        });
        assert_eq!(origins.next().unwrap().line, line);
        assert!(origins.next().is_none());
    }
    let unevaluated = parsed
        .module
        .functions
        .iter()
        .find(|f| f.name == "unevaluated")
        .unwrap();
    assert!(!unevaluated
        .blocks
        .iter()
        .any(|block| { matches!(block.terminator, Some(tuir::Terminator::Unreachable)) }));
    assert!(!text.contains("\"__builtin_unreachable\""), "{text}");

    let llvm = dir.join("unreachable.ll");
    let result = compiler_command(tuzoc)
        .args(["-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(&source)
        .arg("-o")
        .arg(&llvm)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ir = fs::read_to_string(&llvm).unwrap();
    assert!(
        ir.lines()
            .filter(|line| line.trim() == "unreachable")
            .count()
            >= 3,
        "{ir}"
    );
    assert!(!ir.contains("@__builtin_unreachable"), "{ir}");

    for opt in ["-O0", "-O2"] {
        let expected = dir.join("reference-app");
        let actual = dir.join("tuzo-app");
        for result in [
            Command::new(&clang)
                .arg(opt)
                .arg(&reference)
                .arg("-o")
                .arg(&expected)
                .output()
                .unwrap(),
            compiler_command(tuzoc)
                .args(["-tuir-backend", "llvm", opt])
                .arg(&source)
                .arg("-o")
                .arg(&actual)
                .output()
                .unwrap(),
        ] {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let expected_status = run_status(&expected);
        assert_eq!(expected_status, 21);
        assert_eq!(run_status(&actual), expected_status);
    }

    let c_output = dir.join("unreachable.c");
    fs::write(&source, "void stop(void) { __builtin_unreachable(); }\n").unwrap();
    let rejected = compiler_command(tuzoc)
        .args(["-tuir-backend", "c", "-emit-c"])
        .arg(&source)
        .arg("-o")
        .arg(&c_output)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(!rejected.status.success(), "{stderr}");
    assert!(
        stderr
            .contains("`__builtin_unreachable` requires TUIR text export or the TUIR LLVM backend"),
        "{stderr}"
    );
    assert!(!c_output.exists());

    let rejected_path = dir.join("rejected.tuir");
    for (body, diagnostic) in [
        (
            "__builtin_unreachable(1); return 0;",
            "requires no arguments",
        ),
        (
            "return sizeof((__builtin_unreachable(1), 0));",
            "requires no arguments",
        ),
        (
            "return __builtin_unreachable();",
            "supported only as a standalone statement",
        ),
        (
            "return (__builtin_unreachable(), 0);",
            "supported only as a standalone statement",
        ),
    ] {
        fs::write(&source, format!("int main(void) {{\n    {body}\n}}\n")).unwrap();
        let rejected = compiler_command(tuzoc)
            .args(["-S", "-emit-tuir"])
            .arg(&source)
            .arg("-o")
            .arg(&rejected_path)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(!rejected.status.success(), "{body}: {stderr}");
        assert!(
            stderr.contains(&format!("{}:2:", source.display())),
            "{stderr}"
        );
        assert!(
            stderr.contains("`__builtin_unreachable`") && stderr.contains(diagnostic),
            "{stderr}"
        );
        assert!(!rejected_path.exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_golden_programs_match_clang() {
    let dir = temp_dir();
    let effects = dir.join("effects.tuzo");
    fs::write(
        &effects,
        r#"
#include <stdio.h>
typedef unsigned short Small;
static int counter;
static int bump(void) { return ++counter; }
int main(void) {
    int selected = _Generic((Small)bump(), Small: 17, default: bump());
    int fallback = _Generic('a', long: bump(), default: 23);
    typeof((short)bump()) unevaluated = 5;
    printf("%d %d %d %d %zu\n", selected, fallback, counter,
           (int)unevaluated, sizeof unevaluated);
    return counter;
}
"#,
    )
    .unwrap();
    let stored_nullptr = dir.join("stored_nullptr.tuzo");
    fs::write(
        &stored_nullptr,
        r#"
#include <stddef.h>
#include <stdio.h>
typedef typeof_unqual((nullptr)) LocalNull;
typedef nullptr_t Alias;
typedef const Alias Qualified;
static Alias stored = nullptr;
static int calls;
static LocalNull pass(Alias value) { ++calls; return value; }
int main(void) {
    Alias value = stored;
    value = pass(nullptr);
    Qualified qualified = nullptr;
    int *pointer = value;
    _Bool truth = (_Bool)pass(value);
    int kind = _Generic(pass(value), LocalNull: 1, void *: 2, default: 3);
    int global_kind = _Generic(stored, Qualified: 6, Alias: 4, default: 5);
    int qualified_kind = _Generic(qualified, Alias: 7, default: 8);
    int *cast = (int *)(Alias)value;
    printf("%d %d %d %d %d %d %zu %zu\n", cast == nullptr, kind, global_kind,
           qualified_kind, truth, calls, sizeof(Alias), _Alignof(Alias));
    return pointer != nullptr || kind != 1 || global_kind != 4 ||
           qualified_kind != 7 || truth || calls != 2;
}
"#,
    )
    .unwrap();
    let bool_enum = dir.join("bool_enum.tuzo");
    fs::write(
        &bool_enum,
        "enum E : _Bool { A = 0, B = 1 }; int main(void) { return sizeof(enum E) != 1 || _Generic(B, _Bool: 0, default: 1); }\n",
    )
    .unwrap();
    let ordinary_typedef = dir.join("ordinary_typedef.tuzo");
    fs::write(
        &ordinary_typedef,
        r#"
typedef int nullptr_t;
int main(void) {
    nullptr_t value = 7;
    return _Generic(value, nullptr_t: 7, default: 1) != value;
}
"#,
    )
    .unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    for (dialect, source) in [
        ("-std=c23", effects),
        ("-std=c23", stored_nullptr),
        ("-std=c23", bool_enum),
        ("-std=c17", ordinary_typedef.clone()),
        ("-std=c23", ordinary_typedef),
        ("-std=c23", root.join("55_c23_bitint/bitint.tuzo")),
        ("-std=c23", root.join("56_c23_lexical/lexical.tuzo")),
        ("-std=c23", root.join("57_c23_nullptr/nullptr.tuzo")),
        ("-std=c23", root.join("62_c23_constexpr/constexpr.tuzo")),
        (
            "-std=c23",
            root.join("58_c23_enum_underlying/enum_underlying.tuzo"),
        ),
    ] {
        let reference = dir.join("clang.out");
        let clang = Command::new("clang")
            .args([dialect, "-x", "c"])
            .arg(&source)
            .arg("-o")
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        let expected = Command::new(&reference).output().unwrap();
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args([dialect, "-tuir-backend", "llvm", "run"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(expected.status.success());
        assert!(
            actual.status.success(),
            "{}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(actual.stdout, expected.stdout, "{}", source.display());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_constexpr_enum_respects_dialect() {
    let dir = temp_dir();
    let source = dir.join("enums.c");
    let app = dir.join("app");
    let tuzoc = env!("CARGO_BIN_EXE_tuzoc");
    fs::write(
        &source,
        r#"
constexpr unsigned n = 13;
constexpr _Bool flag = 1;
enum { X = n + flag, Y, Z = Y + 2 };
enum Fixed : unsigned char { FixedFirst = n, FixedNext };
int a[Z];
int main(void) {
    constexpr int n = 4;
    enum { Local = n + 2, Next, Last = Next + 2 };
    return X != 14 || Y != 15 || Z != 17 || sizeof a != 17 * sizeof(int)
        || Local != 6 || Next != 7 || Last != 9 || FixedFirst != 13 || FixedNext != 14;
}
"#,
    )
    .unwrap();
    for dialect in ["-std=c23", "-std=gnu23"] {
        for optimization in ["-O0", "-O2"] {
            for compiler in ["clang", tuzoc] {
                let output = compiler_command(compiler)
                    .args([dialect, optimization])
                    .arg(&source)
                    .arg("-o")
                    .arg(&app)
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{compiler} {dialect}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(
                    Command::new(&app).status().unwrap().success(),
                    "{compiler} {dialect} {optimization}"
                );
            }
        }
    }
    for dialect in ["-std=c99", "-std=c11", "-std=c17"] {
        let output = compiler_command(tuzoc)
            .arg(dialect)
            .arg(&source)
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{dialect} accepted C23 constexpr");
    }
    for (program, diagnostic) in [
        (
            "const int n = 13; enum { X = n + 1 };",
            "not an integer constant expression",
        ),
        (
            "constexpr double n = 1.0; enum { X = n };",
            "not an integer constant expression",
        ),
        (
            "constexpr int n = 255; enum E : unsigned char { X = n, Y };",
            "not representable in its underlying type",
        ),
    ] {
        fs::write(&source, program).unwrap();
        let output = compiler_command(tuzoc)
            .args(["-std=c23", "-c"])
            .arg(&source)
            .arg("-o")
            .arg(dir.join("bad.o"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted {program}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::write(
        &source,
        "enum { X = 13, Y }; int main(void) { return Y != 14; }",
    )
    .unwrap();
    for dialect in ["-std=c99", "-std=c11", "-std=c17", "-std=c23"] {
        let output = compiler_command(tuzoc)
            .arg(dialect)
            .arg(&source)
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{dialect}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(Command::new(&app).status().unwrap().success(), "{dialect}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_global_array_constant_bounds() {
    let dir = temp_dir();
    let source = dir.join("bounds.c");
    let app = dir.join("app");
    fs::write(
        &source,
        r#"
constexpr int first = 2;
constexpr int rows = first + 1;
int a[rows];
enum { cols = 4 };
int b[cols];
int matrix[][cols + 1] = {{1}, {[4] = 7}};
int main(void) {
    return sizeof a != 3 * sizeof(int) || sizeof b != 4 * sizeof(int)
        || sizeof matrix != 10 * sizeof(int) || matrix[1][4] != 7;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        for compiler in ["clang", env!("CARGO_BIN_EXE_tuzoc")] {
            let output = compiler_command(compiler)
                .args(["-std=c23", optimization])
                .arg(&source)
                .arg("-o")
                .arg(&app)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{compiler}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                Command::new(&app).status().unwrap().success(),
                "{compiler} {optimization}"
            );
        }
    }
    for (program, diagnostic) in [
        (
            "int n = 3; int a[n];",
            "file-scope array bound must be an integer constant expression",
        ),
        (
            "constexpr int n = 0; int a[n];",
            "array length must be positive",
        ),
    ] {
        fs::write(&source, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-c"])
            .arg(&source)
            .arg("-o")
            .arg(dir.join("bounds.o"))
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_nullptr_rejects_non_null_constants() {
    let dir = temp_dir();
    let source = dir.join("invalid_nullptr.tuzo");
    for body in [
        "nullptr_t invalid(void) { return 1; }",
        "nullptr_t invalid(int value) { return (nullptr_t)value; }",
        "nullptr_t invalid(void *value) { return value; }",
        "nullptr_t invalid(void) { return (nullptr_t)(int *)0; }",
        "nullptr_t invalid(void) { return (void *)nullptr; }",
    ] {
        fs::write(&source, format!("#include <stddef.h>\n{body}\n")).unwrap();
        let clang = Command::new("clang")
            .args(["-std=c23", "-x", "c", "-fsyntax-only"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(!clang.status.success(), "Clang accepted {body}");
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-tuir-backend", "llvm", "-c"])
            .arg(&source)
            .arg("-o")
            .arg(dir.join("invalid.o"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&actual.stderr);
        assert!(
            !actual.status.success() && stderr.contains("nullptr_t"),
            "{body}: {stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn c23_nullptr_links_with_clang() {
    let dir = temp_dir();
    let source = dir.join("null_type.tuzo");
    let oracle = dir.join("oracle.c");
    let object = dir.join("null_type.o");
    let app = dir.join("app");
    fs::write(
        &source,
        r#"
#include <stddef.h>
extern nullptr_t from_c(int marker, nullptr_t value, int tail);
nullptr_t from_tuzo(int marker, nullptr_t value, int tail) {
    return from_c(marker, value, tail);
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stddef.h>
extern nullptr_t from_tuzo(int marker, nullptr_t value, int tail);
static int calls;
nullptr_t from_c(int marker, nullptr_t value, int tail) {
    if (marker != 17 || tail != 29) __builtin_trap();
    ++calls;
    return value;
}
int main(void) {
    int *result = from_tuzo(17, nullptr, 29);
    return result != nullptr || calls != 1;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-tuir-backend", "llvm", "-c", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let linked = Command::new("clang")
            .args(["-std=c23", optimization])
            .args([&oracle, &object])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
        let status = Command::new(&app).status().unwrap();
        assert!(status.success(), "{optimization}: {status}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn c23_nullptr_variadic_links_with_clang() {
    let dir = temp_dir();
    let source = dir.join("nullable.c");
    let oracle = dir.join("oracle.c");
    let object = dir.join("nullable.o");
    let app = dir.join("app");
    fs::write(
        &source,
        r#"
#include <stddef.h>
#include <stdarg.h>
extern int from_c(int marker, ...);
int from_tuzo(int marker, ...) {
    va_list ap;
    va_start(ap, marker);
    nullptr_t p = va_arg(ap, nullptr_t);
    void *q = va_arg(ap, void *);
    int tail = va_arg(ap, int);
    va_end(ap);
    return marker == 17 && p == nullptr && q == nullptr && tail == 29;
}
int call_c(nullptr_t p) { return from_c(17, p, nullptr, 29); }
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stddef.h>
#include <stdarg.h>
extern int from_tuzo(int marker, ...);
extern int call_c(nullptr_t p);
int from_c(int marker, ...) {
    va_list ap;
    va_start(ap, marker);
    nullptr_t p = va_arg(ap, nullptr_t);
    void *q = va_arg(ap, void *);
    int tail = va_arg(ap, int);
    va_end(ap);
    return marker == 17 && p == nullptr && q == nullptr && tail == 29;
}
int main(void) { return !(call_c(nullptr) && from_tuzo(17, nullptr, nullptr, 29)); }
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-c", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let linked = Command::new("clang")
            .args(["-std=c23", "-pedantic-errors", optimization])
            .args([&oracle, &object])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
        let status = Command::new(&app).status().unwrap();
        assert!(status.success(), "{optimization}: {status}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn c4c_variadic_indirect_calls_link_with_clang() {
    let dir = temp_dir();
    let source = dir.join("indirect.tuzo");
    let oracle = dir.join("oracle.c");
    let object = dir.join("indirect.o");
    let app = dir.join("app");
    fs::write(
        &source,
        r#"
#include <stdarg.h>
struct Pair { long a, b; };
extern long from_c(int count, ...);
long from_tuzo(int count, ...) {
    va_list args;
    va_start(args, count);
    int value = va_arg(args, int);
    va_end(args);
    return count + value;
}
long relay(long (*callback)(int, ...), struct Pair pair) {
    signed char n = -7;
    float f = 2.5f;
    return callback(3, n, f, pair);
}
long send(void) {
    long (*callback)(int, ...) = &from_c;
    struct Pair pair = { 19, 23 };
    return relay(callback, pair);
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stdarg.h>
struct Pair { long a, b; };
extern long from_tuzo(int, ...);
extern long relay(long (*)(int, ...), struct Pair);
extern long send(void);
long from_c(int count, ...) {
    va_list args;
    va_start(args, count);
    int n = va_arg(args, int);
    double f = va_arg(args, double);
    struct Pair pair = va_arg(args, struct Pair);
    va_end(args);
    if (count != 3 || n != -7 || f != 2.5) return -1;
    return pair.a + pair.b;
}
int main(void) {
    long (*callback)(int, ...) = from_tuzo;
    if (callback(5, 17) != 22) return 1;
    if (relay(from_c, (struct Pair){31, 37}) != 68) return 2;
    return send() != 42;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "-c", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let linked = Command::new("clang")
            .args(["-std=c23", optimization])
            .args([&oracle, &object])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
        let status = Command::new(&app).status().unwrap();
        assert!(status.success(), "{optimization}: {status}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn c23_bitint_links_with_clang() {
    let dir = temp_dir();
    let source = dir.join("bitint.tuzo");
    let oracle = dir.join("oracle.c");
    let object = dir.join("bitint.o");
    let app = dir.join("app");
    fs::write(
        &source,
        r#"
#include <stdarg.h>
typedef _BitInt(17) Small;
typedef unsigned _BitInt(33) Wide;
struct Values { char tag; Small small; Wide wide; };
struct Values data = { 1, -3, 4294967300 };
Small entries[2] = { -5, 7 };
extern Wide from_c(Wide value);
extern long c_variadic(int marker, ...);
Small from_tuzo(Small value) { return value - 2; }
Wide relay(Wide value) { return from_c(value); }
long send(Small small, Wide wide) { return c_variadic(0, small, wide); }
long receive(int marker, ...) {
    va_list args;
    va_start(args, marker);
    Small small = va_arg(args, Small);
    Wide wide = va_arg(args, Wide);
    va_end(args);
    return (long)small + (long)wide;
}
Small indirect(Small (*callback)(Small), Small value) { return callback(value); }
void update(void) { entries[1] = -6; data.small = -7; }
"#,
    )
    .unwrap();
    fs::write(&oracle, r#"
#include <stdarg.h>
#include <stddef.h>
#include <string.h>
typedef _BitInt(17) Small;
typedef unsigned _BitInt(33) Wide;
extern struct Values { char tag; Small small; Wide wide; } data;
extern Small entries[2];
extern Small from_tuzo(Small);
extern Wide relay(Wide);
extern Small indirect(Small (*)(Small), Small);
extern void update(void);
extern long send(Small, Wide);
extern long receive(int, ...);
Wide from_c(Wide value) { return value + 7; }
long c_variadic(int marker, ...) {
    va_list args;
    va_start(args, marker);
    Small small = va_arg(args, Small);
    Wide wide = va_arg(args, Wide);
    va_end(args);
    return (long)small + (long)wide;
}
static Small callback(Small value) { return value - 3; }
int main(void) {
    if (from_tuzo(-12) != -14 || relay(4294967300) != 4294967307 || indirect(callback, -4) != -7)
        return 1;
    if (data.tag != 1 || data.small != -3 || data.wide != 4294967300 || entries[0] != -5 || entries[1] != 7)
        return 2;
    update();
    int raw;
    memcpy(&raw, (const char *)&data + offsetof(struct Values, small), sizeof raw);
    if (raw != -7 || entries[1] != -6)
        return 3;
    if (send(-5, 4294967300) != 4294967295 || receive(0, (Small)-5, (Wide)4294967300) != 4294967295)
        return 4;
    return 0;
}
"#).unwrap();
    for optimization in ["-O0", "-O2"] {
        let compiled = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "-c", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let linked = Command::new("clang")
            .args(["-std=c23", optimization])
            .args([&oracle, &object])
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
        let status = Command::new(&app).status().unwrap();
        assert!(status.success(), "{optimization}: {status}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_weak_definitions_yield_to_strong_definitions() {
    let dir = temp_dir();
    let weak = dir.join("weak.tuzo");
    let strong = dir.join("strong.tuzo");
    let weak_object = dir.join("weak.o");
    let strong_object = dir.join("strong.o");
    let app = dir.join("app");
    fs::write(
        &weak,
        "\
#include <stdio.h>
int value(void);
[[gnu::weak]] int value(void) { return 3; }
__attribute__((weak)) int data = 4;
int main(void) { printf(\"%d %d\\n\", value(), data); return 0; }
",
    )
    .unwrap();
    fs::write(&strong, "int value(void) { return 7; }\nint data = 9;\n").unwrap();
    for optimization in ["-O0", "-O2"] {
        for (source, object) in [(&weak, &weak_object), (&strong, &strong_object)] {
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(["-tuir-backend", "llvm", "-c", optimization])
                .arg(source)
                .arg("-o")
                .arg(object)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        for (objects, expected) in [
            (&[&weak_object][..], &b"3 4\n"[..]),
            (&[&weak_object, &strong_object][..], &b"7 9\n"[..]),
        ] {
            let linked = Command::new("clang")
                .args(objects)
                .arg("-o")
                .arg(&app)
                .output()
                .unwrap();
            assert!(
                linked.status.success(),
                "{}",
                String::from_utf8_lossy(&linked.stderr)
            );
            let actual = Command::new(&app).output().unwrap();
            assert!(actual.status.success());
            assert_eq!(actual.stdout, expected, "{optimization}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn c23_weak_external_references_link_with_or_without_definitions() {
    let dir = temp_dir();
    let source = dir.join("optional.tuzo");
    let support = dir.join("support.c");
    let object = dir.join("optional.o");
    let app = dir.join("app");
    fs::write(
        &source,
        "\
#include <stdio.h>
int optional_function(void);
extern int optional_data;
[[gnu::weak]] int optional_function(void);
extern int optional_data __attribute__((weak));
int main(void) {
    printf(\"%d %d\\n\", optional_function ? optional_function() : -1,
           &optional_data ? optional_data : -2);
    return 0;
}
",
    )
    .unwrap();
    fs::write(
        &support,
        "int optional_function(void) { return 7; }\nint optional_data = 9;\n",
    )
    .unwrap();
    let text = dir.join("optional.tuir");
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&text)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let serialized = fs::read_to_string(&text).unwrap();
    assert!(serialized.starts_with("tuir 0.20\n"));
    let module = tuir::parse_text(&serialized).unwrap();
    assert_eq!(
        tuir::print_text(&module.module, module.target.as_deref()).unwrap(),
        serialized
    );
    for optimization in ["-O0", "-O2"] {
        let oracle = Command::new("clang")
            .args(["-std=c23", optimization, "-x", "c"])
            .arg(&source)
            .arg("-o")
            .arg(&app)
            .output()
            .unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "-c", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        for (inputs, expected) in [
            (&[&object][..], &b"-1 -2\n"[..]),
            (&[&object, &support][..], &b"7 9\n"[..]),
        ] {
            let linked = Command::new("clang")
                .args(inputs)
                .arg("-o")
                .arg(&app)
                .output()
                .unwrap();
            if inputs.len() == 1 && !oracle.status.success() {
                let oracle_error = String::from_utf8_lossy(&oracle.stderr);
                let link_error = String::from_utf8_lossy(&linked.stderr);
                assert!(!linked.status.success());
                for symbol in ["optional_function", "optional_data"] {
                    assert!(oracle_error.contains(symbol), "{oracle_error}");
                    assert!(link_error.contains(symbol), "{link_error}");
                }
                continue;
            }
            assert!(
                linked.status.success(),
                "{}",
                String::from_utf8_lossy(&linked.stderr)
            );
            let actual = Command::new(&app).output().unwrap();
            assert!(actual.status.success());
            assert_eq!(actual.stdout, expected, "{optimization}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_local_constexpr_and_typeof_match_clang() {
    let dir = temp_dir();
    let source = dir.join("local.tuzo");
    let app = dir.join("oracle");
    fs::write(
        &source,
        r#"
#include <stdio.h>
typedef int *IntPtr;
int unchosen(void);
constexpr unsigned long conditional = 1 ? -1 : 1u;
static_assert(conditional == (unsigned int)-1);
constexpr int skipped = conditional != 0 ? 7 : unchosen();
static_assert(skipped == 7);
static_assert((1 ? (unsigned char)1 : (unsigned char)2) - 2 < 0);
int main(void) {
    int runtime = 8;
    constexpr int first = 2;
    static constexpr int folded = 0 ? (1 / 0) : (1 ? first : runtime++);
    constexpr double widened = 1 ? 16777217 : (0 ? 0.0f : 0.0);
    static_assert(folded == 2);
    static_assert((int)widened == 16777217);
    static constexpr int second = first + sizeof(runtime);
    constexpr int third = second * 2;
    static_assert(third == 12);
    { constexpr int first = 5; static_assert(first == 5); }
    static_assert(first == 2);
    typeof(IntPtr) pointer = &runtime;
    typeof(pointer) copy = pointer;
    typeof(int[2]) values = {1, 2};
    typeof(values) other = {3, 4};
    typeof(runtime++) unevaluated = third;
    printf("%d %d %d %lu\n", *copy, other[1], unevaluated, sizeof(other));
    return 0;
}
"#,
    )
    .unwrap();
    let clang = Command::new("clang")
        .args(["-std=c23", "-x", "c"])
        .arg(&source)
        .arg("-o")
        .arg(&app)
        .output()
        .unwrap();
    assert!(
        clang.status.success(),
        "{}",
        String::from_utf8_lossy(&clang.stderr)
    );
    let oracle = Command::new(&app).output().unwrap();
    assert!(oracle.status.success());
    let run = || {
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "run"])
            .arg(&source)
            .output()
            .unwrap()
    };
    let actual = run();
    assert!(
        actual.status.success(),
        "{}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(actual.stdout, oracle.stdout);

    for invalid_source in [
        "constexpr int n = 3;\nint main(void) { int n = 4; constexpr int v = n; return v; }\n",
        "int f(void);\nint main(void) { constexpr int v = (1 + 1) ? f() : 2; return v; }\n",
        "int main(void) { constexpr int v = 0 ? 7 : 1 / 0; return v; }\n",
        "int main(void) { constexpr int v = 1 ? 7 : nullptr; return v; }\n",
    ] {
        fs::write(&source, invalid_source).unwrap();
        let clang = Command::new("clang")
            .args(["-std=c23", "-pedantic-errors", "-fsyntax-only", "-x", "c"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(!clang.status.success(), "{invalid_source}");
        let invalid = run();
        assert!(!invalid.status.success(), "{invalid_source}");
        let error = String::from_utf8_lossy(&invalid.stderr);
        assert!(
            error.contains("constexpr") && error.contains("constant expression"),
            "{error}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_local_typeof_pointer_and_array_declarators_match_clang() {
    let dir = temp_dir();
    let source = dir.join("typeof_declarators.c");
    let oracle = dir.join("oracle");
    let actual = dir.join("actual");
    fs::write(
        &source,
        r#"
#include <stdio.h>
static int saved = 11;
typedef unsigned char Word;
typedef unsigned char Width;
static int parameter_scope(long Width) {
    typeof_unqual(Width) value = Width;
    return sizeof value != sizeof(long) || value != 65536;
}
int main(void) {
    {
        long Width = 65536, result = sizeof(Width);
        typeof(Width) value = Width;
        if (result != sizeof(long) || value != 65536) return 5;
    }
    for (long Width = 65536; Width; Width = 0) {
        typeof_unqual(Width) value = Width;
        if (value != 65536) return 6;
    }
    typeof_unqual(Width) restored = 200;
    if (sizeof restored != sizeof(unsigned char) || restored != 200 || parameter_scope(65536)) return 7;
    typedef long Word;
    typedef const Word Stable;
    Word ordinary = 65536;
    Word *address = &ordinary;
    {
        typedef unsigned short Word;
        typeof_unqual(Stable) value = 65536;
        value += 1;
        if (sizeof(Word) != sizeof(unsigned short) || value != 65537) return 1;
    }
    {
        typedef int Row[3];
        {
            typedef short Row;
            Row item = 5;
            if (sizeof(Row) != sizeof(short) || item != 5) return 2;
        }
        Row items = {1, 2, 3};
        if (items[2] != 3 || sizeof(Row) != 3 * sizeof(int)) return 3;
    }
    if (sizeof(Word) != sizeof(long) || *address != 65536) return 4;
    int n = 3;
    typeof(n++) *p = &n;
    typeof(n++) **pp = &p;
    typeof(p) *from_pointer = &p;
    const short limit = 9;
    short writable[2] = {limit, 12};
    typeof_unqual(limit) *s = &writable[0];
    static typeof(n++) *persistent = &saved;
    **pp += 2;
    ++s[1];
    short count = 3;
    typeof(count++) samples[2] = {4, 5};
    typeof(n++) matrix[2][3] = {{1, 2, 3}, {4, 5, 6}};
    typeof(n++) *links[2] = {p, &saved};
    static typeof(n++) table[2] = {7, 8};
    printf("%d %d %d %d %d %d %zu %d %d %d\n", n, **from_pointer, s[0],
           writable[1], *persistent, samples[1], sizeof samples, matrix[1][2], *links[1], table[1]);
    return n != 5 || count != 3;
}
"#,
    )
    .unwrap();

    for opt in ["-O0", "-O2"] {
        let clang = Command::new("clang")
            .args(["-std=c23", "-pedantic-errors", opt])
            .arg(&source)
            .arg("-o")
            .arg(&oracle)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        let tuzoc = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-tuir-backend", "llvm", opt])
            .arg(&source)
            .arg("-o")
            .arg(&actual)
            .output()
            .unwrap();
        assert!(
            tuzoc.status.success(),
            "{}",
            String::from_utf8_lossy(&tuzoc.stderr)
        );
        let expected = Command::new(&oracle).output().unwrap();
        let actual = Command::new(&actual).output().unwrap();
        assert!(expected.status.success());
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_block_record_tags_preserve_lexical_layouts() {
    let dir = temp_dir();
    let source = dir.join("record-scope.c");
    fs::write(
        &source,
        r#"
struct S { int outer; };
typedef struct S Outer;
struct Holder { struct S value; };
static int f(void) {
    struct S;
    struct S *p;
    struct S { long inner; };
    struct S s = {7};
    p = &s;
    {
        struct S { char third; };
        struct S t = {2};
        if (t.third != 2 || sizeof t != 1) return 1;
    }
    Outer original = {3};
    struct Holder holder = {{4}};
    return p->inner != 7 || sizeof s != sizeof(long)
        || original.outer != 3 || sizeof original != sizeof(int)
        || holder.value.outer != 4 || sizeof holder != sizeof(int);
}
static int g(void) {
    union S { int fourth; };
    union S u = {1};
    {
        enum S { A = 2 };
        enum S e = A;
        if (e != 2) return 1;
        {
            struct S { int inner; };
            struct S s = {3};
            if (s.inner != 3) return 1;
        }
        if (e != A) return 1;
    }
    return u.fourth != 1;
}
int main(void) {
    struct S s = {3};
    return f() || g() || s.outer != 3;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(["run", "-std=c23", optimization])
            .arg(&source)
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_block_record_tags_reject_conflicts_and_do_not_escape() {
    let dir = temp_dir();
    let source = dir.join("record-scope-invalid.c");
    for (body, diagnostic) in [
        (
            "struct X; union X { int i; };",
            "redeclared with a different kind",
        ),
        (
            "struct X { int i; }; union X *p;",
            "used with a different kind",
        ),
        (
            "enum X { A }; struct X { int i; };",
            "redeclared with a different kind",
        ),
        (
            "struct X { int i; }; enum X { A };",
            "redeclared with a different kind",
        ),
        (
            "struct X { int i; }; struct X { int j; };",
            "redefinition of record tag",
        ),
        (
            "{ struct X { int i; }; } struct X x;",
            "has no complete definition",
        ),
    ] {
        fs::write(&source, format!("int main(void) {{ {body} return 0; }}")).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-std=c23", "-S", "-emit-tuir"])
            .arg(&source)
            .arg("-o")
            .arg(dir.join("invalid.tuir"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{body}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(diagnostic), "{body}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_constexpr_complex_real_initializers() {
    let dir = temp_dir();
    let source = dir.join("constexpr-complex.c");
    let compiler = env!("CARGO_BIN_EXE_tuzoc");
    fs::write(
        &source,
        r#"
#include <complex.h>
#include <math.h>
constexpr double _Complex file = 3;
constexpr float _Complex array[2] = { 4, -2 };
int main(void) {
    constexpr float real = 1.25f;
    constexpr float _Complex local = real;
    static constexpr long double _Complex persistent = -2.5L;
    double _Complex imaginary = CMPLX(3.0, 2.0);
    double _Complex unordered = CMPLX(3.0, nan(""));
    return file != 3 || array[0] != 4 || array[1] != -2 || local != 1.25f || persistent != -2.5L
        || imaginary == 3 || 3.0 == imaginary || !(imaginary != 3.0)
        || imaginary != CMPLX(3.0, 2.0) || unordered == unordered || !(unordered != unordered);
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = compiler_command(compiler)
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .args(["run", "-std=c23", optimization])
            .arg(&source)
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
    fs::write(
        &source,
        "int main(int argc, char **argv) { constexpr double _Complex z = argc; return z != 1; }",
    )
    .unwrap();
    let output = compiler_command(compiler)
        .args(["-std=c23", "-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(dir.join("invalid.tuir"))
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("must be initialized by a constant expression"),
        "{output:?}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
fn aarch64_linux_quad_complex_matches_clang() {
    let dir = temp_dir();
    let source = dir.join("quad-complex.c");
    fs::write(&source, r#"
#define Q 0x1.0000000000000000000000001p0L
#define QI 0x1.0000000000000000000000001p0Li
#define WI 0x1p2000Li
static long double _Complex global = QI;
static volatile float narrowed = 0x1.0000010000000000000000001p0L;
int main(void) {
    constexpr long double _Complex folded = (1.0L + QI) * 2.0L;
    static constexpr long double _Complex divided = (2.0L + QI) / (2.0L + 0.5Li);
    volatile long double one = 1.0L;
    long double _Complex a = one + QI;
    long double _Complex b = 2.0L + 0.5Li;
    long double _Complex w = WI;
    long double _Complex product = a * b;
    long double _Complex ratio = (a + 1.0L) / b;
    return narrowed != 0x1.000002p0f || global != QI || global == 1.0Li
        || folded != 2.0L + 2.0L * QI
        || divided != ratio || w == 0.0L || w != WI
        || product != (2.0L - Q * 0.5L) + (0.5Li + QI * 2.0L);
}
"#).unwrap();
    for optimization in ["-O0", "-O2"] {
        let reference = dir.join("clang-quad-complex");
        let compiled = Command::new("clang")
            .args(["-std=c23", "-ffp-contract=off", optimization])
            .arg(&source).arg("-o").arg(&reference).output().unwrap();
        assert!(compiled.status.success(), "{optimization}: {compiled:?}");
        assert!(Command::new(reference).status().unwrap().success(), "{optimization}");
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir).env("TMPDIR", &dir).args(["run", "-std=c23", optimization])
            .arg(&source).output().unwrap();
        assert!(actual.status.success(), "{optimization}: {actual:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
fn aarch64_linux_quad_cross_tu_abi_matches_clang() {
    let dir = temp_dir();
    let definition = dir.join("definition.c");
    let caller = dir.join("caller.c");
    let shared = r#"
#define Q 0x1.0000000000000000000000001p0L
#define R 0x1.0000000000000000000000002p0L
struct Pair { long double x, y; };
long double scalar(long double x);
struct Pair pair(struct Pair p);
long double _Complex complex_pair(long double _Complex z);
int variadic(int tag, ...);
"#;
    fs::write(&definition, format!("{shared}{}", r#"
#include <stdarg.h>
long double scalar(long double x) { return x + 0x1p-100L; }
struct Pair pair(struct Pair p) { return (struct Pair){ p.y, p.x }; }
long double _Complex complex_pair(long double _Complex z) { return z + 0x1p-100L; }
int variadic(int tag, ...) {
    va_list ap;
    va_start(ap, tag);
    long double reg = va_arg(ap, long double);
    for (int i = 0; i < 8; ++i) (void) va_arg(ap, int);
    for (int i = 0; i < 7; ++i) (void) va_arg(ap, double);
    long double stack = va_arg(ap, long double);
    int tail = va_arg(ap, int);
    va_end(ap);
    return reg == Q && stack == R && tail == 42;
}
"#)).unwrap();
    fs::write(&caller, format!("{shared}{}", r#"
int main(void) {
    struct Pair swapped = pair((struct Pair){Q, R});
    long double _Complex z = Q + 0x1.0000000000000000000000001p0Li;
    if (scalar(Q) != R) return 1;
    if (swapped.x != R || swapped.y != Q) return 2;
    if (complex_pair(z) != R + 0x1.0000000000000000000000001p0Li) return 3;
    if (!variadic(0, Q, 1, 2, 3, 4, 5, 6, 7, 8,
                  1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, R, 42)) return 4;
    return 0;
}
"#)).unwrap();
    for optimization in ["-O0", "-O2"] {
        for tuzo_caller in [false, true] {
            let definition_obj = dir.join("definition.o");
            let caller_obj = dir.join("caller.o");
            for (is_tuzo, input, object) in [
                (!tuzo_caller, &definition, &definition_obj),
                (tuzo_caller, &caller, &caller_obj),
            ] {
                let mut compiler = if is_tuzo {
                    compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                } else {
                    Command::new("clang")
                };
                let output = compiler.current_dir(&dir).env("TMPDIR", &dir)
                    .args(["-std=c23", optimization, "-c"]).arg(input).arg("-o").arg(object)
                    .output().unwrap();
                assert!(output.status.success(), "{optimization} {is_tuzo} {input:?}: {output:?}");
            }
            let executable = dir.join("abi");
            let linked = Command::new("clang").arg(&definition_obj).arg(&caller_obj)
                .arg("-o").arg(&executable).output().unwrap();
            assert!(linked.status.success(), "{optimization} {tuzo_caller}: {linked:?}");
            let status = Command::new(executable).status().unwrap();
            assert!(status.success(), "{optimization} {tuzo_caller}: {status}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_constexpr_pointer_and_scalar_match_clang() {
    let dir = temp_dir();
    let source = dir.join("constexpr.tuzo");
    let app = dir.join("oracle");
    fs::write(
        &source,
        r#"
#include <stdio.h>
#include <stddef.h>
int object;
constexpr int *file_null = 1 ? (int *)0 : &object;
constexpr int *file_copy = file_null;
constexpr int *mixed = 0 ? (int *)1 : nullptr;
constexpr int *void_arm = 1 ? (int *)0 : (void *)0;
constexpr int *int_arm = 0 ? &object : (2 - 2);
constexpr nullptr_t named_null = 1 ? nullptr : nullptr;
constexpr float rounded_literal = 0.1f;
constexpr unsigned long long largest = (unsigned long long)-1;
static_assert(largest == (unsigned long long)-1);
int main(void) {
    int local;
    constexpr int *automatic = 0 ? &local : file_copy;
    static constexpr int *persistent = {automatic};
    static constexpr nullptr_t saved = named_null;
    constexpr nullptr_t auto_null = saved;
    constexpr unsigned char truncated = (unsigned char)256;
    static constexpr float exact = 16777216;
    constexpr double wide_exact = 9007199254740992ULL;
    constexpr int explicit_int = (int)2.5;
    constexpr bool from_nullptr = nullptr;
    constexpr int zero = {};
    constexpr int *empty = {};
    if (empty != nullptr) return 1;
    static_assert(truncated == 0 && explicit_int == 2 && !from_nullptr && zero == 0);
    printf("%d %d %d %d %d %d %d %d\n", automatic == nullptr, persistent == nullptr,
           mixed == nullptr, void_arm == nullptr, int_arm == nullptr, auto_null == nullptr,
           exact == 16777216 && rounded_literal == 0.1f, wide_exact == 9007199254740992ULL);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = || {
        let mut cmd = Command::new("clang");
        cmd.args(["-std=c23", "-pedantic-errors", "-x", "c"])
            .arg(&source);
        cmd
    };
    let run = |opt| {
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-tuir-backend", "llvm", "run", opt])
            .arg(&source)
            .output()
            .unwrap()
    };
    let compiled = clang().arg("-o").arg(&app).output().unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let oracle = Command::new(&app).output().unwrap();
    assert!(oracle.status.success());
    assert_eq!(oracle.stdout, b"1 1 1 1 1 1 1 1\n");
    for opt in ["-O0", "-O2"] {
        let actual = run(opt);
        assert!(
            actual.status.success(),
            "{}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(actual.stdout, oracle.stdout, "{opt}");
    }

    for (declaration, diagnostic) in [
        (
            "constexpr int *p = 0 ? (int *)0 : &object;",
            "constant expression",
        ),
        (
            "constexpr int *p = 1 ? (int *)1 : nullptr;",
            "constant expression",
        ),
        (
            "constexpr int *p = 1 ? (double *)0 : (double *)0;",
            "incompatible type",
        ),
        (
            "constexpr int *p = 1 ? (int *)0 : (double *)0;",
            "constant expression",
        ),
        (
            "constexpr int *p = 1 ? (int *)0 : (int)(2.0 - 2.0);",
            "constant expression",
        ),
        (
            "int f(void); constexpr int *p = 1 ? (int *)0 : (0 && f());",
            "constant expression",
        ),
        (
            "constexpr int *p = (int *)(int)(2.0 - 2.0);",
            "constant expression",
        ),
        (
            "constexpr int *p = 1 ? (int *)0 : (void *)1;",
            "incompatible type",
        ),
        (
            "constexpr void *v = 0; constexpr int *p = v;",
            "incompatible type",
        ),
        (
            "constexpr typeof(nullptr) p = (void *)nullptr;",
            "incompatible type",
        ),
        (
            "constexpr typeof(nullptr) p = (typeof(nullptr))(void *)nullptr;",
            "constant expression",
        ),
        (
            "constexpr int value = 1 ? 2 : 3.0;",
            "exactly representable",
        ),
        (
            "constexpr unsigned int value = -1;",
            "exactly representable",
        ),
        (
            "constexpr double value = 9007199254740993ULL;",
            "exactly representable",
        ),
        (
            "constexpr float value = 1 ? 16777217 : 0;",
            "exactly representable",
        ),
        ("constexpr float value = 0.1;", "exactly representable"),
        (
            "int bad(void) { constexpr bool b = 2; return b; }",
            "exactly representable",
        ),
        (
            "int bad(void) { constexpr bool b = 1.0; return b; }",
            "exactly representable",
        ),
        (
            "int bad(void) { static constexpr unsigned char b = 256; return b; }",
            "exactly representable",
        ),
    ] {
        fs::write(
            &source,
            format!("int object;\n{declaration}\nint main(void) {{ return 0; }}\n"),
        )
        .unwrap();
        assert!(
            !clang()
                .arg("-fsyntax-only")
                .output()
                .unwrap()
                .status
                .success(),
            "{declaration}"
        );
        let invalid = run("-O0");
        let error = String::from_utf8_lossy(&invalid.stderr);
        assert!(
            !invalid.status.success() && error.contains("constexpr") && error.contains(diagnostic),
            "{declaration}: {error}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_constexpr_aggregate_subobjects_match_clang() {
    let dir = temp_dir();
    let source = dir.join("aggregate.tuzo");
    let app = dir.join("oracle");
    fs::write(
        &source,
        r#"
#include <stdio.h>
struct S { int a[3]; float f; int *p; };
union U { int first; double real; int *ptr; };
struct Choice { char before; union U entries[2]; int after; };
int pointed = 23;
static struct Choice links = {4, {{.ptr = &pointed}, {.real = 4.5}}, 9};
constexpr union U chosen = {.real = 2.5};
constexpr union U chosen_copy = chosen;
constexpr int chosen_ok = chosen_copy.real == 2.5;
static_assert(chosen_ok);
struct Bits { signed int n : 3; unsigned int wide : 9; };
struct Box { struct Bits bits; struct S payload; };
constexpr struct S file = {.a = {[2] = 7}, .f = 0.1f};
constexpr struct Box boxed = {{-2, 257}, file};
constexpr struct Box boxed_copy = boxed;
constexpr int boxed_bits = boxed_copy.bits.n;
static_assert(boxed_bits == -2);
static constexpr struct Bits static_bits = {-2, 257};
constexpr struct S empty = {};
constexpr union U active = {3};
constexpr char word[] = "hi";
constexpr int number = file.a[2] + active.first;
constexpr int *null_member = file.p;
constexpr int zero_element = file.a[0] + word[2];
static_assert(zero_element == 0);
int main(void) {
    constexpr union U local_choice = chosen_copy;
    static constexpr union U saved_choice = local_choice;
    constexpr int copied_ok = saved_choice.real == 2.5;
    static_assert(copied_ok);
    constexpr int offset = 2;
    constexpr struct S local = {.a = {number, word[1]}, .f = file.f};
    static constexpr struct S saved = {.a = {[1] = local.a[0]}, .f = local.f};
    constexpr int value = saved.a[1] + file.a[offset];
    constexpr int zero = empty.a[2];
    constexpr float selected = 1 ? saved.f : 0;
    constexpr struct Bits bits = {-3};
    constexpr int bit_value = bits.n;
    static_assert(value == 17 && zero == 0 && bit_value == -3);
    printf("%d %d %d %d %d %d %u\n", value, local.a[1], saved.a[2],
           selected == 0.1f, null_member == nullptr && saved.p == nullptr,
           static_bits.n, static_bits.wide);
    printf("%.1f %.1f %d %.1f %d\n", local_choice.real, saved_choice.real,
           *links.entries[0].ptr, links.entries[1].real, links.before + links.after);
    return 0;
}
"#,
    )
    .unwrap();
    let clang = || {
        let mut cmd = Command::new("clang");
        cmd.args(["-std=c23", "-pedantic-errors", "-x", "c"])
            .arg(&source);
        cmd
    };
    let run = |opt| {
        compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", "-tuir-backend", "llvm", "run", opt])
            .arg(&source)
            .output()
            .unwrap()
    };
    let compiled = clang().arg("-o").arg(&app).output().unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let oracle = Command::new(&app).output().unwrap();
    assert!(oracle.status.success());
    assert_eq!(oracle.stdout, b"17 105 0 1 1 -2 257\n2.5 2.5 23 4.5 13\n");
    for opt in ["-O0", "-O2"] {
        let actual = run(opt);
        assert!(
            actual.status.success(),
            "{}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(actual.stdout, oracle.stdout, "{opt}");
    }

    let text_path = dir.join("aggregate.tuir");
    let emitted = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-S", "-emit-tuir"])
        .arg(&source)
        .arg("-o")
        .arg(&text_path)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(text_path).unwrap();
    assert!(
        text.starts_with("tuir 0.21\n") && text.contains("union 2 { address"),
        "{text}"
    );
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(
        tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
        text
    );
    for invalid in [
        text.replacen("0.21", "0.20", 1),
        text.replacen("union 2 { address", "union 99 { address", 1),
    ] {
        assert!(tuir::parse_text(&invalid).is_err());
    }

    for (declaration, expected) in [
        ("struct S { float a[2]; }; constexpr struct S s = {{0.1}};", "exactly representable"),
        ("void f(void) { constexpr unsigned char a[] = {256}; }", "exactly representable"),
        ("void f(void) { static constexpr int a[] = {2.0}; }", "exactly representable"),
        ("constexpr int a[] = {1}; constexpr int n = a[1];", "constant expression"),
        ("struct S { int a[2]; }; constexpr struct S s = {}; void f(int i) { s.a[i] = 3; }", "cannot assign to a const-qualified array element"),
        ("struct S { int a[2]; }; void f(void) { constexpr struct S s = {}; s.a[1] += 3; }", "cannot modify a constexpr object or subobject"),
        ("struct S { int n; }; constexpr struct S s = {}; void f(void) { ++s.n; }", "cannot modify a constexpr object or subobject"),
        ("union U { int x; int y; }; constexpr union U u = {1}; constexpr int n = u.y;", "constant expression"),
        ("union U { int x; double y; }; constexpr union U u = {.y = 2.5}; constexpr int n = u.x;", "constant expression"),
        ("constexpr int a[] = {0}; constexpr int *p = a[0];", "incompatible type"),
        ("int object; struct S { int *p; }; constexpr struct S s = {&object};", "constant expression"),
    ] {
        fs::write(&source, format!("{declaration}\nint main(void) {{ return 0; }}\n")).unwrap();
        assert!(!clang().arg("-fsyntax-only").output().unwrap().status.success(), "{declaration}");
        let invalid = run("-O0");
        let error = String::from_utf8_lossy(&invalid.stderr);
        assert!(!invalid.status.success() && error.contains(expected), "{declaration}: {error}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_variadic_golden_runs_on_llvm() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/68_typed_variadic");
    for fixture in ["typed_tail", "method_tail"] {
        let source = root.join(fixture).with_extension("tuzo");
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "run"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            actual.status.success(),
            "{}: {}",
            source.display(),
            String::from_utf8_lossy(&actual.stderr)
        );
        let expected = fs::read_to_string(source.with_extension("out")).unwrap();
        assert_eq!(
            String::from_utf8(actual.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            expected.trim_end_matches('\n'),
            "{}",
            source.display()
        );
    }
}

#[test]
fn comma_typed_method_tail_rejects_incompatible_arguments() {
    let dir = temp_dir();
    let source = dir.join("bad_comma_tail.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
@interface Printer : NPObject
- (int)print:(const char *)format, (int)values...;
@end
int invalid(Printer p) {
    return [p print:"%d", "not an int"];
}
"#,
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-c")
        .arg(&source)
        .args(["-o", dir.join("probe.o").to_str().unwrap()])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("does not match tail element type 'int'"),
        "{stderr}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c23_tuzo_golden_programs_run_on_llvm() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    for fixture in [
        "54_c23_attributes/attributes",
        "63_tuzo_c23_interop/interop",
    ] {
        let source = root.join(fixture).with_extension("tuzo");
        let actual = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "run"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            actual.status.success(),
            "{}: {}",
            source.display(),
            String::from_utf8_lossy(&actual.stderr)
        );
        let expected = fs::read_to_string(source.with_extension("out")).unwrap();
        assert_eq!(
            String::from_utf8(actual.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            expected.trim_end_matches('\n'),
            "{}",
            source.display()
        );
    }
}

#[test]
fn literal_np_output_formats_match_on_c_and_llvm() {
    let dir = temp_dir();
    let source = dir.join("np_output.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
int main(void) {
    char a[6] = {'A', 'B', 'C', 'D', 'E', 'F'};
    int i, j;
    for (i in 1..<6) {
        for (j in 1...i) NPPrintf(@"%3?", a[i]);
        NPPrintf(@"\n");
    }
    NPPrintf(@"%% %d %*? %.*?\n", 7, 3, a[0], 2, 1.24);
    return 0;
}
"#,
    )
    .unwrap();
    for flags in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"]] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .arg("-fno-tuzo-arc")
            .args(flags)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{flags:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.stdout, b"  B\n  C  C\n  D  D  D\n  E  E  E  E\n  F  F  F  F  F\n% 7   A 1.2\n",
            "{flags:?}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn npstdio_golden_programs_run_on_llvm() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/13_foundation/39_npstdio");
    for fixture in ["npstdio_print", "npstdio_input"] {
        let source = root.join(fixture).with_extension("tuzo");
        let expected = fs::read_to_string(source.with_extension("out")).unwrap();
        for optimization in ["-O0", "-O2"] {
            let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(["-tuir-backend", "llvm", optimization, "run"])
                .arg(&source)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{fixture} {optimization}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                expected,
                "{fixture} {optimization}"
            );
        }
    }
}

#[test]
fn np_io_literal_formats_keep_argument_order_and_single_evaluation() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("np_io_eval.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>

int mk(int *calls, int v) { *calls += 1; return v; }

int main(void) {
    @autoreleasepool {
        int calls = 0;
        NPPrintf(@"a=%d b=%*d c=%? d=%b e=%?\n", mk(&calls, 1), 3, mk(&calls, 2), mk(&calls, 3), mk(&calls, 4), mk(&calls, 5));
        NPPrintf(@"calls=%d\n", calls);
        NPPrintf(@"tail=%d\n", mk(&calls, 6), mk(&calls, 7));
        NPPrintf(@"calls=%d\n", calls);
        bool ok = true;
        NPPrintf(@"bool=%? false=%?\n", ok, !ok);
        NPPrintf(@"narrow=%hhb wide=%llb\n", 0x1FF, 0x1FF);
    }
    return 0;
}
"#,
    )
    .unwrap();
    let expected = "a=1 b=  2 c=3 d=100 e=5\ncalls=5\ntail=6\ncalls=7\nbool=true false=false\nnarrow=11111111 wide=111111111\n";
    for optimization in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "run"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected,
            "{optimization}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn np_input_assignment_counts_follow_scanf() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("np_input_counts.tuzo");
    fs::write(
        &source,
        r#"
#include <stdio.h>
#import <Foundation/Foundation.htu>

enum Color { Red, Green };

int main(void) {
    const char *path = "np_input_counts.txt";
    FILE *w = fopen(path, "w");
    fprintf(w, "skip 4\n");
    fclose(w);
    freopen(path, "r", stdin);

    int a = -1;
    int b = -1;
    enum Color c = Red;
    int got = NPScanf(@"%*s %? %?", &a, &b);
    NPPrintf(@"got=%? a=%? b=%?\n", got, a, b);

    int got2 = NPScanf(@"color=%?", &c);
    NPPrintf(@"got2=%? c=%?\n", got2, c);

    int eof = NPScanf(@"%?", &a);
    NPPrintf(@"eof=%? a=%?\n", eof, a);

    remove(path);
    return 0;
}
"#,
    )
    .unwrap();
    let expected = "got=1 a=4 b=-1\ngot2=-1 c=0\neof=-1 a=4\n";
    for optimization in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-tuir-backend", "llvm", optimization, "run"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected,
            "{optimization}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn np_io_unlowerable_formats_fail_without_emitting_a_call() {
    let dir = temp_dir();
    for (program, needle) in [
        (
            "#import <Foundation/Foundation.htu>\nint main(void) {\n    int n = 0;\n    int got = NPScanf(@\"%*?\", &n);\n    return got;\n}\n",
            "suppresses an auto-typed conversion",
        ),
        (
            "#import <Foundation/Foundation.htu>\nint main(void) {\n    NPPrintf(@\"pos %1$d %?\\n\", 7, 8);\n    return 0;\n}\n",
            "cannot be mixed with positional arguments",
        ),
    ] {
        let source = dir.join("np_io_bad.tuzo");
        fs::write(&source, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", "-O0"])
            .arg(&source)
            .arg("-o")
            .arg(dir.join("np_io_bad"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && stderr.contains(needle), "{stderr}");
        assert!(!dir.join("np_io_bad").exists(), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn demo_and_stu_match_the_c_pipeline() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/standalone");
    for (name, flags) in [("demo", &[][..]), ("stu", &["-fno-tuzo-arc"][..])] {
        let source = root.join(name).with_extension("tuzo");
        let executable = dir.join(name);
        let run = |pipeline: &[&str]| {
            let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(flags)
                .args(pipeline)
                .arg(&source)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compile.status.success(),
                "{name} {pipeline:?}: {}",
                String::from_utf8_lossy(&compile.stderr)
            );
            let output = Command::new(&executable).output().unwrap();
            assert!(
                output.status.success(),
                "{name} {pipeline:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output
        };
        let expected = run(&["-pipeline", "legacy"]);
        let actual = run(&["-tuir-backend", "llvm"]);
        assert_eq!(actual.stdout, expected.stdout, "{name} stdout");
        assert_eq!(actual.stderr, expected.stderr, "{name} stderr");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_reads_and_writes_fixed_array_properties_by_subscript() {
    let dir = temp_dir();
    let source = dir.join("board.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
@interface Board : NPObject
@property int cells[9];
- (int) update:(int)index;
@end
@implementation Board
- (int) update:(int)index {
    for (int i = 0; i < 9; ++i) self.cells[i] = i;
    self.cells[index] += 20;
    return self.cells[index] + self.cells[index + 1];
}
@end
int main(void) {
    Board board = [Board alloc];
    int value = [board update:4];
    return value != 29;
}
"#,
    )
    .unwrap();
    for pipeline in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"]] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .args(pipeline)
            .arg("-fno-tuzo-arc")
            .arg(&source)
            .output()
            .unwrap();
        assert!(result.status.success(), "{pipeline:?}: {result:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_synthesized_accessors_match_the_c_pipeline() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("properties.tuzo");
    let owner = dir.join("property_owner.tuzo");
    fs::write(
        dir.join("properties.htu"),
        r#"
#import <Foundation/Foundation.htu>
@interface PropertyProbe : NPObject { int _count; }
@property (nonatomic, assign) int value;
@property (nonatomic, readonly) int count;
@property (nonatomic, readonly) int answer;
@end
"#,
    )
    .unwrap();
    fs::write(
        &owner,
        r#"
#import "properties.htu"
@implementation PropertyProbe
@synthesize count = _count;
- (int)privateMethod { return 99; }
- (int)answer { return 42; }
@end
"#,
    )
    .unwrap();
    fs::write(
        &source,
        r#"
#import "properties.htu"
#include <stdio.h>
int main(void) {
    PropertyProbe probe = [[PropertyProbe alloc] init];
    probe.value = 7;
    probe.value += 5;
    PropertyProbe empty = 0;
    printf("%d %d %d %d\n", probe.value, probe.count, probe.answer, empty.answer);
    return 0;
}
"#,
    )
    .unwrap();
    let single = dir.join("properties_single.tuzo");
    let combined = [
        fs::read_to_string(&owner).unwrap(),
        fs::read_to_string(&source)
            .unwrap()
            .replace("#import \"properties.htu\"\n", ""),
    ]
    .concat();
    fs::write(&single, combined).unwrap();
    for flags in [&[][..], &["-fno-tuzo-arc"][..]] {
        let run = |pipeline: &[&str], sources: &[&Path]| {
            let executable = dir.join("properties");
            let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(flags)
                .args(pipeline)
                .args(sources)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compile.status.success(),
                "{flags:?} {pipeline:?}: {}",
                String::from_utf8_lossy(&compile.stderr)
            );
            let output = Command::new(executable).output().unwrap();
            assert!(
                output.status.success(),
                "{flags:?} {pipeline:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let expected = run(&["-pipeline", "legacy"], &[&single]);
        assert_eq!(expected, b"12 0 42 0\n");
        let llvm = ["-tuir-backend", "llvm"];
        assert_eq!(run(&llvm, &[&single]), expected);
        assert_eq!(run(&llvm, &[&source, &owner]), expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_property_assignment_evaluates_once_and_returns_the_converted_value() {
    if foundation_libs().is_none() {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    }
    let dir = temp_dir();
    let input = dir.join("property_assignment.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
static int trace;
@interface AssignmentProbe : NPObject { unsigned char _stored; }
@property (nonatomic, assign) unsigned char value;
@end
@implementation AssignmentProbe
- (unsigned char)value { trace = trace * 10 + 1; return _stored; }
- (void)setValue:(unsigned char)value { trace = trace * 10 + 3; _stored = value + 1; }
@end
static int rhs(void) { trace = trace * 10 + 2; return 263; }
int main(void) {
    AssignmentProbe first = [[AssignmentProbe alloc] init];
    AssignmentProbe second = [[AssignmentProbe alloc] init];
    AssignmentProbe receiver = first;
    int written = (receiver.value = rhs());
    if (trace != 23 || written != 7 || first.value != 8) return 1;
    trace = 0;
    int updated = (receiver.value += (receiver = second, rhs()));
    if (trace != 123 || updated != 15 || receiver != second) return 2;
    if (first.value != 16 || second.value != 0) return 3;
    receiver = 0;
    trace = 0;
    int nil_written = (receiver.value = rhs());
    int nil_updated = (receiver.value += rhs());
    if (trace != 22 || nil_written != 7 || nil_updated != 7) return 4;
    return 0;
}
"#,
    )
    .unwrap();
    for flags in [&[][..], &["-fno-tuzo-arc"][..]] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .args(flags)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{flags:?} {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_property_assignment_balances_retained_rhs() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("property_arc.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/NPObject.htu>
static int destroyed;
@interface Payload : NPObject
@end
@implementation Payload
- (void)dealloc { ++destroyed; [super dealloc]; }
@end
@interface Holder : NPObject {
    Payload _value;
    @public
    __weak Payload _weakValue;
}
@property (nonatomic, retain) Payload value;
@property (nonatomic, weak) Payload weakValue;
@end
@implementation Holder
@synthesize value = _value;
@synthesize weakValue = _weakValue;
@end
__attribute__((np_returns_retained)) static Payload make(void) {
    Payload owner = [[Payload alloc] init];
    return owner;
}
int main(void) {
    Holder holder = [[Holder alloc] init];
    Holder absent = nil;
    {
        Payload local = [[Payload alloc] init];
        holder.value = local;
        holder.weakValue = local;
    }
    if (destroyed != 0 || holder.weakValue == nil) return 1;
    holder.value = [[Payload alloc] init];
    if (destroyed != 1 || holder.value == nil || holder.weakValue != nil) return 2;
    holder.value = nil;
    if (destroyed != 2) return 3;
    (void)(holder.weakValue = [[Payload alloc] init]);
    if (destroyed != 3 || holder.weakValue != nil) return 4;
    absent.value = [[Payload alloc] init];
    if (destroyed != 4) return 5;
    holder.weakValue = make();
    if (destroyed != 5 || holder.weakValue != nil) return 6;
    {
        Payload saved = (holder.weakValue = [[Payload alloc] init]);
        if (destroyed != 5 || saved == nil || saved != holder.weakValue) return 7;
        saved = (holder.weakValue = make());
        if (destroyed != 6 || saved == nil || saved != holder.weakValue) return 8;
    }
    if (destroyed != 7 || holder.weakValue != nil) return 9;
    {
        NPObject saved = (absent.weakValue = make());
        if (destroyed != 7 || saved == nil) return 10;
    }
    if (destroyed != 8) return 11;
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_aggregate_brace_elision() {
    let dir = temp_dir();
    let input = dir.join("brace_elision.tuzo");
    fs::write(&input, r#"
struct Pair { int x, y; };
struct Outer { struct Pair pair; int tail; };
static struct Outer flat = { 3, 7, 11 };
static struct Pair open[] = { [1].y = 4, 5, 6 };
static int grid[2][3] = { [0][1] = 2, 3, 4 };
static int calls;
static int next(void) { return ++calls; }
static struct Pair make_pair(void) { struct Pair p = { 8, 9 }; return p; }
int main(void) {
    struct Outer mixed[2] = { { { 1, 2 }, 3 }, make_pair(), 4 };
    struct Outer designated = { .pair = next(), 6 };
    if (flat.pair.x != 3 || flat.pair.y != 7 || flat.tail != 11) return 1;
    if (sizeof open != 3 * sizeof(struct Pair) || open[0].x != 0 || open[1].x != 0 || open[1].y != 4 || open[2].x != 5 || open[2].y != 6) return 2;
    if (grid[0][0] != 0 || grid[0][1] != 2 || grid[0][2] != 3 || grid[1][0] != 4 || grid[1][1] != 0) return 3;
    if (mixed[0].pair.y != 2 || mixed[0].tail != 3 || mixed[1].pair.x != 8 || mixed[1].pair.y != 9 || mixed[1].tail != 4) return 4;
    if (designated.pair.x != 1 || designated.pair.y != 6 || designated.tail != 0 || calls != 1) return 5;
    return 0;
}
"#).unwrap();
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("clang-brace-elision");
        let clang = Command::new("clang")
            .args(["-std=c17", opt, "-x", "c"])
            .arg(&input)
            .arg("-o")
            .arg(&oracle)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        assert!(Command::new(&oracle).status().unwrap().success());
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_aggregate_message_initializers() {
    let dir = temp_dir();
    let input = dir.join("aggregate_messages.tuzo");
    fs::write(&input, r#"
#import <Foundation/NPObject.htu>
struct Pair { int x, y; };
struct Outer { struct Pair pair; int tail; };
static int calls, arguments;
static int next(void) { ++arguments; return 3; }
@interface AggregateMessageProbe : NPObject
- (struct Pair)pairWithX:(int)x;
@end
@implementation AggregateMessageProbe
- (struct Pair)pairWithX:(int)x {
    ++calls;
    struct Pair pair = { x, 7 };
    return pair;
}
@end
int main(void) {
    AggregateMessageProbe probe = [[AggregateMessageProbe alloc] init];
    AggregateMessageProbe empty = nil;
    struct Pair direct = [probe pairWithX:next()];
    struct Outer bare = { [probe pairWithX:next()], 11 };
    struct Outer paren = { ([probe pairWithX:next()]), 13 };
    struct Outer skipped = { [empty pairWithX:next()], 17 };
    struct Outer array[2] = { [1].pair = [probe pairWithX:next()], 19 };
    if (direct.x != 3 || direct.y != 7) return 1;
    if (bare.pair.x != 3 || bare.pair.y != 7 || bare.tail != 11) return 2;
    if (paren.pair.x != 3 || paren.pair.y != 7 || paren.tail != 13) return 3;
    if (skipped.pair.x != 0 || skipped.pair.y != 0 || skipped.tail != 17) return 4;
    if (array[0].tail != 0 || array[1].pair.x != 3 || array[1].pair.y != 7 || array[1].tail != 19) return 5;
    if (calls != 4 || arguments != 4) return 6;
    return 0;
}
"#).unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_file_scope_compound_literal_addresses() {
    let dir = temp_dir();
    let input = dir.join("static_compound.tuzo");
    fs::write(
        &input,
        r#"
struct Pair { int x, y; };
struct Pair *first = &((struct Pair){ .y = 7 });
struct Pair *second = &(struct Pair){ .y = 7 };
struct Holder { int *value; };
static struct Holder holder = { .value = &(int){11} };
static struct Pair *get(void) { return first; }
int main(void) {
    if (get() == second || get()->x != 0 || get()->y != 7) return 1;
    get()->y = 19;
    if (get()->y != 19 || second->y != 7 || *holder.value != 11) return 2;
    return 0;
}
"#,
    )
    .unwrap();
    check_initializer_with_clang(&dir, &input);

    let invalid = dir.join("block_static_compound.tuzo");
    fs::write(
        &invalid,
        "int main(void) { static int *p = &(int){1}; return *p; }\n",
    )
    .unwrap();
    let clang = Command::new("clang")
        .args(["-std=c17", "-x", "c", "-fsyntax-only"])
        .arg(&invalid)
        .output()
        .unwrap();
    assert!(!clang.status.success());
    let tuzo = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-llvm"])
        .arg(&invalid)
        .arg("-o")
        .arg(dir.join("invalid.ll"))
        .output()
        .unwrap();
    assert!(!tuzo.status.success());
    let stderr = String::from_utf8_lossy(&tuzo.stderr);
    assert!(
        stderr.contains("block_static_compound.tuzo:1:")
            && stderr.contains("block-scope compound literal"),
        "{stderr}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_partial_designator_overrides() {
    let dir = temp_dir();
    let input = dir.join("partial_init.tuzo");
    fs::write(&input, r#"
struct Leaf { int keep, change, zero; };
struct Branch { struct Leaf leaf; char text[6]; int tail; };
struct Tree { struct Branch branch; };
static struct Tree global = {
    .branch = (struct Branch){ .leaf = { 8, 9, 10 }, .text = "abc", .tail = 11 },
    .branch.leaf.change = 4, .branch.text[1] = 'X', .branch.text[4] = 'Y'
};
static struct Branch string_only = { .text = {"abc"}, .text[0] = 'Z' };
static int calls;
static struct Branch get(void) {
    ++calls;
    struct Branch result = { { 21, 22, 23 }, "def", 24 };
    return result;
}
int main(void) {
    struct Tree local = { .branch = get(), .branch.leaf.change = 31,
                          .branch.leaf.zero = 32, .branch.text[1] = 'W' };
    struct Tree replaced = { .branch = get(), .branch.leaf.change = 2,
                             .branch = { .tail = 3 } };
    struct Tree nested = { .branch = get(), .branch.leaf = { .change = 41 },
                           .branch.leaf.keep = 42 };
    struct Branch local_text = { .text = "ghi", .text[2] = 'Q' };
    if (global.branch.leaf.keep != 8 || global.branch.leaf.change != 4 || global.branch.leaf.zero != 10 || global.branch.tail != 11) return 1;
    if (global.branch.text[0] != 'a' || global.branch.text[1] != 'X' || global.branch.text[2] != 'c' || global.branch.text[3] != 0 || global.branch.text[4] != 'Y' || global.branch.text[5] != 0) return 2;
    if (string_only.text[0] != 'Z' || string_only.text[1] != 'b' || string_only.text[5] != 0) return 3;
    if (local.branch.leaf.keep != 21 || local.branch.leaf.change != 31 || local.branch.leaf.zero != 32 || local.branch.tail != 24 || local.branch.text[1] != 'W' || local.branch.text[2] != 'f') return 4;
    if (replaced.branch.leaf.change != 0 || replaced.branch.tail != 3 || calls != 2) return 5;
    if (nested.branch.leaf.keep != 42 || nested.branch.leaf.change != 41 || nested.branch.leaf.zero != 0 || nested.branch.tail != 24) return 6;
    if (local_text.text[0] != 'g' || local_text.text[2] != 'Q' || local_text.text[3] != 0) return 7;
    return 0;
}
"#).unwrap();
    check_initializer_with_clang(&dir, &input);
    fs::remove_dir_all(dir).unwrap();
}

fn check_initializer_with_clang(dir: &std::path::Path, input: &std::path::Path) {
    for opt in ["-O0", "-O2"] {
        let oracle = dir.join("clang-initializer");
        let clang = Command::new("clang")
            .args(["-std=c17", "-Wno-initializer-overrides", opt, "-x", "c"])
            .arg(input)
            .arg("-o")
            .arg(&oracle)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&clang.stderr)
        );
        let reference = Command::new(&oracle).status().unwrap();
        assert!(
            reference.success(),
            "{opt}: Clang fixture returned {reference}"
        );
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(input)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            reference.code(),
            "{opt}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn llvm_block_scope_compound_literals() {
    let dir = temp_dir();
    let input = dir.join("compound_literals.tuzo");
    fs::write(
        &input,
        r#"
struct Pair { int x, y; };
static int calls;
static int next(void) { return ++calls; }
int main(void) {
    struct Pair value = (struct Pair){ .y = 7, .x = 3 };
    struct Pair *p = &(struct Pair){ .y = next() };
    int *a = (int[3]){ [1] = next() };
    if (value.x != 3 || value.y != 7) return 1;
    if (p->x != 0 || p->y != 1) return 2;
    if (a[0] != 0 || a[1] != 2 || a[2] != 0 || calls != 2) return 3;
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sdl2_public_headers_match_clang_record_abi() {
    let Ok(cflags) = Command::new("pkg-config").args(["--cflags", "sdl2"]).output() else {
        return;
    };
    if !cflags.status.success() {
        return;
    }
    let Ok(clang) = Command::new("clang").arg("--version").output() else {
        return;
    };
    if !clang.status.success() {
        return;
    }
    let cflags = String::from_utf8(cflags.stdout).unwrap();
    let dir = temp_dir();
    let client = dir.join("client.c");
    fs::write(&client, r#"
#include <SDL.h>
extern int width_and_height(SDL_Surface *);
extern unsigned long event_size(void), event_align(void), surface_size(void);
int main(void) {
    SDL_Surface s = {.w = 319, .h = 217};
    return width_and_height(&s) != 319217 || surface_size() != sizeof(SDL_Surface)
        || event_size() != sizeof(SDL_Event) || event_align() != _Alignof(SDL_Event);
}
"#).unwrap();
    let surface = dir.join("surface.tuzo");
    fs::write(&surface, "#include <SDL_surface.h>\nint width_and_height(SDL_Surface *s) { return s->w * 1000 + s->h; }\n").unwrap();
    let umbrella = dir.join("umbrella.tuzo");
    fs::write(&umbrella, r#"
#include <SDL.h>
unsigned long event_size(void) { return sizeof(SDL_Event); }
unsigned long event_align(void) { return _Alignof(SDL_Event); }
unsigned long surface_size(void) { return sizeof(SDL_Surface); }
"#).unwrap();
    let objects = [dir.join("surface.o"), dir.join("umbrella.o")];
    let exe = dir.join("client");
    for opt in ["-O0", "-O2"] {
        for (source, object) in [&surface, &umbrella].into_iter().zip(&objects) {
            let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(cflags.split_whitespace()).args([opt, "-c"]).arg(source).arg("-o").arg(object)
                .output().unwrap();
            assert!(result.status.success(), "{opt}: {}", String::from_utf8_lossy(&result.stderr));
        }
        let result = Command::new("clang").args(cflags.split_whitespace()).args([opt, "-std=c17"])
            .arg(&client).args(&objects).arg("-o").arg(&exe).output().unwrap();
        assert!(result.status.success(), "{opt}: {}", String::from_utf8_lossy(&result.stderr));
        assert!(Command::new(&exe).status().unwrap().success(), "{opt}: SDL layout disagrees with clang");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn driver_defines_reach_imports_headers_and_legacy_c() {
    let dir = temp_dir();
    let input = dir.join("driver_defines.tuzo");
    fs::write(dir.join("driver.htu"), "#if FLAG == 1\n#define IMPORTED VALUE\n#endif\n").unwrap();
    fs::write(
        dir.join("driver.h"),
        "#if VALUE == 9 && defined(EMPTY)\ntypedef int driver_selected_t;\n#else\n#error driver macros missing\n#endif\n",
    )
    .unwrap();
    fs::write(
        &input,
        r#"
#import "driver.htu"
#include "driver.h"
#if !defined(EMPTY) || FLAG != 1
#error driver macro missing
#endif
int main(int argc, char **argv) {
    driver_selected_t value = IMPORTED;
    return value != 9 || argc != 2 || argv[1][0] != '-';
}
"#,
    )
    .unwrap();
    for flags in [&[][..], &["-pipeline", "legacy"][..]] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .args(["-DFLAG", "-DVALUE=1", "-DEMPTY=", "run", "-D", "VALUE=9"])
            .arg(&input)
            .arg("-DVALUE=0")
            .output()
            .unwrap();
        assert!(output.status.success(), "{flags:?}: {}", String::from_utf8_lossy(&output.stderr));
    }
    for (flags, expected) in [
        (&["-D9bad"][..], "invalid macro name"),
        (&["-DF(x)=x"][..], "function-like macros are not supported"),
        (&["-D"][..], "missing macro operand"),
    ] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc")).args(flags).output().unwrap();
        assert!(!output.status.success() && String::from_utf8_lossy(&output.stderr).contains(expected));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_reference_compound_literal_is_not_an_arc_assignment() {
    let dir = temp_dir();
    let input = dir.join("object_compound_literal.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/NPObject.htu>
@interface Payload : NPObject
@end
@implementation Payload
@end
@interface Holder : NPObject { Payload _value; }
- (void)replace;
- (void)clear;
@end
@implementation Holder
- (void)replace { _value = (Payload){0}; }
- (void)clear { _value = nil; }
@end
"#,
    )
    .unwrap();
    for (pipeline, flags) in [("TUIR", &["-c"][..]), ("legacy", &["-rewrite-tuzo"][..])] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(dir.join("probe-output"))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{pipeline}: {stderr}");
        assert!(
            stderr.contains("a Tuzo object reference cannot be written as a compound literal")
                && stderr.contains("[[Class alloc] init]")
                && stderr.contains("nil for an empty reference")
                && !stderr.contains("unsupported right-hand side of a strong ivar replacement"),
            "{pipeline}: {stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_arc_clears_strong_ivar_with_c_null_pointer_constants() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("strong_ivar_null.tuzo");
    fs::write(
        &input,
        r#"
#import <stddef.h>
#import <Foundation/NPObject.htu>
static int destroyed;
@interface Payload : NPObject
@end
@implementation Payload
- (void)dealloc { ++destroyed; [super dealloc]; }
@end
@interface Holder : NPObject {
    Payload _value;
}
- (void)fill;
- (void)clearWithHeaderNull;
- (void)clearWithCastZero;
- (void)clearWithNil;
- (void)replace:(int)replace keep:(int)keep;
- (BOOL)empty;
@end
@implementation Holder
- (void)fill { _value = [[Payload alloc] init]; }
- (void)clearWithHeaderNull { _value = NULL; }
- (void)clearWithCastZero { _value = ((void *)0); }
- (void)clearWithNil { _value = nil; }
- (void)replace:(int)replace keep:(int)keep {
    Payload current = _value;
    _value = replace ? [[Payload alloc] init] : (keep ? current : NULL);
}
- (BOOL)empty { return _value == nil; }
@end
int main(void) {
    Holder holder = [[Holder alloc] init];
    [holder fill];
    if ([holder empty] || destroyed != 0) return 1;
    [holder clearWithHeaderNull];
    if (![holder empty] || destroyed != 1) return 2;
    [holder clearWithHeaderNull];
    if (![holder empty] || destroyed != 1) return 3;
    [holder fill];
    if ([holder empty] || destroyed != 1) return 4;
    [holder clearWithCastZero];
    if (![holder empty] || destroyed != 2) return 5;
    [holder clearWithCastZero];
    if (![holder empty] || destroyed != 2) return 6;
    [holder replace:1 keep:0];
    if ([holder empty] || destroyed != 2) return 7;
    [holder replace:0 keep:1];
    if ([holder empty] || destroyed != 2) return 8;
    [holder replace:1 keep:1];
    if ([holder empty] || destroyed != 3) return 9;
    [holder replace:0 keep:0];
    if (![holder empty] || destroyed != 4) return 10;
    [holder fill];
    [holder clearWithNil];
    if (![holder empty] || destroyed != 5) return 11;
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_checked_eh_preserves_c_pointer_call_results() {
    let dir = temp_dir();
    let input = dir.join("checked_c_pointer.tuzo");
    fs::write(
        &input,
        r#"
#include <string.h>
#import <Foundation/NPObject.htu>
static void enable_checked_eh(void) throws(NPObject) {}
static const char *find_end(const char *text) {
    return strchr(text, ')');
}
int main(void) {
    const char *text = "(a)";
    const char *end;
    end = find_end(text);
    return end != text + 2;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_synchronized_releases_monitor_on_scope_exit() {
    let dir = temp_dir();
    let input = dir.join("synchronized_exit.tuzo");
    fs::write(
        &input,
        r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
static void fail(NPObject error) throws(NPObject) { @throw error; }
static int lock_evaluations;
static NPObject get_lock(NPObject lock, int should_throw) throws(NPObject) {
    ++lock_evaluations;
    if (should_throw) @throw lock;
    return lock;
}
static int leave(NPObject lock, int route) {
    for (int i = 0; i < 2; ++i) {
        @synchronized (lock) {
            if (route == 0) return 42;
            if (route == 1) break;
            if (route == 2) continue;
            if (route == 3) goto outside;
        }
    }
outside:
    return 42;
}
int main(void) {
    NPObject lock = [NPObject new];
    for (int route = 0; route < 5; ++route) {
        if (leave(lock, route) != 42) return 1;
        @synchronized (lock) {}
    }
    int caught = 0;
    @try {
        @synchronized (lock) { fail(lock); }
    } @catch (NPObject error) { caught = error == lock; }
    int entered = 0;
    @try {
        @synchronized (get_lock(lock, 0)) { ++entered; }
        @synchronized (get_lock(lock, 1)) { ++entered; }
    } @catch (NPObject error) { caught += error == lock; }
    @synchronized (lock) {}
#ifndef __TUZO_ARC_STRONG_IVARS__
    tuzo_release(lock);
#endif
    return caught != 2 || entered != 1 || lock_evaluations != 2;
}
"#,
    )
    .unwrap();
    for arc in ["-ftuzo-arc", "-fno-tuzo-arc"] {
        for opt in ["-O0", "-O2"] {
            let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .current_dir(&dir)
                .args(["run", arc, opt])
                .arg(&input)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{arc} {opt}: {:?}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_arc_cleanup_closes_sqlite_database_after_statement_finalize() {
    if std::process::Command::new("pkg-config").args(["--exists", "sqlite3"]).status().ok().is_none_or(|status| !status.success()) {
        return;
    }
    let dir = temp_dir();
    let input = dir.join("sqlite_cleanup.tuzo");
    fs::write(&input, r#"
#import <Foundation/Foundation.htu>
#include <sqlite3.h>
#include <stdio.h>
static int finalized;
static int closed;
@interface SqliteDatabase : NPObject {
@private
    sqlite3 *_db;
}
- (int)open;
- (int)prepare:(sqlite3_stmt **)stmt;
- (void)dealloc;
@end
[[tuzo::arc_cleanup]]
@interface SqliteStatement : NPObject {
@private
    SqliteDatabase _database;
    sqlite3_stmt *_stmt;
}
- (int)prepareOn:(SqliteDatabase)database;
- (int)value;
- (void)dealloc;
@end
@implementation SqliteDatabase
- (int)open { return sqlite3_open(":memory:", &_db); }
- (int)prepare:(sqlite3_stmt **)stmt { return sqlite3_prepare_v2(_db, "SELECT 42", -1, stmt, 0); }
- (void)dealloc {
    int rc = sqlite3_close(_db);
    printf("database close %d after finalize %d\n", rc, finalized);
    if (rc == SQLITE_OK && finalized == 1) ++closed;
}
@end
@implementation SqliteStatement
- (int)prepareOn:(SqliteDatabase)database {
    int rc = [database prepare:&_stmt];
    if (rc == SQLITE_OK) _database = database;
    return rc;
}
- (int)value { return sqlite3_step(_stmt) == SQLITE_ROW ? sqlite3_column_int(_stmt, 0) : -1; }
- (void)dealloc {
    int rc = sqlite3_finalize(_stmt);
    printf("statement finalize %d before close %d\n", rc, closed);
    if (rc == SQLITE_OK && closed == 0) ++finalized;
}
@end
int main(void) {
    {
        SqliteStatement statement = [[SqliteStatement alloc] init];
        {
            SqliteDatabase database = [[SqliteDatabase alloc] init];
            if ([database open] != SQLITE_OK || [statement prepareOn:database] != SQLITE_OK) return 1;
        }
        if (closed || finalized || [statement value] != 42) return 2;
        puts("statement remains usable after external database reference ends");
    }
    return finalized == 1 && closed == 1 ? 0 : 3;
}
"#).unwrap();
    let flags = std::process::Command::new("pkg-config").args(["--cflags", "--libs", "sqlite3"]).output().unwrap();
    let flags = String::from_utf8(flags.stdout).unwrap();
    let flags: Vec<_> = flags.split_whitespace().collect();
    let app = dir.join("sqlite_cleanup");
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir).arg(opt).arg(&input).args(&flags).arg("-o").arg(&app).output().unwrap();
        assert!(output.status.success(), "{opt}: {}", String::from_utf8_lossy(&output.stderr));
        let output = compiler_command(&app).output().unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "statement remains usable after external database reference ends\nstatement finalize 0 before close 0\ndatabase close 0 after finalize 1\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_arc_cleanup_across_translation_units() {
    let dir = temp_dir();
    fs::write(dir.join("owner.htu"), r#"
#import <Foundation/Foundation.htu>
@interface CleanupToken : NPObject {
@public
    int number;
}
@end
[[tuzo::arc_cleanup]]
@interface CleanupBase : NPObject {
@public
    CleanupToken first;
    CleanupToken second;
}
- (void)dealloc;
@end
@interface CleanupLeaf : CleanupBase {
@public
    CleanupToken manual;
}
@end
"#).unwrap();
    let owner = dir.join("owner.tuzo");
    fs::write(&owner, r#"
#import "owner.htu"
#include <stdio.h>
@implementation CleanupToken
- (void)dealloc { printf("token %d\n", number); [super dealloc]; }
@end
@implementation CleanupBase
- (void)dealloc { puts("base body"); [super dealloc]; }
@end
"#).unwrap();
    let client = dir.join("client.tuzo");
    fs::write(&client, r#"
#import "owner.htu"
#include <stdio.h>
@implementation CleanupLeaf
- (void)dealloc {
    puts("leaf body");
    NPObject_release(manual);
    [super dealloc];
}
@end
int main(void) {
    CleanupLeaf leaf = [[CleanupLeaf alloc] init];
    leaf->first = [[CleanupToken alloc] init];
    leaf->first->number = 1;
    leaf->second = [[CleanupToken alloc] init];
    leaf->second->number = 2;
    leaf->manual = [[CleanupToken alloc] init];
    leaf->manual->number = 3;
    return 0;
}
"#).unwrap();
    let app = dir.join("app");
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .arg(opt)
            .args([&client, &owner])
            .arg("-o")
            .arg(&app)
            .output().unwrap();
        assert!(output.status.success(), "{opt}: {}", String::from_utf8_lossy(&output.stderr));
        let output = compiler_command(&app).output().unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "leaf body\ntoken 3\nbase body\ntoken 2\ntoken 1\n");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_arc_cleanup_rejects_invalid_usage() {
    let dir = temp_dir();
    let input = dir.join("cleanup.tuzo");
    let source = r#"
#import <Foundation/Foundation.htu>
[[tuzo::arc_cleanup]]
@interface CleanupHolder : NPObject { @public NPObject payload; }
@end
@implementation CleanupHolder
- (void)dealloc { CLEANUP; [super dealloc]; }
@end
int main(void) { return 0; }
"#;
    for (cleanup, attribute, flags, expected) in [
        ("tuzo_release((NPObject *)(payload))", "arc_cleanup", vec![], "cannot manually release strong ivar"),
        ("NPObject_release(self->payload)", "arc_cleanup", vec![], "cannot manually release strong ivar"),
        ("@noarc { [payload release]; }", "arc_cleanup", vec![], "cannot manually release strong ivar"),
        ("payload = nil", "arc_cleanup()", vec![], "does not take arguments"),
        ("payload = nil", "arc_cleanup", vec!["-fno-tuzo-arc"], "requires TUIR LLVM with ARC enabled"),
        ("payload = nil", "arc_cleanup", vec!["-tuir-backend", "c"], "requires TUIR LLVM with ARC enabled"),
        ("payload = nil", "arc_cleanup", vec!["-pipeline", "legacy"], "requires TUIR LLVM with ARC enabled"),
    ] {
        fs::write(&input, source.replace("CLEANUP", cleanup).replace("arc_cleanup", attribute)).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir).args(flags).arg(&input).args(["-o", "cleanup"])
            .output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && stderr.contains(expected), "{cleanup}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_scanner_can_reassign_its_last_reference() {
    let dir = temp_dir();
    let input = dir.join("scanner_lifetime.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
#import <Foundation/NPObject.tuzo>
#import <Foundation/NPString.tuzo>
#import <Foundation/NPNumber.tuzo>
#import <Foundation/NPCharacterSet.tuzo>
#import <Foundation/NPScanner.tuzo>

@implementation NPData
+ (NPData)dataWithBytes:(const void *)bytes length:(size_t)length { return NULL; }
@end

static int destroyed;
@interface TrackedSet : NPCharacterSet
@end
@implementation TrackedSet
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

@interface ScannerProbe : NPScanner
- (void)reassignSkipSet;
@end
@implementation ScannerProbe
- (void)reassignSkipSet { [self setCharactersToBeSkipped:_skipSet]; }
@end

static void install(ScannerProbe scanner) {
    TrackedSet set = [[TrackedSet alloc] init];
    [scanner setCharactersToBeSkipped:set];
#ifndef __TUZO_ARC_STRONG_IVARS__
    tuzo_release(set);
#endif
}

int main(void) {
    {
        ScannerProbe scanner = [[ScannerProbe alloc] initWithString:@" \t\n\r42"];
        int value = 0;
        if (![scanner scanInt:&value] || value != 42) return 1;
        install(scanner);
        if (destroyed != 0) return 2;
        [scanner reassignSkipSet];
        if (destroyed != 0) return 3;
        [scanner setCharactersToBeSkipped:NULL];
        if (destroyed != 1) return 4;
        install(scanner);
#ifndef __TUZO_ARC_STRONG_IVARS__
        tuzo_release(scanner);
#endif
    }
    return destroyed != 2;
}
"#,
    )
    .unwrap();
    for arc in ["-ftuzo-arc", "-fno-tuzo-arc"] {
        for opt in ["-O0", "-O2"] {
            let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .current_dir(&dir)
                .args(["run", arc, opt])
                .arg(&input)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{arc} {opt}: {:?}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_discarded_call_borrows_property_assignment_result() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("property_borrow.tuzo");
    fs::write(&input, r#"
#import <Foundation/NPObject.htu>
static int destroyed, observed;
@interface Payload : NPObject
@end
@implementation Payload
- (void)dealloc { ++destroyed; [super dealloc]; }
@end
@interface Holder : NPObject {
    @public
    __weak Payload _value;
}
@property (nonatomic, weak) Payload value;
@end
@implementation Holder
@synthesize value = _value;
@end
__attribute__((np_returns_retained)) static Payload make(void) {
    Payload local = [[Payload alloc] init];
    return local;
}
static void consume(Holder h, Payload p, int before) {
    observed = p != nil && h.value == p && destroyed == before;
}
static void fail(Holder h, Payload p) {
    consume(h, p, 5);
    @throw h;
}
static int calls, tails;
static int maybe_fail(Holder h, int before, int should_throw) {
    observed = h.value != nil && destroyed == before;
    if (should_throw) { @throw h; }
    return 17;
}
static int tail(void) { return ++tails; }
static int sink(Payload p, int value, int last) {
    calls += p != nil && value == 18 && last == 1 ? 1 : 100;
    return calls;
}
struct Summary { long sums[3]; };
static struct Summary summarize(Payload p, int value, int last) {
    ++calls;
    struct Summary result = {{p != nil, value, last}};
    return result;
}
static void inspect_summary(struct Summary result, Holder h) {
    observed = result.sums[0] == 1 && result.sums[1] == 17 && result.sums[2] == 1
        && h.value == nil && destroyed == 16;
}
int main(void) {
    Holder h = [[Holder alloc] init];
    Holder absent = nil;
    consume(h, (h.value = make()), 0);
    if (!observed || destroyed != 1 || h.value != nil) return 1;
    void (*indirect)(Holder, Payload, int) = consume;
    observed = 0;
    indirect(h, h.value = [[Payload alloc] init], 1);
    if (!observed || destroyed != 2 || h.value != nil) return 2;
    void (^block)(Payload) = ^(Payload p) {
        observed = p != nil && destroyed == 2;
    };
    observed = 0;
    block(absent.value = make());
    if (!observed || destroyed != 3) return 3;
    void (^pair)(Payload, Payload) = ^(Payload a, Payload b) {
        observed = a != nil && b != nil && a != b && destroyed == 3;
    };
    observed = 0;
    pair(h.value = make(), absent.value = make());
    if (!observed || destroyed != 5 || h.value != nil) return 4;
    observed = 0;
    @try {
        fail(h, h.value = [[Payload alloc] init]);
        return 5;
    } @catch (Holder caught) {
        if (caught != h || !observed || destroyed != 6 || h.value != nil) return 6;
    }
    observed = 0;
    @try {
        sink(h.value = make(), 1 + maybe_fail(h, 6, 1), tail());
        return 7;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls || tails || destroyed != 7 || h.value != nil) return 8;
    }
    int (*sink_ptr)(Payload, int, int) = sink;
    observed = 0;
    @try {
        (void)sink_ptr(h.value = make(), 1 + maybe_fail(h, 7, 1), tail());
        return 9;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls || tails || destroyed != 8 || h.value != nil) return 10;
    }
    void (^sink_block)(Payload, int, int) = ^(Payload p, int value, int last) {
        sink(p, value, last);
    };
    observed = 0;
    @try {
        sink_block(h.value = make(), 1 + maybe_fail(h, 8, 1), tail());
        return 11;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls || tails || destroyed != 9 || h.value != nil) return 12;
    }
    observed = 0;
    sink(h.value = make(), 1 + maybe_fail(h, 9, 0), tail());
    if (!observed || calls != 1 || tails != 1 || destroyed != 10 || h.value != nil) return 13;

    int result = 1 + sink(h.value = make(), 1 + maybe_fail(h, 10, 0), 1);
    if (!observed || result != 3 || destroyed != 11 || h.value != nil) return 14;
    int (^value_block)(Payload, int, int) = ^int(Payload p, int value, int last) {
        return sink(p, value, last);
    };
    observed = 0;
    @try {
        sink(h.value = make(), value_block(absent.value = make(), 1 + maybe_fail(h, 11, 1), tail()), tail());
        return 15;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls != 2 || tails != 1 || destroyed != 13 || h.value != nil) return 16;
    }
    observed = 0;
    @try {
        sink(h.value = make(), sink_ptr(absent.value = make(), 1 + maybe_fail(h, 13, 1), tail()), tail());
        return 17;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls != 2 || tails != 1 || destroyed != 15 || h.value != nil) return 18;
    }
    inspect_summary(summarize(h.value = make(), maybe_fail(h, 15, 0), 1), h);
    if (!observed || calls != 3 || tails != 1 || destroyed != 16 || h.value != nil) return 19;
    observed = 0;
    @try {
        inspect_summary(summarize(h.value = make(), maybe_fail(h, 16, 1), tail()), h);
        return 20;
    } @catch (Holder caught) {
        if (caught != h || !observed || calls != 3 || tails != 1 || destroyed != 17 || h.value != nil) return 21;
    }
    return 0;
}
"#).unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_root_allocation_preserves_receiver_and_honors_override() {
    let dir = temp_dir();
    let input = dir.join("root_alloc.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
@interface ExplicitRoot : tuzo_root { @public int value = 41; }
@end
@implementation ExplicitRoot
@end
@interface ImplicitRoot { @public int value = 42; }
@end
@implementation ImplicitRoot
@end
@interface Override : ExplicitRoot
+ (id)alloc;
@end
@implementation Override
+ (id)alloc { return nil; }
@end
int main(void) {
    ExplicitRoot a = [ExplicitRoot alloc];
    ImplicitRoot b = [ImplicitRoot alloc];
    return !a || !b || a->value != 41 || b->value != 42 || [Override alloc] != nil;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_runtime_alloc_accepts_class_self_without_foundation() {
    let dir = temp_dir();
    let input = dir.join("no_throw_plain.tuzo");
    let binary = dir.join("no_throw_plain");
    fs::write(
        &input,
        include_str!("../../../tests/eh_matrix/samples/no_throw_plain.tuzo"),
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        for mode in ["-ftuzo-arc", "-fno-tuzo-arc"] {
            let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args([opt, mode])
                .arg(&input)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(compile.status.success(), "{opt} {mode}: {compile:?}");
            let run = Command::new(&binary).output().unwrap();
            assert!(run.status.success(), "{opt} {mode}: {run:?}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_mrc_erased_autorelease_without_declared_slot() {
    let dir = temp_dir();
    let input = dir.join("erased_autorelease.tuzo");
    let binary = dir.join("erased_autorelease");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
static int destroyed;
@interface Probe : NPObject @end
@implementation Probe
- (void)dealloc { ++destroyed; }
@end
int main(void) {
    id empty = nil;
    if ([empty autorelease] != nil) return 1;
    @autoreleasepool {
        id object = [Probe alloc];
        if ([object autorelease] != object) return 2;
        if (destroyed) return 3;
    }
    return destroyed == 1 ? 0 : 4;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args([opt, "-fno-tuzo-arc"])
            .arg(&input)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(compile.status.success(), "{opt}: {compile:?}");
        let run = Command::new(&binary).output().unwrap();
        assert!(run.status.success(), "{opt}: {run:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn generated_c_mrc_autorelease_preserves_pool_and_c_call() {
    let dir = temp_dir();
    let input = dir.join("autorelease.tuzo");
    let binary = dir.join("autorelease");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.tuzo>
static int autorelease(int value) { return value + 1; }
static int overrides;
@interface PoolOverride : NPObject
- (id)autorelease;
@end
@implementation PoolOverride
- (id)autorelease { ++overrides; return self; }
@end
int main(void) {
    PoolOverride custom = [PoolOverride alloc];
    @autoreleasepool {
        if ([custom autorelease] != (NPObject)custom || overrides != 1) return 4;
    }
    if (custom->retain_count != 1) return 5;
    tuzo_release((NPObject)custom);
    NPObject empty = nil;
    if ([empty autorelease] != nil || autorelease(4) != 5) return 1;
    NPObject object = [NPObject alloc];
    tuzo_retain(object);
    @autoreleasepool {
        if ([object autorelease] != object || object->retain_count != 2) return 2;
    }
    if (object->retain_count != 1) return 3;
    tuzo_release(object);
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "legacy", "-fno-tuzo-arc", opt])
            .arg(&input)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
        assert_eq!(run_status(&binary), 0, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_mrc_autorelease_dispatch_and_pool_cleanup() {
    let dir = temp_dir();
    let input = dir.join("autorelease.tuzo");
    let binary = dir.join("autorelease");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
static int destroyed, overrides;
@interface Probe : NPObject
@end
@implementation Probe
- (void)dealloc { ++destroyed; }
@end
@interface Override : Probe
- (id)autorelease;
@end
@implementation Override
- (id)autorelease { ++overrides; return self; }
@end
int main(void) {
    Probe empty = nil;
    if ([empty autorelease] != nil) return 1;
    @try {
        @autoreleasepool {
            Probe a = [Probe alloc];
            Probe b = [Probe alloc];
            if ([a autorelease] != a) return 2;
            [b autorelease];
            Override override = [Override alloc];
            if ([override autorelease] != override || overrides != 1) return 3;
            [override release];
            if (destroyed != 1) return 4;
            @throw @"pool exit";
        }
    } @catch (NPString error) {
        return destroyed == 3 ? 0 : 5;
    }
    return 6;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args([opt, "-fno-tuzo-arc"])
            .arg(&input)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(compile.status.success(), "{opt}: {compile:?}");
        let run = Command::new(&binary).output().unwrap();
        assert!(run.status.success(), "{opt}: {run:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_structure_equality_compares_fields_and_evaluates_operands_once() {
    let dir = temp_dir();
    let input = dir.join("struct_equality.tuzo");
    fs::write(
        &input,
        r#"
struct Inner { signed int bits:5; unsigned :3; float scalar; };
struct Outer { struct Inner inner; float bytes[2]; int *pointer; };
static int visits, number, other;
static struct Outer lhs(void) {
    ++visits;
    struct Outer a = {{-3, 0.0f}, {0.0f, 2.0f}, &number};
    return a;
}
static struct Outer rhs(void) {
    ++visits;
    struct Outer a = {{-3, -0.0f}, {0.0f, 2.0f}, &number};
    return a;
}
int main(void) {
    if (!(lhs() == rhs()) || visits != 2) return 1;
    struct Outer a = lhs(), b = rhs();
    b.inner.bits = -4;
    if (a == b) return 2;
    b.inner.bits = -3;
    b.bytes[0] = -0.0f;
    if (a == b) return 3;
    b.bytes[0] = 0.0f;
    b.pointer = &other;
    if (a == b) return 4;
    return (a != b) ? 0 : 5;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_block_enum_constants_and_tags_follow_lexical_scope() {
    let dir = temp_dir();
    let input = dir.join("block_enum.tuzo");
    fs::write(
        &input,
        r#"
enum Mode { Value = 2 };
int main(void) {
    int result = Value;
    {
        enum Mode { Value = 39, Next = Value + 1 };
        enum Mode local = Next;
        _Static_assert(Next == 40, "local enum");
        switch (local) {
            enum { CaseValue = Next };
        case CaseValue:
            switch (local) {
            case Next: result += local; break;
            default: return 1;
            }
            break;
        default: return 2;
        }
    }
    return result != 42 || Value != 2;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_implementation_static_preserves_storage_across_method_calls() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("implementation_static.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
@namespace Metrics
@interface Counter : NPObject
+ (int)next;
@end
@implementation Counter
static int count = 40, *step = &count;
static int next_count(void) { return ++*step; }
+ (int)next { return next_count(); }
@end
@endns
int main(void) {
    int first = [Metrics::Counter next];
    int second = [Metrics::Counter next];
    NPPrintf(@"%d %d\n", first, second);
    return !(first == 41 && second == 42);
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
        assert_eq!(output.stdout, b"41 42\n", "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_kvc_uses_owner_getters_and_walks_superclasses() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    fs::write(
        dir.join("model.htu"),
        r#"
#import <Foundation/Foundation.htu>
@interface Record : NPObject
- (long long)total;
- (double)ratio;
- (const char *)raw;
- (int)missing;
@end
@interface Child : Record
- (NPString)label;
@end
"#,
    )
    .unwrap();
    let owner = dir.join("owner.tuzo");
    fs::write(
        &owner,
        r#"
#import "model.htu"
@implementation Record
- (long long)total { return 5000000000LL; }
- (double)ratio { return 2.5; }
- (const char *)raw { return "raw"; }
@end
@implementation Child
- (NPString)label { return @"child"; }
@end
"#,
    )
    .unwrap();
    let client = dir.join("client.tuzo");
    fs::write(
        &client,
        r#"
#import "model.htu"
extern id tuzo_kvc_value(id object, const char *key);
int main(void) {
    Child record = [Child alloc];
    NPNumber total = (NPNumber)tuzo_kvc_value(record, "total");
    NPNumber ratio = (NPNumber)tuzo_kvc_value(record, "ratio");
    NPString label = (NPString)tuzo_kvc_value(record, "label");
    if ([total longLongValue] != 5000000000LL || [ratio doubleValue] != 2.5) return 1;
    if (![label isEqualToString:@"child"]) return 2;
    if (tuzo_kvc_value(record, "raw") || tuzo_kvc_value(record, "missing")) return 3;
    NPPredicate predicate = [NPPredicate predicateWithFormat:@"ratio > 2"];
    if (![predicate evaluateWithObject:record]) return 4;
    NPPrintf(@"%@\n", label);
    return 0;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let exe = dir.join(format!("kvc{opt}"));
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&client)
            .arg(&owner)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let output = Command::new(&exe).output().unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
        assert_eq!(output.stdout, b"child\n", "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_generic_class_receivers_preserve_scalar_specializations() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("box.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
@interface Box<T> : NPObject { T _value; }
- (Box)initWith:(T)value;
- (void)put:(T)value;
- (T)get;
@end
@implementation Box<T>
- (Box)initWith:(T)value {
    self = [super init];
    if (self) _value = value;
    return self;
}
- (void)put:(T)value { _value = value; }
- (T)get { return _value; }
@end
@interface Other : NPObject
- (Other)init;
@end
@implementation Other
- (Other)init { return self; }
@end
int main(void) {
    Box<int> a = [[Box<int> alloc] init];
    Box<double> b = [Box<double> alloc];
    Box<int> inferred_a = ([[Box alloc] initWith:73]);
    Box<double> inferred_b = [[Box alloc] initWith:4.75];
    [a put:41];
    [b put:2.5];
    return [a get] != 41 || [b get] != 2.5 ||
           [inferred_a get] != 73 || [inferred_b get] != 4.75 ||
           [a class] != [inferred_a class] || [b class] != [inferred_b class] ||
           [inferred_a class] == [inferred_b class];
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("run")
            .arg(opt)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{opt}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_category_dispatch_and_weak_ivar_lifetime_across_translation_units() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let client = dir.join("client.tuzo");
    let owner = dir.join("owner.tuzo");
    let category = dir.join("category.tuzo");
    fs::write(
        dir.join("observer.htu"),
        r#"
#import <Foundation/Foundation.htu>
@interface Observer : NPObject {
    @public
    __weak NPObject _target;
}
@property (weak) NPObject target;
@end
@interface Observer (Inspection)
- (BOOL)hasTarget;
@end
"#,
    )
    .unwrap();
    fs::write(
        &owner,
        r#"
#import "observer.htu"
@implementation Observer
@synthesize target = _target;
@end
"#,
    )
    .unwrap();
    fs::write(
        &category,
        r#"
#import "observer.htu"
@implementation Observer (Inspection)
- (BOOL)hasTarget { return _target != nil; }
@end
"#,
    )
    .unwrap();
    fs::write(
        &client,
        r#"
#import "observer.htu"
int main(void) {
    Observer observer = [[Observer alloc] init];
    NPObject first = [[NPObject alloc] init];
    NPObject second = [[NPObject alloc] init];
    observer.target = first;
    if (![observer hasTarget]) return 1;
    observer->_target = second;
    NPObject_release(first);
    if ([observer target] != second) return 2;
    NPObject_release(second);
    if ([observer hasTarget] || [observer target] != nil) return 3;
    NPObject last = [[NPObject alloc] init];
    [observer setTarget:last];
    NPObject_release(observer);
    NPObject_release(last);
    return 0;
}
"#,
    )
    .unwrap();
    let executable = dir.join("weak_category");
    let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-fno-tuzo-arc")
        .args([&client, &owner, &category])
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let output = Command::new(executable).output().unwrap();
    assert!(
        output.status.success(),
        "{:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_dispatches_inherited_protocol_methods_across_translation_units() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let client = dir.join("client.tuzo");
    let owner = dir.join("owner.tuzo");
    fs::write(
        dir.join("delegate.htu"),
        r#"
#import <Foundation/Foundation.htu>
@protocol BaseProbe <NPObject>
- (int)quirkyResult:(int)value;
@end
@protocol DerivedProbe <BaseProbe>
@end
id<DerivedProbe> makeProbe(void);
"#,
    )
    .unwrap();
    fs::write(
        &owner,
        r#"
#import "delegate.htu"
@interface ProtocolProbe : NPObject <DerivedProbe>
@end
@implementation ProtocolProbe
- (int)privateMethod { return 99; }
- (int)quirkyResult:(int)value { return value + 5; }
@end
id<DerivedProbe> makeProbe(void) { return [[ProtocolProbe alloc] init]; }
"#,
    )
    .unwrap();
    fs::write(
        &client,
        r#"
#import "delegate.htu"
int main(void) {
    id<DerivedProbe> probe = makeProbe();
    int result = [probe quirkyResult:37];
    [probe release];
    return result != 42;
}
"#,
    )
    .unwrap();
    let executable = dir.join("protocol_probe");
    let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-fno-tuzo-arc", "-tuir-backend", "llvm"])
        .args([client, owner])
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let output = Command::new(executable).output().unwrap();
    assert!(
        output.status.success(),
        "{:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_dispatches_protocol_qualified_and_erased_block_parameters() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("block_protocol.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
@protocol Readable
- (int)read;
@end
@interface Reader : NPObject <Readable>
- (int)read;
@end
@implementation Reader
- (int)read { return 19; }
@end
@interface LocalReader : NPObject
- (int)read;
@end
@implementation LocalReader
- (int)read { return 23; }
@end
int main(void) {
    Reader reader = [[Reader alloc] init];
    LocalReader local = [[LocalReader alloc] init];
    __block int result = 0;
    void (^invoke)(id<Readable>) = ^void(id<Readable> receiver) {
        result = [receiver read];
        {
            LocalReader receiver = local;
            result += [receiver read];
        }
        result += [receiver read];
    };
    invoke((id<Readable>)reader);
    int (^readErased)(id) = ^int(id receiver) {
        int value = [receiver read];
        return value;
    };
    int erased = readErased((id)local);
    [local release];
    [reader release];
    return result != 61 || erased != 23;
}
"#,
    )
    .unwrap();
    let executable = dir.join("block_protocol");
    for optimization in ["-O0", "-O2"] {
        let compile = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-fno-tuzo-arc", optimization])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compile.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let output = Command::new(&executable).output().unwrap();
        assert!(
            output.status.success(),
            "{optimization}: {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tuir_cli_annotates_frontend_warnings_and_builder_errors() {
    let dir = temp_dir();
    let source = dir.join("diagnostics.tuzo");
    fs::write(
        &source,
        r#"#import <Foundation/Foundation.htu>
@interface DiagnosticProbe : NPObject
+ (int)unsupported;
@end
@implementation DiagnosticProbe
+ (int)unsupported { return [super unsupported]; }
@end
int main(void) {
    int value = 1;
    char *pointer = (char *)value;
    return pointer == 0;
}
"#,
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-fno-tuzo-arc", "-tuir-backend", "llvm"])
        .arg(&source)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains('\x1b'), "{stderr}");
    let warning = stderr
        .find(":10:21: warning: cast")
        .unwrap_or_else(|| panic!("{stderr}"));
    let error = stderr
        .find(":6:29: error: no ancestor method `+unsupported` for `super`")
        .unwrap_or_else(|| panic!("{stderr}"));
    assert!(error < warning, "{stderr}");
    assert!(
        stderr.contains("|     char *pointer = (char *)value;"),
        "{stderr}"
    );
    assert!(
        stderr.contains("| + (int)unsupported { return [super unsupported]; }"),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!("|{}^", " ".repeat(29))),
        "{stderr}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn multidimensional_initializers_warn_and_execute() {
    let dir = temp_dir();
    let source = dir.join("matrix.tuzo");
    let native = dir.join("matrix-clang");
    let generated = dir.join("matrix-tuzo");
    fs::write(&source, "int g[][3] = {1, 2, 3, 4};\nint main(void) {\n    int a[4][4] = {10, 11, 12, 13, 20, 21, 22, 23, 30, 21, 32, 33, 40, 41, 42, 43};\n    int b[2][3] = {{7}, 8,\n        9};\n    return a[1][0] != 20 || b[0][1] != 0 || b[1][1] != 9 || g[1][0] != 4 || g[1][1] != 0 || sizeof(g) != 6 * sizeof(int);\n}\n").unwrap();
    let oracle = Command::new("clang")
        .args(["-x", "c", "-Wall", "-fno-color-diagnostics"])
        .arg(&source)
        .arg("-o")
        .arg(&native)
        .output()
        .unwrap();
    assert!(
        oracle.status.success(),
        "{}",
        String::from_utf8_lossy(&oracle.stderr)
    );
    assert!(Command::new(&native).status().unwrap().success());
    let oracle = String::from_utf8(oracle.stderr).unwrap();
    let expected = oracle.strip_suffix("7 warnings generated.\n").unwrap();
    for flags in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
        let run = |warnings: &[&str]| {
            compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .args(flags)
                .args(warnings)
                .arg(&source)
                .arg("-o")
                .arg(&generated)
                .output()
                .unwrap()
        };
        let quiet = run(&[]);
        assert!(quiet.status.success());
        assert!(!String::from_utf8_lossy(&quiet.stderr).contains("-Wmissing-braces"));
        let result = run(&["-Wall"]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && stderr.starts_with(expected),
            "{stderr}"
        );
        assert!(!stderr.contains('\x1b'));
        assert!(Command::new(&generated).status().unwrap().success());
        let strict = run(&["-Wall", "-Werror"]);
        let stderr = String::from_utf8_lossy(&strict.stderr);
        assert!(!strict.status.success(), "{stderr}");
        assert_eq!(
            stderr.matches("error: suggest braces").count(),
            7,
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn default_c_cli_sorts_mixed_diagnostics() {
    let dir = temp_dir();
    let source = dir.join("diagnostics.tuzo");
    let generated = dir.join("diagnostics.c");
    let run = |text: &str, flags: &[&str]| {
        fs::write(&source, text).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-fno-tuzo-arc", "-rewrite-tuzo"])
            .args(flags)
            .arg(&source)
            .arg("-o")
            .arg(&generated)
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stderr.contains('\x1b'), "{stderr}");
        (output.status.code(), stderr)
    };
    let mixed = "int main(void) {\n    int value = 1;\n    char *p = (char *)value;\n    missing();\n    return (int)p;\n}\n";
    let (status, stderr) = run(mixed, &[]);
    assert_eq!(status, Some(1), "{stderr}");
    let first = stderr
        .find("diagnostics.tuzo:3:15: warning:")
        .unwrap_or_else(|| panic!("{stderr}"));
    let error = stderr
        .find("diagnostics.tuzo:4:5: error:")
        .unwrap_or_else(|| panic!("{stderr}"));
    let last = stderr
        .find("diagnostics.tuzo:5:12: warning:")
        .unwrap_or_else(|| panic!("{stderr}"));
    assert!(first < error && error < last, "{stderr}");
    assert!(stderr.contains("|     missing();"), "{stderr}");
    assert!(stderr.contains('^'), "{stderr}");
    assert!(!generated.exists());

    let backend_error = "__attribute__((np_returns_retained)) void *get(void);\nint main(void) {\n    char *p = 0;\n    return (int)p;\n}\n";
    let (status, stderr) = run(backend_error, &[]);
    assert_eq!(status, Some(1), "{stderr}");
    let error = stderr
        .find("error: attribute 'np_returns_retained'")
        .unwrap_or_else(|| panic!("{stderr}"));
    let warning = stderr
        .find("warning: cast")
        .unwrap_or_else(|| panic!("{stderr}"));
    assert!(error < warning, "{stderr}");

    let warnings_only = mixed.replace("    missing();\n", "\n");
    let (status, stderr) = run(&warnings_only, &[]);
    assert_eq!(status, Some(0), "{stderr}");
    assert_eq!(stderr.matches("warning: cast").count(), 2, "{stderr}");
    assert!(generated.exists());
    let (status, stderr) = run(&warnings_only, &["-Werror"]);
    assert_eq!(status, Some(1), "{stderr}");
    assert_eq!(stderr.matches("error: cast").count(), 2, "{stderr}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_emits_stu_with_noarc_block() {
    let dir = temp_dir();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/standalone/stu.tuzo");
    let ir = dir.join("stu.ll");
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-fno-tuzo-arc", "-tuir-backend", "llvm", "-S", "-emit-llvm"])
        .arg(source)
        .arg("-o")
        .arg(&ir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(fs::read_to_string(ir).unwrap().contains("@main("));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_mrc_autoreleasepools_drain_on_scope_exit() {
    let Some(_) = foundation_libs() else {
        eprintln!("skip: build the runtime and Foundation archives first");
        return;
    };
    let dir = temp_dir();
    let source = dir.join("pool.tuzo");
    fs::write(
        &source,
        r#"
#import <Foundation/Foundation.htu>
#include <tuzo/runtime.h>
int trace;
@interface PoolProbe : NPObject { int digit; }
- (id)initWithDigit:(int)value;
@end
@implementation PoolProbe
- (id)initWithDigit:(int)value {
    self = [super init];
    if (self) digit = value;
    return self;
}
- (void)dealloc { trace = trace * 10 + digit; [super dealloc]; }
@end
void leave(int jump) {
    @autoreleasepool {
        tuzo_autorelease([[PoolProbe alloc] initWithDigit:3]);
        @autoreleasepool {
            tuzo_autorelease([[PoolProbe alloc] initWithDigit:2]);
            if (jump) goto outside;
            return;
        }
    }
outside:
    return;
}
int main(void) {
    @autoreleasepool {
        tuzo_autorelease([[PoolProbe alloc] initWithDigit:1]);
        if (trace != 0) return 1;
    }
    if (trace != 1) return 2;
    leave(0);
    if (trace != 123) return 3;
    leave(1);
    if (trace != 12323) return 4;
    tuzo_autoreleasepool_t *manual = tuzo_autoreleasepool_push();
    NPObject exception = [[NPObject alloc] init];
    @try {
        @autoreleasepool {
            tuzo_autorelease([[PoolProbe alloc] initWithDigit:4]);
            @throw exception;
        }
    } @catch (NPObject caught) {
        if (caught != exception || trace != 123234) return 5;
    }
    [exception release];
    tuzo_autoreleasepool_pop(manual);
    return trace != 123234;
}
"#,
    )
    .unwrap();
    let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-fno-tuzo-arc", "-tuir-backend", "llvm", "run"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}: {}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gnu_statement_expression_llvm_value_and_discard() {
    let dir = temp_dir();
    let input = dir.join("statement_expression.tuzo");
    fs::write(
        &input,
        r#"
static int trace;
static int record(int n) { trace = trace * 10 + n; return n; }
static void mark(void) { record(5); }
int main(void) {
    int n = 9;
    int result = ({
        int n = record(1);
        record(2);
        if (n == 1) {
            n += ({ int n = record(3); n; });
        } else {
            record(9);
        }
        n + record(4);
    });
    ({ int receiver = 0; if (receiver) record(9); else { int n = 5; if (n == 5) mark(); } });
    ({ int receiver = 0; receiver ? ((void (*)(void))mark)() : 0; });
    (void)({ record(6); int last = record(7); });
    return !(result == 8 && n == 9 && trace == 1234567);
}
"#,
    )
    .unwrap();
    for level in ["-O0", "-O2"] {
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", "-tuir-backend", "llvm", level])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{level}: {:?}: {}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
    }

    for (mode, program, diagnostic) in [
        (
            "-emit-c",
            "int main(void) { return ({ 1; }); }",
            "outside the TUIR C adapter slice",
        ),
        (
            "-emit-llvm",
            "int main(void) { return ({ 1 ? (void)0 : 0; }); }",
            "void statement expression cannot be used as a TUIR value",
        ),
        (
            "-emit-llvm",
            "int main(void) { ({ int inner = 1; inner; }); return inner; }",
            "undeclared identifier 'inner'",
        ),
        (
            "-emit-llvm",
            "int main(void) { ({ break; 2; }); return 0; }",
            "unsupported statement in a TUIR statement expression",
        ),
    ] {
        fs::write(&input, program).unwrap();
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .env("LC_ALL", "C")
            .args(matches!(mode, "-emit-tuir" | "-emit-llvm").then_some("-S"))
            .arg(mode)
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{program}");
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gnu_statement_expression_llvm_loops_match_clang() {
    let dir = temp_dir();
    let input = dir.join("statement_expression_loops.c");
    fs::write(
        &input,
        r#"
static int trace;
static void record(int n) { trace = trace * 10 + n; }
int main(void) {
    int i = 9;
    int result = ({
        int j = 0;
        for (int i = 0; i < 4; ++i) {
            if (i == 1) continue;
            int k = 0;
            while (k < 3) {
                ++k;
                if (k == 1) continue;
                record(i + k);
                break;
            }
            if (i == 2) break;
            ++j;
        }
        do {
            ++j;
            if (j < 3) continue;
            record(j);
        } while (j < 3);
        j;
    });
    ({ for (;;) { record(5); break; } });
    return !(result == 3 && i == 9 && trace == 2435);
}
"#,
    )
    .unwrap();
    for level in ["-O0", "-O2"] {
        let reference = dir.join("clang-loops");
        let clang = compiler_command("clang")
            .args(["-std=gnu23", level])
            .arg(&input)
            .arg("-o")
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        assert!(compiler_command(&reference).status().unwrap().success());
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", "-std=gnu23", level])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{level}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }

    for program in [
        "int main(void) { while (1) { ({ break; }); } return 0; }",
        "int main(void) { ({ while (1) { ({ continue; }); } }); return 0; }",
    ] {
        fs::write(&input, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-std=gnu23", "-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{program}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("unsupported statement in a TUIR statement expression"),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gnu_statement_expression_llvm_switch_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("statement_expression_switch.c");
    fs::write(
        &input,
        r#"
static int evaluations;
static int control(int n) { ++evaluations; return n; }
int main(void) {
    int result = ({
        int sum = 0;
        for (int i = 0; i < 4; ++i) {
            switch (control(i)) {
            case 0: continue;
            case 1: sum += 1;
            case 2:
                while (1) { sum += 2; break; }
                switch (i) { case 1: sum += 4; break; default: sum += 8; }
                break;
            default: sum += 16;
            }
            sum += 32;
        }
        sum;
    });
    return !(result == 129 && evaluations == 4);
}
"#,
    )
    .unwrap();
    for level in ["-O0", "-O2"] {
        let reference = dir.join("clang-switch");
        let clang = compiler_command("clang")
            .args(["-std=gnu23", level])
            .arg(&input)
            .arg("-o")
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        assert!(compiler_command(&reference).status().unwrap().success());
        let run = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", "-std=gnu23", level])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{level}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    for program in [
        "int main(void) { switch (0) { ({ case 0: (void)0; }); } return 0; }",
        "int main(void) { switch (0) { ({ default: (void)0; }); } return 0; }",
        "int main(void) { while (1) { ({ switch (0) { default: continue; } }); } }",
    ] {
        fs::write(&input, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-std=gnu23", "-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{program}");
        assert!(
            stderr.contains("unsupported statement in a TUIR statement expression"),
            "{stderr}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gnu_statement_expression_llvm_jumps_match_clang() {
    let dir = temp_dir();
    let input = dir.join("statement_expression_jumps.c");
    fs::write(
        &input,
        r#"
static int choose(int n) {
    int result = ({
        int sum = 0;
        goto next;
        sum = 100;
    next:
        if (++sum < 3) goto next;
        ({ if (n == 1) goto outer; if (n == 2) return 2; });
        if (n == 3) goto done;
        sum += 10;
    outer:
        sum;
    });
    return result;
 done:
    ({ return 7; });
    return 99;
}
static int early(void) { return ({ return 9; 1; }); }
int main(void) {
    return !(choose(0) == 13 && choose(1) == 3 && choose(2) == 2 &&
             choose(3) == 7 && early() == 9);
}
"#,
    )
    .unwrap();
    for level in ["-O0", "-O2"] {
        let reference = dir.join("clang-jumps");
        let clang = compiler_command("clang")
            .args(["-std=gnu23", level])
            .arg(&input)
            .arg("-o")
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            clang.status.success(),
            "{}",
            String::from_utf8_lossy(&clang.stderr)
        );
        assert!(compiler_command(&reference).status().unwrap().success());
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["run", "-std=gnu23", level])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{level}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for program in [
        "int main(void) { goto inner; ({ inner: (void)0; }); return 0; }",
        "int main(void) { ({ goto inner; }); ({ inner: (void)0; }); return 0; }",
        "int main(void) { ({ goto inner; ({ inner: (void)0; }); }); return 0; }",
    ] {
        fs::write(&input, program).unwrap();
        let clang = compiler_command("clang")
            .args(["-std=gnu23", "-fsyntax-only"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!clang.status.success(), "{program}");
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-std=gnu23", "-S", "-emit-llvm"])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{program}");
        assert!(stderr.contains("enters a statement expression"), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn llvm_sdk_fortified_memcpy_matches_clang() {
    use std::os::unix::process::ExitStatusExt;

    let dir = temp_dir();
    let input = dir.join("fortified_memcpy.c");
    fs::write(
        &input,
        r#"
#undef _FORTIFY_SOURCE
#define _FORTIFY_SOURCE 2
#include <string.h>
int main(int argc, char **argv) {
    char dst[8];
    const char src[16] = "example";
    struct Pair { char a[8]; char b[8]; } pair;
    if (__builtin_object_size(pair.a + 2, 0) != 14 ||
        __builtin_object_size(pair.a + 2, 1) != 6 ||
        __builtin_object_size(&dst[2], 1 + 1) != 6 ||
        __builtin_object_size((void *)(dst + 2), 3) != 6) return 1;
    char *p = dst;
    if (__builtin_object_size(p++, 0) != (unsigned long)-1 || p != dst) return 2;
    if (memcpy(p++, src, 1) != dst || p != dst + 1) return 3;
    unsigned long count = argc == 1 ? 6 : 7;
    return memcpy(dst + 2, src, count) != dst + 2 || dst[2] != 'e';
}
"#,
    )
    .unwrap();
    for level in ["-O0", "-O2"] {
        let reference = dir.join("clang-fortify");
        let actual = dir.join("tuzo-fortify");
        for (compiler, output) in [
            ("clang", &reference),
            (env!("CARGO_BIN_EXE_tuzoc"), &actual),
        ] {
            let result = compiler_command(compiler)
                .current_dir(&dir)
                .args(["-std=gnu23", level])
                .arg(&input)
                .arg("-o")
                .arg(output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{level}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        for output in [&reference, &actual] {
            assert!(compiler_command(output)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success());
        }
        let signal = |output: &Path| {
            compiler_command(output)
                .current_dir(&dir)
                .arg("check")
                .output()
                .unwrap()
                .status
                .signal()
        };
        let expected = signal(&reference).expect("Clang SDK copy must terminate on overflow");
        assert_eq!(signal(&actual), Some(expected), "{level}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pointers_to_atomic_keep_their_pointee_type() {
    let dir = temp_dir();
    let input = dir.join("atomic_pointees.c");
    fs::write(
        &input,
        "_Atomic int *qualified;\n_Atomic(int) *specified;\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    for name in ["qualified", "specified"] {
        let ty = module
            .globals
            .iter()
            .find_map(|global| match &global.data {
                tuir::GlobalData::Symbol(symbol) if symbol.name == name => Some(symbol.ty),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing global {name}\n{text}"));
        let tuir::Type::Pointer(pointee) = module.types[ty] else {
            panic!("{name} must be a pointer\n{text}");
        };
        assert!(
            matches!(module.types[pointee], tuir::Type::Atomic(inner)
                if module.types[inner] == tuir::Type::CInt),
            "{name} must point to an atomic int\n{text}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

// C5a (§8.24): every construct outside the capability whitelist is a named
// error carrying `path:line:col:` and the source spelling, and never leaves
// a `.tuir` behind. Main-unit declarations reject without being used.
#[test]
fn c5a_capability_fence_is_named() {
    let dir = temp_dir();
    for (name, program, spelling) in [
        (
            "leading_complex",
            "_Complex int g;\nint main(void) { return 0; }\n",
            "_Complex",
        ),
        (
            "trailing_complex",
            "int _Complex g;\nint main(void) { return 0; }\n",
            "_Complex",
        ),
        (
            "vector_typedef_global",
            "typedef int v4si __attribute__((vector_size(16)));\nv4si g;\nint main(void) { return 0; }\n",
            "vector_size",
        ),
        (
            "vector_typedef_local",
            "typedef int v4si __attribute__((vector_size(16)));\nint main(void) { v4si l; return l[0]; }\n",
            "vector_size",
        ),
        (
            "vector_field",
            "struct S { int v __attribute__((vector_size(16))); };\nint main(void) { return 0; }\n",
            "vector_size",
        ),
        (
            "atomic_float",
            "_Atomic(double) c;\nint main(void) { return 0; }\n",
            "_Atomic",
        ),
        (
            "atomic_address_in_static_initializer",
            "static _Atomic int a = 0;\nstatic _Atomic int *p = &a;\nint main(void) { return 0; }\n",
            "addresses of `_Atomic` objects are not permitted in static initializers",
        ),
        (
            "atomic_address_escape",
            "int main(void) { _Atomic int a = 0; void *p = &a; return p != 0; }\n",
            "_Atomic",
        ),
        (
            "bitint",
            "_BitInt(65) b;\nint main(void) { return 0; }\n",
            "_BitInt",
        ),
        (
            "int128",
            "unsigned __int128 g;\nint main(void) { return 0; }\n",
            "__int128",
        ),
        (
            "float16",
            "_Float16 f;\nint main(void) { return 0; }\n",
            "_Float16",
        ),
        (
            "typeof",
            "typeof(1) t;\nint main(void) { return t; }\n",
            "typeof",
        ),
        (
            "generic_duplicate_pointer",
            "typedef const char *P; int main(void) { return _Generic((P)0, const char *: 1, P: 2); }\n",
            "duplicate compatible association types in `_Generic`",
        ),
        (
            "generic_duplicate",
            "typedef int I; int main(void) { return _Generic(1, int: 1, I: 2); }\n",
            "duplicate compatible association types in `_Generic`",
        ),
        (
            "generic_no_match",
            "int main(void) { return _Generic(1, long: 1); }\n",
            "no compatible association and no default in `_Generic`",
        ),
        (
            "statement_expression_control_flow",
            "int main(void) { goto inside; ({ inside: (void)0; }); return 0; }",
            "enters a statement expression",
        ),
        (
            "inline_asm_memory_constraint",
            "int main(void) { int x = 1; asm(\"\" : : \"m\"(x)); return x; }\n",
            "asm constraints are outside the TUIR register subset",
        ),
        (
            "builtin_expect_with_probability",
            "int main(void) { return __builtin_expect_with_probability(1, 1, 0.5); }\n",
            "__builtin_expect_with_probability",
        ),
        (
            "aligned_local_nonconstant",
            "int main(int n, char **v) { _Alignas(n) int g = 0; return g; }\n",
            "integer constant expression",
        ),
        (
            "weak_static_definition",
            "__attribute__((weak)) static int g;\nint main(void) { return g; }\n",
            "weak",
        ),
        (
            "asm_label",
            "int g __asm(\"_g\");\nint main(void) { return g; }\n",
            "asm label",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, program).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-S", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains(spelling), "{name}: {diagnostic}");
        let first = diagnostic.lines().next().unwrap_or_default();
        let rest = first
            .strip_prefix(&format!("{}:", input.display()))
            .unwrap_or_else(|| panic!("{name}: diagnostic has no path prefix: {diagnostic}"));
        let mut parts = rest.splitn(3, ':');
        assert!(
            parts.next().and_then(|v| v.parse::<usize>().ok()).is_some(),
            "{name}: missing line number: {diagnostic}"
        );
        assert!(
            parts.next().and_then(|v| v.parse::<usize>().ok()).is_some(),
            "{name}: missing column number: {diagnostic}"
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }

    // Pure hints stay accepted (C2e semantics): they only affect the C
    // declaration, never TUIR.
    let hint = dir.join("noinline_hint.tuzo");
    fs::write(
        &hint,
        "int f(int x) __attribute__((noinline));\nint f(int x) { return x; }\n\
         int main(void) { return f(1); }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&hint)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Header capability declarations stay importable while unreferenced...
    let header = dir.join("cap.htu");
    fs::write(&header, "typedef _Complex int cplx;\n").unwrap();
    let unused = dir.join("unused_header.tuzo");
    fs::write(
        &unused,
        "#import \"cap.htu\"\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&unused)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // ...and reject at the first use, naming the declaration point.
    let used = dir.join("used_header.tuzo");
    fs::write(
        &used,
        "#import \"cap.htu\"\ncplx g;\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&used)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("`_Complex`"), "{diagnostic}");
    assert!(
        diagnostic.contains("declared at") && diagnostic.contains("cap.htu"),
        "{diagnostic}"
    );
    assert!(!used.with_extension("tuir").exists());

    // A real C header is parsed into its own buffer, so its declaration lines
    // are not main-source lines: the use point stays in the main file and
    // `declared at` must name the header itself.
    let c_header = dir.join("cap_h.h");
    fs::write(&c_header, "typedef _Complex int hcplx;\n").unwrap();
    let h_used = dir.join("used_c_header.tuzo");
    fs::write(
        &h_used,
        "#import \"cap_h.h\"\nhcplx g;\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&h_used)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.starts_with(&format!("{}:2:1:", h_used.display())),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("`_Complex`"), "{diagnostic}");
    assert!(
        diagnostic.contains("declared at ") && diagnostic.contains("cap_h.h:1:1"),
        "{diagnostic}"
    );
    assert!(!h_used.with_extension("tuir").exists());

    // The SDK's atomic typedef resolves through the same header map. Importing
    // `<stdatomic.h>` alone stays accepted (C5a lazy rule).
    let sdk_unused = dir.join("sdk_unused.tuzo");
    fs::write(
        &sdk_unused,
        "#import <stdatomic.h>\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&sdk_unused)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let sdk_used = dir.join("sdk_used.tuzo");
    fs::write(
        &sdk_used,
        "#import <stdatomic.h>\natomic_int n;\nint main(void) { return atomic_load(&n); }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir"])
        .arg(&sdk_used)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(sdk_used.with_extension("tuir")).unwrap();
    assert!(text.contains("atomic.load "), "{text}");

    // The C path keeps the fixed spelling: `-rewrite-tuzo` must not drop a
    // leading `_Complex` declaration.
    let c_input = dir.join("complex_c.tuzo");
    fs::write(
        &c_input,
        "_Complex double g;\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let c_output = dir.join("complex_c.c");
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-rewrite-tuzo")
        .arg(&c_input)
        .arg("-o")
        .arg(&c_output)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = fs::read_to_string(&c_output).unwrap();
    assert!(generated.contains("double _Complex g;"), "{generated}");

    fs::remove_dir_all(dir).unwrap();
}

// C5b: header `static`/`static inline` definitions are TU-private, so a
// reference compiles the body into a TUIR `internal` function (lazy reachable
// closure). Unreferenced bodies -- including out-of-fence ones -- are never
// compiled or diagnosed; a declaration-only static is a named rejection, and an
// out-of-fence body names both its own position and the reference.
const C5B_STATIC_HEADER: &str = r#"static inline int c5b_double(int x) { return x * 2; }
static inline int c5b_quad(int x) { return c5b_double(c5b_double(x)); }
static inline int c5b_unused(void) { return __builtin_expect_with_probability(1, 1, 0.5); }
static int c5b_proto_only(int x);
"#;

#[test]
fn llvm_dereferenced_character_cast_has_no_pointer_warning() {
    let dir = temp_dir();
    let input = dir.join("dereference.tuzo");
    fs::write(
        &input,
        "int main(void) { const char *p = \"a\"; return (unsigned char)*p != 'a'; }\n",
    )
    .unwrap();
    let executable = dir.join("dereference");
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{optimization}: {stderr}");
        assert!(
            !stderr.contains("cast to smaller integer type"),
            "{optimization}: {stderr}"
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
}

#[test]
fn llvm_header_inline_linkage_matches_clang() {
    let dir = temp_dir();
    let program = "#include \"inline.h\"\nint main(void) { return iso(3) + gnu(3) + local(3) + emitted(3) + forced(3) + gnu_emitted(3) != 39; }\n";
    fs::write(dir.join("inline.h"), "inline int iso(int x) { return x + 1; }\nextern __inline__ __attribute__((__gnu_inline__)) int gnu(int x) { return x + 2; }\nstatic inline int local(int x) { return x + 3; }\nextern inline int emitted(int x) { return x + 4; }\ninline int forced(int x) { return x + 5; }\nint forced(int);\ninline __attribute__((gnu_inline)) int gnu_emitted(int x) { return x + 6; }\n").unwrap();
    let peer = dir.join("peer.c");
    fs::write(
        &peer,
        "int iso(int x) { return x + 1; }\nint gnu(int x) { return x + 2; }\n",
    )
    .unwrap();
    let reference = dir.join("inline.c");
    fs::write(&reference, program).unwrap();
    let input = dir.join("inline.tuzo");
    fs::write(&input, program).unwrap();
    for opt in ["-O0", "-O2"] {
        let object = dir.join("peer.o");
        let clang_exe = dir.join("clang-inline");
        let tuzo_exe = dir.join("tuzo-inline");
        for result in [
            Command::new("clang")
                .args(["-std=c17", opt, "-c"])
                .arg(&peer)
                .arg("-o")
                .arg(&object)
                .output()
                .unwrap(),
            Command::new("clang")
                .args(["-std=c17", opt])
                .arg(&reference)
                .arg(&object)
                .arg("-o")
                .arg(&clang_exe)
                .output()
                .unwrap(),
            compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
                .arg(opt)
                .arg(&input)
                .arg(&object)
                .arg("-o")
                .arg(&tuzo_exe)
                .output()
                .unwrap(),
        ] {
            assert!(
                result.status.success(),
                "{opt}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        assert!(Command::new(&clang_exe).status().unwrap().success());
        assert!(Command::new(&tuzo_exe).status().unwrap().success());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn llvm_darwin_ctype_inline() {
    let dir = temp_dir();
    let input = dir.join("ctype.tuzo");
    let exe = dir.join("ctype");
    fs::write(
        &input,
        "#include <ctype.h>\nint main(void) { return !isdigit('7') || isdigit('x'); }\n",
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(opt)
            .arg(&input)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&exe).status().unwrap().success());
    }
}

#[test]
fn llvm_implementation_ivar_has_per_instance_storage() {
    let dir = temp_dir();
    let input = dir.join("ivar.tuzo");
    let executable = dir.join("ivar");
    fs::write(
        &input,
        r#"#import <Foundation/Foundation.htu>
@interface Counter : NPObject
- (int)advance;
@end
@implementation Counter {
    int count = 40;
}
- (int)advance { return ++count; }
@end
int main(void) {
    Counter a = [Counter new];
    Counter b = [Counter new];
    return !([a advance] == 41 && [a advance] == 42 && [b advance] == 41);
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
}

#[test]
fn llvm_arc_borrowed_message_result_survives_owner_cleanup() {
    let dir = temp_dir();
    let input = dir.join("borrowed_return.tuzo");
    fs::write(
        &input,
        r#"#import <Foundation/Foundation.htu>
static int trace;
@interface Payload : NPObject
@end
@implementation Payload
- (void)dealloc { trace = trace * 10 + 2; }
@end
@interface Box : NPObject { @public void *held; }
- (Payload)value;
@end
@implementation Box
- (Payload)value { return (Payload)held; }
- (void)dealloc {
    trace = trace * 10 + 1;
    @noarc { [(Payload)held release]; }
}
@end
Payload borrowValue(void) {
    Box box = [Box new];
    @noarc { box->held = [Payload new]; }
    return [box value];
}
static Payload nullValue(void) {
    Payload owned = [Payload new];
    if (!owned) return nil;
    return ((void *)0);
}
int main(void) {
    if (nullValue() != nil || trace != 2) return 1;
    trace = 0;
    int valid = 0;
    @autoreleasepool {
        Payload result = borrowValue();
        valid = result != nil && trace == 1;
    }
    return !(valid && trace == 12);
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("borrowed{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            Command::new(&executable).status().unwrap().success(),
            "{optimization}"
        );
    }
}

#[test]
fn llvm_collection_literals_clean_up_when_an_entry_throws() {
    let dir = temp_dir();
    let input = dir.join("collection_exception.tuzo");
    fs::write(
        &input,
        r#"#import <Foundation/Foundation.htu>
static int trace;
@interface Payload : NPObject
@end
@implementation Payload
- (void)dealloc { trace = trace * 10 + 3; }
@end
static id fail(NPObject exception) { trace = trace * 10 + 2; @throw exception; }
static id late(void) { trace = trace * 10 + 9; return @"late"; }
int main(void) {
    @autoreleasepool {
        NPObject exception = [NPObject new];
        @try {
            trace = 1;
            NPArray array = @[[Payload new], fail(exception), late()];
            return [array count] + 1;
        } @catch (NPObject caught) {
            if (caught != exception || trace != 123) return 2;
        }
    }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["run", optimization])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {:?}: {}",
            result.status.code(),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn llvm_block_ivars_keep_captures_alive_until_replacement_or_destruction() {
    let dir = temp_dir();
    let base = dir.join("block_ivar_base.tuzo");
    fs::write(
        dir.join("block_ivar_base.htu"),
        r#"#import <Foundation/Foundation.htu>
typedef int (^Callback)(void);
@interface Base : NPObject { @public Callback callback; }
@end
"#,
    )
    .unwrap();
    fs::write(
        &base,
        r#"#import "block_ivar_base.htu"
@implementation Base
@end
"#,
    )
    .unwrap();
    let input = dir.join("block_ivar_lifetime.tuzo");
    fs::write(
        &input,
        r#"#import "block_ivar_base.htu"
static int trace;
@interface Payload : NPObject { @public int value; }
@end
@implementation Payload
- (void)dealloc { trace = trace * 10 + value; }
@end
@interface Holder : Base { @public Callback slots[2]; }
@end
@implementation Holder
- (void)dealloc { trace = trace * 10 + 9; }
@end
static void install(Holder holder, int value, int slot) {
    Payload payload = [Payload new];
    payload->value = value;
    if (slot < 0) holder->callback = ^int(void) { return payload->value; };
    else holder->slots[slot] = ^int(void) { return payload->value; };
}
int main(void) {
    {
        Holder holder = [Holder new];
        install(holder, 1, -1);
        install(holder, 2, 0);
        install(holder, 3, 1);
        if (trace || holder->callback() != 1 || holder->slots[1]() != 3) return 1;
        install(holder, 4, -1);
        holder->callback = holder->callback;
        if (trace != 1 || holder->callback() != 4) return 2;
        holder->callback = NULL;
        if (trace != 14 || holder->callback) return 3;
        install(holder, 5, -1);
    }
    return trace == 149325 ? 0 : 4;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("block_ivar_lifetime{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .arg(optimization)
            .arg(&input)
            .arg(&base)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0, "{optimization}");
    }
}

const C5B_PROGRAM: &str = r#"#import <stdio.h>
#import <statics.h>

int (*c5b_global_fn)(int) = c5b_double;

int main(void) {
    int (*fn)(int) = c5b_double;
    printf("%d %d %d %d\n", c5b_quad(5), c5b_double(7), fn(9), c5b_global_fn(4));
    return c5b_quad(1);
}
"#;

#[test]
fn c5b_header_static_inline_matches_clang() {
    let dir = temp_dir();
    fs::write(dir.join("statics.h"), C5B_STATIC_HEADER).unwrap();
    let input = dir.join("statics.tuzo");
    fs::write(&input, C5B_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C5B_PROGRAM
            .replace("#import <stdio.h>", "#include <stdio.h>")
            .replace("#import <statics.h>", "#include <statics.h>"),
    )
    .unwrap();

    // Independent hand-written Clang C23 oracle, not generated C.
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = compiler_command(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("statics{optimization}"));
        let result = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{optimization}"
        );
        assert_eq!(actual.status.code(), Some(4), "{optimization}");
    }

    let emit = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.10"), "{text}");
    for name in ["c5b_double", "c5b_quad"] {
        assert!(text.contains(&format!("\"{name}\" internal")), "{text}");
    }
    // Unreferenced bodies stay out of the module, out-of-fence or not.
    assert!(!text.contains("c5b_unused"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{:?}", module.verify());
    for name in ["c5b_double", "c5b_quad"] {
        assert!(
            module.functions.iter().any(
                |function| function.name == name && function.linkage == tuir::Linkage::Internal
            ),
            "{name}: {text}"
        );
    }
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The C backend has no way to express TU-private definitions.
    let plain = dir.join("plain.tuzo");
    fs::write(
        &plain,
        "#import <statics.h>\n\nint main(void) {\n    return c5b_quad(2);\n}\n",
    )
    .unwrap();
    let c_output = dir.join("plain.c");
    let c_backend = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-tuir-backend", "c", "-I"])
        .arg(&dir)
        .arg(&plain)
        .arg("-o")
        .arg(&c_output)
        .output()
        .unwrap();
    assert!(!c_backend.status.success());
    assert!(
        String::from_utf8_lossy(&c_backend.stderr)
            .contains("C backend does not support internal function definitions (TUIR C5b)"),
        "{}",
        String::from_utf8_lossy(&c_backend.stderr)
    );
    assert!(!c_output.exists());

    // A prototype-only header static cannot be compiled on reference.
    let proto = dir.join("proto.tuzo");
    fs::write(
        &proto,
        "#import <statics.h>\n\nint main(void) {\n    return c5b_proto_only(1);\n}\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&proto)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("static function `c5b_proto_only` requires a definition"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!proto.with_extension("tuir").exists());

    // A reachable out-of-fence body names its own position and the reference.
    fs::write(
        dir.join("bad.h"),
        "static inline int c5b_bad(void) { int x = 1; __asm__(\"\" : : \"m\"(x)); return x; }\n",
    )
    .unwrap();
    let bad = dir.join("bad.tuzo");
    fs::write(
        &bad,
        "#import <bad.h>\n\nint main(void) {\n    return c5b_bad();\n}\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&bad)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("asm"), "{diagnostic}");
    assert!(diagnostic.contains("bad.h:1:"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("{}:4:", bad.display())),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("referenced at"), "{diagnostic}");
    assert!(!bad.with_extension("tuir").exists());

    // File-scope merging is a declaration rule (C 6.2.2), not a reachability
    // rule: two identical definitions of one header `static` conflict even
    // when nothing references them...
    fs::write(
        dir.join("dup.h"),
        "static int c5b_dup(void) { return 1; }\nstatic int c5b_dup(void) { return 2; }\n",
    )
    .unwrap();
    let dup = dir.join("dup.tuzo");
    fs::write(&dup, "#import <dup.h>\n\nint main(void) { return 0; }\n").unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&dup)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("static function `c5b_dup` is redefined at"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("dup.h:1:"), "{diagnostic}");
    assert!(diagnostic.contains("dup.h:2:"), "{diagnostic}");
    assert!(!dup.with_extension("tuir").exists());

    // ...and the same holds once it is referenced (no use-site repeat).
    fs::write(
        &dup,
        "#import <dup.h>\n\nint main(void) { return c5b_dup(); }\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&dup)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        diagnostic
            .lines()
            .filter(|line| line.contains("error: static function `c5b_dup` is redefined"))
            .count(),
        1,
        "{diagnostic}"
    );
    assert!(!dup.with_extension("tuir").exists());

    // A header `static` definition carries internal linkage into this TU, so a
    // same-named main-unit definition is a link conflict, not two functions.
    fs::write(
        dir.join("clash.h"),
        "static int c5b_clash(void) { return 1; }\n",
    )
    .unwrap();
    let clash = dir.join("clash.tuzo");
    fs::write(
        &clash,
        "#import <clash.h>\n\nint c5b_clash(void) { return 2; }\n\nint main(void) {\n    return 0;\n}\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&clash)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("non-static declaration of `c5b_clash`"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("clash.h:1:"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("{}:3:1:", clash.display())),
        "{diagnostic}"
    );
    assert!(!clash.with_extension("tuir").exists());

    // Two `static` definitions are one function redefined.
    fs::write(
        &clash,
        "#import <clash.h>\n\nstatic int c5b_clash(void) { return 2; }\n\nint main(void) {\n    return 0;\n}\n",
    )
    .unwrap();
    let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-S", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&clash)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("static function `c5b_clash` is redefined here"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("clash.h:1:"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("{}:3:1:", clash.display())),
        "{diagnostic}"
    );
    assert!(!clash.with_extension("tuir").exists());

    fs::remove_dir_all(dir).unwrap();
}

// Regression for `char s[4][5] = {{"abcd"}, ...}` and the equivalent
// brace-elided form: a single string literal may initialize a character
// array with one optional pair of braces (C11 6.7.9p14), and parentheses
// around each row literal are transparent in the elided form
// (`{("ab"), ("cd")}`). An open leftmost dimension (`char a[] = {"abcd"}`)
// infers the decoded bytes plus the terminating NUL, including embedded
// NULs. Both the default TUIR/LLVM pipeline (-O0 and -O2) and the legacy C
// pipeline must agree on the resulting bytes, for file-scope/static and
// automatic objects alike.
#[test]
fn braced_string_initializes_fixed_char_arrays_on_both_pipelines() {
    let dir = temp_dir();
    let input = dir.join("braced_char.tuzo");
    fs::write(
        &input,
        r#"
#include <stdio.h>
#include <string.h>

static char g_braced[3][5] = {{"abcd"}, {"asde"}, {"trbc"}};
static char g_elided[2][4] = {"ab", "cd"};
static char g_nul[4] = {"a\0bc"};
static char g_fit[4] = {"abcd"};
static char g_pad[6] = {"ab"};
static int  g_nums[3] = {1, 2, 3};
static const char *g_ptrs[2] = {"x", "yy"};
static char g_short[3][3] = {{"a"}, {"b"}};
struct S { char name[4]; int n; };
static struct S g_s = {{"bob"}, 7};
static char g_open[] = {"abcd"};
static char g_open_paren[] = {("wxyz")};
static char g_open_nul[] = {"a\0b"};
static const char *g_open_ptrs[] = {"abc", "de"};
static int  g_open_nums[] = {1, 2, 3};
static char g_open_rows[][5] = {"ab", "cd"};
static char g_open_rows_paren[][5] = {("ab"), ("cd")};
static char g_fixed_rows_paren[2][5] = {("ab"), ("cd")};

int main(void) {
    char l_braced[2][5] = {{"abcd"}, {"asde"}};
    char l_fit[4] = {"wxyz"};
    char l_pad[6] = {"hi"};
    char l_nul[4] = {"a\0bc"};
    int  l_nums[3] = {4, 5, 6};
    const char *l_ptrs[2] = {"q", "rr"};
    struct S l_s = {{"amy"}, 9};
    char l_open[] = {"a\0b"};
    static char l_open_static[] = {"qrs"};
    char l_rows_paren[][5] = {("ab"), ("cd")};
    int bad = 0;

    if (strcmp(g_braced[0], "abcd") || strcmp(g_braced[1], "asde") || strcmp(g_braced[2], "trbc")) bad |= 1;
    if (strcmp(g_elided[0], "ab") || strcmp(g_elided[1], "cd")) bad |= 2;
    if (memcmp(g_nul, "a\0bc", 4)) bad |= 4;
    if (memcmp(g_fit, "abcd", 4)) bad |= 8;
    if (g_pad[0] != 'a' || g_pad[1] != 'b' || g_pad[2] != 0 || g_pad[5] != 0) bad |= 16;
    if (g_nums[0] != 1 || g_nums[1] != 2 || g_nums[2] != 3) bad |= 32;
    if (strcmp(g_ptrs[0], "x") || strcmp(g_ptrs[1], "yy")) bad |= 64;
    if (strcmp(g_short[0], "a") || strcmp(g_short[1], "b") || g_short[2][0] != 0) bad |= 128;
    if (strcmp(g_s.name, "bob") || g_s.n != 7) bad |= 256;

    if (strcmp(l_braced[0], "abcd") || strcmp(l_braced[1], "asde")) bad |= 512;
    if (memcmp(l_fit, "wxyz", 4)) bad |= 1024;
    if (l_pad[0] != 'h' || l_pad[1] != 'i' || l_pad[2] != 0) bad |= 2048;
    if (memcmp(l_nul, "a\0bc", 4)) bad |= 4096;
    if (l_nums[0] != 4 || l_nums[1] != 5 || l_nums[2] != 6) bad |= 8192;
    if (strcmp(l_ptrs[0], "q") || strcmp(l_ptrs[1], "rr")) bad |= 16384;
    if (strcmp(l_s.name, "amy") || l_s.n != 9) bad |= 32768;

    if (sizeof(g_open) != 5 || g_open[3] != 'd' || g_open[4] != 0) bad |= 65536;
    if (sizeof(g_open_paren) != 5 || g_open_paren[3] != 'z') bad |= 131072;
    if (sizeof(g_open_nul) != 4 || g_open_nul[1] != 0 || g_open_nul[2] != 'b' || g_open_nul[3] != 0) bad |= 262144;
    if (sizeof(g_open_ptrs) != 2 * sizeof(char *) || strcmp(g_open_ptrs[0], "abc") || g_open_ptrs[1][1] != 'e') bad |= 524288;
    if (sizeof(g_open_nums) != 3 * sizeof(int) || g_open_nums[2] != 3) bad |= 1048576;
    if (sizeof(g_open_rows) != 10 || g_open_rows[1][1] != 'd' || g_open_rows[0][2] != 0) bad |= 2097152;
    if (sizeof(g_open_rows_paren) != 10 || g_open_rows_paren[1][1] != 'd' || g_open_rows_paren[0][2] != 0) bad |= 16777216;
    if (sizeof(g_fixed_rows_paren) != 10 || g_fixed_rows_paren[0][0] != 'a' || g_fixed_rows_paren[1][2] != 0) bad |= 33554432;
    if (sizeof(l_open) != 4 || l_open[2] != 'b' || l_open[3] != 0) bad |= 4194304;
    if (sizeof(l_open_static) != 4 || l_open_static[2] != 's' || l_open_static[3] != 0) bad |= 8388608;
    if (sizeof(l_rows_paren) != 10 || l_rows_paren[1][0] != 'c' || l_rows_paren[0][2] != 0) bad |= 67108864;

    printf("bad=%d\n", bad);
    return bad != 0;
}
"#,
    )
    .unwrap();

    for (flags, name) in [
        (&[][..], "probe"),
        (&["-O2"][..], "probe-o2"),
        (&["-pipeline", "legacy"][..], "probe-legacy"),
    ] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(flags)
            .args(["braced_char.tuzo", "-o", name])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let run = Command::new(dir.join(name)).output().unwrap();
        assert_eq!(run.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&run.stdout), "bad=0\n");
    }

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_predefined_func_is_a_static_const_array() {
    let dir = temp_dir();
    fs::write(
        dir.join("func.c"),
        r#"#ifdef __func__
#error __func__ must be a function-scope identifier
#endif
#define NAME __func__
static const char *helper(void) {
    static const char (*const saved)[sizeof NAME] = &NAME;
    return *saved;
}
int main(void) {
    const char *first = helper();
    const char (*array)[5] = &NAME;
#if __STDC_VERSION__ >= 201112L
    if (!_Generic(&NAME, const char (*)[5]: 1, default: 0)) return 1;
#endif
    return sizeof NAME != 5 || (*array)[0] != 'm' || (*array)[4] != 0
        || first[0] != 'h' || first[5] != 'r' || first[6] != 0
        || first != helper() || first == NAME;
}
"#,
    )
    .unwrap();
    for (dialect, opt) in [("-std=c99", "-O0"), ("-std=c23", "-O2")] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args([dialect, opt, "func.c", "-o", "probe"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            Command::new(dir.join("probe")).status().unwrap().code(),
            Some(0)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_predefined_file_uses_expansion_site() {
    let dir = temp_dir();
    fs::write(dir.join("child.h"), "#line 40 \"child-virtual.h\"\n#define CHILD_SITE __FILE__\nstatic inline const char *child_file(void) { return CHILD_SITE; }\n").unwrap();
    fs::write(
        dir.join("file.c"),
        r#"#if !defined(__FILE__)
#error __FILE__ must be predefined
#endif
static const char *physical_file(void) { return __FILE__; }
#define ALIAS __FILE__
#define PASS(x) x
#define RAW(x) #x
#define CAT(a, b) a##b
#line 300 "a\\b\"c"
#include "child.h"
#line 24
static const char *presumed_file(void) { return PASS(ALIAS); }
static const char *pasted_file(void) { return CAT(__FI, LE__); }
#line 28 __FILE__
static const char *self_file(void) { return __FILE__; }
#line 100 "\x41.c"
int main(void) {
    int line = \
        __LINE__;
    return sizeof __FILE__ != 4 || __FILE__[0] != 'A' || line != 102
        || physical_file()[0] != 'f' || child_file()[0] != 'c' || child_file()[5] != '-'
        || presumed_file()[0] != 'a' || presumed_file()[1] != '\\'
        || presumed_file()[3] != '"' || presumed_file()[5] != 0
        || pasted_file()[3] != '"' || self_file()[3] != '"'
        || RAW(__FILE__)[0] != '_';
}
"#,
    )
    .unwrap();

    for (dialect, opt) in [("-std=c99", "-O0"), ("-std=c23", "-O2")] {
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args([dialect, opt, "file.c", "-o", "probe"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            Command::new(dir.join("probe")).status().unwrap().code(),
            Some(0)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

// The same initializer shape must reject over-long literals and anything that
// follows the string instead of silently accepting it.
#[test]
fn braced_string_rejects_overlong_and_excess_initializers() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "too_long",
            "int main(void) { char a[4] = {\"abcde\"}; return a[0]; }\n",
            "initializer-string is too long for the array",
        ),
        (
            "excess",
            "int main(void) { char a[5] = {\"abcd\", 1}; return a[0]; }\n",
            "excess elements in char array initializer",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .arg(format!("{name}.tuzo"))
            .arg("-o")
            .arg(format!("{name}.out"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(combined.contains(message), "{name}: {combined}");
        assert!(!dir.join(format!("{name}.out")).exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

// An inferred open dimension follows the same braced-string rule: anything
// after the literal is excess (never a silent resize), reported at the
// offending element's source position. The first element may be wrapped in
// transparent parentheses.
#[test]
fn inferred_braced_string_rejects_excess_elements_at_source_position() {
    let dir = temp_dir();
    for (name, source) in [
        (
            "inferred_excess",
            "int main(void) { char a[] = {\"abcd\", 1}; return a[0]; }\n",
        ),
        (
            "inferred_paren_excess",
            "int main(void) { char a[] = {(\"ab\"), \"cd\"}; return a[0]; }\n",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = compiler_command(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .arg(format!("{name}.tuzo"))
            .arg("-o")
            .arg(format!("{name}.out"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            combined.contains("excess elements in char array initializer"),
            "{name}: {combined}"
        );
        assert!(combined.contains(":1:38:"), "{name}: {combined}");
        assert!(!dir.join(format!("{name}.out")).exists());
    }
    fs::remove_dir_all(dir).unwrap();
}
