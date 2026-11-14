//! Semantic view of C23 standard attributes.
//!
//! The parser keeps `[[...]]` as a structured token tree. This module turns
//! that syntax into a closed set of meanings so later stages (checker, layout,
//! codegen, TUIR) never have to spell-match attribute text again. The raw
//! argument tokens are retained for the stage that needs their value
//! (for example `[[gnu::aligned(16)]]`).
//!
//! C23 permits an implementation to ignore any attribute. Attributes that only
//! request diagnostics or optimizer hints therefore have no runtime lowering;
//! codegen still regenerates them as canonical C23 from this semantic kind
//! (the Tuzo checker owns the diagnostics). Layout attributes
//! (`packed`/`aligned`) do change observable behavior and are also consumed by
//! the layout engine.

use tuzo_cst::{CstAttribute, CstAttributeGroup, CstAttributeToken, SourceSpan};

/// What an attribute means, independent of how it is spelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StdAttrKind {
    /// `deprecated`: uses should warn; no runtime effect.
    Deprecated,
    /// `maybe_unused`: suppress unused-entity diagnostics.
    MaybeUnused,
    /// `nodiscard`: discarding the result should warn.
    Nodiscard,
    /// `noreturn`: the function does not return.
    Noreturn,
    /// `fallthrough`: the current `case` intentionally falls through.
    Fallthrough,
    /// `nonnull`: null arguments violate the function contract.
    Nonnull,
    /// `likely` / `unlikely`: branch-probability hints.
    Likely,
    Unlikely,
    /// `unsequenced` / `reproducible`: optimization contracts.
    Unsequenced,
    Reproducible,
    /// GNU/Clang `packed`: drop aggregate padding.
    Packed,
    /// GNU/Clang `aligned`: override aggregate/member alignment.
    Aligned,
    /// Any other `gnu::` / `__gnu__` attribute, kept by name.
    Gnu,
    /// Any other `clang::` / `__clang__` attribute, kept by name.
    Clang,
    /// Unknown or vendor attribute: valid C23, ignored by this compiler.
    Unknown,
}

/// One resolved attribute item, with its source span and argument tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StdAttr {
    pub kind: StdAttrKind,
    /// Attribute name as written, with surrounding `__` left intact.
    pub name: String,
    /// Normalized namespace (`gnu`, `clang`) when one was present.
    pub namespace: Option<String>,
    pub arguments: Option<Vec<CstAttributeToken>>,
    pub span: Option<SourceSpan>,
}

impl StdAttr {
    /// Whether this attribute changes memory layout. Those cannot be dropped
    /// by a backend: the layout engine must model them and codegen must
    /// preserve the resulting offsets.
    pub fn affects_layout(&self) -> bool {
        matches!(self.kind, StdAttrKind::Packed | StdAttrKind::Aligned)
    }

    /// Whether this attribute is purely a diagnostic or optimizer request.
    /// C23 explicitly allows ignoring these, so they need no runtime lowering;
    /// codegen still emits their canonical C23 spelling.
    pub fn is_inert(&self) -> bool {
        matches!(
            self.kind,
            StdAttrKind::Deprecated
                | StdAttrKind::MaybeUnused
                | StdAttrKind::Nodiscard
                | StdAttrKind::Noreturn
                | StdAttrKind::Fallthrough
                | StdAttrKind::Nonnull
                | StdAttrKind::Likely
                | StdAttrKind::Unlikely
                | StdAttrKind::Unsequenced
                | StdAttrKind::Reproducible
        )
    }

    /// Integer alignment for `aligned(N)`, when the argument is a plain
    /// integer literal. Constant-expression evaluation belongs to the checker;
    /// this covers the form the layout engine can already model.
    pub fn align_value(&self) -> Option<u64> {
        let arguments = self.arguments.as_ref()?;
        match arguments.first()? {
            CstAttributeToken::Literal(text) => text.parse().ok(),
            CstAttributeToken::Identifier(text) => text.parse().ok(),
            _ => None,
        }
    }

