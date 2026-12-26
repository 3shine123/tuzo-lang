use crate::SourceSpan;

// clang/lib/Lex/LiteralSupport.cpp, NumericLiteralParser: the GNU imaginary
// marker is independent of the optional floating-point precision suffix.
pub fn imaginary_float_parts(raw: &str) -> Option<(&str, Option<u8>)> {
    let precision = |c: char| matches!(c, 'f' | 'F' | 'l' | 'L');
    let imaginary = ['i', 'I', 'j', 'J'];
    if let Some(body) = raw.strip_suffix(imaginary) {
        Some((
            body.strip_suffix(precision).unwrap_or(body),
            body.as_bytes()
                .last()
                .copied()
                .filter(|c| precision(*c as char)),
        ))
    } else {
        let body = raw.strip_suffix(precision)?.strip_suffix(imaginary)?;
        Some((body, raw.as_bytes().last().copied()))
    }
}

pub fn imaginary_float_value(raw: &str) -> Option<(f64, Option<u8>)> {
    let (body, suffix) = imaginary_float_parts(raw)?;
    let single = matches!(suffix, Some(b'f' | b'F'));
    let value = if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        hex_float_value(hex, single)
    } else if single {
        f64::from(body.parse::<f32>().ok()?)
    } else {
        body.parse::<f64>().ok()?
    };
    Some((value, suffix))
}

// llvm/lib/Support/APFloat.cpp, convertFromHexadecimalString: retain discarded bits for rounding.
/// Decode a lexer-validated hexadecimal significand and exponent, without the `0x` prefix.
pub fn hex_float_value(text: &str, single: bool) -> f64 {
    let (significand, exponent) = text.split_once(['p', 'P']).expect("lexed hex float");
    let negative = exponent.starts_with('-');
    let exponent = exponent
        .trim_start_matches(['+', '-'])
        .bytes()
        .fold(0_i64, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(i64::from(digit - b'0'))
        });
    let exponent = if negative { -exponent } else { exponent };
    let whole_digits = significand.find('.').unwrap_or(significand.len()) as i64;
    let (fraction_bits, bias) = if single { (23, 127) } else { (52, 1023) };
    let precision = fraction_bits + 1;
    let mut leading_exponent = None;
    let mut prefix = 0_u64;
    let mut stored = 0;
    let mut sticky = false;
    for (index, digit) in significand.chars().filter(|&c| c != '.').enumerate() {
        let digit = digit.to_digit(16).expect("lexed hex digit");
        for bit in (0..4).rev() {
            let set = digit & (1 << bit) != 0;
            if leading_exponent.is_none() {
                if !set {
                    continue;
                }
                leading_exponent =
                    Some(exponent.saturating_add(4 * (whole_digits - index as i64 - 1) + bit));
            }
            if stored <= precision {
                prefix = (prefix << 1) | u64::from(set);
                stored += 1;
            } else {
                sticky |= set;
            }
        }
    }
    let Some(exponent) = leading_exponent else {
        return 0.0;
    };
    if exponent > bias {
        return f64::INFINITY;
    }
    let min_normal = 1 - bias;
    let min_subnormal = min_normal - fraction_bits;
    if exponent < min_subnormal - 1 {
        return 0.0;
    }

    let keep = precision - (min_normal - exponent).max(0);
    let rounding_bits = keep + 1;
    if stored > rounding_bits {
        let discarded = stored - rounding_bits;
        sticky |= prefix & ((1 << discarded) - 1) != 0;
        prefix >>= discarded;
    } else {
        prefix <<= rounding_bits - stored;
    }
    let mut rounded = prefix >> 1;
    if prefix & 1 != 0 && (sticky || rounded & 1 != 0) {
        rounded += 1;
    }
    // Adding the rounded significand also handles a carry into the next exponent.
    let exponent_field = (exponent - min_normal).max(0) as u64;
    let bits = (exponent_field << fraction_bits) + rounded;
    if single {
        f64::from(f32::from_bits(bits as u32))
    } else {
        f64::from_bits(bits)
    }
}

// Type primitives
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypePrim {
    Void,
    Char,
    Short,
    Int,
    Long,
    LongLong,
    Float,
    Double,
    Bool,
    Signed,
    Unsigned,
    Id,
    Class,
    Sel,
    Instancetype,
    Named,
    Param,
}

// Aggregate tag keyword. The parser records which of the three C keywords
// introduced a tag; codegen must echo the same one back (`enum Mode m;` may
// NOT be rendered `struct Mode m;` — the tags are incompatible types in C).
// `None` means "no keyword recorded": paired with `is_struct` it renders as
// `struct`, which is what every struct-tagged type has always done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    None,
    Struct,
    Union,
    Enum,
}

impl TagKind {
    /// The C keyword to emit before a tag name. `None` renders as `struct`:
    /// types constructed before this field existed (and every type that is
    /// genuinely a struct) are tagged `None`, so their output is unchanged.
    pub fn keyword(self) -> &'static str {
        match self {
            TagKind::Union => "union",
            TagKind::Enum => "enum",
            TagKind::None | TagKind::Struct => "struct",
        }
    }
}

