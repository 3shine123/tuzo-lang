//! Parser error recovery.
//!
//! Before these tests, `consume()` advanced past the token it failed to match.
//! For a missing `;` that ate the *next* declaration's leading token
//! (`int b = 2` lost its `int`, the remnant `b = 2` parsed as a harmless
//! assignment), so every second error stayed hidden — a 5-line file of missing
//! semicolons reported 3 errors instead of 5. The fix leaves the offending
//! token in place and lets the recovery loops in `parse_translation_unit` /
//! `parse_compound_statement` resync.

use tuzo_parser::Parser;

#[test]
fn implementation_superclass_warns_without_consuming_the_next_declaration() {
    let source = "@interface Child : Parent @end\n\
                  @implementation Child : Parent @end\n\
                  @interface Other @end\n\
                  @implementation Other @end\n";
    let mut parser = Parser::new(source);
    let unit = parser.parse_translation_unit().unwrap();
    assert_eq!(unit.decls.len(), 4);
    assert_eq!(parser.error_count(), 0);
    let [diagnostic] = parser.diagnostics() else {
        panic!("expected one warning, got {:?}", parser.diagnostics());
    };
    assert_eq!(diagnostic.severity.as_str(), "warning");
    assert_eq!((diagnostic.line, diagnostic.col), (2, 23));
    assert_eq!(diagnostic.message, "class implementation may not have super class");
}

#[test]
fn braced_initializers_report_missing_elements_and_keep_parsing() {
    for (initializer, column) in [("{ 1, , 2 }", 17), ("{ , }", 14), ("{ [0] = , 2 }", 20)] {
        let source = format!("int a[2] = {initializer};\nint b = 3;\n");
        let mut parser = Parser::new(&source);
        let unit = parser.parse_translation_unit().unwrap();
        let diagnostic = parser.last_error();
        assert_eq!(parser.error_count(), 1, "{diagnostic}");
        assert!(diagnostic.contains(&format!("1:{column}")), "{diagnostic}");
        assert!(diagnostic.contains("expected expression"), "{diagnostic}");
        assert_eq!(unit.decls.len(), 2);
    }

    let mut parser = Parser::new("int a[2] = { 1, 2, };\nint b[2] = {};\n");
    parser.parse_translation_unit().unwrap();
    assert_eq!(parser.error_count(), 0, "{}", parser.last_error());
}

/// Every missing `;` must produce exactly one error, at the right line.
#[test]
fn missing_semicolons_report_one_error_per_line() {
    let src = "int a = 1\nint b = 2\nint c = 3\nint d = 4\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(
        p.error_count(),
        4,
        "expected one error per missing ';', got:\n{err}"
    );
    assert!(err.contains("1:"), "line 1 missing from:\n{err}");
    assert!(err.contains("2:"), "line 2 missing from:\n{err}");
    assert!(err.contains("3:"), "line 3 missing from:\n{err}");
    assert!(err.contains("4:"), "line 4 missing from:\n{err}");
}

/// Inside a function body the same contract holds, and the stray `}`
/// / EOF cascades the old advance-on-error produced must not appear.
#[test]
fn missing_semicolons_in_body_report_one_error_per_line() {
    let src = "int main() {\n    int a = 1\n    int b = 2\n    int c = 3\n    return 0\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(
        p.error_count(),
        4,
        "expected one error per missing ';', got:\n{err}"
    );
    assert!(
        !err.contains("expected '}'"),
        "cascading '}}' error leaked:\n{err}"
    );
    assert!(
        !err.contains("got EOF"),
        "cascading EOF error leaked:\n{err}"
    );
}

/// A missing `;` before a message send is reported on the line that is missing
/// it, at the end of the statement — not as a subscript error on the next line.
///
/// `[receiver selector]` is the dominant bracketed form in Tuzo, and after a
/// forgotten `;` the next line's send used to be read as `expr[…`: the user saw
/// "expected ']' after subscript" on the *next* line, no error at all on the line
/// they broke, and a fragment's missing `;` reported twice at one position.
/// clang reports exactly one error here, at `2:20`.
#[test]
fn a_missing_semicolon_before_a_message_send_points_at_the_send() {
    let src =
        "int main(void) {\n    [sysLog release]\n    [userConfig release];\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(
        p.error_count(),
        1,
        "one mistake must produce one error:\n{err}"
    );
    assert!(
        err.contains("2:"),
        "the error must point at line 2, the one missing the ';':\n{err}"
    );
    assert!(
        !err.contains("subscript"),
        "the next line's send was read as a subscript:\n{err}"
    );
    assert!(
        !err.contains("3:"),
        "a recovery fragment on line 3 produced its own error:\n{err}"
    );
}

