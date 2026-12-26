//! A symbol index built from the elaborated AST, for the requests that ask
//! *about* the code instead of reporting problems in it:
//! `textDocument/documentSymbol` (the outline) and `textDocument/definition`.
//!
//! Two rules keep this honest:
//!
//! - Positions come from the shared model only. Every node's `(line, col)` /
//!   `(end_line, end_col)` goes through [`SourceMap::span_from_node`], and the
//!   resulting span is projected with [`SourceSpan::to_lsp_range`] — the same
//!   single crossing into UTF-16 the diagnostics use. Nothing here derives a
//!   column of its own.
//! - A declaration without a source origin is not indexed. Passes synthesize
//!   nodes (`line == 0`), and a symbol nobody can point at would force an
//!   invented range; those are dropped instead.
//!
//! Indexed today: classes, categories, protocols, methods, properties, ivars,
//! functions, file-scope variables, typedefs, structs/unions, enums and
//! namespaces (nested). Forward declarations are skipped — they are not
//! definitions. Enum members, protocol method lists and local variables are not
//! indexed: the AST drops their positions, and a jump target without a position
//! is worse than no jump target.
//!
//! Because `#import` is inlined, the AST of a file that imports Foundation also
//! contains Foundation's declarations. That is a feature for lookups (you can
//! jump from your code into a header) and is filtered out of the outline by
//! path.

use std::collections::{BTreeSet, HashMap, HashSet};

use ast::{
    AstDecl, AstDeclData, AstDesignator, AstExpr, AstExprData, AstStmt, AstStmtData, AstType,
    AstTypedVariadicParam, AstUnit, AstUsing,
};
use cst::source_map::{LspPosition, LspRange, SourceMap, SourceSpan};
use cst::{CstAttributeToken, CstParam, CstType, TypePrim};
use serde_json::{json, Value};

use crate::same_file;

/// LSP `SymbolKind` numbers (the wire values of `vscode.SymbolKind`).
pub(crate) mod kind {
    pub const NAMESPACE: u8 = 3;
    /// Classes, categories and typedefs: LSP has no alias kind, so a typedef is
    /// a `Class` with a `typedef` detail (clangd does the same).
    pub const CLASS: u8 = 5;
    pub const METHOD: u8 = 6;
    pub const PROPERTY: u8 = 7;
    pub const FIELD: u8 = 8;
    pub const ENUM: u8 = 10;
    pub const INTERFACE: u8 = 11;
    pub const FUNCTION: u8 = 12;
    pub const VARIABLE: u8 = 13;
    pub const STRUCT: u8 = 23;
}

/// One indexed declaration. The tree answers the outline; the flattened map
/// answers definition lookups.
#[derive(Debug, Clone)]
pub struct Symbol {
    /// Name to display (namespace prefixes stripped when the container already
    /// shows them; a category reads `Dog (Tricks)`).
    pub name: String,
    /// Name a definition lookup answers to: the fully-qualified spelling for
    /// namespaced declarations, the selector for methods.
    pub lookup: String,
    /// LSP `SymbolKind` number.
    pub kind: u8,
    /// Short signature line, LSP `detail`.
    pub detail: String,
    /// Enclosing symbol name, LSP `containerName`.
    pub container: Option<String>,
    /// File the declaration lives in.
    pub path: String,
    /// LSP range covering the whole declaration.
    pub range: LspRange,
    /// Nested declarations (members of a class, decls of a namespace).
    pub children: Vec<Symbol>,
}

/// A declaration that can be jumped to, hovered, or completed with.
#[derive(Debug, Clone)]
pub struct Location {
    /// Declared name as the index keys it (a selector for methods).
    pub name: String,
    /// LSP `SymbolKind` number.
    pub kind: u8,
    /// Short signature line, LSP `detail`.
    pub detail: String,
    pub container: Option<String>,
    pub path: String,
    pub range: LspRange,
}

/// A struct/union field at its declaration site. Fields are not indexed as
/// symbols (the symbol tree carries aggregates, not their members), so hover
/// locates the cursor inside the **host aggregate's** extent and answers from
/// the computed layout keyed by `struct_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRef {
    /// The aggregate's name as written — the key into [`SymbolIndex::layouts`].
    pub struct_name: String,
    pub is_union: bool,
    pub path: String,
    /// The host aggregate's extent: what the cursor must sit inside. A field's
    /// own span is unreliable across declarator shapes (a fn-pointer's
    /// line/col lands on the trailing token, not the name), so matching is by
    /// name within the host range instead.
    pub range: LspRange,
    /// The field's own declaration line (1-based, document-local), for the
    /// card's snippet and provenance.
    pub line: u32,
}

/// One completion candidate: a name the index knows, with what it is.
///
/// `kind` is an **LSP `CompletionItemKind`**, not the `SymbolKind` used by
/// out/definitions — the two enums number their entries differently, and the
/// editor picks its icon from the completion one.
#[derive(Debug, Clone)]
pub struct Completion {
    pub label: String,
    pub kind: u8,
    pub detail: String,
}

/// What the name under the cursor names, once a qualified name has been taken
/// apart the way a C++ editor does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// A declaration the index has: [`SymbolIndex::definitions`] answers for it.
    Symbol(String),
    /// A namespace the index knows only from the qualified names of what it
    /// holds — a name that was never written as a `@namespace` block itself
    /// (a class named `A::B` by hand). There is no declaration to jump to; the
    /// name is real, and its members agreeing on the prefix is all the index
    /// has. A namespace that *was* declared resolves as
    /// [`Resolved::Symbol`] and carries the block's position.
    Namespace(String),
}

/// Whether `lookup` answers what has been typed: the qualified name starts with
/// it, or a segment at a `::` boundary does.
///
/// A namespace is written qualified (`Game::Core`) and its users write it short
/// — `Core` inside the parent, `Core::Player` for what it holds, exactly what
/// `@using Game;` makes available. Matching the whole `lookup` string alone
/// answered nothing for every one of those spellings, which is how typing a
/// namespace's name came to offer no candidates at all.
fn answers_prefix(lookup: &str, prefix: &str) -> bool {
    if lookup.starts_with(prefix) {
        return true;
    }
    lookup
        .match_indices("::")
        .any(|(at, _)| lookup[at + 2..].starts_with(prefix))
}

/// `SymbolKind` → `CompletionItemKind`, so completions carry the icon kind the
/// completion protocol expects.
fn completion_kind(symbol_kind: u8) -> u8 {
    match symbol_kind {
        kind::NAMESPACE => 9, // Module
        kind::CLASS => 7,     // Class
        kind::METHOD => 2,    // Method
        kind::PROPERTY => 10, // Property
        kind::FIELD => 5,     // Field
        kind::ENUM => 13,     // Enum
        kind::INTERFACE => 8, // Interface
        kind::FUNCTION => 3,  // Function
        kind::VARIABLE => 6,  // Variable
        kind::STRUCT => 22,   // Struct
        _ => 1,               // Text
    }
}

/// Upper bound on a `textDocument/completion` answer. Real Tuzo programs sit far
/// below it (the whole Foundation surface is a few hundred names); the cap only
/// stops a pathological index from producing a megabyte of JSON.
const COMPLETION_LIMIT: usize = 2000;

/// One `@namespace` block's extent, kept so a bare name written inside it can be
/// read the way the elaborator reads it — prefixed with the block's
/// fully-qualified name (see [`SymbolIndex::narrow`]).
#[derive(Debug, Clone)]
struct NamespaceBlock {
    /// Fully-qualified name of the block, `A::Inner` for a nested one.
    name: String,
    path: String,
    /// The block's extent, `@namespace` line through `@endns`.
    range: LspRange,
}

/// One class as member completion needs it: its ancestors' names and its own
/// members, all keyed by the class's lookup name.
#[derive(Debug, Default)]
struct ClassInfo {
    super_name: Option<String>,
    members: Vec<MemberEntry>,
    /// The class's own generic type parameters, in declaration order
    /// (`@interface Box<T, U>` → `["T", "U"]`): the keys a concrete receiver's
    /// type arguments are substituted against.
    type_params: Vec<String>,
    /// Declared outside the document being edited (an imported header) — the
    /// `defaultLibrary` modifier's signal, clangd's system-surface rule.
    external: bool,
}

/// A callable's signature, as an editor wants it: the label to show, and the
/// parameter labels inside it (LSP matches them as substrings, so no offsets
/// have to be tracked).
#[derive(Debug, Clone)]
pub struct Signature {
    pub label: String,
    pub parameters: Vec<String>,
}

/// The answer to `textDocument/signatureHelp`: the candidates and which one and
/// which parameter the cursor is on.
#[derive(Debug, Clone)]
pub struct SignatureHelp {
    pub signatures: Vec<Signature>,
    pub active_signature: usize,
    pub active_parameter: usize,
}

/// One inlay hint: the parameter name the argument at `position` fills in.
/// The editor draws these as gray, hover-less text over the source (clangd's
/// parameter hints) — they add a word the file does not contain.
#[derive(Debug, Clone)]
pub struct InlayHint {
    pub position: LspPosition,
    pub label: String,
    /// LSP `InlayHintKind`: 1 = Type, 2 = Parameter — the spec's numbering.
    /// Getting it backwards files the hints under the wrong editor setting
    /// (`show_type_hints` / `show_parameter_hints`), which is how they vanish.
    pub kind: Option<u8>,
    pub padding: Option<(bool, bool)>,
    category: HintCategory,
}

#[derive(Debug, Clone, Copy)]
enum HintCategory { Inferred, Variable, Member, Postfix, Designator, Parameter, BlockEnd }

impl HintCategory {
    fn enabled(self, options: InlayHintOptions) -> bool {
        match self {
            Self::Inferred => options.inferred_types,
            Self::Variable => options.variable_types,
            Self::Member => options.member_types,
            Self::Postfix => options.postfix_types,
            Self::Designator => options.designators,
            Self::Parameter => options.parameter_names != ParameterNameHints::None,
            Self::BlockEnd => options.block_end,
        }
    }
}

/// A member access *use* in a body (`r.lo`, `self->_handle`) whose host
/// aggregate resolved: the hover surface for fields outside their
/// declaration region (declarations answer through `field_positions`).
#[derive(Debug, Clone)]
pub struct MemberUse {
    /// The whole chain's extent — any cursor inside it that no narrower
    /// answer covers reads as this member.
    pub range: LspRange,
    pub member: String,
    /// The host aggregate's key into [`SymbolIndex::layouts`].
    pub struct_name: String,
    pub is_union: bool,
    /// The field's type as the layout spells it, shown by both the hover card
    /// and the use-site hint.
    pub type_spelling: String,
}

/// A member offered after a receiver: a method selector, a property or an ivar.
#[derive(Debug, Clone)]
pub struct MemberEntry {
    pub label: String,
    /// LSP `SymbolKind` number (converted to `CompletionItemKind` on the way out).
    pub kind: u8,
    pub detail: String,
    /// Class methods answer to class receivers, instance members to objects.
    pub is_class_method: bool,
    /// Declared type, for resolving *this* member as a receiver in turn.
    pub type_name: Option<String>,
    type_spelling: String,
    /// Present for methods: what signature help shows.
    pub signature: Option<Signature>,
}

/// A name visible in a scope: what class it declares (when its type names a
/// class) and what protocols an `id<P>` / `id<P1, P2>` receiver conforms to.
///
/// A local can be both at once is impossible, but keeping two fields rather
/// than one string keeps `id<P>` first-class: the protocol is the type, not a
/// detail of it.
#[derive(Debug)]
struct LoopLocal {
    declaration: LspRange,
    body: LspRange,
    local: ScopeLocal,
    owner: String,
    uses: Vec<LspRange>,
}

#[derive(Debug, Clone)]
pub struct ScopeLocal {
    pub name: String,
    value_receiver: Option<ValueReceiver>,
    /// The declared type's class name, when the type names a class.
    pub class: Option<String>,
    /// Protocols the declared type conforms to, for `id` receivers.
    pub protocols: Vec<String>,
    /// The declared type's concrete generic arguments, when the type instantiates
    /// a generic class (`NPArray<NPString> a` → `["NPString"]`): what the class's
    /// type parameters are substituted with for a member of this local.
    pub type_args: Vec<String>,
    /// Full declared-type spelling for the hover card (`const char *`,
    /// `NPString`, `struct S`) — completion never reads it; hover does.
    pub type_spelling: String,
    /// Source line (1-based, document-local) of the declaration, when the
    /// declaration sits in this document — the hover card's provenance.
    pub decl_line: Option<u32>,
}

/// What is visible at a position: the enclosing method's parameters, `self`, the
/// enclosing class's ivars, and the locals declared in the body — plus, as a
/// fallback for any position, the file's globals.
///
/// Scopes are coarse on purpose: one per method or function rather than one per
/// block. Block-level shadowing inside a single method is therefore flattened
/// (later declarations win), which is what a completion list can live with.
#[derive(Debug, Default)]
pub struct Scope {
    /// Extent of the scope; `None` for file-scope names, which apply everywhere
    /// in the document.
    pub range: Option<LspRange>,
    /// Enclosing method or function name (for labels and debugging).
    pub owner: String,
    /// `self`'s class, inside a method.
    pub self_type: Option<String>,
    is_class_method: bool,
    /// Visible names and what their declared types resolve to.
    pub locals: Vec<ScopeLocal>,
    /// Every visible name with its spelled type — the hover surface. `locals`
    /// filters to receiver-shaped entries (class/protocols) for completion;
    /// hover answers for scalars and pointers too, so this list skips the
    /// filter.
    pub hover_locals: Vec<ScopeLocal>,
}

/// What a receiver resolves to at a position: the class whose members answer
/// (when its type names a class), the protocols an `id` receiver conforms to,
/// and whether the receiver is a class itself (class methods only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiverInfo {
    pub(crate) value_receiver: Option<ValueReceiver>,
    pub class: Option<String>,
    pub protocols: Vec<String>,
    pub is_class_receiver: bool,
    /// The receiver's concrete generic arguments, when its type instantiates a
    /// generic class: what the class's type parameters are substituted with for
    /// the receiver's members. Empty for a bare (non-instantiated) class, an
    /// `id`, or a class receiver.
    pub type_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ValueReceiver {
    tag: String,
    readonly: bool,
}

#[derive(Debug)]
struct ValueMethod {
    tag: String,
    selector: String,
    is_type_method: bool,
    readonly: bool,
    signature: Signature,
}

fn value_method_parts(decl: &AstDecl) -> Option<(&str, &str)> {
    decl.attributes
        .iter()
        .find_map(|attr| attr.strip_prefix("__tuzo_value_method=")?.split_once('|'))
}

impl ReceiverInfo {
    pub fn is_value(&self) -> bool {
        self.value_receiver.is_some()
    }
}

/// A message send in the edited document.
///
/// This exists because the *text* cannot tell a selector position from an
/// argument position (`[a do:x |]` versus `[a do:thing|]`), while the AST can:
/// the cursor is a selector position exactly when it is inside the send but
/// outside its receiver and every argument. The checker's `expr_type` also
/// types a receiver that is itself an expression (`[[a make] |]`), which no
/// amount of text scanning could do.
#[derive(Debug, Clone)]
struct SendSite {
    receiver_readonly: bool,
    value_method: Option<String>,
    /// The whole `[...]` expression.
    send: LspRange,
    /// The receiver expression.
    receiver: LspRange,
    /// The receiver's name when it is a plain variable or `self` (so a local's
    /// declared type can answer when the checker left the node untyped).
    receiver_name: Option<String>,
    /// The receiver's static type, as the checker recorded it.
    receiver_type: Option<String>,
    /// Protocols the receiver conforms to, for `id<P>` receivers: the
    /// checker's type name is class-only, so the protocols ride along
    /// separately (the same split `ScopeLocal` keeps).
    receiver_protocols: Vec<String>,
    /// The receiver's concrete generic arguments, from the same source as
    /// `receiver_type` (the checker's `expr_type`): what the class's type
    /// parameters are substituted with for the receiver's members.
    receiver_type_args: Vec<String>,
    /// The selector being sent, for signature help.
    selector: String,
    /// Every argument expression: a cursor inside one of these is not completing
    /// the selector, and its index is the active parameter.
    args: Vec<LspRange>,
}

/// A free-function call in the edited document (`name(args)`), for signature
/// help. Function calls are not message sends, so they get their own record.
#[derive(Debug, Clone)]
struct CallSite {
    call: LspRange,
    name: String,
    args: Vec<LspRange>,
    hint_args: Vec<Option<(LspPosition, bool)>>,
    static_c_format: Option<LspRange>,
}

#[derive(Debug, Clone, Copy)]
pub struct InlayHintOptions {
    pub enabled: bool,
    pub parameter_names: ParameterNameHints,
    pub inferred_types: bool,
    pub variable_types: bool,
    pub member_types: bool,
    pub postfix_types: bool,
    pub designators: bool,
    pub block_end: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterNameHints { None, Literals, All }

impl ParameterNameHints {
    pub fn from_setting(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "literals" => Some(Self::Literals),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

impl InlayHintOptions {
    #[cfg(test)]
    fn all() -> Self {
        Self { enabled: true, parameter_names: ParameterNameHints::All, inferred_types: true,
            variable_types: true, member_types: true, postfix_types: true, designators: true, block_end: true }
    }
}

impl Default for InlayHintOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            parameter_names: ParameterNameHints::Literals,
            inferred_types: true,
            variable_types: false,
            member_types: false,
            postfix_types: false,
            designators: false,
            block_end: true,
        }
    }
}

/// The declaration index of one analysis run.
#[derive(Debug, Default)]
pub struct SymbolIndex {
    method_access: checker::ObjectMethodAccess,
    value_methods: HashMap<String, ValueMethod>,
    /// Top-level declarations in source order, members nested inside.
    pub roots: Vec<Symbol>,
    /// Lookup key → declarations, in source order. Several declarations of one
    /// name are normal: a method implemented in two classes, a class split
    /// across headers.
    by_name: HashMap<String, Vec<Symbol>>,
    /// Class name → its members and ancestor, from every file in the
    /// compilation (a local's type is usually declared in a header).
    classes: HashMap<String, ClassInfo>,
    /// Protocol name → the selectors it declares, after parent protocols are
    /// merged in (`build` resolves the inheritance). Member completion for an
    /// `id<P>` receiver answers from here: the protocols are the type, and a
    /// protocol's method list is all it has (no bodies, no parameter types).
    protocols: HashMap<String, Vec<MemberEntry>>,
    /// Protocol name → the protocols it inherits, as written, until
    /// `resolve_protocol_inheritance` folds them into [`Self::protocols`].
    protocol_parents: HashMap<String, Vec<String>>,
    /// Scopes of the document being edited.
    scopes: Vec<Scope>,
    loop_locals: Vec<LoopLocal>,
    for_in_tokens: Vec<LspRange>,
    for_in_completion: Vec<LspRange>,
    for_in_bindings: Vec<SourceSpan>,
    pub(crate) module_search_root: Option<std::path::PathBuf>,
    pub(super) module_imports: Vec<super::ModuleImportLink>,
    /// Aggregates' computed layout (C17 6.7.2.1) keyed by the name as
    /// written, and the typedef alias → aliased-type map. Built during
    /// `build()` from the same AST every other answer derives from; the
    /// hover cards read these for clangd-parity size/offset lines.
    pub layouts: HashMap<String, layout::StructLayout>,
    pub typedef_types: HashMap<String, AstType>,
    /// C headers the tuzo files inlined into this document bring in, from the
    /// same run's source map. The buffer's own includes are read live from its
    /// text — a keystroke can add one before the next analysis settles — while
    /// these can only come from the analysis: an umbrella's
    /// `#include <stdint.h>` is a line the buffer never writes.
    pub imported_c_headers: Vec<String>,
    /// Field declaration positions keyed by field name: the hover surface for
    /// struct/union members, which the symbol tree does not index.
    pub field_positions: HashMap<String, Vec<FieldRef>>,
    /// Member accesses in bodies whose host aggregate resolved, in source
    /// order: the hover surface for a field *use* (`r.lo`) away from its
    /// declaration.
    member_uses: Vec<MemberUse>,
    /// Names the semantic-token scan colors, collected on the same build walk:
    /// enum names and every enum member (flat — member names are matched
    /// wherever written), and file-scope variables.
    pub enum_names: HashSet<String>,
    pub enum_member_names: HashSet<String>,
    pub global_vars: HashSet<String>,
    /// Declarations carrying a deprecation attribute (`[[deprecated]]`,
    /// `[[gnu::deprecated]]`, `__attribute__((deprecated))`), keyed the way
    /// [`Self::by_name`] keys them. The value is the message the attribute
    /// spells (`[[deprecated("use g")]]`), if any. The editor strikes through
    /// every occurrence [`Self::deprecated_occurrences`] confirms.
    deprecated: HashMap<String, Option<String>>,
    /// Message sends of the document being edited, in source order.
    sites: Vec<SendSite>,
    /// Free-function calls of the document being edited.
    calls: Vec<CallSite>,
    /// Type inlays collected on the same body walk: at each variable *use*
    /// (outside its own declaration) the declared type is shown as a gray
    /// `: T`, clangd-style.
    type_hints: Vec<InlayHint>,
    block_end_hints: Vec<InlayHint>,
    inlay_for_headers: Vec<LspRange>,
    inlay_subscripts: Vec<LspRange>,
    /// Byte offset of each line's start in the document. Anchoring a hint per
    /// declaration needs its line, and `text.lines().nth(n)` per declaration is
    /// quadratic. Shared (an `Arc`) so the body walk can hold it beside the
    /// mutable hint vector.
    line_offsets: std::sync::Arc<Vec<usize>>,
    reference_classes: HashSet<String>,
    bare_reference_names: Vec<SourceSpan>,
    /// Free functions by name: what signature help shows for `name(...)`.
    functions: HashMap<String, Signature>,
    /// Namespace names seen in the qualified names of the index
    /// (`Game`, `Game::Entities`), including every declared block.
    ///
    /// Tuzo's elaborator flattens `@namespace` blocks — members are lifted to
    /// the top level under their fully-qualified name — so a namespace's own
    /// declaration lives beside the flat stream (`AstUnit::namespaces`) and is
    /// rebuilt as a symbol here. This set is what answers for a namespace that
    /// has no block to point at, and what filters a completion after `Game::`.
    namespaces: BTreeSet<String>,
    /// `@namespace` blocks of the compilation, by extent, for reading a bare
    /// name the way the elaborator reads it.
    blocks: Vec<NamespaceBlock>,
    /// The document this index was built for: the one file whose positions
    /// `resolve_at` is asked about (an imported header's block must not claim a
    /// position in it).
    document: String,
    /// Names each `@using` makes visible, in declaration order: the name it
    /// introduces → the declaration it stands for (see [`Self::read_usings`]).
    ///
    /// A `Vec`, not a map: the elaborator resolves a name through these in the
    /// order the binder recorded them, so the first entry that matches wins.
    aliases: Vec<(String, String)>,
    /// Namespace prefixes each `@using` makes visible, in declaration order.
    using_namespaces: Vec<String>,
    /// The source dialect this document is analyzed under. C23 keywords are
    /// only keywords there: under `-std=c17` the same spelling is a plain
    /// identifier (C23 6.4.1), so the scan must not color it.
    pub(crate) c23: bool,
}

impl SymbolIndex {
    /// Walk an analysis' AST into an index.
    ///
    /// `text_of` supplies a file's content by path (open editor buffers first,
    /// disk second). It is only used to project each declaration's span into
    /// UTF-16 columns, so a declaration in a file whose text is unavailable is
    /// skipped rather than guessed at.
    pub fn build(
        ast: &AstUnit,
        source_map: &SourceMap,
        text_of: &dyn Fn(&str) -> Option<String>,
        document: &str,
    ) -> SymbolIndex {
        Self::build_with_for_in(ast, source_map, text_of, document, &[])
    }

    pub(crate) fn build_with_for_in(
        ast: &AstUnit,
        source_map: &SourceMap,
        text_of: &dyn Fn(&str) -> Option<String>,
        document: &str,
        for_in_bindings: &[SourceSpan],
    ) -> SymbolIndex {
        let mut cache: HashMap<String, Option<String>> = HashMap::new();
        let mut lookup = |path: &str| -> Option<String> {
            cache
                .entry(path.to_string())
                .or_insert_with(|| text_of(path))
                .clone()
        };
        let mut index = SymbolIndex::default();
        index.method_access = checker::ObjectMethodAccess::from_unit(ast);
        index.document = document.to_string();
        index.for_in_bindings = for_in_bindings.to_vec();
        index.line_offsets =
            std::sync::Arc::new(line_offsets(lookup(document).as_deref().unwrap_or("")));
        // The binder adds one ABI pointer for interface and forward-declared
        // class names. Gather them before rendering declarations in source order.
        index.reference_classes.insert("NPTask".to_string());
        for decl in &ast.decls {
            match &decl.data {
                AstDeclData::Class {
                    is_implementation: false,
                    is_category: false,
                    ..
                } if value_interface_name(decl).is_none()
                    && !decl
                        .attributes
                        .iter()
                        .any(|attr| attr.starts_with("__tuzo_value_receiver=")) =>
                {
                    index.reference_classes.extend(decl.name.iter().cloned());
                }
                AstDeclData::ForwardClass { names } => {
                    index.reference_classes.extend(names.iter().cloned());
                }
                _ => {}
            }
        }
        let (layouts, typedef_types) = layout::collect_layouts(&ast.decls);
        index.layouts = layouts;
        index.typedef_types = typedef_types;
        index.extend_layouts_with_typedef_aggregates(&ast.decls);
        for decl in &ast.decls {
            let (
                Some(name),
                Some((tag, selector)),
                AstDeclData::Function {
                    return_type,
                    params,
                    ..
                },
            ) = (&decl.name, value_method_parts(decl), &decl.data)
            else {
                continue;
            };
            let is_type_method = decl
                .attributes
                .iter()
                .any(|a| a == "__tuzo_value_class_method=true");
            let (readonly, explicit_params) = if is_type_method {
                (false, params.as_deref())
            } else {
                let Some(receiver) = params.as_deref() else {
                    continue;
                };
                let readonly = receiver
                    .par_type
                    .as_deref()
                    .and_then(|ty| ty.subtype.as_deref())
                    .is_some_and(|ty| ty.is_const);
                (readonly, receiver.next.as_deref())
            };
            let mut signature = method_signature(
                is_type_method,
                selector,
                return_type.as_deref(),
                explicit_params,
                false,
                None,
                &index.reference_classes,
            );
            if readonly {
                signature.label.push_str(" const");
            }
            index
                .value_methods
                .entry(name.clone())
                .or_insert(ValueMethod {
                    tag: tag.to_string(),
                    selector: selector.to_string(),
                    is_type_method,
                    readonly,
                    signature,
                });
        }
        index.roots = index.visit(&ast.decls, None, source_map, document, &mut lookup);
        index.collect_deprecated(&ast.decls);
        index.collect_field_positions(&ast.decls, source_map, &mut lookup);
        index.attach_namespaces(ast, source_map, &mut lookup);
        index.read_usings(&ast.usings);
        index.resolve_protocol_inheritance();
        // The C surface the imports bring in: the source map's registry is every
        // file this run inlined, so an umbrella import hands the buffer its own
        // `#include <stdint.h>` without the buffer writing a line of its own.
        for file in &source_map.registry().files {
            if same_file(&file.path, document) {
                continue;
            }
            let Some(text) = lookup(&file.path) else {
                continue;
            };
            for header in SymbolIndex::c_headers_in(&text) {
                if !index.imported_c_headers.contains(&header) {
                    index.imported_c_headers.push(header);
                }
            }
        }
        index
    }

