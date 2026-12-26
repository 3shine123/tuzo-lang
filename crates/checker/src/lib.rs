// Dead code is a build failure, not a warning: a function nobody calls is
// either a bug or a leftover, and both should surface at compile time rather
// than rot unnoticed. Mark intentional exceptions with #[allow(dead_code)]
// and a comment saying who will use it.
#![deny(dead_code)]
use ::ast::*;
use ::symbol::*;
use cst::{CstParam, Diagnostic, MethodAccess, Nullability, Severity, TagKind, TypePrim};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct ObjectMethodAccess {
    classes: HashMap<String, AccessClass>,
    caller_unit: Option<cst::UnitId>,
    unit_packages: HashMap<cst::UnitId, Option<String>>,
}

#[derive(Debug, Default)]
struct AccessClass {
    parent: Option<String>,
    methods: HashMap<(String, bool), AccessDeclarations>,
    ivars: HashMap<String, MemberAccess>,
}

#[derive(Debug, Default)]
struct AccessDeclarations {
    declaration: Option<MemberAccess>,
    implementation: Option<MemberAccess>,
}

type MemberAccess = (MethodAccess, Option<cst::DeclarationOrigin>);

impl ObjectMethodAccess {
    pub fn from_decls(decls: &[AstDecl]) -> Self {
        let mut index = Self::default();
        index.collect(decls);
        index
    }

    pub fn from_unit(unit: &AstUnit) -> Self {
        let mut index = Self::from_decls(&unit.decls);
        index.caller_unit = unit.unit_id;
        index.unit_packages = unit.unit_packages.clone();
        index
    }

    fn collect(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            if let AstDeclData::Namespace(nested) = &decl.data {
                self.collect(nested);
            }
            let (Some(name), AstDeclData::Class { super_name, methods, ivars, is_implementation, .. }) =
                (&decl.name, &decl.data)
            else {
                continue;
            };
            let class = self.classes.entry(name.clone()).or_default();
            if let Some(parent) = super_name {
                if class.parent.is_none() || parent != "tuzo_root" {
                    class.parent = Some(parent.clone());
                }
            }
            for field in ivars {
                if let (Some(name), AstDeclData::Ivar { access, origin, .. }) = (&field.name, &field.data) {
                    class.ivars.entry(name.clone()).or_insert((access.unwrap_or_default(), *origin));
                }
            }
            for method in methods {
                let (Some(selector), AstDeclData::Method { access, origin, is_class_method, body, .. }) =
                    (&method.name, &method.data)
                else {
                    continue;
                };
                let entries = class.methods.entry((selector.clone(), *is_class_method)).or_default();
                if !is_implementation || body.is_none() {
                    entries.declaration.get_or_insert((access.unwrap_or_default(), *origin));
                } else if let Some(access) = access {
                    entries.implementation = Some((*access, *origin));
                }
            }
        }
    }

    fn ancestors<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        let mut seen = std::collections::HashSet::new();
        std::iter::successors(Some(class.split('<').next().unwrap_or(class)), |name| {
            self.classes.get(*name)?.parent.as_deref()
        }).take_while(move |name| seen.insert(*name))
    }

    pub fn resolve<'a>(&'a self, class: &'a str, selector: &str, is_class: bool) -> Option<(&'a str, MemberAccess)> {
        let key = (selector.to_owned(), is_class);
        self.ancestors(class).find_map(|owner| {
            let methods = &self.classes.get(owner)?.methods;
            let access = methods.get(&key)?;
            Some((owner, access.declaration.or(access.implementation).unwrap_or_default()))
        })
    }

    pub fn resolve_ivar<'a>(&'a self, class: &'a str, field: &str) -> Option<(&'a str, MemberAccess)> {
        self.ancestors(class).find_map(|owner| Some((owner, *self.classes.get(owner)?.ivars.get(field)?)))
    }

    pub fn permits(&self, caller: Option<&str>, owner: &str, (access, origin): MemberAccess, caller_unit: bool) -> bool {
        match access {
            MethodAccess::Public => true,
            MethodAccess::Private => caller.and_then(|name| name.split('<').next()) == Some(owner),
            MethodAccess::Protected => caller.is_some_and(|name| self.ancestors(name).any(|ancestor| ancestor == owner)),
            MethodAccess::Internal => caller_unit && origin.is_some_and(|origin| {
                self.caller_unit == Some(origin.defining_unit)
            }),
            MethodAccess::Package => caller_unit && self.caller_unit
                .and_then(|caller| self.unit_packages.get(&caller)?.as_ref())
                .is_some_and(|caller_package| {
                    origin.and_then(|origin| self.unit_packages.get(&origin.defining_unit)?.as_ref())
                        == Some(caller_package)
                }),
        }
    }
}

/// What kind of value a printf-style conversion consumes. Module-level so
/// the `Checker` format helpers can return it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatArgKind {
    /// `%@` — an NPString / object pointer.
    Object,
    /// `%d/%i/%u/%x/%X/%o/%c` — an integer (any width/signedness; width
    /// mismatches like `long` into `%d` are not judged).
    Int,
    /// `%f/%F/%e/%E/%g/%G/%a/%A` — a floating-point value.
    Float,
    /// Pointer to a floating value, used by scanf `%f`.
    FloatPtr,
    /// Pointer to an integer value, used by scanf `%d`.
    IntPtr,
    /// Pointer to a C-string buffer, used by scanf `%s` / `%[`.
    StrPtr,
    /// `%s` — a `char *` C string specifically (an object here is the
    /// classic `%s`/`%@` mixup).
    Str,
    /// `%p` — any pointer, objects included (printing an address is valid).
    Ptr,
}

/// Type checker for Tuzo programs.
/// Validates types and reports type errors.
/// One declared local, for the `-Wall` unused family (see `note_local_decl`).
#[derive(Debug, Clone)]
pub struct LocalUse {
    pub name: String,
    pub name_span: Option<cst::SourceSpan>,
    pub line: usize,
    pub col: usize,
    pub end_col: usize,
    /// Read anywhere in the body: a value use, `&x`, or a block capture.
    pub read: bool,
    /// Assigned after its initializer → clang's `set but not used`.
    pub written: bool,
    /// A `for (T v in …)` binding: the loop itself assigns it, so an unread
    /// binding is `unused variable`, never `set but not used`.
    pub binding: bool,
}

/// One block-scope typedef, for `-Wall`'s `unused typedef` family (clang's
/// `-Wunused-local-typedef`). File-scope typedefs are never recorded: clang
/// only reports block-scope aliases.
#[derive(Debug, Clone)]
pub struct LocalTypedef {
    pub name: String,
    ty: Option<AstType>,
    pub line: usize,
    pub col: usize,
    /// Referenced by any type spelling inside the alias's scope.
    pub used: bool,
}

/// One function body's label bookkeeping, for `-Wall`'s `unused label`.
/// C labels are FUNCTION-scoped, not block-scoped: a `goto` in a nested block
/// targets a label declared anywhere in the same function, and a label cannot
/// be re-declared per block — hence one frame per function/method body rather
/// than the per-block frames the unused-variable family uses.
#[derive(Debug, Default, Clone)]
pub struct LabelFrame {
    /// Labels declared by a written `ident:` statement, with their span
    /// (`end_col` covers the trailing colon, exactly clang's caret extent).
    pub labels: Vec<(String, usize, usize, usize)>,
    /// Every name targeted by a `goto` in this body, `asm goto` label lists
    /// included (those never appear as a `Goto` statement).
    pub targeted: std::collections::HashSet<String>,
    /// A `goto` whose target is not a plain identifier (a computed jump could
    /// reach any label), so this body's labels are left unreported.
    pub opaque: bool,
}

type ConstexprScalar = (::ast::ConstexprNumber, Option<bool>);
type ConstexprMembers = std::collections::BTreeMap<Vec<usize>, ConstexprScalar>;
pub enum ConstexprBindingValue {
    Scalar(ConstexprScalar),
    Members(ConstexprMembers),
}
type ScopeBinding = (
    String,
    AstType,
    bool,
    Option<ConstexprBindingValue>,
    Option<Option<String>>,
);

pub struct Checker {
    pub symtab: Option<SymbolTable>,
    pub current_class: Option<String>,
    object_method_access: ObjectMethodAccess,
    pub current_method: Option<String>,
    /// True while checking the body of a class method (`+`). In a class method
    /// `self` is the class object (NPClass *), so instance ivars can't be used.
    pub current_method_is_class: bool,
    current_method_receiver_const: bool,
    pub has_error: bool,
    pub error_count: i32,
    /// Structured diagnostics (errors and warnings alike), the single source
    /// of truth the pipeline renders. Kept alongside the legacy string fields
    /// until every consumer reads from here.
    pub diagnostics: Vec<Diagnostic>,
    /// Legacy flat text of all errors, newline-joined — still consumed by
    /// `last_error()`; rendered from `diagnostics` on write.
    pub error_msg: String,
    /// Legacy warning strings, kept for existing consumers; rendered from
    /// `diagnostics` on write.
    pub warnings: Vec<String>,
    /// Lexical bindings: `(name, type, is_register, constexpr_value, deprecation)`.
    pub scope_vars: Vec<Vec<ScopeBinding>>,
    /// `-Wall` gate for the unused family — tuzoc's OWN flag, never forwarded
    /// to the backend: clang compiles generated C, whose synthesized locals
    /// Phase 0 deliberately cleaned of warnings, so the backend can never give
    /// the user this family. Silent by default.
    pub wall: bool,
    pub llvm_pointer_equality: bool,
    pub long_width: Option<u32>,
    /// Per-scope frames for the unused family, pushed/popped with the
    /// `Compound` arm — exactly clang's "report when the scope ends" shape.
    /// Reads are matched by NAME across the frame, so a shadowed
    /// re-declaration reads as used and stays silent: a false negative, never
    /// the reverse (漏报可接受, 误报不可).
    pub local_uses: Vec<Vec<LocalUse>>,
    /// Set while an assignment TARGET is walked, so `x = 1` counts as a write
    /// rather than a read.
    pub in_assign_target: bool,
    /// True once the current body calls something unresolvable. A macro
    /// invocation looks exactly like that, and a macro BODY may name a local
    /// without passing it as an argument (`#define LOG() printf("%d", n)`),
    /// which would make the read invisible — such a body is left alone.
    pub body_saw_unknown_callee: bool,
    /// True once ANY body in this unit calls something unresolvable. A macro
    /// invocation is indistinguishable from that at the AST level, and a macro
    /// BODY may call a static function — so the whole unit's `unused function`
    /// verdict stands down rather than risk a false positive (漏报可接受).
    pub unit_saw_unknown_callee: bool,
    /// Per-block frames of local typedef aliases, pushed/popped with the
    /// `Compound` arm (`unused typedef`, clang's `-Wunused-local-typedef`).
    pub local_typedefs: Vec<Vec<LocalTypedef>>,
    /// Static function definitions (name + span) and every name referenced
    /// anywhere in the unit, for `unused function`. The 5th field is
    /// `has_body` — a definition outranks a prototype-only sighting.
    pub static_functions: Vec<(String, usize, usize, usize, bool)>,
    pub referenced_names: std::collections::HashSet<String>,
    maybe_unused_functions: std::collections::HashSet<String>,
    nodiscard_functions: HashMap<String, Option<String>>,
    deprecated_functions: HashMap<String, Option<String>>,
    in_deprecated_enum_initializer: bool,
    noreturn_functions: std::collections::HashSet<String>,
    current_function_noreturn: bool,
    current_typed_variadic: Option<(usize, String, AstType)>,
    gnu_nonnull_params: HashMap<String, Option<std::collections::HashSet<usize>>>,
    /// Per-function-body label frames for `unused label` (see `LabelFrame`).
    pub label_frames: Vec<LabelFrame>,
    /// Flow-sensitive narrowing: names proven non-null inside the current
    /// branch, innermost scope last. `if (s) { [s length]; }` — `s` is
    /// narrowed in the then-branch, so passing it to a `nonnull` parameter
    /// there is fine and must not warn. A scope stack (not a flat set) so
    /// narrowing cannot leak past the branch that established it.
    pub narrowed: Vec<std::collections::HashSet<String>>,
    pub no_arc: bool,
    pub in_noarc: bool,
    /// Selector → param types (from the AST's method declarations), used to
    /// reject bare C-string literals passed to object-typed parameters.
    pub method_params: HashMap<String, Vec<Option<AstType>>>,
    /// Class name → (selector → param types). Receiver-class-aware signature
    /// lookup: two classes may declare the same selector with different param
    /// types (tt.tuzo's `objectForKey:(const char *)` vs NPDictionary's
    /// `objectForKey:(K)key`); the global selector-keyed `method_params` is
    /// last-writer-wins and clobbers one of them, turning a valid send into a
    /// false positive (probe: NPError.tuzo `[_userInfo objectForKey:@"…"]`).
    /// The MsgSend arm consults this table first and only falls back to the
    /// global one when the receiver's class is unknown.
    pub method_params_by_class: HashMap<String, HashMap<String, Vec<Option<AstType>>>>,
    /// Selector → param lists from ALL declarations (every class that declares
    /// the selector). Unlike `method_params` (last-writer-wins), this keeps
    /// every declaration so a check can require consensus before firing —
    /// same discipline as `method_kinds` (enforce only when all declarations
    /// agree; mixed declarations leave the effective signature ambiguous).
    pub method_param_decls: HashMap<String, Vec<Vec<Option<AstType>>>>,
    /// Selector → declared return type (from AST method declarations). Used
    /// for generic signature substitution: a specialized receiver's type_args
    /// replace Param (T) positions so the send's result type is the element
    /// type, not erased `id`.
    method_returns_by_class: HashMap<(String, String, bool), AstType>,
    method_tails_by_class: HashMap<(String, String, bool), Option<(usize, AstType)>>,
    pub method_returns: HashMap<String, Option<AstType>>,
    /// Translates flattened inline-buffer lines back to (file, source line).
    pub source_map: Option<cst::source_map::SourceMap>,
    primary_filename: String,
    /// Function name → param types (from AST function declarations).
    pub function_params: HashMap<String, Vec<Option<AstType>>>,
    value_methods: HashMap<(String, String), (String, bool)>,
    /// Same parameters **after C parameter adjustment** (C17 6.7.6.3p7):
    /// an array parameter is a pointer, a function parameter a pointer to
    /// function. `autotype` deduction of a function designator must use the
    /// adjusted shape — `function_params` keeps what the source spelled, and
    /// `AstType::from_cst_type` drops the array shape entirely.
    pub function_designator_params: HashMap<String, Vec<Option<AstType>>>,
    /// Function name → declared return type (same AST pass as
    /// `function_params`). The call family (C17 6.5.2.2) needs the type of a
    /// call expression, not just arity; `None` = not tracked yet.
    pub function_returns: HashMap<String, Option<AstType>>,
    /// Function name → `...` (variadic) flag from the same AST pass. Arity
    /// checks skip variadic functions (C17 6.5.2.2p2).
    pub function_variadic: HashMap<String, bool>,
    /// Function name → typed variadic tail element type. The fixed parameter
    /// list remains in `function_params`; this metadata governs only arguments
    /// after that list.
    pub function_typed_variadic: HashMap<String, AstType>,
    /// Typedef aliases whose underlying type is a block (`typedef void
    /// (^SimpleBlock)(void)`). The alias spelling carries no `is_block` flag
    /// on variable types, so the call family's called-object guard needs this
    /// registry to keep `b()` (block invocation through an alias) legal.
    pub block_alias_names: std::collections::HashSet<String>,
    /// Function name → declared parameter names, same order as
    /// `function_params`. Single-parameter functions report clang's
    /// "expected single argument 'a'" form, which quotes the parameter name.
    pub function_param_names: HashMap<String, Vec<Option<String>>>,
    /// Angle-bracket C headers this TU pulled in (`#include <stdio.h>`,
    /// fed by the pipeline from the preprocessor's include lines). Gate for
    /// the stdlib callee whitelist: headers whose `#include` reaches the C
    /// compiler verbatim (passthrough is an escape hatch) still declare
    /// functions the AST never saw, so the "call to undeclared function"
    /// check must consult what was included before firing (§G-expr 调用族).
    pub included_c_headers: Vec<String>,
    /// Any quoted `#include "…h"` in this TU. Quoted headers are the escape
    /// hatch's escape hatch — their declarations are not auditable, so a TU
    /// containing one disables the undeclared-function check entirely
    /// rather than flooding false errors over extern C surface.
    pub has_quoted_c_include: bool,
    /// Names the header index actually read out of the included C headers
    /// (`extern` objects, function prototypes, enum constants). Unlike the
    /// curated stdlib tables this is evidence, not a guess, so it also covers
    /// `-I` headers with no entry in [`C_STDLIB_FUNCTIONS`].
    pub header_declared: std::collections::HashSet<String>,
    /// Depth of clone-evaluation currently running (cast-family and
    /// assignment-family type snapshots recurse through `check_expr` on
    /// cloned nodes; the post-inner diagnostics hooks must not fire there,
    /// or every diagnostic doubles). Nonzero = inside a clone.
    pub in_clone_eval: usize,
    /// Selector → is_class_method (from AST declarations), used to reject
    /// calling a class method on an instance or an instance method on a class.
    /// Selector → is_class_method (from AST declarations), used to reject
    /// calling a class method on an instance or an instance method on a class.
    /// Keyed by `selector{NUL}class_fqn` so two classes may share a selector with
    /// different +/- kinds without clobbering each other (bug #5).
    /// Selector → is_class_method flags from ALL declarations of that
    /// selector. A selector declared consistently `+` or `-` everywhere
    /// allows enforcing the class/instance receiver rule; mixed declarations
    /// (two classes share a selector with different kinds) disable the check
    /// for that selector, since the receiver's class isn't statically known
    /// here — this mirrors ObjC's dynamic dispatch (bug #5).
    pub method_kinds: HashMap<String, Vec<bool>>,
    /// Selector → is_class_method, scoped to the declaring class.
    /// `method_kinds` above is keyed by selector name alone, so two unrelated
    /// classes sharing a selector (`NPRunLoop -run` vs `Circle +run`) feed
    /// each other's flags and the receiver-kind check fires a false positive
    /// on a send that is perfectly legal for its receiver. The receiver's
    /// static class is what decides whether a `+/–` mismatch is real, so the
    /// kind must be looked up along that class's chain — never globally —
    /// whenever the receiver's class is statically known.
    pub method_kinds_by_class: HashMap<String, HashMap<String, bool>>,
    method_receiver_const_by_class: HashMap<String, HashMap<String, bool>>,
    /// Names declared as locals/params inside the current method body. Used to
    /// detect when a local `self` shadows the implicit class-method self.
    pub shadowed_locals: Vec<String>,
    /// Struct tags whose `==`/`!=` were rewritten to `tuzo_struct_eq_<tag>`
    /// calls during checking. The pipeline passes this to codegen, which
    /// emits the per-struct comparison functions on demand (values-struct
    /// equality is a generated function because C forbids `a == b` on
    /// structs). Ordered so nested structs emit dependencies first.
    pub struct_eq_tags: Vec<String>,
    /// typedef alias -> underlying struct tag, for
    /// `typedef struct Point { ... } Point;`. The source may spell the type
    /// either way (`struct Point p;` or `Point p;`), but only the tag form
    /// carries `is_struct` on the type node, so without this map a
    /// typedef-named struct is invisible to the `==` rewrite and C rejects
    /// the comparison. Populated in `check()`'s first pass.
    pub struct_alias_tags: HashMap<String, String>,
    aggregate_field_scopes: Vec<HashMap<(bool, String), Vec<(String, AstType, bool)>>>,
    /// Typedef alias → the block type it names. A variable declared
    /// `MySink sink = ...;` carries only the alias name in its type node, so
    /// the block signature (params + their annotations) is unreachable without
    /// this map. Foundation and essentially all real block code use typedefs.
    pub typedef_blocks: HashMap<String, AstType>,
    /// File-scope typedef alias → its aliased type, for `_Atomic(alias)`
    /// applied-type resolution. Clang judges the CANONICAL type (so an alias
    /// of `int[3]` is an array, an alias of `const int` is qualified); the
    /// Tuzo type node only carries the alias spelling, so the checker needs
    /// this table to see what the C compiler sees.
    pub typedef_alias_types: HashMap<String, AstType>,
    /// Class-qualified ivar types used when typing direct ivar expressions.
    pub ivar_types: HashMap<(String, String), AstType>,
    pub unique_ivar_types: HashMap<String, AstType>,
    /// Aggregate tags with a body in this TU and tags seen only as
    /// `struct S;` / `union U;` forward declarations. `_Atomic` over an
    /// incomplete aggregate is rejected; a tag in NEITHER set is unknown
    /// (likely from a passthrough C header) and stays accepted.
    pub defined_aggregates: std::collections::HashSet<String>,
    pub incomplete_aggregates: std::collections::HashSet<String>,
    /// Classes seen only as `@class X;` forward declarations in this TU, and
    /// classes whose `@interface` is actually visible here.
    ///
    /// A forward declaration registers a symbol with an empty method set —
    /// exactly the shape an `@interface` that declares nothing has — so the
    /// symbol table alone cannot tell "declares nothing" from "declaration
    /// lives in another TU". Only the latter is unknowable, and reporting "no
    /// visible method" there is a guess (baremetal's `Metal::Ghost` is forward
    /// declared and only ever messaged as nil). `class_declares_selector`
    /// consults both sets to answer None instead.
    pub forward_declared_classes: std::collections::HashSet<String>,
    pub visible_interface_classes: std::collections::HashSet<String>,
    /// Enum tag name → member list, collected from THIS TU's `enum` decls
    /// (including ones nested in namespaces and class bodies). Powers switch
    /// exhaustiveness: a switch over a *known* enum with no `default:` must
    /// cover every member. C's `-Wswitch` only reaches the same guarantee
    /// when the subject spells the enum type directly; collecting here lets
    /// the checker prove it from the declaration table instead of guessing.
    pub enum_members: HashMap<String, Vec<String>>,
    /// Enum member name → folded integer value (`RED` → 1). The parser
    /// carries explicit `= N` values and the implicit `previous + 1`
    /// increments for every member, so the checker can constant-fold case
    /// labels spelled as enum members — clang flags `case RED` duplicating
    /// `case 1` when both equal 1 (probe_switch ⑦ measured).
    pub enum_member_values: HashMap<String, i64>,
    /// typedef alias → enum tag name (`typedef enum Tag {...} Alias;`), the
    /// same shape as `struct_alias_tags`. The alias spelling is what a
    /// variable's type node carries, so the exhaustiveness check resolves
    /// `Alias` through this map to the member table keyed by the tag.
    pub enum_alias_tags: HashMap<String, String>,
    /// Enum tag → C23 fixed underlying type (`enum E : unsigned char`). The
    /// enumerators of such an enum have this type, and the enum's size and
    /// alignment follow it (ISO/IEC 9899:2024 6.7.3.3).
    pub enum_underlyings: HashMap<String, AstType>,
    /// Enumerator name → its C23 fixed underlying type. Plain enums are absent
    /// and keep the historical `int` modeling below.
    pub enum_const_types: HashMap<String, AstType>,
    /// Enum tags seen without a fixed underlying type. Used only to reject the
    /// mixed redeclarations 6.7.3.3p8 forbids: `enum E;` followed by
    /// `enum E : short;` (and the reverse).
    pub enum_plain_tags: std::collections::HashSet<String>,
    /// Return type of the function/method/block whose body is being checked.
    /// Used only by the C23 `nullptr_t` return-conversion diagnostic; general
    /// return compatibility is out of scope.
    current_return_type: Option<AstType>,
    /// `throws` annotation of the declaration whose body is being checked.
    /// `None` = not annotated; `Some(None)` = bare `throws` ("declares it
    /// throws, type unstated"); `Some(Some(T))` = `throws(T)`. Saved and
    /// restored around each body, like `shadowed_locals`.
    throws_ann: Option<Option<AstType>>,
    /// Every `@throw` executed by the body being checked: position plus a
    /// best-effort static type (`None` = cannot say).
    thrown: Vec<(usize, usize, Option<AstType>)>,
    /// Positions of `@throw`s that leave the body without a local `@try`
    /// catching them — only those need a `throws` annotation.
    uncaught_throws: Vec<(usize, usize)>,
    /// Nesting depth of local `@try` blocks that have a `@catch`.
    try_depth: usize,
    /// `-eh checked` rewrites `@throw` into a flag-and-return *before* the
    /// checker runs, so no `@throw` statement survives to reconcile; the bare
    /// "must really throw" rule is suspended there.
    pub eh_checked: bool,
    pub task_cancellation: bool,
    /// Diagnostics produced by the `autotype` resolution pass. Kept separate
    /// from `diagnostics` while the pass runs so that inference can evaluate an
    /// initializer (which reports ordinary errors) without those errors leaking
    /// into the user-visible stream; `resolve_autotype` moves them over once
    /// the walk is done.
    autotype_diags: Vec<Diagnostic>,
    /// Source names and deduced types, captured before replacing the inference marker.
    pub autotype_declarations: Vec<(cst::SourceSpan, AstType)>,
}

/// The C17 library function surface, curated from the library clause (clang
/// sources are off limits) — one static table, two consumers: the
/// undeclared-function whitelist gate (header-gated by what the TU included)
/// and the LSP hover cards ([`c_stdlib_function_header`]).
static C_STDLIB_FUNCTIONS: &[(&str, &[&str])] = &[
    (
        "stdio.h",
        &[
            "printf",
            "fprintf",
            "sprintf",
            "snprintf",
            "vprintf",
            "vfprintf",
            "vsprintf",
            "vsnprintf",
            "puts",
            "putchar",
            "fputs",
            "fputc",
            "fgets",
            "fgetc",
            "getc",
            "putc",
            "getchar",
            "gets",
            "ungetc",
            "fopen",
            "fclose",
            "fflush",
            "fread",
            "fwrite",
            "fseek",
            "ftell",
            "rewind",
            "feof",
            "ferror",
            "remove",
            "rename",
            "tmpfile",
            "perror",
            "getline",
            "sscanf",
            "fscanf",
            "scanf",
            "setvbuf",
            "setbuf",
            "fsetpos",
            "fgetpos",
            "fileno",
            "fdopen",
        ],
    ),
    (
        "stdlib.h",
        &[
            "malloc",
            "calloc",
            "realloc",
            "free",
            "abort",
            "exit",
            "_Exit",
            "atexit",
            "at_quick_exit",
            "quick_exit",
            "rand",
            "srand",
            "qsort",
            "bsearch",
            "abs",
            "labs",
            "llabs",
            "div",
            "ldiv",
            "getenv",
            "setenv",
            "putenv",
            "unsetenv",
            "system",
            "strtol",
            "strtoul",
            "strtoll",
            "strtoull",
            "strtod",
            "strtof",
            "strtold",
            "atoi",
            "atol",
            "atoll",
            "strdup",
            "mkstemp",
            "mkdtemp",
            "rand_r",
        ],
    ),
    (
        "string.h",
        &[
            "strcpy", "strncpy", "strcat", "strncat", "strcmp", "strncmp", "strchr", "strrchr",
            "strstr", "strlen", "memset", "memcmp", "memcpy", "memmove", "memchr", "strtok",
            "strerror", "strspn", "strcspn", "strpbrk", "strcoll", "strxfrm",
        ],
    ),
    (
        "time.h",
        &[
            "time",
            "clock",
            "localtime",
            "gmtime",
            "mktime",
            "strftime",
            "difftime",
            "nanosleep",
            "timegm",
            // POSIX clock/timer surface — hosted and baremetal programs reach for
            // it through <time.h>, and the checker would otherwise reject the
            // call as undeclared (`clock_gettime`).
            "clock_gettime",
            "clock_settime",
            "clock_getres",
            "clock_nanosleep",
            "localtime_r",
            "gmtime_r",
            "strptime",
            "timespec_get",
            "tzset",
        ],
    ),
    (
        "sys/socket.h",
        &[
            "socket",
            "bind",
            "listen",
            "accept",
            "connect",
            "send",
            "recv",
            "sendto",
            "recvfrom",
            "setsockopt",
            "getsockopt",
            "shutdown",
            "getpeername",
            "getsockname",
            "socketpair",
        ],
    ),
    (
        "netdb.h",
        &[
            "getaddrinfo",
            "freeaddrinfo",
            "gai_strerror",
            "getnameinfo",
            "gethostbyname",
            "gethostbyaddr",
        ],
    ),
    (
        "arpa/inet.h",
        &["inet_pton", "inet_ntop", "htons", "ntohs", "htonl", "ntohl"],
    ),
    // Win32/Winsock surface — the `_WIN32` halves of dual-backend code
    // (NPURLSession, runtime threads) reach for these; the POSIX names are
    // already covered above.
    (
        "winsock2.h",
        &[
            "WSAStartup",
            "WSACleanup",
            "WSAGetLastError",
            "closesocket",
            // MAKEWORD 在 winsock2.h 里是函数式宏，调用形状按函数门控。
            "MAKEWORD",
            // winsock2.h/ws2tcpip.h 在 Windows 上同时声明这些 POSIX 同名 socket
            // 函数——双后端共享代码在 Win 分支下由它们提供。
            "socket",
            "bind",
            "listen",
            "accept",
            "connect",
            "send",
            "recv",
            "sendto",
            "recvfrom",
            "setsockopt",
            "getsockopt",
            "shutdown",
            "getaddrinfo",
            "freeaddrinfo",
            "getnameinfo",
        ],
    ),
    (
        "ctype.h",
        &[
            "isdigit", "isalpha", "isalnum", "isspace", "isupper", "islower", "ispunct", "isprint",
            "isgraph", "iscntrl", "isxdigit", "toupper", "tolower", "isblank",
        ],
    ),
    ("stdarg.h", &["va_start", "va_arg", "va_end", "va_copy"]),
    (
        "math.h",
        &[
            "sin",
            "cos",
            "tan",
            "asin",
            "acos",
            "atan",
            "atan2",
            "exp",
            "log",
            "log2",
            "log10",
            "pow",
            "sqrt",
            "cbrt",
            "fmod",
            "ceil",
            "floor",
            "fabs",
            "round",
            "rint",
            "trunc",
            "fmin",
            "fmax",
            "hypot",
            "copysign",
            "nan",
            "nearbyint",
        ],
    ),
    ("setjmp.h", &["setjmp", "longjmp"]),
    (
        "unistd.h",
        &[
            "unlink", "getpid", "getppid", "getuid", "getgid", "getopt", "access", "dup", "dup2",
            "isatty", "ttyname", "fsync", "fork", "execve", "usleep", "getcwd", "chdir", "read",
            "write", "close",
        ],
    ),
    (
        "signal.h",
        &[
            "signal",
            "raise",
            "kill",
            "sigemptyset",
            "sigaddset",
            "sigfillset",
            "sigprocmask",
            "sigismember",
            "sigdelset",
            "sigaction",
            "sigpending",
            "sigsuspend",
        ],
    ),
    ("dirent.h", &["opendir", "readdir", "closedir"]),
    (
        "pthread.h",
        &[
            "pthread_create",
            "pthread_join",
            "pthread_detach",
            "pthread_exit",
            "pthread_mutex_lock",
            "pthread_mutex_unlock",
            "pthread_self",
            "pthread_cancel",
            "pthread_cond_wait",
            "pthread_cond_signal",
            "pthread_attr_init",
            "pthread_attr_destroy",
            "pthread_mutex_init",
            "pthread_mutex_destroy",
            "pthread_cond_init",
            "pthread_cond_destroy",
        ],
    ),
    (
        "complex.h",
        &[
            "creal", "cimag", "crealf", "cimagf", "cabs", "cabsf", "carg", "cargf", "conj", "conjf",
        ],
    ),
    (
        "dlfcn.h",
        &[
            "dlopen", "dlsym", "dlvsym", "dlerror", "dlclose", "dladdr", "dlinfo", "dlmopen",
        ],
    ),
];

/// The C17 library *binding* surface (globals and macro constants) — same
/// two consumers as [`C_STDLIB_FUNCTIONS`].
static C_STDLIB_BINDINGS: &[(&str, &[&str])] = &[
    (
        "errno.h",
        &[
            "errno",
            "EPERM",
            "ENOENT",
            "ESRCH",
            "EINTR",
            "EIO",
            "ENXIO",
            "E2BIG",
            "ENOEXEC",
            "EBADF",
            "ECHILD",
            "EAGAIN",
            "ENOMEM",
            "EACCES",
            "EFAULT",
            "EBUSY",
            "EEXIST",
            "EXDEV",
            "ENODEV",
            "ENOTDIR",
            "EISDIR",
            "EINVAL",
            "ENFILE",
            "EMFILE",
            "ENOTTY",
            "EFBIG",
            "EPIPE",
            "EDOM",
            "ERANGE",
            "EDEADLK",
            "ENAMETOOLONG",
            "ENOLCK",
            "ENOSYS",
            "ENOTEMPTY",
            "ELOOP",
            "EWOULDBLOCK",
            "ETIMEDOUT",
            "ECONNRESET",
            "ECONNREFUSED",
            "EADDRINUSE",
            "EINPROGRESS",
            "EHOSTUNREACH",
            "ENETUNREACH",
        ],
    ),
    (
        "stdio.h",
        &[
            "stdin", "stdout", "stderr", "EOF", "FILE", "BUFSIZ", "SEEK_SET", "SEEK_CUR",
            "SEEK_END",
        ],
    ),
    (
        "unistd.h",
        &[
            "STDIN_FILENO",
            "STDOUT_FILENO",
            "STDERR_FILENO",
            "environ",
            "optarg",
            "optind",
            "opterr",
            "optopt",
        ],
    ),
    (
        "termios.h",
        &[
            "ECHO",
            "ECHONL",
            "ECHOE",
            "ECHOK",
            "ICANON",
            "ISIG",
            "IEXTEN",
            "OPOST",
            "ONLCR",
            "O_NONBLOCK",
            "VMIN",
            "VTIME",
            "TCSANOW",
            "TCSADRAIN",
            "TCSAFLUSH",
            "IGNBRK",
            "BRKINT",
            "PARMRK",
            "ISTRIP",
            "INLCR",
            "IGNCR",
            "ICRNL",
            "IXON",
            "IXOFF",
            "PARENB",
            "PARODD",
            "CS7",
            "CS8",
            "CSTOPB",
            "CREAD",
            "CLOCAL",
            "TIOCGWINSZ",
        ],
    ),
    (
        "fcntl.h",
        &[
            "O_RDONLY",
            "O_WRONLY",
            "O_RDWR",
            "O_CREAT",
            "O_TRUNC",
            "O_APPEND",
            "O_EXCL",
            "O_NONBLOCK",
            "O_SYNC",
            "F_GETFL",
            "F_SETFL",
            "F_GETFD",
            "F_SETFD",
        ],
    ),
    (
        "signal.h",
        &[
            "SIGINT", "SIGTERM", "SIGKILL", "SIGSEGV", "SIGHUP", "SIGPIPE", "SIGABRT", "SIGQUIT",
            "SIG_DFL", "SIG_IGN", "SIG_ERR",
        ],
    ),
    (
        "limits.h",
        &[
            "CHAR_BIT",
            "SCHAR_MIN",
            "SCHAR_MAX",
            "UCHAR_MAX",
            "CHAR_MIN",
            "CHAR_MAX",
            "SHRT_MIN",
            "SHRT_MAX",
            "USHRT_MAX",
            "INT_MIN",
            "INT_MAX",
            "UINT_MAX",
            "LONG_MIN",
            "LONG_MAX",
            "ULONG_MAX",
            "LLONG_MIN",
            "LLONG_MAX",
            "ULLONG_MAX",
            "SIZE_MAX",
            "SSIZE_MAX",
            "INT8_MAX",
            "INT16_MAX",
            "INT32_MAX",
            "INT64_MAX",
            "UINT8_MAX",
            "UINT16_MAX",
            "UINT32_MAX",
            "UINT64_MAX",
            "INT32_MIN",
            "INT64_MIN",
            "PATH_MAX",
            "NAME_MAX",
        ],
    ),
    (
        "math.h",
        &[
            "M_PI",
            "M_E",
            "M_LOG2E",
            "M_SQRT2",
            "INFINITY",
            "NAN",
            "HUGE_VAL",
            "HUGE_VALF",
        ],
    ),
    (
        "time.h",
        &[
            "CLOCKS_PER_SEC",
            // POSIX clock identifiers — plain macro constants the AST never sees,
            // so `clock_gettime(CLOCK_MONOTONIC, &ts)` used to fail the checker
            // with "use of undeclared identifier".
            "CLOCK_REALTIME",
            "CLOCK_MONOTONIC",
            "CLOCK_PROCESS_CPUTIME_ID",
            "CLOCK_THREAD_CPUTIME_ID",
            "CLOCK_MONOTONIC_RAW",
            "CLOCK_MONOTONIC_COARSE",
            "CLOCK_REALTIME_COARSE",
            "CLOCK_BOOTTIME",
            "TIME_UTC",
            "TIME_MONOTONIC",
            "TIME_ACTIVE",
            "TIME_THREAD_ACTIVE",
        ],
    ),
    ("stdlib.h", &["EXIT_SUCCESS", "EXIT_FAILURE", "RAND_MAX"]),
    (
        "sys/socket.h",
        &[
            "AF_UNSPEC",
            "AF_INET",
            "AF_INET6",
            "AF_UNIX",
            "SOCK_STREAM",
            "SOCK_DGRAM",
            "SOCK_RAW",
            "SOL_SOCKET",
            "SO_REUSEADDR",
            "SO_RCVTIMEO",
            "SO_SNDTIMEO",
            "SO_KEEPALIVE",
            "SO_ERROR",
            "SHUT_RD",
            "SHUT_WR",
            "SHUT_RDWR",
            "MSG_PEEK",
            "MSG_DONTWAIT",
            "MSG_WAITALL",
        ],
    ),
    (
        "netdb.h",
        &[
            "AI_PASSIVE",
            "AI_CANONNAME",
            "AI_NUMERICHOST",
            "NI_MAXHOST",
            "NI_MAXSERV",
            "NI_NUMERICHOST",
            "NI_NUMERICSERV",
            "EAI_AGAIN",
            "EAI_BADFLAGS",
            "EAI_FAIL",
            "EAI_FAMILY",
            "EAI_MEMORY",
            "EAI_NONAME",
            "EAI_SERVICE",
            "EAI_SOCKTYPE",
        ],
    ),
    // Win32/Winsock bindings for the `_WIN32` halves of dual-backend code;
    // SOCKET / DWORD / WSADATA are the branch's type names.
    (
        "winsock2.h",
        &[
            "INVALID_SOCKET",
            "SOCKET_ERROR",
            "MAKEWORD",
            "SD_BOTH",
            "SOCKET",
            "DWORD",
            "WSADATA",
            "LPSOCKADDR",
        ],
    ),
    (
        "dlfcn.h",
        &[
            "RTLD_LAZY",
            "RTLD_NOW",
            "RTLD_GLOBAL",
            "RTLD_LOCAL",
            "RTLD_DEFAULT",
            "RTLD_NEXT",
            "RTLD_SELF",
        ],
    ),
];

/// Which C17 header declares this function — the LSP hover card's
/// provenance line. Header-agnostic on purpose: the caller decides whether
/// the TU actually pulled the header in.
pub fn c_stdlib_function_header(name: &str) -> Option<&'static str> {
    C_STDLIB_FUNCTIONS
        .iter()
        .find(|(_, table)| table.contains(&name))
        .map(|(header, _)| *header)
}

/// Which C17 header declares this binding (global/macro constant) — same
/// provenance contract as [`c_stdlib_function_header`].
pub fn c_stdlib_binding_header(name: &str) -> Option<&'static str> {
    C_STDLIB_BINDINGS
        .iter()
        .find(|(_, table)| table.contains(&name))
        .map(|(header, _)| *header)
}

impl Checker {
    pub fn new(symtab: Option<SymbolTable>) -> Self {
        Checker {
            symtab,
            current_class: None,
            object_method_access: ObjectMethodAccess::default(),
            current_method: None,
            current_method_is_class: false,
            current_method_receiver_const: false,
            has_error: false,
            error_count: 0,
            diagnostics: Vec::new(),
            error_msg: String::new(),
            warnings: Vec::new(),
            scope_vars: Vec::new(),
            wall: false,
            llvm_pointer_equality: false,
            long_width: None,
            local_uses: Vec::new(),
            in_assign_target: false,
            body_saw_unknown_callee: false,
            unit_saw_unknown_callee: false,
            local_typedefs: Vec::new(),
            static_functions: Vec::new(),
            maybe_unused_functions: Default::default(),
            nodiscard_functions: HashMap::new(),
            deprecated_functions: HashMap::new(),
            in_deprecated_enum_initializer: false,
            noreturn_functions: std::collections::HashSet::new(),
            current_function_noreturn: false,
            current_typed_variadic: None,
            gnu_nonnull_params: HashMap::new(),
            referenced_names: std::collections::HashSet::new(),
            label_frames: Vec::new(),
            narrowed: Vec::new(),
            no_arc: false,
            in_noarc: false,
            method_params: HashMap::new(),
            method_params_by_class: HashMap::new(),
            method_param_decls: HashMap::new(),
            method_returns_by_class: HashMap::new(),
            method_tails_by_class: HashMap::new(),
            method_returns: HashMap::new(),
            function_params: HashMap::new(),
            value_methods: HashMap::new(),
            function_designator_params: HashMap::new(),
            function_returns: HashMap::new(),
            function_variadic: HashMap::new(),
            function_typed_variadic: HashMap::new(),
            function_param_names: HashMap::new(),
            block_alias_names: std::collections::HashSet::new(),
            included_c_headers: Vec::new(),
            has_quoted_c_include: false,
            header_declared: std::collections::HashSet::new(),
            in_clone_eval: 0,
            method_kinds: HashMap::new(),
            method_kinds_by_class: HashMap::new(),
            method_receiver_const_by_class: HashMap::new(),
            shadowed_locals: Vec::new(),
            struct_eq_tags: Vec::new(),
            struct_alias_tags: HashMap::new(),
            aggregate_field_scopes: vec![HashMap::new()],
            typedef_blocks: HashMap::new(),
            typedef_alias_types: HashMap::new(),
            ivar_types: HashMap::new(),
            unique_ivar_types: HashMap::new(),
            defined_aggregates: std::collections::HashSet::new(),
            incomplete_aggregates: std::collections::HashSet::new(),
            forward_declared_classes: std::collections::HashSet::new(),
            visible_interface_classes: std::collections::HashSet::new(),
            enum_members: HashMap::new(),
            enum_member_values: HashMap::new(),
            enum_alias_tags: HashMap::new(),
            enum_underlyings: HashMap::new(),
            enum_const_types: HashMap::new(),
            enum_plain_tags: std::collections::HashSet::new(),
            current_return_type: None,
            throws_ann: None,
            thrown: Vec::new(),
            uncaught_throws: Vec::new(),
            try_depth: 0,
            eh_checked: false,
            task_cancellation: false,
            source_map: None,
            primary_filename: String::new(),
            autotype_diags: Vec::new(),
            autotype_declarations: Vec::new(),
        }
    }

    pub fn has_error(&self) -> bool {
        self.has_error
    }

    pub fn last_error(&self) -> &str {
        &self.error_msg
    }

    /// Warning subset of [`Self::diagnostics`], for `-Werror` rendering.
    pub fn warnings_as_diagnostics(&self) -> Vec<Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .cloned()
            .collect()
    }

    /// Error subset of [`Self::diagnostics`], for the fatal-failure render.
    pub fn errors_as_diagnostics(&self) -> Vec<Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .cloned()
            .collect()
    }

    fn check_error(&mut self, line: usize, col: usize, msg: impl Into<cst::Message>) {
        self.record(Severity::Error, line, col, None, msg);
    }

    /// Span-aware entry point: `end_col` is the exclusive end of the
    /// annotated range on the same line (`None` = single caret). Call sites
    /// graduate to this one as spans are threaded through (span-widening work).
    fn check_error_span(
        &mut self,
        line: usize,
        col: usize,
        end_col: Option<usize>,
        msg: impl Into<cst::Message>,
    ) {
        self.record(Severity::Error, line, col, end_col, msg);
    }

    /// Annotated end column for a node whose start is `(line, col)`: the node's
    /// own end when it is on the same line and actually wider, `None` otherwise
    /// (synthesized nodes carry `end == 0`, multi-line nodes cannot express
    /// their end as one column on the start line) — a single caret is the
    /// honest annotation then.
    fn span_end(line: usize, col: usize, end_line: usize, end_col: usize) -> Option<usize> {
        if end_line == line && end_col > col {
            Some(end_col)
        } else {
            None
        }
    }

    /// Record an error annotated over a node's whole extent, so editors and the
    /// rendered CLI diagnostics underline the construct the message is about
    /// instead of a single caret.
    fn check_error_over(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        msg: impl Into<cst::Message>,
    ) {
        let end = Self::span_end(line, col, end_line, end_col);
        self.check_error_span(line, col, end, msg);
    }

    fn check_warning(&mut self, line: usize, col: usize, msg: impl Into<cst::Message>) {
        self.record(Severity::Warning, line, col, None, msg);
    }

    /// Warning counterpart of [`Checker::check_error_over`]: annotate over the
    /// node's whole extent when it has one on a single line.
    fn check_warning_over(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        msg: impl Into<cst::Message>,
    ) {
        let end = Self::span_end(line, col, end_line, end_col);
        self.record(Severity::Warning, line, col, end, msg);
    }

    // ─── unused family (`-Wall`) ────────────────────────────────────────
    //
    // clang-measured (tests/negative/c_std/unused_family, `-Wall`):
    //   local never read        `unused variable 'a'`            caret on 'a'
    //   written but never read  `variable 'b' set but not used`  caret on 'b'
    //   for-in binding unread   `unused variable 'o'`            (fast
    //                             enumeration: an unread binding is a variable,
    //                             not a set-but-unused)
    // All of these are `-Wall`-gated in clang; tuzoc keeps the same gate behind
    // its OWN `-Wall` flag, which is never forwarded to the backend (the
    // backend compiles generated C whose synthesized locals Phase 0 cleaned).
    // Silent by default: 漏报可接受, 误报不可.

    /// Record a declaration for the unused family. No-op outside a body (file
    /// scope declarations are not locals) and for compiler-internal
    /// `__`-prefixed names (`__tuzo_eh_tmp_N` and friends are desugar
    /// temporaries, never user code). Params are never recorded —
    /// `-Wunused-parameter` is deliberately out of this family (clang does not
    /// enable it under `-Wall` either).
    fn note_local_decl(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        end_col: usize,
        binding: bool,
    ) {
        if self.local_uses.is_empty() || name.starts_with("__") {
            return;
        }
        if let Some(frame) = self.local_uses.last_mut() {
            frame.push(LocalUse {
                name: name.to_string(),
                name_span: None,
                line,
                col,
                end_col,
                read: false,
                written: false,
                binding,
            });
        }
    }

    fn note_local_decl_span(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        end_col: usize,
        span: Option<cst::SourceSpan>,
    ) {
        self.note_local_decl(name, line, col, end_col, false);
        if let Some(local) = self.local_uses.last_mut().and_then(|f| f.last_mut()) {
            if local.name == name {
                local.name_span = span;
            }
        }
    }

    /// Mark every open block-scope typedef frame naming `name` as used.
    fn mark_typedef_used(&mut self, name: &str) {
        for frame in self.local_typedefs.iter_mut() {
            for t in frame.iter_mut() {
                if t.name == name {
                    t.used = true;
                }
            }
        }
    }

    /// A type spelling in a declaration / cast / `sizeof`: every named type it
    /// mentions counts as a use of a local typedef in scope. clang's
    /// `-Wunused-local-typedef` fires only when the alias is never spelled.
    fn note_type_use(&mut self, t: &AstType) {
        if self.local_typedefs.is_empty() {
            return;
        }
        let mut cur: Option<&AstType> = Some(t);
        while let Some(n) = cur {
            if let Some(ref name) = n.name {
                self.mark_typedef_used(name);
            }
            if let Some(ref st) = n.subtype {
                self.note_type_use(st);
            }
            if let Some(ref bp) = n.block_params {
                self.note_type_use(bp);
            }
            for a in &n.type_args {
                self.note_type_use(a);
            }
            cur = n.next.as_deref();
        }
    }

    /// A value-position reference. Matched by NAME across every open frame on
    /// purpose: with a shadowed re-declaration the outer record then reads as
    /// used and stays silent — a false negative, which is the trade this
    /// project makes everywhere.
    fn mark_local_read(&mut self, name: &str) {
        self.referenced_names.insert(name.to_string());
        if name.starts_with("__") {
            return;
        }
        for frame in self.local_uses.iter_mut() {
            for l in frame.iter_mut() {
                if l.name == name {
                    l.read = true;
                }
            }
        }
    }

    /// `-Wall`: a comparison evaluated for its effect only (`a == b;`).
    /// clang splits the wording by operator family (`relational` / `equality
    /// comparison result unused`) and underlines the whole comparison — frozen
    /// against clang in `/tmp/unused_cmp_probe.c`. Only a **bare** Binary in a
    /// discarded position qualifies: a parenthesized or cast comparison is a
    /// different family (`expression result unused`), and consumed positions
    /// (`if` / `while` / `return` / initializer / comma's last operand) use the
    /// value. Nothing is emitted for a synthesized node (`end_line == 0`) — the
    /// shared position model gives it no source origin to blame.
    fn finish_static_functions(&mut self) {
        if !self.wall {
            return;
        }
        // A macro body may call a static function, and an unknown callee is
        // exactly what a macro invocation looks like at the AST level — the
        // whole unit's verdict stands down rather than risk a false positive.
        if self.unit_saw_unknown_callee {
            return;
        }
        for (name, line, col, end_col, _) in self.static_functions.clone() {
            if !self.referenced_names.contains(&name)
                && !self.maybe_unused_functions.contains(&name)
            {
                self.check_warning_over(
                    line,
                    col,
                    line,
                    end_col,
                    &format!("unused function '{}'", name),
                );
            }
        }
    }

    /// Record a `static` function definition/declaration for `unused function`.
    /// clang reports a prototype-only `static` at its declaration and the
    /// declaration+definition pair ONCE, at the definition (measured:
    /// /tmp/sd.c, /tmp/sd2.c) — so the definition's position wins and a second
    /// sighting never adds an entry.
    fn note_static_function(&mut self, name: &str, line: usize, col: usize, has_body: bool) {
        if name.starts_with("__") {
            return;
        }
        let end_col = col + name.len();
        if let Some(e) = self.static_functions.iter_mut().find(|e| e.0 == name) {
            if has_body && !e.4 {
                e.1 = line;
                e.2 = col;
                e.3 = end_col;
                e.4 = true;
            }
            return;
        }
        self.static_functions
            .push((name.to_string(), line, col, end_col, has_body));
    }

    /// Compare the truth sets of two comparisons of the same scalar name.
    /// Sample each boundary and open interval; integer domains have no point
    /// between adjacent integers. Unknown conversions and effectful expressions
    /// are deliberately excluded rather than guessing their value ranges.
    fn check_overlap_comparison(&mut self, e: &AstExpr) {
        if !self.wall || e.end_line == 0 {
            return;
        }
        fn unparen(mut e: &AstExpr) -> &AstExpr {
            while let AstExprData::Paren(inner) = &e.data {
                e = inner;
            }
            e
        }
        fn constant(e: &AstExpr) -> Option<i128> {
            let e = unparen(e);
            match &e.data {
                AstExprData::Int(n)
                    if i32::try_from(*n).is_ok()
                        && e.expr_type
                            .as_deref()
                            .map_or(true, |t| t.prim == TypePrim::Int && !t.is_unsigned) =>
                {
                    Some(*n as i128)
                }
                AstExprData::Unary { op: 5, operand, .. } => constant(operand).map(|n| -n),
                AstExprData::Unary { op: 6, operand, .. } => constant(operand),
                _ => None,
            }
        }
        fn comparison(e: &AstExpr) -> Option<(&str, i32, i128)> {
            let AstExprData::Binary { op, left, right } = &unparen(e).data else {
                return None;
            };
            if !(8..=13).contains(op) {
                return None;
            }
            if let AstExprData::VarRef { name, .. } = &unparen(left).data {
                return Some((name, *op, constant(right)?));
            }
            if let AstExprData::VarRef { name, .. } = &unparen(right).data {
                let reversed = match *op {
                    8 => 9,
                    9 => 8,
                    10 => 11,
                    11 => 10,
                    n => n,
                };
                return Some((name, reversed, constant(left)?));
            }
            None
        }
        fn test(op: i32, x: i128, c: i128) -> bool {
            match op {
                8 => x < c,
                9 => x > c,
                10 => x <= c,
                11 => x >= c,
                12 => x == c,
                13 => x != c,
                _ => false,
            }
        }
        let AstExprData::Binary {
            op: logical @ (17 | 18),
            left,
            right,
        } = &e.data
        else {
            return;
        };
        let (Some((a, op_a, ca)), Some((b, op_b, cb))) = (comparison(left), comparison(right))
        else {
            return;
        };
        if a != b {
            return;
        }
        let Some(t) = self.lookup_scope_var_type(a) else {
            return;
        };
        if t.is_pointer
            || t.is_array
            || t.is_complex
            || t.is_unsigned
            || !matches!(
                t.prim,
                TypePrim::Int
                    | TypePrim::Long
                    | TypePrim::LongLong
                    | TypePrim::Float
                    | TypePrim::Double
            )
        {
            return;
        }
        let scale = if matches!(t.prim, TypePrim::Float | TypePrim::Double) {
            2
        } else {
            1
        };
        let (ca, cb) = (ca * scale, cb * scale);
        // Outside the thresholds and at either side of every boundary exhaust
        // the regions in which these two comparisons can change truth value.
        let points = [ca - 1, ca, ca + 1, cb - 1, cb, cb + 1];
        let always = points.iter().all(|&x| {
            if *logical == 17 {
                !(test(op_a, x, ca) && test(op_b, x, cb))
            } else {
                test(op_a, x, ca) || test(op_b, x, cb)
            }
        });
        if always {
            let message = if *logical == 17 {
                "non-overlapping comparisons always evaluate to false"
            } else {
                "overlapping comparisons always evaluate to true"
            };
            self.check_warning_over(e.line, e.col, e.end_line, e.end_col, message);
        }
    }

    fn check_unused_comparison(&mut self, e: &AstExpr) {
        if !self.wall || e.end_line == 0 {
            return;
        }
        let AstExprData::Binary { op, .. } = &e.data else {
            return;
        };
        let msg = match *op {
            8 | 9 | 10 | 11 => "relational comparison result unused",
            12 | 13 => "equality comparison result unused",
            _ => return,
        };
        self.check_warning_over(e.line, e.col, e.end_line, e.end_col, msg);
    }

    /// Record the value reads inside a call's CALLEE subtree, and nothing else.
    ///
    /// Deliberately NOT `check_expr`: that would also stamp the callee's
    /// `expr_type`, and codegen decides `.` vs `->` on struct field access from
    /// that. The checker's `*p` keeps the operand's pointer-ness (C deref
    /// semantics are not modelled), so type-checking a `(*s).member(...)`
    /// callee flipped the generated `((*s)).member(...)` into
    /// `((*s))->member(...)`. A read-only walk keeps the unused verdict honest
    /// (`s->fp(1)` reads `s`, clang agrees) with zero effect on codegen.
    fn register_callee_reads(&mut self, e: &AstExpr) {
        match &e.data {
            AstExprData::VarRef { name, .. } => self.mark_local_read(name),
            AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
                self.register_callee_reads(obj)
            }
            AstExprData::Unary { operand, .. } => self.register_callee_reads(operand),
            AstExprData::Paren(inner)
            | AstExprData::Boxed(inner)
            | AstExprData::Await { inner, .. } => self.register_callee_reads(inner),
            AstExprData::Cast { expr, .. } => self.register_callee_reads(expr),
            AstExprData::Subscript { object, key } => {
                self.register_callee_reads(object);
                self.register_callee_reads(key);
            }
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                self.mark_local_read(name);
                if let Some(inner) = callee {
                    self.register_callee_reads(inner);
                }
                for a in args {
                    self.register_callee_reads(a);
                }
            }
            AstExprData::Binary { left, right, .. } => {
                self.register_callee_reads(left);
                self.register_callee_reads(right);
            }
            AstExprData::Assign { target, value } => {
                self.register_callee_reads(target);
                self.register_callee_reads(value);
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.register_callee_reads(cond);
                self.register_callee_reads(then);
                self.register_callee_reads(else_);
            }
            AstExprData::Comma(items)
            | AstExprData::ArrayLit(items)
            | AstExprData::InitList(items) => {
                for item in items {
                    self.register_callee_reads(item);
                }
            }
            _ => {}
        }
    }

    fn register_assignment_target_reads(&mut self, e: &AstExpr) {
        match &e.data {
            AstExprData::VarRef { .. } => {}
            AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
                self.register_callee_reads(obj)
            }
            AstExprData::Subscript { object, key } => {
                self.register_callee_reads(object);
                self.register_callee_reads(key);
            }
            AstExprData::Unary { operand, .. } => self.register_callee_reads(operand),
            AstExprData::Paren(inner) => self.register_assignment_target_reads(inner),
            _ => {}
        }
    }

    /// An assignment target: a write. An otherwise-unread variable with a
    /// write is clang's `set but not used`, not `unused variable`.
    fn mark_local_written(&mut self, name: &str) {
        self.referenced_names.insert(name.to_string());
        if name.starts_with("__") {
            return;
        }
        for frame in self.local_uses.iter_mut() {
            for l in frame.iter_mut() {
                if l.name == name {
                    l.written = true;
                }
            }
        }
    }

    /// Report this scope's unread declarations, then pop the frame — clang's
    /// "report when the scope ends" shape. A body that called something
    /// unresolvable is left alone: a macro invocation looks exactly like that,
    /// and a macro BODY may name a local without passing it as an argument
    /// (`#define TRACE() printf("%d", counter)`), which would hide the read.
    fn finish_local_scope(&mut self) {
        let Some(frame) = self.local_uses.pop() else {
            return;
        };
        // The typedef frame always pairs with this one — pop it even when the
        // variable report stands down below.
        let typedefs = self.local_typedefs.pop().unwrap_or_default();
        if !self.wall || self.body_saw_unknown_callee {
            return;
        }
        // `unused typedef 'x'` (`-Wunused-local-typedef`): clang underlines the
        // alias name with a single `^` (measured: /tmp/td_probe.c line 8/9/13),
        // so the caret is a point, not the name's width.
        for t in typedefs {
            if t.used {
                continue;
            }
            self.check_warning(t.line, t.col, &format!("unused typedef '{}'", t.name));
        }
        for l in frame {
            if l.read {
                continue;
            }
            let msg = if l.written && !l.binding {
                format!("variable '{}' set but not used", l.name)
            } else {
                format!("unused variable '{}'", l.name)
            };
            if let Some((span, file)) = l.name_span.and_then(|span| {
                self.source_map
                    .as_ref()?
                    .registry()
                    .get(span.file)
                    .map(|file| (span, file.path.clone()))
            }) {
                let mut diagnostic = Diagnostic::warning(
                    file,
                    span.start_line as usize,
                    span.start_col as usize,
                    &msg,
                );
                diagnostic.end_col = Some(span.end_col as usize);
                self.warnings.push(diagnostic.to_plain());
                self.diagnostics.push(diagnostic);
            } else {
                self.check_warning_over(l.line, l.col, l.line, l.end_col, &msg);
            }
        }
    }

    /// Register a `ident:` label declared in this function body. Labels are
    /// function-scoped in C, so the frame is per body (not per block) and the
    /// verdict waits for the whole body (a `goto` may precede its label).
    fn note_label_def(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
    ) {
        let Some(frame) = self.label_frames.last_mut() else {
            return;
        };
        // A node with no source extent (`end_line == 0`) is synthesized by a
        // lowering pass (the pattern pass wraps arms in `goto`/label pairs).
        // Those labels are compiler machinery, not the author's, and a `goto`
        // of theirs is registered as a use below — reporting one would be
        // noise about code nobody wrote.
        if end_line == 0 {
            return;
        }
        frame.labels.push((name.to_string(), line, col, end_col));
    }

    /// Register a label reference: `goto name;` or an `asm goto` label list.
    fn note_label_use(&mut self, name: &str) {
        let Some(frame) = self.label_frames.last_mut() else {
            return;
        };
        if name.is_empty() {
            // `goto *p;` — tuzoc does not parse computed gotos today, but a
            // recovered/unsupported form must not turn every label in the body
            // into an "unused" false positive.
            frame.opaque = true;
        } else {
            frame.targeted.insert(name.to_string());
        }
    }

    /// Report labels this body declared and nothing targeted. Same macro
    /// hedge as [`Checker::finish_local_scope`]: an unresolvable callee may be
    /// a macro whose body does the `goto`.
    fn finish_label_scope(&mut self) {
        let Some(LabelFrame {
            labels,
            targeted,
            opaque,
        }) = self.label_frames.pop()
        else {
            return;
        };
        if !self.wall || opaque || self.body_saw_unknown_callee {
            return;
        }
        for (name, line, col, end_col) in labels {
            if targeted.contains(&name) {
                continue;
            }
            self.check_warning_over(
                line,
                col,
                line,
                end_col,
                &format!("unused label '{}'", name),
            );
        }
    }

    /// The single recording path. Resolves (file, line) through the SourceMap
    /// and stores a structured `Diagnostic`; the legacy flat strings are kept
    /// in sync for `last_error()`/`warnings` consumers.
    fn record(
        &mut self,
        severity: Severity,
        line: usize,
        col: usize,
        end_col: Option<usize>,
        msg: impl Into<cst::Message>,
    ) {
        let (file, real_line) = self.resolve_line(line);
        let mut d = Diagnostic::new(severity, file, real_line, col, msg);
        d.end_col = end_col;
        self.record_diagnostic(d);
    }

    fn record_diagnostic(&mut self, d: Diagnostic) {
        let severity = d.severity;
        self.diagnostics.push(d.clone());
        if severity == Severity::Error {
            self.has_error = true;
            self.error_count += 1;
            if self.error_msg.is_empty() {
                self.error_msg = d.to_plain();
            } else {
                self.error_msg = format!("{}\n{}", self.error_msg, d.to_plain());
            }
        } else if severity == Severity::Warning {
            self.warnings.push(d.to_plain());
        }
    }

    /// Resolves a flattened inline-buffer line to (file, source line) via the
    /// SourceMap; falls back to the raw line when no map is set.
    fn resolve_line(&self, line: usize) -> (String, usize) {
        if let Some(ref sm) = self.source_map {
            if !sm.is_empty() {
                let (file, real_line) = sm.locate(line);
                if !file.is_empty() {
                    return (file, real_line as usize);
                }
            }
        }
        (String::new(), line)
    }

    /// Does this diagnostic's line come from a Foundation source file
    /// (include/Foundation/*.tuzo)? The selector-visibility check stays
    /// silent there — umbrella inlining plus our own sources made every
    /// report from that path noise.
    fn is_foundation_source(&self, line: usize) -> bool {
        if let Some(ref sm) = self.source_map {
            if !sm.is_empty() {
                let (file, _) = sm.locate(line);
                return file.contains("/Foundation/") || file.starts_with("Foundation/");
            }
        }
        false
    }

    /// Is this a Foundation/object pointer type (id, instancetype, or a named
    /// class pointer like `NPString *`)? Used to reject bare C-string literals
    /// (`"..."`) where an NPString/object is expected — mirroring ObjC, where
    /// `NSLog(NSString *, ...)` rejects `const char *` at the C type level.
    fn is_object_type(t: &AstType) -> bool {
        if t.is_array || t.is_fn_ptr || t.is_function_type || t.is_block {
            return false;
        }
        match t.prim {
            TypePrim::Id | TypePrim::Instancetype => !t.is_pointer || t.subtype.is_none(),
            TypePrim::Named => {
                t.is_pointer
                    && !t
                        .subtype
                        .as_deref()
                        .is_some_and(|base| base.is_pointer || base.is_array)
            }
            _ => false,
        }
    }

    /// The class name behind an object-pointer type (`NPDictionary *` →
    /// "NPDictionary", generic args stripped). `id`/instancetype → None.
    fn named_class_of(t: &AstType) -> Option<String> {
        if !t.is_pointer || t.prim != TypePrim::Named {
            return None;
        }
        t.name
            .as_ref()
            .map(|n| n.split('<').next().unwrap_or(n).to_string())
    }

    /// Builtin C/ObjC type spellings → their real prim, mirroring the parser's
    /// type-specifier table. Generic arguments reach the checker as *source
    /// text* on class-name receivers (`[Box<int> make]` →
    /// `parse_generic_receiver_name`), and rendering `int` as `Named("int")`
    /// made `arg_type_ok` compare `Named` against `Int`: a reject whose
    /// message printed `'int' ... 'int'`. Unknown spellings (class names,
    /// typedefs such as `size_t`) still fall through to `Named` — never guess.
    fn builtin_prim_type(spelling: &str) -> Option<AstType> {
        let words: Vec<&str> = spelling
            .split_whitespace()
            .filter(|w| {
                !matches!(
                    *w,
                    "const" | "volatile" | "restrict" | "__restrict" | "__restrict__"
                )
            })
            .collect();
        let unsigned = words.iter().any(|w| *w == "unsigned");
        let bare: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| *w != "unsigned" && *w != "signed")
            .collect();
        let prim = match bare.as_slice() {
            // Bare `unsigned` / `signed` are their own prims, as in the parser.
            [] if unsigned => TypePrim::Unsigned,
            [] => TypePrim::Signed,
            ["void"] => TypePrim::Void,
            ["char"] => TypePrim::Char,
            ["short"] | ["short", "int"] => TypePrim::Short,
            ["int"] => TypePrim::Int,
            ["long"] | ["long", "int"] => TypePrim::Long,
            ["long", "long"] | ["long", "long", "int"] => TypePrim::LongLong,
            ["float"] => TypePrim::Float,
            ["double"] => TypePrim::Double,
            ["BOOL"] | ["bool"] => TypePrim::Bool,
            ["id"] => TypePrim::Id,
            ["Class"] => TypePrim::Class,
            ["SEL"] => TypePrim::Sel,
            ["instancetype"] => TypePrim::Instancetype,
            _ => return None,
        };
        let mut t = AstType::new(prim);
        t.is_unsigned = unsigned;
        t.is_signed_char = prim == TypePrim::Char && !unsigned && words.contains(&"signed");
        Some(t)
    }

    /// Parse a specialized class-name receiver spelling into its type:
    /// `Box<NPString *>` → Named "Box" with type_args [NPString *], pointer
    /// set (class-name receivers are class objects, but only the type_args
    /// matter here — substitution reads `type_args` and strips `<...>` for
    /// the base name). Bare names return None: no args, nothing to substitute.
    fn parse_generic_receiver_name(name: &str) -> Option<AstType> {
        let lt = name.find('<')?;
        let base = name[..lt].trim().to_string();
        if base.is_empty() {
            return None;
        }
        let end = name.rfind('>')?;
        if end < lt {
            return None;
        }
        let args_str = &name[lt + 1..end];
        let mut args = Vec::new();
        // Split top-level commas (depth-aware for nested generics).
        let mut depth = 0usize;
        let mut cur = String::new();
        for ch in args_str.chars() {
            match ch {
                '<' => {
                    depth += 1;
                    cur.push(ch);
                }
                '>' => {
                    depth = depth.saturating_sub(1);
                    cur.push(ch);
                }
                ',' if depth == 0 => {
                    args.push(cur.trim().to_string());
                    cur.clear();
                }
                _ => cur.push(ch),
            }
        }
        if !cur.trim().is_empty() {
            args.push(cur.trim().to_string());
        }
        if args.is_empty() {
            return None;
        }
        // Render each arg string into an AstType (pointer suffix / nested
        // generics), the same shapes codegen's parse_generic_type_string
        // accepts.
        let render = |s: &str| -> AstType {
            let s = s.trim();
            let (base, is_ptr) = match s.strip_suffix('*') {
                Some(b) => (b.trim().to_string(), true),
                None => (s.to_string(), false),
            };
            let mut t = if let Some(lt2) = base.find('<') {
                if base.ends_with('>') {
                    let outer = AstType::new(TypePrim::Named);
                    let mut t2 = outer;
                    t2.name = Some(base[..lt2].trim().to_string());
                    // Nested args keep their rendered spelling in the name;
                    // deep nesting is rare and the checker only needs
                    // element identity, not full structure.
                    t2.is_pointer = is_ptr;
                    t2
                } else {
                    let mut t2 = AstType::new(TypePrim::Named);
                    t2.name = Some(base.clone());
                    t2.is_pointer = is_ptr;
                    t2
                }
            } else {
                // Builtin spellings keep their real prim — as `Named` they
                // compare unequal to the scalar they name (see
                // builtin_prim_type).
                match Self::builtin_prim_type(&base) {
                    Some(mut t2) => {
                        t2.is_pointer = is_ptr;
                        t2
                    }
                    None => {
                        let mut t2 = AstType::new(TypePrim::Named);
                        t2.name = Some(base);
                        t2.is_pointer = is_ptr;
                        t2
                    }
                }
            };
            t.class_ref = t.name.clone();
            t
        };
        let mut t = AstType::new(TypePrim::Named);
        t.name = Some(base);
        t.class_ref = t.name.clone();
        t.is_pointer = true;
        t.type_args = args.iter().map(|a| render(a)).collect();
        Some(t)
    }

    /// `+`/`-` kinds of `selector` as declared by `class_name` or its
    /// superclass chain. None when no class in the chain declares it — the
    /// caller must stay silent then, never fall back to the global
    /// selector-keyed table (that is exactly the cross-class confusion this
    /// table exists to end).
    fn method_kinds_along_chain(&self, class_name: &str, selector: &str) -> Option<Vec<bool>> {
        let mut kinds = Vec::new();
        let mut cur = class_name.to_string();
        for _ in 0..32 {
            if let Some(k) = self
                .method_kinds_by_class
                .get(&cur)
                .and_then(|m| m.get(selector))
            {
                kinds.push(*k);
            }
            let sup = self
                .symtab
                .as_ref()
                .and_then(|st| st.find_class(&cur))
                .and_then(|c| match &c.data {
                    SymbolData::Class {
                        superclass: Some(s),
                        ..
                    } if !s.is_empty() => Some(s.clone()),
                    _ => None,
                });
            match sup {
                Some(s) => cur = s,
                None => break,
            }
        }
        if kinds.is_empty() {
            None
        } else {
            Some(kinds)
        }
    }

    fn is_member_use_in_unit(&self, line: usize) -> bool {
        self.source_map.as_ref().is_none_or(|map| map.locate(line).0 == self.primary_filename)
    }

    fn check_ivar_access(&mut self, class: &str, name: &str, location: (usize, usize, usize, usize)) {
        let (line, col, end_line, end_col) = location;
        if let Some((owner, access @ (MethodAccess::Internal, _))) = self.object_method_access.resolve_ivar(class, name) {
            if !self.object_method_access.permits(None, owner, access, self.is_member_use_in_unit(line)) {
                let message = format!("cannot access @internal instance variable '{owner}.{name}' outside its defining module");
                self.check_error_over(line, col, end_line, end_col, message);
            }
        }
    }

    /// The receiver's static class when it is statically known: a typed
    /// expression, a typed local/param, or (for a `+` send) a class-name
    /// receiver. None for `id` / protocol-qualified / unresolved receivers,
    /// where every class-scoped judgement must stay silent.
    fn receiver_static_class(&self, receiver: &AstExpr, is_class_method: bool) -> Option<String> {
        if let Some(t) = receiver.expr_type.as_ref() {
            if let Some(c) = Self::named_class_of(t) {
                return Some(c);
            }
        }
        if let AstExprData::VarRef { name, .. } = &receiver.data {
            if is_class_method
                && self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.find_class(name))
                    .is_some()
            {
                return Some(name.clone());
            }
            if let Some(t) = self.lookup_scope_var_type(name) {
                if let Some(c) = Self::named_class_of(&t) {
                    return Some(c);
                }
            }
        }
        None
    }

    /// Param types for `selector` as declared by `class_name` or its
    /// superclass chain. Returns None when no class in the chain declares the
    /// selector (the caller falls back to the global selector-keyed table).
    fn method_params_for_receiver(
        &self,
        class_name: &str,
        selector: &str,
    ) -> Option<Vec<Option<AstType>>> {
        let mut cur = class_name.to_string();
        for _ in 0..32 {
            if let Some(m) = self.method_params_by_class.get(&cur) {
                if let Some(v) = m.get(selector) {
                    return Some(v.clone());
                }
            }
            let sup = self
                .symtab
                .as_ref()
                .and_then(|st| st.find_class(&cur))
                .and_then(|c| match &c.data {
                    SymbolData::Class {
                        superclass: Some(s),
                        ..
                    } if !s.is_empty() => Some(s.clone()),
                    _ => None,
                });
            match sup {
                Some(s) => cur = s,
                None => return None,
            }
        }
        None
    }

    fn method_receiver_const_for_receiver(&self, class_name: &str, selector: &str) -> Option<bool> {
        let mut cur = class_name.to_string();
        for _ in 0..32 {
            if let Some(readonly) = self
                .method_receiver_const_by_class
                .get(&cur)
                .and_then(|methods| methods.get(selector))
            {
                return Some(*readonly);
            }
            let superclass = self
                .symtab
                .as_ref()
                .and_then(|st| st.find_class(&cur))
                .and_then(|class| match &class.data {
                    SymbolData::Class {
                        superclass: Some(name),
                        ..
                    } if !name.is_empty() => Some(name.clone()),
                    _ => None,
                });
            match superclass {
                Some(name) => cur = name,
                None => return None,
            }
        }
        None
    }

    fn check_receiver_const_overrides(&mut self, decl: &AstDecl) {
        let (
            Some(class),
            AstDeclData::Class {
                methods,
                properties,
                ..
            },
        ) = (&decl.name, &decl.data)
        else {
            return;
        };
        let Some(parent) = self
            .symtab
            .as_ref()
            .and_then(|st| st.find_class(class))
            .and_then(|sym| match &sym.data {
                SymbolData::Class { superclass, .. } => superclass.clone(),
                _ => None,
            })
        else {
            return;
        };
        let check = |this: &mut Self, member: &AstDecl, selector: &str| {
            if this.method_receiver_const_for_receiver(&parent, selector) == Some(true) {
                this.check_error(member.line, member.col, &format!(
                    "instance method '{selector}' overriding a receiver 'const' method must also declare receiver 'const'"
                ));
            }
        };
        for method in methods {
            if matches!(
                method.data,
                AstDeclData::Method {
                    is_class_method: false,
                    ..
                }
            ) && !method
                .attributes
                .iter()
                .any(|a| a == "__tuzo_receiver_const")
            {
                if let Some(selector) = &method.name {
                    check(self, method, selector);
                }
            }
        }
        for property in properties {
            if let (
                Some(name),
                AstDeclData::Property {
                    is_readonly,
                    is_dynamic: false,
                    ..
                },
            ) = (&property.name, &property.data)
            {
                let setter = Self::property_setter_selector(name);
                for selector in
                    std::iter::once(name.as_str()).chain(setter.as_deref().filter(|_| !is_readonly))
                {
                    if !self
                        .method_receiver_const_by_class
                        .get(class)
                        .is_some_and(|methods| methods.contains_key(selector))
                    {
                        check(self, property, selector);
                    }
                }
            }
        }
    }

    fn property_setter_selector(name: &str) -> Option<String> {
        let mut chars = name.chars();
        Some(format!(
            "set{}{}:",
            chars.next()?.to_uppercase(),
            chars.as_str()
        ))
    }

    fn check_const_setter(&mut self, receiver: &AstExpr, selector: &str, site: &AstExpr) {
        let Some(ty) = self.receiver_static_type(receiver) else {
            return;
        };
        if self.readonly_object_receiver(&ty)
            && !Self::named_class_of(&self.qualifier_conversion_type(&ty)).is_some_and(|name| {
                self.method_receiver_const_for_receiver(&name, selector) == Some(true)
            })
        {
            self.check_error_over(site.line, site.col, site.end_line, site.end_col, &format!(
                "cannot call instance method '{selector}' on a const-qualified receiver without a receiver 'const' declaration"
            ));
        }
    }

    fn readonly_object_receiver(&self, ty: &AstType) -> bool {
        let ty = self.qualifier_conversion_type(ty);
        if ty.is_pointer {
            let base = ty
                .subtype
                .as_deref()
                .map(|base| self.qualifier_conversion_type(base));
            base.as_ref()
                .is_none_or(|base| !base.is_pointer && !base.is_array)
                && (base.as_ref().is_some_and(|base| base.is_const)
                    || (ty.is_const && self.is_implicit_object_reference(&ty)))
        } else {
            matches!(ty.prim, TypePrim::Id | TypePrim::Instancetype) && ty.is_const
        }
    }

    // Binder represents `const Class` as a qualified implicit reference node.
    // An explicit `*` above that node is a separate pointer level.
    fn is_implicit_object_reference(&self, ty: &AstType) -> bool {
        ty.is_pointer
            && !ty.is_array
            && ty
                .subtype
                .as_deref()
                .is_none_or(|base| !base.is_pointer && !base.is_array)
            && ty.prim == TypePrim::Named
            && !ty.is_struct
            && (ty.class_ref.is_some()
                || ty.name.as_deref().is_some_and(|name| {
                    self.symtab
                        .as_ref()
                        .is_some_and(|st| st.find_class(name).is_some())
                }))
    }

    fn method_return_for_receiver(
        &self,
        class_name: &str,
        selector: &str,
        is_class_method: bool,
    ) -> Option<&AstType> {
        let mut key = (class_name.to_owned(), selector.to_owned(), is_class_method);
        for _ in 0..32 {
            if let Some(ty) = self.method_returns_by_class.get(&key) {
                return Some(ty);
            }
            let class = self.symtab.as_ref()?.find_class(&key.0)?;
            let SymbolData::Class {
                superclass: Some(parent),
                ..
            } = &class.data
            else {
                return None;
            };
            key.0.clone_from(parent);
        }
        None
    }

    fn method_tail_for_receiver(
        &self,
        class_name: &str,
        selector: &str,
        is_class_method: bool,
    ) -> Option<&(usize, AstType)> {
        let mut key = (class_name.to_owned(), selector.to_owned(), is_class_method);
        for _ in 0..32 {
            if let Some(tail) = self.method_tails_by_class.get(&key) {
                return tail.as_ref();
            }
            let class = self.symtab.as_ref()?.find_class(&key.0)?;
            let SymbolData::Class {
                superclass: Some(parent),
                ..
            } = &class.data
            else {
                return None;
            };
            key.0.clone_from(parent);
        }
        None
    }

    /// Does `class_name` (or any superclass) declare an instance method
    /// `selector`? Consults the per-class param table (same source the
    /// receiver-aware signature lookup uses) along the superclass chain.
    /// Returns None when the class itself is unknown (forward shell / other
    /// TU) — the caller must stay silent in that case.
    fn class_declares_selector(&self, class_name: &str, selector: &str) -> Option<bool> {
        let st = self.symtab.as_ref()?;
        if st.find_class(class_name).is_none() {
            return None; // unresolved class: cannot judge
        }
        // A class that exists here only as `@class X;` has no method set to
        // consult — its `@interface` lives in another TU. The symbol is present
        // (so the check above passes) but empty, which would otherwise read as
        // "declares nothing" and turn a legal send into a false positive. Not
        // visible is not the same as not declared.
        if self.forward_declared_classes.contains(class_name)
            && !self.visible_interface_classes.contains(class_name)
        {
            return None;
        }
        let mut cur = class_name.to_string();
        for _ in 0..32 {
            if self
                .method_params_by_class
                .get(&cur)
                .map(|m| m.contains_key(selector))
                .unwrap_or(false)
            {
                return Some(true);
            }
            let sup = st.find_class(&cur).and_then(|c| match &c.data {
                SymbolData::Class {
                    superclass: Some(s),
                    ..
                } if !s.is_empty() => Some(s.clone()),
                _ => None,
            });
            match sup {
                Some(s) => cur = s,
                None => return Some(false),
            }
        }
        Some(false)
    }

    /// Is `selector` declared anywhere in this unit — on any class (via the
    /// per-class table, which the binder also fills with protocol methods
    /// propagated into `@interface`) or in any `@protocol`? This is the last
    /// resort for receivers that have no static class chain to walk (`id`,
    /// `instancetype`, `id<P>`, forward-declared types). Only a selector that
    /// is declared *nowhere* is reported: with no class to consult, anything
    /// weaker would turn legal code into a false positive.
    fn selector_declared_anywhere(&self, selector: &str) -> bool {
        if self.method_param_decls.contains_key(selector) {
            return true;
        }
        // Protocol symbols store the binder's canonical selector spelling —
        // external parameter names concatenated, i.e. every colon dropped
        // (`taskAction:` → `taskAction`). Normalize before comparing; a
        // colon-stripped comparison also covers zero-parameter selectors,
        // which carry no colon in the first place.
        let flat: String = selector.chars().filter(|c| *c != ':').collect();
        if let Some(ref st) = self.symtab {
            for sym in &st.global.symbols {
                if let SymbolData::Protocol {
                    required_methods,
                    optional_methods,
                    ..
                } = &sym.data
                {
                    if required_methods.iter().any(|m| *m == flat)
                        || optional_methods.iter().any(|m| *m == flat)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Is `selector` really an ivar name on some class in this unit? Tuzo keeps
    /// the C bracket form usable for field access — `[obj _bodyX]` yields the
    /// ivar (an array there, whose `[0]` the next bracket subscripts). Such a
    /// send never dispatches through a vtable slot, so the receiver-visibility
    /// checks must not judge it by method visibility.
    fn selector_is_known_ivar(&self, selector: &str) -> bool {
        if let Some(ref st) = self.symtab {
            for sym in &st.global.symbols {
                if let SymbolData::Class { ivars, .. } = &sym.data {
                    if ivars.iter().any(|i| i == selector) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Does this receiver type carry a protocol qualification — either the
    /// explicit `id<P>` / `NPObject<P>` spelling (`protocol_refs` /
    /// `protocol_ref`) or an angle argument naming a known protocol
    /// (`NPObject<FSNodeProtocol>` parses through the generic-argument slot).
    /// Only these shapes *guarantee* the instance implements the protocol's
    /// methods, so only they may trust the `a_subclass_declares_selector`
    /// exemption. A plain superclass receiver (`NPDictionary *`) makes no such
    /// promise — its instance may be the base class, whose vtable slot is NULL.
    fn type_is_protocol_qualified(&self, t: &AstType) -> bool {
        if !t.protocol_refs.is_empty() || t.protocol_ref.is_some() {
            return true;
        }
        let st = match self.symtab.as_ref() {
            Some(st) => st,
            None => return false,
        };
        // Angle arguments live either in `type_args` or inline in the name
        // spelling (`NPObject<FSNodeProtocol>` arrives as
        // name = "NPObject<FSNodeProtocol>" — `named_class_of` strips it).
        // An argument naming a KNOWN protocol is the conformance bound the
        // exemption may trust; class arguments (`NPDictionary<NPString *, …>`)
        // promise element types, not methods, so they do not qualify.
        if t.type_args.iter().any(|a| {
            a.name
                .as_deref()
                .map(|n| st.find_protocol(n).is_some())
                .unwrap_or(false)
        }) {
            return true;
        }
        if let Some(name) = t.name.as_deref() {
            if let (Some(lt), Some(gt)) = (name.find('<'), name.rfind('>')) {
                if gt > lt {
                    return name[lt + 1..gt]
                        .split(',')
                        .any(|p| st.find_protocol(p.trim()).is_some());
                }
            }
        }
        false
    }

    /// Is `selector` declared on some class that derives from `class_name`?
    /// This is the downcast-safe-dispatch allowance, and it is gated: the
    /// receiver is typed as an ancestor, a subclass in this unit derives from
    /// it *and* declares the selector, **and** the receiver's static type is
    /// protocol-qualified (`NPObject<P> *` / `id<P> *`) so the instance is
    /// guaranteed to be a conformer. Sibling classes never qualify, so a
    /// `Mute *` sending `Talker`'s method stays an error — that shape is a
    /// bug, not dynamic dispatch.
    ///
    /// Without the gate, a plain `NPDictionary *` receiver sending
    /// `setObject:forKey:` (declared on the subclass `NPMutableDictionary`)
    /// slipped through and dispatched through a NULL vtable slot — a segfault
    /// at runtime, where ObjC rejects the same shape at compile time
    /// ("no visible @interface").
    fn a_subclass_declares_selector(
        &self,
        class_name: &str,
        selector: &str,
        receiver_protocol_qualified: bool,
    ) -> bool {
        if !receiver_protocol_qualified {
            return false;
        }
        let st = match self.symtab.as_ref() {
            Some(st) => st,
            None => return false,
        };
        for (decl_class, methods) in &self.method_params_by_class {
            if !methods.contains_key(selector) {
                continue;
            }
            let mut cur = decl_class.clone();
            for _ in 0..32 {
                if cur == class_name {
                    return true;
                }
                let sup = st.find_class(&cur).and_then(|c| match &c.data {
                    SymbolData::Class {
                        superclass: Some(s),
                        ..
                    } if !s.is_empty() => Some(s.clone()),
                    _ => None,
                });
                match sup {
                    Some(s) => cur = s,
                    None => break,
                }
            }
        }
        false
    }

    /// Selectors exempt from the receiver-class visibility check because they
    /// never dispatch through the receiver's own vtable slot:
    /// `respondsToSelector:` is a compiler pseudo-method lowered to a
    /// NULL-slot probe on the uniform vtable, and the rest are the
    /// runtime-implicit root methods codegen synthesizes for every class
    /// (the same set codegen's KVC collector excludes as "runtime/infra").
    fn is_vtable_exempt_selector(selector: &str) -> bool {
        matches!(
            selector,
            "respondsToSelector:"
                | "conformsToProtocol:"
                | "init"
                | "copy"
                | "mutableCopy"
                | "retain"
                | "release"
                | "autorelease"
                | "dealloc"
                | "class"
                | "description"
        )
    }

    /// Does EVERY declaration of `selector` agree on a plain C string
    /// (`char *` pointer) parameter at position `idx`? False when any
    /// declaration disagrees or has no such param — the conservative
    /// direction: mixed declarations (tt.tuzo's `objectForKey:(const char *)`
    /// vs NPDictionary's `objectForKey:(K)key`) must not turn a valid send
    /// into a false positive, same discipline as `method_kinds`.
    fn selector_param_all_cstr(&self, selector: &str, idx: usize) -> bool {
        match self.method_param_decls.get(selector) {
            Some(decls) if !decls.is_empty() => decls.iter().all(|params| {
                params
                    .get(idx)
                    .and_then(|p| p.as_ref())
                    .map_or(false, |t| t.prim == TypePrim::Char && t.is_pointer)
            }),
            _ => false,
        }
    }

    /// Reverse of the bare-C-string check: an `@"..."` object literal passed
    /// where a plain C string (`char *` / `const char *`) is expected compiles
    /// (the pointer just flows through) but reads the NPString object header
    /// as character data — silent garbage at runtime (probe:
    /// `stringWithUTF8String:@"bad"` printed junk). Mirrors clang's
    /// "incompatible pointer types sending 'NSString *' to parameter of type
    /// 'char *'". Only character pointers are rejected (conservative, zero
    /// false positives); `void *` and object params keep C-level tolerance.
    /// Fix hint: `[str UTF8String]` hands over the char data.
    fn check_atstring_to_cstr(&mut self, pt: &AstType, a: &AstExpr) {
        if matches!(a.data, AstExprData::AtString(_)) && pt.prim == TypePrim::Char && pt.is_pointer
        {
            self.check_error_over(a.line, a.col, a.end_line, a.end_col,
                "cannot pass an @\"...\" object where a C string ('char *') is expected — use [str UTF8String]");
        }
    }

    // ─── C17 cast diagnostics (6.5.4 / 6.3.2.3) ─────────────────────────
    //
    // Pointer width is assumed 64 bits (LP64 — hosted ARM64 and bare-metal
    // ARM64 share this assumption); 32-bit targets would narrow which casts
    // warn (corpus-phase TODO, same metric as the plan doc).

    /// Pointer-like operands for the cast family: pointer declarators and
    /// the pointer-flavored ObjC primitives (`id`/`Class`/`SEL` carry their
    /// star inside the primitive spelling, not `is_pointer`).
    fn is_pointer_like(t: &AstType) -> bool {
        t.is_pointer || matches!(t.prim, TypePrim::Id | TypePrim::Class | TypePrim::Sel)
    }

    /// Targets a C23 `nullptr_t` value converts to (6.3.2.3p2, 7.21.2):
    /// every pointer type plus `_Bool`. Block pointers are not flagged
    /// `is_pointer` by the parser, so they need their own arm.
    fn nullptr_converts_to(t: &AstType) -> bool {
        Self::is_pointer_like(t) || t.is_block || t.prim == TypePrim::Bool
    }

    /// A target the front end cannot resolve far enough to judge a
    /// `nullptr_t` conversion: a plain `Named` spelling may be a typedef to a
    /// pointer (`typedef void *Handle;`), and generic `T` is substituted only
    /// for container uses. Treating these as incompatible rejected
    /// `Handle h = nullptr;`, which clang accepts — never guess.
    fn nullptr_target_unknown(t: &AstType) -> bool {
        (t.prim == TypePrim::Named && !t.is_struct && t.tag == TagKind::None && !t.is_pointer)
            || t.prim == TypePrim::Param
    }

    /// `nullptr_t` to this target is a diagnosed incompatibility (6.3.2.3p2),
    /// as opposed to legal pointer/`_Bool` conversion or an unknown spelling.
    fn nullptr_incompatible_with(t: &AstType) -> bool {
        !Self::nullptr_converts_to(t) && !Self::nullptr_target_unknown(t)
    }

    // Clang SemaDeclAttr.cpp::handleNonNullAttr checks the resolved parameter type.
    fn is_nonnull_pointer_type(&self, t: &AstType) -> bool {
        let t = self.qualifier_conversion_type(t);
        Self::is_pointer_like(&t) || t.is_block || t.is_fn_ptr || t.is_array || t.is_function_type
    }

    fn is_known_null_argument(&self, expr: &AstExpr) -> bool {
        match &expr.data {
            AstExprData::Paren(inner) => self.is_known_null_argument(inner),
            AstExprData::Cast { target_type, expr }
                if self.is_nonnull_pointer_type(target_type) =>
            {
                self.is_known_null_argument(expr)
            }
            _ => {
                Self::is_null_pointer_constant(expr)
                    || expr.expr_type.as_deref().is_some_and(|ty| ty.is_nullptr_t)
            }
        }
    }

    /// C23 `nullptr` return conversion (6.3.2.3p2). Only `nullptr_t`
    /// expressions are judged — general return compatibility is out of this
    /// slice. Clang 21 wording:
    ///   returning 'nullptr_t' from a function with incompatible result type 'int'
    ///   void function 'f' should not return a value
    fn check_nullptr_return(&mut self, e: &AstExpr) {
        let Some(rt) = self.current_return_type.clone() else {
            return;
        };
        if !e.expr_type.as_deref().is_some_and(|t| t.is_nullptr_t)
            || !Self::nullptr_incompatible_with(&rt)
        {
            return;
        }
        let msg = if rt.prim == TypePrim::Void && !rt.is_pointer {
            format!(
                "void function '{}' should not return a value",
                self.current_method.as_deref().unwrap_or("function")
            )
        } else {
            format!(
                "returning 'nullptr_t' from a function with incompatible result type '{}'",
                Self::type_display(&rt)
            )
        };
        self.check_error_over(e.line, e.col, e.end_line, e.end_col, &msg);
    }

    /// Integer primaries for the cast family (excludes pointer/block/array/
    /// struct spellings). `BOOL` is a 4-byte integer here; typedef'd sugar
    /// spellings keep their names — corpus phase measures clang's rendering.
    fn is_integral_type(t: &AstType) -> bool {
        if Self::is_pointer_like(t) || t.is_block || t.is_array || t.is_struct {
            return false;
        }
        matches!(
            t.prim,
            TypePrim::Char
                | TypePrim::Short
                | TypePrim::Int
                | TypePrim::Long
                | TypePrim::LongLong
                | TypePrim::Bool
                | TypePrim::Signed
                | TypePrim::Unsigned
        )
    }

    /// Bit width of the integer primaries. `-1` width = not integral here.
    fn integral_bit_width(t: &AstType) -> i32 {
        match t.prim {
            TypePrim::Char => 8,
            TypePrim::Short => 16,
            TypePrim::Int | TypePrim::Bool | TypePrim::Signed | TypePrim::Unsigned => 32,
            TypePrim::Long | TypePrim::LongLong => 64,
            _ => -1,
        }
    }

    /// C23 enum underlying types must name a non-bit-precise integer type (6.7.3.3).
    fn is_integral_underlying(t: &AstType, typedefs: &HashMap<String, AstType>) -> bool {
        if t.is_pointer || t.is_fn_ptr || t.is_block || t.is_array || t.is_struct {
            return false;
        }
        // 6.7.3.3p5: the underlying type may not be a bit-precise integer type.
        if t.is_bitint {
            return false;
        }
        match t.prim {
            TypePrim::Char
            | TypePrim::Short
            | TypePrim::Int
            | TypePrim::Long
            | TypePrim::LongLong
            | TypePrim::Bool
            | TypePrim::Signed
            | TypePrim::Unsigned => true,
            TypePrim::Named => {
                let Some(name) = t.name.as_deref() else {
                    return false;
                };
                let Some(alias) = typedefs.get(name) else {
                    return true;
                };
                if alias.prim == TypePrim::Named && alias.name.as_deref() == Some(name) {
                    return true;
                }
                Self::is_integral_underlying(alias, typedefs)
            }
            _ => false,
        }
    }

    /// Width used for the enumerator representability rule. Clang accepts a
    /// value iff it fits the underlying type's N-bit two's-complement range
    /// (`-128..255` for `unsigned char`); `None` for an unresolved typedef.
    fn underlying_integer_shape(
        t: &AstType,
        typedefs: &HashMap<String, AstType>,
    ) -> Option<(u32, bool)> {
        if t.prim == TypePrim::Named {
            let alias = typedefs.get(t.name.as_deref()?)?;
            return Self::underlying_integer_shape(alias, typedefs);
        }
        Some((
            match t.prim {
                TypePrim::Char => 8,
                TypePrim::Short => 16,
                TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned => 32,
                TypePrim::Long | TypePrim::LongLong => 64,
                TypePrim::Bool => 1,
                _ => return None,
            },
            t.is_unsigned || t.prim == TypePrim::Bool,
        ))
    }

    fn enum_value_fits(value: i64, source_unsigned: bool, bits: u32, unsigned: bool) -> bool {
        if source_unsigned {
            let value = value as u64;
            let value_bits = 64 - value.leading_zeros();
            value_bits <= bits - u32::from(!unsigned)
        } else if value < 0 {
            129 - ((!i128::from(value) as u128).leading_zeros()) <= bits
        } else {
            let value_bits = 128 - (value as u128).leading_zeros();
            value_bits <= bits - u32::from(!unsigned)
        }
    }

    fn same_underlying_type(
        left: &AstType,
        right: &AstType,
        typedefs: &HashMap<String, AstType>,
        depth: usize,
    ) -> bool {
        if depth > 32 {
            return false;
        }
        if left.prim == TypePrim::Named {
            if let Some(alias) = left.name.as_deref().and_then(|name| typedefs.get(name)) {
                return Self::same_underlying_type(alias, right, typedefs, depth + 1);
            }
        }
        if right.prim == TypePrim::Named {
            if let Some(alias) = right.name.as_deref().and_then(|name| typedefs.get(name)) {
                return Self::same_underlying_type(left, alias, typedefs, depth + 1);
            }
        }
        left.prim == right.prim
            && left.is_unsigned == right.is_unsigned
            && left.is_signed_char == right.is_signed_char
            && left.is_bitint == right.is_bitint
            && left.bitint_width == right.bitint_width
            && left.is_pointer == right.is_pointer
            && left.is_array == right.is_array
            && (left.prim != TypePrim::Named || left.name == right.name)
    }

    /// C spelling of an enum underlying type for diagnostics. `type_display`
    /// drops the `unsigned` prefix from primitive spellings, which would turn
    /// `unsigned char` into `char` in these messages.
    fn underlying_display(t: &AstType) -> String {
        if t.is_bitint {
            let width = t
                .bitint_width_text
                .clone()
                .or_else(|| t.bitint_width.map(|w| w.to_string()))
                .unwrap_or_default();
            return format!("_BitInt({})", width);
        }
        let base = match t.prim {
            TypePrim::Char => "char",
            TypePrim::Short => "short",
            TypePrim::Int => "int",
            TypePrim::Long => "long",
            TypePrim::LongLong => "long long",
            // C23 spells the type `bool`; clang reports it that way.
            TypePrim::Bool => "bool",
            _ => return Self::type_display(t),
        };
        if t.is_unsigned && t.prim != TypePrim::Bool {
            format!("unsigned {}", base)
        } else {
            base.to_string()
        }
    }

    /// Spell a type in pointer position the way clang does in this family's
    /// messages: `void *` always carries its star; `id`/`Class`/`SEL` are
    /// pointer-spelled primitives; everything else goes through the shared
    /// type display (which appends ` *` for `is_pointer`).
    fn cast_pointer_spelling(t: &AstType) -> String {
        match t.prim {
            TypePrim::Void => "void *".to_string(),
            TypePrim::Id => "id".to_string(),
            TypePrim::Class => "Class".to_string(),
            TypePrim::Sel => "SEL".to_string(),
            _ => Self::type_display(t),
        }
    }

    /// Integer constants are exempt: clang stays silent on `(char *)123`
    /// (probe-measured — literals are the deliberate escape hatch for
    /// sentinel addresses).
    fn is_int_literal_expr(e: &AstExpr) -> bool {
        match &e.data {
            AstExprData::Int(_)
            | AstExprData::Char(_)
            | AstExprData::Bool(_)
            | AstExprData::Float(_)
            | AstExprData::FloatRaw(_) => true,
            AstExprData::Paren(inner) => Self::is_int_literal_expr(inner),
            _ => false,
        }
    }

    // ─── C17 6.5.2.2 call family / 6.5.16 assignment family / 6.8.4.2
    //     switch family ──────────────────────────────────────────────────
    //
    // All three land clang-measured wording/severity. Shared gates first —
    // synthesized spans and Foundation's own sources stay silent, exactly
    // like the cast family above.
    fn family_span_gates(&self, line: usize, end_line: usize, end_col: usize) -> bool {
        if end_line == 0 || end_col == 0 {
            return true;
        }
        if self.is_foundation_source(line) {
            return true;
        }
        false
    }

    /// Does the type name resolve to a known `enum` in this TU? Enum-typed
    /// switch subjects are legal integer-ish subjects (switch exhaustiveness
    /// is a separate, already-shipped check).
    fn is_enum_type(&self, t: &AstType) -> bool {
        t.tag == TagKind::Enum
            || t.name.as_ref().is_some_and(|n| {
                self.enum_members.contains_key(n) || self.enum_alias_tags.contains_key(n)
            })
    }

    // ─── call family (C17 6.5.2.2) ──────────────────────────────────────
    //
    // clang-measured (probe_call / probe2 / probe3, clang 18, LP64):
    //   `too few arguments to function call, expected 2, have 1`      error, caret at `)`
    //   `too many arguments to function call, expected 3, have 4`     error, caret at `)`
    //   `too many arguments to function call, expected single argument 'a',
    //      have 2 arguments`                                          error (1-param fns quote the name)
    //   `called object type 'int' is not a function or function pointer` error, caret at `(`
    //   `call to undeclared function 'f'; ISO C99 and later do not support
    //      implicit function declarations`                            error, caret at name
    fn check_call_family(&mut self, e: &AstExpr) {
        if Self::family_span_gates(self, e.line, e.end_line, e.end_col) {
            return;
        }
        let AstExprData::FuncCall {
            name, args, callee, ..
        } = &e.data
        else {
            return;
        };
        let arg_count = args.len();
        let callee_type = match callee {
            Some(callee) => callee.expr_type.as_deref().cloned(),
            None => self.lookup_scope_var_type(name),
        };
        if let Some(ty) = callee_type.as_ref().and_then(|ty| self.callable_type(ty)) {
            let mut params = ty.block_params.as_deref();
            for arg in args {
                let Some(param) = params else { break };
                self.check_pointer_qualifier_conversion(param, arg, "passing");
                params = param.next.as_deref();
            }
            return;
        }
        let name = name.clone();
        let args = args.as_slice();
        // Callee-expression calls (`d.fn(9)` — a member function pointer,
        // chained calls): no spelled name, the callee is checked recursively
        // and the name-based undeclared test cannot apply.
        if name.is_empty() {
            return;
        }
        // Innermost-name-wins: a local/param/global of the same name shadows
        // any function. Blocks (direct or typedef-aliased) and fn pointers
        // are proper callees (skip); everything else fails the "called
        // object" test in C.
        if let Some(ty) = self.lookup_scope_var_type(&name) {
            if ty.is_block || ty.is_fn_ptr {
                return;
            } // proper block invocation
            if ty.prim == TypePrim::Named
                && ty
                    .name
                    .as_ref()
                    .is_some_and(|n| self.block_alias_names.contains(n))
            {
                return; // block invocation through a typedef alias
            }
            self.check_error(
                e.line,
                e.col + name.len(),
                &format!(
                    "called object type '{}' is not a function or function pointer",
                    Self::type_display(&ty)
                ),
            );
            return;
        }
        if name == "__builtin_unreachable" {
            if arg_count != 0 {
                self.check_error_over(
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "`__builtin_unreachable` requires no arguments",
                );
            }
            return;
        }
        if matches!(name.as_str(), "__builtin_expect" | "__builtin_clzll") {
            let (arity, arity_message, parameter_type) = if name == "__builtin_clzll" {
                (
                    1,
                    "`__builtin_clzll` requires exactly one argument",
                    "unsigned long long",
                )
            } else {
                (
                    2,
                    "`__builtin_expect` requires exactly two arguments",
                    "long",
                )
            };
            if arg_count != arity {
                self.check_error_over(e.line, e.col, e.end_line, e.end_col, arity_message);
                return;
            }
            for (index, arg) in args.iter().enumerate() {
                let mut operand = arg;
                while let AstExprData::Paren(inner) = &operand.data {
                    operand = inner;
                }
                let ty = match &operand.data {
                    AstExprData::FuncCall {
                        name, callee: None, ..
                    } => self
                        .function_returns
                        .get(name)
                        .and_then(Option::as_ref)
                        .or(arg.expr_type.as_deref()),
                    AstExprData::VarRef { .. }
                    | AstExprData::Cast { .. }
                    | AstExprData::String(_)
                    | AstExprData::AtString(_)
                    | AstExprData::Unary { op: 4, .. } => arg.expr_type.as_deref(),
                    // The loose typer can preserve pointer types through dereference or negation.
                    _ => None,
                };
                if operand.kind == AstExprKind::Nullptr
                    || ty.is_some_and(|ty| self.expect_arg_incompatible(ty))
                {
                    self.check_error_over(
                        arg.line, arg.col, arg.end_line, arg.end_col,
                        &format!("argument {} to `{name}` is incompatible with parameter type '{parameter_type}'", index + 1),
                    );
                }
            }
            return;
        }
        let Some(expected_types) = self.function_params.get(&name).cloned() else {
            // Lowered runtime calls and known C-library functions cannot hide
            // reads of caller locals the way an opaque user macro can.
            if name.starts_with("__tuzo")
                || name.starts_with("tuzo_")
                || matches!(
                    name.as_str(),
                    "NPLog" | "__NPLogv" | "NPPrintf" | "NPPrintln" | "NPScanf"
                )
                || Self::c_stdlib_declares(self, &name)
                || self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.lookup(&name))
                    .is_some_and(|sym| matches!(sym.data, SymbolData::Function { .. }))
            {
                return;
            }
            // Unused family: an unresolved callee is exactly what a macro
            // invocation looks like, and a macro BODY may name a local without
            // passing it as an argument — the read is then invisible in the
            // AST. Record the hazard so this body's unused reports stand down
            // (see finish_local_scope).
            self.body_saw_unknown_callee = true;
            self.unit_saw_unknown_callee = true;
            // Not a declared function → callee type/declaration checks.
            if name.starts_with("__") || name.starts_with("tuzo_") || name.starts_with('&') {
                return; // compiler-internal namespace, never diagnose
            }
            // C11 atomics are object-like macros in <stdatomic.h>, so the AST
            // sees a call to an unresolved name. The TUIR builder names the
            // capability (`atomic_*` / `_Atomic`, C5a) rather than treating it
            // as an external function.
            if name.starts_with("atomic_")
                && self.included_c_headers.iter().any(|h| h == "stdatomic.h")
            {
                return;
            }
            if let Some(ref st) = self.symtab {
                if st.lookup(&name).is_some() {
                    return;
                }
            }
            // A block ivar invoked directly (`_body()`): clang accepts calling
            // a block-typed ivar of the enclosing class. The ivar list is
            // name-only here, so blockness cannot be confirmed — stay silent
            // rather than risk a false "undeclared function" (missing a call
            // on a non-block ivar is acceptable; flagging a real block call
            // is not).
            if self.is_local_var(&name) {
                return;
            }
            // Passthrough headers and quoted includes declare functions the
            // AST never saw (escape hatch, not the normal channel — §1 决策).
            // The quoted-include escape hatch is un-auditable in total, so it
            // disables the check for this TU; angle headers are gated through
            // the curated C17-library table.
            if self.has_quoted_c_include || Self::c_stdlib_declares(self, &name) {
                return;
            }
            self.check_error(e.line, e.col, cst::i18n::undeclared_function_call(&name));
            return;
        };
        if Self::refs_tuzo_synth(e) {
            return;
        }
        for (arg, param) in args.iter().zip(&expected_types) {
            if let Some(param) = param {
                self.check_pointer_qualifier_conversion(param, arg, "passing");
            }
        }
        let is_variadic = *self.function_variadic.get(&name).unwrap_or(&false);
        let typed_tail = self.function_typed_variadic.get(&name).cloned();
        if let Some(tail_type) = typed_tail.as_ref() {
            self.check_typed_tail_arguments(tail_type, args.iter().skip(expected_types.len()));
        }
        if expected_types.is_empty() && arg_count == 1 {
            // Ambiguous empty signature (parser dropped the parameter chain):
            // stay silent rather than guess.
            return;
        }
        // Caret at the closing parenthesis — measured on three shapes.
        let caret = if e.end_line == e.line {
            e.end_col.saturating_sub(1)
        } else {
            e.end_col
        };
        if arg_count < expected_types.len() {
            self.check_error(
                e.end_line,
                caret,
                &format!(
                    "too few arguments to function call, expected {}, have {}",
                    expected_types.len(),
                    arg_count
                ),
            );
        } else if arg_count > expected_types.len() && !is_variadic && typed_tail.is_none() {
            if expected_types.len() == 1 {
                let pname = self
                    .function_param_names
                    .get(&name)
                    .and_then(|v| v.first())
                    .and_then(|p| p.clone())
                    .unwrap_or_else(|| "the parameter".to_string());
                self.check_error(e.end_line, caret, &format!(
                    "too many arguments to function call, expected single argument '{}', have {} arguments",
                    pname, arg_count));
            } else {
                self.check_error(
                    e.end_line,
                    caret,
                    &format!(
                        "too many arguments to function call, expected {}, have {}",
                        expected_types.len(),
                        arg_count
                    ),
                );
            }
        }
        // C23 6.3.2.3p2: a `nullptr_t` argument converts to pointer and
        // `_Bool` parameters only. Clang 21:
        //   passing 'nullptr_t' to parameter of incompatible type 'int'
        let nonnull_indices = self.gnu_nonnull_params.get(&name).cloned();
        for (index, arg) in args.iter().enumerate() {
            let parameter_type = expected_types.get(index).and_then(Option::as_ref);
            let requires_nonnull = match &nonnull_indices {
                Some(Some(selected)) => selected.contains(&index),
                Some(None) => parameter_type
                    .or_else(|| {
                        (is_variadic && index >= expected_types.len())
                            .then_some(arg.expr_type.as_deref())
                            .flatten()
                    })
                    .is_some_and(|ty| self.is_nonnull_pointer_type(ty)),
                None => false,
            };
            if requires_nonnull && self.is_known_null_argument(arg) {
                self.check_warning_over(
                    arg.line,
                    arg.col,
                    arg.end_line,
                    arg.end_col,
                    "null passed to a callee that requires a non-null argument",
                );
            }
            if let Some(pt) = parameter_type {
                if arg.expr_type.as_deref().is_some_and(|t| t.is_nullptr_t)
                    && Self::nullptr_incompatible_with(pt)
                {
                    self.check_error_over(
                        arg.line,
                        arg.col,
                        arg.end_line,
                        arg.end_col,
                        cst::i18n::pass_incompatible_nullptr(Self::type_display(pt)),
                    );
                }
            }
        }
    }

    fn expect_arg_incompatible(&self, ty: &AstType) -> bool {
        let mut ty = ty;
        let mut aliases = std::collections::HashSet::new();
        loop {
            if ty.is_pointer
                || ty.is_array
                || ty.is_fn_ptr
                || ty.is_function_type
                || ty.is_block
                || ty.is_nullptr_t
                || matches!(ty.prim, TypePrim::Void | TypePrim::Id)
            {
                return true;
            }
            if ty.is_struct {
                return ty.tag == TagKind::Struct || ty.tag == TagKind::Union;
            }
            let Some(alias) = ty.name.as_deref().filter(|_| ty.prim == TypePrim::Named) else {
                return false;
            };
            let Some(underlying) = self.typedef_alias_types.get(alias) else {
                return false;
            };
            if !aliases.insert(alias) {
                return false;
            }
            ty = underlying;
        }
    }

    // The unevaluated operand is not visited by the ordinary call checks.
    fn check_builtin_calls_in_sizeof(&mut self, e: &AstExpr) {
        if matches!(&e.data, AstExprData::FuncCall { name, callee: None, .. }
            if matches!(name.as_str(), "__builtin_expect" | "__builtin_unreachable" | "__builtin_clzll"))
        {
            let mut checked = e.clone();
            self.in_clone_eval += 1;
            self.check_expr(&mut checked);
            self.in_clone_eval -= 1;
            self.check_call_family(&checked);
        }
        match &e.data {
            AstExprData::Unary { operand, .. }
            | AstExprData::Paren(operand)
            | AstExprData::Cast { expr: operand, .. }
            | AstExprData::Sizeof {
                expr: Some(operand),
                ..
            } => {
                self.check_builtin_calls_in_sizeof(operand);
            }
            AstExprData::Binary { left, right, .. } => {
                self.check_builtin_calls_in_sizeof(left);
                self.check_builtin_calls_in_sizeof(right);
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.check_builtin_calls_in_sizeof(cond);
                self.check_builtin_calls_in_sizeof(then);
                self.check_builtin_calls_in_sizeof(else_);
            }
            AstExprData::Comma(exprs) => {
                for expr in exprs {
                    self.check_builtin_calls_in_sizeof(expr);
                }
            }
            AstExprData::Subscript { object, key } => {
                self.check_builtin_calls_in_sizeof(object);
                self.check_builtin_calls_in_sizeof(key);
            }
            AstExprData::FuncCall { callee, args, .. } => {
                if let Some(callee) = callee {
                    self.check_builtin_calls_in_sizeof(callee);
                }
                for arg in args {
                    self.check_builtin_calls_in_sizeof(arg);
                }
            }
            AstExprData::MsgSend { receiver, args, .. } => {
                self.check_builtin_calls_in_sizeof(receiver);
                for arg in args {
                    self.check_builtin_calls_in_sizeof(arg);
                }
            }
            AstExprData::Assign { target, value } => {
                self.check_builtin_calls_in_sizeof(target);
                self.check_builtin_calls_in_sizeof(value);
            }
            _ => {}
        }
    }

    fn check_call_family_deep(&mut self, e: &AstExpr) {
        self.check_overlap_comparison(e);
        if let AstExprData::FuncCall { .. } = &e.data {
            self.check_call_family(e);
        }
        match &e.data {
            AstExprData::Unary { operand, .. }
            | AstExprData::Paren(operand)
            | AstExprData::Cast { expr: operand, .. } => {
                self.check_call_family_deep(operand);
            }
            AstExprData::Binary { left, right, .. } => {
                self.check_call_family_deep(left);
                self.check_call_family_deep(right);
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.check_call_family_deep(cond);
                self.check_call_family_deep(then);
                self.check_call_family_deep(else_);
            }
            AstExprData::Comma(exprs) => {
                for ex in exprs {
                    self.check_call_family_deep(ex);
                }
            }
            AstExprData::Subscript { object, key, .. } => {
                self.check_call_family_deep(object);
                self.check_call_family_deep(key);
            }
            AstExprData::FuncCall { callee, args, .. } => {
                if let Some(c) = callee {
                    self.check_call_family_deep(c);
                }
                for a in args {
                    self.check_call_family_deep(a);
                }
            }
            AstExprData::MsgSend { receiver, args, .. } => {
                self.check_call_family_deep(receiver);
                for a in args {
                    self.check_call_family_deep(a);
                }
            }
            AstExprData::Assign { target, value } => {
                self.check_call_family_deep(target);
                self.check_call_family_deep(value);
            }
            AstExprData::Sizeof {
                expr: Some(operand),
                ..
            } => {
                self.check_builtin_calls_in_sizeof(operand);
            }
            _ => {}
        }
    }

    // ─── assignment family (C17 6.5.16) ─────────────────────────────────
    //
    // clang-measured (probe_assign / probe2 / probe_objc.m):
    //   const target            error `cannot assign to variable 'cp' with
    //                             const-qualified type 'int *const'`
    //   cast target             error `assignment to cast is illegal, lvalue
    //                             casts are not supported`
    //   ptr ↔ ptr mismatch      WARN  `incompatible pointer types assigning
    //                             to 'char *' from 'int *'`
    //   int → ptr (variable)    error `incompatible integer to pointer
    //                             conversion assigning to 'int *' from 'int';
    //                             take the address with &`
    //   ptr → int (plain value) error `incompatible pointer to integer
    //                             conversion assigning to 'int' from 'int *';
    //                             dereference with *`
    //   ptr → int (&value)      same, but hint `remove &`
    //   struct ← builtin/other  error `assigning to 'struct A' from
    //                             incompatible type 'int'`
    // Silent by measurement: `void *` both ways, 0/nil literal → pointer,
    // id/Class/SEL/instancetype/NPObject* wildcards, child-class value into
    // parent-class target (obj_wildcard_cast parity with codegen Phase 0).
    // Clang SemaDecl.cpp, getTypeName: bind an ordinary type name in its declaration scope.
    fn bind_local_typedef(&self, ty: &AstType) -> Option<AstType> {
        if ty.prim != TypePrim::Named
            || ty.tag != TagKind::None
            || ty.is_pointer
            || ty.is_array
            || ty.is_struct
            || ty.is_fn_ptr
            || ty.is_block
            || ty.is_function_type
            || ty.typeof_type.is_some()
            || ty.typeof_expr.is_some()
        {
            return None;
        }
        let name = ty.name.as_deref()?;
        let mut bound = self
            .local_typedefs
            .iter()
            .rev()
            .find_map(|scope| scope.iter().rev().find(|alias| alias.name == name))?
            .ty
            .clone()?;
        bound.is_const |= ty.is_const;
        bound.is_volatile |= ty.is_volatile;
        bound.is_restrict |= ty.is_restrict;
        bound.is_atomic |= ty.is_atomic;
        Some(bound)
    }

    fn qualifier_conversion_type(&self, ty: &AstType) -> AstType {
        let mut ty = ty.clone();
        let mut seen = std::collections::HashSet::new();
        let (mut is_const, mut is_volatile, mut is_restrict) = (false, false, false);
        let mut strip_qualifiers = false;
        while ty.prim == TypePrim::Named
            && !ty.is_pointer
            && !ty.is_array
            && !ty.is_struct
            && !ty.is_fn_ptr
            && !ty.is_block
            && !ty.is_function_type
        {
            let operand = ty
                .typeof_type
                .as_deref()
                .or_else(|| ty.typeof_expr.as_deref()?.expr_type.as_deref());
            let underlying = if let Some(operand) = operand {
                operand
            } else {
                let Some(name) = ty.name.as_deref() else {
                    break;
                };
                let Some(alias) = self.typedef_alias_types.get(name) else {
                    break;
                };
                if !seen.insert(name.to_owned()) {
                    break;
                }
                alias
            };
            if !strip_qualifiers {
                is_const |= ty.is_const;
                is_volatile |= ty.is_volatile;
                is_restrict |= ty.is_restrict;
                strip_qualifiers = ty.typeof_unqual;
            }
            ty = underlying.clone();
        }
        ty.is_const = is_const || (!strip_qualifiers && ty.is_const);
        ty.is_volatile = is_volatile || (!strip_qualifiers && ty.is_volatile);
        ty.is_restrict = is_restrict || (!strip_qualifiers && ty.is_restrict);
        ty
    }

    // Clang SemaExpr.cpp, BuildResolvedCallExpr: inspect only the immediate pointee.
    fn callable_type(&self, ty: &AstType) -> Option<AstType> {
        let ty = self.qualifier_conversion_type(ty);
        if ty.is_fn_ptr || ty.is_function_type {
            return Some(ty);
        }
        if !ty.is_pointer || ty.is_array || ty.is_block {
            return None;
        }
        let pointee = self.qualifier_conversion_type(ty.subtype.as_deref()?);
        pointee.is_function_type.then_some(pointee)
    }

    // Clang SemaExpr.cpp, checkConditionalPointerCompatibility: merge immediate pointee CVR qualifiers.
    fn conditional_pointer_type(&self, lhs: &AstType, rhs: &AstType) -> Option<AstType> {
        let pointee = |ty: &AstType| {
            let ty = self.qualifier_conversion_type(ty);
            if !(ty.is_pointer || ty.is_array) || ty.is_fn_ptr || ty.is_block {
                return None;
            }
            ty.subtype
                .as_deref()
                .map(|t| self.qualifier_conversion_type(t))
        };
        let mut lhs = pointee(lhs)?;
        let mut rhs = pointee(rhs)?;
        if lhs.is_function_type || rhs.is_function_type {
            return None;
        }
        let qualifiers = (
            lhs.is_const || rhs.is_const,
            lhs.is_volatile || rhs.is_volatile,
            lhs.is_restrict || rhs.is_restrict,
        );
        (lhs.is_const, lhs.is_volatile, lhs.is_restrict) = (false, false, false);
        (rhs.is_const, rhs.is_volatile, rhs.is_restrict) = (false, false, false);
        let is_void = |ty: &AstType| ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_array;
        let mut base = if is_void(&rhs) {
            rhs
        } else if is_void(&lhs)
            || Self::qualifier_type_spelling(&lhs) == Self::qualifier_type_spelling(&rhs)
        {
            lhs
        } else {
            return None;
        };
        (base.is_const, base.is_volatile, base.is_restrict) = qualifiers;
        let mut result = AstType::new(base.prim);
        result.is_pointer = true;
        result.subtype = Some(Box::new(base));
        Some(result)
    }

    fn compatible_equality_pointees(&self, lhs: &AstType, rhs: &AstType, outer: bool) -> bool {
        let lhs = self.qualifier_conversion_type(lhs);
        let rhs = self.qualifier_conversion_type(rhs);
        let qualified = |ty: &AstType| (ty.is_const, ty.is_volatile, ty.is_restrict);
        if !outer && qualified(&lhs) != qualified(&rhs) {
            return false;
        }
        if lhs.is_pointer != rhs.is_pointer || lhs.is_array != rhs.is_array {
            return false;
        }
        if lhs.is_pointer || lhs.is_array {
            if lhs.is_array
                && lhs.array_size > 0
                && rhs.array_size > 0
                && lhs.array_size != rhs.array_size
            {
                return false;
            }
            let ignore_qualifiers = outer && lhs.is_array;
            return match (lhs.subtype.as_deref(), rhs.subtype.as_deref()) {
                (Some(lhs), Some(rhs)) => {
                    self.compatible_equality_pointees(lhs, rhs, ignore_qualifiers)
                }
                _ => true,
            };
        }
        let integer_kind = |ty: &AstType| match ty.prim {
            TypePrim::Signed => (TypePrim::Int, false),
            TypePrim::Unsigned => (TypePrim::Int, true),
            prim => (prim, ty.is_unsigned),
        };
        integer_kind(&lhs) == integer_kind(&rhs)
            && lhs.is_signed_char == rhs.is_signed_char
            && lhs.name == rhs.name
            && lhs.tag == rhs.tag
            && lhs.is_long_double == rhs.is_long_double
            && lhs.is_complex == rhs.is_complex
            && lhs.is_atomic == rhs.is_atomic
            && lhs.is_atomic_type == rhs.is_atomic_type
            && lhs.is_bitint == rhs.is_bitint
            && lhs.bitint_width == rhs.bitint_width
    }

    fn equality_operator_position(
        &self,
        left: &AstExpr,
        right: &AstExpr,
        op: i32,
    ) -> Option<(usize, usize)> {
        let map = self.source_map.as_ref()?;
        let end = map.span_from_node(
            (left.end_line as u32, left.end_col as u32),
            (left.end_line as u32, left.end_col as u32),
        );
        let start = map.span_from_node(
            (right.line as u32, right.col as u32),
            (right.line as u32, right.col as u32),
        );
        if end.file != start.file
            || end.origin != cst::source_map::SpanOrigin::Source
            || start.origin != cst::source_map::SpanOrigin::Source
        {
            return None;
        }
        let file = map.registry().get(end.file)?;
        let offset = end.start_byte?;
        let gap = file.text.get(offset..start.start_byte?)?;
        let token = lexer::Lexer::new(gap).next_token();
        let expected = if op == 12 {
            lexer::TokenKind::Eq
        } else {
            lexer::TokenKind::Neq
        };
        if token.kind != expected {
            return None;
        }
        let (line, col) = file.offset_to_line_col(offset + token.start);
        let inline_line = left.end_line + (line - end.start_line) as usize;
        (map.locate(inline_line) == (file.path.clone(), line))
            .then_some((inline_line, col as usize))
    }

    fn check_pointer_equality(&mut self, left: &AstExpr, right: &AstExpr, op: i32) {
        let pointer = |expr: &AstExpr| {
            let ty = self.qualifier_conversion_type(expr.expr_type.as_deref()?);
            if !(ty.is_pointer || ty.is_array)
                || ty.is_fn_ptr
                || ty.is_block
                || matches!(
                    ty.prim,
                    TypePrim::Id | TypePrim::Class | TypePrim::Instancetype | TypePrim::Sel
                )
            {
                return None;
            }
            let pointee = self.qualifier_conversion_type(ty.subtype.as_deref()?);
            if pointee.is_function_type
                || pointee.prim == TypePrim::Void && !pointee.is_pointer && !pointee.is_array
                || !pointee.is_struct
                    && pointee.tag == TagKind::None
                    && Self::named_class_of(&ty).is_some_and(|name| {
                        self.symtab
                            .as_ref()
                            .is_some_and(|st| st.find_class(&name).is_some())
                    })
            {
                return None;
            }
            Some((ty, pointee))
        };
        let (Some((lhs, pointee_lhs)), Some((rhs, pointee_rhs))) = (pointer(left), pointer(right))
        else {
            return;
        };
        // clang/lib/Sema/SemaExpr.cpp:CheckCompareOperands compares unqualified pointees.
        if self.compatible_equality_pointees(&pointee_lhs, &pointee_rhs, true) {
            return;
        }
        let spelling = |ty: &AstType, pointee: &AstType| {
            if ty.is_array {
                format!("{} *", Self::qualifier_type_spelling(pointee))
            } else {
                Self::qualifier_type_spelling(ty)
            }
        };
        let (line, col) = self
            .equality_operator_position(left, right, op)
            .unwrap_or((left.line, left.col));
        self.check_warning(
            line,
            col,
            cst::i18n::distinct_pointer_comparison(
                spelling(&lhs, &pointee_lhs),
                spelling(&rhs, &pointee_rhs),
            ),
        );
    }

    fn check_pointer_qualifier_conversion(
        &mut self,
        target: &AstType,
        value: &AstExpr,
        action: &str,
    ) -> bool {
        let Some(source) = value.expr_type.as_deref() else {
            return false;
        };
        let target = self.qualifier_conversion_type(target);
        let source = self.qualifier_conversion_type(source);
        if !(target.is_pointer || target.is_array)
            || !(source.is_pointer || source.is_array)
            || target.is_fn_ptr
            || source.is_fn_ptr
            || target.is_block
            || source.is_block
        {
            return false;
        }
        let (Some(to), Some(from)) = (target.subtype.as_deref(), source.subtype.as_deref()) else {
            return false;
        };
        let mut to = self.qualifier_conversion_type(to);
        let mut from = self.qualifier_conversion_type(from);
        // The implicit reference node carries the object's qualifiers in Tuzo.
        if self.is_implicit_object_reference(&target) {
            to.is_const |= target.is_const;
        }
        if self.is_implicit_object_reference(&source) {
            from.is_const |= source.is_const;
        }
        // Clang SemaExpr.cpp: checkPointerTypesForAssignment treats nested qualifier changes separately.
        let qualifiers = |ty: &AstType| (ty.is_const, ty.is_volatile, ty.is_restrict);
        let strip = |ty: &mut AstType| {
            ty.is_const = false;
            ty.is_volatile = false;
            ty.is_restrict = false;
        };
        let to_name = Self::qualifier_type_spelling(&to);
        let from_name = Self::qualifier_type_spelling(&from);
        // A qualified array's element type carries its qualifiers in the AST.
        let take_qualifiers = |ty: &mut AstType| {
            let mut ty = ty;
            while ty.is_array && ty.subtype.is_some() {
                let element = ty.subtype.as_mut().unwrap();
                **element = self.qualifier_conversion_type(element);
                ty = element;
            }
            let result = qualifiers(ty);
            strip(ty);
            result
        };
        let (to_const, to_volatile, to_restrict) = take_qualifiers(&mut to);
        let (from_const, from_volatile, from_restrict) = take_qualifiers(&mut from);
        let discards = (from_const && !to_const)
            || (from_volatile && !to_volatile)
            || (from_restrict && !to_restrict);
        let is_void = |ty: &AstType| ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_array;
        if to.is_function_type || from.is_function_type {
            return false;
        }
        let mut nested = false;
        if !is_void(&to) && !is_void(&from) {
            while to.is_pointer
                && from.is_pointer
                && !to.is_fn_ptr
                && !from.is_fn_ptr
                && !to.is_block
                && !from.is_block
            {
                let (Some(next_to), Some(next_from)) =
                    (to.subtype.as_deref(), from.subtype.as_deref())
                else {
                    return false;
                };
                to = self.qualifier_conversion_type(next_to);
                from = self.qualifier_conversion_type(next_from);
                nested |= qualifiers(&to) != qualifiers(&from);
                strip(&mut to);
                strip(&mut from);
            }
            if Self::qualifier_type_spelling(&to) != Self::qualifier_type_spelling(&from) {
                return false;
            }
        }
        let suffix = if nested {
            " in nested pointer types"
        } else if discards {
            ""
        } else {
            return false;
        };
        self.check_warning_over(
            value.line, value.col, value.end_line, value.end_col,
            &format!("{action} '{from_name} *' to '{to_name} *' discards qualifiers{suffix} [-Wincompatible-pointer-types-discards-qualifiers]"),
        );
        true
    }

    fn initializer_child_type(&self, ty: &AstType, index: usize) -> Option<AstType> {
        if ty.is_array {
            if ty.array_size > 0 && index >= ty.array_size as usize {
                return None;
            }
            return ty
                .subtype
                .as_deref()
                .map(|ty| self.qualifier_conversion_type(ty));
        }
        let fields = self.aggregate_fields(ty)?;
        let (_, field, _) = fields.get(index)?;
        Some(self.qualifier_conversion_type(field))
    }

    fn initializer_member_path(&self, ty: &AstType, name: &str) -> Option<Vec<usize>> {
        let fields = self.aggregate_fields(ty)?;
        for (index, (field, child, _)) in fields.iter().enumerate() {
            if field == name {
                return Some(vec![index]);
            }
            if field.is_empty() {
                if let Some(mut path) = self.initializer_member_path(child, name) {
                    path.insert(0, index);
                    return Some(path);
                }
            }
        }
        None
    }

    fn initializer_index(&self, expr: &AstExpr) -> Option<i64> {
        match &expr.data {
            AstExprData::Int(value) => Some(*value),
            AstExprData::VarRef { name, .. } => self.enum_member_values.get(name).copied(),
            AstExprData::Paren(inner) => self.initializer_index(inner),
            AstExprData::Binary { op, left, right } => {
                let operand = |expr: &AstExpr| {
                    if expr
                        .expr_type
                        .as_deref()
                        .is_some_and(|ty| ty.is_unsigned || ty.prim != TypePrim::Int)
                        || expr.expr_type.is_none() && matches!(expr.data, AstExprData::Int(_))
                    {
                        return None;
                    }
                    i32::try_from(self.initializer_index(expr)?).ok()
                };
                let lhs = operand(left)?;
                let rhs = operand(right)?;
                let result = match op {
                    1 => lhs.checked_mul(rhs),
                    2 => lhs.checked_div(rhs),
                    3 => lhs.checked_rem(rhs),
                    4 => lhs.checked_add(rhs),
                    5 => lhs.checked_sub(rhs),
                    _ => None,
                }?;
                Some(i64::from(result))
            }
            _ => None,
        }
    }

    fn constexpr_numeric_type(&self, ty: &AstType) -> Option<::ast::ConstexprNumericType> {
        let bound = self.bind_local_typedef(ty);
        let ty = self.qualifier_conversion_type(bound.as_ref().unwrap_or(ty));
        self.constexpr_resolved_numeric_type(&ty)
    }

    fn constexpr_resolved_numeric_type(&self, ty: &AstType) -> Option<::ast::ConstexprNumericType> {
        use ::ast::ConstexprNumericType as N;
        if ty.is_pointer
            || ty.is_array
            || ty.is_struct
            || ty.is_fn_ptr
            || ty.is_block
            || ty.is_complex
            || ty.is_long_double
            || ty.is_nullptr_t
            || ty.is_tuzo_bool
            || ty.tag != TagKind::None
            || ty.typeof_expr.is_some()
            || ty.typeof_type.is_some()
        {
            return None;
        }
        let unsigned = ty.is_unsigned || ty.prim == TypePrim::Unsigned;
        let bits = if ty.is_bitint {
            ty.bitint_width.filter(|bits| (1..=128).contains(bits))?
        } else {
            match ty.prim {
                TypePrim::Float => return Some(N::Float32),
                TypePrim::Double => return Some(N::Float64),
                TypePrim::Bool => {
                    return Some(N::Integer {
                        bits: 1,
                        unsigned: true,
                    })
                }
                TypePrim::Char if unsigned => 8,
                TypePrim::Short => 16,
                TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned => 32,
                TypePrim::Long => self.long_width?,
                TypePrim::LongLong => 64,
                _ => return None,
            }
        };
        Some(N::Integer { bits, unsigned })
    }

    fn constexpr_binding(&self, name: &str) -> Option<&ConstexprBindingValue> {
        // Clang ExprConstant.cpp, findCompleteObject: read the resolved constexpr declaration.
        let (_, _, _, value, _) = self
            .scope_vars
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(binding, _, _, _, _)| binding == name)?;
        value.as_ref()
    }

    fn constexpr_member_path<'a>(
        &self,
        expr: &'a AstExpr,
        path: &mut Vec<usize>,
    ) -> Option<&'a str> {
        match &expr.data {
            AstExprData::VarRef { name, .. } => Some(name),
            AstExprData::Paren(inner) => self.constexpr_member_path(inner, path),
            // Clang ExprConstant.cpp, LValueExprEvaluator::VisitMemberExpr: follow the selected subobject.
            AstExprData::PropRef {
                obj,
                name,
                is_arrow: false,
                prop: None,
                ..
            } => {
                let root = self.constexpr_member_path(obj, path)?;
                let ty = self.qualifier_conversion_type(obj.expr_type.as_deref()?);
                path.extend(self.initializer_member_path(&ty, name)?);
                Some(root)
            }
            _ => None,
        }
    }

    fn constexpr_scalar(&self, expr: &AstExpr) -> Option<ConstexprScalar> {
        let mut path = Vec::new();
        let root = self.constexpr_member_path(expr, &mut path)?;
        match self.constexpr_binding(root)? {
            ConstexprBindingValue::Scalar(value) if path.is_empty() => Some(*value),
            ConstexprBindingValue::Members(members) => members.get(&path).copied(),
            _ => None,
        }
    }

    fn constexpr_int_unsigned(ty: &AstType) -> Option<bool> {
        (!ty.is_bitint
            && matches!(
                ty.prim,
                TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned
            ))
        .then_some(ty.is_unsigned || ty.prim == TypePrim::Unsigned)
    }

    fn constexpr_int_arithmetic(&self, expr: &AstExpr) -> Option<(u32, bool)> {
        match &expr.data {
            AstExprData::Int(value) if expr.kind == ast::AstExprKind::Int => {
                let unsigned = Self::constexpr_int_unsigned(expr.expr_type.as_deref()?)?;
                let value = if unsigned {
                    u32::try_from(*value).ok()?
                } else {
                    i32::try_from(*value).ok()? as u32
                };
                Some((value, unsigned))
            }
            AstExprData::VarRef { .. } | AstExprData::PropRef { .. } => {
                use ::ast::ConstexprNumber as V;
                match self.constexpr_scalar(expr)? {
                    (V::Signed(value), Some(false)) => {
                        Some((i32::try_from(value).ok()? as u32, false))
                    }
                    (V::Unsigned(value), Some(true)) => Some((u32::try_from(value).ok()?, true)),
                    _ => None,
                }
            }
            AstExprData::Paren(inner) => self.constexpr_int_arithmetic(inner),
            AstExprData::Unary { op: 5, operand, .. } => {
                let (value, unsigned) = self.constexpr_int_arithmetic(operand)?;
                let negated = if unsigned {
                    value.wrapping_neg()
                } else {
                    (value as i32).checked_neg()? as u32
                };
                Some((negated, unsigned))
            }
            AstExprData::Unary { op: 6, operand, .. } => self.constexpr_int_arithmetic(operand),
            AstExprData::Binary { op, left, right } => {
                let (lhs, lhs_unsigned) = self.constexpr_int_arithmetic(left)?;
                let (rhs, rhs_unsigned) = self.constexpr_int_arithmetic(right)?;
                // SemaExpr.cpp, handleIntegerConversion: at equal rank, unsigned wins.
                let unsigned = lhs_unsigned || rhs_unsigned;
                let result = if unsigned {
                    match op {
                        1 => lhs.wrapping_mul(rhs),
                        2 => lhs.checked_div(rhs)?,
                        3 => lhs.checked_rem(rhs)?,
                        4 => lhs.wrapping_add(rhs),
                        5 => lhs.wrapping_sub(rhs),
                        _ => return None,
                    }
                } else {
                    let (lhs, rhs) = (lhs as i32, rhs as i32);
                    // ExprConstant.cpp, handleIntIntBinOp: check signed overflow at the operation width.
                    let result = match op {
                        1 => lhs.checked_mul(rhs),
                        2 => lhs.checked_div(rhs),
                        3 => lhs.checked_rem(rhs),
                        4 => lhs.checked_add(rhs),
                        5 => lhs.checked_sub(rhs),
                        _ => None,
                    }?;
                    result as u32
                };
                Some((result, unsigned))
            }
            _ => None,
        }
    }

    fn constexpr_numeric_value(&self, expr: &AstExpr) -> Option<ast::ConstexprNumber> {
        use ::ast::{ConstexprNumber as V, ConstexprNumericType as N};
        match &expr.data {
            AstExprData::Paren(inner) => self.constexpr_numeric_value(inner),
            AstExprData::Unary { op: 5, operand, .. } => {
                if let Some((value, true)) = self.constexpr_int_arithmetic(expr) {
                    return Some(V::Unsigned(value.into()));
                }
                let value = match self.constexpr_numeric_value(operand)? {
                    V::Signed(n) => V::Signed(n.checked_neg()?),
                    V::Float(n) => V::Float(-n),
                    V::Unsigned(_) => return None,
                };
                value
                    .exactly_representable_in(
                        self.constexpr_numeric_type(expr.expr_type.as_deref()?)?,
                    )
                    .then_some(value)
            }
            AstExprData::Unary { op: 6, operand, .. } => self.constexpr_numeric_value(operand),
            AstExprData::Binary { op, left, right } => {
                if let Some((value, unsigned)) = self.constexpr_int_arithmetic(expr) {
                    return Some(if unsigned {
                        V::Unsigned(value.into())
                    } else {
                        V::Signed((value as i32).into())
                    });
                }
                let lhs = self.constexpr_numeric_value(left)?;
                let rhs = self.constexpr_numeric_value(right)?;
                if !matches!(lhs, V::Float(_)) && !matches!(rhs, V::Float(_)) {
                    return None;
                }
                // SemaExpr.cpp, handleFloatConversion: convert before the operation.
                // ExprConstant.cpp, handleFloatFloatBinOp: evaluate at the chosen precision.
                macro_rules! evaluate {
                    ($float:ty) => {{
                        let convert = |value| match value {
                            V::Signed(n) => n as $float,
                            V::Unsigned(n) => n as $float,
                            V::Float(n) => n as $float,
                        };
                        let (lhs, rhs) = (convert(lhs), convert(rhs));
                        match op {
                            1 => lhs * rhs,
                            2 if rhs != 0.0 => lhs / rhs,
                            4 => lhs + rhs,
                            5 => lhs - rhs,
                            _ => return None,
                        }
                    }};
                }
                let value = match self.constexpr_numeric_type(expr.expr_type.as_deref()?)? {
                    N::Float32 => f64::from(evaluate!(f32)),
                    N::Float64 => evaluate!(f64),
                    _ => return None,
                };
                value.is_finite().then_some(V::Float(value))
            }
            AstExprData::VarRef { .. } | AstExprData::PropRef { .. } => {
                self.constexpr_scalar(expr).map(|(value, _)| value)
            }
            AstExprData::Int(n) if expr.kind == ast::AstExprKind::Int => {
                let ty = expr.expr_type.as_deref()?;
                let kind = self.constexpr_numeric_type(ty)?;
                let value = match kind {
                    N::Integer { unsigned: true, .. } => V::Unsigned(*n as u64 as u128),
                    N::Integer {
                        unsigned: false, ..
                    } => V::Signed((*n).into()),
                    _ => return None,
                };
                value.exactly_representable_in(kind).then_some(value)
            }
            AstExprData::Char(n) if (0..=127).contains(n) => Some(V::Signed((*n).into())),
            AstExprData::Bool(value) => Some(V::Unsigned(u128::from(*value))),
            AstExprData::Float(value) => {
                match self.constexpr_numeric_type(expr.expr_type.as_deref()?)? {
                    N::Float32 => Some(V::Float(f64::from(*value as f32))),
                    N::Float64 => Some(V::Float(*value)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn converted_constexpr_scalar(
        &self,
        resolved: &AstType,
        init: &AstExpr,
    ) -> Option<ConstexprScalar> {
        use ::ast::{ConstexprNumber as V, ConstexprNumericType as N};
        let target = self.constexpr_resolved_numeric_type(resolved)?;
        let value = self.constexpr_numeric_value(init)?;
        if !value.exactly_representable_in(target) {
            return None;
        }
        let value = match (target, value) {
            (
                N::Integer {
                    unsigned: false, ..
                },
                V::Unsigned(n),
            ) => V::Signed(n as i128),
            (N::Integer { unsigned: true, .. }, V::Signed(n)) => V::Unsigned(n as u128),
            (N::Float32 | N::Float64, V::Signed(n)) => V::Float(n as f64),
            (N::Float32 | N::Float64, V::Unsigned(n)) => V::Float(n as f64),
            (_, value) => value,
        };
        // A typedef can be shadowed where the value is used.
        Some((value, Self::constexpr_int_unsigned(resolved)))
    }

    fn check_and_record_constexpr(
        &mut self,
        binding: Option<usize>,
        target: &AstType,
        init: &AstExpr,
    ) {
        let mut members = Some(ConstexprMembers::new());
        self.check_initializer_leaves(target, init, true, &[], &mut members);
        if let Some(binding) = binding {
            let mut members = members.unwrap();
            let value = if let Some(scalar) = members.remove(&[][..]) {
                Some(ConstexprBindingValue::Scalar(scalar))
            } else if !members.is_empty() {
                Some(ConstexprBindingValue::Members(members))
            } else {
                None
            };
            self.scope_vars.last_mut().unwrap()[binding].3 = value;
        }
    }

    fn check_constexpr_initializer_leaf(&mut self, target: &AstType, init: &AstExpr) {
        let Some(target) = self.constexpr_numeric_type(target) else {
            return;
        };
        let Some(value) = self.constexpr_numeric_value(init) else {
            return;
        };
        if !value.exactly_representable_in(target) {
            self.check_error_over(
                init.line,
                init.col,
                init.end_line,
                init.end_col,
                cst::i18n::tuir_constexpr_initializer_type(),
            );
        }
    }

    fn check_initializer_pointer_qualifiers(&mut self, target: &AstType, init: &AstExpr) {
        self.check_initializer_leaves(target, init, false, &[], &mut None);
    }

    fn check_initializer_leaves(
        &mut self,
        target: &AstType,
        init: &AstExpr,
        exact: bool,
        prefix: &[usize],
        members: &mut Option<ConstexprMembers>,
    ) {
        let bound = if exact {
            self.bind_local_typedef(target)
        } else {
            None
        };
        let target = self.qualifier_conversion_type(bound.as_ref().unwrap_or(target));
        if let Some(members) = members.as_mut() {
            members.retain(|path, _| !path.starts_with(prefix));
        }
        let AstExprData::InitList(items) = &init.data else {
            if exact {
                self.check_constexpr_initializer_leaf(&target, init);
                if let Some(members) = members.as_mut() {
                    if let Some(scalar) = self.converted_constexpr_scalar(&target, init) {
                        members.insert(prefix.to_vec(), scalar);
                    } else if self.aggregate_fields(&target).is_some()
                        && init.expr_type.as_deref().is_some_and(|source| {
                            let source = self.qualifier_conversion_type(source);
                            !source.is_pointer
                                && !source.is_array
                                && source.tag == target.tag
                                && source.name == target.name
                        })
                    {
                        let mut source_prefix = Vec::new();
                        if let Some(ConstexprBindingValue::Members(source)) = self
                            .constexpr_member_path(init, &mut source_prefix)
                            .and_then(|root| self.constexpr_binding(root))
                        {
                            for (path, scalar) in source {
                                if let Some(suffix) = path.strip_prefix(source_prefix.as_slice()) {
                                    let mut destination = prefix.to_vec();
                                    destination.extend_from_slice(suffix);
                                    members.insert(destination, *scalar);
                                }
                            }
                        }
                    }
                }
            } else {
                self.check_pointer_qualifier_conversion(&target, init, "initializing");
            }
            return;
        };
        if !target.is_array && self.aggregate_fields(&target).is_none() {
            if let [item] = items.as_slice() {
                if exact || target.is_pointer {
                    self.check_initializer_leaves(&target, item, exact, prefix, members);
                }
            }
            return;
        }

        // Clang SemaInit.cpp, CheckSubElementType: brace elision advances through subobjects.
        let mut path = vec![(target.clone(), Some(0usize))];
        'items: for item in items {
            let (mut ty, value) = if let AstExprData::DesignatedInit { designators, expr } =
                &item.data
            {
                path.clear();
                let mut ty = target.clone();
                for designator in designators {
                    let indices = match designator {
                        AstDesignator::Member(name) => self
                            .initializer_member_path(&ty, name)
                            .map(|path| path.into_iter().map(Some).collect::<Vec<_>>()),
                        AstDesignator::Index(key) if ty.is_array => {
                            match self.initializer_index(key) {
                                Some(index) => usize::try_from(index).ok().map(|i| vec![Some(i)]),
                                None => Some(vec![None]),
                            }
                        }
                        _ => None,
                    };
                    let Some(indices) = indices else {
                        path.clear();
                        continue 'items;
                    };
                    for index in indices {
                        // An unresolved array index still selects the same element type.
                        let Some(child) = self.initializer_child_type(&ty, index.unwrap_or(0))
                        else {
                            path.clear();
                            continue 'items;
                        };
                        path.push((ty, index));
                        ty = child;
                    }
                }
                (ty, expr.as_ref())
            } else {
                let Some(ty) = path.last().and_then(|(parent, index)| {
                    self.initializer_child_type(parent, index.unwrap_or(0))
                }) else {
                    continue;
                };
                (ty, item)
            };

            while !matches!(value.data, AstExprData::InitList(_)) {
                if ty.is_array && matches!(value.data, AstExprData::String(_)) {
                    break;
                }
                if ty.is_struct
                    && value.expr_type.as_deref().is_some_and(|source| {
                        let source = self.qualifier_conversion_type(source);
                        !source.is_pointer && source.tag == ty.tag && source.name == ty.name
                    })
                {
                    break;
                }
                let Some(child) = self.initializer_child_type(&ty, 0) else {
                    break;
                };
                path.push((ty, Some(0)));
                ty = child;
            }
            if let Some(values) = members.as_mut() {
                let mut full_path = prefix.to_vec();
                for (parent, index) in &path {
                    if parent.is_array {
                        break;
                    }
                    let index = index.unwrap();
                    if parent.tag == TagKind::Union {
                        values.retain(|key, _| {
                            !key.starts_with(&full_path) || key.get(full_path.len()) == Some(&index)
                        });
                    }
                    full_path.push(index);
                }
                if full_path.len() == prefix.len() + path.len() {
                    self.check_initializer_leaves(&ty, value, exact, &full_path, members);
                } else {
                    self.check_initializer_leaves(&ty, value, exact, &[], &mut None);
                }
            } else {
                self.check_initializer_leaves(&ty, value, exact, &[], &mut None);
            }

            while let Some((parent, index)) = path.last_mut() {
                let Some(next) = index.and_then(|i| i.checked_add(1)) else {
                    // The enclosing cursor depends on the unresolved array index.
                    path.clear();
                    break;
                };
                if (parent.is_array || parent.tag != TagKind::Union)
                    && self.initializer_child_type(parent, next).is_some()
                {
                    *index = Some(next);
                    break;
                }
                path.pop();
            }
        }
    }

    fn check_const_subobject_write(&mut self, target: &AstExpr, plain_assignment: bool) -> bool {
        let mut node = target;
        while let AstExprData::Paren(inner) = &node.data {
            node = inner;
        }
        let in_value_method = self
            .current_method
            .as_deref()
            .is_some_and(|name| name.starts_with("__tuzo_value_"));
        if let AstExprData::PropRef {
            prop: Some(name),
            obj,
            ..
        } = &node.data
        {
            if let Some(selector) = Self::property_setter_selector(name) {
                self.check_const_setter(obj, &selector, target);
            }
            return false;
        }
        // Follow direct storage projections, not pointers loaded from that storage.
        let mut base = node;
        let direct_ivar = loop {
            base = match &base.data {
                AstExprData::IvarRef { .. } => break true,
                AstExprData::Paren(inner) => inner,
                AstExprData::PropRef {
                    obj,
                    is_arrow: false,
                    prop: None,
                    ..
                } => obj,
                AstExprData::Subscript { object, .. }
                    if object.expr_type.as_deref().is_some_and(|ty| ty.is_array) =>
                {
                    object
                }
                _ => break false,
            };
        };
        let message = match &node.data {
            AstExprData::Subscript { .. } if !in_value_method && plain_assignment => {
                "cannot assign to a const-qualified array element"
            }
            AstExprData::IvarRef { .. } | AstExprData::PropRef { prop: None, .. }
                if in_value_method || direct_ivar =>
            {
                "cannot modify a const-qualified member"
            }
            AstExprData::Subscript { .. } if in_value_method || direct_ivar => {
                "cannot modify a const-qualified element"
            }
            AstExprData::Unary { op: 3, .. } if in_value_method => {
                "cannot modify a const-qualified pointee"
            }
            _ => return false,
        };
        // SemaExpr.cpp (CheckForModifiableLvalue) tests the lvalue type, not the pointer's qualifiers.
        if node
            .expr_type
            .as_deref()
            .is_some_and(|ty| self.qualifier_conversion_type(ty).is_const)
        {
            self.check_error_over(
                target.line,
                target.col,
                target.end_line,
                target.end_col,
                message,
            );
            return true;
        }
        false
    }

    fn check_assign_family(
        &mut self,
        e: &AstExpr,
        target: &AstExpr,
        value: &AstExpr,
        vty_snapshot: Option<&AstType>,
    ) {
        // Only shapes whose static types both sides can prove get judged —
        // everything else is silent, never guessed.
        if Self::family_span_gates(self, e.line, e.end_line, e.end_col) {
            return;
        }
        if self.check_const_subobject_write(target, true) {
            return;
        }
        if Self::refs_tuzo_synth(target) || Self::refs_tuzo_synth(value) {
            return;
        }
        // Lvalue-ness first (needs no types): casts as assignment targets.
        if matches!(target.data, AstExprData::Cast { .. }) {
            self.check_error(
                target.line,
                target.col,
                "assignment to cast is illegal, lvalue casts are not supported",
            );
            return;
        }
        // Target type: scope-frames only (see assign_target_type). The clone
        // snapshot would answer `int` for `self`/ivar reads — the loose
        // fallback — which reported every `self = [super init]` and plain
        // ivar store as a pointer/int conversion error (regression: TOMLEditor).
        let Some(tty) = self.assign_target_type(target) else {
            let mut lvalue = target;
            while let AstExprData::Paren(inner) = &lvalue.data {
                lvalue = inner;
            }
            if matches!(
                &lvalue.data,
                AstExprData::PropRef { prop: None, .. }
                    | AstExprData::Subscript { .. }
                    | AstExprData::Unary { op: 3, .. }
                    | AstExprData::VarRef { .. }
            ) {
                if let Some(ty) = target.expr_type.as_deref() {
                    self.check_pointer_qualifier_conversion(ty, value, "assigning");
                }
            }
            return;
        };
        // clang/lib/Sema/SemaExpr.cpp, CheckForModifiableLvalue: test the resolved lvalue type.
        if tty.is_const || self.qualifier_conversion_type(&tty).is_const {
            if let AstExprData::VarRef { name, .. } = &target.data {
                self.check_error_over(
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    &format!(
                        "cannot assign to variable '{}' with const-qualified type '{}'",
                        name,
                        Self::type_display(&tty)
                    ),
                );
                return;
            }
        }
        if self.check_pointer_qualifier_conversion(&tty, value, "assigning") {
            return;
        }
        // Value type: the snapshot from clone-evaluation, with calls typed
        // through the declared return-type table. A call with NO tracked
        // return (`va_arg`, extern passthrough decls) is outside this
        // family's proof — the checker's call arm answers `int` loosely,
        // which would misreport `p = v()`; silent instead.
        let Some(mut vty) = vty_snapshot.cloned() else {
            return;
        };
        if let AstExprData::FuncCall { name, .. } = &value.data {
            match self.function_returns.get(name).cloned().flatten() {
                Some(rt) => vty = rt,
                None => return,
            }
        }
        // `&x` in value place: the loose Unary arm answers the operand's
        // type; the address-of shape is a pointer TO that type. Only plain
        // variable operands are folded (probe2 ⑰ measured this shape).
        if let AstExprData::Unary { op, operand, .. } = &value.data {
            if *op == 4 {
                if let AstExprData::VarRef { name, .. } = &operand.data {
                    if let Some(t) = self.lookup_scope_var_type(name) {
                        let mut pt = t.clone();
                        pt.is_pointer = true;
                        vty = pt;
                    }
                }
            }
        }
        // Value shapes the loose type model collapses to `int` (Binary,
        // Ternary, Comma, subscript/member reads) are outside this family's
        // proof — pointer-arithmetic and member loads would misreport here.
        // `&x` IS judgeable — the wrap above supplies its pointer type.
        if !Self::assign_value_shape_judgeable(value) {
            return;
        }
        let v_is_zero_literal = Self::is_nil_or_zero(value);
        // C23 `nullptr` is not an integer: pointer and `_Bool` targets accept
        // it, everything else is clang's "assigning to 'T' from incompatible
        // type 'nullptr_t'" rather than the integer-conversion wording below.
        if vty.is_nullptr_t {
            if !Self::nullptr_incompatible_with(&tty) {
                return;
            }
            self.check_error_over(
                e.line,
                e.col,
                e.end_line,
                e.end_col,
                &format!(
                    "assigning to '{}' from incompatible type 'nullptr_t'",
                    Self::type_display(&tty)
                ),
            );
            return;
        }
        // Both pointer-like: the incompatible-pointer sub-family. `void *`
        // joins implicitly (C17 6.3.2.3p1-2 — probe2 ⑫⑬ silent), and the
        // ObjC wildcards mirror codegen's obj_wildcard_cast.
        if Self::is_pointer_like(&tty) && Self::is_pointer_like(&vty) {
            if tty.prim == TypePrim::Void || vty.prim == TypePrim::Void {
                return;
            }
            if Self::obj_wildcard(&tty) || Self::obj_wildcard(&vty) {
                return;
            }
            // Top-level const is a read-side qualifier: `int *q = cp` with
            // `int *const cp` reads the pointer value, discarding nothing the
            // standard protects — clang is silent there. Compare spellings
            // with the top-level const stripped.
            let mut tty_eff = tty.clone();
            let mut vty_eff = vty.clone();
            tty_eff.is_const = false;
            vty_eff.is_const = false;
            let tn = Self::named_class_of(&tty_eff);
            let vn = Self::named_class_of(&vty_eff);
            match (&tn, &vn) {
                // Same named class: the same spelling joins itself.
                (Some(t), Some(v)) if t == v => return,
                // Both primitive pointers with the same spelling (`int *` ←
                // `int *`): silent. Different spellings fall through to the
                // warning (char * ← int * — probe_assign ③ measured). A
                // declarator's variable name is not part of the type, so it
                // is stripped before comparing function-pointer spellings.
                (None, None) if Self::same_pointer_spelling(&tty_eff, &vty_eff) => return,
                _ => {}
            }
            // Child-class value into parent-class target is the ordinary
            // upcast (probe_objc ① silent); everything else warns.
            if let (Some(tn), Some(vn)) = (&tn, &vn) {
                if let Some(ref st) = self.symtab {
                    if self.is_subclass_of(st, vn, tn) {
                        return;
                    }
                }
            }
            self.check_warning_over(
                e.line,
                e.col,
                e.end_line,
                e.end_col,
                &format!(
                    "incompatible pointer types assigning to '{}' from '{}'",
                    Self::type_display(&tty_eff),
                    Self::type_display(&vty_eff)
                ),
            );
            return;
        }
        // Pointer-target ← scalar (probe ⑭): zero/nil literals are the
        // documented null constant, silent.
        if Self::is_pointer_like(&tty) && Self::is_integral_type(&vty) && !v_is_zero_literal {
            let hint = Self::ptr_source_hint(value, "take the address with &");
            self.check_error_over(
                e.line,
                e.col,
                e.end_line,
                e.end_col,
                &format!(
                    "incompatible integer to pointer conversion assigning to '{}' from '{}'; {}",
                    Self::type_display(&tty),
                    Self::type_display(&vty),
                    hint
                ),
            );
            return;
        }
        // Scalar-target ← pointer (probe ⑯⑰): hint differs by shape —
        // `&x` wants its & removed, a dereferenceable variable wants `*`.
        if Self::is_integral_type(&tty) && Self::is_pointer_like(&vty) {
            let hint = Self::ptr_source_hint(value, "dereference with *");
            self.check_error_over(
                e.line,
                e.col,
                e.end_line,
                e.end_col,
                &format!(
                    "incompatible pointer to integer conversion assigning to '{}' from '{}'; {}",
                    Self::type_display(&tty),
                    Self::type_display(&vty),
                    hint
                ),
            );
            return;
        }
        // Struct target ← builtin / foreign struct (probe ⑮⑱ — both measured
        // under one wording; the value side spells `struct T` with its tag).
        if tty.is_struct && !vty.is_block && (!vty.is_struct || tty.name != vty.name) {
            self.check_error_over(
                e.line,
                e.col,
                e.end_line,
                e.end_col,
                &format!(
                    "assigning to '{}' from incompatible type '{}'",
                    Self::struct_spell(&tty),
                    if vty.is_struct {
                        Self::struct_spell(&vty)
                    } else {
                        Self::type_display(&vty)
                    }
                ),
            );
        }
    }

    /// Type of an assignment target — **simple declared variables only**, and
    /// only types that were *declared*: `scope_vars` frames are written by
    /// real declarations (globals in frame 0, params/locals in body frames)
    /// plus the compiler-synthetic `__tuzo_*` state. Everything the loose
    /// resolver answers by fallback (`self` in methods, ivar reads) never
    /// reaches here, because those shapes are either not VarRefs the family
    /// accepts or not frame entries at all — so the conversion family stays
    /// silent instead of misfiring on `self = [super init]`.
    fn assign_target_type(&self, target: &AstExpr) -> Option<AstType> {
        let AstExprData::VarRef { name, .. } = &target.data else {
            return None;
        };
        self.lookup_scope_var_type(name)
    }

    /// Does this identifier spelling name something the symbol table really
    /// knows — directly, or through a `@using` fold? Generic type-arg
    /// suffixes are stripped first (`LogBuffer<LogTool::LogEntry *>` names
    /// the class `LogBuffer` / `LogTool::LogBuffer`).
    fn symtab_knows_spelling(&self, name: &str) -> bool {
        let base = name.split('<').next().unwrap_or(name);
        let Some(ref st) = self.symtab else {
            return false;
        };
        if st.lookup(base).is_some() || st.find_class(base).is_some() {
            return true;
        }
        if let Some(u) = st.find_using(base) {
            return st.lookup(&u.fqn).is_some() || st.find_class(&u.fqn).is_some();
        }
        false
    }

    /// Static type of a dereference-chain subject (`**p`, `*p`) for the
    /// switch family: the loose Unary arm does NOT deref (it returns the
    /// operand's own type), so `switch (*p)` over `char *p` looked like a
    /// pointer subject and misfired the integrality check (regression:
    /// TOMLEditor). Fold one deref level per `*`, through scope-frame types
    /// only; `None` = cannot prove → silent.
    fn deref_subject_type(&self, e: &AstExpr) -> Option<AstType> {
        if let AstExprData::Unary { op, operand, .. } = &e.data {
            if *op == 2 {
                let base = match &operand.data {
                    AstExprData::VarRef { name, .. } => self.lookup_scope_var_type(name),
                    _ => self.deref_subject_type(operand),
                };
                if let Some(mut t) = base {
                    if t.is_pointer {
                        t.is_pointer = false;
                        return Some(t);
                    }
                }
            }
        }
        None
    }

    /// Value shapes whose inferred type is trustworthy for the mixed
    /// conversions: literals, declared variables, explicit casts, message
    /// sends and calls (through the tables below). Everything else — whose
    /// model collapses to `int` — stays silent.
    fn assign_value_shape_judgeable(value: &AstExpr) -> bool {
        matches!(
            &value.data,
            AstExprData::Int(_) | AstExprData::Char(_) | AstExprData::Bool(_)
            | AstExprData::Float(_) | AstExprData::FloatRaw(_)
            | AstExprData::String(_) | AstExprData::AtString(_)
            | AstExprData::VarRef { .. } | AstExprData::Cast { .. }
            | AstExprData::MsgSend { .. } | AstExprData::FuncCall { .. }
            // address-of: judgeable only through the wrap in
            // check_assign_family (`&plain-variable`); the wrap guarantees
            // the pointer type, so the shape is proven.
            | AstExprData::Unary { op: 4, .. }
        )
    }

    /// clang appends a fix-it hint to the int↔pointer conversion errors; the
    /// hint depends on the value's shape (`v = &v` → "remove &", plain
    /// variable → "dereference with *"). `default_hint` for the int→pointer
    /// direction ("take the address with &") unless the shape says otherwise.
    fn ptr_source_hint(value: &AstExpr, default_hint: &'static str) -> &'static str {
        match &value.data {
            AstExprData::Unary { op, .. } if *op == 4 => "remove &",
            AstExprData::Unary { op, .. } if *op == 2 => "dereference with *",
            AstExprData::VarRef { .. } => default_hint,
            _ => "", // unmeasured shape — no hint rather than a wrong one
        }
    }

    /// Object-pointer wildcard parity with codegen's `obj_wildcard_cast`
    /// (Phase 0): id / instancetype / Class / SEL / NPObject * are the
    /// neutral pointer spellings; substantive class pointers join only
    /// through them.
    fn obj_wildcard(t: &AstType) -> bool {
        matches!(
            t.prim,
            TypePrim::Id | TypePrim::Instancetype | TypePrim::Class | TypePrim::Sel
        ) || t.name.as_deref() == Some("NPObject")
    }

    /// Struct spelling in diagnostics the way clang quotes it back: it keeps
    /// the tag keyword (`struct A`), which `type_display` alone does not add.
    fn struct_spell(t: &AstType) -> String {
        format!("{} {}", t.tag.keyword(), Self::type_display(t))
    }

    // ─── switch family (C17 6.8.4.2) ────────────────────────────────────
    //
    // clang-measured (probe_switch):
    //   pointer/struct/float subject   error `statement requires expression
    //     of integer type ('int *' invalid)` — caret at `switch`
    //   `case 1.5:`                    error `integer constant expression must
    //     have integer type, not 'double'` — caret at the value
    //   duplicate literal case         error `duplicate case value '1'` — caret at value
    //   second `default:`              error `multiple default labels in one
    //     switch` — caret at the second `default`
    //   `case after default:`          legal (no diagnostic) — measured silent
    fn check_switch_family(
        &mut self,
        switch_line: usize,
        switch_col: usize,
        switch_end_line: usize,
        switch_end_col: usize,
        expr: &AstExpr,
        body: &AstStmt,
    ) {
        if Self::family_span_gates(self, switch_line, switch_end_line, switch_end_col) {
            return;
        }
        // Subject integrality — only shapes whose static type is known get
        // judged; unknown, enum, and lowering-synth subjects stay silent.
        // Deref-chain subjects (`**p`) fold through deref_subject_type: the
        // loose Unary typing does not deref and would misjudge `switch (*p)`
        // over `char *p` as a pointer subject.
        let subject_ty = if matches!(expr.data, AstExprData::Unary { .. }) {
            self.deref_subject_type(expr)
        } else {
            expr.expr_type.as_deref().cloned()
        };
        if let Some(ty) = subject_ty {
            if !Self::is_integral_type(&ty)
                && !self.is_enum_type(&ty)
                && !Self::refs_tuzo_synth(expr)
            {
                self.check_error_over(
                    switch_line,
                    switch_col,
                    switch_end_line,
                    switch_end_col,
                    &format!(
                        "statement requires expression of integer type ('{}' invalid)",
                        Self::type_display(&ty)
                    ),
                );
            }
        }
        // Case/default labels of THIS switch: the same walk shape as
        // check_switch_exhaustiveness (labels at the switch body's level),
        // evaluating only literal constants — expression-valued cases are
        // not constant-folded here, and enum-member spellings stay out.
        let mut seen: Vec<(i64, String)> = Vec::new();
        let mut default_seen = false;
        self.walk_switch_labels(body, &mut seen, &mut default_seen);
    }

    /// Duplicate/multi-default/label-well-formedness walk for one switch.
    /// Nested switches are their own family — descent stops at them; labels
    /// inside an arm's braces DO belong to this switch (C17 6.8.4.2p2),
    /// mirroring clang's duplicate detection.
    fn walk_switch_labels(
        &mut self,
        s: &AstStmt,
        seen: &mut Vec<(i64, String)>,
        default_seen: &mut bool,
    ) {
        if matches!(&s.data, AstStmtData::Switch { .. }) {
            return;
        }
        if Self::family_span_gates(self, s.line, s.end_line, s.end_col) {
            return;
        }
        match &s.data {
            AstStmtData::Case { value, body } => {
                match &value.data {
                    AstExprData::Int(v) => {
                        let spelling = v.to_string();
                        if seen.iter().any(|(val, _)| val == v) {
                            self.check_error_over(
                                value.line,
                                value.col,
                                value.end_line,
                                value.end_col,
                                &format!("duplicate case value '{}'", spelling),
                            );
                        } else {
                            seen.push((*v, spelling));
                        }
                    }
                    AstExprData::VarRef { name, .. } => {
                        // Enum-member case label, folded through the member
                        // value table: `case RED` duplicates `case 1` when
                        // both equal 1 (probe_switch ⑦ — clang quotes both
                        // spellings). Unfoldable spellings stay silent.
                        if let Some(&v) = self.enum_member_values.get(name) {
                            if let Some(&(_, ref prev)) = seen.iter().find(|(val, _)| *val == v) {
                                self.check_error_over(
                                    value.line,
                                    value.col,
                                    value.end_line,
                                    value.end_col,
                                    &format!(
                                        "duplicate case value: '{}' and '{}' both equal '{}'",
                                        prev, name, v
                                    ),
                                );
                            } else {
                                seen.push((v, name.clone()));
                            }
                        }
                    }
                    AstExprData::Float(_) | AstExprData::FloatRaw(_) => {
                        self.check_error_over(
                            value.line,
                            value.col,
                            value.end_line,
                            value.end_col,
                            "integer constant expression must have integer type, not 'double'",
                        );
                    }
                    // Integer expressions, object literals: not judged here
                    // (no constant folding in this checker).
                    _ => {}
                }
                self.walk_switch_labels(body, seen, default_seen);
            }
            AstStmtData::Default(body) => {
                if *default_seen {
                    self.check_error_over(
                        s.line,
                        s.col,
                        s.end_line,
                        s.end_col,
                        "multiple default labels in one switch",
                    );
                }
                *default_seen = true;
                self.walk_switch_labels(body, seen, default_seen);
            }
            AstStmtData::Compound(v) => {
                for st in v {
                    self.walk_switch_labels(st, seen, default_seen);
                }
            }
            AstStmtData::If {
                cond: _,
                then,
                else_,
            } => {
                self.walk_switch_labels(then, seen, default_seen);
                if let Some(el) = else_ {
                    self.walk_switch_labels(el, seen, default_seen);
                }
            }
            _ => {}
        }
    }

    // ─── stdlib callee whitelist (angle-header gated) ───────────────────
    //
    /// `#include <stdio.h>` etc. reach the C compiler verbatim (escape
    /// hatch), so every function they declare is real at codegen time with
    /// no AST trace. This table names the functions each C17 library header
    /// declares (curated from the library clause — clang sources are off
    /// limits). It is a whitelist gate for the undeclared-function check
    /// ONLY; it never invents arity or type information.
    fn c_stdlib_declares(&self, name: &str) -> bool {
        if self.header_declared.contains(name) {
            return true;
        }
        // Any table header that declares the name counts, not just the first
        // match: POSIX/Win32 dual-backend code gets the same functions from
        // either `netdb.h`/`sys/socket.h` or `winsock2.h`/`ws2tcpip.h`
        // (`getaddrinfo`, `socket`, …), and only one side is included
        // depending on the branch. (Hover provenance keeps first-match.)
        for h in &self.included_c_headers {
            if C_STDLIB_FUNCTIONS
                .iter()
                .any(|(hdr, fns)| hdr == h && fns.contains(&name))
            {
                return true;
            }
        }
        false
    }

    /// Same gate, for *bindings*: the globals and macro constants C headers
    /// declare (`errno`, `stdin`, `STDIN_FILENO`, `ECHO`, `INT_MAX`...). The
    /// use-of-undeclared-identifier check consults this before firing — a
    /// mention of `stderr` is real C that reaches the compiler through the
    /// passthrough header, never through the AST.
    fn c_stdlib_binds(&self, name: &str) -> bool {
        if self.header_declared.contains(name) {
            return true;
        }
        // Bindings are a transitive surface: `#import <termios.h>` pulls
        // unistd's STDIN_FILENO, stdio.h pulls EOF, errno.h pulls the E*
        // codes. The gate is therefore "the TU included at least one audited
        // C header", and the whole curated union applies. A missed diagnostic
        // here is the escape hatch working as designed; a false error would
        // not be.
        if !self
            .included_c_headers
            .iter()
            .any(|h| C_STDLIB_BINDINGS.iter().any(|(hdr, _)| *hdr == h.as_str()))
        {
            return false;
        }
        C_STDLIB_BINDINGS
            .iter()
            .any(|(_, table)| table.contains(&name))
    }

    /// C headers the pipeline already collected (`pre.c_headers`, whole
    /// `#include <…>` / `#import <…>` lines — the preprocessor routes both
    /// spellings of C-header includes here verbatim). Angle spells become
    /// the audited gate for the undeclared-function check; any quoted C
    /// include sets `has_quoted_c_include` (un-auditable extern surface →
    /// check off).
    pub fn feed_included_headers(&mut self, lines: &[String]) {
        for line in lines {
            let t = line.trim();
            let spec = t
                .strip_prefix("#include")
                .or_else(|| t.strip_prefix("#import"))
                .or_else(|| t.strip_prefix("#include_next"))
                .map(str::trim);
            let Some(spec) = spec else { continue };
            if let Some(h) = spec.strip_prefix('<').and_then(|x| x.strip_suffix('>')) {
                let h = h.trim();
                if !self.included_c_headers.iter().any(|x| x == h) {
                    self.included_c_headers.push(h.to_string());
                }
            } else if spec.starts_with('"') && spec.contains(".h") {
                self.has_quoted_c_include = true;
            }
        }
    }

    /// Declarations the header index read from the included C headers.
    /// Their definitions reach the C compiler through the passthrough
    /// includes, so calls and references the AST cannot see are still real.
    pub fn feed_header_declarations(&mut self, names: &[String]) {
        self.header_declared.extend(names.iter().cloned());
    }

    /// Do any operand references point to a lowering-desugar internal
    /// (`__tuzo_*` variables — async task state, eh exception state)? The
    /// lowering passes deliberately *keep* origin spans on their synthesized
    /// casts (caret anchoring), so an `end == 0` guard cannot cover them;
    /// the authoritative tell is the referenced internals themselves.
    fn refs_tuzo_synth(e: &AstExpr) -> bool {
        let hit = |n: &str| n.starts_with("__tuzo");
        match &e.data {
            AstExprData::VarRef { name, .. } => hit(name),
            AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
                Self::refs_tuzo_synth(obj)
            }
            AstExprData::Unary { operand, .. } => Self::refs_tuzo_synth(operand),
            AstExprData::Paren(inner) | AstExprData::Cast { expr: inner, .. } => {
                Self::refs_tuzo_synth(inner)
            }
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                hit(name)
                    || callee.as_deref().map_or(false, Self::refs_tuzo_synth)
                    || args.iter().any(Self::refs_tuzo_synth)
            }
            _ => false,
        }
    }

    /// clang-measured wording/severity (c_standard_diagnostics_plan §G-expr):
    ///   warn "cast to 'char *' from smaller integer type 'int'"      (int → ptr)
    ///   warn "cast to smaller integer type 'int' from 'void *'"     (ptr → int)
    /// Same-width casts stay silent (`long` ↔ pointers are LP64-wide).
    fn check_cast_types(
        &mut self,
        line: &usize,
        col: &usize,
        end_line: usize,
        end_col: usize,
        target: &AstType,
        operand: &AstExpr,
        src: Option<&AstType>,
    ) {
        let Some(src) = src else { return };
        // C23 6.3.2.3p2: `nullptr_t` casts to pointers and `_Bool` only.
        if src.is_nullptr_t {
            if Self::nullptr_incompatible_with(target) {
                self.check_error_over(
                    *line,
                    *col,
                    end_line,
                    end_col,
                    &format!(
                        "cannot cast an object of type 'nullptr_t' to '{}'",
                        Self::type_display(target)
                    ),
                );
            }
            return;
        }
        // Source-span iron law: synthesized nodes carry `end == 0`
        // (`docs/plans/source_locations_debug_lsp_plan.md`).
        if end_line == 0 || end_col == 0 {
            return;
        }
        if self.is_foundation_source(*line) {
            return;
        }
        // Lowering-injected casts (async task state, eh exception state) keep
        // origin spans — detected through the `__tuzo_*` internals they wrap.
        if Self::refs_tuzo_synth(operand) {
            return;
        }
        // A function designator already has its fn-pointer type: casts
        // *from* it are same-width by construction (clang stays silent on
        // `(int (*)(int))fs_double_it`); the checker's loose VarRef typing
        // still calls the designator `int`, so resolve it from the symbol
        // table instead.
        if let AstExprData::VarRef { name, .. } = &operand.data {
            if let Some(sym) = self.symtab.as_ref().and_then(|st| st.lookup(name)) {
                if sym.kind == SymbolKind::Function {
                    return;
                }
            }
        }
        // A call to a whitelisted passthrough-C function has no signature in
        // the curated table (names only, by design), so its type falls back
        // to `int` — a width warning built on that guess would be false (the
        // real `dlsym` returns `void *`; clang stays silent on the textbook
        // `(fnptr)dlsym(...)`). A missed diagnostic here is the escape hatch
        // working as designed; a false error would not be.
        if let AstExprData::FuncCall { name, .. } = &operand.data {
            if !name.is_empty() && Self::c_stdlib_declares(self, name) {
                return;
            }
        }
        let is_ptr = |t: &AstType| Self::is_pointer_like(t);
        let width = |t: &AstType| -> i32 {
            if is_ptr(t) {
                64
            } else {
                Self::integral_bit_width(t)
            }
        };
        if Self::is_integral_type(src) && is_ptr(target) && !Self::is_int_literal_expr(operand) {
            let src_w = width(src);
            if src_w >= 0 && src_w < 64 {
                // Annotated over the cast expression, not a bare point: a
                // zero-width range renders in the editor as a mark that reads
                // as noise rather than a warning, while clang underlines the
                // whole `(char *)x`. `check_warning_over` keeps a single caret
                // when the node has no usable same-line end.
                self.check_warning_over(
                    *line,
                    *col,
                    end_line,
                    end_col,
                    cst::i18n::cast_from_smaller_integer(
                        Self::cast_pointer_spelling(target),
                        Self::type_display(src),
                    ),
                );
            }
        } else if is_ptr(src) && Self::is_integral_type(target) {
            let dst_w = width(target);
            if dst_w >= 0 && dst_w < 64 {
                self.check_warning_over(
                    *line,
                    *col,
                    end_line,
                    end_col,
                    cst::i18n::cast_to_smaller_integer(
                        Self::type_display(target),
                        Self::cast_pointer_spelling(src),
                    ),
                );
            }
        }
    }

    /// Spell a type the way the source would, for diagnostics. `{:?}` is the
    /// fallback for prims with no C spelling of their own, but plain `int`
    /// must read `int` (not `Int`) — these messages quote the user's code back
    /// at them (`illegal type 'int' in a dictionary literal`).
    fn type_display(t: &AstType) -> String {
        if t.is_nullptr_t {
            return "nullptr_t".into();
        }
        // Function-pointer / block declarators embed their base type in the
        // SUBTYPE (`binop (*g)(int)`), so the `_` arm below — which reads
        // `t.name` — had nothing to print and fell back to the bare `Debug` of
        // the prim: a fn-ptr typedef variable was reported as "Named *" in
        // assignment diagnostics. Render the declarator the way the user wrote
        // it instead.
        if t.is_fn_ptr || t.is_block {
            let ret = t
                .subtype
                .as_ref()
                .map(|s| Self::type_display(s))
                .unwrap_or_else(|| "void".into());
            let mut params = String::new();
            let mut bp = t.block_params.as_ref();
            while let Some(b) = bp {
                if !params.is_empty() {
                    params.push_str(", ");
                }
                params.push_str(&Self::type_display(b));
                bp = b.next.as_ref();
            }
            if params.is_empty() {
                params.push_str("void");
            }
            if t.is_variadic {
                params.push_str(", ...");
            }
            let star = if t.is_block { "^" } else { "*" };
            return format!(
                "{} ({}{})({})",
                ret,
                star,
                t.block_name.clone().unwrap_or_default(),
                params
            );
        }
        let mut s = match t.prim {
            TypePrim::Void => "void".to_string(),
            TypePrim::Char => "char".to_string(),
            TypePrim::Short => "short".to_string(),
            TypePrim::Int => "int".to_string(),
            TypePrim::Long => "long".to_string(),
            TypePrim::LongLong => "long long".to_string(),
            TypePrim::Float => "float".to_string(),
            TypePrim::Double => "double".to_string(),
            TypePrim::Bool => "BOOL".to_string(),
            TypePrim::Signed => "signed".to_string(),
            TypePrim::Unsigned => "unsigned".to_string(),
            TypePrim::Id => "id".to_string(),
            TypePrim::Class => "Class".to_string(),
            TypePrim::Sel => "SEL".to_string(),
            TypePrim::Instancetype => "instancetype".to_string(),
            _ => t.name.clone().unwrap_or_else(|| format!("{:?}", t.prim)),
        };
        // Show type_args in diagnostics: `NPArray<NPString *> *` instead of a
        // bare `NPArray *` — otherwise generic-mismatch errors read as
        // "NPArray * from NPArray *" and the user can't see the difference.
        if !t.type_args.is_empty() {
            let args = t
                .type_args
                .iter()
                .map(Self::type_display)
                .collect::<Vec<_>>()
                .join(", ");
            s.push_str(&format!("<{}>", args));
        }
        if t.is_pointer {
            // clang spells a const-qualified pointer level `int *const`
            // (probe_assign ①) — mirror it so the const-assignment message
            // quotes the type the user wrote.
            if t.is_const {
                s.push_str(" *const");
            } else {
                s.push_str(" *");
            }
        }
        s
    }

    /// Two pointer spellings name the same type when only declarator names
    /// differ (`int (*fp)(int)` vs `int (*)(int)`) — a name is not part of
    /// the type (C17 6.7.6p8). Used by the assignment family, which must not
    /// warn about assigning a function pointer to its own type.
    fn same_pointer_spelling(t: &AstType, v: &AstType) -> bool {
        let mut t = t.clone();
        let mut v = v.clone();
        Self::strip_declarator_names(&mut t);
        Self::strip_declarator_names(&mut v);
        Self::type_display(&t) == Self::type_display(&v)
    }

    fn strip_declarator_names(t: &mut AstType) {
        t.block_name = None;
        if let Some(sub) = t.subtype.as_mut() {
            Self::strip_declarator_names(sub);
        }
        let mut param = t.block_params.as_mut();
        while let Some(p) = param {
            Self::strip_declarator_names(p);
            param = p.next.as_mut();
        }
        for arg in &mut t.type_args {
            Self::strip_declarator_names(arg);
        }
    }

    // ─── `throws` reconciliation ────────────────────────────────────────
    /// Map a declaration's `throws` field onto the three-state reconciliation
    /// input. The parser encodes a bare `throws` ("declared to throw, type
    /// unstated") as a void-typed annotation, so `void` means "bare" here.
    fn throws_state(t: Option<&AstType>) -> Option<Option<AstType>> {
        match t {
            None => None,
            Some(ty) if ty.prim == TypePrim::Void && !ty.is_pointer => Some(None),
            Some(ty) => Some(Some(ty.clone())),
        }
    }

    /// Best-effort static type of a `@throw` operand. Deliberately
    /// conservative: `None` means "cannot say", and the reconciler then
    /// accepts any declared type. Message sends stay unjudged — the registry
    /// here is selector-only, so their class is not knowable.
    fn throw_expr_type(&self, e: &AstExpr) -> Option<AstType> {
        match &e.data {
            AstExprData::AtString(_) => {
                let mut t = AstType::new(TypePrim::Id);
                t.is_pointer = true;
                Some(t)
            }
            AstExprData::String(_) => {
                // A bare C string is not an object — `@throw "boom"` is a bug
                // the type check should be able to name.
                let mut t = AstType::new(TypePrim::Char);
                t.is_pointer = true;
                Some(t)
            }
            AstExprData::Cast { target_type, .. } => Some(target_type.clone()),
            AstExprData::VarRef { name, .. } => self.lookup_scope_var_type(name),
            _ => None,
        }
    }

    /// Type of a name visible in the body being checked (locals + params,
    /// innermost scope first). `None` when unknown — never guess.
    fn lookup_scope_var_type(&self, name: &str) -> Option<AstType> {
        self.lookup_scope_var_binding(name).map(|(ty, _)| ty)
    }

    /// Full binding lookup: declared type plus the binding's ISO C `register`
    /// storage class. Innermost scope wins, so shadowing is resolved by the
    /// same walk that resolves the type.
    fn lookup_scope_var_binding(&self, name: &str) -> Option<(AstType, bool)> {
        for scope in self.scope_vars.iter().rev() {
            for (n, t, is_register, _, _) in scope.iter().rev() {
                if n == name {
                    return Some((t.clone(), *is_register));
                }
            }
        }
        None
    }

    /// True when taking the address of `e` would compute the address of an
    /// object declared with the `register` storage class (C 6.5.3.2p1).
    ///
    /// Mirrors Clang's `getPrimaryDecl` (clang/lib/Sema/SemaExpr.cpp,
    /// llvm-project 8e8d8275): a subscript only reaches its base object when
    /// the base is an ARRAY (array-to-pointer decay, the implicit conversion
    /// forbidden by C 6.7.1p6 footnote); `p[i]` on a register POINTER names
    /// the pointed-to object and stays addressable. `*p` and `p->m` likewise
    /// name storage reached through a pointer, never the register object.
    fn addr_operand_is_register(&self, e: &AstExpr) -> bool {
        match &e.data {
            AstExprData::VarRef { name, .. } => self
                .lookup_scope_var_binding(name)
                .is_some_and(|(_, is_register)| is_register),
            AstExprData::Paren(inner) => self.addr_operand_is_register(inner),
            AstExprData::Subscript { object, key } => [object, key].into_iter().any(|base| {
                self.addr_operand_is_register(base)
                    && self
                        .register_subobject_type(base)
                        .is_some_and(|ty| ty.is_array)
            }),
            AstExprData::PropRef {
                obj,
                is_arrow: false,
                ..
            } => self.addr_operand_is_register(obj),
            _ => false,
        }
    }

    // Clang SemaExpr.cpp CheckAddressOfOperand: a receiver passed by address must denote storage.
    fn value_receiver_addressable(expr: &AstExpr) -> bool {
        match &expr.data {
            AstExprData::VarRef { .. } | AstExprData::Unary { op: 3, .. } => true,
            AstExprData::Paren(inner) => Self::value_receiver_addressable(inner),
            AstExprData::PropRef {
                obj,
                prop: None,
                is_arrow,
                ..
            } => *is_arrow || Self::value_receiver_addressable(obj),
            AstExprData::Subscript { object, key } => [object, key].into_iter().any(|base| {
                base.expr_type.as_ref().is_some_and(|ty| {
                    ty.is_pointer || (ty.is_array && Self::value_receiver_addressable(base))
                })
            }),
            _ => false,
        }
    }

    fn register_subobject_type(&self, expr: &AstExpr) -> Option<AstType> {
        match &expr.data {
            AstExprData::VarRef { name, .. } => self.lookup_scope_var_type(name),
            AstExprData::Paren(inner) => self.register_subobject_type(inner),
            AstExprData::Subscript { object, key } => [object, key].into_iter().find_map(|base| {
                let ty = self.register_subobject_type(base)?;
                if ty.is_array {
                    ty.subtype.map(|element| *element)
                } else {
                    None
                }
            }),
            AstExprData::PropRef {
                obj,
                name,
                is_arrow: false,
                ..
            } => {
                let ty = self.register_subobject_type(obj)?;
                self.aggregate_field_type(&ty, name)
            }
            _ => None,
        }
    }

    // Clang Sema.cpp, ImpCastExprToType: diagnose the direct declaration
    // reference at array-to-pointer conversion, not every use of its name.
    fn check_register_array_decay(&mut self, expr: &AstExpr) {
        let AstExprData::VarRef { name, .. } = &expr.data else {
            return;
        };
        let Some((ty, true)) = self.lookup_scope_var_binding(name) else {
            return;
        };
        if !ty.is_array {
            return;
        }
        self.check_error_over(
            expr.line,
            expr.col,
            expr.end_line,
            expr.end_col,
            "address of register variable requested",
        );
    }

    fn check_value_expr(&mut self, expr: &mut AstExpr) -> Option<AstType> {
        self.check_register_array_decay(expr);
        self.check_expr(expr)
    }

    /// True when `name` is currently proven non-null by control flow
    /// (`if (x) { ... }`). Innermost scope wins, matching `scope_vars` order.
    fn is_narrowed_nonnull(&self, name: &str) -> bool {
        self.narrowed.iter().rev().any(|s| s.contains(name))
    }

    /// Peel the `(...)` / explicit-cast wrappers down to the operand that
    /// carries the real type. The `_Block_copy` idiom *requires* the cast
    /// (`_Block_copy((const void *)blk)`, to silence the ABI's own
    /// pointer-conversion warning), so the cast target is always `void *` and
    /// tells us nothing — the operand underneath is what has to be judged.
    fn peel_casts(e: &AstExpr) -> &AstExpr {
        match &e.data {
            AstExprData::Paren(inner) | AstExprData::Cast { expr: inner, .. } => {
                Self::peel_casts(inner)
            }
            _ => e,
        }
    }

    /// `true` only when a `_Block_copy`/`_Block_release` operand is *provably*
    /// not a block.
    ///
    /// Deliberately narrow, per the project's "missing a bug is acceptable, a
    /// false positive is not" rule: a block literal and any block-typed or
    /// block-typedef'd value are blocks; `id`/`instancetype`/`void *` and
    /// anything whose type we cannot read stay silent (a block legitimately
    /// lives in an `id`/`void *` between a copy and its release, which is
    /// exactly how NPTimer's ivar is spelled). What remains — a named class
    /// pointer, `char *`, a struct pointer — can only be a bug: the ABI will
    /// read it as a block header.
    fn block_operand_is_provably_not_a_block(&self, a: &AstExpr) -> bool {
        let inner = Self::peel_casts(a);
        if matches!(inner.data, AstExprData::Block { .. }) {
            return false;
        }
        let ty = match &inner.data {
            AstExprData::VarRef { name, .. } => self
                .lookup_scope_var_type(name)
                .or_else(|| inner.expr_type.as_ref().map(|t| (**t).clone())),
            _ => inner.expr_type.as_ref().map(|t| (**t).clone()),
        };
        let Some(ty) = ty else { return false };
        if ty.is_block || ty.is_fn_ptr {
            return false;
        }
        // A typedef'd block alias carries no `is_block` on the spelling
        // (`SimpleBlock blk` is just a named type) — same lookup the block
        // invocation path needs, same reason.
        if let Some(n) = ty.name.as_ref() {
            if self.block_alias_names.contains(n) || self.typedef_blocks.contains_key(n) {
                return false;
            }
        }
        if !ty.is_pointer {
            // A bare scalar is also not a block, but only a *known* pointer
            // shape is reported — see the doc comment.
            return false;
        }
        // `void *` (and `id`, `instancetype`, `Class`, `SEL`) are where a block
        // can legitimately be parked: not provably wrong.
        if matches!(
            ty.prim,
            TypePrim::Void
                | TypePrim::Id
                | TypePrim::Instancetype
                | TypePrim::Class
                | TypePrim::Sel
        ) {
            return false;
        }
        // A named class pointer, `char *`, or a struct pointer.
        ty.prim == TypePrim::Named || ty.prim == TypePrim::Char || ty.is_struct
    }

    /// The nullability an argument expression *carries*, or `None` when unknown.
    ///
    /// Deliberately narrow — only shapes whose declared annotation we can read
    /// off:
    /// - a variable (its declared type in `scope_vars` / an ivar),
    /// - an explicit cast (the target type's annotation),
    /// - a message send (the declared method return annotation).
    ///
    /// Anything else (literals, arithmetic, a call's result) is `None` = "say
    /// nothing", which is what keeps this diagnostic from flooding: only a
    /// *provably* nullable value passed to a `nonnull` parameter is reported,
    /// exactly like ObjC's `-Wnullable-to-nonnull-conversion`.
    fn arg_nullability(&self, a: &AstExpr) -> Option<Nullability> {
        match &a.data {
            AstExprData::VarRef { name, .. } => {
                let t = self
                    .lookup_scope_var_type(name)
                    .or_else(|| a.expr_type.as_ref().map(|t| (**t).clone()))?;
                if t.nulls == Nullability::Unspecified {
                    None
                } else {
                    Some(t.nulls)
                }
            }
            AstExprData::Cast { target_type, .. } => {
                if target_type.nulls == Nullability::Unspecified {
                    None
                } else {
                    Some(target_type.nulls)
                }
            }
            AstExprData::Paren(inner) => self.arg_nullability(inner),
            AstExprData::MsgSend { selector, .. } => self
                .method_returns
                .get(selector)
                .and_then(|r| r.as_ref())
                .map(|t| t.nulls)
                .filter(|n| *n != Nullability::Unspecified),
            _ => None,
        }
    }

    /// `nullable` value flowing into a `nonnull` parameter — an **error**, not a
    /// warning: the callee is entitled to dereference without a check, so this
    /// is a latent nil dereference at runtime, and the whole point of the
    /// annotation is to make it a compile error.
    ///
    /// Skipped when the value is flow-narrowed non-null in this branch, and
    /// when the argument type is unknown (see `arg_nullability`).
    fn check_block_call(&mut self, block: &AstType, args: &[AstExpr], line: usize, col: usize) {
        let mut params = Vec::new();
        let mut current = block.block_params.as_deref();
        while let Some(param) = current {
            params.push(param);
            current = param.next.as_deref();
        }
        let required = params.len();
        if block.is_variadic {
            if args.len() < required {
                self.check_error(
                    line,
                    col,
                    cst::i18n::block_min_arguments(required, args.len()),
                );
            }
        } else if args.len() != required {
            self.check_error(
                line,
                col,
                cst::i18n::block_argument_count(required, args.len()),
            );
        }
        for (index, (param, arg)) in params.iter().zip(args).enumerate() {
            self.check_nullability_transfer(param, arg);
            if let Some(actual) = arg.expr_type.as_deref() {
                // Same clang wording as the C call path (6.3.2.3p2); the
                // generic "argument N ... expected" message below stays for
                // every other mismatch.
                if actual.is_nullptr_t && Self::nullptr_incompatible_with(param) {
                    self.check_error_over(
                        arg.line,
                        arg.col,
                        arg.end_line,
                        arg.end_col,
                        cst::i18n::pass_incompatible_nullptr(Self::type_display(param)),
                    );
                    continue;
                }
                let compatible = if param.is_pointer && actual.is_array {
                    actual.subtype.as_deref().is_some_and(|element| {
                        param
                            .subtype
                            .as_deref()
                            .is_some_and(|expected| self.arg_type_ok(expected, element))
                    })
                } else {
                    self.arg_type_ok(param, actual)
                };
                if !compatible && !(param.is_pointer && Self::is_null_pointer_constant(arg)) {
                    self.check_error_over(
                        arg.line,
                        arg.col,
                        arg.end_line,
                        arg.end_col,
                        cst::i18n::block_argument_type(
                            index + 1,
                            Self::type_display(actual),
                            Self::type_display(param),
                        ),
                    );
                }
            }
        }
    }

    fn check_nullability_transfer(&mut self, param: &AstType, arg: &AstExpr) {
        if param.nulls != Nullability::Nonnull {
            return;
        }
        if let AstExprData::VarRef { name, .. } = &arg.data {
            if self.is_narrowed_nonnull(name) {
                return;
            }
        }
        // A literal nil is statically known-null — strictly worse than a
        // maybe-nil value. clang's -Wnonnull flags `f(nil)` for the same
        // reason (verified against the host SDK). Only for pointer-ish
        // parameters: `nonnull int` is meaningless and handled by the
        // non-pointer diagnostic family, not here.
        let pointerish = param.is_pointer
            || matches!(
                param.prim,
                TypePrim::Id | TypePrim::Instancetype | TypePrim::Class
            );
        if pointerish && Self::is_nil_or_zero(arg) {
            self.check_error_over(arg.line, arg.col, arg.end_line, arg.end_col,
                "null passed to a callee that requires a non-null argument — pass a real object, or declare the parameter 'nullable'");
            return;
        }
        if self.arg_nullability(arg) != Some(Nullability::Nullable) {
            return;
        }
        let pname = param.name.clone().unwrap_or_else(|| "object".into());
        self.check_error_over(arg.line, arg.col, arg.end_line, arg.end_col, &format!(
            "nullable value passed to nonnull parameter '{}' — the callee may assume it is non-nil; guard with 'if (x)' or pass a non-null value",
            pname));
    }

    /// Names a condition proves non-null, as `(then, else)`.
    ///
    /// Handles only the shapes where the implication is sound and obvious:
    /// `if (x)`, `if (!x)`, `if (x != nil)`, `if (x == nil)`. Anything else
    /// narrows nothing — a missed narrowing costs a spurious diagnostic, but a
    /// *wrong* one would hide a real nil dereference, so the bias is
    /// deliberately conservative.
    fn narrow_from_cond(
        cond: &AstExpr,
    ) -> (
        std::collections::HashSet<String>,
        std::collections::HashSet<String>,
    ) {
        let mut then_set = std::collections::HashSet::new();
        let mut else_set = std::collections::HashSet::new();
        match &cond.data {
            // `if (x)` — truthy in the then arm, nil/falsy in the else arm.
            AstExprData::VarRef { name, .. } => {
                then_set.insert(name.clone());
                else_set.insert(name.clone());
            }
            AstExprData::Paren(inner) => return Self::narrow_from_cond(inner),
            // `if (!x)` — inverted: the then arm proves x is NOT non-null.
            // Unary `!` is op 8 in the parser (`~` is 7).
            AstExprData::Unary { op: 8, operand, .. } => {
                if let AstExprData::VarRef { name, .. } = &operand.data {
                    else_set.insert(name.clone());
                }
            }
            // `if (x != nil)` → then arm has x; `if (x == nil)` → else arm does.
            AstExprData::Binary { op, left, right } if *op == 12 || *op == 13 => {
                let is_eq = *op == 12;
                if let (AstExprData::VarRef { name, .. }, true) =
                    (&left.data, Self::is_nil_or_zero(right))
                {
                    if is_eq {
                        else_set.insert(name.clone());
                    } else {
                        then_set.insert(name.clone());
                    }
                }
                // Mirrored form: `nil != x`.
                if let (AstExprData::VarRef { name, .. }, true) =
                    (&right.data, Self::is_nil_or_zero(left))
                {
                    if is_eq {
                        else_set.insert(name.clone());
                    } else {
                        then_set.insert(name.clone());
                    }
                }
            }
            _ => {}
        }
        (then_set, else_set)
    }

    /// True when control cannot fall out of the bottom of `s` — `return`,
    /// `throw`, a `goto`, or a compound whose final statement does. Used to
    /// justify narrowing the statements that follow an `if`.
    ///
    /// `break` / `continue` are deliberately excluded: they only exit an
    /// enclosing loop or switch, so narrowing after them would need to know
    /// which construct that is, and a wrong answer here would *hide* a real
    /// nil dereference.
    fn exits_unconditionally(s: &AstStmt) -> bool {
        match &s.data {
            AstStmtData::Return(_) | AstStmtData::Throw(_) | AstStmtData::Goto(_) => true,
            AstStmtData::Compound(inner) => inner.last().is_some_and(Self::exits_unconditionally),
            AstStmtData::Attributed { statement, .. } => statement
                .as_deref()
                .is_some_and(Self::exits_unconditionally),
            AstStmtData::If { then, else_, .. } => match else_ {
                Some(e) => Self::exits_unconditionally(then) && Self::exits_unconditionally(e),
                None => false,
            },
            _ => false,
        }
    }

    /// A literal that can only compare equal to a nil/zero pointer.
    ///
    /// `nil` / `NULL` reach the AST as plain variables (the elaborator maps
    /// `CstExprKind::Nil` → `VarRef { name: "nil" }`), so they are matched by
    /// name — there are no dedicated expression variants.
    fn is_nil_or_zero(e: &AstExpr) -> bool {
        match &e.data {
            AstExprData::Int(0) | AstExprData::Bool(false) => true,
            AstExprData::VarRef { name, .. } => name == "nil" || name == "NULL",
            AstExprData::Paren(inner) => Self::is_nil_or_zero(inner),
            _ => false,
        }
    }

    /// C23 `nullptr`, possibly parenthesized (`_Generic` control matching).
    fn is_nullptr_operand(e: &AstExpr) -> bool {
        match e.kind {
            AstExprKind::Nullptr => true,
            _ => match &e.data {
                AstExprData::Paren(inner) => Self::is_nullptr_operand(inner),
                _ => false,
            },
        }
    }

    fn is_null_pointer_constant(e: &AstExpr) -> bool {
        match &e.data {
            AstExprData::Int(0) => true,
            AstExprData::Paren(inner) => Self::is_null_pointer_constant(inner),
            AstExprData::Cast { target_type, expr } => {
                Self::is_integral_type(target_type) && Self::is_null_pointer_constant(expr)
            }
            AstExprData::VarRef { name, .. } => name == "nil" || name == "NULL",
            _ => false,
        }
    }

    /// The class a pointer type names (`NPError *` -> `NPError`).
    fn class_name_of(t: &AstType) -> Option<String> {
        // Symbol-table lookups key the BASE class: class_ref may carry the
        // instantiation spelling (`NPMutableArray<NPString *>`) for codegen's
        // monomorphized-clone dispatch, and the registry has no entry under
        // that mangled name. Codegen reads class_ref raw; this helper is the
        // symtab-facing spelling.
        let raw = t.class_ref.clone().or_else(|| t.name.clone())?;
        Some(raw.split('<').next().unwrap_or(&raw).to_string())
    }

    /// Is a `@throw` of `actual` covered by a declared `throws(declared)`?
    /// Subclasses are accepted; `id` on either side is accepted (an object of
    /// unstated class). Anything not *provably* a mismatch is accepted: this
    /// is a reconciliation aid, and a false error here costs more than a
    /// missed one.
    fn throw_type_matches(&self, actual: &AstType, declared: &AstType) -> bool {
        let is_id = |t: &AstType| t.prim == TypePrim::Id || t.prim == TypePrim::Instancetype;
        if is_id(actual) || is_id(declared) {
            return true;
        }
        if Self::is_object_type(actual) != Self::is_object_type(declared) {
            return false;
        }
        if !Self::is_object_type(actual) {
            return true; // scalars: C's usual conversions apply
        }
        let (Some(a), Some(d)) = (Self::class_name_of(actual), Self::class_name_of(declared))
        else {
            return true; // unnamed pointer — cannot disprove
        };
        if a == d {
            return true;
        }
        let Some(ref st) = self.symtab else {
            return true;
        };
        // Only judge when both names resolve to classes of this unit: an
        // unresolved spelling (namespace-qualified, or defined in another TU)
        // is not evidence of a mismatch.
        if st.find_class(&a).is_none() || st.find_class(&d).is_none() {
            return true;
        }
        self.is_subclass_of(st, &a, &d)
    }

    fn is_subclass_of(&self, st: &SymbolTable, sub: &str, sup: &str) -> bool {
        let mut cur = sub.to_string();
        for _ in 0..64 {
            // Cycle guard: a malformed superclass chain must not hang.
            if cur == sup {
                return true;
            }
            match st.find_class(&cur).map(|c| &c.data) {
                Some(SymbolData::Class {
                    superclass: Some(s),
                    ..
                }) if !s.is_empty() => cur = s.clone(),
                _ => return false,
            }
        }
        false
    }

    /// Human-readable type spelling for `throws` diagnostics.
    fn type_desc(t: &AstType) -> String {
        let named = t.name.clone();
        let base = match t.prim {
            TypePrim::Id => "id".to_string(),
            TypePrim::Instancetype => "instancetype".to_string(),
            TypePrim::Class => "Class".to_string(),
            TypePrim::Sel => "SEL".to_string(),
            TypePrim::Param => "T".to_string(),
            TypePrim::Void => "void".to_string(),
            _ => named.unwrap_or_else(|| match t.prim {
                TypePrim::Char => "char".to_string(),
                TypePrim::Short => "short".to_string(),
                TypePrim::Int => "int".to_string(),
                TypePrim::Long => "long".to_string(),
                TypePrim::LongLong => "long long".to_string(),
                TypePrim::Float => "float".to_string(),
                TypePrim::Double => "double".to_string(),
                TypePrim::Bool => "BOOL".to_string(),
                TypePrim::Signed => "signed".to_string(),
                TypePrim::Unsigned => "unsigned".to_string(),
                _ => "?".to_string(),
            }),
        };
        if t.is_pointer && !base.ends_with('*') {
            format!("{} *", base)
        } else {
            base
        }
    }

    /// Reconcile the body's `@throw` statements with the declaration's
    /// `throws` annotation, mirroring Java's checked exceptions:
    /// `throws(T)` must cover every `@throw` in the body (subclasses allowed);
    /// a bare `throws` must be telling the truth; an unannotated declaration
    /// may only throw where a local `@catch` handles it.
    fn reconcile_throws(&mut self, name: Option<&str>, line: usize, col: usize) {
        let who = match name {
            Some(n) => format!("'{}'", n),
            None => "this declaration".to_string(),
        };
        match self.throws_ann.clone() {
            None => {
                for (l, c) in std::mem::take(&mut self.uncaught_throws) {
                    self.check_error(
                        l,
                        c,
                        &format!(
                            "'@throw' escapes {} without a 'throws' annotation; declare it with \
                             'throws(<type>)' or handle it with a local '@try'",
                            who
                        ),
                    );
                }
            }
            Some(None) => {
                // Under `-eh checked` every `@throw` was rewritten before this
                // ran, so an empty list here proves nothing.
                if !self.eh_checked && self.thrown.is_empty() {
                    self.check_error(
                        line,
                        col,
                        &format!(
                            "{} is marked 'throws' but its body never executes '@throw'",
                            who
                        ),
                    );
                }
            }
            Some(Some(declared)) => {
                for (l, c, ty) in std::mem::take(&mut self.thrown) {
                    if let Some(actual) = ty {
                        if !self.throw_type_matches(&actual, &declared) {
                            self.check_error(
                                l,
                                c,
                                &format!(
                                    "'@throw' of type '{}' does not match the declared \
                                     'throws({})'",
                                    Self::type_desc(&actual),
                                    Self::type_desc(&declared)
                                ),
                            );
                        }
                    }
                }
            }
        }
    }

    // ─── printf-style format checking (-Wformat, step 1: %@) ───────────

    /// Selectors whose first argument is an NPString format literal followed by
    /// printf-style variadic args (the `%@` family). Only this whitelist is
    /// scanned — a random method that happens to take an NPString is not a
    /// format consumer, and scanning it would false-positive.
    const FORMAT_MSGSENDS: &[&str] = &[
        "stringWithFormat:",
        "initWithFormat:",
        "appendFormat:",
        "stringByAppendingFormat:",
    ];

    /// Runtime primitives whose C contract is nil-safe (`if (!obj) return;` /
    /// `return NULL;` — verified in runtime.c: `tuzo_release` :222,
    /// `tuzo_retain` :214, `tuzo_autorelease` :246). A nullable argument to
    /// these is the documented calling convention, not a bug: ARC's scope-end
    /// injection releases locals the analyzer cannot prove non-nil, and
    /// release-before-nil is a normal MRC idiom. A tuzo-visible `nonnull`
    /// declaration of one is a lie, and the nullability transfer check refuses
    /// to enforce it (enforcing it would make every ARC program with a
    /// nullable local fail to compile).
    const NIL_SAFE_RUNTIME_FNS: &[&str] = &["tuzo_release", "tuzo_retain", "tuzo_autorelease"];

    /// The Clang Blocks ABI entry points. Their prototype is
    /// `void *_Block_copy(const void *)` / `void _Block_release(const void *)`,
    /// so the C type system accepts *any* pointer — the operand's block-ness is
    /// not expressed in the signature and cannot be. A non-block operand is
    /// read as a block header and dereferenced (`_Block_copy` inspects
    /// `isa`/`flags`), which segfaults on the spot: the NPSortDescriptor probe
    /// passed an `NPString *` key and died before printing its first line. The
    /// checker supplies the check the ABI cannot.
    const BLOCK_RUNTIME_FNS: &[&str] = &["_Block_copy", "_Block_release"];

    /// Extract conversion characters from a printf- or scanf-style literal.
    /// Length modifiers and widths are skipped; scanf assignment suppression
    /// consumes no argument, and scansets are consumed as one conversion.
    fn format_specifiers(fmt: &str, scanf: bool) -> Vec<char> {
        Self::format_conversions(fmt, scanf)
            .into_iter()
            .flat_map(|(_, _, stars, spec)| std::iter::repeat('d').take(stars).chain([spec]))
            .collect()
    }

    fn format_conversions(fmt: &str, scanf: bool) -> Vec<(usize, usize, usize, char)> {
        let offsets: Vec<usize> = fmt
            .char_indices()
            .map(|(i, _)| i)
            .chain([fmt.len()])
            .collect();
        let chars: Vec<char> = fmt.chars().collect();
        let mut specs = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] != '%' {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            if i >= chars.len() {
                break;
            }
            if chars[i] == '%' {
                i += 1;
                continue;
            }
            let assignment_suppressed = scanf && chars[i] == '*';
            if assignment_suppressed {
                i += 1;
            }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '$') {
                i += 1;
            }
            let mut dynamic_args = 0;
            while i < chars.len()
                && matches!(
                    chars[i],
                    '-' | '+' | ' ' | '#' | '\'' | '.' | '*' | '0'..='9' | '$'
                )
            {
                if !scanf && chars[i] == '*' {
                    dynamic_args += 1;
                }
                i += 1;
            }
            while i < chars.len() && matches!(chars[i], 'l' | 'h' | 'z' | 't' | 'j' | 'q' | 'L') {
                i += 1;
            }
            if i >= chars.len() {
                break;
            }
            let spec = chars[i];
            if scanf && spec == '[' {
                i += 1;
                if i < chars.len() && chars[i] == '^' {
                    i += 1;
                }
                if i < chars.len() && chars[i] == ']' {
                    i += 1;
                }
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
                if !assignment_suppressed {
                    specs.push((offsets[start], offsets[i], 0, '['));
                }
            } else {
                i += 1;
                if !assignment_suppressed {
                    specs.push((offsets[start], offsets[i], dynamic_args, spec));
                }
            }
        }
        specs
    }

    /// Map a printf conversion character to the argument kind it consumes.
    /// Unknown conversions return `None` and are simply not type-checked
    /// (exotic specifiers are UB territory — clang's domain, not ours).
    fn format_arg_kind(c: char) -> Option<FormatArgKind> {
        match c {
            '@' => Some(FormatArgKind::Object),
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' | 'b' | 'B' | 'c' => Some(FormatArgKind::Int),
            'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A' => Some(FormatArgKind::Float),
            's' => Some(FormatArgKind::Str),
            'p' => Some(FormatArgKind::Ptr),
            _ => None,
        }
    }

    fn scanf_format_arg_kind(c: char) -> Option<FormatArgKind> {
        match c {
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' | 'n' => Some(FormatArgKind::IntPtr),
            'f' | 'e' | 'g' | 'a' | 'F' | 'E' | 'G' | 'A' => Some(FormatArgKind::FloatPtr),
            's' | '[' => Some(FormatArgKind::StrPtr),
            'c' | 'p' => Some(FormatArgKind::Ptr),
            _ => None,
        }
    }

    /// Human-readable description of a format argument kind, used in warnings.
    fn format_kind_desc(k: FormatArgKind) -> &'static str {
        match k {
            FormatArgKind::Object => "an object (id / class pointer)",
            FormatArgKind::Int => "an integer",
            FormatArgKind::Float => "a floating-point value",
            FormatArgKind::FloatPtr => "a pointer to floating-point storage",
            FormatArgKind::IntPtr => "a pointer to integer storage",
            FormatArgKind::StrPtr => "a pointer to character storage",
            FormatArgKind::Str => "a C string (char *)",
            FormatArgKind::Ptr => "a pointer",
        }
    }

    /// Does `arg` satisfy the kind its specifier wants? Loose where C is
    /// loose: any pointer kind satisfies `%p`; integers of any width satisfy
    /// any integer conversion; `%s` strictly wants a `char *`.
    fn format_kinds_compatible(spec: FormatArgKind, arg: FormatArgKind) -> bool {
        use FormatArgKind::*;
        match (spec, arg) {
            (Object, Object) => true,
            (Int, Int) => true,
            (Float, Float) => true,
            (FloatPtr, FloatPtr) | (IntPtr, IntPtr) | (StrPtr, StrPtr) => true,
            (Str, Str) => true,
            (Ptr, Str)
            | (Ptr, Ptr)
            | (Ptr, Object)
            | (Ptr, FloatPtr)
            | (Ptr, IntPtr)
            | (Ptr, StrPtr) => true,
            _ => false,
        }
    }

    /// Classify a declared type for format matching. `None` = "can't tell"
    /// (e.g. a non-pointer named type is a typedef of unknown arity —
    /// `size_t` is an int but a struct alias is not, and the checker has no
    /// scalar-alias table).
    fn type_format_kind(t: &AstType, scanf: bool) -> Option<FormatArgKind> {
        if t.is_array {
            let element = t.subtype.as_deref().map(|sub| sub.prim).unwrap_or(t.prim);
            return Some(if element == TypePrim::Char {
                if scanf {
                    FormatArgKind::StrPtr
                } else {
                    FormatArgKind::Str
                }
            } else {
                FormatArgKind::Ptr
            });
        }
        match t.prim {
            TypePrim::Char => {
                if t.is_pointer {
                    Some(if scanf {
                        FormatArgKind::StrPtr
                    } else {
                        FormatArgKind::Str
                    })
                } else {
                    Some(FormatArgKind::Int)
                }
            }
            TypePrim::Short
            | TypePrim::Int
            | TypePrim::Long
            | TypePrim::LongLong
            | TypePrim::Signed
            | TypePrim::Unsigned
            | TypePrim::Bool => {
                if t.is_pointer {
                    Some(if scanf {
                        FormatArgKind::IntPtr
                    } else {
                        FormatArgKind::Ptr
                    })
                } else {
                    Some(FormatArgKind::Int)
                }
            }
            TypePrim::Float | TypePrim::Double => {
                if t.is_pointer {
                    Some(if scanf {
                        FormatArgKind::FloatPtr
                    } else {
                        FormatArgKind::Ptr
                    })
                } else {
                    Some(FormatArgKind::Float)
                }
            }
            // `id` is the checker's own "can't tell": every untyped call result
            // and every sender whose selector is invisible in this TU lands here
            // (`[sp respondsToSelector:]` has no Foundation declaration, so its
            // `BOOL` never reaches the signature table). Calling that "an
            // object" puts a warning under perfectly valid `printf("%d", [sp
            // respondsToSelector:@selector(color)])` — clang resolves the
            // selector and stays silent. Leave the slot unchecked, exactly as
            // this pass does for any argument it cannot prove.
            TypePrim::Id | TypePrim::Instancetype => None,
            TypePrim::Class => Some(if scanf {
                FormatArgKind::Ptr
            } else {
                FormatArgKind::Object
            }),
            TypePrim::Named => {
                if t.is_pointer {
                    Some(if scanf {
                        FormatArgKind::Ptr
                    } else {
                        FormatArgKind::Object
                    })
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Conservative classification of an argument expression. `None` means
    /// "can't tell" — the slot is left unchecked: this checker types every
    /// call as `id`, so judging call results would false-positive on
    /// integer-returning helpers like `[n intValue]`. Only provable facts
    /// (literals, casts, locals/params with known types) classify.
    fn arg_format_kind(&self, e: &AstExpr, scanf: bool) -> Option<FormatArgKind> {
        match &e.data {
            AstExprData::Int(_) | AstExprData::Char(_) | AstExprData::Bool(_) => {
                Some(FormatArgKind::Int)
            }
            AstExprData::Float(_) => Some(FormatArgKind::Float),
            // Bare C string: `char *` (same rule as the generic bare-string
            // argument check — it is not an object).
            AstExprData::String(_) => Some(FormatArgKind::Str),
            AstExprData::AtString(_) => Some(FormatArgKind::Object),
            // A cast states its target type explicitly — user intent, reliable.
            AstExprData::Cast { target_type, .. } => Self::type_format_kind(target_type, scanf),
            AstExprData::VarRef { name, .. } => {
                for scope in self.scope_vars.iter().rev() {
                    for (vname, vtype, _, _, _) in scope.iter() {
                        if vname == name {
                            return Self::type_format_kind(vtype, scanf);
                        }
                    }
                }
                None
            }
            AstExprData::Unary { op: 4, operand, .. } => {
                if let AstExprData::VarRef { name, .. } = &operand.data {
                    for scope in self.scope_vars.iter().rev() {
                        for (vname, vtype, _, _, _) in scope.iter() {
                            if vname == name {
                                return Some(if scanf {
                                    match vtype.prim {
                                        TypePrim::Float | TypePrim::Double => {
                                            FormatArgKind::FloatPtr
                                        }
                                        TypePrim::Char => FormatArgKind::StrPtr,
                                        TypePrim::Short
                                        | TypePrim::Int
                                        | TypePrim::Long
                                        | TypePrim::LongLong
                                        | TypePrim::Signed
                                        | TypePrim::Unsigned
                                        | TypePrim::Bool => FormatArgKind::IntPtr,
                                        _ => FormatArgKind::Ptr,
                                    }
                                } else {
                                    FormatArgKind::Ptr
                                });
                            }
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Check the format string against the variadic arguments that follow
    /// it: every specifier must have an argument, extra arguments warn
    /// (they are silently ignored at runtime), and each argument's kind
    /// must be compatible with its specifier. Unclassifiable arguments
    /// leave their slots unchecked (see `arg_format_kind`).
    fn check_format_args(
        &mut self,
        fmt: &str,
        args: &[AstExpr],
        line: usize,
        col: usize,
        what: &str,
        scanf: bool,
    ) {
        let specs = Self::format_specifiers(fmt, scanf);
        self.check_format_specs(args, line, col, what, scanf, specs);
    }

    fn check_format_specs(
        &mut self,
        args: &[AstExpr],
        line: usize,
        col: usize,
        what: &str,
        scanf: bool,
        specs: Vec<char>,
    ) {
        // Count check first: a mismatch makes positional pairing meaningless,
        // so kind checks below are skipped when the counts disagree.
        if specs.len() != args.len() {
            let (more, side) = if specs.len() > args.len() {
                ("more format specifiers than", "arguments")
            } else {
                ("more arguments than", "format specifiers")
            };
            self.check_warning(
                line,
                col,
                &format!("format string of {} has {} {}", what, more, side),
            );
            return;
        }
        for (i, c) in specs.iter().enumerate() {
            let Some(spec) = (if scanf {
                Self::scanf_format_arg_kind(*c)
            } else {
                Self::format_arg_kind(*c)
            }) else {
                continue;
            };
            let Some(a) = args.get(i) else { continue };
            let Some(arg) = self.arg_format_kind(a, scanf) else {
                continue;
            };
            if !Self::format_kinds_compatible(spec, arg) {
                let mut msg = format!(
                    "format specifier %{c} (argument {} of {what}) expects {exp}, but the argument is {got}",
                    i + 1,
                    exp = Self::format_kind_desc(spec),
                    got = Self::format_kind_desc(arg),
                );
                // Hint for the two classic mixups.
                if spec == FormatArgKind::Object {
                    msg.push_str(" — use %d/%s/%f for scalars");
                } else if arg == FormatArgKind::Object {
                    msg.push_str(" — use %@ for NPString objects");
                }
                self.check_warning_over(a.line, a.col, a.end_line, a.end_col, &msg);
            }
        }
    }

    /// `NPPrintf`/`NPPrintln`/`NPScanf` are the standard-I/O builtins: the
    /// format is an NPString whose literal `%?` conversions are resolved at
    /// compile time from the static argument type (no runtime type query),
    /// and input `%?` requires `&target` so the storage type is known.
    /// Ordinary printf/scanf conversions keep their usual meaning and stay
    /// under `check_format_specs`.
    fn check_tuzo_io_call(&mut self, name: &str, args: &[AstExpr], line: usize, col: usize) {
        let input = name == "NPScanf";
        let Some(fmt_expr) = args.first() else {
            self.check_error(line, col, &format!("{name} requires an NPString * format"));
            return;
        };
        let mut literal = fmt_expr;
        while let AstExprData::Paren(inner) = &literal.data {
            literal = inner;
        }
        let AstExprData::AtString(fmt) = &literal.data else {
            let string_pointer = fmt_expr.expr_type.as_deref().is_some_and(|t| {
                t.is_pointer
                    && !t.is_array
                    && !t.is_block
                    && !t.is_fn_ptr
                    && !t
                        .subtype
                        .as_deref()
                        .is_some_and(|pointee| pointee.is_pointer)
                    && Self::class_name_of(t).is_some_and(|class| {
                        class == "NPString"
                            || self
                                .symtab
                                .as_ref()
                                .is_some_and(|st| self.is_subclass_of(st, &class, "NPString"))
                    })
            });
            if !string_pointer && !Self::is_null_pointer_constant(fmt_expr) {
                self.check_error_over(
                    fmt_expr.line,
                    fmt_expr.col,
                    fmt_expr.end_line,
                    fmt_expr.end_col,
                    &format!("{name} requires an NPString * format; use @\"...\" for a literal"),
                );
            }
            return;
        };
        let mut specs = Self::format_specifiers(fmt, input);
        if name == "NPPrintf" && fmt.contains('\\') {
            let decoded = Self::format_specifiers(&Self::printf_format_text(fmt), false);
            if decoded.contains(&'v') {
                specs = decoded;
            }
        }
        let args = &args[1..];
        self.check_format_specs(args, line, col, name, input, specs.clone());
        if specs.len() != args.len() {
            // Positional pairing is meaningless after a count mismatch.
            return;
        }
        for (i, spec) in specs.iter().enumerate() {
            let a = &args[i];
            let n = i + 1;
            match (input, *spec) {
                (false, '?') => {
                    let ok = a
                        .expr_type
                        .as_deref()
                        .is_some_and(|t| t.auto_output_conv().is_some());
                    if !ok {
                        let desc = a
                            .expr_type
                            .as_deref()
                            .map(Self::auto_type_desc)
                            .unwrap_or_else(|| "this expression".to_string());
                        self.check_error_over(
                            a.line,
                            a.col,
                            a.end_line,
                            a.end_col,
                            &format!(
                                "%? (argument {n} of {name}) cannot print {desc}; cast it to a printable type or use an explicit conversion"
                            ),
                        );
                    }
                }
                (true, '?') => self.check_auto_input_arg(a, name, n),
                (true, '@') => self.check_error_over(
                    a.line,
                    a.col,
                    a.end_line,
                    a.end_col,
                    &format!("{name} does not support %@; input needs storage, not a description"),
                ),
                (true, 'b' | 'B') => self.check_error_over(
                    a.line,
                    a.col,
                    a.end_line,
                    a.end_col,
                    &format!(
                        "{name} does not support %b; scanf binary input is not portable across C libraries"
                    ),
                ),
                (_, 'n') => self.check_error_over(
                    a.line,
                    a.col,
                    a.end_line,
                    a.end_col,
                    &format!("{name} does not support %n"),
                ),
                _ => {}
            }
        }
    }

    fn printf_format_text(raw: &str) -> String {
        decode_string_bytes(raw)
            .into_iter()
            .take_while(|&byte| byte != 0)
            .map(char::from)
            .collect()
    }

    fn format_literal_spelling(format: &str) -> String {
        let mut spelling = String::new();
        for byte in format.chars().map(|ch| ch as u8) {
            match byte {
                b' '..=b'~' if !matches!(byte, b'"' | b'\\') => spelling.push(char::from(byte)),
                _ => spelling.push_str(&format!("\\{byte:03o}")),
            }
        }
        spelling
    }

    fn lower_println(&mut self, call: &mut AstExpr) {
        let AstExprData::FuncCall {
            name,
            args,
            callee: None,
            ..
        } = &call.data
        else {
            return;
        };
        if name != "NPPrintln" || self.lookup_scope_var_type(name).is_some() {
            return;
        }
        let mut literal = args.first().unwrap_or(call);
        while let AstExprData::Paren(inner) = &literal.data {
            literal = inner;
        }
        let bytes = match &literal.data {
            AstExprData::AtString(text) => decode_string_bytes(text),
            _ if args.is_empty() => Vec::new(),
            _ => {
                self.check_error_over(literal.line, literal.col, literal.end_line, literal.end_col,
                    "NPPrintln requires an NPString * format literal (@\"...\"); use NPPrintf for a runtime format");
                return;
            }
        };
        let fail = |this: &mut Self, message: &str| {
            this.check_error_over(
                literal.line,
                literal.col,
                literal.end_line,
                literal.end_col,
                message,
            );
        };
        let values = args.get(1..).unwrap_or_default();
        let (text, fields) = match Self::parse_println(&bytes, values.len()) {
            Ok(plan) => plan,
            Err(message) => {
                fail(self, message);
                return;
            }
        };
        let mut declarations = Vec::new();
        let mut format_arg = literal.clone();
        if args.is_empty() {
            format_arg.line = 0;
            format_arg.col = 0;
            format_arg.end_line = 0;
            format_arg.end_col = 0;
        }
        let mut lowered = vec![format_arg];
        let mut saved = Vec::new();
        if fields
            .iter()
            .map(|(_, index, _)| *index)
            .ne(0..values.len())
            || values.iter().any(|arg| {
                arg.expr_type
                    .as_deref()
                    .is_some_and(|ty| ty.auto_output_conv().is_none())
            })
        {
            for arg in values {
                let Some(reference) = Self::capture_printf_arg(arg, &mut declarations) else {
                    fail(self, "NPPrintln cannot infer the argument type");
                    return;
                };
                saved.push(reference);
            }
        }
        let mut format = String::new();
        let mut start = 0;
        for (end, index, spec) in fields {
            format.push_str(&text[start..end]);
            start = end;
            let arg = saved.get(index).unwrap_or(&values[index]);
            let Some(ty) = arg.expr_type.as_deref() else {
                fail(self, "NPPrintln cannot infer the argument type");
                return;
            };
            let conversion = ty.auto_output_conv();
            if spec.is_empty() && conversion.is_none() {
                if self.expand_printf_record(arg.clone(), ty, false, &mut format, &mut lowered, 0) {
                    continue;
                }
            } else if let Some(conversion) = Self::println_conversion(&spec, conversion) {
                format.push_str(&conversion);
                lowered.push(arg.clone());
                continue;
            }
            self.check_error_over(
                arg.line,
                arg.col,
                arg.end_line,
                arg.end_col,
                "NPPrintln format specifier is unsupported for this argument type",
            );
            return;
        }
        format.push_str(&text[start..]);
        lowered[0].kind = AstExprKind::AtString;
        lowered[0].data = AstExprData::AtString(Self::format_literal_spelling(&format));
        let mut inner = call.clone();
        if let AstExprData::FuncCall { name, args, .. } = &mut inner.data {
            *name = "__tuzo_println_format".into();
            *args = lowered;
        }
        if declarations.is_empty() {
            *call = inner;
        } else {
            declarations.push(AstStmt {
                kind: AstStmtKind::Expr,
                line: call.line,
                col: call.col,
                end_line: call.end_line,
                end_col: call.end_col,
                data: AstStmtData::Expr(inner),
            });
            call.kind = AstExprKind::StmtExpr;
            call.data = AstExprData::StmtExpr(declarations);
        }
    }

    // libcxx/include/__format/format_functions.h (__vformat_to): doubled braces are literal, not replacement fields.
    fn parse_println(
        bytes: &[u8],
        count: usize,
    ) -> Result<(String, Vec<(usize, usize, String)>), &'static str> {
        let mut text = String::new();
        let mut fields = Vec::new();
        let mut used = vec![false; count];
        let mut manual = None;
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                0 => return Err("NPPrintln format cannot contain an embedded NUL"),
                brace @ (b'{' | b'}') if bytes.get(i + 1) == Some(&brace) => {
                    text.push(char::from(brace));
                    i += 1;
                }
                b'}' => return Err("NPPrintln has an unmatched '}'; use '}}' for a literal brace"),
                b'{' => {
                    let rest = &bytes[i + 1..];
                    let Some(end) = rest.iter().position(|&b| b == b'}') else {
                        return Err("NPPrintln has an unterminated replacement field");
                    };
                    let field = std::str::from_utf8(&rest[..end])
                        .map_err(|_| "NPPrintln has an invalid replacement field")?;
                    let (id, spec) = field.split_once(':').unwrap_or((field, ""));
                    let explicit = !id.is_empty();
                    if manual.is_some_and(|prev| prev != explicit) {
                        return Err("NPPrintln cannot mix automatic and explicit argument indices");
                    }
                    manual = Some(explicit);
                    let index = if explicit {
                        if !id.bytes().all(|b| b.is_ascii_digit())
                            || (id.len() > 1 && id.starts_with('0'))
                        {
                            return Err("NPPrintln argument index must be a nonnegative decimal integer without leading zeros");
                        }
                        id.parse::<usize>()
                            .map_err(|_| "NPPrintln argument index is out of range")?
                    } else {
                        fields.len()
                    };
                    *used
                        .get_mut(index)
                        .ok_or("NPPrintln argument index is out of range")? = true;
                    fields.push((text.len(), index, spec.to_owned()));
                    i += end + 1;
                }
                b'%' => text.push_str("%%"),
                b => text.push(char::from(b)),
            }
            i += 1;
        }
        if used.contains(&false) {
            return Err("NPPrintln has unused arguments; use {} placeholders or keep percent formatting in NPPrintf");
        }
        Ok((text, fields))
    }

    fn println_conversion(spec: &str, ty: Option<AutoConv>) -> Option<String> {
        let ty = ty?;
        if spec.is_empty() {
            return Some("%?".into());
        }
        let (presentation, body) = spec.as_bytes().split_last()?;
        if !presentation.is_ascii() {
            return None;
        }
        let body = std::str::from_utf8(body).ok()?;
        let (width, precision) = body
            .split_once('.')
            .map_or((body, None), |(w, p)| (w, Some(p)));
        let width_digits = width.strip_prefix('>').unwrap_or(width);
        if width.starts_with('>') && (width_digits.is_empty() || width_digits.starts_with('0')) {
            return None;
        }
        if !width_digits.bytes().all(|b| b.is_ascii_digit())
            || (!width_digits.is_empty() && width_digits.parse::<i32>().is_err())
            || precision.is_some_and(|p| {
                p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<i32>().is_err()
            })
        {
            return None;
        }
        let (len, conv) = match (ty, presentation) {
            (
                AutoConv::Scalar { len, conv: 'g' },
                c @ (b'f' | b'F' | b'e' | b'E' | b'g' | b'G'),
            ) => (len, *c as char),
            (
                AutoConv::Scalar {
                    len,
                    conv: 'd' | 'u',
                },
                b'd',
            ) if precision.is_none() => {
                let AutoConv::Scalar { conv, .. } = ty else {
                    unreachable!()
                };
                (len, conv)
            }
            (AutoConv::Enum, b'd') if precision.is_none() => ("", '?'),
            _ => return None,
        };
        Some(format!(
            "%{width_digits}{}{len}{conv}",
            precision.map_or(String::new(), |p| format!(".{p}"))
        ))
    }

    fn lower_printf_values(&mut self, call: &mut AstExpr) {
        let AstExprData::FuncCall {
            name,
            args,
            callee: None,
            ..
        } = &call.data
        else {
            return;
        };
        if name != "NPPrintf" {
            return;
        }
        let Some(mut literal) = args.first() else {
            return;
        };
        while let AstExprData::Paren(inner) = &literal.data {
            literal = inner;
        }
        let AstExprData::AtString(fmt) = &literal.data else {
            return;
        };
        let fmt = Self::printf_format_text(fmt);
        let conversions = Self::format_conversions(&fmt, false);
        if !conversions.iter().any(|entry| entry.3 == 'v') {
            return;
        }
        let fail = |this: &mut Self, message: &str| {
            this.check_error_over(
                literal.line,
                literal.col,
                literal.end_line,
                literal.end_col,
                message,
            );
        };
        if conversions
            .iter()
            .any(|&(start, end, _, _)| fmt[start..end].contains('$'))
        {
            fail(
                self,
                "NPPrintf %v cannot be mixed with positional arguments",
            );
            return;
        }
        if conversions
            .iter()
            .any(|entry| !matches!(entry.3, 'v' | '?') && Self::format_arg_kind(entry.3).is_none())
        {
            fail(
                self,
                "NPPrintf %v cannot be mixed with unsupported conversions",
            );
            return;
        }
        if conversions.iter().map(|entry| entry.2 + 1).sum::<usize>() >= args.len() {
            fail(self, "NPPrintf format has more conversions than arguments");
            return;
        }
        let mut format = String::new();
        let mut lowered = vec![literal.clone()];
        let mut declarations = Vec::new();
        let mut captured = 1;
        let mut index = 1;
        let mut offset = 0;
        for (start, end, stars, spec) in conversions {
            format.push_str(&fmt[offset..start]);
            offset = end;
            if spec != 'v' {
                format.push_str(&fmt[start..end]);
                lowered.extend_from_slice(&args[index..index + stars + 1]);
                index += stars + 1;
                continue;
            }
            let names = match &fmt[start..end] {
                "%v" => false,
                "%+v" => true,
                _ => {
                    fail(self, "NPPrintf value formatting accepts only %v or %+v");
                    return;
                }
            };
            let arg = &args[index];
            index += 1;
            let Some(ty) = arg.expr_type.as_deref() else {
                fail(self, "NPPrintf %v cannot infer the argument type");
                return;
            };
            if ty.auto_output_conv().is_some() {
                format.push_str("%?");
                lowered.push(arg.clone());
                continue;
            }
            for (position, earlier) in lowered.iter_mut().enumerate().skip(1) {
                if position < captured {
                    continue;
                }
                let Some(reference) = Self::capture_printf_arg(earlier, &mut declarations) else {
                    fail(self, "NPPrintf %v cannot infer a preceding argument type");
                    return;
                };
                *earlier = reference;
            }
            let Some(base) = Self::capture_printf_arg(arg, &mut declarations) else {
                return;
            };
            if !self.expand_printf_record(base, ty, names, &mut format, &mut lowered, 0) {
                self.check_error_over(
                    arg.line,
                    arg.col,
                    arg.end_line,
                    arg.end_col,
                    "NPPrintf %v requires a printable value or a struct with printable fields",
                );
                return;
            }
            captured = lowered.len();
        }
        format.push_str(&fmt[offset..]);
        // The AST stores literal spelling, not decoded bytes; fixed-width octal
        // escapes cannot absorb following digits or change a conversion boundary.
        lowered[0].data = AstExprData::AtString(Self::format_literal_spelling(&format));
        lowered.extend_from_slice(&args[index..]);
        let mut inner = call.clone();
        if let AstExprData::FuncCall { args, .. } = &mut inner.data {
            *args = lowered;
        }
        if declarations.is_empty() {
            *call = inner;
        } else {
            // clang/lib/CodeGen/CGExprAgg.cpp (AggExprEmitter::VisitStmtExpr) uses the compound statement's scope for aggregate temporaries.
            declarations.push(AstStmt {
                kind: AstStmtKind::Expr,
                line: call.line,
                col: call.col,
                end_line: call.end_line,
                end_col: call.end_col,
                data: AstStmtData::Expr(inner),
            });
            call.kind = AstExprKind::StmtExpr;
            call.data = AstExprData::StmtExpr(declarations);
        }
    }

    fn capture_printf_arg(arg: &AstExpr, declarations: &mut Vec<AstStmt>) -> Option<AstExpr> {
        let name = format!("__tuzo_printf_value_{}", declarations.len());
        let ty = Self::decay_autotype(arg.expr_type.as_deref()?.clone());
        let (line, col) = (arg.line, arg.col);
        declarations.push(AstStmt {
            kind: AstStmtKind::Decl,
            line,
            col,
            end_line: 0,
            end_col: 0,
            data: AstStmtData::Decl(AstDecl {
                kind: AstDeclKind::Variable,
                name: Some(name.clone()),
                line,
                col,
                end_line: 0,
                end_col: 0,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Variable {
                    name_span: None,
                    var_type: Some(Box::new(ty.clone())),
                    init: Some(Box::new(arg.clone())),
                    is_static: false,
                    is_extern: false,
                    is_const: false,
                    is_constexpr: false,
                    is_block_qual: false,
                    is_weak: false,
                    next: None,
                },
            }),
        });
        Some(AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: Some(Box::new(ty)),
            data: AstExprData::VarRef { sym: None, name },
            ..arg.clone()
        })
    }

    fn expand_printf_record(
        &self,
        base: AstExpr,
        ty: &AstType,
        names: bool,
        format: &mut String,
        args: &mut Vec<AstExpr>,
        depth: usize,
    ) -> bool {
        if ty.tag == TagKind::Union || depth >= 64 {
            return false;
        }
        let fields = self.aggregate_fields(ty).or_else(|| {
            let tag = self.value_method_receiver_tag(ty)?;
            self.aggregate_field_scopes.iter().rev().find_map(|scope| {
                scope
                    .get(&(false, tag.clone()))
                    .map(|fields| fields.as_slice().into())
            })
        });
        let Some(fields) = fields.filter(|fields| !fields.is_empty()) else {
            return false;
        };
        format.push('{');
        for (index, (name, ty, _)) in fields.iter().enumerate() {
            if name.is_empty() || ty.is_array {
                return false;
            }
            if index != 0 {
                format.push(' ');
            }
            if names {
                format.extend(name.bytes().map(char::from));
                format.push(':');
            }
            let member = AstExpr {
                kind: AstExprKind::PropRef,
                expr_type: Some(Box::new(ty.clone())),
                data: AstExprData::PropRef {
                    prop: None,
                    cls: None,
                    obj: Box::new(base.clone()),
                    name: name.clone(),
                    is_arrow: false,
                },
                ..base.clone()
            };
            if ty.auto_output_conv().is_some() {
                format.push_str("%?");
                args.push(member);
            } else if !self.expand_printf_record(member, ty, names, format, args, depth + 1) {
                return false;
            }
        }
        format.push('}');
        true
    }

    fn check_auto_input_arg(&mut self, a: &AstExpr, name: &str, n: usize) {
        let addressed = matches!(&a.data, AstExprData::Unary { op: 4, .. });
        let pointee = match &a.data {
            AstExprData::Unary { op: 4, operand, .. } => a
                .expr_type
                .as_deref()
                .and_then(|t| t.subtype.as_deref())
                .or_else(|| operand.expr_type.as_deref()),
            _ => None,
        };
        let Some(pointee) = pointee else {
            let msg = if addressed {
                format!(
                    "%? (argument {n} of {name}) cannot infer the storage type; use a scalar target or an explicit conversion"
                )
            } else {
                format!(
                    "%? (argument {n} of {name}) needs the address of a storage location (&target)"
                )
            };
            self.check_error_over(a.line, a.col, a.end_line, a.end_col, &msg);
            return;
        };
        if pointee.is_const {
            self.check_error_over(
                a.line,
                a.col,
                a.end_line,
                a.end_col,
                &format!("%? (argument {n} of {name}) cannot write into const storage"),
            );
        } else if pointee.auto_input_conv().is_none() {
            self.check_error_over(
                a.line,
                a.col,
                a.end_line,
                a.end_col,
                &format!(
                    "%? (argument {n} of {name}) cannot read {}; use an explicit conversion with a buffer or pointer",
                    Self::auto_type_desc(pointee)
                ),
            );
        }
    }

    /// Short spelling of a type for `%?` diagnostics.
    fn auto_type_desc(t: &AstType) -> String {
        let base = match t.prim {
            TypePrim::Void => "void",
            TypePrim::Char => "char",
            TypePrim::Short => "short",
            TypePrim::Int => "int",
            TypePrim::Long => "long",
            TypePrim::LongLong => "long long",
            TypePrim::Float => "float",
            TypePrim::Double => "double",
            TypePrim::Bool => "_Bool",
            TypePrim::Signed => "signed",
            TypePrim::Unsigned => "unsigned",
            TypePrim::Id => "id",
            TypePrim::Class => "Class",
            TypePrim::Sel => "SEL",
            TypePrim::Instancetype => "instancetype",
            TypePrim::Named => {
                return match &t.name {
                    Some(n) if t.is_struct => format!("struct {n}"),
                    Some(n) => n.clone(),
                    None => "a named type".to_string(),
                }
            }
            TypePrim::Param => "a parameter type",
        };
        if t.is_block {
            format!("{base} (^)(...)")
        } else if t.is_fn_ptr {
            format!("{base} (*)(...)")
        } else if t.is_pointer {
            format!("{base} *")
        } else if t.is_array {
            format!("{base}[]")
        } else {
            base.to_string()
        }
    }

    /// True if `name` refers to a definitely-instance value: a local variable
    /// in scope, a method parameter, or an ivar of the current class.
    /// (Specifically NOT a class name and NOT a dynamic `[... class]` expression.)
    fn is_local_var(&self, name: &str) -> bool {
        for scope in self.scope_vars.iter().rev() {
            for (n, _, _, _, _) in scope.iter() {
                if n == name {
                    return true;
                }
            }
        }
        if name == "self" || name == "_self" {
            return true;
        }
        if let (Some(ref cls_name), Some(ref st)) = (&self.current_class, &self.symtab) {
            if let Some(csym) = st.find_class(cls_name) {
                if let SymbolData::Class { ref ivars, .. } = csym.data {
                    if ivars.contains(&name.to_string()) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Collect method and function signatures from the AST into the
    /// `method_params` / `function_params` maps.  Runs once before checking.
    fn collect_signatures(&mut self, decl: &AstDecl, before_async_lowering: bool) {
        match &decl.data {
            // `@class X;` — the class exists (the binder registers a symbol) but
            // nothing about its interface is visible in this TU. Recorded so
            // `class_declares_selector` can answer "unknown" rather than
            // "declares nothing".
            AstDeclData::ForwardClass { names } => {
                for n in names {
                    self.forward_declared_classes.insert(n.clone());
                }
            }
            AstDeclData::Typedef {
                aliased_type: Some(at),
                ..
            } => {
                // Block-typed and function-pointer typedefs (`typedef void
                // (^SimpleBlock)(void)`, `typedef int (*IntFn)(int)`): the
                // alias spelling carries no callee flag on variable types,
                // so the call family's called-object guard consults this
                // registry to keep calls through aliases legal.
                if at.is_block || at.is_fn_ptr {
                    if let Some(alias) = &decl.name {
                        self.block_alias_names.insert(alias.clone());
                    }
                }
            }
            AstDeclData::Class {
                methods,
                properties,
                ..
            } => {
                let cls_name = decl.name.clone();
                if let Some(ref cn) = cls_name {
                    self.visible_interface_classes.insert(cn.clone());
                }
                for m in methods {
                    if let AstDeclData::Method {
                        params,
                        is_class_method,
                        return_type,
                        async_marker,
                        typed_variadic,
                        ..
                    } = &m.data
                    {
                        let receiver_const =
                            m.attributes.iter().any(|a| a == "__tuzo_receiver_const");
                        if let Some(ref sel) = m.name {
                            let mut return_type = return_type.as_deref().cloned();
                            if before_async_lowering && *async_marker {
                                if let Some(ty) = &mut return_type {
                                    async_pass::normalize_task_handle(ty);
                                }
                            }
                            let mut v = Vec::new();
                            let mut cur = params.as_ref().map(|b| &**b);
                            while let Some(p) = cur {
                                v.push(
                                    p.par_type.as_ref().map(|pt| Self::cst_type_to_ast_type(pt)),
                                );
                                cur = p.next.as_ref().map(|n| &**n);
                            }
                            self.method_params.insert(sel.clone(), v.clone());
                            self.method_returns.insert(sel.clone(), return_type.clone());
                            self.method_kinds
                                .entry(sel.clone())
                                .or_default()
                                .push(*is_class_method);
                            // Per-class signature table: same selector, two
                            // classes, different param types — the global
                            // selector-keyed table clobbers one of them.
                            if let Some(ref cn) = cls_name {
                                if !*is_class_method {
                                    let previous = self
                                        .method_receiver_const_by_class
                                        .entry(cn.clone())
                                        .or_default()
                                        .insert(sel.clone(), receiver_const);
                                    if previous.is_some_and(|old| old != receiver_const) {
                                        self.check_error(m.line, m.col, &format!(
                                            "conflicting receiver 'const' on instance method '{sel}'"
                                        ));
                                    }
                                }
                                self.method_tails_by_class.insert(
                                    (cn.clone(), sel.clone(), *is_class_method),
                                    typed_variadic
                                        .as_ref()
                                        .map(|tail| (v.len(), (*tail.par_type).clone())),
                                );
                                if let Some(ty) = return_type {
                                    self.method_returns_by_class
                                        .insert((cn.clone(), sel.clone(), *is_class_method), ty);
                                }
                                self.method_params_by_class
                                    .entry(cn.clone())
                                    .or_default()
                                    .insert(sel.clone(), v.clone());
                                self.method_kinds_by_class
                                    .entry(cn.clone())
                                    .or_default()
                                    .insert(sel.clone(), *is_class_method);
                            }
                            self.method_param_decls
                                .entry(sel.clone())
                                .or_default()
                                .push(v);
                        }
                    }
                }
                // @property synthesizes a getter `prop` and a setter
                // `setProp:` — register them so the selector-visibility check
                // doesn't reject legal property sends (tt.tuzo's `node.nextNode`
                // / `setNextNode:`). No ivar-existence guard here: `@synthesize
                // prop = _ivar` puts `_ivar` in the AST's ivar list, but the
                // accessors exist regardless (codegen emits them for
                // synthesized properties either way). A user-declared method
                // with the same selector wins — the methods loop above ran
                // first, and the `contains_key` checks below keep this
                // idempotent.
                for p in properties {
                    if let AstDeclData::Property {
                        prop_type,
                        is_readonly,
                        is_dynamic,
                        ..
                    } = &p.data
                    {
                        if *is_dynamic {
                            continue;
                        }
                        let Some(pname) = p.name.as_deref() else {
                            continue;
                        };
                        let Some(ref cn) = cls_name else { continue };
                        let pt = prop_type.as_ref().map(|t| (**t).clone());
                        let class_table =
                            self.method_params_by_class.entry(cn.clone()).or_default();
                        if !class_table.contains_key(pname) {
                            self.method_params.insert(pname.to_string(), vec![]);
                            self.method_returns.insert(pname.to_string(), pt.clone());
                            self.method_kinds
                                .entry(pname.to_string())
                                .or_default()
                                .push(false);
                            self.method_kinds_by_class
                                .entry(cn.clone())
                                .or_default()
                                .insert(pname.to_string(), false);
                            class_table.insert(pname.to_string(), vec![]);
                            self.method_param_decls
                                .entry(pname.to_string())
                                .or_default()
                                .push(vec![]);
                        }
                        if !*is_readonly {
                            let setter = match pname.chars().next() {
                                Some(c0) => {
                                    format!("set{}{}:", c0.to_uppercase(), &pname[c0.len_utf8()..])
                                }
                                None => continue,
                            };
                            if !class_table.contains_key(&setter) {
                                self.method_params.insert(setter.clone(), vec![pt.clone()]);
                                self.method_returns.insert(setter.clone(), None);
                                self.method_kinds
                                    .entry(setter.clone())
                                    .or_default()
                                    .push(false);
                                self.method_kinds_by_class
                                    .entry(cn.clone())
                                    .or_default()
                                    .insert(setter.clone(), false);
                                class_table.insert(setter.clone(), vec![pt.clone()]);
                                self.method_param_decls
                                    .entry(setter.clone())
                                    .or_default()
                                    .push(vec![pt]);
                            }
                        }
                    }
                }
            }
            AstDeclData::Method {
                params,
                is_class_method,
                return_type,
                ..
            } => {
                if let Some(ref sel) = decl.name {
                    let mut v = Vec::new();
                    let mut cur = params.as_ref().map(|b| &**b);
                    while let Some(p) = cur {
                        v.push(p.par_type.as_ref().map(|pt| Self::cst_type_to_ast_type(pt)));
                        cur = p.next.as_ref().map(|n| &**n);
                    }
                    self.method_params.insert(sel.clone(), v.clone());
                    self.method_returns
                        .insert(sel.clone(), return_type.as_ref().map(|rt| (**rt).clone()));
                    self.method_kinds
                        .entry(sel.clone())
                        .or_default()
                        .push(*is_class_method);
                    self.method_param_decls
                        .entry(sel.clone())
                        .or_default()
                        .push(v);
                }
            }
            AstDeclData::Function {
                params,
                return_type,
                has_variadic,
                typed_variadic,
                async_marker,
                ..
            } => {
                if let Some(ref name) = decl.name {
                    let mut v = Vec::new();
                    let mut names = Vec::new();
                    let mut designator_params = Vec::new();
                    let mut cur = params.as_ref().map(|b| &**b);
                    while let Some(p) = cur {
                        // `(void)` parameter lists are the C17 6.7.6.3 spelling
                        // of "no parameters" — they are not a parameter (clang
                        // would count zero). An unnamed parameter of other
                        // type still counts as a position.
                        let is_void_marker = p.par_type.as_ref().map_or(false, |pt| {
                            pt.prim == TypePrim::Void && !pt.is_pointer && p.name.is_none()
                        });
                        if !is_void_marker {
                            v.push(p.par_type.as_ref().map(|pt| Self::cst_type_to_ast_type(pt)));
                            designator_params
                                .push(p.par_type.as_deref().map(Self::adjusted_param_type));
                            names.push(p.name.clone());
                        }
                        cur = p.next.as_ref().map(|n| &**n);
                    }
                    if let Some((tag, selector)) = decl
                        .attributes
                        .iter()
                        .find_map(|a| a.strip_prefix("__tuzo_value_method=")?.split_once('|'))
                    {
                        let is_type_method = decl
                            .attributes
                            .iter()
                            .any(|a| a == "__tuzo_value_class_method=true");
                        let readonly = !is_type_method
                            && params
                                .as_ref()
                                .and_then(|p| p.par_type.as_deref())
                                .and_then(|t| t.subtype.as_deref())
                                .is_some_and(|t| t.is_const);
                        let key = (tag.to_owned(), selector.to_owned());
                        let previous = if is_type_method {
                            self.function_params.contains_key(name).then_some(false)
                        } else {
                            self.value_methods.get(&key).map(|(_, readonly)| *readonly)
                        };
                        if let Some(previous) = previous {
                            let spelling = |ty: &AstType| {
                                Self::qualifier_type_spelling(&self.qualifier_conversion_type(ty))
                            };
                            let parameters = |params: &[Option<AstType>]| {
                                params
                                    .iter()
                                    .skip(usize::from(!is_type_method))
                                    .map(|p| p.as_ref().map(&spelling))
                                    .collect::<Vec<_>>()
                            };
                            if previous != readonly {
                                self.check_error(
                                    decl.line,
                                    decl.col,
                                    "conflicting receiver 'const' on value method",
                                );
                            } else if self
                                .function_params
                                .get(name)
                                .is_some_and(|old| parameters(old) != parameters(&v))
                                || self
                                    .function_returns
                                    .get(name)
                                    .and_then(|ret| ret.as_ref())
                                    .map(&spelling)
                                    != return_type.as_deref().map(&spelling)
                            {
                                self.check_error(
                                    decl.line,
                                    decl.col,
                                    &format!("conflicting signature for value method '{selector}'"),
                                );
                            }
                        }
                        if !is_type_method {
                            self.value_methods.insert(key, (name.clone(), readonly));
                        }
                    }
                    self.function_params.insert(name.clone(), v);
                    self.function_designator_params
                        .insert(name.clone(), designator_params);
                    self.function_param_names.insert(name.clone(), names);
                    let mut return_type = return_type.as_deref().cloned();
                    if before_async_lowering && *async_marker && name != "main" {
                        if let Some(ty) = &mut return_type {
                            async_pass::normalize_task_handle(ty);
                        }
                    }
                    self.function_returns.insert(name.clone(), return_type);
                    self.function_variadic.insert(name.clone(), *has_variadic);
                    if let Some(tail) = typed_variadic {
                        let tail_type = (*tail.par_type).clone();
                        if let Some(previous) = self.function_typed_variadic.get(name) {
                            if Self::type_display(previous) != Self::type_display(&tail_type) {
                                self.check_error(
                                    decl.line,
                                    decl.col,
                                    &format!(
                                        "conflicting typed variadic tail for function '{name}'"
                                    ),
                                );
                            }
                        } else {
                            self.function_typed_variadic.insert(name.clone(), tail_type);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn cst_type_to_ast_type(ct: &cst::CstType) -> AstType {
        AstType::from_cst_type(ct)
    }

    /// The type a parameter contributes to its function's *function type*
    /// (C17 6.7.6.3p7): `int a[3]` adjusts to `int *`, `int f(int)` to
    /// `int (*)(int)`. Read from the CST because `AstType::from_cst_type`
    /// drops the array shape (`is_array`/`array_size` are not copied), which
    /// made a deduced designator spell `int (*g)(int)` for
    /// `int sum(int a[3])`.
    fn adjusted_param_type(ct: &cst::CstType) -> AstType {
        let mut t = Self::cst_type_to_ast_type(ct);
        if ct.is_array {
            t.is_array = false;
            t.array_size = 0;
            t.array_size_name = None;
            t.is_pointer = true;
        }
        if ct.is_function_type {
            t.is_function_type = false;
            t.is_fn_ptr = true;
            t.is_pointer = true;
        }
        t
    }

    /// Substitute a specialized receiver's type_args into a method signature
    /// type at Param (T) positions. Bare spellings (no type_args) leave the
    /// signature untouched — full erasure, zero migration for existing code.
    /// `param_names` is the class's declared type_params in order (e.g.
    /// `["A", "B"]` for `Pair<A, B>`); Param nodes carry their parameter name
    /// (the parser keeps it), so multi-param generics match by name. A Param
    /// whose name is unknown or absent falls back to args[0] — the historical
    /// single-parameter behavior.
    fn substitute_type_args(ty: &AstType, args: &[AstType], param_names: &[String]) -> AstType {
        let mut t = ty.clone();
        if t.prim == TypePrim::Param {
            let idx = t
                .name
                .as_deref()
                .and_then(|n| param_names.iter().position(|p| p == n));
            let chosen = idx.and_then(|i| args.get(i)).or_else(|| args.first());
            if let Some(arg) = chosen {
                let mut c = arg.clone();
                c.is_pointer = c.is_pointer || ty.is_pointer;
                return c;
            }
        }
        if let Some(ref mut sub) = t.subtype {
            **sub = Self::substitute_type_args(sub, args, param_names);
        }
        if !t.type_args.is_empty() {
            for a in t.type_args.iter_mut() {
                *a = Self::substitute_type_args(a, args, param_names);
            }
        }
        t
    }

    /// True if this signature type contains a Param (T) slot anywhere
    /// (including nested block params and type_args).
    fn type_has_param(ty: &AstType) -> bool {
        if ty.prim == TypePrim::Param {
            return true;
        }
        if let Some(ref sub) = ty.subtype {
            if Self::type_has_param(sub) {
                return true;
            }
        }
        if let Some(ref bp) = ty.block_params {
            if Self::type_has_param(bp) {
                return true;
            }
        }
        ty.type_args.iter().any(Self::type_has_param)
    }

    /// Generic-erasure warning: a bare generic template assigned to a
    /// specialization of the same base class. Layout-identical (always safe
    /// at the machine level) but the bare side's element type is unknown —
    /// this is the "type laundering" channel. Warning, not error, matching
    /// clang's treatment of ObjC lightweight generics; `-Werror` upgrades it.
    /// Only fires bare → specialized; specialized → bare silently loses the
    /// promise, which is safe and allowed.
    fn init_generic_erasure_warning(&self, vt: &AstType, it: &AstType) -> Option<String> {
        if vt.prim != TypePrim::Named || it.prim != TypePrim::Named {
            return None;
        }
        // Generic-ness lives in type_args OR in the name itself: direct
        // spellings (`NPArray<NPString *>`) carry type_args, while `@using`
        // alias expansion bakes `<...>` into the resolved name with
        // type_args left empty. Cover both.
        let name_is_gen = |n: &str| n.contains('<');
        let v_gen =
            !vt.type_args.is_empty() || vt.name.as_deref().map(name_is_gen).unwrap_or(false);
        let i_gen =
            !it.type_args.is_empty() || it.name.as_deref().map(name_is_gen).unwrap_or(false);
        if !v_gen || i_gen {
            return None;
        } // only bare (declared) ← specialized (expr)
        let (Some(vn), Some(iname)) = (&vt.name, &it.name) else {
            return None;
        };
        // Same base class (bare NPArray vs NPArray<X>), ignoring subclass
        // relations — those take the normal compatibility path.
        let v_base = vn.split('<').next().unwrap_or(vn);
        let i_base = iname.split('<').next().unwrap_or(iname);
        if v_base != i_base {
            return None;
        }
        Some(format!(
            "assigning a bare '{}' to a specialization of it — the bare container's element type is unchecked; add an explicit cast if the contents are known to match",
            Self::type_display(it)))
    }

    /// Pointer/object vs scalar mismatch on a declaration initializer.
    /// Returns Some(message) for provably wrong mixes (`int v = <ptr expr>`),
    /// None when either side is unknown or the mix is legal C. Generic
    /// substitution makes the init type concrete, so `int v = [m
    /// objectAtIndex:0]` is now catchable where it used to slip through.
    /// The scalar-into-pointer direction only fires for provable literals:
    /// unknown-typed expressions (ivar subscripts etc.) fall back to `int`,
    /// and flagging those would flood Foundation's own code with false
    /// positives.
    fn init_ptr_scalar_mismatch(
        &self,
        vt: &AstType,
        it: &AstType,
        init: &AstExpr,
    ) -> Option<cst::Message> {
        if std::env::var("TUZO_DEBUG_INIT").is_ok() {
            eprintln!(
                "[init-debug] vt={:?}/{:?} it={:?}/{:?}",
                vt.name, vt.prim, it.name, it.prim
            );
        }
        // An array initializer's inferred type can describe its first element.
        if vt.is_array && matches!(init.data, AstExprData::InitList(_)) {
            return None;
        }
        let resolved_vt = self.qualifier_conversion_type(vt);
        let resolved_it = self.qualifier_conversion_type(it);
        let v_ptr = Self::is_object_type(&resolved_vt) || resolved_vt.is_pointer;
        let i_ptr = Self::is_object_type(&resolved_it) || resolved_it.is_pointer;
        // C23 6.3.2.3p2: `nullptr_t` converts to pointer types and `_Bool`
        // only — the integer path below would have read it as a missing
        // object type and stayed silent.
        if it.is_nullptr_t {
            // An aggregate initializer types as its first element; the
            // element-level conversion is the struct/array's own business.
            if matches!(
                init.data,
                AstExprData::InitList(_) | AstExprData::DesignatedInit { .. }
            ) {
                return None;
            }
            if !Self::nullptr_incompatible_with(&resolved_vt) {
                return None;
            }
            return Some(cst::i18n::init_from_nullptr(Self::type_display(vt)));
        }
        if v_ptr == i_ptr {
            // Both object-typed: two *named* class pointers must be name-equal
            // or superclass-related (`NPNumber *bad = [strArray
            // objectAtIndex:0]` is the generic-mismatch bug this catches).
            if Self::is_object_type(&resolved_vt)
                && Self::is_object_type(&resolved_it)
                && resolved_vt.prim == TypePrim::Named
                && resolved_it.prim == TypePrim::Named
                && self.callable_type(&resolved_vt).is_none()
                && self.callable_type(&resolved_it).is_none()
            {
                if !self.named_types_compatible(&resolved_vt, &resolved_it) {
                    if std::env::var("TUZO_DEBUG_INIT").is_ok() {
                        eprintln!("[init-debug2] MISMATCH vt={:?} ptr={} args={} | it={:?} ptr={} args={}",
                            vt.name, vt.is_pointer, vt.type_args.len(), it.name, it.is_pointer, it.type_args.len());
                    }
                    return Some(cst::i18n::init_object_type(
                        Self::type_display(vt),
                        Self::type_display(it),
                    ));
                }
            }
            return None;
        }
        if v_ptr {
            // Only provable scalars: literal expressions with known kinds.
            // `0` is a legal C null-pointer constant (`Foo *p = 0;`) — exempt.
            let literal_scalar = matches!(
                init.data,
                AstExprData::Int(_)
                    | AstExprData::Float(_)
                    | AstExprData::FloatRaw(_)
                    | AstExprData::Bool(_)
                    | AstExprData::Char(_)
            );
            let is_zero = matches!(&init.data, AstExprData::Int(0));
            if !literal_scalar || is_zero {
                return None;
            }
            Some(cst::i18n::init_pointer_from_scalar(
                Self::type_display(vt),
                Self::type_display(it),
            ))
        } else {
            // Pointer/object init into a scalar decl: only fire when the object
            // type is a *concrete named class* (substituted generic results).
            // A raw `id` init type means the send's return was unknown/fallback
            // (`[someId count]` etc.) — flagging those floods real code.
            if it.prim != TypePrim::Named || it.name.is_none() {
                return None;
            }
            Some(cst::i18n::init_scalar_from_pointer(
                Self::type_display(vt),
                Self::type_display(it),
            ))
        }
    }

    fn check_typed_tail_arguments<'a>(
        &mut self,
        tail_type: &AstType,
        args: impl Iterator<Item = &'a AstExpr>,
    ) {
        for arg in args {
            if let Some(actual) = arg.expr_type.as_deref() {
                if !self.arg_type_ok(tail_type, actual) {
                    self.check_error_over(
                        arg.line,
                        arg.col,
                        arg.end_line,
                        arg.end_col,
                        &format!(
                            "typed variadic argument of type '{}' does not match tail element type '{}'",
                            Self::type_display(actual),
                            Self::type_display(tail_type),
                        ),
                    );
                }
            }
        }
    }

    /// True if `actual` can be passed where `param` (already substituted) is
    /// expected. Object-kind looseness follows the established rules: `id`
    /// accepts anything object-shaped; two *named* class pointers must be
    /// name-equal or related by the superclass chain (substitution makes T
    /// concrete — `NPNumber *` into an `NPString *` container is exactly the
    /// bug this check exists to catch). Scalars must match non-pointer scalars.
    fn arg_type_ok(&self, param: &AstType, actual: &AstType) -> bool {
        if param.prim == TypePrim::Param || actual.prim == TypePrim::Param {
            return param.prim == TypePrim::Param
                && actual.prim == TypePrim::Param
                && param.name == actual.name;
        }
        // `nullptr` is accepted wherever a pointer or `_Bool` is expected,
        // independent of the pointee spelling (6.3.2.3p2).
        if actual.is_nullptr_t {
            return !Self::nullptr_incompatible_with(param);
        }
        let param_obj = Self::is_object_type(param);
        let actual_obj = Self::is_object_type(actual);
        if param_obj && actual_obj {
            // `id` is the universal object type.
            if param.prim == TypePrim::Id || actual.prim == TypePrim::Id {
                return true;
            }
            // Two named class pointers: name-equal or subclass-related.
            if param.prim == TypePrim::Named && actual.prim == TypePrim::Named {
                return self.named_types_compatible(param, actual);
            }
            return true;
        }
        if param_obj != actual_obj {
            return false;
        }
        if param.is_pointer != actual.is_pointer
            || param.is_array != actual.is_array
            || param.is_block != actual.is_block
            || param.is_fn_ptr != actual.is_fn_ptr
            || param.is_function_type != actual.is_function_type
        {
            return false;
        }
        // C permits the usual arithmetic conversions for real scalar values.
        // Keep this compatibility deliberately limited to non-pointer scalar
        // types: object, pointer, aggregate, and void mismatches must still be
        // diagnosed, while e.g. an `int` argument passed to a `float` block
        // parameter remains valid C.
        if Self::is_real_scalar(param) && Self::is_real_scalar(actual) {
            return true;
        }
        // Equal spelling also counts — a generic argument that arrived as
        // source text (`Box<size_t>`) renders as `Named("size_t")` while the
        // actual argument is the resolved scalar, and rejecting it would print
        // the self-contradicting `'size_t' does not match ... 'size_t'`.
        param.prim == actual.prim || Self::type_display(param) == Self::type_display(actual)
    }

    /// Named class pointer compatibility: name equality or superclass-chain
    /// relation in either direction (sub → super assigns; super → sub is the
    /// ObjC downcast convention clang only warns about — allow with the same
    /// looseness as the rest of this checker). Unknown names (forward decls,
    /// foreign typedefs) are accepted — never guess.
    fn named_types_compatible(&self, a: &AstType, b: &AstType) -> bool {
        let (Some(an), Some(bn)) = (&a.name, &b.name) else {
            return true;
        };
        // A bare generic template and its specialization are layout-identical
        // (monomorphization only rewrites T positions; verified byte-for-byte
        // for NPArray), so `VectorBuffer *` ↔ `VectorBuffer<X> *` assign fine
        // in both directions. Names differ only by the `<...>` suffix.
        let a_base = an.split('<').next().unwrap_or(an);
        let b_base = bn.split('<').next().unwrap_or(bn);
        if a_base != b_base {
            let Some(ref st) = self.symtab else {
                return true;
            };
            return st.find_class(an).map(|c| &c.data).is_some()
                && st.find_class(bn).map(|c| &c.data).is_some()
                && (self.is_subclass_of(st, an, bn) || self.is_subclass_of(st, bn, an));
        }
        // Same base class: element type_args must match too (invariant,
        // user-decided). `@[ @1 ]` infers NPArray<NPNumber *> — assigning it
        // to NPArray<NPString *> must fail even though the names are equal.
        // Recurse through arg_type_ok so subclasses stay acceptable.
        if a.type_args.len() != b.type_args.len() {
            // One side bare, one specialized: layout-identical, allowed.
            return true;
        }
        for (ta, tb) in a.type_args.iter().zip(b.type_args.iter()) {
            if !self.arg_type_ok(tb, ta) {
                return false;
            }
        }
        true
    }

    // clang/lib/Sema/SemaType.cpp, BuildTypeofExprType: reject bit-field designators, not computed values.
    fn check_typeof_operand(&mut self, operand: &mut AstExpr, unqual: bool) {
        self.check_expr(operand);
        let mut member = &*operand;
        while let AstExprData::Paren(inner) = &member.data {
            member = inner;
        }
        let AstExprData::PropRef {
            obj,
            name,
            is_arrow,
            prop: None,
            ..
        } = &member.data
        else {
            return;
        };
        let Some(base) = obj.expr_type.as_deref() else {
            return;
        };
        let base = self.qualifier_conversion_type(base);
        let aggregate = if *is_arrow {
            let Some(pointee) = base.subtype.as_deref() else {
                return;
            };
            self.qualifier_conversion_type(pointee)
        } else {
            base
        };
        let Some(path) = self.initializer_member_path(&aggregate, name) else {
            return;
        };
        let mut aggregate = aggregate;
        for (position, index) in path.iter().enumerate() {
            let Some(fields) = self.aggregate_fields(&aggregate) else {
                return;
            };
            let (_, field, is_bit_field) = &fields[*index];
            if position + 1 == path.len() {
                if *is_bit_field {
                    self.check_error_over(
                        operand.line,
                        operand.col,
                        operand.end_line,
                        operand.end_col,
                        if unqual {
                            "invalid application of 'typeof_unqual' to bit-field"
                        } else {
                            "invalid application of 'typeof' to bit-field"
                        },
                    );
                }
                return;
            }
            aggregate = self.qualifier_conversion_type(field);
        }
    }

    fn check_param_typeof_operands(&mut self, param: &CstParam) {
        fn contains_typeof_expr(ty: &cst::CstType) -> bool {
            ty.typeof_expr.is_some()
                || ty.typeof_type.as_deref().is_some_and(contains_typeof_expr)
                || ty.subtype.as_deref().is_some_and(contains_typeof_expr)
                || ty.block_params.as_deref().is_some_and(contains_typeof_expr)
                || ty.next.as_deref().is_some_and(contains_typeof_expr)
        }
        if let Some(ty) = param
            .par_type
            .as_ref()
            .filter(|ty| contains_typeof_expr(ty))
        {
            if let Some(mut ty) = elaborator::Elaborator::new(None).convert_type(ty) {
                self.check_typeof_operands(&mut ty);
            }
        }
    }

    fn check_aggregate_typeof_operands(&mut self, fields: &mut [AstDecl]) {
        for field in fields {
            let mut current = Some(field);
            while let Some(field) = current {
                let (ty, next) = match &mut field.data {
                    AstDeclData::Variable { var_type, next, .. } => {
                        (var_type.as_deref_mut(), next.as_deref_mut())
                    }
                    AstDeclData::Ivar { ivar_type, .. } => (ivar_type.as_deref_mut(), None),
                    _ => break,
                };
                if let Some(ty) = ty {
                    self.check_typeof_operands(ty);
                }
                current = next;
            }
        }
    }

    fn check_typeof_operands(&mut self, ty: &mut AstType) {
        self.check_aggregate_typeof_operands(&mut ty.anon_struct_fields);
        if let Some(operand) = ty.typeof_expr.as_deref_mut() {
            self.check_typeof_operand(operand, ty.typeof_unqual);
        }
        if let Some(underlying) = ty.typeof_type.as_deref_mut() {
            self.note_type_use(underlying);
            if let Some(bound) = self
                .bind_local_typedef(underlying)
                .filter(|bound| !bound.is_array)
            {
                *underlying = bound;
            } else {
                self.check_typeof_operands(underlying);
            }
        }
        if let Some(subtype) = ty.subtype.as_deref_mut() {
            self.check_typeof_operands(subtype);
        }
        if let Some(params) = ty.block_params.as_deref_mut() {
            self.check_typeof_operands(params);
        }
        if let Some(next) = ty.next.as_deref_mut() {
            self.check_typeof_operands(next);
        }
    }

    fn check_array_bounds(&mut self, mut ty: Option<&mut AstType>) {
        while let Some(array) = ty.filter(|node| node.is_array) {
            if let Some(bound) = &mut array.array_bound {
                self.check_expr(bound);
            }
            ty = array.subtype.as_deref_mut();
        }
    }

    /// Check an expression, set its expr_type, and return the type.
    pub fn check_expr(&mut self, e: &mut AstExpr) -> Option<AstType> {
        let result = self.check_expr_inner(e);
        e.expr_type = result.clone().map(Box::new);
        if self.in_clone_eval == 0 {
            self.check_overlap_comparison(e);
        }
        // C17 6.5.4 cast family diagnostics (checked against clang's default
        // severities — see c_standard_diagnostics_plan §G-expr). Runs after
        // `check_expr_inner` because the match there holds `&mut e.data` and
        // this pass needs the node's span fields.
        if let AstExprData::Cast { target_type, expr } = &mut e.data {
            // Clang SemaExpr.cpp: BuildCompoundLiteralExpr initializes storage; it does not construct an instance.
            if matches!(expr.data, AstExprData::InitList(_))
                && (self.is_implicit_object_reference(target_type)
                    || (matches!(target_type.prim, TypePrim::Id | TypePrim::Instancetype)
                        && Self::is_object_type(target_type)))
            {
                self.check_error_over(
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "a Tuzo object reference cannot be written as a compound literal; use [[Class alloc] init] to create an object or nil for an empty reference",
                );
                return result;
            }
            self.in_clone_eval += 1;
            let src_ty = self.check_value_expr(expr);
            self.in_clone_eval -= 1;
            if matches!(expr.data, AstExprData::InitList(_)) {
                if self.is_task_outcome_type(target_type) || self.is_task_outcome_array(target_type)
                {
                    self.check_error(
                        e.line,
                        e.col,
                        "NPTaskOutcome cannot be constructed with a compound literal",
                    );
                    return result;
                }
                if self.in_clone_eval == 0 {
                    self.check_initializer_pointer_qualifiers(target_type, expr);
                }
            }
            if self.contains_task_outcome_type(target_type)
                && (target_type.is_pointer
                    || target_type.is_array
                    || !self.is_task_outcome_type(target_type))
            {
                self.check_error(
                    e.line,
                    e.col,
                    "NPTaskOutcome cannot appear inside a cast target type",
                );
                return result;
            }
            if src_ty
                .as_ref()
                .is_some_and(|ty| self.is_task_outcome_type(ty))
                && !matches!(expr.data, AstExprData::InitList(_))
                && (target_type.prim != TypePrim::Void || target_type.is_pointer)
                && !self.is_task_outcome_type(target_type)
            {
                self.check_error_over(
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "NPTaskOutcome cannot be cast to another type",
                );
                return result;
            }
            self.check_cast_types(
                &e.line,
                &e.col,
                e.end_line,
                e.end_col,
                target_type,
                expr,
                src_ty.as_ref(),
            );
        }
        // C17 6.5.2.2 call family — post-inner so the node's span fields
        // exist, and only outside clone evaluation (double-reporting).
        if self.in_clone_eval == 0 {
            if matches!(&e.data, AstExprData::FuncCall { .. }) {
                self.check_call_family(e);
            }
            if let AstExprData::Sizeof {
                expr: Some(operand),
                ..
            } = &e.data
            {
                self.check_builtin_calls_in_sizeof(operand);
            }
            if let AstExprData::Assign { target, value } = &e.data {
                let mut tclone = (**target).clone();
                let mut vclone = (**value).clone();
                self.in_clone_eval += 1;
                // Target eval still runs for its own diagnostics (undeclared
                // identifiers, ivar-in-class-method); the family reads the
                // target type from the scope frames instead — snapshots of
                // the loose chain are not trustworthy for conversions.
                self.register_assignment_target_reads(&tclone);
                let was_target = std::mem::replace(&mut self.in_assign_target, true);
                self.check_expr(&mut tclone);
                self.in_assign_target = was_target;
                let vt = self.check_value_expr(&mut vclone);
                self.in_clone_eval -= 1;
                // Call family inside assignment values: the clone eval runs
                // with the post-inner hooks suppressed, so every call in the
                // value/target subtree gets its family check through the dedicated deep walk.
                self.check_call_family_deep(&tclone);
                self.check_call_family_deep(&vclone);
                self.check_assign_family(e, &tclone, &vclone, vt.as_ref());
                if let AstExprData::Assign { target, value } = &mut e.data {
                    // Keep a subscript rewritten to a getter available for setter selection.
                    if let (
                        AstExprData::Subscript { object, key },
                        AstExprData::MsgSend { receiver, args, .. },
                    ) = (&mut target.data, &mut tclone.data)
                    {
                        std::mem::swap(object, receiver);
                        std::mem::swap(key.as_mut(), &mut args[0]);
                    } else {
                        **target = tclone;
                    }
                    **value = vclone;
                }
            }
        }
        // `a[i]` on an object receiver is not C indexing — C rejects it outright
        // ("operand of type 'NPArray' where arithmetic or pointer type is
        // required"), and the error surfaces in the generated C with no trace
        // back to the source line. Rewrite it to `[a objectAtIndex:i]` here,
        // where the receiver's declared type is known.
        if let Some(new_ty) = self.maybe_rewrite_object_subscript(e) {
            return Some(new_ty);
        }
        // `@(x + 1)` — the NPNumber factory depends on the operand's static
        // type, which only exists here; C99 has no `_Generic` to fall back on.
        if let Some(new_ty) = self.maybe_rewrite_boxed_expr(e) {
            return Some(new_ty);
        }
        if let Some(new_ty) = self.maybe_rewrite_object_assign(e) {
            return Some(new_ty);
        }
        self.maybe_rewrite_struct_eq(e);
        self.lower_println(e);
        self.lower_printf_values(e);
        result
    }

    /// Warn when a type carries type arguments but names a class that declares
    /// no type parameters. Tuzo's monomorphization is driven by *declaration*,
    /// so `NPArray<NPString *> *` parses and type-checks but never
    /// monomorphizes: the generated C contains no `NPArray_NPString` at all
    /// and `objectAtIndex:` still returns `NPObject *`. That silent erasure is
    /// a usability trap — the reader reasonably expects element type checking.
    /// The user-declared generic containers (e.g. `Box<T>`) are exempt because
    /// those DO monomorphize.
    fn warn_if_erased_generics(&mut self, t: &AstType, line: usize, col: usize) {
        if t.type_args.is_empty() {
            return;
        }
        // Defensive: a `<...>` block routes to EITHER a protocol list OR type
        // args, never both. If a type somehow carries both, the parser
        // misrouted it (e.g. a reused type-param name once did), and warning
        // "erasure" here would be a false positive — the class really was
        // declared generic.
        if !t.protocol_refs.is_empty() {
            return;
        }
        let Some(name) = Self::class_name_of(t) else {
            return;
        };
        let Some(ref st) = self.symtab else { return };
        // Unresolved spelling (defined in another TU, or namespace-qualified in a
        // way we do not resolve): stay silent rather than guess.
        let Some(sym) = st.find_class(&name) else {
            return;
        };
        let SymbolData::Class { type_params, .. } = &sym.data else {
            return;
        };
        if !type_params.is_empty() {
            return;
        }
        self.check_warning(line, col, &format!(
            "type arguments on non-generic class '{}' are ignored — it declares no type parameters, so no specialized type is generated and element types are not checked; drop the '<...>' or use a generic container",
            name));
    }

    // ── Generic protocol bounds (`T : Proto`) — docs/plans/generic_bounds_plan.md ──

    /// Short name of a possibly-namespaced symbol (`ns::P` → `P`).
    fn short_type_name(n: &str) -> &str {
        n.rsplit("::").next().unwrap_or(n)
    }

    /// Resolve a protocol symbol by exact or short name and return its parent
    /// protocol names. Mirrors the tolerant resolution in
    /// `check_protocol_conformance` (short or namespace-qualified spellings).
    fn protocol_parents(&self, name: &str) -> Option<Vec<String>> {
        let st = self.symtab.as_ref()?;
        let mut short_match: Option<Vec<String>> = None;
        for sym in &st.global.symbols {
            if let SymbolData::Protocol { parents, .. } = &sym.data {
                if sym.name == name {
                    return Some(parents.clone());
                }
                if short_match.is_none()
                    && Self::short_type_name(&sym.name) == Self::short_type_name(name)
                {
                    short_match = Some(parents.clone());
                }
            }
        }
        short_match
    }

    /// Is `ancestor` equal to `proto` or on its protocol-inheritance chain?
    fn protocol_extends(&self, proto: &str, ancestor: &str) -> bool {
        if Self::short_type_name(proto) == Self::short_type_name(ancestor) {
            return true;
        }
        let mut seen: Vec<String> = Vec::new();
        let mut queue: Vec<String> = vec![proto.to_string()];
        while let Some(p) = queue.pop() {
            if seen.iter().any(|s| *s == p) {
                continue;
            }
            seen.push(p.clone());
            let Some(parents) = self.protocol_parents(&p) else {
                continue;
            };
            for par in parents {
                if Self::short_type_name(&par) == Self::short_type_name(ancestor) {
                    return true;
                }
                queue.push(par);
            }
        }
        false
    }

    /// Does `cls` (or any superclass) list `proto` (or a descendant of it)?
    fn class_conforms_to_protocol(&self, cls: &str, proto: &str) -> bool {
        let Some(ref st) = self.symtab else {
            return false;
        };
        let mut cur = cls.to_string();
        for _ in 0..64 {
            let Some(sym) = st.find_class(&cur) else {
                return false;
            };
            let SymbolData::Class {
                protocols,
                superclass,
                ..
            } = &sym.data
            else {
                return false;
            };
            for p in protocols {
                if self.protocol_extends(p, proto) {
                    return true;
                }
            }
            match superclass {
                Some(s) if !s.is_empty() => cur = s.clone(),
                _ => return false,
            }
        }
        false
    }

    /// Is `cls` equal to `ancestor` or derived from it (superclass walk)?
    fn class_derives_from(&self, cls: &str, ancestor: &str) -> bool {
        if Self::short_type_name(cls) == Self::short_type_name(ancestor) {
            return true;
        }
        let Some(ref st) = self.symtab else {
            return false;
        };
        let mut cur = cls.to_string();
        for _ in 0..64 {
            let Some(sym) = st.find_class(&cur) else {
                return false;
            };
            let SymbolData::Class { superclass, .. } = &sym.data else {
                return false;
            };
            match superclass {
                Some(s) if !s.is_empty() => {
                    if Self::short_type_name(s) == Self::short_type_name(ancestor) {
                        return true;
                    }
                    cur = s.clone();
                }
                _ => return false,
            }
        }
        false
    }

    /// Is the argument class a fully-declared symbol? A forward declaration
    /// (`@class X`) leaves a shell with no members, and the real declaration
    /// may live in another TU — judging a shell would be a false positive, so
    /// shells escape (§3 escape channels; a missed report beats a false one).
    fn arg_class_is_resolved(&self, name: &str) -> bool {
        let Some(ref st) = self.symtab else {
            return false;
        };
        let Some(sym) = st.find_class(name) else {
            return false;
        };
        match &sym.data {
            SymbolData::Class {
                protocols,
                methods,
                ivars,
                properties,
                ..
            } => {
                !(protocols.is_empty()
                    && methods.is_empty()
                    && ivars.is_empty()
                    && properties.is_empty())
            }
            _ => false,
        }
    }

    /// §4 diagnostic when `arg` violates the bound on `param` of `cls`, or
    /// None when it passes: conforms, is an escape spelling (`id`,
    /// `instancetype`, a nested type-param slot), names an unresolved class,
    /// or the bound itself resolves to nothing (unknown name).
    fn bound_violation(
        &self,
        arg: &AstType,
        bound: &str,
        cls: &str,
        param: &str,
    ) -> Option<String> {
        if arg.prim == TypePrim::Id || arg.prim == TypePrim::Instancetype {
            return None;
        }
        if arg.prim == TypePrim::Param {
            return None;
        } // nested generic slot (Box<S<T>>)
        let Some(arg_name) = Self::class_name_of(arg) else {
            return None;
        };
        let arg_base = arg_name.split('<').next().unwrap_or(&arg_name).to_string();
        // The bound names a protocol or a class; if it resolves to neither,
        // the name is unknown — escape (unverifiable → silent).
        let is_proto = self.protocol_parents(bound).is_some();
        let arg_ok = if is_proto {
            self.class_conforms_to_protocol(&arg_base, bound)
        } else if self
            .symtab
            .as_ref()
            .and_then(|st| st.find_class(bound))
            .is_some()
        {
            // Class-pointer bound (`T : NSObject *`): the argument must be
            // that class or derive from it.
            self.class_derives_from(&arg_base, bound)
        } else {
            return None;
        };
        if arg_ok {
            return None;
        }
        if !self.arg_class_is_resolved(&arg_base) {
            return None;
        }
        let spelling = format!("{}<{} : {}>", cls, param, bound);
        if is_proto {
            Some(format!(
                "'{}' does not conform to protocol '{}' required by '{}' — add <{}> to {}'s declaration or use a conforming type argument",
                arg_base, bound, spelling, bound, arg_base))
        } else {
            Some(format!(
                "'{}' is not a subclass of '{}' required by '{}' — use a conforming type argument",
                arg_base, bound, spelling
            ))
        }
    }

    /// §3: check one explicitly-specialized instantiation (`Box<Arg…> *v;`)
    /// against the bounds declared on Box and, where the positional mapping
    /// is provable, on its generic ancestors (§5.3). Fired from the Variable
    /// arm of `check_decl` — the point where every explicit specialization
    /// enters the checker. Bare spellings carry no type_args and never
    /// trigger (erasure compatibility; today's code keeps compiling).
    fn check_generic_bounds_instantiation(&mut self, t: &AstType, line: usize, col: usize) {
        if t.type_args.is_empty() {
            return;
        }
        if !t.protocol_refs.is_empty() {
            return;
        } // parser routed to a protocol list
        let Some(name) = Self::class_name_of(t) else {
            return;
        };
        // `@using` aliases can bake `<...>` into the resolved name
        // (init_generic_erasure_warning precedent) — strip to the base class.
        let base = name.split('<').next().unwrap_or(&name).to_string();
        // Snapshot the bound table so the symtab borrow ends before error
        // reporting (&mut self) — same shape as check_protocol_conformance.
        let (params, bounds, super_name) = {
            let Some(ref st) = self.symtab else { return };
            let Some(sym) = st.find_class(&base) else {
                return;
            };
            let SymbolData::Class {
                type_params,
                type_bounds,
                superclass,
                ..
            } = &sym.data
            else {
                return;
            };
            (type_params.clone(), type_bounds.clone(), superclass.clone())
        };
        let mut violations: Vec<String> = Vec::new();
        // args[i] pairs with params[i] (substitute_type_args pairing); bounds
        // are keyed by parameter name.
        for (pname, bound) in &bounds {
            let Some(idx) = params.iter().position(|p| p == pname) else {
                continue;
            };
            let Some(arg) = t.type_args.get(idx) else {
                continue;
            };
            if let Some(msg) = self.bound_violation(arg, bound, &base, pname) {
                violations.push(msg);
            }
        }
        // §5.3: ancestor bounds apply to the specialization too — but only
        // where the slot mapping is provable (the `MutableBox<T> : Box<T>`
        // idiom: the same parameter name at the same index). Anything else is
        // unverifiable and escapes.
        let mut cur = super_name;
        for _ in 0..64 {
            let Some(p) = cur else { break };
            if p.is_empty() {
                break;
            }
            let Some(ref st) = self.symtab else { break };
            let Some(sym) = st.find_class(&p) else { break };
            let SymbolData::Class {
                type_params,
                type_bounds,
                superclass,
                ..
            } = &sym.data
            else {
                break;
            };
            for (pname, bound) in type_bounds {
                let Some(idx) = type_params.iter().position(|q| q == pname) else {
                    continue;
                };
                if params.get(idx).map(String::as_str) != Some(pname.as_str()) {
                    continue;
                }
                let Some(arg) = t.type_args.get(idx) else {
                    continue;
                };
                if let Some(msg) = self.bound_violation(arg, bound, &p, pname) {
                    violations.push(msg);
                }
            }
            cur = superclass.clone();
        }
        for msg in violations {
            self.check_error(line, col, &msg);
        }
    }

    /// Does `cls` (or any superclass) declare an instance method `sel`?
    /// Selector spelling is normalized by dropping EVERY colon: the binder
    /// stores `setObject:atIndex:` as `setObjectatIndex` and `objectAtIndex:`
    /// as `objectAtIndex`, so a single-part and a multi-part selector need the
    /// same treatment.
    fn class_has_instance_method(&self, cls: &str, sel: &str) -> bool {
        let Some(ref st) = self.symtab else {
            return false;
        };
        let norm = |s: &str| s.chars().filter(|c| *c != ':').collect::<String>();
        let want = norm(sel);
        let mut cur = cls.to_string();
        for _ in 0..64 {
            let Some(sym) = st.find_class(&cur) else {
                return false;
            };
            let SymbolData::Class {
                methods,
                superclass,
                ..
            } = &sym.data
            else {
                return false;
            };
            if methods.iter().any(|m| norm(m) == want) {
                return true;
            }
            match superclass {
                Some(s) if !s.is_empty() => cur = s.clone(),
                _ => return false,
            }
        }
        false
    }

    /// Rewrite `@(expr)` into the `NPNumber` factory matching the operand's
    /// static type. The parser cannot make this choice (it has no types) and the
    /// C99 backend has no `_Generic`, so it is made here, where `expr_type` is
    /// known. Non-arithmetic operands are rejected instead of silently boxed:
    /// ObjC would box an `NSString *`, but Tuzo has no string boxing, and
    /// handing back a number where an object was meant hides the mistake.
    fn maybe_rewrite_boxed_expr(&mut self, e: &mut AstExpr) -> Option<AstType> {
        let inner_ty = {
            let AstExprData::Boxed(inner) = &e.data else {
                return None;
            };
            inner.expr_type.as_deref().cloned()
        };
        let Some(ty) = inner_ty else { return None };
        let sel = match ty.prim {
            TypePrim::Double | TypePrim::Float => "numberWithDouble:",
            TypePrim::Bool => "numberWithBool:",
            TypePrim::Char => "numberWithChar:",
            TypePrim::LongLong | TypePrim::Long => "numberWithLongLong:",
            TypePrim::Int | TypePrim::Short | TypePrim::Signed | TypePrim::Unsigned => {
                "numberWithInt:"
            }
            // A typedef'd integer (`typedef int MyInt;`) arrives as a named
            // type. A *struct* typedef must not be boxed, hence the guard.
            TypePrim::Named if !ty.is_pointer && !ty.is_struct => "numberWithInt:",
            _ => {
                let tstr = Self::type_display(&ty);
                self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                    "illegal type '{}' in a boxed expression — '@(...)' accepts arithmetic and BOOL values only",
                    tstr));
                return None;
            }
        };
        let (line, col) = (e.line, e.col);
        let inner = match std::mem::replace(&mut e.data, AstExprData::Int(0)) {
            AstExprData::Boxed(inner) => *inner,
            _ => unreachable!("matched Boxed above"),
        };
        let mut nt = AstType::new(TypePrim::Named);
        nt.name = Some("NPNumber".to_string());
        nt.class_ref = Some("NPNumber".to_string());
        nt.is_pointer = true;
        e.kind = AstExprKind::MsgSend;
        e.expr_type = Some(Box::new(nt.clone()));
        e.data = AstExprData::MsgSend {
            receiver: Box::new(AstExpr {
                kind: AstExprKind::VarRef,
                expr_type: None,
                line,
                col,
                data: AstExprData::VarRef {
                    sym: None,
                    name: "NPNumber".to_string(),
                },
                end_line: 0,
                end_col: 0,
            }),
            method: None,
            vtable_index: -1,
            is_class_method: true,
            is_super: false,
            super_name: None,
            selector: sel.to_string(),
            args: vec![inner],
        };
        Some(nt)
    }

    /// The receiver class of a subscript when it is an *object* (a class
    /// pointer declaring an `objectAtIndex:` method), else `None` for a genuine
    /// C array/pointer subscript which must pass through untouched.
    fn subscript_receiver_class(&self, object: &AstExpr) -> Option<String> {
        let t = self.receiver_static_type(object)?;
        // Arrays and scalars are C indexing. `id`/`instancetype` are untyped
        // receivers with no known class, so they stay C indexing too.
        if t.prim != TypePrim::Named || !t.is_pointer || t.is_array {
            return None;
        }
        let cls = Self::class_name_of(&t)?;
        // Two container families opt in: indexed (objectAtIndex:) and keyed
        // (objectForKey: — dictionaries). The rewrite below picks the actual
        // selector from what the class declares.
        if self.class_has_instance_method(&cls, "objectAtIndex:")
            || self.class_has_instance_method(&cls, "objectForKey:")
        {
            return Some(cls);
        }
        None
    }

    /// Static type of a subscript receiver. Falls back to the scope table when
    /// the node carries no `expr_type`: the `Assign` arm type-checks its target
    /// through a *clone* (`check_expr(&mut *target.clone())`), so the real
    /// target node never gets annotated. Without this fallback the write-side
    /// rewrite cannot see that `m` is an `NPMutableArray`.
    ///
    /// Returns an owned type because the fallback is a fresh lookup.
    fn receiver_static_type(&self, object: &AstExpr) -> Option<AstType> {
        if let Some(t) = object.expr_type.as_deref() {
            return Some(t.clone());
        }
        match &object.data {
            AstExprData::VarRef { name, .. } => self.lookup_scope_var_type(name),
            _ => None,
        }
    }

    /// Rewrite `recv[i]` into `[recv objectAtIndex:i]` when the receiver is an
    /// object. Reuses the `MsgSend` node so the whole downstream chain (static
    /// vtable dispatch, nil-guard, SEL constants) needs no special case —
    /// the same shape the for-in desugar relies on. Returns the rewritten
    /// node's type (`id`) when a rewrite happened.
    fn maybe_rewrite_object_subscript(&mut self, e: &mut AstExpr) -> Option<AstType> {
        if !matches!(&e.data, AstExprData::Subscript { .. }) {
            return None;
        }
        // Judge the receiver's class *before* taking ownership of it.
        let cls = {
            let AstExprData::Subscript { object, .. } = &e.data else {
                return None;
            };
            self.subscript_receiver_class(object)?
        };
        let (object, key) = match std::mem::replace(&mut e.data, AstExprData::Int(0)) {
            AstExprData::Subscript { object, key } => (object, key),
            _ => unreachable!("matched Subscript above"),
        };
        // Keyed containers (dictionaries) spell the read `objectForKey:`;
        // everything else keeps `objectAtIndex:`.
        let selector = if self.class_has_instance_method(&cls, "objectForKey:") {
            "objectForKey:"
        } else {
            "objectAtIndex:"
        };
        let mut id_ty = AstType::new(TypePrim::Id);
        id_ty.is_pointer = true;
        e.kind = AstExprKind::MsgSend;
        e.expr_type = Some(Box::new(id_ty.clone()));
        e.data = AstExprData::MsgSend {
            receiver: object,
            method: None,
            vtable_index: -1,
            is_class_method: false,
            is_super: false,
            super_name: None,
            selector: selector.to_string(),
            args: vec![*key],
        };
        Some(id_ty)
    }

    /// Rewrite `recv[i] = v` into `[recv setObject:v atIndex:i]` when the
    /// receiver is a mutable object. The read rewrite alone would emit
    /// `recv[i] = v` verbatim, which C rejects ("assigning to 'NPMutableArray'
    /// from incompatible type"). Tuzo containers spell this
    /// `setObject:atIndex:`, so reuse that; the receiver must declare it,
    /// otherwise an immutable `NPArray` keeps the loud C error.
    fn maybe_rewrite_object_assign(&mut self, e: &mut AstExpr) -> Option<AstType> {
        if !matches!(&e.data, AstExprData::Assign { .. }) {
            return None;
        }
        let cls = {
            let AstExprData::Assign { target, .. } = &e.data else {
                return None;
            };
            let is_sub = matches!(&target.data, AstExprData::Subscript { .. });
            if !is_sub {
                return None;
            }
            let AstExprData::Subscript { object, .. } = &target.data else {
                return None;
            };
            // Must be an object that *also* offers a setter — this is what
            // separates NPMutableArray from an immutable NPArray.
            let t = self.receiver_static_type(object)?;
            if t.prim != TypePrim::Named || !t.is_pointer || t.is_array {
                return None;
            }
            let cls = Self::class_name_of(&t)?;
            // Indexed (setObject:atIndex:) or keyed (setObject:forKey:)
            // setter — the family decides the selector spelled below.
            if !self.class_has_instance_method(&cls, "setObject:atIndex:")
                && !self.class_has_instance_method(&cls, "setObject:forKey:")
            {
                return None;
            }
            cls
        };
        let selector = if self.class_has_instance_method(&cls, "setObject:forKey:")
            && !self.class_has_instance_method(&cls, "setObject:atIndex:")
        {
            "setObject:forKey:"
        } else {
            "setObject:atIndex:"
        };
        if let AstExprData::Assign { target, .. } = &e.data {
            if let AstExprData::Subscript { object, .. } = &target.data {
                self.check_const_setter(object, selector, target);
            }
        }
        let (target, value) = match std::mem::replace(&mut e.data, AstExprData::Int(0)) {
            AstExprData::Assign { target, value } => (target, value),
            _ => unreachable!("matched Assign above"),
        };
        let inner = *target;
        let (object, key) = match inner.data {
            AstExprData::Subscript { object, key } => (object, key),
            _ => unreachable!("matched Subscript above"),
        };
        e.kind = AstExprKind::MsgSend;
        e.data = AstExprData::MsgSend {
            receiver: object,
            method: None,
            vtable_index: -1,
            is_class_method: false,
            is_super: false,
            super_name: None,
            selector: selector.to_string(),
            args: vec![*value, *key],
        };
        // `setObject:atIndex:` returns void.
        let void_ty = AstType::new(TypePrim::Void);
        e.expr_type = Some(Box::new(void_ty.clone()));
        Some(void_ty)
    }

    /// A value struct type: `struct Tag` (or a typedef alias of one) used
    /// directly, NOT through a pointer. Pointers keep C's address-comparison
    /// semantics. Returns the TAG name (not the alias), because that is what
    /// the emitted `tuzo_struct_eq_<Tag>` function is keyed on.
    /// True if the type is a C99 complex (`float _Complex` etc.).
    fn is_complex_type(t: &AstType) -> bool {
        t.is_complex
            || (t.prim == TypePrim::Named
                && t.name
                    .as_deref()
                    .is_some_and(|n| n == "_Complex" || n.ends_with(" _Complex")))
    }

    /// True for real (non-complex, non-pointer) arithmetic types — the
    /// narrowing target side of a complex→real implicit conversion.
    fn is_real_scalar(t: &AstType) -> bool {
        !t.is_pointer
            && !Self::is_complex_type(t)
            && matches!(
                t.prim,
                TypePrim::Int
                    | TypePrim::Long
                    | TypePrim::LongLong
                    | TypePrim::Short
                    | TypePrim::Char
                    | TypePrim::Float
                    | TypePrim::Double
                    | TypePrim::Bool
                    | TypePrim::Signed
                    | TypePrim::Unsigned
            )
    }

    fn is_value_struct(&self, t: &AstType) -> Option<String> {
        if t.is_pointer {
            return None;
        }
        let name = t.name.as_ref()?;
        if t.is_struct {
            return Some(name.clone());
        }
        // Typedef spelling: `typedef struct Point { ... } Point;` declared as
        // `Point a, b;` — the type node is a plain named type with no
        // `is_struct` flag, so consult the alias map collected in check().
        self.struct_alias_tags.get(name).cloned()
    }

    fn value_method_receiver_tag(&self, ty: &AstType) -> Option<String> {
        if ty.is_pointer || ty.is_array || ty.tag == TagKind::Union {
            return None;
        }
        self.is_value_struct(ty).or_else(|| {
            let name = ty.name.as_ref()?;
            (ty.prim == TypePrim::Named
                && self.aggregate_field_scopes[0].contains_key(&(false, name.clone())))
            .then(|| name.clone())
        })
    }

    fn aggregate_fields<'a>(
        &'a self,
        ty: &AstType,
    ) -> Option<std::borrow::Cow<'a, [(String, AstType, bool)]>> {
        if ty.is_pointer || ty.is_array {
            return None;
        }
        if !ty.anon_struct_fields.is_empty() {
            return Some(Self::ordered_aggregate_fields(&ty.anon_struct_fields).into());
        }
        let tag = self.is_value_struct(ty)?;
        let key = (ty.tag == TagKind::Union, tag);
        self.aggregate_field_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(&key))
            .map(|fields| std::borrow::Cow::Borrowed(fields.as_slice()))
    }

    fn aggregate_field_type(&self, ty: &AstType, name: &str) -> Option<AstType> {
        let mut ty = ty.clone();
        for index in self.initializer_member_path(&ty, name)? {
            ty = self.initializer_child_type(&ty, index)?;
        }
        Some(ty)
    }

    /// Rewrite `a == b` / `a != b` when both sides are the SAME value struct
    /// type into a call to the generated field-wise comparison function
    /// `tuzo_struct_eq_<Tag>(a, b)` (`!=` becomes `(eq(a, b) == 0)`). C
    /// rejects `a == b` on structs outright ("invalid operands"), so without
    /// this rewrite every struct comparison is a hard clang error. The tags
    /// used are recorded in `struct_eq_tags`; codegen emits one comparison
    /// function per tag, on demand (static, no unused warnings).
    // clang/lib/Sema/SemaExpr.cpp (CheckCompareOperands) rejects record operands in C.
    fn maybe_rewrite_struct_eq(&mut self, e: &mut AstExpr) {
        let (op, is_eq) = match &e.data {
            AstExprData::Binary { op: 12, .. } => (12, true),
            AstExprData::Binary { op: 13, .. } => (13, false),
            _ => return,
        };
        let (lt, rt) = match &e.data {
            AstExprData::Binary { left, right, .. } => {
                let lt = left
                    .expr_type
                    .as_deref()
                    .and_then(|t| self.is_value_struct(t));
                let rt = right
                    .expr_type
                    .as_deref()
                    .and_then(|t| self.is_value_struct(t));
                (lt, rt)
            }
            _ => return,
        };
        let (Some(ltag), Some(rtag)) = (lt, rt) else {
            return;
        };
        if ltag != rtag {
            // Different struct types: let C report the mismatch — but note
            // clang would too, so staying silent here is safe.
            return;
        }
        let tag = ltag;
        let line = e.line;
        let col = e.col;
        let fn_name = format!("tuzo_struct_eq_{}", tag);
        if !self.struct_eq_tags.contains(&tag) {
            self.struct_eq_tags.push(tag.clone());
        }
        // Extract the two operands (they are already type-checked).
        let (left, right) = match std::mem::replace(&mut e.data, AstExprData::Int(0)) {
            AstExprData::Binary { left, right, .. } => (left, right),
            _ => unreachable!("matched Binary above"),
        };
        let call = AstExpr {
            kind: AstExprKind::StructEquality,
            expr_type: None,
            line,
            col,
            data: AstExprData::FuncCall {
                value_type_receiver: None,
                func: None,
                name: fn_name,
                callee: None,
                args: vec![*left, *right],
            },
            end_line: 0,
            end_col: 0,
        };
        let boxed = Box::new(call);
        e.data = if is_eq {
            // `a == b` → `tuzo_struct_eq_X(a, b)`
            boxed.data
        } else {
            // `a != b` → `(tuzo_struct_eq_X(a, b) == 0)`
            AstExprData::Binary {
                op: 12,
                left: boxed,
                right: Box::new(AstExpr {
                    kind: AstExprKind::Int,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::Int(0),
                    end_line: 0,
                    end_col: 0,
                }),
            }
        };
        e.kind = if is_eq {
            AstExprKind::StructEquality
        } else {
            AstExprKind::Binary
        };
        e.expr_type = Some(Box::new(AstType::new(TypePrim::Bool)));
        let _ = op; // op is 13 when !is_eq; embedded in the rewritten == above
    }

    fn check_expr_inner(&mut self, e: &mut AstExpr) -> Option<AstType> {
        // C23 `nullptr` (6.4.4.6): a distinct type, not the literal `0`. Its
        // payload is 0 so the shared null-constant helpers still see a null
        // value; the type is what the conversion rules below judge.
        if e.kind == AstExprKind::Nullptr {
            return Some(AstType::nullptr_t());
        }
        // An integer literal may arrive with a suffix-derived type (`7L` ->
        // long, annotated by the parser) — do not downgrade it to int.
        let int_pre_typed = match &e.data {
            AstExprData::Int(_) => e.expr_type.clone().filter(|t| {
                matches!(
                    t.prim,
                    TypePrim::Long | TypePrim::LongLong | TypePrim::Unsigned
                ) || t.is_unsigned
                    || t.is_bitint
            }),
            _ => None,
        };
        match &mut e.data {
            AstExprData::Int(_) => {
                Some(*int_pre_typed.unwrap_or_else(|| Box::new(AstType::new(TypePrim::Int))))
            }
            AstExprData::Float(_) => Some(
                e.expr_type
                    .as_deref()
                    .filter(|ty| matches!(ty.prim, TypePrim::Float | TypePrim::Double))
                    .cloned()
                    .unwrap_or_else(|| AstType::new(TypePrim::Double)),
            ),
            AstExprData::FloatRaw(_) => e.expr_type.as_deref().cloned(),
            AstExprData::String(_) => {
                let mut t = AstType::new(TypePrim::Char);
                t.is_pointer = true;
                Some(t)
            }
            AstExprData::AtString(_) => {
                let mut t = AstType::new(TypePrim::Id);
                t.is_pointer = true;
                Some(t)
            }
            AstExprData::Char(_) => {
                // A C23 `u8'c'` constant arrives pre-typed as `unsigned char`
                // (`char8_t`); plain `'c'` is `int` in C but this checker has
                // always modelled it as `char`, so keep that default.
                let utf8 = e
                    .expr_type
                    .clone()
                    .filter(|t| t.prim == TypePrim::Char && t.is_unsigned);
                Some(*utf8.unwrap_or_else(|| Box::new(AstType::new(TypePrim::Char))))
            }
            AstExprData::Bool(_) => Some(AstType::new(TypePrim::Bool)),
            AstExprData::VarRef { name, .. } => {
                // Unused family (`-Wall`): a value-position reference is a read
                // — `&x` included, since taking the address is a use. An
                // assignment TARGET is walked under `in_assign_target`, where
                // the same reference is a write instead.
                if self.in_assign_target {
                    self.mark_local_written(name);
                } else {
                    self.mark_local_read(name);
                }
                // Real declarations win first: the -eh desugar declares its
                // `__tuzo_eh_tmp_N` hoist temporaries in scope_vars (their
                // `__auto_type` init derives the true type). The `__` builtin
                // fallback below must not shadow them — it made the generic
                // argument check see `int` for an `NPMutableString *` temp
                // (0:0, "does not match the container's declared element
                // type"). Builtin macros (__FILE__/__LINE__) are never in
                // scope, so this reordering cannot change their result.
                if let Some((_, ty, _, _, deprecation)) = self
                    .scope_vars
                    .iter()
                    .rev()
                    .flat_map(|scope| scope.iter().rev())
                    .find(|(binding, ..)| binding == name)
                {
                    let ty = ty.clone();
                    if let Some(reason) = deprecation {
                        let message = Self::deprecation_message(name, reason.as_deref());
                        self.warn_deprecated_use(e.line, e.col, e.end_line, e.end_col, &message);
                    }
                    return Some(ty);
                }
                self.check_deprecated_function(name, e.line, e.col, e.end_line, e.end_col);
                if name == "NPPrintln" {
                    self.check_error_over(e.line, e.col, e.end_line, e.end_col,
                        "NPPrintln must be called directly with a checked format; use NPPrintf as a function value");
                    return None;
                }
                if name.starts_with("__") {
                    return Some(AstType::new(TypePrim::Int));
                }
                // Desugar-internal linker-level reference, e.g. the typed-catch
                // isa test's `&TUZO_CLASS_$_Foo` emitted by the -eh checked
                // pass. Not expressible as a C identifier, so there is no
                // binding to resolve — same allowance as the `__` prefix above.
                if name.starts_with('&') {
                    return Some(AstType::new(TypePrim::Int));
                }
                // A C23 fixed-underlying enum's enumerators have the
                // underlying type, not `int` (6.7.3.3): this is what makes
                // `_Generic(A, unsigned char: ...)` select the right arm.
                if let Some(t) = self.enum_const_types.get(name) {
                    return Some(t.clone());
                }
                if name == "self"
                    || name == "_cmd"
                    || name == "super"
                    || name == "nil"
                    || name == "NULL"
                    || name == "YES"
                    || name == "NO"
                    || name == "true"
                    || name == "false"
                {
                    return Some(AstType::new(TypePrim::Int));
                }
                // A function name used as a value is a function designator:
                // `int (*fp)(int) = add1;` and `&add1` both have the declared
                // function-pointer type (C17 6.3.2.1p4). This answers before
                // the symtab fallback — the binder holds every function, and
                // the loose `int` there would hide the real signature.
                // Incomplete signatures keep the loose `int` model.
                if self.function_params.contains_key(name) {
                    if let Some(ft) = self.function_designator_type(name) {
                        return Some(ft);
                    }
                }
                if let Some(ref st) = self.symtab {
                    if st.lookup(name).is_some() {
                        return Some(AstType::new(TypePrim::Int));
                    }
                }
                if let Some(ref cls_name) = self.current_class {
                    if let Some(ref st) = self.symtab {
                        if let Some(cls) = st.find_class(cls_name) {
                            if let SymbolData::Class { ref ivars, .. } = cls.data {
                                if ivars.contains(name) {
                                    return Some(AstType::new(TypePrim::Int));
                                }
                            }
                        }
                    }
                }
                // C passthrough headers declare globals and macro constants
                // (`errno`, `stdin`, `STDIN_FILENO`, `ECHO`…) the AST never
                // sees — same escape hatch as the callee whitelist, gated on
                // the headers this TU actually included.
                if self.c_stdlib_binds(name) {
                    return Some(AstType::new(TypePrim::Int));
                }
                // Generic instantiations (`Box<NPString *>`) and
                // namespace-qualified spellings (`A::B::List<T *>`) arrive
                // as ONE identifier whose base names a real class — possibly
                // through a `@using` fold. Strip the type-arg suffix, then
                // consult the table directly and via the using entry.
                if self.symtab_knows_spelling(name) {
                    return Some(AstType::new(TypePrim::Int));
                }
                self.check_error_over(
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    &format!("use of undeclared identifier '{}'", name),
                );
                None
            }
            AstExprData::MsgSend {
                receiver,
                args,
                selector,
                is_class_method,
                is_super,
                super_name,
                ..
            } => {
                // The class designator's generic arguments are not its value type.
                let class_type = if *is_class_method
                    && receiver
                        .expr_type
                        .as_ref()
                        .is_some_and(|ty| !ty.type_args.is_empty())
                {
                    receiver.expr_type.clone()
                } else {
                    None
                };
                let receiver_ty = self.check_expr(&mut *receiver);
                if !*is_class_method {
                    let receiver_const = if *is_super {
                        self.current_method_receiver_const
                    } else {
                        receiver_ty
                            .as_ref()
                            .is_some_and(|ty| self.readonly_object_receiver(ty))
                    };
                    if receiver_const {
                        let class = if *is_super {
                            super_name.clone()
                        } else {
                            receiver_ty.as_ref().and_then(|ty| {
                                Self::named_class_of(&self.qualifier_conversion_type(ty))
                            })
                        };
                        if !selector.is_empty()
                            && !class.is_some_and(|name| {
                                self.method_receiver_const_for_receiver(&name, selector)
                                    == Some(true)
                            })
                        {
                            self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                                "cannot call instance method '{selector}' on a const-qualified receiver without a receiver 'const' declaration"
                            ));
                        }
                    }
                    if selector == "cancel"
                        && args.is_empty()
                        && receiver_ty.as_ref().is_some_and(|ty| {
                            ty.is_pointer && !ty.is_array && ty.name.as_deref() == Some("NPTask")
                        })
                    {
                        if !self.task_cancellation {
                            self.check_error(
                                e.line,
                                e.col,
                                "task cancellation requires hosted TUIR with checked exceptions",
                            );
                            return None;
                        }
                        return Some(AstType::new(TypePrim::Void));
                    }
                    if let Some(outcome) = receiver_ty
                        .as_ref()
                        .map(|ty| {
                            let ty = self.bind_local_typedef(ty).unwrap_or_else(|| ty.clone());
                            self.qualifier_conversion_type(&ty)
                        })
                        .filter(|ty| {
                            !ty.is_pointer
                                && !ty.is_array
                                && ty.tag == TagKind::None
                                && ty.name.as_deref() == Some("NPTaskOutcome")
                        })
                    {
                        for arg in args.iter_mut() {
                            self.check_value_expr(arg);
                        }
                        return match (
                            selector.as_str(),
                            args.is_empty(),
                            outcome.type_args.as_slice(),
                        ) {
                            ("kind", true, [_]) => {
                                let mut kind = AstType::new(TypePrim::Named);
                                kind.name = Some("NPTaskOutcomeKind".into());
                                kind.tag = TagKind::Enum;
                                Some(kind)
                            }
                            ("exception", true, [_]) => Some(AstType::new(TypePrim::Id)),
                            ("value", true, [payload]) => {
                                let ty = self.qualifier_conversion_type(payload);
                                if ty.prim == TypePrim::Void && !ty.is_pointer {
                                    self.check_error(
                                        e.line,
                                        e.col,
                                        "NPTaskOutcome<void> has no 'value' accessor",
                                    );
                                    None
                                } else {
                                    Some(payload.clone())
                                }
                            }
                            _ => {
                                self.check_error(
                                    e.line,
                                    e.col,
                                    &format!("no Outcome accessor '{selector}'"),
                                );
                                None
                            }
                        };
                    }
                    if let Some(ty) = receiver_ty
                        .as_ref()
                        .map(|ty| self.qualifier_conversion_type(ty))
                    {
                        if ty.is_pointer && !ty.is_array {
                            if let Some(pointee) = ty.subtype.as_deref() {
                                let pointee = self.qualifier_conversion_type(pointee);
                                if let Some(tag) = self.value_method_receiver_tag(&pointee) {
                                    if self
                                        .value_methods
                                        .contains_key(&(tag.clone(), selector.clone()))
                                        && !self
                                            .aggregate_field_scopes
                                            .iter()
                                            .skip(1)
                                            .any(|scope| scope.contains_key(&(false, tag.clone())))
                                    {
                                        self.check_error_over(
                                            receiver.line,
                                            receiver.col,
                                            receiver.end_line,
                                            receiver.end_col,
                                            cst::i18n::value_method_pointer_receiver(
                                                selector.as_str(),
                                                &tag,
                                                Self::qualifier_type_spelling(&ty),
                                            ),
                                        );
                                        return None;
                                    }
                                }
                            }
                        } else if !ty.is_array && ty.tag != TagKind::Union {
                            let tag = self.value_method_receiver_tag(&ty);
                            if let Some(tag) = tag.filter(|tag| {
                                self.value_methods
                                    .keys()
                                    .any(|(receiver, _)| receiver == tag)
                            }) {
                                if self
                                    .aggregate_field_scopes
                                    .iter()
                                    .skip(1)
                                    .any(|scope| scope.contains_key(&(false, tag.clone())))
                                {
                                    self.check_error(e.line, e.col, "value methods are not available on a locally shadowed struct tag");
                                    return None;
                                }
                                let Some((name, readonly)) = self
                                    .value_methods
                                    .get(&(tag.clone(), selector.clone()))
                                    .cloned()
                                else {
                                    self.check_error(
                                        e.line,
                                        e.col,
                                        &format!("no visible value method '{selector}' on '{tag}'"),
                                    );
                                    return None;
                                };
                                if !Self::value_receiver_addressable(receiver)
                                    || self.addr_operand_is_register(receiver)
                                    || (!readonly && ty.is_const)
                                    || ty.is_volatile
                                {
                                    self.check_error_over(receiver.line, receiver.col, receiver.end_line, receiver.end_col,
                                        &format!("value method '{selector}' requires {}addressable receiver", if readonly { "an " } else { "a writable, non-const, " }));
                                    return None;
                                }
                                let address = AstExpr {
                                    kind: AstExprKind::Unary,
                                    expr_type: None,
                                    line: receiver.line,
                                    col: receiver.col,
                                    end_line: receiver.end_line,
                                    end_col: receiver.end_col,
                                    data: AstExprData::Unary {
                                        op: 4,
                                        operand: receiver.clone(),
                                        is_postfix: false,
                                    },
                                };
                                let mut call_args = std::mem::take(args);
                                call_args.insert(0, address);
                                e.kind = AstExprKind::FuncCall;
                                e.data = AstExprData::FuncCall {
                                    value_type_receiver: None,
                                    func: None,
                                    name,
                                    callee: None,
                                    args: call_args,
                                };
                                return self.check_expr_inner(e);
                            }
                        }
                    }
                }
                if class_type.is_some() {
                    receiver.expr_type = class_type;
                }
                // nil-messaging: sending a message to a receiver that is
                // statically known to be `nil` is a safe no-op at runtime
                // (returns 0/nil, never crashes — codegen guards against nil),
                // but it is almost always a logic bug: the result will silently
                // be zero. Warn so the programmer knows the send is dead.
                if matches!(receiver.kind, AstExprKind::Nil) {
                    self.check_warning_over(
                        e.line,
                        e.col,
                        e.end_line,
                        e.end_col,
                        &format!(
                            "message '{}' sent to nil receiver; result is always zero/nil",
                            selector
                        ),
                    );
                }
                // Receiver kind vs method kind: a class singleton receives only
                // `+` class methods, an instance only `-` instance methods.  In
                // ObjC these are runtime "unrecognized selector" crashes; Tuzo
                // (static) rejects them at compile time.
                //
                // Resolved along the receiver's OWN class chain. The old global
                // selector-keyed lookup mixed declarations from unrelated
                // classes (`NPRunLoop -run` + `Circle +run`), so a legal send
                // could be rejected because some distant class gave the shared
                // name the other kind. The `+`/`-` kind belongs to the class
                // that declares it, not to the selector name.
                let recv_kind_class = self.receiver_static_class(receiver, *is_class_method);
                let implicit_self = matches!(&receiver.data, AstExprData::VarRef { name, .. }
                    if name == "self" && !self.shadowed_locals.iter().any(|local| local == name));
                let access_class = if *is_super {
                    super_name.as_deref()
                } else if implicit_self {
                    self.current_class.as_deref()
                } else if *is_class_method {
                    match &receiver.data {
                        AstExprData::VarRef { name, .. } => Some(name.as_str()),
                        _ => recv_kind_class.as_deref(),
                    }
                } else {
                    recv_kind_class.as_deref()
                };
                let access_class_method = *is_class_method
                    || ((*is_super || implicit_self) && self.current_method_is_class);
                if let Some((owner, access)) = access_class.and_then(|class| {
                    self.object_method_access.resolve(class, selector, access_class_method)
                }) {
                    let caller = self.current_class.as_deref().filter(|_| self.current_method.is_some());
                    if !self.object_method_access.permits(caller, owner, access, self.is_member_use_in_unit(e.line)) {
                        let context = caller.map_or_else(|| "outside a class method body".to_owned(),
                            |caller| format!("from a method of '{caller}'"));
                        let label = access.0.spelling();
                        let kind = if access_class_method { '+' } else { '-' };
                        let message = format!("cannot call {label} method '{kind}[{owner} {selector}]' {context}");
                        self.check_error_over(e.line, e.col, e.end_line, e.end_col, message);
                    }
                } else if access_class.is_none() && !access_class_method {
                    let key = (selector.clone(), false);
                    let in_unit = self.is_member_use_in_unit(e.line);
                    let needs_typed_receiver = self.object_method_access.classes.iter().any(|(owner, class)| {
                        class.methods.get(&key).is_some_and(|entry| {
                            let access = entry.declaration.or(entry.implementation).unwrap_or_default();
                            matches!(access.0, MethodAccess::Internal | MethodAccess::Package)
                                && !self.object_method_access.permits(None, owner, access, in_unit)
                        })
                    });
                    if needs_typed_receiver {
                        self.check_error_over(e.line, e.col, e.end_line, e.end_col, format!(
                            "cannot send '{selector}' through an erased receiver: a module- or package-restricted declaration requires a typed receiver"
                        ));
                    }
                }
                let receiver_kinds: Option<Vec<bool>> = match &recv_kind_class {
                    // Class known but its chain never declares the selector:
                    // stay silent here — the "no visible method" check below
                    // owns that case.
                    Some(cn) => self.method_kinds_along_chain(cn, selector),
                    // `id` / anchor-class receiver: only the global table can
                    // say anything, and only when every declaration agrees.
                    None => self.method_kinds.get(selector).cloned(),
                };
                if let Some(kinds) = receiver_kinds {
                    let all_class = kinds.iter().all(|&k| k);
                    let any_class = kinds.iter().any(|&k| k);
                    if all_class != any_class && !all_class && *is_class_method {
                        self.check_error_over(
                            e.line,
                            e.col,
                            e.end_line,
                            e.end_col,
                            &format!(
                                "instance method '{}' cannot be called on a class name",
                                selector
                            ),
                        );
                    } else if all_class != any_class && all_class && !*is_class_method {
                        let recv_is_instance = match &receiver.data {
                            AstExprData::VarRef { name, .. } => {
                                name != "self" && name != "_self" && self.is_local_var(name)
                            }
                            AstExprData::IvarRef { obj, .. } => {
                                !matches!(obj.data, AstExprData::MsgSend { .. })
                            }
                            _ => false,
                        };
                        if recv_is_instance {
                            self.check_error_over(
                                e.line,
                                e.col,
                                e.end_line,
                                e.end_col,
                                &format!(
                                    "class method '{}' cannot be called on an instance",
                                    selector
                                ),
                            );
                        }
                    }
                }
                // `respondsToSelector:` is a compiler pseudo-method implemented
                // as a NULL-slot check on the uniform vtable, so the selector must
                // be a compile-time-known literal. It is lowered to a reference to
                // a `struct tuzo_vtable` member, which only exists for a name that
                // appears in this TU — a runtime `SEL` variable has no member to
                // name. Reject it here so it never reaches codegen (which would
                // fall through to the arrow-access path and emit bad C).
                if !*is_class_method && selector == "respondsToSelector:" && args.len() == 1 {
                    if !matches!(args[0].data, AstExprData::Selector(_)) {
                        self.check_error_over(
                            e.line,
                            e.col,
                            e.end_line,
                            e.end_col,
                            "respondsToSelector: requires an @selector(...) literal argument",
                        );
                    }
                }
                // Check each arg's type against the method's declared parameter
                // types (collected from the AST in `collect_signatures`).
                // Reject bare C-string literals ("...") passed where an object
                // type is expected — only @"..." (AtString) is valid.
                // Receiver-class-aware signature lookup: the global
                // selector-keyed table is last-writer-wins, and two classes may
                // declare the same selector with different param types (tt.tuzo's
                // `objectForKey:(const char *)` clobbered NPDictionary's
                // `objectForKey:(K)key`), turning valid sends into false
                // positives. Prefer the receiver's own class chain; fall back
                // to the global table only when the receiver's class is
                // statically unknown.
                let recv_class = receiver
                    .expr_type
                    .as_ref()
                    .and_then(|t| Self::named_class_of(t))
                    .or_else(|| match &receiver.data {
                        AstExprData::VarRef { name, .. } => self
                            .lookup_scope_var_type(name)
                            .and_then(|t| Self::named_class_of(&t)),
                        _ => None,
                    });
                // Only a protocol-qualified receiver (`id<P> *`,
                // `NPObject<P> *`) may trust the subclass exemption — see
                // `a_subclass_declares_selector`. A bare superclass receiver
                // makes no promise about the instance's concrete class.
                let recv_qualified = receiver
                    .expr_type
                    .as_ref()
                    .map(|t| self.type_is_protocol_qualified(t))
                    .or_else(|| match &receiver.data {
                        AstExprData::VarRef { name, .. } => self
                            .lookup_scope_var_type(name)
                            .map(|t| self.type_is_protocol_qualified(&t)),
                        _ => None,
                    })
                    .unwrap_or(false);
                // Static dispatch safety: a statically-typed receiver whose
                // class chain does NOT declare the selector would dispatch
                // through a NULL vtable slot — a segfault at runtime (ObjC
                // rejects this at compile time: "no visible @interface").
                // ERROR on user source: receiver resolution is reliable now
                // that method parameters live in a per-method scope frame
                // (the old cross-method leak made the first user of a
                // parameter name win everywhere, which is why this used to
                // be a warning). Foundation sources stay silent: reports
                // from that path were pure noise from our own inlining
                // quirks. `id` receivers never reach here (recv_class None).
                // A send with an EMPTY selector: `[recv]`, or a `[` the parser
                // never closed — recovery then builds a selector-less send.
                // There is no name to look up, so the vtable wording below
                // would send readers after the wrong cause. Probe: dropping the
                // closing `]` from `[(await [api box:2]) value]);` printed
                // `no visible method '' … vtable slot` next to the parser's
                // `expected ']'` — the vtable sentence named a cause that does
                // not exist. Report the shape itself instead; a parser sibling
                // diagnostic stays the real error in the recovery case.
                if selector.is_empty() {
                    if !self.is_foundation_source(e.line) {
                        self.check_error_over(
                            e.line,
                            e.col,
                            e.end_line,
                            e.end_col,
                            "message send has no selector — write '[receiver selector]'",
                        );
                    }
                } else if let Some(ref cn) = recv_class {
                    if !*is_class_method {
                        if let Some(false) = self.class_declares_selector(cn, selector) {
                            // Two exemptions only: Foundation sources (their own
                            // inlining quirks are not user errors) and selectors
                            // that never dispatch through the receiver's vtable
                            // slot (`respondsToSelector:` plus the synthesized root
                            // methods). A selector declared on SOME OTHER class in
                            // this TU used to be exempt too, on the theory that the
                            // uniform vtable has a slot for the name — it does, but
                            // the receiver's own class initializes it to NULL, so
                            // the send segfaulted at runtime (probe: `Mute *m;
                            // [m speak]` with `speak` declared on Talker only).
                            // ObjC rejects the same shape at compile time.
                            // Two shape-based escapes remain besides Foundation:
                            // a subclass that declares the selector makes the
                            // send downcast-safe (see
                            // `a_subclass_declares_selector`), and `[obj ivar]`
                            // is C field access, not a send (see
                            // `selector_is_known_ivar`).
                            if !self.is_foundation_source(e.line)
                                && !Self::is_vtable_exempt_selector(selector)
                                && !self.selector_is_known_ivar(selector)
                                && !self.a_subclass_declares_selector(cn, selector, recv_qualified)
                            {
                                self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                                    "no visible method '{}' on receiver type '{} *' — static dispatch would hit a NULL vtable slot; declare it on '{}' (or a superclass) or type the receiver as 'id'",
                                    selector, cn, cn));
                            }
                        }
                    }
                } else if !*is_class_method {
                    // No static class to walk: `id` / `instancetype` / a
                    // protocol-qualified receiver / an unresolved chain. The only
                    // thing provable here is the absolute absence of a
                    // declaration in this unit, which leaves codegen with no
                    // vtable member to name at all — it emitted `o->shrink` and
                    // clang rejected it with "no member named 'shrink' in 'struct
                    // NPObject'". Report that as a Tuzo diagnostic instead of
                    // letting it surface as broken generated C.
                    if !self.is_foundation_source(e.line)
                        && !Self::is_vtable_exempt_selector(selector)
                        && !self.selector_is_known_ivar(selector)
                        && !self.selector_declared_anywhere(selector)
                    {
                        self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                            "no visible method '{}' — no class or protocol in this translation unit declares it, so there is no vtable slot to dispatch through; declare it in a shared header",
                            selector));
                    }
                }
                let param_types = recv_class
                    .as_deref()
                    .and_then(|cn| self.method_params_for_receiver(cn, selector))
                    .or_else(|| self.method_params.get(selector).cloned())
                    .unwrap_or_default();
                for a in args.iter_mut() {
                    self.check_expr(a);
                }
                if let Some((fixed_count, tail_type)) = self
                    .receiver_static_class(receiver, *is_class_method)
                    .and_then(|class| {
                        self.method_tail_for_receiver(&class, selector, *is_class_method)
                    })
                    .cloned()
                {
                    self.check_typed_tail_arguments(&tail_type, args.iter().skip(fixed_count));
                }
                for (i, a) in args.iter().enumerate() {
                    if let Some(Some(ref pt)) = param_types.get(i) {
                        if Self::is_object_type(pt) && matches!(a.data, AstExprData::String(_)) {
                            self.check_warning_over(a.line, a.col, a.end_line, a.end_col,
                                "argument as a bare C string is not an object; use @\"...\" for an NPString");
                        }
                        // Reverse direction: an @"..." object literal passed where a
                        // plain C string (`const char *`/`char *`) is expected reads
                        // the NPString object header as character data — silent
                        // garbage at runtime (probe: stringWithUTF8String:@"bad").
                        // Enforced only when every declaration of this selector
                        // agrees on the char* param (method_kinds discipline) —
                        // mixed declarations stay silent.
                        if self.selector_param_all_cstr(selector, i) {
                            self.check_atstring_to_cstr(pt, a);
                        }
                        self.check_nullability_transfer(pt, a);
                        // C23 6.3.2.3p2 for message sends. Clang 21:
                        //   sending 'nullptr_t' to parameter of incompatible type 'int'
                        if a.expr_type.as_deref().is_some_and(|t| t.is_nullptr_t)
                            && Self::nullptr_incompatible_with(pt)
                        {
                            self.check_error_over(
                                a.line,
                                a.col,
                                a.end_line,
                                a.end_col,
                                &format!(
                                    "sending 'nullptr_t' to parameter of incompatible type '{}'",
                                    Self::type_display(pt)
                                ),
                            );
                        }
                    }
                }
                // Specialized generic container: the receiver's type carries
                // type_args (e.g. `NPMutableArray<NPString *>`). The write-side
                // selectors take the ELEMENT type T — a provably scalar arg
                // (int/float/char literal) is a type error the erased spelling
                // would silently pass through.
                let elem_check: Option<AstType> = receiver
                    .expr_type
                    .as_ref()
                    .map(|t| (**t).clone())
                    .or_else(|| match &receiver.data {
                        AstExprData::VarRef { name, .. } => self.lookup_scope_var_type(name),
                        _ => None,
                    })
                    .and_then(|t| {
                        if t.type_args.is_empty() {
                            None
                        } else {
                            t.type_args.first().cloned()
                        }
                    });
                if let Some(elem) = elem_check {
                    let elem_is_obj = elem.is_pointer || matches!(elem.prim, TypePrim::Id);
                    if elem_is_obj {
                        let write_sels =
                            ["addObject:", "insertObject:atIndex:", "setObject:atIndex:"];
                        let first_arg_idx = if selector == "insertObject:atIndex:"
                            || selector == "setObject:atIndex:"
                        {
                            0
                        } else {
                            usize::MAX
                        };
                        if write_sels.contains(&selector.as_str()) {
                            let idx = if first_arg_idx == usize::MAX {
                                0
                            } else {
                                first_arg_idx
                            };
                            // Provably-not-T args: scalar literals AND boxed
                            // number literals (`@42` desugars to
                            // `[NPNumber numberWithInt:]` before the checker
                            // sees it, so it is a MsgSend — classify it here).
                            let scalar = args.get(idx).map(|a| match &a.data {
                                AstExprData::Int(_) | AstExprData::Float(_) | AstExprData::FloatRaw(_)
                                | AstExprData::Bool(_) | AstExprData::Char(_) | AstExprData::String(_) => true,
                                AstExprData::MsgSend { receiver, selector: sel, .. } => {
                                    matches!(&receiver.data, AstExprData::VarRef { name, .. } if name == "NPNumber")
                                        && (sel.starts_with("numberWithInt")
                                            || sel.starts_with("numberWithDouble")
                                            || sel.starts_with("numberWithLongLong")
                                            || sel.starts_with("numberWithBool"))
                                }
                                _ => false,
                            }).unwrap_or(false);
                            if scalar {
                                let elem_str = elem.name.clone().unwrap_or_else(|| "object".into());
                                self.check_error_over(args[idx].line, args[idx].col,
                                    args[idx].end_line, args[idx].end_col, &format!(
                                    "inserting a scalar into a typed container — its element type is '{}'; use an object of that type",
                                    elem_str));
                            }
                        }
                    }
                }
                // Generic signature substitution: a specialized receiver
                // (`NPArray<NPString *> *`) carries type_args on its static
                // type. Substitute them into the method signature at Param (T)
                // positions, then check each argument and the result type.
                // Bare spellings (`NPArray *`) have no type_args — full
                // erasure, zero migration.
                let recv_ty: Option<AstType> = match &receiver.data {
                    AstExprData::VarRef { name, .. } => {
                        // A local/param variable's declared type wins (same
                        // type the VarRef arm resolved). A class-name receiver
                        // is NOT in scope: parse `Base<Arg, ...>` from the name
                        // so a CLASS-method send on a specialized class name
                        // substitutes type_args into the signature exactly like
                        // an instance receiver does. Without this, a declared
                        // `+ (T)fetch` return stays raw `T` — object-kind
                        // returns erase to `id` (the ROADMAP generic
                        // class-method return gap; probe:
                        // tests/probe_generic_classmethod_ret.tuzo).
                        self.lookup_scope_var_type(name)
                            .or_else(|| {
                                receiver
                                    .expr_type
                                    .as_ref()
                                    .filter(|t| !t.type_args.is_empty())
                                    .map(|t| (**t).clone())
                            })
                            .or_else(|| Self::parse_generic_receiver_name(name))
                            .or_else(|| receiver.expr_type.as_ref().map(|t| (**t).clone()))
                    }
                    _ => receiver.expr_type.as_ref().map(|t| (**t).clone()),
                };
                let recv_args: Vec<AstType> = recv_ty
                    .as_ref()
                    .map(|t| t.type_args.clone())
                    .unwrap_or_default();
                // The class's declared type_params in order (`Pair<A, B>` →
                // ["A", "B"]). Param nodes carry their parameter name (the
                // parser keeps it), so multi-param generics match by name;
                // single-param classes fall back to args[0] when the table
                // is unavailable.
                let recv_class: Option<String> = recv_ty
                    .as_ref()
                    .and_then(|t| t.name.clone())
                    .map(|n| n.split('<').next().unwrap_or(&n).to_string());
                let param_names: Vec<String> = recv_class
                    .clone()
                    .and_then(|cn| {
                        let st = self.symtab.as_ref()?;
                        st.find_class(&cn).map(|c| match &c.data {
                            SymbolData::Class { type_params, .. } => type_params.clone(),
                            _ => Vec::new(),
                        })
                    })
                    .unwrap_or_default();
                let param_types_sub: Vec<Option<AstType>> = if recv_args.is_empty() {
                    param_types.clone()
                } else {
                    param_types
                        .iter()
                        .map(|pt| {
                            pt.as_ref()
                                .map(|t| Self::substitute_type_args(t, &recv_args, &param_names))
                        })
                        .collect()
                };
                // Only check when the signature actually has T (Param) slots:
                // `method_params` is keyed by selector globally, so a shared
                // selector may resolve to a non-generic class's signature
                // (e.g. `stringWithFormat:`) — type_args must not apply there.
                let sig_has_param = param_types.iter().any(|pt| {
                    pt.as_ref()
                        .map(|t| Self::type_has_param(t))
                        .unwrap_or(false)
                });
                // Gate on recv_args: inside a generic class's own method
                // bodies `self` carries no type_args, so the raw `T` in the
                // signature must not be compared against arguments there.
                if !recv_args.is_empty() && sig_has_param {
                    for (i, a) in args.iter().enumerate() {
                        if let (Some(Some(ref pt)), Some(at)) =
                            (param_types_sub.get(i), a.expr_type.as_ref())
                        {
                            if !self.arg_type_ok(pt, at) {
                                self.check_error_over(a.line, a.col, a.end_line, a.end_col, &format!(
                                    "argument of type '{}' does not match the container's declared element type '{}'",
                                    Self::type_display(at), Self::type_display(pt)));
                            }
                        }
                    }
                }
                // `%@` family: the format literal's %@ slots must receive objects.
                if Self::FORMAT_MSGSENDS.contains(&selector.as_str()) {
                    if let Some(AstExprData::AtString(fmt)) = args.first().map(|a| &a.data) {
                        self.check_format_args(fmt, &args[1..], e.line, e.col, selector, false);
                    }
                }
                // ARC mode: forbid manual retain/release/dealloc/autorelease
                // unless inside @noarc { } or implementing the runtime method itself.
                if !self.no_arc && !self.in_noarc {
                    let sel = selector.trim_end_matches(':');
                    if sel == "retain"
                        || sel == "release"
                        || sel == "autorelease"
                        || sel == "dealloc"
                    {
                        let impl_ok = self
                            .current_method
                            .as_deref()
                            .map(|m| m.trim_end_matches(':') == sel)
                            .unwrap_or(false);
                        if !impl_ok {
                            self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                                "explicit '{}' not allowed in ARC mode; wrap in @noarc {{ }} to manage manually", sel));
                        }
                    }
                }
                if !*is_class_method && selector == "respondsToSelector:" && args.len() == 1 {
                    return Some(AstType::new(TypePrim::Bool));
                }
                // `instancetype` means "the receiver's own class" (ObjC): when
                // the receiver's class is statically known, resolve the
                // returned type to that class pointer. An erased receiver
                // keeps `id` — the model's wildcard, never a guess at the
                // dynamic class. Without this, `[[Foo alloc] init…]` typed as
                // `id` and a deduced `autotype` variable lost typed dispatch.
                let instancetype_ty: Option<AstType> = recv_ty
                    .as_ref()
                    .filter(|t| t.prim == TypePrim::Named && t.is_pointer)
                    .cloned()
                    .or_else(|| {
                        recv_class
                            .clone()
                            .or_else(|| self.receiver_static_class(receiver, *is_class_method))
                            .map(|cn| {
                                let mut t = AstType::new(TypePrim::Named);
                                t.name = Some(cn.clone());
                                t.class_ref = Some(cn);
                                t.is_pointer = true;
                                t
                            })
                    });
                // Result type: substitute type_args into the declared return
                // type so `NPString *s = [m objectAtIndex:0]` sees `NPString *`
                // instead of erased `id`. Bare receivers fall back to the
                // declared return type (`count` → `size_t`) when known —
                // strictly more precise than the old blanket `id`.
                let result_ty = if recv_args.is_empty() {
                    // NPNumber factory family: unambiguous known returns (no
                    // subclass, no cross-class selector collision). Whitelisted
                    // so `@42` / `@(expr)` infer as `NPNumber *` — required for
                    // array-literal element inference (`@[ @1, @2 ]`).
                    const NPNUMBER_FACTORIES: [&str; 5] = [
                        "numberWithInt:",
                        "numberWithLongLong:",
                        "numberWithDouble:",
                        "numberWithBool:",
                        "numberWithChar:",
                    ];
                    if NPNUMBER_FACTORIES.contains(&selector.as_str()) {
                        let mut t = AstType::new(TypePrim::Named);
                        t.name = Some("NPNumber".to_string());
                        t.class_ref = Some("NPNumber".to_string());
                        t.is_pointer = true;
                        return Some(t);
                    }
                    let declared_return = recv_kind_class.as_deref().and_then(|class| {
                        self.method_return_for_receiver(class, selector, *is_class_method)
                    });
                    if let Some(rt) = declared_return.filter(|rt| !Self::type_has_param(rt)) {
                        return Some(if rt.prim == TypePrim::Instancetype {
                            instancetype_ty.unwrap_or_else(|| AstType::new(TypePrim::Id))
                        } else {
                            rt.clone()
                        });
                    }
                    self.method_returns
                        .get(selector)
                        .and_then(|rt| rt.as_ref())
                        .map(|rt| {
                            if rt.prim == TypePrim::Instancetype {
                                return instancetype_ty
                                    .clone()
                                    .unwrap_or_else(|| AstType::new(TypePrim::Id));
                            }
                            // `method_returns` is keyed by selector globally, so a
                            // shared selector resolves to whichever class declared
                            // it last (`-init` in NPMutableDictionary poisons every
                            // `[x init]`). Object-kind returns therefore stay `id`
                            // for bare receivers — only non-object returns
                            // (count → size_t, UTF8String → const char *) keep
                            // their declared precision. A pointer is NOT a reason
                            // to fold: `const char *` folded to `id` made the
                            // format check read `printf("%s", [s UTF8String])` as
                            // "an object where a C string belongs" — clang knows
                            // the pointee and stays silent.
                            let objectish = match rt.prim {
                                TypePrim::Id
                                | TypePrim::Instancetype
                                | TypePrim::Class
                                | TypePrim::Param => true,
                                // A named POINTER is a class pointer: the
                                // shared-selector risk applies. Everything else
                                // named is C data — `BOOL` / `NSUInteger` are
                                // typedefs the checker cannot widen back to a
                                // scalar, so folding them to `id` claimed
                                // "object" for `%d [sp respondsToSelector:]`
                                // and `%zu [arr count]` (clang resolves the
                                // typedef and stays silent). Keeping them
                                // unresolved is the conservative answer.
                                TypePrim::Named => rt.is_pointer && !rt.is_struct,
                                _ => false,
                            };
                            if objectish {
                                AstType::new(TypePrim::Id)
                            } else {
                                rt.clone()
                            }
                        })
                        .unwrap_or_else(|| AstType::new(TypePrim::Id))
                } else {
                    // copy/mutableCopy: the result is the receiver's own
                    // (substituted) element type, not erased `id`. `[m copy]`
                    // on NPMutableArray<NPString *> is NPArray-shaped with
                    // element NPString * — without this rule the result
                    // carries no type info and `int bad = [m copy]` slips
                    // through the scalar checks. Bare receivers (no
                    // type_args) keep the old `id` — zero migration.
                    if selector == "copy" || selector == "mutableCopy" {
                        if let Some(rt) = recv_ty.clone() {
                            return Some(rt);
                        }
                    }
                    recv_kind_class
                        .as_deref()
                        .or(recv_class.as_deref())
                        .and_then(|class| {
                            self.method_return_for_receiver(class, selector, *is_class_method)
                        })
                        .map(|rt| {
                            let sub = Self::substitute_type_args(rt, &recv_args, &param_names);
                            if sub.prim == TypePrim::Instancetype {
                                return instancetype_ty
                                    .clone()
                                    .unwrap_or_else(|| AstType::new(TypePrim::Id));
                            }
                            sub
                        })
                        .unwrap_or_else(|| AstType::new(TypePrim::Id))
                };
                Some(result_ty)
            }
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                self.referenced_names.insert(name.clone());
                // A callee spelled as a plain name may be a function POINTER
                // variable (`fp(1)`), and calling it reads its value — without
                // this, such a local was reported as `unused variable` (clang
                // keeps silent). Harmless for real functions: no frame holds
                // their name.
                self.mark_local_read(name);
                if callee.is_none() && self.lookup_scope_var_binding(name).is_none() {
                    self.check_deprecated_function(name, e.line, e.col, e.end_line, e.end_col);
                }
                // SemaExpr.cpp (BuildResolvedCallExpr) uses the callee's function type for the result.
                let callee_type = callee
                    .as_deref_mut()
                    .and_then(|callee| self.check_value_expr(callee));
                if name == "NPLog" {
                    match args.first().map(|a| &a.data) {
                        Some(AstExprData::AtString(fmt)) => {
                            self.check_format_args(fmt, &args[1..], e.line, e.col, "NPLog", false);
                        }
                        Some(_) => {
                            self.check_warning_over(
                                args[0].line,
                                args[0].col,
                                args[0].end_line,
                                args[0].end_col,
                                "NPLog first argument should be an NPString literal (@\"...\")",
                            );
                        }
                        None => {}
                    }
                }
                // The stdio format family is checked in the front end too, so
                // LSP users receive the same useful diagnostics before linking.
                if self.included_c_headers.iter().any(|h| h == "stdio.h") {
                    let (format_index, first_arg, scanf) = match name.as_str() {
                        "printf" => (0, 1, false),
                        "fprintf" | "sprintf" => (1, 2, false),
                        "snprintf" => (2, 3, false),
                        "scanf" => (0, 1, true),
                        "fscanf" | "sscanf" => (1, 2, true),
                        _ => (usize::MAX, 0, false),
                    };
                    if format_index != usize::MAX {
                        if let Some(AstExpr {
                            data: AstExprData::String(fmt),
                            ..
                        }) = args.get(format_index)
                        {
                            self.check_format_args(
                                fmt,
                                &args[first_arg..],
                                e.line,
                                e.col,
                                name,
                                scanf,
                            );
                        }
                    }
                }
                if name == "__builtin_offsetof" && callee.is_none() {
                    if let [AstExpr {
                        data: AstExprData::TypeLiteral(ty),
                        ..
                    }, member] = args.as_mut_slice()
                    {
                        if let Some(operand) = ty.typeof_expr.as_mut() {
                            self.check_value_expr(operand);
                        }
                        let mut designator = member;
                        loop {
                            match &mut designator.data {
                                AstExprData::PropRef {
                                    obj,
                                    is_arrow: false,
                                    ..
                                } => designator = obj,
                                AstExprData::Subscript { object, key } => {
                                    self.check_value_expr(key);
                                    designator = object;
                                }
                                AstExprData::VarRef { .. } => break,
                                _ => {
                                    self.check_error(
                                        e.line,
                                        e.col,
                                        "`__builtin_offsetof` requires a member designator",
                                    );
                                    break;
                                }
                            }
                        }
                    } else {
                        self.check_error(
                            e.line,
                            e.col,
                            "`__builtin_offsetof` requires a type name and a member designator",
                        );
                    }
                    let mut ty = AstType::new(TypePrim::Long);
                    ty.is_unsigned = true;
                    return Some(ty);
                }
                // General: warn about bare C-string literals passed to object-typed params.
                let param_types = self.function_params.get(name).cloned().unwrap_or_default();
                for a in args.iter_mut() {
                    if name == "__builtin_types_compatible_p" && callee.is_none() {
                        if let AstExprData::TypeLiteral(ty) = &mut a.data {
                            if let Some(operand) = ty.typeof_expr.as_mut() {
                                self.check_value_expr(operand);
                            }
                        }
                    }
                    self.check_value_expr(a);
                }
                if callee.is_none() && self.lookup_scope_var_type(name).is_none() {
                    match name.as_str() {
                        "__builtin_expect" => return Some(AstType::new(TypePrim::Long)),
                        "__builtin_types_compatible_p" | "__builtin_clzll" => {
                            return Some(AstType::new(TypePrim::Int));
                        }
                        "__builtin_unreachable" => return Some(AstType::new(TypePrim::Void)),
                        _ => {}
                    }
                }
                // `%?` needs the argument types, so this runs after the loop
                // above stamped them.
                let tuzo_io = matches!(name.as_str(), "NPPrintf" | "NPPrintln" | "NPScanf");
                if matches!(name.as_str(), "NPPrintf" | "NPScanf") {
                    self.check_tuzo_io_call(name, args, e.line, e.col);
                }
                // `_Block_copy`/`_Block_release` take a block and nothing else,
                // but their ABI prototype (`const void *`) cannot say so — see
                // BLOCK_RUNTIME_FNS. Runs after the args are checked so their
                // types are recorded.
                if Self::BLOCK_RUNTIME_FNS.contains(&name.as_str()) {
                    if let Some(a) = args.first() {
                        if self.block_operand_is_provably_not_a_block(a) {
                            let msg = format!(
                                "argument to '{}' is not a block; only a block literal or \
                                 block-typed value can be passed — a non-block pointer is read \
                                 as a block header and dereferenced",
                                name
                            );
                            self.check_error_over(a.line, a.col, a.end_line, a.end_col, &msg);
                        }
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    // check_tuzo_io_call checks the builtin's format argument.
                    if tuzo_io && i == 0 {
                        continue;
                    }
                    if let Some(Some(ref pt)) = param_types.get(i) {
                        if Self::is_object_type(pt) && matches!(a.data, AstExprData::String(_)) {
                            self.check_warning_over(a.line, a.col, a.end_line, a.end_col,
                                "argument as a bare C string is not an object; use @\"...\" for an NPString");
                        }
                        // Same check as the MsgSend arm: @"..." object into a
                        // `char *` param is a silent-garbage bug.
                        self.check_atstring_to_cstr(pt, a);
                        // Nil-safe runtime primitives: their C contract is
                        // `if (!obj) return;`/`return NULL;` (runtime.c), so a
                        // possibly-nil argument is not a bug — it is the
                        // documented way to call them. A `nonnull` declaration
                        // of one is a lie the checker refuses to enforce;
                        // otherwise every ARC-injected scope-end
                        // `tuzo_release` of a nullable local (or a manual
                        // release-before-nil idiom) would read as a
                        // nullable→nonnull violation. Covers both the ARC
                        // injection and hand-written calls.
                        if !Self::NIL_SAFE_RUNTIME_FNS.contains(&name.as_str()) {
                            self.check_nullability_transfer(pt, a);
                        }
                    }
                }
                // Block invocation: `sink(s)`. A block invocation is a plain
                // FuncCall in the AST (the elaborator lowers `Call` to
                // `FuncCall`), and `function_params` holds nothing for it — the
                // signature lives in the *variable's* block type. So read the
                // callee's declared type from scope and check its `block_params`.
                //
                // A typedef'd block (`typedef void (^Sink)(nonnull NPString *);`
                // — the form Foundation and essentially all real code uses) has
                // to go through `typedef_blocks` first: the variable's declared
                // type is just the alias name, with no `is_block` or params on
                // it, so without this lookup every typedef'd block silently
                // skipped the check.
                let named_type = self.lookup_scope_var_type(name);
                let mut block_type = named_type;
                if let Some(bt) = &mut block_type {
                    if !bt.is_block {
                        if let Some(alias) = bt.name.clone() {
                            if let Some(real) = self.typedef_blocks.get(&alias) {
                                *bt = real.clone();
                            }
                        }
                    }
                }
                if block_type.as_ref().is_some_and(|ty| ty.is_block) {
                    let bt = block_type.as_ref().unwrap();
                    self.check_block_call(bt, args, e.line, e.col);
                    return bt.subtype.as_deref().cloned();
                }
                if let Some(ty) = callee_type.as_ref().filter(|ty| ty.is_block) {
                    self.check_block_call(ty, args, e.line, e.col);
                    return ty.subtype.as_deref().cloned();
                }
                if let Some(ty) = callee_type
                    .as_ref()
                    .or(block_type.as_ref())
                    .and_then(|ty| self.callable_type(ty))
                {
                    return ty.subtype.as_deref().cloned();
                }
                if callee.is_none() && block_type.is_none() {
                    if let Some(Some(return_type)) = self.function_returns.get(name) {
                        return Some(return_type.clone());
                    }
                }
                Some(AstType::new(TypePrim::Int))
            }
            AstExprData::Binary { op, left, right } => {
                if *op >= 100 {
                    self.check_expr(left);
                    self.check_const_subobject_write(left, false);
                } else {
                    self.check_value_expr(left);
                }
                self.check_value_expr(right);
                if self.llvm_pointer_equality && matches!(*op, 12 | 13) {
                    self.check_pointer_equality(left, right, *op);
                }
                let real_float = |ty: Option<&AstType>| {
                    let ty = ty?;
                    let bound = self.bind_local_typedef(ty);
                    let resolved = self.qualifier_conversion_type(bound.as_ref().unwrap_or(ty));
                    if resolved.is_pointer || resolved.is_array || resolved.is_complex {
                        return None;
                    }
                    match resolved.prim {
                        TypePrim::Double => Some((resolved.is_long_double, true)),
                        TypePrim::Float => Some((false, false)),
                        _ => None,
                    }
                };
                let float_rank = real_float(left.expr_type.as_deref())
                    .max(real_float(right.expr_type.as_deref()));
                if let Some((long_double, double)) = float_rank {
                    if matches!(*op, 1 | 2 | 4 | 5) {
                        // Clang SemaExpr.cpp, handleFloatConversion: keep the highest floating rank.
                        let mut ty = AstType::new(if double {
                            TypePrim::Double
                        } else {
                            TypePrim::Float
                        });
                        ty.is_long_double = long_double;
                        Some(ty)
                    } else {
                        Some(AstType::new(TypePrim::Double))
                    }
                } else {
                    let left_type = left.expr_type.as_deref();
                    let right_type = right.expr_type.as_deref();
                    match (left_type, right_type) {
                        (Some(left), Some(right))
                            if left.prim == right.prim
                                && left.name == right.name
                                && !left.is_pointer
                                && !right.is_pointer =>
                        {
                            Some(left.clone())
                        }
                        _ => Some(AstType::new(TypePrim::Int)),
                    }
                }
            }
            AstExprData::Unary { op, operand, .. } => {
                // C 6.5.3.2p1: the operand of unary `&` cannot be an object
                // declared with the register storage class. The diagnostic is
                // anchored on the `&` expression, as Clang anchors OpLoc.
                let before = self.diagnostics.len();
                let t = if matches!(*op, 3 | 5..=8) {
                    self.check_value_expr(operand)
                } else {
                    self.check_expr(operand)
                };
                if matches!(*op, 1 | 2) {
                    self.check_const_subobject_write(operand, false);
                }
                if *op == 4
                    && self.addr_operand_is_register(operand)
                    && !self.diagnostics[before..]
                        .iter()
                        .any(|d| d.message == "address of register variable requested")
                {
                    self.check_error_over(
                        e.line,
                        e.col,
                        e.end_line,
                        e.end_col,
                        "address of register variable requested",
                    );
                }
                t.map(|ty| match *op {
                    // Clang clang/lib/Sema/SemaExpr.cpp, CheckIndirectionOperand: use the pointee type.
                    3 if (ty.is_pointer || ty.is_array) && !ty.is_fn_ptr => {
                        if let Some(pointee) = ty.subtype {
                            *pointee
                        } else {
                            ty
                        }
                    }
                    4 if !ty.is_block
                        && !ty.is_fn_ptr
                        && !ty.is_function_type
                        && !matches!(ty.prim, TypePrim::Id | TypePrim::Class | TypePrim::Sel) =>
                    {
                        let mut pointer = AstType::new(ty.prim);
                        pointer.is_pointer = true;
                        pointer.subtype = Some(Box::new(ty));
                        pointer
                    }
                    _ => ty,
                })
            }
            AstExprData::Assign { value, .. } => {
                if self.in_clone_eval != 0 {
                    let mut tail = value.as_ref();
                    loop {
                        match &tail.data {
                            AstExprData::Paren(inner) => tail = inner,
                            AstExprData::Comma(items) => tail = items.last()?,
                            AstExprData::TaskObserve { .. } => return self.check_value_expr(value),
                            _ => break,
                        }
                    }
                }
                // Target/value checking happens after `check_expr_inner`
                // (the assignment-family hook evaluates clones of both for
                // their static types); doing it here as well made every
                // target diagnostic record twice.
                None
            }
            AstExprData::Cast { target_type, .. } => {
                self.note_type_use(target_type);
                self.check_typeof_operands(target_type);
                Some(target_type.clone())
            }
            AstExprData::Subscript { object, key, .. } => {
                let object_type = self.check_expr(&mut *object);
                let key_type = self.check_expr(&mut *key);
                if object_type
                    .as_ref()
                    .is_some_and(|ty| ty.is_array || ty.is_pointer)
                {
                    self.check_register_array_decay(object);
                } else {
                    self.check_register_array_decay(key);
                }
                let base_type = match object_type {
                    Some(ty) if ty.is_array || ty.is_pointer => Some(ty),
                    other => key_type.filter(|ty| ty.is_array || ty.is_pointer).or(other),
                };
                base_type.and_then(|mut ty| {
                    if ty.is_array || ty.is_pointer {
                        ty.is_array = false;
                        ty.array_size = 0;
                        ty.array_size_name = None;
                        ty.is_pointer = false;
                        Some(match ty.subtype.take() {
                            Some(subtype) => *subtype,
                            None => ty,
                        })
                    } else {
                        Some(AstType::new(TypePrim::Int))
                    }
                })
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.check_value_expr(cond);
                let rhs = self.check_value_expr(else_);
                let lhs = self.check_value_expr(then);
                // Keep the existing fallback for branches whose types are not proven compatible.
                lhs.as_ref()
                    .zip(rhs.as_ref())
                    .and_then(|(lhs, rhs)| {
                        if Self::is_null_pointer_constant(then) || Self::is_nullptr_operand(then) {
                            self.conditional_pointer_type(rhs, rhs)
                        } else if Self::is_null_pointer_constant(else_)
                            || Self::is_nullptr_operand(else_)
                        {
                            self.conditional_pointer_type(lhs, lhs)
                        } else {
                            self.conditional_pointer_type(lhs, rhs)
                        }
                    })
                    .or(lhs)
            }
            AstExprData::Comma(exprs) => {
                let (last, rest) = exprs.split_last_mut()?;
                for expr in rest {
                    self.check_value_expr(expr);
                    self.check_discarded_nodiscard(expr);
                }
                self.check_value_expr(last)
            }
            AstExprData::Paren(inner) => self.check_expr(inner),
            AstExprData::IvarRef { obj, ivar, cls } => {
                let readonly = self
                    .check_expr(&mut *obj)
                    .as_ref()
                    .is_some_and(|ty| self.readonly_object_receiver(ty));
                // Instance variables cannot be used in class methods (`+`): `self`
                // there is the class object (NPClass *), not an instance. Mirrors
                // ObjC's "instance variable '_x' accessed in class method".
                // EXCEPT when `self` is shadowed by a local variable/parameter —
                // e.g. the factory pattern `+ (W *)withTitle:... { W *self =
                // [[W alloc] init]; self->_handle = ...; }` where the ivar
                // access goes through the local instance pointer, not the class.
                let self_shadowed = matches!(&obj.data, AstExprData::VarRef { name, .. } if name == "self")
                    && self.shadowed_locals.iter().any(|n| n == "self");
                if self.current_method_is_class
                    && !self_shadowed
                    && matches!(&obj.data, AstExprData::VarRef { name, .. } if name == "self")
                {
                    let ivn = ivar.clone().unwrap_or_else(|| "?".to_string());
                    self.check_error_over(e.line, e.col, e.end_line, e.end_col, &format!(
                        "instance variable '{}' accessed in class method (self is the class, not an instance)", ivn));
                }
                if let Some(ivar_name) = ivar.as_deref() {
                    if let Some(class) = cls.as_deref() {
                        self.check_ivar_access(class, ivar_name, (e.line, e.col, e.end_line, e.end_col));
                    }
                    let mut ty = cls
                        .as_ref()
                        .and_then(|name| {
                            self.ivar_types.get(&(name.clone(), ivar_name.to_string()))
                        })
                        .or_else(|| self.unique_ivar_types.get(ivar_name))
                        .cloned()
                        .unwrap_or_else(|| AstType::new(TypePrim::Int));
                    if readonly {
                        let mut field = &mut ty;
                        while field.is_array && field.subtype.is_some() {
                            field = field.subtype.as_deref_mut().unwrap();
                        }
                        field.is_const = true;
                    }
                    return Some(ty);
                }
                Some(AstType::new(TypePrim::Int))
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                prop,
                ..
            } => {
                let object_type = self.check_expr(&mut *obj);
                if prop.is_some() {
                    return Some(AstType::new(TypePrim::Int));
                }
                if let Some(class) = self.receiver_static_class(obj, false) {
                    self.check_ivar_access(&class, name, (e.line, e.col, e.end_line, e.end_col));
                }
                // SemaExprMember.cpp (BuildFieldReferenceExpr) derives the type from the field declaration.
                let field_type = object_type.as_ref().and_then(|ty| {
                    let aggregate = if *is_arrow {
                        ty.subtype.as_deref()?
                    } else {
                        ty
                    };
                    let aggregate = self.qualifier_conversion_type(aggregate);
                    let mut field = self
                        .qualifier_conversion_type(&self.aggregate_field_type(&aggregate, name)?);
                    let mut element = &mut field;
                    while element.is_array {
                        let Some(subtype) = &mut element.subtype else {
                            break;
                        };
                        element = subtype;
                    }
                    element.is_const |= aggregate.is_const;
                    element.is_volatile |= aggregate.is_volatile;
                    element.is_restrict |= aggregate.is_restrict;
                    Some(field)
                });
                field_type.or_else(|| Some(AstType::new(TypePrim::Int)))
            }
            AstExprData::Selector(_) => Some(AstType::new(TypePrim::Sel)),
            AstExprData::ArrayLit(items) => {
                // Elements must be visited: they need `expr_type` for codegen,
                // and the type-directed rewrites (`@(expr)` boxing, object
                // subscripts) only fire from `check_expr`. Skipping them left
                // `@[ @(i + 1) ]` emitting a bare `(i + 1)` int in an object
                // array literal — type-correct tuzo, garbage at runtime.
                for item in items.iter_mut() {
                    self.check_expr(item);
                }
                // Element-type inference (ObjC-style, user-decided): when
                // every element has the same concrete named class type, the
                // literal infers `NPArray<X>` so assignment to a typed
                // container checks. Mixed elements or non-class types fall
                // back to the bare erased `NPArray` — zero change for
                // existing code.
                let mut inferred: Option<AstType> = None;
                let mut all_same = !items.is_empty();
                for item in items.iter() {
                    let Some(et) = item.expr_type.as_deref() else {
                        all_same = false;
                        break;
                    };
                    let is_class = et.prim == TypePrim::Named
                        && et.is_pointer
                        && et.name.is_some()
                        && !et.name.as_deref().unwrap_or("").contains('<');
                    if !is_class {
                        all_same = false;
                        break;
                    }
                    match &inferred {
                        None => inferred = Some(et.clone()),
                        Some(prev) => {
                            if prev.name != et.name {
                                all_same = false;
                                break;
                            }
                        }
                    }
                }
                if all_same {
                    if let Some(elem) = inferred {
                        let mut t = AstType::new(TypePrim::Named);
                        t.name = Some("NPArray".to_string());
                        t.class_ref = Some("NPArray".to_string());
                        t.is_pointer = true;
                        t.type_args = vec![elem];
                        return Some(t);
                    }
                }
                Some(AstType::new(TypePrim::Id))
            }
            AstExprData::InitList(items) => {
                let mut first_type = Some(AstType::new(TypePrim::Int));
                for (index, item) in items.iter_mut().enumerate() {
                    let ty = self.check_value_expr(item);
                    let value = match &item.data {
                        AstExprData::DesignatedInit { expr, .. } => expr.as_ref(),
                        _ => item,
                    };
                    if !matches!(value.data, AstExprData::InitList(_))
                        && ty.as_ref().is_some_and(|ty| self.is_task_outcome_type(ty))
                    {
                        self.check_error_over(
                            value.line,
                            value.col,
                            value.end_line,
                            value.end_col,
                            "NPTaskOutcome cannot be used as an initializer list element",
                        );
                    }
                    if index == 0 {
                        first_type = ty;
                    }
                }
                first_type
            }
            AstExprData::DesignatedInit { designators, expr } => {
                for designator in designators {
                    if let AstDesignator::Index(index) = designator {
                        self.check_value_expr(index);
                    }
                }
                self.check_value_expr(expr)
            }
            AstExprData::DictLit { keys, values } => {
                // Same reasoning as ArrayLit above: the entries must be visited
                // so nested `@(expr)` boxing and object subscripts fire, and so
                // a bare scalar entry is caught here rather than leaked into
                // the generated C as a non-object argument to
                // `tuzo_dictionary_create` (which would compile and then
                // misbehave at runtime). ObjC rejects these too: "collection
                // element of type 'int' is not an Objective-C object".
                for entry in keys.iter_mut().chain(values.iter_mut()) {
                    if let Some(t) = self.check_expr(entry) {
                        if !Self::is_object_type(&t) {
                            let tstr = Self::type_display(&t);
                            self.check_error_over(entry.line, entry.col, entry.end_line, entry.end_col, &format!(
                                "illegal type '{}' in a dictionary literal — keys and values must be Tuzo objects",
                                tstr));
                        }
                    }
                }
                Some(AstType::new(TypePrim::Id))
            }
            AstExprData::Block {
                params,
                body,
                return_type,
                ..
            } => {
                // Annotate `return e;` expressions inside the block body so
                // codegen can infer the block literal's return type. Minimal
                // walk: only Return expressions are checked (no full statement
                // checking — a full walk would re-check nested decls twice).
                // Block params ARE pushed into scope_vars so `return b;` where
                // `b` is a block param resolves to the param's declared type
                // instead of the unknown-VarRef fallback.
                fn annotate_returns(c: &mut Checker, s: &mut AstStmt) {
                    match &mut s.data {
                        AstStmtData::Return(Some(e)) => {
                            c.check_expr(e);
                            c.check_nullptr_return(e);
                        }
                        AstStmtData::Expr(e) => {
                            if matches!(e.data, AstExprData::Block { .. }) {
                                c.check_expr(e);
                            }
                        }
                        AstStmtData::Compound(stmts) => {
                            for st in stmts {
                                annotate_returns(c, st);
                            }
                        }
                        AstStmtData::If { then, else_, .. } => {
                            annotate_returns(c, then);
                            if let Some(el) = else_ {
                                annotate_returns(c, el);
                            }
                        }
                        AstStmtData::While { body, .. }
                        | AstStmtData::Do { body, .. }
                        | AstStmtData::For { body, .. }
                        | AstStmtData::ForIn { body, .. }
                        | AstStmtData::Synchronized { body, .. }
                        | AstStmtData::NoArc(body)
                        | AstStmtData::Autoreleasepool(body)
                        | AstStmtData::Default(body) => annotate_returns(c, body),
                        AstStmtData::Switch { body, .. } | AstStmtData::Case { body, .. } => {
                            annotate_returns(c, body)
                        }
                        AstStmtData::Try {
                            try_block,
                            catches,
                            finally_block,
                        } => {
                            annotate_returns(c, try_block);
                            for ct in catches {
                                if let AstStmtData::Catch { body, .. } = &mut ct.data {
                                    annotate_returns(c, body);
                                }
                            }
                            if let Some(f) = finally_block {
                                annotate_returns(c, f);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(b) = body {
                    // Bind block params into a fresh scope so `return b;`
                    // resolves the param's declared type (not a fallback).
                    // Block expr params are `Vec<(AstType, String)>`.
                    self.scope_vars.push(Vec::new());
                    let bound: Vec<_> = params
                        .iter()
                        .filter(|(_, n)| !n.is_empty())
                        .map(|(t, n)| (n.clone(), t.clone(), false, None, None))
                        .collect();
                    self.scope_vars.last_mut().unwrap().extend(bound);
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_ref().map(|t| (**t).clone()),
                    );
                    annotate_returns(self, b);
                    self.current_return_type = old_ret;
                    self.scope_vars.pop();
                }
                Some(AstType::new(TypePrim::Id))
            }
            // `({ ... })` statement expression: the body statements are
            // checked in a fresh scope (its declarations are local to the
            // expression); the value is the last expression statement's type.
            AstExprData::StmtExpr(body) => {
                self.scope_vars.push(Vec::new());
                self.aggregate_field_scopes.push(HashMap::new());
                self.local_uses.push(Vec::new());
                self.local_typedefs.push(Vec::new());
                let mut result = Some(AstType::new(TypePrim::Void));
                if let Some((last, preceding)) = body.split_last_mut() {
                    for statement in preceding {
                        self.check_stmt(statement);
                    }
                    if let AstStmtData::Expr(expr) = &mut last.data {
                        result = self.check_value_expr(expr);
                    } else {
                        self.check_stmt(last);
                    }
                }
                self.scope_vars.pop();
                self.aggregate_field_scopes.pop();
                self.finish_local_scope();
                result
            }
            AstExprData::Sizeof { type_expr, expr } => {
                self.note_type_use(type_expr);
                if let Some(operand) = expr {
                    self.in_clone_eval += 1;
                    self.check_expr(&mut operand.clone());
                    self.in_clone_eval -= 1;
                } else {
                    self.check_typeof_operands(type_expr);
                    self.check_array_bounds(Some(type_expr));
                }
                Some(AstType::new(TypePrim::Long))
            }
            AstExprData::Alignof(t) => {
                self.note_type_use(t);
                self.check_typeof_operands(t);
                self.check_array_bounds(Some(t));
                let mut lt = AstType::new(TypePrim::Long);
                lt.is_pointer = false;
                Some(lt)
            }
            AstExprData::TypeLiteral(_) => Some(AstType::new(TypePrim::Int)),
            // `await e` has the type of `e` (suspension does not change the
            // awaited value's type). Whether the enclosing method may suspend
            // is decided by the async analysis pass, not here.
            AstExprData::TaskAwait {
                task, cancel_exit, ..
            } => {
                self.check_stmt(cancel_exit);
                self.check_value_expr(task)?;
                let mut raw = AstType::new(TypePrim::Void);
                raw.is_pointer = true;
                Some(raw)
            }
            AstExprData::TaskObserve {
                task, cancel_exit, ..
            } => {
                if !self.task_cancellation {
                    self.check_error_over(
                        e.line, e.col, e.end_line, e.end_col,
                        "task outcome observation requires hosted TUIR LLVM with checked exceptions",
                    );
                    return None;
                }
                if let Some(exit) = cancel_exit {
                    self.check_stmt(exit);
                }
                let ty = self.check_value_expr(task)?;
                if !ty.is_pointer || ty.name.as_deref() != Some("NPTask") {
                    self.check_error(
                        task.line,
                        task.col,
                        "task observation requires an NPTask handle",
                    );
                    return None;
                }
                Some(Self::task_outcome_type(ty))
            }
            AstExprData::Await { inner, .. } => {
                let mut observation = inner.as_ref();
                while let AstExprData::Paren(nested) = &observation.data {
                    observation = nested;
                }
                if let AstExprData::MsgSend {
                    receiver,
                    selector,
                    args,
                    ..
                } = &observation.data
                {
                    let is_handle =
                        |ty: &AstType| ty.is_pointer && ty.name.as_deref() == Some("NPTask");
                    let task_ty = match (selector.as_str(), args.as_slice()) {
                        ("outcomeOf:", [operation]) if matches!(&receiver.data, AstExprData::VarRef { name, .. } if name == "NPTask") =>
                        {
                            let ty = self.check_value_expr(&mut operation.clone())?;
                            if !is_handle(&ty) {
                                self.check_error(
                                    operation.line,
                                    operation.col,
                                    "task observation requires an NPTask handle",
                                );
                                return None;
                            }
                            Some(ty)
                        }
                        ("outcome", []) => self.probe_expr_type(receiver).ok().filter(is_handle),
                        _ => None,
                    };
                    if let Some(ty) = task_ty {
                        if !self.task_cancellation {
                            self.check_error_over(
                                e.line, e.col, e.end_line, e.end_col,
                                "task outcome observation requires hosted TUIR LLVM with checked exceptions",
                            );
                            return None;
                        }
                        return Some(Self::task_outcome_type(ty));
                    }
                }
                let inner_ty = self.check_expr(&mut *inner.clone());
                // await unwraps the task box: `await` on `NPTask<T> *`
                // yields `T` (docs/plans/async_nptask_plan.md). Await on a non-task
                // expression keeps the expression's own type (async-call
                // sugar: the call's return type IS the NPTask handle... so
                // through-sugar awaits also land here and unwrap).
                if let Some(t) = &inner_ty {
                    if t.is_pointer && t.name.as_deref() == Some("NPTask") {
                        if let Some(arg) = t.type_args.first() {
                            // `int`-style args unwrap to the value type; the
                            // arg's own pointer-ness is preserved by the clone.
                            return Some(arg.clone());
                        }
                        // NPTask<void> / bare NPTask: await yields void.
                        return Some(AstType::new(TypePrim::Void));
                    }
                }
                inner_ty
            }
            // `_Generic` — check every operand for errors; the construct's own
            // type is the selected association's type, chosen by the C
            // compiler from the controlling expression's type.
            AstExprData::Generic { control, assocs } => {
                self.check_value_expr(control);
                let mut controlling_expr = control.as_mut();
                while let AstExprData::Paren(ref mut inner) = controlling_expr.data {
                    controlling_expr = inner;
                }
                if let AstExprData::FuncCall {
                    name, callee: None, ..
                } = &controlling_expr.data
                {
                    if self.lookup_scope_var_type(name).is_none() {
                        if let Some(Some(return_type)) = self.function_returns.get(name) {
                            controlling_expr.expr_type = Some(Box::new(return_type.clone()));
                        }
                    }
                }
                // C23 6.5.1: a `nullptr` control matches the unqualified
                // `nullptr_t` association or `default`; with neither, the
                // selection is a constraint violation (clang's wording).
                if Self::is_nullptr_operand(control) {
                    let has_default = assocs.iter().any(|a| a.type_name.is_none());
                    let has_nullptr = assocs.iter().any(|a| {
                        a.type_name.as_ref().is_some_and(|t| {
                            t.prim == TypePrim::Named
                                && t.name.as_deref() == Some("nullptr_t")
                                && !t.is_pointer
                                && !t.is_const
                        })
                    });
                    if !has_default && !has_nullptr {
                        let (l, c, el, ec) =
                            (control.line, control.col, control.end_line, control.end_col);
                        self.check_error_over(
                            l,
                            c,
                            el,
                            ec,
                            "controlling expression type 'nullptr_t' not compatible with any generic association type",
                        );
                    }
                }
                for a in assocs.iter_mut() {
                    if let Some(t) = &mut a.type_name {
                        self.note_type_use(t);
                        self.check_typeof_operands(t);
                    }
                    self.check_expr(&mut a.expr);
                }
                None
            }
            // `@(expr)` — the factory call is chosen from the operand's static
            // type by `maybe_rewrite_boxed_expr`, which `check_expr` runs right
            // after this returns. Type the node as the operand's type here so
            // that rewrite can read it.
            AstExprData::Boxed(inner) => self.check_expr(inner),
        }
    }

    /// Check a statement
    pub fn check_stmt(&mut self, s: &mut AstStmt) {
        self.check_stmt_with_fallthrough(s, None);
    }

    // clang/lib/Sema/SemaDeclAttr.cpp, handleUnusedAttr: preserve unused suppression on the entity.
    fn has_maybe_unused(attributes: &[cst::CstAttributeGroup]) -> bool {
        attributes
            .iter()
            .flat_map(|group| &group.items)
            .any(|attr| {
                attr.namespace.is_none()
                    && matches!(attr.name.as_str(), "maybe_unused" | "__maybe_unused__")
            })
    }

    // clang/lib/Sema/SemaStmt.cpp, DiagnoseUnusedExprResult: warn at the discarded call.
    fn check_discarded_nodiscard(&mut self, expr: &AstExpr) {
        match &expr.data {
            AstExprData::Paren(inner) => self.check_discarded_nodiscard(inner),
            AstExprData::Comma(items) => {
                if let Some(last) = items.last() {
                    self.check_discarded_nodiscard(last);
                }
            }
            AstExprData::FuncCall {
                name, callee: None, ..
            } if expr.end_line != 0 && self.lookup_scope_var_binding(name).is_none() => {
                if let Some(reason) = self.nodiscard_functions.get(name) {
                    let mut message =
                        "ignoring return value of function declared with 'nodiscard' attribute"
                            .to_string();
                    if let Some(reason) = reason {
                        message.push_str(": ");
                        message.push_str(reason);
                    }
                    self.check_warning_over(
                        expr.line,
                        expr.col,
                        expr.end_line,
                        expr.end_col,
                        &message,
                    );
                }
            }
            _ => {}
        }
    }

    // clang/lib/Sema/SemaAvailability.cpp, DiagnoseAvailabilityOfDecl: diagnose at the use site.
    fn check_deprecated_function(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
    ) {
        if let Some(reason) = self.deprecated_functions.get(name) {
            let message = Self::deprecation_message(name, reason.as_deref());
            self.warn_deprecated_use(line, col, end_line, end_col, &message);
        }
    }

    fn deprecation_message(name: &str, reason: Option<&str>) -> String {
        match reason.filter(|reason| !reason.is_empty()) {
            Some(reason) => format!("'{name}' is deprecated: {reason}"),
            None => format!("'{name}' is deprecated"),
        }
    }

    fn warn_deprecated_use(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        message: &str,
    ) {
        if end_line != 0
            && !self.in_deprecated_enum_initializer
            && !self
                .current_method
                .as_ref()
                .is_some_and(|context| self.deprecated_functions.contains_key(context))
        {
            self.check_warning_over(line, col, end_line, end_col, message);
        }
    }

    fn starts_at_switch_label(stmt: &AstStmt) -> bool {
        match &stmt.data {
            AstStmtData::Case { .. } | AstStmtData::Default(_) => true,
            AstStmtData::Attributed {
                statement: Some(inner),
                ..
            } => Self::starts_at_switch_label(inner),
            AstStmtData::Compound(stmts) => stmts.first().is_some_and(Self::starts_at_switch_label),
            _ => false,
        }
    }

    // clang/lib/Sema/SemaStmtAttr.cpp, handleFallThroughAttr: diagnose invalid targets at the attribute.
    fn check_fallthrough_attributes(
        &mut self,
        attributes: &[cst::CstAttributeGroup],
        standalone: bool,
        next_switch_label: Option<bool>,
        (line, col, end_line, end_col): (usize, usize, usize, usize),
    ) {
        for attr in attributes.iter().flat_map(|group| &group.items) {
            if attr.namespace.is_some()
                || !matches!(attr.name.as_str(), "fallthrough" | "__fallthrough__")
            {
                continue;
            }
            let message = match (attr.arguments.is_some(), standalone, next_switch_label) {
                (true, _, _) => "attribute 'fallthrough' cannot have an argument list",
                (_, false, _) => "'fallthrough' attribute only applies to an attribute declaration",
                (_, _, None) => "fallthrough annotation is outside switch statement",
                (_, _, Some(false)) => {
                    "fallthrough annotation does not directly precede switch label"
                }
                (_, _, Some(true)) => continue,
            };
            self.check_attribute_error(attr, (line, col, end_line, end_col), message);
        }
    }

    fn check_attribute_error(
        &mut self,
        attr: &cst::CstAttribute,
        (line, col, end_line, end_col): (usize, usize, usize, usize),
        message: &str,
    ) {
        if let Some((span, map)) = attr.span.zip(self.source_map.as_ref()) {
            if !span.is_synthetic() {
                let mut diagnostic = Diagnostic::new(
                    Severity::Error,
                    map.registry().path_of(span.file).to_string(),
                    span.start_line as usize,
                    span.start_col as usize,
                    message,
                );
                diagnostic.end_col = Self::span_end(
                    span.start_line as usize,
                    span.start_col as usize,
                    span.end_line as usize,
                    span.end_col as usize,
                );
                self.record_diagnostic(diagnostic);
                return;
            }
        }
        self.check_error_over(line, col, end_line, end_col, message);
    }

    // clang/lib/Parse/ParseDeclCXX.cpp, ParseCXX11AttributeArgs: reject even empty argument lists.
    fn check_standard_attribute_arguments(
        &mut self,
        attributes: &[cst::CstAttributeGroup],
        location: (usize, usize, usize, usize),
    ) {
        self.check_standard_attributes_at(attributes, location, false);
    }

    fn check_standard_attributes_at(
        &mut self,
        attributes: &[cst::CstAttributeGroup],
        location: (usize, usize, usize, usize),
        function_specifier: bool,
    ) {
        for (group, attr) in attributes
            .iter()
            .flat_map(|group| group.items.iter().map(move |attr| (group, attr)))
        {
            if attr.namespace.is_none() && !group.function_suffix && !function_specifier {
                let name = match attr.name.as_str() {
                    "unsequenced" | "__unsequenced__" => Some("unsequenced"),
                    "reproducible" | "__reproducible__" => Some("reproducible"),
                    _ => None,
                };
                if let Some(name) = name {
                    self.check_attribute_error(
                        attr,
                        location,
                        &format!("attribute '{name}' requires a function type"),
                    );
                    continue;
                }
            }
            let (None, Some(arguments)) = (&attr.namespace, attr.arguments.as_deref()) else {
                continue;
            };
            let message = match attr.name.as_str() {
                "maybe_unused" | "__maybe_unused__" => {
                    "attribute 'maybe_unused' cannot have an argument list"
                }
                "unsequenced" | "__unsequenced__" => {
                    "attribute 'unsequenced' cannot have an argument list"
                }
                "reproducible" | "__reproducible__" => {
                    "attribute 'reproducible' cannot have an argument list"
                }
                "deprecated" | "__deprecated__" if Self::attribute_message(arguments).is_none() => {
                    "'deprecated' attribute requires a string literal argument"
                }
                "nodiscard" | "__nodiscard__" if Self::attribute_message(arguments).is_none() => {
                    "'nodiscard' attribute requires a string literal argument"
                }
                _ => continue,
            };
            self.check_attribute_error(attr, location, message);
        }
    }

    fn attribute_message(mut tokens: &[cst::CstAttributeToken]) -> Option<String> {
        use cst::{CstAttributeDelimiter::Parenthesis, CstAttributeToken::*};
        while let [Group {
            delimiter: Parenthesis,
            tokens: inner,
        }] = tokens
        {
            tokens = inner;
        }
        if tokens.is_empty() {
            return None;
        }
        let mut message = String::new();
        let mut encoding = None;
        for token in tokens {
            let Literal(text) = token else { return None };
            let (prefix, body) = text.split_once('"')?;
            if !prefix.is_empty() {
                if !matches!(prefix, "u8" | "u" | "U" | "L")
                    || encoding.is_some_and(|previous| previous != prefix)
                {
                    return None;
                }
                encoding = Some(prefix);
            }
            message.push_str(body.strip_suffix('"')?);
        }
        Some(message)
    }

    fn task_outcome_type(task: AstType) -> AstType {
        let mut outcome = AstType::new(TypePrim::Named);
        outcome.name = Some("NPTaskOutcome".into());
        outcome.type_args.push(
            task.type_args
                .into_iter()
                .next()
                .unwrap_or_else(|| AstType::new(TypePrim::Void)),
        );
        outcome
    }

    fn is_task_outcome_type(&self, ty: &AstType) -> bool {
        let ty = self.bind_local_typedef(ty).unwrap_or_else(|| ty.clone());
        let ty = self.qualifier_conversion_type(&ty);
        ty.name.as_deref() == Some("NPTaskOutcome") && ty.type_args.len() == 1
    }

    fn contains_task_outcome_type(&self, ty: &AstType) -> bool {
        let mut pending = vec![ty.clone()];
        let mut aliases = std::collections::HashSet::new();
        while let Some(ty) = pending.pop() {
            pending.extend(ty.next.as_deref().cloned());
            if ty.prim == TypePrim::Named
                && !ty.is_pointer
                && !ty.is_array
                && !ty.is_struct
                && !ty.is_fn_ptr
                && !ty.is_block
                && !ty.is_function_type
                && ty.typeof_type.is_none()
                && ty.typeof_expr.is_none()
                && ty.type_args.is_empty()
                && ty
                    .name
                    .as_ref()
                    .is_some_and(|name| !aliases.insert(name.clone()))
            {
                continue;
            }
            let bound = self.bind_local_typedef(&ty).unwrap_or(ty);
            let ty = self.qualifier_conversion_type(&bound);
            if ty.name.as_deref() == Some("NPTaskOutcome") && ty.type_args.len() == 1 {
                return true;
            }
            pending.extend(ty.subtype.map(|subtype| *subtype));
            pending.extend(ty.block_params.map(|params| *params));
            pending.extend(ty.type_args);
        }
        false
    }

    fn is_task_outcome_array(&self, ty: &AstType) -> bool {
        let mut ty = ty.clone();
        let mut aliases = std::collections::HashSet::new();
        let mut in_array = false;
        loop {
            if !ty.is_array && !ty.is_pointer {
                if let Some(name) = &ty.name {
                    if !aliases.insert(name.clone()) {
                        return false;
                    }
                }
            }
            let bound = self.bind_local_typedef(&ty).unwrap_or(ty);
            ty = self.qualifier_conversion_type(&bound);
            if !ty.is_array {
                return in_array && self.is_task_outcome_type(&ty);
            }
            let Some(element) = ty.subtype else {
                return false;
            };
            ty = *element;
            in_array = true;
        }
    }

    fn check_field_attribute_arguments(&mut self, fields: &[AstDecl]) {
        for field in fields {
            self.check_standard_attribute_arguments(
                &field.std_attributes,
                (field.line, field.col, field.end_line, field.end_col),
            );
            if let AstDeclData::Ivar { ivar_type, .. } = &field.data {
                if ivar_type.as_deref().is_some_and(|ty| {
                    self.is_task_outcome_type(ty) || self.is_task_outcome_array(ty)
                }) {
                    self.check_error(
                        field.line,
                        field.col,
                        "NPTaskOutcome cannot be an aggregate member",
                    );
                }
            }
        }
    }

    fn check_stmt_with_fallthrough(&mut self, s: &mut AstStmt, next_switch_label: Option<bool>) {
        // Span scalars captured up front so family checks can be invoked
        // from inside `match &mut s.data` without double-borrowing the
        // statement (see check_switch_family).
        let (s_line, s_col, s_end_line, s_end_col) = (s.line, s.col, s.end_line, s.end_col);
        match &mut s.data {
            AstStmtData::Expr(e) => {
                self.check_value_expr(e);
                self.check_unused_comparison(e);
                self.check_discarded_nodiscard(e);
            }
            AstStmtData::Compound(stmts) => {
                self.scope_vars.push(Vec::new());
                self.aggregate_field_scopes.push(HashMap::new());
                // Unused family frame. Empty means this is the body's outermost
                // block, where the macro hazard flag is scoped to one body.
                if self.local_uses.is_empty() {
                    self.body_saw_unknown_callee = false;
                }
                self.local_uses.push(Vec::new());
                self.local_typedefs.push(Vec::new());
                let mut stmts = stmts.iter_mut().peekable();
                let narrowing_depth = self.narrowed.len();
                while let Some(stmt) = stmts.next() {
                    let next = next_switch_label.map(|at_end| {
                        stmts
                            .peek()
                            .map_or(at_end, |stmt| Self::starts_at_switch_label(stmt))
                    });
                    self.check_stmt_with_fallthrough(stmt, next);
                    // Early-exit narrowing: `if (!s) { return; }` proves `s`
                    // non-null for the REST of this block — the single most
                    // common guard shape in ObjC code, so leaving it out makes
                    // the diagnostic fire on correct code. Only the no-`else`
                    // form is handled, and only when the `then` arm cannot fall
                    // through: then the sole way past the `if` is the else path.
                    // (`if (s) { return; }` proves the opposite — s is nil — so
                    // it contributes nothing.)
                    let carry = match &stmt.data {
                        AstStmtData::If { cond, then, else_ } if else_.is_none() => {
                            let (_, else_narrow) = Self::narrow_from_cond(cond);
                            if !else_narrow.is_empty() && Self::exits_unconditionally(then) {
                                Some(else_narrow)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if self.narrowed.len() == narrowing_depth {
                        if let Some(names) = carry {
                            self.narrowed.push(names);
                        }
                    }
                }
                self.narrowed.truncate(narrowing_depth);
                self.scope_vars.pop();
                self.aggregate_field_scopes.pop();
                self.finish_local_scope();
            }
            AstStmtData::Return(expr) => {
                if self.current_function_noreturn {
                    self.check_warning_over(
                        s_line,
                        s_col,
                        s_end_line,
                        s_end_col,
                        "function declared 'noreturn' should not return",
                    );
                }
                if let Some(e) = expr {
                    self.check_value_expr(e);
                    self.check_nullptr_return(e);
                    if let Some(target) = self.current_return_type.clone() {
                        self.check_pointer_qualifier_conversion(&target, e, "returning");
                    }
                }
            }
            AstStmtData::If { cond, then, else_ } => {
                self.check_value_expr(cond);
                // Flow-sensitive narrowing: the condition proves the name
                // non-null in one arm and (for a bare `if (x)`) in the other.
                // Scope-stack push/pop so it cannot escape the branch.
                let (then_narrow, else_narrow) = Self::narrow_from_cond(cond);
                let outcome_predicate = self.outcome_if_predicate(cond);
                if !then_narrow.is_empty() {
                    self.narrowed.push(then_narrow);
                    self.check_stmt_with_fallthrough(then, next_switch_label);
                    self.narrowed.pop();
                } else {
                    self.check_stmt_with_fallthrough(then, next_switch_label);
                }
                if let Some(ref mut els) = else_ {
                    if !else_narrow.is_empty() {
                        self.narrowed.push(else_narrow);
                        self.check_stmt_with_fallthrough(els, next_switch_label);
                        self.narrowed.pop();
                    } else {
                        self.check_stmt_with_fallthrough(els, next_switch_label);
                    }
                }
                if let Some((name, yes, no)) = outcome_predicate {
                    self.check_outcome_case_stmt(then, name, yes);
                    if let Some(els) = else_ {
                        self.check_outcome_case_stmt(els, name, no);
                    }
                }
            }
            AstStmtData::While { cond, body } => {
                self.check_value_expr(cond);
                self.check_stmt_with_fallthrough(body, next_switch_label.map(|_| false));
            }
            AstStmtData::Do { body, cond } => {
                self.check_stmt_with_fallthrough(body, next_switch_label.map(|_| false));
                self.check_value_expr(cond);
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                self.scope_vars.push(Vec::new());
                if let Some(ref mut i) = init {
                    self.check_stmt(&mut *i);
                }
                if let Some(ref mut c) = cond {
                    self.check_value_expr(c);
                }
                if let Some(ref mut i) = incr {
                    self.check_value_expr(i);
                    // `for (; ; a == b)` — the increment's value is discarded
                    // too, and clang reports it there as well.
                    self.check_unused_comparison(i);
                    self.check_discarded_nodiscard(i);
                }
                self.check_stmt_with_fallthrough(body, next_switch_label.map(|_| false));
                self.scope_vars.pop();
            }
            AstStmtData::ForIn {
                var,
                collection,
                body,
                ..
            } => {
                // The loop variable (`for (id item in arr)`) is a valid
                // binding inside the body but is never a *declaration* the
                // checker would meet — binder no longer registers mention
                // identifiers (undeclared check honesty), so this is its
                // one scope entry. `None`-typed spellings bind as `id`
                // (objects are the for-each domain; scalars keep their
                // declared type through the var expr).
                let forin_var_ty = match &var.data {
                    AstExprData::VarRef { name, .. } => {
                        let mut t = AstType::new(TypePrim::Id);
                        t.is_pointer = true;
                        if let Some(scope) = self.scope_vars.last_mut() {
                            if scope.iter().all(|(n, _, _, _, _)| n != name) {
                                scope.push((name.clone(), t.clone(), false, None, None));
                            }
                        }
                        // Unused family: a binding, so an unread one is
                        // `unused variable 'o'` — clang's own wording for the
                        // fast-enumeration shape, never `set but not used`.
                        self.note_local_decl(name, var.line, var.col, var.end_col, true);
                        Some(t)
                    }
                    AstExprData::Cast { target_type, expr } => {
                        if let AstExprData::VarRef { name, .. } = &expr.data {
                            let mut t = target_type.clone();
                            t.is_pointer = t.is_pointer || Self::is_pointer_like(&t);
                            if let Some(scope) = self.scope_vars.last_mut() {
                                if scope.iter().all(|(n, _, _, _, _)| n != name) {
                                    scope.push((name.clone(), t.clone(), false, None, None));
                                }
                            }
                            self.note_local_decl(name, var.line, var.col, var.end_col, true);
                            Some(t)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let _ = forin_var_ty;
                // Unused family: the loop assigns the binding, so this visit is
                // a WRITE — `for (id o in xs) { }` with `o` never read must
                // report `unused variable 'o'`.
                let was_target = std::mem::replace(&mut self.in_assign_target, true);
                self.check_expr(&mut *var);
                self.in_assign_target = was_target;
                self.check_expr(&mut *collection);
                self.check_stmt_with_fallthrough(body, next_switch_label.map(|_| false));
            }
            AstStmtData::Switch { expr, body } => {
                self.check_expr(&mut *expr);
                self.check_stmt_with_fallthrough(body, Some(false));
                // C17 6.8.4.2 switch family (subject integrality, duplicate
                // literal cases, multiple defaults) — BEFORE the enum
                // exhaustiveness check, which assumes the same walk shape.
                self.check_switch_family(s_line, s_col, s_end_line, s_end_col, expr, body);
                self.check_switch_exhaustiveness(expr, body);
                self.check_outcome_switch_access(expr, body);
            }
            AstStmtData::SwitchPat {
                expr,
                arms,
                has_default,
                default_body,
            } => {
                // Normally unreachable: the pattern pass (Step 3.95) lowers
                // every pattern switch to goto/if before the checker. Handled
                // anyway so a future pass-order change cannot switch type
                // checking off for an entire switch.
                self.check_expr(&mut *expr);
                for arm in arms.iter_mut() {
                    self.scope_vars.push(Vec::new());
                    if let AstPattern::Bind { ty, name, .. } = &arm.pattern {
                        self.scope_vars
                            .last_mut()
                            .expect("scope frame just pushed")
                            .push((name.clone(), (**ty).clone(), false, None, None));
                    }
                    if let Some(guard) = arm.guard.as_deref_mut() {
                        self.check_expr(guard);
                    }
                    self.check_stmt(&mut *arm.body);
                    self.scope_vars.pop();
                }
                if let Some(body) = default_body.as_deref_mut() {
                    self.check_stmt(body);
                }
                self.check_switch_pat_exhaustiveness(&*expr, arms, *has_default);
            }
            AstStmtData::Case { value, body } => {
                self.check_expr(&mut *value);
                self.check_stmt_with_fallthrough(body, next_switch_label);
            }
            AstStmtData::Default(body) => {
                self.check_stmt_with_fallthrough(body, next_switch_label);
            }
            AstStmtData::Throw(expr) => {
                let ty = if let Some(e) = expr.as_mut() {
                    self.check_expr(e);
                    Self::throw_expr_type(self, &**e)
                } else {
                    None
                };
                if self.try_depth == 0 {
                    self.uncaught_throws.push((s.line, s.col));
                }
                self.thrown.push((s.line, s.col, ty));
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                // A local `@catch` handles whatever its try block throws, so
                // those throws never reach the caller.
                let has_catch = !catches.is_empty();
                if has_catch {
                    self.try_depth += 1;
                }
                self.check_stmt(&mut *try_block);
                if has_catch {
                    self.try_depth -= 1;
                }
                for c in catches {
                    self.check_stmt(c);
                }
                if let Some(ref mut f) = finally_block {
                    self.check_stmt(&mut *f);
                }
            }
            AstStmtData::Catch { body, .. } => {
                self.check_stmt(&mut *body);
            }
            AstStmtData::Finally(body) => {
                self.check_stmt(&mut *body);
            }
            AstStmtData::Synchronized { lock, body } => {
                self.check_expr(&mut *lock);
                // M1 known limitation: a @throw inside the block longjmps past
                // the scope, so the generated cleanup(tuzo_syncAutoCleanup)
                // never runs and the lock stays held. sjlj semantics cannot
                // fix this (same class as the documented cross-function-throw
                // release-skipping limitation) — warn instead of staying
                // silent. -eh checked rewrites throws into flag+return, which
                // DOES run the cleanup, so checked mode has no such hazard.
                // (Checked is the DEFAULT backend — only warn under -eh sjlj.)
                if !self.eh_checked && Self::stmt_has_throw(body) {
                    self.check_warning_over(lock.line, lock.col, lock.end_line, lock.end_col,
                        "@throw inside a '@synchronized' block skips its unlock (setjmp/longjmp bypasses the cleanup attribute) — handle it with a local '@try' or restructure");
                }
                self.check_stmt(&mut *body);
            }
            AstStmtData::Autoreleasepool(body) => {
                self.check_stmt(&mut *body);
            }
            AstStmtData::NoArc(body) => {
                let old = self.in_noarc;
                self.in_noarc = true;
                self.check_stmt(&mut *body);
                self.in_noarc = old;
            }
            AstStmtData::Decl(d) => {
                self.check_decl(d);
            }
            // `unused label` bookkeeping. Both directions are needed because
            // a `goto` may precede its label, so nothing can be decided until
            // the whole function body has been walked.
            AstStmtData::Label(name) => {
                self.note_label_def(name, s_line, s_col, s_end_line, s_end_col);
            }
            AstStmtData::Goto(name) => {
                self.note_label_use(name);
            }
            // `asm goto(... : : : : lbl1, lbl2)` targets its labels without a
            // `Goto` statement — an unregistered list here would make every
            // label reached only from inline asm report as unused.
            AstStmtData::Asm {
                labels,
                goto_targets,
                outputs,
                inputs,
                ..
            } => {
                for l in goto_targets.as_ref().unwrap_or(labels) {
                    self.note_label_use(l);
                }
                for operand in inputs {
                    self.register_callee_reads(&operand.expr);
                }
                for operand in outputs {
                    if operand.constraint.contains('+') {
                        self.register_callee_reads(&operand.expr);
                    }
                    let mut target = &operand.expr;
                    while let AstExprData::Paren(inner) = &target.data {
                        target = inner;
                    }
                    if let AstExprData::VarRef { name, .. } = &target.data {
                        self.mark_local_written(name);
                    } else {
                        // Address computation for an indirect output reads its dependencies.
                        self.register_callee_reads(target);
                    }
                }
            }
            AstStmtData::Attributed {
                attributes,
                statement,
            } => {
                self.check_fallthrough_attributes(
                    attributes,
                    statement.is_none(),
                    next_switch_label,
                    (s_line, s_col, s_end_line, s_end_col),
                );
                self.check_standard_attribute_arguments(
                    attributes,
                    (s_line, s_col, s_end_line, s_end_col),
                );
                if let Some(inner) = statement {
                    self.check_stmt_with_fallthrough(inner, next_switch_label);
                    if let AstStmtData::Label(name) = &inner.data {
                        if Self::has_maybe_unused(attributes) {
                            self.note_label_use(name);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// True when the statement tree contains a `@throw` at any nesting depth
    /// (including inside block literals, whose bodies compile to separate
    /// functions but still longjmp through the enclosing frame's jmp_buf).
    fn stmt_has_throw(s: &AstStmt) -> bool {
        match &s.data {
            AstStmtData::Throw(_) => true,
            AstStmtData::Compound(v) => v.iter().any(Self::stmt_has_throw),
            AstStmtData::If { then, else_, .. } => {
                Self::stmt_has_throw(then) || else_.as_deref().is_some_and(Self::stmt_has_throw)
            }
            AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::For { body, .. }
            | AstStmtData::ForIn { body, .. }
            | AstStmtData::Switch { body, .. }
            | AstStmtData::Case { body, .. }
            | AstStmtData::Default(body)
            | AstStmtData::Synchronized { body, .. }
            | AstStmtData::NoArc(body)
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::Defer(body) => Self::stmt_has_throw(body),
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                Self::stmt_has_throw(try_block)
                    || catches.iter().any(Self::stmt_has_throw)
                    || finally_block
                        .as_ref()
                        .is_some_and(|f| Self::stmt_has_throw(f))
            }
            AstStmtData::Catch { body, .. } | AstStmtData::Finally(body) => {
                Self::stmt_has_throw(body)
            }
            AstStmtData::Expr(e) => Self::expr_has_throw(e),
            AstStmtData::Decl(d) => Self::decl_has_throw(d),
            AstStmtData::Return(Some(e)) => Self::expr_has_throw(e),
            AstStmtData::Attributed { statement, .. } => {
                statement.as_deref().is_some_and(Self::stmt_has_throw)
            }
            _ => false,
        }
    }

    fn expr_has_throw(e: &AstExpr) -> bool {
        match &e.data {
            AstExprData::Block { body, .. } => body.as_deref().is_some_and(Self::stmt_has_throw),
            AstExprData::Paren(inner)
            | AstExprData::Cast { expr: inner, .. }
            | AstExprData::Await { inner, .. }
            | AstExprData::Boxed(inner) => Self::expr_has_throw(inner),
            AstExprData::Unary { operand: inner, .. } => Self::expr_has_throw(inner),
            AstExprData::Binary { left, right, .. } => {
                Self::expr_has_throw(left) || Self::expr_has_throw(right)
            }
            AstExprData::Assign { target, value } => {
                Self::expr_has_throw(target) || Self::expr_has_throw(value)
            }
            AstExprData::Ternary { cond, then, else_ } => {
                Self::expr_has_throw(cond)
                    || Self::expr_has_throw(then)
                    || Self::expr_has_throw(else_)
            }
            AstExprData::Comma(v) => v.iter().any(Self::expr_has_throw),
            AstExprData::FuncCall { callee, args, .. } => {
                callee.as_ref().is_some_and(|c| Self::expr_has_throw(c))
                    || args.iter().any(Self::expr_has_throw)
            }
            AstExprData::MsgSend { receiver, args, .. } => {
                Self::expr_has_throw(receiver) || args.iter().any(Self::expr_has_throw)
            }
            AstExprData::ArrayLit(v) | AstExprData::InitList(v) => {
                v.iter().any(Self::expr_has_throw)
            }
            AstExprData::DictLit { keys, values } => {
                keys.iter().any(Self::expr_has_throw) || values.iter().any(Self::expr_has_throw)
            }
            _ => false,
        }
    }

    fn decl_has_throw(d: &AstDecl) -> bool {
        match &d.data {
            AstDeclData::Variable { init, next, .. } => {
                init.as_deref().is_some_and(Self::expr_has_throw)
                    || next.as_deref().is_some_and(Self::decl_has_throw)
            }
            _ => false,
        }
    }

    /// Check a declaration
    /// Recursively collect all local variable / parameter names declared in a
    /// statement tree (used to detect a local `self` shadowing the class-method
    /// self). Params are added by the caller.
    fn collect_decl_names_stmt(s: &AstStmt, out: &mut Vec<String>) {
        match &s.data {
            AstStmtData::Decl(d) => {
                let mut cur: Option<&AstDecl> = Some(d);
                while let Some(decl) = cur {
                    if let Some(n) = &decl.name {
                        if !out.contains(n) {
                            out.push(n.clone());
                        }
                    }
                    if let AstDeclData::Variable { next, .. } = &decl.data {
                        cur = next.as_ref().map(|b| &**b);
                    } else {
                        cur = None;
                    }
                }
            }
            // The elaborator lowers some declarations (notably `W *self = ...`
            // in class methods) to bare assignment statements. Collect the
            // assignment target too so a shadowing local `self` is still seen.
            AstStmtData::Expr(ex) => {
                if let AstExprData::Assign { target, .. } = &ex.data {
                    if let AstExprData::VarRef { name, .. } = &target.data {
                        if !out.contains(name) {
                            out.push(name.clone());
                        }
                    }
                }
            }
            AstStmtData::Compound(stmts) => {
                for st in stmts {
                    Self::collect_decl_names_stmt(st, out);
                }
            }
            AstStmtData::If { then, else_, .. } => {
                Self::collect_decl_names_stmt(then, out);
                if let Some(el) = else_ {
                    Self::collect_decl_names_stmt(el, out);
                }
            }
            AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Synchronized { body, .. } => Self::collect_decl_names_stmt(body, out),
            AstStmtData::For { init, body, .. } => {
                if let Some(i) = init {
                    Self::collect_decl_names_stmt(i, out);
                }
                Self::collect_decl_names_stmt(body, out);
            }
            AstStmtData::ForIn { body, .. } => {
                // `var` is a plain expression, not a declaration — nothing to collect.
                Self::collect_decl_names_stmt(body, out);
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                Self::collect_decl_names_stmt(try_block, out);
                for c in catches {
                    Self::collect_decl_names_stmt(c, out);
                }
                if let Some(f) = finally_block {
                    Self::collect_decl_names_stmt(f, out);
                }
            }
            AstStmtData::Catch { body, .. } | AstStmtData::Finally(body) => {
                Self::collect_decl_names_stmt(body, out)
            }
            AstStmtData::Switch { body, .. } => Self::collect_decl_names_stmt(body, out),
            AstStmtData::Attributed { statement, .. } => {
                if let Some(inner) = statement {
                    Self::collect_decl_names_stmt(inner, out);
                }
            }
            _ => {}
        }
    }

    fn add_params_to_scope(&mut self, params: &Option<Box<CstParam>>) {
        if self.scope_vars.is_empty() {
            self.scope_vars.push(Vec::new());
        }
        let mut p = params.as_deref();
        while let Some(param) = p {
            self.add_param_to_scope(param);
            p = param.next.as_deref();
        }
    }

    fn add_param_to_scope(&mut self, param: &CstParam) {
        // Function-pointer parameters spell their declarator name inside
        // the type (`int (*cb)(int)` → par_type.block_name), not on the
        // parameter node — both spellings declare `cb`.
        let pname = param.name.clone().or_else(|| {
            param.par_type.as_ref().and_then(|t| {
                if t.is_fn_ptr {
                    t.block_name.clone()
                } else {
                    None
                }
            })
        });
        if let Some(ref name) = pname {
            if let Some(scope) = self.scope_vars.last_mut() {
                if !scope.iter().any(|(n, _, _, _, _)| n == name) {
                    let t = param
                        .par_type
                        .as_ref()
                        .map(|ct| {
                            if param.is_register && ct.is_array {
                                Self::adjusted_param_type(ct)
                            } else {
                                Self::cst_type_to_ast_type(ct)
                            }
                        })
                        .unwrap_or_else(|| AstType::new(TypePrim::Int));
                    scope.push((name.clone(), t, param.is_register, None, None));
                }
            }
        }
    }

    fn alignas_value(&self, attr: &str) -> Option<i64> {
        let inner = attr.strip_prefix("aligned(")?.strip_suffix(')')?.trim();
        if let Ok(value) = inner.parse() {
            return Some(value);
        }
        if let Some(type_name) = inner
            .strip_prefix("__alignof__(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let ty = match type_name.trim() {
                "char" => TypePrim::Char,
                "short" => TypePrim::Short,
                "int" => TypePrim::Int,
                "long" => TypePrim::Long,
                "long long" => TypePrim::LongLong,
                "float" => TypePrim::Float,
                "double" => TypePrim::Double,
                "_Bool" | "bool" => TypePrim::Bool,
                "id" | "Class" | "SEL" | "instancetype" => TypePrim::Id,
                name => {
                    return self
                        .typedef_alias_types
                        .get(name)
                        .and_then(|t| Self::natural_alignment(t, &self.typedef_alias_types))
                        .map(|n| n as i64)
                }
            };
            return Some(match ty {
                TypePrim::Char | TypePrim::Bool => 1,
                TypePrim::Short => 2,
                TypePrim::Int | TypePrim::Float => 4,
                TypePrim::Long | TypePrim::LongLong | TypePrim::Double | TypePrim::Id => 8,
                _ => return None,
            });
        }
        let mut tokens = Vec::new();
        let bytes = inner.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if bytes[i].is_ascii_digit() {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let raw = inner[start..i].replace('_', "");
                let (digits, radix) = if raw.starts_with("0x") || raw.starts_with("0X") {
                    (&raw[2..], 16)
                } else if raw.len() > 1 && raw.starts_with('0') {
                    (&raw[1..], 8)
                } else {
                    (raw.as_str(), 10)
                };
                let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
                tokens.push((0u8, i64::from_str_radix(digits, radix).ok()?));
                continue;
            }
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let name = &inner[start..i];
                tokens.push((2u8, *self.enum_member_values.get(name)?));
                continue;
            }
            let op = if i + 1 < bytes.len() {
                &inner[i..i + 2]
            } else {
                ""
            };
            let (kind, width) = match op {
                "<<" => (b'L', 2),
                ">>" => (b'R', 2),
                _ => (bytes[i], 1),
            };
            if !b"()+-*/%~&|^<>".contains(&kind) && kind != b'L' && kind != b'R' {
                return None;
            }
            tokens.push((kind, 0));
            i += width;
        }
        fn primary(tokens: &[(u8, i64)], pos: &mut usize) -> Option<i64> {
            let (kind, value) = *tokens.get(*pos)?;
            if kind == b'+' || kind == b'-' || kind == b'~' {
                *pos += 1;
                let v = primary(tokens, pos)?;
                return Some(match kind {
                    b'+' => v,
                    b'-' => v.wrapping_neg(),
                    _ => !v,
                });
            }
            if kind == b'(' {
                *pos += 1;
                let v = binary(tokens, pos, 1)?;
                if tokens.get(*pos)?.0 != b')' {
                    return None;
                }
                *pos += 1;
                return Some(v);
            }
            if kind == 0 || kind == 2 {
                *pos += 1;
                Some(value)
            } else {
                None
            }
        }
        fn binary(tokens: &[(u8, i64)], pos: &mut usize, min_prec: u8) -> Option<i64> {
            let mut lhs = primary(tokens, pos)?;
            loop {
                let (op, prec) = match tokens.get(*pos).map(|t| t.0) {
                    Some(b'|') => (b'|', 1),
                    Some(b'^') => (b'^', 2),
                    Some(b'&') => (b'&', 3),
                    Some(b'+') | Some(b'-') | Some(b'L') | Some(b'R') => (tokens[*pos].0, 4),
                    Some(b'*') | Some(b'/') | Some(b'%') => (tokens[*pos].0, 5),
                    _ => break,
                };
                if prec < min_prec {
                    break;
                }
                *pos += 1;
                let rhs = binary(tokens, pos, prec + 1)?;
                lhs = match op {
                    b'|' => lhs | rhs,
                    b'^' => lhs ^ rhs,
                    b'&' => lhs & rhs,
                    b'+' => lhs.wrapping_add(rhs),
                    b'-' => lhs.wrapping_sub(rhs),
                    b'*' => lhs.wrapping_mul(rhs),
                    b'/' if rhs != 0 => lhs.wrapping_div(rhs),
                    b'%' if rhs != 0 => lhs.wrapping_rem(rhs),
                    b'L' => lhs.wrapping_shl(rhs as u32),
                    b'R' => lhs.wrapping_shr(rhs as u32),
                    _ => return None,
                };
            }
            Some(lhs)
        }
        let mut pos = 0;
        let value = binary(&tokens, &mut pos, 1)?;
        (pos == tokens.len()).then_some(value)
    }

    fn natural_alignment(t: &AstType, aliases: &HashMap<String, AstType>) -> Option<u64> {
        if t.is_pointer || t.is_fn_ptr || t.is_block {
            return Some(8);
        }
        if t.is_array {
            return t
                .subtype
                .as_deref()
                .and_then(|s| Self::natural_alignment(s, aliases));
        }
        if t.prim == TypePrim::Named {
            return t
                .name
                .as_deref()
                .and_then(|n| aliases.get(n))
                .and_then(|a| Self::natural_alignment(a, aliases));
        }
        Some(match t.prim {
            TypePrim::Char | TypePrim::Bool => 1,
            TypePrim::Short => 2,
            TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned | TypePrim::Float => 4,
            TypePrim::Void => return None,
            _ => return None,
        })
    }

    fn check_alignas_semantics(&mut self, d: &AstDecl, ty: Option<&AstType>) {
        if !d.attributes.iter().any(|a| a == "__tuzo_alignas") {
            return;
        }
        let mut requested = 0i64;
        for attr in d.attributes.iter().filter(|a| a.starts_with("aligned(")) {
            let Some(value) = self.alignas_value(attr) else {
                continue;
            };
            if value < 0 {
                self.check_error_over(
                    d.line,
                    d.col,
                    d.end_line,
                    d.end_col,
                    "requested alignment is not a positive power of 2",
                );
            } else if value != 0 && (value & (value - 1)) != 0 {
                self.check_error_over(
                    d.line,
                    d.col,
                    d.end_line,
                    d.end_col,
                    "requested alignment is not a power of 2",
                );
            }
            requested = requested.max(value);
        }
        if requested > 0 {
            if let Some(natural) =
                ty.and_then(|t| Self::natural_alignment(t, &self.typedef_alias_types))
            {
                if (requested as u64) < natural {
                    self.check_error_over(d.line, d.col, d.end_line, d.end_col, &format!(
                        "requested alignment is less than minimum alignment of {natural} for the declared type",
                    ));
                }
            }
        }
    }

    fn ordered_aggregate_fields(fields: &[AstDecl]) -> Vec<(String, AstType, bool)> {
        let mut types = Vec::new();
        for field in fields {
            let mut current = Some(field);
            while let Some(field) = current {
                let (ty, next) = match &field.data {
                    AstDeclData::Variable { var_type, next, .. } => {
                        (var_type.as_deref(), next.as_deref())
                    }
                    AstDeclData::Ivar { ivar_type, .. } => (ivar_type.as_deref(), None),
                    _ => break,
                };
                if let Some(ty) = ty {
                    if let Some(name) = &field.name {
                        let is_bit_field = field
                            .attributes
                            .iter()
                            .any(|a| a.trim_start().starts_with(':'));
                        types.push((name.clone(), ty.clone(), is_bit_field));
                    } else if !ty.anon_struct_fields.is_empty() {
                        types.push((String::new(), ty.clone(), false));
                    }
                }
                current = next;
            }
        }
        types
    }

    fn note_aggregate_fields(&mut self, tag: &str, is_union: bool, fields: &[AstDecl]) {
        self.aggregate_field_scopes.last_mut().unwrap().insert(
            (is_union, tag.to_owned()),
            Self::ordered_aggregate_fields(fields),
        );
    }

    // clang/lib/Sema/SemaDecl.cpp, CheckC23ConstexprVarType: inspect member types recursively.
    fn constexpr_invalid_type(
        &self,
        ty: &AstType,
        aliases: &mut std::collections::HashSet<String>,
    ) -> bool {
        if ty.is_atomic || ty.is_atomic_type || ty.is_volatile || ty.is_restrict {
            return true;
        }
        if ty.is_array {
            return ty
                .subtype
                .as_deref()
                .is_some_and(|element| self.constexpr_invalid_type(element, aliases));
        }
        if ty.is_pointer || ty.is_fn_ptr || ty.is_block {
            return false;
        }
        if let Some(fields) = self.aggregate_fields(ty) {
            return fields
                .iter()
                .any(|(_, field, _)| self.constexpr_invalid_type(field, aliases));
        }
        if ty.prim == TypePrim::Named && ty.tag == TagKind::None {
            if let Some(name) = &ty.name {
                if let Some(alias) = self.typedef_alias_types.get(name) {
                    if aliases.insert(name.clone()) {
                        let invalid = self.constexpr_invalid_type(alias, aliases);
                        aliases.remove(name);
                        return invalid;
                    }
                }
            }
        }
        false
    }

    // Clang SemaDeclAttr.cpp handleNonNullAttr/handleNonNullAttrParameter behavior; independent implementation.
    fn check_gnu_nonnull_declaration(
        &mut self,
        decl: &AstDecl,
        name: &str,
        params: Option<&CstParam>,
        has_variadic: bool,
    ) {
        let parameter_types = self.function_params.get(name).cloned().unwrap_or_default();
        let pointer_indices = parameter_types
            .iter()
            .enumerate()
            .filter_map(|(index, ty)| {
                ty.as_ref()
                    .filter(|ty| self.is_nonnull_pointer_type(ty))
                    .map(|_| index)
            })
            .collect::<std::collections::HashSet<_>>();
        let mut nonnull_indices: Option<Option<std::collections::HashSet<usize>>> = None;
        let mut invalid_decl = false;
        for attr in decl.std_attributes.iter().flat_map(|group| &group.items) {
            if attr.namespace.as_deref() != Some("gnu") || attr.name.trim_matches('_') != "nonnull"
            {
                continue;
            }
            if let Some(tokens) = attr.arguments.as_deref() {
                let mut indices = std::collections::HashSet::new();
                let mut valid = !tokens.is_empty() && tokens.len() % 2 == 1;
                for (position, token) in tokens.iter().enumerate() {
                    if position % 2 == 1 {
                        valid &= matches!(token, cst::CstAttributeToken::Punct(p) if p == ",");
                        continue;
                    }
                    match token {
                        cst::CstAttributeToken::Literal(value) => match value.parse::<usize>() {
                            Ok(index)
                                if index > 0
                                    && (index <= parameter_types.len() || has_variadic) =>
                            {
                                indices.insert(index - 1);
                            }
                            _ => valid = false,
                        },
                        _ => valid = false,
                    }
                }
                if !valid {
                    self.check_error_over(
                        decl.line,
                        decl.col,
                        decl.end_line,
                        decl.end_col,
                        "invalid or out-of-bounds 'nonnull' attribute parameter index",
                    );
                    invalid_decl = true;
                    continue;
                }
                for _ in indices.iter().filter(|index| {
                    **index < parameter_types.len() && !pointer_indices.contains(*index)
                }) {
                    self.check_warning_over(
                        decl.line,
                        decl.col,
                        decl.end_line,
                        decl.end_col,
                        "'nonnull' attribute only applies to pointer arguments",
                    );
                }
                indices.retain(|index| {
                    *index >= parameter_types.len() || pointer_indices.contains(index)
                });
                match &mut nonnull_indices {
                    Some(Some(existing)) => existing.extend(indices),
                    Some(None) => {}
                    None => nonnull_indices = Some(Some(indices)),
                }
            } else {
                nonnull_indices = Some(None);
                if pointer_indices.is_empty() && !has_variadic {
                    self.check_warning_over(
                        decl.line,
                        decl.col,
                        decl.end_line,
                        decl.end_col,
                        "'nonnull' attribute applied to function with no pointer arguments",
                    );
                }
            }
        }
        let mut param = params;
        let mut index = 0usize;
        let mut parameter_indices = std::collections::HashSet::new();
        while let Some(current) = param {
            let is_pointer = parameter_types
                .get(index)
                .and_then(Option::as_ref)
                .is_some_and(|ty| self.is_nonnull_pointer_type(ty));
            for attr in current.std_attributes.iter().flat_map(|group| &group.items) {
                if attr.namespace.as_deref() != Some("gnu")
                    || attr.name.trim_matches('_') != "nonnull"
                {
                    continue;
                }
                if !is_pointer {
                    self.check_warning_over(
                        decl.line,
                        decl.col,
                        decl.end_line,
                        decl.end_col,
                        "'nonnull' attribute only applies to pointer arguments",
                    );
                    continue;
                }
                if attr.arguments.is_some() {
                    self.check_warning_over(
                        decl.line,
                        decl.col,
                        decl.end_line,
                        decl.end_col,
                        "'nonnull' attribute when used on parameters takes no arguments",
                    );
                    continue;
                }
                parameter_indices.insert(index);
            }
            index += 1;
            param = current.next.as_deref();
        }
        if !parameter_indices.is_empty() {
            match &mut nonnull_indices {
                Some(Some(indices)) => indices.extend(parameter_indices),
                Some(None) => {}
                None => nonnull_indices = Some(Some(parameter_indices)),
            }
        }
        if !invalid_decl {
            if let Some(indices) = nonnull_indices {
                self.gnu_nonnull_params
                    .entry(name.to_owned())
                    .and_modify(|existing| match (existing, &indices) {
                        (Some(existing), Some(additional)) => existing.extend(additional),
                        (existing, None) => *existing = None,
                        (None, Some(_)) => {}
                    })
                    .or_insert(indices);
            }
        }
    }
    pub fn check_decl(&mut self, d: &mut AstDecl) {
        self.check_fallthrough_attributes(
            &d.std_attributes,
            false,
            None,
            (d.line, d.col, d.end_line, d.end_col),
        );
        let location = (d.line, d.col, d.end_line, d.end_col);
        self.check_standard_attribute_arguments(&d.std_attributes, location);
        match &mut d.data {
            AstDeclData::Function {
                params,
                return_type,
                ..
            }
            | AstDeclData::Method {
                params,
                return_type,
                ..
            } => {
                if return_type
                    .as_deref()
                    .is_some_and(|ty| self.contains_task_outcome_type(ty))
                {
                    self.check_error(d.line, d.col, "NPTaskOutcome cannot be a return type");
                }
                let mut current = params.as_deref();
                while let Some(param) = current {
                    self.check_standard_attribute_arguments(&param.std_attributes, location);
                    if param.par_type.as_deref().is_some_and(|ty| {
                        self.contains_task_outcome_type(&Self::cst_type_to_ast_type(ty))
                    }) {
                        self.check_error(d.line, d.col, "NPTaskOutcome cannot be a parameter type");
                    }
                    current = param.next.as_deref();
                }
            }
            AstDeclData::Aggregate { fields, .. }
            | AstDeclData::Typedef {
                struct_fields: fields,
                ..
            } => {
                self.check_field_attribute_arguments(fields);
            }
            AstDeclData::Enum {
                members,
                underlying,
                initializers,
                member_std_attributes,
                ..
            } => {
                for attributes in member_std_attributes.iter() {
                    self.check_standard_attribute_arguments(attributes, location);
                }
                let ty = underlying
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(|| AstType::new(TypePrim::Int));
                // SemaDecl.cpp, ActOnEnumConstant: check the initializer before introducing the name.
                for (index, name) in members.iter().enumerate() {
                    let deprecation = member_std_attributes
                        .get(index)
                        .into_iter()
                        .flatten()
                        .flat_map(|group| &group.items)
                        .filter(|attr| {
                            attr.namespace.is_none()
                                && matches!(attr.name.as_str(), "deprecated" | "__deprecated__")
                        })
                        .filter_map(|attr| match attr.arguments.as_deref() {
                            None => Some(None),
                            Some(tokens) => Self::attribute_message(tokens).map(Some),
                        })
                        .reduce(|previous, next| next.or(previous));
                    if let Some(Some(initializer)) = initializers.get_mut(index) {
                        // SemaAvailability.cpp, ShouldDiagnoseAvailabilityInContext: suppress in deprecated contexts.
                        let previous = self.in_deprecated_enum_initializer;
                        self.in_deprecated_enum_initializer |= deprecation.is_some();
                        self.check_expr(initializer);
                        self.in_deprecated_enum_initializer = previous;
                    }
                    if let Some(scope) = self.scope_vars.last_mut() {
                        scope.push((name.clone(), ty.clone(), false, None, deprecation));
                    }
                }
            }
            _ => {}
        }
        // ISO C `register` is a per-declaration property; the parser marks the
        // declaration it belongs to, never a global name set.
        let decl_is_register = d.attributes.iter().any(|a| a.trim() == "__tuzo_register");
        let maybe_unused = Self::has_maybe_unused(&d.std_attributes);
        // clang/lib/Sema/SemaDeclAttr.cpp handleStandardNoReturnAttr validates function subjects.
        for attr in d.std_attributes.iter().flat_map(|group| &group.items) {
            if attr.namespace.is_some()
                || !matches!(attr.name.as_str(), "noreturn" | "__noreturn__")
            {
                continue;
            }
            if attr.arguments.is_some() {
                self.check_error_over(
                    d.line,
                    d.col,
                    d.end_line,
                    d.end_col,
                    "attribute 'noreturn' cannot have an argument list",
                );
            } else if !matches!(
                d.data,
                AstDeclData::Function { .. } | AstDeclData::Method { .. }
            ) {
                self.check_error_over(
                    d.line,
                    d.col,
                    d.end_line,
                    d.end_col,
                    "'noreturn' attribute only applies to functions",
                );
            } else if let Some(name) = &d.name {
                self.noreturn_functions.insert(name.clone());
            }
        }
        if let AstDeclData::Variable {
            is_constexpr: true,
            var_type: Some(ty),
            ..
        } = &d.data
        {
            if self.constexpr_invalid_type(ty, &mut Default::default()) {
                self.check_error_over(d.line, d.col, d.end_line, d.end_col,
                    "constexpr object or subobject cannot have an atomic, volatile-qualified, or restrict-qualified type");
            }
        }
        if let (
            AstDeclData::Function {
                params,
                has_variadic,
                ..
            },
            Some(name),
        ) = (&d.data, &d.name)
        {
            self.check_gnu_nonnull_declaration(d, name, params.as_deref(), *has_variadic);
            for attr in d.std_attributes.iter().flat_map(|group| &group.items) {
                let attributes = match (attr.namespace.as_deref(), attr.name.as_str()) {
                    (None, "nodiscard" | "__nodiscard__") => &mut self.nodiscard_functions,
                    (None, "deprecated" | "__deprecated__") => &mut self.deprecated_functions,
                    _ => continue,
                };
                let reason = match attr.arguments.as_deref() {
                    None => None,
                    Some(tokens) => {
                        let Some(reason) = Self::attribute_message(tokens) else {
                            continue;
                        };
                        Some(reason)
                    }
                };
                let marked = attributes.entry(name.clone()).or_default();
                if reason.is_some() {
                    *marked = reason;
                }
            }
        }
        match &mut d.data {
            AstDeclData::StaticAssert { condition, .. } => {
                // SemaDeclCXX.cpp, ActOnStaticAssertDeclaration: use the analyzed condition expression.
                self.check_expr(condition);
            }
            AstDeclData::Function {
                body,
                params,
                throws,
                param_array_bounds,
                is_static,
                name_line,
                name_col,
                return_type,
                typed_variadic,
                ..
            } => {
                if let Some(ty) = return_type.as_deref_mut() {
                    self.check_typeof_operands(ty);
                }
                // C 6.9p2 / 6.7.1p5: a function cannot have the register
                // storage class. Clang reports this at the declaration start
                // (clang/lib/Sema/SemaDecl.cpp `getFunctionStorageClass`,
                // 9665-9675, `err_typecheck_sclass_func`).
                if decl_is_register {
                    self.check_error_over(
                        d.line,
                        d.col,
                        d.end_line,
                        d.end_col,
                        "illegal storage class on function",
                    );
                }
                // `unused function` candidate (`-Wall`). Static functions have
                // internal linkage, so an un-called one is dead code within
                // this TU; the verdict waits until every body is walked.
                if *is_static {
                    if let Some(ref name) = d.name {
                        self.note_static_function(name, *name_line, *name_col, body.is_some());
                        if maybe_unused {
                            self.maybe_unused_functions.insert(name.clone());
                        }
                    }
                }
                if let Some(ref mut b) = body {
                    let old = self.current_method.clone();
                    let old_ann = std::mem::replace(
                        &mut self.throws_ann,
                        Self::throws_state(throws.as_deref()),
                    );
                    let old_thrown = std::mem::take(&mut self.thrown);
                    let old_uncaught = std::mem::take(&mut self.uncaught_throws);
                    let old_depth = std::mem::replace(&mut self.try_depth, 0);
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_ref().map(|t| (**t).clone()),
                    );
                    let old_noreturn = std::mem::replace(
                        &mut self.current_function_noreturn,
                        d.name
                            .as_ref()
                            .is_some_and(|name| self.noreturn_functions.contains(name)),
                    );
                    let old_typed_variadic = std::mem::replace(
                        &mut self.current_typed_variadic,
                        typed_variadic
                            .as_ref()
                            .map(|tail| (d.line, tail.name.clone(), (*tail.par_type).clone())),
                    );
                    self.current_method = d.name.clone();
                    // Fresh frame for this function's params, popped right
                    // after the body: nothing leaks into the next declaration.
                    self.scope_vars.push(Vec::new());
                    let mut bounds = param_array_bounds.iter_mut().peekable();
                    let mut index = 0;
                    let mut param = params.as_deref();
                    while let Some(current) = param {
                        self.check_param_typeof_operands(current);
                        if current.par_type.is_some() {
                            while bounds.peek().is_some_and(|(i, _)| *i == index) {
                                let (_, bound) = bounds.next().unwrap();
                                self.check_expr(bound);
                            }
                            index += 1;
                        }
                        self.add_param_to_scope(current);
                        param = current.next.as_deref();
                    }
                    if let Some(tail) = typed_variadic.as_ref() {
                        let element = (*tail.par_type).clone();
                        let mut view = element.clone();
                        view.is_pointer = true;
                        view.is_array = false;
                        view.subtype = Some(Box::new(element));
                        if let Some(scope) = self.scope_vars.last_mut() {
                            scope.push((tail.name.clone(), view, false, None, None));
                        }
                    }
                    // Labels are function-scoped, so the frame lives for the
                    // whole body and is decided when it ends.
                    self.label_frames.push(LabelFrame::default());
                    self.check_stmt(b);
                    self.finish_label_scope();
                    self.scope_vars.pop();
                    self.reconcile_throws(d.name.as_deref(), d.line, d.col);
                    self.try_depth = old_depth;
                    self.uncaught_throws = old_uncaught;
                    self.thrown = old_thrown;
                    self.throws_ann = old_ann;
                    self.current_return_type = old_ret;
                    self.current_function_noreturn = old_noreturn;
                    self.current_typed_variadic = old_typed_variadic;
                    self.current_method = old;
                } else {
                    self.scope_vars.push(Vec::new());
                    let mut param = params.as_deref();
                    while let Some(current) = param {
                        self.check_param_typeof_operands(current);
                        self.add_param_to_scope(current);
                        param = current.next.as_deref();
                    }
                    self.scope_vars.pop();
                }
            }
            AstDeclData::Variable {
                name_span,
                var_type,
                init,
                next,
                is_const,
                is_constexpr,
                is_static,
                is_extern,
                ..
            } => {
                let nonautomatic = *is_static || *is_extern || self.scope_vars.len() == 1;
                // C 6.9p2: register declares an automatic object, so it is
                // invalid at file scope (clang/lib/Sema/SemaDecl.cpp 7935-7943,
                // `err_typecheck_sclass_fscope`; Clang anchors the diagnostic
                // at the identifier). The top-level frame is the only one open
                // at len == 1.
                if decl_is_register && self.scope_vars.len() == 1 {
                    self.check_error_over(
                        d.line,
                        d.col,
                        d.end_line,
                        d.end_col,
                        "illegal storage class on file-scoped variable",
                    );
                }
                if let Some(ty) = var_type.as_deref_mut() {
                    self.resolve_range_temporary(d.name.as_deref(), ty);
                    self.check_typeof_operands(ty);
                    if nonautomatic && self.is_task_outcome_type(ty) {
                        self.check_error(
                            d.line,
                            d.col,
                            "NPTaskOutcome requires automatic local storage",
                        );
                    }
                    if self.is_task_outcome_array(ty) {
                        self.check_error(d.line, d.col, "NPTaskOutcome cannot be an array element");
                    } else if !self.is_task_outcome_type(ty) && self.contains_task_outcome_type(ty)
                    {
                        self.check_error(
                            d.line,
                            d.col,
                            "NPTaskOutcome cannot appear inside another variable type",
                        );
                    }
                }
                self.check_array_bounds(var_type.as_deref_mut());
                let mut head_type = var_type.as_deref().cloned();
                if *is_const {
                    if let Some(mut base) = head_type.as_mut() {
                        while (base.is_pointer || base.is_array) && base.subtype.is_some() {
                            base = base.subtype.as_deref_mut().unwrap();
                        }
                        base.is_const = true;
                    }
                }
                // Unused family: record BEFORE the initializer is walked, so a
                // self-reference in a nested scope sees the record exist.
                if let Some(ref name) = d.name {
                    if !maybe_unused
                        && !d
                            .attributes
                            .iter()
                            .any(|a| matches!(a.trim(), "unused" | "__unused__"))
                    {
                        self.note_local_decl_span(name, d.line, d.col, d.end_col, *name_span);
                    }
                }
                // Type arguments on a class that declares none are silently
                // erased (no monomorphization, no element type checking).
                if let Some(ref t) = head_type {
                    self.note_type_use(t);
                    self.warn_if_erased_generics(t, d.line, d.col);
                    self.check_generic_bounds_instantiation(t, d.line, d.col);
                }
                let mut binding = None;
                if let Some(ref name) = d.name {
                    // Reserved compiler/runtime names the -eh desugar assigns
                    // but never declares (the _N-suffixed temporaries ARE
                    // desugar-declared and stay legal). A user re-declaration
                    // would collide with the runtime global at link time.
                    if matches!(
                        name.as_str(),
                        "__tuzo_eh_flag"
                            | "__tuzo_eh_val"
                            | "__tuzo_eh_isa"
                            | "__tuzo_exception_value"
                            | "__tuzo_exception_buf"
                    ) {
                        self.check_error_over(d.line, d.col, d.end_line, d.end_col, &format!(
                            "'{}' is reserved for the exception runtime (-eh); use a different name",
                            name));
                    }
                    let bound = head_type
                        .as_ref()
                        .and_then(|ty| self.bind_local_typedef(ty));
                    if let Some(scope) = self.scope_vars.last_mut() {
                        if !scope.iter().any(|(n, _, _, _, _)| n == name) {
                            let t = bound
                                .or_else(|| head_type.clone())
                                .unwrap_or_else(|| AstType::new(TypePrim::Int));
                            binding = Some(scope.len());
                            scope.push((name.clone(), t, decl_is_register, None, None));
                        }
                    }
                }
                if let Some(ref mut i) = init {
                    if let Some(ty) = head_type.as_ref().filter(|ty| self.wall && ty.is_array) {
                        if !matches!(&i.data, AstExprData::InitList(items) if matches!(items.as_slice(), [zero] if matches!(zero.data, AstExprData::Int(0))))
                        {
                            walk_array_initializer(ty, i, |event| {
                                let ArrayInitEvent::MissingBraces { first, last } = event else {
                                    return;
                                };
                                if first.line == 0 || first.col == 0 || last.end_col == 0 {
                                    return;
                                }
                                let (file, line) = self.resolve_line(first.line);
                                let (end_file, end_line) = self.resolve_line(last.end_line);
                                let message = "suggest braces around initialization of subobject [-Wmissing-braces]";
                                self.record(
                                    Severity::Warning,
                                    first.line,
                                    first.col,
                                    None,
                                    message,
                                );
                                if file == end_file && (end_line, last.end_col) > (line, first.col)
                                {
                                    let diagnostic = self.diagnostics.last_mut().unwrap();
                                    diagnostic.end_line = Some(end_line);
                                    diagnostic.end_col = Some(last.end_col);
                                    diagnostic.hint = Some((first.col, "{".into()));
                                    diagnostic.end_hint = Some("}".into());
                                }
                            });
                        }
                    }
                    let init_ty = self.check_value_expr(i);
                    if let Some(target) = head_type.as_ref().filter(|_| *is_constexpr) {
                        self.check_and_record_constexpr(binding, target, i);
                    }
                    // `__auto_type` (eh desugar's hoisted expression temp,
                    // `__tuzo_eh_tmp_N`): GNU semantics — infer the declared
                    // type from the initializer. An init the checker cannot
                    // type falls back to `id` (universal object), never the
                    // scalar-ish marker; mismatch checks are superseded.
                    let is_auto = head_type.as_ref().map_or(false, |t| {
                        t.prim == TypePrim::Named && t.name.as_deref() == Some("__auto_type")
                    });
                    if is_auto {
                        let derived = init_ty
                            .clone()
                            .unwrap_or_else(|| AstType::new(TypePrim::Id));
                        if let (Some(scope), Some(ref name)) =
                            (self.scope_vars.last_mut(), d.name.as_ref())
                        {
                            for (n, t, _, _, _) in scope.iter_mut() {
                                if n == name.as_str() {
                                    *t = derived;
                                    break;
                                }
                            }
                        }
                    } else if let (Some(vt), Some(it)) = (var_type.as_deref(), init_ty.as_ref()) {
                        if let Some(target) = &head_type {
                            self.check_initializer_pointer_qualifiers(target, i);
                        }
                        let declared_complex = Self::is_complex_type(vt);
                        if !declared_complex && it.is_complex && Self::is_real_scalar(vt) {
                            self.check_warning_over(d.line, d.col, d.end_line, d.end_col, &format!(
                                "initialization of real type from complex value discards the imaginary part ('{}' = '{}')",
                                Self::type_desc(vt), Self::type_desc(it)));
                        }
                        // Pointer/object vs scalar mismatch: `int v = [m
                        // objectAtIndex:0]` used to slip through because both
                        // sides were "unknown" before generic substitution.
                        // Now the substituted return type is concrete.
                        if let Some(m) = self.init_ptr_scalar_mismatch(vt, it, i) {
                            self.check_error_over(d.line, d.col, d.end_line, d.end_col, m);
                        }
                        // Bare → specialized generic assignment: safe at the
                        // machine level (layout-identical) but the element
                        // type is unchecked — warn (clang-style), -Werror
                        // upgrades.
                        if let Some(m) = self.init_generic_erasure_warning(vt, it) {
                            self.check_warning_over(d.line, d.col, d.end_line, d.end_col, &m);
                        }
                    }
                }
                // Comma-declarator chain: `T a = 1, *b = &a;` — the parser chains
                // subsequent declarators in `next`, each with its own `var_type`
                // (since the pointer-declarator-list fix). Only the head used to
                // be registered, so in `Point p1 = {1,2}, p2 = {1,2};` the checker
                // never learned `p2`'s type and the `==` value-struct rewrite
                // silently skipped it, leaving raw `p1 == p2` for the C compiler.
                let mut cur = next.as_deref_mut();
                while let Some(nd) = cur {
                    self.check_standard_attribute_arguments(
                        &nd.std_attributes,
                        (nd.line, nd.col, nd.end_line, nd.end_col),
                    );
                    let mut tail: Option<&mut AstDecl> = None;
                    if let AstDeclData::Variable {
                        name_span,
                        var_type: vt,
                        init: ni,
                        next: nn,
                        ..
                    } = &mut nd.data
                    {
                        if let Some(ty) = vt.as_deref_mut() {
                            self.check_typeof_operands(ty);
                        }
                        self.check_array_bounds(vt.as_deref_mut());
                        let mut binding = None;
                        if let Some(ref name) = nd.name {
                            if !maybe_unused
                                && !Self::has_maybe_unused(&nd.std_attributes)
                                && !nd
                                    .attributes
                                    .iter()
                                    .any(|a| matches!(a.trim(), "unused" | "__unused__"))
                            {
                                self.note_local_decl_span(
                                    name, nd.line, nd.col, nd.end_col, *name_span,
                                );
                            }
                            let ty = vt.as_deref().or(head_type.as_ref());
                            let bound = ty.and_then(|ty| self.bind_local_typedef(ty));
                            if let Some(scope) = self.scope_vars.last_mut() {
                                if !scope.iter().any(|(n, _, _, _, _)| n == name) {
                                    let t = bound
                                        .or_else(|| ty.cloned())
                                        .unwrap_or_else(|| AstType::new(TypePrim::Int));
                                    binding = Some(scope.len());
                                    scope.push((name.clone(), t, decl_is_register, None, None));
                                }
                            }
                        }
                        if let Some(ref mut i) = ni {
                            self.check_value_expr(i);
                            if *is_constexpr {
                                if let Some(target) = vt.as_deref().or(head_type.as_ref()) {
                                    self.check_and_record_constexpr(binding, target, i);
                                }
                            }
                            if let Some(target) = vt.as_deref() {
                                self.check_initializer_pointer_qualifiers(target, i);
                            }
                        }
                        tail = nn.as_deref_mut();
                    }
                    cur = tail;
                }
            }
            AstDeclData::Aggregate {
                fields,
                is_union,
                is_forward,
            } => {
                if !*is_forward {
                    self.check_aggregate_typeof_operands(fields);
                    if let Some(tag) = &d.name {
                        self.note_aggregate_fields(tag, *is_union, fields);
                    }
                }
            }
            AstDeclData::Typedef {
                alias_span,
                aliased_type,
                struct_fields,
            } => {
                if !struct_fields.is_empty() {
                    self.check_aggregate_typeof_operands(struct_fields);
                    if let Some(ty) = aliased_type.as_deref() {
                        if let Some(tag) = &ty.name {
                            self.note_aggregate_fields(
                                tag,
                                ty.tag == TagKind::Union,
                                struct_fields,
                            );
                        }
                    }
                }
                if let Some(ty) = aliased_type.as_deref_mut() {
                    self.check_typeof_operands(ty);
                }
                self.check_array_bounds(aliased_type.as_deref_mut());
                // `unused typedef` (`-Wunused-local-typedef`): clang reports
                // block-scope aliases only, so a file-scope typedef (no open
                // frame) is never a candidate. The verdict comes when the
                // enclosing block ends (`finish_local_scope`).
                if self.local_typedefs.is_empty() {
                    return;
                }
                let Some(ref name) = d.name else { return };
                let ty = aliased_type.as_deref().map(|ty| {
                    self.note_type_use(ty);
                    self.bind_local_typedef(ty)
                        .unwrap_or_else(|| self.qualifier_conversion_type(ty))
                });
                // Columns are already source columns (the parser remaps them)
                // and the line stays a flattened-buffer line for `record` to
                // resolve. When the alias sits on a later source line than the
                // `typedef` keyword (multi-line `struct {…} Alias;`), the
                // declaration's LAST line is where the alias is.
                let mut line = d.line;
                let col = match alias_span {
                    Some(sp) => {
                        if let Some(ref sm) = self.source_map {
                            if !sm.is_empty() {
                                let (file, real) = sm.locate(d.line);
                                if !file.is_empty() && sp.start_line != real {
                                    line = d.end_line;
                                }
                            }
                        }
                        sp.start_col as usize
                    }
                    None => d.col,
                };
                if let Some(frame) = self.local_typedefs.last_mut() {
                    frame.push(LocalTypedef {
                        name: name.clone(),
                        ty,
                        line,
                        col,
                        used: maybe_unused || name.starts_with("__"),
                    });
                }
            }
            AstDeclData::Class {
                methods,
                ivars,
                impl_vars,
                ..
            } => {
                self.check_field_attribute_arguments(ivars);
                // Clang SemaDeclObjC.cpp, ActOnFinishObjCImplementation preserves file scope.
                for member in impl_vars {
                    if matches!(
                        member.data,
                        AstDeclData::Variable {
                            is_static: true,
                            ..
                        }
                    ) {
                        self.check_decl(member);
                    }
                }
                let old = self.current_class.clone();
                self.current_class = d.name.clone();
                for m in methods {
                    self.check_decl(m);
                }
                self.current_class = old;
            }
            AstDeclData::Method {
                body,
                params,
                is_class_method,
                throws,
                return_type,
                typed_variadic,
                ..
            } => {
                if let Some(ref mut b) = body {
                    let old = self.current_method.clone();
                    let old_is_class = self.current_method_is_class;
                    let old_receiver_const = std::mem::replace(
                        &mut self.current_method_receiver_const,
                        !*is_class_method
                            && d.attributes.iter().any(|a| a == "__tuzo_receiver_const"),
                    );
                    let old_locals = std::mem::take(&mut self.shadowed_locals);
                    let old_ann = std::mem::replace(
                        &mut self.throws_ann,
                        Self::throws_state(throws.as_deref()),
                    );
                    let old_thrown = std::mem::take(&mut self.thrown);
                    let old_uncaught = std::mem::take(&mut self.uncaught_throws);
                    let old_depth = std::mem::replace(&mut self.try_depth, 0);
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_ref().map(|t| (**t).clone()),
                    );
                    let old_noreturn = std::mem::replace(
                        &mut self.current_function_noreturn,
                        d.name
                            .as_ref()
                            .is_some_and(|name| self.noreturn_functions.contains(name)),
                    );
                    let old_typed_variadic = std::mem::replace(
                        &mut self.current_typed_variadic,
                        typed_variadic
                            .as_ref()
                            .map(|tail| (d.line, tail.name.clone(), (*tail.par_type).clone())),
                    );
                    self.current_method = d.name.clone();
                    self.current_method_is_class = *is_class_method;
                    // Fresh frame for this method's params, popped after the
                    // body — a later method reusing the parameter name
                    // (`other` in NPString vs NPMutableArray) must resolve
                    // its OWN declared type, not the first declarer's.
                    self.scope_vars.push(Vec::new());
                    self.add_params_to_scope(params);
                    if let Some(tail) = typed_variadic.as_ref() {
                        let element = (*tail.par_type).clone();
                        let mut view = element.clone();
                        view.is_pointer = true;
                        view.is_array = false;
                        view.subtype = Some(Box::new(element));
                        if let Some(scope) = self.scope_vars.last_mut() {
                            scope.push((tail.name.clone(), view, false, None, None));
                        }
                        self.shadowed_locals.push(tail.name.clone());
                    }
                    // `self` enters the frame with its REAL type so the
                    // assignment family sees `self = [super init]` as an
                    // object join, not an int ← pointer conversion (the
                    // implied-list fallback answers `int` — the TOMLEditor
                    // regression). Instance methods: instancetype; class
                    // methods: the class object itself.
                    if let Some(scope) = self.scope_vars.last_mut() {
                        if !scope.iter().any(|(n, _, _, _, _)| n == "self") {
                            let self_ty = if *is_class_method {
                                let mut t = AstType::new(TypePrim::Named);
                                t.name = self.current_class.clone();
                                t
                            } else if self.current_method_receiver_const {
                                let mut base = AstType::new(TypePrim::Named);
                                base.name = self.current_class.clone();
                                let mut pointer = base.clone();
                                base.is_const = true;
                                pointer.is_pointer = true;
                                pointer.subtype = Some(Box::new(base));
                                pointer
                            } else {
                                AstType::new(TypePrim::Instancetype)
                            };
                            scope.push(("self".to_string(), self_ty, false, None, None));
                        }
                    }
                    if params.is_some() {
                        let mut p = params.as_ref().map(|b| &**b);
                        while let Some(param) = p {
                            if let Some(ref name) = param.name {
                                if !self.shadowed_locals.contains(name) {
                                    self.shadowed_locals.push(name.clone());
                                }
                            }
                            p = param.next.as_ref().map(|n| &**n);
                        }
                    }
                    Self::collect_decl_names_stmt(b, &mut self.shadowed_locals);
                    self.label_frames.push(LabelFrame::default());
                    self.check_stmt(b);
                    self.finish_label_scope();
                    self.scope_vars.pop();
                    self.reconcile_throws(d.name.as_deref(), d.line, d.col);
                    self.try_depth = old_depth;
                    self.uncaught_throws = old_uncaught;
                    self.thrown = old_thrown;
                    self.throws_ann = old_ann;
                    self.current_return_type = old_ret;
                    self.current_function_noreturn = old_noreturn;
                    self.current_typed_variadic = old_typed_variadic;
                    self.shadowed_locals = old_locals;
                    self.current_method = old;
                    self.current_method_is_class = old_is_class;
                    self.current_method_receiver_const = old_receiver_const;
                }
            }
            _ => {}
        }
    }

    /// Resolve a switch subject's static type to an enum whose member list
    /// this TU can see. Returns the spelling used in diagnostics (the alias
    /// or tag the type node carries) plus that enum's members. `None` keeps
    /// every non-enum or unknown-enum subject silent.
    fn visible_enum_members(&self, expr: &AstExpr) -> Option<(String, Vec<String>)> {
        let name = expr.expr_type.as_ref().and_then(|t| t.name.clone())?;
        // Member list: three spellings reach here. (1) `enum Color c` — the
        // type node carries the tag. (2) `typedef enum {Up, Down} Direction;`
        // — the PARSER rewrites this to a plain Enum decl named `Direction`
        // (parse_typedef's Enum branch sets the alias as the decl name), so
        // the elaborated AstDeclData::Enum is keyed by the alias itself and
        // the variable's type node just spells `Direction`. (3) a typedef
        // alias of a separately-named tag — resolved through enum_alias_tags.
        // Lookup is by name, tag-agnostic: a struct/typedef can never share
        // the key with an enum member table entry because collect_enums only
        // inserts from Enum decls.
        let members = self.enum_members.get(&name).cloned().or_else(|| {
            self.enum_alias_tags
                .get(&name)
                .and_then(|tag| self.enum_members.get(tag).cloned())
        })?;
        if members.is_empty() {
            return None;
        }
        Some((name, members))
    }

    /// Report the members a qualifying switch fails to cover. Callers have
    /// already established that every label is a known member constant and
    /// that no `default:` arm exists.
    fn report_missing_enum_members(
        &mut self,
        subject: &AstExpr,
        name: &str,
        members: &[String],
        covered: &[String],
    ) {
        let missing: Vec<&String> = members.iter().filter(|m| !covered.contains(m)).collect();
        if missing.is_empty() {
            return;
        }
        let list = missing
            .iter()
            .map(|m| format!("'{}'", m))
            .collect::<Vec<_>>()
            .join(", ");
        self.check_error_over(subject.line, subject.col, subject.end_line, subject.end_col, &format!(
            "switch over enum '{}' does not cover member(s): {} — add the missing case(s) or a default arm",
            name, list));
    }

    /// Enum exhaustiveness for a plain-C `switch` (pattern arms are lowered
    /// to goto/if by the pattern pass BEFORE the checker runs, so any
    /// `Switch` node that reaches here is an ordinary C switch whose cases
    /// are constant expressions).
    ///
    /// Fires only when the subject's static type is an enum this TU can see
    /// the member list of (tag decl, or typedef alias → tag), every label is
    /// a plain `VarRef` naming a known member, and there is no `default:`.
    /// Anything else — scalars, `id`, enums declared only in a `#include`d C
    /// header, an integer literal / macro / expression label — stays silent:
    /// same conservative direction as the rest of this checker (a missed
    /// exhaustiveness costs nothing; a false one rejects legal C). A
    /// `default:` arm opts out, exactly like C's `-Wswitch`.
    fn outcome_if_predicate<'a>(&self, cond: &'a AstExpr) -> Option<(&'a str, u8, u8)> {
        fn unparen(mut expr: &AstExpr) -> &AstExpr {
            while let AstExprData::Paren(inner) = &expr.data {
                expr = inner;
            }
            expr
        }

        let AstExprData::Binary { op, left, right } = &unparen(cond).data else {
            return None;
        };
        if !matches!(op, 12 | 13) {
            return None;
        }
        [
            (unparen(left), unparen(right)),
            (unparen(right), unparen(left)),
        ]
        .into_iter()
        .find_map(|(send, tag)| {
            let AstExprData::MsgSend {
                receiver,
                selector,
                args,
                ..
            } = &send.data
            else {
                return None;
            };
            let AstExprData::VarRef { name, .. } = &unparen(receiver).data else {
                return None;
            };
            if selector != "kind"
                || !args.is_empty()
                || !receiver
                    .expr_type
                    .as_deref()
                    .is_some_and(|ty| self.is_task_outcome_type(ty))
            {
                return None;
            }
            let AstExprData::VarRef { name: tag, .. } = &tag.data else {
                return None;
            };
            if self.lookup_scope_var_type(tag).is_some() {
                return None;
            }
            let state = match tag.as_str() {
                "NPTaskSucceeded" => 0b001,
                "NPTaskFailed" => 0b010,
                "NPTaskCancelled" => 0b100,
                _ => return None,
            };
            let remaining = 0b111 ^ state;
            Some(if *op == 12 {
                (name.as_str(), state, remaining)
            } else {
                (name.as_str(), remaining, state)
            })
        })
    }

    fn check_outcome_switch_access(&mut self, expr: &AstExpr, body: &AstStmt) {
        let AstExprData::MsgSend {
            receiver,
            selector,
            args,
            ..
        } = &expr.data
        else {
            return;
        };
        let AstExprData::VarRef { name, .. } = &receiver.data else {
            return;
        };
        if selector != "kind"
            || !args.is_empty()
            || !receiver
                .expr_type
                .as_deref()
                .is_some_and(|ty| self.is_task_outcome_type(ty))
        {
            return;
        }
        let AstStmtData::Compound(stmts) = &body.data else {
            return;
        };
        let mut incoming = 0;
        for mut stmt in stmts {
            loop {
                match &stmt.data {
                    AstStmtData::Case { value, body } => {
                        incoming |= match &value.data {
                            AstExprData::VarRef { name, .. }
                                if self.lookup_scope_var_type(name).is_none() =>
                            {
                                match name.as_str() {
                                    "NPTaskSucceeded" => 0b001,
                                    "NPTaskFailed" => 0b010,
                                    "NPTaskCancelled" => 0b100,
                                    _ => 0b111,
                                }
                            }
                            _ => 0b111,
                        };
                        stmt = body;
                    }
                    AstStmtData::Default(body) => {
                        incoming = 0b111;
                        stmt = body;
                    }
                    _ => break,
                }
            }
            // A declaration at switch scope can shadow the receiver or an enumerator.
            if matches!(stmt.kind, AstStmtKind::Decl | AstStmtKind::Attributed) {
                break;
            }
            incoming = self.check_outcome_case_stmt(stmt, name, incoming);
        }
    }

    fn check_outcome_case_stmt(&mut self, stmt: &AstStmt, name: &str, incoming: u8) -> u8 {
        match &stmt.data {
            AstStmtData::Compound(stmts) => {
                let mut state = incoming;
                for stmt in stmts {
                    if matches!(stmt.kind, AstStmtKind::Decl | AstStmtKind::Attributed) {
                        self.check_outcome_case_stmt(stmt, name, state);
                        return 0b111;
                    }
                    state = self.check_outcome_case_stmt(stmt, name, state);
                }
                state
            }
            AstStmtData::Decl(decl) => {
                if decl.name.as_deref() != Some(name) {
                    if let AstDeclData::Variable {
                        init: Some(init), ..
                    } = &decl.data
                    {
                        self.check_outcome_case_expr(init, name, incoming);
                    }
                }
                0b111
            }
            AstStmtData::Expr(expr) => {
                if self.check_outcome_case_expr(expr, name, incoming) {
                    incoming
                } else {
                    0b111
                }
            }
            AstStmtData::Return(expr) | AstStmtData::Throw(expr) => {
                if let Some(expr) = expr {
                    self.check_outcome_case_expr(expr, name, incoming);
                }
                0
            }
            _ => 0b111,
        }
    }

    fn check_outcome_case_expr(&mut self, expr: &AstExpr, name: &str, incoming: u8) -> bool {
        match &expr.data {
            AstExprData::Paren(inner) => self.check_outcome_case_expr(inner, name, incoming),
            AstExprData::Int(_) | AstExprData::Bool(_) => true,
            AstExprData::MsgSend {
                receiver,
                selector,
                args,
                ..
            } if args.is_empty()
                && matches!(&receiver.data, AstExprData::VarRef { name: recv, .. } if recv == name)
                && receiver
                    .expr_type
                    .as_deref()
                    .is_some_and(|ty| self.is_task_outcome_type(ty)) =>
            {
                let (valid, required) = match selector.as_str() {
                    "value" if expr.expr_type.is_some() => (0b001, "NPTaskSucceeded"),
                    "exception" => (0b010, "NPTaskFailed"),
                    _ => return selector == "kind",
                };
                if incoming != 0 && incoming & valid == 0 {
                    self.check_error_over(
                        expr.line,
                        expr.col,
                        expr.end_line,
                        expr.end_col,
                        &format!("NPTaskOutcome '{selector}' accessor requires {required}"),
                    );
                }
                true
            }
            _ => false,
        }
    }

    fn check_switch_exhaustiveness(&mut self, expr: &AstExpr, body: &AstStmt) {
        let outcome_kind = matches!(&expr.data, AstExprData::MsgSend { receiver, selector, args, .. }
            if selector == "kind" && args.is_empty()
                && receiver.expr_type.as_deref().is_some_and(|ty| self.is_task_outcome_type(ty)));
        let (name, members) = if outcome_kind {
            (
                "NPTaskOutcomeKind".to_owned(),
                ["NPTaskSucceeded", "NPTaskFailed", "NPTaskCancelled"]
                    .map(str::to_owned)
                    .to_vec(),
            )
        } else if let Some(visible) = self.visible_enum_members(expr) {
            visible
        } else {
            return;
        };

        // Collect the case labels of THIS switch: the body's top-level
        // Case/Default statements. Case bodies are NOT descended into — a
        // nested switch lives inside an arm's body and its labels belong to
        // that inner switch.
        let mut has_default = false;
        let mut covered: Vec<String> = Vec::new();
        let mut all_recognized = true;
        fn walk(
            body: &AstStmt,
            members: &[String],
            covered: &mut Vec<String>,
            has_default: &mut bool,
            all_recognized: &mut bool,
            outcome_kind: bool,
        ) {
            match &body.data {
                AstStmtData::Case { value, body } => {
                    match &value.data {
                        AstExprData::VarRef { name, .. } if members.iter().any(|m| m == name) => {
                            covered.push(name.clone());
                        }
                        _ => {
                            // A constant expression (int literal, `A | B`, a
                            // macro) — member identity is not provable here.
                            *all_recognized = false;
                        }
                    }
                    if outcome_kind {
                        walk(
                            body,
                            members,
                            covered,
                            has_default,
                            all_recognized,
                            outcome_kind,
                        );
                    }
                }
                AstStmtData::Default(_) => {
                    *has_default = true;
                }
                AstStmtData::Compound(v) => {
                    for s in v {
                        walk(
                            s,
                            members,
                            covered,
                            has_default,
                            all_recognized,
                            outcome_kind,
                        );
                    }
                }
                _ => {}
            }
        }
        walk(
            body,
            &members,
            &mut covered,
            &mut has_default,
            &mut all_recognized,
            outcome_kind,
        );

        if has_default || !all_recognized {
            return;
        }
        if outcome_kind {
            let missing = members
                .iter()
                .filter(|member| !covered.contains(member))
                .map(|member| format!("'{member}'"))
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                self.check_warning_over(
                    expr.line,
                    expr.col,
                    expr.end_line,
                    expr.end_col,
                    format!(
                        "switch over enum '{name}' does not cover member(s): {}",
                        missing.join(", ")
                    ),
                );
            }
        } else {
            self.report_missing_enum_members(expr, &name, &members, &covered);
        }
    }

    /// Conservative enum exhaustiveness for a `SwitchPat`.
    ///
    /// The pattern pass (pipeline Step 3.95) lowers every `SwitchPat` to
    /// goto/if before the checker runs, in both `transpile` and
    /// `analyze_document`, so this normally has nothing to do. It exists so
    /// the rule stays attached to the node itself: if a future pass-order
    /// change lets a pattern switch through, the checker must not silently
    /// accept a missing enum member.
    ///
    /// Same conservative gate as [`Self::check_switch_exhaustiveness`]: all
    /// arms must be `Const` expressions that are plain `VarRef`s naming known
    /// members, none may carry a `when` guard, and there must be no
    /// `default:`. Type bindings, dangling comparisons, object literals,
    /// guards, and other constant expressions are all "not provable" and
    /// stay silent.
    fn check_switch_pat_exhaustiveness(
        &mut self,
        expr: &AstExpr,
        arms: &[AstArm],
        has_default: bool,
    ) {
        if has_default {
            return;
        }
        let Some((name, members)) = self.visible_enum_members(expr) else {
            return;
        };
        let mut covered: Vec<String> = Vec::new();
        for arm in arms {
            if arm.guard.is_some() {
                return;
            }
            match &arm.pattern {
                AstPattern::Const(value) => match &value.data {
                    AstExprData::VarRef { name, .. } if members.iter().any(|m| m == name) => {
                        covered.push(name.clone());
                    }
                    _ => return,
                },
                AstPattern::Cond(_) | AstPattern::Bind { .. } => return,
            }
        }
        self.report_missing_enum_members(expr, &name, &members, &covered);
    }

    /// Collect enum member tables and typedef→enum-tag aliases from the
    /// unit (first pass, before any body is checked). Recurses into
    /// namespaces and class bodies so an enum declared inside either still
    /// participates in exhaustiveness.
    fn collect_enums(&mut self, decl: &AstDecl) {
        match &decl.data {
            AstDeclData::Enum {
                members,
                values,
                underlying,
                underlying_line,
                underlying_col,
                underlying_end_line,
                underlying_end_col,
                is_forward,
                ..
            } => {
                if *is_forward && underlying.is_none() {
                    if let Some(tag) = &decl.name {
                        self.enum_plain_tags.insert(tag.clone());
                    }
                }
                if let Some(tag) = &decl.name {
                    self.enum_members.insert(tag.clone(), members.clone());
                }
                if let Some(ut) = underlying {
                    if ut.is_atomic || ut.is_atomic_type {
                        self.check_error_over(
                            *underlying_line,
                            *underlying_col,
                            *underlying_end_line,
                            *underlying_end_col,
                            "'_Atomic' qualifier ignored; operations involving the enumeration type will be non-atomic",
                        );
                    } else if ut.is_bitint {
                        // 6.7.3.3p5: a bit-precise integer type is integral but
                        // explicitly excluded; clang words this separately from
                        // the non-integral case.
                        let msg = format!(
                            "'{}' is an invalid underlying type",
                            Self::underlying_display(ut)
                        );
                        self.check_error_over(
                            *underlying_line,
                            *underlying_col,
                            *underlying_end_line,
                            *underlying_end_col,
                            &msg,
                        );
                    } else if !Self::is_integral_underlying(ut, &self.typedef_alias_types) {
                        let msg = format!(
                            "non-integral type '{}' is an invalid underlying type",
                            Self::type_display(ut)
                        );
                        self.check_error_over(
                            *underlying_line,
                            *underlying_col,
                            *underlying_end_line,
                            *underlying_end_col,
                            &msg,
                        );
                    } else {
                        // `const` / `volatile` are ignored on the underlying
                        // type (clang warns, then proceeds); drop them so the
                        // stored type is the real integer type.
                        let mut clean = (**ut).clone();
                        clean.is_const = false;
                        clean.is_volatile = false;
                        if let Some(tag) = &decl.name {
                            // 6.7.3.3p8: an enumeration either has a fixed
                            // underlying type throughout or never does.
                            if self.enum_plain_tags.contains(tag) {
                                self.check_error_over(
                                    decl.line,
                                    decl.col,
                                    decl.end_line,
                                    decl.end_col,
                                    "enumeration previously declared with nonfixed underlying type",
                                );
                            } else if let Some(prev) = self.enum_underlyings.get(tag).cloned() {
                                if !Self::same_underlying_type(
                                    &prev,
                                    &clean,
                                    &self.typedef_alias_types,
                                    0,
                                ) {
                                    let msg = format!(
                                        "enumeration redeclared with different underlying type '{}' (was '{}')",
                                        Self::underlying_display(&clean),
                                        Self::underlying_display(&prev)
                                    );
                                    self.check_error_over(
                                        decl.line,
                                        decl.col,
                                        decl.end_line,
                                        decl.end_col,
                                        &msg,
                                    );
                                }
                            } else {
                                self.enum_underlyings.insert(tag.clone(), clean.clone());
                            }
                        }
                        for m in members {
                            self.enum_const_types.insert(m.clone(), clean.clone());
                        }
                        // Enumerator values must be representable in the
                        // underlying type (6.7.3.3). Only folded values can be
                        // judged here; `sizeof`-dependent members stay opaque.
                        if let Some((bits, unsigned)) =
                            Self::underlying_integer_shape(&clean, &self.typedef_alias_types)
                        {
                            for v in values.iter() {
                                if let AstExprData::Int(val) = &v.data {
                                    let source_unsigned =
                                        v.expr_type.as_deref().is_some_and(|ty| {
                                            ty.is_unsigned || ty.prim == TypePrim::Unsigned
                                        });
                                    if !Self::enum_value_fits(*val, source_unsigned, bits, unsigned)
                                    {
                                        let msg = format!(
                                            "enumerator value {} is not representable in the underlying type '{}'",
                                            val,
                                            Self::underlying_display(&clean)
                                        );
                                        self.check_error_over(
                                            v.line, v.col, v.end_line, v.end_col, &msg,
                                        );
                                    }
                                }
                            }
                        }
                    }
                } else if let Some(tag) = &decl.name {
                    // Plain enum: record the tag so a later fixed form is
                    // rejected, and reject it here if an earlier declaration
                    // fixed the underlying type.
                    if self.enum_underlyings.contains_key(tag) {
                        self.check_error_over(
                            decl.line,
                            decl.col,
                            decl.end_line,
                            decl.end_col,
                            "enumeration previously declared with fixed underlying type",
                        );
                    } else {
                        self.enum_plain_tags.insert(tag.clone());
                    }
                }
                // Fold member values (parser guarantees a value per member —
                // explicit `= N` or the implicit increment). Only integer
                // literals fold; expression-valued members stay unmapped and
                // the duplicate check stays silent for them.
                for (m, v) in members.iter().zip(values.iter()) {
                    if let AstExprData::Int(val) = &v.data {
                        self.enum_member_values.insert(m.clone(), *val);
                    }
                }
            }
            AstDeclData::Typedef {
                aliased_type: Some(at),
                ..
            } => {
                if at.tag == TagKind::Enum {
                    if let (Some(alias), Some(tag)) = (&decl.name, &at.name) {
                        self.enum_alias_tags.insert(alias.clone(), tag.clone());
                    }
                }
            }
            AstDeclData::Namespace(inner) => {
                for d in inner {
                    self.collect_enums(d);
                }
            }
            AstDeclData::Class {
                methods, impl_vars, ..
            } => {
                for m in methods {
                    self.collect_enums(m);
                }
                for v in impl_vars {
                    self.collect_enums(v);
                }
            }
            _ => {}
        }
    }

    /// Collect the tables `_Atomic` applied-type validation needs: what type
    /// each file-scope typedef alias names, and which aggregate tags have a
    /// body vs only a forward declaration. Block-scope aliases/aggregates are
    /// deliberately not tracked — a missed diagnostic is acceptable, a false
    /// one is not.
    fn collect_atomic_type_tables(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            match &decl.data {
                AstDeclData::Aggregate {
                    fields, is_forward, ..
                } => {
                    if let Some(name) = &decl.name {
                        if *is_forward {
                            self.incomplete_aggregates.insert(name.clone());
                        } else {
                            self.defined_aggregates.insert(name.clone());
                        }
                    }
                    self.collect_atomic_type_tables(fields);
                }
                AstDeclData::Typedef {
                    aliased_type,
                    struct_fields,
                    ..
                } => {
                    // `typedef struct Tag { … } Alias;` carries the tag's
                    // BODY here, not in a separate Aggregate decl — the tag is
                    // complete even though no Aggregate node exists.
                    if !struct_fields.is_empty() {
                        if let Some(at) = aliased_type {
                            if at.is_struct {
                                if let Some(tag) = &at.name {
                                    self.defined_aggregates.insert(tag.clone());
                                }
                            }
                        }
                    }
                    if let (Some(alias), Some(at)) = (&decl.name, aliased_type) {
                        self.typedef_alias_types
                            .entry(alias.clone())
                            .or_insert_with(|| (**at).clone());
                    }
                    self.collect_atomic_type_tables(struct_fields);
                }
                AstDeclData::Namespace(inner) => self.collect_atomic_type_tables(inner),
                AstDeclData::Class {
                    methods,
                    ivars,
                    properties,
                    impl_vars,
                    ..
                } => {
                    if let Some(class_name) = &decl.name {
                        for ivar in ivars {
                            if let AstDeclData::Ivar {
                                ivar_type: Some(ty),
                                ..
                            } = &ivar.data
                            {
                                if let Some(name) = &ivar.name {
                                    let ty = (**ty).clone();
                                    self.ivar_types
                                        .entry((class_name.clone(), name.clone()))
                                        .or_insert_with(|| ty.clone());
                                    match self.unique_ivar_types.get(name).cloned() {
                                        None => {
                                            self.unique_ivar_types.insert(name.clone(), ty);
                                        }
                                        Some(existing)
                                            if existing.prim != ty.prim
                                                || existing.is_pointer != ty.is_pointer
                                                || existing.name != ty.name =>
                                        {
                                            self.unique_ivar_types.remove(name);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    self.collect_atomic_type_tables(methods);
                    self.collect_atomic_type_tables(ivars);
                    self.collect_atomic_type_tables(properties);
                    self.collect_atomic_type_tables(impl_vars);
                }
                _ => {}
            }
        }
    }

    /// C spelling for an `_Atomic` diagnostic (`int[3]`, `const int`,
    /// `struct S`, `int *_Atomic`). Mirrors the source declarator, which is
    /// what clang quotes in `_Atomic cannot be applied to … type '…'`.
    fn qualifier_type_spelling(t: &AstType) -> String {
        if t.is_atomic_type {
            let v = t.subtype.as_deref().unwrap_or(t);
            return format!("_Atomic({})", Self::qualifier_type_spelling(v));
        }
        if t.is_function_type {
            let ret = t
                .subtype
                .as_deref()
                .map(Self::qualifier_type_spelling)
                .unwrap_or_else(|| "void".into());
            let mut params = Vec::new();
            let mut param = t.block_params.as_deref();
            while let Some(p) = param {
                params.push(Self::qualifier_type_spelling(p));
                param = p.next.as_deref();
            }
            if params.is_empty() {
                params.push("void".into());
            }
            if t.is_variadic {
                params.push("...".into());
            }
            return format!("{} ({})", ret, params.join(", "));
        }
        if t.is_fn_ptr {
            let ret = t
                .subtype
                .as_deref()
                .map(Self::qualifier_type_spelling)
                .unwrap_or_else(|| "void".into());
            let mut params = Vec::new();
            let mut param = t.block_params.as_deref();
            while let Some(p) = param {
                params.push(Self::qualifier_type_spelling(p));
                param = p.next.as_deref();
            }
            if params.is_empty() {
                params.push("void".into());
            }
            if t.is_variadic {
                params.push("...".into());
            }
            return format!("{} ({})", ret, params.join(", "));
        }
        if t.is_array {
            let base = t
                .subtype
                .as_deref()
                .map(Self::qualifier_type_spelling)
                .unwrap_or_else(|| "int".into());
            let size = if t.array_size > 0 {
                format!("[{}]", t.array_size)
            } else {
                t.array_size_name
                    .as_ref()
                    .map(|n| format!("[{}]", n))
                    .unwrap_or_else(|| "[]".into())
            };
            return format!("{}{}", base, size);
        }
        if t.is_pointer {
            let base = t
                .subtype
                .as_deref()
                .map(Self::qualifier_type_spelling)
                .unwrap_or_else(|| "void".into());
            let mut quals = String::new();
            if t.is_const {
                quals.push_str(" const");
            }
            if t.is_volatile {
                quals.push_str(" volatile");
            }
            if t.is_restrict {
                quals.push_str(" restrict");
            }
            if t.is_atomic {
                quals.push_str(" _Atomic");
            }
            return format!("{} *{}", base, quals);
        }
        let mut s = String::new();
        if t.is_const {
            s.push_str("const ");
        }
        if t.is_volatile {
            s.push_str("volatile ");
        }
        if t.is_restrict {
            s.push_str("restrict ");
        }
        if t.is_atomic {
            s.push_str("_Atomic ");
        }
        if t.prim == TypePrim::Named {
            if t.is_struct {
                match t.tag {
                    TagKind::Union => s.push_str("union "),
                    TagKind::Enum => s.push_str("enum "),
                    _ => s.push_str("struct "),
                }
            }
            s.push_str(t.name.as_deref().unwrap_or("?"));
            return s;
        }
        s.push_str(match t.prim {
            TypePrim::Void => "void",
            TypePrim::Char if t.is_signed_char => "signed char",
            TypePrim::Char => "char",
            TypePrim::Short => "short",
            TypePrim::Int => "int",
            TypePrim::Long => "long",
            TypePrim::LongLong => "long long",
            TypePrim::Float => "float",
            TypePrim::Double => "double",
            TypePrim::Bool => "_Bool",
            TypePrim::Signed => "signed",
            TypePrim::Unsigned => "unsigned",
            TypePrim::Id => "id",
            TypePrim::Class => "Class",
            TypePrim::Sel => "SEL",
            TypePrim::Instancetype => "instancetype",
            TypePrim::Param => "T",
            // `Named` returned above; kept for exhaustiveness.
            TypePrim::Named => "?",
        });
        s
    }

    /// Mirror of Clang's `Sema::BuildAtomicType` disallowed-type list. `v` is
    /// the value type an `_Atomic` is applied to (canonicalized through
    /// typedef aliases). `strip_quals` models `BuildQualifiedType`'s
    /// `_Atomic`-qualifier path, which strips the base's const/volatile (and
    /// an existing atomic) before calling `BuildAtomicType` — so a
    /// qualified ALIAS is legal as a qualifier but illegal as a wrapper.
    fn atomic_applied_problem(
        &self,
        v: &AstType,
        strip_quals: bool,
        depth: usize,
    ) -> Option<&'static str> {
        if depth > 8 {
            return None;
        }
        let mut v = v;
        // Resolve `_Atomic(alias)` to what C sees. A self-referential alias
        // (`typedef struct S S;`) resolves to its own tag node, which is
        // where the completeness verdict lives.
        if !v.is_array
            && !v.is_pointer
            && !v.is_atomic_type
            && v.prim == TypePrim::Named
            && !v.is_struct
        {
            if let Some(alias) = v.name.as_deref() {
                if let Some(under) = self.typedef_alias_types.get(alias) {
                    if under.name.as_deref() == Some(alias) && under.is_struct {
                        v = under;
                    } else {
                        return self.atomic_applied_problem(under, strip_quals, depth + 1);
                    }
                }
            }
        }
        // RequireCompleteType runs FIRST in Clang, so `_Atomic(const void)`
        // is "incomplete", not "qualified".
        if v.prim == TypePrim::Void && !v.is_pointer && !v.is_array {
            return Some("incomplete");
        }
        if v.is_struct {
            if let Some(name) = &v.name {
                if self.incomplete_aggregates.contains(name)
                    && !self.defined_aggregates.contains(name)
                {
                    return Some("incomplete");
                }
            }
        }
        if v.is_array {
            return Some("array");
        }
        if v.is_function_type {
            return Some("function");
        }
        if v.is_pointer {
            // A pointer VALUE is atomic-able; only the pointer's OWN
            // qualifiers matter (`int *const` is qualified, `const int *`
            // is not).
            if !strip_quals {
                if v.is_atomic {
                    return Some("atomic");
                }
                if v.is_const || v.is_volatile || v.is_restrict {
                    return Some("qualified");
                }
            }
            return None;
        }
        if !strip_quals {
            if v.is_atomic_type || v.is_atomic {
                return Some("atomic");
            }
            if v.is_const || v.is_volatile || v.is_restrict {
                return Some("qualified");
            }
        }
        None
    }

    /// C99 6.7.3p2: `restrict` may qualify only pointer types (clang also
    /// rejects a restrict-qualified pointer to a function type). Typedefs are
    /// resolved so `typedef int *IP; IP restrict p;` is legal; an unknown
    /// external typedef is accepted conservatively, as in the `_Atomic` path.
    fn restrict_qualifies_pointer(&self, t: &AstType, depth: usize) -> bool {
        if depth > 8 {
            return true;
        }
        if t.is_pointer {
            return !t.is_fn_ptr;
        }
        if t.is_array || t.is_function_type {
            return false;
        }
        if t.prim == TypePrim::Named && !t.is_struct && !t.is_atomic_type {
            if let Some(alias) = t.name.as_deref() {
                if let Some(under) = self.typedef_alias_types.get(alias) {
                    return self.restrict_qualifies_pointer(under, depth + 1);
                }
                // Unknown external typedef: it may be a pointer type.
                return true;
            }
        }
        false
    }

    /// Validate every `_Atomic` / `restrict` qualifier in a type tree, at
    /// every pointer and array layer (an atomic pointer is legal, an atomic
    /// array is not).
    fn check_type_rules_in(
        &mut self,
        t: &AstType,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
    ) {
        if !t.function_type_attributes.is_empty() {
            let mut specifier = t;
            while let Some(operand) = specifier.typeof_type.as_deref() {
                specifier = operand;
            }
            let function_specifier = self.qualifier_conversion_type(specifier).is_function_type;
            self.check_standard_attributes_at(
                &t.function_type_attributes,
                (line, col, end_line, end_col),
                function_specifier,
            );
        }
        if t.is_restrict {
            if t.is_fn_ptr {
                self.check_error_over(
                    line,
                    col,
                    end_line,
                    end_col,
                    &format!(
                        "pointer to function type '{}' may not be 'restrict' qualified",
                        Self::qualifier_type_spelling(t)
                    ),
                );
            } else if !self.restrict_qualifies_pointer(t, 0) {
                // The qualifier itself is the construct being rejected, so it
                // must not appear in the quoted type (clang quotes 'int' and
                // 'IA', not 'restrict int').
                let mut display = t.clone();
                display.is_restrict = false;
                self.check_error_over(
                    line,
                    col,
                    end_line,
                    end_col,
                    &format!(
                        "restrict requires a pointer ('{}' is invalid)",
                        Self::qualifier_type_spelling(&display)
                    ),
                );
            }
        }
        if t.is_atomic_type {
            let v = t.subtype.as_deref().unwrap_or(t);
            if let Some(kind) = self.atomic_applied_problem(v, false, 0) {
                self.check_error_over(
                    line,
                    col,
                    end_line,
                    end_col,
                    &format!(
                        "_Atomic cannot be applied to {} type '{}'",
                        kind,
                        Self::qualifier_type_spelling(v)
                    ),
                );
            }
        } else if t.is_atomic && !t.is_pointer {
            if let Some(kind) = self.atomic_applied_problem(t, true, 0) {
                // The qualifier itself is the construct being rejected, so it
                // must not appear in the quoted type (clang quotes 'A3', not
                // '_Atomic A3').
                let mut display = t.clone();
                display.is_atomic = false;
                self.check_error_over(
                    line,
                    col,
                    end_line,
                    end_col,
                    &format!(
                        "_Atomic cannot be applied to {} type '{}'",
                        kind,
                        Self::qualifier_type_spelling(&display)
                    ),
                );
            }
        }
        if let Some(sub) = &t.subtype {
            self.check_type_rules_in(sub, line, col, end_line, end_col);
        }
        let mut bp = t.block_params.as_ref();
        while let Some(b) = bp {
            self.check_type_rules_in(b, line, col, end_line, end_col);
            bp = b.next.as_ref();
        }
        if let Some(n) = &t.next {
            self.check_type_rules_in(n, line, col, end_line, end_col);
        }
        for arg in &t.type_args {
            self.check_type_rules_in(arg, line, col, end_line, end_col);
        }
    }

    fn check_atomic_params(&mut self, params: &Option<Box<CstParam>>, d: &AstDecl) {
        let mut p = params.as_ref().map(|b| &**b);
        while let Some(param) = p {
            if let Some(pt) = &param.par_type {
                let ty = Self::cst_type_to_ast_type(pt);
                self.check_type_rules_in(&ty, d.line, d.col, d.end_line, d.end_col);
            }
            p = param.next.as_ref().map(|n| &**n);
        }
    }

    /// Walk every declaration in (and inside) the unit looking for `_Atomic`
    /// applications. This is a pre-pass, independent of `check_decl`'s
    /// statement walk, so prototypes, typedefs, fields, ivars and block-scope
    /// locals all get judged.
    fn check_atomic_decl(&mut self, d: &AstDecl) {
        let alignas_type = match &d.data {
            AstDeclData::Variable { var_type, .. } => var_type.as_deref(),
            AstDeclData::Ivar { ivar_type, .. } => ivar_type.as_deref(),
            _ => None,
        };
        self.check_alignas_semantics(d, alignas_type);
        if d.attributes.iter().any(|a| a == "__tuzo_alignas")
            && d.attributes.iter().any(|a| a == "__tuzo_register")
        {
            self.check_error_over(
                d.line,
                d.col,
                d.end_line,
                d.end_col,
                "'_Alignas' attribute cannot be applied to a register variable",
            );
        }
        match &d.data {
            AstDeclData::Function {
                return_type,
                params,
                body,
                ..
            }
            | AstDeclData::Method {
                return_type,
                params,
                body,
                ..
            } => {
                if let Some(rt) = return_type {
                    self.check_type_rules_in(rt, d.line, d.col, d.end_line, d.end_col);
                }
                self.check_atomic_params(params, d);
                if let Some(b) = body {
                    self.check_atomic_stmt(b);
                }
            }
            AstDeclData::Variable {
                var_type,
                init,
                next,
                ..
            } => {
                if let Some(vt) = var_type {
                    self.check_type_rules_in(vt, d.line, d.col, d.end_line, d.end_col);
                }
                if let Some(i) = init {
                    self.check_atomic_expr(i);
                }
                let mut cur = next.as_deref();
                while let Some(nd) = cur {
                    if let AstDeclData::Variable {
                        var_type: vt,
                        init: ni,
                        next: nn,
                        ..
                    } = &nd.data
                    {
                        if let Some(t) = vt {
                            self.check_type_rules_in(t, nd.line, nd.col, nd.end_line, nd.end_col);
                        }
                        if let Some(i) = ni {
                            self.check_atomic_expr(i);
                        }
                        cur = nn.as_deref();
                    } else {
                        break;
                    }
                }
            }
            AstDeclData::Typedef {
                aliased_type,
                struct_fields,
                ..
            } => {
                if let Some(at) = aliased_type {
                    self.check_type_rules_in(at, d.line, d.col, d.end_line, d.end_col);
                }
                for f in struct_fields {
                    self.check_atomic_decl(f);
                }
            }
            AstDeclData::Aggregate { fields, .. } => {
                for f in fields {
                    self.check_atomic_decl(f);
                }
            }
            AstDeclData::Ivar { ivar_type, .. } => {
                if let Some(t) = ivar_type {
                    self.check_type_rules_in(t, d.line, d.col, d.end_line, d.end_col);
                }
            }
            AstDeclData::Property { prop_type, .. } => {
                if let Some(t) = prop_type {
                    self.check_type_rules_in(t, d.line, d.col, d.end_line, d.end_col);
                }
            }
            AstDeclData::Class {
                methods,
                ivars,
                properties,
                impl_vars,
                ..
            } => {
                for m in methods {
                    self.check_atomic_decl(m);
                }
                for v in ivars {
                    self.check_atomic_decl(v);
                }
                for p in properties {
                    self.check_atomic_decl(p);
                }
                for v in impl_vars {
                    self.check_atomic_decl(v);
                }
            }
            AstDeclData::Namespace(inner) => {
                for d in inner {
                    self.check_atomic_decl(d);
                }
            }
            _ => {}
        }
    }

    fn check_atomic_stmt(&mut self, s: &AstStmt) {
        match &s.data {
            AstStmtData::Decl(d) => self.check_atomic_decl(d),
            AstStmtData::Compound(v) => {
                for s in v {
                    self.check_atomic_stmt(s);
                }
            }
            AstStmtData::If { cond, then, else_ } => {
                self.check_atomic_expr(cond);
                self.check_atomic_stmt(then);
                if let Some(e) = else_ {
                    self.check_atomic_stmt(e);
                }
            }
            AstStmtData::Switch { expr, body } => {
                self.check_atomic_expr(expr);
                self.check_atomic_stmt(body);
            }
            AstStmtData::SwitchPat {
                expr,
                arms,
                default_body,
                ..
            } => {
                self.check_atomic_expr(expr);
                for a in arms {
                    self.check_atomic_stmt(&a.body);
                }
                if let Some(b) = default_body {
                    self.check_atomic_stmt(b);
                }
            }
            AstStmtData::Case { value, body } => {
                self.check_atomic_expr(value);
                self.check_atomic_stmt(body);
            }
            AstStmtData::Default(b) => self.check_atomic_stmt(b),
            AstStmtData::While { cond, body } => {
                self.check_atomic_expr(cond);
                self.check_atomic_stmt(body);
            }
            AstStmtData::Do { body, cond } => {
                self.check_atomic_stmt(body);
                self.check_atomic_expr(cond);
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                if let Some(i) = init {
                    self.check_atomic_stmt(i);
                }
                if let Some(c) = cond {
                    self.check_atomic_expr(c);
                }
                if let Some(i) = incr {
                    self.check_atomic_expr(i);
                }
                self.check_atomic_stmt(body);
            }
            AstStmtData::ForIn {
                var,
                collection,
                body,
                ..
            } => {
                self.check_atomic_expr(var);
                self.check_atomic_expr(collection);
                self.check_atomic_stmt(body);
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.check_atomic_stmt(try_block);
                for c in catches {
                    self.check_atomic_stmt(c);
                }
                if let Some(f) = finally_block {
                    self.check_atomic_stmt(f);
                }
            }
            AstStmtData::Catch { param, body } => {
                if let Some(pt) = &param.par_type {
                    let ty = Self::cst_type_to_ast_type(pt);
                    self.check_type_rules_in(&ty, s.line, s.col, s.end_line, s.end_col);
                }
                self.check_atomic_stmt(body);
            }
            AstStmtData::Finally(b) => self.check_atomic_stmt(b),
            AstStmtData::Synchronized { lock, body } => {
                self.check_atomic_expr(lock);
                self.check_atomic_stmt(body);
            }
            AstStmtData::Autoreleasepool(b) | AstStmtData::NoArc(b) | AstStmtData::Defer(b) => {
                self.check_atomic_stmt(b);
            }
            AstStmtData::Expr(e) => self.check_atomic_expr(e),
            AstStmtData::Attributed { statement, .. } => {
                if let Some(inner) = statement {
                    self.check_atomic_stmt(inner);
                }
            }
            _ => {}
        }
    }

    fn check_atomic_expr(&mut self, e: &AstExpr) {
        match &e.data {
            AstExprData::Unary { operand, .. } => self.check_atomic_expr(operand),
            AstExprData::Binary { left, right, .. } => {
                self.check_atomic_expr(left);
                self.check_atomic_expr(right);
            }
            AstExprData::Assign { target, value } => {
                self.check_atomic_expr(target);
                self.check_atomic_expr(value);
            }
            AstExprData::MsgSend { receiver, args, .. } => {
                self.check_atomic_expr(receiver);
                for a in args {
                    self.check_atomic_expr(a);
                }
            }
            AstExprData::FuncCall { callee, args, .. } => {
                if let Some(c) = callee {
                    self.check_atomic_expr(c);
                }
                for a in args {
                    self.check_atomic_expr(a);
                }
            }
            AstExprData::IvarRef { obj, .. } => self.check_atomic_expr(obj),
            AstExprData::PropRef { obj, .. } => self.check_atomic_expr(obj),
            AstExprData::Cast { target_type, expr } => {
                self.check_type_rules_in(target_type, e.line, e.col, e.end_line, e.end_col);
                self.check_atomic_expr(expr);
            }
            AstExprData::ArrayLit(v) | AstExprData::InitList(v) => {
                for x in v {
                    self.check_atomic_expr(x);
                }
            }
            AstExprData::DesignatedInit { expr, .. } => self.check_atomic_expr(expr),
            AstExprData::DictLit { keys, values } => {
                for x in keys {
                    self.check_atomic_expr(x);
                }
                for x in values {
                    self.check_atomic_expr(x);
                }
            }
            AstExprData::Comma(v) => {
                for x in v {
                    self.check_atomic_expr(x);
                }
            }
            AstExprData::Paren(x) | AstExprData::Await { inner: x, .. } | AstExprData::Boxed(x) => {
                self.check_atomic_expr(x);
            }
            AstExprData::Subscript { object, key } => {
                self.check_atomic_expr(object);
                self.check_atomic_expr(key);
            }
            AstExprData::Sizeof { type_expr, expr } => {
                self.check_type_rules_in(type_expr, e.line, e.col, e.end_line, e.end_col);
                if let Some(x) = expr {
                    self.check_atomic_expr(x);
                }
            }
            AstExprData::Alignof(t) | AstExprData::TypeLiteral(t) => {
                self.check_type_rules_in(t, e.line, e.col, e.end_line, e.end_col);
            }
            AstExprData::Generic { control, assocs } => {
                self.check_atomic_expr(control);
                for a in assocs.iter() {
                    if let Some(t) = &a.type_name {
                        self.check_type_rules_in(t, e.line, e.col, e.end_line, e.end_col);
                    }
                    self.check_atomic_expr(&a.expr);
                }
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.check_atomic_expr(cond);
                self.check_atomic_expr(then);
                self.check_atomic_expr(else_);
            }
            AstExprData::Block {
                params,
                return_type,
                body,
                ..
            } => {
                for (pt, _) in params {
                    self.check_type_rules_in(pt, e.line, e.col, e.end_line, e.end_col);
                }
                if let Some(rt) = return_type {
                    self.check_type_rules_in(rt, e.line, e.col, e.end_line, e.end_col);
                }
                if let Some(b) = body {
                    self.check_atomic_stmt(b);
                }
            }
            AstExprData::StmtExpr(stmts) => {
                for s in stmts {
                    self.check_atomic_stmt(s);
                }
            }
            _ => {}
        }
    }

    /// Check the entire AST unit
    /// First-pass typedef tables shared by `check` and `resolve_autotype`:
    /// struct-tag aliases (value-struct `==` rewrite) and block-typed aliases
    /// (call-site parameter checking). `typedef_alias_types` comes from
    /// `collect_atomic_type_tables`.
    fn collect_typedef_tables(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            if let AstDeclData::Typedef {
                aliased_type: Some(at),
                ..
            } = &decl.data
            {
                if let Some(alias) = &decl.name {
                    // `typedef struct Tag { … } Alias;` → the alias name must
                    // still compare as a value struct.
                    self.typedef_alias_types
                        .insert(alias.clone(), (**at).clone());
                    if at.is_struct {
                        if let Some(tag) = at.name.as_ref() {
                            self.struct_alias_tags.insert(alias.clone(), tag.clone());
                        }
                    }
                    // `typedef void (^Sink)(nonnull NPString *);` → keep the
                    // block type so a variable declared `Sink sink = …;` can
                    // have its parameters (and their annotations) checked at
                    // the call site. Deliberately a separate arm: a block type
                    // carries no `name`, so folding this into the
                    // `struct_alias_tags` arm above would never match.
                    if at.is_block {
                        // `at: &Box<AstType>` — one deref is still the Box.
                        self.typedef_blocks.insert(alias.clone(), (**at).clone());
                    }
                }
            }
        }
    }

    fn check_method_access_labels(&mut self, decl: &AstDecl) {
        if let AstDeclData::Namespace(nested) = &decl.data {
            for decl in nested {
                self.check_method_access_labels(decl);
            }
        }
        let (Some(class), AstDeclData::Class { methods, is_implementation: true, .. }) =
            (&decl.name, &decl.data)
        else {
            return;
        };
        for method in methods {
            let (Some(selector), AstDeclData::Method {
                body: Some(_), access: Some(access), is_class_method, ..
            }) = (&method.name, &method.data) else {
                continue;
            };
            let declaration = self.object_method_access.classes.get(class)
                .and_then(|class| class.methods.get(&(selector.clone(), *is_class_method)))
                .and_then(|entry| entry.declaration.map(|(access, _)| access));
            if let Some(declared) = declaration.filter(|declared| declared != access) {
                let kind = if *is_class_method { '+' } else { '-' };
                self.check_error(method.line, method.col, format!(
                    "method '{kind}[{class} {selector}]' is defined as {} but declared as {}",
                    access.spelling(), declared.spelling(),
                ));
            }
        }
    }

    pub fn check(&mut self, unit: &mut AstUnit) -> i32 {
        self.primary_filename.clone_from(&unit.filename);
        self.object_method_access = ObjectMethodAccess::from_unit(unit);
        for decl in &unit.decls {
            self.check_method_access_labels(decl);
        }
        // First pass: collect method/function signatures from the AST.
        for decl in &unit.decls {
            self.collect_signatures(decl, false);
        }
        for decl in &unit.decls {
            self.check_receiver_const_overrides(decl);
        }
        self.collect_typedef_tables(&unit.decls);
        // Enum member tables for switch exhaustiveness (same pass shape as
        // the typedef maps above).
        for decl in &unit.decls {
            self.collect_enums(decl);
        }
        // Angle-bracket C headers feed through `Pipeline::prepare` from
        // `pre.c_headers` (`feed_included_headers`) — the passthrough include
        // lines live in the preprocessor, not in the AST.
        // Map `typedef struct Tag { ... } Alias;` so a variable declared with
        // the alias name still compares as a value struct (see struct_alias_tags).
        // `_Atomic` applied-type constraints (C11 6.7.2.4 / Clang
        // BuildAtomicType): collect the alias/completeness tables first, then
        // judge every `_Atomic` site in the unit — prototypes and typedefs
        // included, before any body walk.
        self.collect_atomic_type_tables(&unit.decls);
        for decl in &unit.decls {
            self.check_atomic_decl(decl);
        }
        // File-level scope frame: top-level variable declarations register
        // here and stay visible to every function/method body below. The
        // per-function frames push on top of this one and are popped when
        // their body finishes — parameters can no longer leak into the next
        // declaration's scope (the old leak made the FIRST method using a
        // parameter name win for every later method with the same name,
        // mis-typing receivers Foundation-wide: `other` resolved to
        // NPString* inside NPMutableArray).
        self.scope_vars.push(Vec::new());
        for decl in &mut unit.decls {
            self.check_decl(decl);
        }
        // `unused function`: decided once every body in the unit has been
        // walked, when the reference set is complete (a call may follow the
        // definition). Covers static definitions only — a non-static function
        // has external linkage and may be used from another TU.
        self.finish_static_functions();
        if !self.has_error {
            self.check_protocol_conformance(unit);
            self.check_generic_bounds_decls(unit);
            self.check_category_rules(unit);
        }
        if self.has_error {
            -1
        } else {
            0
        }
    }

    /// Protocol conformance: for every `@interface X <P> ...` in this unit,
    /// each required method of `P` (and its ancestors) must be implemented
    /// somewhere in the unit — the class's method list (interface or
    /// implementation). Mirrors ObjC's "method declared in protocol not
    /// implemented" diagnostic. Skipped when the class has no visible
    /// implementation in this unit (header-only classes link their impl
    /// elsewhere); `@optional` methods are exempt.
    fn check_protocol_conformance(&mut self, unit: &AstUnit) {
        // Snapshot the protocol table (fqn -> required methods + parents) up
        // front so the borrow of `self.symtab` ends before error reporting
        // (which needs `&mut self`).
        let mut proto_table: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
        if let Some(ref st) = self.symtab {
            for sym in &st.global.symbols {
                if let SymbolData::Protocol {
                    required_methods,
                    parents,
                    ..
                } = &sym.data
                {
                    proto_table.insert(
                        sym.name.clone(),
                        (required_methods.clone(), parents.clone()),
                    );
                }
            }
        }
        // class_fqn -> implemented selector set (from all Class decls in unit)
        let mut class_methods: HashMap<String, Vec<String>> = HashMap::new();
        let mut has_impl: Vec<String> = Vec::new();
        for decl in &unit.decls {
            if let AstDeclData::Class {
                methods,
                is_implementation,
                ..
            } = &decl.data
            {
                if let Some(ref cname) = decl.name {
                    if *is_implementation && !has_impl.iter().any(|c| c == cname) {
                        has_impl.push(cname.clone());
                    }
                    let entry = class_methods.entry(cname.clone()).or_default();
                    for m in methods {
                        if let Some(ref sel) = m.name {
                            // Only methods WITH a body count as implemented.
                            // binder's propagate_protocol_methods injects bare
                            // protocol declarations into the @interface to keep
                            // cross-TU vtable layouts stable — those have no
                            // body and must not satisfy conformance here.
                            let has_body =
                                matches!(&m.data, AstDeclData::Method { body: Some(_), .. });
                            if has_body && !entry.contains(sel) {
                                entry.push(sel.clone());
                            }
                        }
                    }
                }
            }
        }
        // Collect (line, col, class, selector, protocol) violations, then report.
        let mut violations: Vec<(usize, usize, String, String, String)> = Vec::new();
        for decl in &unit.decls {
            if let AstDeclData::Class { protocols, .. } = &decl.data {
                let Some(ref cname) = decl.name else { continue };
                // A class with no @implementation in this unit can't be
                // checked here — its methods live in another TU. Protocols
                // usually sit on the @interface (not the impl), so match by
                // class name, not by is_implementation on this decl.
                if !has_impl.iter().any(|c| c == cname) {
                    continue;
                }
                let Some(implemented) = class_methods.get(cname) else {
                    continue;
                };
                for proto in protocols {
                    // Resolve the protocol symbol (short or namespace FQN).
                    let ns = cname.split("::").next().unwrap_or("").to_string();
                    let resolved = if proto_table.contains_key(proto) {
                        Some(proto.clone())
                    } else if !ns.is_empty() {
                        let fqn = format!("{}::{}", ns, proto);
                        if proto_table.contains_key(&fqn) {
                            Some(fqn)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let Some(pfqn) = resolved else { continue };
                    // Walk this protocol and its ancestors (cycle-guarded).
                    let mut seen: Vec<String> = Vec::new();
                    let mut queue: Vec<String> = vec![pfqn];
                    while let Some(p) = queue.pop() {
                        if seen.iter().any(|s| *s == p) {
                            continue;
                        }
                        seen.push(p.clone());
                        let Some((required, parents)) = proto_table.get(&p) else {
                            continue;
                        };
                        for sel in required {
                            // Selector spelling varies: binder stores multi-part
                            // selectors with a trailing colon (`deployShield:`),
                            // AST method names may drop it. Compare colon-stripped.
                            let norm = |s: &str| s.trim_end_matches(':').to_string();
                            let sel_n = norm(sel);
                            if !implemented.iter().any(|s| norm(s) == sel_n)
                                && !violations
                                    .iter()
                                    .any(|(_, _, c, s, _)| c == cname && s == sel)
                            {
                                violations.push((
                                    decl.line,
                                    decl.col,
                                    cname.clone(),
                                    sel.clone(),
                                    proto.clone(),
                                ));
                            }
                        }
                        queue.extend(parents.iter().cloned());
                    }
                }
            }
        }
        for (line, col, cls, sel, proto) in violations {
            self.check_error(
                line,
                col,
                &format!(
                    "class '{}' does not implement required method '{}' from protocol '{}'",
                    cls, sel, proto
                ),
            );
        }
    }

    /// Category implementation rules (D3/D4 of docs/plans/categories_protocol_plan.md):
    /// D4 — a selector implemented twice for the same class (main
    /// @implementation + category, or two categories) is a compile-time error.
    /// Static dispatch has no method list to prepend, so the ObjC "later
    /// category wins silently" semantics cannot be reproduced — the P2 probe
    /// showed the current behavior is a silent body override, which hides
    /// real conflicts; refuse them loudly instead.
    /// D3 — a category implementation must not declare ivars: the struct
    /// layout belongs to the main @implementation; an ivar visible only in
    /// the category TU would shift nothing in other TUs' sizeof and misread
    /// fields cross-TU (ObjC forbids this for the same reason).
    fn check_category_rules(&mut self, unit: &AstUnit) {
        let norm = |s: &str| s.trim_end_matches(':').to_string();
        // Pass 1: selectors implemented (with a body) in main @implementations.
        let mut main_sels: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for decl in &unit.decls {
            let AstDeclData::Class {
                methods,
                is_implementation,
                is_category,
                ..
            } = &decl.data
            else {
                continue;
            };
            if !*is_implementation || *is_category {
                continue;
            }
            let Some(ref cname) = decl.name else { continue };
            let entry = main_sels.entry(cname.clone()).or_default();
            for m in methods {
                if let (AstDeclData::Method { body: Some(_), .. }, Some(ref sel)) =
                    (&m.data, &m.name)
                {
                    if !entry.iter().any(|s| s == sel) {
                        entry.push(sel.clone());
                    }
                }
            }
        }
        // Pass 2: category implementations — D3 ivar ban + D4 duplicate selectors
        // (against the main impl and against other categories of the same class).
        let mut violations: Vec<(usize, usize, String)> = Vec::new();
        let mut seen_cat_sels: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for decl in &unit.decls {
            let AstDeclData::Class {
                methods,
                impl_vars,
                is_implementation,
                is_category,
                ..
            } = &decl.data
            else {
                continue;
            };
            if !(*is_implementation && *is_category) {
                continue;
            }
            let Some(ref cname) = decl.name else { continue };
            // D3: ivars arrive here as impl_vars (the parser collects an
            // @implementation body's field block through its declaration
            // path). File/function `static` globals stay legal — a
            // category's private statics are an established pattern — so
            // only non-static instance fields are refused.
            for iv in impl_vars {
                let AstDeclData::Variable { is_static, .. } = &iv.data else {
                    continue;
                };
                if *is_static {
                    continue;
                }
                if let Some(ref n) = iv.name {
                    violations.push((decl.line, decl.col, format!(
                        "category on '{}' declares ivar '{}' — categories cannot add instance variables (the struct layout belongs to the main @implementation); move it to the main @interface",
                        cname, n)));
                }
            }
            let seen = seen_cat_sels.entry(cname.clone()).or_default();
            for m in methods {
                let (AstDeclData::Method { body: Some(_), .. }, Some(ref sel)) = (&m.data, &m.name)
                else {
                    continue;
                };
                let sel_n = norm(sel);
                if main_sels
                    .get(cname)
                    .map_or(false, |v| v.iter().any(|s| norm(s) == sel_n))
                {
                    violations.push((m.line, m.col, format!(
                        "category on '{}' re-implements '{}' which the main @implementation already implements — static dispatch cannot order the two; remove one",
                        cname, sel)));
                } else if seen.iter().any(|s| norm(s) == sel_n) {
                    violations.push((m.line, m.col, format!(
                        "selector '{}' is implemented by two categories on '{}' — static dispatch cannot order them; remove one",
                        sel, cname)));
                } else {
                    seen.push(sel.clone());
                }
            }
        }
        for (line, col, msg) in violations {
            self.check_error(line, col, &msg);
        }
    }

    /// §5.1/§5.2: a subclass of a bounded generic must re-declare every
    /// inherited bound (explicit spelling — `.htu` readers see the whole
    /// constraint, same philosophy as full ivar layouts in shared headers)
    /// and must not weaken it (the re-declared bound must be equal or a
    /// sub-protocol/subclass of the inherited one). Unit-level pass, same
    /// shape as `check_protocol_conformance`: violations are collected first
    /// and reported after the symtab borrow ends.
    fn check_generic_bounds_decls(&mut self, unit: &AstUnit) {
        let mut violations: Vec<(usize, usize, String)> = Vec::new();
        for decl in &unit.decls {
            let AstDeclData::Class {
                super_name,
                type_params,
                type_bounds,
                ..
            } = &decl.data
            else {
                continue;
            };
            let Some(ref parent) = super_name else {
                continue;
            };
            let Some(cls_name) = decl.name.as_ref() else {
                continue;
            };
            // Parent's bound table lives in the symbol table, so parents
            // declared in imported headers are covered too.
            let (p_params, p_bounds) = {
                let Some(ref st) = self.symtab else { continue };
                let Some(sym) = st.find_class(parent) else {
                    continue;
                };
                let SymbolData::Class {
                    type_params,
                    type_bounds,
                    ..
                } = &sym.data
                else {
                    continue;
                };
                (type_params.clone(), type_bounds.clone())
            };
            if p_bounds.is_empty() {
                continue;
            }
            for (pname, pbound) in &p_bounds {
                // Positional parent→subclass mapping (the `MutableBox<T> :
                // Box<T>` idiom); unmappable positions escape.
                let Some(idx) = p_params.iter().position(|q| q == pname) else {
                    continue;
                };
                let Some(sub_param) = type_params.get(idx) else {
                    continue;
                };
                let sub_bound = type_bounds
                    .iter()
                    .find(|(n, _)| n == sub_param)
                    .map(|(_, b)| b.clone());
                let Some(sbound) = sub_bound else {
                    violations.push((decl.line, decl.col, format!(
                        "class '{}' must re-declare the bound on type parameter '{}' (inherited bound '{}' from '{}') — bounds are not implicit",
                        cls_name, sub_param, pbound, parent)));
                    continue;
                };
                // §5.2 strength: equal or more specific only. Unresolvable
                // names escape — weakening cannot be proven here.
                let is_proto_bound = self.protocol_parents(pbound).is_some();
                let ok = if is_proto_bound {
                    self.protocol_extends(&sbound, pbound)
                } else if self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.find_class(pbound))
                    .is_some()
                {
                    self.class_derives_from(&sbound, pbound)
                } else {
                    true
                };
                if !ok {
                    violations.push((decl.line, decl.col, format!(
                        "bound '{}' on '{}' weakens the inherited bound '{}' from '{}' — the re-declared bound must be equal or more specific",
                        sbound, sub_param, pbound, parent)));
                }
            }
        }
        for (line, col, msg) in violations {
            self.check_error(line, col, &msg);
        }
    }

    // ── `autotype` local type deduction ─────────────────────────────────────
    // Frozen rules: docs/plans/autotype_design.md. The pass runs before ARC
    // (which decides retain/release from the DECLARED type), so every later
    // stage sees the deduced type instead of a placeholder. Only local
    // block-scope declarations with exactly one initializer are eligible.

    /// A typedef may legitimately be named `autotype`; the marker is
    /// contextual, so a visible alias of that name wins over the marker
    /// spelling (the typedef table is collected before the walk).
    fn is_autotype_base(t: &AstType) -> bool {
        t.prim == TypePrim::Named
            && t.name.as_deref() == Some("auto")
            && !t.is_struct
            && t.tag == TagKind::None
    }

    fn type_mentions_autotype(&self, t: &AstType) -> bool {
        if Self::is_autotype_base(t) {
            return true;
        }
        if t.subtype
            .as_deref()
            .is_some_and(|s| self.type_mentions_autotype(s))
        {
            return true;
        }
        if t.block_params
            .as_deref()
            .is_some_and(|s| self.type_mentions_autotype(s))
        {
            return true;
        }
        if t.next
            .as_deref()
            .is_some_and(|s| self.type_mentions_autotype(s))
        {
            return true;
        }
        t.type_args.iter().any(|a| self.type_mentions_autotype(a))
    }

    fn cst_type_mentions_autotype(&self, t: &cst::CstType) -> bool {
        if t.prim == TypePrim::Named
            && t.name.as_deref() == Some("auto")
            && !t.is_struct
            && t.tag == TagKind::None
        {
            return true;
        }
        if t.subtype
            .as_deref()
            .is_some_and(|s| self.cst_type_mentions_autotype(s))
        {
            return true;
        }
        if t.block_params
            .as_deref()
            .is_some_and(|s| self.cst_type_mentions_autotype(s))
        {
            return true;
        }
        if t.next
            .as_deref()
            .is_some_and(|s| self.cst_type_mentions_autotype(s))
        {
            return true;
        }
        t.type_args
            .iter()
            .any(|a| self.cst_type_mentions_autotype(a))
    }

    /// `autotype` diagnostics bypass the ordinary stream while resolving:
    /// inference runs `check_expr`, whose errors must not be published (the
    /// real checker re-reports them later if the declaration fails).
    fn autotype_error_over(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        msg: &str,
    ) {
        let end = Self::span_end(line, col, end_line, end_col);
        let (file, real_line) = self.resolve_line(line);
        let mut d = Diagnostic::error(file, real_line, col, msg);
        d.end_col = end;
        self.autotype_diags.push(d);
    }

    fn reject_autotype_in_type(
        &mut self,
        t: &AstType,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        context: &str,
    ) {
        if self.type_mentions_autotype(t) {
            self.autotype_error_over(
                line,
                col,
                end_line,
                end_col,
                &format!("'auto' cannot be used {context}"),
            );
        }
    }

    fn reject_autotype_in_params(
        &mut self,
        params: &Option<Box<CstParam>>,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        context: &str,
    ) {
        let mut p = params.as_ref().map(|b| &**b);
        while let Some(param) = p {
            if let Some(pt) = param.par_type.as_deref() {
                if self.cst_type_mentions_autotype(pt) {
                    self.autotype_error_over(
                        line,
                        col,
                        end_line,
                        end_col,
                        &format!("'auto' cannot be used {context}"),
                    );
                }
            }
            p = param.next.as_ref().map(|n| &**n);
        }
    }

    /// Struct/union fields arrive as `Ivar` decls; the ivar wording would be
    /// misleading here, so they get their own context.
    fn reject_autotype_in_aggregate_field(&mut self, f: &mut AstDecl) {
        if let AstDeclData::Ivar {
            ivar_type: Some(t), ..
        } = &f.data
        {
            if self.type_mentions_autotype(t) {
                self.autotype_error_over(
                    f.line,
                    f.col,
                    f.end_line,
                    f.end_col,
                    "'auto' cannot be used in a struct or union field type",
                );
            }
        }
    }

    /// Resolve every `autotype` declaration in place, before ARC. Returns the
    /// number of diagnostics (0 = success). The unit must already be through
    /// the desugar passes `transpile` runs before ARC.
    pub fn resolve_autotype(&mut self, unit: &mut AstUnit) -> i32 {
        // The same first-pass tables `check` builds: inference calls
        // `check_expr`, which reads typedefs, signatures and enum constants.
        for decl in &unit.decls {
            self.collect_signatures(decl, true);
        }
        for decl in &unit.decls {
            self.collect_enums(decl);
        }
        self.collect_typedef_tables(&unit.decls);
        self.collect_atomic_type_tables(&unit.decls);
        self.scope_vars.push(Vec::new());
        for decl in &mut unit.decls {
            self.resolve_autotype_decl(decl, false);
        }
        self.scope_vars.pop();
        let mut inferred_methods: HashMap<(String, String, bool), AstType> = HashMap::new();
        let mut failed_definitions: std::collections::HashSet<(String, String, bool)> =
            std::collections::HashSet::new();
        for decl in &unit.decls {
            if let AstDeclData::Class { methods, .. } = &decl.data {
                let Some(class_name) = decl.name.as_ref() else {
                    continue;
                };
                for method in methods {
                    if let (
                        Some(selector),
                        AstDeclData::Method {
                            return_type: Some(ret),
                            body: Some(_),
                            is_class_method,
                            ..
                        },
                    ) = (method.name.as_ref(), &method.data)
                    {
                        let key = (class_name.clone(), selector.clone(), *is_class_method);
                        if self.type_mentions_autotype(ret) {
                            failed_definitions.insert(key);
                        } else {
                            inferred_methods.insert(key, (**ret).clone());
                        }
                    }
                }
            }
        }
        for decl in &mut unit.decls {
            if let AstDeclData::Class { methods, .. } = &mut decl.data {
                let Some(class_name) = decl.name.as_ref() else {
                    continue;
                };
                for method in methods {
                    let (
                        Some(selector),
                        AstDeclData::Method {
                            return_type,
                            is_class_method,
                            ..
                        },
                    ) = (method.name.as_ref(), &mut method.data)
                    else {
                        continue;
                    };
                    if return_type.as_deref().is_some_and(Self::is_autotype_base) {
                        let key = (class_name.clone(), selector.clone(), *is_class_method);
                        if let Some(inferred) = inferred_methods.get(&key) {
                            *return_type = Some(Box::new(inferred.clone()));
                        } else if !failed_definitions.contains(&key) {
                            self.autotype_error_over(
                                method.line, method.col, method.end_line, method.end_col,
                                "'auto' method declaration requires a visible non-virtual method definition",
                            );
                        }
                    }
                }
            }
        }
        let count = self.autotype_diags.len();
        if count > 0 {
            self.has_error = true;
            self.error_count = count as i32;
            let mut msg = String::new();
            for d in &self.autotype_diags {
                if !msg.is_empty() {
                    msg.push('\n');
                }
                msg.push_str(&d.to_plain());
            }
            self.error_msg = msg;
            self.diagnostics.extend(self.autotype_diags.drain(..));
        }
        count as i32
    }

    /// Refresh the ivar type tables after an `autotype` ivar was deduced. The
    /// class-qualified entry is authoritative; the unqualified one only
    /// answers while every class spelling that ivar the same way.
    fn record_deduced_ivar(&mut self, class_name: &str, name: &str, ty: &AstType) {
        self.ivar_types
            .insert((class_name.to_string(), name.to_string()), ty.clone());
        let mut seen = false;
        let mut unique = true;
        for ((_, ivar), t) in &self.ivar_types {
            if ivar != name {
                continue;
            }
            if seen && (t.prim != ty.prim || t.name != ty.name || t.is_pointer != ty.is_pointer) {
                unique = false;
                break;
            }
            seen = true;
        }
        if unique {
            self.unique_ivar_types.insert(name.to_string(), ty.clone());
        } else {
            self.unique_ivar_types.remove(name);
        }
    }

    /// C's array-to-pointer and function-to-pointer conversions, applied to a
    /// deduced initializer type before it becomes the variable's type.
    fn decay_autotype(mut t: AstType) -> AstType {
        if t.is_array {
            t.is_array = false;
            t.is_pointer = true;
            t.array_size = 0;
            t.array_size_name = None;
            return t;
        }
        if t.is_function_type {
            t.is_function_type = false;
            t.is_fn_ptr = true;
            t.is_pointer = true;
        }
        t
    }

    /// Function-pointer type of a declared function designator
    /// (`int (*)(int)`), assembled from the signature tables. `None` when the
    /// signature is incomplete — deduction must not guess a missing part.
    fn function_designator_type(&self, name: &str) -> Option<AstType> {
        let params = self.function_designator_params.get(name)?;
        let ret = self.function_returns.get(name).cloned().flatten()?;
        let mut param_types = Vec::with_capacity(params.len());
        for p in params {
            param_types.push(p.clone()?);
        }
        let mut ft = AstType::new(ret.prim);
        ft.is_fn_ptr = true;
        ft.is_pointer = true;
        ft.is_variadic = self.function_variadic.get(name).copied().unwrap_or(false);
        ft.subtype = Some(Box::new(ret));
        let mut head: Option<Box<AstType>> = None;
        let mut tail: &mut Option<Box<AstType>> = &mut head;
        for pt in param_types {
            tail = &mut tail.insert(Box::new(pt)).next;
        }
        ft.block_params = head;
        Some(ft)
    }

    /// Static type of `e` with ordinary checker diagnostics held back. On
    /// success the real checker reports them later (the probe runs on a
    /// clone); on failure they come back so the caller can surface them
    /// together with its own deduction error.
    fn probe_expr_type(&mut self, e: &AstExpr) -> Result<AstType, Vec<Diagnostic>> {
        // Probe a CLONE: inference must not rewrite the real initializer
        // before ARC/checker see it in the shape they expect.
        let mut probe = e.clone();
        let diag_len = self.diagnostics.len();
        let warn_len = self.warnings.len();
        let old_has = self.has_error;
        let old_count = self.error_count;
        let old_msg = std::mem::take(&mut self.error_msg);
        let inferred = self.check_expr(&mut probe);
        let leaked: Vec<Diagnostic> = self.diagnostics.split_off(diag_len);
        self.warnings.truncate(warn_len);
        self.has_error = old_has;
        self.error_count = old_count;
        self.error_msg = old_msg;
        let errors: Vec<Diagnostic> = leaked
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        inferred.ok_or(errors)
    }

    /// Static type of an `autotype` initializer, or a diagnostic.
    fn deduce_autotype(&mut self, init: &AstExpr) -> Result<AstType, ()> {
        let undeducible = match &init.data {
            AstExprData::InitList(v) => v.is_empty(),
            AstExprData::VarRef { name, .. } => {
                matches!(name.as_str(), "nil" | "Nil" | "NULL")
            }
            _ => init.kind == AstExprKind::Nil || init.kind == AstExprKind::Null,
        };
        if undeducible {
            self.autotype_error_over(
                init.line,
                init.col,
                init.end_line,
                init.end_col,
                "'auto' cannot deduce a type from this initializer; declare the type explicitly",
            );
            return Err(());
        }
        // A function designator (and `&function`) decays to a function
        // pointer of exactly the declared signature. This checker models the
        // name as `int`, so build the pointer type from the signature tables;
        // an incomplete signature is rejected rather than guessed. A local
        // that shadows the function name keeps its own declared type, and
        // `&block` / `&fnptr` would need a pointer level this model cannot
        // spell — those stay undeducible.
        let designator = match &init.data {
            AstExprData::VarRef { name, .. } => Some((name.as_str(), false)),
            AstExprData::Unary { op: 4, operand, .. } => match &operand.data {
                AstExprData::VarRef { name, .. } => Some((name.as_str(), true)),
                _ => None,
            },
            _ => None,
        };
        if let Some((name, is_addr)) = designator {
            let scoped = self.lookup_scope_var_type(name);
            if scoped.is_none()
                && (self.function_params.contains_key(name)
                    || self.function_returns.contains_key(name))
            {
                if let Some(ft) = self.function_designator_type(name) {
                    return Ok(ft);
                }
                self.autotype_error_over(
                    init.line,
                    init.col,
                    init.end_line,
                    init.end_col,
                    "'auto' cannot deduce a type from a function with an incomplete signature; declare a function pointer type explicitly",
                );
                return Err(());
            }
            // A name the model only knows from a C passthrough header (an
            // extern prototype or object) has no Tuzo-visible signature — the
            // checker models it as `int` as an escape hatch, which is a
            // placeholder, not a deduced type (C17 6.2.5p3).
            if scoped.is_none() && self.c_stdlib_declares(name) {
                self.autotype_error_over(
                    init.line,
                    init.col,
                    init.end_line,
                    init.end_col,
                    "'auto' cannot deduce a type from a name declared by a C header without a Tuzo-visible type; declare the type explicitly",
                );
                return Err(());
            }
            if is_addr && scoped.is_some_and(|t| t.is_block || t.is_fn_ptr) {
                self.autotype_error_over(
                    init.line,
                    init.col,
                    init.end_line,
                    init.end_col,
                    "'auto' cannot deduce a type from this initializer; declare the type explicitly",
                );
                return Err(());
            }
        }
        // A block literal's checker type is the opaque `id`; its real static
        // type is the signature written on it. Build that signature directly,
        // inferring an omitted return type from the body's `return` statements
        // (the same inference codegen applies to the literal).
        if let AstExprData::Block {
            params,
            return_type,
            body,
            ..
        } = &init.data
        {
            let ret = match return_type.as_deref() {
                Some(t) => t.clone(),
                None => {
                    let inferred = body
                        .as_deref()
                        .map(|b| self.infer_block_return_type(params, b));
                    match inferred {
                        Some(Some(t)) => t,
                        Some(None) => {
                            self.autotype_error_over(
                                init.line,
                                init.col,
                                init.end_line,
                                init.end_col,
                                "'auto' cannot deduce a type from this initializer",
                            );
                            return Err(());
                        }
                        None => AstType::new(TypePrim::Void),
                    }
                }
            };
            return Ok(Self::deduce_block_type(params, ret));
        }
        // A string literal's checker type is `id`; its extra `is_pointer`
        // flag is a model artifact (the `id` prim already spells
        // `NPObject *`), so copying it verbatim would spell a double pointer.
        if matches!(init.data, AstExprData::AtString(_)) {
            return Ok(AstType::new(TypePrim::Id));
        }
        // `&obj` on an erased object-kinded variable: the probe keeps the
        // operand type for Id/Class/Sel (their `&` handling is flow-through
        // elsewhere), so add the pointer level here — `id *` is
        // `NPObject * *`, not `id`.
        if let AstExprData::Unary { op: 4, operand, .. } = &init.data {
            if let AstExprData::VarRef { name, .. } = &operand.data {
                if let Some(base) = self.lookup_scope_var_type(name) {
                    if matches!(base.prim, TypePrim::Id | TypePrim::Class | TypePrim::Sel) {
                        let mut ptr = AstType::new(base.prim);
                        ptr.is_pointer = true;
                        ptr.subtype = Some(Box::new(base));
                        return Ok(ptr);
                    }
                }
            }
        }
        match self.probe_expr_type(init) {
            Ok(t) if t.prim == TypePrim::Void && !t.is_pointer => {
                self.autotype_error_over(
                    init.line,
                    init.col,
                    init.end_line,
                    init.end_col,
                    "'auto' cannot deduce a type from a 'void' expression",
                );
                Err(())
            }
            Ok(t) => Ok(Self::decay_autotype(t)),
            Err(errors) => {
                self.autotype_diags.extend(errors);
                self.autotype_error_over(
                    init.line,
                    init.col,
                    init.end_line,
                    init.end_col,
                    "'auto' cannot deduce a type from this initializer",
                );
                Err(())
            }
        }
    }

    /// The declared type of a block literal: `ret (^)(params)`. Parameter
    /// names are not part of a type spelling, so they are dropped.
    fn deduce_block_type(params: &[(AstType, String)], ret: AstType) -> AstType {
        let mut bt = AstType::new(ret.prim);
        bt.is_block = true;
        bt.subtype = Some(Box::new(ret));
        let mut head: Option<Box<AstType>> = None;
        let mut tail: &mut Option<Box<AstType>> = &mut head;
        for (pt, _) in params {
            tail = &mut tail.insert(Box::new(pt.clone())).next;
        }
        bt.block_params = head;
        bt
    }

    /// Return type of a block literal written without one: the first
    /// `return <expr>` in its own body (nested block literals own theirs), or
    /// `void` if none returns a value. `None` = the expression can't be typed.
    fn infer_block_return_type(
        &mut self,
        params: &[(AstType, String)],
        body: &AstStmt,
    ) -> Option<AstType> {
        self.scope_vars.push(Vec::new());
        let bound: Vec<_> = params
            .iter()
            .filter(|(_, n)| !n.is_empty())
            .map(|(t, n)| (n.clone(), t.clone(), false, None, None))
            .collect();
        self.scope_vars.last_mut().unwrap().extend(bound);
        let mut found = None;
        let mut failed = false;
        self.scan_block_returns(body, &mut found, &mut failed);
        self.scope_vars.pop();
        if failed {
            return None;
        }
        Some(found.unwrap_or_else(|| AstType::new(TypePrim::Void)))
    }

    fn infer_method_return_type(
        &mut self,
        body: &AstStmt,
        selector: &str,
        params: &Option<Box<CstParam>>,
        is_class_method: bool,
    ) -> Option<AstType> {
        self.scope_vars.push(Vec::new());
        self.add_params_to_scope(params);
        if let Some(scope) = self.scope_vars.last_mut() {
            if !scope.iter().any(|(name, _, _, _, _)| name == "self") {
                let mut self_ty = if is_class_method {
                    AstType::new(TypePrim::Named)
                } else {
                    AstType::new(TypePrim::Instancetype)
                };
                if is_class_method {
                    self_ty.name = self.current_class.clone();
                }
                scope.push(("self".to_string(), self_ty, false, None, None));
            }
        }
        let mut found = None;
        let mut invalid = false;
        self.scan_method_returns(body, selector, &mut found, &mut invalid);
        self.scope_vars.pop();
        if invalid {
            None
        } else {
            found
        }
    }

    fn expr_calls_selector(expr: &AstExpr, selector: &str) -> bool {
        match &expr.data {
            AstExprData::MsgSend {
                selector: called,
                receiver,
                args,
                ..
            } => {
                called == selector
                    || Self::expr_calls_selector(receiver, selector)
                    || args
                        .iter()
                        .any(|arg| Self::expr_calls_selector(arg, selector))
            }
            AstExprData::FuncCall { callee, args, .. } => {
                callee
                    .as_deref()
                    .is_some_and(|e| Self::expr_calls_selector(e, selector))
                    || args
                        .iter()
                        .any(|arg| Self::expr_calls_selector(arg, selector))
            }
            AstExprData::Unary { operand, .. } => Self::expr_calls_selector(operand, selector),
            AstExprData::Binary { left, right, .. } => {
                Self::expr_calls_selector(left, selector)
                    || Self::expr_calls_selector(right, selector)
            }
            AstExprData::Assign { target, value } => {
                Self::expr_calls_selector(target, selector)
                    || Self::expr_calls_selector(value, selector)
            }
            AstExprData::Cast { expr, .. } => Self::expr_calls_selector(expr, selector),
            AstExprData::Subscript { object, key } => {
                Self::expr_calls_selector(object, selector)
                    || Self::expr_calls_selector(key, selector)
            }
            AstExprData::Ternary {
                cond, then, else_, ..
            } => {
                Self::expr_calls_selector(cond, selector)
                    || Self::expr_calls_selector(then, selector)
                    || Self::expr_calls_selector(else_, selector)
            }
            _ => false,
        }
    }

    fn register_return_probe_locals(&mut self, mut decl: &AstDecl) {
        loop {
            let AstDeclData::Variable {
                var_type,
                init,
                is_const,
                next,
                ..
            } = &decl.data
            else {
                break;
            };
            if let (Some(name), Some(t)) = (&decl.name, var_type.as_deref()) {
                let mut ty = t.clone();
                if Self::is_autotype_base(t) {
                    let saved = self.autotype_diags.len();
                    if let Some(inferred) =
                        init.as_deref().and_then(|e| self.deduce_autotype(e).ok())
                    {
                        ty = inferred;
                    }
                    self.autotype_diags.truncate(saved);
                }
                ty.is_const |= *is_const && !ty.is_pointer;
                if let Some(scope) = self.scope_vars.last_mut() {
                    scope.push((name.clone(), ty, false, None, None));
                }
            }
            let Some(next) = next.as_deref() else { break };
            decl = next;
        }
    }

    // Clang SemaStmt.cpp, DeduceFunctionTypeFromReturnExpr: deduce from a typed return operand.
    fn scan_method_returns(
        &mut self,
        stmt: &AstStmt,
        selector: &str,
        found: &mut Option<AstType>,
        invalid: &mut bool,
    ) {
        if *invalid {
            return;
        }
        match &stmt.data {
            AstStmtData::Return(Some(expr)) => {
                if Self::expr_calls_selector(expr, selector) {
                    *invalid = true;
                    return;
                }
                match self.probe_expr_type(expr) {
                    Ok(ty) => {
                        let ty = Self::decay_autotype(ty);
                        if found.as_ref().is_some_and(|previous| {
                            previous.prim != ty.prim
                                || previous.name != ty.name
                                || previous.is_pointer != ty.is_pointer
                                || previous.is_array != ty.is_array
                                || previous.is_block != ty.is_block
                                || previous.is_fn_ptr != ty.is_fn_ptr
                                || previous.type_args.len() != ty.type_args.len()
                        }) {
                            *invalid = true;
                        } else {
                            *found = Some(ty);
                        }
                    }
                    Err(_) => *invalid = true,
                }
            }
            AstStmtData::Return(None) => *invalid = true,
            AstStmtData::Decl(decl) => self.register_return_probe_locals(decl),
            AstStmtData::For { init, body, .. } => {
                self.scope_vars.push(Vec::new());
                if let Some(init) = init {
                    self.scan_method_returns(init, selector, found, invalid);
                }
                self.scan_method_returns(body, selector, found, invalid);
                self.scope_vars.pop();
            }
            AstStmtData::Expr(expr) => {
                if matches!(&expr.data, AstExprData::MsgSend { selector: called, .. } if called == selector)
                {
                    *invalid = true;
                }
            }
            AstStmtData::Compound(stmts) => {
                self.scope_vars.push(Vec::new());
                for child in stmts {
                    self.scan_method_returns(child, selector, found, invalid);
                }
                self.scope_vars.pop();
            }
            AstStmtData::If { then, else_, .. } => {
                self.scan_method_returns(then, selector, found, invalid);
                if let Some(other) = else_ {
                    self.scan_method_returns(other, selector, found, invalid);
                }
            }
            AstStmtData::Switch { body, .. }
            | AstStmtData::Case { body, .. }
            | AstStmtData::Default(body)
            | AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::ForIn { body, .. }
            | AstStmtData::Synchronized { body, .. }
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Defer(body)
            | AstStmtData::Finally(body)
            | AstStmtData::Catch { body, .. } => {
                self.scan_method_returns(body, selector, found, invalid)
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.scan_method_returns(try_block, selector, found, invalid);
                for catch in catches {
                    self.scan_method_returns(catch, selector, found, invalid);
                }
                if let Some(finally) = finally_block {
                    self.scan_method_returns(finally, selector, found, invalid);
                }
            }
            _ => {}
        }
    }

    fn scan_block_returns(&mut self, s: &AstStmt, found: &mut Option<AstType>, failed: &mut bool) {
        if *failed {
            return;
        }
        match &s.data {
            AstStmtData::Return(Some(e)) => {
                if found.is_none() {
                    match self.probe_expr_type(e) {
                        Ok(t) => *found = Some(Self::decay_autotype(t)),
                        Err(_) => *failed = true,
                    }
                }
            }
            AstStmtData::Decl(d) => {
                // Register block-local names so a later `return x;` resolves
                // them. `autotype` locals are skipped: the real resolution
                // pass assigns their types after this inference.
                let mut cur = Some(d);
                while let Some(decl) = cur {
                    if let (
                        Some(n),
                        AstDeclData::Variable {
                            var_type: Some(t),
                            is_const,
                            ..
                        },
                    ) = (&decl.name, &decl.data)
                    {
                        if !self.type_mentions_autotype(t) {
                            let mut ty = (**t).clone();
                            if *is_const && !ty.is_pointer {
                                ty.is_const = true;
                            }
                            if let Some(scope) = self.scope_vars.last_mut() {
                                scope.push((n.clone(), ty, false, None, None));
                            }
                        }
                    }
                    cur = match &decl.data {
                        AstDeclData::Variable { next, .. } => next.as_deref(),
                        _ => None,
                    };
                }
            }
            AstStmtData::Compound(stmts) => {
                self.scope_vars.push(Vec::new());
                for st in stmts {
                    self.scan_block_returns(st, found, failed);
                }
                self.scope_vars.pop();
            }
            AstStmtData::If { then, else_, .. } => {
                self.scan_block_returns(then, found, failed);
                if let Some(el) = else_ {
                    self.scan_block_returns(el, found, failed);
                }
            }
            AstStmtData::Switch { body, .. }
            | AstStmtData::Case { body, .. }
            | AstStmtData::Default(body)
            | AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::For { body, .. }
            | AstStmtData::ForIn { body, .. }
            | AstStmtData::Synchronized { body, .. }
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Defer(body)
            | AstStmtData::Finally(body) => self.scan_block_returns(body, found, failed),
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.scan_block_returns(try_block, found, failed);
                for ct in catches {
                    self.scan_block_returns(ct, found, failed);
                }
                if let Some(f) = finally_block {
                    self.scan_block_returns(f, found, failed);
                }
            }
            AstStmtData::Catch { body, .. } => self.scan_block_returns(body, found, failed),
            AstStmtData::Attributed { statement, .. } => {
                if let Some(inner) = statement {
                    self.scan_block_returns(inner, found, failed);
                }
            }
            _ => {}
        }
    }

    fn resolve_autotype_decl(&mut self, d: &mut AstDecl, local_scope: bool) {
        let (dl, dc, del, dec) = (d.line, d.col, d.end_line, d.end_col);
        match &mut d.data {
            AstDeclData::Function {
                return_type,
                params,
                throws,
                body,
                typed_variadic,
                ..
            } => {
                if return_type.as_deref().is_some_and(Self::is_autotype_base) {
                    self.scope_vars.push(Vec::new());
                    self.add_params_to_scope(params);
                    let mut found = None;
                    let mut invalid = false;
                    if let Some(b) = body.as_deref() {
                        self.scan_method_returns(b, "", &mut found, &mut invalid);
                    }
                    self.scope_vars.pop();
                    if let Some(t) = found.filter(|t| !invalid && !self.type_mentions_autotype(t)) {
                        if let Some(name) = d.name.as_ref() {
                            self.function_returns.insert(name.clone(), Some(t.clone()));
                        }
                        *return_type = Some(Box::new(t));
                    } else {
                        self.autotype_error_over(dl, dc, del, dec,
                            "'auto' function return type requires a definition with consistent, non-recursive value returns");
                    }
                } else if let Some(rt) = return_type.as_deref() {
                    self.reject_autotype_in_type(rt, dl, dc, del, dec, "as a return type");
                }
                if let Some(th) = throws.as_deref() {
                    self.reject_autotype_in_type(th, dl, dc, del, dec, "in a 'throws' annotation");
                }
                self.reject_autotype_in_params(params, dl, dc, del, dec, "in a parameter type");
                if let Some(b) = body.as_deref_mut() {
                    let old_method = self.current_method.clone();
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_deref().cloned(),
                    );
                    let old_typed_variadic = std::mem::replace(
                        &mut self.current_typed_variadic,
                        typed_variadic
                            .as_ref()
                            .map(|tail| (d.line, tail.name.clone(), (*tail.par_type).clone())),
                    );
                    self.current_method = d.name.clone();
                    self.scope_vars.push(Vec::new());
                    self.add_params_to_scope(params);
                    if let Some(tail) = typed_variadic.as_ref() {
                        let element = (*tail.par_type).clone();
                        let mut view = element.clone();
                        view.is_pointer = true;
                        view.is_array = false;
                        view.subtype = Some(Box::new(element));
                        if let Some(scope) = self.scope_vars.last_mut() {
                            scope.push((tail.name.clone(), view, false, None, None));
                        }
                    }
                    self.resolve_autotype_stmt(b);
                    self.scope_vars.pop();
                    self.current_return_type = old_ret;
                    self.current_typed_variadic = old_typed_variadic;
                    self.current_method = old_method;
                }
            }
            AstDeclData::Method {
                return_type,
                params,
                throws,
                body,
                is_class_method,
                typed_variadic,
                ..
            } => {
                let selector = d.name.clone();
                let inferred_return = return_type.as_deref().is_some_and(Self::is_autotype_base);
                if inferred_return {
                    if let Some(rt) = return_type.as_deref() {
                        if rt.is_pointer
                            || rt.is_array
                            || rt.is_block
                            || rt.is_fn_ptr
                            || rt.is_const
                            || rt.is_volatile
                            || rt.is_restrict
                            || rt.subtype.is_some()
                            || !rt.type_args.is_empty()
                        {
                            self.autotype_error_over(
                                dl, dc, del, dec,
                                "'auto' cannot be combined with pointer, array or qualifier declarators in a method return type",
                            );
                        }
                    }
                    if let Some(method_body) = body.as_deref() {
                        match self.infer_method_return_type(
                            method_body,
                            selector.as_deref().unwrap_or(""),
                            params,
                            *is_class_method,
                        ) {
                            Some(t) if !self.type_mentions_autotype(&t) => {
                                *return_type = Some(Box::new(t.clone()));
                                if let Some(name) = selector.as_ref() {
                                    self.method_returns.insert(name.clone(), Some(t));
                                }
                            },
                            // A return expression whose own type is still the
                            // marker (e.g. an ivar whose deduction failed) has
                            // no usable type: substituting it would leave the
                            // placeholder in the vtable.
                            Some(_) => self.autotype_error_over(
                                dl, dc, del, dec,
                                "'auto' method return type cannot be deduced: a return expression has no resolved type",
                            ),
                            None => self.autotype_error_over(
                                dl, dc, del, dec,
                                "'auto' method return type requires consistent, non-recursive value returns",
                            ),
                        }
                    }
                } else if let Some(rt) = return_type.as_deref() {
                    self.reject_autotype_in_type(rt, dl, dc, del, dec, "as a return type");
                }
                if let Some(th) = throws.as_deref() {
                    self.reject_autotype_in_type(th, dl, dc, del, dec, "in a 'throws' annotation");
                }
                self.reject_autotype_in_params(params, dl, dc, del, dec, "in a parameter type");
                if let Some(b) = body.as_deref_mut() {
                    let old_method = self.current_method.clone();
                    let old_is_class = self.current_method_is_class;
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_deref().cloned(),
                    );
                    let old_typed_variadic = std::mem::replace(
                        &mut self.current_typed_variadic,
                        typed_variadic
                            .as_ref()
                            .map(|tail| (d.line, tail.name.clone(), (*tail.par_type).clone())),
                    );
                    self.current_method = d.name.clone();
                    self.current_method_is_class = *is_class_method;
                    self.scope_vars.push(Vec::new());
                    self.add_params_to_scope(params);
                    if let Some(tail) = typed_variadic.as_ref() {
                        let element = (*tail.par_type).clone();
                        let mut view = element.clone();
                        view.is_pointer = true;
                        view.is_array = false;
                        view.subtype = Some(Box::new(element));
                        if let Some(scope) = self.scope_vars.last_mut() {
                            scope.push((tail.name.clone(), view, false, None, None));
                        }
                    }
                    if let Some(scope) = self.scope_vars.last_mut() {
                        if !scope.iter().any(|(n, _, _, _, _)| n == "self") {
                            let self_ty = if *is_class_method {
                                let mut t = AstType::new(TypePrim::Named);
                                t.name = self.current_class.clone();
                                t
                            } else {
                                AstType::new(TypePrim::Instancetype)
                            };
                            scope.push(("self".to_string(), self_ty, false, None, None));
                        }
                    }
                    self.resolve_autotype_stmt(b);
                    self.scope_vars.pop();
                    self.current_return_type = old_ret;
                    self.current_typed_variadic = old_typed_variadic;
                    self.current_method = old_method;
                    self.current_method_is_class = old_is_class;
                }
            }
            AstDeclData::Class {
                methods,
                ivars,
                properties,
                impl_vars,
                ..
            } => {
                let old_class = self.current_class.clone();
                self.current_class = d.name.clone();
                for member in ivars
                    .iter_mut()
                    .chain(properties.iter_mut())
                    .chain(impl_vars.iter_mut())
                {
                    self.resolve_autotype_decl(member, false);
                }
                for m in methods.iter_mut() {
                    self.resolve_autotype_decl(m, false);
                }
                self.current_class = old_class;
            }
            AstDeclData::Variable {
                name_span,
                var_type,
                init,
                next,
                is_extern,
                is_const,
                is_block_qual,
                is_weak,
                ..
            } => {
                let marker = var_type.as_deref().is_some_and(Self::is_autotype_base);
                if marker {
                    let mut ok = true;
                    if let Some(base) = var_type.as_deref() {
                        if base.is_pointer
                            || base.is_array
                            || base.is_block
                            || base.is_fn_ptr
                            || base.is_function_type
                            || base.is_const
                            || base.is_volatile
                            || base.is_restrict
                            || base.is_atomic
                            || base.is_atomic_type
                            || base.subtype.is_some()
                            || !base.type_args.is_empty()
                        {
                            self.autotype_error_over(dl, dc, del, dec,
                                "'auto' cannot be combined with pointer, array, block or qualifier declarators");
                            ok = false;
                        }
                    }
                    if *is_block_qual || *is_weak || (*is_extern && local_scope) {
                        self.autotype_error_over(
                            dl,
                            dc,
                            del,
                            dec,
                            "invalid storage or ownership qualifier on an inferred variable",
                        );
                        ok = false;
                    }
                    if next.is_some() {
                        self.autotype_error_over(
                            dl,
                            dc,
                            del,
                            dec,
                            "'auto' cannot be used with multiple declarators",
                        );
                        ok = false;
                    }
                    let derived = if ok {
                        match init.as_deref() {
                            Some(init_expr) => self.deduce_autotype(init_expr).ok(),
                            None => {
                                self.autotype_error_over(
                                    dl,
                                    dc,
                                    del,
                                    dec,
                                    "'auto' requires an initializer to deduce a type",
                                );
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let derived = derived.map(|mut ty| {
                        ty.is_const |= *is_const;
                        ty
                    });
                    if let Some(ref name) = d.name {
                        if let Some(scope) = self.scope_vars.last_mut() {
                            if !scope.iter().any(|(n, _, _, _, _)| n == name) {
                                let t = derived
                                    .clone()
                                    .unwrap_or_else(|| AstType::new(TypePrim::Int));
                                scope.push((name.clone(), t, false, None, None));
                            }
                        }
                    }
                    if let Some(mut t) = derived {
                        // Types that embed a declarator (`int (^b)(int)`,
                        // `void (*g)(void)`, `int (*p)[N]`) spell the variable
                        // name inside the type, as Tuzo source does. The
                        // deduced type may carry the INITIALIZER's name (a
                        // block variable copied from another), so overwrite.
                        if t.is_block
                            || t.is_fn_ptr
                            || (t.is_pointer && t.subtype.as_ref().is_some_and(|s| s.is_array))
                        {
                            t.block_name = d.name.clone();
                        }
                        if let Some(span) = name_span {
                            self.autotype_declarations.push((*span, t.clone()));
                        }
                        *var_type = Some(Box::new(t));
                    }
                    if let Some(init_expr) = init.as_deref_mut() {
                        self.resolve_autotype_expr(init_expr);
                    }
                } else {
                    if let Some(t) = var_type.as_deref() {
                        self.reject_autotype_in_type(t, dl, dc, del, dec, "in a variable type");
                    }
                    // Register the declared type so a later initializer can be
                    // deduced from this variable.
                    if let Some(ref name) = d.name {
                        if let Some(scope) = self.scope_vars.last_mut() {
                            if !scope.iter().any(|(n, _, _, _, _)| n == name) {
                                let mut t = var_type
                                    .as_deref()
                                    .cloned()
                                    .unwrap_or_else(|| AstType::new(TypePrim::Int));
                                if *is_const && !t.is_pointer {
                                    t.is_const = true;
                                }
                                scope.push((name.clone(), t, false, None, None));
                            }
                        }
                    }
                    if let Some(init_expr) = init.as_deref_mut() {
                        self.resolve_autotype_expr(init_expr);
                    }
                    if let Some(nd) = next.as_deref_mut() {
                        self.resolve_autotype_decl(nd, local_scope);
                    }
                }
            }
            AstDeclData::Ivar {
                name_span,
                ivar_type,
                initializer,
                ..
            } => {
                let marker = ivar_type.as_deref().is_some_and(Self::is_autotype_base);
                if marker {
                    let derived = match initializer.as_deref() {
                        Some(init_expr) => self.deduce_autotype(init_expr).ok(),
                        None => {
                            self.autotype_error_over(
                                dl,
                                dc,
                                del,
                                dec,
                                "'auto' requires an initializer to deduce a type",
                            );
                            None
                        }
                    };
                    if let Some(mut t) = derived {
                        if t.is_block || t.is_fn_ptr {
                            t.block_name = d.name.clone();
                        }
                        if let Some(span) = name_span {
                            self.autotype_declarations.push((*span, t.clone()));
                        }
                        *ivar_type = Some(Box::new(t.clone()));
                        // The ivar tables were collected before deduction and
                        // still hold the marker; a method body returning this
                        // ivar would probe that stale placeholder.
                        if let (Some(class_name), Some(name)) =
                            (self.current_class.clone(), d.name.clone())
                        {
                            self.record_deduced_ivar(&class_name, &name, &t);
                        }
                    }
                } else if let Some(t) = ivar_type.as_deref() {
                    self.reject_autotype_in_type(
                        t,
                        dl,
                        dc,
                        del,
                        dec,
                        "in an instance variable type",
                    );
                }
                if let Some(init_expr) = initializer.as_deref_mut() {
                    self.resolve_autotype_expr(init_expr);
                }
            }
            AstDeclData::Property { prop_type, .. } => {
                if let Some(t) = prop_type.as_deref() {
                    self.reject_autotype_in_type(t, dl, dc, del, dec, "in a property type");
                }
            }
            AstDeclData::Typedef {
                aliased_type,
                struct_fields,
                ..
            } => {
                if let Some(t) = aliased_type.as_deref() {
                    self.reject_autotype_in_type(t, dl, dc, del, dec, "in a typedef");
                }
                for f in struct_fields.iter_mut() {
                    self.reject_autotype_in_aggregate_field(f);
                }
            }
            AstDeclData::Aggregate { fields, .. } => {
                for f in fields.iter_mut() {
                    self.reject_autotype_in_aggregate_field(f);
                }
            }
            AstDeclData::Enum { underlying, .. } => {
                if let Some(t) = underlying.as_deref() {
                    self.reject_autotype_in_type(t, dl, dc, del, dec, "as an enum underlying type");
                }
            }
            AstDeclData::Namespace(decls) => {
                for nd in decls.iter_mut() {
                    self.resolve_autotype_decl(nd, false);
                }
            }
            _ => {}
        }
    }

    fn lower_for_in(&mut self, stmt: &mut AstStmt) -> bool {
        let AstStmtData::ForIn {
            var,
            binding_type,
            name_span,
            collection,
            body,
        } = &mut stmt.data
        else {
            unreachable!();
        };
        self.resolve_autotype_expr(collection);
        let inferred = binding_type.as_deref().is_some_and(Self::is_autotype_base);
        let typed_tail =
            self.current_typed_variadic
                .as_ref()
                .and_then(|(_, tail_name, element)| match &collection.data {
                    AstExprData::VarRef { name, .. } if name == tail_name => {
                        Some((tail_name.clone(), element.clone()))
                    }
                    _ => None,
                });
        let mut sequence_type = if typed_tail.is_some() {
            None
        } else if inferred {
            self.probe_expr_type(collection).ok()
        } else {
            self.for_in_sequence_type(collection)
        };
        if let Some(ty) = &mut sequence_type {
            *ty = self.for_in_alias_type(ty);
        }
        if let Some((_, element)) = &typed_tail {
            let mut view = element.clone();
            view.is_pointer = true;
            view.is_array = false;
            view.subtype = Some(Box::new(element.clone()));
            sequence_type = Some(view);
        }
        let stride = typed_tail.is_none()
            && sequence_type.as_ref().is_some_and(|ty| {
                ty.is_pointer && !ty.is_array && ty.name.as_deref() == Some("NPStride")
            });
        let AstExprData::VarRef { name, .. } = &var.data else {
            unreachable!();
        };
        if inferred {
            let element_type = if stride {
                Some(AstType::new(TypePrim::LongLong))
            } else {
                sequence_type
                    .as_ref()
                    .and_then(|ty| self.infer_for_in_element(ty, var))
            };
            let Some(element_type) = element_type else {
                self.autotype_error_over(
                    var.line,
                    var.col,
                    var.end_line,
                    var.end_col,
                    "'auto' for-in requires an indexed collection with a known element type",
                );
                return false;
            };
            *binding_type = Some(Box::new(element_type));
        }
        let ty = binding_type
            .as_deref()
            .cloned()
            .or_else(|| self.lookup_scope_var_type(name));
        let canonical = ty.as_ref().map(|ty| self.for_in_alias_type(ty));
        let error = match &canonical {
            None => Some("for-in target must be a declared variable"),
            Some(t) if binding_type.is_none() && t.is_const && !t.is_pointer => {
                Some("for-in target is read-only")
            }
            Some(_) if binding_type.is_none() && !stride => {
                Some("an existing for-in target requires a statically typed NPStride sequence")
            }
            Some(t) if stride && !Self::is_integral_type(t) && !Self::is_object_type(t) => {
                Some("NPStride loop binding requires an integer or object pointer type")
            }
            _ => None,
        };
        if let Some(message) = error {
            self.autotype_error_over(var.line, var.col, var.end_line, var.end_col, message);
            return false;
        }
        let scalar = stride && canonical.as_ref().is_some_and(Self::is_integral_type);
        let make_expr = |kind, data| AstExpr {
            kind,
            data,
            expr_type: None,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
        };
        let make_stmt = |kind, data| AstStmt {
            kind,
            data,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
        };
        let reference = |name: &str| {
            make_expr(
                AstExprKind::VarRef,
                AstExprData::VarRef {
                    sym: None,
                    name: name.into(),
                },
            )
        };
        let binary = |op, left, right| {
            make_expr(
                AstExprKind::Binary,
                AstExprData::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            )
        };
        let assignment = |target, value| {
            make_expr(
                AstExprKind::Assign,
                AstExprData::Assign {
                    target: Box::new(target),
                    value: Box::new(value),
                },
            )
        };
        let zero = || make_expr(AstExprKind::Int, AstExprData::Int(0));
        let sequence = || reference("__tuzo_fi");
        let index = || reference("__tuzo_fi_i");
        let wrapped = || reference("__tuzo_fi_wrapped");
        let send = |selector: &str, args| {
            make_expr(
                AstExprKind::MsgSend,
                AstExprData::MsgSend {
                    receiver: Box::new(sequence()),
                    method: None,
                    vtable_index: -1,
                    is_class_method: false,
                    is_super: false,
                    super_name: None,
                    selector: selector.into(),
                    args,
                },
            )
        };
        let declare = |name: String, ty, init, name_span, line, col, end_line, end_col| {
            make_stmt(
                AstStmtKind::Decl,
                AstStmtData::Decl(AstDecl {
                    kind: AstDeclKind::Variable,
                    name: Some(name),
                    line,
                    col,
                    end_line,
                    end_col,
                    data: AstDeclData::Variable {
                        name_span,
                        var_type: Some(Box::new(ty)),
                        init: Some(Box::new(init)),
                        is_static: false,
                        is_extern: false,
                        is_const: false,
                        is_constexpr: false,
                        is_block_qual: false,
                        is_weak: false,
                        next: None,
                    },
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                }),
            )
        };
        let mut seq_ty = if stride || inferred || typed_tail.is_some() {
            sequence_type.unwrap()
        } else {
            AstType::new(TypePrim::Id)
        };
        seq_ty.is_const = false;
        let mut statements = vec![declare(
            "__tuzo_fi".into(),
            seq_ty,
            (**collection).clone(),
            None,
            0,
            0,
            0,
            0,
        )];
        let mut index_ty = AstType::new(if stride {
            TypePrim::LongLong
        } else {
            TypePrim::Long
        });
        index_ty.is_unsigned = true;
        let init = declare("__tuzo_fi_i".into(), index_ty, zero(), None, 0, 0, 0, 0);
        let advance = |is_postfix| {
            make_expr(
                AstExprKind::Unary,
                AstExprData::Unary {
                    op: 1,
                    operand: Box::new(index()),
                    is_postfix,
                },
            )
        };
        let (cond, incr, element) = if typed_tail.is_some() {
            (
                binary(
                    8,
                    index(),
                    reference(&format!(
                        "__tuzo_tail_count_{}",
                        typed_tail.as_ref().unwrap().0
                    )),
                ),
                advance(true),
                make_expr(
                    AstExprKind::Subscript,
                    AstExprData::Subscript {
                        object: Box::new(sequence()),
                        key: Box::new(index()),
                    },
                ),
            )
        } else if stride {
            statements.push(declare(
                "__tuzo_fi_wrapped".into(),
                AstType::new(TypePrim::Int),
                zero(),
                None,
                0,
                0,
                0,
                0,
            ));
            (
                binary(
                    17,
                    binary(12, wrapped(), zero()),
                    send("strideHasIndex:", vec![index()]),
                ),
                assignment(wrapped(), binary(12, advance(false), zero())),
                send(
                    if scalar {
                        "longLongAtIndex:"
                    } else {
                        "strideObjectAtIndex:"
                    },
                    vec![index()],
                ),
            )
        } else {
            (
                binary(8, index(), send("count", vec![])),
                advance(true),
                send("objectAtIndex:", vec![index()]),
            )
        };
        let binding = if let Some(ty) = binding_type.take() {
            declare(
                name.clone(),
                *ty,
                element,
                name_span.take(),
                var.line,
                var.col,
                var.end_line,
                var.end_col,
            )
        } else {
            make_stmt(
                AstStmtKind::Expr,
                AstStmtData::Expr(assignment((**var).clone(), element)),
            )
        };
        let mut body_items = vec![binding];
        if !stride && !inferred {
            if let AstStmtData::Compound(items) = &mut body.data {
                body_items.append(items);
            } else {
                body_items.push((**body).clone());
            }
        } else {
            body_items.push((**body).clone());
        }
        statements.push(make_stmt(
            AstStmtKind::For,
            AstStmtData::For {
                init: Some(Box::new(init)),
                cond: Some(Box::new(cond)),
                incr: Some(Box::new(incr)),
                body: Box::new(AstStmt {
                    line: body.line,
                    col: body.col,
                    end_line: body.end_line,
                    end_col: body.end_col,
                    ..make_stmt(AstStmtKind::Compound, AstStmtData::Compound(body_items))
                }),
            },
        ));
        stmt.kind = AstStmtKind::Compound;
        stmt.data = AstStmtData::Compound(statements);
        true
    }

    fn infer_for_in_element(&mut self, sequence: &AstType, origin: &AstExpr) -> Option<AstType> {
        if sequence.prim == TypePrim::Id && !sequence.is_pointer {
            return Some(AstType::new(TypePrim::Id));
        }
        let class = sequence.name.as_deref().or(sequence.class_ref.as_deref())?;
        let class = class.split('<').next()?;
        if !Self::is_object_type(sequence)
            || self
                .method_return_for_receiver(class, "count", false)
                .is_none()
            || self
                .method_return_for_receiver(class, "objectAtIndex:", false)
                .is_none()
        {
            return None;
        }
        let mut receiver = origin.clone();
        receiver.data = AstExprData::VarRef {
            sym: None,
            name: "__tuzo_fi".into(),
        };
        let mut index = origin.clone();
        index.kind = AstExprKind::Int;
        index.data = AstExprData::Int(0);
        let mut send = origin.clone();
        send.kind = AstExprKind::MsgSend;
        send.data = AstExprData::MsgSend {
            receiver: Box::new(receiver),
            method: None,
            vtable_index: -1,
            is_class_method: false,
            is_super: false,
            super_name: None,
            selector: "objectAtIndex:".into(),
            args: vec![index],
        };
        self.scope_vars.push(vec![(
            "__tuzo_fi".into(),
            sequence.clone(),
            false,
            None,
            None,
        )]);
        let result = self.probe_expr_type(&send).ok();
        self.scope_vars.pop();
        result.filter(|ty| ty.prim != TypePrim::Void || ty.is_pointer)
    }

    fn for_in_sequence_type(&mut self, expr: &AstExpr) -> Option<AstType> {
        match &expr.data {
            AstExprData::FuncCall {
                name, callee: None, ..
            } => {
                if let Some(ret) = self.function_returns.get(name) {
                    return ret.clone();
                }
            }
            AstExprData::MsgSend {
                receiver,
                selector,
                is_class_method,
                ..
            } => {
                if let Some(class) = self.receiver_static_class(receiver, *is_class_method) {
                    if let Some(ty) = self.method_returns_by_class.get(&(
                        class,
                        selector.clone(),
                        *is_class_method,
                    )) {
                        return Some(ty.clone());
                    }
                }
            }
            AstExprData::Paren(inner) => return self.for_in_sequence_type(inner),
            AstExprData::Comma(items) => return self.for_in_sequence_type(items.last()?),
            _ => {}
        }
        self.probe_expr_type(expr).ok()
    }

    fn resolve_range_temporary(&mut self, name: Option<&str>, ty: &mut AstType) {
        let Some(name) = name else { return };
        let cursor = name.starts_with("__tuzo_range_cursor_");
        if !cursor && !name.starts_with("__tuzo_range_limit_") {
            return;
        }
        let Some(target) = ty.typeof_expr.as_deref() else {
            return;
        };
        let AstExprData::VarRef { name, .. } = &target.data else {
            return;
        };
        let Some(binding) = self.lookup_scope_var_type(name) else {
            return;
        };
        let mut binding = self.for_in_alias_type(&binding);
        if !Self::is_integral_type(&binding)
            || binding.prim == TypePrim::Bool
            || binding.is_complex
            || binding.is_atomic
            || binding.is_atomic_type
            || binding.is_bitint
        {
            if cursor {
                self.check_error_over(
                    target.line,
                    target.col,
                    target.end_line,
                    target.end_col,
                    "range loop target requires an integer variable",
                );
            }
            return;
        }
        if cursor && binding.is_const {
            self.check_error_over(
                target.line,
                target.col,
                target.end_line,
                target.end_col,
                "range loop target is read-only",
            );
        }
        binding.is_const = false;
        binding.is_volatile = false;
        *ty = binding;
    }

    fn for_in_alias_type(&self, ty: &AstType) -> AstType {
        let mut result = ty.clone();
        for _ in 0..self.typedef_alias_types.len() {
            if result.is_pointer || result.is_array || result.is_struct {
                break;
            }
            let Some(alias) = result
                .name
                .as_ref()
                .and_then(|name| self.typedef_alias_types.get(name))
            else {
                break;
            };
            let is_const = result.is_const;
            result = alias.clone();
            result.is_const |= is_const;
        }
        result
    }

    fn resolve_auto_range_bounds(&mut self, stmts: &mut [AstStmt]) {
        // The parser emits the two bound declarations before introducing the loop binding.
        let [cursor, limit, ..] = stmts else { return };
        let (AstStmtData::Decl(cursor), AstStmtData::Decl(limit)) =
            (&mut cursor.data, &mut limit.data)
        else {
            return;
        };
        if !cursor
            .name
            .as_deref()
            .is_some_and(|n| n.starts_with("__tuzo_range_cursor_"))
            || !limit
                .name
                .as_deref()
                .is_some_and(|n| n.starts_with("__tuzo_range_limit_"))
        {
            return;
        }
        let AstDeclData::Variable {
            var_type: Some(cursor_ty),
            init: Some(start),
            ..
        } = &mut cursor.data
        else {
            return;
        };
        if !Self::is_autotype_base(cursor_ty) {
            return;
        }
        let AstDeclData::Variable {
            var_type: Some(limit_ty),
            init: Some(end),
            ..
        } = &mut limit.data
        else {
            return;
        };
        let mut bound_type = |expr: &AstExpr| {
            self.auto_range_bound_type(expr).unwrap_or_else(|| {
                self.autotype_error_over(
                    expr.line,
                    expr.col,
                    expr.end_line,
                    expr.end_col,
                    "'auto' range bounds require built-in integer types",
                );
                AstType::new(TypePrim::Int)
            })
        };
        let ty = Self::common_range_integer_type(bound_type(start), bound_type(end));
        **cursor_ty = ty.clone();
        **limit_ty = ty;
    }

    fn auto_range_bound_type(&mut self, expr: &AstExpr) -> Option<AstType> {
        // The checker's general expression probe approximates arithmetic results.
        match &expr.data {
            AstExprData::Binary {
                op: 8..=13 | 17..=18,
                ..
            }
            | AstExprData::Unary { op: 8, .. } => return Some(AstType::new(TypePrim::Int)),
            AstExprData::Binary {
                op: 1..=5 | 14..=16,
                left,
                right,
            }
            | AstExprData::Ternary {
                then: left,
                else_: right,
                ..
            } => {
                return Some(Self::common_range_integer_type(
                    self.auto_range_bound_type(left)?,
                    self.auto_range_bound_type(right)?,
                ));
            }
            AstExprData::Binary {
                op: 6..=7, left, ..
            }
            | AstExprData::Unary {
                op: 5..=7,
                operand: left,
                ..
            }
            | AstExprData::Assign { target: left, .. }
            | AstExprData::Paren(left) => return self.auto_range_bound_type(left),
            AstExprData::Comma(items) => return self.auto_range_bound_type(items.last()?),
            _ => {}
        }
        let ty = self.probe_expr_type(expr).ok()?;
        let ty = self.for_in_alias_type(&ty);
        if !Self::is_integral_type(&ty)
            || ty.prim == TypePrim::Bool
            || ty.is_complex
            || ty.is_atomic
            || ty.is_atomic_type
            || ty.is_bitint
        {
            return None;
        }
        let (prim, unsigned) = match ty.prim {
            TypePrim::Char | TypePrim::Short | TypePrim::Signed => (TypePrim::Int, false),
            TypePrim::Unsigned => (TypePrim::Int, true),
            prim => (prim, ty.is_unsigned),
        };
        let mut promoted = AstType::new(prim);
        promoted.is_unsigned = unsigned;
        Some(promoted)
    }

    fn common_range_integer_type(mut wide: AstType, mut narrow: AstType) -> AstType {
        // Clang SemaExpr.cpp, handleIntegerConversion: equal width can require unsigned even at higher rank.
        let rank = |ty: &AstType| match ty.prim {
            TypePrim::LongLong => 3,
            TypePrim::Long => 2,
            _ => 1,
        };
        if rank(&wide) < rank(&narrow) {
            std::mem::swap(&mut wide, &mut narrow);
        }
        if narrow.is_unsigned
            && Self::integral_bit_width(&wide) == Self::integral_bit_width(&narrow)
        {
            wide.is_unsigned = true;
        }
        wide
    }

    fn resolve_autotype_stmt(&mut self, s: &mut AstStmt) {
        match &mut s.data {
            AstStmtData::Decl(d) => self.resolve_autotype_decl(d, true),
            AstStmtData::Expr(e) => self.resolve_autotype_expr(e),
            AstStmtData::Compound(stmts) => {
                self.resolve_auto_range_bounds(stmts);
                self.scope_vars.push(Vec::new());
                for st in stmts.iter_mut() {
                    self.resolve_autotype_stmt(st);
                }
                self.scope_vars.pop();
            }
            AstStmtData::If { cond, then, else_ } => {
                self.resolve_autotype_expr(cond);
                self.resolve_autotype_stmt(then);
                if let Some(el) = else_.as_deref_mut() {
                    self.resolve_autotype_stmt(el);
                }
            }
            AstStmtData::Switch { expr, body } => {
                self.resolve_autotype_expr(expr);
                self.resolve_autotype_stmt(body);
            }
            AstStmtData::SwitchPat {
                expr,
                arms,
                default_body,
                ..
            } => {
                self.resolve_autotype_expr(expr);
                for arm in arms.iter_mut() {
                    if let AstPattern::Bind { ty, .. } = &mut arm.pattern {
                        self.reject_autotype_in_type(
                            ty,
                            arm.line,
                            arm.col,
                            arm.end_line,
                            arm.end_col,
                            "in a pattern binding type",
                        );
                    }
                    if let Some(g) = arm.guard.as_deref_mut() {
                        self.resolve_autotype_expr(g);
                    }
                    self.resolve_autotype_stmt(&mut arm.body);
                }
                if let Some(b) = default_body.as_deref_mut() {
                    self.resolve_autotype_stmt(b);
                }
            }
            AstStmtData::Case { value, body } => {
                self.resolve_autotype_expr(value);
                self.resolve_autotype_stmt(body);
            }
            AstStmtData::Default(body)
            | AstStmtData::Finally(body)
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Defer(body) => self.resolve_autotype_stmt(body),
            AstStmtData::While { cond, body } => {
                self.resolve_autotype_expr(cond);
                self.resolve_autotype_stmt(body);
            }
            AstStmtData::Do { body, cond } => {
                self.resolve_autotype_stmt(body);
                self.resolve_autotype_expr(cond);
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                self.scope_vars.push(Vec::new());
                if let Some(i) = init.as_deref_mut() {
                    self.resolve_autotype_stmt(i);
                }
                if let Some(c) = cond.as_deref_mut() {
                    self.resolve_autotype_expr(c);
                }
                if let Some(i) = incr.as_deref_mut() {
                    self.resolve_autotype_expr(i);
                }
                self.resolve_autotype_stmt(body);
                self.scope_vars.pop();
            }
            AstStmtData::ForIn { .. } => {
                if self.lower_for_in(s) {
                    self.resolve_autotype_stmt(s);
                }
            }
            AstStmtData::Return(expr) => {
                if let Some(e) = expr.as_deref_mut() {
                    self.resolve_autotype_expr(e);
                }
            }
            AstStmtData::Throw(expr) => {
                if let Some(e) = expr.as_deref_mut() {
                    self.resolve_autotype_expr(e);
                }
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.resolve_autotype_stmt(try_block);
                for c in catches.iter_mut() {
                    self.resolve_autotype_stmt(c);
                }
                if let Some(f) = finally_block.as_deref_mut() {
                    self.resolve_autotype_stmt(f);
                }
            }
            AstStmtData::Catch { param, body } => {
                if let Some(pt) = param.par_type.as_deref() {
                    if self.cst_type_mentions_autotype(pt) {
                        self.autotype_error_over(
                            s.line,
                            s.col,
                            s.end_line,
                            s.end_col,
                            "'auto' cannot be used in a catch parameter type",
                        );
                    }
                }
                self.scope_vars.push(Vec::new());
                if let Some(ref name) = param.name {
                    let t = param
                        .par_type
                        .as_deref()
                        .map(Self::cst_type_to_ast_type)
                        .unwrap_or_else(|| AstType::new(TypePrim::Id));
                    self.scope_vars.last_mut().unwrap().push((
                        name.clone(),
                        t,
                        param.is_register,
                        None,
                        None,
                    ));
                }
                self.resolve_autotype_stmt(body);
                self.scope_vars.pop();
            }
            AstStmtData::Synchronized { lock, body } => {
                self.resolve_autotype_expr(lock);
                self.resolve_autotype_stmt(body);
            }
            AstStmtData::Asm {
                outputs, inputs, ..
            } => {
                for o in outputs.iter_mut() {
                    self.resolve_autotype_expr(&mut o.expr);
                }
                for i in inputs.iter_mut() {
                    self.resolve_autotype_expr(&mut i.expr);
                }
            }
            AstStmtData::Attributed { statement, .. } => {
                if let Some(inner) = statement {
                    self.resolve_autotype_stmt(inner);
                }
            }
            _ => {}
        }
    }

    fn resolve_autotype_expr(&mut self, e: &mut AstExpr) {
        match &mut e.data {
            AstExprData::Cast { target_type, expr } => {
                self.reject_autotype_in_type(
                    target_type,
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "in a cast",
                );
                self.resolve_autotype_expr(expr);
            }
            AstExprData::Sizeof { type_expr, expr } => {
                self.reject_autotype_in_type(
                    type_expr,
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "in a 'sizeof' operand",
                );
                if let Some(x) = expr.as_deref_mut() {
                    self.resolve_autotype_expr(x);
                }
            }
            AstExprData::Alignof(t) => {
                self.reject_autotype_in_type(
                    t,
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "in an '_Alignof' operand",
                );
            }
            AstExprData::TypeLiteral(t) => {
                self.reject_autotype_in_type(
                    t,
                    e.line,
                    e.col,
                    e.end_line,
                    e.end_col,
                    "in a type literal",
                );
            }
            AstExprData::Generic { control, assocs } => {
                self.resolve_autotype_expr(control);
                for a in assocs.iter_mut() {
                    if let Some(t) = a.type_name.as_ref() {
                        self.reject_autotype_in_type(
                            t,
                            e.line,
                            e.col,
                            e.end_line,
                            e.end_col,
                            "in a generic association",
                        );
                    }
                    self.resolve_autotype_expr(&mut a.expr);
                }
            }
            AstExprData::Block {
                params,
                return_type,
                body,
                ..
            } => {
                for (t, _) in params.iter_mut() {
                    self.reject_autotype_in_type(
                        t,
                        e.line,
                        e.col,
                        e.end_line,
                        e.end_col,
                        "in a block parameter type",
                    );
                }
                if let Some(rt) = return_type.as_deref() {
                    self.reject_autotype_in_type(
                        rt,
                        e.line,
                        e.col,
                        e.end_line,
                        e.end_col,
                        "as a block return type",
                    );
                }
                if let Some(b) = body.as_deref_mut() {
                    let old_ret = std::mem::replace(
                        &mut self.current_return_type,
                        return_type.as_deref().cloned(),
                    );
                    self.scope_vars.push(Vec::new());
                    let bound: Vec<_> = params
                        .iter()
                        .filter(|(_, n)| !n.is_empty())
                        .map(|(t, n)| (n.clone(), t.clone(), false, None, None))
                        .collect();
                    self.scope_vars.last_mut().unwrap().extend(bound);
                    self.resolve_autotype_stmt(b);
                    self.scope_vars.pop();
                    self.current_return_type = old_ret;
                }
            }
            AstExprData::StmtExpr(body) => {
                self.scope_vars.push(Vec::new());
                for s in body.iter_mut() {
                    self.resolve_autotype_stmt(s);
                }
                self.scope_vars.pop();
            }
            AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
                self.resolve_autotype_expr(obj);
            }
            AstExprData::MsgSend { receiver, args, .. } => {
                self.resolve_autotype_expr(receiver);
                for a in args.iter_mut() {
                    self.resolve_autotype_expr(a);
                }
            }
            AstExprData::FuncCall { callee, args, .. } => {
                if let Some(c) = callee.as_deref_mut() {
                    self.resolve_autotype_expr(c);
                }
                for a in args.iter_mut() {
                    self.resolve_autotype_expr(a);
                }
            }
            AstExprData::Unary { operand, .. } => self.resolve_autotype_expr(operand),
            AstExprData::Binary { left, right, .. } => {
                self.resolve_autotype_expr(left);
                self.resolve_autotype_expr(right);
            }
            AstExprData::Assign { target, value } => {
                self.resolve_autotype_expr(target);
                self.resolve_autotype_expr(value);
            }
            AstExprData::ArrayLit(v) | AstExprData::InitList(v) | AstExprData::Comma(v) => {
                for x in v.iter_mut() {
                    self.resolve_autotype_expr(x);
                }
            }
            AstExprData::DesignatedInit { designators, expr } => {
                for d in designators.iter_mut() {
                    if let AstDesignator::Index(x) = d {
                        self.resolve_autotype_expr(x);
                    }
                }
                self.resolve_autotype_expr(expr);
            }
            AstExprData::DictLit { keys, values } => {
                for x in keys.iter_mut() {
                    self.resolve_autotype_expr(x);
                }
                for x in values.iter_mut() {
                    self.resolve_autotype_expr(x);
                }
            }
            AstExprData::Paren(inner)
            | AstExprData::Await { inner, .. }
            | AstExprData::Boxed(inner) => self.resolve_autotype_expr(inner),
            AstExprData::Subscript { object, key } => {
                self.resolve_autotype_expr(object);
                self.resolve_autotype_expr(key);
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.resolve_autotype_expr(cond);
                self.resolve_autotype_expr(then);
                self.resolve_autotype_expr(else_);
            }
            _ => {}
        }
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access_method(name: &str, is_class_method: bool, access: MethodAccess, body: bool) -> AstDecl {
        AstDecl {
            kind: AstDeclKind::Method,
            name: Some(name.to_string()),
            line: 1,
            col: 1,
            data: AstDeclData::Method {
                method_sym: None,
                is_class_method,
                access: Some(access),
                origin: None,
                return_type: None,
                params: None,
                has_variadic: false,
                typed_variadic: None,
                body: body.then(|| Box::new(AstStmt {
                    kind: AstStmtKind::Compound,
                    line: 1,
                    col: 1,
                    data: AstStmtData::Compound(Vec::new()),
                    end_line: 1,
                    end_col: 1,
                })),
                throws: None,
                async_marker: false,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 1,
            end_col: 1,
        }
    }

    fn access_class(name: &str, parent: Option<&str>, methods: Vec<AstDecl>, implementation: bool) -> AstDecl {
        AstDecl {
            kind: AstDeclKind::Class,
            name: Some(name.to_string()),
            line: 1,
            col: 1,
            data: AstDeclData::Class {
                cls_sym: None,
                super_name: parent.map(str::to_string),
                protocols: Vec::new(),
                type_params: Vec::new(),
                type_bounds: Vec::new(),
                methods,
                ivars: Vec::new(),
                properties: Vec::new(),
                impl_vars: Vec::new(),
                is_implementation: implementation,
                is_category: false,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 1,
            end_col: 1,
        }
    }

    #[test]
    fn object_method_access_resolves_inherited_instance_and_class_methods() {
        let declarations = vec![
            access_class(
                "Base",
                Some("tuzo_root"),
                vec![
                    access_method("secret", false, MethodAccess::Private, false),
                    access_method("guarded", false, MethodAccess::Protected, false),
                    access_method("classSecret", true, MethodAccess::Private, false),
                    access_method("classGuarded", true, MethodAccess::Protected, false),
                ],
                false,
            ),
            access_class("Child", Some("Base"), Vec::new(), false),
            access_class("Child", Some("tuzo_root"), Vec::new(), true),
        ];
        let access = ObjectMethodAccess::from_decls(&declarations);
        assert_eq!(access.resolve("Child", "secret", false), Some(("Base", (MethodAccess::Private, None))));
        assert_eq!(access.resolve("Child", "classGuarded", true), Some(("Base", (MethodAccess::Protected, None))));
        assert!(!access.permits(Some("Child"), "Base", (MethodAccess::Private, None), true));
        assert!(access.permits(Some("Child"), "Base", (MethodAccess::Protected, None), true));
        assert!(!access.permits(Some("Other"), "Base", (MethodAccess::Protected, None), true));
        assert!(access.permits(Some("Base"), "Base", (MethodAccess::Private, None), true));
    }

    #[test]
    fn object_method_access_defaults_missing_label_to_public() {
        let declaration = access_class(
            "Widget",
            Some("tuzo_root"),
            vec![access_method("draw", false, MethodAccess::Public, false)],
            false,
        );
        let access = ObjectMethodAccess::from_decls(&[declaration]);
        assert_eq!(access.resolve("Widget", "draw", false), Some(("Widget", (MethodAccess::Public, None))));
        assert!(access.permits(None, "Widget", (MethodAccess::Public, None), true));
    }

    /// Build `self->_x` (an instance-ivar access via self).
    fn self_ivar_expr() -> AstExpr {
        AstExpr {
            kind: AstExprKind::IvarRef,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::IvarRef {
                ivar: Some("_x".into()),
                cls: Some("Foo".into()),
                obj: Box::new(AstExpr {
                    kind: AstExprKind::Self_,
                    expr_type: None,
                    line: 1,
                    col: 1,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "self".into(),
                    },
                    end_line: 0,
                    end_col: 0,
                }),
            },
            end_line: 0,
            end_col: 0,
        }
    }

    /// Check a one-statement method body `_x;` and return the checker result.
    fn check_method(is_class_method: bool) -> i32 {
        let body = AstStmt {
            kind: AstStmtKind::Expr,
            line: 1,
            col: 1,
            data: AstStmtData::Expr(self_ivar_expr()),
            end_line: 0,
            end_col: 0,
        };
        let method = AstDecl {
            kind: AstDeclKind::Method,
            name: Some("foo".into()),
            line: 1,
            col: 1,
            data: AstDeclData::Method {
                method_sym: None,
                access: None,
                origin: None,
                is_class_method,
                return_type: None,
                params: None,
                has_variadic: false,
                typed_variadic: None,
                throws: None,
                async_marker: false,
                body: Some(Box::new(body)),
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        };
        let mut unit = AstUnit {
            decls: vec![method],
            filename: String::new(),
            unit_id: None,
            unit_packages: Default::default(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        };
        let mut c = Checker::new(None);
        c.check(&mut unit)
    }

    #[test]
    fn block_call_checks_arity_and_incompatible_pointer_types() {
        let mut checker = Checker::new(None);
        let mut block = AstType::new(TypePrim::Int);
        block.is_block = true;
        let mut first = AstType::new(TypePrim::Int);
        let mut second = AstType::new(TypePrim::Int);
        second.is_pointer = true;
        first.next = Some(Box::new(second));
        block.block_params = Some(Box::new(first));
        let args = vec![
            AstExpr {
                kind: AstExprKind::Int,
                expr_type: Some(Box::new(AstType::new(TypePrim::Int))),
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 2,
                data: AstExprData::Int(1),
            },
            AstExpr {
                kind: AstExprKind::Int,
                expr_type: Some(Box::new(AstType::new(TypePrim::Int))),
                line: 1,
                col: 4,
                end_line: 1,
                end_col: 5,
                data: AstExprData::Int(1),
            },
            AstExpr {
                kind: AstExprKind::Int,
                expr_type: None,
                line: 1,
                col: 7,
                end_line: 1,
                end_col: 8,
                data: AstExprData::Int(2),
            },
        ];
        checker.check_block_call(&block, &args, 1, 1);
        assert_eq!(checker.error_count, 2);
        assert!(checker.error_msg.contains("block call expects 2 arguments"));
        assert!(checker.error_msg.contains("argument 2 to block call"));

        let mut pointer_block = AstType::new(TypePrim::Int);
        pointer_block.is_block = true;
        let mut pointer_param = AstType::new(TypePrim::Void);
        pointer_param.is_pointer = true;
        pointer_block.block_params = Some(Box::new(pointer_param));
        let zero_arg = AstExpr {
            kind: AstExprKind::Int,
            expr_type: Some(Box::new(AstType::new(TypePrim::Int))),
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 2,
            data: AstExprData::Int(0),
        };
        checker.error_count = 0;
        checker.error_msg.clear();
        checker.check_block_call(&pointer_block, &[zero_arg], 1, 1);
        assert_eq!(checker.error_count, 0);
    }

    #[test]
    fn ivar_pointer_subscript_addition_preserves_integer_type() {
        let mut checker = Checker::new(None);
        let mut element = AstType::new(TypePrim::Named);
        element.name = Some("size_t".into());
        let mut pointer = AstType::new(TypePrim::Named);
        pointer.name = Some("size_t".into());
        pointer.is_pointer = true;
        pointer.subtype = Some(Box::new(element.clone()));
        checker
            .ivar_types
            .insert(("IndexSet".into(), "_starts".into()), pointer);

        let ivar = AstExpr {
            kind: AstExprKind::IvarRef,
            expr_type: None,
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 8,
            data: AstExprData::IvarRef {
                obj: Box::new(AstExpr {
                    kind: AstExprKind::VarRef,
                    expr_type: None,
                    line: 1,
                    col: 1,
                    end_line: 1,
                    end_col: 5,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "self".into(),
                    },
                }),
                ivar: Some("_starts".into()),
                cls: Some("IndexSet".into()),
            },
        };
        let subscript = AstExpr {
            kind: AstExprKind::Subscript,
            expr_type: None,
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 12,
            data: AstExprData::Subscript {
                object: Box::new(ivar),
                key: Box::new(AstExpr {
                    kind: AstExprKind::Int,
                    expr_type: None,
                    line: 1,
                    col: 10,
                    end_line: 1,
                    end_col: 11,
                    data: AstExprData::Int(0),
                }),
            },
        };
        checker
            .scope_vars
            .push(vec![("offset".into(), element.clone(), false, None, None)]);
        let mut sum = AstExpr {
            kind: AstExprKind::Binary,
            expr_type: None,
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 16,
            data: AstExprData::Binary {
                op: 0,
                left: Box::new(subscript),
                right: Box::new(AstExpr {
                    kind: AstExprKind::VarRef,
                    expr_type: None,
                    line: 1,
                    col: 14,
                    end_line: 1,
                    end_col: 20,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "offset".into(),
                    },
                }),
            },
        };
        let actual = checker.check_expr(&mut sum).unwrap();
        assert_eq!(actual.name.as_deref(), Some("size_t"));
    }

    #[test]
    fn subscript_preserves_pointer_element_type() {
        let mut checker = Checker::new(None);
        let mut element = AstType::new(TypePrim::Named);
        element.name = Some("Widget".into());
        element.is_pointer = true;
        let mut array = AstType::new(TypePrim::Named);
        array.is_pointer = true;
        array.subtype = Some(Box::new(element.clone()));
        checker
            .scope_vars
            .push(vec![("items".into(), array, false, None, None)]);
        let mut expr = AstExpr {
            kind: AstExprKind::Subscript,
            expr_type: None,
            line: 1,
            col: 1,
            end_line: 1,
            end_col: 8,
            data: AstExprData::Subscript {
                object: Box::new(AstExpr {
                    kind: AstExprKind::VarRef,
                    expr_type: None,
                    line: 1,
                    col: 1,
                    end_line: 1,
                    end_col: 6,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "items".into(),
                    },
                }),
                key: Box::new(AstExpr {
                    kind: AstExprKind::Int,
                    expr_type: None,
                    line: 1,
                    col: 7,
                    end_line: 1,
                    end_col: 8,
                    data: AstExprData::Int(0),
                }),
            },
        };
        assert_eq!(
            checker.check_expr(&mut expr).unwrap().name.as_deref(),
            Some("Widget")
        );
        assert!(expr.expr_type.as_ref().unwrap().is_pointer);
    }

    #[test]
    fn block_call_returns_declared_subtype() {
        let mut block = AstType::new(TypePrim::Int);
        block.is_block = true;
        block.subtype = Some(Box::new(AstType::new(TypePrim::Bool)));
        let result = block.subtype.as_deref().cloned();
        assert_eq!(result.unwrap().prim, TypePrim::Bool);
    }

    #[test]
    fn class_method_ivar_access_is_error() {
        assert_eq!(
            check_method(true),
            -1,
            "class method ('+') must not access instance ivars (self is the class)"
        );
    }

    #[test]
    fn instance_method_ivar_access_is_ok() {
        assert_eq!(
            check_method(false),
            0,
            "instance method ('-') may access instance ivars"
        );
    }

    #[test]
    fn stdio_format_specifiers_handle_scanf_suppression_and_scanset() {
        assert_eq!(
            Checker::format_specifiers("%d %*3s %[^,]", true),
            vec!['d', '[']
        );
        assert_eq!(
            Checker::format_specifiers("%02ld %.2f %% %s", false),
            vec!['d', 'f', 's']
        );
        assert_eq!(
            Checker::format_specifiers("%*.*f", false),
            vec!['d', 'd', 'f']
        );
    }

    #[test]
    fn scanf_format_kind_requires_matching_output_pointer() {
        assert!(Checker::format_kinds_compatible(
            FormatArgKind::IntPtr,
            FormatArgKind::IntPtr
        ));
        assert!(!Checker::format_kinds_compatible(
            FormatArgKind::IntPtr,
            FormatArgKind::FloatPtr
        ));
    }

    /// Regression (referendum #3, gap 2): the -eh desugar hoists call-bearing
    /// subexpressions into `__auto_type __tuzo_eh_tmp_N` declarations. Looking
    /// those names up must return the type the initializer produced — the
    /// `__`-prefix builtin fallback (`__FILE__`/`__LINE__` → int) used to run
    /// FIRST and shadow the real binding, so the generic-argument check read
    /// `int` for an `NPMutableString *` temp and rejected valid code.
    #[test]
    fn eh_hoist_temp_resolves_to_declared_type_not_the_int_fallback() {
        let mut c = Checker::new(None);
        let mut npstring_ptr = AstType::new(TypePrim::Named);
        npstring_ptr.name = Some("NPString".into());
        npstring_ptr.is_pointer = true;
        c.scope_vars.push(vec![(
            "__tuzo_eh_tmp_0".to_string(),
            npstring_ptr,
            false,
            None,
            None,
        )]);
        let mut e = AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::VarRef {
                sym: None,
                name: "__tuzo_eh_tmp_0".into(),
            },
            end_line: 0,
            end_col: 0,
        };
        let got = c.check_expr(&mut e).expect("hoisted temp must have a type");
        assert_eq!(
            got.name.as_deref(),
            Some("NPString"),
            "the `__` builtin fallback must not shadow the hoisted temp's real type"
        );
        assert!(got.is_pointer, "hoisted object temp stays a pointer");
    }

    /// The reordering must not break the fallback it guards: genuine builtin
    /// macros are never registered in `scope_vars`, so they still resolve to
    /// int (and C string-literal builtins like `__FILE__` keep working).
    #[test]
    fn builtin_prefix_fallback_still_applies_when_not_in_scope() {
        let mut c = Checker::new(None);
        let mut e = AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::VarRef {
                sym: None,
                name: "__LINE__".into(),
            },
            end_line: 0,
            end_col: 0,
        };
        let got = c.check_expr(&mut e).expect("builtin must resolve");
        assert_eq!(
            got.prim,
            TypePrim::Int,
            "__LINE__ outside scope still takes the int fallback"
        );
    }

    /// Regression: the bare-receiver return-type fold used to collapse **every**
    /// pointer return to `id`, including plain C pointers. `- (const char *)
    /// UTF8String` therefore typed `[s UTF8String]` as an object, the -eh
    /// desugar's `__auto_type` temporary inherited `id`, and `printf("%s",
    /// [s UTF8String])` warned "expects a C string, but the argument is an
    /// object" — clang resolves the pointee and stays silent. Only object
    /// pointers may fold; `const char *` keeps its precision and classifies as
    /// the `%s` argument kind.
    #[test]
    fn c_pointer_return_is_not_folded_to_id() {
        let mut c = Checker::new(None);
        let mut cstr = AstType::new(TypePrim::Char);
        cstr.is_pointer = true;
        cstr.is_const = true;
        c.method_returns.insert("probeStr".to_string(), Some(cstr));
        let mut npstring_ptr = AstType::new(TypePrim::Named);
        npstring_ptr.name = Some("NPString".into());
        npstring_ptr.is_pointer = true;
        c.method_returns
            .insert("probeObj".to_string(), Some(npstring_ptr));

        let send_ty = |c: &mut Checker, sel: &str| {
            let receiver = AstExpr {
                kind: AstExprKind::VarRef,
                expr_type: None,
                line: 1,
                col: 1,
                data: AstExprData::VarRef {
                    sym: None,
                    name: "obj".into(),
                },
                end_line: 0,
                end_col: 0,
            };
            let mut e = AstExpr {
                kind: AstExprKind::MsgSend,
                expr_type: None,
                line: 1,
                col: 1,
                data: AstExprData::MsgSend {
                    receiver: Box::new(receiver),
                    method: Some(sel.into()),
                    vtable_index: -1,
                    is_class_method: false,
                    is_super: false,
                    super_name: None,
                    selector: sel.into(),
                    args: Vec::new(),
                },
                end_line: 0,
                end_col: 0,
            };
            c.check_expr(&mut e)
                .expect("declared method must have a result type")
        };

        let cstr_ty = send_ty(&mut c, "probeStr");
        assert_eq!(
            cstr_ty.prim,
            TypePrim::Char,
            "`const char *` must keep its pointee"
        );
        assert!(cstr_ty.is_pointer, "`const char *` must stay a pointer");
        // The hoisted `__auto_type` temporary inherits exactly this type.
        c.scope_vars.push(vec![(
            "__tuzo_eh_tmp_0".to_string(),
            cstr_ty,
            false,
            None,
            None,
        )]);
        let tmp_ref = AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::VarRef {
                sym: None,
                name: "__tuzo_eh_tmp_0".into(),
            },
            end_line: 0,
            end_col: 0,
        };
        assert_eq!(
            c.arg_format_kind(&tmp_ref, false),
            Some(FormatArgKind::Str),
            "`printf(\"%s\", [s UTF8String])` must read as a C string"
        );

        // Guard the reason the fold exists: a shared selector's object return
        // stays `id` for bare receivers.
        let obj_ty = send_ty(&mut c, "probeObj");
        assert_eq!(obj_ty.prim, TypePrim::Id, "object returns still fold to id");
    }

    /// Check `NPLog(fmt, …args)` as a one-statement method body.
    /// Returns (checker result, warnings).
    fn check_nplog(fmt: &str, args: Vec<AstExpr>) -> (i32, Vec<String>) {
        let mut call_args = vec![AstExpr {
            kind: AstExprKind::AtString,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::AtString(fmt.into()),
            end_line: 0,
            end_col: 0,
        }];
        call_args.extend(args);
        let call = AstExpr {
            kind: AstExprKind::FuncCall,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::FuncCall {
                value_type_receiver: None,
                func: None,
                name: "NPLog".into(),
                callee: None,
                args: call_args,
            },
            end_line: 0,
            end_col: 0,
        };
        let body = AstStmt {
            kind: AstStmtKind::Expr,
            line: 1,
            col: 1,
            data: AstStmtData::Expr(call),
            end_line: 0,
            end_col: 0,
        };
        let method = AstDecl {
            kind: AstDeclKind::Method,
            name: Some("foo".into()),
            line: 1,
            col: 1,
            data: AstDeclData::Method {
                method_sym: None,
                access: None,
                origin: None,
                is_class_method: false,
                return_type: None,
                params: None,
                has_variadic: false,
                typed_variadic: None,
                throws: None,
                async_marker: false,
                body: Some(Box::new(body)),
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        };
        let mut unit = AstUnit {
            decls: vec![method],
            filename: String::new(),
            unit_id: None,
            unit_packages: Default::default(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        };
        let mut c = Checker::new(None);
        let r = c.check(&mut unit);
        (r, c.warnings().to_vec())
    }

    fn lit_int(v: i64) -> AstExpr {
        AstExpr {
            kind: AstExprKind::Int,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::Int(v),
            end_line: 0,
            end_col: 0,
        }
    }

    fn lit_atstr(s: &str) -> AstExpr {
        AstExpr {
            kind: AstExprKind::AtString,
            expr_type: None,
            line: 1,
            col: 1,
            data: AstExprData::AtString(s.into()),
            end_line: 0,
            end_col: 0,
        }
    }

    #[test]
    fn nplog_percent_at_with_int_warns() {
        let (r, w) = check_nplog("count %@", vec![lit_int(42)]);
        assert_eq!(r, 0, "format mismatch is a warning, not an error");
        assert_eq!(w.len(), 1, "expected exactly one warning: {:?}", w);
        assert!(
            w[0].contains("%@"),
            "warning should name the specifier: {:?}",
            w
        );
    }

    #[test]
    fn nplog_percent_at_with_object_ok() {
        let (_, w) = check_nplog("obj %@", vec![lit_atstr("fine")]);
        assert!(w.is_empty(), "%@ with an object must not warn: {:?}", w);
    }

    #[test]
    fn nplog_scalar_format_ok() {
        let (_, w) = check_nplog("n %d", vec![lit_int(7)]);
        assert!(w.is_empty(), "%d with int must not warn: {:?}", w);
    }

    #[test]
    fn nplog_percent_at_count_mismatch_warns() {
        let (_, w) = check_nplog("%@ %@", vec![lit_atstr("only")]);
        assert_eq!(
            w.len(),
            1,
            "more %@ slots than args should warn once: {:?}",
            w
        );
    }

    /// Built-in arithmetic scalar types follow C's usual argument conversions.
    /// `[Max<int> max:a b:b]` rendered the type argument as `Named("int")`,
    /// which `arg_type_ok` compared against `TypePrim::Int` and rejected —
    /// printing the self-contradicting "argument of type 'int' does not match
    /// the container's declared element type 'int'". Variable receivers were
    /// unaffected because their `<...>` is parsed by the real type parser.
    #[test]
    fn generic_class_receiver_scalar_type_arg_is_a_scalar() {
        let ty =
            Checker::parse_generic_receiver_name("Max<int>").expect("specialized class receiver");
        let arg = ty.type_args.first().expect("type argument").clone();
        assert_eq!(
            arg.prim,
            TypePrim::Int,
            "`Max<int>` must carry Int, not Named"
        );
        // Follow the same path a method signature takes: substitute T → arg.
        let mut param = AstType::new(TypePrim::Param);
        param.name = Some("T".into());
        let sub =
            Checker::substitute_type_args(&param, std::slice::from_ref(&arg), &["T".to_string()]);
        assert_eq!(sub.prim, TypePrim::Int);
        let c = Checker::new(None);
        assert!(
            c.arg_type_ok(&sub, &AstType::new(TypePrim::Int)),
            "an int argument into an int container must pass"
        );
        assert!(
            c.arg_type_ok(&sub, &AstType::new(TypePrim::Float)),
            "C permits arithmetic scalar conversions for call arguments"
        );
    }

    #[test]
    fn builtin_prim_type_mirrors_parser_spellings() {
        let prim = |s: &str| Checker::builtin_prim_type(s).map(|t| t.prim);
        assert_eq!(prim("int"), Some(TypePrim::Int));
        assert_eq!(prim("const float"), Some(TypePrim::Float));
        assert_eq!(prim("long long"), Some(TypePrim::LongLong));
        assert_eq!(prim("unsigned long"), Some(TypePrim::Long));
        assert_eq!(prim("id"), Some(TypePrim::Id));
        assert_eq!(
            prim("size_t"),
            None,
            "typedefs stay Named — the checker never guesses"
        );
    }

    /// Build a bare binary comparison `1 <op> 2` carrying a real source span
    /// (line 1, cols 5..10) so the unused-family checks can be exercised.
    fn cmp_expr(op: i32) -> AstExpr {
        let lhs = lit_int(1);
        let rhs = lit_int(2);
        AstExpr {
            kind: AstExprKind::Binary,
            expr_type: None,
            line: 1,
            col: 5,
            data: AstExprData::Binary {
                op,
                left: Box::new(lhs),
                right: Box::new(rhs),
            },
            end_line: 1,
            end_col: 10,
        }
    }

    /// Check `expr;` as a statement and return the emitted diagnostics.
    fn check_expr_stmt(e: AstExpr, wall: bool) -> Vec<Diagnostic> {
        let mut c = Checker::new(None);
        c.wall = wall;
        let mut s = AstStmt {
            kind: AstStmtKind::Expr,
            line: 1,
            col: 1,
            data: AstStmtData::Expr(e),
            end_line: 1,
            end_col: 11,
        };
        c.check_stmt(&mut s);
        c.warnings_as_diagnostics()
    }

    // Frozen against clang: `/tmp/unused_cmp_probe.c` reports the discarded
    // comparison by operator family (`relational` / `equality comparison result
    // unused`), underlining the whole comparison. Only a bare Binary in a
    // discarded position qualifies — never a parenthesized one, never a
    // non-comparison binary, and never without tuzoc's own `-Wall`.
    #[test]
    fn discarded_equality_comparison_warns() {
        let w = check_expr_stmt(cmp_expr(12), true);
        assert_eq!(w.len(), 1, "expected exactly one warning: {:?}", w);
        assert_eq!(w[0].message, "equality comparison result unused");
        assert_eq!(w[0].col, 5, "the annotation starts at the left operand");
        assert_eq!(w[0].end_col, Some(10), "and covers the whole comparison");
    }

    #[test]
    fn discarded_relational_comparison_warns() {
        let w = check_expr_stmt(cmp_expr(8), true);
        assert_eq!(w.len(), 1, "expected exactly one warning: {:?}", w);
        assert_eq!(w[0].message, "relational comparison result unused");
    }

    #[test]
    fn parenthesized_comparison_is_a_different_family() {
        let inner = cmp_expr(12);
        let paren = AstExpr {
            kind: AstExprKind::Paren,
            expr_type: None,
            line: 1,
            col: 5,
            data: AstExprData::Paren(Box::new(inner)),
            end_line: 1,
            end_col: 11,
        };
        let w = check_expr_stmt(paren, true);
        assert!(
            w.is_empty(),
            "`(a == b);` is clang's -Wunused-value, not this family: {:?}",
            w
        );
    }

    #[test]
    fn non_comparison_binary_is_silent() {
        // `a + b;` — clang files this under `expression result unused`, which
        // this family deliberately does not cover.
        let w = check_expr_stmt(cmp_expr(0), true);
        assert!(
            w.is_empty(),
            "only comparison operators belong here: {:?}",
            w
        );
    }

    #[test]
    fn comparison_family_is_gated_on_wall() {
        let w = check_expr_stmt(cmp_expr(12), false);
        assert!(
            w.is_empty(),
            "the unused family must stay silent without -Wall: {:?}",
            w
        );
    }

    #[test]
    fn synthesized_comparison_is_never_blamed() {
        let mut e = cmp_expr(12);
        e.end_line = 0;
        let w = check_expr_stmt(e, true);
        assert!(
            w.is_empty(),
            "a node without a source origin has no position to report: {:?}",
            w
        );
    }

    // ── `-Wall` unused label ────────────────────────────────────────────────
    // C labels are FUNCTION-scoped: the verdict needs the whole body, because
    // a `goto` may name a label declared later. Frozen against clang
    // (`/tmp/unused_lbl_cmp.c`: `unused label 'back'` caret `^~~~~` covering
    // the name AND its colon).

    fn label_stmt(name: &str, line: usize, col: usize, end_col: usize) -> AstStmt {
        AstStmt {
            kind: AstStmtKind::Label,
            line,
            col,
            data: AstStmtData::Label(name.into()),
            end_line: line,
            end_col,
        }
    }

    fn goto_stmt(name: &str, line: usize, col: usize) -> AstStmt {
        AstStmt {
            kind: AstStmtKind::Goto,
            line,
            col,
            data: AstStmtData::Goto(name.into()),
            end_line: line,
            end_col: col + "goto ".len() + name.len(),
        }
    }

    /// Check `stmts` as one function body and return the warnings. The frame
    /// push/pop lives in `check_decl`'s Function arm, so this goes through the
    /// real path instead of calling `finish_label_scope` by hand.
    fn check_fn_body(stmts: Vec<AstStmt>, wall: bool) -> Vec<Diagnostic> {
        let body = AstStmt {
            kind: AstStmtKind::Compound,
            line: 1,
            col: 1,
            data: AstStmtData::Compound(stmts),
            end_line: 0,
            end_col: 0,
        };
        let mut f = AstDecl {
            kind: AstDeclKind::Function,
            name: Some("f".into()),
            line: 1,
            col: 1,
            data: AstDeclData::Function {
                param_array_bounds: Vec::new(),
                is_inline: false,
                is_extern: false,
                func_sym: None,
                return_type: None,
                params: None,
                body: Some(Box::new(body)),
                has_variadic: false,
                typed_variadic: None,
                is_static: false,
                name_line: 0,
                name_col: 0,
                throws: None,
                async_marker: false,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        };
        let mut c = Checker::new(None);
        c.wall = wall;
        c.check_decl(&mut f);
        c.warnings_as_diagnostics()
    }

    #[test]
    fn unused_label_warns_over_name_and_colon() {
        // `nope:` at (5,5)..(5,10) — clang's caret is `^~~~~` (name + colon).
        let w = check_fn_body(vec![label_stmt("nope", 5, 5, 10)], true);
        assert_eq!(w.len(), 1, "expected exactly one warning: {:?}", w);
        assert_eq!(w[0].message, "unused label 'nope'");
        assert_eq!(w[0].col, 5);
        assert_eq!(w[0].end_col, Some(10), "covers `nope:` including the colon");
    }

    #[test]
    fn label_targeted_by_goto_is_silent() {
        let w = check_fn_body(
            vec![label_stmt("out", 2, 1, 5), goto_stmt("out", 3, 1)],
            true,
        );
        assert!(w.is_empty(), "a `goto` names it: {:?}", w);
    }

    #[test]
    fn goto_before_label_still_counts_as_use() {
        // The verdict waits for the whole body — a forward `goto` is the
        // common shape (`if (bad) goto cleanup;`), so ordering must not matter.
        let w = check_fn_body(
            vec![goto_stmt("out", 2, 1), label_stmt("out", 3, 1, 5)],
            true,
        );
        assert!(w.is_empty(), "forward goto is a use: {:?}", w);
    }

    #[test]
    fn asm_goto_labels_count_as_use() {
        // `asm goto(... : : : : out)` targets a label with no `Goto` statement.
        let asm = AstStmt {
            kind: AstStmtKind::Asm,
            line: 2,
            col: 1,
            data: AstStmtData::Asm {
                is_volatile: false,
                is_goto: true,
                template: String::new(),
                outputs: Vec::new(),
                inputs: Vec::new(),
                clobbers: Vec::new(),
                labels: vec!["out".into()],
                goto_targets: None,
            },
            end_line: 2,
            end_col: 20,
        };
        let w = check_fn_body(vec![asm, label_stmt("out", 3, 1, 5)], true);
        assert!(w.is_empty(), "an asm goto label list is a use: {:?}", w);
    }

    #[test]
    fn label_family_is_gated_on_wall() {
        let w = check_fn_body(vec![label_stmt("nope", 5, 5, 10)], false);
        assert!(
            w.is_empty(),
            "the unused family must stay silent without -Wall: {:?}",
            w
        );
    }

    #[test]
    fn synthesized_label_is_never_blamed() {
        // The pattern pass wraps lowered arms in generated `goto`/label pairs;
        // those carry no source extent and belong to nobody's source code.
        let mut s = label_stmt("__pat_arm_0", 5, 5, 10);
        s.end_line = 0;
        s.end_col = 0;
        let w = check_fn_body(vec![s], true);
        assert!(
            w.is_empty(),
            "a node without a source origin has no position to report: {:?}",
            w
        );
    }

    #[test]
    fn generic_param_arguments_match_only_the_same_param() {
        let c = Checker::new(None);
        let mut param_t = AstType::new(TypePrim::Param);
        param_t.name = Some("T".into());
        let mut same_param = AstType::new(TypePrim::Param);
        same_param.name = Some("T".into());
        let mut other_param = AstType::new(TypePrim::Param);
        other_param.name = Some("U".into());
        let mut concrete_object = AstType::new(TypePrim::Named);
        concrete_object.name = Some("NSObject".into());
        concrete_object.is_pointer = true;

        assert!(c.arg_type_ok(&param_t, &same_param));
        assert!(!c.arg_type_ok(&param_t, &other_param));
        assert!(!c.arg_type_ok(&param_t, &concrete_object));
        assert!(!c.arg_type_ok(&concrete_object, &param_t));
    }

    #[test]
    fn same_spelling_scalar_is_accepted() {
        // A type argument that arrived as source text may still be `Named`
        // while the argument is the resolved scalar: equal spelling means
        // equal type, and rejecting it would print `'int' does not match 'int'`.
        let c = Checker::new(None);
        let mut named = AstType::new(TypePrim::Named);
        named.name = Some("int".into());
        assert!(c.arg_type_ok(&named, &AstType::new(TypePrim::Int)));
        assert!(!c.arg_type_ok(&named, &AstType::new(TypePrim::Char)));
    }

    fn enum_subject(name: &str) -> AstExpr {
        let mut ty = AstType::new(TypePrim::Named);
        ty.name = Some(name.into());
        ty.tag = TagKind::Enum;
        AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: Some(Box::new(ty)),
            line: 3,
            col: 12,
            data: AstExprData::VarRef {
                sym: None,
                name: "c".into(),
            },
            end_line: 3,
            end_col: 13,
        }
    }

    fn const_pattern(name: &str) -> AstPattern {
        AstPattern::Const(Box::new(AstExpr {
            kind: AstExprKind::VarRef,
            expr_type: None,
            line: 4,
            col: 14,
            data: AstExprData::VarRef {
                sym: None,
                name: name.into(),
            },
            end_line: 4,
            end_col: 14 + name.len(),
        }))
    }

    fn pat_arm(pattern: AstPattern, guard: Option<AstExpr>) -> AstArm {
        AstArm {
            pattern,
            guard: guard.map(Box::new),
            body: Box::new(AstStmt {
                kind: AstStmtKind::Compound,
                line: 4,
                col: 20,
                data: AstStmtData::Compound(Vec::new()),
                end_line: 4,
                end_col: 21,
            }),
            line: 4,
            col: 9,
            end_line: 4,
            end_col: 20,
        }
    }

    fn check_pat_switch(arms: Vec<AstArm>, has_default: bool) -> Checker {
        let mut c = Checker::new(None);
        c.enum_members.insert(
            "Color".into(),
            vec!["RED".into(), "GREEN".into(), "BLUE".into()],
        );
        let subject = enum_subject("Color");
        c.check_switch_pat_exhaustiveness(&subject, &arms, has_default);
        c
    }

    #[test]
    fn switch_pat_enum_exhaustiveness_reports_missing_member() {
        let c = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(const_pattern("GREEN"), None),
            ],
            false,
        );
        assert!(c.has_error, "a missing member must be an error");
        assert!(
            c.diagnostics
                .iter()
                .any(|d| d.message.contains("does not cover member(s): 'BLUE'")),
            "diagnostic must name the missing member: {:?}",
            c.diagnostics
        );
    }

    #[test]
    fn switch_pat_enum_exhaustiveness_accepts_full_coverage() {
        let c = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(const_pattern("GREEN"), None),
                pat_arm(const_pattern("BLUE"), None),
            ],
            false,
        );
        assert!(
            !c.has_error,
            "full coverage must stay silent: {:?}",
            c.diagnostics
        );
    }

    #[test]
    fn switch_pat_enum_exhaustiveness_stays_silent_when_uncertain() {
        // Each of these makes member identity / reachability unprovable; a
        // false positive would reject legal code, so every shape must opt out.
        let default_arm = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(const_pattern("GREEN"), None),
            ],
            true,
        );
        assert!(!default_arm.has_error, "default: opts out");

        let guard_arm = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(
                    const_pattern("GREEN"),
                    Some(AstExpr {
                        kind: AstExprKind::Int,
                        expr_type: None,
                        line: 4,
                        col: 30,
                        data: AstExprData::Int(1),
                        end_line: 4,
                        end_col: 31,
                    }),
                ),
            ],
            false,
        );
        assert!(!guard_arm.has_error, "a `when` guard opts out");

        let bind_arm = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(
                    AstPattern::Bind {
                        ty: Box::new(AstType::new(TypePrim::Void)),
                        name: "s".into(),
                        name_span: None,
                    },
                    None,
                ),
            ],
            false,
        );
        assert!(!bind_arm.has_error, "a type binding opts out");

        let cond_arm = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(
                    AstPattern::Cond(Box::new(AstExpr {
                        kind: AstExprKind::Int,
                        expr_type: None,
                        line: 4,
                        col: 15,
                        data: AstExprData::Int(10),
                        end_line: 4,
                        end_col: 17,
                    })),
                    None,
                ),
            ],
            false,
        );
        assert!(!cond_arm.has_error, "a dangling comparison opts out");

        let non_member_const = check_pat_switch(
            vec![
                pat_arm(const_pattern("RED"), None),
                pat_arm(const_pattern("UNRELATED"), None),
            ],
            false,
        );
        assert!(
            !non_member_const.has_error,
            "a constant that is not a member of this enum opts out"
        );
    }
}
