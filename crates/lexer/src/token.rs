use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    // Identifiers / Keywords
    Identifier,
    Keyword,

    // Literals
    Integer,
    Float,
    String,
    AtString,
    AtNumber,
    /// `@(expr)` — boxed-expression literal. The checker rewrites it to the
    /// `NPNumber` factory matching the expression's static type.
    AtLParen,
    /// `@'c'` — boxed character literal (`NPNumber`).
    AtChar,
    /// `@YES` / `@NO` / `@true` / `@false` — boxed BOOL literal.
    AtBool,
    Char,
    Bool,
    /// A malformed numeric literal the lexer refused to give a value
    /// (`0b101201`, `1''000`, `0x`, an out-of-range octal digit). The parser
    /// reports it at its own span instead of letting a wrong value through.
    InvalidNumber,
    /// A malformed character constant (`u8'ab'`, a `u8` constant with no
    /// content). Same contract as [`TokenKind::InvalidNumber`].
    InvalidCharConstant,

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Ampersand,
    Pipe,
    Caret,
    Tilde,
    Exclam,
    Less,
    Greater,
    Assign,
    Comma,
    Dot,
    Semicolon,
    Colon,
    ColonColon,
    LBracket,
    RBracket,
    AtArray,
    LBrace,
    RBrace,
    AtDict,
    LParen,
    RParen,
    Arrow,
    Ellipsis,
    HalfOpenRange,

    // Compound operators
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    PercentAssign,
    AndAssign,
    OrAssign,
    XorAssign,
    LShiftAssign,
    RShiftAssign,
    Eq,
    Neq,
    Leq,
    Geq,
    LShift,
    RShift,
    LogicalAnd,
    LogicalOr,
    Incr,
    Decr,
    ArrowStar,
    Question,

    // Preprocessor
    PpHash,
    PpDoubleHash,

    // Special
    Newline,
    Eof,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeywordKind {
    AtInterface,
    AtImplementation,
    AtEnd,
    AtProperty,
    AtSynthesize,
    AtDynamic,
    AtSelector,
    AtEncode,
    AtProtocol,
    AtOptional,
    AtRequired,
    AtClass,
    AtTry,
    /// `@defer` — scope-exit execution block (Go-style defer). `@` because C
    /// has no syntax slot for "run this at every exit of my enclosing block";
    /// without it the programmer hand-writes cleanup at every return/break/
    /// throw. See AGENTS.md `@defer` section.
    AtDefer,
    AtCatch,
    AtFinally,
    AtThrow,
    /// `throws` — trailing declaration annotation ("this method may throw"),
    /// distinct from the `@throw` statement. See AGENTS.md `throws` section.
    AtThrows,
    AtSynchronized,
    AtAutoreleasepool,
    AtPublic,
    AtPackage,
    AtInternal,
    AtProtected,
    AtPrivate,
    AtDefs,
    AtNamespace,
    AtEndNs,
    AtUsing,
    AtModule,
    AtImport,
    AtExport,
    AtNoArc,
    AtReadwrite,
    AtReadonly,
    AtWeak,
    AtStrong,
    AtAssign,
    AtRetain,
    AtCopy,
    AtNonatomic,
    AtGetter,
    AtSetter,

    Yes,
    No,
    Nil,
    Null,

    Self_,
    Super,
    Cmd,

    Block,
    Weak,
    Strong,
    Autoreleasing,
    UnsafeUnretained,

    Instancetype,
    Id,
    Class,
    Sel,
    Bool,
    Imp,
    NpZone,

    Return,
    If,
    Else,
    Switch,
    Case,
    Default,
    While,
    Do,
    For,
    In,
    Break,
    Continue,
    Goto,
    Sizeof,
    Typeof,
    Struct,
    Union,
    Enum,
    Typedef,

    Void,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
    /// C99 `_Complex` — always follows `float`/`double` in a type specifier.
    Complex,
    /// C11 `_Atomic` type specifier or qualifier.
    Atomic,
    Signed,
    Unsigned,
    Const,
    Volatile,
    Static,
    Extern,
    Auto,
    Register,
    Inline,
    Restrict,

    Import,
    Include,
    Define,
    Ifdef,
    Ifndef,
    Endif,
    Pragma,
    Elif,
    Undef,

    Asm,

    Extension,
    Alignof,
    Alignas,
    /// C11 `_Generic` generic selection (§6.5.1).
    Generic,
    /// C23 bit-precise integer keyword `_BitInt` (ISO/IEC 9899:2024 6.7.3.1).
    /// Only classified as a keyword in the C23 dialect (the default); under
    /// `-std=c17` `_BitInt` stays an ordinary identifier.
    BitInt,
    /// C23 predefined constant `nullptr` (ISO/IEC 9899:2024 6.4.4.6). Also
    /// C23-only: under `-std=c17` it remains an ordinary identifier.
    Nullptr,
    /// C23 `constexpr` storage-class specifier (ISO/IEC 9899:2024 6.7.1).
    /// C23-only, like `_BitInt`: in C17 it stays a legal identifier.
    Constexpr,
    /// C23 `typeof_unqual` type specifier (ISO/IEC 9899:2024 6.7.3.6), plus
    /// the `__typeof_unqual` / `__typeof_unqual__` spellings. C23-only: the
    /// plain spelling stays an ordinary identifier in C17. (Clang also accepts
    /// the double-underscore forms as C17 extensions, but they are reserved
    /// names and Tuzo keeps its C17 baseline unchanged.)
    TypeofUnqual,

    None,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub keyword: KeywordKind,
    pub start: usize,
    pub length: usize,
    pub line: usize,
    pub column: usize,
    /// Position **one past the last byte** of this token (exclusive end), in
    /// the same expanded-buffer line / byte-column convention as `line` /
    /// `column`. Single-line tokens have `end_line == line`; strings and the
    /// like report the last line they touched. This is what lets an editor
    /// draw a real range instead of a caret (LSP hopover/definition).
    pub end_line: usize,
    pub end_col: usize,
    /// Value of a character constant. Wide enough for multi-character
    /// constants (`'ntlm'`), which C types as `int`; single characters keep
    /// their byte value.
    pub char_val: i64,
    /// Integer-literal suffix flags, recorded by the lexer and stripped from
    /// the token text (text stays `7` for `7L`, so every text-based consumer
    /// is unaffected). Bit 1 = `u`/`U`, bit 2 = `l`/`L`, bit 4 = `ll`/`LL`.
    /// The parser reads this to annotate the literal's type — without it the
    /// suffix was silently dropped and `^{ return 7L; }` inferred `int`.
    pub int_suffix: u8,
}