    /// `typedef struct { … } np_u128;` files its body under the typedef, not
    /// under a named aggregate, so `collect_layouts` has no entry for the alias
    /// and the hover/member answers would have no table to read. Synthesize the
    /// aggregate the C tag would have had, keyed by the alias — and by the tag
    /// name when the typedef spells one (`typedef struct Tag { … } Alias;`),
    /// because `struct Tag t;` names the same layout.
    ///
    /// The parser drops `union` for an anonymous body (the CST keeps only
    /// `struct_fields`), so an anonymous typedef is taken as a struct — the
    /// shape the Foundation headers use. A typedef over a *named* tag keeps its
    /// `TagKind`, `union` included.
    fn extend_layouts_with_typedef_aggregates(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            let AstDeclData::Typedef {
                struct_fields,
                aliased_type,
                ..
            } = &decl.data
            else {
                continue;
            };
            self.extend_layouts_with_typedef_aggregates(struct_fields);
            let (Some(alias), false) = (&decl.name, struct_fields.is_empty()) else {
                continue;
            };
            let tag = aliased_type.as_deref().map(|t| t.tag);
            let synth = |name: &str| AstDecl {
                kind: ast::AstDeclKind::Struct,
                line: decl.line,
                col: decl.col,
                name: Some(name.to_string()),
                data: AstDeclData::Aggregate {
                    fields: struct_fields.clone(),
                    is_union: matches!(tag, Some(cst::TagKind::Union)),
                    is_forward: struct_fields.is_empty(),
                },
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                end_line: decl.end_line,
                end_col: decl.end_col,
            };
            // The alias first: a bare `np_u128 r;` spells the alias, and the
            // tag (if any) is what `struct Tag r;` spells.
            let tag_name = aliased_type.as_deref().and_then(|t| t.name.clone());
            let mut names = vec![alias.clone()];
            if let Some(tag_name) = tag_name.filter(|n| n != alias) {
                names.push(tag_name);
            }
            for name in names {
                if self.layouts.contains_key(&name) {
                    continue;
                }
                if let Some(layout) =
                    layout::layout_of(&synth(&name), &self.layouts, &self.typedef_types)
                {
                    if !layout.name.is_empty() {
                        self.layouts.insert(name, layout);
                    }
                }
            }
        }
    }

    /// Parent protocols' selectors become members of the child, ObjC-style:
    /// conforming to a protocol means seeing everything its parents declared.
    /// One pass per child is enough for the shapes programs use; a protocol
    /// cycle would at worst miss a level, never spin.
    fn resolve_protocol_inheritance(&mut self) {
        let entries: Vec<(String, Vec<String>)> =
            self.protocol_parents.clone().into_iter().collect();
        for (name, parents) in entries {
            let mut inherited: Vec<MemberEntry> = Vec::new();
            for parent in parents {
                if let Some(parent_members) = self.protocols.get(&parent).cloned() {
                    inherited.extend(parent_members);
                }
            }
            if inherited.is_empty() {
                continue;
            }
            let members = self.protocols.entry(name).or_default();
            for member in inherited {
                if !members
                    .iter()
                    .any(|existing| existing.label == member.label)
                {
                    members.insert(0, member.clone());
                }
            }
        }
    }

    /// Record what each `@using` makes visible.
    ///
    /// The binder resolves these into its symbol table and the elaborator drops
    /// them, so a name reached through one (`Alias` in `@using Alias = A::Player;`)
    /// had nothing to answer from. The *policy* stays the binder's; this mirrors
    /// its effect against the index instead of re-deciding it: a name is
    /// imported when the index knows the fully-qualified name as a declaration,
    /// and that name doubles as a namespace prefix. The binder imports only a
    /// class or a protocol (anything else becomes a bare prefix) and rejects an
    /// import that shadows an existing declaration (`ambiguous import`), so in a
    /// file it accepts the two rules agree; where they differ — a typedef,
    /// struct or enum target — the compiler resolves nothing at all, while the
    /// index answers the declaration the `@using` names.
    fn read_usings(&mut self, usings: &[AstUsing]) {
        for using in usings {
            match &using.alias {
                Some(alias) => {
                    if let Some(target) = self.known_type(&using.fqn) {
                        self.aliases.push((alias.clone(), target));
                    }
                }
                None => {
                    // `@using A::B;` brings `B` in; `@using A;` brings in no
                    // short name of its own (the binder's `short` is `None`).
                    if let Some((_, last)) = using.fqn.rsplit_once("::") {
                        if self.by_name.contains_key(&using.fqn) {
                            self.aliases.push((last.to_string(), using.fqn.clone()));
                        }
                    }
                    self.using_namespaces.push(using.fqn.clone());
                }
            }
        }
    }

    /// The declaration a `@using` right-hand side names, if the index knows it.
    ///
    /// The spelling keeps what the binder strips before storing a name: a
    /// trailing `*` (`@using Alias = A::Player*;`) and an `id<Protocol>`
    /// qualifier. The qualifier is read as the protocol it names — that is the
    /// declaration go-to-definition on the alias should reach — and a generic
    /// argument list is dropped, since it is not part of the name the
    /// declaration is indexed under.
    fn known_type(&self, spelling: &str) -> Option<String> {
        let spelling = spelling.trim_end_matches('*').trim();
        if let Some(inner) = spelling.strip_prefix("id<") {
            let protocol = inner.trim_end_matches('>').trim_end_matches('*').trim();
            return self
                .by_name
                .contains_key(protocol)
                .then(|| protocol.to_string());
        }
        let base = spelling.split('<').next().unwrap_or(spelling).trim();
        self.by_name.contains_key(base).then(|| base.to_string())
    }

    /// Put each `@namespace` block back where it was written.
    ///
    /// The elaborated stream is flat: a namespace's members are top-level
    /// declarations named `A::B::C`. The block itself is the one fact flattening
    /// keeps for later (`AstUnit::namespaces`), because a wrapper node in
    /// `decls` would change what every lowering pass walks. Here it becomes a
    /// symbol of its own — which is what lands go-to-definition on the
    /// `@namespace` line — and adopts the declarations written inside it, which
    /// is what nests the outline and fills `containerName` (breadcrumbs).
    ///
    /// Blocks are adopted innermost first, so an inner namespace is already in
    /// the tree when the block containing it looks for its members.
    fn attach_namespaces(
        &mut self,
        ast: &AstUnit,
        source_map: &SourceMap,
        text_of: &mut impl FnMut(&str) -> Option<String>,
    ) {
        let mut blocks = Vec::new();
        for namespace in &ast.namespaces {
            let span = source_map.span_from_node(
                (namespace.line as u32, namespace.col as u32),
                (namespace.end_line as u32, namespace.end_col as u32),
            );
            if span.is_synthetic() {
                continue;
            }
            let path = source_map.registry().path_of(span.file).to_string();
            let Some(text) = text_of(&path) else { continue };
            let symbol = Symbol {
                name: namespace.name.clone(),
                lookup: namespace.name.clone(),
                kind: kind::NAMESPACE,
                // Same as an `AstDeclData::Namespace` node: the kind says it.
                detail: String::new(),
                container: None,
                path,
                range: source_map.to_lsp_range(&span, &text),
                children: Vec::new(),
            };
            self.record(&symbol);
            self.namespaces.insert(symbol.lookup.clone());
            self.blocks.push(NamespaceBlock {
                name: symbol.lookup.clone(),
                path: symbol.path.clone(),
                range: symbol.range,
            });
            blocks.push(symbol);
        }
        for block in blocks.into_iter().rev() {
            self.roots = adopt_namespace(std::mem::take(&mut self.roots), block);
        }
    }

    /// The declarations of the document at `path`, ready to serialize as an LSP
    /// `DocumentSymbol[]`.
    pub fn document_symbols(&self, path: &str) -> Vec<Value> {
        self.roots
            .iter()
            .filter(|symbol| same_file(&symbol.path, path))
            .map(Symbol::to_json)
            .collect()
    }

    /// Every indexed declaration of `name` — a class, function, variable, or a
    /// whole selector such as `setObject:atIndex:`.
    pub fn definitions(&self, name: &str) -> Vec<Location> {
        let mut found: Vec<Location> = self
            .by_name
            .get(name)
            .map(|symbols| symbols.iter().map(Symbol::to_location).collect())
            .unwrap_or_default();
        found.sort_by(|a, b| (&a.path, a.range.start).cmp(&(&b.path, b.range.start)));
        found.dedup_by(|a, b| a.path == b.path && a.range.start == b.range.start);
        found
    }

    /// What the name at `position` names: the qualified name the cursor sits in
    /// is resolved segment by segment, the way clangd resolves a C++ one.
    ///
    /// `Game::Entities::Player` is three names, not one: `Game` and
    /// `Game::Entities` are namespaces, `Player` is the class. So the segment
    /// under the cursor decides — the qualified name *ending at that segment*
    /// is asked first, then the whole chain. Resolving a qualified name by its
    /// last segment is what made two `Player`s in different namespaces
    /// indistinguishable: every reference to either one answered with all of
    /// them.
    pub fn resolve_at(&self, text: &str, position: LspPosition) -> Option<Resolved> {
        // The @property attribute list holds no symbols: a bare `copy` there
        // used to hover as "method copy in NPArray" because the member search
        // matched any class's `- copy`. clangd answers nothing in the list —
        // clang's grammar colors it as keyword.other.property.attribute.
        if position_inside_property_attrs(text, position) {
            return None;
        }
        if let Some(name) = self.value_method_at(text, position) {
            return Some(Resolved::Symbol(name.to_string()));
        }
        lookup_names(text, position)
            .into_iter()
            .find_map(|candidate| self.resolve_candidate(&candidate, position))
    }

    /// The local/parameter/ivar spelling visible at `position` under `name`,
    /// for the hover card. The declaration index only carries file-level
    /// symbols, so `sp` in `sp.label = nil` answered nothing while `label`
    /// (a class member) did — this is the missing half. Hover-only:
    /// references and definition keep the declaration-index semantics.
    pub fn local_at(&self, position: LspPosition, name: &str) -> Option<ScopeLocal> {
        if let Some(binding) = self.loop_local_at(position, name) {
            return Some(binding.local.clone());
        }
        for scope in &self.scopes {
            if let Some(range) = &scope.range {
                if !(range.start <= position && position <= range.end) {
                    continue;
                }
            }
            if let Some(local) = scope.hover_locals.iter().find(|l| l.name == name) {
                return Some(local.clone());
            }
        }
        None
    }

    fn loop_local_at(&self, position: LspPosition, name: &str) -> Option<&LoopLocal> {
        self.loop_locals.iter().rev().find(|binding| {
            binding.local.name == name
                && (range_contains(binding.declaration, position)
                    || (binding.body.start <= position && position < binding.body.end))
        })
    }

    /// The field whose host aggregate the cursor sits inside, or `None`. The
    /// narrowest containing range wins, so a field name shared by an inner and
    /// an outer aggregate answers for the inner one.
    pub fn field_at(&self, name: &str, position: LspPosition) -> Option<&FieldRef> {
        self.field_positions
            .get(name)?
            .iter()
            .filter(|f| f.range.start <= position && position <= f.range.end)
            .min_by_key(|f| {
                (
                    f.range.end.line.saturating_sub(f.range.start.line),
                    f.range
                        .end
                        .character
                        .saturating_sub(f.range.start.character),
                )
            })
    }

    /// The member access at `position` whose host aggregate resolved — the
    /// hover answer for a field *use* (`r.lo` in a body), which
    /// `field_positions` cannot give because the declaration is elsewhere. The
    /// narrowest match wins: an inner ring's own extent beats the whole
    /// chain's.
    pub fn member_use_at(&self, name: &str, position: LspPosition) -> Option<&MemberUse> {
        self.member_uses
            .iter()
            .filter(|u| u.member == name && u.range.start <= position && position <= u.range.end)
            .min_by_key(|u| {
                (
                    u.range.end.line.saturating_sub(u.range.start.line),
                    u.range
                        .end
                        .character
                        .saturating_sub(u.range.start.character),
                )
            })
    }

    /// A free function's signature, for the hover card's return-type arrow and
    /// parameter list. Methods answer through `Location.detail` instead.
    pub fn free_function(&self, name: &str) -> Option<&Signature> {
        self.functions.get(name)
    }

    /// The local under the cursor plus its enclosing function — the hover
    /// card's "In" line. `local_at` answers completion-shaped questions; this
    /// one carries the scope owner the card spells.
    pub fn local_hover_at(
        &self,
        position: LspPosition,
        name: &str,
    ) -> Option<(ScopeLocal, String)> {
        if let Some(binding) = self.loop_local_at(position, name) {
            return Some((binding.local.clone(), binding.owner.clone()));
        }
        for scope in &self.scopes {
            if let Some(range) = &scope.range {
                if !(range.start <= position && position <= range.end) {
                    continue;
                }
            }
            if let Some(local) = scope.hover_locals.iter().find(|l| l.name == name) {
                return Some((local.clone(), scope.owner.clone()));
            }
        }
        None
    }

    /// The C headers a document pulls in — the passthrough surface the toolchain
    /// probe (`cc -E`) extracts symbols from. Every `#include <...>` qualifies;
    /// a quoted `#include "..."` qualifies only when it names a C header (`.h`),
    /// which is how the runtime reaches generated code (`"tuzo/runtime.h"`).
    /// Quoted `.htu`/`.tuzo` are tuzo sources and stay out of this table.
    /// The C headers the buffer asks for, in source order — the surface the
    /// completion list and the inlay hints answer from.
    ///
    /// `#import` counts here too: tuzoc hands a `.h` target straight to the C
    /// compiler, so `#import <stdio.h>` is a buffer that calls `printf` and
    /// compiles (probe: it does). The same word also spells tuzo's own imports
    /// (`#import <Foundation/Foundation.tuzo>`, `#import "NPString.htu"`), and
    /// those are inlined by the preprocessor rather than given to the C
    /// compiler — a `.h` suffix is exactly the split the language draws between
    /// the two, so it is the test applied here.
    pub fn c_headers_in(text: &str) -> Vec<String> {
        let mut headers = Vec::new();
        for line in text.lines() {
            let rest = line.trim_start();
            let Some(rest) = rest.strip_prefix('#') else {
                continue;
            };
            let rest = rest.trim_start();
            let (rest, must_name_a_c_header) = match rest.strip_prefix("import") {
                Some(rest) => (rest, true),
                None => match rest.strip_prefix("include") {
                    Some(rest) => (rest, false),
                    None => continue,
                },
            };
            let rest = rest.trim_start();
            let (name, quoted) = if let Some(rest) = rest.strip_prefix('<') {
                let Some(end) = rest.find('>') else { continue };
                (rest[..end].to_string(), false)
            } else if let Some(rest) = rest.strip_prefix('"') {
                let Some(end) = rest.find('"') else { continue };
                (rest[..end].to_string(), true)
            } else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            // A quoted target has always had to name a C header, and so does
            // anything reached through `#import`; a system header in angle
            // brackets is taken as written.
            if (quoted || must_name_a_c_header) && !name.ends_with(".h") {
                continue;
            }
            if !headers.contains(&name) {
                headers.push(name);
            }
        }
        headers
    }

    /// Semantic tokens for the whole document: every identifier scanned, then
    /// classified through the same index the hover answers from (locals beat
    /// globals, declarations beat keywords). Grammar keeps the keywords and
    /// punctuation; this adds what only the compiler knows — types, classes,
    /// fields, enum members, macros.
    pub fn semantic_tokens(&self, text: &str) -> Vec<u32> {
        const T_TYPE: u8 = 2;
        const T_FUNCTION: u8 = 4;
        const T_MACRO: u8 = 7;

        // `#define`d names: the definition site colors as macro, and so does
        // every later use (clangd does the same from its macro table).
        let mut macros: HashSet<String> = HashSet::new();
        let mut tokens: Vec<(u32, u32, u32, u8, u8)> = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix('#') else {
                continue;
            };
            let rest = rest.trim_start();
            let Some(rest) = rest.strip_prefix("define") else {
                continue;
            };
            let Some(rest) = rest.strip_prefix(|c: char| c.is_whitespace()) else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() {
                continue;
            }
            let name_len = name.chars().map(|c| c.len_utf16() as u32).sum();
            macros.insert(name);
            let char = (line.len() - rest.len()) as u32;
            tokens.push((i as u32, char, name_len, T_MACRO, 0));
        }

        // Identifier scan: classify each word that is actually code —
        // `code_mask` blanks comments, string/char literals, and preprocessor
        // lines (the same mask find-references scans through), so a keyword
        // mentioned inside a comment keeps the comment's single color.
        let mask = code_mask(text);
        // The passthrough C surface comes from the real toolchain for exactly
        // the system headers this document includes.
        let c_table = crate::cheader::signatures_for(&Self::c_headers_in(text), &[]);
        // Byte offset of each line's start in the full text, so line-local
        // `char_indices` can index the global mask (works for LF and CRLF).
        let line_starts: Vec<usize> = std::iter::once(0usize)
            .chain(
                text.bytes()
                    .enumerate()
                    .filter(|(_, b)| *b == b'\n')
                    .map(|(i, _)| i + 1),
            )
            .collect();
        for (i, line) in text.lines().enumerate() {
            let bytes = line.as_bytes();
            let mut start = None;
            let mut start16 = 0u32;
            let mut col16 = 0u32;
            // The previous word ended right before a `.`/`->` whose tail this
            // word follows: an access, so the word colors as a property (or a
            // dispatching method), never as a scope-shadowed variable.
            let mut access_tail = false;
            for (col, ch) in line.char_indices() {
                let at = line_starts[i] + col;
                if is_ident_byte(bytes.get(col).copied().unwrap_or(b' ')) {
                    if mask.get(at).copied().unwrap_or(true) {
                        if start.is_none() {
                            start = Some(col);
                            start16 = col16;
                        }
                    } else if start.take().is_some() {
                        // A comment cut the word: what came before is not a
                        // token; what follows is not an access tail either.
                        access_tail = false;
                    }
                } else if let Some(from) = start.take() {
                    let word = &line[from..col];
                    let pos = LspPosition {
                        line: i as u32,
                        character: start16,
                    };
                    let rest = &text[line_starts[i] + col..];
                    // Attribute-list words get no semantic token — clang's
                    // grammar colors them (keyword.other.property.attribute);
                    // emitting one turned `copy` into a method (it matched
                    // any class's `- copy` member).
                    let attr_pos = inside_property_attrs(line, from);
                    let at_directive = from > 0 && bytes[from - 1] == b'@';
                    if !attr_pos
                        && !at_directive
                        && !inside_c23_attributes(line, from)
                        && !crate::method_modifier(line, from, word)
                    {
                        if let Some((t, mods)) = self
                            .value_method_token(
                                text,
                                pos,
                                line_starts[i] + from,
                                text.len() - rest.len(),
                            )
                            .map(|_| (T_FUNCTION, 0))
                            .or_else(|| {
                                self.classify_token(
                                    word,
                                    pos,
                                    &macros,
                                    &c_table,
                                    rest,
                                    access_tail,
                                    &line[..from],
                                )
                            })
                        {
                            let len = word.chars().map(|c| c.len_utf16() as u32).sum();
                            tokens.push((i as u32, start16, len, t, mods));
                        }
                    }
                    // `.` or `->` between words: what follows is a member.
                    // The `>` of `->` must keep the tail alive, not reset it.
                    access_tail = match ch {
                        '.' => true,
                        '-' => line.as_bytes().get(col + 1) == Some(&b'>'),
                        '>' => access_tail,
                        _ => false,
                    };
                } else {
                    access_tail = match ch {
                        '.' => true,
                        '-' => line.as_bytes().get(col + 1) == Some(&b'>'),
                        '>' => access_tail,
                        _ => false,
                    };
                }
                col16 += ch.len_utf16() as u32;
            }
            if let Some(from) = start {
                let word = &line[from..];
                let pos = LspPosition {
                    line: i as u32,
                    character: start16,
                };
                let rest = &text[line_starts[i] + line.len()..];
                let at_directive = from > 0 && bytes[from - 1] == b'@';
                if !inside_property_attrs(line, from)
                    && !at_directive
                    && !inside_c23_attributes(line, from)
                    && !crate::method_modifier(line, from, word)
                {
                    if let Some((t, mods)) = self
                        .value_method_token(
                            text,
                            pos,
                            line_starts[i] + from,
                            text.len() - rest.len(),
                        )
                        .map(|_| (T_FUNCTION, 0))
                        .or_else(|| {
                            self.classify_token(
                                word,
                                pos,
                                &macros,
                                &c_table,
                                rest,
                                access_tail,
                                &line[..from],
                            )
                        })
                    {
                        let len = word.chars().map(|c| c.len_utf16() as u32).sum();
                        tokens.push((i as u32, start16, len, t, mods));
                    }
                }
            }
        }

        tokens.sort_by_key(|&(line, char, _, _, _)| (line, char));
        // LSP delta encoding.
        let mut out = Vec::with_capacity(tokens.len() * 5);
        let mut prev_line = 0u32;
        let mut prev_char = 0u32;
        for (line, char, len, t, mods) in tokens {
            let (dline, dchar) = if line == prev_line {
                (0, char - prev_char)
            } else {
                (line - prev_line, char)
            };
            out.extend([dline, dchar, len, t as u32, mods as u32]);
            prev_line = line;
            prev_char = char;
        }
        out
    }

    fn classify_token(
        &self,
        word: &str,
        pos: LspPosition,
        macros: &HashSet<String>,
        c_table: &crate::cheader::CSignatures,
        rest: &str,
        access: bool,
        before: &str,
    ) -> Option<(u8, u8)> {
        if ["@import", "@package"].iter().any(|directive| {
            before
                .trim_start()
                .strip_prefix(directive)
                .is_some_and(|tail| {
                    tail.starts_with(char::is_whitespace)
                        && tail
                            .trim_start()
                            .bytes()
                            .all(|byte| is_ident_byte(byte) || byte == b'.')
                })
        }) {
            return Some((0, 0));
        }
        if word != "auto" && BUILTIN_AND_KEYWORDS.contains(&word) {
            return None;
        }
        // Nullability qualifiers: clangd emits no semantic token for these —
        // they are type qualifiers, never declarations, and clang's TextMate
        // grammar colors them via storage.modifier.protocol. Without this,
        // the bare spellings fell through to the member search below and
        // words like `nullable` could pick up a `method` color from any
        // class that happened to declare a member of that name. The `__`
        // spellings join the same suppression.
        if matches!(
            word,
            "nonnull"
                | "nullable"
                | "null_unspecified"
                | "null_resettable"
                | "__nullable"
                | "__nonnull"
                | "__unsafe_unretained"
        ) {
            return None;
        }
        // The C23 keyword surface: mandatory keywords are keywords wherever
        // they appear (clang's tokenizer has no context for them), so they are
        // classified ahead of every name lookup. In the C17 dialect the same
        // spellings are ordinary identifiers and keep their identifier color.
        if self.c23 {
            if word == "_BitInt" {
                return Some((2, 0));
            }
            if C23_KEYWORDS.contains(&word) {
                return Some((9, 0));
            }
        }
        if self.enum_names.contains(word) && before.split_whitespace().last() == Some("enum") {
            return Some((3, 0));
        }
        if word == "in" && self.is_for_in_separator(pos) {
            return Some((9, 0));
        }
        // A soft keyword in keyword position colors as a keyword; the same
        // spelling in identifier position falls through to the usual rules.
        // `async` followed by `throws` looks like `async` followed by a type
        // to the lookahead alone. A function modifier must lead its declaration;
        // method prefixes are colored by the grammar's signature rule.
        let async_head = || {
            before
                .rsplit([';', '{', '}'])
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .all(|word| matches!(word, "static" | "extern" | "inline" | "\"C\""))
        };
        if word == "throws" {
            let prefix = before.trim_end();
            let after = rest.trim_start();
            let method_tail = prefix
                .trim_start()
                .strip_prefix(['-', '+'])
                .and_then(|head| head.split_once(')'))
                .is_some_and(|(_, tail)| !tail.trim().is_empty())
                && (!prefix.ends_with(')') || after.starts_with('('));
            // TextMate owns method annotations, with the same scope for bare
            // and typed throws. An identifier immediately after a parameter
            // type can instead be the parameter name.
            if method_tail && after.starts_with(['(', ';', '{']) {
                return None;
            }
        }
        if word != "async" || rest.trim_start().starts_with('^') || async_head() {
            if let Some(t) = soft_keyword_token(word, rest) {
                return Some((
                    t,
                    if word == "async" {
                        MOD_TUZO_ASYNC_ANNOTATION
                    } else {
                        0
                    },
                ));
            }
        }
        // Numbers never take a semantic color (`1.5` would otherwise make the
        // `5` a "member" — the digit-start guard is what keeps floats whole).
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        if macros.contains(word) {
            return Some((7, 0));
        }
        // Tuzo's language-level spellings: `auto` is a type deduced from
        // its initializer, `NPTask` the task-handle type, and `spawn:` /
        // `blockOn:` the two selectors that built it. None of them is an
        // `@interface`/typedef the index could learn from the AST, so they
        // are classified by shape here — the same color a real type or class
        // method would get.
        if word == "auto" {
            let after = rest.trim_start();
            let prefix = before.trim_end();
            let method_return = after.starts_with(')')
                && prefix.ends_with('(')
                && prefix[..prefix.len().saturating_sub(1)]
                    .trim_end()
                    .ends_with(['-', '+']);
            // A declaration's type position may sit behind specifiers: an
            // ivar line starts empty, a file-level static field starts with
            // `static`. Strip those and test the boundary that remains.
            const SPECIFIERS: &[&str] = &[
                "static",
                "extern",
                "register",
                "auto",
                "inline",
                "const",
                "volatile",
                "_Thread_local",
                "thread_local",
                "__block",
                "__weak",
                "__strong",
                "__unsafe_unretained",
                "@public",
                "@protected",
                "@private",
                "@internal",
                "@package",
            ];
            let mut head = prefix.trim_end();
            loop {
                let Some(last) = head.split_whitespace().last() else {
                    break;
                };
                if !SPECIFIERS.contains(&last) {
                    break;
                }
                head = head[..head.len() - last.len()].trim_end();
            }
            let local_decl = head.is_empty()
                || head.ends_with([';', '{', '}', '(', ','])
                || head.ends_with("for (");
            if method_return || local_decl {
                return Some((2, 0));
            }
        }
        if word == "NPTask" {
            return Some((2, 0));
        }
        // `obj.member` / `ptr->member`: a class method dispatches (function
        // color, clangd's method-call yellow), anything else reads as a
        // property — known field or not, it sits left of `=`. Selector parts
        // match per colon segment (`addObject:` answers to `addObject`) — the
        // whole-word compare is what left multi-part selectors colorless. A
        // class method carries `static`, clangd's modifier for `+` methods.
        let find_member = |info: &ClassInfo| {
            info.members
                .iter()
                .find(|m| selector_part_matches(word, &m.label))
                .map(|m| (m.kind, m.is_class_method))
        };
        let method_pair = |kind: u8, class_method: bool| -> (u8, u8) {
            if kind == kind::METHOD {
                (4, if class_method { MOD_STATIC } else { 0 })
            } else {
                (6, 0)
            }
        };
        if access {
            for info in self.classes.values() {
                if let Some((member_kind, class_method)) = find_member(info) {
                    return Some(method_pair(member_kind, class_method));
                }
            }
            return Some((6, 0));
        }
        let prefix_start = chain_start(before.as_bytes(), before.len());
        if prefix_start < before.len() {
            let name = compact(&format!("{}{word}", &before[prefix_start..]));
            if let Some(token) = self.named_type_token(&name) {
                return Some(token);
            }
            if self.namespaces.contains(&name) {
                return Some((0, 0));
            }
        } else if rest.trim_start_matches([' ', '\t']).starts_with("::")
            && self.namespaces.contains(word)
        {
            return Some((0, 0));
        }
        // Innermost scope wins: a local shadows anything global.
        if self.local_at(pos, word).is_some() {
            return Some((5, 0));
        }
        if !self.blocks.is_empty() {
            let name = self.narrow(word, pos);
            if name != word {
                if let Some(token) = self.named_type_token(&name) {
                    return Some(token);
                }
            }
        }
        if self.functions.contains_key(word) {
            return Some((4, 0));
        }
        for info in self.classes.values() {
            if let Some((member_kind, class_method)) = find_member(info) {
                return Some(method_pair(member_kind, class_method));
            }
        }
        // `NPTask`'s builtin class selectors. Only after the declared members:
        // a project class that declares its own `spawn:`/`blockOn:` must keep
        // its own instance/class-method color.
        if (word == "spawn" || word == "blockOn") && rest.trim_start().starts_with(':') {
            return Some((4, MOD_STATIC));
        }
        if self.enum_member_names.contains(word) {
            return Some((8, 0));
        }
        if self.enum_names.contains(word) {
            return Some((3, 0));
        }
        if let Some(token) = self.named_type_token(word) {
            return Some(token);
        }
        // Passthrough C surface, extracted from the real toolchain for the
        // headers this document includes — no name tables in the source.
        // User declarations above already had their chance, so a project
        // function named `printf` wins over the library's. A real prototype
        // also beats a macro *spelling*: macOS fortify defines `memset(...)`
        // as a macro, but the use in code still reads as the declared call.
        // Everything the toolchain table holds came from system headers, so
        // each shape carries `defaultLibrary` the way clangd's does.
        match c_table.decl(word) {
            Some((crate::cheader::DeclKind::Function, _)) => return Some((4, MOD_DEFAULT_LIBRARY)),
            Some((crate::cheader::DeclKind::Variable, _)) => return Some((5, MOD_DEFAULT_LIBRARY)),
            Some((crate::cheader::DeclKind::Typedef, _)) => return Some((2, MOD_DEFAULT_LIBRARY)),
            None => {}
        }
        // The toolchain's macro-only surface (`EOF`, `NULL`, `errno` on
        // macOS) colors as a macro wherever it appears.
        if c_table.macro_name(word).is_some() {
            return Some((7, MOD_DEFAULT_LIBRARY));
        }
        if self.global_vars.contains(word) {
            return Some((5, 0));
        }
        if self.namespaces.contains(word) {
            return Some((0, 0));
        }
        if self.field_at(word, pos).is_some() {
            return Some((6, 0));
        }
        None
    }

    fn named_type_token(&self, name: &str) -> Option<(u8, u8)> {
        if let Some(info) = self.classes.get(name) {
            return Some((
                1,
                if info.external {
                    MOD_DEFAULT_LIBRARY
                } else {
                    0
                },
            ));
        }
        if self.protocols.contains_key(name)
            || self.layouts.contains_key(name)
            || self.typedef_types.contains_key(name)
        {
            return Some((2, 0));
        }
        None
    }

    /// The answer for one raw name at one position: `@using` first, a
    /// declaration next (the more specific answer), a namespace last. Shared by
    /// `resolve_at` (cursor) and `find_references` (every name occurrence), so
    /// the two can never disagree about what a name means.
    fn value_method_at(&self, text: &str, position: LspPosition) -> Option<&str> {
        if self.value_methods.is_empty() || !code_word_at(text, position) {
            return None;
        }
        let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
        let (start, end) = word_bounds(text.as_bytes(), offset)?;
        self.value_method_token(text, position, start, end)
    }

    fn value_method_token(
        &self,
        text: &str,
        position: LspPosition,
        start: usize,
        end: usize,
    ) -> Option<&str> {
        if self.value_methods.is_empty() {
            return None;
        }
        let word = &text[start..end];
        if let Some(site) = self.innermost_send(position) {
            return site.value_method.as_deref().filter(|_| {
                !range_contains(site.receiver, position)
                    && !site.args.iter().any(|arg| range_contains(*arg, position))
                    && selector_part_matches(word, &site.selector)
                    && (!site.selector.ends_with(':') || text[end..].trim_start().starts_with(':'))
            });
        }
        self.value_methods.iter().find_map(|(name, method)| {
            if !selector_part_matches(word, &method.selector) {
                return None;
            }
            self.by_name
                .get(name)?
                .iter()
                .any(|symbol| {
                    if !same_file(&symbol.path, &self.document)
                        || !range_contains(symbol.range, position)
                    {
                        return false;
                    }
                    let Some(begin) =
                        cst::source_map::SourceFile::lsp_to_offset(text, symbol.range.start)
                    else {
                        return false;
                    };
                    let Some(prefix) = text.get(begin..start) else {
                        return false;
                    };
                    !prefix.contains(['{', ';'])
                        && (prefix.trim_end().ends_with(')')
                            || text[end..].trim_start().starts_with(':'))
                })
                .then_some(name.as_str())
        })
    }

    fn resolve_candidate(&self, candidate: &str, position: LspPosition) -> Option<Resolved> {
        // A name a `@using` introduces is checked first, the order the
        // elaborator resolves in: the binder has already rejected a file where
        // one would shadow a declaration, so a name import is the answer
        // wherever it applies.
        if let Some((_, target)) = self.aliases.iter().find(|(name, _)| *name == candidate) {
            return Some(Resolved::Symbol(target.clone()));
        }
        // A declaration beats a namespace of the same name: it is the more
        // specific answer.
        if self.by_name.contains_key(candidate) {
            return Some(Resolved::Symbol(self.narrow(candidate, position)));
        }
        if self.namespaces.contains(candidate) {
            return Some(Resolved::Namespace(candidate.to_string()));
        }
        None
    }

    /// The key a bare name at `position` stands for.
    ///
    /// `Player` written in three namespaces is one short name claiming three
    /// declarations, and answering with all three is a guess: inside
    /// `@namespace A` the elaborator reads it as `A::Player` (it prefixes a name
    /// written in a block with the block's fully-qualified name, walking outward
    /// when the inner name does not exist), so the block the cursor sits in
    /// decides. A name only one declaration claims, a name already written with
    /// a qualifier, and a name with no block around it all stay exactly as they
    /// were — the short form is indexed for them.
    fn narrow(&self, name: &str, position: LspPosition) -> String {
        if name.contains("::") {
            return name.to_string();
        }
        // Ambiguity means a *qualified* declaration shares this short name. A
        // name claimed only by bare declarations (the same class in two headers,
        // a selector implemented in two classes) has nothing to choose between.
        let ambiguous = self
            .by_name
            .get(name)
            .is_some_and(|symbols| symbols.iter().any(|symbol| symbol.lookup != name));
        if !ambiguous {
            return name.to_string();
        }
        // `@using A;` first, then the block walk outward: the same order the
        // elaborator's `ns_fqn` tries a name, and the same reason the innermost
        // block wins — the nearer name is the one the compiler resolves to.
        let walk = self
            .using_namespaces
            .iter()
            .map(String::as_str)
            .chain(self.enclosing_namespaces(position));
        for prefix in walk {
            let scoped = format!("{prefix}::{name}");
            if self.by_name.contains_key(&scoped) {
                return scoped;
            }
        }
        name.to_string()
    }

    /// The `@namespace` blocks containing `position`, innermost first.
    ///
    /// Blocks are per file: an imported header's block covers its own lines, so
    /// only the document's blocks can say anything about a position in it.
    fn enclosing_namespaces(&self, position: LspPosition) -> Vec<&str> {
        let mut blocks: Vec<&NamespaceBlock> = self
            .blocks
            .iter()
            .filter(|block| {
                same_file(&block.path, &self.document)
                    && block.range.start <= position
                    && position <= block.range.end
            })
            .collect();
        // Innermost first: of two blocks holding the cursor, the one that starts
        // later is written inside the other, so its name is the longer prefix.
        blocks.sort_by(|a, b| {
            b.range
                .start
                .cmp(&a.range.start)
                .then(a.range.end.cmp(&b.range.end))
        });
        blocks
            .into_iter()
            .map(|block| block.name.as_str())
            .collect()
    }

    /// Declarations of the name at `position` — the editor's
    /// `textDocument/definition` answer: a declared namespace block answers
    /// with the block, a namespace the index only knows by name with nothing,
    /// an unknown name with nothing.
    pub fn definitions_at(&self, text: &str, position: LspPosition) -> Vec<Location> {
        if let Some(binding) = self.loop_locals.iter().rev().find(|binding| {
            range_contains(binding.declaration, position)
                || binding
                    .uses
                    .iter()
                    .any(|range| range_contains(*range, position))
        }) {
            return vec![Location {
                name: binding.local.name.clone(),
                kind: kind::VARIABLE,
                detail: binding.local.type_spelling.clone(),
                container: Some(binding.owner.clone()),
                path: self.document.clone(),
                range: binding.declaration,
            }];
        }
        match self.resolve_at(text, position) {
            Some(Resolved::Symbol(name)) => self.definitions(&name),
            _ => Vec::new(),
        }
    }

    /// Every reference to the symbol under `position`, in the edited document.
    ///
    /// The answer is a text scan confirmed by the same resolution the cursor
    /// uses: `find_references` walks the document's maximal name tokens —
    /// type references have no source origin of their own in the AST
    /// (`AstType` carries no position), so the text is the only place that sees
    /// every occurrence — and keeps a token only when resolving it at its own
    /// position yields the same symbol the cursor resolved to. That last step
    /// is what excludes a same-named symbol in another namespace: the bare
    /// `Player` written in `@namespace B` resolves to `B::Player` and drops out
    /// of `A::Player`'s references.
    ///
    /// v1 scope: the edited document only, declaration-name symbols plus
    /// selector references (`token:` is tried when `token` alone does not
    /// resolve); local-variable reads are not in the declaration index, so a
    /// reference to one is answered by its declaration alone.
    pub fn find_references(&self, text: &str, position: LspPosition) -> Vec<Location> {
        let Some(Resolved::Symbol(target)) = self.resolve_at(text, position) else {
            return Vec::new();
        };
        self.find_references_for_target(text, &target)
    }

    pub(crate) fn find_references_for_target(&self, text: &str, target: &str) -> Vec<Location> {
        let ranges = self
            .scan_target_tokens(text, target)
            .into_iter()
            .map(|(_, start, end)| LspRange {
                start: offset_to_position(text, start),
                end: offset_to_position(text, end),
            })
            .collect::<Vec<_>>();

        // The declarations themselves are references too (LSP's
        // `includeDeclaration` defaults to true), and they are the answer for a
        // symbol the scan cannot see (a local, for instance). A scan range that
        // sits inside a declaration's own extent is the same reference, not a
        // second one: the name is on the declaration's first line, and the
        // extent starts where the declaration starts (the `@interface`
        // keyword), so equality would never hold.
        let mut locations: Vec<Location> = self.definitions(&target);
        // The scan only saw the edited document: every range it produced is a
        // position in this index's own file.
        for range in ranges {
            let duplicate = locations.iter().any(|l| {
                l.path == self.document
                    && l.range.start.line == range.start.line
                    && l.range.start.character <= range.start.character
                    && (l.range.end.line > range.end.line
                        || (l.range.end.line == range.end.line
                            && l.range.end.character >= range.end.character))
            });
            if !duplicate {
                locations.push(Location {
                    name: target.to_string(),
                    kind: 1,
                    detail: String::new(),
                    container: None,
                    path: self.document.clone(),
                    range,
                });
            }
        }
        locations.sort_by(|a, b| (&a.path, a.range.start).cmp(&(&b.path, b.range.start)));
        locations.dedup_by(|a, b| a.path == b.path && a.range.start == b.range.start);
        locations
    }

    /// Every maximal name token of the document that resolves to `target`,
    /// with its byte extent — the scan shared by `find_references` and the
    /// rename.
    ///
    /// The forms a usage may be written in: the full name, its short form, and
    /// — for a selector, which the token scan reads without its trailing colon
    /// — the colon-stripped form. A token is kept only when resolving it at
    /// its own position yields `target`: the step that excludes a same-named
    /// symbol in another namespace (the bare `Player` written in
    /// `@namespace B` resolves to `B::Player` and drops out of
    /// `A::Player`'s occurrences).
    fn scan_target_tokens(&self, text: &str, target: &str) -> Vec<(String, usize, usize)> {
        let mut forms: Vec<String> = vec![target.to_string()];
        if let Some(short) = target.rsplit("::").next() {
            if short != target && !forms.iter().any(|f| f == short) {
                forms.push(short.to_string());
            }
        }
        let stripped = target.trim_end_matches(':');
        if !forms.iter().any(|f| f == stripped) {
            forms.push(stripped.to_string());
        }
        let mask = code_mask(text);
        name_tokens(text, &mask)
            .into_iter()
            .filter(|(token, _, _)| forms.iter().any(|f| f == token))
            .filter(|(token, start, _)| {
                // A selector occurrence is written `name:`; try the colon
                // when the bare name does not resolve (methods are keyed by
                // their selector).
                let at = offset_to_position(text, *start);
                self.resolve_candidate(token, at)
                    .or_else(|| self.resolve_candidate(&format!("{token}:"), at))
                    .is_some_and(
                        |resolved| matches!(&resolved, Resolved::Symbol(name) if name == target),
                    )
            })
            .collect()
    }

    /// Occurrences in `text` that resolve to a declaration carrying a
    /// deprecation attribute, with the declaration's key.
    ///
    /// The scan is the position-confirmed one [`Self::find_references`] uses,
    /// so a token that resolves to another symbol — a local shadowing the
    /// name, a member of a different class — is never struck through.
    /// Deprecation is presentation in Tuzo: the editor publishes it as LSP's
    /// `Deprecated` diagnostic tag (2), which clients draw as a strikethrough
    /// (clangd's rendering of a deprecated use). The declaration itself is
    /// included: it is the declaration that was marked, and it is the token
    /// a reader wants to see retired.
    pub fn deprecated_occurrences(&self, text: &str) -> Vec<(String, LspRange)> {
        if self.deprecated.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<(String, LspRange)> = Vec::new();
        for name in self.deprecated.keys() {
            // Only a name the declaration index resolves can be confirmed at
            // each occurrence: a deprecated local or enumerator has no entry
            // to resolve the token against, and guessing by spelling alone
            // would strike unrelated names.
            if !self.by_name.contains_key(name) {
                continue;
            }
            for (token, start, end) in self.scan_target_tokens(text, name) {
                let position = offset_to_position(text, start);
                // A local shadows the file-scope symbol and gets the local's
                // color from `classify_token`; it is not a use.
                if self.local_at(position, &token).is_some() {
                    continue;
                }
                out.push((
                    name.clone(),
                    LspRange {
                        start: position,
                        end: offset_to_position(text, end),
                    },
                ));
            }
        }
        out.sort_by_key(|(_, range)| (range.start.line, range.start.character));
        out.dedup_by(|a, b| a.1.start == b.1.start && a.1.end == b.1.end);
        out
    }

    /// The message a deprecated declaration's attribute spells, when it has
    /// one (`[[deprecated("use g")]]`).
    pub fn deprecated_message(&self, name: &str) -> Option<&str> {
        self.deprecated.get(name).and_then(Option::as_deref)
    }

    /// The range rename should preselect: the name under the cursor, and —
    /// for a qualified name — its last segment only, so renaming `A::Player`
    /// keeps the qualifier. A selector's range carries its trailing colon (the
    /// spelling the text has). A namespace declines: in v1 there is no
    /// consistent set of occurrences for one, and a partial answer is worse
    /// than none.
    pub fn rename_range_at(&self, text: &str, position: LspPosition) -> Option<LspRange> {
        let Some(Resolved::Symbol(target)) = self.resolve_at(text, position) else {
            return None;
        };
        if self.namespaces.contains(&target) {
            return None;
        }
        let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
        let is_selector = target.ends_with(':');
        for (token, start, end) in self.scan_target_tokens(text, &target) {
            let (seg_start, seg_end) = rename_segment(&token, start, end, is_selector, text);
            // The end is inclusive: an editor reports the position after the
            // last character when a word is selected.
            if offset >= seg_start && offset <= seg_end {
                return Some(LspRange {
                    start: offset_to_position(text, seg_start),
                    end: offset_to_position(text, seg_end),
                });
            }
        }
        None
    }

    /// Every range rename must replace for the symbol under `position`, in the
    /// edited document: the same occurrences `find_references` scans, each
    /// shrunk to the segment a rename rewrites.
    pub fn rename_ranges(&self, text: &str, position: LspPosition) -> Vec<LspRange> {
        let Some(Resolved::Symbol(target)) = self.resolve_at(text, position) else {
            return Vec::new();
        };
        if self.namespaces.contains(&target) {
            return Vec::new();
        }
        let is_selector = target.ends_with(':');
        self.scan_target_tokens(text, &target)
            .into_iter()
            .map(|(token, start, end)| {
                let (seg_start, seg_end) = rename_segment(&token, start, end, is_selector, text);
                LspRange {
                    start: offset_to_position(text, seg_start),
                    end: offset_to_position(text, seg_end),
                }
            })
            .collect()
    }

    /// Completion candidates whose name starts with `prefix` (case-sensitive, as
    /// the language is). An empty prefix offers everything the index knows.
    ///
    /// A qualified name also answers for its tail segments, so the short
    /// spelling of a namespace reaches it — see [`Self::answers_prefix`].
    ///
    /// Names are deduplicated: a class declared in a header and implemented in
    /// this file is one entry, not two. Ordering is alphabetical so the editor's
    /// own ranking (and fuzzy matching) starts from a stable list.
    pub fn complete(&self, prefix: &str) -> Vec<Completion> {
        let mut seen: Vec<(&str, u8)> = Vec::new();
        let mut completions: Vec<Completion> = Vec::new();
        for symbol in self.by_name.values().flatten() {
            if self.value_methods.contains_key(&symbol.lookup)
                || !answers_prefix(&symbol.lookup, prefix)
            {
                continue;
            }
            let key = (symbol.lookup.as_str(), symbol.kind);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            completions.push(Completion {
                label: symbol.lookup.clone(),
                kind: completion_kind(symbol.kind),
                // A function's own detail is its name, which the label already
                // says. The signature is what a popup's right-hand column is
                // for (clangd prints the prototype there), and the declaration
                // the index walked already holds it.
                detail: match symbol.kind {
                    kind::FUNCTION => self
                        .functions
                        .get(&symbol.lookup)
                        .map(|signature| signature.label.clone())
                        .unwrap_or_else(|| symbol.detail.clone()),
                    _ => symbol.detail.clone(),
                },
            });
            if completions.len() >= COMPLETION_LIMIT {
                break;
            }
        }
        // Namespaces are names too: after `Game::` the answers are the names
        // inside it, and a namespace is one of them (`Game::Entities` before
        // the class it holds).
        for namespace in self
            .namespaces
            .iter()
            .filter(|name| name.starts_with(prefix))
        {
            if completions.len() >= COMPLETION_LIMIT {
                break;
            }
            if completions
                .iter()
                .any(|completion| completion.label == *namespace)
            {
                continue;
            }
            completions.push(Completion {
                label: namespace.clone(),
                kind: completion_kind(kind::NAMESPACE),
                detail: "namespace".to_string(),
            });
        }
        completions.sort_by(|a, b| a.label.cmp(&b.label));
        completions
    }

    // -- building ------------------------------------------------------------

    fn visit<'a>(
        &mut self,
        decls: impl IntoIterator<Item = &'a AstDecl>,
        container: Option<&str>,
        source_map: &SourceMap,
        document: &str,
        text_of: &mut impl FnMut(&str) -> Option<String>,
    ) -> Vec<Symbol> {
        let mut out = Vec::new();
        for decl in decls {
            if let Some(span) = bare_reference_name(decl, &self.reference_classes) {
                self.bare_reference_names.push(span);
            }
            // Member tables and scopes are collected on the way down: both need
            // the declaration plus its enclosing container, which is exactly
            // what this loop has.
            if let (Some(name), AstDeclData::Class { .. }) = (&decl.name, &decl.data) {
                let external = decl_path(decl, source_map)
                    .map(|path| !same_file(&path, document))
                    .unwrap_or(false);
                self.register_class(name, &decl.data, external);
                if let Some(source_name) = value_interface_name(decl) {
                    self.register_class(source_name, &decl.data, external);
                }
            }
            if let (
                Some(name),
                AstDeclData::Protocol {
                    parents,
                    required_methods,
                    optional_methods,
                    ..
                },
            ) = (&decl.name, &decl.data)
            {
                // A protocol's whole API surface is its selector list — no
                // parameter types come with it, so members carry no signature.
                self.protocol_parents.insert(name.clone(), parents.clone());
                let members = self.protocols.entry(name.clone()).or_default();
                for selector in required_methods.iter().chain(optional_methods.iter()) {
                    if !members.iter().any(|existing| existing.label == *selector) {
                        members.push(MemberEntry {
                            label: selector.clone(),
                            kind: kind::METHOD,
                            detail: "-".to_string(),
                            is_class_method: false,
                            type_name: None,
                            type_spelling: String::new(),
                            signature: None,
                        });
                    }
                }
            }
            if let AstDeclData::Enum { members, .. } = &decl.data {
                if let Some(name) = &decl.name {
                    self.enum_names
                        .insert(name.rsplit("::").next().unwrap_or(name).to_string());
                }
                for member in members {
                    self.enum_member_names
                        .insert(member.rsplit("::").next().unwrap_or(member).to_string());
                }
            }
            if let (
                Some(name),
                AstDeclData::Function {
                    return_type,
                    params,
                    has_variadic,
                    typed_variadic,
                    ..
                },
            ) = (&decl.name, &decl.data)
            {
                if !self.value_methods.contains_key(name) {
                    self.functions.entry(name.clone()).or_insert_with(|| {
                        function_signature(
                            name,
                            return_type.as_deref(),
                            params.as_deref(),
                            *has_variadic,
                            typed_variadic.as_ref(),
                            &self.reference_classes,
                        )
                    });
                }
            }
            if let Some(scope) = self.document_scope(decl, container, source_map, document, text_of)
            {
                self.scopes.push(scope);
            }
            // A declaration this index cannot name itself (a namespace the
            // elaborator left anonymous, a forward declaration) still has
            // children worth indexing: descend either way, and let a nameless
            // container's contents stand in its place rather than vanish.
            let symbol = self.symbol_for(decl, container, source_map, text_of);
            let inner_container = symbol
                .as_ref()
                .map(|symbol| symbol.lookup.clone())
                .or_else(|| container.map(str::to_string));
            let children = self.visit(
                nested_decls(decl),
                inner_container.as_deref(),
                source_map,
                document,
                text_of,
            );
            match symbol {
                Some(mut symbol) => {
                    symbol.children = children;
                    self.record(&symbol);
                    if symbol.kind == kind::VARIABLE {
                        self.global_vars.insert(symbol.lookup.clone());
                    }
                    out.push(symbol);
                }
                None => out.extend(children),
            }
        }
        out
    }

    /// Record every declaration whose attributes mark it deprecated, on the
    /// same walk the symbol tree takes. Keyed by `decl.name`, exactly as
    /// [`Self::by_name`] is, so the two never disagree about who is deprecated.
    fn collect_deprecated<'a>(&mut self, decls: impl IntoIterator<Item = &'a AstDecl>) {
        for decl in decls {
            if let Some(name) = &decl.name {
                if let Some(message) = deprecation_message(decl) {
                    self.deprecated.entry(name.clone()).or_insert(message);
                }
            }
            self.collect_deprecated(nested_decls(decl));
        }
    }

    /// Record every aggregate field's declaration position, mirroring the
    /// layout engine's walk (same aggregates, same synthesized class
    /// aggregate) so the field hover and the struct card agree on what exists.
    fn collect_field_positions(
        &mut self,
        decls: &[AstDecl],
        source_map: &SourceMap,
        lookup: &mut impl FnMut(&str) -> Option<String>,
    ) {
        for decl in decls {
            match &decl.data {
                AstDeclData::Aggregate {
                    fields, is_union, ..
                } => {
                    if let Some(name) = &decl.name {
                        self.record_fields(
                            fields.iter(),
                            name,
                            *is_union,
                            decl,
                            source_map,
                            lookup,
                        );
                    }
                    self.collect_field_positions(fields, source_map, lookup);
                }
                AstDeclData::Typedef {
                    struct_fields,
                    aliased_type,
                    ..
                } => {
                    // The layout engine keys a typedef'd aggregate by its alias
                    // (`extend_layouts_with_typedef_aggregates` installs that
                    // entry), so the fields answer under the same name.
                    if let (Some(name), false) = (&decl.name, struct_fields.is_empty()) {
                        let is_union = matches!(
                            aliased_type.as_deref().map(|t| t.tag),
                            Some(cst::TagKind::Union)
                        );
                        self.record_fields(
                            struct_fields.iter(),
                            name,
                            is_union,
                            decl,
                            source_map,
                            lookup,
                        );
                    }
                    self.collect_field_positions(struct_fields, source_map, lookup);
                }
                AstDeclData::Class {
                    methods,
                    ivars,
                    impl_vars,
                    ..
                } => {
                    // The layout engine keys a class's implicit ivar aggregate
                    // by the class name; mirror that so ivar hover works too.
                    if let Some(name) = &decl.name {
                        let ivars = ivars.iter().chain(impl_vars.iter());
                        self.record_fields(ivars, name, false, decl, source_map, lookup);
                    }
                    self.collect_field_positions(methods, source_map, lookup);
                }
                AstDeclData::Namespace(inner) => {
                    self.collect_field_positions(inner, source_map, lookup);
                }
                _ => {}
            }
        }
    }

    /// Record `fields` against `owner`'s extent: the cursor must sit inside
    /// the aggregate's body, and the field is found by name — a field's own
    /// span is unreliable across declarator shapes (fn-pointers, arrays,
    /// bit-fields land their line/col on a trailing token, not the name).
    fn record_fields<'a>(
        &mut self,
        fields: impl Iterator<Item = &'a AstDecl>,
        struct_name: &str,
        is_union: bool,
        owner: &AstDecl,
        source_map: &SourceMap,
        lookup: &mut impl FnMut(&str) -> Option<String>,
    ) {
        let span = source_map.span_from_node(
            (owner.line as u32, owner.col as u32),
            (owner.end_line as u32, owner.end_col as u32),
        );
        if span.is_synthetic() {
            return;
        }
        let path = source_map.registry().path_of(span.file).to_string();
        let Some(text) = lookup(&path) else { return };
        let range = source_map.to_lsp_range(&span, &text);
        for field in fields {
            let (Some(name), AstDeclData::Ivar { .. }) = (&field.name, &field.data) else {
                continue;
            };
            self.field_positions
                .entry(name.clone())
                .or_default()
                .push(FieldRef {
                    struct_name: struct_name.to_string(),
                    is_union,
                    path: path.clone(),
                    range,
                    line: mapped_line(source_map, field.line),
                });
        }
    }

    /// Record a class's members and ancestor, from any file (a local's type is
    /// usually declared in a header). Declaration and implementation merge into
    /// one entry; the first non-empty ancestor wins, since an `@implementation`
    /// records only the implicit root.
    fn register_class(&mut self, name: &str, data: &AstDeclData, external: bool) {
        let AstDeclData::Class {
            super_name,
            methods,
            properties,
            ivars,
            impl_vars,
            type_params,
            ..
        } = data
        else {
            return;
        };
        let entry = self.classes.entry(name.to_string()).or_default();
        if entry.super_name.is_none() {
            entry.super_name = super_name.clone();
        }
        if entry.type_params.is_empty() {
            entry.type_params = type_params.clone();
        }
        entry.external |= external;
        let members = methods
            .iter()
            .chain(properties.iter())
            .chain(ivars.iter())
            .chain(impl_vars.iter())
            .filter_map(|decl| class_member(decl, &self.reference_classes));
        for member in members {
            if !entry
                .members
                .iter()
                .any(|existing| existing.label == member.label)
            {
                entry.members.push(member);
            }
        }
    }

    /// The scope a declaration opens in the document being edited (`None` for
    /// declarations elsewhere, and for kinds that open none).
    fn document_scope(
        &mut self,
        decl: &AstDecl,
        container: Option<&str>,
        source_map: &SourceMap,
        document: &str,
        text_of: &mut impl FnMut(&str) -> Option<String>,
    ) -> Option<Scope> {
        let (params, body, self_type) = match &decl.data {
            AstDeclData::Method { params, body, .. } => {
                (params.as_deref(), body.as_deref(), container)
            }
            AstDeclData::Function { params, body, .. } => {
                (params.as_deref(), body.as_deref(), None)
            }
            AstDeclData::Variable { .. } => {
                // A file-scope variable is visible everywhere in the document.
                let path = decl_path(decl, source_map)?;
                if !same_file(&path, document) || container.is_some() {
                    return None;
                }
                let name = decl.name.clone()?;
                let (class, protocols, type_args) = match &decl.data {
                    AstDeclData::Variable { var_type, .. } => var_type
                        .as_deref()
                        .map(|ty| {
                            (
                                ast_type_name(ty),
                                ast_id_protocols(ty),
                                ast_type_args(ty, &self.reference_classes),
                            )
                        })
                        .unwrap_or_default(),
                    _ => (None, Vec::new(), Vec::new()),
                };
                // A name only enters the scope when its type says something:
                // a class to complete against or a protocol an id conforms to.
                if class.is_none() && protocols.is_empty() {
                    return None;
                }
                let spelling = match &decl.data {
                    AstDeclData::Variable { var_type, .. } => var_type
                        .as_deref()
                        .map(|t| ast_type_spell(t, &self.reference_classes))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                return Some(Scope {
                    range: None,
                    owner: "<file>".to_string(),
                    self_type: None,
                    is_class_method: false,
                    locals: vec![ScopeLocal {
                        value_receiver: match &decl.data {
                            AstDeclData::Variable { var_type, .. } => var_type
                                .as_deref()
                                .and_then(|ty| value_receiver_type(ty, &self.typedef_types)),
                            _ => None,
                        },
                        name: name.clone(),
                        class,
                        protocols,
                        type_args,
                        type_spelling: spelling,
                        decl_line: Some(mapped_line(source_map, decl.line)),
                    }],
                    hover_locals: vec![],
                });
            }
            _ => return None,
        };

        let path = decl_path(decl, source_map)?;
        if !same_file(&path, document) {
            return None;
        }
        let span = source_map.span_from_node(
            (decl.line as u32, decl.col as u32),
            (decl.end_line as u32, decl.end_col as u32),
        );
        let text = text_of(&path)?;
        let mut scope = Scope {
            range: Some(source_map.to_lsp_range(&span, &text)),
            owner: decl.name.clone().unwrap_or_default(),
            self_type: self_type.map(str::to_string),
            is_class_method: matches!(decl.data, AstDeclData::Method { is_class_method: true, .. }),
            locals: Vec::new(),
            hover_locals: Vec::new(),
        };

        // Parameters.
        let mut param = params;
        while let Some(current) = param {
            if let (Some(name), Some(ty)) = (&current.name, current.par_type.as_deref()) {
                let class = cst_type_name(ty);
                let protocols = cst_id_protocols(ty);
                let type_args = cst_type_args(ty, &self.reference_classes);
                let spelling = cst_type_spell(ty, &self.reference_classes);
                if class.is_some() || !protocols.is_empty() {
                    scope.locals.push(ScopeLocal {
                        value_receiver: value_receiver_type(
                            &AstType::from_cst_type(ty),
                            &self.typedef_types,
                        ),
                        name: name.clone(),
                        class: class.clone(),
                        protocols: protocols.clone(),
                        type_args: type_args.clone(),
                        type_spelling: spelling.clone(),
                        decl_line: None,
                    });
                }
                scope.hover_locals.push(ScopeLocal {
                    value_receiver: None,
                    name: name.clone(),
                    class,
                    protocols,
                    type_args,
                    type_spelling: spelling.clone(),
                    decl_line: None,
                });
                // No type hint at a DECLARATION site: the type is spelled right
                // before the name, so `int value` reading `value -> int` is
                // noise (clangd does not emit it either). USE sites keep their
                // hint — see the `VarRef` arm of the body walk.
            }
            param = current.next.as_deref();
        }
        // No return-type hint after the parameter list: `(int a) -> int`
        // repeats the type already spelled at the start of the same line.
        // The enclosing class's ivars are visible by name inside its methods.
        if let Some(class) = self_type {
            if let Some(info) = self.classes.get(class) {
                for member in &info.members {
                    if let (Some(class_name), false) = (&member.type_name, member.is_class_method) {
                        scope.locals.push(ScopeLocal {
                            value_receiver: None,
                            name: member.label.clone(),
                            class: Some(class_name.clone()),
                            protocols: Vec::new(),
                            // A member's declared type is recorded by name
                            // alone: no type arguments to carry.
                            type_args: Vec::new(),
                            type_spelling: member.type_spelling.clone(),
                            decl_line: None,
                        });
                        scope.hover_locals.push(ScopeLocal {
                            value_receiver: None,
                            name: member.label.clone(),
                            class: Some(class_name.clone()),
                            protocols: Vec::new(),
                            type_args: Vec::new(),
                            type_spelling: member.type_spelling.clone(),
                            decl_line: None,
                        });
                    }
                }
            }
        }
        // Locals declared in the body, and the sends they contain.
        if let Some(body) = body {
            let mut walk = BodyWalk {
                value_methods: &self.value_methods,
                typedef_types: &self.typedef_types,
                reference_classes: &self.reference_classes,
                owner: &scope.owner,
                for_in_bindings: &self.for_in_bindings,
                loop_locals: &mut self.loop_locals,
                bare_reference_names: &mut self.bare_reference_names,
                locals: &mut scope.locals,
                hover_locals: &mut scope.hover_locals,
                sites: &mut self.sites,
                calls: &mut self.calls,
                type_hints: &mut self.type_hints,
                member_uses: &mut self.member_uses,
                line_offsets: self.line_offsets.clone(),
                layouts: &self.layouts,
                source_map,
                document: &path,
                text: &text,
                chain_bases: HashSet::new(),
            };
            walk.stmt(body);
        }
        Some(scope)
    }

    pub(crate) fn is_static_c_format(&self, literal: LspRange) -> bool {
        self.calls
            .iter()
            .any(|call| call.static_c_format == Some(literal))
    }

    /// The class whose members answer a completion at `position`, when the
    /// cursor sits in the *selector* position of a message send.
    ///
    /// `None` when the cursor is on the receiver or on an argument (those are
    /// not selector positions), when the send is unknown, or when the receiver's
    /// type cannot be determined (an `id`, a scalar, an expression the checker
    /// did not type) — completion then offers the global names instead of
    /// guessing.
    pub fn send_receiver(&self, position: LspPosition) -> Option<ReceiverInfo> {
        let site = self.innermost_send(position)?;
        // The cursor sitting on the receiver is not a selector position. A
        // class-name receiver's node is rewritten over the whole send by the
        // elaborator (its span carries no receiver-only information), so that
        // check only applies when the recorded receiver is narrower than the
        // send.
        let receiver_is_precise = site.receiver != site.send;
        if (receiver_is_precise && range_contains(site.receiver, position))
            || site.args.iter().any(|arg| range_contains(*arg, position))
        {
            return None;
        }
        self.receiver_for_site(site, position)
    }

    fn innermost_send(&self, position: LspPosition) -> Option<&SendSite> {
        self.sites
            .iter()
            .filter(|site| range_contains(site.send, position))
            .max_by_key(|site| (site.send.start.line, site.send.start.character))
    }

    /// A receiver the checker typed but nobody named: its type is the answer,
    /// and an `id<P>` type is a protocol, not a class.
    fn receiver_from_type(
        &self,
        receiver_type: &Option<String>,
        receiver_protocols: &[String],
        receiver_type_args: &[String],
    ) -> Option<ReceiverInfo> {
        if receiver_type.is_some() || !receiver_protocols.is_empty() {
            Some(ReceiverInfo {
                value_receiver: None,
                class: receiver_type.clone(),
                protocols: receiver_protocols.to_vec(),
                is_class_receiver: false,
                type_args: receiver_type_args.to_vec(),
            })
        } else {
            None
        }
    }

    /// The signature the cursor is inside a call of, with the parameter it is
    /// filling in.
    ///
    /// Message sends answer from the receiver's class (the same resolution
    /// member completion uses), free calls from the function table. `None` when
    /// the cursor is not inside a call this index can type — the editor then
    /// shows nothing rather than a wrong signature.
    pub fn signature_help(&self, position: LspPosition) -> Option<SignatureHelp> {
        if let Some(site) = self.innermost_send(position) {
            if let Some(method) = site
                .value_method
                .as_ref()
                .and_then(|name| self.value_methods.get(name))
            {
                let mut signature = method.signature.clone();
                signature.label = format!("{} [struct {}]", signature.label, method.tag);
                return Some(SignatureHelp {
                    active_parameter: active_parameter(
                        &site.args,
                        position,
                        signature.parameters.len(),
                    ),
                    active_signature: 0,
                    signatures: vec![signature],
                });
            }
            let receiver = self.receiver_for_site(site, position)?;
            let Some(class) = receiver.class else {
                // An `id<P>` receiver has no class, so no declared signature to
                // show: signature help is class-member-shaped, and a protocol's
                // selectors carry no parameter list.
                return None;
            };
            if !self.can_use_method(&class, &site.selector, receiver.is_class_receiver, Some(position)) {
                return None;
            }
            let signature = self.method_signature_in(&class, &site.selector)?;
            // Several declarations of one selector can differ (a category
            // overriding it); the first is the one to show, and every candidate
            // is reported so the editor can offer the rest.
            let mut signatures = vec![signature];
            signatures.extend(
                self.method_signatures_in(&class, &site.selector)
                    .into_iter()
                    .skip(1),
            );
            // A concrete receiver instantiates its class: the parameters in
            // the signature it is filling in are the receiver's arguments.
            let type_params = self
                .classes
                .get(&class)
                .map(|info| info.type_params.clone())
                .unwrap_or_default();
            if !receiver.type_args.is_empty() && !type_params.is_empty() {
                signatures = signatures
                    .into_iter()
                    .map(|signature| {
                        substitute_signature(&signature, &type_params, &receiver.type_args)
                    })
                    .collect();
            }
            return Some(SignatureHelp {
                active_parameter: active_parameter(
                    &site.args,
                    position,
                    signatures[0].parameters.len(),
                ),
                active_signature: 0,
                signatures,
            });
        }
        // A free call: the innermost one containing the cursor.
        let site = self
            .calls
            .iter()
            .filter(|site| range_contains(site.call, position))
            .max_by_key(|site| (site.call.start.line, site.call.start.character))?;
        let signature = self.functions.get(&site.name)?.clone();
        Some(SignatureHelp {
            active_parameter: active_parameter(&site.args, position, signature.parameters.len()),
            active_signature: 0,
            signatures: vec![signature],
        })
    }

    /// Use the deductions captured before the compiler replaced the `auto` marker.
    pub fn attach_autotype_hints(
        &mut self,
        declarations: &[(SourceSpan, AstType)],
        source_map: &SourceMap,
        text: &str,
        document: &str,
    ) {
        for (span, ty) in declarations {
            if span.is_synthetic() || !same_file(source_map.registry().path_of(span.file), document) {
                continue;
            }
            let range = source_map.to_lsp_range(span, text);
            let star = ty.is_pointer && !ty.is_block && !self.bare_reference_names.contains(span);
            self.type_hints.push(InlayHint {
                position: if star { range.start } else { range.end },
                label: if star { "*".into() } else { format!(" -> {}", ast_type_spell(ty, &self.reference_classes)) },
                kind: Some(1),
                padding: star.then_some((false, false)),
                category: HintCategory::Inferred,
            });
        }
    }

    pub fn attach_inlay_suppression(
        &mut self,
        for_headers: &[SourceSpan],
        subscripts: &[SourceSpan],
        for_in_tokens: &[SourceSpan],
        for_in_completion: &[SourceSpan],
        source_map: &SourceMap,
        text: &str,
        document: &str,
    ) {
        let project = |spans: &[SourceSpan]| {
            let mut ranges: Vec<_> = spans
                .iter()
                .filter(|span| same_file(source_map.registry().path_of(span.file), document))
                .map(|span| source_map.to_lsp_range(span, text))
                .collect();
            ranges.sort_by_key(|range| (range.start.line, range.start.character));
            ranges
        };
        self.inlay_for_headers = project(for_headers);
        self.inlay_subscripts = project(subscripts);
        self.for_in_tokens = project(for_in_tokens);
        self.for_in_completion = project(for_in_completion);
    }

    pub(crate) fn is_for_in_separator(&self, position: LspPosition) -> bool {
        self.for_in_tokens
            .iter()
            .any(|range| range.start <= position && position < range.end)
    }

    pub(crate) fn can_complete_for_in_separator(&self, position: LspPosition) -> bool {
        self.for_in_completion
            .iter()
            .any(|range| range.start < position && position <= range.end)
    }

    pub fn attach_block_end_hints(
        &mut self,
        block_ends: Vec<(SourceSpan, String)>,
        source_map: &SourceMap,
        text: &str,
        document: &str,
    ) {
        for (span, label) in block_ends {
            if !same_file(source_map.registry().path_of(span.file), document)
                || !matches!(span.source_text(source_map), Some("@end" | "@endns"))
            {
                continue;
            }
            self.block_end_hints.push(InlayHint {
                position: source_map.to_lsp_range(&span, text).end,
                label,
                kind: None,
                padding: Some((true, false)),
                category: HintCategory::BlockEnd,
            });
        }
    }

    /// The parameter-name inlays for every free-function call this index can
    /// type: each argument is labeled with the declared name of the parameter
    /// it fills in (clangd's gray, hover-less parameter hints).
    ///
    /// Message sends get none by construction — they live in `sites`, not
    /// `calls`, and a selector already names its arguments. A call no
    /// declaration describes (the document's own table first, then the
    /// system-header table) gets none: a missing hint is acceptable, a wrong
    /// label is not.
    pub fn inlay_hints(&self, c_table: &crate::cheader::CSignatures) -> Vec<InlayHint> {
        self.inlay_hints_with_options(c_table, InlayHintOptions::default())
    }

    pub fn inlay_hints_with_options(&self, c_table: &crate::cheader::CSignatures, options: InlayHintOptions) -> Vec<InlayHint> {
        if !options.enabled { return Vec::new(); }
        let mut hints: Vec<InlayHint> = Vec::new();
        for call in &self.calls {
            // A label is a parameter NAME: that is what the hint means. The C
            // headers spell most of their parameters without one
            // (`int printf(const char * __restrict, ...)`), so the format
            // families fall back to the name the standard gives them; every
            // other unnamed parameter keeps its silence rather than borrowing a
            // type or inventing a word.
            let parameter_labels: Vec<Option<String>> = match self.functions.get(&call.name) {
                Some(signature) => signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter_name(parameter))
                    .collect(),
                None => match c_table.decl(&call.name) {
                    Some((crate::cheader::DeclKind::Function, decl)) => decl
                        .params
                        .iter()
                        .enumerate()
                        .map(|(position, parameter)| {
                            parameter_name(parameter).or_else(|| {
                                crate::cheader::standard_parameter_name(&call.name, position + 1)
                                    .map(str::to_string)
                            })
                        })
                        .collect(),
                    _ => continue,
                },
            };
            for (arg, label) in call.hint_args.iter().zip(&parameter_labels) {
                let Some((position, is_literal)) = *arg else { continue };
                let show = match options.parameter_names {
                    ParameterNameHints::None => false,
                    ParameterNameHints::Literals => is_literal,
                    ParameterNameHints::All => true,
                };
                if show {
                    if let Some(name) = label {
                        hints.push(InlayHint { position, label: format!("{name}:"), kind: Some(2), padding: None, category: HintCategory::Parameter });
                    }
                }
            }
        }
        // Variable-use type hints, collected on the same analysis. Source order
        // so the array reads the way the file does.
        hints.extend(self.type_hints.iter().cloned());
        hints.extend(self.block_end_hints.iter().cloned());
        hints.retain(|hint| hint.category.enabled(options));
        hints.sort_by_key(|hint| (hint.position.line, hint.position.character));
        let mut for_headers = self.inlay_for_headers.iter().peekable();
        let mut subscripts = self.inlay_subscripts.iter().peekable();
        let mut for_end = None;
        let mut subscript_end = None;
        let position_key = |pos: LspPosition| (pos.line, pos.character);
        let covers = |ranges: &mut std::iter::Peekable<std::slice::Iter<'_, LspRange>>,
                      furthest_end: &mut Option<_>,
                      point| {
            while let Some(range) = ranges.next_if(|range| position_key(range.start) <= point) {
                *furthest_end = (*furthest_end).max(Some(position_key(range.end)));
            }
            // A hint after the last token can sit exactly at the closing delimiter.
            furthest_end.is_some_and(|end| point <= end)
        };
        hints.retain(|hint| {
            let point = position_key(hint.position);
            !covers(&mut subscripts, &mut subscript_end, point)
                && !(hint.kind == Some(1) && covers(&mut for_headers, &mut for_end, point))
        });
        hints
    }

    /// The receiver class of a send site, without the "is the cursor in an
    /// argument" rule: signature help *wants* the argument positions.
    fn receiver_for_site(&self, site: &SendSite, position: LspPosition) -> Option<ReceiverInfo> {
        if let Some(method) = site
            .value_method
            .as_ref()
            .and_then(|name| self.value_methods.get(name))
        {
            return Some(ReceiverInfo {
                value_receiver: Some(ValueReceiver {
                    tag: method.tag.clone(),
                    readonly: site.receiver_readonly,
                }),
                is_class_receiver: method.is_type_method,
                ..ReceiverInfo::default()
            });
        }
        if let Some(name) = &site.receiver_name {
            if let Some(resolved) = self.receiver_class(name, position) {
                return Some(resolved);
            }
        }
        self.receiver_from_type(
            &site.receiver_type,
            &site.receiver_protocols,
            &site.receiver_type_args,
        )
    }

    /// Every signature declared for `selector` in `class` or its ancestors.
    fn method_signatures_in(&self, class: &str, selector: &str) -> Vec<Signature> {
        let mut signatures: Vec<Signature> = Vec::new();
        let mut current = Some(class.to_string());
        let mut depth = 0usize;
        while let Some(name) = current {
            depth += 1;
            if depth > 32 {
                break;
            }
            let Some(info) = self.classes.get(&name) else {
                break;
            };
            for member in &info.members {
                if member.label == selector {
                    if let Some(signature) = &member.signature {
                        if !signatures
                            .iter()
                            .any(|existing| existing.label == signature.label)
                        {
                            signatures.push(signature.clone());
                        }
                    }
                }
            }
            current = info.super_name.clone();
        }
        signatures
    }

    fn method_signature_in(&self, class: &str, selector: &str) -> Option<Signature> {
        self.method_signatures_in(class, selector)
            .into_iter()
            .next()
    }

    // -- member completion ---------------------------------------------------

    /// Every name visible at `position`: the enclosing scope's parameters,
    /// `self`'s ivars and the body's locals, plus the file's globals.
    ///
    /// `Scope::locals` alone would leave scalars out (a plain `int i` is not
    /// receiver-shaped), so both lists are read. The first scope that names
    /// something keeps it, the innermost-first order `local_at` uses.
    fn visible_locals(&self, position: LspPosition) -> Vec<ScopeLocal> {
        let mut out: Vec<ScopeLocal> = Vec::new();
        for binding in self.loop_locals.iter().rev() {
            if binding.body.start <= position
                && position < binding.body.end
                && !out.iter().any(|local| local.name == binding.local.name)
            {
                out.push(binding.local.clone());
            }
        }
        for scope in &self.scopes {
            if let Some(range) = &scope.range {
                if !(range.start <= position && position <= range.end) {
                    continue;
                }
            }
            for local in scope.locals.iter().chain(scope.hover_locals.iter()) {
                if !out.iter().any(|existing| existing.name == local.name) {
                    out.push(local.clone());
                }
            }
        }
        out
    }

    /// The names visible at `position` under `prefix`, as completion items.
    ///
    /// Locals are not in the declaration index, and a receiver or an argument
    /// is usually named by one: a one-letter prefix that matches no declaration
    /// (`a` on the way to `[arr addObject:…]`) still has to offer `arr`, or the
    /// editor shows nothing at all.
    pub fn complete_locals(&self, prefix: &str, position: LspPosition) -> Vec<Completion> {
        let mut completions: Vec<Completion> = Vec::new();
        for local in self.visible_locals(position) {
            if !local.name.starts_with(prefix) {
                continue;
            }
            if completions
                .iter()
                .any(|completion| completion.label == local.name)
            {
                continue;
            }
            completions.push(Completion {
                label: local.name.clone(),
                kind: completion_kind(kind::VARIABLE),
                // The declared spelling is the detail column's content, the way
                // the declaration list shows a function's prototype.
                detail: local.type_spelling.clone(),
            });
        }
        completions.sort_by(|a, b| a.label.cmp(&b.label));
        completions
    }

    /// The scope whose extent contains `position`, smallest first, falling back
    /// to the file scope (locals of the enclosing method, then globals).
    pub fn scope_at(&self, position: LspPosition) -> Option<&Scope> {
        let containing = self
            .scopes
            .iter()
            .filter(|scope| {
                scope
                    .range
                    .is_some_and(|range| range_contains(range, position))
            })
            .min_by_key(|scope| scope.range.map(|range| range.end.line - range.start.line));
        containing.or_else(|| self.scopes.iter().find(|scope| scope.range.is_none()))
    }

    /// What a receiver name means at `position`: the class to complete members
    /// of, and whether the receiver is a class (so only class methods answer).
    ///
    /// `self` resolves through the enclosing method; a name resolves through the
    /// scopes or, failing that, through the classes themselves.
    pub fn receiver_class(&self, name: &str, position: LspPosition) -> Option<ReceiverInfo> {
        let scope = self.scope_at(position);
        if matches!(name, "self" | "super") {
            let scope = scope?;
            let mut class = scope.self_type.clone()?;
            if name == "super" {
                class = self.classes.get(&class)?.super_name.clone()?;
            }
            // `self` is the generic class itself: its "arguments" are the
            // declared parameters, so the substitution is the identity.
            let type_args = self
                .classes
                .get(&class)
                .map(|info| info.type_params.clone())
                .unwrap_or_default();
            return Some(ReceiverInfo {
                value_receiver: None,
                class: Some(class),
                protocols: Vec::new(),
                is_class_receiver: scope.is_class_method,
                type_args,
            });
        }
        // A qualified spelling (`Game::Player`) names a class, not an
        // expression: without this the class table below is never consulted and
        // a namespaced class used as a receiver answers no members at all.
        if !is_identifier(name) && !is_qualified_name(name) {
            return None;
        }
        let local = self
            .loop_local_at(position, name)
            .map(|binding| &binding.local)
            .or_else(|| scope?.locals.iter().rev().find(|local| local.name == name));
        if let Some(local) = local {
            return Some(ReceiverInfo {
                value_receiver: local.value_receiver.clone().filter(|value| {
                    self.value_methods
                        .values()
                        .any(|method| method.tag == value.tag)
                }),
                class: local.class.clone(),
                protocols: local.protocols.clone(),
                is_class_receiver: false,
                type_args: local.type_args.clone(),
            });
        }
        if self
            .value_methods
            .values()
            .any(|method| method.is_type_method && method.tag == name)
        {
            return Some(ReceiverInfo {
                value_receiver: Some(ValueReceiver {
                    tag: name.to_owned(),
                    readonly: false,
                }),
                is_class_receiver: true,
                ..ReceiverInfo::default()
            });
        }
        self.classes.contains_key(name).then(|| ReceiverInfo {
            value_receiver: None,
            class: Some(name.to_string()),
            protocols: Vec::new(),
            is_class_receiver: true,
            type_args: Vec::new(),
        })
    }

    fn can_use_method(&self, class: &str, selector: &str, is_class: bool, position: Option<LspPosition>) -> bool {
        self.method_access.resolve(class, selector, is_class).is_none_or(|(owner, access)| {
            let caller = position.and_then(|pos| self.scope_at(pos)).and_then(|scope| scope.self_type.as_deref());
            self.method_access.permits(caller, owner, access, true)
        })
    }

    pub(crate) fn method_access_at(&self, position: LspPosition) -> Option<cst::MethodAccess> {
        let site = self.innermost_send(position)?;
        let receiver = self.send_receiver(position)?;
        self.method_access.resolve(receiver.class.as_deref()?, &site.selector, receiver.is_class_receiver)
            .map(|(_, (access, _))| access)
    }

    pub fn receiver_completion(&self, receiver: &ReceiverInfo, prefix: &str, position: LspPosition) -> Vec<Completion> {
        let is_type_receiver = receiver.is_class_receiver;
        if let Some(receiver) = &receiver.value_receiver {
            let mut methods: Vec<_> = self
                .value_methods
                .values()
                .filter(|method| {
                    method.tag == receiver.tag
                        && method.is_type_method == is_type_receiver
                        && (!receiver.readonly || method.readonly)
                        && method.selector.starts_with(prefix)
                })
                .map(|method| Completion {
                    label: method.selector.clone(),
                    kind: completion_kind(kind::METHOD),
                    detail: format!(
                        "struct value method · {} · {}",
                        method.tag, method.signature.label
                    ),
                })
                .collect();
            methods.sort_by(|a, b| a.label.cmp(&b.label));
            return methods;
        }
        self.member_completion_at(
            receiver.class.as_deref(),
            &receiver.protocols,
            receiver.is_class_receiver,
            prefix,
            Some(position),
        )
    }

    pub fn incomplete_value_receiver(
        &self,
        text: &str,
        position: LspPosition,
    ) -> Option<ReceiverInfo> {
        let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
        let (receiver, written) = split_receiver(send_head(text, offset)?);
        if written.is_empty() || !written.trim().bytes().all(is_ident_byte) {
            return None;
        }
        self.receiver_class(receiver, position)
            .filter(ReceiverInfo::is_value)
    }

    /// Members of `class` (walking up the ancestor chain) and of the
    /// `protocols` an `id` receiver conforms to, filtered to what a receiver of
    /// that kind can call (class methods for a class receiver, instance members
    /// for an object) and by `prefix`. A concrete class was collected first, so
    /// it wins on a label conflict with a protocol member.
    pub fn member_completion(
        &self,
        class: Option<&str>,
        protocols: &[String],
        class_receiver: bool,
        prefix: &str,
    ) -> Vec<Completion> {
        self.member_completion_at(class, protocols, class_receiver, prefix, None)
    }

    fn member_completion_at(
        &self,
        class: Option<&str>,
        protocols: &[String],
        class_receiver: bool,
        prefix: &str,
        position: Option<LspPosition>,
    ) -> Vec<Completion> {
        let mut members: Vec<MemberEntry> = Vec::new();
        let mut current = class.map(str::to_string);
        let mut depth = 0usize;
        while let Some(name) = current {
            // A malformed hierarchy must not loop forever.
            depth += 1;
            if depth > 32 {
                break;
            }
            let Some(info) = self.classes.get(&name) else {
                break;
            };
            for member in &info.members {
                if member.is_class_method == class_receiver
                    && member.label.starts_with(prefix)
                    && !members
                        .iter()
                        .any(|existing| existing.label == member.label)
                {
                    members.push(member.clone());
                }
            }
            current = info.super_name.clone();
        }
        for protocol in protocols {
            if let Some(protocol_members) = self.protocols.get(protocol) {
                for member in protocol_members {
                    if member.is_class_method == class_receiver
                        && member.label.starts_with(prefix)
                        && !members
                            .iter()
                            .any(|existing| existing.label == member.label)
                    {
                        members.push(member.clone());
                    }
                }
            }
        }
        if let Some(class) = class {
            members.retain(|member| match member.kind {
                kind::METHOD => self.can_use_method(class, &member.label, class_receiver, position),
                kind::FIELD => self.method_access.resolve_ivar(class, &member.label)
                    .is_none_or(|(owner, access)| access.0 != cst::MethodAccess::Internal
                        || self.method_access.permits(None, owner, access, true)),
                _ => true,
            });
        }
        members.sort_by(|a, b| a.label.cmp(&b.label));
        members
            .into_iter()
            .map(|member| Completion {
                label: member.label,
                kind: completion_kind(member.kind),
                detail: member.detail,
            })
            .collect()
    }

    /// The rest of the selector a keyword send still has to write.
    ///
    /// With `[obj max:a b|` the answer is `b:`: the keywords already written pick
    /// the method out and the caret is typing the next one. The whole `max:b:`
    /// spelling is useless here — writing it would repeat the `max:` already on
    /// the line, which is exactly the spot where a selector is typed by hand and
    /// the list used to answer with unrelated names.
    ///
    /// The buffer is scanned rather than the AST walked: a send whose selector is
    /// half written does not parse, so there is no site to ask (signature help
    /// answers nothing there either), but the `[` and the receiver in front of
    /// the caret are right there in the text.
    pub fn send_keyword_completion(
        &self,
        text: &str,
        position: LspPosition,
    ) -> (LspRange, Vec<Completion>) {
        // Insert at the caret when nothing of a keyword is written yet.
        let caret = LspRange {
            start: position,
            end: position,
        };
        let Some(offset) = cst::source_map::SourceFile::lsp_to_offset(text, position) else {
            return (caret, Vec::new());
        };
        let Some(head) = send_head(text, offset) else {
            return (caret, Vec::new());
        };
        let bytes = text.as_bytes();
        let (receiver, written) = split_receiver(head);
        // `Max<int>` spells the class and its arguments: the class is the name.
        let receiver = receiver.split('<').next().unwrap_or(receiver);
        let (parts, partial) = written_selector_parts(written);
        if parts.is_empty() {
            return (caret, Vec::new());
        }
        // With the caret right after an argument (`max:a|`) nothing of a keyword
        // is written: the next one goes after the blank the typist is about to
        // press, and offering it there would put the candidate inside the
        // argument — `max:ab:` instead of `max:a b:`.
        if partial.is_empty() && !(offset > 0 && is_blank(bytes[offset - 1])) {
            return (caret, Vec::new());
        }
        // The candidate takes the place of the half-written keyword, which is
        // all that has been typed of it.
        let replace = if partial.is_empty() {
            caret
        } else {
            LspRange {
                start: offset_to_position(text, offset - partial.len()),
                end: position,
            }
        };
        let Some(receiver) = self.receiver_class(receiver, position) else {
            return (replace, Vec::new());
        };
        let mut completions: Vec<Completion> = Vec::new();
        for member in self.receiver_completion(&receiver, "", position) {
            let spelled = member.label.trim_end_matches(':');
            let spelled_parts: Vec<&str> = if spelled.is_empty() {
                Vec::new()
            } else {
                spelled.split(':').collect()
            };
            // Only a method that goes on past what is written can be the one
            // being sent, and every keyword written must be its own.
            if spelled_parts.len() <= parts.len()
                || !spelled_parts
                    .iter()
                    .zip(parts.iter())
                    .all(|(spelled_part, typed)| spelled_part == typed)
                || !spelled_parts[parts.len()].starts_with(partial.as_str())
            {
                continue;
            }
            let next = format!("{}:", spelled_parts[parts.len()]);
            // Overloads share their keywords: one candidate is enough.
            if completions
                .iter()
                .any(|completion| completion.label == next)
            {
                continue;
            }
            completions.push(Completion {
                label: next,
                kind: member.kind,
                // The whole spelling, so the popup still shows which method this
                // continues.
                detail: if receiver.is_value() {
                    member.detail
                } else {
                    member.label
                },
            });
        }
        (replace, completions)
    }

    // -- building ------------------------------------------------------------

    /// Index `symbol` under its lookup name, plus its short (unqualified) form
    /// so a reference written without the namespace prefix still resolves.
    ///
    /// Every namespace prefix on the way is remembered as a namespace name
    /// (`Game::Entities::Player` says `Game::Entities` and `Game` exist), since
    /// the flattened AST has no other trace of them.
    fn record(&mut self, symbol: &Symbol) {
        let mut names = vec![symbol.lookup.clone()];
        if let Some(short) = symbol.lookup.rsplit("::").next() {
            if short != symbol.lookup {
                names.push(short.to_string());
            }
        }
        for name in names {
            self.by_name.entry(name).or_default().push(symbol.clone());
        }
        let mut prefix = symbol.lookup.as_str();
        while let Some((outer, _)) = prefix.rsplit_once("::") {
            self.namespaces.insert(outer.to_string());
            prefix = outer;
        }
    }

    /// Turn one AST declaration into a [`Symbol`]; `None` when this index has
    /// nothing to say about it (forward declarations, unhandled kinds, or a
    /// declaration with no resolvable source position).
    fn symbol_for(
        &self,
        decl: &AstDecl,
        container: Option<&str>,
        source_map: &SourceMap,
        text_of: &mut impl FnMut(&str) -> Option<String>,
    ) -> Option<Symbol> {
        let lookup = value_interface_name(decl)
            .map(str::to_owned)
            .or_else(|| decl.name.clone())?;
        let value_method = self.value_methods.get(&lookup);
        let (kind, detail) = if let Some(method) = value_method {
            (
                kind::METHOD,
                format!("struct value method · {}", method.signature.label),
            )
        } else {
            describe(decl)?
        };

        let span = source_map.span_from_node(
            (decl.line as u32, decl.col as u32),
            (decl.end_line as u32, decl.end_col as u32),
        );
        if span.is_synthetic() {
            return None;
        }
        let path = source_map.registry().path_of(span.file).to_string();
        let text = text_of(&path)?;
        let range = source_map.to_lsp_range(&span, &text);

        // Display name: the container already spells the namespace, so strip the
        // prefix rather than repeating `NS::` in every line of the outline.
        let name = if let Some(method) = value_method {
            method.selector.clone()
        } else {
            container
                .and_then(|container| lookup.strip_prefix(&format!("{container}::")))
                .unwrap_or(&lookup)
                .to_string()
        };

        Some(Symbol {
            name,
            lookup,
            kind,
            detail,
            container: value_method
                .map(|method| {
                    if method.is_type_method {
                        method.tag.clone()
                    } else {
                        format!("struct {}", method.tag)
                    }
                })
                .or_else(|| container.map(str::to_string)),
            path,
            range,
            children: Vec::new(),
        })
    }
}