/// The guard above must not cost real subscripts anything.
#[test]
fn subscripts_still_parse() {
    let src = "int f(int i);\n\
               int main(void) {\n\
               \x20   int a[4];\n\
               \x20   int b[2];\n\
               \x20   a[0] = a[i + 1];\n\
               \x20   a[f(i)] = a[b[0]];\n\
               \x20   return a[1];\n\
               }\n";
    let mut p = Parser::new(src);
    let unit = p.parse_translation_unit().expect("parse");
    assert_eq!(
        p.error_count(),
        0,
        "subscripts must still parse:\n{}",
        p.last_error()
    );
    assert_eq!(unit.decls.len(), 2);
}

/// …and a genuinely unterminated subscript still says so — clang's bare
/// `expected ']'`, caret in the hole (at the `;`, not the token before it).
#[test]
fn an_unterminated_subscript_still_reports_the_bracket() {
    let src = "int main(void) {\n    int a[4];\n    a[0;\n    return 1;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert!(err.contains("expected ']'"), "got:\n{err}");
    assert!(
        err.contains("3:8"),
        "the caret must sit at the ';' (3:8):\n{err}"
    );
}

/// Recovery must not corrupt a correct file: a mixed file (one bad line in the
/// middle) still parses every good declaration around it.
#[test]
fn recovery_preserves_good_declarations() {
    let src = "int a = 1;\nint b = 2\nint c = 3;\n";
    let mut p = Parser::new(src);
    let unit = p.parse_translation_unit().unwrap();
    assert_eq!(
        p.error_count(),
        1,
        "only line 2 is bad:\n{}",
        p.last_error()
    );
    let names: Vec<_> = unit.decls.iter().filter_map(|d| d.name.clone()).collect();
    assert!(names.contains(&"a".to_string()), "a lost: {names:?}");
    assert!(names.contains(&"c".to_string()), "c lost: {names:?}");
}

/// A clean file must parse with zero errors and zero recovery interference.
#[test]
fn clean_file_parses_with_no_errors() {
    let src = "int a = 1;\nint b = 2;\nint main() { return 0; }\n";
    let mut p = Parser::new(src);
    let unit = p.parse_translation_unit().unwrap();
    assert_eq!(p.error_count(), 0, "{}", p.last_error());
    assert_eq!(
        unit.decls.len(),
        3,
        "expected 3 decls, got {}",
        unit.decls.len()
    );
}

/// A literal with no closing quote is reported *at the quote*, and the code
/// after it still parses.
///
/// The lexer used to scan on for the next `"` anywhere in the buffer, so a
/// forgotten quote in a file that inlines `#import`s — thousands of lines of
/// Foundation — produced a single error pointing at the end of the file and
/// swallowed every diagnostic under it. A raw newline now ends the literal
/// exactly as it does in C, so clang's message lands on the quote itself, and
/// what follows keeps its own errors.
#[test]
fn a_missing_closing_quote_is_reported_at_the_quote() {
    let src =
        "int main(void) {\n    printf(\"widget tag: %s\\n, [w objectTag]);\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(
        p.error_count(),
        1,
        "one mistake must produce one error:\n{err}"
    );
    assert!(err.contains("missing terminating '\"' character"), "{err}");
    assert!(
        err.contains("2:12"),
        "the error must point at the quote on line 2:\n{err}"
    );
    assert!(
        !err.contains("3:"),
        "a recovery fragment on line 3 reported its own error:\n{err}"
    );
}

/// A literal that runs on past the end of its line is not a literal: C ends it
/// at the newline, and so must we.
///
/// Accepting it here was worse than a wrong message: the `.tuzo` parsed, we
/// emitted C containing a raw newline inside a string, and only the C compiler
/// refused — a file the editor showed as clean until it was built.
#[test]
fn a_literal_spanning_a_newline_is_rejected() {
    let src = "int main(void) {\n    printf(\"a\nb\");\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert!(
        err.contains("missing terminating '\"' character"),
        "a literal across a newline must be rejected:\n{err}"
    );
}

/// A missing expression after an operator: clang's `expected_expression`.
///
/// Before this fix the empty parse propagated through the `?` in silence, so
/// `int a =;` produced zero diagnostics and only the C compiler ever saw the
/// hole. Every position where an operator has already been consumed — and an
/// expression is therefore required — now reports exactly one error, on the
/// unexpected token (the sites: initializers, assignment RHS, the ten binary
/// levels, and both ternary branches).
#[test]
fn a_missing_initializer_expression_is_reported() {
    let src = "int main(void) {\n    int a =;\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(
        p.error_count(),
        1,
        "one mistake must produce one error:\n{err}"
    );
    assert!(err.contains("expected expression"), "{err}");
    assert!(
        err.contains("2:12"),
        "the error must point at the ';' on line 2:\n{err}"
    );
    assert!(
        !err.contains("3:"),
        "a recovery fragment on line 3 reported its own error:\n{err}"
    );
}