/// Nullability of a pointer type — ObjC's `nullable` / `nonnull` / unspecified
/// triple (PEP, see `docs/plans/nullability_plan.md`).
///
/// Deliberately a THREE-state enum, not a bool. The third state is what makes
/// the whole design work: `Unspecified` ("nobody said") and `NullUnspecified`
/// ("I explicitly decline to say") must be distinguishable, otherwise adding
/// an annotation retroactively changes the meaning of untouched declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Nullability {
    /// No annotation. In an `NP_ASSUME_NONNULL_BEGIN` / `END` region this is coerced to
    /// `Nonnull` by the parser.
    #[default]
    Unspecified,
    Nonnull,
    Nullable,
    /// `_Null_unspecified` — explicit "I don't care", an opt-out from the
    /// region's default. Distinct from `Unspecified` by design.
    NullUnspecified,
}

#[derive(Debug, Clone)]
pub struct CstType {
    pub prim: TypePrim,
    pub resolve_object_reference: bool,
    pub is_pointer: bool,
    pub is_const: bool,
    pub is_volatile: bool,
    /// C99 `restrict` qualifier (`int *restrict p`). Valid only on pointers.
    pub is_restrict: bool,
    pub is_block: bool,
    pub is_array: bool,
    pub is_struct: bool,
    pub tag: TagKind,
    pub is_fn_ptr: bool,
    pub is_function_type: bool,
    /// C99 `_Complex` (§6.2.5p13): `float _Complex x`. Pure passthrough — the
    /// base type renders unchanged and `_Complex` is appended when emitting C.
    pub is_complex: bool,
    pub is_long_double: bool,
    pub is_tuzo_bool: bool,
    /// C11 `_Atomic` applied as a type qualifier (`int _Atomic`).
    pub is_atomic: bool,
    /// C11 `_Atomic(type)` type specifier, equivalent to Clang's AtomicType.
    pub is_atomic_type: bool,
    pub is_block_qual: bool,
    pub is_weak_qual: bool,
    pub is_unsigned: bool,
    /// Explicit `signed char`; plain `char` remains target-dependent.
    pub is_signed_char: bool,
    pub array_size: i32,
    /// Symbolic array size identifier (e.g. `MAX_CHILDREN` in
    /// `FSNode *_children[MAX_CHILDREN];`). When Some, codegen emits the
    /// named size rather than `[]` (flexible array member).
    pub array_size_name: Option<String>,
    pub array_bound: Option<Box<CstExpr>>,
    pub adjusted_param_array_bound: Option<Box<CstExpr>>,
    pub param_array_suffix: Option<(bool, Vec<String>)>,
    pub subtype: Option<Box<CstType>>,
    pub name: Option<String>,
    pub block_name: Option<String>,
    pub block_params: Option<Box<CstType>>,
    pub next: Option<Box<CstType>>,
    pub attributes: Vec<String>,
    pub protocols: Vec<String>,
    pub type_args: Vec<CstType>,
    /// Nullability annotation (`nullable` / `nonnull` / unspecified). Purely a
    /// compile-time checker input — codegen never reads it, so the annotation
    /// costs zero at runtime (same contract as ObjC's).
    pub nulls: Nullability,
    pub assume_nonnull_on_object_reference: bool,
    pub nullability_prefix_position: Option<(usize, usize)>,
    /// Anonymous inline struct/union body, as raw source text (`{ … }`), for a
    /// type spelled `struct { … }` / `union { … }` directly in a declaration
    /// (C99 6.7.2.1). `name` is `None` on this path. Codegen re-emits the text
    /// verbatim so the layout survives the round trip.
    pub anon_struct_body: Option<String>,
    /// Parsed members of the inline aggregate body above. The raw text alone
    /// cannot answer layout questions (TUIR does not re-parse source), so the
    /// declaration list is retained as well. Empty when the body was skipped or
    /// the field is not an inline aggregate.
    pub anon_struct_fields: Vec<CstDecl>,
    /// GNU attributes written at the tag position of the inline body
    /// (`struct __attribute__((packed)) { … }`).
    pub anon_struct_attributes: Vec<String>,
    /// C23 attribute groups written at the same position
    /// (`struct [[gnu::packed]] { … }`).
    pub anon_struct_std_attributes: Vec<CstAttributeGroup>,
    /// Function-pointer type whose parameter list ends in `...`
    /// (`int (*fp)(int, ...)`). The ellipsis belongs to the *type* here, not to
    /// a declaration, so it needs its own marker — dropping it made the cast
    /// signature-inexact (AGENTS.md iron law 6) and the call "too many
    /// arguments".
    pub is_variadic: bool,
    /// C23 bit-precise integer type `_BitInt(N)` (ISO/IEC 9899:2024 6.7.3.1).
    /// `prim` stays `Int`; signedness lives in `is_unsigned`, and the width is
    /// part of the type identity (6.2.5p5: each N is a distinct type).
    pub is_bitint: bool,
    /// Constant-folded N. `None` means the width is a legal integer constant
    /// expression the parser cannot fold without type layout (e.g.
    /// `sizeof(int) * 8`); `bitint_width_text` still preserves the spelling.
    pub bitint_width: Option<u32>,
    /// Original width spelling, for lossless re-emission (the folded value can
    /// come from a macro or constant expression the source did not spell as a
    /// decimal literal).
    pub bitint_width_text: Option<String>,
    pub typeof_type: Option<Box<CstType>>,
    pub typeof_expr: Option<Box<CstExpr>>,
    pub typeof_unqual: bool,
    /// C23 standard attributes that are semantically attributes on the function type.
    pub function_type_attributes: Vec<CstAttributeGroup>,
}