impl Symbol {
    fn to_location(&self) -> Location {
        Location {
            name: if self.detail.starts_with("struct value method") {
                self.name.clone()
            } else {
                self.lookup.clone()
            },
            kind: self.kind,
            detail: self.detail.clone(),
            container: self.container.clone(),
            path: self.path.clone(),
            range: self.range,
        }
    }

    fn to_json(&self) -> Value {
        let mut value = json!({
            "name": self.name,
            "kind": self.kind,
            "range": range_json(self.range),
            // The whole declaration is also the "selected" part: Tuzo's AST
            // carries one extent per node, and pointing `selectionRange` at a
            // sub-token we did not track would be an invented position.
            "selectionRange": range_json(self.range),
        });
        if !self.detail.is_empty() {
            value["detail"] = json!(self.detail);
        }
        if let Some(container) = &self.container {
            value["containerName"] = json!(container);
        }
        if !self.children.is_empty() {
            value["children"] = Value::Array(self.children.iter().map(Symbol::to_json).collect());
        }
        value
    }
}

fn value_interface_name(decl: &AstDecl) -> Option<&str> {
    decl.attributes
        .iter()
        .find_map(|attribute| attribute.strip_prefix("__tuzo_value_interface_name="))
}

/// Kind + detail for a declaration, or `None` for kinds this index skips.
fn describe(decl: &AstDecl) -> Option<(u8, String)> {
    Some(match &decl.data {
        AstDeclData::Class {
            is_implementation,
            is_category,
            super_name,
            ..
        } => {
            let mut detail = match super_name {
                Some(super_name) => format!(":{super_name}"),
                None => String::new(),
            };
            if *is_category {
                detail = format!("category{detail}");
            } else if *is_implementation {
                detail = format!("@implementation{detail}");
            } else if !detail.is_empty() {
                detail = format!("@interface{detail}");
            }
            (kind::CLASS, detail)
        }
        AstDeclData::Protocol { parents, .. } => {
            let detail = if parents.is_empty() {
                String::new()
            } else {
                format!("<{}>", parents.join(", "))
            };
            (kind::INTERFACE, detail)
        }
        AstDeclData::Method {
            is_class_method, ..
        } => (
            kind::METHOD,
            format!(
                "{} {}",
                if *is_class_method { "+" } else { "-" },
                decl.name.clone().unwrap_or_default()
            ),
        ),
        AstDeclData::Property { .. } => (kind::PROPERTY, String::new()),
        AstDeclData::Ivar { .. } => (kind::FIELD, String::new()),
        AstDeclData::Function { .. } => (kind::FUNCTION, decl.name.clone().unwrap_or_default()),
        AstDeclData::Variable { .. } => (kind::VARIABLE, String::new()),
        AstDeclData::Typedef { .. } => (kind::CLASS, "typedef".to_string()),
        AstDeclData::Aggregate { is_union, .. } => (
            kind::STRUCT,
            if *is_union {
                "union".to_string()
            } else {
                "struct".to_string()
            },
        ),
        AstDeclData::Enum { .. } => (kind::ENUM, String::new()),
        AstDeclData::Namespace(_) => (kind::NAMESPACE, String::new()),
        // Forward declarations are not definitions, and the remaining kinds
        // carry no name a user could click through.
        _ => return None,
    })
}