/// Every binary operator level — plus a compound assignment — reports its
/// missing operand: one error per broken line, none cascaded, and the clean
/// lines between them stay clean.
#[test]
fn a_missing_binary_operand_is_reported_per_operator() {
    let src = "int main(void) {\n\
               \x20   int a = 1 +;\n\
               \x20   int b = 2 *;\n\
               \x20   int c = 3 <<;\n\
               \x20   int d = 4 <;\n\
               \x20   int e = 5 ==;\n\
               \x20   int f = 6 &;\n\
               \x20   int g = 7 ^;\n\
               \x20   int h = 8 |;\n\
               \x20   int i = 9 &&;\n\
               \x20   int j = 10 ||;\n\
               \x20   int k;\n\
               \x20   k +=;\n\
               \x20   return 0;\n\
               }\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(p.error_count(), 11, "one error per broken line:\n{err}");
    for line in 2..=11 {
        assert!(
            err.contains(&format!("{line}:")),
            "line {line} missing from:\n{err}"
        );
    }
    assert!(
        err.contains("13:"),
        "the compound assignment (line 13) missing:\n{err}"
    );
    assert!(
        !err.contains("12:"),
        "line 12 is clean and must not report:\n{err}"
    );
}

/// Both ternary branches are required expressions.
#[test]
fn missing_ternary_branches_are_reported() {
    let src = "int main(void) {\n    int a = 1 ? : 2;\n    int b = 1 ? 2 : ;\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(p.error_count(), 2, "one error per broken branch:\n{err}");
    assert_eq!(
        err.matches("expected expression").count(),
        2,
        "both errors must name the missing expression:\n{err}"
    );
    assert!(err.contains("2:"), "line 2 (true branch) missing:\n{err}");
    assert!(err.contains("3:"), "line 3 (false branch) missing:\n{err}");
}

/// The positions where an empty expression is *legal* — before an operator,
/// where the callers guard with lookahead — must stay clean.
#[test]
fn legitimate_empty_positions_still_parse() {
    let src = "int main(void) {\n    int a = 1, b = 2;\n    for (;;) { break; }\n    if (a) { return b; }\n    return 0;\n}\n";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    assert_eq!(p.error_count(), 0, "{}", p.last_error());
}

/// The same family beyond the operator levels: a consumed syntactic piece
/// makes an expression required — a cast's operand, a comma operator's second
/// operand, a subscript's index, a case label's constant (head and the
/// multi-value comma list), and a call argument after its comma. Each hole
/// reports once, at the token standing in its place. Before this fix these
/// were worse than silent: the parse filled a synthesized `0`, so `(int);`
/// meant `(int)0` and `a[] = 1;` meant `a[0] = 1;`.
#[test]
fn a_missing_expression_after_a_consumed_piece_is_reported() {
    let src = "\
int f(int x);
int main(void) {
    int a = (int);
    int b = (1, );
    int c[2]; c[] = 1;
    switch (0) { case : break; }
    switch (0) { case 1,: break; }
    f(1,);
    return 0;
}
";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    let err = p.last_error();
    assert_eq!(p.error_count(), 6, "one error per hole:\n{err}");
    for line in 3..=8 {
        assert!(
            err.contains(&format!("{line}:")),
            "line {line} missing from:\n{err}"
        );
    }
    assert_eq!(
        err.matches("expected expression").count(),
        6,
        "every error must name the missing expression:\n{err}"
    );
}

/// The list-shaped positions that DO allow an empty slot stay clean: a
/// trailing comma in an initializer list, a zero-argument call, a valid case
/// label, and the statement-level omissions (`for(;;)`).
#[test]
fn legal_trailing_commas_and_empty_calls_still_parse() {
    let src = "\
int f(int x);
int g(void);
int main(void) {
    int a[] = {1,};
    int b[] = {1,2,};
    switch (0) { case 0: break; }
    f(1);
    g();
    for (;;) { break; }
    return 0;
}
";
    let mut p = Parser::new(src);
    let _ = p.parse_translation_unit().unwrap();
    assert_eq!(p.error_count(), 0, "{}", p.last_error());
}