impl CstType {
    pub fn new(prim: TypePrim) -> Self {
        CstType {
            prim,
            resolve_object_reference: false,
            is_pointer: false,
            is_const: false,
            is_volatile: false,
            is_restrict: false,
            is_block: false,
            is_array: false,
            is_struct: false,
            tag: TagKind::None,
            is_fn_ptr: false,
            is_function_type: false,
            is_complex: false,
            is_long_double: false,
            is_tuzo_bool: false,
            is_atomic: false,
            is_atomic_type: false,
            is_block_qual: false,
            is_weak_qual: false,
            is_unsigned: false,
            is_signed_char: false,
            array_size: 0,
            subtype: None,
            name: None,
            block_name: None,
            block_params: None,
            next: None,
            attributes: Vec::new(),
            protocols: Vec::new(),
            type_args: Vec::new(),
            array_size_name: None,
            array_bound: None,
            adjusted_param_array_bound: None,
            param_array_suffix: None,
            nulls: Nullability::Unspecified,
            assume_nonnull_on_object_reference: false,
            nullability_prefix_position: None,
            anon_struct_body: None,
            anon_struct_fields: Vec::new(),
            anon_struct_attributes: Vec::new(),
            anon_struct_std_attributes: Vec::new(),
            is_variadic: false,
            is_bitint: false,
            bitint_width: None,
            bitint_width_text: None,
            typeof_type: None,
            typeof_expr: None,
            typeof_unqual: false,
            function_type_attributes: Vec::new(),
        }
    }
}

// Expression kinds
/// One link of a C99 designated-initializer designator chain:
/// `.field` or `[index]`. A full designator is a chain, e.g. `[2].y`.
#[derive(Debug, Clone)]
pub enum CstDesignator {
    Member(String),
    Index(Box<CstExpr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CstExprKind {
    Ident,
    Integer,
    Float,
    String,
    AtString,
    Char,
    Bool,
    Nil,
    Null,
    /// C23 predefined constant `nullptr` (ISO/IEC 9899:2024 6.4.4.6). Its
    /// payload is `CstExprData::Integer(0)`; the type (`nullptr_t`) is attached
    /// by the elaborator so the checker can apply pointer, not integer,
    /// conversions.
    Nullptr,
    Self_,
    Super,
    Cmd,
    Selector,
    Encode,
    Protocol,
    ArrayLit,
    DictLit,
    NumberLit,
    DesignatedInit,
    Block,
    InitList,
    Unary,
    Binary,
    Ternary,
    Assign,
    Conditional,
    Cast,
    Sizeof,
    Typeof,
    Alignof,
    TypeLiteral,
    MessageSend,
    DotAccess,
    Arrow,
    Subscript,
    Call,
    Comma,
    Paren,
    /// `await <expr>` — suspension point inside an async method. The parser
    /// accepts `await` as a contextual keyword (it stays a legal C
    /// identifier elsewhere, e.g. `int await = 1;`).
    Await,
    /// `@(expr)` — boxed-expression literal. The parser cannot pick the
    /// `NPNumber` factory (it has no types), so the node is carried through
    /// to the checker, which rewrites it by the expression's static type.
    Boxed,
    /// GNU C statement expression `({ stmts...; value; })` — the EH backend
    /// emits one per caught evaluation. The value is the last expression
    /// statement of the body.
    StmtExpr,
    /// C11 `_Generic ( controlling , assoc-list )` generic selection (§6.5.1).
    Generic,
}

// Statement kinds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CstStmtKind {
    Expr,
    Compound,
    If,
    Switch,
    Case,
    Default,
    While,
    Do,
    For,
    ForIn,
    Break,
    Continue,
    Return,
    Goto,
    Label,
    Try,
    Catch,
    Finally,
    Throw,
    Synchronized,
    Autoreleasepool,
    NoArc,
    Decl,
    Asm,
    Defer,
    /// C23 attribute-declaration (`[[fallthrough]];`) or a statement carrying
    /// leading standard attributes (`[[likely]] if (...)`,
    /// `[[maybe_unused]] label:`).
    Attributed,
}

// Declaration kinds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CstDeclKind {
    Function,
    Variable,
    Typedef,
    Struct,
    Union,
    Enum,
    ClassInterface,
    ClassImplementation,
    CategoryInterface,
    CategoryImplementation,
    Protocol,
    ForwardClass,
    ForwardProtocol,
    Method,
    Property,
    Ivar,
    IvarList,
    Namespace,
    Using,
    Asm,
    RawLine,
}