/// Move every declaration a `@namespace` block contains under it, and put the
/// block back where its members were (the list stays in source order).
///
/// A block's extent covers exactly the declarations written inside it, so
/// containment — not the `::` in the names — is what decides who is a member.
/// An adopted symbol's display name loses the prefix its container now spells,
/// the way a class member's does.
fn adopt_namespace(roots: Vec<Symbol>, mut block: Symbol) -> Vec<Symbol> {
    let mut out: Vec<Symbol> = Vec::with_capacity(roots.len() + 1);
    let mut at: Option<usize> = None;
    for symbol in roots {
        if !encloses(&block, &symbol) {
            out.push(symbol);
            continue;
        }
        at.get_or_insert(out.len());
        let mut child = symbol;
        child.container = Some(block.lookup.clone());
        if let Some(short) = child.lookup.strip_prefix(&format!("{}::", block.lookup)) {
            child.name = short.to_string();
        }
        block.children.push(child);
    }
    match at {
        Some(index) => out.insert(index, block),
        None => {
            // Nothing of this file is inside it (an empty block, or members
            // declared elsewhere): place it where its extent says it belongs,
            // ahead of the first declaration that starts after it.
            let index = out
                .iter()
                .position(|symbol| {
                    same_file(&symbol.path, &block.path) && block.range.start <= symbol.range.start
                })
                .unwrap_or(out.len());
            out.insert(index, block);
        }
    }
    out
}

/// Whether `namespace`'s extent contains `symbol`: same file, and strictly
/// wider than the symbol it holds.
fn encloses(namespace: &Symbol, symbol: &Symbol) -> bool {
    same_file(&namespace.path, &symbol.path)
        && namespace.range != symbol.range
        && namespace.range.start <= symbol.range.start
        && symbol.range.end <= namespace.range.end
}

/// The declarations nested inside `decl` (a class body, a namespace).
/// The message a declaration's deprecation attribute spells: `Some(None)`
/// when the declaration is deprecated without one, `None` when it is not
/// deprecated at all. Both spellings count — C23 `[[deprecated]]` (also under
/// the `gnu`/`clang` namespace) and GNU `__attribute__((deprecated))`.
fn deprecation_message(decl: &AstDecl) -> Option<Option<String>> {
    for group in &decl.std_attributes {
        for item in &group.items {
            if item.name.trim_matches('_') != "deprecated" {
                continue;
            }
            if !matches!(
                item.namespace.as_deref(),
                None | Some("gnu") | Some("__gnu__") | Some("clang") | Some("__clang__")
            ) {
                continue;
            }
            let message = item.arguments.as_ref().and_then(|tokens| {
                tokens.iter().find_map(|token| match token {
                    CstAttributeToken::Literal(literal) => {
                        Some(literal.trim().trim_matches('"').to_string())
                    }
                    _ => None,
                })
            });
            return Some(message);
        }
    }
    for attr in &decl.attributes {
        let name = attr.split('(').next().unwrap_or(attr).trim();
        if name.trim_matches('_') != "deprecated" {
            continue;
        }
        let message = attr.find('"').and_then(|open| {
            attr[open + 1..]
                .find('"')
                .map(|close| attr[open + 1..open + 1 + close].to_string())
        });
        return Some(message);
    }
    None
}

fn nested_decls<'a>(decl: &'a AstDecl) -> Vec<&'a AstDecl> {
    match &decl.data {
        AstDeclData::Class {
            methods,
            ivars,
            properties,
            impl_vars,
            ..
        } => methods
            .iter()
            .chain(properties.iter())
            .chain(ivars.iter())
            .chain(impl_vars.iter())
            .collect(),
        AstDeclData::Namespace(decls) => decls.iter().collect(),
        _ => Vec::new(),
    }
}

/// The file a declaration lives in, or `None` when it has no source origin.
fn decl_path(decl: &AstDecl, source_map: &SourceMap) -> Option<String> {
    let span = source_map.span_from_node(
        (decl.line as u32, decl.col as u32),
        (decl.end_line as u32, decl.end_col as u32),
    );
    (!span.is_synthetic()).then(|| source_map.registry().path_of(span.file).to_string())
}

/// The class name a type denotes, when it denotes one. Scalars, `void`, `id`
/// and `instancetype` have no members to complete (protocol members would need
/// the protocol side of the index, which is not there yet).
/// Source line (1-based) a raw AST line maps to. Scopes only exist for
/// same-file declarations, so the provenance is the document's own line.
fn mapped_line(source_map: &SourceMap, line: usize) -> u32 {
    let (_, real_line) = source_map.locate(line);
    real_line as u32
}

/// `__auto_type` — GNU C's inference marker (the EH desugar's hoisted temp).
/// The declared type is a placeholder; the initializer's type is the real one.
fn is_auto_type(ty: &AstType) -> bool {
    ty.prim == TypePrim::Named && ty.name.as_deref() == Some("__auto_type")
}

/// Byte offset of each line's start (line 1 at offset 0).
fn line_offsets(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

/// One line's text (1-based line) in O(1). `text.lines().nth(n)` is O(n) per
/// call, which turned the whole build quadratic once a hint was anchored per
/// declaration.
fn line_slice<'a>(text: &'a str, offsets: &[usize], line: usize) -> Option<&'a str> {
    let start = *offsets.get(line.checked_sub(1)?)?;
    let end = offsets.get(line).copied().unwrap_or(text.len());
    text.get(start..end)
}

/// The position just past `name` on `line` (1-based), searching from `from_col`
/// (1-based byte column): the first whole-word match. Where a type inlay that
/// sits after a declarator/parameter name is anchored. The span is handed to
/// the source map, so the one position projection stays in `to_lsp_range`.
fn name_end_after(
    text: &str,
    offsets: &[usize],
    source_map: &SourceMap,
    line: usize,
    from_col: usize,
    name: &str,
) -> Option<LspPosition> {
    // `line` is the AST's flattened line (post-`#import` expansion): searching
    // the editor text on the raw number read a *different* line and anchored
    // hints mid-identifier (`np_u12⟨ -> T⟩8` — the user's screenshot). Project
    // it to the document's own line first; columns survive the projection,
    // since an import replaces whole lines. The span below still passes the
    // flattened line to `span_from_node`, which owns the same mapping.
    let (_, real_line) = source_map.locate(line);
    let line_text = line_slice(text, offsets, real_line as usize)?;
    let bytes = line_text.as_bytes();
    let mut search = from_col.saturating_sub(1);
    while let Some(rel) = line_text.get(search..)?.find(name) {
        let start = search + rel;
        let end = start + name.len();
        let before_ok =
            start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let after_ok =
            end >= line_text.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before_ok && after_ok {
            let span = source_map.span_from_node(
                (line as u32, (end + 1) as u32),
                (line as u32, (end + 1) as u32),
            );
            return Some(source_map.to_lsp_range(&span, text).start);
        }
        search = end;
    }
    None
}

/// The position just past a function/method's parameter list on its own line —
/// where a return-type inlay sits (`(int a) -> int`). The `(` is the first one
/// after the name; its matching `)` closes the list.
/// The aggregate name behind a spelled type: `np_u128 *`, `struct Point` and
/// `const Foo` all name the same layout. Anything else (a block type, a
/// function pointer, an array) is not an aggregate — `None`, so callers stay
/// silent instead of resolving a member against the wrong table.
fn strip_to_aggregate_name(spelling: &str) -> Option<String> {
    let mut name = spelling.trim();
    loop {
        let mut changed = false;
        for keyword in ["const ", "volatile ", "struct ", "union ", "enum "] {
            if let Some(rest) = name.strip_prefix(keyword) {
                name = rest.trim();
                changed = true;
            }
        }
        if let Some(rest) = name.strip_suffix('*') {
            name = rest.trim();
            changed = true;
        }
        if !changed {
            break;
        }
    }
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then(|| name.to_string())
}

/// `_BitInt(N)` spelling for hover/outline text (C23 6.7.3.1).
fn bitint_spell(is_unsigned: bool, width: Option<u32>, text: Option<&str>) -> String {
    let w = width
        .map(|n| n.to_string())
        .or_else(|| text.map(str::to_string))
        .unwrap_or_else(|| "2".to_string());
    if is_unsigned {
        format!("unsigned _BitInt({w})")
    } else {
        format!("_BitInt({w})")
    }
}