    /// String message of `deprecated("...")`, if present.
    pub fn message(&self) -> Option<String> {
        let arguments = self.arguments.as_ref()?;
        match arguments.first()? {
            CstAttributeToken::Literal(text) => {
                Some(text.trim_matches('"').to_string())
            }
            _ => None,
        }
    }
}

fn normalize_namespace(namespace: &str) -> Option<&'static str> {
    match namespace {
        "gnu" | "__gnu__" => Some("gnu"),
        "clang" | "__clang__" => Some("clang"),
        _ => None,
    }
}

fn strip_underscores(name: &str) -> &str {
    name.trim_matches('_')
}

/// Resolve one parsed attribute item.
pub fn resolve_attribute(item: &CstAttribute) -> StdAttr {
    let namespace = item
        .namespace
        .as_deref()
        .and_then(normalize_namespace)
        .map(str::to_string);
    let bare = strip_underscores(&item.name);
    let kind = match namespace.as_deref() {
        Some("gnu") | Some("clang") => match bare {
            "packed" => StdAttrKind::Packed,
            "aligned" => StdAttrKind::Aligned,
            _ if namespace.as_deref() == Some("gnu") => StdAttrKind::Gnu,
            _ => StdAttrKind::Clang,
        },
        _ => match bare {
            "deprecated" => StdAttrKind::Deprecated,
            "maybe_unused" => StdAttrKind::MaybeUnused,
            "nodiscard" => StdAttrKind::Nodiscard,
            "noreturn" => StdAttrKind::Noreturn,
            "fallthrough" => StdAttrKind::Fallthrough,
            "nonnull" => StdAttrKind::Nonnull,
            "likely" => StdAttrKind::Likely,
            "unlikely" => StdAttrKind::Unlikely,
            "unsequenced" => StdAttrKind::Unsequenced,
            "reproducible" => StdAttrKind::Reproducible,
            _ => StdAttrKind::Unknown,
        },
    };
    StdAttr {
        kind,
        name: item.name.clone(),
        namespace,
        arguments: item.arguments.clone(),
        span: item.span,
    }
}

/// Resolve every item in every group, preserving source order.
pub fn resolve_groups(groups: &[CstAttributeGroup]) -> Vec<StdAttr> {
    groups
        .iter()
        .flat_map(|group| group.items.iter())
        .map(resolve_attribute)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(namespace: Option<&str>, name: &str) -> CstAttribute {
        CstAttribute {
            namespace: namespace.map(str::to_string),
            name: name.to_string(),
            arguments: None,
            span: None,
        }
    }

    #[test]
    fn standard_names_map_to_meanings() {
        assert_eq!(
            resolve_attribute(&attr(None, "deprecated")).kind,
            StdAttrKind::Deprecated
        );
        assert_eq!(
            resolve_attribute(&attr(None, "nodiscard")).kind,
            StdAttrKind::Nodiscard
        );
        assert_eq!(
            resolve_attribute(&attr(None, "likely")).kind,
            StdAttrKind::Likely
        );
        assert_eq!(
            resolve_attribute(&attr(None, "__deprecated__")).kind,
            StdAttrKind::Deprecated
        );
    }

    #[test]
    fn gnu_layout_attributes_are_semantic() {
        let packed = resolve_attribute(&attr(Some("gnu"), "packed"));
        assert_eq!(packed.kind, StdAttrKind::Packed);
        assert!(packed.affects_layout());
        let aligned = resolve_attribute(&attr(Some("__gnu__"), "__aligned__"));
        assert_eq!(aligned.kind, StdAttrKind::Aligned);
        assert_eq!(aligned.namespace.as_deref(), Some("gnu"));
    }

    #[test]
    fn vendor_and_unknown_are_not_inert_standard_attrs() {
        let gnu = resolve_attribute(&attr(Some("gnu"), "visibility"));
        assert_eq!(gnu.kind, StdAttrKind::Gnu);
        assert!(!gnu.is_inert());
        let unknown = resolve_attribute(&attr(None, "vendor_thing"));
        assert_eq!(unknown.kind, StdAttrKind::Unknown);
        assert!(!unknown.is_inert());
    }
}
