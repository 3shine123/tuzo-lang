//! C23 `constexpr` (ISO/IEC 9899:2024 6.7.1): a storage-class specifier for
//! objects only. It implies `const`, requires a constant initializer, rejects
//! `extern` / `_Thread_local` / volatile / atomic combinations, and restricts
//! pointer initializers to null pointer constants. Evidence and the
//! Clang 21 differential probes are in `docs/plans/c23_constexpr_evidence.md`.

use tuzo_cst::{CstDecl, CstDeclData, CstType};

fn parse_c23(src: &str) -> Vec<CstDecl> {
    let mut parser = tuzo_parser::Parser::with_dialect(src, true);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
}

fn parse_errors(src: &str) -> Vec<String> {
    let mut parser = tuzo_parser::Parser::with_dialect(src, true);
    let _ = parser.parse_translation_unit();
    assert!(parser.has_error(), "expected errors for {src:?}");
    parser
        .diagnostics()
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn variable<'a>(decls: &'a [CstDecl], name: &str) -> &'a CstDecl {
    fn in_chain<'a>(decl: &'a CstDecl, name: &str) -> Option<&'a CstDecl> {
        if decl.name.as_deref() == Some(name) {
            return Some(decl);
        }
        decl.next.as_deref().and_then(|next| in_chain(next, name))
    }
    decls
        .iter()
        .find_map(|d| in_chain(d, name))
        .unwrap_or_else(|| panic!("no declaration named {name} in {decls:?}"))
}

fn variable_type<'a>(decls: &'a [CstDecl], name: &str) -> &'a CstType {
    match &variable(decls, name).data {
        CstDeclData::Variable {
            var_type: Some(ty), ..
        } => ty,
        other => panic!("variable {name} has no type: {other:?}"),
    }
}

fn is_constexpr(decl: &CstDecl) -> bool {
    match &decl.data {
        CstDeclData::Variable { is_constexpr, .. } => *is_constexpr,
        other => panic!("not a variable: {other:?}"),
    }
}

fn is_const(decl: &CstDecl) -> bool {
    match &decl.data {
        CstDeclData::Variable { is_const, .. } => *is_const,
        other => panic!("not a variable: {other:?}"),
    }
}

#[test]
fn constexpr_is_recorded_and_implies_const() {
    let decls = parse_c23("constexpr int n = 3; int constexpr m = n + 1;");
    for name in ["n", "m"] {
        let decl = variable(&decls, name);
        assert!(is_constexpr(decl), "{name} must be flagged constexpr");
        assert!(is_const(decl), "constexpr implies const");
    }
}

#[test]
fn explicit_const_next_to_constexpr_stays_on_the_base_type() {
    let decls = parse_c23("constexpr const char *p = 0;");
    let ty = variable_type(&decls, "p");
    assert!(ty.is_pointer);
    assert!(
        ty.subtype.as_deref().map_or(false, |t| t.is_const),
        "the explicit const belongs to the pointee, not the pointer"
    );
}

#[test]
fn constant_initializers_are_accepted() {
    // Literals, arithmetic over enumerators, earlier constexpr objects,
    // sizeof and aggregate initializers are all constant expressions.
    let decls = parse_c23(
        "\
enum { W = 4 };
constexpr int n = 3;
constexpr int m = (n * 2 + W) / 2;
constexpr unsigned long s = sizeof(int);
constexpr double d = 1.5;
struct Pair { int lo; int hi; };
constexpr struct Pair p = { 1, 2 };
constexpr int arr[3] = { 1, 2, 3 };
",
    );
    for name in ["n", "m", "s", "d", "p", "arr"] {
        assert!(is_constexpr(variable(&decls, name)), "{name}");
    }
}