/// Typed named tail of a Tuzo method variadic parameter list (`...(int)values`).
#[derive(Debug, Clone)]
pub struct CstTypedVariadicParam {
    pub par_type: Box<CstType>,
    pub name: String,
    pub span: Option<SourceSpan>,
}

// Parameter
#[derive(Debug, Clone)]
pub struct CstParam {
    pub par_type: Option<Box<CstType>>,
    pub name: Option<String>,
    pub external_name: Option<String>,
    pub next: Option<Box<CstParam>>,
    /// ISO C `register` storage class on this parameter. It is a declaration
    /// property, not an attribute: no `__attribute__` spelling is emitted.
    pub is_register: bool,
    /// Raw `__attribute__((...))` spellings.
    pub attributes: Vec<String>,
    /// C23 standard attribute groups (`[[maybe_unused]]`) on this parameter.
    /// Kept apart from the GNU spelling, like every other declaration.
    pub std_attributes: Vec<CstAttributeGroup>,
}

// Expression node
#[derive(Debug, Clone)]
pub struct CstExpr {
    pub kind: CstExprKind,
    pub expr_type: Option<Box<CstType>>,
    pub line: usize,
    pub col: usize,
    /// Exclusive end of the node's extent, same conventions as `line` / `col`
    /// (line is an expanded-buffer line, column is already remapped to the
    /// source by the parser). `0` means "not stamped" — a synthesized node
    /// that never had tokens of its own. Together with `line`/`col` this is
    /// what `SourceMap::span_from_node` turns into a real file/byte span.
    pub end_line: usize,
    pub end_col: usize,
    pub data: CstExprData,
}

#[derive(Debug, Clone)]
pub enum CstExprData {
    Ident(String),
    Integer(i64),
    Float(f64),
    /// Float literal preserved verbatim (`2.0i`, `1e3j`) — imaginary suffixes
    /// (§6.4.4.2) carry semantics the f64 path would drop, so these pass
    /// through to C as raw text.
    FloatRaw(String),
    String(String),
    AtString(String),
    /// Character constant value. Multi-character constants (`'ntlm'`) are
    /// `int` in C, so the payload holds the packed value, not one byte.
    Char(i64),
    Bool(bool),
    Message {
        receiver: Box<CstExpr>,
        selector: String,
        args: Vec<CstExpr>,
    },
    Dot {
        object: Box<CstExpr>,
        property: String,
    },
    Arrow {
        object: Box<CstExpr>,
        property: String,
    },
    Subscript {
        object: Box<CstExpr>,
        key: Box<CstExpr>,
    },
    Call {
        callee: Box<CstExpr>,
        args: Vec<CstExpr>,
    },
    Binary {
        op: i32,
        left: Box<CstExpr>,
        right: Box<CstExpr>,
    },
    Assign {
        target: Box<CstExpr>,
        value: Box<CstExpr>,
    },
    Unary {
        op: i32,
        operand: Box<CstExpr>,
        is_postfix: bool,
    },
    Ternary {
        cond: Box<CstExpr>,
        true_expr: Box<CstExpr>,
        false_expr: Box<CstExpr>,
    },
    Cast {
        target_type: CstType,
        expr: Box<CstExpr>,
    },
    Comma(Vec<CstExpr>),
    Selector(String),
    Protocol(String),
    Encode(CstType),
    TypeLiteral(CstType),
    ArrayLit(Vec<CstExpr>),
    DictLit {
        keys: Vec<CstExpr>,
        values: Vec<CstExpr>,
    },
    NumberLit(Box<CstExpr>),
    Block {
        params: Option<Box<CstParam>>,
        param_count: usize,
        return_type: Option<Box<CstType>>,
        body: Option<Box<CstStmt>>,
        /// `async ^{...}` async block literal (async_soft_keywords_plan §5):
        /// return type written between `async` and `^`; evaluation/call
        /// yields `NPTask<T> *`. Plain `^{...}` blocks keep `false`.
        is_async: bool,
    },
    InitList(Vec<CstExpr>),
    /// A single C99 designated initializer entry inside an `InitList`:
    /// `.field = expr`, `[index] = expr`, or a chain like `[2].y = 6`.
    /// The value expression is stored in `expr`; `designators` is the chain
    /// written before `=` (at least one entry).
    DesignatedInit {
        designators: Vec<CstDesignator>,
        expr: Box<CstExpr>,
    },
    Sizeof {
        type_expr: CstType,
        expr: Option<Box<CstExpr>>,
    },
    Alignof(CstType),
    Typeof(CstType),
    Paren(Box<CstExpr>),
    /// `await <expr>` — the awaited value (a message send / call that may
    /// suspend this method).
    Await {
        inner: Box<CstExpr>,
    },
    /// `@(expr)` — the boxed expression, before type-directed desugaring.
    Boxed(Box<CstExpr>),
    /// `({ ... })` statement expression body: the statements exactly as
    /// written, last expression statement included (it carries the value).
    StmtExpr(Vec<CstStmt>),
    /// C11 `_Generic ( controlling-expression , association-list )` (§6.5.1).
    /// The controlling expression is not evaluated; the selected association
    /// is chosen by its type. Tuzoc carries the construct through to the
    /// generated C, which performs the selection.
    Generic {
        control: Box<CstExpr>,
        assocs: Vec<CstGenericAssoc>,
    },
}