#[test]
fn removed_method_modifiers_report_once_and_recover() {
    let spellings = [
        "- (async int)",
        "+ (async int)",
        "- (final int)",
        "+ (final int)",
        "- (final async int)",
        "+ (async /* comment */ final int)",
        "- final (async int)",
        "+ async (final int)",
        "- final async (final async const int)",
    ];
    let mut source = String::from("@interface Probe\n");
    for (i, spelling) in spellings.iter().enumerate() {
        source.push_str(&format!("{spelling}method{i};\n"));
    }
    source.push_str("- (int)good;\n@end\nint next;\n");
    let mut parser = Parser::new(&source);
    let unit = parser.parse_translation_unit().unwrap();
    assert_eq!(parser.error_count(), spellings.len(), "{}", parser.last_error());
    for (i, (diagnostic, spelling)) in parser.diagnostics().iter().zip(spellings).enumerate() {
        assert_eq!((diagnostic.line, diagnostic.col), (i + 2, spelling.find('(').unwrap() + 2));
        assert!(diagnostic.message.contains("before '('"));
    }
    assert_eq!(unit.decls.len(), 2);
    let cst::CstDeclData::Class { methods, .. } = &unit.decls[0].data else {
        panic!("expected interface");
    };
    assert_eq!(methods.len(), spellings.len() + 1);
}

#[test]
fn method_modifiers_leave_contextual_return_type_names_alone() {
    let source = r#"
typedef int async;
typedef int final;
@interface Probe
- (async)plain;
+ (final *)pointer;
- (async const *)qualified;
+ (final volatile)qualifiedClass;
- final async (async)leading;
+ final async (final)leadingClass;
- (final)async;
+ (async)combine:(int)async async:(int)other;
@end
async int leading_function(void);
int use_block(int async) { int (^block)(void) = ^{ return async; }; return block(); }
"#;
    let mut parser = Parser::new(source);
    parser.parse_translation_unit().unwrap();
    assert_eq!(parser.error_count(), 0, "{}", parser.last_error());
}

#[test]
fn trailing_async_is_rejected_at_the_modifier_and_declarations_recover() {
    use cst::CstDeclData::{Class, Function, Method};

    let source = "\
@interface Probe
- (int)read:(int)x const async throws(int);
+ (int)prepare async;
- final async (int)prefixed async;
@end
@implementation Probe
- (int)read:(int)x const throws(int) async { return x; }
+ (int)prepare async throws { return 1; }
@end
int calculate(void) async throws(int);
int calculate(void) throws(int) async { return 1; }
int next(void) { return 2; }
";
    let mut parser = Parser::new(source);
    let unit = parser.parse_translation_unit().unwrap();
    let bad_lines = [2, 3, 4, 7, 8, 10, 11];
    assert_eq!(parser.error_count(), bad_lines.len(), "{}", parser.last_error());
    for (diagnostic, line) in parser.diagnostics().iter().zip(bad_lines) {
        let col = source.lines().nth(line - 1).unwrap().rfind("async").unwrap() + 1;
        assert_eq!(
            (diagnostic.line, diagnostic.col, diagnostic.end_col),
            (line, col, Some(col + 5))
        );
        assert!(diagnostic.message.contains("trailing 'async' is no longer supported"));
        let expected = if line < 10 {
            "method return-type parentheses"
        } else {
            "function return type"
        };
        assert!(diagnostic.message.contains(expected));
    }

    // Recovery keeps the declarations, bodies and throws annotations but never
    // turns a rejected suffix into an async marker.
    let [interface, implementation, declaration, definition, next] = unit.decls.as_slice() else {
        panic!("expected to recover all five declarations");
    };
    let (Class { methods: declared, .. }, Class { methods: defined, .. }) =
        (&interface.data, &implementation.data)
    else {
        panic!("expected interface and implementation");
    };
    assert_eq!((declared.len(), defined.len()), (3, 2));
    for (method, has_body, has_throws, async_marker) in [
        (&declared[0], false, true, false),
        (&declared[1], false, false, false),
        (&declared[2], false, false, true),
        (&defined[0], true, true, false),
        (&defined[1], true, true, false),
    ] {
        let Method {
            body,
            throws,
            async_marker: marker,
            ..
        } = &method.data else {
            panic!("expected method");
        };
        assert_eq!(
            (body.is_some(), throws.is_some(), *marker),
            (has_body, has_throws, async_marker)
        );
    }
    assert!(matches!(
        &declaration.data,
        Function { body: None, throws: Some(_), async_marker: false, .. }
    ));
    assert!(matches!(
        &definition.data,
        Function { body: Some(_), throws: Some(_), async_marker: false, .. }
    ));
    assert_eq!(next.name.as_deref(), Some("next"));
}
