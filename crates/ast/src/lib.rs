// Dead code is a build failure, not a warning: a function nobody calls is
// either a bug or a leftover, and both should surface at compile time rather
// than rot unnoticed. Mark intentional exceptions with #[allow(dead_code)]
// and a comment saying who will use it.
#![deny(dead_code)]
pub mod ast;

pub use ast::*;

pub fn free_function_link_name(name: &str, c_linkage: bool) -> String {
    match name.rsplit_once("::") {
        Some((_, leaf)) if c_linkage => leaf.to_owned(),
        Some((namespace, leaf)) => {
            let mut symbol = String::new();
            for component in namespace.split("::") {
                symbol.push_str("N_");
                symbol.push_str(component);
                symbol.push('$');
            }
            symbol.push_str("F_");
            symbol.push_str(leaf);
            symbol
        }
        None => name.to_owned(),
    }
}