/// One association of a `_Generic` selection: `type-name : expr`, or
/// `default : expr` when `type_name` is `None`.
#[derive(Debug, Clone)]
pub struct CstGenericAssoc {
    pub type_name: Option<CstType>,
    pub expr: CstExpr,
}

// Statement node
#[derive(Debug, Clone)]
pub struct CstStmt {
    pub kind: CstStmtKind,
    pub line: usize,
    pub column: usize,
    /// Exclusive end of the node's extent (see `CstExpr::end_line`); `0` = not
    /// stamped.
    pub end_line: usize,
    pub end_column: usize,
    pub data: CstStmtData,
}

/// One pattern arm of a `SwitchPat` (`case <pattern> when <guard>: body`).
#[derive(Debug, Clone)]
pub struct CstArm {
    pub pattern: CstPattern,
    /// `when` guard expression, applied after the pattern matches (and after
    /// any type binding is in scope). `None` = unconditional.
    pub guard: Option<Box<CstExpr>>,
    pub body: Box<CstStmt>,
    pub line: usize,
    pub column: usize,
    /// Exclusive end of the arm's extent (see `CstStmt::end_line`).
    pub end_line: usize,
    pub end_column: usize,
}

/// Case pattern kinds (M1). `Const` covers plain constants AND Tuzo object
/// literals (`@1`, `@"x"`, `@YES`) — value-vs-identity equality is decided at
/// lowering (M1-f), not in the grammar.
#[derive(Debug, Clone)]
pub enum CstPattern {
    /// Compile-time constant (or Tuzo object literal) — `case 1:` / `case @1:`
    Const(Box<CstExpr>),
    /// Dangling comparison against the switch subject — `case > 10:`,
    /// `case > 0 && < 100:`. Parser pre-binds nothing; the pattern crate
    /// splices the subject into the dangling operand slots.
    Cond(Box<CstExpr>),
    /// Type test + binding — `case NSString *s:` (declaration-shaped).
    Bind {
        ty: Box<CstType>,
        name: String,
        name_span: Option<SourceSpan>,
    },
}

#[derive(Debug, Clone)]
pub enum CstStmtData {
    Expr(CstExpr),
    Compound(Vec<CstStmt>),
    If {
        cond: Box<CstExpr>,
        then_branch: Box<CstStmt>,
        else_branch: Option<Box<CstStmt>>,
    },
    Switch {
        expr: Box<CstExpr>,
        body: Box<CstStmt>,
    },
    /// `switch` whose body contains at least one pattern arm (condition,
    /// type binding, or ObjC literal) — lowered to goto/if dispatch by the
    /// pattern crate (Step 3.95). Plain-constant switches stay on `Switch`.
    SwitchPat {
        expr: Box<CstExpr>,
        /// Flat arm list; the brace structure of the C switch body is not
        /// preserved (arms are labels, never nested scopes in tuzo).
        arms: Vec<CstArm>,
        has_default: bool,
        /// Body of the `default:` arm, grouped with its fallthrough siblings
        /// by the flat-arm collector. The pattern crate emits it as a
        /// `__tuzo_case_d` labeled block; `None` = no default (or the default
        /// body was not captured, e.g. the single-arm wrapper nodes).
        default_body: Option<Box<CstStmt>>,
    },
    Case {
        value: Box<CstExpr>,
        body: Box<CstStmt>,
    },
    Default(Box<CstStmt>),
    While {
        cond: Box<CstExpr>,
        body: Box<CstStmt>,
    },
    Do {
        body: Box<CstStmt>,
        cond: Box<CstExpr>,
    },
    For {
        init: Option<Box<CstStmt>>,
        cond: Option<Box<CstExpr>>,
        incr: Option<Box<CstExpr>>,
        body: Box<CstStmt>,
    },
    ForIn {
        var: Box<CstExpr>,
        binding_type: Option<Box<CstType>>,
        name_span: Option<crate::SourceSpan>,
        collection: Box<CstExpr>,
        body: Box<CstStmt>,
    },
    Return(Option<Box<CstExpr>>),
    Goto(String),
    Label(String),
    Throw(Option<Box<CstExpr>>),
    Try {
        try_block: Box<CstStmt>,
        catches: Vec<CstStmt>,
        finally_block: Option<Box<CstStmt>>,
    },
    Catch {
        param: CstParam,
        body: Box<CstStmt>,
    },
    Finally(Box<CstStmt>),
    Synchronized {
        lock: Box<CstExpr>,
        body: Box<CstStmt>,
    },
    Autoreleasepool(Box<CstStmt>),
    NoArc(Box<CstStmt>),
    /// `@defer { ... }` — opaque wrapper until the defer pass splices the body
    /// into every exit of the enclosing block (crates/defer, pipeline Step 3.9).
    Defer(Box<CstStmt>),
    Asm {
        is_volatile: bool,
        is_goto: bool,
        template: String,
        outputs: Vec<CstAsmOperand>,
        inputs: Vec<CstAsmOperand>,
        clobbers: Vec<String>,
        labels: Vec<String>,
    },
    Decl(CstDecl),
    /// C23 statement attributes. `statement: None` is an attribute-declaration
    /// (`[[fallthrough]];`); `Some` is a statement prefixed by attributes.
    Attributed {
        attributes: Vec<CstAttributeGroup>,
        statement: Option<Box<CstStmt>>,
    },
}