/// Render the bound type in source syntax. Explicit declarator stars wrap the
/// implicit class pointer, which is the innermost pointer in the type chain.
fn ast_type_spell(ty: &AstType, reference_classes: &HashSet<String>) -> String {
    let mut pointers = Vec::new();
    let mut base = ty;
    while base.is_pointer {
        pointers.push(base);
        let Some(inner) = base.subtype.as_deref() else {
            break;
        };
        base = inner;
    }
    let is_reference = is_named_reference(base, reference_classes);
    if is_reference {
        // The binder stores base qualifiers on the implicit pointer. Inferred
        // named references can also carry a single pointer without a subtype.
        if let Some(reference) = pointers.pop() {
            base = reference;
        }
    }

    let mut spelling = String::new();
    if (is_reference || !base.is_pointer) && base.is_const {
        spelling.push_str("const ");
    }
    if (is_reference || !base.is_pointer) && base.is_volatile {
        spelling.push_str("volatile ");
    }
    let prim = base.prim;
    if base.is_bitint {
        spelling.push_str(&bitint_spell(
            base.is_unsigned,
            base.bitint_width,
            base.bitint_width_text.as_deref(),
        ));
    } else {
        if base.is_unsigned && !matches!(prim, TypePrim::Unsigned | TypePrim::Signed) {
            spelling.push_str("unsigned ");
        }
        if base.is_struct || base.tag != cst::TagKind::None {
            spelling.push_str(base.tag.keyword());
            spelling.push(' ');
        }
        spelling.push_str(match prim {
            TypePrim::Named => base.name.as_deref().unwrap_or(""),
            TypePrim::Param => base.name.as_deref().unwrap_or("T"),
            TypePrim::Void => "void",
            TypePrim::Char if base.is_signed_char => "signed char",
            TypePrim::Char => "char",
            TypePrim::Short => "short",
            TypePrim::Int => "int",
            TypePrim::Long => "long",
            TypePrim::LongLong => "long long",
            TypePrim::Float => "float",
            TypePrim::Double => "double",
            TypePrim::Bool => "BOOL",
            TypePrim::Signed => "signed",
            TypePrim::Unsigned => "unsigned",
            TypePrim::Id => "id",
            TypePrim::Class => "Class",
            TypePrim::Sel => "SEL",
            TypePrim::Instancetype => "instancetype",
        });
    }
    if !base.type_args.is_empty() {
        let args: Vec<_> = base
            .type_args
            .iter()
            .map(|arg| ast_type_spell(arg, reference_classes))
            .collect();
        spelling.push_str(&format!("<{}>", args.join(", ")));
    }
    for pointer in pointers.into_iter().rev() {
        if !spelling.ends_with('*') {
            spelling.push(' ');
        }
        spelling.push('*');
        if pointer.is_const {
            spelling.push_str(" const");
        }
        if pointer.is_volatile {
            spelling.push_str(" volatile");
        }
        if pointer.is_restrict {
            spelling.push_str(" restrict");
        }
    }
    spelling
}

fn is_named_reference(ty: &AstType, reference_classes: &HashSet<String>) -> bool {
    ty.prim == TypePrim::Named
        && ty.tag == cst::TagKind::None
        && !ty.is_struct
        && ty
            .name
            .as_ref()
            .is_some_and(|name| reference_classes.contains(name))
}

/// Use the compiler's declared-name span to suppress ABI-only `auto` stars.
fn bare_reference_name(decl: &AstDecl, reference_classes: &HashSet<String>) -> Option<SourceSpan> {
    let (span, ty) = match &decl.data {
        AstDeclData::Variable {
            name_span,
            var_type,
            ..
        } => (name_span, var_type),
        AstDeclData::Ivar {
            name_span,
            ivar_type,
            ..
        } => (name_span, ivar_type),
        _ => return None,
    };
    let ty = ty.as_deref()?;
    if ty.is_pointer && !ty.is_fn_ptr && !ty.is_array {
        let base = ty.subtype.as_deref().unwrap_or(ty);
        if (ty.subtype.is_none() || !base.is_pointer) && is_named_reference(base, reference_classes)
        {
            return *span;
        }
    }
    None
}

/// Parameters keep CST types in the elaborated AST.
fn cst_type_spell(ty: &CstType, reference_classes: &HashSet<String>) -> String {
    ast_type_spell(&AstType::from_cst_type(ty), reference_classes)
}

fn value_receiver_type(ty: &AstType, typedefs: &HashMap<String, AstType>) -> Option<ValueReceiver> {
    let mut ty = ty;
    let mut readonly = false;
    for _ in 0..32 {
        if ty.prim != TypePrim::Named
            || ty.is_pointer
            || ty.is_array
            || ty.is_volatile
            || matches!(ty.tag, cst::TagKind::Union | cst::TagKind::Enum)
        {
            return None;
        }
        readonly |= ty.is_const;
        let tag = ty.name.as_ref()?;
        if ty.tag == cst::TagKind::Struct || ty.is_struct {
            return Some(ValueReceiver {
                tag: tag.clone(),
                readonly,
            });
        }
        match typedefs.get(tag) {
            Some(alias) => ty = alias,
            None => {
                return Some(ValueReceiver {
                    tag: tag.clone(),
                    readonly,
                });
            }
        }
    }
    None
}

fn ast_type_name(ty: &AstType) -> Option<String> {
    match ty.prim {
        TypePrim::Named => ty.name.clone().or_else(|| ty.class_ref.clone()),
        TypePrim::Class => ty.class_ref.clone().or_else(|| ty.name.clone()),
        TypePrim::Void
        | TypePrim::Char
        | TypePrim::Short
        | TypePrim::Int
        | TypePrim::Long
        | TypePrim::LongLong
        | TypePrim::Float
        | TypePrim::Double
        | TypePrim::Bool
        | TypePrim::Signed
        | TypePrim::Unsigned
        | TypePrim::Id
        | TypePrim::Instancetype
        | TypePrim::Param
        | TypePrim::Sel => None,
    }
}

/// The protocols an `id<P>` / `id<P1, P2>` type conforms to — the only
/// members an untyped `id` receiver can have.
fn ast_id_protocols(ty: &AstType) -> Vec<String> {
    (ty.prim == TypePrim::Id)
        .then(|| {
            if ty.protocol_refs.is_empty() {
                ty.protocol_ref.clone().into_iter().collect()
            } else {
                ty.protocol_refs.clone()
            }
        })
        .unwrap_or_default()
}

/// The CST-side twin of [`ast_id_protocols`], for parameter types, which stay
/// in CST form in the elaborated AST.
fn cst_id_protocols(ty: &CstType) -> Vec<String> {
    (ty.prim == TypePrim::Id)
        .then(|| ty.protocols.clone())
        .unwrap_or_default()
}

/// The rendered names of a type's generic arguments, in order
/// (`NPArray<NPString>` → `["NPString"]`): the values a class's type
/// parameters are substituted with for this type's members.
fn ast_type_args(ty: &AstType, reference_classes: &HashSet<String>) -> Vec<String> {
    ty.type_args
        .iter()
        .map(|arg| ast_type_spell(arg, reference_classes))
        .collect()
}

/// The CST-side twin of [`ast_type_args`], for parameter types.
fn cst_type_args(ty: &CstType, reference_classes: &HashSet<String>) -> Vec<String> {
    ty.type_args
        .iter()
        .map(|arg| cst_type_spell(arg, reference_classes))
        .collect()
}

/// A signature with a receiver's concrete arguments substituted for the
/// class's type parameters, in the label and in every parameter label (the
/// parameters are substrings of the label, but LSP matches on them
/// separately).
fn substitute_signature(
    signature: &Signature,
    type_params: &[String],
    type_args: &[String],
) -> Signature {
    Signature {
        label: substitute_generic_params(&signature.label, type_params, type_args),
        parameters: signature
            .parameters
            .iter()
            .map(|parameter| substitute_generic_params(parameter, type_params, type_args))
            .collect(),
    }
}

/// Each whole-word occurrence of a class's type parameter in a rendered
/// signature, rewritten as the receiver's corresponding argument. A
/// parameter with no corresponding argument (the receiver was declared with
/// fewer arguments than the class declares) stays as written: showing the
/// parameter beats showing nothing.
fn substitute_generic_params(text: &str, type_params: &[String], type_args: &[String]) -> String {
    if type_args.is_empty() {
        return text.to_string();
    }
    let mut result = text.to_string();
    for (param, arg) in type_params.iter().zip(type_args.iter()) {
        if param == arg {
            continue;
        }
        result = replace_whole_word(&result, param, arg);
    }
    result
}

/// Whole-word occurrences of `from` rewritten as `to`; an occurrence
/// identifier-adjacent is left alone, so `T` never rewrites `Trait`.
fn replace_whole_word(text: &str, from: &str, to: &str) -> String {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let chars: Vec<char> = text.chars().collect();
    let from_chars: Vec<char> = from.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        let hit = i + from_chars.len() <= chars.len()
            && chars[i..i + from_chars.len()] == from_chars[..]
            && (i == 0 || !is_ident(chars[i - 1]))
            && (i + from_chars.len() == chars.len() || !is_ident(chars[i + from_chars.len()]));
        if hit {
            out.push_str(to);
            i += from_chars.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// [`ast_type_name`] for a parameter, which keeps its **CST** type node
/// (`AstDeclData::Method` stores `CstParam`s verbatim).
fn cst_type_name(ty: &CstType) -> Option<String> {
    match ty.prim {
        TypePrim::Named | TypePrim::Class => ty.name.clone(),
        TypePrim::Void
        | TypePrim::Char
        | TypePrim::Short
        | TypePrim::Int
        | TypePrim::Long
        | TypePrim::LongLong
        | TypePrim::Float
        | TypePrim::Double
        | TypePrim::Bool
        | TypePrim::Signed
        | TypePrim::Unsigned
        | TypePrim::Id
        | TypePrim::Instancetype
        | TypePrim::Param
        | TypePrim::Sel => None,
    }
}

/// One class member (method, property, ivar) as member completion needs it.
fn class_member(decl: &AstDecl, reference_classes: &HashSet<String>) -> Option<MemberEntry> {
    let label = decl.name.clone()?;
    let (kind, detail, is_class_method, type_name) = match &decl.data {
        AstDeclData::Method {
            is_class_method, ..
        } => (
            kind::METHOD,
            format!("{} {label}", if *is_class_method { "+" } else { "-" }),
            *is_class_method,
            None,
        ),
        AstDeclData::Property { prop_type, .. } => (
            kind::PROPERTY,
            String::new(),
            false,
            prop_type.as_deref().and_then(ast_type_name),
        ),
        AstDeclData::Ivar { ivar_type, .. } => (
            kind::FIELD,
            String::new(),
            false,
            ivar_type.as_deref().and_then(ast_type_name),
        ),
        AstDeclData::Variable { var_type, .. } => (
            kind::FIELD,
            String::new(),
            false,
            var_type.as_deref().and_then(ast_type_name),
        ),
        _ => return None,
    };
    let signature = match (&decl.data, &label) {
        (
            AstDeclData::Method {
                is_class_method,
                return_type,
                params,
                has_variadic,
                typed_variadic,
                ..
            },
            name,
        ) => Some(method_signature(
            *is_class_method,
            name,
            return_type.as_deref(),
            params.as_deref(),
            *has_variadic,
            typed_variadic.as_ref(),
            reference_classes,
        )),
        _ => None,
    };
    let declared_type = match &decl.data {
        AstDeclData::Property { prop_type, .. } => prop_type.as_deref(),
        AstDeclData::Ivar { ivar_type, .. } => ivar_type.as_deref(),
        AstDeclData::Variable { var_type, .. } => var_type.as_deref(),
        _ => None,
    };
    Some(MemberEntry {
        label,
        kind,
        detail,
        is_class_method,
        type_name,
        type_spelling: declared_type
            .map(|ty| ast_type_spell(ty, reference_classes))
            .unwrap_or_default(),
        signature,
    })
}

/// The signature of a method declaration: `- (void)greet:(NPString)name`.
///
/// The label is synthesized here (the AST keeps a method's parameters as CST
/// nodes with no source extent, so the declaration's text cannot be sliced apart
/// into parameter labels). Parameter labels are substrings of the label, which
/// is what LSP matches on.
fn method_signature(
    is_class_method: bool,
    name: &str,
    return_type: Option<&AstType>,
    params: Option<&CstParam>,
    has_variadic: bool,
    typed_variadic: Option<&AstTypedVariadicParam>,
    reference_classes: &HashSet<String>,
) -> Signature {
    let mut label = format!(
        "{} ({})",
        if is_class_method { "+" } else { "-" },
        return_type
            .map(|ty| ast_type_spell(ty, reference_classes))
            .unwrap_or_else(|| "id".to_string())
    );
    let mut parameters: Vec<String> = Vec::new();
    let mut param = params;
    while let Some(current) = param {
        let part = current.external_name.clone().unwrap_or_default();
        let label_text = param_label(current, reference_classes);
        // Keyword parts are space-separated in the source spelling,
        // `greet:(NPString)name from:(NPString)where`.
        label.push_str(&format!("{part}:{label_text}"));
        parameters.push(label_text);
        param = current.next.as_deref();
        if param.is_some() {
            label.push(' ');
        }
    }
    if let Some(tail) = typed_variadic {
        let tail_label = format!(
            "({}){}...",
            ast_type_spell(&tail.par_type, reference_classes),
            tail.name
        );
        if let Some(selector) = name.split_terminator(':').nth(parameters.len()) {
            if !parameters.is_empty() {
                label.push(' ');
            }
            label.push_str(selector);
            label.push(':');
        } else {
            label.push_str(", ");
        }
        label.push_str(&tail_label);
        parameters.push(tail_label);
    } else {
        if parameters.is_empty() {
            label.push_str(name);
        }
        if has_variadic {
            label.push_str(", ...");
        }
    }
    Signature { label, parameters }
}

/// `(NPString)name` — the parameter as it reads in a signature.
fn param_label(param: &CstParam, reference_classes: &HashSet<String>) -> String {
    let ty = param
        .par_type
        .as_deref()
        .map(|ty| cst_type_spell(ty, reference_classes))
        .unwrap_or_else(|| "id".to_string());
    match &param.name {
        Some(name) => format!("({ty}){name}"),
        None => format!("({ty})"),
    }
}

/// The signature of a free function declaration: `int helper(int value)`.
fn function_signature(
    name: &str,
    return_type: Option<&AstType>,
    params: Option<&CstParam>,
    has_variadic: bool,
    typed_variadic: Option<&AstTypedVariadicParam>,
    reference_classes: &HashSet<String>,
) -> Signature {
    let mut parameters: Vec<String> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    let mut param = params;
    while let Some(current) = param {
        let ty = current
            .par_type
            .as_deref()
            .map(|ty| cst_type_spell(ty, reference_classes))
            .unwrap_or_else(|| "int".to_string());
        let label_text = match &current.name {
            Some(name) => format!("{ty} {name}"),
            None => ty,
        };
        parts.push(label_text.clone());
        parameters.push(label_text);
        param = current.next.as_deref();
    }
    if let Some(tail) = typed_variadic {
        let ty = ast_type_spell(&tail.par_type, reference_classes);
        parts.push(format!("{ty} {}...", tail.name));
    } else if has_variadic {
        parts.push("...".to_string());
    }
    let label = format!(
        "{} {name}({})",
        return_type
            .map(|ty| ast_type_spell(ty, reference_classes))
            .unwrap_or_else(|| "void".to_string()),
        parts.join(", ")
    );
    Signature { label, parameters }
}

/// The declared name inside a parameter spelling: `int value` → `value`,
/// `const char *restrict` → `restrict`. An unnamed spelling — `int`,
/// `char *`, or a type whose last word is an attribute (`__restrict`,
/// `_Nullable`, …) — has no name to show, and labeling an argument with a
/// type word would be a wrong hint: a miss is acceptable, a misspelled name
/// is not.
fn parameter_name(spelling: &str) -> Option<String> {
    let words: Vec<&str> = spelling.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    // The declarator may hug the name (`char *fmt`, `NPObject *obj`, `char **argv`):
    // the star(s) belong to the type, the identifier after them is the name.
    let last = words[words.len() - 1].trim_start_matches('*');
    if last.is_empty() {
        return None;
    }
    let is_identifier = last.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && last
            .chars()
            .all(|c: char| c.is_ascii_alphanumeric() || c == '_');
    // A declaration's trailing dressing sits exactly where a name could: the
    // qualifiers, the `__`-spelled ones, and the SDK's all-caps macros
    // (`char * __restrict _LIBC_UNSAFE_INDEXABLE`). None of them is a name.
    if !is_identifier || is_type_dressing(last) {
        return None;
    }
    const NOT_NAMES: &[&str] = &[
        "const",
        "volatile",
        "restrict",
        "__restrict",
        "unsigned",
        "signed",
        "_Nullable",
        "_Nonnull",
        "_Null_unspecified",
        "_Null_resettable",
    ];
    if NOT_NAMES.contains(&last) {
        return None;
    }
    Some(last.to_string())
}

/// Whether a word after a type's last real word is declaration dressing rather
/// than part of the type: the C qualifiers and the compiler's `__`-spelled
/// ones, the nullability annotations, and the SDK's all-caps macros
/// (`_LIBC_UNSAFE_INDEXABLE`). `_Bool` is a type, not dressing — one word, no
/// interior underscore — and so is a single-segment `_Nullable`, which the
/// explicit list catches instead.
fn is_type_dressing(word: &str) -> bool {
    const DRESSING: &[&str] = &[
        "const",
        "volatile",
        "restrict",
        "__restrict",
        "__restrict__",
        "register",
        "_Nullable",
        "_Nonnull",
        "_Null_unspecified",
        "_Null_resettable",
    ];
    if DRESSING.contains(&word) {
        return true;
    }
    word.starts_with('_')
        && word.contains('_')
        && word[1..].contains('_')
        && word.chars().any(|c| c.is_ascii_uppercase())
        && !word.chars().any(|c| c.is_ascii_lowercase())
}

/// A walk over one method or function body that collects the two things member
/// completion needs from a body: the locals it declares, and the message sends
/// in it (see [`SendSite`]).
///
/// Nodes are resolved through [`SourceMap::span_from_node`] + `to_lsp_range`, so
/// the recorded extents are in the editor's own coordinates; a node the
/// compiler synthesized has no source origin and is skipped.
struct BodyWalk<'a> {
    value_methods: &'a HashMap<String, ValueMethod>,
    typedef_types: &'a HashMap<String, AstType>,
    reference_classes: &'a HashSet<String>,
    owner: &'a str,
    for_in_bindings: &'a [SourceSpan],
    loop_locals: &'a mut Vec<LoopLocal>,
    bare_reference_names: &'a mut Vec<SourceSpan>,
    locals: &'a mut Vec<ScopeLocal>,
    /// The hover surface: every visible name with its spelled type, no
    /// receiver-shaped filter (a scalar local still deserves a hover card).
    hover_locals: &'a mut Vec<ScopeLocal>,
    sites: &'a mut Vec<SendSite>,
    calls: &'a mut Vec<CallSite>,
    /// Use-site type inlays, collected here (see [`SymbolIndex::type_hints`]).
    type_hints: &'a mut Vec<InlayHint>,
    /// Member accesses whose host aggregate resolved, in source order: the
    /// hover surface for a field *use* away from its declaration.
    member_uses: &'a mut Vec<MemberUse>,
    /// Line-start offsets, shared with the index (see [`SymbolIndex::line_offsets`]).
    line_offsets: std::sync::Arc<Vec<usize>>,
    /// Struct/union layouts, for the field names a designator inlay spells.
    layouts: &'a HashMap<String, layout::StructLayout>,
    source_map: &'a SourceMap,
    document: &'a str,
    text: &'a str,
    /// Expressions that must stay hint-free: the direct base of a member
    /// access (`r.hi`), a subscript (`arr[i]`) or a prefix operator (`*p`). A
    /// use-site hint after the base splits the chain visually
    /// (`r⟨ -> T⟩.hi`) and says nothing the declaration doesn't already spell.
    chain_bases: HashSet<(usize, usize)>,
}

/// Check the original token as well as the AST shape. An expanded macro may
/// have a literal AST node whose source span starts at the macro name.
fn is_source_literal(expr: &AstExpr, source_map: &SourceMap) -> bool {
    use lexer::TokenKind as T;
    let span = source_map.span_from_node(
        (expr.line as u32, expr.col as u32),
        (expr.end_line as u32, expr.end_col as u32),
    );
    let Some(text) = span.source_text(source_map) else { return false };
    let token = lexer::Lexer::new(text).next_token().kind;
    match &expr.data {
        AstExprData::Int(_) | AstExprData::Float(_) | AstExprData::FloatRaw(_) => matches!(token, T::Integer | T::Float),
        AstExprData::Char(_) => token == T::Char,
        AstExprData::String(_) => token == T::String,
        AstExprData::AtString(_) => token == T::AtString,
        AstExprData::Bool(_) => token == T::Bool,
        AstExprData::Paren(inner) => is_source_literal(inner, source_map),
        AstExprData::Unary { operand, is_postfix: false, .. } => {
            let mut numeric = operand.as_ref();
            while let AstExprData::Paren(inner) = &numeric.data {
                numeric = inner;
            }
            matches!(token, T::Plus | T::Minus)
                && matches!(numeric.data, AstExprData::Int(_) | AstExprData::Float(_) | AstExprData::FloatRaw(_))
                && is_source_literal(operand, source_map)
        }
        _ => false,
    }
}

impl BodyWalk<'_> {
    fn range(&self, line: usize, col: usize, end_line: usize, end_col: usize) -> Option<LspRange> {
        let span = self
            .source_map
            .span_from_node((line as u32, col as u32), (end_line as u32, end_col as u32));
        (!span.is_synthetic() && same_file(self.source_map.registry().path_of(span.file), self.document))
            .then(|| self.source_map.to_lsp_range(&span, self.text))
    }

    fn expr_range(&self, expr: &AstExpr) -> Option<LspRange> {
        self.range(expr.line, expr.col, expr.end_line, expr.end_col)
    }

    /// Remember a direct chain base — the `r` of `r.hi`, the `arr` of
    /// `arr[i]`, the `p` of `*p`, a send's named receiver, the `a.b` of
    /// `a.b.c` — so no hint is inserted between the base and its operator.
    fn record_chain_base(&mut self, expr: &AstExpr) {
        self.chain_bases.insert((expr.line, expr.col));
    }

    /// A member access whose host aggregate resolved: a [`MemberUse`] so hover
    /// answers away from the declaration, plus — only for the outermost ring of
    /// a chain — the clangd-style use-site type hint. An inner ring (`a.b` in
    /// `a.b.c`, the base of `x.arr[i]`) says nothing: the hint belongs after the
    /// whole chain, never inside it.
    fn member_access(
        &mut self,
        expr: &AstExpr,
        member: Option<&str>,
        cls: Option<&str>,
        obj: &AstExpr,
    ) {
        let Some(member) = member.filter(|m| !m.is_empty()) else {
            return;
        };
        let Some(host) = self.member_host(cls, obj) else {
            return;
        };
        let Some(layout) = self.layouts.get(&host) else {
            return;
        };
        let Some(field) = layout.fields.iter().find(|f| f.name == member) else {
            return;
        };
        let is_union = layout.is_union;
        let spelling = field.type_spelling.trim().to_string();
        let Some(range) = self.expr_range(expr) else {
            return;
        };
        self.member_uses.push(MemberUse {
            range,
            member: member.to_string(),
            struct_name: host,
            is_union,
            type_spelling: spelling.clone(),
        });
        if !spelling.is_empty() && !self.chain_bases.contains(&(expr.line, expr.col)) {
            self.type_hints.push(InlayHint {
                position: range.end,
                label: format!(" -> {spelling}"),
                kind: Some(1),
                padding: None,
                category: HintCategory::Member,
            });
        }
    }

    /// The aggregate a member access's base has, when the base's type is
    /// spelled out (a local, an ivar, another member access). The elaborator
    /// resolves a class member's class itself, which beats re-deriving it.
    fn member_host(&self, cls: Option<&str>, obj: &AstExpr) -> Option<String> {
        match cls {
            Some(cls) => Some(cls.to_string()),
            None => self.expr_aggregate(obj),
        }
    }

    /// The aggregate name behind an expression's type: `np_u128 *` and
    /// `struct Point` name layouts too. Anything the walk cannot name (a send
    /// result, an array element) stays unresolved — the member then says
    /// nothing rather than guessing.
    fn expr_aggregate(&self, expr: &AstExpr) -> Option<String> {
        if let AstExprData::IvarRef { cls: Some(cls), .. }
        | AstExprData::PropRef { cls: Some(cls), .. } = &expr.data
        {
            return Some(cls.clone());
        }
        strip_to_aggregate_name(&self.expr_type_spelling(expr)?)
    }

    /// The spelled type of an expression the walk can name: locals answer from
    /// the declaration table, member accesses chain through the layouts table.
    fn expr_type_spelling(&self, expr: &AstExpr) -> Option<String> {
        match &expr.data {
            AstExprData::VarRef { name, .. } => self
                .hover_locals
                .iter()
                .find(|l| &l.name == name)
                .map(|l| l.type_spelling.clone())
                .filter(|s| !s.is_empty()),
            AstExprData::IvarRef { ivar, cls, obj } => {
                let host = self.member_host(cls.as_deref(), obj)?;
                self.field_spelling(&host, ivar.as_deref()?)
            }
            AstExprData::PropRef {
                prop,
                name,
                cls,
                obj,
                ..
            } => {
                let host = self.member_host(cls.as_deref(), obj)?;
                self.field_spelling(&host, prop.as_deref().unwrap_or(name.as_str()))
            }
            AstExprData::Paren(inner) | AstExprData::Boxed(inner) => self.expr_type_spelling(inner),
            // `(*p).x` / `p->x`: the pointer's spelling already names the
            // aggregate once the stars are stripped.
            AstExprData::Unary { operand, .. } => self.expr_type_spelling(operand),
            _ => None,
        }
    }

    fn field_spelling(&self, host: &str, member: &str) -> Option<String> {
        self.layouts
            .get(host)?
            .fields
            .iter()
            .find(|f| f.name == member)
            .map(|f| f.type_spelling.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// The position just past the declarator `name` on the declaration's first
    /// line — where a definition-site type inlay sits.
    fn declarator_end(&self, decl: &AstDecl, name: &str) -> Option<LspPosition> {
        name_end_after(
            self.text,
            &self.line_offsets,
            self.source_map,
            decl.line,
            decl.col,
            name,
        )
    }

    /// Locals declared by one declaration (including a `T *a, *b;` chain) and by
    /// anything declared inside its initializer.
    fn decl(&mut self, decl: &AstDecl) {
        let mut current = Some(decl);
        while let Some(declaration) = current {
            if let Some(span) = bare_reference_name(declaration, self.reference_classes) {
                self.bare_reference_names.push(span);
            }
            let AstDeclData::Variable {
                var_type,
                init,
                next,
                ..
            } = &declaration.data
            else {
                return;
            };
            if let (Some(name), Some(ty)) = (&declaration.name, var_type.as_deref()) {
                if matches!(
                    &declaration.data,
                    AstDeclData::Variable {
                        name_span: None,
                        ..
                    }
                ) && (name.starts_with("__tuzo_range_")
                    || matches!(
                        name.as_str(),
                        "__tuzo_fi" | "__tuzo_fi_i" | "__tuzo_fi_wrapped"
                    ))
                {
                    if let Some(init) = init {
                        self.expr(init);
                    }
                    current = next.as_deref();
                    continue;
                }
                let class = ast_type_name(ty);
                let protocols = ast_id_protocols(ty);
                let type_args = ast_type_args(ty, self.reference_classes);
                // `__auto_type x = expr;` (GNU C's inference marker, the shape
                // the EH desugar emits for `__tuzo_eh_tmp_N`): the declared
                // type is a placeholder. The real type is the initializer's,
                // stamped by the checker — record and show that, never the
                // marker.
                let inferred = if is_auto_type(ty) {
                    init.as_deref().and_then(|i| i.expr_type.as_deref())
                } else {
                    None
                };
                let spelling = match inferred {
                    Some(inferred_ty) => ast_type_spell(inferred_ty, self.reference_classes),
                    None => ast_type_spell(ty, self.reference_classes),
                };
                let line = Some(mapped_line(self.source_map, declaration.line));
                // At the definition the inferred type is the whole point:
                // `__auto_type tmp = …;` reads `tmp: T = …`.
                if let (Some(inferred_ty), Some(position)) =
                    (inferred, self.declarator_end(declaration, name))
                {
                    self.type_hints.push(InlayHint {
                        position,
                        label: format!(
                            " -> {}",
                            ast_type_spell(inferred_ty, self.reference_classes)
                        ),
                        kind: Some(1),
                        padding: None,
                        category: HintCategory::Inferred,
                    });
                }
                if class.is_some() || !protocols.is_empty() {
                    self.locals.push(ScopeLocal {
                        value_receiver: value_receiver_type(
                            inferred.unwrap_or(ty),
                            self.typedef_types,
                        ),
                        name: name.clone(),
                        class,
                        protocols,
                        type_args,
                        type_spelling: spelling.clone(),
                        decl_line: line,
                    });
                }
                self.hover_locals.push(ScopeLocal {
                    value_receiver: None,
                    name: name.clone(),
                    class: ast_type_name(ty),
                    protocols: ast_id_protocols(ty),
                    type_args: ast_type_args(ty, self.reference_classes),
                    type_spelling: spelling,
                    decl_line: line,
                });
            }
            // Designator inlays: a positional initializer list spells no member
            // names, so show them — `int a[] = {1, 2}` reads `{[0]=1, [1]=2}`
            // and `Point p = {1, 2}` reads `{.x=1, .y=2}`.
            //
            // An element that already spells its own designator (`.x = 1`) gets
            // NOTHING: the source names that member right there, so a hint would
            // duplicate it. The positional elements around it still do, and they
            // are labelled by where C actually puts them — the member after the
            // LAST designator (wrapping for a struct, the next index for an
            // array) — never by their position in the list.
            if let (Some(ty), Some(init_expr)) = (var_type.as_deref(), init.as_deref()) {
                if ty.is_array && matches!(init_expr.data, AstExprData::InitList(_)) {
                    ast::walk_array_initializer(ty, init_expr, |event| {
                        if let ast::ArrayInitEvent::Element { expr, indices } = event {
                            if let Some(range) = self.expr_range(expr) {
                                let mut label =
                                    indices.iter().map(|i| format!("[{i}]")).collect::<String>();
                                label.push('=');
                                self.type_hints.push(InlayHint {
                                    position: range.start,
                                    label,
                                    kind: Some(1),
                                    padding: None,
                                    category: HintCategory::Designator,
                                });
                            }
                        }
                    });
                } else if let AstExprData::InitList(elems) | AstExprData::ArrayLit(elems) =
                    &init_expr.data
                {
                    // Field names, copied out so the loop below does not hold a
                    // borrow of `self.layouts` across the hint pushes.
                    let fields: Vec<String> = if ty.is_struct {
                        ty.name
                            .as_deref()
                            .and_then(|n| self.layouts.get(n))
                            .map(|layout| layout.fields.iter().map(|f| f.name.clone()).collect())
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    // `None` = the next position can no longer be derived (an
                    // index designator this walk cannot evaluate, or more
                    // elements than the layout has fields): emit nothing for the
                    // rest rather than guess — a missing hint is acceptable, a
                    // wrong label is not.
                    let mut cursor: Option<usize> = Some(0);
                    for elem in elems.iter() {
                        if let AstExprData::DesignatedInit { designators, .. } = &elem.data {
                            cursor = designators.last().and_then(|d| match d {
                                AstDesignator::Member(name) => fields
                                    .iter()
                                    .position(|f| f == name)
                                    .map(|i| (i + 1) % fields.len()),
                                AstDesignator::Index(_) => None,
                            });
                            continue;
                        }
                        let Some(i) = cursor else { continue };
                        let designator = if ty.is_array {
                            format!("[{i}]=")
                        } else if ty.is_struct {
                            match fields.get(i) {
                                Some(name) => format!(".{name}="),
                                None => {
                                    cursor = None;
                                    continue;
                                }
                            }
                        } else {
                            continue;
                        };
                        if let Some(range) = self.expr_range(elem) {
                            self.type_hints.push(InlayHint {
                                position: range.start,
                                label: designator,
                                kind: Some(1),
                                padding: None,
                                category: HintCategory::Designator,
                            });
                        }
                        cursor = Some(i + 1);
                    }
                }
            }
            if let Some(init) = init {
                self.expr(init);
            }
            current = next.as_deref();
        }
    }

    fn param(&mut self, param: &CstParam) {
        // A parameter's `external_name` is a selector part; the body refers to
        // it by `name`.
        if let (Some(name), Some(ty)) = (&param.name, param.par_type.as_deref()) {
            let class = cst_type_name(ty);
            let protocols = cst_id_protocols(ty);
            let type_args = cst_type_args(ty, self.reference_classes);
            if class.is_some() || !protocols.is_empty() {
                self.locals.push(ScopeLocal {
                    value_receiver: None,
                    name: name.clone(),
                    class: class.clone(),
                    protocols: protocols.clone(),
                    type_args: type_args.clone(),
                    type_spelling: cst_type_spell(ty, self.reference_classes),
                    decl_line: None,
                });
            }
            self.hover_locals.push(ScopeLocal {
                value_receiver: None,
                name: name.clone(),
                class,
                protocols,
                type_args,
                type_spelling: cst_type_spell(ty, self.reference_classes),
                decl_line: None,
            });
        }
    }

    fn register_loop_binding<'a>(&mut self, body: &'a AstStmt) -> Option<&'a [AstStmt]> {
        let AstStmtData::Compound(items) = &body.data else {
            return None;
        };
        let [AstStmt {
            data: AstStmtData::Decl(decl),
            ..
        }, rest @ ..] = items.as_slice()
        else {
            return None;
        };
        let AstDeclData::Variable {
            name_span: Some(span),
            var_type: Some(ty),
            ..
        } = &decl.data
        else {
            return None;
        };
        let body = self.range(body.line, body.col, body.end_line, body.end_col)?;
        let declaration = self.source_map.to_lsp_range(span, self.text);
        // Desugaring prepends the header binding to the body while retaining its header span.
        if !self.for_in_bindings.contains(span)
            || span.is_synthetic()
            || declaration.start >= body.start
        {
            return None;
        }
        let name = decl.name.clone()?;
        self.loop_locals.push(LoopLocal {
            declaration,
            body,
            local: ScopeLocal {
                value_receiver: value_receiver_type(ty, self.typedef_types),
                name,
                class: ast_type_name(ty),
                protocols: ast_id_protocols(ty),
                type_args: ast_type_args(ty, self.reference_classes),
                type_spelling: ast_type_spell(ty, self.reference_classes),
                decl_line: Some(declaration.start.line + 1),
            },
            owner: self.owner.to_string(),
            uses: Vec::new(),
        });
        Some(rest)
    }

    fn stmt(&mut self, stmt: &AstStmt) {
        match &stmt.data {
            AstStmtData::Compound(statements) => {
                for statement in statements {
                    self.stmt(statement);
                }
            }
            AstStmtData::Decl(decl) => self.decl(decl),
            AstStmtData::Expr(expr) => self.expr(expr),
            AstStmtData::If { cond, then, else_ } => {
                self.expr(cond);
                self.stmt(then);
                if let Some(otherwise) = else_ {
                    self.stmt(otherwise);
                }
            }
            AstStmtData::Switch { expr, body } => {
                self.expr(expr);
                self.stmt(body);
            }
            AstStmtData::SwitchPat {
                expr,
                arms,
                default_body,
                ..
            } => {
                self.expr(expr);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.expr(guard);
                    }
                    self.stmt(&arm.body);
                }
                if let Some(body) = default_body {
                    self.stmt(body);
                }
            }
            AstStmtData::Case { value, body } => {
                self.expr(value);
                self.stmt(body);
            }
            AstStmtData::Default(body)
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Defer(body)
            | AstStmtData::Finally(body) => self.stmt(body),
            AstStmtData::While { cond, body } => {
                self.expr(cond);
                self.stmt(body);
            }
            AstStmtData::Do { body, cond } => {
                self.stmt(body);
                self.expr(cond);
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                if let Some(init) = init {
                    self.stmt(init);
                }
                if let Some(cond) = cond {
                    self.expr(cond);
                }
                if let Some(incr) = incr {
                    self.expr(incr);
                }
                if let Some(items) = self.register_loop_binding(body) {
                    for item in items {
                        self.stmt(item);
                    }
                } else {
                    self.stmt(body);
                }
            }
            AstStmtData::ForIn {
                var,
                collection,
                body,
                ..
            } => {
                self.expr(var);
                self.expr(collection);
                self.stmt(body);
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.stmt(try_block);
                for catch in catches {
                    self.stmt(catch);
                }
                if let Some(finally) = finally_block {
                    self.stmt(finally);
                }
            }
            AstStmtData::Catch { param, body } => {
                self.param(param);
                self.stmt(body);
            }
            AstStmtData::Synchronized { lock, body } => {
                self.expr(lock);
                self.stmt(body);
            }
            AstStmtData::Return(Some(expr)) | AstStmtData::Throw(Some(expr)) => self.expr(expr),
            AstStmtData::Attributed { statement, .. } => {
                if let Some(inner) = statement {
                    self.stmt(inner);
                }
            }
            AstStmtData::Asm {
                outputs, inputs, ..
            } => {
                for operand in outputs.iter().chain(inputs.iter()) {
                    self.expr(&operand.expr);
                }
            }
            AstStmtData::Return(None)
            | AstStmtData::Throw(None)
            | AstStmtData::Goto(_)
            | AstStmtData::Label(_) => {}
        }
    }

    /// Walk an expression far enough to find the sends in it and any
    /// declarations inside its block literals. Every variant is listed, so a
    /// new one fails the build instead of silently narrowing what is seen.
    fn expr(&mut self, expr: &AstExpr) {
        match &expr.data {
            AstExprData::Generic { control, assocs } => {
                self.expr(control);
                for a in assocs {
                    self.expr(&a.expr);
                }
            }
            AstExprData::MsgSend {
                receiver,
                args,
                selector,
                ..
            } => {
                if let (Some(send), Some(receiver_range)) =
                    (self.expr_range(expr), self.expr_range(receiver))
                {
                    self.sites.push(SendSite {
                        value_method: None,
                        receiver_readonly: false,
                        send,
                        receiver: receiver_range,
                        receiver_name: match &receiver.data {
                            AstExprData::VarRef { name, .. } => Some(name.clone()),
                            _ => None,
                        },
                        receiver_type: receiver.expr_type.as_deref().and_then(ast_type_name),
                        receiver_protocols: receiver
                            .expr_type
                            .as_deref()
                            .map(ast_id_protocols)
                            .unwrap_or_default(),
                        receiver_type_args: receiver
                            .expr_type
                            .as_deref()
                            .map(|ty| ast_type_args(ty, self.reference_classes))
                            .unwrap_or_default(),
                        selector: selector.clone(),
                        args: args.iter().filter_map(|arg| self.expr_range(arg)).collect(),
                    });
                }
                self.record_chain_base(receiver);
                self.expr(receiver);
                for arg in args {
                    self.expr(arg);
                }
            }
            AstExprData::FuncCall {
                value_type_receiver,
                name,
                callee,
                args,
                ..
            } => {
                if let Some((start, end)) = value_type_receiver {
                    if let Some(method) = self.value_methods.get(name) {
                        if let Some(send) = self.expr_range(expr) {
                            let receiver = self.range(start.0, start.1, end.0, end.1);
                            if let Some(receiver) = receiver {
                                self.sites.push(SendSite {
                                    value_method: Some(name.clone()),
                                    receiver_readonly: false,
                                    send,
                                    receiver,
                                    receiver_name: None,
                                    receiver_type: Some(method.tag.clone()),
                                    receiver_protocols: Vec::new(),
                                    receiver_type_args: Vec::new(),
                                    selector: method.selector.clone(),
                                    args: args
                                        .iter()
                                        .filter_map(|arg| self.expr_range(arg))
                                        .collect(),
                                });
                                for arg in args {
                                    self.expr(arg);
                                }
                                return;
                            }
                        }
                    }
                }
                if let (Some(method), Some((receiver_arg, arguments))) =
                    (self.value_methods.get(name), args.split_first())
                {
                    if let AstExprData::Unary { operand, .. } = &receiver_arg.data {
                        if let (Some(send), Some(receiver)) =
                            (self.expr_range(expr), self.expr_range(operand))
                        {
                            self.sites.push(SendSite {
                                value_method: Some(name.clone()),
                                receiver_readonly: operand
                                    .expr_type
                                    .as_deref()
                                    .and_then(|ty| value_receiver_type(ty, self.typedef_types))
                                    .is_some_and(|ty| ty.readonly),
                                send,
                                receiver,
                                receiver_name: None,
                                receiver_type: None,
                                receiver_protocols: Vec::new(),
                                receiver_type_args: Vec::new(),
                                selector: method.selector.clone(),
                                args: arguments
                                    .iter()
                                    .filter_map(|arg| self.expr_range(arg))
                                    .collect(),
                            });
                            self.expr(operand);
                            for arg in arguments {
                                self.expr(arg);
                            }
                            return;
                        }
                    }
                }
                if let Some(range) = self.expr_range(expr) {
                    let static_c_format = if callee.is_none()
                        && matches!(
                            name.as_str(),
                            "NPPrintf" | "__tuzo_println_format" | "NPScanf"
                        ) {
                        args.first().and_then(|mut literal| {
                            while let AstExprData::Paren(inner) = &literal.data {
                                literal = inner;
                            }
                            match literal.data {
                                AstExprData::AtString(_) => self.expr_range(literal),
                                _ => None,
                            }
                        })
                    } else {
                        None
                    };
                    self.calls.push(CallSite {
                        call: range,
                        name: if name == "__tuzo_println_format" {
                            "NPPrintln".into()
                        } else {
                            name.clone()
                        },
                        args: args.iter().filter_map(|arg| self.expr_range(arg)).collect(),
                        hint_args: args.iter().map(|arg| {
                            self.expr_range(arg).map(|range| (range.start, is_source_literal(arg, self.source_map)))
                        }).collect(),
                        static_c_format,
                    });
                }
                if let Some(callee) = callee {
                    self.expr(callee);
                }
                for arg in args {
                    self.expr(arg);
                }
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                self.member_access(expr, ivar.as_deref(), cls.as_deref(), obj);
                self.record_chain_base(obj);
                self.expr(obj);
            }
            AstExprData::PropRef {
                prop,
                name,
                cls,
                obj,
                ..
            } => {
                let member = prop.as_deref().unwrap_or(name.as_str());
                self.member_access(expr, Some(member), cls.as_deref(), obj);
                self.record_chain_base(obj);
                self.expr(obj);
            }
            AstExprData::Unary {
                operand,
                is_postfix,
                ..
            } => {
                // An operator glues to its operand, prefix (`*carry`, `&x`) and
                // postfix (`i++`) alike: a hint inserted between them splits the
                // pair (`i« -> int»++`). Every tool that ships expression type
                // hints anchors them at the END of the expression instead —
                // gopls uses `Position: e.End()`, rust-analyzer moved its hints
                // from before the item to after it — so the operand is recorded
                // as a chain base and the hint is emitted after the whole
                // expression below.
                self.record_chain_base(operand);
                self.expr(operand);
                // No "is this expression itself a chain base" guard here: a
                // postfix expression STARTS where its operand starts (the `++`
                // comes after), so `chain_bases` would always look like a hit.
                // The anchor below is the end of the whole expression either
                // way, which is also the end of any enclosing prefix operator.
                if *is_postfix {
                    let spelling = self.expr_type_spelling(operand).unwrap_or_default();
                    if !spelling.is_empty() {
                        if let Some(range) = self.expr_range(expr) {
                            self.type_hints.push(InlayHint {
                                position: range.end,
                                label: format!(" -> {spelling}"),
                                kind: Some(1),
                                padding: None,
                                category: HintCategory::Postfix,
                            });
                        }
                    }
                }
            }
            AstExprData::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            AstExprData::Assign { target, value } => {
                self.expr(target);
                self.expr(value);
            }
            AstExprData::Cast { expr, .. }
            | AstExprData::Boxed(expr)
            | AstExprData::Paren(expr)
            | AstExprData::Await { inner: expr, .. }
            | AstExprData::TaskAwait { task: expr, .. }
            | AstExprData::TaskObserve { task: expr, .. } => self.expr(expr),
            AstExprData::ArrayLit(items)
            | AstExprData::InitList(items)
            | AstExprData::Comma(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            AstExprData::DesignatedInit { expr, .. } => self.expr(expr),
            AstExprData::DictLit { keys, values } => {
                for entry in keys.iter().chain(values.iter()) {
                    self.expr(entry);
                }
            }
            AstExprData::Subscript { object, key } => {
                self.record_chain_base(object);
                self.expr(object);
                self.expr(key);
            }
            AstExprData::Sizeof { expr, .. } => {
                if let Some(expr) = expr {
                    self.expr(expr);
                }
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.expr(cond);
                self.expr(then);
                self.expr(else_);
            }
            AstExprData::Block { params, body, .. } => {
                for (ty, name) in params {
                    let class = ast_type_name(ty);
                    let protocols = ast_id_protocols(ty);
                    let type_args = ast_type_args(ty, self.reference_classes);
                    if class.is_some() || !protocols.is_empty() {
                        self.locals.push(ScopeLocal {
                            value_receiver: None,
                            name: name.clone(),
                            class,
                            protocols,
                            type_args,
                            type_spelling: String::new(),
                            decl_line: None,
                        });
                    }
                }
                if let Some(body) = body {
                    self.stmt(body);
                }
            }
            // Statement expression `({ ... })`: its body declarations and the
            // calls/sends inside must be indexed like any block body.
            AstExprData::StmtExpr(body) => {
                for s in body {
                    self.stmt(s);
                }
            }
            // A variable *use*: show its declared type as a gray `: T`. The
            // declaration's own name is a decl field, never a VarRef, so this
            // cannot duplicate the definition.
            AstExprData::VarRef { name, .. } => {
                let range = self.expr_range(expr);
                let binding = range.and_then(|range| {
                    self.loop_locals.iter_mut().rev().find(|binding| {
                        binding.local.name == *name
                            && binding.body.start <= range.start
                            && range.start < binding.body.end
                    })
                });
                let local = if let (Some(binding), Some(range)) = (binding, range) {
                    binding.uses.push(range);
                    Some(&binding.local)
                } else {
                    self.hover_locals.iter().find(|l| &l.name == name)
                };
                if let Some(local) = local {
                    // A chain base (`r` in `r.hi`) stays hint-free: the hint
                    // would land inside the chain and read as the *chain
                    // result's* type.
                    if !local.type_spelling.is_empty()
                        && !self.chain_bases.contains(&(expr.line, expr.col))
                    {
                        if let Some(range) = range {
                            self.type_hints.push(InlayHint {
                                position: range.end,
                                label: format!(" -> {}", local.type_spelling),
                                kind: Some(1),
                                padding: None,
                                category: HintCategory::Variable,
                            });
                        }
                    }
                }
            }
            AstExprData::Int(_)
            | AstExprData::Float(_)
            | AstExprData::FloatRaw(_)
            | AstExprData::Char(_)
            | AstExprData::String(_)
            | AstExprData::AtString(_)
            | AstExprData::Bool(_)
            | AstExprData::Selector(_)
            | AstExprData::TypeLiteral(_)
            | AstExprData::Alignof(_) => {}
        }
    }
}