#[test]
fn constexpr_names_follow_block_scope_and_shadowing() {
    let valid = parse_c23(
        "constexpr int value = 7; void f(void) { { constexpr int value = 2; constexpr int next = value + 1; } constexpr int after = value + 1; }",
    );
    assert_eq!(valid.len(), 2);

    for src in [
        "constexpr int value = 7; void f(void) { int value = 2; constexpr int next = value + 1; }",
        "constexpr int value = 7; void f(int value) { constexpr int next = value + 1; }",
        "void f(void) { { constexpr int inner = 2; } constexpr int outer = inner + 1; }",
        "void f(void) { constexpr int local = 2; } void g(void) { constexpr int next = local + 1; }",
    ] {
        let errors = parse_errors(src);
        assert!(
            errors.iter().any(|m| m.contains("must be initialized by a constant expression")),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn initializer_must_be_a_constant_expression() {
    for src in [
        "void f(void) { int n = 3; constexpr int x = n; }",
        "constexpr int x;",
        "int g = 1; constexpr int x = g;",
        "int f(void); constexpr int x = f();",
    ] {
        let errors = parse_errors(src);
        assert!(
            errors
                .iter()
                .any(|m| m.contains("must be initialized by a constant expression")),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn pointer_initializer_must_be_a_null_pointer_constant() {
    let decls = parse_c23(
        "\
constexpr int *a = 0;
constexpr int *b = nullptr;
constexpr int z = 0;
constexpr int *c = z;
",
    );
    assert!(variable_type(&decls, "a").is_pointer);

    for src in [
        "constexpr int *p = (int *)4;",
        "constexpr int *p = 1;",
        "void f(void) { int v; constexpr int *p = &v; }",
    ] {
        let errors = parse_errors(src);
        assert!(
            errors
                .iter()
                .any(|m| m.contains("pointer initializer is not null")),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn non_object_contexts_are_rejected() {
    let cases = [
        (
            "constexpr int f(void);",
            "only be used in variable declarations",
        ),
        (
            "void f(constexpr int x);",
            "function parameter cannot be constexpr",
        ),
        ("void f(void) { constexpr int x = 1; }", ""),
        (
            "struct S { constexpr int x; };",
            "type name does not allow constexpr specifier",
        ),
        ("typedef constexpr int T;", "typedef cannot be constexpr"),
    ];
    for (src, needle) in cases {
        if needle.is_empty() {
            // A local constexpr object is legal — make sure the shared case
            // list above stays honest.
            let _ = parse_c23(src);
            continue;
        }
        let errors = parse_errors(src);
        assert!(
            errors.iter().any(|m| m.contains(needle)),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn storage_class_and_qualifier_combinations_are_rejected() {
    let cases = [
        (
            "extern constexpr int g = 1;",
            "cannot combine 'constexpr' with 'extern'",
        ),
        (
            "void f(void) { auto constexpr int x = 1; }",
            "cannot combine 'constexpr' with 'auto'",
        ),
        (
            "constexpr _Thread_local int g = 1;",
            "cannot combine 'constexpr' with '_Thread_local'",
        ),
        (
            "constexpr volatile int v = 1;",
            "cannot be volatile-qualified",
        ),
        (
            "constexpr _Atomic(int) a = 1;",
            "cannot be _Atomic-qualified",
        ),
        (
            "constexpr volatile int arr[2] = { 1, 2 };",
            "cannot be volatile-qualified",
        ),
    ];
    for (src, needle) in cases {
        let errors = parse_errors(src);
        assert!(
            errors.iter().any(|m| m.contains(needle)),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn register_constexpr_is_accepted_and_auto_constexpr_is_rejected() {
    let _ = parse_c23("void f(void) { register constexpr int value = 3; (void)value; }");
    for src in [
        "void f(void) { auto constexpr int value = 3; }",
        "void f(void) { int auto constexpr value = 3; }",
    ] {
        let errors = parse_errors(src);
        assert!(
            errors
                .iter()
                .any(|m| m.contains("cannot combine 'constexpr' with 'auto'")),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn multi_declarator_constexpr_is_checked_per_declarator() {
    let errors = parse_errors("constexpr int a = 1, b;");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("constexpr variable 'b' must be initialized")),
        "{errors:?}"
    );

    let decls = parse_c23("constexpr int a = 1, b = 2;");
    assert!(is_constexpr(variable(&decls, "a")));
    assert!(is_constexpr(variable(&decls, "b")));
}

#[test]
fn default_dialect_keeps_constexpr_an_identifier() {
    let mut parser = tuzo_parser::Parser::new("int constexpr = 3;");
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    assert_eq!(unit.decls[0].name.as_deref(), Some("constexpr"));
    assert!(!is_constexpr(&unit.decls[0]));
}

#[test]
fn typeof_unqual_captures_its_spelling() {
    let decls = parse_c23("typeof_unqual(const int) a; __typeof_unqual__(volatile int) b;");
    for name in ["a", "b"] {
        let ty = variable_type(&decls, name);
        let spelled = ty.name.as_deref().expect("raw typeof spelling");
        assert!(
            spelled.starts_with("typeof_unqual(") || spelled.starts_with("__typeof_unqual__("),
            "{name}: {spelled}"
        );
    }
}

#[test]
fn default_dialect_keeps_typeof_unqual_an_identifier() {
    let mut parser = tuzo_parser::Parser::new("int typeof_unqual = 3;");
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    assert_eq!(unit.decls[0].name.as_deref(), Some("typeof_unqual"));
}