pub const INT_SUFFIX_U: u8 = 1;
pub const INT_SUFFIX_L: u8 = 2;
pub const INT_SUFFIX_LL: u8 = 4;

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.start + self.length]
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Identifier => write!(f, "identifier"),
            TokenKind::Keyword => write!(f, "keyword"),
            TokenKind::Integer => write!(f, "integer"),
            TokenKind::Float => write!(f, "float"),
            TokenKind::String => write!(f, "string"),
            TokenKind::AtString => write!(f, "at-string"),
            TokenKind::AtNumber => write!(f, "at-number"),
            TokenKind::Char => write!(f, "char"),
            TokenKind::Bool => write!(f, "bool"),
            TokenKind::InvalidNumber => write!(f, "invalid number"),
            TokenKind::InvalidCharConstant => write!(f, "invalid character constant"),
            TokenKind::Plus => write!(f, "'+'"),
            TokenKind::Minus => write!(f, "'-'"),
            TokenKind::Star => write!(f, "'*'"),
            TokenKind::Slash => write!(f, "'/'"),
            TokenKind::Percent => write!(f, "'%'"),
            TokenKind::Ampersand => write!(f, "'&'"),
            TokenKind::Pipe => write!(f, "'|'"),
            TokenKind::Caret => write!(f, "'^'"),
            TokenKind::Tilde => write!(f, "'~'"),
            TokenKind::Exclam => write!(f, "'!'"),
            TokenKind::Less => write!(f, "'<'"),
            TokenKind::Greater => write!(f, "'>'"),
            TokenKind::Assign => write!(f, "'='"),
            TokenKind::Comma => write!(f, "','"),
            TokenKind::Dot => write!(f, "'.'"),
            TokenKind::Semicolon => write!(f, "';'"),
            TokenKind::Colon => write!(f, "':'"),
            TokenKind::ColonColon => write!(f, "'::'"),
            TokenKind::LBracket => write!(f, "'['"),
            TokenKind::RBracket => write!(f, "']'"),
            TokenKind::AtArray => write!(f, "'@['"),
            TokenKind::LBrace => write!(f, "'{{'"),
            TokenKind::RBrace => write!(f, "'}}'"),
            TokenKind::AtDict => write!(f, "'@{{'"),
            TokenKind::LParen => write!(f, "'('"),
            TokenKind::RParen => write!(f, "')'"),
            TokenKind::Arrow => write!(f, "'->'"),
            TokenKind::Ellipsis => write!(f, "'...'"),
            TokenKind::HalfOpenRange => write!(f, "'..<'"),
            TokenKind::PlusAssign => write!(f, "'+='"),
            TokenKind::MinusAssign => write!(f, "'-='"),
            TokenKind::StarAssign => write!(f, "'*='"),
            TokenKind::SlashAssign => write!(f, "'/='"),
            TokenKind::PercentAssign => write!(f, "'%='"),
            TokenKind::AndAssign => write!(f, "'&='"),
            TokenKind::OrAssign => write!(f, "'|='"),
            TokenKind::XorAssign => write!(f, "'^='"),
            TokenKind::LShiftAssign => write!(f, "'<<='"),
            TokenKind::RShiftAssign => write!(f, "'>>='"),
            TokenKind::Eq => write!(f, "'=='"),
            TokenKind::Neq => write!(f, "'!='"),
            TokenKind::Leq => write!(f, "'<='"),
            TokenKind::Geq => write!(f, "'>='"),
            TokenKind::LShift => write!(f, "'<<'"),
            TokenKind::RShift => write!(f, "'>>'"),
            TokenKind::LogicalAnd => write!(f, "'&&'"),
            TokenKind::LogicalOr => write!(f, "'||'"),
            TokenKind::Incr => write!(f, "'++'"),
            TokenKind::Decr => write!(f, "'--'"),
            TokenKind::ArrowStar => write!(f, "'->*'"),
            TokenKind::Question => write!(f, "'?'"),
            TokenKind::PpHash => write!(f, "'#'"),
            TokenKind::PpDoubleHash => write!(f, "'##'"),
            TokenKind::Newline => write!(f, "newline"),
            TokenKind::AtLParen => write!(f, "'@('"),
            TokenKind::AtChar => write!(f, "boxed character literal"),
            TokenKind::AtBool => write!(f, "boxed boolean literal"),
            TokenKind::Eof => write!(f, "EOF"),
            TokenKind::Error => write!(f, "error"),
        }
    }
}