fn range_contains(range: LspRange, position: LspPosition) -> bool {
    let point = (position.line, position.character);
    (range.start.line, range.start.character) <= point
        && point <= (range.end.line, range.end.character)
}

/// Which parameter the cursor is filling in: the argument it sits inside, or how
/// many arguments start before it (the one being typed), clamped to the
/// signature's parameter count.
fn active_parameter(args: &[LspRange], position: LspPosition, parameters: usize) -> usize {
    if let Some(index) = args.iter().position(|arg| range_contains(*arg, position)) {
        return index.min(parameters.saturating_sub(1));
    }
    let point = (position.line, position.character);
    let before = args
        .iter()
        .filter(|arg| (arg.start.line, arg.start.character) < point)
        .count();
    before.min(parameters.saturating_sub(1))
}

/// A `::` chain of plain identifiers, as a namespace spells a class:
/// `Game::Player`, `Game::Entities::Tile`.
fn is_qualified_name(name: &str) -> bool {
    !name.is_empty() && name.split("::").all(is_identifier)
}

/// True for a plain identifier (so `self.x`, `[a b]` or `1` never reach the
/// scope/class lookups as if they were a name).
fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() || first == b'_' || first == b'$' => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
}

pub(crate) fn range_json(range: LspRange) -> Value {
    let pos = |p: LspPosition| json!({ "line": p.line, "character": p.character });
    json!({ "start": pos(range.start), "end": pos(range.end) })
}
// ---------------------------------------------------------------------------
// Cursor → symbol text
// ---------------------------------------------------------------------------

/// The symbol under an LSP position, written the way the index keys it:
///
/// - a **selector** when the cursor sits on one of its parts inside a message
///   send (`setObject:atIndex:` — every keyword part is one symbol),
/// - a keyword part of a *declaration* keeps its colon (`run:` in
///   `- (void)run:(Point)where`), or
/// - the **qualified name** the cursor sits in, when it is one
///   (`Game::Entities::Player`, whichever segment the cursor is on), or
/// - the plain identifier otherwise.
///
/// A position just past the end of a word counts as being on it, which is where
/// an editor leaves the cursor after you finish typing. `None` when there is no
/// word to speak of (whitespace, punctuation).
///
/// Selector detection reads the source text: the send is located by matching
/// brackets backwards from the cursor, then the identifier runs *directly*
/// inside it are classified — runs followed by `:` are keyword parts, the last
/// run of a colon-less send is the selector, and everything else in there is the
/// receiver or an argument, so the cursor gets that plain identifier instead.
/// This is deliberately local (no AST walk): the only thing it decides is which
/// *name* to look up, and every range that comes back still comes from the
/// shared span model. A mis-scan can therefore only cause a miss, never a jump
/// to an invented position.
pub fn symbol_at(text: &str, position: LspPosition) -> Option<String> {
    if !code_word_at(text, position) {
        return None;
    }
    let bytes = text.as_bytes();
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    if let Some(name) = standalone_name(bytes, text, offset) {
        return Some(name);
    }
    qualified_at(text, position)
        .filter(|name| name.on_name)
        .map(|name| name.text)
}

/// A word that is a name *by itself*, spelled the way the index keys it: a
/// message send's selector (`greet:from:` — several words, one name) or a
/// declared keyword part (`run:` in `- (void)run:(Point)where`).
///
/// `None` means the word is a piece of a bigger name — a plain identifier, or a
/// segment of a qualified one — and the `::` scan decides what to look up.
fn standalone_name(bytes: &[u8], text: &str, offset: usize) -> Option<String> {
    let (word_start, word_end) = word_bounds(bytes, offset)?;
    if let Some(selector) = selector_at(bytes, offset, word_start, word_end) {
        return Some(selector);
    }
    // A colon that opens a separator (`foo::`) is qualification, not a keyword.
    if bytes.get(word_end) == Some(&b':') && bytes.get(word_end + 1) != Some(&b':') {
        return Some(format!("{}:", &text[word_start..word_end]));
    }
    None
}

/// The name as written under the cursor, `::` qualification included.
///
/// The AST already speaks this way: the elaborator lifts every `@namespace`
/// member to the top level under its fully-qualified name, so the index keys
/// `Game::Entities::Player` and its segments are what tell the qualifiers apart.
/// `text` is that whole name; `segment_end` is where the segment the cursor is
/// on ends inside it, so `text[..segment_end]` is the qualified name *ending at
/// that segment* — `Game::Entities` when the cursor is on `Entities`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualifiedName {
    /// The whole name as written: `Game::Entities::Player`. When the cursor has
    /// just typed a separator (`Game::|`) this is what is written so far,
    /// `Game::`.
    pub text: String,
    /// Byte length of the part of `text` up to and including the segment the
    /// cursor is on; `text.len()` on the last segment or after a separator.
    pub segment_end: usize,
    /// Whether the cursor is inside an identifier. False when it has only typed
    /// a separator, which is not a name to answer for — only a prefix to
    /// complete.
    pub on_name: bool,
}

impl QualifiedName {
    /// The name spelled up to and including the cursor's own segment: what the
    /// segment literally names (`Game::Entities` on `Entities`).
    pub fn prefix(&self) -> &str {
        &self.text[..self.segment_end.min(self.text.len())]
    }
}

/// Scan the `::`-qualified name the cursor touches.
///
/// Spaces are allowed around a separator because the parser allows them
/// (`Game :: Player`); a newline ends the scan, since a chain is not written
/// across lines in practice. `None` when the cursor is on punctuation or
/// whitespace that no name reaches over.
fn qualified_at(text: &str, position: LspPosition) -> Option<QualifiedName> {
    let bytes = text.as_bytes();
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let (segment_start, segment_end, on_name) = match word_bounds(bytes, offset) {
        Some((word_start, word_end)) => (word_start, word_end, true),
        None => {
            // `Game::|` — a separator with nothing after it yet: still the name
            // `Game::`, so completion can offer what lives inside it.
            let mut separator = offset;
            while separator > 0 && is_blank(bytes[separator - 1]) {
                separator -= 1;
            }
            if separator < 2 || &bytes[separator - 2..separator] != b"::" {
                return None;
            }
            (separator, separator, false)
        }
    };
    let start = chain_start(bytes, segment_start);
    let end = chain_end(bytes, segment_end);
    if end <= start {
        return None;
    }
    // Blanks are only ever crossed at a separator (`Game :: Player`), and the
    // index keys the name without them — hence the compacted spelling.
    Some(QualifiedName {
        text: compact(&text[start..end]),
        segment_end: compact(&text[start..segment_end]).len(),
        on_name,
    })
}

/// Drop the blanks a name may be written with around its separators, so
/// `Game :: Entities :: Player` looks up as `Game::Entities::Player`.
fn compact(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, ' ' | '\t')).collect()
}

/// What has been typed of the name ending at `position`, for filtering
/// completion candidates: `Game::En` while a segment is being written, and
/// `Game::` right after the separator, so a namespace completes to its contents
/// instead of offering every name in the index.
///
/// Deliberately not [`qualified_at`], which answers a different question — the
/// name the cursor *touches*, so hover and definition read the whole word no
/// matter where on it the mouse landed. Completion asks what has been typed, and
/// the caret sits after it: reading the word the following character starts
/// would filter the list with the very text being replaced. With the caret on
/// the `a` of an already written `[arr addObject:…]`, that answered
/// `addObject` — one candidate, the old selector — instead of everything the
/// send could take.
pub fn typed_name_at(text: &str, position: LspPosition) -> Option<String> {
    let bytes = text.as_bytes();
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let line_start = text[..offset].rfind('\n').map(|at| at + 1).unwrap_or(0);
    let before = &text[line_start..offset];
    let trimmed = before.trim_start();
    if trimmed.starts_with(['#', '@']) && trimmed[1..].bytes().all(is_ident_byte) {
        return Some(trimmed.to_string());
    }
    let (start, end) = typed_name_span(bytes, offset)?;
    Some(compact(&text[start..end]))
}

/// The source range of the name being typed at `position`, for a completion
/// item's `textEdit`.
///
/// Accepting a candidate has to replace what has been typed, and the editor
/// filters the list by that same text. Left to the editor's own word rules both
/// go wrong here: `[` is a word character in this language's word pattern, so
/// the filter text became `[TestG` — no candidate matches it and the popup
/// never showed — while `:` is not, so `TestGeneric::` was an *empty* word and
/// the accepted label was inserted after it, writing the namespace twice.
pub fn typed_name_range(text: &str, position: LspPosition) -> Option<LspRange> {
    let bytes = text.as_bytes();
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let line_start = text[..offset].rfind('\n').map(|at| at + 1).unwrap_or(0);
    let before = &text[line_start..offset];
    let trimmed = before.trim_start();
    if trimmed.starts_with(['#', '@']) && trimmed[1..].bytes().all(is_ident_byte) {
        let start = line_start + before.len() - trimmed.len();
        return Some(LspRange {
            start: offset_to_position(text, start),
            end: offset_to_position(text, offset),
        });
    }
    let (start, end) = typed_name_span(bytes, offset)?;
    Some(LspRange {
        start: offset_to_position(text, start),
        end: offset_to_position(text, end),
    })
}

/// The byte span of the name being typed: the identifier run that ends *at*
/// `offset`, with its `::` qualifier chain, or a separator written just before
/// it (`Game::`) whose right-hand side is not written yet.
///
/// Blanks are not crossed: after `[arr ` nothing is being typed, so the answer
/// is no span at all — reaching back over the space would offer `arr` as though
/// it were half typed.
fn typed_name_span(bytes: &[u8], offset: usize) -> Option<(usize, usize)> {
    let mut start = offset;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    if start == offset {
        let mut separator = offset;
        while separator > 0 && is_blank(bytes[separator - 1]) {
            separator -= 1;
        }
        if separator < 2 || &bytes[separator - 2..separator] != b"::" {
            return None;
        }
        return Some((chain_start(bytes, separator), separator));
    }
    Some((chain_start(bytes, start), offset))
}

