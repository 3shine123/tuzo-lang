use tuzoc::ctype_probe::{predefined_macros, system_include_dirs};

fn main() {
    if let Ok(src) = std::env::var("TUZO_SRC") {
        let mut parser = tuzo_parser::parser::Parser::with_c_type_names(&src, &[], false);
        let _ = parser.parse_translation_unit();
        for d in parser.diagnostics() {
            println!("{}:{}: {:?} {}", d.line, d.col, d.severity, d.message);
        }
        println!("LAST={:?}", parser.last_error());
        return;
    }
    let header = std::env::args().nth(1).unwrap_or_else(|| "stdio.h".into());
    let cc = vec!["clang".to_string()];
    let arch = std::env::var("TUZO_ARCH").ok();
    let mut dirs = system_include_dirs(&cc, arch.as_deref());
    dirs.insert(0, ".".to_string());
    let prelude = predefined_macros(&cc, arch.as_deref());
    let source = format!("#include <{}>\n", header);
    if std::env::var("TUZO_PRE").is_ok() {
        let pre = tuzo_preprocessor::Preprocessor::process_c_header_with_prelude(
            &source,
            "<probe>",
            &dirs,
            &["__TUZO__"],
            &prelude,
        )
        .expect("preprocess");
        print!("{}", pre.resolved_tuzo);
        return;
    }
    let parsed = tuzoc::header_index::parse_included_headers_with_prelude(
        &source,
        "<probe>",
        &dirs,
        &["__TUZO__"],
        &prelude,
        &[],
        true,
    );
    for diagnostic in &parsed.diagnostics {
        if diagnostic.severity == tuzo_cst::Severity::Error {
            println!(
                "DIAG {}:{}:{}: {}",
                diagnostic.file, diagnostic.line, diagnostic.col, diagnostic.message
            );
        }
    }
}
