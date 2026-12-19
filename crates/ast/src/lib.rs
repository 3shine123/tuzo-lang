// Dead code is a build failure, not a warning: a function nobody calls is
// either a bug or a leftover, and both should surface at compile time rather
// than rot unnoticed. Mark intentional exceptions with #[allow(dead_code)]
// and a comment saying who will use it.
#![deny(dead_code)]
pub mod ast;

pub use ast::*;

pub fn value_method_link_name(tag: &str, selector: &str) -> String {
    value_method_link_name_for_kind(tag, selector, false)
}

pub fn value_method_link_name_for_kind(tag: &str, selector: &str, is_class_method: bool) -> String {
    let (namespace, leaf) = match tag.rsplit_once("::") {
        Some((namespace, leaf)) => (namespace, leaf),
        None => ("", tag),
    };
    let mut symbol = String::new();
    if !namespace.is_empty() {
        for component in namespace.split("::") {
            symbol.push_str("N_");
            symbol.push_str(component);
            symbol.push('$');
        }
    }
    let mut parts = selector.split(':');
    let first = parts.next().unwrap_or("");
    let arity = selector.bytes().filter(|&byte| byte == b':').count();
    let kind = if is_class_method { "CM" } else { "IM" };
    symbol.push_str(&format!("ST_{leaf}${kind}_{first}$A_{arity}"));
    if arity > 0 {
        for label in parts.take(arity - 1) {
            symbol.push_str("$A_");
            symbol.push_str(label);
        }
    }
    symbol
}

#[cfg(test)]
mod tests {
    use super::value_method_link_name;

    #[test]
    fn value_method_link_names_use_struct_owner_segments() {
        assert_eq!(
            value_method_link_name("Point", "length"),
            "ST_Point$IM_length$A_0"
        );
        assert_eq!(
            value_method_link_name("Geo::Point", "moveTo:with:"),
            "N_Geo$ST_Point$IM_moveTo$A_2$A_with"
        );
    }
}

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

/// The AST keeps C string literals in their source spelling (the C backend
/// re-emits them verbatim); byte-oriented backends need the decoded bytes.
pub fn decode_string_bytes(value: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        let Some(esc) = chars.next() else { break };
        match esc {
            'a' => bytes.push(7),
            'b' => bytes.push(8),
            'f' => bytes.push(12),
            'n' => bytes.push(10),
            'r' => bytes.push(13),
            't' => bytes.push(9),
            'v' => bytes.push(11),
            '\\' | '\'' | '"' | '?' => bytes.push(esc as u8),
            'x' => {
                let mut value = 0u32;
                let mut digits = 0;
                while let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                    chars.next();
                    value = value.wrapping_mul(16).wrapping_add(digit);
                    digits += 1;
                }
                if digits == 0 {
                    bytes.push(b'x');
                } else {
                    bytes.push(value as u8);
                }
            }
            '0'..='7' => {
                let mut value = esc.to_digit(8).unwrap();
                for _ in 0..2 {
                    match chars.peek().and_then(|c| c.to_digit(8)) {
                        Some(digit) => {
                            chars.next();
                            value = value * 8 + digit;
                        }
                        None => break,
                    }
                }
                bytes.push(value as u8);
            }
            'u' | 'U' => {
                let width = if esc == 'u' { 4 } else { 8 };
                let mut value = 0u32;
                let mut taken = 0;
                while taken < width {
                    match chars.peek().and_then(|c| c.to_digit(16)) {
                        Some(digit) => {
                            chars.next();
                            value = value.wrapping_mul(16).wrapping_add(digit);
                            taken += 1;
                        }
                        None => break,
                    }
                }
                match char::from_u32(value).filter(|_| taken > 0) {
                    Some(ch) => {
                        let mut buf = [0u8; 4];
                        bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    None => {
                        bytes.push(b'\\');
                        bytes.push(esc as u8);
                    }
                }
            }
            other => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    bytes
}