/// The text between the `[` that opens the send the caret is in and the caret,
/// or `None` when the caret is not inside one.
///
/// Brackets are balanced on the way back, so a subscript in the receiver
/// (`[arr[i] addObject:` ) does not look like the opener; a newline with no `[`
/// stops the scan, since the send being written is the one on this line.
pub(crate) fn send_head(text: &str, offset: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut at = offset;
    let mut depth = 0usize;
    while at > 0 {
        at -= 1;
        match bytes[at] {
            b']' => depth += 1,
            b'[' if depth > 0 => depth -= 1,
            b'[' => return Some(&text[at + 1..offset]),
            b'\n' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

pub(crate) fn send_completion_head<'a>(
    text: &'a str,
    position: LspPosition,
) -> Option<(&'a str, &'a str, bool)> {
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let head = send_head(text, offset)?;
    let (receiver, written) = split_receiver(head);
    let selector_position =
        !written.is_empty() && !written.contains(':') && written.trim().bytes().all(is_ident_byte);
    Some((receiver.trim(), written.trim(), selector_position))
}

/// The receiver written in `head` — one token, up to the first blank outside
/// brackets, so `Game::Max<int>` or `arr[i]` stay whole — and the selector text
/// after it.
fn split_receiver(head: &str) -> (&str, &str) {
    let bytes = head.as_bytes();
    let mut at = 0;
    while at < bytes.len() && is_blank(bytes[at]) {
        at += 1;
    }
    let start = at;
    let mut depth = 0i32;
    while at < bytes.len() {
        match bytes[at] {
            b'<' | b'[' | b'(' => depth += 1,
            b'>' | b']' | b')' => depth -= 1,
            b' ' | b'\t' if depth <= 0 => break,
            _ => {}
        }
        at += 1;
    }
    (&head[start..at], &head[at..])
}

/// The selector keywords written in `written` (the text between a receiver and
/// the caret), and what has been typed of the next one.
///
/// A keyword is an identifier followed by its colon. An identifier with no colon
/// is the *argument* of the keyword before it — `max:a` is one keyword and one
/// argument — so only a trailing identifier that does not sit right after a colon
/// is a keyword still being typed: `max:a b` is `max:` and the `b:` starting.
fn written_selector_parts(written: &str) -> (Vec<String>, String) {
    let bytes = written.as_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut partial = String::new();
    let mut at = 0;
    while at < bytes.len() {
        if !is_ident_byte(bytes[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && is_ident_byte(bytes[at]) {
            at += 1;
        }
        let word = &written[start..at];
        let mut colon = at;
        while colon < bytes.len() && is_blank(bytes[colon]) {
            colon += 1;
        }
        if colon < bytes.len() && bytes[colon] == b':' {
            parts.push(word.to_string());
            at = colon + 1;
            continue;
        }
        let mut before = start;
        while before > 0 && is_blank(bytes[before - 1]) {
            before -= 1;
        }
        if at == bytes.len() && (before == 0 || bytes[before - 1] != b':') {
            partial = word.to_string();
        }
    }
    (parts, partial)
}

/// Walk left across `name ::` pairs, so the scan starts at the outermost
/// segment. Returns `from` when there is no qualifier to cross.
fn chain_start(bytes: &[u8], from: usize) -> usize {
    let mut start = from;
    loop {
        let mut separator = start;
        while separator > 0 && is_blank(bytes[separator - 1]) {
            separator -= 1;
        }
        if separator < 2 || &bytes[separator - 2..separator] != b"::" {
            return start;
        }
        let mut name_end = separator - 2;
        while name_end > 0 && is_blank(bytes[name_end - 1]) {
            name_end -= 1;
        }
        let ident_end = name_end;
        while name_end > 0 && is_ident_byte(bytes[name_end - 1]) {
            name_end -= 1;
        }
        if name_end == ident_end {
            return start; // `::` with nothing before it
        }
        start = name_end;
    }
}

/// Walk right across `:: name` pairs. Returns `from` when the name does not
/// continue, which is also the case for a trailing separator (`Game::`).
fn chain_end(bytes: &[u8], from: usize) -> usize {
    let mut end = from;
    loop {
        let mut separator = end;
        while separator < bytes.len() && is_blank(bytes[separator]) {
            separator += 1;
        }
        if separator + 2 > bytes.len() || &bytes[separator..separator + 2] != b"::" {
            return end;
        }
        let mut name_start = separator + 2;
        while name_start < bytes.len() && is_blank(bytes[name_start]) {
            name_start += 1;
        }
        let ident_start = name_start;
        while name_start < bytes.len() && is_ident_byte(bytes[name_start]) {
            name_start += 1;
        }
        if name_start == ident_start {
            return end; // `::` with nothing after it
        }
        end = name_start;
    }
}

/// A space or a tab: whitespace a separator may be written across. A newline is
/// deliberately not one of them.
fn is_blank(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// The names the cursor's word could be, most specific first:
///
/// 1. the qualified name ending at the segment under the cursor
///    (`Game::Entities` on `Entities`),
/// 2. the whole chain the segment is part of (`Game::Entities::Player`).
///
/// Step 1 is what makes the qualifiers resolvable — on `Entities` the answer is
/// the namespace, not the class it holds. A name written with no qualifier is
/// simply itself, and the index holds the short form of every qualified name it
/// knows, so an unqualified reference still resolves.
///
/// Whether the cursor's word belongs to code, using the reference scanner's
/// literal/comment boundaries and the same one-past-the-word cursor rule.
pub(crate) fn code_word_at(text: &str, position: LspPosition) -> bool {
    let Some(offset) = cst::source_map::SourceFile::lsp_to_offset(text, position) else {
        return false;
    };
    let Some((start, end)) = word_bounds(text.as_bytes(), offset) else {
        return false;
    };
    code_mask(text)[start..end].iter().all(|code| *code)
}

/// Whether the apostrophe at `i` is a C23 digit separator rather than the
/// opening quote of a character literal. The decision walks back over the whole
/// numeric token because separators may follow hex digits (`0xFF'00`); the
/// token's first byte, not the adjacent one, separates `1'000` from the
/// `u8'q'` / `L'x'` literal prefixes.
fn is_digit_separator(bytes: &[u8], i: usize) -> bool {
    if i == 0 || !bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphanumeric()) {
        return false;
    }
    let mut j = i;
    while j > 0 {
        let b = bytes[j - 1];
        if b.is_ascii_alphanumeric() || b == b'\'' || b == b'.' {
            j -= 1;
        } else {
            break;
        }
    }
    bytes.get(j).is_some_and(|b| b.is_ascii_digit())
}

pub(crate) fn code_mask(text: &str) -> Vec<bool> {
    let bytes = text.as_bytes();
    let mut mask = vec![true; bytes.len()];
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        // A C23 digit separator (`1'000'000`, `0x1'FF`) belongs to the number;
        // treating it as a char-literal opener masked the rest of the line.
        if b == b'\'' && is_digit_separator(bytes, i) {
            i += 1;
            continue;
        }
        // String or character literal (`@"` is the same literal; the `@` stays
        // code, it cannot start a name anyway).
        if b == b'"' || b == b'\'' {
            let quote = b;
            mask[i] = false;
            i += 1;
            while i < bytes.len() {
                mask[i] = false;
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    mask[i + 1] = false;
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                // An unterminated literal ends where the lexer ends it: at the
                // newline (the parser reports the error).
                if bytes[i] == b'\n' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            // Line comment: through the newline, which stays code.
            while i < bytes.len() && bytes[i] != b'\n' {
                mask[i] = false;
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            // Block comment: through the closing `*/`, which is not code either.
            mask[i] = false;
            mask[i + 1] = false;
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    mask[i] = false;
                    mask[i + 1] = false;
                    i += 2;
                    break;
                }
                mask[i] = false;
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    // Preprocessor lines name the file, not a symbol: a header path's
    // components are tokens that could fake a reference, so the whole line is
    // not code.
    let mut line_start = 0usize;
    let mut directive_lines: Vec<(usize, usize)> = Vec::new();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\n' {
            if is_directive_line(bytes, line_start, i) {
                directive_lines.push((line_start, i));
            }
            line_start = i + 1;
        }
    }
    if is_directive_line(bytes, line_start, bytes.len()) {
        directive_lines.push((line_start, bytes.len()));
    }
    for (start, end) in directive_lines {
        for k in start..end {
            mask[k] = false;
        }
    }
    mask
}

pub(crate) enum StringLiteral {
    C { bytes: usize },
    Object { bytes: usize },
}

pub(crate) fn string_literal_at(
    text: &str,
    position: LspPosition,
) -> Option<(LspRange, StringLiteral)> {
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == b'\'' {
            // Character literal: one character, no array to describe.
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                let done = bytes[i] == b'\'' || bytes[i] == b'\n';
                i += 1;
                if done {
                    break;
                }
            }
            continue;
        }
        if b == b'"' {
            let start = i;
            let is_tuzo_string = start > 0 && bytes[start - 1] == b'@';
            let mut decoded = 0usize;
            let mut j = start + 1;
            let mut close: Option<usize> = None;
            while j < bytes.len() {
                let c = bytes[j];
                if c == b'\n' {
                    // Unterminated: the lexer ends the literal at the newline.
                    break;
                }
                if c == b'"' {
                    close = Some(j);
                    break;
                }
                if c == b'\\' && j + 1 < bytes.len() {
                    let esc = bytes[j + 1];
                    match esc {
                        b'\n' => {
                            j += 2;
                            continue;
                        }
                        b'x' => {
                            j += 2;
                            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                                j += 1;
                            }
                        }
                        b'u' | b'U' => {
                            j += 2;
                            let start = j;
                            let digits = if esc == b'u' { 4 } else { 8 };
                            while j - start < digits
                                && bytes.get(j).is_some_and(u8::is_ascii_hexdigit)
                            {
                                j += 1;
                            }
                            decoded += u32::from_str_radix(&text[start..j], 16)
                                .ok()
                                .and_then(char::from_u32)
                                .map_or(1, char::len_utf8);
                            continue;
                        }
                        b'0'..=b'7' => {
                            j += 2;
                            for _ in 0..2 {
                                if j < bytes.len() && (b'0'..=b'7').contains(&bytes[j]) {
                                    j += 1;
                                }
                            }
                        }
                        _ => j += 2,
                    }
                    decoded += 1;
                    continue;
                }
                j += 1;
                decoded += 1;
            }
            if let Some(close) = close {
                // From the opening quote through the closing one, inclusive;
                // the byte just past it already belongs to the next token.
                let start = start - usize::from(is_tuzo_string);
                if offset >= start && offset <= close {
                    // The answer is the whole literal, and so is the span: the
                    // editor highlights what `range` says, so one card covers
                    // `"2.7 box %s\n"` instead of the word under the cursor.
                    let range = LspRange {
                        start: offset_to_position(text, start),
                        end: offset_to_position(text, close + 1),
                    };
                    let kind = if is_tuzo_string {
                        StringLiteral::Object { bytes: decoded }
                    } else {
                        StringLiteral::C { bytes: decoded + 1 }
                    };
                    return Some((range, kind));
                }
                i = close + 1;
                continue;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

/// A preprocessor line: first non-blank character is `#`.
fn is_directive_line(bytes: &[u8], start: usize, end: usize) -> bool {
    let mut j = start;
    while j < end && (bytes[j] == b' ' || bytes[j] == b'\t') {
        j += 1;
    }
    j < end && bytes[j] == b'#'
}

/// The maximal name tokens of one document at code positions: runs of
/// identifier characters, extended across `::` (a qualified name is one name),
/// with their byte extents. Selectors are read without their trailing colon —
/// a colon is not an identifier character — and callers asking about a method
/// retry with the colon appended.
fn name_tokens(text: &str, mask: &[bool]) -> Vec<(String, usize, usize)> {
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if mask[i] && is_ident(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident(bytes[i]) {
                i += 1;
            }
            // A qualified name extends across `::` to the next identifier.
            while i + 1 < bytes.len() && bytes[i] == b':' && bytes[i + 1] == b':' {
                if i + 2 < bytes.len() && is_ident(bytes[i + 2]) {
                    i += 2;
                    while i < bytes.len() && is_ident(bytes[i]) {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            let end = i;
            tokens.push((text[start..end].to_string(), start, end));
        } else {
            i += 1;
        }
    }
    tokens
}

/// A byte offset as an `LspPosition`: the one crossing from raw offsets to
/// LSP's line + UTF-16 character coordinates (the same conversion
/// `SourceSpan::to_lsp_range` makes on the way out).
pub(crate) fn offset_to_position(text: &str, offset: usize) -> LspPosition {
    let offset = offset.min(text.len());
    let line = text[..offset].matches('\n').count();
    let line_start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let character = text[line_start..offset].encode_utf16().count();
    LspPosition {
        line: line as u32,
        character: character as u32,
    }
}

/// The byte range one rename replaces in one occurrence: the last segment of
/// a qualified name, the whole bare token, a selector's trailing colon
/// included (the spelling the text has, when it is there).
fn rename_segment(
    token: &str,
    start: usize,
    end: usize,
    is_selector: bool,
    text: &str,
) -> (usize, usize) {
    let seg_start = token.rfind("::").map(|i| start + i + 2).unwrap_or(start);
    let mut seg_end = end;
    if is_selector && text.as_bytes().get(seg_end) == Some(&b':') {
        seg_end += 1;
    }
    (seg_start, seg_end)
}

/// Is `col` (a BYTE index into `line`) inside the attribute list of an
/// `@property ( ... )` declaration on that line? Tuzo property declarations
/// are single-line, so a line-local scan is exact.
fn inside_property_attrs(line: &str, col: usize) -> bool {
    let Some(prop) = line.find("@property") else {
        return false;
    };
    let rest = &line[prop..];
    let Some(open) = rest.find('(') else {
        return false;
    };
    match rest[open..].find(')') {
        Some(close_rel) => col > prop + open && col < prop + open + close_rel,
        // Unterminated list: the attribute position runs to end of line.
        None => col > prop + open,
    }
}

/// A word inside a C23 attribute list (`[[gnu::packed]]`). The grammar scopes
/// the list (attribute names, the `gnu`/`clang` scope), so a semantic token
/// must not override it — the same reason `@property` attribute words are
/// skipped below.
fn inside_c23_attributes(line: &str, col: usize) -> bool {
    let Some(open) = line[..col.min(line.len())].rfind("[[") else {
        return false;
    };
    match line[open + 2..].find("]]") {
        Some(close_rel) => col < open + 2 + close_rel,
        // Unterminated list: the attribute position runs to end of line.
        None => true,
    }
}

/// `inside_property_attrs` over a full document + LSP position.
fn position_inside_property_attrs(text: &str, position: LspPosition) -> bool {
    let Some(offset) = cst::source_map::SourceFile::lsp_to_offset(text, position) else {
        return false;
    };
    let line_start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[offset..]
        .find('\n')
        .map(|i| offset + i)
        .unwrap_or(text.len());
    inside_property_attrs(&text[line_start..line_end], offset - line_start)
}

/// A name that is whole by itself — a selector (`greet:from:`) or a declared
/// keyword part (`run:`) — has one candidate, itself: it is never taken apart.
fn lookup_names(text: &str, position: LspPosition) -> Vec<String> {
    if !code_word_at(text, position) {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let Some(offset) = cst::source_map::SourceFile::lsp_to_offset(text, position) else {
        return Vec::new();
    };
    // A selector or a declared keyword part is one name however many words it
    // is written with, so it is never taken apart.
    if let Some(name) = standalone_name(bytes, text, offset) {
        return vec![name];
    }
    let Some(name) = qualified_at(text, position).filter(|name| name.on_name) else {
        return Vec::new();
    };
    let mut candidates = vec![name.prefix().to_string()];
    if name.text != name.prefix() {
        candidates.push(name.text.clone());
    }
    candidates
}

/// Bounds of the identifier the cursor is on, or `None` when there is none. A
/// cursor one past the end of a word anchors to that word.
fn word_bounds(bytes: &[u8], offset: usize) -> Option<(usize, usize)> {
    if bytes.is_empty() || offset > bytes.len() {
        return None;
    }
    let mut anchor = offset;
    if anchor == bytes.len() || !is_ident_byte(bytes[anchor]) {
        if anchor == 0 || !is_ident_byte(bytes[anchor - 1]) {
            return None;
        }
        anchor -= 1;
    }
    let mut start = anchor;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = anchor + 1;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    Some((start, end))
}

/// The selector the cursor's word belongs to, when the cursor is inside a
/// message send *and* its word is part of that send's selector.
fn selector_at(bytes: &[u8], offset: usize, word_start: usize, word_end: usize) -> Option<String> {
    let open = opening_bracket_before(bytes, offset)?;
    let runs = send_identifier_runs(bytes, open);
    let keyword_parts: Vec<&(usize, usize, bool)> = runs.iter().filter(|run| run.2).collect();
    let in_word = |run: &&(usize, usize, bool)| run.0 <= word_start && word_end <= run.1;

    if !keyword_parts.is_empty() {
        if !keyword_parts.iter().any(in_word) {
            return None; // the cursor is on the receiver or an argument
        }
        let mut selector = String::new();
        for run in keyword_parts {
            selector.push_str(&String::from_utf8_lossy(&bytes[run.0..run.1]));
            selector.push(':');
        }
        return Some(selector);
    }

    // A colon-less send (`[str UTF8String]`): its selector is the last
    // identifier written directly inside the brackets, the receiver or a
    // subscript coming before it.
    let last = runs.last()?;
    in_word(&last).then(|| String::from_utf8_lossy(&bytes[last.0..last.1]).into_owned())
}

/// The `[` that opens the innermost bracket group containing `offset`.
fn opening_bracket_before(bytes: &[u8], offset: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = offset.min(bytes.len());
    // A bounded scan keeps the worst case linear; a send longer than this is
    // pathological, and falling back to the plain identifier is harmless.
    let floor = i.saturating_sub(4096);
    while i > floor {
        i -= 1;
        match bytes[i] {
            b']' => depth += 1,
            b'[' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The identifier runs written directly inside the bracket group that starts at
/// `open`, as `(start, end, followed_by_colon)`. Nested groups (a send inside an
/// argument, a subscript, an array literal) are skipped, and string and
/// character literals are stepped over so their contents cannot be mistaken for
/// code.
fn send_identifier_runs(bytes: &[u8], open: usize) -> Vec<(usize, usize, bool)> {
    let mut runs = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(open_quote) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == open_quote {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => {
                quote = Some(byte);
                i += 1;
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return runs;
                }
                i += 1;
            }
            _ if depth == 1 && is_ident_start(byte) => {
                let start = i;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                let keyword = i < bytes.len()
                    && bytes[i] == b':'
                    && bytes.get(i + 1) != Some(&b':');
                runs.push((start, i, keyword));
            }
            _ => i += 1,
        }
    }
    runs
}

/// Words the semantic-token scan never colors: the grammar already spells
/// keywords and builtin types, and semantic tokens would override its colors.
/// The soft keywords `async`/`await` color as keywords only where the parser
/// reads them as keywords — the same raw-source judgment, mirrored from
/// `Parser::at_async_modifier` / `at_await_operator`, so a user identifier
/// spelled `async` anywhere else keeps its identifier color (C superset iron
/// law). `rest` is the source right after the word.
pub(crate) fn soft_keyword_token(word: &str, rest: &str) -> Option<u8> {
    let after = rest.trim_start();
    match word {
        "async" => {
            let c = after.chars().next()?;
            // Also exclude a removed suffix on its own line before a `throws`
            // annotation. A typedef named `throws` can still precede a declarator.
            if after.strip_prefix("throws").is_some_and(|tail| {
                let tail = tail.trim_start();
                tail.is_empty() || tail.starts_with([';', '{'])
            }) {
                return None;
            }
            // `async ^…` block literal, or `async` + a type start.
            if c == '^' {
                return Some(9);
            }
            for kw in [
                "void",
                "int",
                "char",
                "float",
                "double",
                "long",
                "short",
                "signed",
                "unsigned",
                "bool",
                "struct",
                "union",
                "enum",
                "const",
                "volatile",
                "id",
                "instancetype",
            ] {
                if after.starts_with(kw) {
                    let after_kw = &after[kw.len()..];
                    if !after_kw
                        .chars()
                        .next()
                        .map_or(false, |a| a.is_alphanumeric() || a == '_')
                    {
                        return Some(9);
                    }
                }
            }
            // Typename identifier: `async Result *f(void)`.
            (c.is_alphabetic() || c == '_').then_some(9)
        }
        "await" => {
            let c = after.chars().next()?;
            // Expression-prefix suspension operator: any unary-expression
            // start EXCEPT the bare `+ - * &` operators (`await + 1` keeps
            // `await` an identifier; `++`/`--` are in the start set).
            let ok = match c {
                '(' | '[' | '^' | '!' | '~' | '@' | '"' | '\'' => true,
                '0'..='9' => true,
                '+' => after[1..].starts_with('+'),
                '-' => after[1..].starts_with('-'),
                c => c.is_alphabetic() || c == '_',
            };
            ok.then_some(9)
        }
        _ => None,
    }
}

/// A scanned word matches a member when it equals any colon-separated part
/// of the stored selector: `addObject:` answers to `addObject`,
/// `setObject:atIndex:` to both `setObject` and `atIndex` — clangd colors
/// every selector part, and a whole-word scan never sees the colons.
pub(crate) fn selector_part_matches(word: &str, label: &str) -> bool {
    label.split(':').any(|part| part == word)
}

/// Modifier bits, matching the legend order in the capabilities
/// (`["static", "defaultLibrary"]`). clangd marks class methods `static` and
/// system-header surface `defaultLibrary`; themes style the combinations
/// apart (the italic/underline distinctions), so the server must carry them.
const MOD_STATIC: u8 = 1;
const MOD_DEFAULT_LIBRARY: u8 = 2;
const MOD_TUZO_ASYNC_ANNOTATION: u8 = 4;

/// C23 keywords that have no C17 spelling and are not already covered by
/// [`BUILTIN_AND_KEYWORDS`]. `bool`/`_Bool`/`true`/`false` stay out on
/// purpose: the grammar already colors those as builtin/constant, and a
/// semantic `keyword` token would flatten those distinct colors.
const C23_KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "constexpr",
    "consteval",
    "constinit",
    "nullptr",
    "noreturn",
    "static_assert",
    "thread_local",
    "typeof",
    "typeof_unqual",
    "__typeof_unqual",
    "__typeof_unqual__",
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_BitInt",
    "_Decimal32",
    "_Decimal64",
    "_Decimal128",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
];

const BUILTIN_AND_KEYWORDS: &[&str] = &[
    "asm",
    "auto",
    "bool",
    "BOOL",
    "break",
    "case",
    "char",
    "Class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "id",
    "if",
    "inline",
    "instancetype",
    "int",
    "long",
    "nil",
    "NO",
    "register",
    "restrict",
    "return",
    "self",
    "SEL",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "super",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "YES",
    "_Bool",
    "__attribute__",
    "_Nullable",
    "_Nonnull",
    "_Complex",
];

/// Identifier *continuation* byte (digits included, digits only start a number).
fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

/// The receiver name of a `.` / `->` access the cursor sits right after, while
/// the member name is still being typed (`obj.` and `obj->`).
///
/// This is the one member position the AST cannot answer: the property/ivar
/// node does not exist until its name has been written. Message sends go through
/// [`SymbolIndex::send_receiver`] instead, which is exact.
pub fn access_receiver_at(text: &str, position: LspPosition) -> Option<String> {
    let offset = cst::source_map::SourceFile::lsp_to_offset(text, position)?;
    let bytes = text.as_bytes();
    let mut cursor = offset.min(bytes.len());
    if cursor >= 2 && &bytes[cursor - 2..cursor] == b"->" {
        cursor -= 2;
    } else if cursor >= 1 && bytes[cursor - 1] == b'.' {
        cursor -= 1;
    } else {
        return None;
    }
    let mut start = cursor;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    if start == cursor {
        return None;
    }
    let name = &text[start..cursor];
    is_identifier(name).then(|| name.to_string())
}

/// Identifier *start* byte.
fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objc_at_directives_are_left_to_the_textmate_grammar() {
        let source = "@interface Person\\n@property int age;\\n- (void)end;\\n@end\\n@implementation Person\\n@synthesize age = _age;\\n- (void)end {}\\n@end";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(source, "/tmp/directives.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(source.to_string()),
            "/tmp/directives.tuzo",
        );
        let encoded = index.semantic_tokens(source);
        let mut line = 0u32;
        let mut character = 0u32;
        for token in encoded.chunks_exact(5) {
            line += token[0];
            character = if token[0] == 0 {
                character + token[1]
            } else {
                token[1]
            };
            let start = source
                .split('\n')
                .take(line as usize)
                .map(|part| part.encode_utf16().count() + 1)
                .sum::<usize>()
                + character as usize;
            for directive in ["@property", "@end", "@implementation", "@synthesize"] {
                let mut search = 0;
                while let Some(relative) = source[search..].find(directive) {
                    let offset = search + relative;
                    let word_start = offset + 1;
                    if source[..word_start].encode_utf16().count() == start {
                        panic!("semantic token classified {directive}: {:?}", token);
                    }
                    search = word_start;
                }
            }
        }
    }

    #[test]
    fn autotype_method_return_positions_are_type_tokens() {
        let source = "@interface Counter : NPObject { int _value; }\n- (auto)value;\n@end\n@implementation Counter\n- (auto)value { return _value; }\n@end\nint main(void) { int autotype = 1; return autotype; }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(source, "/tmp/auto-color.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(source.to_string()),
            "/tmp/auto-color.tuzo",
        );
        let encoded = index.semantic_tokens(source);
        let mut line = 0u32;
        let mut character = 0u32;
        let mut typed_autotype = Vec::new();
        for token in encoded.chunks_exact(5) {
            line += token[0];
            character = if token[0] == 0 {
                character + token[1]
            } else {
                token[1]
            };
            let start = source
                .split('\n')
                .take(line as usize)
                .map(|part| part.encode_utf16().count() + 1)
                .sum::<usize>()
                + character as usize;
            if source.get(start..start + "auto".len()) == Some("auto") && token[3] == 2 {
                typed_autotype.push((line, token[3]));
            }
        }
        assert_eq!(typed_autotype.len(), 2, "{typed_autotype:?}");
        assert!(typed_autotype
            .iter()
            .all(|(_, token_type)| *token_type == 2));
    }

    /// `auto` colors as a type wherever the parser accepts it as one: an
    /// ivar default (line prefix empty), a file-level `static` field (prefix
    /// `static`), and a block-scope declaration. The same spelling as a
    /// declarator name (`int autotype`) stays an identifier.
    #[test]
    fn autotype_is_a_type_token_behind_declaration_specifiers() {
        let source = "@interface Counter : NPObject {\n\
                      \x20   auto _value = 41;\n\
                      }\n\
                      @end\n\
                      @implementation Counter\n\
                      static auto _bump = 1;\n\
                      static int autotype = 3;\n\
                      - (int)value { auto local = _value; return local + _bump + autotype; }\n\
                      @end\n\
                      int main(void) { return [[Counter alloc] value]; }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(source, "/tmp/auto-field-color.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(source.to_string()),
            "/tmp/auto-field-color.tuzo",
        );
        let encoded = index.semantic_tokens(source);
        let mut line = 0u32;
        let mut character = 0u32;
        let mut typed_lines = Vec::new();
        for token in encoded.chunks_exact(5) {
            line += token[0];
            character = if token[0] == 0 {
                character + token[1]
            } else {
                token[1]
            };
            let start = source
                .split('\n')
                .take(line as usize)
                .map(|part| part.encode_utf16().count() + 1)
                .sum::<usize>()
                + character as usize;
            if source.get(start..start + "auto".len()) == Some("auto") && token[3] == 2 {
                typed_lines.push(line);
            }
        }
        assert_eq!(typed_lines, vec![1, 5, 7], "{typed_lines:?}");
    }

    /// A buffer inherits the C surface of the tuzo files it imports: the
    /// umbrella's `#include` is a line the buffer never writes, and without it
    /// the header's names stay invisible to completion.
    #[test]
    fn an_imported_tuzo_file_brings_its_c_headers_in() {
        let dir = std::path::Path::new("/tmp/tuzo_lsp_unit/import_graph");
        std::fs::create_dir_all(dir).expect("temp dir");
        std::fs::write(
            dir.join("Ember.htu"),
            "@interface Ember\n- (int)warm;\n@end\n#include <stdint.h>\n",
        )
        .expect("header");
        let path = dir.join("main.tuzo");
        let src = "#import \"Ember.htu\"\n\nint main(void) {\n    Ember e = 0;\n    return 0;\n}\n";
        let mut options = crate::AnalysisOptions::default();
        options.search_dirs.push(dir.to_string_lossy().to_string());
        let analyzed = crate::analyze_for_editor(&path.to_string_lossy(), src, &options, &|_| None);
        assert!(
            analyzed
                .index
                .imported_c_headers
                .iter()
                .any(|header| header == "stdint.h"),
            "the import's own include is part of the surface: {:?}",
            analyzed.index.imported_c_headers
        );
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
    }

    /// `#import` is how a buffer spells a C header too — tuzoc hands a `.h`
    /// target to the C compiler, so `#import <stdio.h>` compiles and calls
    /// `printf`. The same word spells tuzo's own imports, and those must stay
    /// out of the C surface: a `.htu`/`.tuzo` target is inlined by the
    /// preprocessor, not compiled.
    #[test]
    fn c_headers_in_reads_both_directives_but_leaves_tuzo_imports_alone() {
        let text = "\
#include <stdio.h>
#import <stdlib.h>
#import <Foundation/Foundation.tuzo>
#import \"NPString.htu\"
#include \"tuzo/runtime.h\"
";
        assert_eq!(
            SymbolIndex::c_headers_in(text),
            vec!["stdio.h", "stdlib.h", "tuzo/runtime.h"]
        );
    }

    /// The class's method count as the AST carries it, and the member labels the
    /// index kept, for one source text.
    fn class_methods_of(src: &str, class: &str) -> (Vec<usize>, Vec<String>) {
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/members.tuzo");
        let ast = analysis.ast.as_ref().expect("ast");
        let declared: Vec<usize> = ast
            .decls
            .iter()
            .filter_map(|decl| match &decl.data {
                AstDeclData::Class { methods, .. } => Some(methods.len()),
                _ => None,
            })
            .collect();
        let index = SymbolIndex::build(
            ast,
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/members.tuzo",
        );
        let indexed = index
            .classes
            .get(class)
            .map(|info| info.members.iter().map(|m| m.label.clone()).collect())
            .unwrap_or_default();
        (declared, indexed)
    }

    /// Every method a class declares reaches the member table.
    ///
    /// The table is what a receiver's completion list is built from, and the
    /// AST's class node carries the methods as a plain `Vec` — so a name missing
    /// here is a name the editor can never offer.
    #[test]
    fn every_method_of_a_class_reaches_the_member_table() {
        let shapes = [
            (
                "no superclass, no params",
                "@interface C1\n- (void)alpha;\n- (void)beta;\n- (void)gamma;\n@end\n\nint main(void) {\n    C1 r = 0;\n    return 0;\n}\n",
                "C1",
            ),
            (
                "unresolved superclass, one param each",
                "@interface C1 : NPObject\n- (void)alpha:(id)o;\n- (void)beta:(id)o;\n- (void)gamma:(id)o;\n@end\n\nint main(void) {\n    C1 r = 0;\n    return 0;\n}\n",
                "C1",
            ),
            (
                "with a send and an @\"…\" literal, as the editor probe wrote it",
                "@interface Adder : NPObject\n- (void)addObject:(id)o;\n- (void)addAll:(id)o;\n- (void)bump:(id)o;\n@end\n\nint main(void) {\n    Adder arr = 0;\n    [arr addObject:@\"one\"];\n    return 0;\n}\n",
                "Adder",
            ),
        ];
        for (tag, src, class) in shapes {
            let (declared, indexed) = class_methods_of(src, class);
            assert_eq!(
                declared,
                vec![3],
                "{tag}: the AST's class node lost methods"
            );
            assert_eq!(
                indexed.len(),
                3,
                "{tag}: the member table lost methods the AST carries: {indexed:?}"
            );
        }
    }

    #[test]
    fn a_postfix_operator_keeps_its_hint_after_the_whole_expression() {
        // `i++` is a glued pair like `*p`, so the hint goes AFTER it — never
        // between `i` and `++` (`i« -> int»++`). That trailing anchor is what
        // every tool shipping expression type hints does: gopls uses
        // `Position: e.End()`, rust-analyzer moved its hints from before the
        // item to after it. A prefix operator's operand stays unlabelled
        // entirely (`-i`, `!i`, `*p`, `++i`), which is why only the lines below
        // carry a hint.
        let src = "\
int f(int *p, int i, int j) {
    i++;
    ++i;
    j = i + j;
    int v = *p;
    v = -i;
    return v;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints: Vec<(u32, u32, String)> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.kind == Some(1))
            .map(|h| (h.position.line, h.position.character, h.label))
            .collect();
        assert_eq!(
            hints,
            vec![
                (1, 7, " -> int".to_string()),  // `i++` — after the `++`
                (3, 5, " -> int".to_string()),  // `j =`
                (3, 9, " -> int".to_string()),  // `i` in `i + j`
                (3, 13, " -> int".to_string()), // `j` in `i + j`
                (5, 5, " -> int".to_string()),  // `v =` (`-i` stays unlabelled)
                (6, 12, " -> int".to_string()), // `return v;`
            ],
            "{hints:?}"
        );
    }

    #[test]
    fn an_ivar_declaration_carries_no_hint_but_an_argument_use_does() {
        // The ivar's declaration already spells `int _value`, so it gets no
        // hint; the USE of the parameter `v` is what is worth labelling
        // (`_value = v;` reads `_value = v -> int;`). `_value` itself — the
        // declaration and both uses — stays unlabelled.
        let src = "\
@interface Holder : NPObject {
    int _value;
}
@end
@implementation Holder
- (void)setV:(int)v {
    _value = v;
    _value = _value + v;
}
@end
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let labels: Vec<String> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.kind == Some(1))
            .map(|h| h.label)
            .collect();
        assert_eq!(labels, vec![" -> int", " -> int"], "{labels:?}");
    }

    #[test]
    fn debug_calls() {
        let src = "\
int helper(int value, int other) { return helper(1, 2); }
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        println!(
            "diagnostics: {:?}",
            analysis
                .diagnostics
                .iter()
                .map(|d| &d.message)
                .collect::<Vec<_>>()
        );
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        println!("calls: {:?}", index.calls);
        println!("functions: {:?}", index.functions);
    }

    /// Parameter hints only (kind 2). The type hints (kind 1) are exercised by
    /// their own tests; these cases are about argument labeling.
    fn parameter_hints(hints: Vec<InlayHint>) -> Vec<InlayHint> {
        hints.into_iter().filter(|h| h.kind == Some(2)).collect()
    }

    #[test]
    fn variable_uses_carry_their_declared_type() {
        // At every *use* of a variable — never its own declaration — the type
        // is shown: `a = 8;` reads `a: int = 8;`, `i != 2345` reads
        // `i: long != 2345`.
        let src = "\
int f(void) {
    int a = 1;
    long i = 2;
    a = 8;
    if (i != 2345) { return a; }
    return 0;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints: Vec<InlayHint> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.kind == Some(1))
            .collect();
        let labels: Vec<&str> = hints.iter().map(|h| h.label.as_str()).collect();
        // The three uses only: the `int a` / `long i` declarations are not
        // uses, and the signature spells its own types (no declaration-site
        // hints).
        assert_eq!(labels, vec![" -> int", " -> long", " -> int"], "{hints:?}");
    }

    #[test]
    fn auto_type_variables_show_their_inferred_type() {
        // `__auto_type` (GNU C; the shape the EH desugar emits for its hoisted
        // `__tuzo_eh_tmp_N`) declares no type — the initializer decides. Both
        // the definition and every use must show the inferred type, never the
        // `__auto_type` marker.
        let src = "\
int f(void) {
    __auto_type x = 5;
    return x + 1;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints: Vec<InlayHint> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.kind == Some(1))
            .collect();
        let labels: Vec<&str> = hints.iter().map(|h| h.label.as_str()).collect();
        // The `__auto_type` definition and the use — both inferred as `int`,
        // never the `__auto_type` marker. (The definition IS a declaration, but
        // the type is not spelled there at all, so the hint is the only way to
        // see it.)
        assert_eq!(labels, vec![" -> int", " -> int"], "{hints:?}");
    }

    #[test]
    fn signature_declarations_carry_no_type_hints() {
        // A declaration spells its own type, so repeating it after the name
        // (`int a` reading `a -> int`) or after the parameter list
        // (`(int a) -> int`) is noise — the same choice clangd's inlay hints
        // make. Only USE sites get a hint.
        let src = "int add(int a, int b) { return 0; }\n";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints: Vec<InlayHint> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.kind == Some(1))
            .collect();
        assert!(hints.is_empty(), "{hints:?}");
    }

    #[test]
    fn positional_initializers_show_their_designators() {
        // A positional initializer spells no member names: an array reads
        // `{[0]=1, [1]=2}`, a struct `{.x=1, .y=2}` — the `[i]=` / `.field=`
        // parts are gray, non-editable hints.
        let src = "\
struct Point { int x; int y; };
int use(void) {
    int a[3] = {1, 2, 3};
    struct Point p = {4, 5};
    return a[0] + p.x;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let labels: Vec<String> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .map(|h| h.label)
            .filter(|l| l.ends_with('='))
            .collect();
        assert_eq!(
            labels,
            vec!["[0]=", "[1]=", "[2]=", ".x=", ".y="],
            "{labels:?}"
        );
    }

    #[test]
    fn multidimensional_initializers_follow_subobject_boundaries() {
        let src = "int f(void) {\n    int a[2][4] = {10, 11,\n        12, 13, 20};\n    int b[2][3] = {{1}, 2, 3};\n    int c[2][3] = {[0] = {1}, 2};\n    return a[1][0] + b[1][0] + c[1][0];\n}\n";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints: Vec<_> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .filter(|h| h.label.ends_with('='))
            .collect();
        assert_eq!(
            hints.iter().map(|h| h.label.as_str()).collect::<Vec<_>>(),
            [
                "[0][0]=", "[0][1]=", "[0][2]=", "[0][3]=", "[1][0]=", "[0][0]=", "[1][0]=",
                "[1][1]=", "[1][0]="
            ]
        );
        assert_eq!(
            (hints[4].position.line, hints[4].position.character),
            (2, 16)
        );
    }

    #[test]
    fn an_explicit_designator_is_not_repeated_by_a_hint() {
        // `.x = 1` already names its member in the source, so a hint there would
        // duplicate it — that element gets NOTHING. The positional element after
        // it still does, labelled by where C actually puts it (the member after
        // the last designator, wrapping for a struct), not by its index in the
        // list.
        let src = "\
struct FsPoint { int x; int y; };
int use(void) {
    struct FsPoint p1 = { .x = 1, 7 };
    struct FsPoint p2 = { .y = 1, 7 };
    return 0;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let labels: Vec<String> = index
            .inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all())
            .into_iter()
            .map(|h| h.label)
            .filter(|l| l.ends_with('='))
            .collect();
        // p1: `.x` is spelled, so only the trailing `7` is hinted — as `.y`.
        // p2: `.y` is spelled, and C wraps the next positional element back to
        // `x`.
        assert_eq!(labels, vec![".y=", ".x="], "{labels:?}");
    }

    #[test]
    fn parameter_inlays_label_the_arguments_of_a_known_call() {
        let src = "int add(int a, int b) { return a + b; } int use_it() { return add(1, 2); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        assert_eq!(hints.len(), 2, "{hints:?}");
        assert_eq!(hints[0].position, at(src, "add(1", 4));
        assert_eq!(hints[0].label, "a:");
        assert_eq!(hints[1].position, at(src, "2);", 0));
        assert_eq!(hints[1].label, "b:");
    }

    #[test]
    fn message_sends_contribute_no_parameter_inlays() {
        // The send's arguments sit under their own selector, which already
        // names them: only the free call in the same document is hinted.
        let src = "\
@interface Thing : tuzo_root
@end
@implementation Thing
- (int)take:(int)one other:(int)two { return one + two; }
@end
int add(int a, int b) { return a + b; }
int main() {
    Thing thing;
    [thing take:1 other:2];
    return add(1, 2);
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        // Multi-line document, so the line is computed, not assumed.
        let pos_of = |needle: &str, inside: usize| -> LspPosition {
            let offset = src.find(needle).expect("needle") + inside;
            let before = &src[..offset];
            let line = before.matches('\n').count() as u32;
            let column = (offset - before.rfind('\n').map_or(0, |i| i + 1)) as u32;
            LspPosition {
                line,
                character: column,
            }
        };
        assert_eq!(hints.len(), 2, "{hints:?}");
        assert_eq!(hints[0].position, pos_of("add(1", 4));
        assert_eq!(hints[0].label, "a:");
        assert_eq!(hints[1].position, pos_of("2);", 0));
        assert_eq!(hints[1].label, "b:");
    }

    #[test]
    fn unknown_calls_and_unnamed_parameters_get_no_inlays() {
        // A call no declaration describes gets no hint at all — the index
        // would rather miss than label an argument with a guess. The named
        // call in the same document proves the pipeline ran.
        let src = "int known(int x) { return x; } int main() { return known(1) + mystery(3, 4); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].position, at(src, "known(1)", 6));
        assert_eq!(hints[0].label, "x:");

        // An unnamed parameter has no name to show, so its argument stays
        // bare (the named call proves the pipeline ran again).
        let src = "int sub(int, int) { return 0; } int known(int x) { return x; } int main() { return sub(1, 2) + known(3); }";
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].position, at(src, "known(3)", 6));
        assert_eq!(hints[0].label, "x:");
    }

    #[test]
    fn typed_variadic_signatures_show_the_named_tail_without_a_selector_part() {
        let src = "int sum(int values...) { return 0; } @interface Summer : NPObject - (int)sum:(int)values...; @end int main() { Summer s; int a = sum(1, 2); int b = [s sum:1, 2]; return a + b; }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/typed-tail.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/typed-tail.tuzo",
        );
        assert_eq!(index.functions["sum"].label, "int sum(int values...)");
        let method_call = src.find("[s sum:").expect("method call");
        let method_position = LspPosition {
            line: 0,
            character: (method_call + "[s sum:1, ".len()) as u32,
        };
        let method = index
            .signature_help(method_position)
            .expect("method signature help");
        assert_eq!(method.signatures[0].label, "- (int)sum:(int)values...");
        assert_eq!(method.active_parameter, 0);
    }

    #[test]
    fn comma_typed_tail_signature_preserves_the_separator() {
        let src = "@interface Printer : NPObject - (int)print:(int)first, (int)values...; @end int main() { Printer p; return [p print:1, 2, 3]; }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/comma-tail.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/comma-tail.tuzo",
        );
        let method = index
            .signature_help(LspPosition {
                line: 0,
                character: (src.find("[p print:").unwrap() + "[p print:1, 2, ".len()) as u32,
            })
            .expect("method signature help");
        assert_eq!(
            method.signatures[0].label,
            "- (int)print:(int)first, (int)values..."
        );
        assert_eq!(method.active_parameter, 1);
    }

    #[test]
    fn variadic_calls_hint_only_the_named_parameters() {
        let src = "int logv(const char *fmt, ...) { return 0; } int main() { return logv(\"%d\", 1, 2); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].position, at(src, "logv(\"", 5));
        assert_eq!(hints[0].label, "fmt:");
    }

    /// The chain base stays hint-free (that was #11's fix), but the member
    /// access itself must still say what it is — once, after the *outermost*
    /// ring (clangd's place). The host aggregate is a `typedef struct { … } T;`
    /// whose layout the plain collector does not key, so this also pins the
    /// synthesized entry.
    #[test]
    fn member_access_hints_land_after_the_whole_chain() {
        let src = "\
typedef struct { int hi; int lo; } np_u128;
typedef struct { np_u128 full; } Holder;
int main() {
    np_u128 r;
    r.hi = 1;
    Holder h;
    h.full.hi = 2;
    return r.lo + h.full.lo;
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/member.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/member.tuzo",
        );
        let hints = index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all());
        let pos_of = |needle: &str, inside: usize| -> LspPosition {
            let offset = src.find(needle).expect("needle") + inside;
            let before = &src[..offset];
            let line = before.matches('\n').count() as u32;
            let column = (offset - before.rfind('\n').map_or(0, |i| i + 1)) as u32;
            LspPosition {
                line,
                character: column,
            }
        };
        let labels_at = |needle: &str| -> Vec<&str> {
            let position = pos_of(needle, needle.len());
            hints
                .iter()
                .filter(|h| h.position == position)
                .map(|h| h.label.as_str())
                .collect()
        };
        // One hint per statement, sitting past the whole member expression.
        assert_eq!(labels_at("r.hi"), vec![" -> int"], "{hints:?}");
        assert_eq!(labels_at("h.full.hi"), vec![" -> int"], "{hints:?}");
        assert_eq!(labels_at("h.full.lo"), vec![" -> int"], "{hints:?}");
        // Inner rings stay silent: a hint between `h` and `.full`, or between
        // `h.full` and `.hi`, would split the chain.
        assert!(
            hints
                .iter()
                .all(|h| h.label != " -> np_u128" && h.label != " -> Holder"),
            "{hints:?}"
        );

        // The hover surface for a *use*: the declaration is on another line, so
        // `field_at` cannot answer — the member walk recorded the host and type.
        let use_hi = index
            .member_use_at("hi", pos_of("h.full.hi", 7))
            .expect("outermost ring resolves");
        assert_eq!(use_hi.struct_name, "np_u128");
        assert_eq!(use_hi.type_spelling, "int");
        let use_full = index
            .member_use_at("full", pos_of("h.full.hi", 3))
            .expect("inner ring resolves too");
        assert_eq!(use_full.struct_name, "Holder");

        // The typedef'd aggregate's own fields answer at their declaration.
        let declared = index
            .field_at("lo", pos_of("int lo", 4))
            .expect("typedef field declaration");
        assert_eq!(declared.struct_name, "np_u128");
    }

    #[test]
    fn external_c_functions_hint_through_the_header_table() {
        // Note: a string-literal argument gets no hint today — the AST gives
        // it a synthetic span, so it is absent from the call's argument list.
        // That is a miss, and misses are acceptable; int literals keep theirs.
        let src = "int main() { return ext(1, 2); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let table =
            crate::cheader::CSignatures::with_function("ext", vec!["int x".into(), "int y".into()]);
        let hints = parameter_hints(index.inlay_hints(&table));
        assert_eq!(hints.len(), 2, "{hints:?}");
        assert_eq!(hints[0].position, at(src, "ext(1", 4));
        assert_eq!(hints[0].label, "x:");
        assert_eq!(hints[1].position, at(src, "2);", 0));
        assert_eq!(hints[1].label, "y:");
    }

    #[test]
    fn an_unnamed_c_parameter_gets_no_label() {
        // `const char * __restrict` names no parameter — that is how the SDK
        // declares the C library (`int printf(const char * __restrict, ...)`).
        // The label is a NAME, so a declaration that has none gets none: a type
        // standing where a name goes would misrepresent the hint.
        let src = "int main() { return attr(1); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let table = crate::cheader::CSignatures::with_function(
            "attr",
            vec!["const char * __restrict".into(), "int".into()],
        );
        let hints = parameter_hints(index.inlay_hints(&table));
        assert!(hints.is_empty(), "{hints:?}");
    }

    #[test]
    fn a_format_parameter_takes_the_name_the_standard_gives_it() {
        // macOS declares `printf` with no parameter names at all, so the
        // declared name is empty. The format families get the name the standard
        // gives the format parameter; the variadic tail after it still gets
        // nothing.
        let src = "int main() { return printf(\"hi\"); }";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let table = crate::cheader::CSignatures::with_function(
            "printf",
            vec!["const char * __restrict".into(), "...".into()],
        );
        let hints = parameter_hints(index.inlay_hints(&table));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].label, "format:");
        assert_eq!(hints[0].position, at(src, "printf(", 7));
    }

    #[test]
    fn a_declarator_that_hugs_the_star_keeps_its_name() {
        // The runtime headers spell pointers with the star hugging the name
        // (`NPObject *obj`), so the last whitespace-separated word is `*obj`.
        // The star belongs to the type; the identifier after it is the name.
        assert_eq!(parameter_name("int value").as_deref(), Some("value"));
        assert_eq!(parameter_name("NPObject *obj").as_deref(), Some("obj"));
        assert_eq!(parameter_name("char *fmt").as_deref(), Some("fmt"));
        assert_eq!(parameter_name("const char *cstr").as_deref(), Some("cstr"));
        assert_eq!(parameter_name("char **argv").as_deref(), Some("argv"));
        // An unnamed pointer or a qualifier-only tail still yields nothing.
        assert_eq!(parameter_name("char *"), None);
        assert_eq!(parameter_name("const char *restrict"), None);
        assert_eq!(parameter_name("char *const"), None);
        // The star may hug the qualifier (`const char *restrict`,
        // `const char *__restrict`), and the SDK puts an all-caps punctuation
        // macro where a name could (`sprintf(char * __restrict
        // _LIBC_UNSAFE_INDEXABLE, ...)`). All of it is declaration dressing,
        // never a name to label an argument with.
        assert_eq!(parameter_name("char *restrict"), None);
        assert_eq!(parameter_name("const char *__restrict"), None);
        assert_eq!(
            parameter_name("char * __restrict _LIBC_UNSAFE_INDEXABLE"),
            None
        );
    }

    #[test]
    fn designators_and_compound_literals_contribute_no_inlays() {
        // A compound literal and a designated initializer are not calls, so the
        // only hint in the document labels the free call's argument — a
        // designator field (`.location`) must never be read as a parameter.
        let src = "\
typedef struct NPRange { int location; int length; } NPRange;
int known(int x) { return x; }
int use(void) {
    NPRange r = (NPRange){ .location = 3, .length = 9 };
    return known(r.location);
}
";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/y.tuzo");
        let index = SymbolIndex::build(
            analysis.ast.as_ref().expect("ast"),
            &analysis.source_map,
            &|_| Some(src.to_string()),
            "/tmp/y.tuzo",
        );
        let hints = parameter_hints(index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all()));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].label, "x:");
    }

    #[test]
    fn method_visibility_is_consistent_across_lsp_surfaces() {
        let src = r#"@interface Base : tuzo_root
@private
- (int)secret:(int)value;
@protected
- (int)guarded:(int)value;
@public
- (int)open:(int)value;
@end

@interface Child : Base
@end

@interface Other : tuzo_root
@end

@implementation Base
- (int)secret:(int)value { return [self secret:value]; }
- (int)guarded:(int)value { return value; }
- (int)open:(int)value { return value; }
@end

@implementation Child
- (int)run:(Base)base {
    [self secret:1];
    [self guarded:1];
    return [base secret:1];
}
@end

@implementation Other
- (int)run:(Base)base {
    [base secret:1];
    return [base guarded:1];
}
@end

int main(void) {
    Base base;
    [base secret:1];
    [base guarded:1];
    return [base open:1];
}
"#;
        let path = "/tmp/method-visibility-lsp.tuzo";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, path);
        let ast = analysis.ast.as_ref().expect("visibility probe parses");
        let index = SymbolIndex::build(ast, &analysis.source_map, &|_| Some(src.to_string()), path);

        let position = |needle: &str| {
            let offset = src.find(needle).expect("visibility probe needle");
            let line = src[..offset].matches('\n').count() as u32;
            let start = src[..offset].rfind('\n').map_or(0, |at| at + 1);
            LspPosition { line, character: (offset - start) as u32 }
        };
        let last_position = |needle: &str| {
            let offset = src.rfind(needle).expect("visibility probe needle");
            let line = src[..offset].matches('\n').count() as u32;
            let start = src[..offset].rfind('\n').map_or(0, |at| at + 1);
            LspPosition { line, character: (offset - start) as u32 }
        };
        let labels = |needle: &str| {
            let pos = position(needle);
            let receiver = index.receiver_class("self", pos).expect("self receiver");
            index
                .receiver_completion(&receiver, "", pos)
                .into_iter()
                .map(|item| item.label)
                .collect::<Vec<_>>()
        };

        // The declaring class may use its private method; a subclass may use
        // protected methods but not private methods.
        let base_labels = labels("[self secret:value]");
        assert!(base_labels.contains(&"secret:".to_string()), "{base_labels:?}");
        let child_labels = {
            let pos = last_position("[self secret:1];");
            let receiver = index.receiver_class("self", pos).expect("child self receiver");
            index
                .receiver_completion(&receiver, "", pos)
                .into_iter()
                .map(|item| item.label)
                .collect::<Vec<_>>()
        };
        assert!(child_labels.contains(&"guarded:".to_string()), "{child_labels:?}");
        assert!(!child_labels.contains(&"secret:".to_string()), "{child_labels:?}");

        // Free code and an unrelated class see neither protected nor private
        // methods, while public methods remain available.
        let free_pos = last_position("[base secret:1];");
        let free_receiver = index.receiver_class("base", free_pos).expect("free receiver");
        let free_labels = index
            .receiver_completion(&free_receiver, "", free_pos)
            .into_iter()
            .map(|item| item.label)
            .collect::<Vec<_>>();
        assert_eq!(free_labels, vec!["open:"], "{free_labels:?}");

        let inaccessible = index
            .signature_help(position("[base secret:1];") )
            .is_none();
        assert!(inaccessible, "private signature help must be hidden");

        // Definition remains available even when the call is inaccessible, and
        // hover exposes the declaration's access level.
        let secret_use = {
            let start = position("[base secret:1];");
            LspPosition { line: start.line, character: start.character + 6 }
        };
        let definition = index.definitions_at(src, secret_use);
        assert!(!definition.is_empty(), "definition must remain available");
        assert!(definition.iter().any(|location| location.name == "secret:"));
        assert_eq!(
            index.method_access_at(secret_use),
            Some(cst::MethodAccess::Private)
        );

        let visibility_errors: Vec<_> = analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("cannot call"))
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        assert!(
            visibility_errors.iter().any(|message| message.contains("private method")),
            "missing private visibility diagnostic: {visibility_errors:?}"
        );
        assert!(
            visibility_errors.iter().any(|message| message.contains("protected method")),
            "missing protected visibility diagnostic: {visibility_errors:?}"
        );
    }

    #[test]
    fn module_member_visibility_uses_the_analyzed_package() {
        let dir = std::env::temp_dir().join(format!("tuzo-lsp-member-access-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("module.tuzomodmap"),
            "package Acme { module Components { header \"Components.htu\" } module Client { source \"client.tuzo\" } } package Other { module Client { source \"other-client.tuzo\" } }",
        ).unwrap();
        std::fs::write(dir.join("Components.htu"), r#"@interface Widget : tuzo_root {
@internal
    int hidden;
@public
    int shown;
}
@internal
- (int)local:(int)n;
+ (int)localClass:(int)n;
@package
- (int)shared:(int)n with:(int)m;
+ (int)sharedClass:(int)n;
@end
"#).unwrap();
        for (path, _source, allowed) in [
            (dir.join("client.tuzo"), "Acme", true),
            (dir.join("other-client.tuzo"), "Other", false),
        ] {
            let document = path.to_str().unwrap();
            let src = "@import Acme.Components;\nint use(Widget widget) {\n    [widget shared:1 with:2];\n    [Widget sharedClass:1];\n    return 0;\n}\n";
            std::fs::write(&path, src).unwrap();
            let analysis = tuzoc::pipeline::Pipeline::new().analyze_document(src, document);
            let index = SymbolIndex::build(
                analysis.ast.as_ref().unwrap(),
                &analysis.source_map,
                &|path| {
                    if path == document { Some(src.to_string()) } else { std::fs::read_to_string(path).ok() }
                },
                document,
            );
            for (line, name, shared, local) in [
                (3, "widget", "shared:with:", "local:"),
                (4, "Widget", "sharedClass:", "localClass:"),
            ] {
                let position = LspPosition { line, character: 20 };
                let receiver = index.receiver_class(name, position).unwrap();
                let members = index.receiver_completion(&receiver, "", position);
                assert_eq!(members.iter().any(|item| item.label == shared), allowed, "{members:?}");
                assert!(!members.iter().any(|item| item.label == local), "{members:?}");
                if name == "widget" {
                    assert!(members.iter().any(|item| item.label == "shown"), "{members:?}");
                    assert!(!members.iter().any(|item| item.label == "hidden"), "{members:?}");
                }
            }
            assert_eq!(analysis.diagnostics.iter().filter(|diag| diag.message.contains("@package method")).count(), if allowed { 0 } else { 2 });
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn protected_method_is_allowed_from_a_subclass_but_private_is_not() {
        let src = "@interface Base : tuzo_root @private - (void)secret; @protected - (void)guarded; @end @interface Child : Base @end @implementation Child - (void)run { [self secret]; [self guarded]; } @end";
        let mut pipeline = tuzoc::pipeline::Pipeline::new();
        let analysis = pipeline.analyze_document(src, "/tmp/method-visibility-subclass.tuzo");
        let messages: Vec<_> = analysis
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .filter(|message| message.contains("cannot call"))
            .collect();
        assert!(messages.iter().any(|message| message.contains("private method")), "{messages:?}");
        assert!(!messages.iter().any(|message| message.contains("protected method")), "{messages:?}");
    }

    fn at(text: &str, needle: &str, inside: usize) -> LspPosition {
        let column = text.find(needle).expect("needle") + inside;
        LspPosition {
            line: 0,
            character: column as u32,
        }
    }

    fn symbol(text: &str, needle: &str, inside: usize) -> Option<String> {
        symbol_at(text, at(text, needle, inside))
    }

    #[test]
    fn plain_identifiers_resolve_to_themselves() {
        let text = "NPString s = NPStringCreate(@\"hi\");";
        assert_eq!(symbol(text, "NPString ", 0).as_deref(), Some("NPString"));
        // Cursor one past the last character still belongs to the word.
        assert_eq!(symbol(text, "NPString ", 8).as_deref(), Some("NPString"));
        assert_eq!(symbol(text, "s =", 0).as_deref(), Some("s"));
        assert_eq!(
            symbol(text, "NPStringCreate", 3).as_deref(),
            Some("NPStringCreate")
        );
    }

    #[test]
    fn keyword_selector_is_one_symbol_from_every_part() {
        let text = "[dict setObject:value atIndex:0];";
        for (needle, inside) in [
            ("setObject", 0),
            ("setObject", 4),
            ("atIndex", 2),
            ("atIndex", 6),
        ] {
            assert_eq!(
                symbol(text, needle, inside).as_deref(),
                Some("setObject:atIndex:"),
                "cursor inside {needle}"
            );
        }
        // The receiver and the arguments are not the selector.
        assert_eq!(symbol(text, "dict setObject", 0).as_deref(), Some("dict"));
        assert_eq!(symbol(text, "value atIndex", 0).as_deref(), Some("value"));
    }

    #[test]
    fn colon_less_send_uses_its_last_identifier() {
        let text = "[str UTF8String];";
        assert_eq!(symbol(text, "UTF8String", 0).as_deref(), Some("UTF8String"));
        // The receiver is not promoted to a selector.
        assert_eq!(symbol(text, "str UTF8String", 0).as_deref(), Some("str"));
        // A nested receiver: the outer send's selector is still the last run.
        let text = "[[a b] describe];";
        assert_eq!(symbol(text, "describe", 0).as_deref(), Some("describe"));
        assert_eq!(symbol(text, "a b]", 0).as_deref(), Some("a"));
        // An argument that is itself a send resolves inside that inner send.
        let text = "[outer foo:[inner bar:baz]];";
        assert_eq!(symbol(text, "foo:", 0).as_deref(), Some("foo:"));
        assert_eq!(symbol(text, "inner bar", 6).as_deref(), Some("bar:"));
        assert_eq!(symbol(text, "baz", 0).as_deref(), Some("baz"));
    }

    #[test]
    fn literals_and_punctuation_have_no_symbol() {
        assert_eq!(symbol("return (x + 1);", "+ 1", 0), None);
        assert_eq!(symbol("int y = a ? b : c;", "b :", 0).as_deref(), Some("b"));
        assert_eq!(symbol("int y = a ? b : c;", "c;", 0).as_deref(), Some("c"));
        // A bracket inside a string literal must not confuse the scan.
        let text = "[log write:@\"] not a send\"];";
        assert_eq!(symbol(text, "write:", 0).as_deref(), Some("write:"));
        assert_eq!(
            symbol_at(
                text,
                LspPosition {
                    line: 99,
                    character: 0
                }
            ),
            None
        );
    }

    #[test]
    fn utf16_columns_are_understood() {
        // `@"中文"` is five UTF-16 units (`@`, `"`, 中, 文, `"`), so `NPString`
        // starts at unit 6.
        let text = "@\"中文\" NPString s;";
        assert_eq!(
            symbol_at(
                text,
                LspPosition {
                    line: 0,
                    character: 6
                }
            )
            .as_deref(),
            Some("NPString")
        );
    }

    #[test]
    fn a_qualified_name_is_one_symbol_from_every_segment() {
        let text = "Game::Entities::Player p;";
        // A segment is not a name on its own: wherever the cursor sits in the
        // chain, the name is the whole qualified one.
        for inside in [0, 4, 13, 16, 22] {
            assert_eq!(
                symbol(text, "Game::Entities::Player", inside).as_deref(),
                Some("Game::Entities::Player"),
                "cursor {inside} bytes into the name"
            );
        }
        // The first colon after a segment belongs to it (the cursor one past
        // the end of a word is on that word); the second colon belongs to
        // nobody, exactly as in clangd.
        assert_eq!(
            symbol(text, "Game::", 4).as_deref(),
            Some("Game::Entities::Player")
        );
        assert_eq!(symbol_at(text, at(text, "Game::", 5)), None);
    }

    #[test]
    fn the_segment_under_the_cursor_is_where_the_name_stops() {
        let text = "Game::Entities::Player p;";
        let name = qualified_at(text, at(text, "Game::Entities::Player", 16)).expect("a name");
        assert_eq!(name.text, "Game::Entities::Player");
        // The cursor is on `Player` (16 bytes in), so the name *it* spells ends
        // after `Player` — the whole chain.
        assert_eq!(name.prefix(), "Game::Entities::Player");
        assert!(name.on_name);

        let name = qualified_at(text, at(text, "Game::Entities::Player", 6)).expect("a name");
        // On `Entities` the segment's own name stops after `Entities`.
        assert_eq!(name.prefix(), "Game::Entities");
    }

    #[test]
    fn the_prefix_is_what_was_typed_not_the_word_after_the_caret() {
        // Editing a send that is already written: the caret sits on the `a` of
        // `addObject:`. Nothing has been typed there, so there is no prefix — the
        // list must not be filtered by the old selector, which is the text the
        // user is about to replace.
        let text = "    [arr addObject:@\"one\"];\n";
        assert_eq!(typed_name_at(text, at(text, "[arr ", 5)).as_deref(), None);
        // One keystroke in: `a` is what has been typed, not `addObject`.
        assert_eq!(
            typed_name_at(text, at(text, "[arr a", 6)).as_deref(),
            Some("a")
        );
        // And the whole word once the caret is at its end, where an editor puts
        // it while typing.
        assert_eq!(
            typed_name_at(text, at(text, "[arr addObject", 14)).as_deref(),
            Some("addObject")
        );
    }

    #[test]
    fn a_trailing_separator_is_a_prefix_to_complete_not_a_name() {
        let text = "    Game::";
        // Nothing typed after the separator: no name to hover or jump to...
        assert_eq!(symbol_at(text, at(text, "Game::", 6)), None);
        // ...but the separator is what the user has typed, so completion
        // filters by it.
        assert_eq!(
            typed_name_at(text, at(text, "Game::", 6)).as_deref(),
            Some("Game::")
        );
        // A single colon is a keyword colon, not a qualifier.
        let call = "[recv setObject:|";
        assert_eq!(typed_name_at(call, at(call, "setObject:", 10)), None);
    }

    #[test]
    fn a_separator_at_the_end_of_a_line_is_still_a_prefix() {
        // Mid-keystroke: the right-hand side of `A::` is not written yet, and
        // the line ends there. The scan stops at the newline, so the name is the
        // part that exists — a prefix to complete, not a name to answer for.
        let text = "int pending() {\n    A::\n}\n";
        let end_of_line = LspPosition {
            line: 1,
            character: 7,
        };
        assert_eq!(typed_name_at(text, end_of_line).as_deref(), Some("A::"));
        assert_eq!(symbol_at(text, end_of_line), None);
    }

    #[test]
    fn blanks_around_a_separator_do_not_change_the_name() {
        let text = "Game :: Entities :: Player p;";
        assert_eq!(
            symbol(text, "Player", 0).as_deref(),
            Some("Game::Entities::Player"),
            "the name looks up the way the index keys it"
        );
        let name = qualified_at(text, at(text, "Player", 0)).expect("a name");
        assert_eq!(name.prefix(), "Game::Entities::Player");
        // A newline ends the scan: a chain is not written across lines.
        let text = "Game::\nPlayer p;";
        assert_eq!(
            symbol_at(
                text,
                LspPosition {
                    line: 1,
                    character: 0
                }
            )
            .as_deref(),
            Some("Player")
        );
    }
}

#[cfg(test)]
mod inlay_anchors {
    use super::*;
    use tuzoc::pipeline::Pipeline;

    /// The user's screenshot, reproduced end to end: hints inserted
    /// mid-identifier in signatures (`np_u12⟨ -> T⟩8`) and mid-member-chain
    /// (`r⟨ -> T⟩.hi`) once `#import` expansion shifted the AST's flattened
    /// line numbers off the document's own. Anchoring must search the
    /// document's line (after projection) and never split a token or a chain.
    #[test]
    fn hints_never_split_a_token_or_a_member_chain() {
        let real_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../include/Foundation/NPDecimalNumber.tuzo"
        );
        let real_path = std::fs::canonicalize(real_path).expect("canonicalize");
        let real_path = real_path.to_str().expect("utf8 path");
        let src = std::fs::read_to_string(real_path).expect("read NPDecimalNumber.tuzo");
        let mut pipeline = Pipeline::new();
        // Mirror the editor: compile_flags.txt gives `-I include` from the
        // workspace root — absolute so the test is cwd-independent.
        pipeline.search_dirs =
            vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../../include").to_string()];
        let analysis = pipeline.analyze_document(&src, real_path);
        let ast = analysis.ast.as_ref().expect("imports resolve to an AST");
        let index = SymbolIndex::build(
            ast,
            &analysis.source_map,
            // Faithful to the server: the document's own text for its own
            // path, disk for imported headers.
            &|p: &str| {
                if p == real_path {
                    Some(src.clone())
                } else {
                    std::fs::read_to_string(p).ok()
                }
            },
            real_path,
        );
        let hints = index.inlay_hints_with_options(&crate::cheader::CSignatures::default(), InlayHintOptions::all());
        assert!(
            hints.len() > 500,
            "the real file yields a full hint set, got {}",
            hints.len()
        );

        let offsets = line_offsets(&src);
        // The member accesses in the real file resolve through the synthesized
        // `np_u128` layout: a hint after the whole chain, and a hover surface
        // for the use. `u128_make` spells both shapes on one line.
        let doc_line = src
            .lines()
            .position(|l| l.contains("r.hi = hi"))
            .expect("u128_make body");
        let character = src
            .lines()
            .nth(doc_line)
            .and_then(|l| l.find("r.hi"))
            .expect("r.hi") as u32
            + 4;
        let member = index
            .member_use_at(
                "hi",
                LspPosition {
                    line: doc_line as u32,
                    character,
                },
            )
            .expect("r.hi resolves");
        assert_eq!(member.struct_name, "np_u128");
        assert_eq!(member.type_spelling, "uint64_t");
        assert!(
            hints
                .iter()
                .any(|h| h.position.line == doc_line as u32 && h.label == " -> uint64_t"),
            "the member chain says its type: {hints:?}"
        );
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        let bad: Vec<String> = hints
            .iter()
            .filter_map(|h| {
                // `line_slice` is 1-based; a hint's LSP line is 0-based.
                let line = line_slice(&src, &offsets, h.position.line as usize + 1)?;
                let mut units = 0usize;
                let mut before: Option<char> = None;
                let mut at: Option<char> = None;
                for (bi, ch) in line.char_indices() {
                    if units >= h.position.character as usize {
                        at = Some(ch);
                        let _ = bi;
                        break;
                    }
                    if units + ch.len_utf16() > h.position.character as usize {
                        // The anchor falls inside one multi-unit character.
                        return Some(format!("line {} splits a character", h.position.line));
                    }
                    before = Some(ch);
                    units += ch.len_utf16();
                }
                let at = match at {
                    Some(c) => c,
                    // End of line: nothing to split.
                    None => return None,
                };
                let before = before.unwrap_or(' ');
                if is_ident(before) && is_ident(at) {
                    return Some(format!(
                        "line {}: …{before}⟨{}⟩{at}…",
                        h.position.line, h.label
                    ));
                }
                if is_ident(before) && (at == '.' || at == '[') {
                    return Some(format!(
                        "line {}: splits a chain: …{before}⟨{}⟩{at}…",
                        h.position.line, h.label
                    ));
                }
                None
            })
            .collect();
        assert!(bad.is_empty(), "mis-anchored hints:\n{}", bad.join("\n"));
    }
}

#[cfg(test)]
mod code_mask_literals {
    use super::*;

    /// C23 digit separators are one numeric token: the apostrophe must not
    /// mask the rest of the line as a character literal.
    #[test]
    fn digit_separators_stay_code() {
        let text = "int dec = 1'000'000;\nint hex = 0xFF'00ULL;\nint after = dec + hex;\n";
        let mask = code_mask(text);
        for number in ["1'000'000", "0xFF'00ULL"] {
            let start = text.find(number).expect("number");
            assert!(
                mask[start..start + number.len()].iter().all(|c| *c),
                "{number} must be code"
            );
        }
        let after = text.find("after").expect("after");
        assert!(mask[after..after + 5].iter().all(|c| *c));
    }

    #[test]
    fn character_literals_and_prefixes_stay_masked() {
        for lit in ["'a'", r"'\''", "u8'q'", "L'x'"] {
            let text = format!("int c = {lit}; int after = c;");
            let mask = code_mask(&text);
            let start = text.find(lit).expect("literal");
            // The quote-to-quote span is literal; a `u8`/`L` prefix stays code
            // (it cannot start a name, so classifying it is harmless).
            let quoted = &text[start..start + lit.len()];
            let q0 = quoted.find('\'').expect("opening quote");
            let q1 = quoted.rfind('\'').expect("closing quote");
            assert!(
                !mask[start + q0..=start + q1].iter().any(|c| *c),
                "{lit} must be masked"
            );
            let after = text.find("after").expect("after");
            assert!(
                mask[after..after + 5].iter().all(|c| *c),
                "{lit} leaked past the literal"
            );
        }
    }
}
