//! C23 standard attributes (`[[...]]`): group/item/namespace/argument token
//! tree structure and source spans. The GNU `__attribute__((...))` spelling is
//! a separate path and must stay untouched.

use cst::{
    CstAttributeDelimiter, CstAttributeGroup, CstAttributeToken, CstDecl, CstDeclData, CstDeclKind,
    CstStmtData, SourceMap, SourceRegistry, SpanOrigin,
};

fn parse(src: &str) -> Vec<CstDecl> {
    let mut parser = tuzo_parser::Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
}

fn parse_with_map(src: &str) -> Vec<CstDecl> {
    let mut registry = SourceRegistry::new();
    let file = registry.add("t.tuzo", src);
    let lines = src.lines().count().max(1) as u32;
    let map = SourceMap::from_regions(
        vec![cst::LineRegion {
            out_start: 1,
            out_end: lines,
            file,
            src_start: 1,
            origin: SpanOrigin::Source,
        }],
        registry,
    );
    let mut parser = tuzo_parser::Parser::new(src);
    parser.set_source_map(map);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
}

fn only(mut decls: Vec<CstDecl>, kind: CstDeclKind) -> CstDecl {
    decls.retain(|d| d.kind == kind);
    assert_eq!(decls.len(), 1, "expected exactly one {kind:?} decl");
    decls.pop().unwrap()
}

fn single_group(decl: &CstDecl) -> &CstAttributeGroup {
    assert_eq!(decl.std_attributes.len(), 1, "{:?}", decl.std_attributes);
    &decl.std_attributes[0]
}

#[test]
fn standard_attributes_are_gated_by_pure_c_dialect_only() {
    let src = "[[deprecated]] int x;\nint y;";

    let mut pure_c_c17 = tuzo_parser::Parser::new(src);
    pure_c_c17.set_pure_c(true);
    let unit = pure_c_c17
        .parse_translation_unit()
        .expect("translation unit");
    assert!(pure_c_c17.has_error());
    assert!(pure_c_c17.last_error().contains("require the C23 dialect"));
    assert!(unit
        .decls
        .iter()
        .any(|decl| decl.name.as_deref() == Some("y")));

    let mut pure_c_c23 = tuzo_parser::Parser::new(src);
    pure_c_c23.set_pure_c(true);
    pure_c_c23.set_c23_mode(true);
    let unit = pure_c_c23
        .parse_translation_unit()
        .expect("translation unit");
    assert!(!pure_c_c23.has_error(), "{}", pure_c_c23.last_error());
    assert!(unit
        .decls
        .iter()
        .any(|decl| decl.name.as_deref() == Some("x")));

    let mut tuzo_c17 = tuzo_parser::Parser::new(src);
    let unit = tuzo_c17.parse_translation_unit().expect("translation unit");
    assert!(!tuzo_c17.has_error(), "{}", tuzo_c17.last_error());
    assert!(unit
        .decls
        .iter()
        .any(|decl| decl.name.as_deref() == Some("x")));
}

#[test]
fn leading_attribute_on_variable_is_structured() {
    let decl = only(parse("[[deprecated]] int x;"), CstDeclKind::Variable);
    let group = single_group(&decl);
    assert_eq!(group.items.len(), 1);
    let item = &group.items[0];
    assert_eq!(item.namespace, None);
    assert_eq!(item.name, "deprecated");
    assert_eq!(item.arguments, None);
    // A standard attribute never leaks into the GNU spelling list.
    assert!(decl.attributes.is_empty(), "{:?}", decl.attributes);
    assert!(matches!(decl.data, CstDeclData::Variable { .. }));
}

#[test]
fn attribute_group_records_group_and_item_spans() {
    let decl = only(
        parse_with_map("[[deprecated]] int x;\n"),
        CstDeclKind::Variable,
    );
    let group = single_group(&decl);
    let span = group.span.expect("group span");
    assert_eq!(
        (span.start_line, span.start_col, span.end_line, span.end_col),
        (1, 1, 1, 15),
        "`[[deprecated]]` is columns 1..=14, exclusive end 15"
    );
    assert_eq!(span.origin, SpanOrigin::Source);

    let item_span = group.items[0].span.expect("item span");
    assert_eq!(
        (
            item_span.start_line,
            item_span.start_col,
            item_span.end_line,
            item_span.end_col
        ),
        (1, 3, 1, 13),
        "the item covers only `deprecated`"
    );
}

#[test]
fn comma_list_and_namespace_are_separate_items() {
    let decl = only(
        parse("[[deprecated, gnu::packed]] struct S { int x; };"),
        CstDeclKind::Struct,
    );
    let group = single_group(&decl);
    assert_eq!(group.items.len(), 2);
    assert_eq!(group.items[0].namespace, None);
    assert_eq!(group.items[0].name, "deprecated");
    assert_eq!(group.items[1].namespace.as_deref(), Some("gnu"));
    assert_eq!(group.items[1].name, "packed");
}

#[test]
fn argument_token_tree_keeps_literals_and_nested_groups() {
    let decl = only(
        parse("[[deprecated(\"use g\", 42, flag(1 + 2))]] void f(void);"),
        CstDeclKind::Function,
    );
    let group = single_group(&decl);
    let args = group.items[0]
        .arguments
        .as_ref()
        .expect("attribute arguments");
    assert_eq!(
        args,
        &vec![
            CstAttributeToken::Literal("\"use g\"".into()),
            CstAttributeToken::Punct(",".into()),
            CstAttributeToken::Literal("42".into()),
            CstAttributeToken::Punct(",".into()),
            CstAttributeToken::Identifier("flag".into()),
            CstAttributeToken::Group {
                delimiter: CstAttributeDelimiter::Parenthesis,
                tokens: vec![
                    CstAttributeToken::Literal("1".into()),
                    CstAttributeToken::Punct("+".into()),
                    CstAttributeToken::Literal("2".into()),
                ],
            },
        ]
    );
}