#[derive(Debug, Clone)]
pub struct CstAsmOperand {
    pub name: Option<String>,
    pub constraint: String,
    pub expr: Box<CstExpr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CstAttributeGroup {
    pub items: Vec<CstAttribute>,
    pub function_suffix: bool,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CstAttribute {
    pub namespace: Option<String>,
    pub name: String,
    pub arguments: Option<Vec<CstAttributeToken>>,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CstAttributeToken {
    Identifier(String),
    Literal(String),
    Punct(String),
    Group {
        delimiter: CstAttributeDelimiter,
        tokens: Vec<CstAttributeToken>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CstAttributeDelimiter {
    Parenthesis,
    Bracket,
    Brace,
}

// Declaration node
#[derive(Debug, Clone)]
pub struct CstDecl {
    pub kind: CstDeclKind,
    pub line: usize,
    pub column: usize,
    /// Exclusive end of the node's extent (see `CstExpr::end_line`); `0` = not
    /// stamped.
    pub end_line: usize,
    pub end_column: usize,
    pub name: Option<String>,
    pub next: Option<Box<CstDecl>>,
    pub data: CstDeclData,
    /// Raw `__attribute__((...))` spellings (e.g. `packed`, `format(printf, 1, 2)`).
    pub attributes: Vec<String>,
    /// C23 standard attribute groups (`[[deprecated]]`, `[[gnu::packed]]`) in
    /// source order. Kept apart from the GNU spelling so migrating one never
    /// changes the other.
    pub std_attributes: Vec<CstAttributeGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MethodAccess {
    #[default]
    Public,
    Protected,
    Private,
    Package,
    Internal,
}

impl MethodAccess {
    pub fn spelling(self) -> &'static str {
        match self {
            Self::Public => "@public",
            Self::Protected => "@protected",
            Self::Private => "@private",
            Self::Package => "@package",
            Self::Internal => "@internal",
        }
    }
}

#[derive(Debug, Clone)]
pub enum CstDeclData {
    Function {
        return_type: Option<Box<CstType>>,
        params: Option<Box<CstParam>>,
        has_variadic: bool,
        /// Typed named tail for Tuzo variadic functions, distinct from C ellipsis.
        typed_variadic: Option<CstTypedVariadicParam>,
        body: Option<Box<CstStmt>>,
        is_static: bool,
        is_inline: bool,
        is_extern: bool,
        name_line: usize,
        name_column: usize,
        /// Trailing `throws` / `throws(T)` annotation (declaration position).
        /// `None` = not annotated. Compile-time only — never emitted to C.
        throws: Option<Box<CstType>>,
        /// Prefix `async` on a Tuzo function (`async T f(...)`).
        async_marker: bool,
    },
    Variable {
        name_span: Option<SourceSpan>,
        var_type: Option<Box<CstType>>,
        initializer: Option<Box<CstExpr>>,
        is_static: bool,
        is_extern: bool,
        is_const: bool,
        /// C23 `constexpr` storage-class specifier (ISO/IEC 9899:2024 6.7.1).
        /// The object is implicitly const; unlike `const` alone it must have a
        /// constant initializer and its value is usable in constant
        /// expressions. C23-only: under `-std=c17` the keyword is an
        /// ordinary identifier.
        is_constexpr: bool,
        is_block_qual: bool,
        is_weak: bool,
    },
    Typedef {
        alias_type: Option<Box<CstType>>,
        struct_fields: Vec<CstDecl>,
        alias_span: Option<SourceSpan>,
    },
    Aggregate {
        fields: Vec<CstDecl>,
        is_union: bool,
        /// `struct S;` / `union U;` — a forward declaration with no body.
        /// An empty `struct S { };` is a *definition* and stays `false`.
        is_forward: bool,
    },
    Enum {
        members: Vec<String>,
        values: Vec<CstExpr>,
        initializers: Vec<Option<CstExpr>>,
        /// C23 standard attribute groups written after each enumerator
        /// (`A [[deprecated]], B`), aligned with `members`. An enumerator
        /// has no attribute position before its identifier, so these are
        /// suffix-only (6.7.3.3 enumerator grammar).
        member_std_attributes: Vec<Vec<CstAttributeGroup>>,
        /// C23 fixed underlying type (`enum E : unsigned char { ... }`,
        /// ISO/IEC 9899:2024 6.7.3.3). `None` for a plain enum. Whether the
        /// spelling names an integer type is decided after parsing.
        underlying: Option<Box<CstType>>,
        /// Span of the underlying type spelling (all zero when `None`), so the
        /// checker can report a non-integral type where it was written.
        underlying_line: usize,
        underlying_col: usize,
        underlying_end_line: usize,
        underlying_end_col: usize,
        is_forward: bool,
    },
    Class {
        superclass: Option<String>,
        category_name: Option<String>,
        protocols: Vec<String>,
        type_params: Vec<String>,
        /// Generic bounds: (type-param name, bound name) in declaration order
        /// (`@interface Box<T : Greetable>` → `[("T", "Greetable")]`). The
        /// ObjC `id<...>` shell is stripped by the parser; a bound name is a
        /// protocol or a class (resolved by the checker via the symbol table).
        type_bounds: Vec<(String, String)>,
        ivars: Vec<CstDecl>,
        properties: Vec<CstDecl>,
        methods: Vec<CstDecl>,
        impl_vars: Vec<CstDecl>,
    },
    ProtocolData {
        protocols: Vec<String>,
        methods: Vec<CstDecl>,
        is_optional: bool,
    },
    Forward(Vec<String>),
    Property {
        prop_type: Option<Box<CstType>>,
        getter: Option<String>,
        setter: Option<String>,
        is_readonly: bool,
        is_weak: bool,
        is_assign: bool,
        is_retain: bool,
        is_copy: bool,
        is_nonatomic: bool,
        is_dynamic: bool,
    },
    Ivar {
        ivar_type: Option<Box<CstType>>,
        access: Option<MethodAccess>,
        /// The declared name's own span (see [`CstDeclData::Variable`]). An
        /// ivar's name rides the type for block/function-pointer declarators,
        /// so that shape leaves it `None`.
        name_span: Option<SourceSpan>,
        iboutlet: bool,
        is_weak: bool,
        /// Default-value expression (`autotype _value = 41;`). Runs on the
        /// fresh zeroed instance from `tuzo_alloc`, never as a static
        /// initializer, so it may be an arbitrary expression.
        initializer: Option<Box<CstExpr>>,
    },
    Method {
        is_class_method: bool,
        access: Option<MethodAccess>,
        return_type: Option<Box<CstType>>,
        params: Option<Box<CstParam>>,
        has_variadic: bool,
        /// Typed named method variadic tail, separate from fixed selector params.
        typed_variadic: Option<CstTypedVariadicParam>,
        body: Option<Box<CstStmt>>,
        /// Trailing `throws` / `throws(T)` annotation (declaration position,
        /// before `;` or `{`). `None` = not annotated. Compile-time only —
        /// never emitted to C. Distinct from the `@throw` statement.
        throws: Option<Box<CstType>>,
        /// Prefix `async` before the method's return-type parentheses.
        async_marker: bool,
    },
    Namespace(Vec<CstDecl>),
    Using {
        fqn: String,
        alias: Option<String>,
        target_type: Option<Box<CstType>>,
    },
    Asm {
        is_volatile: bool,
        is_goto: bool,
        template: String,
        outputs: Vec<CstAsmOperand>,
        inputs: Vec<CstAsmOperand>,
        clobbers: Vec<String>,
        labels: Vec<String>,
    },
    /// A raw C line passed through verbatim (e.g. `#pragma mark - Foo`).
    RawLine(String),
    StaticAssert {
        text: String,
        condition: Box<CstExpr>,
    },
}

#[derive(Debug, Clone)]
pub struct CstModuleImport {
    pub name: String,
    pub line: usize,
    pub column: usize,
    // Map-injected `use` edges have no source spelling at the import site.
    pub name_span: Option<crate::SourceSpan>,
    pub directive_span: Option<crate::SourceSpan>,
}

// Translation unit
#[derive(Debug, Clone)]
pub struct TranslationUnit {
    /// Declarations physically owned by this unit.
    pub decls: Vec<CstDecl>,
    pub filename: String,
    pub module_name: Option<String>,
    pub package_name: Option<String>,
    pub imports: Vec<CstModuleImport>,
}

/// Identities and declaration paths are valid only within one front-end run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnitId(usize);

#[derive(Debug, Clone)]
pub struct UnitIdentity {
    pub module_name: Option<String>,
    pub package_name: Option<String>,
}

/// The indices lead from the owning unit's top-level declarations through
/// namespace children. Binding must not reorder those lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeclId {
    pub defining_unit: UnitId,
    indices: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeclarationOrigin {
    pub defining_unit: UnitId,
}

impl From<&DeclId> for DeclarationOrigin {
    fn from(id: &DeclId) -> Self {
        Self {
            defining_unit: id.defining_unit,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportEdge {
    pub target: UnitId,
    pub span: SourceSpan,
    pub reexport: bool,
}

#[derive(Debug)]
pub struct ModuleUnit {
    pub identity: UnitIdentity,
    pub filename: String,
    pub decls: Vec<CstDecl>,
    pub imports: Vec<ImportEdge>,
    pub exports: Vec<DeclId>,
}

#[derive(Debug, Default)]
pub struct ModuleGraph {
    units: Vec<ModuleUnit>,
}

impl ModuleGraph {
    pub const ROOT: UnitId = UnitId(0);

    pub fn add_unit(&mut self, unit: TranslationUnit) -> UnitId {
        let id = UnitId(self.units.len());
        let mut exports = Vec::new();
        collect_exports(id, &unit.decls, &mut Vec::new(), &mut exports);
        self.units.push(ModuleUnit {
            identity: UnitIdentity {
                module_name: unit.module_name,
                package_name: unit.package_name,
            },
            filename: unit.filename,
            decls: unit.decls,
            imports: Vec::new(),
            exports,
        });
        id
    }

    pub fn unit(&self, id: UnitId) -> &ModuleUnit {
        &self.units[id.0]
    }

    pub fn units(&self) -> impl Iterator<Item = (UnitId, &ModuleUnit)> {
        self.units.iter().enumerate().map(|(index, unit)| (UnitId(index), unit))
    }

    pub fn unit_mut(&mut self, id: UnitId) -> &mut ModuleUnit {
        &mut self.units[id.0]
    }

    pub fn direct_imports(&self, id: UnitId) -> impl Iterator<Item = UnitId> + '_ {
        let mut seen = std::collections::HashSet::new();
        self.unit(id)
            .imports
            .iter()
            .map(|edge| edge.target)
            .filter(move |target| seen.insert(*target))
    }

    /// Return declarations exposed by this unit, including declarations from
    /// mapped dependencies connected by an `export` edge. Each declaration keeps
    /// the `DeclId` of its defining unit, so re-exporting never changes origin.
    pub fn visible_exports(&self, id: UnitId) -> Vec<DeclId> {
        fn visit(
            graph: &ModuleGraph,
            id: UnitId,
            visiting: &mut std::collections::HashSet<UnitId>,
            seen: &mut std::collections::HashSet<DeclId>,
            output: &mut Vec<DeclId>,
        ) {
            if !visiting.insert(id) {
                return;
            }
            for declaration in &graph.unit(id).exports {
                if seen.insert(declaration.clone()) {
                    output.push(declaration.clone());
                }
            }
            for edge in &graph.unit(id).imports {
                if edge.reexport {
                    visit(graph, edge.target, visiting, seen, output);
                }
            }
            visiting.remove(&id);
        }

        let mut visiting = std::collections::HashSet::new();
        let mut seen = std::collections::HashSet::new();
        let mut output = Vec::new();
        visit(self, id, &mut visiting, &mut seen, &mut output);
        output
    }

    /// Resolve a declaration together with its lexical namespace, without
    /// copying the containing namespace or any of its unexported siblings.
    pub fn declaration_origin(&self, id: &DeclId) -> DeclarationOrigin {
        id.into()
    }

    pub fn declaration(&self, id: &DeclId) -> (String, &CstDecl) {
        let (last, parents) = id.indices.split_last().expect("nonempty declaration path");
        let mut decls = &self.unit(id.defining_unit).decls;
        let mut prefix = String::new();
        for &index in parents {
            let parent = &decls[index];
            prefix.push_str(parent.name.as_deref().expect("named namespace"));
            prefix.push_str("::");
            let CstDeclData::Namespace(children) = &parent.data else {
                unreachable!("declaration path must traverse namespaces");
            };
            decls = children;
        }
        (prefix, &decls[*last])
    }

    /// A declaration-only view for binding exported symbols and handing
    /// interfaces to later passes. The original, including bodies, stays in
    /// its owner. No namespace or declaration is inserted into the importer.
    pub fn export_interface(&self, id: &DeclId) -> (String, CstDecl) {
        let (prefix, decl) = self.declaration(id);
        let mut interface = decl.clone();
        interface.next = None;
        match &mut interface.data {
            CstDeclData::Function { body, .. } => *body = None,
            CstDeclData::Class { methods, ivars, .. } => {
                for method in methods {
                    if let CstDeclData::Method { body, .. } = &mut method.data {
                        *body = None;
                    }
                }
                for ivar in ivars {
                    let mut field = Some(ivar);
                    while let Some(decl) = field {
                        if let CstDeclData::Ivar { initializer, .. } = &mut decl.data {
                            *initializer = None;
                        }
                        field = decl.next.as_deref_mut();
                    }
                }
            }
            _ => unreachable!("only functions and class interfaces are exportable"),
        }
        (prefix, interface)
    }
}

fn collect_exports(
    unit: UnitId,
    decls: &[CstDecl],
    path: &mut Vec<usize>,
    exports: &mut Vec<DeclId>,
) {
    for (index, decl) in decls.iter().enumerate() {
        path.push(index);
        if let CstDeclData::Namespace(children) = &decl.data {
            collect_exports(unit, children, path, exports);
        } else if (decl.kind == CstDeclKind::ClassInterface
            || matches!(decl.data, CstDeclData::Function { .. }))
            && decl.attributes.iter().any(|attr| attr == "__tuzo_export")
        {
            exports.push(DeclId {
                defining_unit: unit,
                indices: path.clone(),
            });
        }
        path.pop();
    }
}

#[derive(Debug, Clone)]
pub struct CstParamList {
    pub params: Vec<CstParam>,
}