#[test]
fn trailing_function_attribute_is_recorded() {
    let decl = only(parse("void f(void) [[deprecated]];"), CstDeclKind::Function);
    assert_eq!(single_group(&decl).items[0].name, "deprecated");
}

#[test]
fn trailing_declarator_attribute_is_recorded() {
    let decl = only(parse("int x [[deprecated]];"), CstDeclKind::Variable);
    assert_eq!(single_group(&decl).items[0].name, "deprecated");
}

#[test]
fn standard_and_gnu_attributes_coexist_without_sharing_storage() {
    let decl = only(
        parse("[[deprecated]] __attribute__((unused)) int x;"),
        CstDeclKind::Variable,
    );
    assert_eq!(single_group(&decl).items[0].name, "deprecated");
    assert_eq!(decl.attributes, ["unused"]);
}

#[test]
fn gnu_attribute_behavior_is_unchanged() {
    let decl = only(
        parse("__attribute__((packed)) struct S { int x; };"),
        CstDeclKind::Struct,
    );
    assert_eq!(decl.attributes, ["packed"]);
    assert!(decl.std_attributes.is_empty());
}

#[test]
fn nested_message_send_is_not_an_attribute() {
    // `[[receiver selector] ...]` starts a message send, not `[[...]]`.
    let decls = parse("void f(void) { [[NPRunLoop mainRunLoop] run]; }");
    let body = match &decls[0].data {
        CstDeclData::Function {
            body: Some(body), ..
        } => body,
        other => panic!("expected a function body: {other:?}"),
    };
    let CstStmtData::Compound(stmts) = &body.data else {
        panic!("expected a compound statement");
    };
    assert!(
        matches!(stmts[0].data, CstStmtData::Expr(_)),
        "message send must stay an expression statement: {:?}",
        stmts[0]
    );
}

#[test]
fn attribute_at_statement_start_opens_a_declaration() {
    let decls = parse("void f(void) { [[deprecated]] int x; x = 1; }");
    let body = match &decls[0].data {
        CstDeclData::Function {
            body: Some(body), ..
        } => body,
        other => panic!("expected a function body: {other:?}"),
    };
    let CstStmtData::Compound(stmts) = &body.data else {
        panic!("expected a compound statement");
    };
    match &stmts[0].data {
        CstStmtData::Decl(decl) => {
            assert_eq!(decl.name.as_deref(), Some("x"));
            assert_eq!(single_group(decl).items[0].name, "deprecated");
        }
        other => panic!("attribute at statement start is not a declaration: {other:?}"),
    }
}

fn function_body_stmts(src: &str) -> Vec<cst::CstStmt> {
    let decls = parse(src);
    let body = match &decls[0].data {
        CstDeclData::Function {
            body: Some(body), ..
        } => body,
        other => panic!("expected a function body: {other:?}"),
    };
    match &body.data {
        CstStmtData::Compound(stmts) => stmts.clone(),
        other => panic!("expected a compound statement: {other:?}"),
    }
}

#[test]
fn empty_attribute_list_does_not_consume_a_nested_message_send() {
    let stmts = function_body_stmts("void f(id obj) { [[ ]]; [ [ /* empty */ ] ] return; [[obj get] run]; }");
    assert!(matches!(&stmts[0].data, CstStmtData::Attributed { attributes, statement: None }
        if attributes.len() == 1 && attributes[0].items.is_empty()));
    assert!(matches!(&stmts[1].data, CstStmtData::Attributed { attributes, statement: Some(inner) }
        if attributes[0].items.is_empty() && inner.kind == cst::CstStmtKind::Return));
    assert_eq!(stmts[2].kind, cst::CstStmtKind::Expr);
}

#[test]
fn attribute_declaration_is_a_statement() {
    // `[[fallthrough]];` is a C23 attribute-declaration: an attribute with no
    // statement, not a declaration (dropping it loses the fallthrough).
    let stmts = function_body_stmts("void f(void) { [[fallthrough]]; }");
    let CstStmtData::Attributed {
        attributes,
        statement: None,
    } = &stmts[0].data
    else {
        panic!("expected an attribute-declaration: {:?}", stmts[0]);
    };
    assert_eq!(attributes[0].items[0].name, "fallthrough");
}

#[test]
fn attribute_prefixed_statement_wraps_the_inner_statement() {
    let stmts = function_body_stmts("void f(void) { [[likely]] if (1) { } }");
    let CstStmtData::Attributed {
        attributes,
        statement: Some(inner),
    } = &stmts[0].data
    else {
        panic!("expected an attributed statement: {:?}", stmts[0]);
    };
    assert_eq!(attributes[0].items[0].name, "likely");
    assert_eq!(inner.kind, cst::CstStmtKind::If);
}

#[test]
fn attribute_prefixed_label_wraps_the_label() {
    let stmts = function_body_stmts("void f(void) { [[maybe_unused]] lbl: ; }");
    let CstStmtData::Attributed {
        attributes,
        statement: Some(inner),
    } = &stmts[0].data
    else {
        panic!("expected an attributed label: {:?}", stmts[0]);
    };
    assert_eq!(attributes[0].items[0].name, "maybe_unused");
    assert_eq!(inner.kind, cst::CstStmtKind::Label);
}
