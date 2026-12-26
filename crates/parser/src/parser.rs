use ::cst::*;
use lexer::{KeywordKind, Lexer, Token, TokenKind, INT_SUFFIX_L, INT_SUFFIX_LL, INT_SUFFIX_U};

/// One bracket group of a function-prototype parameter's array declarator.
/// C99 6.7.5.2 allows a qualifier list and/or `static` there; the qualifiers
/// qualify the POINTER the outermost array decays to, so only the outermost
/// bracket may carry them (clang: "type qualifier used in non-outermost array
/// type derivation").
#[derive(Clone, Default)]
struct ParamArraySuffix {
    is_const: bool,
    is_volatile: bool,
    is_restrict: bool,
    is_atomic: bool,
    is_static: bool,
    size: i32,
    size_name: Option<String>,
    bound: Option<Box<CstExpr>>,
    bound_range: Option<(usize, usize)>,
    /// Whether an assignment-expression was actually present (a literal `0`
    /// also yields `size == 0`, so the number alone cannot decide).
    has_size: bool,
    /// `[restrict *]` — VLA-of-unspecified-size spelling; the `*` has no
    /// meaning once the parameter is adjusted to a pointer.
    is_star: bool,
    /// First qualifier token, for diagnostics anchored like clang's.
    qual_tok: Option<Token>,
    /// The `static` token, for diagnostics anchored like clang's.
    static_tok: Option<Token>,
}

/// Outcome of folding an enumerator value (see `Parser::fold_enum_const`).
#[derive(Clone, Copy, PartialEq)]
enum Folded {
    /// A fully computed integer value.
    Value(i64),
    /// A legal integer constant expression whose value needs type layout the
    /// parser does not compute (`sizeof(struct S)`).
    Opaque,
    /// Not an integer constant expression; the caller reports it.
    NotConstant,
}

impl ParamArraySuffix {
    fn has_quals(&self) -> bool {
        self.is_const || self.is_volatile || self.is_restrict || self.is_atomic
    }
}

type InlineTypeRewrite = (usize, usize, &'static str);

#[derive(Default)]
pub struct InlaySuppression {
    pub for_headers: Vec<SourceSpan>,
    pub subscripts: Vec<SourceSpan>,
    pub for_in_tokens: Vec<SourceSpan>,
    pub for_in_completion: Vec<SourceSpan>,
    pub for_in_bindings: Vec<SourceSpan>,
}

pub struct Parser<'a> {
    lexer: Lexer<'a>,
    source: &'a str,
    current: Token,
    previous: Token,
    inline_type_rewrites: Option<Vec<InlineTypeRewrite>>,
    has_error: bool,
    error_count: usize,
    err_msg: String,
    /// Structured diagnostics with token-width spans. `error()` records here
    /// alongside the legacy flat string; the pipeline renders these instead of
    /// re-parsing `err_msg`.
    diagnostics: Vec<Diagnostic>,
    block_ends: Vec<(SourceSpan, String)>,
    inlay_suppression: Option<InlaySuppression>,
    panic_mode: bool,
    type_names: Vec<String>,
    scoped_type_names: Vec<std::collections::HashMap<String, bool>>,
    /// True when `type_names` is known to be *complete* — i.e. it came from the
    /// C preprocessor's own view of this TU's `#include`d headers (tuzoc's
    /// `ctype_probe`). Only then may the parser let the symbol table decide the
    /// cases C decides by the symbol table: whether `(X *)p` is a cast, and
    /// whether `x * y;` is a declaration. When the table is not authoritative
    /// the historical shape fallbacks stay in force, so a missing table can
    /// never turn working code into a parse error.
    type_table_complete: bool,
    type_params: Vec<String>,
    generic_class_names: Vec<String>,
    /// True while parsing a type in a position that may carry a nullability
    /// annotation (method return type, method/function parameter, ivar).
    /// Those positions unambiguously expect a type, so `nullable` / `nonnull`
    /// can be read as annotations with **no lookahead** — which is what keeps
    /// `int nullable = 5;` compiling under the C-compatibility policy. Gated by a flag
    /// rather than guessed, so a declaration whose *name* is `nullable` is
    /// never misread.
    annotating: bool,
    /// True while `annotating` covers an `@interface` ivar type. Ivars accept
    /// nullability only in the postfix spelling (`NPString * _Nullable x`):
    /// clang rejects the prefix form there ("unknown type name" for the bare
    /// spellings, "cannot be applied to non-pointer type" for the underscore
    /// ones — probe-verified 2026-10-24), so the qualifier loop reports a
    /// targeted error instead of silently recording it. C struct fields and
    /// @implementation ivars parse through `parse_type_full` /
    /// `parse_declaration` (never with `annotating` set), so they are
    /// untouched by this flag.
    ivar_position: bool,
    /// Inside an `NP_ASSUME_NONNULL_BEGIN` … `_END` region: an unannotated
    /// pointer type defaults to `Nonnull` (ObjC's audit-cost-O(1) trick).
    /// Toggled by the two marker identifiers in `parse_declaration`.
    nonnull_region: bool,
    /// File the open region was opened in. The parser reads one inlined buffer,
    /// so it has no `#include` boundary of its own; without this an open region
    /// would silently mark every pointer in every `#import`ed header nonnull.
    /// `None` = no region open.
    region_file: Option<String>,
    /// Maps inlined-buffer lines back to (file, source line), so the region can
    /// be scoped to one file. Injected by the pipeline (`pre.source_map`).
    source_map: Option<::cst::SourceMap>,
    /// Bracket depth of the token stream, maintained by advance(). Used by the
    /// in-message bare-`await` ban: a message's `[` records the depth just
    /// inside it, and an `await` at that same depth sits unparenthesized in a
    /// receiver/argument slot.
    expr_paren_depth: usize,
    /// Open message sends: (bracket depth just inside the message's `[`,
    /// already-reported flag). Popped when the depth falls below the recorded
    /// value. Entries survive block `{`: a block body is one level deeper, so
    /// awaits inside it never match, and the enclosing message's ban must
    /// still cover arguments that follow a block argument.
    msg_await_stack: Vec<(usize, bool)>,
    /// Open-bracket stack for the `to match this '('` companion notes
    /// (clang prints one under every mismatched `)`/`]`/`}`): kind
    /// (0=`(`, 1=`[`, 2=`{`) plus the opener's raw line/column, recorded in
    /// `advance()` so every consume path stays balanced — the same invariant
    /// that keeps `expr_paren_depth` honest (speculative lookaheads never
    /// cross a bracket token without rewinding).
    open_brackets: Vec<(u8, usize, usize)>,
    /// Depth of function parameter lists being parsed. C99 6.7.5.2 array
    /// declarator qualifiers (`int a[restrict]`) are legal only in this
    /// context; everywhere else the parser reports clang's "outside of
    /// function prototype" diagnostic.
    in_param_array_ctx: usize,
    /// Depth of any function parameter list (C prototypes, block and
    /// function-pointer declarators). C11 6.7.5p2 forbids alignment
    /// specifiers on function parameters.
    in_param_ctx: usize,
    /// Alignment specifiers (`_Alignas(...)`) seen while reading a declaration.
    /// The attribute spelling is for codegen; the marker preserves standard
    /// `_Alignas` provenance for checker-only constraints.
    pending_alignas: Vec<(String, Token)>,
    pending_thread_local: bool,
    pending_register: bool,
    register_conflicting_storage: Option<&'a str>,
    /// True while the base type of an OBJECT/FUNCTION declaration is being
    /// parsed, where a storage-class specifier may legally sit between the
    /// base type and the declarator (`int register *p`). Type names, struct
    /// members, casts and sizeof operands leave it false so `register` there
    /// is never silently swallowed (Clang: "type name does not allow storage
    /// class to be specified").
    allow_register_spec: bool,
    pending_auto: Option<Token>,
    /// Visible file and namespace enumerators. `None` marks a layout-dependent value.
    enum_consts: std::collections::HashMap<String, Option<i64>>,
    local_enum_consts: Vec<std::collections::HashMap<String, Option<i64>>>,
    /// C23 dialect flag. `Parser::new` starts dialect-neutral; the driver
    /// enables C23 unless `-std=c17` is given. Enables C23-only keywords such
    /// as `_BitInt`; see
    /// `docs/plans/c23_bitint_evidence.md` §2.
    c23: bool,
    tuir_constexpr_enums: bool,
    tuir_auto_for_in: bool,
    c89_mode: bool,
    pure_c: bool,
    /// The `constexpr` token of the declaration currently being parsed, if
    /// any. Recorded by `parse_decl_qualifiers` (or the post-type specifier
    /// position) so the declarator can be validated and misuse in other
    /// declaration positions can be reported at the right token.
    constexpr_tok: Option<Token>,
    /// Visible constexpr objects in the current lexical scope. Each scope
    /// stores the previous binding so leaving a block restores shadowed names.
    constexpr_consts: std::collections::HashMap<String, Option<i64>>,
    constexpr_scope_stack: Vec<std::collections::HashMap<String, Option<i64>>>,
    /// Target `BITINT_MAXWIDTH` for `_BitInt(N)` constraint checks. The driver
    /// sets this from the selected target (`tuzoc -std=c23 -arch x86_64`), so
    /// the parser never invents target data; the default is the probed arm64
    /// value (128).
    bitint_max_width: u32,
    long_width: u32,
    module_name: Option<String>,
    package_name: Option<String>,
    primary_filename: Option<String>,
    linkage_depth: usize,
    module_imports: Vec<CstModuleImport>,
    saw_non_module_declaration: bool,
    namespace_depth: usize,
    enum_namespace: String,
    value_struct_tags: std::collections::HashSet<String>,
    block_depth: usize,
    function_name_uses: Vec<Option<(usize, usize)>>,
}

impl<'a> Parser<'a> {
    const BITINT_COMBINE_MSG: &'static str = "cannot combine '_BitInt' with other type specifiers";

    pub fn new(source: &'a str) -> Self {
        Self::starting_at_line(source, 1)
    }

    pub fn starting_at_line(source: &'a str, line: usize) -> Self {
        let mut lexer = Lexer::new(source);
        lexer.restore_pos((0, line, 1));
        let current = lexer.next_token();
        Parser {
            lexer,
            source,
            current,
            previous: Token {
                kind: TokenKind::Eof,
                keyword: KeywordKind::None,
                start: 0,
                length: 0,
                line: 0,
                column: 0,
                end_line: 0,
                end_col: 0,
                char_val: 0,
                int_suffix: 0,
            },
            inline_type_rewrites: None,
            has_error: false,
            error_count: 0,
            err_msg: String::new(),
            diagnostics: Vec::new(),
            block_ends: Vec::new(),
            inlay_suppression: None,
            panic_mode: false,
            scoped_type_names: Vec::new(),
            type_names: vec![
                // Built-in C types (from old C parser's register_builtin_types)
                "fd_set".into(),
                "timeval".into(),
                "timespec".into(),
                "termios".into(),
                "sigaction".into(),
                "stat".into(),
                "sockaddr".into(),
                "in_addr".into(),
                "sockaddr_in".into(),
                "addrinfo".into(),
                "dirent".into(),
                "passwd".into(),
                "FILE".into(),
                "size_t".into(),
                "ssize_t".into(),
                "int8_t".into(),
                "int16_t".into(),
                "int32_t".into(),
                "int64_t".into(),
                "uint8_t".into(),
                "uint16_t".into(),
                "uint32_t".into(),
                "uint64_t".into(),
                "uintptr_t".into(),
                "intptr_t".into(),
                "pthread_t".into(),
                "pthread_mutex_t".into(),
                "pthread_cond_t".into(),
                "va_list".into(),
                // Time / POSIX types (used with clock()/time()/etc.)
                "clock_t".into(),
                "time_t".into(),
                "clockid_t".into(),
                "off_t".into(),
                "pid_t".into(),
                "mode_t".into(),
                "socklen_t".into(),
                "useconds_t".into(),
                "suseconds_t".into(),
                "ssize_t".into(),
                "wchar_t".into(),
                "char16_t".into(),
                "char32_t".into(),
                "key_t".into(),
                "fsblkcnt_t".into(),
                "fsfilcnt_t".into(),
                "blkcnt_t".into(),
                "blksize_t".into(),
                "dev_t".into(),
                "id_t".into(),
                "ino_t".into(),
                "nlink_t".into(),
                "uid_t".into(),
                "gid_t".into(),
                // `NPTask<T>` — real task-handle class (docs/plans/async_nptask_plan.md).
                // Registered so `NPTask<int>` parses type args; the `async`
                // modifier in front of it is a contextual keyword handled at
                // the return-type position (at_async_modifier).
                "NPTask".into(),
            ],
            type_table_complete: false,
            type_params: Vec::new(),
            generic_class_names: vec!["NPTask".into()],
            annotating: false,
            ivar_position: false,
            nonnull_region: false,
            region_file: None,
            source_map: None,
            expr_paren_depth: 0,
            msg_await_stack: Vec::new(),
            open_brackets: Vec::new(),
            in_param_array_ctx: 0,
            in_param_ctx: 0,
            pending_alignas: Vec::new(),
            pending_thread_local: false,
            pending_register: false,
            register_conflicting_storage: None,
            allow_register_spec: false,
            pending_auto: None,
            enum_consts: std::collections::HashMap::new(),
            local_enum_consts: Vec::new(),
            c23: false,
            tuir_constexpr_enums: false,
            tuir_auto_for_in: false,
            c89_mode: false,
            pure_c: false,
            constexpr_tok: None,
            constexpr_consts: std::collections::HashMap::new(),
            constexpr_scope_stack: Vec::new(),
            bitint_max_width: 128,
            long_width: 64,
            module_name: None,
            package_name: None,
            primary_filename: None,
            linkage_depth: 0,
            module_imports: Vec::new(),
            saw_non_module_declaration: false,
            namespace_depth: 0,
            enum_namespace: String::new(),
            value_struct_tags: std::collections::HashSet::new(),
            block_depth: 0,
            function_name_uses: Vec::new(),
        }
    }

    pub fn set_tuir_constexpr_enums(&mut self, on: bool) {
        self.tuir_constexpr_enums = on;
    }

    pub fn set_tuir_auto_for_in(&mut self, on: bool) {
        self.tuir_auto_for_in = on;
    }

    pub fn set_c89_mode(&mut self, on: bool) {
        self.c89_mode = on;
    }

    /// Select the C23 dialect (the driver enables it unless `-std=c17`).
    pub fn set_pure_c(&mut self, on: bool) {
        self.pure_c = on;
    }

    /// `Parser::new` starts dialect-neutral and does not read C23 keywords;
    /// only C23-only keywords are affected, common C syntax is identical.
    pub fn set_c23_mode(&mut self, on: bool) {
        if self.c23 == on {
            return;
        }
        self.c23 = on;
        self.lexer.c23 = on;
        // Tokens are read on demand, so only `current` can be stale. Dialect
        // changes only reclassify identifiers/keywords, and the re-lex needs
        // the token's start position — reliable for single-line tokens (every
        // keyword spelling is one). Anything else keeps its already-read kind.
        let reclassifiable = matches!(
            self.current.kind,
            TokenKind::Identifier | TokenKind::Keyword
        ) && self.current.line == self.current.end_line;
        if reclassifiable {
            self.lexer
                .restore_pos((self.current.start, self.current.line, self.current.column));
            self.current = self.lexer.next_token();
        }
    }

    /// Dialect-selecting constructor: lets the driver enable C23 before the
    /// first token is read, so no re-lex is needed.
    pub fn with_dialect(source: &'a str, c23: bool) -> Self {
        let mut p = Self::new(source);
        if c23 {
            // `new` already consumed the first token; re-read it under C23.
            p.set_c23_mode(true);
        }
        p
    }

    /// Target `BITINT_MAXWIDTH`; the driver passes the value for the selected
    /// target ABI (see `docs/plans/c23_bitint_evidence.md` §3.1).
    pub fn set_bitint_max_width(&mut self, max: u32) {
        self.bitint_max_width = max;
    }

    pub fn set_long_width(&mut self, width: u32) {
        self.long_width = width;
    }

    /// Give the parser the pipeline's line→file map so an `NP_ASSUME_NONNULL`
    /// region can be scoped to the file that opened it.
    pub fn set_source_map(&mut self, sm: ::cst::SourceMap) {
        self.source_map = Some(sm);
        // The first token was read before the map arrived; catch it up so the
        // first diagnostic of a file is not the one that drifts.
        Self::remap_token_col(&self.source_map, &mut self.current);
    }

    pub fn set_primary_filename(&mut self, filename: &str) {
        self.primary_filename = Some(filename.to_owned());
    }

    fn is_primary_file(&self, line: usize) -> bool {
        self.primary_filename
            .as_ref()
            .is_none_or(|filename| self.file_of_line(line) == *filename)
    }

    fn is_written_in_primary_file(&self, token: &Token) -> bool {
        self.is_primary_file(token.line) && self.source_map.as_ref().is_none_or(|map| {
            let start = self.source[..token.start].rfind('\n').map_or(0, |offset| offset + 1);
            map.adjust_col(token.line, (token.start - start + 1) as u32).1
                == ::cst::source_map::SpanOrigin::Source
        })
    }

    /// The file the given inlined-buffer line came from, or `""` when unknown.
    fn file_of_line(&self, line: usize) -> String {
        match &self.source_map {
            Some(sm) => sm.locate(line).0,
            None => String::new(),
        }
    }

    /// True when an open nonnull region applies at `line`. A region belongs to
    /// the file that opened it: crossing into an `#import`ed file ends it, so
    /// an unclosed region can never silently mark a whole library's parameters
    /// nonnull. (Conservative — a region that resumed after the include would be
    /// a nicety, but the failure mode here is "wrong types", not "missed
    /// warning".)
    fn region_applies_at(&mut self, line: usize) -> bool {
        if !self.nonnull_region {
            return false;
        }
        if self.source_map.is_none() {
            // No map: single-file parse, the region plainly applies.
            return true;
        }
        let here = self.file_of_line(line);
        match &self.region_file {
            Some(f) => *f == here,
            None => false,
        }
    }

    /// Parser whose type-name table is seeded with the names declared by the C
    /// headers this TU includes (see `type_table_complete`). `complete` must
    /// only be `true` when those names came from the real C preprocessor.
    pub fn with_c_type_names(source: &'a str, names: &[String], complete: bool) -> Self {
        Self::with_c_type_names_at_line(source, names, complete, 1)
    }

    pub fn with_c_type_names_at_line(
        source: &'a str,
        names: &[String],
        complete: bool,
        line: usize,
    ) -> Self {
        let mut parser = Self::starting_at_line(source, line);
        for name in names {
            parser.add_type_name(name);
        }
        parser.type_table_complete = complete;
        parser
    }

    /// Is the type-name table the C preprocessor's own (so an unknown name here
    /// is unknown to C as well)?
    fn type_table_is_authoritative(&self) -> bool {
        self.type_table_complete
    }

    fn current_text(&self) -> &'a str {
        &self.source[self.current.start..self.current.start + self.current.length]
    }

    fn previous_text(&self) -> &'a str {
        &self.source[self.previous.start..self.previous.start + self.previous.length]
    }

    fn check(&self, kind: TokenKind) -> bool {
        self.current.kind == kind
    }

    fn check_keyword(&self, kw: KeywordKind) -> bool {
        self.current.kind == TokenKind::Keyword && self.current.keyword == kw
    }

    fn next_is_lparen(&mut self) -> bool {
        let saved = self.lexer.save_pos();
        let next = self.lexer.next_token();
        self.lexer.restore_pos(saved);
        next.kind == TokenKind::LParen
    }

    fn advance(&mut self) {
        let mut next = self.lexer.next_token();
        Self::remap_token_col(&self.source_map, &mut next);
        // A `"…"` the lexer had to stop at a raw newline is missing its closing
        // quote. Say so at the literal itself, in C's wording: the lexer stops
        // there instead of scanning on for a quote *anywhere* in the buffer, so
        // this diagnostic is all the file loses — the literal still parses as
        // one, and every declaration after it keeps its own diagnostics.
        let unclosed_literal = matches!(next.kind, TokenKind::String | TokenKind::AtString)
            && !Self::literal_is_closed(self.source, &next);
        self.previous = std::mem::replace(&mut self.current, next);
        if unclosed_literal {
            let token = self.current.clone();
            self.error_at(&token, "missing terminating '\"' character");
        }
        // Bracket-depth bookkeeping for the in-message bare-`await` ban (see
        // msg_await_stack). Counted inside advance() so every consume path
        // stays balanced; the parser's speculative lookaheads never cross a
        // bracket token without rewinding, so the count cannot skew. Blocks
        // (`{`) are deliberately NOT special: a block body sits one level
        // deeper than the enclosing message's interior, so statement-position
        // `await` inside it never matches the recorded depth (no false
        // positive), while the enclosing message's ban survives to cover
        // arguments that follow a block argument —
        // `[self run:^{ ... } then:await [x y]]` must still be rejected.
        match self.current.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                self.expr_paren_depth += 1;
                let kind = match self.current.kind {
                    TokenKind::LBracket => 1u8,
                    TokenKind::LBrace => 2u8,
                    _ => 0u8,
                };
                self.open_brackets
                    .push((kind, self.current.line, self.current.column));
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                self.expr_paren_depth = self.expr_paren_depth.saturating_sub(1);
                // The matching opener is the nearest same-kind entry below the
                // top; strays above it belong to error paths that never closed
                // and stay for their own EOF reporting.
                let want = match self.current.kind {
                    TokenKind::RBracket => 1u8,
                    TokenKind::RBrace => 2u8,
                    _ => 0u8,
                };
                if let Some(pos) = self.open_brackets.iter().rposition(|(k, _, _)| *k == want) {
                    self.open_brackets.remove(pos);
                }
                // Falling below a message's interior depth closes it (its own
                // `]`, or an enclosing closer on an error-recovery path).
                while self
                    .msg_await_stack
                    .last()
                    .map_or(false, |&(d, _)| self.expr_paren_depth < d)
                {
                    self.msg_await_stack.pop();
                }
            }
            _ => {}
        }
    }

    /// Translate a token's column from the expanded buffer back to the source.
    ///
    /// Macro expansion moves the text that follows it along the line, and the
    /// bytes it produced have no column in the source at all — so the lexer's
    /// column is a column in the *expanded* buffer, and reporting it lands next
    /// to, or past the end of, the line the author actually wrote. Rows need no
    /// work here: the map's line half attributes the line, and the checker
    /// translates it when it renders a diagnostic.
    fn remap_token_col(sm: &Option<::cst::SourceMap>, token: &mut Token) {
        if let Some(sm) = sm {
            token.column = sm.adjust_col(token.line, token.column as u32).0 as usize;
            // The end column needs the same correction; a macro that shifted
            // this line shifts it for the token's end too.
            token.end_col = sm.adjust_col(token.end_line, token.end_col as u32).0 as usize;
        }
    }

    /// Whether the lexer found a closing quote for a `String`/`AtString` token.
    ///
    /// The token holds only the literal's *body* — the quotes are not part of it
    /// — so the character right after it is the quote that closed it.
    /// `Lexer::read_string` ends the body at a raw newline instead of scanning on
    /// for the next quote anywhere in the buffer, so a body not followed by `"`
    /// is an unclosed literal (it stopped at a newline or at EOF).
    fn literal_is_closed(source: &str, token: &Token) -> bool {
        source.as_bytes().get(token.start + token.length) == Some(&b'"')
    }

    fn match_token(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn match_keyword(&mut self, kw: KeywordKind) -> bool {
        if self.check_keyword(kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn match_name(&mut self) -> bool {
        if self.match_token(TokenKind::Identifier) {
            return true;
        }
        if self.current.kind == TokenKind::Keyword {
            let kw = self.current.keyword;
            if kw == KeywordKind::Id
                || kw == KeywordKind::Class
                || kw == KeywordKind::Sel
                || kw == KeywordKind::Instancetype
            {
                self.advance();
                return true;
            }
        }
        false
    }

    /// Contextual property-attribute words (copy/retain/weak/strong/assign/
    /// nonatomic/getter/setter/readonly/readwrite) are only special inside
    /// `@property (...)`. Everywhere else they are ordinary identifiers
    /// (e.g. `int copy = 0;`, `[obj retain]`, a function named `weak`).
    fn is_contextual_kw_ident(&self) -> bool {
        self.current.kind == TokenKind::Keyword
            && matches!(
                self.current.keyword,
                KeywordKind::AtCopy
                    | KeywordKind::AtRetain
                    | KeywordKind::AtWeak
                    | KeywordKind::AtStrong
                    | KeywordKind::AtAssign
                    | KeywordKind::AtNonatomic
                    | KeywordKind::AtGetter
                    | KeywordKind::AtSetter
                    | KeywordKind::AtReadonly
                    | KeywordKind::AtReadwrite
            )
    }

    fn is_name_token(&self) -> bool {
        self.current.kind == TokenKind::Identifier
            || (self.current.kind == TokenKind::Keyword
                && (self.current.keyword == KeywordKind::Self_ ||
             // `id` degrades to a plain identifier in every NAME position
             // (struct field, ivar, local/loop variable, C/ObjC param name):
             // the builtin object type only wins where a TYPE is expected —
             // parse_type_* consumes it there first. C-superset iron law:
             // `struct User { int id; };` and `int id = 42;` must parse.
             self.current.keyword == KeywordKind::Id ||
             // `Class` / `SEL` / `instancetype` degrade the same way: objc.h
             // names the opaque classes `typedef struct objc_class *Class;` and
             // `typedef struct objc_selector *SEL;`, and plain C may use any of
             // them as an identifier.
             self.current.keyword == KeywordKind::Class ||
             self.current.keyword == KeywordKind::Sel ||
             self.current.keyword == KeywordKind::Instancetype ||
             self.current.keyword == KeywordKind::Imp ||
             // `_cmd` degrades the same way: the generated-C method shape
             // `(NPObject * self, SEL _cmd, ...)` must re-parse cleanly, and
             // in plain C `_cmd` is an ordinary identifier.
             self.current.keyword == KeywordKind::Cmd))
            || self.is_contextual_kw_ident()
    }

    fn consume(&mut self, kind: TokenKind, msg: impl Into<Message>) {
        if self.check(kind) {
            self.advance();
        } else {
            // Single-character closers/separators get a clang-style insertion
            // fix-it; multi-char or keyword-ish tokens are spelled in the
            // message and have no single insert.
            let insert = match kind {
                TokenKind::Semicolon => ";",
                TokenKind::Comma => ",",
                TokenKind::RParen => ")",
                TokenKind::RBracket => "]",
                TokenKind::RBrace => "}",
                TokenKind::Colon => ":",
                _ => "",
            };
            self.error_at_missing(msg, insert);
            // clang prints a companion note under every mismatched closer,
            // pointing at the opener: `to match this '('`. The stack holds
            // the openers seen so far — the nearest same-kind entry is the
            // one this closer would have matched.
            self.emit_match_note(kind);
            // Do NOT advance past the offending token. The old behaviour ate it,
            // which for a missing ';' swallowed the *next* declaration's leading
            // token (`int b = 2` lost its `int`, the remnant parsed as a harmless
            // assignment) — so every second error stayed hidden. Leaving the
            // token in place lets the recovery loop in parse_translation_unit /
            // parse_compound_statement resync from the real position.
        }
    }

    /// clang's companion note for a failed closer consume: `to match this '('`
    /// at the opener's own position (probe-measured wording — the note is a
    /// NOTE, never an error: it must not latch panic mode or count toward the
    /// error total). Deduped with the same last-entry guard as the error
    /// paths, so a file ending in two unclosed braces prints one note, not
    /// one per compound statement.
    fn emit_match_note(&mut self, closer_kind: TokenKind) {
        let (want, spelling) = match closer_kind {
            TokenKind::RParen => (0u8, "'('"),
            TokenKind::RBracket => (1u8, "'['"),
            TokenKind::RBrace => (2u8, "'{'"),
            _ => return,
        };
        let Some(&(_, line, col)) = self.open_brackets.iter().rev().find(|(k, _, _)| *k == want)
        else {
            return;
        };
        let (file, real_line) = self.file_of_line_mapped(line);
        let msg = i18n::match_opener(spelling);
        // The note's dedupe cannot use repeats_last alone: a consume failure
        // pushes error-then-note back to back, and the NEXT failure's note
        // compares against that error, not the previous note — one unclosed
        // brace printed its note twice. Scan the whole list: notes are rare
        // and the list is small.
        if self.diagnostics.iter().any(|d| {
            d.severity == Severity::Note
                && d.file == file
                && d.line == real_line
                && d.col == col
                && d.message == msg.english()
        }) {
            return;
        }
        self.diagnostics
            .push(Diagnostic::new(Severity::Note, file, real_line, col, msg));
    }

    fn consume_keyword(&mut self, kw: KeywordKind, msg: impl Into<Message>) {
        if self.check_keyword(kw) {
            self.advance();
        } else {
            self.error_at_missing(msg, "");
        }
    }

    /// Report at the place the missing token belongs — clang points the caret
    /// of an `expected` diagnostic at the *hole*, not at the token before it:
    /// at the unexpected token when it sits on the same line (`f(1;` → the
    /// `;`), and just past the previous token when the hole is at end of line
    /// (`int a = 1` newline → the position after `1`, where clang's caret and
    /// fix-it both sit). A single caret: clang's `expected` family does not
    /// underline the offending token. `insert` keeps the clang-style fix-it
    /// that shows the missing character under the caret.
    fn error_at_missing(&mut self, msg: impl Into<Message>, insert: &str) {
        // clang's `expected` family points the caret at the INSERTION POINT —
        // previous's end — for every missing token, whether or not an
        // unexpected token fills the slot: `f(1;` carets the `;` (insertion
        // point == offending token), `return 0 }` carets the space before
        // `}` (insertion point < offending token; measured against clang:
        // `1:26` with the fix-it anchored there). The caret is the fix-it's
        // home, which is why the two never diverge in clang's output.
        let line = self.previous.line;
        let col = self.previous.column + self.previous.length.max(1);
        if self.panic_mode {
            return;
        }
        let (file, real_line) = self.file_of_line_mapped(line);
        // Same dedupe key as [`Self::error_at`]: the *recorded* (remapped)
        // position — the raw token line never matches a diagnostic's remapped
        // line once a map is set, and the guard would suppress nothing.
        let msg = msg.into();
        if self.repeats_last(&file, real_line, col, msg.english()) {
            return;
        }
        self.panic_mode = true;
        self.has_error = true;
        self.error_count += 1;
        let entry = format!("{}:{}: {}", line, col, msg.english());
        if self.err_msg.is_empty() {
            self.err_msg = entry;
        } else {
            self.err_msg = format!("{}\n{}", self.err_msg, entry);
        }
        let mut diagnostic =
            Diagnostic::new(Severity::Error, file, real_line, col, msg).with_end_col(col + 1);
        if !insert.is_empty() {
            // The insertion point is where the missing token belongs: right
            // after the previous token (clang anchors its `;` fix-it there too).
            let insert_col = self.previous.column + self.previous.length.max(1);
            diagnostic.hint = Some((insert_col, insert.to_string()));
        }
        self.diagnostics.push(diagnostic);
    }

    /// The dedupe guard behind both error paths: the same diagnostic (file,
    /// line, col, message) as the last *recorded* one is noise — a file ending
    /// with two unclosed braces gets ONE `expected '}'` (plus its note), not
    /// one per compound statement. The parser's nested compounds each
    /// consume-fail at that same EOF back-to-back, so comparing against the
    /// last recorded diagnostic drops the repeat. The file is part of the key:
    /// the same line/col/message in two different files (an inlined header's
    /// error and the including file's) are two diagnostics, not a repeat.
    ///
    /// Pure read on the just-pushed list, so both error paths can call it
    /// before they latch panic mode or append to the plain-text lines.
    fn repeats_last(&self, file: &str, line: usize, col: usize, msg: &str) -> bool {
        match self.diagnostics.last() {
            Some(last) => {
                last.file == file && last.line == line && last.col == col && last.message == msg
            }
            None => false,
        }
    }

    fn error(&mut self, msg: impl Into<Message>) {
        let token = self.previous.clone();
        self.error_at(&token, msg);
    }

    /// Like [`Self::error`], but reports at a token other than `self.previous`.
    ///
    /// [`Self::advance`] uses it for a literal the lexer had to stop early: by
    /// the time the parser would otherwise complain, `previous` is whatever
    /// token follows the literal, and the caret has to stay on the literal
    /// itself (as clang's `missing terminating '"' character` does).
    fn error_at(&mut self, token: &Token, msg: impl Into<Message>) {
        if self.panic_mode {
            return;
        }
        let line = token.line;
        let col = token.column;
        // Span width from the offending token itself: end_col is exclusive,
        // so `nil` at column 14 (length 3) annotates as ^~~.
        let end_col = col + token.length.max(1);
        let (file, real_line) = self.file_of_line_mapped(line);
        // clang never emits the same diagnostic twice at one spot: a file
        // ending with two unclosed braces gets ONE `expected '}'` (plus its
        // note), not one per compound statement. The parser's nested compounds
        // would each consume-fail at that same EOF, so a repeat with the same
        // position and message is noise — drop it. The key is the *recorded*
        // (remapped) position: comparing the raw token line against the
        // diagnostic's remapped line never matches once a map is set, and the
        // guard would suppress nothing.
        let msg = msg.into();
        if self.repeats_last(&file, real_line, col, msg.english()) {
            return;
        }
        self.panic_mode = true;
        self.has_error = true;
        self.error_count += 1;
        let entry = format!("{}:{}: {}", line, col, msg.english());
        if self.err_msg.is_empty() {
            self.err_msg = entry;
        } else {
            self.err_msg = format!("{}\n{}", self.err_msg, entry);
        }
        self.diagnostics.push(
            Diagnostic::new(Severity::Error, file, real_line, col, msg).with_end_col(end_col),
        );
    }

    /// Source span of the token the parser is currently positioned on.
    ///
    /// Lines are the post-preprocessing flattened-buffer lines and columns were
    /// already remapped to source columns, so this goes through
    /// [`SourceMap::span_from_node`] (never `span_from_inline`).
    fn current_token_span(&self) -> Option<SourceSpan> {
        self.source_map.as_ref().map(|sm| {
            sm.span_from_node(
                (self.current.line as u32, self.current.column as u32),
                (self.current.end_line as u32, self.current.end_col as u32),
            )
        })
    }

    /// Source span of the token just consumed (the twin of
    /// [`Self::current_token_span`] for `match_*` loops that name a
    /// declarator as they advance).
    fn match_block_end(
        &mut self,
        keyword: KeywordKind,
        name: &str,
        category: Option<&str>,
        type_params: &[String],
    ) -> bool {
        if !self.match_keyword(keyword) {
            return false;
        }
        if let Some(span) = self.previous_token_span() {
            let mut label = name.to_owned();
            if let Some(category) = category {
                label.push_str(&format!(" ({category})"));
            }
            if !type_params.is_empty() {
                label.push_str(&format!("<{}>", type_params.join(", ")));
            }
            self.block_ends.push((span, label));
        }
        true
    }

    pub fn take_block_ends(&mut self) -> Vec<(SourceSpan, String)> {
        std::mem::take(&mut self.block_ends)
    }

    pub fn collect_inlay_suppression(&mut self) {
        self.inlay_suppression = Some(InlaySuppression::default());
    }

    pub fn take_inlay_suppression(&mut self) -> InlaySuppression {
        self.inlay_suppression.take().unwrap_or_default()
    }

    fn inlay_opener(&self, kind: TokenKind) -> Option<SourceSpan> {
        if self.inlay_suppression.is_some() && self.check(kind) {
            self.current_token_span()
        } else {
            None
        }
    }

    fn consume_inlay_closer(
        &mut self,
        open: Option<SourceSpan>,
        kind: TokenKind,
        msg: impl Into<Message>,
    ) {
        if let Some(mut span) = open {
            if let Some(close) = self.inlay_opener(kind) {
                if span.file == close.file
                    && !span.is_synthetic()
                    && !close.is_synthetic()
                    && matches!((span.end_byte, close.start_byte), (Some(a), Some(b)) if a <= b)
                {
                    span.start_line = span.end_line;
                    span.start_col = span.end_col;
                    span.start_byte = span.end_byte;
                    span.end_line = close.start_line;
                    span.end_col = close.start_col;
                    span.end_byte = close.start_byte;
                    if let Some(ranges) = &mut self.inlay_suppression {
                        if kind == TokenKind::RParen {
                            ranges.for_headers.push(span);
                        } else {
                            ranges.subscripts.push(span);
                        }
                    }
                }
            }
        }
        self.consume(kind, msg);
    }

    fn previous_token_span(&self) -> Option<SourceSpan> {
        self.source_map.as_ref().map(|sm| {
            sm.span_from_node(
                (self.previous.line as u32, self.previous.column as u32),
                (self.previous.end_line as u32, self.previous.end_col as u32),
            )
        })
    }

    /// Resolves a line to (file, source line) via the SourceMap; falls back
    /// to the raw line when no map is set (single-file parse).
    fn file_of_line_mapped(&self, line: usize) -> (String, usize) {
        match &self.source_map {
            Some(sm) if !sm.is_empty() => {
                let (file, real_line) = sm.locate(line);
                if !file.is_empty() {
                    (file, real_line as usize)
                } else {
                    (String::new(), line)
                }
            }
            _ => (String::new(), line),
        }
    }

    /// Skip to a recovery point after a parse error, so one bad declaration
    /// does not hide every error after it. Returns the token offset it stopped
    /// at, which the caller uses to guarantee forward progress.
    ///
    /// A recovery point is a token that can only start a new declaration or
    /// statement. Type keywords are included deliberately: without them a file
    /// like `int a = 1 \n int b = 2` would skip from the first error all the way
    /// to EOF (no `;` and no statement keyword ever appears) and every later
    /// error would stay hidden.
    fn synchronize(&mut self) -> usize {
        self.panic_mode = false;
        while self.current.kind != TokenKind::Eof {
            if self.previous.kind == TokenKind::Semicolon {
                return self.current.start;
            }
            if self.current.kind == TokenKind::Keyword {
                match self.current.keyword {
                    // Declaration / statement openers.
                    KeywordKind::AtInterface
                    | KeywordKind::AtImplementation
                    | KeywordKind::AtProtocol
                    | KeywordKind::AtEnd
                    | KeywordKind::AtEndNs
                    | KeywordKind::AtClass
                    | KeywordKind::AtNamespace
                    | KeywordKind::AtUsing
                    | KeywordKind::Return
                    | KeywordKind::If
                    | KeywordKind::While
                    | KeywordKind::For
                    | KeywordKind::Do
                    | KeywordKind::Switch
                    | KeywordKind::Break
                    | KeywordKind::Continue
                    | KeywordKind::Else => return self.current.start,
                    // Type keywords: a fresh `int` / `struct` / typedef name means
                    // the previous declaration ended (with a missing `;`).
                    KeywordKind::Void
                    | KeywordKind::Char
                    | KeywordKind::Short
                    | KeywordKind::Int
                    | KeywordKind::Long
                    | KeywordKind::Float
                    | KeywordKind::Double
                    | KeywordKind::Signed
                    | KeywordKind::Unsigned
                    | KeywordKind::Bool
                    | KeywordKind::Id
                    | KeywordKind::Class
                    | KeywordKind::Sel
                    | KeywordKind::Instancetype
                    | KeywordKind::Struct
                    | KeywordKind::Union
                    | KeywordKind::Enum
                    | KeywordKind::Typedef
                    | KeywordKind::Static
                    | KeywordKind::Extern
                    | KeywordKind::Const
                    | KeywordKind::Volatile
                    | KeywordKind::Register
                    | KeywordKind::Inline
                    | KeywordKind::Import
                    | KeywordKind::Include
                    | KeywordKind::Define => return self.current.start,
                    _ => {}
                }
            }
            if self.current.kind == TokenKind::Eof {
                return self.current.start;
            }
            self.advance();
        }
        self.current.start
    }

    fn add_type_name(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        if let Some(scope) = self.scoped_type_names.last_mut() {
            scope.insert(name.to_owned(), true);
        } else if !self.type_names.iter().any(|n| n == name) {
            self.type_names.push(name.to_owned());
        }
    }

    fn shadow_type_name(&mut self, name: &str) {
        if let Some(scope) = self.scoped_type_names.last_mut() {
            scope.insert(name.to_owned(), false);
        }
    }

    fn peek_colon_colon(&self) -> bool {
        // Check if the source after the current identifier has ::
        let start = self.current.start + self.current.length;
        let after = &self.source[start..];
        after.starts_with("::")
    }

    fn scan_for_in_header(&self) -> Option<bool> {
        let mut lexer = Lexer::with_dialect(self.source, self.lexer.c23);
        lexer.restore_pos(self.lexer.save_pos());
        lexer.range_bounds = true;
        let mut token = self.current.clone();
        let mut depth = 0;
        let mut saw_in = false;
        let mut saw_range = false;
        loop {
            match token.kind {
                TokenKind::Eof => return None,
                TokenKind::RParen if depth == 0 => {
                    return saw_in.then_some(saw_range);
                }
                TokenKind::Semicolon if depth == 0 => return None,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace if depth > 0 => {
                    depth -= 1;
                }
                TokenKind::Ellipsis | TokenKind::HalfOpenRange if depth == 0 => {
                    saw_range = true;
                }
                _ if depth == 0 => {
                    let word = &self.source[token.start..token.start + token.length];
                    saw_in |= word == "in";
                }
                _ => {}
            }
            token = lexer.next_token();
        }
    }

    fn scoped_type_name(&self, name: &str) -> Option<bool> {
        self.scoped_type_names
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    // Clang SemaDecl.cpp, Sema::getTypeName: the nearest ordinary name decides.
    fn is_type_name(&self, name: &str) -> bool {
        self.scoped_type_name(name).unwrap_or_else(|| {
            (!self.pure_c && name == "NPTaskOutcome") || self.type_names.iter().any(|n| n == name)
        })
    }

    /// Textual lookahead for the case-binding shape `Type [*] name :` —
    /// or `Type [*] name when <guard> :` — starting at the current token (an
    /// already-checked type-name identifier). Consumes nothing. Returns true
    /// only when the shape is confirmed, so the caller may commit to the Bind
    /// branch.
    fn scan_case_bind_shape(&self) -> bool {
        // Re-tokenize from the current token's offset: the parser has no
        // cheap multi-token peek (current/previous only), so scan a fresh
        // lexer over the remaining source. Bounded by the enclosing line's
        // worth of tokens — a `:` or `;` terminates.
        let rest = &self.source[self.current.start..];
        let mut lex = Lexer::new(rest);
        // tok[0] == type name (already known)
        lex.next_token();
        let mut tok = lex.next_token();
        if tok.kind == TokenKind::Star {
            tok = lex.next_token();
        }
        if tok.kind != TokenKind::Identifier {
            return false;
        }
        // Binding name parsed. A `when` guard (contextual keyword — a plain
        // identifier in the lexer) sits between the name and the arm's `:`;
        // skip the guard textually so the shape still confirms as a Bind.
        // Without this, `case T *x when <expr>:` fell through to the plain
        // constant path — and a switch mixing that with real Bind arms was
        // then rejected by the collector.
        let mut next = lex.next_token();
        if next.kind == TokenKind::Identifier && next.text(rest) == "when" {
            next = self.scan_past_guard(&mut lex);
        }
        next.kind == TokenKind::Colon
    }

    /// Drive `lex` past a `when` guard's tokens up to (and returning) the
    /// token that ends it: the arm's `:` at bracket depth 0, or a
    /// `;`/closing brace at depth 0. Depth-aware over (), [], {} so a
    /// bracketed subexpression may contain `:`. A ternary's `:` at depth 0
    /// ends the scan early — harmless, since `parse_case_pattern` re-parses
    /// the whole guard properly after the Bind branch is committed.
    fn scan_past_guard(&self, lex: &mut Lexer) -> Token {
        let mut depth: i32 = 0;
        loop {
            let t = lex.next_token();
            match t.kind {
                TokenKind::Eof => return t,
                TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::AtArray
                | TokenKind::AtDict
                | TokenKind::AtLParen => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    if depth == 0 {
                        return t;
                    }
                    depth -= 1;
                }
                TokenKind::Colon | TokenKind::Semicolon if depth == 0 => return t,
                _ => {}
            }
        }
    }

    /// Parse one case pattern after the `case` keyword:
    ///   - dangling comparison (`> 10`, `<= 5`, `> 0 && < 100`) → Cond
    ///   - declaration shape (`NSString *s`, `int x`) → Bind
    ///   - Tuzo object literal (`@"x"`, `@1`, `@YES`, `@'c'`, `@(expr)`) → Const
    ///   - anything else → Const (plain constant; comma multi-value is
    ///     handled by the caller)
    /// Optionally followed by a `when <expr>` guard.
    fn parse_case_pattern(&mut self) -> (CstPattern, Option<Box<CstExpr>>) {
        let pattern = self.parse_case_pattern_head();
        // `when` guard — contextual keyword: only special right after a
        // pattern head; `when` stays a legal C identifier everywhere else.
        let guard = if self.current.kind == TokenKind::Identifier && self.current_text() == "when" {
            self.advance();
            self.parse_expression().map(Box::new)
        } else {
            None
        };
        (pattern, guard)
    }

    fn parse_case_pattern_head(&mut self) -> CstPattern {
        // Tuzo object literals keep Const (value-equality decided at
        // lowering): @"..." / @1 / @YES / @'c' / @(expr).
        match self.current.kind {
            TokenKind::AtString
            | TokenKind::AtNumber
            | TokenKind::AtBool
            | TokenKind::AtChar
            | TokenKind::AtLParen => {
                if let Some(e) = self.parse_unary() {
                    return CstPattern::Const(Box::new(e));
                }
                return CstPattern::Const(Box::new(CstExpr {
                    kind: CstExprKind::Integer,
                    expr_type: None,
                    line: 0,
                    col: 0,
                    data: CstExprData::Integer(0),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                }));
            }
            // Dangling comparison: operator token starts the pattern; the
            // missing left operand is the switch subject (spliced at lowering).
            TokenKind::Greater
            | TokenKind::Less
            | TokenKind::Geq
            | TokenKind::Leq
            | TokenKind::Eq
            | TokenKind::Neq => {
                if let Some(e) = self.parse_case_cond() {
                    return CstPattern::Cond(Box::new(e));
                }
            }
            // Declaration shape `Type *name` (pointer) or `Type name`
            // (scalar) — C/ObjC-style binding. Committed only after a
            // textual lookahead confirms the `Type [*] name :` shape (same
            // textual-lookahead discipline as scan_cast_star_paren; the
            // lexer has no snapshot/restore, so we must not consume on a
            // failed guess — otherwise `case enumVal:` (plain constant)
            // would be half-consumed).
            TokenKind::Identifier => {
                let name = self.current_text().to_string();
                if self.is_type_name(&name) && self.scan_case_bind_shape() {
                    if let Some(ty) = self.parse_type_full() {
                        let is_ptr = self.match_token(TokenKind::Star);
                        if self.current.kind == TokenKind::Identifier {
                            let id = self.current_text().to_string();
                            let name_span = self.current_token_span();
                            self.advance();
                            return CstPattern::Bind {
                                ty: Box::new(ty),
                                name: id,
                                name_span,
                            };
                        }
                        let _ = is_ptr;
                    }
                }
            }
            _ => {}
        }
        // Plain constant (default path). `case` was consumed, so a constant is
        // required: `case :` is a hole, and the synthesized 0 must never stand
        // in silently (the old fill made `case :` mean `case 0:`). The
        // synthesized node stays as the recovery fill.
        match self.required_expression(|p| p.parse_assignment()) {
            Some(e) => CstPattern::Const(Box::new(e)),
            None => CstPattern::Const(Box::new(CstExpr {
                kind: CstExprKind::Integer,
                expr_type: None,
                line: 0,
                col: 0,
                data: CstExprData::Integer(0),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            })),
        }
    }

    /// Parse a dangling comparison chain: `> 10`, `> 0 && < 100`,
    /// `>= 5`, `== 3`. The subject appears as the missing left operand of
    /// each comparison; represented as a Binary with an empty Ident left
    /// side (spliced by the pattern crate).
    fn parse_case_cond(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_case_cond_atom()?;
        while self.current.kind == TokenKind::LogicalAnd {
            self.advance();
            let right = self.parse_case_cond_atom()?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 17,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    /// One comparison arm: `<op> <rhs>`. Emits Binary { op, left: subject
    /// placeholder (empty Ident), right }.
    fn parse_case_cond_atom(&mut self) -> Option<CstExpr> {
        let op = match self.current.kind {
            TokenKind::Greater => 9,
            TokenKind::Less => 8,
            TokenKind::Geq => 11,
            TokenKind::Leq => 10,
            TokenKind::Eq => 12,
            TokenKind::Neq => 13,
            _ => return None,
        };
        let line = self.current.line;
        let col = self.current.column;
        self.advance();
        // rhs must NOT go through parse_assignment: its precedence chain
        // includes `&&`, and a failed sub-parse after match_token consumes
        // the operator irrecoverably (`0 && < 100` swallows the `&&`, then
        // dies on `<`). A dangling comparison's rhs is a shift-level
        // expression; the `&&` chaining between comparisons belongs to
        // parse_case_cond's loop.
        let rhs = self.parse_shift()?;
        Some(CstExpr {
            kind: CstExprKind::Binary,
            expr_type: None,
            line,
            col,
            data: CstExprData::Binary {
                op,
                left: Box::new(CstExpr {
                    kind: CstExprKind::Ident,
                    expr_type: None,
                    line,
                    col,
                    data: CstExprData::Ident(String::new()),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                }),
                right: Box::new(rhs),
            },

            end_line: self.previous.end_line,
            end_col: self.previous.end_col,
        })
    }

    /// Lookahead for the unambiguously-cast shape `( X * ... )`: from the
    /// source offset just past the identifier `X`, skip whitespace and
    /// qualifiers, require at least one `*`, and then require `)`.
    ///
    /// The `*` is *inside* the parentheses, which is what removes the ambiguity:
    /// the multiplication reading `(X) * y` needs the `*` after the closing
    /// paren, and a `*` cannot take `)` as its operand. Purely textual, so it
    /// also works for type names the parser has never heard of.
    fn scan_cast_star_paren(&self, from: usize) -> bool {
        let bytes = self.source.as_bytes();
        let mut i = from;
        let mut stars = 0usize;
        loop {
            if i >= bytes.len() {
                return false;
            }
            let c = bytes[i];
            if c.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if c == b'*' {
                stars += 1;
                i += 1;
                continue;
            }
            if (c as char).is_ascii_alphabetic() {
                // `(char * const)` — qualifiers may sit between the stars and `)`.
                let start = i;
                while i < bytes.len() && (bytes[i] as char).is_ascii_alphanumeric() {
                    i += 1;
                }
                let word = &self.source[start..i];
                if stars > 0
                    && matches!(
                        word,
                        "const" | "volatile" | "restrict" | "__restrict" | "__restrict__"
                    )
                {
                    continue;
                }
                return false;
            }
            return stars > 0 && c == b')';
        }
    }

    /// Lookahead for the tentative-cast shape `( X ... ) operand`: from the
    /// offset just past the identifier, count parens to the group's `)`, then
    /// require the next token to be able to START a unary operand — an
    /// identifier, a number, or a string/char literal. `(x) y` has no
    /// parenthesized-expression reading, so a cast to an unknown typedef is
    /// the only sane parse; an operator or `(` keeps the expression reading
    /// (`(x) - y` is subtraction, `(f)(x)` is a call — C's own tie-break for
    /// names that are not typedefs).
    ///
    /// The group itself must be type-shaped: a bracket, a brace, a `;` or a
    /// string/char literal inside it means the parenthesis holds an
    /// *expression*, not a type — `[(await [api box:2]) value]` is tuzoc's
    /// receiver-position parenthesized form, and taking it for a cast would
    /// leave the send with no selector.
    fn scan_paren_operand_after_group(&self, from: usize) -> bool {
        let bytes = self.source.as_bytes();
        let mut i = from;
        let mut depth = 0usize;
        loop {
            match bytes.get(i) {
                None => return false,
                Some(b'(') => {
                    depth += 1;
                    i += 1;
                }
                Some(b')') => {
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                // A cast's parenthesis holds a *type*, and no C/tuzo type
                // contains a bracket, a brace, a `;` or a string/char literal.
                // An expression does — tuzoc's return-value send is the shape
                // that matters: `[(await [api box:2]) value]` puts a message
                // send in the receiver position's parentheses. Reading that
                // group as a cast swallows the receiver and leaves the outer
                // send with no selector, so a group holding any of these is
                // never a tentative cast. The `*`-inside form is unaffected: a
                // pointer-to-array type carries its own star and is decided by
                // `scan_cast_star_paren` before this scan runs.
                Some(c) => {
                    if matches!(*c, b'[' | b']' | b'{' | b'}' | b';' | b'"' | b'\'') {
                        return false;
                    }
                    i += 1;
                }
            }
        }
        let closing_paren = i - 1;
        while matches!(bytes.get(i), Some(c) if c.is_ascii_whitespace()) {
            i += 1;
        }
        if !matches!(
            bytes.get(i),
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' | b'"' | b'\'')
        ) {
            return false;
        }

        // A following identifier may be a message selector, not a cast operand:
        // `(rand() % n) y:` and `[(flag ? a : b) name]` both reach here.
        // Confirm that the entire group is a type before the real parser can
        // consume anything. Use an isolated probe so failed type parsing cannot
        // leak diagnostics, delimiter stacks, or declaration state into the
        // expression parse (parse_type_full is not transactional).
        let start = self.current.start;
        let mut probe = Parser::new(&self.source[start..]);
        probe.type_names = self.type_names.clone();
        probe.scoped_type_names = self.scoped_type_names.clone();
        probe.long_width = self.long_width;
        probe.type_params = self.type_params.clone();
        probe.generic_class_names = self.generic_class_names.clone();
        probe.type_table_complete = self.type_table_complete;
        let parsed_type = probe.parse_type_full();
        parsed_type.is_some()
            && !probe.has_error
            && probe.current.kind == TokenKind::RParen
            && probe.current.start == closing_paren - start
            && !parsed_type.unwrap().is_function_type
    }

    fn add_type_param(&mut self, name: &str) {
        if !name.is_empty() && !self.type_params.iter().any(|n| n == name) {
            self.type_params.push(name.to_string());
        }
    }

    fn is_type_param(&self, name: &str) -> bool {
        self.type_params.iter().any(|n| n == name)
    }

    fn is_generic_class(&self, name: &str) -> bool {
        (!self.pure_c && name == "NPTaskOutcome")
            || self.generic_class_names.iter().any(|n| n == name)
    }

    // ─── Type parsing ─────────────────────────────────────────────────────

    /// Parse a type in a position that may carry a nullability annotation
    /// (method return type, method/function parameter, ivar).
    ///
    /// Sets `annotating` for the duration so `parse_type_name`'s qualifier loop
    /// recognizes `nullable` / `nonnull` as annotations. The flag is restored
    /// even on the early-return path, so a variable declaration nested inside
    /// (impossible today, but cheap to keep true) cannot leak the mode.
    ///
    /// Also applies the `NP_ASSUME_NONNULL` region default: inside the region an
    /// *unannotated pointer* becomes `Nonnull`. Applied here rather than in
    /// `parse_type_name` so the region can never annotate a non-pointer, and so
    /// an explicit `_Null_unspecified` opt-out survives the default.
    fn parse_type_annotated(&mut self) -> Option<CstType> {
        let saved = self.annotating;
        self.annotating = true;
        let at_line = self.current.line;
        let mut t = self.parse_type_full();
        self.annotating = saved;
        if self.region_applies_at(at_line) {
            if let Some(tt) = t.as_mut() {
                let pointerish =
                    tt.is_pointer || matches!(tt.prim, TypePrim::Id | TypePrim::Instancetype);
                if tt.nulls == Nullability::Unspecified {
                    if pointerish {
                        tt.nulls = Nullability::Nonnull;
                    } else if tt.resolve_object_reference {
                        tt.assume_nonnull_on_object_reference = true;
                    }
                }
            }
        }
        t
    }

    /// The nullability annotation the current token spells, if any. Does NOT
    /// consume the token.
    ///
    /// Recognizes both spellings ObjC accepts, on purpose: the bare
    /// `nullable` / `nonnull` (which ObjC gets from macros expanding to
    /// `_Nullable` / `_Nonnull`) and the underscore forms. They mean the same
    /// thing, so accepting both costs nothing and lets C headers written for
    /// clang be used verbatim.
    ///
    /// Deliberately NOT in `KW_TABLE` — a hard keyword would make
    /// `int nullable = 5;` a parse error, breaking the C-compatibility policy
    /// (AGENTS.md). Identifiers keep working everywhere else; only the
    /// `annotating` positions consult this.
    fn nullability_prefix(&mut self) -> Option<Nullability> {
        if self.current.kind != TokenKind::Identifier {
            return None;
        }
        let n = match self.current_text() {
            "nullable" => Nullability::Nullable,
            "nonnull" => Nullability::Nonnull,
            "_Nullable" => Nullability::Nullable,
            "_Nonnull" => Nullability::Nonnull,
            "_Null_unspecified" => Nullability::NullUnspecified,
            _ => return None,
        };
        // The underscore spellings are clang RESERVED WORDS — they can never be a
        // declarator name, so they skip the ambiguity guard entirely. Without
        // this exemption the guard sees `_Nullable s)` (postfix annotation in a
        // block/function parameter list) and misreads it as "type named
        // `_Nullable`, declarator `s`", silently dropping the annotation.
        if matches!(
            self.current_text(),
            "_Nullable" | "_Nonnull" | "_Null_unspecified"
        ) {
            return Some(n);
        }
        // Guard: `nullable` / `nonnull` are ordinary identifiers, so the word is a
        // NAME — not an annotation — in either of the two positions a C
        // declarator can put one:
        //   1. declarator position:  `int nullable = 5;`   (word then `=`)
        //   2. type position:         `nullable foo = 5;`   (word, name, then `=`)
        // Both are legal C and remain supported by the current compatibility policy.
        //
        // Shape only — deliberately NOT consulting the type table, because a
        // type may be declared LATER in the file (forward reference) and
        // requiring `is_type_name` would silently drop annotations for those.
        //
        // `)` is intentionally NOT a "name follows" signal by itself: the
        // property attribute form `@property (nullable) T *x` needs the word
        // followed by `)` to still read as an annotation, and that position has
        // no ambiguity (nothing can be declared inside the parens). It IS used
        // in the two-token form 2 check below, where a name really did precede.
        //
        // `previous` is saved and restored as well — `advance()` overwrites it,
        // and leaving it clobbered corrupts every later `previous_text()`
        // caller (declarator names, `@selector`, …).
        let saved_lex = self.lexer.save_pos();
        let saved_cur = self.current.clone();
        let saved_prev = self.previous.clone();
        self.advance();
        let decl_pos = matches!(
            self.current.kind,
            TokenKind::Assign | TokenKind::Semicolon | TokenKind::Comma
        );
        let known_annotated_type = !self.pure_c && self.is_type_name(self.current_text());
        // Form 2 needs one more token of lookahead: `nullable foo = 5;`.
        let type_then_name = !known_annotated_type
            && !decl_pos
            && matches!(
                self.current.kind,
                TokenKind::Identifier | TokenKind::Keyword
            )
            && {
                self.advance();
                matches!(
                    self.current.kind,
                    TokenKind::Assign | TokenKind::Semicolon | TokenKind::Comma | TokenKind::RParen
                )
            };
        self.lexer.restore_pos(saved_lex);
        self.current = saved_cur;
        self.previous = saved_prev;
        if decl_pos || type_then_name {
            None
        } else {
            Some(n)
        }
    }

    /// Parse the `( parameter-type-list )` of a function TYPE, with the `(`
    /// already consumed. Used by abstract declarators (`int (void)`) and by
    /// function typedefs (`typedef int fn(int);`), so both spell the same type
    /// node. Leaves the closing `)` consumed.
    fn parse_function_type_params(&mut self, ft: &mut CstType) {
        let mut params: Vec<CstType> = Vec::new();
        self.in_param_array_ctx += 1;
        self.in_param_ctx += 1;
        while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
            if self.check(TokenKind::Ellipsis) {
                ft.is_variadic = true;
                self.advance();
                break;
            }
            if let Some(mut ptype) = self.parse_type_full() {
                if self.is_name_token() {
                    self.advance();
                }
                if self.check(TokenKind::LBracket) {
                    ptype = self.parse_proto_array_suffixes(ptype);
                }
                params.push(ptype);
            } else {
                self.advance();
            }
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        self.in_param_array_ctx -= 1;
        self.in_param_ctx -= 1;
        let mut head = None;
        let mut tail: &mut Option<Box<CstType>> = &mut head;
        for p in params {
            let boxed = Box::new(p);
            tail = &mut tail.insert(boxed).next;
        }
        ft.block_params = head;
        self.consume(TokenKind::RParen, i18n::expected_token("')'"));
    }

    fn parse_type_name(&mut self) -> Option<CstType> {
        let mut t = CstType::new(TypePrim::Void);

        while {
            if self.match_keyword(KeywordKind::Const) {
                t.is_const = true;
                true
            } else if self.match_keyword(KeywordKind::Volatile) {
                t.is_volatile = true;
                true
            } else if self.match_keyword(KeywordKind::Restrict) {
                t.is_restrict = true;
                true
            } else if self.check_keyword(KeywordKind::Atomic) {
                let saved = self.lexer.save_pos();
                let next = self.lexer.next_token();
                self.lexer.restore_pos(saved);
                if next.kind == TokenKind::LParen {
                    false
                } else {
                    self.advance();
                    t.is_atomic = true;
                    true
                }
            } else if (self.in_param_ctx > 0 || self.allow_register_spec)
                && self.match_keyword(KeywordKind::Register)
            {
                self.note_register_storage("register");
                true
            } else if self.match_keyword(KeywordKind::Static) {
                if self.in_param_ctx > 0 || self.allow_register_spec {
                    self.note_register_storage("static");
                }
                true
            } else if self.match_keyword(KeywordKind::Extern) {
                if self.in_param_ctx > 0 || self.allow_register_spec {
                    self.note_register_storage("extern");
                }
                true
            } else if self.match_keyword(KeywordKind::Weak) {
                t.is_weak_qual = true;
                true
            } else if self.match_keyword(KeywordKind::Block) {
                t.is_block_qual = true;
                true
            } else if self.annotating {
                // Only in an annotation position (method return type, method or
                // function parameter, ivar) — see `parse_type_annotated`. Those
                // positions unambiguously expect a type, so no lookahead is
                // needed, which is exactly what keeps `int nullable = 5;`
                // (a variable NAMED nullable) compiling. See the C-superset
                // rule in AGENTS.md; the same reasoning retires ObjC's
                // macro-based spelling without giving up its syntax.
                if let Some(n) = self.nullability_prefix() {
                    if self.ivar_position {
                        // Consume + record anyway: one targeted error, the
                        // declaration still parses (the annotation keeps its
                        // meaning for the checker), and no cascade from a
                        // dangling token. `error_at` on the current token —
                        // plain `error()` would point at `previous` (the
                        // section's `{`), not the annotation word.
                        let tok = self.current.clone();
                        self.error_at(
                            &tok,
                            "nullability annotations in ivar declarations must follow the pointer (NPString * _Nullable x) — the prefix form is only legal in method and property positions");
                    }
                    t.nullability_prefix_position = Some((self.current.line, self.current.column));
                    self.advance();
                    t.nulls = n;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } {}

        // C 6.7.2p2: the type specifiers may appear in any order and may be
        // split around the size words — `long unsigned int`, `unsigned long
        // long`, `short signed` and `long double` are all one type. Consume
        // the whole set first, then fold it into a single primitive. (The old
        // fixed order `signed? long? short? int?` rejected
        // `long unsigned int`, which every system header's
        // `typedef __SIZE_TYPE__ size_t;` expands to.)
        let mut long_count = 0u32;
        let mut saw_short = false;
        let mut saw_signed = false;
        let mut base: Option<TypePrim> = None;
        // C23 `_BitInt`: the keyword token (for diagnostics) and whether the
        // width was folded to a value. Validation runs after the loop because
        // C lets `unsigned` follow `_BitInt(N)` in the specifier list.
        let mut bitint_kw: Option<Token> = None;
        loop {
            if (self.in_param_ctx > 0 || self.allow_register_spec)
                && self.match_keyword(KeywordKind::Register)
            {
                self.note_register_storage("register");
            } else if self.match_keyword(KeywordKind::Unsigned) {
                t.is_unsigned = true;
            } else if self.match_keyword(KeywordKind::Signed) {
                t.is_unsigned = false;
                saw_signed = true;
            } else if self.match_keyword(KeywordKind::Long) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                long_count += 1;
            } else if self.match_keyword(KeywordKind::Short) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                saw_short = true;
            } else if self.match_keyword(KeywordKind::Char) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Char);
            } else if self.match_keyword(KeywordKind::Int) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Int);
            } else if self.match_keyword(KeywordKind::Float) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Float);
            } else if self.match_keyword(KeywordKind::Double) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Double);
            } else if self.match_keyword(KeywordKind::Void) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Void);
            } else if self.match_keyword(KeywordKind::Bool) {
                if bitint_kw.is_some() {
                    self.error_at(&self.previous.clone(), Self::BITINT_COMBINE_MSG);
                }
                t.is_tuzo_bool = self.parsed_tuzo_bool();
                base = Some(TypePrim::Bool);
            } else if self.match_keyword(KeywordKind::Complex) {
                // C99 §6.2.5p13: `_Complex` may lead (`_Complex double`) or
                // trail (`double _Complex`) the real type, so it belongs to
                // the order-independent specifier set, not only the trailing
                // position the code below also accepts.
                t.is_complex = true;
            } else if self.match_keyword(KeywordKind::BitInt) {
                let kw = self.previous.clone();
                if bitint_kw.is_some() {
                    self.error_at(&kw, "duplicate '_BitInt' type specifier");
                }
                if base.is_some() || long_count > 0 || saw_short {
                    self.error_at(&kw, Self::BITINT_COMBINE_MSG);
                }
                base = Some(TypePrim::Int);
                self.parse_bitint_width(&mut t);
                bitint_kw = Some(kw);
            } else {
                break;
            }
        }
        match base {
            // `long double` has no distinct primitive yet; it keeps Double,
            // which is what it had before this loop existed.
            Some(p) if p != TypePrim::Int => t.prim = p,
            Some(_) if long_count >= 2 => t.prim = TypePrim::LongLong,
            Some(_) if long_count == 1 => t.prim = TypePrim::Long,
            Some(_) if saw_short => t.prim = TypePrim::Short,
            Some(_) => t.prim = TypePrim::Int,
            None if long_count >= 2 => t.prim = TypePrim::LongLong,
            None if long_count == 1 => t.prim = TypePrim::Long,
            None if saw_short => t.prim = TypePrim::Short,
            None if t.is_unsigned => t.prim = TypePrim::Unsigned,
            None if saw_signed => t.prim = TypePrim::Signed,
            // Clang warns and assumes `_Complex double` for a bare `_Complex`.
            None if t.is_complex => t.prim = TypePrim::Double,
            None => {}
        }

        t.is_long_double = base == Some(TypePrim::Double) && long_count != 0;
        // clang/lib/Sema/SemaType.cpp, ConvertDeclSpecToType: explicit signed char differs from plain char.
        t.is_signed_char = saw_signed && base == Some(TypePrim::Char) && !t.is_unsigned;

        if let Some(kw) = bitint_kw {
            self.validate_bitint_width(&kw, &t);
        }

        // `__int128` / `unsigned __int128` / `signed __int128` are clang
        // builtin type spellings, not keywords. Consuming the identifier in
        // specifier position lets the declaration reach the AST so the TUIR
        // C5 fence can name it instead of failing on a bogus declarator; the
        // C path re-emits the spelling verbatim.
        let mut saw_int128 = false;
        if base.is_none()
            && self.current.kind == TokenKind::Identifier
            && self.current_text() == "__int128"
        {
            self.advance();
            t.prim = TypePrim::Named;
            t.name = Some("__int128".into());
            saw_int128 = true;
        }

        // Only when the loop consumed no base type keyword is a primary type
        // still expected (struct/enum/typedef name/typeof/void-less spelling).
        // `Void` is also the "unset" sentinel, so the guard cannot key off
        // `t.prim` alone: `void` was consumed above and `prim` is Void.
        if !saw_int128
            && !t.is_complex
            && base.is_none()
            && t.prim != TypePrim::Signed
            && t.prim != TypePrim::Unsigned
            && t.prim != TypePrim::Long
            && t.prim != TypePrim::LongLong
            && t.prim != TypePrim::Short
            && t.prim != TypePrim::Char
            && t.prim != TypePrim::Int
            && t.prim != TypePrim::Float
            && t.prim != TypePrim::Double
            && t.prim != TypePrim::Bool
            && t.prim != TypePrim::Id
            && t.prim != TypePrim::Class
            && t.prim != TypePrim::Sel
            && t.prim != TypePrim::Instancetype
        {
            if self.match_keyword(KeywordKind::Auto) {
                t.prim = TypePrim::Named;
                t.name = Some("auto".into());
            } else if self.match_keyword(KeywordKind::Void) {
                t.prim = TypePrim::Void;
            } else if self.match_keyword(KeywordKind::Char) {
                t.prim = TypePrim::Char;
            } else if self.match_keyword(KeywordKind::Int) {
                t.prim = TypePrim::Int;
            } else if self.match_keyword(KeywordKind::Float) {
                t.prim = TypePrim::Float;
            } else if self.match_keyword(KeywordKind::Double) {
                t.prim = TypePrim::Double;
            } else if self.match_keyword(KeywordKind::Bool) {
                t.prim = TypePrim::Bool;
                t.is_tuzo_bool = self.parsed_tuzo_bool();
            } else if self.match_keyword(KeywordKind::Id) {
                t.prim = TypePrim::Id;
            } else if self.match_keyword(KeywordKind::Class) {
                t.prim = TypePrim::Class;
            } else if self.match_keyword(KeywordKind::Sel) {
                t.prim = TypePrim::Sel;
                self.record_inline_type_rewrite("tuzo_SEL");
            } else if self.match_keyword(KeywordKind::Instancetype) {
                t.prim = TypePrim::Instancetype;
            } else if self.match_keyword(KeywordKind::Struct)
                || self.match_keyword(KeywordKind::Union)
                || self.match_keyword(KeywordKind::Enum)
            {
                // match_keyword already consumed the tag keyword, so it is
                // `self.previous` now (not `self.current`, which is the tag
                // identifier). Read it before advancing over the name.
                let tag = match self.previous.keyword {
                    KeywordKind::Union => TagKind::Union,
                    KeywordKind::Enum => TagKind::Enum,
                    _ => TagKind::Struct,
                };
                // GCC allows attributes between the tag keyword and the tag
                // name: `union __attribute__((availability(...))) u { … } m;`
                // (Security/cssmtype.h). C23 allows the standard spelling in
                // the same position: `struct [[gnu::packed]] S { … } v;`.
                // They annotate the tag declaration, not this member; the raw
                // text from here through the body is kept in
                // `anon_struct_body`, so the definition re-emits them in the
                // only position C accepts (`struct [[…]] S { … }`).
                let attrs_start = self.current.start;
                let tag_attrs = self.parse_attributes();
                let tag_std_attrs = self.parse_c23_attribute_specifiers();
                if self.current.kind == TokenKind::Identifier {
                    let name_start = attrs_start;
                    let tag_name = if tag == TagKind::Enum {
                        self.parse_qualified_name()?
                    } else {
                        let name = self.current_text().to_string();
                        self.advance();
                        name
                    };
                    t.prim = TypePrim::Named;
                    t.is_struct = true;
                    // `enum Mode` and `struct Mode` are distinct, incompatible C
                    // types, so codegen must echo back the keyword the source used.
                    t.tag = tag;
                    t.name = Some(tag_name);
                    // Inline definition in type position — `struct Tag { … }
                    // field;` (disktab.h's nested `struct partition`). The body
                    // is consumed here so parsing stays in sync; the raw text
                    // (tag name included) rides in `anon_struct_body` so codegen
                    // re-emits the definition at its use site.
                    if tag != TagKind::Enum && self.check(TokenKind::LBrace) {
                        if let Some((fields, type_rewrites)) =
                            self.parse_inline_struct_body(tag == TagKind::Union)
                        {
                            let body_end = self.previous.start + self.previous.length;
                            if body_end >= name_start && body_end <= self.source.len() {
                                t.anon_struct_body = Some(self.inline_struct_text(
                                    name_start,
                                    body_end,
                                    &type_rewrites,
                                ));
                                t.anon_struct_fields = fields;
                                t.anon_struct_attributes = tag_attrs;
                                t.anon_struct_std_attributes = tag_std_attrs;
                            }
                        }
                    }
                } else if tag != TagKind::Enum && self.check(TokenKind::LBrace) {
                    // Anonymous inline definition in type position:
                    // `struct { … } name` / `union { … } name` (C99 6.7.2.1) —
                    // the generated runtime emits this for its intern table.
                    // Consume the body (so parsing stays in sync) and keep the
                    // raw text so codegen can re-emit the layout verbatim.
                    let body_start = attrs_start;
                    if let Some((fields, type_rewrites)) =
                        self.parse_inline_struct_body(tag == TagKind::Union)
                    {
                        let body_end = self.previous.start + self.previous.length;
                        if body_end >= body_start && body_end <= self.source.len() {
                            t.prim = TypePrim::Named;
                            t.is_struct = true;
                            t.tag = tag;
                            t.name = None;
                            t.anon_struct_body =
                                Some(self.inline_struct_text(body_start, body_end, &type_rewrites));
                            t.anon_struct_fields = fields;
                            t.anon_struct_attributes = tag_attrs;
                            t.anon_struct_std_attributes = tag_std_attrs;
                        }
                    }
                }
                if tag == TagKind::Enum && self.check(TokenKind::LBrace) {
                    let saved = self.lexer.save_pos();
                    let next = self.lexer.next_token();
                    self.lexer.restore_pos(saved);
                    if next.kind == TokenKind::RBrace {
                        self.advance();
                        let closing = self.current.clone();
                        self.error_at(&closing, "use of empty enum");
                        self.advance();
                    }
                }
            } else if self.match_keyword(KeywordKind::Typeof)
                || self.match_keyword(KeywordKind::TypeofUnqual)
            {
                let start = self.previous.start;
                t.typeof_unqual = self.previous.keyword == KeywordKind::TypeofUnqual;
                self.consume(TokenKind::LParen, i18n::expected_typeof_open());
                if self.is_builtin_type_arg_start()
                    || self.check_keyword(KeywordKind::Atomic)
                    || self.check_keyword(KeywordKind::BitInt)
                {
                    t.typeof_type = self.parse_type_full().map(Box::new);
                } else {
                    t.typeof_expr = self.parse_expression().map(Box::new);
                }
                let end = self.current.start + self.current.length;
                self.consume(TokenKind::RParen, i18n::expected_typeof_close());
                t.prim = TypePrim::Named;
                t.name = Some(self.source[start..end].to_owned());
            } else if self.current.kind == TokenKind::Identifier {
                let tname = self.current_text().to_string();
                if self.is_type_param(&tname) {
                    self.advance();
                    t.prim = TypePrim::Param;
                    t.name = Some(tname);
                } else {
                    t.prim = TypePrim::Named;
                    t.name = self.parse_qualified_name();
                    t.resolve_object_reference = !self.pure_c;
                    if t.name.is_none() {
                        return None;
                    }
                }
            } else {
                return None;
            }
        }

        // C99 `_Complex` (§6.2.5p13): `float _Complex x`, `double _Complex y`,
        // `float _Complex`. Sits after the base type specifier, so it is
        // consumed here — outside the base-type branch above (prim is already
        // Float/Double by then). Pure passthrough flag; codegen echoes it.
        if self.match_keyword(KeywordKind::Complex) {
            t.is_complex = true;
        }

        Some(t)
    }

    fn parse_type_full(&mut self) -> Option<CstType> {
        // `_Alignas` is a declaration specifier, so it may lead the type
        // (`_Alignas(16) int g`). It never qualifies the type itself; it is
        // parked for the enclosing declaration/field, and rejected outright
        // inside a parameter list.
        while self.check_keyword(KeywordKind::Alignas) {
            self.parse_alignas_specifier();
        }
        let mut t = if self.check_keyword(KeywordKind::Atomic) && self.next_is_lparen() {
            self.advance();
            self.consume(TokenKind::LParen, i18n::expected_atomic_open());
            let inner = self.parse_type_full()?;
            self.consume(TokenKind::RParen, i18n::expected_atomic_close());
            let mut atomic = CstType::new(inner.prim);
            atomic.is_atomic_type = true;
            atomic.name = inner.name.clone();
            atomic.is_struct = inner.is_struct;
            atomic.tag = inner.tag;
            atomic.subtype = Some(Box::new(inner));
            atomic
        } else {
            // `_Atomic` not followed by `(` is the qualifier spelling
            // (`_Atomic int` / `int _Atomic`), which `parse_type_name`
            // consumes in its qualifier loop.
            self.parse_type_name()?
        };

        // Protocol qualifiers or generic type args: <...>
        if matches!(
            t.prim,
            TypePrim::Id | TypePrim::Named | TypePrim::Class | TypePrim::Instancetype
        ) {
            if self.match_token(TokenKind::Less) {
                let mut is_protocol = false;
                if self.current.kind == TokenKind::Identifier {
                    let mut is_generic = false;
                    if t.prim == TypePrim::Id {
                        is_generic = false; // id<P> always protocols
                    } else if let Some(ref name) = t.name {
                        // Check both the fully qualified name and the simple name
                        // (e.g. "System::IO::Buffer" should match registered "Buffer")
                        is_generic = self.is_generic_class(name)
                            || name
                                .rsplit("::")
                                .next()
                                .map_or(false, |s| self.is_generic_class(s));
                    }
                    if !is_generic {
                        // Protocols path: <Proto1, Proto2> and intersection
                        // <P & Q> — `&` separates protocols that must ALL be
                        // conformed to, landing in the same flat list
                        // (conjunction semantics; checker requires every one).
                        //
                        // Speculative, so it MUST rewind on failure: the
                        // generic-args path below re-reads the same tokens.
                        // `NPArray<NPString *> *a` is not a protocol list (the
                        // `*` fails the `>` lookahead); without a rewind the
                        // args path would start at `*`, produce no args, and
                        // silently erase `<NPString *>`.
                        let saved_lex = self.lexer.save_pos();
                        let saved_tok = self.current.clone();
                        let mut protocols = Vec::new();
                        let mut protocol_ok = true;
                        loop {
                            if self.current.kind != TokenKind::Identifier {
                                protocol_ok = false;
                                break;
                            }
                            protocols.push(self.current_text().to_string());
                            self.advance();
                            if !(self.match_token(TokenKind::Comma)
                                || self.match_token(TokenKind::Ampersand))
                            {
                                break;
                            }
                        }
                        if protocol_ok && self.current.kind == TokenKind::Greater {
                            self.advance();
                            if t.prim == TypePrim::Id
                                || t.prim == TypePrim::Named
                                || t.prim == TypePrim::Class
                                || t.prim == TypePrim::Instancetype
                            {
                                t.protocols = protocols;
                                is_protocol = true;
                            }
                        } else {
                            self.lexer.restore_pos(saved_lex);
                            self.current = saved_tok;
                        }
                    }
                }
                if !is_protocol {
                    let mut type_args = Vec::new();
                    loop {
                        if let Some(arg) = self.parse_type_full() {
                            type_args.push(arg);
                        } else {
                            while self.current.kind != TokenKind::Eof
                                && self.current.kind != TokenKind::Comma
                                && self.current.kind != TokenKind::Greater
                            {
                                self.advance();
                            }
                            if self.current.kind == TokenKind::Eof {
                                break;
                            }
                        }
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                    if self.current.kind == TokenKind::Greater {
                        self.advance();
                    } else {
                        self.error(i18n::expected_token("'>'"));
                        while self.current.kind != TokenKind::Eof
                            && self.current.kind != TokenKind::Greater
                        {
                            self.advance();
                        }
                        if self.current.kind == TokenKind::Greater {
                            self.advance();
                        }
                    }
                    t.type_args = type_args;
                }
            }
        }

        self.parse_type_declarator_tail(t)
    }

    /// Continue from an already parsed type specifier, preserving its identity.
    fn parse_type_declarator_tail(&mut self, mut t: CstType) -> Option<CstType> {
        // C17 6.7.2: a qualifier BETWEEN the base type and the declarator
        // stars (`int const *p`, `int const w`) qualifies the BASE type —
        // it never names a variable. `const`/`volatile` are contextual
        // keywords (with supported identifier uses), so they
        // must be consumed HERE, before the star loop misreads them as the
        // declarator name and the whole declaration fell out.
        while {
            let mut ate = false;
            if self.match_keyword(KeywordKind::Const) {
                t.is_const = true;
                ate = true;
            }
            if self.match_keyword(KeywordKind::Volatile) {
                t.is_volatile = true;
                ate = true;
            }
            if self.match_keyword(KeywordKind::Restrict) {
                t.is_restrict = true;
                ate = true;
            }
            if self.match_keyword(KeywordKind::Atomic) {
                t.is_atomic = true;
                ate = true;
            }
            // ISO C 6.7.1: a storage-class specifier may follow the base type
            // (`int register *p`, `int f(int register x)`). Only consume it
            // where a parameter or an object/function declaration is being
            // parsed; in a type-name/field/cast position Clang rejects it and
            // those callers diagnose it.
            if (self.in_param_ctx > 0 || self.allow_register_spec)
                && self.match_keyword(KeywordKind::Register)
            {
                self.note_register_storage("register");
                ate = true;
            }
            // C11 6.7.5: declaration specifiers may follow the base type —
            // `int _Alignas(16) g` / `int _Alignas(16) *p`. Consumed here so
            // the star loop and the declarator name are not derailed.
            if self.check_keyword(KeywordKind::Alignas) {
                self.parse_alignas_specifier();
                ate = true;
            }
            ate
        } {}

        // A prefix annotation (`nullable NPString *s`) parsed onto the base by
        // the qualifier loop is lifted off here and re-applied after the star
        // loop. Leaving it on the base would mark the INNER pointer level.
        let prefix_nulls = t.nulls;
        let prefix_position = t.nullability_prefix_position.take();
        t.nulls = Nullability::Unspecified;
        if self.annotating && t.resolve_object_reference {
            if let Some(n) = self.nullability_prefix() {
                if self.current_text().starts_with('_') {
                    self.advance();
                    t.nulls = n;
                }
            }
        }
        let mut star_count = 0usize;

        // Pointer *
        while self.match_token(TokenKind::Star) {
            star_count += 1;
            let mut ptr = CstType::new(t.prim);
            ptr.is_pointer = true;
            ptr.name = t.name.clone();
            ptr.is_struct = t.is_struct;
            ptr.protocols = t.protocols.clone();
            ptr.type_args = t.type_args.clone();
            ptr.subtype = Some(Box::new(t));
            t = ptr;
            // Postfix annotation directly after this star annotates THIS level:
            // `NPError * _Nullable *` marks the middle pointer, while `NPError *
            // * _Nullable` and the plain one-star `NPString * _Nonnull` mark the
            // outermost (the last star has just been wrapped). That is C's
            // declarator reading order. The check must live INSIDE the loop —
            // after it, the interleaved `* _Nullable *` form would leave the
            // second star unconsumed. The `_`-spelled words are clang reserved
            // words so the ambiguity guard always accepts them here; a bare
            // `nullable` before a declarator name is rejected by the same guard.
            if self.annotating {
                if let Some(n) = self.nullability_prefix() {
                    self.advance();
                    t.nulls = n;
                }
            }
            // C17 6.7 declarator-position qualifiers: `int *const cp` — a
            // `const` (or `volatile`) right after a star qualifies THAT
            // pointer level, not a variable named `const`. Without this
            // consume the contextual-keyword name rule read the qualifier as
            // the declarator name and the whole declaration fell out (the
            // variable ended up undeclared and the C emission lost it).
            while {
                let mut ate = false;
                if self.match_keyword(KeywordKind::Const) {
                    t.is_const = true;
                    ate = true;
                }
                if self.match_keyword(KeywordKind::Volatile) {
                    t.is_volatile = true;
                    ate = true;
                }
                if self.match_keyword(KeywordKind::Restrict) {
                    t.is_restrict = true;
                    ate = true;
                }
                if self.match_keyword(KeywordKind::Atomic) {
                    t.is_atomic = true;
                    ate = true;
                }
                ate
            } {}
            if self.check_keyword(KeywordKind::Alignas) {
                self.error_at(
                    &self.current.clone(),
                    "expected identifier or '(' after pointer declarator; '_Alignas' is only permitted among declaration specifiers",
                );
                self.parse_alignas_specifier();
            }
        }

        // A prefix annotation with a SINGLE star lands on that (outermost)
        // pointer. With multiple stars clang REJECTS the form outright —
        // verified: `void g(_Nonnull Widget * * out)` → "nullability specifier
        // '_Nonnull' cannot be applied to non-pointer type 'Widget'" — because
        // it refuses to guess which level was meant. Match that, and point at
        // the postfix spelling that annotates a chosen level.
        if prefix_nulls != Nullability::Unspecified {
            if star_count > 1 {
                let tn = t.name.clone().unwrap_or_else(|| "id".into());
                self.error(&format!(
                    "nullability specifier cannot be applied to non-pointer type '{}' — for a multi-level pointer, annotate the level you mean with the postfix spelling (NPError * _Nullable *)",
                    tn));
            } else {
                if star_count == 1
                    && t.subtype
                        .as_ref()
                        .is_some_and(|base| base.resolve_object_reference)
                {
                    t.nullability_prefix_position = prefix_position;
                }
                if t.nulls == Nullability::Unspecified {
                    t.nulls = prefix_nulls;
                }
            }
        }

        // Block type: T (^)(params) or T (^name)(params)
        let group_lex = self.lexer.save_pos();
        let group_tok = self.current.clone();
        if self.match_token(TokenKind::LParen) {
            if self.star_opens_nested_declarator() {
                // `void (*(*xDlSym)(args))(void)` — a declarator nested inside
                // this group. The specialized shapes below cover `(*name)` and
                // `(*name(own_params))`; a second group (Apple's sqlite3.h vfs
                // layout) needs the general declarator grammar.
                self.lexer.restore_pos(group_lex);
                self.current = group_tok;
                t = self.parse_grouped_declarator(t)?;
            } else if self.match_token(TokenKind::Caret) {
                let mut bt = CstType::new(t.prim);
                bt.is_block = true;
                bt.nulls = t.nulls; // same carry-up as the pointer case above
                bt.subtype = Some(Box::new(t));
                // `T (^ *name)(params)` — pointer to block: clang accepts the
                // `*` between the caret paren and the optional name. Without
                // this the `*` was left unconsumed, which both lost the
                // pointer level and deadlocked the ivar loop (failed consume
                // → zero-progress, probe-verified).
                while self.match_token(TokenKind::Star) {
                    bt.is_pointer = true;
                }
                // is_name_token, not a bare Identifier: generated-C vtable
                // members are named `copy`/`retain` — contextual keywords that
                // degrade to identifiers in every name position.
                if self.is_name_token() {
                    bt.block_name = Some(self.current_text().to_string());
                    self.advance();
                }
                self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                if self.match_token(TokenKind::LParen) {
                    let mut params: Vec<CstType> = Vec::new();
                    self.in_param_array_ctx += 1;
                    self.in_param_ctx += 1;
                    while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                        if let Some(mut ptype) = self.parse_type_annotated() {
                            let has_name = self.is_name_token();
                            if has_name {
                                self.advance();
                            }
                            if self.check(TokenKind::LBracket) {
                                ptype = self.parse_proto_array_suffixes(ptype);
                            }
                            let bare_void =
                                ptype.prim == TypePrim::Void && !ptype.is_pointer && !has_name;
                            if !bare_void {
                                params.push(ptype);
                            }
                        } else {
                            self.advance();
                        }
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.in_param_array_ctx -= 1;
                    self.in_param_ctx -= 1;
                    // Link params via next
                    let mut head = None;
                    let mut tail: &mut Option<Box<CstType>> = &mut head;
                    for p in params {
                        let boxed = Box::new(p);
                        tail = &mut tail.insert(boxed).next;
                    }
                    bt.block_params = head;
                    self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                }
                t = bt;
            } else if self.match_token(TokenKind::Star) {
                // Function pointer: T (*)(params) or T (*name)(params)
                let mut ft = CstType::new(t.prim);
                ft.is_fn_ptr = true;
                ft.is_pointer = true;
                ft.subtype = Some(Box::new(t));
                // `bool (* const field_check)(…)`: the pointer itself may be
                // qualified between the `*` and the name (Apple's form.h
                // declares callbacks this way), and `int (*restrict fp)(void)`
                // is clang-parsed then rejected ("pointer to function type …
                // may not be 'restrict' qualified"). Record every qualifier so
                // the checker reports that instead of a bare parse failure.
                let mut first_qual = None;
                let (qc, qv, qr, qa) = self.parse_array_qualifier_run(&mut first_qual);
                ft.is_const |= qc;
                ft.is_volatile |= qv;
                ft.is_restrict |= qr;
                ft.is_atomic |= qa;
                // is_name_token: `NPObject * (*copy)(NPObject *, SEL);` — the
                // vtable's fn-ptr members named after contextual keywords.
                // Set when this declarator is `T (*name(outer))(inner)` — a
                // function RETURNING a function pointer. The function's own
                // parameter list sits between the name and the `)`, which used
                // to kill the whole declarator with a bare "expected ')'".
                let mut returned_fnptr: Option<CstType> = None;
                if self.is_name_token() {
                    ft.block_name = Some(self.current_text().to_string());
                    self.advance();
                    // Function pointer ARRAY: T (*name[N])(params) — a
                    // declarator with an array suffix between the `)` and the
                    // parameter list (e.g. `int (*row[4])(int)`).
                    if self.match_token(TokenKind::LBracket) {
                        ft.is_array = true;
                        if self.check(TokenKind::RBracket) {
                            ft.array_size = 0;
                        } else if let Some(num) = self.current_text().parse::<i32>().ok() {
                            ft.array_size = num;
                            self.advance();
                        } else {
                            ft.array_size_name = Some(self.current_text().to_string());
                            self.advance();
                        }
                        self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                    }
                    // `T (*name(outer))(inner)`: the function's OWN params.
                    if self.check(TokenKind::LParen) {
                        self.advance();
                        let mut outer: Vec<CstType> = Vec::new();
                        self.in_param_array_ctx += 1;
                        self.in_param_ctx += 1;
                        while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                            if let Some(mut ptype) = self.parse_type_full() {
                                // The parameter's NAME rides on its type node:
                                // the declaration path re-shapes this declarator
                                // into a function declaration and reads it back
                                // (the type model has no other slot for a
                                // parameter list). Only this shape writes it.
                                if self.is_name_token() {
                                    ptype.name = Some(self.current_text().to_string());
                                    self.advance();
                                }
                                if self.check(TokenKind::LBracket) {
                                    ptype = self.parse_proto_array_suffixes(ptype);
                                }
                                outer.push(ptype);
                            } else {
                                self.advance();
                            }
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                        self.in_param_array_ctx -= 1;
                        self.in_param_ctx -= 1;
                        self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                        let mut head = None;
                        let mut tail: &mut Option<Box<CstType>> = &mut head;
                        for p in outer {
                            let boxed = Box::new(p);
                            tail = &mut tail.insert(boxed).next;
                        }
                        // The RETURNED type is a pointer-to-function; `name`
                        // itself is a plain function, so the outer node keeps
                        // `is_pointer` clear and the nested node carries it.
                        let mut ret_ptr = CstType::new(ft.prim);
                        ret_ptr.is_fn_ptr = true;
                        ret_ptr.is_pointer = true;
                        ret_ptr.subtype = ft.subtype.take();
                        ft.is_pointer = false;
                        ft.block_params = head; // the function's OWN params
                        returned_fnptr = Some(ret_ptr);
                    }
                }
                self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                if self.match_token(TokenKind::LParen) {
                    let mut params: Vec<CstType> = Vec::new();
                    self.in_param_array_ctx += 1;
                    self.in_param_ctx += 1;
                    while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                        // `int (*fp)(int, ...)` — the trailing ellipsis belongs
                        // to the TYPE: record it so the emitted cast stays
                        // signature-exact (AGENTS.md iron law 6).
                        if self.check(TokenKind::Ellipsis) {
                            ft.is_variadic = true;
                            self.advance();
                            break;
                        }
                        if let Some(mut ptype) = self.parse_type_full() {
                            // Optional parameter name. `self` is keyword-ized by
                            // the lexer, so a parameter named `self` used to be
                            // left unconsumed here, breaking the rest of the
                            // parameter list (and producing a misleading error).
                            // is_name_token covers it plus the other keywords
                            // that degrade to identifiers in name positions.
                            if self.is_name_token() {
                                self.advance();
                            }
                            if self.check(TokenKind::LBracket) {
                                ptype = self.parse_proto_array_suffixes(ptype);
                            }
                            params.push(ptype);
                        } else {
                            self.advance();
                        }
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.in_param_array_ctx -= 1;
                    self.in_param_ctx -= 1;
                    let mut head = None;
                    let mut tail: &mut Option<Box<CstType>> = &mut head;
                    for p in params {
                        let boxed = Box::new(p);
                        tail = &mut tail.insert(boxed).next;
                    }
                    match returned_fnptr.take() {
                        // `T (*name(outer))(inner)` — this list belongs to the
                        // RETURNED pointer-to-function, not to `name` itself
                        // (`name`'s own list is already in `ft.block_params`).
                        Some(mut rp) => {
                            rp.block_params = head;
                            rp.is_variadic = ft.is_variadic;
                            ft.is_variadic = false;
                            ft.subtype = Some(Box::new(rp));
                        }
                        None => ft.block_params = head,
                    }
                    self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                    ft.attributes.extend(self.parse_attributes());
                } else if let Some(rp) = returned_fnptr {
                    // `T (*name(outer))` with no inner list — the returned
                    // pointer-to-function has an unspecified parameter list.
                    ft.subtype = Some(Box::new(rp));
                } else if self.check(TokenKind::LBracket) {
                    // `T (*name)[N]` — POINTER TO ARRAY, not a function pointer.
                    // The array suffix sits OUTSIDE the declarator parens
                    // (`int (*row)[4]` is a pointer to `int[4]`), while
                    // `int (*row[4])(int)` — suffix INSIDE — is an array of
                    // function pointers and was handled above. Reading this shape
                    // as a fn-ptr left the base under an array node whose subtype
                    // carried the name, so the parameter's identity was lost and
                    // the checker reported "use of undeclared identifier 'row'"
                    // for every use in the body (probe: probes/stress_tuzoc).
                    let start = self.current.start;
                    let mut suffixes = Vec::new();
                    while self.check(TokenKind::LBracket) && !self.at_c23_attribute_specifier() {
                        if self.in_param_array_ctx > 0 {
                            let suffix = self.parse_param_array_suffix();
                            if let Some(tok) =
                                suffix.qual_tok.as_ref().or(suffix.static_tok.as_ref())
                            {
                                self.error_at(tok, "array qualifiers and 'static' require an outermost array parameter");
                            }
                            suffixes.push(suffix);
                        } else {
                            self.advance();
                            let (size, size_name, bound) = self.parse_array_bound();
                            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                            suffixes.push(ParamArraySuffix {
                                size,
                                size_name,
                                bound: bound.map(Box::new),
                                ..Default::default()
                            });
                        }
                    }
                    if self.in_param_array_ctx > 0 {
                        ft.param_array_suffix = self
                            .param_array_fragments(start, &suffixes)
                            .map(|parts| (true, parts));
                    }
                    let arr =
                        Self::build_param_array_chain(ft.subtype.as_deref().unwrap(), &suffixes);
                    ft.is_fn_ptr = false;
                    ft.is_array = false;
                    ft.subtype = Some(Box::new(arr));
                }
                t = ft;
            } else {
                // Grouped declarator first: `int (Name)(params)` /
                // `int (Name)[N]` puts the declarator NAME inside the parens
                // (usbuf.h's `typedef int (sbuf_drain_func)(…)`). Peek for a
                // lone identifier followed by `)` and a suffix.
                let mut grouped = false;
                if self.current.kind == TokenKind::Identifier {
                    let name_lex = self.lexer.save_pos();
                    let name_tok = self.current.clone();
                    self.advance();
                    if self.check(TokenKind::RParen) {
                        self.advance();
                        grouped = self.check(TokenKind::LParen) || self.check(TokenKind::LBracket);
                    }
                    self.lexer.restore_pos(name_lex);
                    self.current = name_tok;
                }
                if grouped && self.in_param_ctx == 0 {
                    // Declaration position: the declarator list owns the
                    // parens, so hand them back untouched.
                    self.lexer.restore_pos(group_lex);
                    self.current = group_tok;
                } else {
                    if grouped {
                        // Parameter position (`void f(void (cb)(int))`): the
                        // name is not part of the TYPE, so drop it and read the
                        // parameter list that follows.
                        self.advance(); // name
                        self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                    }
                    // Clang's direct-abstract-declarator accepts `(params)` after a
                    // type specifier as a plain function type, e.g. `int (void)`.
                    // Keep it distinct from `int (*)(void)`: the latter is a
                    // pointer-to-function and has a different C type.
                    let mut ft = CstType::new(t.prim);
                    ft.is_function_type = true;
                    ft.subtype = Some(Box::new(t));
                    self.parse_function_type_params(&mut ft);
                    t = ft;
                }
            }
        }

        // C99 6.7.2.1 array suffix in type position: `T[]`, `T[3]`, `T *[]`.
        // The generated-C protocol metadata emits compound literals of array
        // type — `(NPProtocolMethod[]){…}` and `(struct NPProtocol *[]){…}` —
        // where the suffix sits AFTER the base type / pointer stars, so it is
        // consumed here. Declarator-level arrays (`name[size]`) are handled by
        // the declaration paths, which see a NAME (not `[`) after the type, so
        // this never over-consumes a declaration.
        if self.check(TokenKind::LBracket) {
            if self.in_param_array_ctx > 0 {
                // Abstract array parameter (`void f(int [restrict]);`): the
                // bracket qualifier list is legal here and qualifies the
                // decayed pointer.
                t = self.parse_proto_array_suffixes(t);
            } else {
                while self.match_token(TokenKind::LBracket) {
                    let (size, size_name, bound) = self.parse_array_bound();
                    let mut arr = CstType::new(TypePrim::Named);
                    arr.subtype = Some(Box::new(t));
                    arr.is_array = true;
                    arr.array_size = size;
                    arr.array_size_name = size_name;
                    arr.array_bound = bound.map(Box::new);
                    self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                    t = arr;
                }
            }
        }

        Some(t)
    }

    /// Peek: does the stream sit at `* [qualifiers] (`? That is the opening of
    /// a declarator nested inside a parenthesized one — `void (*(*fp)(a))(b)`
    /// (Apple's sqlite3.h vfs layout). Consumes nothing.
    fn star_opens_nested_declarator(&mut self) -> bool {
        if !self.check(TokenKind::Star) {
            return false;
        }
        let save_lex = self.lexer.save_pos();
        let save_tok = self.current.clone();
        let mut stars = 0;
        while self.match_token(TokenKind::Star) {
            stars += 1;
            let mut first = None;
            let _ = self.parse_array_qualifier_run(&mut first);
        }
        // `(*(...))` — a nested declarator under the pointer. Two or more `*`
        // before a name is also only a declarator (`void (**pxFunc)(…)`,
        // sqlite3.h's vfs xFindFunction): a parameter list can never start
        // with `*`, and the specialized single-star fn-ptr branch can express
        // exactly one pointer level.
        let nested = self.check(TokenKind::LParen) || (stars >= 2 && self.is_name_token());
        self.lexer.restore_pos(save_lex);
        self.current = save_tok;
        nested
    }

    /// Parse a parenthesized declarator — the current token is `(` — and the
    /// suffixes that follow it, against `base`.
    ///
    /// C's declarator grammar nests recursively (`declarator: ( declarator )`),
    /// and a suffix after the `)` binds to the BASE first: `void (*fp)(int)`
    /// declares a pointer (because `(int)` applies to `void` before `*fp`
    /// does), not a function. Two passes express that directly — the first
    /// locates the end and builds the suffix-wrapped base, the second
    /// re-parses the inner declarator against it.
    fn parse_grouped_declarator(&mut self, base: CstType) -> Option<CstType> {
        debug_assert!(self.check(TokenKind::LParen));
        let open_lex = self.lexer.save_pos();
        let open_tok = self.current.clone();
        self.advance(); // '('
        self.parse_declarator_chain(CstType::new(TypePrim::Int), false)?;
        if !self.match_token(TokenKind::RParen) {
            self.error(i18n::expected_token("')'"));
            return None;
        }
        let suffixed = self.parse_declarator_suffixes(base)?;
        let end_lex = self.lexer.save_pos();
        let end_tok = self.current.clone();
        self.lexer.restore_pos(open_lex);
        self.current = open_tok;
        self.advance(); // '('
        let ty = self.parse_declarator_chain(suffixed, true)?;
        if !self.match_token(TokenKind::RParen) {
            self.error(i18n::expected_token("')'"));
            return None;
        }
        self.lexer.restore_pos(end_lex);
        self.current = end_tok;
        Some(ty)
    }

    /// One declarator level: stars (with qualifiers), then a name or a nested
    /// `( declarator )`, then suffixes. With `real == false` this is the
    /// locating pass — names and the built types are discarded.
    fn parse_declarator_chain(&mut self, mut base: CstType, real: bool) -> Option<CstType> {
        let mut name: Option<String> = None;
        while self.match_token(TokenKind::Star) {
            // Locating pass: consume, build nothing.
            if real && base.is_function_type {
                // Pointer to a function TYPE is a function pointer: fold the
                // pair into the single `is_fn_ptr` shape codegen/checker use.
                let mut fp = CstType::new(base.prim);
                fp.is_fn_ptr = true;
                fp.is_pointer = true;
                fp.block_params = base.block_params.take();
                fp.is_variadic = base.is_variadic;
                fp.name = base.name.clone();
                fp.is_struct = base.is_struct;
                fp.tag = base.tag;
                fp.subtype = base.subtype.take();
                base = fp;
            } else if real {
                let mut ptr = CstType::new(base.prim);
                ptr.is_pointer = true;
                ptr.name = base.name.clone();
                ptr.is_struct = base.is_struct;
                ptr.tag = base.tag;
                ptr.subtype = Some(Box::new(base));
                base = ptr;
            }
            let mut first = None;
            let (c, v, r, a) = self.parse_array_qualifier_run(&mut first);
            base.is_const |= c;
            base.is_volatile |= v;
            base.is_restrict |= r;
            base.is_atomic |= a;
        }
        if self.check(TokenKind::LParen) {
            base = self.parse_grouped_declarator(base)?;
        } else if self.is_name_token() {
            let n = self.current_text().to_string();
            self.advance();
            name = Some(n);
        }
        base = self.parse_declarator_suffixes(base)?;
        if let (Some(n), true) = (name, real) {
            // The name belongs on the declarator's outermost node; the
            // declaration paths read it back from `block_name`.
            if base.is_pointer || base.is_fn_ptr || base.is_function_type {
                base.block_name = Some(n);
            } else {
                base.name = Some(n);
            }
        }
        Some(base)
    }

    /// Function and array suffixes of a declarator (`(params)`, `[N]`), each
    /// wrapping `base` in the type that binds to it.
    fn parse_declarator_suffixes(&mut self, mut base: CstType) -> Option<CstType> {
        loop {
            if self.match_token(TokenKind::LParen) {
                let mut ft = CstType::new(base.prim);
                ft.is_function_type = true;
                ft.subtype = Some(Box::new(base));
                // The list is already open; the helper consumes the `)`.
                self.parse_function_type_params(&mut ft);
                base = ft;
            } else if self.match_token(TokenKind::LBracket) {
                let mut arr = CstType::new(TypePrim::Named);
                arr.is_array = true;
                if self.current.kind == TokenKind::Integer {
                    arr.array_size = self.current_text().parse().unwrap_or(0);
                    self.advance();
                } else if self.current.kind == TokenKind::Identifier {
                    arr.array_size_name = Some(self.current_text().to_string());
                    self.advance();
                }
                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                arr.subtype = Some(Box::new(base));
                base = arr;
            } else {
                break;
            }
        }
        Some(base)
    }

    // ─── Qualified name parsing ──────────────────────────────────────────

    fn parse_qualified_name(&mut self) -> Option<String> {
        if self.current.kind != TokenKind::Identifier && self.current.kind != TokenKind::Keyword {
            return None;
        }
        let mut name = String::new();
        if self.match_name() {
            name.push_str(self.previous_text());
        } else {
            return None;
        }
        while self.match_token(TokenKind::ColonColon) {
            name.push_str("::");
            if self.match_name() {
                name.push_str(self.previous_text());
            } else {
                break;
            }
        }
        Some(name)
    }

    // Render a CstType back into a fully-qualified source-level type string,
    // including protocol qualifiers (`id<P>`) and generic type arguments
    // (`Name<T*>`). Used by `@using Alias = FQN` so aliases can target
    // protocol-qualified ids and generic instantiations.
    fn type_to_fqn(t: &CstType) -> String {
        let mut s = String::new();
        match t.prim {
            TypePrim::Void => s.push_str("void"),
            TypePrim::Char if t.is_signed_char => s.push_str("signed char"),
            TypePrim::Char if t.is_unsigned => s.push_str("unsigned char"),
            TypePrim::Char => s.push_str("char"),
            TypePrim::Short => s.push_str("short"),
            TypePrim::Int => s.push_str("int"),
            TypePrim::Long => s.push_str("long"),
            TypePrim::LongLong => s.push_str("long long"),
            TypePrim::Float => s.push_str("float"),
            TypePrim::Double => s.push_str("double"),
            TypePrim::Bool => s.push_str("_Bool"),
            TypePrim::Signed => s.push_str("signed"),
            TypePrim::Unsigned => s.push_str("unsigned"),
            TypePrim::Id => s.push_str("id"),
            TypePrim::Class => s.push_str("Class"),
            TypePrim::Sel => s.push_str("SEL"),
            TypePrim::Instancetype => s.push_str("instancetype"),
            TypePrim::Named | TypePrim::Param => {
                if let Some(ref n) = t.name {
                    s.push_str(n);
                }
            }
        }
        if !t.protocols.is_empty() {
            s.push('<');
            for (i, p) in t.protocols.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(p);
            }
            s.push('>');
        }
        if !t.type_args.is_empty() {
            s.push('<');
            for (i, a) in t.type_args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&Self::type_to_fqn(a));
            }
            s.push('>');
        }
        if t.is_pointer {
            s.push('*');
        }
        s
    }

    fn parse_qualified_name_from(&mut self, receiver: &CstExpr) -> Option<String> {
        let mut name = String::new();
        if let CstExprData::Ident(ref ident) = receiver.data {
            name.push_str(ident);
        } else {
            return None;
        }
        while self.match_token(TokenKind::ColonColon) {
            name.push_str("::");
            if self.match_name() {
                name.push_str(self.previous_text());
            } else {
                break;
            }
        }
        Some(name)
    }

    // ─── Expression parsing ──────────────────────────────────────────────

    /// Desugar a boxing literal (`@123`, `@YES`, `@'c'`) into a normal
    /// `[NPNumber <selector> <arg>]` class-method send, so the whole
    /// downstream chain (binder resolution, checker, vtable dispatch) is the
    /// same one a hand-written message send goes through.
    fn mk_npnumber_send(&self, selector: &str, arg: CstExpr, line: usize, col: usize) -> CstExpr {
        CstExpr {
            kind: CstExprKind::MessageSend,
            expr_type: None,
            line,
            col,
            end_line: line,
            end_col: col,
            data: CstExprData::Message {
                receiver: Box::new(CstExpr {
                    kind: CstExprKind::Ident,
                    expr_type: None,
                    line,
                    col,
                    end_line: line,
                    end_col: col,
                    data: CstExprData::Ident("NPNumber".into()),
                }),
                selector: selector.to_string(),
                args: vec![arg],
            },
        }
    }
    /// Parse an integer literal token's text with C's radix rules: `0x`/`0X`
    /// hex, leading-`0` octal, decimal otherwise. Shared by primary-expression
    /// parsing and enum values — the enum path used to call `str::parse`,
    /// which rejects every `0x` literal, and its `unwrap_or` fallback then
    /// silently substituted the auto-increment value.
    fn parse_int_literal_text(text: &str) -> i64 {
        // C23 digit separators (`1'000`) never change the value.
        let clean: String = text.chars().filter(|c| *c != '\'').collect();
        if clean.len() > 2 && (clean.starts_with("0b") || clean.starts_with("0B")) {
            i64::from_str_radix(&clean[2..], 2)
                .unwrap_or_else(|_| u64::from_str_radix(&clean[2..], 2).unwrap_or(0) as i64)
        } else if clean.len() > 2 && (clean.starts_with("0x") || clean.starts_with("0X")) {
            i64::from_str_radix(&clean[2..], 16)
                .unwrap_or_else(|_| u64::from_str_radix(&clean[2..], 16).unwrap_or(0) as i64)
        } else if clean.len() > 1
            && clean.starts_with('0')
            && clean[1..].bytes().all(|c| (b'0'..=b'7').contains(&c))
        {
            i64::from_str_radix(&clean[1..], 8).unwrap_or(0)
        } else {
            clean
                .parse::<i64>()
                .unwrap_or_else(|_| clean.parse::<u64>().unwrap_or(0) as i64)
        }
    }

    /// Fold an enumerator's constant expression to an integer.
    ///
    /// C requires enumerator values to be integer constant expressions. Three
    /// outcomes matter:
    /// - `Value` — a known integer.
    /// - `Opaque` — a legal integer constant expression whose value needs type
    ///   layout this parser does not compute (`sizeof(struct S)`, or a
    ///   reference to an earlier opaque enumerator). The expression itself is
    ///   kept so codegen re-emits it; it is never reported.
    /// - `NotConstant` — not a constant expression at all; the caller reports
    ///   it (silently substituting the auto-increment value is how
    ///   `enum { A = 1, B = 0x10, C }` used to compile to `A=1, B=2, C=3`).
    ///
    /// Covered: integer/char/bool literals, earlier enumerators of the *same*
    /// enum (via `seen`), unary `+ - ~ !`, the binary arithmetic / shift /
    /// relational / equality / bitwise / logical operators, the conditional
    /// operator, casts/parentheses over any of those, and `sizeof`/`_Alignof`
    /// (opaque). Anything else — an identifier from outside this enum, a
    /// string — is `NotConstant`.
    fn lookup_enum_constant(
        &self,
        name: &str,
        seen: &std::collections::HashMap<String, Option<i64>>,
    ) -> Option<Option<i64>> {
        for locals in self.local_enum_consts.iter().rev() {
            if let Some(value) = locals.get(name) {
                return Some(*value);
            }
        }
        let mut scope = self.enum_namespace.as_str();
        while !scope.is_empty() {
            if let Some(value) = seen.get(&format!("{scope}::{name}")) {
                return Some(*value);
            }
            scope = scope.rsplit_once("::").map_or("", |(parent, _)| parent);
        }
        seen.get(name).copied()
    }

    fn fold_enum_const(
        &self,
        e: &CstExpr,
        seen: &std::collections::HashMap<String, Option<i64>>,
    ) -> Folded {
        match &e.data {
            CstExprData::Integer(v) => Folded::Value(*v),
            CstExprData::Char(c) => Folded::Value(*c as i64),
            CstExprData::Bool(b) => Folded::Value(if *b { 1 } else { 0 }),
            // `None` marks an enumerator that was opaque when it was defined.
            CstExprData::Ident(name) => match self.lookup_enum_constant(name, seen) {
                Some(Some(v)) => Folded::Value(v),
                Some(None) => Folded::Opaque,
                None if self.c23
                    && self.tuir_constexpr_enums
                    && self.constexpr_consts.contains_key(name) =>
                {
                    Folded::Opaque
                }
                None => Folded::NotConstant,
            },
            CstExprData::Paren(inner) => self.fold_enum_const(inner, seen),
            CstExprData::Cast { expr, .. } => self.fold_enum_const(expr, seen),
            // Both are integer constant expressions, but their values depend on
            // type layout (sizeof(struct S) in CoreServices/hfs headers).
            CstExprData::Sizeof { .. } | CstExprData::Alignof(_) => Folded::Opaque,
            CstExprData::Unary {
                op,
                operand,
                is_postfix,
            } => {
                if *is_postfix {
                    return Folded::NotConstant; // `x++` is not a constant expression
                }
                let v = match self.fold_enum_const(operand, seen) {
                    Folded::Value(v) => v,
                    Folded::Opaque => return Folded::Opaque,
                    Folded::NotConstant => return Folded::NotConstant,
                };
                match *op {
                    5 => Folded::Value(v.wrapping_neg()),           // -
                    6 => Folded::Value(v),                          // +
                    7 => Folded::Value(!v),                         // ~
                    8 => Folded::Value(if v == 0 { 1 } else { 0 }), // !
                    _ => Folded::NotConstant,                       // ++/--/*/& are not constant
                }
            }
            CstExprData::Binary { op, left, right } => {
                let l = self.fold_enum_const(left, seen);
                let r = self.fold_enum_const(right, seen);
                if l == Folded::NotConstant || r == Folded::NotConstant {
                    return Folded::NotConstant;
                }
                let (l, r) = match (l, r) {
                    (Folded::Value(l), Folded::Value(r)) => (l, r),
                    // Short-circuit operators with a known left operand keep
                    // their known result even when the right side is opaque.
                    (Folded::Value(0), _) if *op == 17 => return Folded::Value(0),
                    (Folded::Value(n), _) if *op == 18 && n != 0 => return Folded::Value(1),
                    _ => return Folded::Opaque,
                };
                match *op {
                    1 => Folded::Value(l.wrapping_mul(r)),
                    2 => {
                        if r == 0 {
                            Folded::NotConstant
                        } else {
                            Folded::Value(l.wrapping_div(r))
                        }
                    }
                    3 => {
                        if r == 0 {
                            Folded::NotConstant
                        } else {
                            Folded::Value(l.wrapping_rem(r))
                        }
                    }
                    4 => Folded::Value(l.wrapping_add(r)),
                    5 => Folded::Value(l.wrapping_sub(r)),
                    6 => Folded::Value(l.wrapping_shl(r as u32)),
                    7 => Folded::Value(l.wrapping_shr(r as u32)),
                    8 => Folded::Value(if l < r { 1 } else { 0 }),
                    9 => Folded::Value(if l > r { 1 } else { 0 }),
                    10 => Folded::Value(if l <= r { 1 } else { 0 }),
                    11 => Folded::Value(if l >= r { 1 } else { 0 }),
                    12 => Folded::Value(if l == r { 1 } else { 0 }),
                    13 => Folded::Value(if l != r { 1 } else { 0 }),
                    14 => Folded::Value(l & r),
                    15 => Folded::Value(l ^ r),
                    16 => Folded::Value(l | r),
                    17 => Folded::Value(if l != 0 && r != 0 { 1 } else { 0 }),
                    18 => Folded::Value(if l != 0 || r != 0 { 1 } else { 0 }),
                    _ => Folded::NotConstant,
                }
            }
            CstExprData::Ternary {
                cond,
                true_expr,
                false_expr,
            } => match self.fold_enum_const(cond, seen) {
                Folded::Value(c) => {
                    if c != 0 {
                        self.fold_enum_const(true_expr, seen)
                    } else {
                        self.fold_enum_const(false_expr, seen)
                    }
                }
                // Unknown condition: still constant when both arms are.
                Folded::Opaque => {
                    let t = self.fold_enum_const(true_expr, seen);
                    let f = self.fold_enum_const(false_expr, seen);
                    if t == Folded::NotConstant || f == Folded::NotConstant {
                        Folded::NotConstant
                    } else {
                        Folded::Opaque
                    }
                }
                Folded::NotConstant => Folded::NotConstant,
            },
            _ => Folded::NotConstant,
        }
    }

    /// Parse the `( constant-expression )` after `_BitInt` and record the
    /// width on the type (ISO/IEC 9899:2024 6.7.3.1). The sign-dependent
    /// minimum is checked later — `unsigned` may follow the width in the
    /// specifier list (`_BitInt(8) unsigned` is valid C).
    fn parse_bitint_width(&mut self, t: &mut CstType) {
        t.is_bitint = true;
        t.prim = TypePrim::Int;
        if !self.check(TokenKind::LParen) {
            let tok = self.current.clone();
            self.error_at(&tok, i18n::expected_bitint_open());
            return;
        }
        self.advance(); // '('
        let start = self.current.start;
        let width_tok = self.current.clone();
        // The grammar is `_BitInt ( constant-expression )`: a
        // conditional-expression, so no top-level comma.
        let expr = self.parse_conditional();
        let end = (self.previous.start + self.previous.length).max(start);
        if self.check(TokenKind::RParen) {
            self.advance();
        } else {
            let tok = self.current.clone();
            self.error_at(&tok, i18n::expected_bitint_close());
        }
        let Some(expr) = expr else { return };
        let text = self.source.get(start..end).unwrap_or("").trim().to_string();
        if !text.is_empty() {
            t.bitint_width_text = Some(text);
        }
        match self.fold_enum_const(&expr, &self.enum_consts) {
            Folded::Value(v) => {
                if v < 0 {
                    self.error_at(&width_tok, "width of '_BitInt' must be positive");
                } else if let Ok(n) = u32::try_from(v) {
                    t.bitint_width = Some(n);
                } else {
                    self.error_at(
                        &width_tok,
                        &format!(
                            "width {} of '_BitInt' exceeds BITINT_MAXWIDTH ({})",
                            v, self.bitint_max_width
                        ),
                    );
                }
            }
            // Legal integer constant expression whose value needs type layout
            // (`sizeof(int) * 8`): the spelling is kept and passed through.
            Folded::Opaque => {}
            Folded::NotConstant => {
                self.error_at(
                    &width_tok,
                    "bit-precise width must be an integer constant expression",
                );
            }
        }
    }

    /// Enforce the sign-dependent minimum and the target limits once the whole
    /// specifier list is known.
    fn validate_bitint_width(&mut self, kw: &Token, t: &CstType) {
        let Some(n) = t.bitint_width else { return };
        let min = if t.is_unsigned { 1 } else { 2 };
        if n < min {
            self.error_at(
                kw,
                if t.is_unsigned {
                    "width of 'unsigned _BitInt' must be at least 1"
                } else {
                    "width of signed '_BitInt' must be at least 2"
                },
            );
            return;
        }
        if n > self.bitint_max_width {
            self.error_at(
                kw,
                &format!(
                    "width {} of '_BitInt' exceeds BITINT_MAXWIDTH ({}) for this target",
                    n, self.bitint_max_width
                ),
            );
            return;
        }
        // The layout model in `tuzo-layout` covers the range where arm64 and
        // x86_64 agree (N <= 128). Wider types are not laid out by this front
        // end, so refuse rather than guess (contract §3.4).
        if n > 128 {
            self.error_at(
                kw,
                &format!(
                    "bit-precise layout for width {} is not modeled for this target (supported maximum is 128)",
                    n
                ),
            );
        }
    }

    fn parse_primary(&mut self) -> Option<CstExpr> {
        let (pri_line, pri_col) = (self.current.line, self.current.column);
        // Soft keyword `await` — suspension-point operator
        // (docs/plans/async_soft_keywords_plan.md §3). Operator only in
        // expression-prefix position followed by a unary-start token
        // (at_await_operator judgment table §3.4); otherwise plain C
        // identifier. Replaces the removed `@await` machinery token.
        if self.at_await_operator() {
            // In-message bare-`await` ban (2026-10-13 decision): inside a
            // message send, `await` must be parenthesized — a receiver is
            // `[(await [x y]) foo]`, an argument is `[self fetch:(await [x y])]`.
            // Unparenthesized, `await [x y] foo` reads like Swift's
            // await-over-the-whole-chain, so we ban it outright instead of
            // inventing a precedence. `(await …)` sits one paren deeper and
            // never trips this; `await` in SELECTOR position (`[task await]`)
            // is eaten by the selector loop and never reaches this arm; C
            // superset holds because this fires only when the operator
            // judgment table (§3.4) already classified the token as the
            // await operator — a plain `await` identifier elsewhere is
            // untouched. Reported once per message to avoid repeat noise.
            let mut bare_in_msg = false;
            if let Some(top) = self.msg_await_stack.last_mut() {
                if top.0 == self.expr_paren_depth && !top.1 {
                    top.1 = true;
                    bare_in_msg = true;
                }
            }
            if bare_in_msg {
                self.error("bare 'await' inside a message send must be parenthesized: write [(await [x y]) foo] for a receiver or [self fetch:(await [x y])] for an argument");
            }
            self.advance(); // consume `await`
            let inner = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Await,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Await {
                    inner: Box::new(inner),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        // Async block literal (§5.1): `async ^…` — the flag sits BEFORE `^`,
        // and the block layout is exactly the plain block's (`^` Return-type?
        // Params? Body). The modifier lives OUTSIDE the block structure, so a
        // user typedef named `async` still works as a `^async(...)` return
        // type — the two never share a slot. Tuzo extension syntax: `async`
        // followed by `^` is always the async-block start (no XOR fallback —
        // a variable named `async` combined with `^` is not supported). The
        // removed `async T ^…` layout (return type between flag and `^`)
        // reports a migration error and is recovered as-is so diagnostics
        // don't cascade.
        if self.current.kind == TokenKind::Identifier
            && self.current_text() == "async"
            && self.at_async_modifier()
        {
            if !self.at_async_block_start() {
                self.error("async block syntax changed: the return type now goes after '^' — write 'async ^int (int x) { … }'; the 'async int ^…' spelling was removed");
            }
            self.advance(); // consume `async`
            return self.parse_async_block_literal();
        }
        if self.match_keyword(KeywordKind::Extension) {
            // __extension__ is a prefix that suppresses pedantic warnings.
            // Skip it and parse the underlying expression.
            return self.parse_primary();
        }
        if self.match_keyword(KeywordKind::Generic) {
            return self.parse_generic_selection(pri_line, pri_col);
        }
        if self.match_token(TokenKind::Identifier) {
            let text = self.previous_text().to_string();
            let line = self.previous.line;
            let col = self.previous.column;
            if self.current.kind == TokenKind::ColonColon {
                let ident_expr = CstExpr {
                    kind: CstExprKind::Ident,
                    expr_type: None,
                    line,
                    col,
                    data: CstExprData::Ident(text.clone()),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                };
                if let Some(qn) = self.parse_qualified_name_from(&ident_expr) {
                    return Some(CstExpr {
                        kind: CstExprKind::Ident,
                        expr_type: None,
                        line,
                        col,
                        data: CstExprData::Ident(qn),

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    });
                }
            }
            if text == "__func__" {
                if let Some(first_use) = self.function_name_uses.last_mut() {
                    first_use.get_or_insert((line, col));
                } else {
                    let token = self.previous.clone();
                    self.error_at(
                        &token,
                        "'__func__' is only available inside a function body",
                    );
                }
            }
            return Some(CstExpr {
                kind: CstExprKind::Ident,
                expr_type: None,
                line,
                col,
                data: CstExprData::Ident(if text == "__func__" {
                    "__tuzo_predefined_func".into()
                } else {
                    text
                }),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // A literal the lexer refused to value (`0b102`, `1''000`, `u8'ab'`).
        // Reported once at its own span; its value never reaches the AST.
        if matches!(
            self.current.kind,
            TokenKind::InvalidNumber | TokenKind::InvalidCharConstant
        ) {
            let invalid_number = self.current.kind == TokenKind::InvalidNumber;
            self.advance();
            let token = self.previous.clone();
            let text = self.previous_text().to_string();
            let message = if invalid_number {
                format!("invalid numeric literal `{}`", text)
            } else {
                format!("invalid character constant `{}`", text)
            };
            self.error_at(&token, &message);
            return None;
        }

        if self.current.kind == TokenKind::Keyword {
            let kw = self.current.keyword;
            if kw == KeywordKind::Id
                || kw == KeywordKind::Class
                || kw == KeywordKind::Sel
                || kw == KeywordKind::Instancetype
                || self.is_contextual_kw_ident()
            {
                self.advance();
                let text = self.previous_text().to_string();
                return Some(CstExpr {
                    kind: CstExprKind::Ident,
                    expr_type: None,
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::Ident(text),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
        }

        if self.match_keyword(KeywordKind::Self_) {
            return Some(CstExpr {
                kind: CstExprKind::Self_,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Ident("self".into()),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Super) {
            return Some(CstExpr {
                kind: CstExprKind::Super,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Ident("super".into()),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Cmd) {
            return Some(CstExpr {
                kind: CstExprKind::Cmd,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Ident("_cmd".into()),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Nil) {
            return Some(CstExpr {
                kind: CstExprKind::Nil,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Ident("nil".into()),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Null) {
            return Some(CstExpr {
                kind: CstExprKind::Null,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Ident("NULL".into()),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        // C23 `nullptr` (6.4.4.6): the lexer only classifies it as a keyword in
        // the C23 dialect. The payload is 0 so null-pointer-constant tests see
        // a null value; the elaborator attaches the distinct `nullptr_t` type.
        if self.match_keyword(KeywordKind::Nullptr) {
            return Some(CstExpr {
                kind: CstExprKind::Nullptr,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Integer(0),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Yes) || self.match_keyword(KeywordKind::No) {
            let val = self.previous.keyword == KeywordKind::Yes;
            return Some(CstExpr {
                kind: CstExprKind::Bool,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Bool(val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Integer) {
            let text = self.previous_text();
            // C literal bases: 0x/0X hex, leading-0 octal, decimal otherwise.
            // Octal was parsed as decimal (0755 → 755): the generated C lost
            // the radix, so `mkdir(p, 0755)` opened the directory with a
            // wrong mode — a silent C-superset break caught by the
            // NPFileManager probes.
            let val = Self::parse_int_literal_text(text);
            // The lexer strips the integer suffix from the token text but
            // records it in `int_suffix`. Annotate the literal's type here —
            // downstream return-type inference (block literals) reads this;
            // without it `^{ return 7L; }` inferred `int`.
            let suf = self.previous.int_suffix;
            let non_decimal = text.starts_with('0') && text.len() > 1;
            let magnitude = val as u64;
            let unsigned = suf & INT_SUFFIX_U != 0;
            let first_rank = if suf & INT_SUFFIX_LL != 0 {
                2
            } else if suf & INT_SUFFIX_L != 0 {
                1
            } else {
                0
            };
            let mut expr_type = None;
            for (rank, prim, bits) in [
                (0, TypePrim::Int, 32),
                (1, TypePrim::Long, self.long_width),
                (2, TypePrim::LongLong, 64),
            ] {
                if rank < first_rank {
                    continue;
                }
                if !unsigned && magnitude <= (1u64 << (bits - 1)) - 1 {
                    expr_type = Some(CstType::new(prim));
                    break;
                }
                if (unsigned || non_decimal) && (bits == 64 || magnitude <= u32::MAX as u64) {
                    let mut ty = CstType::new(prim);
                    ty.is_unsigned = true;
                    expr_type = Some(ty);
                    break;
                }
            }
            return Some(CstExpr {
                kind: CstExprKind::Integer,
                expr_type: expr_type.map(Box::new),
                line: pri_line,
                col: pri_col,
                data: CstExprData::Integer(val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Float) {
            let raw = self.previous_text().to_string();
            // clang/lib/Sema/SemaExpr.cpp, ActOnNumericConstant: keep the
            // component precision on GNU imaginary literals.
            if let Some((_, suffix)) = imaginary_float_parts(&raw) {
                let mut ty = CstType::new(if matches!(suffix, Some(b'f' | b'F')) {
                    TypePrim::Float
                } else {
                    TypePrim::Double
                });
                ty.is_complex = true;
                ty.is_long_double = matches!(suffix, Some(b'l' | b'L'));
                // The imaginary part is preserved verbatim; C23 separators are
                // still folded so no `'` leaks into the C17 output.
                let raw: String = raw.chars().filter(|c| *c != '\'').collect();
                if !ty.is_long_double && (raw.starts_with("0x") || raw.starts_with("0X")) {
                    if imaginary_float_value(&raw).is_some_and(|(value, _)| !value.is_finite()) {
                        let token = self.previous.clone();
                        self.error_at(
                            &token,
                            "hexadecimal floating literal exceeds its type's finite range",
                        );
                        return None;
                    }
                }
                return Some(CstExpr {
                    kind: CstExprKind::Float,
                    expr_type: Some(Box::new(ty)),
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::FloatRaw(raw),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
            if raw.ends_with(['l', 'L']) {
                // clang/lib/Sema/SemaExpr.cpp, BuildFloatingLiteral: round in the target's type.
                let mut ty = CstType::new(TypePrim::Double);
                ty.is_long_double = true;
                return Some(CstExpr {
                    kind: CstExprKind::Float,
                    expr_type: Some(Box::new(ty)),
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::FloatRaw(raw.chars().filter(|c| *c != '\'').collect()),
                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
            let single = raw.ends_with(['f', 'F']);
            let text = raw.trim_end_matches(['f', 'F']);
            let text: String = text.chars().filter(|c| *c != '\'').collect();
            let val = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
            {
                let value = hex_float_value(hex, single);
                if !value.is_finite() {
                    let token = self.previous.clone();
                    self.error_at(
                        &token,
                        "hexadecimal floating literal exceeds its type's finite range",
                    );
                    return None;
                }
                value
            } else {
                text.parse::<f64>().unwrap_or(0.0)
            };
            return Some(CstExpr {
                kind: CstExprKind::Float,
                expr_type: Some(Box::new(CstType::new(if single {
                    TypePrim::Float
                } else {
                    TypePrim::Double
                }))),
                line: pri_line,
                col: pri_col,
                data: CstExprData::Float(val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::String) {
            let mut text = self.previous_text().to_string();
            while self.check(TokenKind::String) {
                let next = self.current_text();
                let extends_escape = text.rsplit_once('\\').is_some_and(|(prefix, suffix)| {
                    let unescaped =
                        prefix.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 0;
                    unescaped
                        && (suffix.strip_prefix('x').is_some_and(|digits| {
                            !digits.is_empty()
                                && digits.bytes().all(|b| b.is_ascii_hexdigit())
                                && next.starts_with(|c: char| c.is_ascii_hexdigit())
                        }) || ((1..3).contains(&suffix.len())
                            && suffix.bytes().all(|b| matches!(b, b'0'..=b'7'))
                            && next.starts_with(|c| matches!(c, '0'..='7'))))
                });
                // Numeric escapes cannot consume digits from the next token.
                if extends_escape {
                    text.push_str(&format!("\\{:03o}", next.as_bytes()[0]));
                    text.push_str(&next[1..]);
                } else {
                    text.push_str(next);
                }
                self.advance();
            }
            return Some(CstExpr {
                kind: CstExprKind::String,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::String(text),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::AtString) {
            let text = self.previous_text().to_string();
            return Some(CstExpr {
                kind: CstExprKind::AtString,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::AtString(text),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        // `@123` / `@1.5` — NPNumber boxing literal. Desugared to a normal
        // class-method send (`[NPNumber numberWithInt:123]` /
        // `numberWithLongLong:` / `numberWithDouble:`) so all downstream
        // resolution (binder/checker/codegen) reuses the message-send path.
        // The suffix decides the width: `@7L` must box as long long —
        // `numberWithInt:` would truncate past 32 bits.
        if self.match_token(TokenKind::AtNumber) {
            let text = self.previous_text().to_string();
            let suf = self.previous.int_suffix;
            let line = self.previous.line;
            let col = self.previous.column;
            let is_float = text.contains('.') || text.contains('e') || text.contains('E');
            let number_expr = if is_float {
                CstExpr {
                    kind: CstExprKind::Float,
                    expr_type: None,
                    line,
                    col,
                    data: CstExprData::Float(text.parse::<f64>().unwrap_or(0.0)),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                }
            } else {
                CstExpr {
                    kind: CstExprKind::Integer,
                    expr_type: None,
                    line,
                    col,
                    data: CstExprData::Integer(
                        text.parse::<i64>()
                            .unwrap_or_else(|_| text.parse::<u64>().unwrap_or(0) as i64),
                    ),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                }
            };
            let selector = if is_float {
                "numberWithDouble:"
            } else if suf & (INT_SUFFIX_L | INT_SUFFIX_LL) != 0 {
                "numberWithLongLong:"
            } else {
                "numberWithInt:"
            };
            return Some(self.mk_npnumber_send(selector, number_expr, line, col));
        }
        // `@YES` / `@NO` (`@true` / `@false`) — boxed BOOL literal.
        if self.match_token(TokenKind::AtBool) {
            let val = self.previous.char_val as i64;
            let line = self.previous.line;
            let col = self.previous.column;
            let arg = CstExpr {
                kind: CstExprKind::Integer,
                expr_type: None,
                line,
                col,
                data: CstExprData::Integer(val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
            return Some(self.mk_npnumber_send("numberWithBool:", arg, line, col));
        }
        // `@'c'` — boxed character literal.
        if self.match_token(TokenKind::AtChar) {
            let val = self.previous.char_val;
            let line = self.previous.line;
            let col = self.previous.column;
            let arg = CstExpr {
                kind: CstExprKind::Char,
                expr_type: None,
                line,
                col,
                data: CstExprData::Char(val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
            return Some(self.mk_npnumber_send("numberWithChar:", arg, line, col));
        }
        // `@(expr)` — boxed expression. The parser has no types, so the
        // NPNumber factory is picked by the checker from the expression's
        // static type; carry the node through as `Boxed`.
        if self.match_token(TokenKind::AtLParen) {
            let line = self.previous.line;
            let col = self.previous.column;
            let inner = self.parse_expression();
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            return inner.map(|e| CstExpr {
                kind: CstExprKind::Boxed,
                expr_type: None,
                line,
                col,
                data: CstExprData::Boxed(Box::new(e)),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Char) {
            // C23 `u8'c'` has type `unsigned char` (`char8_t`). The lexer
            // folds prefix and quotes into one token, so the spelling decides.
            let expr_type = if self.previous_text().starts_with("u8'") {
                let mut t = CstType::new(TypePrim::Char);
                t.is_unsigned = true;
                Some(Box::new(t))
            } else {
                None
            };
            return Some(CstExpr {
                kind: CstExprKind::Char,
                expr_type,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Char(self.previous.char_val),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // @selector(...)
        if self.match_keyword(KeywordKind::AtSelector) {
            self.consume(TokenKind::LParen, i18n::expected_selector_open());
            let mut sel = String::new();
            while self.current.kind == TokenKind::Identifier
                || (self.current.kind == TokenKind::Keyword
                    && !matches!(
                        self.current.keyword,
                        KeywordKind::AtInterface
                            | KeywordKind::AtImplementation
                            | KeywordKind::AtEnd
                            | KeywordKind::AtProperty
                            | KeywordKind::AtSynthesize
                            | KeywordKind::AtDynamic
                            | KeywordKind::AtSelector
                            | KeywordKind::AtEncode
                            | KeywordKind::AtProtocol
                            | KeywordKind::AtOptional
                            | KeywordKind::AtRequired
                            | KeywordKind::AtClass
                            | KeywordKind::AtTry
                            | KeywordKind::AtCatch
                            | KeywordKind::AtFinally
                            | KeywordKind::AtThrow
                            | KeywordKind::AtThrows
                            | KeywordKind::AtSynchronized
                            | KeywordKind::AtAutoreleasepool
                            | KeywordKind::AtDefer
                            | KeywordKind::AtNoArc
                            | KeywordKind::AtPublic
                            | KeywordKind::AtPackage
                            | KeywordKind::AtInternal
                            | KeywordKind::AtProtected
                            | KeywordKind::AtPrivate
                            | KeywordKind::AtDefs
                            | KeywordKind::AtNamespace
                            | KeywordKind::AtEndNs
                            | KeywordKind::AtUsing
                            | KeywordKind::Self_
                            | KeywordKind::Super
                            | KeywordKind::Return
                            | KeywordKind::If
                            | KeywordKind::Else
                            | KeywordKind::Switch
                            | KeywordKind::Case
                            | KeywordKind::Default
                            | KeywordKind::While
                            | KeywordKind::Do
                            | KeywordKind::For
                            | KeywordKind::Break
                            | KeywordKind::Continue
                            | KeywordKind::Goto
                            | KeywordKind::Sizeof
                            | KeywordKind::Typeof
                            | KeywordKind::TypeofUnqual
                            | KeywordKind::Typedef
                            | KeywordKind::Struct
                            | KeywordKind::Union
                            | KeywordKind::Enum
                            | KeywordKind::Const
                            | KeywordKind::Volatile
                            | KeywordKind::Extern
                            | KeywordKind::Static
                            | KeywordKind::Auto
                            | KeywordKind::Register
                            | KeywordKind::Inline
                            | KeywordKind::Restrict
                            | KeywordKind::Imp
                            | KeywordKind::NpZone
                            | KeywordKind::Import
                            | KeywordKind::Include
                            | KeywordKind::Define
                            | KeywordKind::Ifdef
                            | KeywordKind::Ifndef
                            | KeywordKind::Endif
                            | KeywordKind::Pragma
                            | KeywordKind::Elif
                            | KeywordKind::Undef
                    ))
            {
                self.advance();
                sel.push_str(self.previous_text());
                if self.current.kind == TokenKind::Colon {
                    self.advance();
                    sel.push(':');
                } else {
                    break;
                }
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            return Some(CstExpr {
                kind: CstExprKind::Selector,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Selector(sel),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // @protocol(...)
        if self.match_keyword(KeywordKind::AtProtocol) {
            self.consume(TokenKind::LParen, i18n::expected_protocol_open());
            let mut proto = String::new();
            if self.current.kind == TokenKind::Identifier {
                self.advance();
                proto = self.previous_text().to_string();
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            return Some(CstExpr {
                kind: CstExprKind::Protocol,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Protocol(proto),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // @encode(...)
        if self.match_keyword(KeywordKind::AtEncode) {
            self.consume(TokenKind::LParen, i18n::expected_encode_open());
            let ty = self
                .parse_type_full()
                .unwrap_or_else(|| CstType::new(TypePrim::Void));
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            return Some(CstExpr {
                kind: CstExprKind::Encode,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Encode(ty),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // ( expression ) or (type)cast
        if self.match_token(TokenKind::LParen) {
            // GNU C statement expression: `({ stmts...; value; })` — the EH
            // backend emits one per caught evaluation. `({` is neither a cast
            // type nor an expression start, so it must be claimed here before
            // either interpretation below. The body keeps every statement as
            // written; the value is the last expression statement.
            if self.check(TokenKind::LBrace) {
                self.advance(); // consume `{`
                self.scoped_type_names.push(Default::default());
                let mut body = Vec::new();
                while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                    let start = self.current.start;
                    match self.parse_statement() {
                        Some(s) => {
                            body.push(s);
                            if self.panic_mode {
                                self.panic_mode = false;
                                if self.current.start == start
                                    && !self.check(TokenKind::RBrace)
                                    && !self.check(TokenKind::Eof)
                                {
                                    self.advance();
                                }
                            }
                        }
                        None => {
                            self.synchronize();
                            if self.current.start == start
                                && !self.check(TokenKind::RBrace)
                                && !self.check(TokenKind::Eof)
                            {
                                self.advance();
                            }
                        }
                    }
                }
                self.scoped_type_names.pop();
                self.consume(TokenKind::RBrace, i18n::expected_statement_expr_brace());
                self.consume(TokenKind::RParen, i18n::expected_statement_expr_paren());
                return Some(CstExpr {
                    kind: CstExprKind::StmtExpr,
                    expr_type: None,
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::StmtExpr(body),
                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
            let mut is_cast = {
                if self.current.kind == TokenKind::Keyword {
                    let kw = self.current.keyword;
                    matches!(
                        kw,
                        KeywordKind::Int
                            | KeywordKind::Char
                            | KeywordKind::Short
                            | KeywordKind::Long
                            | KeywordKind::Float
                            | KeywordKind::Double
                            | KeywordKind::Void
                            | KeywordKind::Bool
                            | KeywordKind::Signed
                            | KeywordKind::Unsigned
                            | KeywordKind::Const
                            | KeywordKind::Volatile
                            | KeywordKind::Restrict
                            | KeywordKind::Typeof
                            | KeywordKind::TypeofUnqual
                            | KeywordKind::Id
                            | KeywordKind::Class
                            | KeywordKind::Sel
                            | KeywordKind::Instancetype
                            | KeywordKind::Struct
                            | KeywordKind::Union
                            | KeywordKind::Enum
                            | KeywordKind::Atomic
                            | KeywordKind::BitInt
                    )
                } else if self.current.kind == TokenKind::Identifier {
                    let tname = self.current_text().to_string();
                    // Check if this is a qualified name (Namespace::Type) or a known type name
                    self.is_type_name(&tname) || self.peek_colon_colon()
                } else {
                    false
                }
            };
            // `(X *)`: the `*` sits INSIDE the parentheses, so the expression
            // reading is impossible — a `*` cannot take `)` as its operand.
            // clang agrees: for `(Foo *)p` with `Foo` an ordinary variable it
            // reports "expected expression" at that `)`, never a multiplication.
            // So an unknown name here is unknown to C too, and the cascade
            // ("expected ')'") can be replaced by the real
            // reason — but only when the type table is the C preprocessor's own
            // view, because otherwise a name may simply be a typedef we were
            // never told about (a `#include`d header tuzoc passes through).
            if !is_cast
                && self.current.kind == TokenKind::Identifier
                && self.type_table_is_authoritative()
            {
                let tname = self.current_text().to_string();
                if self.scan_cast_star_paren(self.current.start + self.current.length)
                    && !self.is_type_name(&tname)
                    && !self.is_type_param(&tname)
                {
                    self.advance(); // put the identifier in `previous` for error()
                    self.error(&format!(
                        "unknown type name '{}' — declare it (@class / @interface / typedef) or include the header that declares it",
                        tname));
                    return None;
                }
            }
            // Tentative casts when the table is NOT authoritative: the name
            // may be a typedef from a `#include`d header tuzoc passes through
            // (winsock2's `DWORD`, `SOCKET`, …), so decide textually, the way
            // `scan_cast_star_paren` does. The star-inside shape is
            // unambiguous, and so is an operand starting right after the
            // group — `(x) y` has no expression reading. Operators and `(`
            // keep the parenthesized-expression reading (`(x) - y`
            // subtraction, `(f)(x)` call), matching C's tie-break for names
            // that are not typedefs.
            if !is_cast
                && self.current.kind == TokenKind::Identifier
                && !self.type_table_is_authoritative()
            {
                let tname = self.current_text().to_string();
                if !self.is_type_name(&tname) && !self.is_type_param(&tname) {
                    let after = self.current.start + self.current.length;
                    if self.scan_cast_star_paren(after)
                        || self.scan_paren_operand_after_group(after)
                    {
                        is_cast = true;
                    }
                }
            }
            if is_cast {
                if let Some(ct) = self.parse_type_full() {
                    if self.match_token(TokenKind::RParen) {
                        // A cast consumed its `)`, so an operand is required:
                        // `(int);` is a hole, not a legal omission. Report it —
                        // the old fill made `(int);` mean `(int)0` in silence —
                        // and keep the synthesized operand as the recovery fill.
                        let expr = self.required_expression(|p| p.parse_unary());
                        return Some(CstExpr {
                            kind: CstExprKind::Cast,
                            expr_type: None,
                            line: pri_line,
                            col: pri_col,
                            data: CstExprData::Cast {
                                target_type: ct,
                                expr: Box::new(expr.unwrap_or_else(|| CstExpr {
                                    kind: CstExprKind::Integer,
                                    expr_type: None,
                                    line: 0,
                                    col: 0,
                                    data: CstExprData::Integer(0),
                                    end_line: self.previous.end_line,
                                    end_col: self.previous.end_col,
                                })),
                            },

                            end_line: self.previous.end_line,
                            end_col: self.previous.end_col,
                        });
                    }
                }
            }
            let expr = self.parse_expression();
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            return expr.map(|e| CstExpr {
                kind: CstExprKind::Paren,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Paren(Box::new(e)),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // Block literal: ^(params) { ... }
        if self.match_token(TokenKind::Caret) {
            return self.parse_block_literal(false);
        }

        // Message send [receiver ...]
        if self.match_token(TokenKind::AtArray) {
            // @[...] array literal
            let mut elements = Vec::new();
            while !self.check(TokenKind::RBracket) && !self.check(TokenKind::Eof) {
                if let Some(e) = self.parse_assignment() {
                    elements.push(e);
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
            return Some(CstExpr {
                kind: CstExprKind::ArrayLit,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::ArrayLit(elements),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.check(TokenKind::LBracket) {
            // In-message bare-`await` ban: record the depth at this message's
            // `[` — the bracket itself is already counted while current, and
            // nothing after it is. MUST be captured BEFORE advance(): the token
            // after `[` may itself be an opener (`[(await …) recv]`), and
            // capturing after advance() would record that opener's depth and
            // mis-flag the parenthesized await as bare. A later `await` at
            // exactly this depth sits unparenthesized in a receiver or
            // argument slot and is rejected in parse_primary.
            let inside_depth = self.expr_paren_depth;
            self.msg_await_stack.push((inside_depth, false));
            self.advance(); // consume `[` (counts the next token if an opener)
                            // The receiver may be a generic-instantiated type expression like
                            // `VectorBuffer<RenderPoint2D*>` in `[[VectorBuffer<RenderPoint2D*> alloc] init]`.
                            // parse_expression() would treat `<` as a comparison operator, so try
                            // parse_type_full first; if it parses a type with generic args and the
                            // next token is an identifier (the start of a selector), treat the
                            // rendered type string as the receiver identifier. Otherwise rewind
                            // both lexer and current token so parse_expression handles it normally.
            let mut receiver = None;
            let saved_lex = self.lexer.save_pos();
            let saved_tok = self.current.clone();
            // The speculative parse below consumes tokens through advance(),
            // which maintains the bracket-depth counters; a rewind must undo
            // that too, or a bracket that only became current during the
            // speculation stays counted (observed: `[await [x y] foo]` — the
            // type try ate `await`, made `[` current (+1 depth), then rewound
            // the token stream but not the counter, desynchronizing the
            // in-message bare-await ban).
            let saved_depth = self.expr_paren_depth;
            let saved_stack = self.msg_await_stack.clone();
            if self.current.kind == TokenKind::Identifier {
                // Speculate ONLY on the generic/protocol/namespace-qualified
                // receiver shapes (`[[VectorBuffer<T> alloc] init]`,
                // `[NPObject<P> do]`, `[A::B::Type alloc]`):
                // parse_type_full on `make_str("hi")` would wander into the
                // fn-ptr/block paren branch and RECORD an error before the
                // rewind — the rewind restores tokens, not diagnostics
                // (probe-verified: `[f(x) sel]` died on "expected ')'").
                // The confirmed shapes always follow the identifier with
                // `<` or `::`, so gate the attempt on that.
                let angle_ahead = {
                    let saved = self.lexer.save_pos();
                    let tok = self.lexer.next_token();
                    self.lexer.restore_pos(saved);
                    tok.kind == TokenKind::Less || tok.kind == TokenKind::ColonColon
                };
                if angle_ahead {
                    if let Some(t) = self.parse_type_full() {
                        if (!t.type_args.is_empty() || !t.protocols.is_empty())
                            && self.current.kind == TokenKind::Identifier
                        {
                            // Type receiver confirmed — build ident expr from rendered type.
                            // For protocols-only (e.g. NPObject<P>), use base class name
                            // to avoid codegen interpreting <P> as generic args.
                            let rstr = if !t.type_args.is_empty() {
                                Self::type_to_fqn(&t)
                            } else {
                                t.name.clone().unwrap_or_else(|| Self::type_to_fqn(&t))
                            };
                            receiver = Some(CstExpr {
                                kind: CstExprKind::Ident,
                                expr_type: (!t.type_args.is_empty()).then(|| Box::new(t)),
                                line: pri_line,
                                col: pri_col,
                                data: CstExprData::Ident(rstr),

                                end_line: self.previous.end_line,
                                end_col: self.previous.end_col,
                            });
                        }
                    }
                } // angle_ahead
                if receiver.is_none() {
                    // Rewind lexer + current token to the saved position.
                    self.lexer.restore_pos(saved_lex);
                    self.current = saved_tok;
                    self.expr_paren_depth = saved_depth;
                    self.msg_await_stack = saved_stack;
                }
            }
            if receiver.is_none() {
                receiver = self.parse_expression();
            }
            if let Some(ref mut r) = receiver {
                if r.kind == CstExprKind::Ident && self.current.kind == TokenKind::ColonColon {
                    if let Some(qn) = self.parse_qualified_name_from(r) {
                        r.data = CstExprData::Ident(qn);
                    }
                }
            }
            let mut selector = String::new();
            let mut args = Vec::new();
            while self.current.kind == TokenKind::Identifier
                || (self.current.kind == TokenKind::Keyword
                    && !matches!(
                        self.current.keyword,
                        // @-structural directives
                        KeywordKind::AtInterface | KeywordKind::AtImplementation | KeywordKind::AtEnd |
                      KeywordKind::AtProperty | KeywordKind::AtSynthesize | KeywordKind::AtDynamic |
                      KeywordKind::AtSelector | KeywordKind::AtEncode | KeywordKind::AtProtocol |
                      KeywordKind::AtOptional | KeywordKind::AtRequired | KeywordKind::AtClass |
                      KeywordKind::AtTry | KeywordKind::AtCatch | KeywordKind::AtFinally |
                      KeywordKind::AtThrow | KeywordKind::AtThrows | KeywordKind::AtSynchronized | KeywordKind::AtAutoreleasepool | KeywordKind::AtDefer |
                       KeywordKind::AtNoArc |
                      KeywordKind::AtPublic | KeywordKind::AtPackage | KeywordKind::AtInternal | KeywordKind::AtProtected |
                      KeywordKind::AtPrivate | KeywordKind::AtDefs | KeywordKind::AtNamespace |
                      KeywordKind::AtEndNs |
                      KeywordKind::AtUsing |
                      // Flow control / declaration keywords (never selectors)
                      KeywordKind::Return | KeywordKind::If | KeywordKind::Else |
                      KeywordKind::Switch | KeywordKind::Case | KeywordKind::Default |
                      KeywordKind::While | KeywordKind::Do | KeywordKind::For |
                      KeywordKind::Break | KeywordKind::Continue | KeywordKind::Goto |
                      KeywordKind::Sizeof | KeywordKind::Typeof | KeywordKind::TypeofUnqual | KeywordKind::Typedef |
                      KeywordKind::Struct | KeywordKind::Union | KeywordKind::Enum |
                      KeywordKind::Const | KeywordKind::Volatile | KeywordKind::Extern |
                      KeywordKind::Static | KeywordKind::Auto | KeywordKind::Register |
                      KeywordKind::Inline | KeywordKind::Restrict |
                      KeywordKind::Imp | KeywordKind::NpZone |
                      KeywordKind::Import | KeywordKind::Include | KeywordKind::Define |
                      KeywordKind::Ifdef | KeywordKind::Ifndef | KeywordKind::Endif |
                      KeywordKind::Pragma | KeywordKind::Elif | KeywordKind::Undef
                    ))
            {
                let kw = self.current.keyword;
                if kw == KeywordKind::Id
                    || kw == KeywordKind::Class
                    || kw == KeywordKind::Sel
                    || kw == KeywordKind::Instancetype
                {
                    // These keywords can be part of a selector
                }
                self.advance();
                let part = self.previous_text().to_string();
                selector.push_str(&part);
                if self.current.kind == TokenKind::Colon {
                    self.advance();
                    selector.push(':');
                    let arg = self.parse_assignment();
                    if let Some(a) = arg {
                        args.push(a);
                    }
                    // Comma-separated arguments after a selector remain attached to
                    // that selector; they do not introduce another selector part.
                    while self.current.kind == TokenKind::Comma {
                        self.advance();
                        if self.current.kind == TokenKind::RBracket {
                            break;
                        }
                        if let Some(a) = self.parse_assignment() {
                            args.push(a);
                        }
                    }
                } else if !args.is_empty() {
                    args.push(CstExpr {
                        kind: CstExprKind::Ident,
                        expr_type: None,
                        line: 0,
                        col: 0,
                        data: CstExprData::Ident(part),

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    });
                }
            }
            // If no args were parsed, it's a zero-arg message
            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));

            // Variadic Foundation collection constructor:
            //   [NPArray arrayWithObjects:a, b, c, nil]  →  @[a, b, c]
            // The array literal lowers to the same constructor semantics without the nil sentinel.
            let colon_count = selector.matches(':').count();
            if colon_count > 0 && args.len() > colon_count && selector == "arrayWithObjects:" {
                let mut elems = args;
                if elems.last().map_or(false, |e| e.kind == CstExprKind::Nil) {
                    elems.pop();
                }
                return Some(CstExpr {
                    kind: CstExprKind::ArrayLit,
                    expr_type: None,
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::ArrayLit(elems),

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }

            return Some(CstExpr {
                kind: CstExprKind::MessageSend,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::Message {
                    receiver: Box::new(receiver.unwrap_or_else(|| CstExpr {
                        kind: CstExprKind::Ident,
                        expr_type: None,
                        line: 0,
                        col: 0,
                        data: CstExprData::Ident("self".into()),
                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    })),
                    selector,
                    args,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // @[...] array literal
        if self.match_token(TokenKind::LBracket) {
            // This is the @[ case — the @ was consumed as LBracket, now [ is the next token
            // Actually, @[ produces LBracket (for @), then LBracket (for [).
            // So we've already consumed the @ via LBracket, and now we need to consume [.
            // But wait: the @ was consumed as a LBracket, and [ is the next token as LBracket.
            // Let me re-check: the lexer for @[ returns LBracket (for @) with length 1.
            // Then next call to next() returns LBracket (for [).
            // So match_token(LBracket) consumed the @, and now we need to consume the [.
            // But wait, match_token(LBracket) already consumed one token. If we're here,
            // it means the token was an LBracket. But @[ produces TWO LBrackets.
            // So we need to handle this differently.
            // Actually, let me re-think: the parser sees @[ as two tokens: LBracket (for @) and LBracket (for [).
            // The parser's @[] handling should consume BOTH.
            // But we already consumed one LBracket to get here. Let me consume the second one.
            // Hmm, actually I think this is wrong. Let me just handle array literals differently.
            // The @[ case: the lexer outputs LBracket (for @), then LBracket (for [).
            // The parser hits this code when it sees LBracket in parse_primary.
            // But we already consumed the first LBracket (the @).
            // Now we need to consume the second LBracket (the [).
            // Let me just check: is the current token LBracket?
            if self.current.kind == TokenKind::LBracket {
                self.advance(); // consume the [
            }

            let mut elements = Vec::new();
            while !self.check(TokenKind::RBracket) && !self.check(TokenKind::Eof) {
                if let Some(e) = self.parse_assignment() {
                    elements.push(e);
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
            return Some(CstExpr {
                kind: CstExprKind::ArrayLit,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::ArrayLit(elements),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        if self.match_token(TokenKind::LBrace) {
            return self.parse_init_list_or_dict();
        }

        // @{...} dictionary literal
        if self.match_token(TokenKind::AtDict) {
            let mut keys = Vec::new();
            let mut values = Vec::new();
            let mut is_dict = false;
            while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                if let Some(k) = self.parse_assignment() {
                    if self.match_token(TokenKind::Colon) {
                        is_dict = true;
                        // The value MUST be parsed one level below the comma
                        // operator. `parse_expression()` swallows the `,` that
                        // separates entries (`@1, @"b"` became a single Comma
                        // expression), so only the LAST pair of a multi-entry
                        // literal survived and the next key's `:` collided with
                        // "expected '}'". Array literals already use
                        // `parse_assignment()` for exactly this reason.
                        if let Some(v) = self.parse_assignment() {
                            keys.push(k);
                            values.push(v);
                        }
                    } else {
                        if !is_dict {
                            keys.push(k);
                        }
                    }
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
            // `@{}` is an empty *dictionary* (ObjC: `@{}` and `@[]` are
            // different literals); only a colon-less non-empty body keeps the
            // tolerant array fallback.
            if is_dict || keys.is_empty() {
                return Some(CstExpr {
                    kind: CstExprKind::DictLit,
                    expr_type: None,
                    line: pri_line,
                    col: pri_col,
                    data: CstExprData::DictLit { keys, values },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
            return Some(CstExpr {
                kind: CstExprKind::ArrayLit,
                expr_type: None,
                line: pri_line,
                col: pri_col,
                data: CstExprData::ArrayLit(keys),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        // @(number) — @( produces LParen (for @), then LParen (for ()
        // Actually same pattern: @( is LParen, then LParen
        // We handle this in parse_expression normally

        None
    }

    fn parse_init_list_or_dict(&mut self) -> Option<CstExpr> {
        let (il_line, il_col) = (self.previous.line, self.previous.column);
        let mut elements = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            // Clang ParseInit.cpp, ParseBraceInitializer: a separator requires an element unless followed by `}`.
            let element = self.required_expression(|p| {
                if p.check(TokenKind::Dot)
                    || (p.check(TokenKind::LBracket) && p.bracket_starts_initializer_designation())
                {
                    p.parse_designated_init()
                } else {
                    p.parse_assignment()
                }
            });
            if let Some(element) = element {
                elements.push(element);
            }
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
        Some(CstExpr {
            kind: CstExprKind::InitList,
            expr_type: None,
            line: il_line,
            col: il_col,
            data: CstExprData::InitList(elements),

            end_line: self.previous.end_line,
            end_col: self.previous.end_col,
        })
    }

    // Clang ParseInit.cpp, ParseInitializerWithPotentialDesignator: distinguish bracket-led designations from expressions.
    fn bracket_starts_initializer_designation(&self) -> bool {
        let mut lexer = Lexer::new(&self.source[self.current.start..]);
        let mut token = lexer.next_token();
        loop {
            match token.kind {
                TokenKind::LBracket => {
                    let mut depth = 1;
                    while depth != 0 {
                        match lexer.next_token().kind {
                            TokenKind::LBracket => depth += 1,
                            TokenKind::RBracket => depth -= 1,
                            TokenKind::Eof | TokenKind::Semicolon => return false,
                            _ => {}
                        }
                    }
                }
                TokenKind::Dot => {
                    if !matches!(
                        lexer.next_token().kind,
                        TokenKind::Identifier | TokenKind::Keyword
                    ) {
                        return false;
                    }
                }
                TokenKind::Assign => return true,
                _ => return false,
            }
            token = lexer.next_token();
        }
    }

    /// Parse one C99 designated initializer entry: a chain of `.field` /
    /// `[index]` designators followed by `= expr`. Returns a
    /// `DesignatedInit` expression node.
    fn parse_designated_init(&mut self) -> Option<CstExpr> {
        let line = self.current.line;
        let col = self.current.column;
        let mut designators: Vec<CstDesignator> = Vec::new();
        loop {
            if self.match_token(TokenKind::Dot) {
                let name = if self.current.kind == TokenKind::Identifier
                    || self.is_contextual_kw_ident()
                {
                    let t = self.current_text().to_string();
                    self.advance();
                    t
                } else {
                    self.error(i18n::expected_initializer_field());
                    return None;
                };
                designators.push(CstDesignator::Member(name));
            } else if self.match_token(TokenKind::LBracket) {
                let idx = self.parse_expression()?;
                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                designators.push(CstDesignator::Index(Box::new(idx)));
            } else {
                break;
            }
        }
        if designators.is_empty() {
            self.error(i18n::expected_initializer_designator());
            return None;
        }
        self.consume(TokenKind::Assign, i18n::expected_assign());
        let expr = self.parse_assignment()?;
        Some(CstExpr {
            kind: CstExprKind::DesignatedInit,
            expr_type: None,
            line,
            col,
            data: CstExprData::DesignatedInit {
                designators,
                expr: Box::new(expr),
            },

            end_line: self.previous.end_line,
            end_col: self.previous.end_col,
        })
    }

    /// Async block literal (§5.1): `async` already consumed. Accepted form:
    /// `^` Return-type? Params? Body — the plain block layout, return type
    /// AFTER `^` (read by the shared tail below). The legacy `async T ^…`
    /// layout (return type BEFORE `^`) is only a recovery reader here: the
    /// caller has already reported the migration error; parsing the old
    /// shape keeps the diagnostic list clean instead of cascading.
    /// Params/body reuse the plain block machinery; IIFE `(args)` call is
    /// handled by postfix parsing.
    fn parse_async_block_literal(&mut self) -> Option<CstExpr> {
        // Optional return type before `^`: builtin type keyword or typename
        // identifier (`async void ^`, `async Result *^`, `async int ^`,
        // `async NPArray<NPString *> *^`). Stop at `^` / `{` / `(`.
        let return_type = if self.check(TokenKind::Caret) || self.check(TokenKind::LBrace) {
            None
        } else {
            let saved_annotating = self.annotating;
            self.annotating = true;
            let rt = if self.current.kind == TokenKind::Keyword
                && matches!(
                    self.current.keyword,
                    KeywordKind::Void
                        | KeywordKind::Int
                        | KeywordKind::Char
                        | KeywordKind::Short
                        | KeywordKind::Long
                        | KeywordKind::Float
                        | KeywordKind::Double
                        | KeywordKind::Bool
                        | KeywordKind::Signed
                        | KeywordKind::Unsigned
                        | KeywordKind::Id
                        | KeywordKind::Class
                        | KeywordKind::Sel
                        | KeywordKind::Instancetype
                ) {
                self.parse_type_name().map(Box::new)
            } else if self.current.kind == TokenKind::Identifier {
                self.parse_type_full().map(Box::new)
            } else {
                None
            };
            self.annotating = saved_annotating;
            rt
        };

        if !self.match_token(TokenKind::Caret) {
            self.error(i18n::expected_async_block_caret());
            return None;
        }
        // Shared tail: Parameters? BlockBody — identical to plain blocks.
        self.parse_block_literal_tail(return_type, true)
    }

    fn parse_block_literal(&mut self, is_async: bool) -> Option<CstExpr> {
        self.parse_block_literal_tail(None, is_async)
    }

    /// Shared block tail after `^` (plain blocks) or after the `async ^`
    /// flag: Parameters? BlockBody. `is_async` marks the CST node
    /// (§5.2: evaluation/call yields `NPTask<T> *`).
    fn parse_block_literal_tail(
        &mut self,
        return_type: Option<Box<CstType>>,
        is_async: bool,
    ) -> Option<CstExpr> {
        let (bl_line, bl_col) = (self.previous.line, self.previous.column);
        let mut params: Option<Box<CstParam>> = None;
        let mut param_count = 0;

        // Plain block form `^ReturnType?`: optional return type right after
        // `^` (async blocks resolve theirs BEFORE `^`, in
        // parse_async_block_literal).
        //
        // `annotating` is set by hand rather than going through
        // `parse_type_annotated`, because that helper calls `parse_type_full`,
        // which would eat the `(` that starts the parameter list — the exact
        // hazard the comment above warns about. The flag is what lets the
        // qualifier loop recognize a leading `nullable` / `nonnull`.
        let return_type = if return_type.is_some() {
            return_type
        } else {
            let saved_annotating = self.annotating;
            self.annotating = true;
            let rt = if self.current.kind == TokenKind::Keyword
                && matches!(
                    self.current.keyword,
                    KeywordKind::Void
                        | KeywordKind::Int
                        | KeywordKind::Char
                        | KeywordKind::Short
                        | KeywordKind::Long
                        | KeywordKind::Float
                        | KeywordKind::Double
                        | KeywordKind::Bool
                        | KeywordKind::Signed
                        | KeywordKind::Unsigned
                        | KeywordKind::Id
                        | KeywordKind::Class
                        | KeywordKind::Sel
                        | KeywordKind::Instancetype
                ) {
                self.parse_type_name().map(Box::new)
            } else if self.current.kind == TokenKind::Identifier {
                // Clang block grammar: `^T(` — the `(` after a typename
                // identifier starts the PARAMETER list, never a function-type
                // declarator (`^async(int v)` with a user typedef named
                // `async` is a block taking int, not a block of type
                // "async(int)"). Peek past the identifier: a `(` — directly
                // or after pointer stars (`NPString *(…)`) — ⇒ take the bare
                // name (+stars) and let the tail's param reader consume the
                // paren; anything else (`<`, another ident) still goes
                // through the full type parser.
                let ident_end = self.current.start + self.current.length;
                let bytes = self.source.as_bytes();
                let mut j = ident_end;
                while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                    j += 1;
                }
                let mut stars = 0usize;
                while j < bytes.len() && bytes[j] == b'*' {
                    stars += 1;
                    j += 1;
                    while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                        j += 1;
                    }
                }
                if j < bytes.len() && bytes[j] == b'(' {
                    let mut base = CstType::new(TypePrim::Named);
                    base.name = Some(self.current_text().to_string());
                    self.advance();
                    let mut ty = base;
                    for _ in 0..stars {
                        if !self.match_token(TokenKind::Star) {
                            break;
                        }
                        let mut outer = CstType::new(TypePrim::Named);
                        outer.is_pointer = true;
                        outer.subtype = Some(Box::new(ty));
                        ty = outer;
                    }
                    Some(Box::new(ty))
                } else {
                    self.parse_type_full().map(Box::new)
                }
            } else {
                None
            };
            self.annotating = saved_annotating;
            rt
        };

        if self.match_token(TokenKind::LParen) {
            // `(void)` (C's spelling of "no parameters") is handled INSIDE the
            // loop below, because this parser's `peek_next()` is a stub that
            // returns the current token — lookahead is not available here.
            // parse params: ^int(int x, float y) or ^(int x, float y)
            let mut head: Option<Box<CstParam>> = None;
            let mut tail: &mut Option<Box<CstParam>> = &mut head;
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if let Some(ptype) = self.parse_type_annotated() {
                    // Decided before `ptype` is moved into the parameter below.
                    let void_ty = ptype.prim == TypePrim::Void && !ptype.is_pointer;
                    let mut p = CstParam {
                        par_type: Some(Box::new(ptype)),
                        name: None,
                        external_name: None,
                        is_register: false,
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),
                        next: None,
                    };
                    if self.is_name_token() {
                        p.name = Some(self.current_text().to_string());
                        self.advance();
                    }
                    // `(void)` is C's spelling of "no parameters": a `void`
                    // parameter type that carries no name is not a parameter at
                    // all. Keeping it produced `^int(void _arg) { ... }` in the
                    // generated C — wrong, and a hard error under -Werror.
                    // A genuine `void *p` has `is_pointer` set and is kept.
                    let bare_void = p.name.is_none() && void_ty;
                    if !bare_void {
                        param_count += 1;
                        tail = &mut tail.insert(Box::new(p)).next;
                    }
                } else {
                    self.advance();
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            params = head;
        }

        // Return type: ^(int x, float y) -> int { ... } or ^(void) { ... }
        // In ObjC, block return type is inferred or specified as ^int(^)(void)
        // Skip for now

        if self.check(TokenKind::LBrace) {
            let body = self.parse_compound_statement();
            return Some(CstExpr {
                kind: CstExprKind::Block,
                expr_type: None,
                line: bl_line,
                col: bl_col,
                data: CstExprData::Block {
                    params,
                    param_count,
                    return_type,
                    body: body.map(Box::new),
                    is_async,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }

        Some(CstExpr {
            kind: CstExprKind::Block,
            expr_type: None,
            line: bl_line,
            col: bl_col,
            data: CstExprData::Block {
                params,
                param_count,
                return_type,
                body: None,
                is_async,
            },

            end_line: self.previous.end_line,
            end_col: self.previous.end_col,
        })
    }

    /// C11 6.5.1 generic selection:
    /// `_Generic ( assignment-expression , generic-assoc-list )`.
    /// The `_Generic` keyword has already been consumed; the cursor sits on
    /// `(`. The construct is carried through to the generated C, which performs
    /// the type-based selection — tuzoc never evaluates the controlling
    /// expression (it must not be evaluated anyway, 6.5.1p3).
    fn parse_generic_selection(&mut self, line: usize, col: usize) -> Option<CstExpr> {
        if !self.match_token(TokenKind::LParen) {
            self.error_at(&self.current.clone(), i18n::expected_generic_open());
            return None;
        }
        let control = self.parse_assignment()?;
        if !self.match_token(TokenKind::Comma) {
            self.error_at(&self.current.clone(), i18n::expected_generic_comma());
        }
        let mut assocs: Vec<CstGenericAssoc> = Vec::new();
        let mut default_tok: Option<Token> = None;
        // Exact duplicate type-names are rejected here (Clang: "type 'X' in
        // generic association compatible with previously specified type").
        // Full C type compatibility (typedef aliases, `signed int` vs `int`)
        // stays with the C compiler on the generated code.
        let mut seen_types: Vec<String> = Vec::new();
        loop {
            let assoc_tok = self.current.clone();
            let type_name = if self.check_keyword(KeywordKind::Default) {
                self.advance();
                if let Some(prev) = &default_tok {
                    let msg = format!(
                        "duplicate default generic association (previous default at line {})",
                        prev.line
                    );
                    self.error_at(&assoc_tok, &msg);
                } else {
                    default_tok = Some(assoc_tok.clone());
                }
                None
            } else {
                let type_start = self.current.start;
                let ty = match self.parse_type_full() {
                    Some(t) => t,
                    None => {
                        self.error_at(&assoc_tok, i18n::expected_generic_association());
                        return None;
                    }
                };
                let type_end = self.previous.start + self.previous.length;
                let text = self.source[type_start.min(type_end)..type_end]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if seen_types.iter().any(|s| *s == text) {
                    self.error_at(
                        &assoc_tok,
                        &format!(
                            "type '{}' in generic association compatible with previously specified type '{}'",
                            text, text
                        ),
                    );
                }
                seen_types.push(text);
                Some(ty)
            };
            if !self.match_token(TokenKind::Colon) {
                self.error_at(&self.current.clone(), i18n::expected_generic_colon());
            }
            let expr = self.parse_assignment()?;
            assocs.push(CstGenericAssoc { type_name, expr });
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        self.consume(TokenKind::RParen, i18n::expected_generic_close());
        Some(CstExpr {
            kind: CstExprKind::Generic,
            expr_type: None,
            line,
            col,
            data: CstExprData::Generic {
                control: Box::new(control),
                assocs,
            },
            end_line: self.previous.end_line,
            end_col: self.previous.end_col,
        })
    }

    fn parse_postfix(&mut self) -> Option<CstExpr> {
        let (pf_line, pf_col) = (self.current.line, self.current.column);
        let mut expr = self.parse_primary()?;
        loop {
            // Namespace qualifier: expr::name (e.g. Engine::Core::WeaponSystem)
            if self.match_token(TokenKind::ColonColon) {
                if self.current.kind == TokenKind::Identifier
                    || (self.current.kind == TokenKind::Keyword
                        && matches!(
                            self.current.keyword,
                            KeywordKind::Id
                                | KeywordKind::Class
                                | KeywordKind::Sel
                                | KeywordKind::Instancetype
                        ))
                {
                    let name = self.current_text().to_string();
                    self.advance();
                    // Build qualified name from the previous expression + :: + name
                    let prev_name = match &expr.data {
                        CstExprData::Ident(s) => s.clone(),
                        _ => String::new(),
                    };
                    let qualified = if prev_name.is_empty() {
                        name
                    } else {
                        format!("{}::{}", prev_name, name)
                    };
                    expr = CstExpr {
                        kind: CstExprKind::Ident,
                        expr_type: None,
                        line: expr.line,
                        col: expr.col,
                        data: CstExprData::Ident(qualified),

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    };
                    continue; // Check for more :: qualifiers
                } else {
                    break;
                }
            }
            // Dot access: expr.property
            if self.match_token(TokenKind::Dot) {
                // The member name is any name token: a struct field may be
                // spelled with a keyword that degrades to an identifier
                // (`retain`, `copy`, `_cmd`, …) — the generated-C vtable
                // dispatch does exactly `->retain`. Class/Sel/Instancetype are
                // kept explicitly (is_name_token does not cover them).
                if self.is_name_token()
                    || (self.current.kind == TokenKind::Keyword
                        && matches!(
                            self.current.keyword,
                            KeywordKind::Class | KeywordKind::Sel | KeywordKind::Instancetype
                        ))
                {
                    let prop = self.current_text().to_string();
                    self.advance();
                    expr = CstExpr {
                        kind: CstExprKind::DotAccess,
                        expr_type: None,
                        line: expr.line,
                        col: expr.col,
                        data: CstExprData::Dot {
                            object: Box::new(expr),
                            property: prop,
                        },

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    };
                } else {
                    break;
                }
            }
            // Subscript: expr[key] — unless the brackets hold a message send,
            // which is the common shape after a statement that forgot its `;`
            // (see `bracket_opens_a_message_send`).
            else if self.check(TokenKind::LBracket) && !self.bracket_opens_a_message_send() {
                let open = self.inlay_opener(TokenKind::LBracket);
                self.advance();
                // `[` consumed, so an index is required: `a[]` is a hole, and
                // the synthesized 0 must never stand in silently (the old fill
                // made `a[] = 1;` mean `a[0] = 1;`). The synthesized node stays
                // as the recovery fill.
                let key = self.required_expression(|p| p.parse_expression());
                self.consume_inlay_closer(open, TokenKind::RBracket, i18n::expected_token("']'"));
                expr = CstExpr {
                    kind: CstExprKind::Subscript,
                    expr_type: None,
                    line: expr.line,
                    col: expr.col,
                    data: CstExprData::Subscript {
                        object: Box::new(expr),
                        key: Box::new(key.unwrap_or_else(|| CstExpr {
                            kind: CstExprKind::Integer,
                            expr_type: None,
                            line: 0,
                            col: 0,
                            data: CstExprData::Integer(0),
                            end_line: self.previous.end_line,
                            end_col: self.previous.end_col,
                        })),
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                };
            }
            // Arrow access: expr->property — member name is any name token,
            // see the Dot branch above for why keyword-spelled fields matter.
            else if self.match_token(TokenKind::Arrow) {
                if self.is_name_token()
                    || (self.current.kind == TokenKind::Keyword
                        && matches!(
                            self.current.keyword,
                            KeywordKind::Class | KeywordKind::Sel | KeywordKind::Instancetype
                        ))
                {
                    let prop = self.current_text().to_string();
                    self.advance();
                    expr = CstExpr {
                        kind: CstExprKind::Arrow,
                        expr_type: None,
                        line: expr.line,
                        col: expr.col,
                        data: CstExprData::Arrow {
                            object: Box::new(expr),
                            property: prop,
                        },

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    };
                } else {
                    break;
                }
            }
            // Function call: expr(args)
            else if self.match_token(TokenKind::LParen) {
                let mut args = Vec::new();
                let offsetof =
                    matches!(&expr.data, CstExprData::Ident(name) if name == "__builtin_offsetof");
                let allows_type_arg = matches!(&expr.data, CstExprData::Ident(name)
                    if name.starts_with("__builtin_") && name != "__builtin___CFStringMakeConstantString" || name == "va_arg");
                // A consumed comma means one more argument is required — the C
                // argument list has no trailing form, so `f(1,)` leaves the
                // list one argument short and must report, not exit quietly.
                let mut after_comma = false;
                while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                    // Type arguments for builtins like `__builtin_offsetof(struct Pt, y)`,
                    // `__builtin_types_compatible_p(int, long)`, `va_arg(ap, int)`.
                    if allows_type_arg
                        && (!offsetof || args.is_empty())
                        && self.is_builtin_type_arg_start()
                    {
                        if let Some(ty) = self.parse_type_full() {
                            args.push(CstExpr {
                                kind: CstExprKind::TypeLiteral,
                                expr_type: None,
                                line: pf_line,
                                col: pf_col,
                                data: CstExprData::TypeLiteral(ty),

                                end_line: self.previous.end_line,
                                end_col: self.previous.end_col,
                            });
                            after_comma = self.match_token(TokenKind::Comma);
                            if !after_comma {
                                break;
                            }
                            continue;
                        }
                    }
                    if let Some(a) = self.parse_assignment() {
                        args.push(a);
                    } else {
                        // `(` was consumed, so an empty slot is a missing
                        // argument, not a legal omission.
                        self.report_missing_expression();
                    }
                    after_comma = self.match_token(TokenKind::Comma);
                    if !after_comma {
                        break;
                    }
                }
                if after_comma {
                    self.report_missing_expression();
                }
                self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                expr = CstExpr {
                    kind: CstExprKind::Call,
                    expr_type: None,
                    line: expr.line,
                    col: expr.col,
                    data: CstExprData::Call {
                        callee: Box::new(expr),
                        args,
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                };
            }
            // Postfix ++/--
            else if self.match_token(TokenKind::Incr) {
                expr = CstExpr {
                    kind: CstExprKind::Unary,
                    expr_type: None,
                    line: expr.line,
                    col: expr.col,
                    data: CstExprData::Unary {
                        op: 1, // ++
                        operand: Box::new(expr),
                        is_postfix: true,
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                };
            } else if self.match_token(TokenKind::Decr) {
                expr = CstExpr {
                    kind: CstExprKind::Unary,
                    expr_type: None,
                    line: expr.line,
                    col: expr.col,
                    data: CstExprData::Unary {
                        op: 2, // --
                        operand: Box::new(expr),
                        is_postfix: true,
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                };
            } else {
                break;
            }
        }
        Some(expr)
    }

    fn parse_unary(&mut self) -> Option<CstExpr> {
        let (un_line, un_col) = (self.current.line, self.current.column);
        if self.match_token(TokenKind::Incr) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 1,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Decr) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 2,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Star) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 3,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Ampersand) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 4,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Minus) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 5,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Plus) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 6,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Tilde) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 7,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        if self.match_token(TokenKind::Exclam) {
            let operand = self.parse_unary()?;
            return Some(CstExpr {
                kind: CstExprKind::Unary,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Unary {
                    op: 8,
                    operand: Box::new(operand),
                    is_postfix: false,
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        // sizeof / sizeof(type)
        if self.match_keyword(KeywordKind::Sizeof) {
            if self.match_token(TokenKind::LParen) {
                let saved = self.current.clone();
                // Only attempt a type when the next token can actually start one
                // (builtin type keyword, or a registered type name). Otherwise
                // `sizeof(a[0])` would let parse_type_full chew `a` and a `]`
                // would be left over for the expression path.
                let looks_like_type = match &self.current.kind {
                    TokenKind::Identifier => self.is_type_name(&self.current_text()),
                    TokenKind::Keyword
                        if matches!(
                            self.current.keyword,
                            KeywordKind::Typeof | KeywordKind::TypeofUnqual
                        ) =>
                    {
                        true
                    }
                    TokenKind::Keyword => matches!(
                        self.current_text(),
                        "struct"
                            | "union"
                            | "enum"
                            | "void"
                            | "char"
                            | "short"
                            | "int"
                            | "long"
                            | "float"
                            | "double"
                            | "signed"
                            | "unsigned"
                            | "bool"
                            | "_Bool"
                            | "_BitInt"
                            | "const"
                            | "volatile"
                            | "id"
                            | "Class"
                            | "SEL"
                            | "instancetype"
                    ),
                    _ => false,
                };
                if looks_like_type {
                    // Could be sizeof(type) or sizeof(expr). If this turns out not
                    // to be a real type, fall through to the expression path below
                    // (which restores the outer `saved` — same position, nothing
                    // was consumed before the attempt).
                    if let Some(ty) = self.parse_type_full() {
                        if self.match_token(TokenKind::RParen) {
                            // Only accept as sizeof(type) if it's a real type (struct, or known type name)
                            let is_real_type = ty.is_array
                                || ty.typeof_type.is_some()
                                || ty.typeof_expr.is_some()
                                || ty.is_struct
                                || ty.is_bitint
                                || matches!(
                                    ty.prim,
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
                                        | TypePrim::Class
                                        | TypePrim::Sel
                                        | TypePrim::Instancetype
                                )
                                || (ty.prim == TypePrim::Named
                                    && ty.name.as_ref().map_or(false, |n| self.is_type_name(n)));
                            if is_real_type {
                                return Some(CstExpr {
                                    kind: CstExprKind::Sizeof,
                                    expr_type: None,
                                    line: un_line,
                                    col: un_col,
                                    data: CstExprData::Sizeof {
                                        type_expr: ty,
                                        expr: None,
                                    },

                                    end_line: self.previous.end_line,
                                    end_col: self.previous.end_col,
                                });
                            }
                            // Simple identifier that is not a known type, or a
                            // compound operand like `a[0]` / `s.field` — parse_type_full
                            // already consumed part of it, so reset to just after the
                            // `(` and parse the whole thing as an expression.
                        }
                    }
                }
                // Not a type (or the operand can't start one), parse as
                // expression. `saved` was taken *after* the `(` was consumed, so
                // the cursor already sits on the first token of the operand —
                // advancing here would skip it.
                self.current = saved;
                let expr = self.parse_expression();
                self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                return expr.map(|e| CstExpr {
                    kind: CstExprKind::Sizeof,
                    expr_type: None,
                    line: un_line,
                    col: un_col,
                    data: CstExprData::Sizeof {
                        type_expr: CstType::new(TypePrim::Void),
                        expr: Some(Box::new(e)),
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
            // Paren-less form: `sizeof expr` (C99 §6.5.3). The paren path above
            // already returned; here the operand is a unary expression.
            let operand = self.parse_unary();
            return operand.map(|e| CstExpr {
                kind: CstExprKind::Sizeof,
                expr_type: None,
                line: un_line,
                col: un_col,
                data: CstExprData::Sizeof {
                    type_expr: CstType::new(TypePrim::Void),
                    expr: Some(Box::new(e)),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        // __alignof__ / __alignof(type)
        if self.match_keyword(KeywordKind::Alignof) {
            if self.match_token(TokenKind::LParen) {
                if let Some(ty) = self.parse_type_full() {
                    self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                    return Some(CstExpr {
                        kind: CstExprKind::Alignof,
                        expr_type: None,
                        line: un_line,
                        col: un_col,
                        data: CstExprData::Alignof(ty),

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    });
                }
            }
        }
        self.parse_postfix()
    }

    fn parse_multiplicative(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_unary()?;
        let ops = [TokenKind::Star, TokenKind::Slash, TokenKind::Percent];
        while let Some(op) = ops.iter().find(|o| self.match_token(**o)) {
            let right = self.required_expression(|p| p.parse_unary())?;
            let op_val = match op {
                TokenKind::Star => 1,
                TokenKind::Slash => 2,
                TokenKind::Percent => 3,
                _ => 0,
            };
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: op_val,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_additive(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_multiplicative()?;
        let ops = [TokenKind::Plus, TokenKind::Minus];
        while let Some(op) = ops.iter().find(|o| self.match_token(**o)) {
            let right = self.required_expression(|p| p.parse_multiplicative())?;
            let op_val = match op {
                TokenKind::Plus => 4,
                TokenKind::Minus => 5,
                _ => 0,
            };
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: op_val,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_shift(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_additive()?;
        let ops = [TokenKind::LShift, TokenKind::RShift];
        while let Some(op) = ops.iter().find(|o| self.match_token(**o)) {
            let right = self.required_expression(|p| p.parse_additive())?;
            let op_val = match op {
                TokenKind::LShift => 6,
                TokenKind::RShift => 7,
                _ => 0,
            };
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: op_val,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_relational(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_shift()?;
        let ops = [
            TokenKind::Less,
            TokenKind::Greater,
            TokenKind::Leq,
            TokenKind::Geq,
        ];
        while let Some(op) = ops.iter().find(|o| self.match_token(**o)) {
            let right = self.required_expression(|p| p.parse_shift())?;
            let op_val = match op {
                TokenKind::Less => 8,
                TokenKind::Greater => 9,
                TokenKind::Leq => 10,
                TokenKind::Geq => 11,
                _ => 0,
            };
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: op_val,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_equality(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_relational()?;
        let ops = [TokenKind::Eq, TokenKind::Neq];
        while let Some(op) = ops.iter().find(|o| self.match_token(**o)) {
            let right = self.required_expression(|p| p.parse_relational())?;
            let op_val = match op {
                TokenKind::Eq => 12,
                TokenKind::Neq => 13,
                _ => 0,
            };
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: op_val,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_bitwise_and(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_equality()?;
        while self.match_token(TokenKind::Ampersand) {
            let right = self.required_expression(|p| p.parse_equality())?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 14,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_bitwise_xor(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_bitwise_and()?;
        while self.match_token(TokenKind::Caret) {
            let right = self.required_expression(|p| p.parse_bitwise_and())?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 15,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_bitwise_or(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_bitwise_xor()?;
        while self.match_token(TokenKind::Pipe) {
            let right = self.required_expression(|p| p.parse_bitwise_xor())?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 16,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_logical_and(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_bitwise_or()?;
        while self.match_token(TokenKind::LogicalAnd) {
            let right = self.required_expression(|p| p.parse_bitwise_or())?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 17,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_logical_or(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_logical_and()?;
        while self.match_token(TokenKind::LogicalOr) {
            let right = self.required_expression(|p| p.parse_logical_and())?;
            expr = CstExpr {
                kind: CstExprKind::Binary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Binary {
                    op: 18,
                    left: Box::new(expr),
                    right: Box::new(right),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    fn parse_conditional(&mut self) -> Option<CstExpr> {
        let mut expr = self.parse_logical_or()?;
        if self.match_token(TokenKind::Question) {
            let true_expr = self.required_expression(|p| p.parse_expression())?;
            self.consume(TokenKind::Colon, i18n::expected_token("':'"));
            let false_expr = self.required_expression(|p| p.parse_conditional())?;
            expr = CstExpr {
                kind: CstExprKind::Ternary,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                data: CstExprData::Ternary {
                    cond: Box::new(expr),
                    true_expr: Box::new(true_expr),
                    false_expr: Box::new(false_expr),
                },

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            };
        }
        Some(expr)
    }

    /// An operator or keyword before this parse has already been consumed, so
    /// an empty result is a *missing expression*, not a legal omission (empty
    /// is only legal before an operator, where callers guard with lookahead).
    /// Reports clang's `expected_expression` on the unexpected token. The parse
    /// runs through the closure — not `self.parse_x()` in the argument — so the
    /// receiver borrow and the parse borrow never overlap.
    fn required_expression<F>(&mut self, parse: F) -> Option<CstExpr>
    where
        F: FnOnce(&mut Self) -> Option<CstExpr>,
    {
        match parse(self) {
            Some(expr) => Some(expr),
            None => {
                self.report_missing_expression();
                None
            }
        }
    }

    /// The report half of [`Self::required_expression`], for the sites that
    /// obtain the expression some other way and need only the diagnostic.
    /// No-op while panic mode holds, so a nested failure is never reported
    /// twice.
    fn report_missing_expression(&mut self) {
        let token = self.current.clone();
        self.error_at(&token, i18n::expected_expression());
    }

    fn parse_assignment(&mut self) -> Option<CstExpr> {
        let expr = self.parse_conditional()?;
        let assign_ops = [
            TokenKind::Assign,
            TokenKind::PlusAssign,
            TokenKind::MinusAssign,
            TokenKind::StarAssign,
            TokenKind::SlashAssign,
            TokenKind::PercentAssign,
            TokenKind::AndAssign,
            TokenKind::OrAssign,
            TokenKind::XorAssign,
            TokenKind::LShiftAssign,
            TokenKind::RShiftAssign,
        ];
        for &op in &assign_ops {
            if self.match_token(op) {
                let value = self.required_expression(|p| p.parse_assignment())?;
                if op == TokenKind::Assign {
                    return Some(CstExpr {
                        kind: CstExprKind::Assign,
                        expr_type: None,
                        line: expr.line,
                        col: expr.col,
                        data: CstExprData::Assign {
                            target: Box::new(expr),
                            value: Box::new(value),
                        },

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    });
                }
                let op_val = match op {
                    TokenKind::PlusAssign => 100,
                    TokenKind::MinusAssign => 101,
                    TokenKind::StarAssign => 102,
                    TokenKind::SlashAssign => 103,
                    TokenKind::PercentAssign => 104,
                    TokenKind::AndAssign => 105,
                    TokenKind::OrAssign => 106,
                    TokenKind::XorAssign => 107,
                    TokenKind::LShiftAssign => 108,
                    TokenKind::RShiftAssign => 109,
                    _ => 0,
                };
                return Some(CstExpr {
                    kind: CstExprKind::Binary,
                    expr_type: None,
                    line: expr.line,
                    col: expr.col,
                    data: CstExprData::Binary {
                        op: op_val,
                        left: Box::new(expr),
                        right: Box::new(value),
                    },

                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
            }
        }
        Some(expr)
    }

    pub fn parse_standalone_constant_expression(&mut self) -> Option<CstExpr> {
        let expr = self.parse_conditional()?;
        (!self.has_error() && self.check(TokenKind::Eof)).then_some(expr)
    }

    fn parse_expression(&mut self) -> Option<CstExpr> {
        let expr = self.parse_assignment()?;
        if self.match_token(TokenKind::Comma) {
            let line = expr.line;
            let col = expr.col;
            let mut exprs = vec![expr];
            loop {
                // A comma was consumed, so an operand is required: the comma
                // *operator* has no trailing form (`(1, );` is a hole), while
                // the lists that do allow a trailing comma — initializer
                // lists, enum members, case values — are parsed elsewhere.
                exprs.push(self.required_expression(|p| p.parse_assignment())?);
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            return Some(CstExpr {
                kind: CstExprKind::Comma,
                expr_type: None,
                line,
                col,
                data: CstExprData::Comma(exprs),

                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
        }
        Some(expr)
    }

    // ─── Statement parsing ──────────────────────────────────────────────

    /// Does the `[` the parser is looking at open a **message send** rather than
    /// a subscript?
    ///
    /// `[receiver selector]` is the dominant bracketed form in Tuzo. After a
    /// statement that forgot its `;`, the next line's send would otherwise be
    /// read as `expr[…]`, and the cascade it produces — "expected ']' after
    /// subscript" on the *next* line plus a missing-`;` error reported at a stale
    /// token — buries the mistake the user actually made. clang reports just the
    /// missing `;`, on the line missing it, at the end of the statement.
    ///
    /// Two adjacent words inside the brackets are never a valid subscript key, so
    /// only that shape is left to the statement level. The scan reads the source
    /// text (the parser has a single-token lookahead): everything else — `[0]`,
    /// `[i + 1]`, `[f(x)]`, `[b[0]]`, a string, a comment — keeps the subscript
    /// path exactly as before.
    fn bracket_opens_a_message_send(&self) -> bool {
        let is_word_start = |c: char| c.is_alphabetic() || c == '_' || c == '$';
        let is_word_char = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let mut chars = self.source[self.current.start + self.current.length..]
            .chars()
            .peekable();
        let skip_space = |chars: &mut std::iter::Peekable<std::str::Chars>| {
            while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
                chars.next();
            }
        };
        // The receiver.
        skip_space(&mut chars);
        if !matches!(chars.peek(), Some(&c) if is_word_start(c)) {
            return false;
        }
        while matches!(chars.peek(), Some(&c) if is_word_char(c)) {
            chars.next();
        }
        // A second word right after it: a selector.
        skip_space(&mut chars);
        matches!(chars.peek(), Some(&c) if is_word_start(c))
    }

    fn parse_expression_statement(&mut self) -> Option<CstStmt> {
        // No expression at all means recovery landed mid-expression (on a `]`, a
        // stray word, …). Reporting a missing `;` here would point at the
        // *previous* token — an earlier statement — which is how one real error
        // used to surface twice at one position. The caller resynchronizes.
        let expr = self.parse_expression()?;
        self.consume(TokenKind::Semicolon, i18n::expected_expression_semicolon());
        Some(CstStmt {
            kind: CstStmtKind::Expr,
            line: expr.line,
            column: expr.col,
            data: CstStmtData::Expr(expr),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    // ─── Inline assembly ────────────────────────────────────────────────────

    /// Consume a GNU asm label after a declarator: `__asm("literal")` (also
    /// spelled `asm` / `__asm__`). The payload is one or more adjacent string
    /// literals (`"_" "wait"` as in Apple's `_time.h`). The label only affects
    /// the emitted symbol name; the C path re-emits it as written, and the TUIR
    /// path rejects it by name (C5a: `asm label`).
    fn parse_asm_label(&mut self) -> Option<String> {
        // Caller checked the keyword.
        self.advance();
        if !self.match_token(TokenKind::LParen) {
            self.error(i18n::expected_asm_label_open());
            return None;
        }
        if !self.check(TokenKind::String) {
            self.error(i18n::expected_asm_label_string());
            return None;
        }
        let mut label = String::new();
        while self.check(TokenKind::String) {
            self.advance();
            label.push_str(self.previous_text());
        }
        self.consume(TokenKind::RParen, i18n::expected_asm_label_close());
        (!label.is_empty()).then_some(label)
    }

    fn parse_asm_statement(&mut self) -> Option<CstStmt> {
        // `asm` keyword already consumed
        let line = self.previous.line;
        let column = self.previous.column;
        let (is_volatile, is_goto, template, outputs, inputs, clobbers, labels) =
            self.parse_asm_body()?;
        Some(CstStmt {
            kind: CstStmtKind::Asm,
            line,
            column,
            data: CstStmtData::Asm {
                is_volatile,
                is_goto,
                template,
                outputs,
                inputs,
                clobbers,
                labels,
            },

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_asm_body(
        &mut self,
    ) -> Option<(
        bool,
        bool,
        String,
        Vec<CstAsmOperand>,
        Vec<CstAsmOperand>,
        Vec<String>,
        Vec<String>,
    )> {
        let is_volatile = self.match_keyword(KeywordKind::Volatile);
        let has_goto = self.match_keyword(KeywordKind::Goto);
        self.consume(TokenKind::LParen, i18n::expected_token("'('"));
        let template = self.parse_asm_template()?;
        let mut outputs: Vec<CstAsmOperand> = Vec::new();
        let mut inputs: Vec<CstAsmOperand> = Vec::new();
        let mut clobbers: Vec<String> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        let mut sections = 0;
        loop {
            // A single `:` separates two sections. Two ADJACENT colons lex as
            // the namespace token `::`, which is TWO separators with an empty
            // section between them — `__asm__("" ::: "memory")` in
            // dispatch/base.h is the common clobber-only spelling.
            if self.match_token(TokenKind::ColonColon) {
                sections += 2;
            } else if self.match_token(TokenKind::Colon) {
                sections += 1;
            } else {
                break;
            }
            if self.check(TokenKind::Colon) || self.check(TokenKind::ColonColon) {
                continue;
            }
            if sections == 1 {
                outputs = self.parse_asm_operands()?;
            } else if sections == 2 {
                inputs = self.parse_asm_operands()?;
            } else if sections == 3 {
                clobbers = self.parse_asm_clobbers()?;
            } else if sections == 4 && has_goto {
                labels = self.parse_asm_labels()?;
            } else {
                break;
            }
        }
        self.consume(TokenKind::RParen, i18n::expected_token("')'"));
        self.consume(TokenKind::Semicolon, i18n::expected_asm_semicolon());
        Some((
            is_volatile,
            has_goto,
            template,
            outputs,
            inputs,
            clobbers,
            labels,
        ))
    }

    fn parse_asm_template(&mut self) -> Option<String> {
        if !self.check(TokenKind::String) {
            self.error(i18n::expected_asm_template());
            return None;
        }
        let mut template = String::new();
        while self.check(TokenKind::String) {
            self.advance();
            template.push_str(self.previous_text());
        }
        Some(template)
    }

    fn parse_asm_operands(&mut self) -> Option<Vec<CstAsmOperand>> {
        let mut ops = Vec::new();
        loop {
            ops.push(self.parse_asm_operand()?);
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        Some(ops)
    }

    fn parse_asm_operand(&mut self) -> Option<CstAsmOperand> {
        let name = if self.match_token(TokenKind::LBracket) {
            let n = if self.current.kind == TokenKind::Identifier {
                let n = self.current_text().to_string();
                self.advance();
                n
            } else {
                String::new()
            };
            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
            if n.is_empty() {
                None
            } else {
                Some(n)
            }
        } else {
            None
        };
        if !self.check(TokenKind::String) {
            self.error(i18n::expected_asm_constraint());
            return None;
        }
        self.advance();
        let constraint = self.previous_text().to_string();
        self.consume(TokenKind::LParen, i18n::expected_token("'('"));
        let expr = match self.parse_expression() {
            Some(e) => e,
            None => {
                self.error(i18n::expected_asm_operand_expr());
                return None;
            }
        };
        self.consume(TokenKind::RParen, i18n::expected_token("')'"));
        Some(CstAsmOperand {
            name,
            constraint,
            expr: Box::new(expr),
        })
    }

    fn parse_asm_clobbers(&mut self) -> Option<Vec<String>> {
        let mut cl = Vec::new();
        // Empty clobber section: the caller consumed the section's `:`, and a
        // well-formed asm may leave the list empty (`asm("…" : "+r"(x) : : );`).
        // The next token is then `)` — not a string — so read nothing. (Only
        // the LAST section is ever parsed by the caller, so a non-string here
        // means "empty list", never a stray token from a later section.)
        if !self.check(TokenKind::String) {
            return Some(cl);
        }
        loop {
            self.advance();
            cl.push(self.previous_text().to_string());
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        Some(cl)
    }

    fn parse_asm_labels(&mut self) -> Option<Vec<String>> {
        let mut labels = Vec::new();
        loop {
            if self.current.kind == TokenKind::Identifier {
                labels.push(self.current_text().to_string());
                self.advance();
            } else {
                self.error(i18n::expected_asm_goto_label());
                return None;
            }
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        Some(labels)
    }

    fn parse_compound_statement(&mut self) -> Option<CstStmt> {
        // Capture the `{` position: the node is built after the closing brace,
        // where `self.previous` is `}`, so reading the start from `previous`
        // (as this used to) pointed the whole block at its own last line.
        let (start_line, start_col) = (self.current.line, self.current.column);
        self.consume(TokenKind::LBrace, i18n::expected_token("'{'"));
        self.block_depth += 1;
        self.scoped_type_names.push(Default::default());
        self.local_enum_consts.push(Default::default());
        self.constexpr_scope_stack
            .push(self.constexpr_consts.clone());
        let mut stmts = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            // Error recovery: a malformed statement must not swallow the rest of
            // the block. Stop at the next `;` or statement keyword, and keep the
            // `start` guard so a recovery point that is already current cannot
            // spin forever.
            let start = self.current.start;
            if let Some(s) = self.parse_statement() {
                stmts.push(s);
                // Same reasoning as the top-level loop: a statement that failed
                // on a missing ';' still returns Some, leaving panic_mode set,
                // which would suppress every later error in the block. Reset it
                // here without skipping — the parser is still positioned at the
                // start of the *next* statement in the common case.
                if self.panic_mode {
                    self.panic_mode = false;
                    if self.current.start == start
                        && !self.check(TokenKind::RBrace)
                        && !self.check(TokenKind::Eof)
                    {
                        self.advance();
                    }
                }
            } else {
                self.synchronize();
                if self.current.start == start
                    && !self.check(TokenKind::RBrace)
                    && !self.check(TokenKind::Eof)
                {
                    self.advance();
                }
            }
        }
        self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
        self.block_depth -= 1;
        self.scoped_type_names.pop();
        self.local_enum_consts.pop();
        if let Some(outer) = self.constexpr_scope_stack.pop() {
            self.constexpr_consts = outer;
        }
        Some(CstStmt {
            kind: CstStmtKind::Compound,
            line: start_line,
            column: start_col,
            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
            data: CstStmtData::Compound(stmts),
        })
    }

    fn parse_named_body(&mut self, name: &str) -> Option<CstStmt> {
        self.function_name_uses.push(None);
        let mut body = self.parse_compound_statement();
        let first_use = self.function_name_uses.pop().flatten();
        if let (Some(body), Some((line, col))) = (&mut body, first_use) {
            let CstStmtData::Compound(stmts) = &mut body.data else {
                unreachable!()
            };
            // Clang clang/lib/Sema/SemaExpr.cpp, BuildPredefinedExpr, models this as a const char array lvalue.
            let mut element = CstType::new(TypePrim::Char);
            element.is_const = true;
            let mut array = CstType::new(TypePrim::Named);
            array.subtype = Some(Box::new(element));
            array.is_array = true;
            array.array_size = (name.len() + 1) as _;
            stmts.insert(
                0,
                CstStmt {
                    kind: CstStmtKind::Decl,
                    line,
                    column: col,
                    end_line: 0,
                    end_column: 0,
                    data: CstStmtData::Decl(CstDecl {
                        kind: CstDeclKind::Variable,
                        line,
                        column: col,
                        end_line: 0,
                        end_column: 0,
                        name: Some("__tuzo_predefined_func".into()),
                        next: None,
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),
                        data: CstDeclData::Variable {
                            name_span: None,
                            var_type: Some(Box::new(array)),
                            initializer: Some(Box::new(CstExpr {
                                kind: CstExprKind::String,
                                expr_type: None,
                                line,
                                col,
                                end_line: 0,
                                end_col: 0,
                                data: CstExprData::String(name.into()),
                            })),
                            is_static: true,
                            is_extern: false,
                            is_const: true,
                            is_constexpr: false,
                            is_block_qual: false,
                            is_weak: false,
                        },
                    }),
                },
            );
        }
        body
    }

    fn lower_range_loop(
        var_type: Option<CstType>,
        var: CstExpr,
        name_span: Option<SourceSpan>,
        start: CstExpr,
        end: CstExpr,
        inclusive: bool,
        body: CstStmt,
        (line, col): (usize, usize),
    ) -> CstStmt {
        let cursor = format!("__tuzo_range_cursor_{line}_{col}");
        let limit = format!("__tuzo_range_limit_{line}_{col}");
        let done = format!("__tuzo_range_done_{line}_{col}");
        let expr = |kind, data| CstExpr {
            kind,
            data,
            line,
            col,
            expr_type: None,
            end_line: 0,
            end_col: 0,
        };
        let ident = |name: &str| expr(CstExprKind::Ident, CstExprData::Ident(name.into()));
        let binary = |op, left, right| {
            expr(
                CstExprKind::Binary,
                CstExprData::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            )
        };
        let unary = |op, operand| {
            expr(
                CstExprKind::Unary,
                CstExprData::Unary {
                    op,
                    operand: Box::new(operand),
                    is_postfix: false,
                },
            )
        };
        let stmt = |kind, data| CstStmt {
            kind,
            data,
            line,
            column: col,
            end_line: 0,
            end_column: 0,
        };
        let decl = |name, name_span, ty, init| {
            stmt(
                CstStmtKind::Decl,
                CstStmtData::Decl(CstDecl {
                    kind: CstDeclKind::Variable,
                    name: Some(name),
                    line,
                    column: col,
                    end_line: 0,
                    end_column: 0,
                    next: None,
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                    data: CstDeclData::Variable {
                        name_span,
                        var_type: Some(Box::new(ty)),
                        initializer: Some(Box::new(init)),
                        is_static: false,
                        is_extern: false,
                        is_const: false,
                        is_block_qual: false,
                        is_weak: false,
                        is_constexpr: false,
                    },
                }),
            )
        };
        let CstExprData::Ident(name) = &var.data else {
            unreachable!()
        };
        let mut cursor_type = var_type.clone().unwrap_or_else(|| {
            let mut ty = CstType::new(TypePrim::Named);
            ty.name = Some(format!("__typeof_unqual__({name})"));
            ty.typeof_expr = Some(Box::new(var.clone()));
            ty.typeof_unqual = true;
            ty
        });
        cursor_type.is_const = false;
        cursor_type.is_volatile = false;
        let mut stmts = vec![
            decl(cursor.clone(), None, cursor_type.clone(), start),
            decl(limit.clone(), None, cursor_type, end),
        ];
        let (cond, incr) = if inclusive {
            stmts.push(decl(
                done.clone(),
                None,
                CstType::new(TypePrim::Int),
                expr(CstExprKind::Integer, CstExprData::Integer(0)),
            ));
            let finished = expr(
                CstExprKind::Assign,
                CstExprData::Assign {
                    target: Box::new(ident(&done)),
                    value: Box::new(binary(12, ident(&cursor), ident(&limit))),
                },
            );
            // Advance by zero on the final iteration, including after continue at INT_MAX.
            let not_done = || {
                binary(
                    12,
                    ident(&done),
                    expr(CstExprKind::Integer, CstExprData::Integer(0)),
                )
            };
            let step = binary(100, ident(&cursor), not_done());
            (
                binary(17, not_done(), binary(10, ident(&cursor), ident(&limit))),
                expr(CstExprKind::Comma, CstExprData::Comma(vec![finished, step])),
            )
        } else {
            (
                binary(8, ident(&cursor), ident(&limit)),
                unary(1, ident(&cursor)),
            )
        };
        let binding = match var_type {
            Some(ty) => decl(name.clone(), name_span, ty, ident(&cursor)),
            None => {
                let mut assignment = expr(
                    CstExprKind::Assign,
                    CstExprData::Assign {
                        target: Box::new(var.clone()),
                        value: Box::new(ident(&cursor)),
                    },
                );
                assignment.line = var.line;
                assignment.col = var.col;
                assignment.end_line = var.end_line;
                assignment.end_col = var.end_col;
                stmt(CstStmtKind::Expr, CstStmtData::Expr(assignment))
            }
        };
        let (body_line, body_col, end_line, end_column) =
            (body.line, body.column, body.end_line, body.end_column);
        let body = CstStmt {
            line: body_line,
            column: body_col,
            end_line,
            end_column,
            ..stmt(
                CstStmtKind::Compound,
                CstStmtData::Compound(vec![binding, body]),
            )
        };
        stmts.push(stmt(
            CstStmtKind::For,
            CstStmtData::For {
                init: None,
                cond: Some(Box::new(cond)),
                incr: Some(Box::new(incr)),
                body: Box::new(body),
            },
        ));
        stmt(CstStmtKind::Compound, CstStmtData::Compound(stmts))
    }

    fn parse_statement(&mut self) -> Option<CstStmt> {
        let (stmt_line, stmt_col) = (self.current.line, self.current.column);
        // C23 statement attributes (6.8): an attribute-declaration
        // (`[[fallthrough]];`) or an attribute-specifier-sequence prefixed to a
        // statement/label. A declaration (`[[deprecated]] int x;`) keeps its
        // attributes on the declaration node itself.
        if self.at_c23_attribute_specifier() {
            let opener = self.current.clone();
            let attributes = self.parse_c23_attribute_specifiers();
            let unfinished_empty_list = attributes.len() == 1
                && attributes[0].items.is_empty()
                && matches!(self.current.kind, TokenKind::RBrace | TokenKind::Eof);
            if unfinished_empty_list {
                self.error_at(&opener, i18n::unfinished_empty_bracket_list());
            }
            if unfinished_empty_list || self.match_token(TokenKind::Semicolon) {
                return Some(CstStmt {
                    kind: CstStmtKind::Attributed,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::Attributed {
                        attributes,
                        statement: None,
                    },
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            if self.is_declaration_start() {
                if let Some(mut d) = self.parse_declaration() {
                    d.std_attributes.splice(0..0, attributes);
                    return Some(CstStmt {
                        kind: CstStmtKind::Decl,
                        line: d.line,
                        column: d.column,
                        data: CstStmtData::Decl(d),
                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
            }
            if let Some(inner) = self.parse_statement() {
                let (end_line, end_column) = (inner.end_line, inner.end_column);
                return Some(CstStmt {
                    kind: CstStmtKind::Attributed,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::Attributed {
                        attributes,
                        statement: Some(Box::new(inner)),
                    },
                    end_line,
                    end_column,
                });
            }
            return None;
        }
        // `#pragma mark ...` pass-through — kept at its source position.
        if self.current.kind == TokenKind::Keyword && self.current.keyword == KeywordKind::Pragma {
            if let Some(d) = self.parse_raw_pragma_decl() {
                return Some(CstStmt {
                    kind: CstStmtKind::Decl,
                    line: d.line,
                    column: d.column,
                    data: CstStmtData::Decl(d),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
        }
        // Label: `ident:` at statement start (used by asm goto and plain C goto)
        if self.current.kind == TokenKind::Identifier {
            let after = self.current.start + self.current.length;
            let rest = &self.source[after..];
            let trimmed = rest.trim_start();
            if trimmed.starts_with(':') && !trimmed.starts_with("::") {
                let label = self.current_text().to_string();
                let line = self.current.line;
                let column = self.current.column;
                self.advance();
                self.consume(TokenKind::Colon, i18n::expected_token("':'"));
                return Some(CstStmt {
                    kind: CstStmtKind::Label,
                    line,
                    column,
                    data: CstStmtData::Label(label),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
        }
        // Jump statements
        if self.match_keyword(KeywordKind::Return) {
            // Capture the keyword's own position NOW: parsing the expression
            // and consuming ';' advance `previous`, and diagnostics for this
            // statement must point at `return`, not the trailing ';'.
            let (kw_line, kw_col) = (self.previous.line, self.previous.column);
            let expr = if !self.check(TokenKind::Semicolon) && !self.check(TokenKind::RBrace) {
                self.parse_expression()
            } else {
                None
            };
            self.consume(TokenKind::Semicolon, i18n::expected_return_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Return,
                line: kw_line,
                column: kw_col,
                data: CstStmtData::Return(expr.map(Box::new)),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Break) {
            let (kw_line, kw_col) = (self.previous.line, self.previous.column);
            self.consume(TokenKind::Semicolon, i18n::expected_break_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Break,
                line: kw_line,
                column: kw_col,
                data: CstStmtData::Return(None),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Continue) {
            let (kw_line, kw_col) = (self.previous.line, self.previous.column);
            self.consume(TokenKind::Semicolon, i18n::expected_continue_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Continue,
                line: kw_line,
                column: kw_col,
                data: CstStmtData::Return(None),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Goto) {
            let label = if self.current.kind == TokenKind::Identifier {
                let l = self.current_text().to_string();
                self.advance();
                l
            } else {
                String::new()
            };
            self.consume(TokenKind::Semicolon, i18n::expected_goto_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Goto,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Goto(label),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::Asm) {
            return self.parse_asm_statement();
        }
        if self.match_keyword(KeywordKind::AtThrow) {
            let expr = if !self.check(TokenKind::Semicolon) {
                self.parse_expression()
            } else {
                None
            };
            self.consume(TokenKind::Semicolon, i18n::expected_throw_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Throw,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Throw(expr.map(Box::new)),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        // `@throws` in statement position is a misuse — the exception
        // annotation is a declaration tail (`- (void)f throws(...);`), not a
        // statement (and the @ spelling itself was removed). Point the user
        // at `@throw` for raising and at the bare annotation spelling.
        if self.check_keyword(KeywordKind::AtThrows) {
            self.error("'@throws' was removed and is not a statement anyway — annotate a declaration with bare 'throws' or 'throws(<type>)' before ';' or '{'; use '@throw <expr>' to raise an exception");
            // Consume the annotation for error recovery.
            self.advance();
            if self.match_token(TokenKind::LParen) {
                let _ = self.parse_type_full();
                self.consume(TokenKind::RParen, i18n::expected_throws_close());
            }
            return None;
        }

        // Compound statement
        if self.check(TokenKind::LBrace) {
            return self.parse_compound_statement();
        }

        // If
        if self.match_keyword(KeywordKind::If) {
            self.consume(TokenKind::LParen, i18n::expected_if_open());
            let cond = self.parse_expression().unwrap_or_else(|| CstExpr {
                kind: CstExprKind::Integer,
                expr_type: None,
                line: 0,
                col: 0,
                data: CstExprData::Integer(0),
                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            let then_branch = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            let else_branch = if self.match_keyword(KeywordKind::Else) {
                self.parse_statement().map(Box::new)
            } else {
                None
            };
            return Some(CstStmt {
                kind: CstStmtKind::If,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::If {
                    cond: Box::new(cond),
                    then_branch,
                    else_branch,
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // While
        if self.match_keyword(KeywordKind::While) {
            self.consume(TokenKind::LParen, i18n::expected_while_open());
            let cond = self.parse_expression().unwrap_or_else(|| CstExpr {
                kind: CstExprKind::Integer,
                expr_type: None,
                line: 0,
                col: 0,
                data: CstExprData::Integer(0),
                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::While,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::While {
                    cond: Box::new(cond),
                    body,
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // Do-while
        if self.match_keyword(KeywordKind::Do) {
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            self.consume_keyword(KeywordKind::While, i18n::expected_token("'while'"));
            self.consume(TokenKind::LParen, i18n::expected_while_open());
            let cond = self.parse_expression().unwrap_or_else(|| CstExpr {
                kind: CstExprKind::Integer,
                expr_type: None,
                line: 0,
                col: 0,
                data: CstExprData::Integer(0),
                end_line: self.previous.end_line,
                end_col: self.previous.end_col,
            });
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            self.consume(TokenKind::Semicolon, i18n::expected_do_while_semicolon());
            return Some(CstStmt {
                kind: CstStmtKind::Do,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Do {
                    body,
                    cond: Box::new(cond),
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // For / For-in
        if self.match_keyword(KeywordKind::For) {
            let open = self.inlay_opener(TokenKind::LParen);
            self.consume(TokenKind::LParen, i18n::expected_for_open());
            if let Some(is_range) = self.scan_for_in_header() {
                let bare_binding = self.is_name_token() && {
                    let mut lexer = Lexer::with_dialect(self.source, self.lexer.c23);
                    lexer.restore_pos(self.lexer.save_pos());
                    lexer.next_token().text(self.source) == "in"
                };
                let binding_start = self.current.clone();
                let var_type = if bare_binding {
                    None
                } else {
                    Some(self.parse_type_full()?)
                };
                let inferred_binding = var_type
                    .as_ref()
                    .is_some_and(|ty| ty.name.as_deref() == Some("auto"));
                if inferred_binding && self.pure_c {
                    self.error("'auto' for-in bindings require Tuzo");
                    return None;
                }
                if inferred_binding && !is_range && !self.tuir_auto_for_in {
                    self.error(
                        "'auto' collection for-in bindings require Tuzo with the LLVM backend",
                    );
                    return None;
                }
                if inferred_binding
                    && var_type.as_ref().is_some_and(|ty| {
                        ty.is_pointer
                            || ty.is_const
                            || ty.is_volatile
                            || ty.is_restrict
                            || ty.is_atomic
                            || ty.is_atomic_type
                            || ty.is_unsigned
                            || ty.is_complex
                    })
                {
                    self.error("'auto' for-in bindings cannot have type modifiers");
                    return None;
                }
                let name_token = self.current.clone();
                let var_name_span = self.current_token_span();
                let var_name = if self.is_name_token() {
                    let n = self.current_text().to_string();
                    self.advance();
                    n
                } else {
                    self.error(i18n::expected_loop_variable());
                    String::new()
                };
                // `in` is a contextual keyword (see scan_for_in_header): the
                // scan already matched the token text `in` at depth 0, so
                // consume it as a plain identifier token.
                if self.current_text() != "in" {
                    self.error(i18n::expected_loop_in());
                    return None;
                }
                // Clang ParseStmt.cpp, ParseForStatement: locate the C99 declaration diagnostic on the first declaration token.
                if self.c89_mode && var_type.is_some() && !self.panic_mode {
                    self.error_at(
                        &binding_start,
                        "C89/C90 requires the for-in variable to be declared before the loop",
                    );
                    self.panic_mode = false;
                }
                let in_span = self.current_token_span();
                if let Some(ranges) = &mut self.inlay_suppression {
                    ranges.for_in_tokens.extend(in_span);
                    if var_type.is_some() {
                        ranges.for_in_bindings.extend(var_name_span);
                    }
                }
                let coll_line = self.current.line;
                let coll_col = self.current.column;
                let range_mode = self.lexer.range_bounds;
                self.lexer.range_bounds = is_range;
                self.advance();
                let iterable = self.parse_expression();
                let range = match self.current.kind {
                    TokenKind::Ellipsis | TokenKind::HalfOpenRange => {
                        let inclusive = self.check(TokenKind::Ellipsis);
                        self.advance();
                        let end = self.required_expression(|p| p.parse_expression());
                        Some((inclusive, end))
                    }
                    _ => None,
                };
                self.lexer.range_bounds = range_mode;
                if let Some((inclusive, end)) = range {
                    let start = iterable?;
                    let end = end?;
                    if var_type.as_ref().is_some_and(|ty| {
                        ty.name.as_deref() != Some("auto")
                            && (ty.is_pointer
                                || ty.is_complex
                                || ty.is_atomic
                                || ty.is_atomic_type
                                || !matches!(
                                    ty.prim,
                                    TypePrim::Char
                                        | TypePrim::Short
                                        | TypePrim::Int
                                        | TypePrim::Long
                                        | TypePrim::LongLong
                                        | TypePrim::Signed
                                        | TypePrim::Unsigned
                                ))
                    }) {
                        self.error("range loop variable requires a built-in integer type");
                        return None;
                    }
                    let var = CstExpr {
                        kind: CstExprKind::Ident,
                        expr_type: None,
                        line: name_token.line,
                        col: name_token.column,
                        end_line: name_token.end_line,
                        end_col: name_token.end_col,
                        data: CstExprData::Ident(var_name),
                    };
                    self.consume_inlay_closer(
                        open,
                        TokenKind::RParen,
                        i18n::expected_range_close(),
                    );
                    let body = self.parse_statement()?;
                    let mut range = Self::lower_range_loop(
                        var_type,
                        var,
                        var_name_span,
                        start,
                        end,
                        inclusive,
                        body,
                        (coll_line, coll_col),
                    );
                    range.line = stmt_line;
                    range.column = stmt_col;
                    range.end_line = self.previous.end_line;
                    range.end_column = self.previous.end_col;
                    return Some(range);
                }
                let collection = iterable.unwrap_or_else(|| CstExpr {
                    kind: CstExprKind::Integer,
                    expr_type: None,
                    line: 0,
                    col: 0,
                    data: CstExprData::Integer(0),
                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                });
                self.consume_inlay_closer(open, TokenKind::RParen, i18n::expected_token("')'"));
                let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                    Box::new(CstStmt {
                        kind: CstStmtKind::Compound,
                        line: 0,
                        column: 0,
                        data: CstStmtData::Compound(Vec::new()),
                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    })
                });
                return Some(CstStmt {
                    kind: CstStmtKind::ForIn,
                    line: stmt_line,
                    column: stmt_col,
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                    data: CstStmtData::ForIn {
                        binding_type: var_type.map(Box::new),
                        name_span: var_name_span,
                        var: Box::new(CstExpr {
                            kind: CstExprKind::Ident,
                            expr_type: None,
                            line: name_token.line,
                            col: name_token.column,
                            end_line: name_token.end_line,
                            end_col: name_token.end_col,
                            data: CstExprData::Ident(var_name),
                        }),
                        collection: Box::new(collection),
                        body,
                    },
                });
            }
            if self.inlay_suppression.is_some()
                && self.tuir_auto_for_in
                && !self.pure_c
                && !self.c89_mode
                && self.current_text() == "auto"
            {
                let mut lexer = Lexer::with_dialect(self.source, self.lexer.c23);
                lexer.restore_pos(self.lexer.save_pos());
                let name = lexer.next_token();
                let next = lexer.next_token();
                let partial_in =
                    next.kind == TokenKind::Identifier && next.text(self.source) == "i";
                if name.kind == TokenKind::Identifier
                    && (partial_in || matches!(next.kind, TokenKind::RParen | TokenKind::Eof))
                {
                    let end = if partial_in {
                        (next.end_line, next.end_col)
                    } else {
                        (next.line, next.column)
                    };
                    let span = self.source_map.as_ref().map(|map| {
                        map.span_from_node(
                            (name.end_line as u32, name.end_col as u32),
                            (end.0 as u32, end.1 as u32),
                        )
                    });
                    if let Some(ranges) = &mut self.inlay_suppression {
                        ranges.for_in_completion.extend(span);
                    }
                }
            }
            // Clang ParseStmt.cpp, ParseForStatement: the init declaration lives through the body only.
            self.scoped_type_names.push(Default::default());
            self.local_enum_consts.push(Default::default());
            let outer_constexpr_consts = self.constexpr_consts.clone();
            let init = if !self.check(TokenKind::Semicolon) {
                // Check for decl: type name = expr;  (uses the same declaration-start
                // detection as regular statements, so class-name types like
                // `Mini *c = [[Mini alloc] init]` are parsed as declarations)
                if self.is_declaration_start() {
                    let decl = self.parse_declaration();
                    decl.map(|d| CstStmt {
                        kind: CstStmtKind::Decl,
                        line: d.line,
                        column: d.column,
                        data: CstStmtData::Decl(d),

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    })
                } else {
                    self.parse_expression_statement()
                }
            } else {
                self.advance();
                None
            };
            let cond = if !self.check(TokenKind::Semicolon) {
                let e = self.parse_expression();
                self.consume(
                    TokenKind::Semicolon,
                    i18n::expected_for_condition_semicolon(),
                );
                e
            } else {
                self.advance();
                None
            };
            let incr = if !self.check(TokenKind::RParen) {
                self.parse_expression()
            } else {
                None
            };
            self.consume_inlay_closer(open, TokenKind::RParen, i18n::expected_token("')'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            self.scoped_type_names.pop();
            self.local_enum_consts.pop();
            self.constexpr_consts = outer_constexpr_consts;
            return Some(CstStmt {
                kind: CstStmtKind::For,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::For {
                    init: init.map(Box::new),
                    cond: cond.map(Box::new),
                    incr: incr.map(Box::new),
                    body,
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // For-in dead stub removed: `for (T x in coll)` is desugared directly
        // inside the For branch above (parser-level desugar, like `@42`).

        // Switch
        if self.match_keyword(KeywordKind::Switch) {
            self.consume(TokenKind::LParen, i18n::expected_switch_open());
            let expr = self.parse_expression().map(Box::new).unwrap_or_else(|| {
                Box::new(CstExpr {
                    kind: CstExprKind::Integer,
                    expr_type: None,
                    line: 0,
                    col: 0,
                    data: CstExprData::Integer(0),
                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                })
            });
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            // Pattern routing: if the body contains any pattern arm
            // (condition / type binding / boxed-literal / when guard), the
            // whole switch becomes a SwitchPat with a flat arm list and is
            // lowered to goto/if dispatch by the pattern crate (Step 3.95).
            // An all-constant switch stays on the plain C path, unchanged.
            let mut collected = PatternArms::default();
            collect_pattern_arms(&body, &mut collected);
            if collected.has_pattern_arm {
                // M2: plain constant arms are lowered as `subject == const`, so
                // they may share ONE switch with condition and type-binding
                // arms. What stays rejected is the shape where the constant arm
                // would compare a POINTER against an integer: not necessarily
                // wrong for C, but silently always-false. Same reasoning as the
                // dangling-comparison guards below.
                if collected.has_const_arm && collected.has_object_arm {
                    self.error("switch mixes a plain constant 'case' arm (e.g. 'case 1:') with a type-binding or object-literal arm — the subject would be compared as a pointer, never matching; split them into separate switches");
                }
                if collected.has_const_arm && expr_is_definitely_object(&expr) {
                    self.error("switch subject is an object but a plain constant 'case' arm (e.g. 'case 1:') is present — the comparison would be a pointer compare, never matching; switch on a scalar value instead (e.g. 'switch ([o intValue])')");
                }
                // A dangling-comparison arm (`case > 10:`) is lowered to
                // `subject > 10`. When another arm needs the subject as an
                // object (type binding or object literal) the subject is
                // materialized as `NPObject *` instead of `__auto_type`, so the
                // comparison degenerates to a *pointer* vs integer compare —
                // always true, silently, with no diagnostic anywhere. Reject the
                // combination instead of emitting the always-true test.
                if collected.has_cond_arm && collected.has_object_arm {
                    self.error("switch mixes a dangling comparison 'case' arm (e.g. 'case > 10:') with a type-binding or object-literal arm — the subject would be compared as a pointer; use separate switches, or compare with a method like 'case [s intValue] > 10:'");
                }
                // Same degeneration with a cond arm ALONE, when the subject is
                // syntactically an object: no object arm forces `__auto_type`,
                // but `__auto_type` of a pointer is still a pointer, so
                // `__auto_type __tuzo_sw = @7; __tuzo_sw > 100` is an always-true
                // pointer compare. A variable subject (`id o; switch (o)`) needs
                // real type information, which M1 does not have — that residual
                // case is documented as a known limit.
                if collected.has_cond_arm && expr_is_definitely_object(&expr) {
                    self.error("switch subject is an object but a dangling comparison 'case' arm (e.g. 'case > 10:') is present — the comparison would be a pointer compare, always true; switch on a scalar value instead (e.g. 'switch ([o intValue])')");
                }
                return Some(CstStmt {
                    kind: CstStmtKind::Switch,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::SwitchPat {
                        expr,
                        arms: collected.arms,
                        has_default: collected.has_default,
                        default_body: collected.default_body,
                    },

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            return Some(CstStmt {
                kind: CstStmtKind::Switch,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Switch { expr, body },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // Case
        if self.match_keyword(KeywordKind::Case) {
            let (pattern, guard) = self.parse_case_pattern();
            // A case label must be a C constant expression or a pattern. A
            // message send / call / assignment can never be either, and letting
            // it through emitted invalid C (`case [obj msg]:`) whose error
            // pointed into generated code — report it at the source instead.
            // Object literals are exempt: they are patterns (compared with
            // `isEqual:`), not C case labels.
            if let CstPattern::Const(v) = &pattern {
                if !is_object_literal(v) && expr_is_non_constant(v) {
                    self.error(CASE_NON_CONSTANT_MSG);
                }
            }
            // Multi-value constants: `case 1, 2, 3:` desugars to stacked C
            // labels — collected BEFORE the ':' (the comma list is part of
            // the label, not the body). Values parse at assignment level
            // (NOT parse_expression) so the comma separator isn't swallowed
            // into one comma-expression — the old path silently emitted
            // invalid C `case (1, 2, 3):`.
            let mut extra: Vec<Box<CstExpr>> = Vec::new();
            if matches!(pattern, CstPattern::Const(_)) && guard.is_none() {
                while self.match_token(TokenKind::Comma) {
                    match self.required_expression(|p| p.parse_assignment()) {
                        Some(v) => {
                            if !is_object_literal(&v) && expr_is_non_constant(&v) {
                                self.error(CASE_NON_CONSTANT_MSG);
                            }
                            extra.push(Box::new(v));
                        }
                        // Reported by `required_expression`: a comma consumed,
                        // so a value was required — a trailing comma before
                        // `:` is a hole here too. Breaking keeps the label
                        // going, so recovery still binds the body.
                        None => break,
                    }
                }
            }
            self.consume(TokenKind::Colon, i18n::expected_token("':'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            if let CstPattern::Const(first) = pattern {
                let mut node = CstStmt {
                    kind: CstStmtKind::Case,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::Case { value: first, body },

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                };
                while let Some(v) = extra.pop() {
                    node = CstStmt {
                        kind: CstStmtKind::Case,
                        line: node.line,
                        column: node.column,
                        data: CstStmtData::Case {
                            value: v,
                            body: Box::new(node),
                        },

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    };
                }
                return Some(node);
            }
            // Pattern arm (condition / type binding / object literal / when
            // guard): wrap as a single-arm SwitchPat node. The enclosing
            // switch's collector (collect_pattern_arms) merges it into the
            // parent SwitchPat; the case branch cannot know at parse time
            // whether it sits inside a switch body, so no error here.
            let arm = CstArm {
                pattern,
                guard,
                body,
                line: stmt_line,
                column: stmt_col,
                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            };
            return Some(CstStmt {
                kind: CstStmtKind::Switch,
                line: arm.line,
                column: arm.column,
                data: CstStmtData::SwitchPat {
                    expr: Box::new(CstExpr {
                        kind: CstExprKind::Integer,
                        expr_type: None,
                        line: 0,
                        col: 0,
                        data: CstExprData::Integer(0),
                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    }),
                    arms: vec![arm],
                    has_default: false,
                    default_body: None,
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // Default
        if self.match_keyword(KeywordKind::Default) {
            self.consume(TokenKind::Colon, i18n::expected_token("':'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::Default,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Default(body),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // @try/@catch/@finally
        if self.match_keyword(KeywordKind::AtTry) {
            let try_block = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            let mut catches = Vec::new();
            while self.match_keyword(KeywordKind::AtCatch) {
                let mut param = CstParam {
                    par_type: None,
                    name: None,
                    external_name: None,
                    is_register: false,
                    next: None,
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                };
                if self.match_token(TokenKind::LParen) {
                    param.par_type = self.parse_type_full().map(Box::new);
                    if self.current.kind == TokenKind::Identifier {
                        param.name = Some(self.current_text().to_string());
                        self.advance();
                    }
                    self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                }
                let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                    Box::new(CstStmt {
                        kind: CstStmtKind::Compound,
                        line: 0,
                        column: 0,
                        data: CstStmtData::Compound(Vec::new()),
                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    })
                });
                catches.push(CstStmt {
                    kind: CstStmtKind::Catch,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::Catch { param, body },

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            let finally_block = if self.match_keyword(KeywordKind::AtFinally) {
                self.parse_statement().map(Box::new)
            } else {
                None
            };
            return Some(CstStmt {
                kind: CstStmtKind::Try,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Try {
                    try_block,
                    catches,
                    finally_block,
                },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // @synchronized
        if self.match_keyword(KeywordKind::AtSynchronized) {
            self.consume(TokenKind::LParen, i18n::expected_synchronized_open());
            let lock = self.parse_expression().map(Box::new).unwrap_or_else(|| {
                Box::new(CstExpr {
                    kind: CstExprKind::Integer,
                    expr_type: None,
                    line: 0,
                    col: 0,
                    data: CstExprData::Integer(0),
                    end_line: self.previous.end_line,
                    end_col: self.previous.end_col,
                })
            });
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::Synchronized,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Synchronized { lock, body },

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // @autoreleasepool
        if self.match_keyword(KeywordKind::AtAutoreleasepool) {
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::Autoreleasepool,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Autoreleasepool(body),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // @defer — scope-exit execution. Opaque wrapper here; crates/defer
        // (pipeline Step 3.9) splices the body into every exit of the
        // enclosing block before ARC runs. See AGENTS.md `@defer` section.
        if self.match_keyword(KeywordKind::AtDefer) {
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::Defer,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::Defer(body),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        if self.match_keyword(KeywordKind::AtNoArc) {
            let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
                Box::new(CstStmt {
                    kind: CstStmtKind::Compound,
                    line: 0,
                    column: 0,
                    data: CstStmtData::Compound(Vec::new()),
                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                })
            });
            return Some(CstStmt {
                kind: CstStmtKind::NoArc,
                line: stmt_line,
                column: stmt_col,
                data: CstStmtData::NoArc(body),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // Label: identifier : (not ::)
        if self.current.kind == TokenKind::Identifier && self.peek_next() == TokenKind::Colon {
            let name = self.current_text().to_string();
            // Check if next is :: (namespace) vs : (label)
            let saved = self.current.start;
            self.advance();
            if self.current.kind == TokenKind::Colon && self.peek_next() != TokenKind::Colon {
                self.advance(); // consume :
                return Some(CstStmt {
                    kind: CstStmtKind::Label,
                    line: stmt_line,
                    column: stmt_col,
                    data: CstStmtData::Label(name),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            // Not a label, rewind
            self.current = Token {
                kind: TokenKind::Identifier,
                keyword: KeywordKind::None,
                start: saved,
                length: name.len() as usize,
                line: stmt_line,
                column: stmt_col,
                end_line: stmt_line,
                end_col: stmt_col + name.len(),
                char_val: 0,
                int_suffix: 0,
            };
        }

        // Declaration
        let stmt_attrs = if self.current.kind == TokenKind::Identifier
            && (self.current_text() == "__attribute__" || self.current_text() == "__attribute")
        {
            self.parse_attributes()
        } else {
            Vec::new()
        };
        if self.is_declaration_start() {
            let decl = self.parse_declaration();
            #[cfg(feature = "never")]
            eprintln!(
                "[stmt-decl-debug] decl={:?} kind={:?}",
                decl.as_ref().map(|d| (&d.kind, &d.name)),
                ()
            );
            if let Some(mut d) = decl {
                // Local-variable leading attribute: `__attribute__((unused)) int x;`
                let mut merged = stmt_attrs;
                merged.append(&mut d.attributes);
                d.attributes = merged;
                return Some(CstStmt {
                    kind: CstStmtKind::Decl,
                    line: d.line,
                    column: d.column,
                    data: CstStmtData::Decl(d),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
        }

        // Expression statement
        self.parse_expression_statement()
    }

    fn peek_next(&self) -> TokenKind {
        // This is a simplified peekahead — in the real parser we'd need to save/restore
        // For now, just return current
        self.current.kind
    }

    /// In the non-authoritative fallback, keep an unknown `T *name` declaration
    /// usable without treating `value * literal` as a declaration. The C
    /// preprocessor resolves the real ambiguity when its type table is present;
    /// this shape check only rejects forms that cannot be a declaration.
    fn looks_like_unknown_pointer_declaration(&self) -> bool {
        let after = self.current.start + self.current.length;
        let mut rest = self.source[after..].trim_start();
        if !rest.starts_with('*') {
            return false;
        }
        loop {
            rest = rest[1..].trim_start();
            if rest.starts_with('*') {
                continue;
            }
            return rest
                .chars()
                .next()
                .is_some_and(|c| c == '_' || c.is_ascii_alphabetic());
        }
    }

    fn is_declaration_start(&mut self) -> bool {
        if self.at_thread_storage() {
            return true;
        }
        // A C23 attribute specifier can only begin a declaration.
        if self.at_c23_attribute_specifier() {
            return true;
        }
        if self.current.kind == TokenKind::Keyword {
            match self.current.keyword {
                KeywordKind::Int
                | KeywordKind::Char
                | KeywordKind::Float
                | KeywordKind::Double
                | KeywordKind::Long
                | KeywordKind::Short
                | KeywordKind::Void
                | KeywordKind::Bool
                | KeywordKind::Const
                | KeywordKind::Static
                | KeywordKind::Extern
                | KeywordKind::Struct
                | KeywordKind::Union
                | KeywordKind::Enum
                | KeywordKind::Typedef
                | KeywordKind::Signed
                | KeywordKind::Unsigned
                | KeywordKind::Volatile
                | KeywordKind::Auto
                | KeywordKind::Register
                | KeywordKind::Inline
                | KeywordKind::Restrict
                | KeywordKind::Block
                | KeywordKind::Weak
                | KeywordKind::Strong
                | KeywordKind::Autoreleasing
                | KeywordKind::UnsafeUnretained
                | KeywordKind::Typeof | KeywordKind::TypeofUnqual
                | KeywordKind::Extension
                | KeywordKind::Atomic
                | KeywordKind::Complex
                | KeywordKind::Alignas
                // C23-only keywords are classified only in the C23 dialect
                // (see `set_c23_mode`), so listing them here cannot change
                // C17 parsing.
                | KeywordKind::Constexpr
                | KeywordKind::BitInt => true,
                // id/Class/Sel/Instancetype are type keywords that can also be variable names
                // Peek at next non-space char to disambiguate:
                //   id obj = ... → next char is identifier → declaration
                //   id = ...     → next char is '=' → expression (variable assignment)
                KeywordKind::Id
                | KeywordKind::Class
                | KeywordKind::Sel
                | KeywordKind::Instancetype => {
                    let after = self.current.start + self.current.length;
                    let rest = &self.source[after..];
                    let next = rest.trim_start().chars().next().unwrap_or(';');
                    // If followed by =, ;, ), , → expression (variable usage)
                    // If followed by *, [, (, <, identifier → declaration
                    matches!(next, '*' | '[' | '(' | '<' | '_' | 'a'..='z' | 'A'..='Z')
                }
                _ => false,
            }
        } else if self.current.kind == TokenKind::Identifier {
            let tname = self.current_text().to_string();
            // C11/C23 static assertion is a declaration, not a call expression
            // (`_Static_assert(sizeof(T) == 12, "...");` must not be read as a
            // function call statement).
            if (tname == "_Static_assert" || tname == "static_assert")
                && self.starts_static_assert()
            {
                return true;
            }
            // Soft keywords (§3/§5): `await`/`async` in operator position
            // START an expression, never a declaration — otherwise the
            // IDENT-IDENT shape rule below reads `await await e` as a decl of
            // variable `await`, and `async ^{...}` / `async void ^...` as a
            // decl of variable `async` (probe-verified misparses). Top-level
            // `async T f(...)` fn decls don't route through here, so this
            // doesn't break the §4.2 function position.
            if (tname == "await" && self.at_await_operator())
                || (tname == "async" && self.at_async_modifier())
            {
                return false;
            }
            if self.scoped_type_name(&tname) == Some(false) && !self.peek_colon_colon() {
                return false;
            }
            // Check if it's a known type name, a type parameter, or a namespace-qualified name
            // Also: `IDENT IDENT` (e.g. `clock_t t0 = ...`) is a declaration —
            // the first identifier is a typedef from an included C header.
            let after = self.current.start + self.current.length;
            let rest = &self.source[after..];
            let trimmed = rest.trim_start();
            let next = trimmed.chars().next().unwrap_or(';');
            // A qualified name followed by `(` is a call expression, not a
            // declaration whose type happens to start with a namespace.
            if trimmed.starts_with("::") {
                let mut lexer = Lexer::new(&self.source[after..]);
                let mut token = lexer.next_token();
                while token.kind == TokenKind::ColonColon {
                    let name = lexer.next_token();
                    if name.kind != TokenKind::Identifier {
                        break;
                    }
                    token = lexer.next_token();
                }
                if token.kind == TokenKind::LParen {
                    return false;
                }
            }
            // Compound assignments like `x *= e`, `x -= e`, `x >>= e` are
            // expressions, not declarations (`x` is a variable, not a type).
            let is_compound_assign = trimmed.starts_with("*=")
                || trimmed.starts_with("/=")
                || trimmed.starts_with("%=")
                || trimmed.starts_with("+=")
                || trimmed.starts_with("-=")
                || trimmed.starts_with("<<=")
                || trimmed.starts_with(">>=")
                || trimmed.starts_with("&=")
                || trimmed.starts_with("|=")
                || trimmed.starts_with("^=");
            // `IDENT IDENT` (`clock_t t0 = ...`) cannot be an expression in C —
            // juxtaposing two primary expressions is not a production — so the
            // shape alone settles it. `IDENT *` cannot: `x * y;` is a
            // multiplication when `x` is a variable and a declaration when `x`
            // is a typedef (`FILE *fp;`), and C picks by the symbol table. Do
            // the same whenever the type table is authoritative; otherwise fall
            // back to the shape guess, which misreads `x * y;` but never turns
            // working code into a parse error.
            let shape_decl = !is_compound_assign
                && (matches!(next, '_' | 'a'..='z' | 'A'..='Z')
                    || (next == '*'
                        && !self.type_table_is_authoritative()
                        && self.looks_like_unknown_pointer_declaration()));
            self.is_type_name(&tname)
                || self.is_type_param(&tname)
                || trimmed.starts_with("::")
                || shape_decl
        } else {
            false
        }
    }

    /// True when the current token begins a C type *keyword* (not a bare
    /// identifier type name, which is ambiguous with a variable). Used to parse
    /// type arguments inside builtin calls like `__builtin_offsetof(struct Pt, y)`,
    /// `__builtin_types_compatible_p(int, long)`, and `va_arg(ap, int)`.
    fn is_builtin_type_arg_start(&self) -> bool {
        if self.current.kind == TokenKind::Keyword {
            return matches!(
                self.current.keyword,
                KeywordKind::Int
                    | KeywordKind::Char
                    | KeywordKind::Float
                    | KeywordKind::Double
                    | KeywordKind::Long
                    | KeywordKind::Short
                    | KeywordKind::Void
                    | KeywordKind::Bool
                    | KeywordKind::Struct
                    | KeywordKind::Union
                    | KeywordKind::Enum
                    | KeywordKind::Signed
                    | KeywordKind::Unsigned
                    | KeywordKind::Const
                    | KeywordKind::Volatile
                    | KeywordKind::Typeof
                    | KeywordKind::TypeofUnqual
            );
        }
        // A registered type name (identifier) also opens a type argument — the
        // common `va_arg(ap, NPObject *)` case, where the type is a class/struct
        // pointer rather than a builtin keyword. In valid C a type name cannot
        // double as a value in the same scope, so this is unambiguous in
        // argument position (the same decision the cast path makes in is_cast).
        if self.current.kind == TokenKind::Identifier {
            return self.is_type_name(&self.current_text());
        }
        false
    }

    // ─── Declaration parsing ────────────────────────────────────────────

    fn parse_qualified_name_with_keywords(&mut self) -> Option<String> {
        let mut name = String::new();
        if self.current.kind == TokenKind::Identifier {
            self.advance();
            name.push_str(self.previous_text());
        } else if self.current.kind == TokenKind::Keyword {
            let kw = self.current.keyword;
            if kw == KeywordKind::Id
                || kw == KeywordKind::Class
                || kw == KeywordKind::Sel
                || kw == KeywordKind::Instancetype
                || self.is_contextual_kw_ident()
            {
                self.advance();
                name.push_str(self.previous_text());
            } else {
                return None;
            }
        } else {
            return None;
        }
        while self.match_token(TokenKind::ColonColon) {
            name.push_str("::");
            if self.current.kind == TokenKind::Identifier {
                self.advance();
                name.push_str(self.previous_text());
            } else if self.current.kind == TokenKind::Keyword {
                let kw = self.current.keyword;
                if kw == KeywordKind::Id
                    || kw == KeywordKind::Class
                    || kw == KeywordKind::Sel
                    || kw == KeywordKind::Instancetype
                {
                    self.advance();
                    name.push_str(self.previous_text());
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        Some(name)
    }

    /// Contextual `async` modifier (docs/plans/async_soft_keywords_plan.md §4):
    /// the identifier `async` followed by a TYPE START (`void`, builtin type
    /// keyword, `struct/union/enum`, or a typename identifier) = async
    /// function/method modifier; followed by `^` = async block literal (§5,
    /// handled in expression position); anything else (`= ; ) .` …) = a plain
    /// C identifier. Raw-source scan (same style as `peek_colon_colon`), so a
    /// user typedef/variable named `async` keeps working everywhere else —
    /// C-compatibility policy. `require_nptask_async` (old NPTask-only rule) is
    /// gone: `async` may precede ANY legal return type, including `void`.
    /// `async` immediately followed by `^` (whitespace skipped): the async
    /// block literal start, per §5.1's `async ^…` form. Distinct from
    /// `at_async_modifier`, which also accepts `async` + type-start for the
    /// fn/method return-type positions.
    fn at_async_block_start(&self) -> bool {
        if self.current.kind != TokenKind::Identifier || self.current_text() != "async" {
            return false;
        }
        let mut i = self.current.start + self.current.length;
        let bytes = self.source.as_bytes();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        i < bytes.len() && bytes[i] == b'^'
    }

    fn reject_trailing_async(&mut self, before_result: &str) {
        if self.pure_c
            || self.current.kind != TokenKind::Identifier
            || self.current_text() != "async"
        {
            return;
        }
        let was_recovering = self.panic_mode;
        let token = self.current.clone();
        self.error_at(
            &token,
            format!("trailing 'async' is no longer supported; write 'async' {before_result}"),
        );
        // Discard the removed modifier without losing the rest of the declaration.
        self.panic_mode = was_recovering;
        self.advance();
    }

    fn at_async_modifier(&self) -> bool {
        if self.current.kind != TokenKind::Identifier || self.current_text() != "async" {
            return false;
        }
        let mut i = self.current.start + self.current.length;
        let bytes = self.source.as_bytes();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return false;
        }
        let c = bytes[i] as char;
        if c == '^' {
            return true; // async block literal (expression position)
        }
        // Type start: builtin type keyword spellings.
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
            if self.source[i..].starts_with(kw) {
                let after = self.source[i + kw.len()..].chars().next();
                if after.map_or(true, |a| !(a.is_alphanumeric() || a == '_')) {
                    return true;
                }
            }
        }
        // Typename identifier: `async Result *f(void)` — an identifier start
        // (including the `id`/`Class` keyword spellings covered above).
        c.is_alphabetic() || c == '_'
    }

    /// Soft keyword `await` (docs/plans/async_soft_keywords_plan.md §3.2): in
    /// expression-prefix position, `await` is the suspension operator iff the
    /// next non-whitespace char starts a unary expression — EXCEPT the
    /// unary/binary same-shape operators `+ - * &`, which stay C-compatible
    /// (`await + 1`, `await * p` keep `await` an identifier; `++`/`--` are in
    /// the start set). Raw-source scan, same style as `at_async_modifier`, so
    /// a user variable/function named `await` keeps working in every other
    /// position — C-compatibility policy. Judgment table: doc §3.4.
    fn at_await_operator(&self) -> bool {
        if self.current.kind != TokenKind::Identifier || self.current_text() != "await" {
            return false;
        }
        let bytes = self.source.as_bytes();
        let mut i = self.current.start + self.current.length;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return false;
        }
        let c = bytes[i] as char;
        match c {
            '(' | '[' | '^' | '!' | '~' | '@' | '"' | '\'' => true,
            '0'..='9' => true,                      // int/float literal start
            '+' => bytes.get(i + 1) == Some(&b'+'), // `++` yes, `+` no
            '-' => bytes.get(i + 1) == Some(&b'-'), // `--` yes, `-` no
            c => c.is_alphabetic() || c == '_',     // Identifier / sizeof
        }
    }

    fn parse_function_decl_or_definition(
        &mut self,
        return_type: CstType,
        name: String,
        prefix_attrs: Vec<String>,
        top_level_async: bool,
        start: (usize, usize),
        is_static: bool,
        is_inline: bool,
        is_extern: bool,
        name_line: usize,
        name_column: usize,
    ) -> Option<CstDecl> {
        self.parse_function_decl_with_params(
            return_type,
            name,
            prefix_attrs,
            top_level_async,
            start,
            None,
            is_static,
            is_inline,
            is_extern,
            name_line,
            name_column,
        )
    }

    /// `pre_params` carries a parameter list the DECLARATOR already consumed:
    /// `T (*name(outer))(inner)` — a function returning a function pointer —
    /// holds its own parameter list inside the declarator parens, so there is
    /// nothing left to read from the stream here (see the `returned_fnptr`
    /// shape in `parse_type_full`).
    fn parse_function_decl_with_params(
        &mut self,
        return_type: CstType,
        name: String,
        prefix_attrs: Vec<String>,
        top_level_async: bool,
        start: (usize, usize),
        pre_params: Option<Vec<CstParam>>,
        is_static: bool,
        is_inline: bool,
        is_extern: bool,
        name_line: usize,
        name_column: usize,
    ) -> Option<CstDecl> {
        let mut params = Vec::new();
        let mut has_variadic = false;
        let mut typed_variadic = None;
        self.shadow_type_name(&name);
        self.scoped_type_names.push(Default::default());

        if let Some(pp) = pre_params {
            for param in &pp {
                if let Some(name) = &param.name {
                    self.shadow_type_name(name);
                }
            }
            params = pp;
        } else {
            self.consume(TokenKind::LParen, i18n::expected_token("'('"));
            self.in_param_array_ctx += 1;
            self.in_param_ctx += 1;
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if self.match_token(TokenKind::Ellipsis) {
                    has_variadic = true;
                    break;
                }
                // C23 6.7.1p2: parameters are not objects, so `constexpr`
                // cannot appear in a parameter declaration — in either
                // specifier position (`constexpr int x`, `int constexpr x`).
                self.reject_constexpr_at("function parameter cannot be constexpr");
                // ISO C 6.7.1: `register` may lead the parameter declaration
                // (`register int x`) or follow the base type (`int register x`,
                // consumed by parse_type_full). Keep it on THIS parameter; the
                // enclosing declaration must not inherit it.
                let outer_param_register = std::mem::replace(&mut self.pending_register, false);
                let outer_storage = self.register_conflicting_storage.take();
                while self.match_keyword(KeywordKind::Register) {
                    self.note_register_storage("register");
                }
                // Leading parameter attributes: `__attribute__((__unused__))
                // mig_reply_error_t *x` (Apple's mig_errors.h expands
                // `__unused` there). They qualify this parameter.
                let mut leading_param_attrs = self.parse_attributes();
                let mut leading_param_std_attrs = self.parse_c23_attribute_specifiers();
                let ptype = self.parse_type_annotated();
                let param_is_register =
                    std::mem::replace(&mut self.pending_register, outer_param_register);
                self.register_conflicting_storage = outer_storage;
                self.reject_constexpr_at("function parameter cannot be constexpr");
                if let Some(mut pt) = ptype {
                    let pname = if self.is_name_token() {
                        let n = self.current_text().to_string();
                        self.advance();
                        n
                    } else if let Some(bn) = pt.block_name.take() {
                        // Block/fn-ptr declarator: `void (^blk)(…)` / `int (*cb)(…)` —
                        // the type parser consumed the declarator name into
                        // block_name, so no name token follows here. Adopt it as the
                        // parameter name and strip it from the type: codegen's
                        // format_param_decl re-inserts the param name into the
                        // (^…)/(*…) position, so the emitted C keeps exactly one
                        // name. Without this the param registered nameless and every
                        // body reference failed with "use of undeclared identifier"
                        // when generated C was re-parsed (vfs_manager
                        // enumerateChildrenUsingBlock_, round-trip closed loop).
                        bn
                    } else {
                        String::new()
                    };
                    let variadic_start = (self.current.line, self.current.column);
                    let is_typed_variadic = self.match_token(TokenKind::Ellipsis);
                    if is_typed_variadic {
                        if self.pure_c {
                            self.error("typed variadic parameters require Tuzo mode");
                        }
                        let span = self.span_from_positions(
                            variadic_start.0,
                            variadic_start.1,
                            self.previous.end_line,
                            self.previous.end_col,
                        );
                        if typed_variadic.is_some() || has_variadic {
                            self.error("a function may have only one variadic tail");
                        }
                        if !self.check(TokenKind::Comma) && !self.check(TokenKind::RParen) {
                            self.error("typed variadic parameter must be final");
                        }
                        typed_variadic = Some(cst::CstTypedVariadicParam {
                            par_type: Box::new(pt.clone()),
                            name: pname.clone(),
                            span,
                        });
                    }
                    // C99 6.7.5.2 array parameter declarator: `int a[restrict]`.
                    if self.check(TokenKind::LBracket) {
                        pt = self.parse_proto_array_suffixes(pt);
                    }
                    // Parameter-level attributes: `int x __attribute__((unused))`
                    let mut param_attrs = self.parse_attributes();
                    param_attrs.splice(0..0, std::mem::take(&mut leading_param_attrs));
                    let mut param_std_attrs = std::mem::take(&mut leading_param_std_attrs);
                    param_std_attrs.extend(self.parse_c23_attribute_specifiers());
                    if !pname.is_empty() {
                        self.shadow_type_name(&pname);
                    }
                    if !is_typed_variadic {
                        params.push(CstParam {
                            par_type: Some(Box::new(pt)),
                            name: if pname.is_empty() { None } else { Some(pname) },
                            external_name: None,
                            is_register: param_is_register,
                            attributes: param_attrs,
                            std_attributes: param_std_attrs,
                            next: None,
                        });
                    }
                } else {
                    self.advance();
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            self.in_param_array_ctx -= 1;
            self.in_param_ctx -= 1;
        }

        // Trailing attributes: `int f(int) __attribute__((pure));`
        let mut trailing_attrs = self.parse_attributes();
        trailing_attrs.splice(0..0, prefix_attrs);
        // C23 standard attributes in the same trailing position:
        // `int f(int) [[deprecated]];`
        let mut trailing_std_attrs = self.parse_c23_attribute_specifiers();

        // GNU asm label: `int wait(int *) __asm("_" "wait");` — Apple's system
        // headers pin symbol names this way. It renames the emitted symbol
        // only; header text itself reaches the C compiler verbatim, so the
        // marker rides along for the TUIR capability fence (C5a) and is
        // otherwise inert. Attributes may follow it.
        while self.check_keyword(KeywordKind::Asm) {
            if let Some(label) = self.parse_asm_label() {
                trailing_attrs.push(format!("__tuzo_asm_label({label})"));
            }
            trailing_attrs.extend(self.parse_attributes());
            trailing_std_attrs.extend(self.parse_c23_attribute_specifiers());
        }

        let async_marker = top_level_async;
        let async_position = "before the function return type (e.g. 'async int f(void)')";
        self.reject_trailing_async(async_position);

        // Trailing declaration annotation: bare `throws` / `throws(T *)` before
        // `;` or `{` — same soft keyword as the method tail (2026-10-13: the
        // @-prefix was dropped). `@throws` here gets the removal diagnostic.
        let mut throws: Option<Box<CstType>> = None;
        if self.check_keyword(KeywordKind::AtThrows) {
            self.error("'@throws' was removed — spell the exception annotation bare: 'throws' or 'throws(<type>)', e.g. 'int f(int) throws(MathError *);'");
            self.advance(); // consume the token for error recovery
            if self.match_token(TokenKind::LParen) {
                let _ = self.parse_type_full();
                self.consume(TokenKind::RParen, i18n::expected_throws_close());
            }
        } else if self.current.kind == TokenKind::Identifier && self.current_text() == "throws" {
            self.advance(); // consume the soft keyword
            if self.match_token(TokenKind::LParen) {
                if self.check(TokenKind::RParen) {
                    self.error("empty 'throws()' is invalid; use bare 'throws' or specify an exception type");
                } else {
                    throws = self.parse_type_full().map(Box::new);
                }
                self.consume(TokenKind::RParen, i18n::expected_throws_close());
            } else {
                // Bare `throws` — "declared to throw, type unstated" (void
                // encoding, see the method tail for the rationale).
                throws = Some(Box::new(CstType::new(TypePrim::Void)));
            }
            self.reject_trailing_async(async_position);
            if !self.check(TokenKind::LBrace) && !self.check(TokenKind::Semicolon) {
                self.error(i18n::expected_throws_type_or_semicolon());
            }
        } else if self.match_keyword(KeywordKind::AtThrow) {
            self.error("@throw is a statement (it raises an exception inside a body); use 'throws' or 'throws(<type>)' to annotate this declaration");
        }

        let outer_constexpr_consts = self.constexpr_consts.clone();
        for param in &params {
            if let Some(name) = &param.name {
                self.shadow_constexpr_name(name);
            }
        }
        let body = if self.check(TokenKind::LBrace) {
            self.parse_named_body(&name).map(Box::new)
        } else {
            self.consume(TokenKind::Semicolon, i18n::expected_function_semicolon());
            None
        };
        self.constexpr_consts = outer_constexpr_consts;
        self.scoped_type_names.pop();

        // Link params via next
        let mut head = None;
        let mut tail = &mut head;
        for p in params {
            tail = &mut tail.insert(Box::new(p)).next;
        }

        Some(CstDecl {
            kind: CstDeclKind::Function,
            line: start.0,
            column: start.1,
            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
            name: Some(name),
            next: None,
            data: CstDeclData::Function {
                return_type: Some(Box::new(return_type)),
                params: head,
                has_variadic,
                typed_variadic,
                body,
                is_static,
                is_inline,
                is_extern,
                name_line,
                name_column,
                throws,
                async_marker,
            },
            attributes: trailing_attrs,
            std_attributes: trailing_std_attrs,
        })
    }

    /// Parse a raw pass-through line — `#pragma mark ...`, or the C99 operator
    /// spelling `_Pragma("...")` — as a raw declaration. Consumes every token on
    /// the same source line and returns the raw text so codegen can re-emit it
    /// at its original position (both spellings are consumed by the C compiler
    /// there, and position decides what a diagnostic push/pop or `pack` covers).
    fn parse_raw_pragma_decl(&mut self) -> Option<CstDecl> {
        let line = self.current.line;
        let column = self.current.column;
        let start = self.current.start;
        let mut end = start;
        while !self.check(TokenKind::Eof) && self.current.line == line {
            end = self.current.start + self.current.length.max(1);
            self.advance();
        }
        let text = self
            .source
            .get(start..end)
            .unwrap_or("")
            .trim_end()
            .to_string();
        Some(CstDecl {
            kind: CstDeclKind::RawLine,
            line,
            column,
            name: None,
            next: None,
            data: CstDeclData::RawLine(text),
            attributes: Vec::new(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    /// True when the current token is the C11/C23 static-assert keyword pair
    /// (`_Static_assert`, or the C23 spelling `static_assert`) in declaration
    /// position: an identifier that is not a declared type name followed by
    /// `(`. A user function called `static_assert` is shadowed by the C23
    /// keyword rule, which is what the standard requires.
    fn starts_static_assert(&mut self) -> bool {
        if self.current.kind != TokenKind::Identifier {
            return false;
        }
        let name = self.current_text();
        if name != "_Static_assert" && name != "static_assert" {
            return false;
        }
        let saved_lex = self.lexer.save_pos();
        let saved_tok = self.current.clone();
        self.advance();
        let followed_by_paren = self.check(TokenKind::LParen);
        self.lexer.restore_pos(saved_lex);
        self.current = saved_tok;
        followed_by_paren
    }

    /// `_Static_assert ( constant-expression , string-literal ) ;` — consumed
    /// and re-emitted verbatim by the C backend. C23 permits omitting the message.
    fn parse_static_assert_decl(&mut self) -> Option<CstDecl> {
        let line = self.current.line;
        let column = self.current.column;
        let start = self.current.start;
        self.advance(); // `_Static_assert` / `static_assert`
        if !self.match_token(TokenKind::LParen) {
            self.error(i18n::expected_static_assert_open());
            return None;
        }
        let condition = self.parse_conditional()?;
        if self.match_token(TokenKind::Comma) {
            while self.check(TokenKind::String) {
                self.advance();
            }
        }
        self.consume(TokenKind::RParen, i18n::expected_static_assert_close());
        if !self.match_token(TokenKind::Semicolon) {
            self.error(i18n::expected_static_assert_semicolon());
        }
        let end = self.previous.start + self.previous.length.max(1);
        let text = self
            .source
            .get(start..end)
            .unwrap_or("")
            .trim_end()
            .to_string();
        Some(CstDecl {
            kind: CstDeclKind::RawLine,
            line,
            column,
            name: None,
            next: None,
            data: CstDeclData::StaticAssert {
                text,
                condition: Box::new(condition),
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn linkage_string_ahead(&mut self) -> bool {
        let saved = self.lexer.save_pos();
        let next = self.lexer.next_token();
        self.lexer.restore_pos(saved);
        next.kind == TokenKind::String
    }

    fn mark_extern_c_decl(&mut self, mut decl: CstDecl, token: &Token) -> CstDecl {
        if matches!(
            decl.data,
            CstDeclData::Function {
                is_static: false,
                ..
            }
        ) {
            decl.attributes.push("__tuzo_extern_c".into());
        } else {
            self.error_at(
                token,
                "extern \"C\" currently applies only to non-static functions",
            );
        }
        decl
    }

    fn parse_linkage_specifier(&mut self) -> Token {
        let token = self.current.clone();
        self.advance();
        if self.current_text() != "C" {
            self.error("only C language linkage is supported");
        }
        self.advance();
        if self.block_depth != 0 {
            self.error_at(&token, "language linkage requires file or namespace scope");
        }
        token
    }

    fn parse_linkage_declarations(&mut self, decls: &mut Vec<CstDecl>) -> bool {
        if !self.check_keyword(KeywordKind::Extern) || !self.linkage_string_ahead() {
            return false;
        }
        let token = self.parse_linkage_specifier();
        self.linkage_depth += 1;
        if self.match_token(TokenKind::LBrace) {
            while !self.check(TokenKind::RBrace)
                && !self.check(TokenKind::Eof)
                && !self.check_keyword(KeywordKind::AtEndNs)
            {
                let start = self.current.start;
                if !self.parse_linkage_declarations(decls) {
                    if let Some(decl) = self.parse_declaration() {
                        decls.push(self.mark_extern_c_decl(decl, &token));
                    } else {
                        self.error(i18n::expected_linkage_block_function());
                    }
                }
                self.panic_mode = false;
                if self.current.start == start {
                    self.advance();
                }
            }
            self.consume(TokenKind::RBrace, i18n::expected_linkage_block_close());
        } else if let Some(decl) = self.parse_declaration() {
            decls.push(self.mark_extern_c_decl(decl, &token));
        } else {
            self.error(i18n::expected_linkage_function());
        }
        self.linkage_depth -= 1;
        true
    }

    fn parse_declaration(&mut self) -> Option<CstDecl> {
        if self.check_keyword(KeywordKind::Extern) && self.linkage_string_ahead() {
            let token = self.parse_linkage_specifier();
            if self.check(TokenKind::LBrace) {
                self.error_at(&token, "language linkage block requires a declaration list");
                return None;
            }
            let decl = self.parse_declaration()?;
            return Some(self.mark_extern_c_decl(decl, &token));
        }
        if self.check_keyword(KeywordKind::AtImport) {
            let line = self.current.line;
            let column = self.current.column;
            self.parse_module_directive();
            return Some(CstDecl {
                kind: CstDeclKind::RawLine,
                line,
                column,
                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
                name: None,
                next: None,
                data: CstDeclData::RawLine(String::new()),
                attributes: Vec::new(),
                std_attributes: Vec::new(),
            });
        }
        if self.check_keyword(KeywordKind::AtModule)
            || self.check_keyword(KeywordKind::AtPackage)
            || self.check_keyword(KeywordKind::AtExport)
        {
            let token = self.current.clone();
            self.advance();
            self.error_at(&token, match token.keyword {
                KeywordKind::AtModule => "'@module' was removed; declare module ownership in a .tuzomodmap",
                KeywordKind::AtPackage => "file-level '@package' was removed; declare package ownership in a .tuzomodmap",
                KeywordKind::AtExport => "'@export' was removed; use export edges in a .tuzomodmap",
                _ => unreachable!(),
            });
            return None;
        }
        if self.namespace_depth == 0
            && self.block_depth == 0
            && !matches!(
                self.current.keyword,
                KeywordKind::AtModule | KeywordKind::AtImport
            )
        {
            self.saw_non_module_declaration = true;
        }
        // `NP_ASSUME_NONNULL_BEGIN` / `NP_ASSUME_NONNULL_END` — true syntax,
        // NOT macros. ObjC's spelling is a macro wrapping
        // `_Pragma("clang assume_nonnull begin")`, which tuzoc cannot use: it
        // refuses `_Pragma` inside a macro body (crates/cpp — a source-level
        // expander has no invocation-site position to place it).
        //
        // So the region is applied here, in tuzoc's own parser
        // (`parse_type_annotated` coerces unannotated pointers to Nonnull), and
        // the marker is rewritten to the clang pragma the macro would have
        // expanded to — emitted via the existing RawLine channel so BOTH sides
        // agree. Passing the bare identifier through instead would leave clang
        // with an undeclared identifier.
        if self.current.kind == TokenKind::Identifier {
            let marker = self.current_text();
            if marker == "NP_ASSUME_NONNULL_BEGIN" || marker == "NP_ASSUME_NONNULL_END" {
                let line = self.current.line;
                let column = self.current.column;
                let opening = marker == "NP_ASSUME_NONNULL_BEGIN";
                if self.nonnull_region == opening {
                    // BEGIN inside BEGIN, or END with no BEGIN. Both mean the
                    // author's intent is not what they think it is, so say so
                    // rather than silently flipping the flag.
                    self.error(if opening {
                        "NP_ASSUME_NONNULL_BEGIN inside an existing nonnull region"
                    } else {
                        "NP_ASSUME_NONNULL_END without a matching NP_ASSUME_NONNULL_BEGIN"
                    });
                }
                self.nonnull_region = opening;
                self.region_file = if opening {
                    Some(self.file_of_line(line))
                } else {
                    None
                };
                while !self.check(TokenKind::Eof) && self.current.line == line {
                    self.advance();
                }
                return Some(CstDecl {
                    kind: CstDeclKind::RawLine,
                    line,
                    column,
                    name: None,
                    next: None,
                    data: CstDeclData::RawLine(if opening {
                        "_Pragma(\"clang assume_nonnull begin\")".to_string()
                    } else {
                        "_Pragma(\"clang assume_nonnull end\")".to_string()
                    }),
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
        }
        // Capture leading `__attribute__((...))` spellings before parsing the
        // declaration itself, so they travel through CST/AST to the C output.
        // `_Alignas` shares this position (it is a declaration specifier) and
        // is parked in `pending_alignas` for `finish_alignas` below. The outer
        // pending set (a function body parsing nested declarations) is saved
        // and restored so a nested declaration can never steal it.
        let outer_alignas = std::mem::take(&mut self.pending_alignas);
        let outer_thread_local = std::mem::replace(&mut self.pending_thread_local, false);
        let outer_register = std::mem::replace(&mut self.pending_register, false);
        let outer_storage = self.register_conflicting_storage.take();
        let outer_auto = self.pending_auto.take();
        while self.check_keyword(KeywordKind::Alignas) {
            self.parse_alignas_specifier();
        }
        let mut std_attrs = self.parse_c23_attribute_specifiers();
        let mut attrs = self.parse_attributes();
        loop {
            if self.at_c23_attribute_specifier() {
                std_attrs.extend(self.parse_c23_attribute_specifiers());
                continue;
            }
            if self.check_keyword(KeywordKind::Alignas) {
                self.parse_alignas_specifier();
                attrs.extend(self.parse_attributes());
                std_attrs.extend(self.parse_c23_attribute_specifiers());
                continue;
            }
            break;
        }
        let mut decl = match self.parse_declaration_inner() {
            Some(d) => d,
            None => {
                self.pending_alignas = outer_alignas;
                self.pending_thread_local = outer_thread_local;
                self.pending_register = outer_register;
                self.register_conflicting_storage = outer_storage;
                self.pending_auto = outer_auto;
                return None;
            }
        };
        let pending_alignas = std::mem::take(&mut self.pending_alignas);
        let has_thread_local = std::mem::replace(&mut self.pending_thread_local, false);
        let has_register = std::mem::replace(&mut self.pending_register, false);
        let explicit_auto = self.pending_auto.take();
        let conflicting_storage = self.register_conflicting_storage;
        self.pending_alignas = outer_alignas;
        self.pending_thread_local = outer_thread_local;
        self.pending_register = outer_register;
        self.register_conflicting_storage = outer_storage;
        self.pending_auto = outer_auto;
        if has_thread_local {
            decl.attributes.push("__tuzo_thread_local".into());
        }
        if has_register {
            decl.attributes.push("__tuzo_register".into());
        }
        // Clang ParseDecl.cpp, ParseDeclarationSpecifiers: only explicit-type auto is a storage class.
        if let Some(token) = explicit_auto {
            if let Some(other) = conflicting_storage.or(has_register.then_some("register")) {
                self.error_at(
                    &token,
                    &format!("cannot combine with previous '{other}' declaration specifier"),
                );
            }
            if matches!(
                &decl.data,
                CstDeclData::Variable {
                    is_constexpr: true,
                    ..
                }
            ) {
                self.error_at(
                    &token,
                    "cannot combine 'constexpr' with 'auto' in one declaration",
                );
            }
        }
        self.finish_alignas(&mut decl, pending_alignas);
        // Merge: leading attrs go first, then any mid/trailing attrs collected
        // by the inner parser (e.g. `void *__attribute__((x)) f(void) __attribute__((y))`).
        let mut merged = attrs;
        merged.append(&mut decl.attributes);
        decl.attributes = merged;
        if !std_attrs.is_empty() {
            let mut merged = std_attrs;
            merged.append(&mut decl.std_attributes);
            decl.std_attributes = merged;
        }
        Some(decl)
    }

    /// Consume one or more `__attribute__((...))` groups, returning the raw
    /// inner attribute spellings (e.g. `packed`, `aligned(8)`).
    fn parse_attributes(&mut self) -> Vec<String> {
        let mut attrs = Vec::new();
        loop {
            let is_attr = self.current.kind == TokenKind::Identifier
                && (self.current_text() == "__attribute__" || self.current_text() == "__attribute");
            if !is_attr {
                break;
            }
            self.advance();
            if !self.match_token(TokenKind::LParen) {
                break;
            }
            if !self.match_token(TokenKind::LParen) {
                break;
            }
            let mut parts: Vec<String> = Vec::new();
            let mut cur = String::new();
            let mut depth = 0;
            loop {
                if self.current.kind == TokenKind::Eof {
                    break;
                }
                if self.match_token(TokenKind::LParen) {
                    depth += 1;
                    cur.push_str("(");
                } else if self.current.kind == TokenKind::RParen {
                    if depth == 0 {
                        self.advance();
                        break;
                    }
                    depth -= 1;
                    self.advance();
                    cur.push_str(")");
                } else if self.current.kind == TokenKind::Comma && depth == 0 {
                    self.advance();
                    parts.push(cur.trim().to_string());
                    cur.clear();
                } else {
                    if self.current.kind == TokenKind::String {
                        cur.push('"');
                        cur.push_str(self.current_text());
                        cur.push('"');
                    } else {
                        cur.push_str(self.current_text());
                    }
                    cur.push(' ');
                    self.advance();
                }
            }
            parts.push(cur.trim().to_string());
            for p in parts {
                if !p.is_empty() {
                    attrs.push(p);
                }
            }
            self.match_token(TokenKind::RParen);
        }
        attrs
    }

    /// True when the current `[` begins a C23 attribute specifier `[[`.
    /// Token-based syntax allows whitespace between the brackets, so the check
    /// skips whitespace textually (the parser only has one token of lookahead).
    /// True for a C23 `[[...]]` attribute specifier, false for a nested
    /// message send (`[[NPRunLoop mainRunLoop] run]`). Both start with `[[`;
    /// C23 only continues with `,`, `(`, or `]` after the attribute name,
    /// while a message send continues with a selector token.
    fn at_c23_attribute_specifier(&self) -> bool {
        if self.current.kind != TokenKind::LBracket {
            return false;
        }
        let rest = self.source[self.current.start + self.current.length..].trim_start();
        let Some(rest) = rest.strip_prefix('[') else {
            return false;
        };
        let rest = rest.trim_start();
        let Some(after_name) = Self::skip_attribute_name(rest) else {
            // Clang ParseTentative.cpp: isCXX11AttributeSpecifier accepts both closing tokens even with no name.
            let mut lookahead = Lexer::new(rest);
            return lookahead.next_token().kind == TokenKind::RBracket
                && lookahead.next_token().kind == TokenKind::RBracket;
        };
        let after_name = after_name.trim_start();
        let after_name = match after_name.strip_prefix("::") {
            Some(after_colons) => {
                let Some(after_second) = Self::skip_attribute_name(after_colons.trim_start())
                else {
                    return false;
                };
                after_second.trim_start()
            }
            None => after_name,
        };
        matches!(after_name.chars().next(), Some(',') | Some('(') | Some(']'))
    }

    fn skip_attribute_name(text: &str) -> Option<&str> {
        let end = text
            .char_indices()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_'))
            .map(|(i, _)| i)
            .unwrap_or(text.len());
        (end > 0).then(|| &text[end..])
    }

    /// C23 6.7.13 attribute specifier: `[[ attribute-list ]]`.
    ///
    /// Groups are preserved structurally (namespace, name, argument token
    /// tree) and kept apart from GNU `__attribute__` spellings. The `attrs`
    /// crate resolves them to `StdAttrKind`; codegen regenerates canonical
    /// C23 from that meaning rather than re-emitting the source tokens.
    fn parse_c23_attribute_specifiers(&mut self) -> Vec<CstAttributeGroup> {
        let mut groups = Vec::new();
        while self.at_c23_attribute_specifier() {
            match self.parse_c23_attribute_group() {
                Some(group) => groups.push(group),
                None => break,
            }
        }
        groups
    }

    fn parse_c23_attribute_group(&mut self) -> Option<CstAttributeGroup> {
        let start_line = self.current.line;
        let start_col = self.current.column;
        let opener = self.current.clone();
        self.advance(); // first '['
        if !self.match_token(TokenKind::LBracket) {
            self.error_at(&opener, i18n::expected_attribute_open());
            return None;
        }
        if self.pure_c && (!self.c23 || self.c89_mode) {
            self.error_at(
                &opener,
                "standard attributes require the C23 dialect in pure C mode",
            );
        }
        let mut items = Vec::new();
        loop {
            if self.check(TokenKind::RBracket) || self.check(TokenKind::Eof) {
                break;
            }
            let item_line = self.current.line;
            let item_col = self.current.column;
            if self.current.kind != TokenKind::Identifier && self.current.kind != TokenKind::Keyword
            {
                let bad = self.current.clone();
                self.error_at(&bad, i18n::expected_attribute_name());
                break;
            }
            let mut name = self.current_text().to_string();
            self.advance();
            let mut namespace = None;
            if self.match_token(TokenKind::ColonColon) {
                namespace = Some(name);
                if self.current.kind != TokenKind::Identifier
                    && self.current.kind != TokenKind::Keyword
                {
                    let bad = self.current.clone();
                    self.error_at(&bad, i18n::expected_scoped_attribute_name());
                    break;
                }
                name = self.current_text().to_string();
                self.advance();
            }
            let arguments = if self.check(TokenKind::LParen) {
                Some(self.parse_attribute_argument_tree())
            } else {
                None
            };
            let span = self.span_from_positions(
                item_line,
                item_col,
                self.previous.end_line,
                self.previous.end_col,
            );
            items.push(CstAttribute {
                namespace,
                name,
                arguments,
                span,
            });
            if self.match_token(TokenKind::Comma) {
                continue;
            }
            break;
        }
        self.consume(TokenKind::RBracket, i18n::expected_attribute_list_close());
        self.consume(TokenKind::RBracket, i18n::expected_attribute_close());
        let span = self.span_from_positions(
            start_line,
            start_col,
            self.previous.end_line,
            self.previous.end_col,
        );
        Some(CstAttributeGroup {
            items,
            span,
            function_suffix: false,
        })
    }

    /// `( balanced-token-seq_opt )`: the parentheses are implied by the
    /// attribute grammar, so only their contents are stored.
    fn parse_attribute_argument_tree(&mut self) -> Vec<CstAttributeToken> {
        let opener = self.current.clone();
        self.advance(); // '('
        let mut tokens = Vec::new();
        while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
            tokens.push(self.parse_attribute_token_or_group());
        }
        if self.check(TokenKind::RParen) {
            self.advance();
        } else {
            self.error_at(&opener, i18n::expected_attribute_args_close());
        }
        tokens
    }

    fn parse_attribute_token_or_group(&mut self) -> CstAttributeToken {
        let (delimiter, closer) = match self.current.kind {
            TokenKind::LParen => (CstAttributeDelimiter::Parenthesis, TokenKind::RParen),
            TokenKind::LBracket => (CstAttributeDelimiter::Bracket, TokenKind::RBracket),
            TokenKind::LBrace => (CstAttributeDelimiter::Brace, TokenKind::RBrace),
            _ => {
                let text = self.attribute_token_text();
                let kind = self.current.kind;
                self.advance();
                return match kind {
                    TokenKind::Identifier | TokenKind::Keyword => {
                        CstAttributeToken::Identifier(text)
                    }
                    TokenKind::Integer | TokenKind::Float | TokenKind::String | TokenKind::Char => {
                        CstAttributeToken::Literal(text)
                    }
                    _ => CstAttributeToken::Punct(text),
                };
            }
        };
        let opener = self.current.clone();
        self.advance();
        let mut tokens = Vec::new();
        while !self.check(closer) && !self.check(TokenKind::Eof) {
            tokens.push(self.parse_attribute_token_or_group());
        }
        if self.check(closer) {
            self.advance();
        } else {
            self.error_at(&opener, i18n::unterminated_attribute_argument_group());
        }
        CstAttributeToken::Group { delimiter, tokens }
    }

    fn attribute_token_text(&self) -> String {
        match self.current.kind {
            // The lexer stores a string literal's body without its quotes.
            TokenKind::String => format!("\"{}\"", self.current_text()),
            _ => self.current_text().to_string(),
        }
    }

    fn span_from_positions(
        &self,
        start_line: usize,
        start_col: usize,
        end_line: usize,
        end_col: usize,
    ) -> Option<SourceSpan> {
        self.source_map.as_ref().map(|sm| {
            sm.span_from_node(
                (start_line as u32, start_col as u32),
                (end_line as u32, end_col as u32),
            )
        })
    }

    /// C11 6.7.5 alignment specifier: `_Alignas ( type-name | constant-expression )`.
    /// Recorded in the attribute spelling codegen already emits
    /// (`aligned(<expr>)` / `aligned(__alignof__(<type>))`), so the existing
    /// attribute channel carries it to the C output unchanged. `_Alignas(0)`
    /// has no effect (6.7.5p3) and is dropped. Callers must be on the
    /// `_Alignas` keyword.
    fn parse_alignas_specifier(&mut self) {
        let spec_tok = self.current.clone();
        self.advance(); // `_Alignas`
        if !self.match_token(TokenKind::LParen) {
            self.error_at(&spec_tok, i18n::expected_alignas_open());
            return;
        }
        if self.in_param_ctx > 0 {
            self.error_at(
                &spec_tok,
                "'_Alignas' attribute cannot be applied to a function parameter",
            );
        }
        let content_start = self.current.start;
        let attr = if self.alignas_content_is_type() {
            // Type-name: the alignment of the type, spelled the way the
            // Alignof expression already spells it (`__alignof__(T)`).
            self.parse_type_full().and_then(|_| {
                let end = self.previous.start + self.previous.length;
                let raw = self.source[content_start.min(end)..end].trim();
                if raw.is_empty() {
                    None
                } else {
                    Some(format!("aligned(__alignof__({raw}))"))
                }
            })
        } else {
            // Constant expression: keep the source text verbatim (macros are
            // already expanded, and the constant-expression checks belong to
            // C, not to this parser).
            let mut depth = 0usize;
            while !self.check(TokenKind::Eof) {
                match self.current.kind {
                    TokenKind::LParen => {
                        depth += 1;
                        self.advance();
                    }
                    TokenKind::RParen if depth == 0 => break,
                    TokenKind::RParen => {
                        depth -= 1;
                        self.advance();
                    }
                    _ => self.advance(),
                }
            }
            let end = self.current.start;
            let raw = self.source[content_start.min(end)..end].trim();
            if Self::alignas_is_zero(raw) {
                None
            } else if raw.is_empty() {
                self.error_at(&self.current.clone(), i18n::expected_expression());
                None
            } else {
                Some(format!("aligned({raw})"))
            }
        };
        if !self.match_token(TokenKind::RParen) {
            self.error_at_missing(i18n::expected_token("')'"), ")");
        }
        if self.in_param_ctx == 0 {
            self.pending_alignas
                .push((attr.unwrap_or_else(|| "aligned(0)".into()), spec_tok));
        }
    }

    /// Does the token after `_Alignas(` open a type-name rather than a
    /// constant expression? Decided from the type keywords and the type-name
    /// table — the same symbol-table rule C uses for `(X *)` casts. An
    /// identifier that is not a known type stays an expression, so
    /// `_Alignas(ENUM_CONSTANT)` keeps working.
    fn alignas_content_is_type(&self) -> bool {
        match self.current.kind {
            TokenKind::Keyword => matches!(
                self.current.keyword,
                KeywordKind::Void
                    | KeywordKind::Char
                    | KeywordKind::Short
                    | KeywordKind::Int
                    | KeywordKind::Long
                    | KeywordKind::Float
                    | KeywordKind::Double
                    | KeywordKind::Bool
                    | KeywordKind::Signed
                    | KeywordKind::Unsigned
                    | KeywordKind::BitInt
                    | KeywordKind::Struct
                    | KeywordKind::Union
                    | KeywordKind::Enum
                    | KeywordKind::Const
                    | KeywordKind::Volatile
                    | KeywordKind::Restrict
                    | KeywordKind::Atomic
                    | KeywordKind::Complex
                    | KeywordKind::Typeof
                    | KeywordKind::TypeofUnqual
                    | KeywordKind::Id
                    | KeywordKind::Class
                    | KeywordKind::Sel
                    | KeywordKind::Instancetype
            ),
            TokenKind::Identifier => {
                let name = self.current_text();
                self.is_type_name(name) || self.is_type_param(name)
            }
            _ => false,
        }
    }

    /// `_Alignas(0)` — including parenthesized spellings — requests no
    /// alignment (C11 6.7.5p3), so it emits nothing.
    fn alignas_is_zero(raw: &str) -> bool {
        let mut text = raw.trim();
        loop {
            if text.len() >= 2 && text.starts_with('(') && text.ends_with(')') {
                text = text[1..text.len() - 1].trim();
            } else {
                return text == "0";
            }
        }
    }

    /// Hand the alignment specifiers collected while parsing this declaration
    /// to the declaration they belong to. They are only legal on objects and
    /// struct/union fields (6.7.5p2); clang errors on functions and typedefs
    /// and silently ignores them on aggregate/enum declarations with no
    /// declarator.
    fn finish_alignas(&mut self, decl: &mut CstDecl, pending: Vec<(String, Token)>) {
        if pending.is_empty() {
            return;
        }
        if matches!(decl.kind, CstDeclKind::Function | CstDeclKind::Typedef) {
            for (_, tok) in pending {
                self.error_at(
                    &tok,
                    "'_Alignas' attribute only applies to variables and fields",
                );
            }
            return;
        }
        if decl.kind == CstDeclKind::Variable {
            let attrs: Vec<String> = pending
                .into_iter()
                .map(|(a, _)| a)
                .filter(|a| a != "aligned(0)")
                .collect();
            decl.attributes.splice(0..0, attrs);
            decl.attributes.push("__tuzo_alignas".into());
        }
    }

    fn parse_declaration_inner(&mut self) -> Option<CstDecl> {
        // A pending `constexpr` token belongs to exactly one declaration and
        // must never leak into the next one (see `reject_constexpr_at`).
        self.constexpr_tok = None;
        // The declaration's real start: this function is entered on the
        // declaration's first token (usually the type), but the node literals
        // below are built after the declarator (and, for functions, the whole
        // body), so `self.previous` there is the *last* token, not the first.
        let (decl_line, decl_col) = (self.current.line, self.current.column);
        if self.check(TokenKind::Identifier)
            && self.current_text() == "final"
            && !self.is_type_name("final")
        {
            let saved = self.lexer.save_pos();
            let next = self.lexer.next_token();
            self.lexer.restore_pos(saved);
            if matches!(next.kind, TokenKind::Keyword | TokenKind::Identifier) {
                self.error("'final' can only modify a method return type in @interface");
                self.advance();
            }
        }
        // Top-level function-position `async` modifier (§4.2): identifier
        // `async` followed by a type start = `async T f(...)` / `async void
        // f(...)`; followed by `^` = async block literal, left to expression
        // parsing. Otherwise `async` is a plain C identifier (`async = 5;`).
        // Declared up front so the struct-fallthrough path can carry it too.
        let mut top_level_async = false;
        if self.current.kind == TokenKind::Identifier
            && self.current_text() == "async"
            && self.at_async_modifier()
        {
            self.advance(); // consume `async`
            top_level_async = true;
        }
        // __extension__ suppresses pedantic warnings — skip it and continue.
        if self.match_keyword(KeywordKind::Extension) {
            return self.parse_declaration_inner();
        }
        // C11 6.7.4 `_Static_assert (expr, "message");` / C23 `static_assert`
        // with an optional message. Passed through verbatim (RawLine) — see
        // parse_static_assert_decl.
        if self.starts_static_assert() {
            return self.parse_static_assert_decl();
        }
        // Leading attribute before the declaration specifiers — GNU C allows
        // it on both sides of `inline`/`static`: `__attribute__((always_inline))
        // inline int f(void)` and Apple's spelling, `inline __attribute__
        // ((__always_inline__)) int __sputc(...)` (in `_stdio.h`). The strings
        // ride on the declaration's own attribute list below.
        let leading_attrs = self.parse_attributes();
        // Top-level inline assembly (file-scope asm)
        if self.match_keyword(KeywordKind::Asm) {
            let line = self.previous.line;
            let column = self.previous.column;
            let (is_volatile, is_goto, template, outputs, inputs, clobbers, labels) =
                self.parse_asm_body()?;
            return Some(CstDecl {
                kind: CstDeclKind::Asm,
                line,
                column,
                name: None,
                next: None,
                data: CstDeclData::Asm {
                    is_volatile,
                    is_goto,
                    template,
                    outputs,
                    inputs,
                    clobbers,
                    labels,
                },
                attributes: Vec::new(),
                std_attributes: Vec::new(),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }

        // `#pragma mark ...` pass-through — kept at its source position.
        if self.current.kind == TokenKind::Keyword && self.current.keyword == KeywordKind::Pragma {
            return self.parse_raw_pragma_decl();
        }

        // @interface / @implementation / @protocol / @class / @namespace / @using
        if self.current.kind == TokenKind::Keyword {
            match self.current.keyword {
                KeywordKind::AtInterface => return self.parse_class_interface(),
                KeywordKind::AtImplementation => return self.parse_class_implementation(),
                KeywordKind::AtProtocol => return self.parse_protocol(),
                KeywordKind::AtClass => return self.parse_forward_class(),
                KeywordKind::AtNamespace => return self.parse_namespace(),
                KeywordKind::AtUsing => return self.parse_using(),
                _ => {}
            }
        }

        // Typedef
        if self.match_keyword(KeywordKind::Typedef) {
            // `typedef __attribute__((aligned(8))) unsigned long w;`
            let mut td_attrs = self.parse_attributes();
            td_attrs.splice(0..0, leading_attrs);
            let mut td = self.parse_typedef((decl_line, decl_col))?;
            td.attributes.splice(0..0, td_attrs);
            // Trailing C23 attributes belong to the NEXT declaration once the
            // `;` is consumed — `parse_typedef_declarators` reads the ones that
            // really trail this declarator, before the terminator.
            return Some(td);
        }

        // Struct/union/enum
        let agg_saved_lex = self.lexer.save_pos();
        let agg_saved_tok = self.current.clone();
        if self.match_keyword(KeywordKind::Struct) || self.match_keyword(KeywordKind::Union) {
            let is_union = self.previous.keyword == KeywordKind::Union;
            // Start of the definition text that rides in `anon_struct_body`.
            // It includes tag-position attributes so `struct [[gnu::packed]]
            // S { … } v;` re-emits them where C accepts them; slicing from the
            // tag name dropped them and silently changed the layout.
            let agg_attrs_start = self.current.start;
            let mut aggregate_std_attrs = self.parse_c23_attribute_specifiers();
            let mut aggregate_attrs = self.parse_attributes();
            aggregate_std_attrs.extend(self.parse_c23_attribute_specifiers());
            if self.current.kind == TokenKind::Identifier {
                let name = self.current_text().to_string();
                let name_start = agg_attrs_start;
                self.advance();
                // `struct Tag { … } v;` — the body defines the tag, and the
                // declarator that follows uses it. The text is kept for the
                // struct_type below so codegen re-emits the definition.
                let mut named_body: Option<String> = None;
                let mut inline_fields = Vec::new();
                if self.check(TokenKind::LBrace) {
                    let (fields, type_rewrites) = self.parse_inline_struct_body(is_union)?;
                    aggregate_attrs.extend(self.parse_attributes());
                    aggregate_std_attrs.extend(self.parse_c23_attribute_specifiers());
                    if !self.check(TokenKind::Semicolon) {
                        let body_end = self.previous.start + self.previous.length;
                        if body_end >= name_start && body_end <= self.source.len() {
                            named_body =
                                Some(self.inline_struct_text(name_start, body_end, &type_rewrites));
                            inline_fields = fields;
                        }
                    } else {
                        self.advance();
                        self.register_value_struct_tag(&name, is_union);
                        return Some(CstDecl {
                            kind: CstDeclKind::Struct,
                            line: decl_line,
                            column: decl_col,
                            name: Some(name),
                            next: None,
                            data: CstDeclData::Aggregate {
                                fields,
                                is_union,
                                is_forward: false,
                            },
                            attributes: aggregate_attrs,
                            std_attributes: aggregate_std_attrs,

                            end_line: self.previous.end_line,
                            end_column: self.previous.end_col,
                        });
                    }
                }
                if self.check(TokenKind::Semicolon) {
                    self.advance();
                    self.register_value_struct_tag(&name, is_union);
                    return Some(CstDecl {
                        kind: CstDeclKind::Struct,
                        line: decl_line,
                        column: decl_col,
                        name: Some(name),
                        next: None,
                        data: CstDeclData::Aggregate {
                            fields: Vec::new(),
                            is_union,
                            is_forward: true,
                        },
                        attributes: aggregate_attrs,
                        std_attributes: aggregate_std_attrs,

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
                // struct Name var = ... — fall through to regular declaration parsing
                // Restore struct/name tokens so parse_type_full can handle it
                // We need to make the parser think we haven't consumed struct Foo yet
                // By reconstructing the type from what we've consumed
                let struct_type = CstType {
                    function_type_attributes: Vec::new(),
                    prim: TypePrim::Named,
                    resolve_object_reference: false,
                    is_pointer: false,
                    is_struct: true,
                    tag: if is_union {
                        TagKind::Union
                    } else {
                        TagKind::Struct
                    },
                    name: Some(name.clone()),
                    subtype: None,
                    next: None,
                    block_params: None,
                    attributes: Vec::new(),
                    is_const: false,
                    is_block: false,
                    is_array: false,
                    array_size: 0,
                    is_volatile: false,
                    is_block_qual: false,
                    is_weak_qual: false,
                    is_unsigned: false,
                    is_signed_char: false,
                    block_name: None,
                    protocols: Vec::new(),
                    type_args: Vec::new(),
                    array_size_name: None,
                    array_bound: None,
                    adjusted_param_array_bound: None,
                    param_array_suffix: None,
                    is_fn_ptr: false,
                    is_function_type: false,
                    is_complex: false,
                    is_long_double: false,
                    is_tuzo_bool: false,
                    is_atomic_type: false,
                    is_atomic: false,
                    is_restrict: false,
                    is_bitint: false,
                    bitint_width: None,
                    bitint_width_text: None,
                    typeof_type: None,
                    typeof_expr: None,
                    typeof_unqual: false,
                    nulls: Nullability::Unspecified,
                    assume_nonnull_on_object_reference: false,
                    nullability_prefix_position: None,
                    anon_struct_body: named_body,
                    anon_struct_fields: inline_fields,
                    anon_struct_attributes: aggregate_attrs.clone(),
                    anon_struct_std_attributes: aggregate_std_attrs.clone(),
                    is_variadic: false,
                };
                // `struct Name *p`, `struct Name **p`, `struct Name *arr[]` —
                // consume the pointer suffix(es) so the declared variable gets
                // the right pointer type (otherwise `struct Name *p` falls out
                // of the declaration path entirely).
                let struct_type = {
                    let mut t = struct_type;
                    while self.match_token(TokenKind::Star) {
                        let mut ptr = CstType::new(TypePrim::Named);
                        ptr.is_pointer = true;
                        ptr.is_struct = true;
                        ptr.name = Some(name.clone());
                        ptr.subtype = Some(Box::new(t));
                        t = ptr;
                    }
                    t
                };
                // C17 6.7 qualifiers after the tag/star suffix: `struct S
                // const x`, `struct S * _Atomic p`. Left unconsumed, the name
                // loop read the qualifier as the declarator name and the
                // declaration vanished (the `struct S _Atomic d;` probe).
                let mut struct_type = struct_type;
                loop {
                    if self.match_keyword(KeywordKind::Const) {
                        struct_type.is_const = true;
                    } else if self.match_keyword(KeywordKind::Volatile) {
                        struct_type.is_volatile = true;
                    } else if self.match_keyword(KeywordKind::Restrict) {
                        struct_type.is_restrict = true;
                    } else if self.match_keyword(KeywordKind::Atomic) {
                        struct_type.is_atomic = true;
                    } else {
                        break;
                    }
                }
                // Continue to regular declaration parsing with struct_type as the return type
                // (falls through to lines 1892+)
                let qualifiers = self.parse_decl_qualifiers();
                if qualifiers.5 && qualifiers.2 {
                    Self::mark_base_const(&mut struct_type);
                }
                let name_line = self.current.line;
                let name_column = self.current.column;
                let name_span = self.current_token_span();
                let name = self.parse_qualified_name_with_keywords()?;
                self.shadow_constexpr_name(&name);
                // Function or variable?
                if self.check(TokenKind::LParen) {
                    self.reject_constexpr_at(
                        "'constexpr' can only be used in variable declarations",
                    );
                    return self.parse_function_decl_or_definition(
                        struct_type,
                        name,
                        leading_attrs,
                        top_level_async,
                        (decl_line, decl_col),
                        qualifiers.0,
                        qualifiers.6,
                        qualifiers.1,
                        name_line,
                        name_column,
                    );
                } else {
                    // Variable declaration
                    let mut var = CstDecl {
                        kind: CstDeclKind::Variable,
                        line: decl_line,
                        column: decl_col,
                        name: Some(name.clone()),
                        next: None,
                        data: CstDeclData::Variable {
                            name_span,
                            var_type: Some(Box::new(struct_type)),
                            initializer: None,
                            is_static: qualifiers.0,
                            is_extern: qualifiers.1,
                            is_const: qualifiers.2 || qualifiers.5,
                            is_block_qual: qualifiers.3,
                            is_weak: qualifiers.4,
                            is_constexpr: qualifiers.5,
                        },
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    };
                    // Array suffix. A `[[` here opens a C23 attribute
                    // specifier, never an array dimension.
                    if !self.at_c23_attribute_specifier() && self.match_token(TokenKind::LBracket) {
                        let mut array_type = CstType::new(TypePrim::Named);
                        if let CstDeclData::Variable {
                            ref mut var_type, ..
                        } = var.data
                        {
                            let base = var_type
                                .take()
                                .map(|t| *t)
                                .unwrap_or_else(|| CstType::new(TypePrim::Int));
                            array_type.subtype = Some(Box::new(base));
                            array_type.is_array = true;
                            if self.current.kind == TokenKind::Integer {
                                array_type.array_size = self.current_text().parse().unwrap_or(0);
                                self.advance();
                            }
                            *var_type = Some(Box::new(array_type));
                        }
                        self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                    }
                    // Declarator attributes before the initializer:
                    // `struct S obj __attribute__((unused)) = {…};`
                    var.attributes.extend(self.parse_attributes());
                    var.std_attributes
                        .extend(self.parse_c23_attribute_specifiers());
                    // Initializer
                    if self.match_token(TokenKind::Assign) {
                        let init = self.required_expression(|p| p.parse_assignment());
                        if let CstDeclData::Variable {
                            ref mut initializer,
                            ..
                        } = var.data
                        {
                            *initializer = init.map(Box::new);
                        }
                    }
                    // Built before the initializer, so its construction-time end
                    // snapshot under-reports the extent; stamp the real end now.
                    var.end_line = self.previous.end_line;
                    var.end_column = self.previous.end_col;
                    let cexpr_tok = self.constexpr_tok.take();
                    if qualifiers.5 {
                        self.finish_constexpr_decl(&name, &var.data, cexpr_tok.clone());
                    }
                    // Comma-separated declarations
                    if self.match_token(TokenKind::Comma) {
                        let mut head = Box::new(var);
                        let mut tail = &mut head;
                        loop {
                            if self.current.kind != TokenKind::Identifier {
                                break;
                            }
                            let n = self.current_text().to_string();
                            self.shadow_constexpr_name(&n);
                            let name_span = self.current_token_span();
                            self.advance();
                            let mut next_var = CstDecl {
                                kind: CstDeclKind::Variable,
                                line: self.previous.line,
                                column: self.previous.column,
                                name: Some(n),
                                next: None,
                                data: CstDeclData::Variable {
                                    name_span,
                                    var_type: None,
                                    initializer: None,
                                    is_static: qualifiers.0,
                                    is_extern: qualifiers.1,
                                    is_const: qualifiers.2 || qualifiers.5,
                                    is_block_qual: qualifiers.3,
                                    is_weak: qualifiers.4,
                                    is_constexpr: qualifiers.5,
                                },
                                attributes: Vec::new(),
                                std_attributes: Vec::new(),

                                end_line: self.previous.end_line,
                                end_column: self.previous.end_col,
                            };
                            // Attribute on this declarator: `struct S a
                            // __attribute__((x)), b __attribute__((y));`.
                            next_var.attributes.extend(self.parse_attributes());
                            next_var
                                .std_attributes
                                .extend(self.parse_c23_attribute_specifiers());
                            if self.match_token(TokenKind::Assign) {
                                if let CstDeclData::Variable {
                                    ref mut initializer,
                                    ..
                                } = next_var.data
                                {
                                    *initializer = self
                                        .required_expression(|p| p.parse_assignment())
                                        .map(Box::new);
                                }
                            }
                            next_var.end_line = self.previous.end_line;
                            next_var.end_column = self.previous.end_col;
                            if qualifiers.5 {
                                let n_name = next_var.name.clone().unwrap_or_default();
                                self.finish_constexpr_decl(
                                    &n_name,
                                    &next_var.data,
                                    cexpr_tok.clone(),
                                );
                            }
                            tail.next = Some(Box::new(next_var));
                            tail = tail.next.as_mut().unwrap();
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                        self.consume(TokenKind::Semicolon, i18n::expected_declaration_semicolon());
                        return Some(*head);
                    }
                    self.consume(TokenKind::Semicolon, i18n::expected_declaration_semicolon());
                    return Some(var);
                }
            }
            if let Some(fields) = self.parse_struct_body(is_union) {
                let mut body_attrs = aggregate_attrs;
                body_attrs.extend(self.parse_attributes());
                aggregate_std_attrs.extend(self.parse_c23_attribute_specifiers());
                if !self.check(TokenKind::Semicolon) {
                    // `union { … } __u;` / `struct { … } *p;` — a declarator
                    // follows the body, so this is a VARIABLE declaration whose
                    // type is the inline aggregate, not a standalone tag
                    // definition. Rewind to the keyword and let the regular
                    // path parse it; `parse_type_name` re-reads the body and
                    // keeps its text in `anon_struct_body` for codegen.
                    self.lexer.restore_pos(agg_saved_lex);
                    self.current = agg_saved_tok;
                } else {
                    self.advance();
                    return Some(CstDecl {
                        kind: CstDeclKind::Struct,
                        line: decl_line,
                        column: decl_col,
                        name: None,
                        next: None,
                        data: CstDeclData::Aggregate {
                            fields,
                            is_union,
                            is_forward: false,
                        },
                        attributes: body_attrs,
                        std_attributes: aggregate_std_attrs,

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
            } else {
                return None;
            }
        }

        // `async` detection moved to the top of parse_declaration_inner
        // (struct fallthrough path needs it too).

        // Regular declaration: type name = ...; or type name(params) { ... }
        let mut qualifiers = self.parse_decl_qualifiers();
        // Attributes may sit between the qualifiers and the type as well as
        // before them: `inline __attribute__((always_inline)) int f(...)`.
        // Merge both positions, and keep alternating in case a qualifier
        // follows an attribute (`inline attr static int` is legal GNU C).
        let mut pre_type_attrs = leading_attrs;
        loop {
            let attrs = self.parse_attributes();
            if attrs.is_empty() {
                break;
            }
            pre_type_attrs.extend(attrs);
            let again = self.parse_decl_qualifiers();
            qualifiers = (
                qualifiers.0 || again.0,
                qualifiers.1 || again.1,
                qualifiers.2 || again.2,
                qualifiers.3 || again.3,
                qualifiers.4 || again.4,
                qualifiers.5 || again.5,
                qualifiers.6 || again.6,
            );
        }
        if self.pending_register && self.match_keyword(KeywordKind::Typedef) {
            self.note_register_storage("typedef");
            return self.parse_typedef((decl_line, decl_col));
        }
        // Clang ParseDecl.cpp, Parser::ParseEnumSpecifier and ParseDeclGroup:
        // an enum definition is a type specifier followed by ordinary declarators.
        // Parse it once and retain the definition as the head of the CST group.
        if self.check_keyword(KeywordKind::Enum) {
            let saved_lex = self.lexer.save_pos();
            let saved_tok = self.current.clone();
            self.advance();
            if self.current.kind == TokenKind::Identifier {
                self.advance();
            }
            let definition = matches!(
                self.current.kind,
                TokenKind::LBrace | TokenKind::Colon | TokenKind::Semicolon
            ) || self.at_c23_attribute_specifier();
            self.lexer.restore_pos(saved_lex);
            self.current = saved_tok;
            if definition {
                let origin = self.current.start;
                self.advance();
                let mut enumeration = self.parse_enum()?;
                if enumeration.name.is_none() && self.check(TokenKind::Semicolon) {
                    self.advance();
                    return Some(enumeration);
                }
                if self.previous.kind == TokenKind::Semicolon {
                    return Some(enumeration);
                }
                if self.check(TokenKind::Semicolon) {
                    self.advance();
                    return Some(enumeration);
                }
                if enumeration.name.is_none() {
                    // Synthetic tag in C's implementation-reserved namespace.
                    // The unique source offset identifies this anonymous enum;
                    // the definition keeps its original source coordinates.
                    enumeration.name = Some(format!("__tuzo_anon_enum_{origin}"));
                    enumeration
                        .attributes
                        .push("__tuzo_synthetic_enum_tag".into());
                }
                let mut base = CstType::new(TypePrim::Named);
                base.is_struct = true;
                base.tag = TagKind::Enum;
                base.name = enumeration.name.clone();
                base.is_const = qualifiers.2;
                let ty = self.parse_type_declarator_tail(base)?;
                enumeration.next = self
                    .parse_declaration_after_type(
                        ty,
                        qualifiers,
                        pre_type_attrs,
                        top_level_async,
                        (decl_line, decl_col),
                        false,
                        false,
                    )
                    .map(Box::new);
                return Some(enumeration);
            }
        }
        // Annotated: a top-level function's return type is a nullability
        // position (`nullable NPString *f(void)` / `NPString * _Nullable f(void)`).
        // Without this the annotation landed nowhere and the return direction of
        // the diagnostic could never fire.
        let inferred = self.pending_auto.is_some()
            && (matches!(self.current.kind, TokenKind::LParen | TokenKind::Star)
                || (self.current.kind == TokenKind::Identifier
                    && !self.is_type_name(self.current_text())
                    && self.current_text() != "__int128"));
        let gnu_inferred = self.pure_c
            && self.current.kind == TokenKind::Identifier
            && self.current_text() == "__auto_type";
        if inferred && self.pure_c && !self.c23 {
            self.error_at(&self.current.clone(), "'auto' type inference requires C23 in C mode; use '__auto_type' or an explicit type");
        }
        if gnu_inferred {
            self.advance();
        }
        let inferred = inferred || gnu_inferred;
        let return_type = if inferred {
            self.pending_auto = None;
            let mut t = CstType::new(TypePrim::Named);
            t.name = Some("auto".into());
            t
        } else {
            let outer_allow = std::mem::replace(&mut self.allow_register_spec, true);
            let parsed = self.parse_type_annotated();
            self.allow_register_spec = outer_allow;
            match parsed {
                Some(t) => t,
                None => {
                    // Fallback: treat unknown identifier as type name (like C parser)
                    if self.current.kind == TokenKind::Identifier {
                        let tname = self.current_text().to_string();
                        self.advance();
                        let mut t = CstType::new(TypePrim::Named);
                        t.name = Some(tname);
                        t
                    } else {
                        return None;
                    }
                }
            }
        };
        self.parse_declaration_after_type(
            return_type,
            qualifiers,
            pre_type_attrs,
            top_level_async,
            (decl_line, decl_col),
            inferred,
            gnu_inferred,
        )
    }

    fn parse_declaration_after_type(
        &mut self,
        mut return_type: CstType,
        mut qualifiers: (bool, bool, bool, bool, bool, bool, bool),
        pre_type_attrs: Vec<String>,
        top_level_async: bool,
        (decl_line, decl_col): (usize, usize),
        inferred: bool,
        gnu_inferred: bool,
    ) -> Option<CstDecl> {
        // (Declarator-position `const`/`volatile` are consumed inside
        // parse_type_full — qualifier between base and stars qualifies the
        // base, and must not be read as the declarator's name.)
        // Mid-declaration attributes between return type and name:
        // `void *__attribute__((warn_unused_result)) f(void);`
        let mut mid_attrs = self.parse_attributes();
        mid_attrs.splice(0..0, pre_type_attrs);
        // C23 declaration specifiers may follow the base type (`int constexpr
        // x`, 6.7p1 specifier ordering). Consume it here so it is not read as
        // the declarator's name. C17 never sees this keyword — the lexer keeps
        // it an identifier there.
        loop {
            if self.match_keyword(KeywordKind::Constexpr) {
                qualifiers.5 = true;
                self.constexpr_tok = Some(self.previous.clone());
            } else if self.match_keyword(KeywordKind::Auto) {
                self.note_auto_specifier();
            } else if self.match_keyword(KeywordKind::Register) {
                // ISO C 6.7.1 permits the storage-class specifier between the
                // base type and the declarator (`int register x`, `int
                // register *p`). It belongs to this declaration's bindings.
                self.note_register_storage("register");
            } else if self.pending_register && self.match_keyword(KeywordKind::Static) {
                self.note_register_storage("static");
            } else if self.pending_register && self.match_keyword(KeywordKind::Extern) {
                self.note_register_storage("extern");
            } else if self.pending_register && self.match_keyword(KeywordKind::Typedef) {
                self.note_register_storage("typedef");
            } else if self.pending_register && self.at_thread_storage() {
                let spelling = self.current_text();
                self.advance();
                self.note_register_storage(spelling);
            } else {
                break;
            }
        }
        if qualifiers.5 && qualifiers.2 {
            Self::mark_base_const(&mut return_type);
        }
        let mut groups = 0;
        if inferred {
            while self.match_token(TokenKind::LParen) {
                groups += 1;
            }
            if self.check(TokenKind::Star) {
                self.error_at(
                    &self.current.clone(),
                    "'auto' cannot be combined with pointer, array, block or qualifier declarators",
                );
                while self.match_token(TokenKind::Star) {}
            }
            if self.current.kind != TokenKind::Identifier {
                self.error_at(&self.current.clone(), i18n::expected_auto_identifier());
                return None;
            }
        }
        let (name_line, name_column) = (self.current.line, self.current.column);
        let name_span = if return_type.block_name.is_none() {
            self.current_token_span()
        } else {
            None
        };
        let name = if return_type.block_name.is_some() {
            // Block type consumed the name as block_name (e.g., int (^name)(params))
            return_type.block_name.clone().unwrap()
        } else if let Some(name) = self.parse_qualified_name_with_keywords() {
            name
        } else {
            if self.pending_register {
                self.error_at(&self.current.clone(), i18n::expected_declarator());
            }
            return None;
        };
        for _ in 0..groups {
            self.consume(TokenKind::RParen, i18n::expected_auto_declarator_close());
        }
        self.shadow_constexpr_name(&name);

        // `T (*name(outer))(inner)` — a function RETURNING a function pointer.
        // The declarator consumed the function's own parameter list into
        // `block_params` (see `returned_fnptr` in `parse_type_full`), so re-shape
        // it here: the returned pointer-to-function becomes the return type and
        // the recorded chain becomes the parameter list. Without this the shape
        // fell through to the variable path and died on the body's `{`.
        if return_type.is_fn_ptr
            && return_type.block_params.is_some()
            && return_type.subtype.as_ref().map_or(false, |s| s.is_fn_ptr)
        {
            let mut params: Vec<CstParam> = Vec::new();
            let mut cursor = return_type.block_params.clone();
            while let Some(mut p) = cursor {
                let next = p.next.take();
                let pname = p.name.take(); // the parameter's name rode here
                params.push(CstParam {
                    par_type: Some(Box::new(*p)),
                    name: pname,
                    external_name: None,
                    is_register: false,
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                    next: None,
                });
                cursor = next;
            }
            let ret = return_type
                .subtype
                .as_ref()
                .map(|b| (**b).clone())
                .unwrap_or_else(|| CstType::new(TypePrim::Int));
            self.reject_constexpr_at("'constexpr' can only be used in variable declarations");
            return self.parse_function_decl_with_params(
                ret,
                name,
                mid_attrs,
                top_level_async,
                (decl_line, decl_col),
                Some(params),
                qualifiers.0,
                qualifiers.6,
                qualifiers.1,
                name_line,
                name_column,
            );
        }

        // Function or variable?
        if self.check(TokenKind::LParen) {
            if gnu_inferred || (inferred && self.pure_c) {
                self.error_at(
                    &self.current.clone(),
                    "C type inference is only available for object definitions",
                );
            }
            self.reject_constexpr_at("'constexpr' can only be used in variable declarations");
            if qualifiers.2 {
                let mut base = &mut return_type;
                while base.is_pointer {
                    let Some(pointee) = &mut base.subtype else {
                        break;
                    };
                    base = pointee;
                }
                base.is_const = true;
            }
            self.parse_function_decl_or_definition(
                return_type,
                name,
                mid_attrs,
                top_level_async,
                (decl_line, decl_col),
                qualifiers.0,
                qualifiers.6,
                qualifiers.1,
                name_line,
                name_column,
            )
        } else {
            // Variable declaration
            let mut var = CstDecl {
                kind: CstDeclKind::Variable,
                line: decl_line,
                column: decl_col,
                name: Some(name.clone()),
                next: None,
                data: CstDeclData::Variable {
                    name_span,
                    var_type: Some(Box::new(return_type)),
                    initializer: None,
                    is_static: qualifiers.0,
                    is_extern: qualifiers.1,
                    is_const: qualifiers.2 || qualifiers.5,
                    is_block_qual: qualifiers.3,
                    is_weak: qualifiers.4,
                    is_constexpr: qualifiers.5,
                },
                attributes: mid_attrs.clone(),
                std_attributes: Vec::new(),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            };

            // Array suffix: name[size] — loop so multi-dimensional arrays
            // (`int m[2][3];`) nest exactly like struct fields do. `[[` starts
            // a C23 attribute specifier instead.
            while !self.at_c23_attribute_specifier() && self.match_token(TokenKind::LBracket) {
                let mut array_type = CstType::new(TypePrim::Named);
                if let CstDeclData::Variable {
                    ref mut var_type, ..
                } = var.data
                {
                    let base = var_type
                        .take()
                        .map(|t| *t)
                        .unwrap_or_else(|| CstType::new(TypePrim::Int));
                    array_type.subtype = Some(Box::new(base));
                    array_type.is_array = true;
                    let (size, name, bound) = self.parse_array_bound();
                    array_type.array_size = size;
                    array_type.array_size_name = name;
                    array_type.array_bound = bound.map(Box::new);
                    *var_type = Some(Box::new(array_type));
                }
                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
            }

            // Declarator attributes before the initializer:
            // `static const uuid_t id __attribute__((unused)) = {…};`
            // (Apple uuid/uuid.h UUID_DEFINE). They belong to this declarator.
            var.attributes.extend(self.parse_attributes());
            var.std_attributes
                .extend(self.parse_c23_attribute_specifiers());

            // Clang ParseDecl.cpp, ParseDeclarationAfterDeclaratorAndAttributes:
            // the complete declarator becomes visible before its initializer.
            self.shadow_type_name(&name);
            // Initializer
            if self.match_token(TokenKind::Assign) {
                let init = self.required_expression(|p| p.parse_assignment());
                if let CstDeclData::Variable {
                    ref mut initializer,
                    ..
                } = var.data
                {
                    *initializer = init.map(Box::new);
                }
            }
            // Built before the initializer — stamp the real end (see above).
            var.end_line = self.previous.end_line;
            var.end_column = self.previous.end_col;
            let cexpr_tok = self.constexpr_tok.take();
            if qualifiers.5 {
                self.finish_constexpr_decl(&name, &var.data, cexpr_tok.clone());
            }

            // GNU asm label on an object: `extern long timezone __asm("_"
            // "timezone");` (Apple's `_time.h`). Same reasoning as the
            // function form: the marker carries the symbol spelling to the
            // TUIR capability fence (C5a) and is otherwise inert.
            while self.check_keyword(KeywordKind::Asm) {
                if let Some(label) = self.parse_asm_label() {
                    var.attributes.push(format!("__tuzo_asm_label({label})"));
                }
                var.attributes.extend(self.parse_attributes());
                var.std_attributes
                    .extend(self.parse_c23_attribute_specifiers());
            }

            // Comma-separated declarations
            if self.match_token(TokenKind::Comma) {
                let mut head = Box::new(var);
                // Base type (without per-declarator pointer/array decorations)
                // cloned from the head so each subsequent declarator gets its
                // own `*`/`[]` applied on top — `T *a = x, *b = y;` and
                // `T a[N], b[M];` must work like C.
                let CstDeclData::Variable { var_type, .. } = &head.data else {
                    unreachable!()
                };
                let mut base = var_type.as_deref();
                while let Some(ty) = base.filter(|ty| ty.is_array || ty.is_pointer) {
                    base = ty.subtype.as_deref();
                }
                let base_type = base.cloned();
                let mut tail = &mut head;
                loop {
                    // Optional per-declarator pointer stars: `T *b`, `T **b`
                    let mut decl_type = base_type.clone();
                    let mut stars = 0usize;
                    while self.match_token(TokenKind::Star) {
                        stars += 1;
                    }
                    // Per-declarator const/volatile (`int *const a, *const b;`)
                    // — qualifier on THIS declarator's pointer level, and must
                    // not be read as the declarator's name.
                    let mut decl_const = false;
                    let mut decl_volatile = false;
                    let mut decl_restrict = false;
                    while {
                        let mut ate = false;
                        if self.match_keyword(KeywordKind::Const) {
                            decl_const = true;
                            ate = true;
                        }
                        if self.match_keyword(KeywordKind::Volatile) {
                            decl_volatile = true;
                            ate = true;
                        }
                        if self.match_keyword(KeywordKind::Restrict) {
                            decl_restrict = true;
                            ate = true;
                        }
                        ate
                    } {}
                    for _ in 0..stars {
                        let mut ptr = CstType::new(TypePrim::Named);
                        ptr.is_pointer = true;
                        ptr.is_const = decl_const;
                        ptr.is_volatile = decl_volatile;
                        ptr.is_restrict = decl_restrict;
                        ptr.subtype = Some(Box::new(
                            decl_type
                                .take()
                                .unwrap_or_else(|| CstType::new(TypePrim::Int)),
                        ));
                        decl_type = Some(ptr);
                    }
                    // Bare const on a non-pointer declarator (`const int a, b;`
                    // is normally handled by the leading-qualifier path, but a
                    // mid-list `T const b` must qualify b's type too).
                    if (decl_const || decl_volatile) && stars == 0 {
                        if let Some(dt) = decl_type.as_mut() {
                            if decl_const {
                                dt.is_const = true;
                            }
                            if decl_volatile {
                                dt.is_volatile = true;
                            }
                        }
                    }
                    if self.current.kind != TokenKind::Identifier {
                        // Not another declarator — restore position is not
                        // possible, so treat as a syntax error like C would.
                        self.consume(
                            TokenKind::Identifier,
                            i18n::expected_declaration_list_identifier(),
                        );
                        break;
                    }
                    let n = self.current_text().to_string();
                    self.shadow_constexpr_name(&n);
                    let name_span = self.current_token_span();
                    self.advance();
                    let mut next_var = CstDecl {
                        kind: CstDeclKind::Variable,
                        line: self.previous.line,
                        column: self.previous.column,
                        name: Some(n),
                        next: None,
                        data: CstDeclData::Variable {
                            name_span,
                            var_type: decl_type.map(Box::new), // None inherits type from first
                            initializer: None,
                            is_static: qualifiers.0,
                            is_extern: qualifiers.1,
                            is_const: qualifiers.2 || qualifiers.5,
                            is_block_qual: qualifiers.3,
                            is_weak: qualifiers.4,
                            is_constexpr: qualifiers.5,
                        },
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    };
                    // Array suffix on this declarator: `T a[2], b[3];` — loop
                    // for multi-dimensional (`b[2][3]`) and expression
                    // dimensions, same as the single-declarator path.
                    while !self.at_c23_attribute_specifier()
                        && self.match_token(TokenKind::LBracket)
                    {
                        let mut array_type = CstType::new(TypePrim::Named);
                        array_type.is_array = true;
                        let (size, name, bound) = self.parse_array_bound();
                        array_type.array_size = size;
                        array_type.array_size_name = name;
                        array_type.array_bound = bound.map(Box::new);
                        let inner = match &mut next_var.data {
                            CstDeclData::Variable { var_type, .. } => var_type
                                .take()
                                .map(|t| *t)
                                .unwrap_or_else(|| CstType::new(TypePrim::Int)),
                            _ => CstType::new(TypePrim::Int),
                        };
                        array_type.subtype = Some(Box::new(inner));
                        if let CstDeclData::Variable {
                            ref mut var_type, ..
                        } = next_var.data
                        {
                            *var_type = Some(Box::new(array_type));
                        }
                        self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                    }
                    if let Some(name) = &next_var.name {
                        self.shadow_type_name(name);
                    }
                    // Attribute on this declarator: `extern const T a
                    // __attribute__((x)), b __attribute__((y));`
                    // (Security/oidsalg.h).
                    next_var.attributes.extend(self.parse_attributes());
                    next_var
                        .std_attributes
                        .extend(self.parse_c23_attribute_specifiers());
                    if self.match_token(TokenKind::Assign) {
                        if let CstDeclData::Variable {
                            ref mut initializer,
                            ..
                        } = next_var.data
                        {
                            *initializer = self
                                .required_expression(|p| p.parse_assignment())
                                .map(Box::new);
                        }
                    }
                    next_var.end_line = self.previous.end_line;
                    next_var.end_column = self.previous.end_col;
                    if qualifiers.5 {
                        let n_name = next_var.name.clone().unwrap_or_default();
                        self.finish_constexpr_decl(&n_name, &next_var.data, cexpr_tok.clone());
                    }
                    tail.next = Some(Box::new(next_var));
                    tail = tail.next.as_mut().unwrap();
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
                self.consume(TokenKind::Semicolon, i18n::expected_declaration_semicolon());
                return Some(*head);
            }

            self.consume(TokenKind::Semicolon, i18n::expected_declaration_semicolon());
            Some(var)
        }
    }

    fn at_thread_storage(&self) -> bool {
        self.current.kind == TokenKind::Identifier
            && (matches!(
                self.current_text(),
                "__thread" | "__thread__" | "_Thread_local"
            ) || (self.c23 && self.current_text() == "thread_local"))
    }

    // Clang DeclSpec.cpp, DeclSpec::SetStorageClassSpec reports repeated
    // ordinary storage specifiers at the later token.
    fn note_register_storage(&mut self, spelling: &'a str) {
        let token = self.previous.clone();
        if spelling == "register" {
            if self.pending_register {
                let (file, line) = self.file_of_line_mapped(token.line);
                self.diagnostics.push(
                    Diagnostic::warning(
                        file,
                        line,
                        token.column,
                        "duplicate 'register' declaration specifier",
                    )
                    .with_end_col(token.column + token.length),
                );
            } else if let Some(first) = self.register_conflicting_storage {
                self.error_at(
                    &token,
                    &format!("cannot combine with previous '{first}' declaration specifier"),
                );
            }
            self.pending_register = true;
        } else {
            if self.pending_register {
                self.error_at(
                    &token,
                    "cannot combine with previous 'register' declaration specifier",
                );
            }
            self.register_conflicting_storage.get_or_insert(spelling);
        }
    }

    fn note_auto_specifier(&mut self) {
        let token = self.previous.clone();
        if self.pending_auto.is_some() {
            self.error_at(&token, "duplicate 'auto' declaration specifier");
        } else {
            self.pending_auto = Some(token);
        }
    }

    fn parse_decl_qualifiers(&mut self) -> (bool, bool, bool, bool, bool, bool, bool) {
        let mut is_static = false;
        let mut is_extern = false;
        let mut is_const = false;
        let mut is_block = false;
        let mut is_weak = false;
        let mut is_constexpr = false;
        let mut is_inline = false;
        loop {
            if self.match_keyword(KeywordKind::Static) {
                self.note_register_storage("static");
                is_static = true;
            } else if self.match_keyword(KeywordKind::Register) {
                self.note_register_storage("register");
            } else if self.at_thread_storage() {
                let spelling = self.current_text();
                self.pending_thread_local = true;
                self.advance();
                self.note_register_storage(spelling);
            } else if self.match_keyword(KeywordKind::Extern) {
                self.note_register_storage("extern");
                is_extern = true;
            } else if self.match_keyword(KeywordKind::Const) {
                is_const = true;
            } else if self.match_keyword(KeywordKind::Auto) {
                self.note_auto_specifier();
            } else if self.match_keyword(KeywordKind::Constexpr) {
                // C23 storage-class specifier (6.7.1). Only the declaration
                // path turns it into an object; typedef/parameter/struct-member
                // positions report it where they consume the type.
                is_constexpr = true;
                self.constexpr_tok = Some(self.previous.clone());
            } else if self.match_keyword(KeywordKind::Block) {
                is_block = true;
            } else if self.match_keyword(KeywordKind::Weak) {
                is_weak = true;
            } else if self.match_keyword(KeywordKind::Inline) {
                is_inline = true;
            }
            // C11 alignment specifier sits among the declaration specifiers:
            // `static _Alignas(16) int g;`. It lands in `pending_alignas`
            // and the declaration drains it into its attribute list.
            else if self.check_keyword(KeywordKind::Alignas) {
                self.parse_alignas_specifier();
            } else {
                break;
            }
        }
        (
            is_static,
            is_extern,
            is_const,
            is_block,
            is_weak,
            is_constexpr,
            is_inline,
        )
    }

    /// Report `constexpr` where C23 only allows an object declaration
    /// (6.7.1p2). Consumes the pending specifier so the following tokens are
    /// parsed normally after the diagnostic.
    fn reject_constexpr_at(&mut self, message: &str) {
        if let Some(tok) = self.constexpr_tok.take() {
            self.error_at(&tok, message);
        } else if self.check_keyword(KeywordKind::Constexpr) {
            let tok = self.current.clone();
            self.error_at(&tok, message);
            self.advance();
        }
    }

    /// `_Static_assert`-style constant-expression test for a `constexpr`
    /// initializer (6.7.1p3): literals, earlier `constexpr` objects, earlier
    /// enumerators, `sizeof`/`_Alignof`, and operators over those. Anything
    /// that reads an object at run time (`x`, `f()`, `*p`, `a[i]`) is not a
    /// constant expression.
    fn is_constexpr_constant(&self, e: &CstExpr) -> bool {
        match &e.data {
            CstExprData::Integer(_)
            | CstExprData::Char(_)
            | CstExprData::Bool(_)
            | CstExprData::Float(_)
            | CstExprData::FloatRaw(_)
            | CstExprData::String(_) => true,
            // Earlier enumerators are file-scope integer constants; earlier
            // `constexpr` objects are constants by construction. `None` marks
            // an opaque-but-constant value.
            CstExprData::Ident(name) => {
                self.constexpr_consts.contains_key(name)
                    || self.lookup_enum_constant(name, &self.enum_consts).is_some()
            }
            CstExprData::Paren(inner) => self.is_constexpr_constant(inner),
            CstExprData::Dot { object, .. } => self.is_constexpr_constant(object),
            CstExprData::Subscript { object, key } => {
                self.is_constexpr_constant(object) && self.is_constexpr_constant(key)
            }
            CstExprData::Cast { expr, .. } => self.is_constexpr_constant(expr),
            CstExprData::Sizeof { .. } | CstExprData::Alignof(_) => true,
            CstExprData::Unary {
                op,
                operand,
                is_postfix,
            } => !*is_postfix && matches!(op, 5 | 6 | 7 | 8) && self.is_constexpr_constant(operand),
            CstExprData::Binary { left, right, .. } => {
                self.is_constexpr_constant(left) && self.is_constexpr_constant(right)
            }
            CstExprData::Ternary {
                cond,
                true_expr,
                false_expr,
            } => {
                if !self.is_constexpr_constant(cond) {
                    return false;
                }
                let mut test = cond.as_ref();
                while let CstExprData::Paren(inner) = &test.data {
                    test = inner;
                }
                match &test.data {
                    CstExprData::Integer(value) | CstExprData::Char(value) => {
                        self.is_constexpr_constant(if *value != 0 { true_expr } else { false_expr })
                    }
                    CstExprData::Bool(value) => {
                        self.is_constexpr_constant(if *value { true_expr } else { false_expr })
                    }
                    // The backend evaluates conditions that require C type conversions.
                    _ => {
                        self.is_constexpr_constant(true_expr)
                            || self.is_constexpr_constant(false_expr)
                    }
                }
            }
            CstExprData::InitList(items) => items.iter().all(|i| self.is_constexpr_constant(i)),
            CstExprData::DesignatedInit { expr, .. } => self.is_constexpr_constant(expr),
            _ => false,
        }
    }

    fn shadow_constexpr_name(&mut self, name: &str) {
        self.constexpr_consts.remove(name);
    }

    // Diagnose obvious non-null initializers here. Typed constant evaluation
    // handles expressions whose value depends on conversions or object types.
    fn may_initialize_constexpr_pointer(&self, e: &CstExpr) -> bool {
        match &e.data {
            CstExprData::Integer(value) | CstExprData::Char(value) => *value == 0,
            CstExprData::Bool(value) => !*value,
            CstExprData::Paren(inner) => self.may_initialize_constexpr_pointer(inner),
            CstExprData::InitList(items) => items
                .iter()
                .all(|item| self.may_initialize_constexpr_pointer(item)),
            CstExprData::Cast { target_type, expr } if target_type.is_pointer => {
                self.may_initialize_constexpr_pointer(expr)
            }
            CstExprData::Ternary { cond, .. } => self.is_constexpr_constant(cond),
            _ => self.is_constexpr_constant(e),
        }
    }

    /// Put an explicit `const` from a `constexpr` declaration onto the base
    /// type. `constexpr` emits its own specifier and implies `const`, so the
    /// codegen fold for a decl-level `const` is skipped; the explicit `const`
    /// still has to survive in the type spelling (`constexpr const char *p`).
    fn mark_base_const(t: &mut CstType) {
        let mut cur = t;
        loop {
            if !(cur.is_pointer || cur.is_array) {
                break;
            }
            cur = match cur.subtype.as_deref_mut() {
                Some(sub) => sub,
                None => break,
            };
        }
        cur.is_const = true;
    }

    /// Enforce C23 6.7.1 on one `constexpr` declarator and register its name
    /// for later constant-expression checks. `data` is the just-built
    /// `CstDeclData::Variable`, so array suffixes and the initializer are
    /// already in place.
    fn finish_constexpr_decl(&mut self, name: &str, data: &CstDeclData, tok: Option<Token>) {
        let (var_type, initializer, is_extern) = match data {
            CstDeclData::Variable {
                var_type,
                initializer,
                is_extern,
                ..
            } => (var_type, initializer, *is_extern),
            _ => return,
        };
        let tok = tok.unwrap_or_else(|| self.previous.clone());

        // 6.7.1p3: no other storage class may combine with `constexpr`.
        if is_extern {
            self.error_at(
                &tok,
                "cannot combine 'constexpr' with 'extern' in one declaration",
            );
        }
        if self.pending_thread_local {
            self.error_at(
                &tok,
                "cannot combine 'constexpr' with '_Thread_local' in one declaration",
            );
        }

        // Top-level qualifiers (through array element levels — a `constexpr`
        // array object is an array of `volatile` elements, not a volatile
        // object). Pointee qualifiers are the pointer rule's business.
        let mut level = var_type.as_deref();
        while let Some(t) = level {
            if t.is_volatile {
                self.error_at(
                    &tok,
                    &format!("constexpr variable '{}' cannot be volatile-qualified", name),
                );
            }
            // `_Atomic(T)` carries `is_atomic_type`; the qualifier spelling
            // (`_Atomic T`) carries `is_atomic`. Both are atomic types.
            if t.is_atomic || t.is_atomic_type {
                self.error_at(
                    &tok,
                    &format!("constexpr variable '{}' cannot be _Atomic-qualified", name),
                );
            }
            level = if t.is_array {
                t.subtype.as_deref()
            } else {
                None
            };
        }

        let Some(init) = initializer.as_deref() else {
            self.error_at(
                &tok,
                &format!(
                    "constexpr variable '{}' must be initialized by a constant expression",
                    name
                ),
            );
            self.constexpr_consts.insert(name.to_string(), None);
            return;
        };

        let is_pointer = var_type.as_deref().map_or(false, |t| t.is_pointer);
        if is_pointer && !self.may_initialize_constexpr_pointer(init) {
            self.error_at(&tok, "constexpr pointer initializer is not null");
            self.constexpr_consts.insert(name.to_string(), None);
            return;
        }
        if !self.is_constexpr_constant(init) {
            self.error_at(
                &tok,
                &format!(
                    "constexpr variable '{}' must be initialized by a constant expression",
                    name
                ),
            );
            self.constexpr_consts.insert(name.to_string(), None);
            return;
        }

        // Keep an integer value for integer-typed objects so a later
        // `constexpr` initializer (or its `nullptr` test) can fold it.
        let foldable = !is_pointer
            && var_type.as_deref().map_or(false, |t| {
                !t.is_array
                    && !t.is_struct
                    && matches!(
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
            });
        let value = if foldable {
            let mut seen = self.enum_consts.clone();
            for (k, v) in &self.constexpr_consts {
                seen.insert(k.clone(), *v);
            }
            match self.fold_enum_const(init, &seen) {
                Folded::Value(v) => Some(v),
                Folded::Opaque | Folded::NotConstant => None,
            }
        } else {
            None
        };
        self.constexpr_consts.insert(name.to_string(), value);
    }

    fn parse_typedef(&mut self, start: (usize, usize)) -> Option<CstDecl> {
        self.register_conflicting_storage.get_or_insert("typedef");
        while self.match_keyword(KeywordKind::Register) {
            self.note_register_storage("register");
        }
        // C23 6.7.1p2: `constexpr` is an object storage class, never a typedef
        // specifier (`typedef constexpr int T;` / `typedef int constexpr T;`).
        self.reject_constexpr_at("typedef cannot be constexpr");
        // `typedef enum {...} Alias;` — delegate to parse_enum (which handles
        // optional tag name + brace body + members), then take trailing alias.
        // The struct/union branch below only handles Struct/Union, so without
        // this Enum branch `typedef enum {...} GameState;` fell through to
        // parse_type_full and dropped all enum members.
        if self.current.kind == TokenKind::Keyword && self.current.keyword == KeywordKind::Enum {
            // Consume the `enum` keyword so parse_enum sees the tag name or `{`
            // (parse_enum expects current to be IDENT or LBrace, NOT the enum kw).
            self.advance();
            // `typedef enum Tag Alias;` — a tag reference with a trailing alias and
            // NO body. parse_enum's tag-reference path expects `;` immediately after
            // the tag, so it trips on the alias. Detect this two-identifier form and
            // build the typedef directly; the tag itself is normally defined elsewhere
            // (e.g. `enum Tag {…};` a few lines up), so only the alias needs a name.
            if self.current.kind == TokenKind::Identifier {
                let saved_lex = self.lexer.save_pos();
                let saved_tok = self.current.clone();
                let tag = self.current_text().to_string();
                self.advance();
                if self.current.kind == TokenKind::Identifier {
                    let alias = self.current_text().to_string();
                    let alias_span = self.current_token_span();
                    self.advance();
                    self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
                    self.add_type_name(&tag);
                    self.add_type_name(&alias);
                    return Some(CstDecl {
                        kind: CstDeclKind::Typedef,
                        line: start.0,
                        column: start.1,
                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                        name: Some(alias.clone()),
                        next: None,
                        data: CstDeclData::Typedef {
                            alias_type: Some(Box::new(CstType {
                                prim: TypePrim::Named,
                                is_struct: true,
                                tag: TagKind::Enum,
                                name: Some(tag),
                                ..CstType::new(TypePrim::Named)
                            })),
                            struct_fields: Vec::new(),
                            alias_span,
                        },
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),
                    });
                }
                // Not the alias form (`enum Tag {` or `enum Tag;`) — rewind.
                self.lexer.restore_pos(saved_lex);
                self.current = saved_tok;
            }
            let mut enum_decl = self.parse_enum()?;
            // Availability attributes may sit between the body and the alias:
            // `} API_AVAILABLE(macos(12.0)) DNSServiceAAAAPolicy;` (dns_sd.h).
            let leading_attrs = self.parse_attributes();
            if !leading_attrs.is_empty() {
                enum_decl.attributes.extend(leading_attrs);
            }
            if self.current.kind == TokenKind::Identifier {
                let alias = self.current_text().to_string();
                self.advance();
                enum_decl.attributes.extend(self.parse_attributes());
                self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
                self.add_type_name(&alias);
                if let CstDeclData::Enum { .. } = enum_decl.data {
                    enum_decl.name = Some(alias);
                }
                return Some(enum_decl);
            }
            self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
            return Some(enum_decl);
        }
        if self.current.kind == TokenKind::Keyword
            && (self.current.keyword == KeywordKind::Struct
                || self.current.keyword == KeywordKind::Union)
        {
            let is_union = self.current.keyword == KeywordKind::Union;
            let saved_lex = self.lexer.save_pos();
            let saved_tok = self.current.clone();
            self.advance();
            // Tag-position attributes: GNU spelling (`typedef struct
            // __attribute__((packed)) S { … } S;`) and C23 spelling
            // (`typedef struct [[gnu::packed]] S { … } S;`). They belong to the
            // aggregate and are re-emitted between `struct` and the tag, the
            // only position C accepts for them.
            let mut aggregate_attrs = Vec::new();
            let mut aggregate_std_attrs = Vec::new();
            loop {
                let before = self.current.start;
                aggregate_attrs.extend(self.parse_attributes());
                aggregate_std_attrs.extend(self.parse_c23_attribute_specifiers());
                if self.current.start == before {
                    break;
                }
            }
            let _anon = false;
            if self.current.kind == TokenKind::Identifier {
                // Named struct
                let name = self.current_text().to_string();
                self.advance();
                if self.check(TokenKind::LBrace) {
                    let struct_decl = self.parse_struct_body(is_union)?;
                    aggregate_attrs.extend(self.parse_attributes());
                    self.add_type_name(&name);
                    // `typedef struct Tag { … } Alias;` / `} *Ptr;` / `} A, B;`
                    // — the body always defines the tag; one or more typedef
                    // declarators follow it.
                    if !self.check(TokenKind::Semicolon) {
                        let mut typedef_decl = self.parse_typedef_declarators(
                            start,
                            CstType {
                                prim: TypePrim::Named,
                                is_struct: true,
                                tag: if is_union {
                                    TagKind::Union
                                } else {
                                    TagKind::Struct
                                },
                                name: Some(name),
                                ..CstType::new(TypePrim::Named)
                            },
                            struct_decl,
                            aggregate_attrs,
                        )?;
                        typedef_decl
                            .std_attributes
                            .splice(0..0, aggregate_std_attrs);
                        return Some(typedef_decl);
                    }
                    self.consume(TokenKind::Semicolon, i18n::expected_struct_semicolon());
                    return Some(CstDecl {
                        kind: CstDeclKind::Struct,
                        line: start.0,
                        column: start.1,
                        name: Some(name),
                        next: None,
                        data: CstDeclData::Aggregate {
                            fields: struct_decl,
                            is_union,
                            is_forward: false,
                        },
                        attributes: aggregate_attrs,
                        std_attributes: aggregate_std_attrs,

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
                // `typedef struct Tag Alias;` / `… Alias[N];` / `… *Alias;` —
                // a tag reference (the tag may be only forward-declared) with
                // declarators. Rewind to the `struct`/`union` keyword and let
                // the general typedef path parse the whole specifier sequence;
                // it also records the struct/union tag kind on the type.
                if !self.check(TokenKind::Semicolon) {
                    self.lexer.restore_pos(saved_lex);
                    self.current = saved_tok;
                    return self.parse_typedef_general(start);
                }
                // Forward declaration
                self.consume(TokenKind::Semicolon, i18n::expected_struct_semicolon());
                return Some(CstDecl {
                    kind: CstDeclKind::Struct,
                    line: start.0,
                    column: start.1,
                    name: Some(name),
                    next: None,
                    data: CstDeclData::Aggregate {
                        fields: Vec::new(),
                        is_union,
                        is_forward: true,
                    },
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            // Anonymous struct/union
            if self.check(TokenKind::LBrace) {
                let fields = self.parse_struct_body(is_union)?;
                aggregate_attrs.extend(self.parse_attributes());
                if self.is_name_token() {
                    // Snapshot before the first declarator: a multi-declarator
                    // list (`typedef struct { … } A, *B;`, Security's
                    // cssmtype.h) is re-parsed by the shared declarator path,
                    // which reads the alias names itself.
                    let before_alias_lex = self.lexer.save_pos();
                    let before_alias_tok = self.current.clone();
                    let alias = self.current_text().to_string();
                    let alias_span = self.current_token_span();
                    self.advance();
                    // `typedef struct { … } Name __attribute__((unused));` —
                    // MIG-generated request/reply structs put the attribute
                    // after the alias.
                    let first_attrs = self.parse_attributes();
                    if self.check(TokenKind::Comma) {
                        self.lexer.restore_pos(before_alias_lex);
                        self.current = before_alias_tok;
                        // The first alias also names the anonymous aggregate
                        // for codegen; `*B` etc. then refer to `struct A`.
                        let base = CstType {
                            prim: TypePrim::Named,
                            is_struct: true,
                            tag: if is_union {
                                TagKind::Union
                            } else {
                                TagKind::Struct
                            },
                            name: Some(alias),
                            ..CstType::new(TypePrim::Named)
                        };
                        let mut typedef_decl =
                            self.parse_typedef_declarators(start, base, fields, aggregate_attrs)?;
                        typedef_decl
                            .std_attributes
                            .splice(0..0, aggregate_std_attrs);
                        return Some(typedef_decl);
                    }
                    aggregate_attrs.extend(first_attrs);
                    self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
                    self.add_type_name(&alias);
                    return Some(CstDecl {
                        kind: CstDeclKind::Typedef,
                        line: start.0,
                        column: start.1,
                        name: Some(alias),
                        next: None,
                        data: CstDeclData::Typedef {
                            alias_type: None,
                            struct_fields: fields,
                            alias_span,
                        },
                        attributes: aggregate_attrs,
                        std_attributes: aggregate_std_attrs,

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
                self.consume(TokenKind::Semicolon, i18n::expected_struct_semicolon());
                return Some(CstDecl {
                    kind: CstDeclKind::Struct,
                    line: start.0,
                    column: start.1,
                    name: None,
                    next: None,
                    data: CstDeclData::Aggregate {
                        fields,
                        is_union,
                        is_forward: false,
                    },
                    attributes: aggregate_attrs,
                    std_attributes: aggregate_std_attrs,

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
            self.consume(TokenKind::Semicolon, i18n::expected_struct_semicolon());
            return None;
        }

        // typedef type name;
        // Support `typedef enum { ... } Name;` — parse the enum body inline,
        // then take the trailing identifier as the alias name. Return an Enum
        // decl (not Typedef) so elaborator/codegen emit `enum Name {...};` +
        // `typedef enum Name Name;` and the members are preserved. Returning
        // Typedef with `alias_type=None` previously dropped all enum members.
        if self.check_keyword(KeywordKind::Enum) {
            let mut enum_decl = self.parse_enum()?;
            // Availability attributes may sit between the body and the alias:
            // `} API_AVAILABLE(macos(12.0)) DNSServiceAAAAPolicy;` (dns_sd.h).
            let leading_attrs = self.parse_attributes();
            if !leading_attrs.is_empty() {
                enum_decl.attributes.extend(leading_attrs);
            }
            // Optional trailing alias identifier: `} AliasName;`
            if self.current.kind == TokenKind::Identifier {
                let alias = self.current_text().to_string();
                self.advance();
                enum_decl.attributes.extend(self.parse_attributes());
                self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
                self.add_type_name(&alias);
                // Override the enum decl's name to the trailing alias so codegen
                // emits `typedef enum Alias Alias;` matching the source form.
                if let CstDeclData::Enum { .. } = enum_decl.data {
                    enum_decl.name = Some(alias);
                }
                return Some(enum_decl);
            }
            self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
            return Some(enum_decl);
        }

        self.parse_typedef_general(start)
    }

    /// `typedef <type> <declarators>;` — the slow path for aliases that are not
    /// one of the tagged struct/union/enum shapes above: pointer, array, block
    /// or function declarators after a full type specifier. `typedef struct Tag
    /// *Alias;` lands here after the tagged fast path rewinds to the keyword.
    fn parse_typedef_general(&mut self, start: (usize, usize)) -> Option<CstDecl> {
        // Annotated: a block typedef's result type is a nullability position —
        // `typedef nullable NPString * (^Getter)(void);` is the block equivalent
        // of a nullable return type. Without this the leading annotation landed
        // nowhere and the typedef failed to parse.
        let alias_type = self.parse_type_annotated();
        while self.match_keyword(KeywordKind::Register) {
            self.note_register_storage("register");
        }
        // Post-type specifier position: `typedef int constexpr T;`.
        self.reject_constexpr_at("typedef cannot be constexpr");
        let mut decl_attrs = self.parse_attributes();
        // Check if the type has a block_name (e.g. typedef int (^name)(params) → name is the alias)
        if let Some(ref at) = alias_type {
            if let Some(ref block_name) = at.block_name {
                let name = block_name.clone();
                // Trailing declarator attributes after the parenthesized name:
                // `typedef krb5_error_code (*cb)(...) __attribute__((deprecated));`
                // (krb5.h) — clang accepts them after the parameter list.
                decl_attrs.extend(self.parse_attributes());
                let trailing_std_attrs = self.parse_c23_attribute_specifiers();
                self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
                self.add_type_name(&name);
                return Some(CstDecl {
                    kind: CstDeclKind::Typedef,
                    line: start.0,
                    column: start.1,
                    name: Some(name),
                    next: None,
                    data: CstDeclData::Typedef {
                        alias_type: Some(Box::new(at.clone())),
                        struct_fields: Vec::new(),
                        // The alias name was consumed inside parse_type_annotated
                        // (block declarator), so no token span is available here.
                        alias_span: None,
                    },
                    attributes: decl_attrs,
                    std_attributes: trailing_std_attrs,

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                });
            }
        }
        // `typedef Ret (Name)(params);` — a parenthesized declarator around the
        // alias (usbuf.h's `sbuf_drain_func`); the declarator path looks
        // through the paren. `Class` / `SEL` / `instancetype` / `id` are valid
        // alias names (objc.h: `typedef struct objc_class *Class;`).
        if self.is_name_token() || self.check(TokenKind::LParen) {
            let base = alias_type.unwrap_or_else(|| CstType::new(TypePrim::Int));
            return self.parse_typedef_declarators(start, base, Vec::new(), decl_attrs);
        }
        self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
        None
    }

    /// `typedef <base> a, *b, c[N];` — one Typedef node per declarator, chained
    /// through `next` (the header index and the elaborator both walk that
    /// chain). `struct_fields` belongs to the FIRST declarator only: it is what
    /// makes codegen emit the aggregate body, and repeating it would duplicate
    /// the definition.
    fn parse_typedef_declarators(
        &mut self,
        start: (usize, usize),
        base: CstType,
        struct_fields: Vec<CstDecl>,
        attrs: Vec<String>,
    ) -> Option<CstDecl> {
        let mut decls: Vec<CstDecl> = Vec::new();
        loop {
            let mut ty = base.clone();
            while self.match_token(TokenKind::Star) {
                let mut ptr = CstType::new(ty.prim);
                ptr.is_pointer = true;
                ptr.name = ty.name.clone();
                ptr.is_struct = ty.is_struct;
                ptr.tag = ty.tag;
                ptr.subtype = Some(Box::new(ty));
                ty = ptr;
            }
            // `typedef Ret (Name)(params);` — the declarator wraps the alias
            // name in parentheses (a lone identifier inside them, as in
            // usbuf.h's `sbuf_drain_func`). A `*` (with optional qualifiers)
            // before the name makes it a function POINTER:
            // `typedef krb5_error_code (*cb)(krb5_context);` (krb5.h).
            let mut paren_name = None;
            let mut paren_ptr = false;
            if self.check(TokenKind::LParen) {
                let saved_lex = self.lexer.save_pos();
                let saved_tok = self.current.clone();
                self.advance(); // `(`
                while self.match_token(TokenKind::Star) {
                    paren_ptr = true;
                    let mut first = None;
                    let _ = self.parse_array_qualifier_run(&mut first);
                }
                if self.is_name_token() {
                    let name_lex = self.lexer.save_pos();
                    let name_tok = self.current.clone();
                    let n = self.current_text().to_string();
                    let span = self.current_token_span();
                    self.advance();
                    if self.check(TokenKind::RParen) {
                        self.advance();
                        paren_name = Some((n, span));
                    } else {
                        self.lexer.restore_pos(name_lex);
                        self.current = name_tok;
                    }
                }
                if paren_name.is_none() {
                    paren_ptr = false;
                    self.lexer.restore_pos(saved_lex);
                    self.current = saved_tok;
                }
            }
            let (name, alias_span) = match paren_name {
                Some((n, span)) => (n, span),
                None => {
                    // `Class` / `SEL` / `instancetype` / `id` are legal alias
                    // names as well (objc.h: `typedef struct objc_class *Class;`).
                    if !self.is_name_token() {
                        self.error_at(&self.current.clone(), i18n::expected_typedef_identifier());
                        break;
                    }
                    let n = self.current_text().to_string();
                    let span = self.current_token_span();
                    self.advance();
                    (n, span)
                }
            };
            // `typedef Ret Name(params);` — a function TYPE typedef. The
            // declarator name sits between the return type and the parameter
            // list, so it is recorded on the node (rendered `ret name(params)`),
            // not appended as a separate alias.
            if self.check(TokenKind::LParen) {
                self.advance();
                let mut ft = CstType::new(ty.prim);
                if paren_ptr {
                    // `typedef Ret (*name)(params);` — a function POINTER
                    // typedef: `name` is the pointer, so the rendered C is
                    // `Ret (*name)(params)`.
                    ft.is_fn_ptr = true;
                    ft.is_pointer = true;
                } else {
                    ft.is_function_type = true;
                }
                ft.block_name = Some(name.clone());
                ft.subtype = Some(Box::new(ty));
                self.parse_function_type_params(&mut ft);
                ty = ft;
            } else if paren_ptr {
                // `typedef Ret (*name);` — a plain pointer declarator in parens.
                let mut ptr = CstType::new(ty.prim);
                ptr.is_pointer = true;
                ptr.name = ty.name.clone();
                ptr.is_struct = ty.is_struct;
                ptr.tag = ty.tag;
                ptr.subtype = Some(Box::new(ty));
                ty = ptr;
            }
            // Array suffix binds tighter than the stars: `typedef int *A[3];`
            // is an array of three pointers. A C23 attribute's `[[` is not a
            // subscript — without this guard `typedef int T [[deprecated]];`
            // became the array type `int[[deprecated]]`.
            while !self.at_c23_attribute_specifier() && self.match_token(TokenKind::LBracket) {
                let (size, size_name, bound) = self.parse_array_bound();
                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                let mut arr = CstType::new(TypePrim::Named);
                arr.subtype = Some(Box::new(ty));
                arr.is_array = true;
                arr.array_size = size;
                arr.array_size_name = size_name;
                arr.array_bound = bound.map(Box::new);
                ty = arr;
            }
            self.add_type_name(&name);
            // Trailing declarator attributes: `typedef struct { … } T
            // __attribute__((unused));` (MIG request/reply structs).
            let mut decl_attrs = attrs.clone();
            decl_attrs.extend(self.parse_attributes());
            let fields = if decls.is_empty() {
                struct_fields.clone()
            } else {
                Vec::new()
            };
            decls.push(CstDecl {
                kind: CstDeclKind::Typedef,
                line: start.0,
                column: start.1,
                name: Some(name),
                next: None,
                data: CstDeclData::Typedef {
                    alias_type: Some(Box::new(ty)),
                    struct_fields: fields,
                    alias_span,
                },
                attributes: decl_attrs,
                std_attributes: Vec::new(),
                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        // C23 attributes may trail the declarator list
        // (`typedef int T [[deprecated]];`). They bind to the last declarator
        // and are parsed BEFORE the `;` so the next declaration keeps its own
        // leading attribute specifiers.
        let trailing_std_attrs = self.parse_c23_attribute_specifiers();
        if !trailing_std_attrs.is_empty() {
            if let Some(last) = decls.last_mut() {
                last.std_attributes.extend(trailing_std_attrs);
            }
        }
        self.consume(TokenKind::Semicolon, i18n::expected_top_level_semicolon());
        // A typedef's pinned extent includes its terminating `;` (see
        // `tests/cst_spans.rs`); the declarators were built before it was
        // consumed, so extend the last one.
        if let Some(last) = decls.last_mut() {
            last.end_line = self.previous.end_line;
            last.end_column = self.previous.end_col;
        }
        // Link the chain back-to-front; the head is the first declarator.
        let mut head: Option<Box<CstDecl>> = None;
        for mut d in decls.into_iter().rev() {
            d.next = head.take();
            head = Some(Box::new(d));
        }
        head.map(|b| *b)
    }

    // Clang SemaType.cpp, Sema::BuildArrayType: keep the bound expression for semantic evaluation.
    fn parse_array_bound(&mut self) -> (i32, Option<String>, Option<CstExpr>) {
        if self.check(TokenKind::RBracket) {
            return (0, None, None);
        }
        // C99 6.7.5.2: qualifiers and `static` inside array brackets only
        // exist in a function prototype's parameter declarator; this helper
        // is called from every OTHER array position (declarations, struct
        // fields, ivars, properties), so report clang's diagnostic and skip
        // the bracket contents instead of failing the expression parse.
        if self.reject_array_declarator_qualifier() {
            return (0, None, None);
        }
        let start = self.current.start;
        let bound = self.required_expression(|p| p.parse_assignment());
        let end = self.previous.start + self.previous.length;
        let text = if start <= end && end <= self.source.len() {
            self.source[start..end].trim().to_string()
        } else {
            String::new()
        };
        if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
            return (text.parse::<i32>().unwrap_or(0), None, None);
        }
        if text.is_empty() {
            return (0, None, None);
        }
        (0, Some(text), bound)
    }

    /// Report and swallow a qualifier/`static` where an array declarator
    /// qualifier is not allowed (i.e. outside a function prototype). The `[`
    /// is already consumed; stops at the closing `]` so the caller can consume
    /// it and keep parsing. Returns false when the token is not a qualifier.
    fn reject_array_declarator_qualifier(&mut self) -> bool {
        let is_static = self.check_keyword(KeywordKind::Static);
        let is_qual = matches!(
            self.current.keyword,
            KeywordKind::Const
                | KeywordKind::Volatile
                | KeywordKind::Restrict
                | KeywordKind::Atomic
        ) && self.current.kind == TokenKind::Keyword;
        if !is_static && !is_qual {
            return false;
        }
        let token = self.current.clone();
        let msg = if self.in_param_array_ctx > 0 {
            // Inside a prototype the only way a qualifier starts a dimension
            // is a malformed list such as `[const static restrict 4]`; clang
            // reports the missing expression, not the prototype rule.
            "expected expression"
        } else if is_static {
            "'static' used in array declarator outside of function prototype"
        } else {
            "type qualifier used in array declarator outside of function prototype"
        };
        self.error_at(&token, msg);
        while !self.check(TokenKind::RBracket)
            && !self.check(TokenKind::Eof)
            && !self.check(TokenKind::Semicolon)
            && !self.check(TokenKind::Comma)
        {
            self.advance();
        }
        true
    }

    /// Consume a run of C type qualifiers inside array brackets.
    fn parse_array_qualifier_run(&mut self, first: &mut Option<Token>) -> (bool, bool, bool, bool) {
        let (mut c, mut v, mut r, mut a) = (false, false, false, false);
        while self.current.kind == TokenKind::Keyword {
            let flag = match self.current.keyword {
                KeywordKind::Const => &mut c,
                KeywordKind::Volatile => &mut v,
                KeywordKind::Restrict => &mut r,
                KeywordKind::Atomic => &mut a,
                _ => break,
            };
            if first.is_none() {
                *first = Some(self.current.clone());
            }
            *flag = true;
            self.advance();
        }
        (c, v, r, a)
    }

    /// Parse one bracket group of a function-prototype parameter array
    /// declarator (C99 6.7.5.2). The current token is `[`.
    fn parse_param_array_suffix(&mut self) -> ParamArraySuffix {
        self.advance(); // '['
        let mut s = ParamArraySuffix::default();
        let consume_dimension = |p: &mut Self, s: &mut ParamArraySuffix| {
            if !p.check(TokenKind::RBracket) {
                let start = p.current.start;
                let (size, name, bound) = p.parse_array_bound();
                if bound.is_some() {
                    s.bound_range = Some((start, p.previous.start + p.previous.length));
                }
                s.size = size;
                s.size_name = name;
                s.bound = bound.map(Box::new);
                s.has_size = true;
            }
        };
        if self.check_keyword(KeywordKind::Static) {
            // `[static type-qualifier-list? assignment-expression]`
            s.static_tok = Some(self.current.clone());
            s.is_static = true;
            self.advance();
            let (c, v, r, a) = self.parse_array_qualifier_run(&mut s.qual_tok);
            s.is_const = c;
            s.is_volatile = v;
            s.is_restrict = r;
            s.is_atomic = a;
            consume_dimension(self, &mut s);
        } else {
            let (c, v, r, a) = self.parse_array_qualifier_run(&mut s.qual_tok);
            s.is_const = c;
            s.is_volatile = v;
            s.is_restrict = r;
            s.is_atomic = a;
            if self.check_keyword(KeywordKind::Static) {
                // `[type-qualifier-list static assignment-expression]`
                s.static_tok = Some(self.current.clone());
                s.is_static = true;
                self.advance();
                consume_dimension(self, &mut s);
            } else if self.check(TokenKind::Star) && {
                let saved = self.lexer.save_pos();
                let next = self.lexer.next_token();
                self.lexer.restore_pos(saved);
                next.kind == TokenKind::RBracket
            } {
                self.advance();
                s.is_star = true;
            } else {
                consume_dimension(self, &mut s);
            }
        }
        if s.is_static && !s.has_size {
            if let Some(tok) = s.static_tok.clone() {
                self.error_at(&tok, "'static' may not be used without an array size");
            }
        }
        self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
        s
    }

    /// Build an array type from suffix groups, preserving source order in the
    /// same (inverted) shape the declaration paths use so codegen keeps
    /// emitting `base[a][b]`.
    fn build_param_array_chain(base: &CstType, suffixes: &[ParamArraySuffix]) -> CstType {
        let mut node = base.clone();
        for s in suffixes {
            let mut arr = CstType::new(TypePrim::Named);
            arr.is_array = true;
            arr.array_size = s.size;
            arr.array_size_name = if s.is_star {
                Some("*".into())
            } else {
                s.size_name.clone()
            };
            arr.array_bound = s.bound.clone();
            arr.subtype = Some(Box::new(node));
            node = arr;
        }
        node
    }

    /// Consume zero or more bracket groups after a parameter name and return
    /// the adjusted parameter type. C99 6.7.5.2p7: an array parameter is
    /// adjusted to a pointer, and the qualifiers written in the OUTERMOST
    /// bracket qualify that pointer (`int a[const restrict 3]` is
    /// `int *const restrict`), not the elements. Non-outermost qualifiers are
    /// rejected, as clang does.
    fn parse_proto_array_suffixes(&mut self, base: CstType) -> CstType {
        let start = self.current.start;
        let mut suffixes = Vec::new();
        while !self.at_c23_attribute_specifier() && self.check(TokenKind::LBracket) {
            suffixes.push(self.parse_param_array_suffix());
        }
        if suffixes.is_empty() {
            return base;
        }
        for s in &suffixes[1..] {
            if s.has_quals() {
                if let Some(tok) = s.qual_tok.clone() {
                    self.error_at(
                        &tok,
                        "type qualifier used in non-outermost array type derivation",
                    );
                }
            } else if s.is_static {
                if let Some(tok) = s.static_tok.clone() {
                    self.error_at(&tok, "'static' used in non-outermost array type derivation");
                }
            }
        }
        let outer = &suffixes[0];
        let suffix = self
            .param_array_fragments(start, &suffixes)
            .map(|parts| (false, parts));
        if outer.has_quals() {
            // Decay the outermost array to a pointer; the remaining suffix
            // groups describe the pointee (`int a[restrict][3]` is
            // `int (*restrict a)[3]`).
            let element = Self::build_param_array_chain(&base, &suffixes[1..]);
            let mut ptr = CstType::new(element.prim);
            ptr.is_pointer = true;
            ptr.is_const = outer.is_const;
            ptr.is_volatile = outer.is_volatile;
            ptr.is_restrict = outer.is_restrict;
            ptr.is_atomic = outer.is_atomic;
            ptr.subtype = Some(Box::new(element));
            ptr.adjusted_param_array_bound = outer.bound.clone();
            ptr.param_array_suffix = suffix;
            ptr
        } else {
            let mut array = Self::build_param_array_chain(&base, &suffixes);
            array.adjusted_param_array_bound = outer.bound.clone();
            array.param_array_suffix = suffix;
            array
        }
    }

    fn param_array_fragments(
        &self,
        start: usize,
        suffixes: &[ParamArraySuffix],
    ) -> Option<Vec<String>> {
        let mut cursor = start;
        let mut fragments = Vec::new();
        for (bound_start, bound_end) in suffixes.iter().filter_map(|s| s.bound_range) {
            fragments.push(self.source[cursor..bound_start].to_string());
            cursor = bound_end;
        }
        if fragments.is_empty() {
            None
        } else {
            let end = self.previous.start + self.previous.length;
            fragments.push(self.source[cursor..end].to_string());
            Some(fragments)
        }
    }

    fn record_inline_type_rewrite(&mut self, spelling: &'static str) {
        let len = self.previous_text().len();
        if let Some(rewrites) = &mut self.inline_type_rewrites {
            rewrites.push((self.previous.start, len, spelling));
        }
    }

    fn parsed_tuzo_bool(&mut self) -> bool {
        match self.previous_text() {
            "BOOL" => {
                self.record_inline_type_rewrite("tuzo_BOOL");
                true
            }
            "tuzo_BOOL" => true,
            _ => false,
        }
    }

    fn parse_inline_struct_body(
        &mut self,
        is_union: bool,
    ) -> Option<(Vec<CstDecl>, Vec<InlineTypeRewrite>)> {
        let outer = self.inline_type_rewrites.replace(Vec::new());
        let fields = self.parse_struct_body(is_union);
        let mut rewrites = std::mem::replace(&mut self.inline_type_rewrites, outer).unwrap();
        rewrites.sort_unstable();
        rewrites.dedup();
        if fields.is_some() {
            if let Some(outer_rewrites) = &mut self.inline_type_rewrites {
                outer_rewrites.extend_from_slice(&rewrites);
            }
        }
        fields.map(|fields| (fields, rewrites))
    }

    fn inline_struct_text(
        &self,
        start: usize,
        end: usize,
        rewrites: &[InlineTypeRewrite],
    ) -> String {
        // Preserve the original declarators and attributes, replacing only parsed type tokens.
        let mut body = String::new();
        let mut cursor = start;
        for &(offset, len, spelling) in rewrites {
            if offset < cursor || offset + len > end {
                continue;
            }
            body.push_str(&self.source[cursor..offset]);
            body.push_str(spelling);
            cursor = offset + len;
        }
        body.push_str(&self.source[cursor..end]);
        body
    }

    fn parse_struct_body(&mut self, _is_union: bool) -> Option<Vec<CstDecl>> {
        self.advance(); // consume {
        let mut fields = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            self.match_keyword(KeywordKind::Extension); // __extension__ prefix
                                                        // C23 6.7.1p2: a struct/union member is not an object
                                                        // declaration, so `constexpr` is rejected in either position.
            self.reject_constexpr_at(
                "type name does not allow constexpr specifier to be specified",
            );
            // Leading member attributes: `__attribute__((__unused__)) long
            // __padding;` (darwin dirent.h). They precede the type and apply to
            // every declarator in the member declaration. C23 `[[...]]` sits
            // in the same declaration-specifier position and follows the same
            // rule.
            let leading_field_attrs = self.parse_attributes();
            let mut leading_field_std_attrs = self.parse_c23_attribute_specifiers();
            self.reject_constexpr_at(
                "type name does not allow constexpr specifier to be specified",
            );
            if let Some(ftype) = self.parse_type_full() {
                // Post-type specifier position: `int constexpr x;`.
                self.reject_constexpr_at(
                    "type name does not allow constexpr specifier to be specified",
                );
                // `_Alignas` seen in this member's specifiers (either before
                // the type or between base type and declarator); it belongs to
                // every declarator in the declaration.
                let field_alignas = std::mem::take(&mut self.pending_alignas);
                let fname = if let Some(ref bn) = ftype.block_name {
                    bn.clone()
                } else if self.is_name_token() {
                    // is_name_token, not a bare Identifier: system headers name
                    // bit-fields `copy` / `retain` / `strong` (contextual
                    // keywords) — `mach_msg_copy_options_t copy: 8;` in
                    // mach/message.h fell out of the field list otherwise.
                    let n = self.current_text().to_string();
                    self.advance();
                    n
                } else {
                    String::new()
                };
                // C11 6.7.2.1p13 anonymous struct/union member: a nested
                // aggregate with NO declarator name contributes its members to
                // the enclosing struct. It used to be dropped here (there was no
                // name to record), which could empty the whole field list and
                // degrade the struct to an opaque forward declaration —
                // "variable has incomplete type 'struct S'".
                let is_anon_member = fname.is_empty() && ftype.anon_struct_body.is_some();
                // `long long int :0;` — an unnamed bit-field is pure padding
                // (unwind_arm_ehabi.h). It has no declarator name but still
                // owns a width and occupies layout space.
                let is_unnamed_bitfield = fname.is_empty() && self.check(TokenKind::Colon);
                if !fname.is_empty() || is_anon_member || is_unnamed_bitfield {
                    let field_name: Option<String> =
                        if fname.is_empty() { None } else { Some(fname) };
                    // `ftype` (the base type, before this declarator's array
                    // suffixes) stays available for the comma-separated
                    // declarators below.
                    let mut field_type = ftype.clone();
                    // Array field(s): name[size1][size2]... — loop so
                    // multi-dimensional arrays nest correctly. A `[[` here is
                    // a C23 attribute specifier, never an array dimension.
                    while !self.at_c23_attribute_specifier()
                        && self.match_token(TokenKind::LBracket)
                    {
                        let mut array_type = CstType::new(TypePrim::Named);
                        array_type.subtype = Some(Box::new(field_type));
                        array_type.is_array = true;
                        let (size, size_name, bound) = self.parse_array_bound();
                        array_type.array_size = size;
                        array_type.array_size_name = size_name;
                        array_type.array_bound = bound.map(Box::new);
                        field_type = array_type;
                        self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                    }
                    // Bitfield: `unsigned a : 3;` — the width is REAL C17
                    // 6.7.2.1 semantics, not a downgrade: record it as a
                    // `: N` attribute on the field so codegen emits the
                    // `: N` spelling and the layout engine can compute
                    // bit-granular offsets (clangd-parity hover shows
                    // "3 bits (+29 bits padding)"). Constant widths only:
                    // an identifier width (macro) is recorded verbatim and
                    // left for the layout engine to skip (not folded).
                    let mut field_attrs: Vec<String> = leading_field_attrs.clone();
                    // C23 member attributes sit between the declarator and a
                    // bit-field width: `int x [[deprecated]] : 3;`. A
                    // specifier after the width is not a legal C23 position.
                    let mut field_std_attrs = leading_field_std_attrs.clone();
                    field_std_attrs.extend(self.parse_c23_attribute_specifiers());
                    let width = self.parse_bitfield_width();
                    let has_bitfield = width.is_some();
                    if let Some(width_text) = width {
                        field_attrs.push(format!(": {width_text}"));
                    }
                    if has_bitfield && !field_alignas.is_empty() {
                        for (_, tok) in &field_alignas {
                            self.error_at(
                                tok,
                                "'_Alignas' attribute cannot be applied to a bit-field",
                            );
                        }
                    } else {
                        field_attrs.splice(
                            0..0,
                            field_alignas
                                .iter()
                                .map(|(a, _)| a.clone())
                                .filter(|a| a != "aligned(0)"),
                        );
                        if !field_alignas.is_empty() {
                            field_attrs.push("__tuzo_alignas".into());
                        }
                    }
                    field_attrs.extend(self.parse_attributes());
                    fields.push(CstDecl {
                        kind: CstDeclKind::Ivar,
                        line: self.previous.line,
                        column: self.previous.column,
                        name: field_name,
                        next: None,
                        data: CstDeclData::Ivar {
                            ivar_type: Some(Box::new(field_type)),
                            access: None,
                            name_span: None,
                            iboutlet: false,
                            is_weak: false,
                            initializer: None,
                        },
                        attributes: field_attrs,
                        std_attributes: field_std_attrs,

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
                // Handle comma-separated fields: each declarator carries the
                // HEAD declarator's base type plus its own array suffixes.
                // Leaving `ivar_type` empty made codegen fall back to `int`
                // for the second field, so `uint64_t hi, lo;` emitted
                // `int lo;` — a silent type corruption (probes/p2_decimal).
                while self.match_token(TokenKind::Comma) {
                    // `const u_char *_msg, *_eom;` — every declarator carries
                    // its OWN pointer stars (nameser.h), so they belong here
                    // rather than on the shared base type.
                    let mut this_type = ftype.clone();
                    while self.match_token(TokenKind::Star) {
                        let mut ptr = CstType::new(TypePrim::Named);
                        ptr.is_pointer = true;
                        ptr.name = ftype.name.clone();
                        ptr.is_struct = ftype.is_struct;
                        ptr.tag = ftype.tag;
                        ptr.subtype = Some(Box::new(this_type));
                        this_type = ptr;
                    }
                    if self.is_name_token() {
                        let fname = self.current_text().to_string();
                        self.advance();
                        while !self.at_c23_attribute_specifier()
                            && self.match_token(TokenKind::LBracket)
                        {
                            let mut array_type = CstType::new(TypePrim::Named);
                            array_type.subtype = Some(Box::new(this_type));
                            array_type.is_array = true;
                            if self.current.kind == TokenKind::Integer {
                                array_type.array_size = self.current_text().parse().unwrap_or(0);
                                self.advance();
                            } else if self.current.kind == TokenKind::Identifier {
                                array_type.array_size_name = Some(self.current_text().to_string());
                                self.advance();
                            }
                            this_type = array_type;
                            self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                        }
                        // `struct S { _Alignas(16) int a, b; }` aligns every
                        // declarator, so each comma field repeats the specifier.
                        let mut field_attrs: Vec<String> = leading_field_attrs.clone();
                        let mut field_std_attrs = leading_field_std_attrs.clone();
                        field_std_attrs.extend(self.parse_c23_attribute_specifiers());
                        // Bit-field suffix belongs to EACH declarator:
                        // `unsigned a:7, b:1;` — both fields carry a width.
                        let width = self.parse_bitfield_width();
                        let has_bitfield = width.is_some();
                        if let Some(width_text) = &width {
                            field_attrs.push(format!(": {width_text}"));
                        }
                        if has_bitfield && !field_alignas.is_empty() {
                            for (_, tok) in &field_alignas {
                                self.error_at(
                                    tok,
                                    "'_Alignas' attribute cannot be applied to a bit-field",
                                );
                            }
                        } else {
                            field_attrs.splice(
                                0..0,
                                field_alignas
                                    .iter()
                                    .map(|(a, _)| a.clone())
                                    .filter(|a| a != "aligned(0)"),
                            );
                            if !field_alignas.is_empty() {
                                field_attrs.push("__tuzo_alignas".into());
                            }
                        }
                        field_attrs.extend(self.parse_attributes());
                        fields.push(CstDecl {
                            kind: CstDeclKind::Ivar,
                            line: self.previous.line,
                            column: self.previous.column,
                            name: Some(fname),
                            next: None,
                            data: CstDeclData::Ivar {
                                ivar_type: Some(Box::new(this_type)),
                                access: None,
                                name_span: None,
                                iboutlet: false,
                                is_weak: false,
                                initializer: None,
                            },
                            attributes: field_attrs,
                            std_attributes: field_std_attrs,

                            end_line: self.previous.end_line,
                            end_column: self.previous.end_col,
                        });
                    }
                }
            } else if !self.check(TokenKind::Semicolon) && !self.check(TokenKind::RBrace) {
                break;
            }
            if self.check(TokenKind::Semicolon) {
                self.advance();
            } else {
                self.consume(TokenKind::Semicolon, i18n::expected_field_semicolon());
            }
            // NOTE: do not skip qualifiers here. A `const` / `volatile` right
            // after the `;` belongs to the NEXT field (`const char *a; const
            // char *b;`) — eating it silently dropped the second field's const,
            // and the vtable's `const char *(*)(…)` members then mismatched
            // their implementations.
        }
        self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
        Some(fields)
    }
    /// Parse an optional bit-field `: width` suffix. Returns the width as
    /// source text: a literal (with the arithmetic tails real headers write,
    /// e.g. `1 + 3`) or an identifier/macro name, recorded verbatim so codegen
    /// emits it and the layout engine can decide whether it can fold it.
    fn parse_bitfield_width(&mut self) -> Option<String> {
        let mut width = None;
        while self.match_token(TokenKind::Colon) {
            let width_text = if self.check(TokenKind::Integer) {
                let w = self.current_text().to_string();
                self.advance();
                // Constant-expression tail: + - * << >> | &
                let mut expr = w;
                while matches!(
                    self.current.kind,
                    TokenKind::Plus
                        | TokenKind::Minus
                        | TokenKind::Star
                        | TokenKind::LShift
                        | TokenKind::RShift
                        | TokenKind::Pipe
                        | TokenKind::Ampersand
                ) {
                    let op = self.current_text().to_string();
                    self.advance();
                    if self.check(TokenKind::Integer) {
                        expr.push_str(&format!("{op}{}", self.current_text()));
                        self.advance();
                    } else {
                        break;
                    }
                }
                expr
            } else if self.check(TokenKind::Identifier) {
                let name = self.current_text().to_string();
                self.advance();
                name
            } else {
                String::new()
            };
            if !width_text.is_empty() {
                width = Some(width_text);
            }
        }
        width
    }

    fn parse_enum(&mut self) -> Option<CstDecl> {
        let (en_line, en_col) = (self.previous.line, self.previous.column);
        let mut members = Vec::new();
        let mut values = Vec::new();
        // C23 attribute specifiers may sit between `enum` and the tag
        // (`enum [[deprecated]] E { … }`, ISO/IEC 9899:2024 6.7.3.3). They
        // appertain to the type and ride on the declaration. Previously they
        // were left for the tag/body checks to trip over, which dropped the
        // entire enumerator list with no diagnostic.
        let mut enum_attrs = Vec::new();
        let mut enum_std_attrs = Vec::new();
        loop {
            let before = self.current.start;
            enum_attrs.extend(self.parse_attributes());
            enum_std_attrs.extend(self.parse_c23_attribute_specifiers());
            if self.current.start == before {
                break;
            }
        }
        // Optional tag name: `enum Foo { ... }` vs anonymous `enum { ... }`
        // (the latter arises from `typedef enum { ... } Alias;` where `enum`
        // is immediately followed by `{`). The previous code only handled the
        // tagged form and returned None for anonymous enums, dropping the
        // entire decl from the output (cf. old C parser line ~2336 which
        // proceeds into the brace body when tag is NULL).
        let mut name: Option<String> = None;
        if self.current.kind == TokenKind::Identifier {
            name = Some(self.current_text().to_string());
            self.advance();
        }
        // C23 fixed underlying type (`enum E : unsigned char { ... }`,
        // `enum E : short;`) — ISO/IEC 9899:2024 6.7.3.3. Opt-in: the default
        // dialect reports the `:` as a C23 extension and recovers at the end of
        // the declaration.
        let mut underlying: Option<Box<CstType>> = None;
        let (mut ul_line, mut ul_col, mut ul_end_line, mut ul_end_col) = (0, 0, 0, 0);
        if self.check(TokenKind::Colon) {
            let colon_tok = self.current.clone();
            self.advance();
            if !self.c23 {
                // Default dialect: C23 syntax, rejected with a targeted
                // diagnostic instead of the pre-C23 silent loss of the whole
                // declaration.
                self.error_at(
                    &colon_tok,
                    "enumeration types with a fixed underlying type are a C23 extension; pass -std=c23",
                );
                // Recover at the end of this declaration: skip the type
                // spelling and, if present, the balanced `{ ... }` list.
                let mut depth = 0usize;
                loop {
                    match self.current.kind {
                        TokenKind::LBrace => depth += 1,
                        TokenKind::RBrace => depth = depth.saturating_sub(1),
                        TokenKind::Semicolon if depth == 0 => {
                            self.advance();
                            break;
                        }
                        TokenKind::Eof => break,
                        _ => {}
                    }
                    self.advance();
                }
                return None;
            }
            let type_tok = self.current.clone();
            // `parse_type_full`, not `parse_type_name`: the applied form
            // `_Atomic(short)` is only recognised by the former, and it must
            // reach the checker so the '*_Atomic* is ignored' diagnostic fires
            // instead of a bogus "expected a type name" parse error.
            match self.parse_type_full() {
                Some(t) => {
                    ul_line = type_tok.line;
                    ul_col = type_tok.column;
                    ul_end_line = self.previous.end_line;
                    ul_end_col = self.previous.end_col;
                    underlying = Some(Box::new(t));
                }
                None => {
                    self.error_at(&type_tok, i18n::expected_enum_underlying_type());
                    while self.current.kind != TokenKind::Semicolon
                        && self.current.kind != TokenKind::Eof
                    {
                        self.advance();
                    }
                    self.match_token(TokenKind::Semicolon);
                    return None;
                }
            }
        }
        // For a tagged enum that is NOT followed by `{`, treat as forward
        // declaration: `enum Foo;` / `enum Foo : short;`.
        if name.is_some() && !self.check(TokenKind::LBrace) {
            if let Some(ref n) = name {
                self.add_type_name(n);
            }
            // A fixed-underlying type may not be followed by a declarator
            // (`enum E : int x;`): the grammar only allows the standalone
            // forms. Report and recover at the next `;` instead of silently
            // dropping the enumerator list into the following declaration.
            if underlying.is_some() && !self.check(TokenKind::Semicolon) {
                let tok = self.current.clone();
                self.error_at(
                    &tok,
                    "non-defining declaration of enumeration with a fixed underlying type is only permitted as a standalone declaration; missing list of enumerators?",
                );
                while self.current.kind != TokenKind::Semicolon
                    && self.current.kind != TokenKind::Eof
                {
                    self.advance();
                }
            }
            self.consume(TokenKind::Semicolon, i18n::expected_enum_semicolon());
            return Some(CstDecl {
                kind: CstDeclKind::Enum,
                line: en_line,
                column: en_col,
                name,
                next: None,
                data: CstDeclData::Enum {
                    members,
                    values,
                    initializers: Vec::new(),
                    member_std_attributes: Vec::new(),
                    underlying,
                    underlying_line: ul_line,
                    underlying_col: ul_col,
                    underlying_end_line: ul_end_line,
                    underlying_end_col: ul_end_col,
                    is_forward: true,
                },
                attributes: enum_attrs,
                std_attributes: enum_std_attrs,

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        // An anonymous fixed-underlying enum still needs a body.
        if underlying.is_some() && name.is_none() && !self.check(TokenKind::LBrace) {
            let tok = self.current.clone();
            self.error_at(&tok, i18n::expected_enum_underlying_type_brace());
            while self.current.kind != TokenKind::Semicolon && self.current.kind != TokenKind::Eof {
                self.advance();
            }
            self.match_token(TokenKind::Semicolon);
            return None;
        }
        // Body: `{ member = value, ... }` — tagged or anonymous
        if self.check(TokenKind::LBrace) {
            self.advance();
            if self.check(TokenKind::RBrace) {
                // Clang ParseDecl.cpp, Parser::ParseEnumBody: diagnose at the closing brace.
                let closing = self.current.clone();
                self.error_at(&closing, "use of empty enum");
            }
            let mut next_val: i64 = 0;
            let mut initializers = Vec::new();
            let mut member_std_attributes: Vec<Vec<CstAttributeGroup>> = Vec::new();
            let namespace = self.enum_namespace.clone();
            while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                if self.current.kind == TokenKind::Identifier
                    || (self.current.kind == TokenKind::Keyword
                        && self.current.keyword == KeywordKind::Id)
                {
                    // `id` as an enumerator name: constant-name position, the
                    // builtin type never wins here (C superset: `enum E { id };`).
                    let mname = self.current_text().to_string();
                    self.advance();
                    // Availability annotations may sit between the enumerator
                    // name and its value (`DISPATCH_WALLTIME_NOW
                    // DISPATCH_ENUM_API_AVAILABLE(...) = ~1ull`, dispatch/time.h).
                    // They have no runtime effect; consume them so the value
                    // and separator stay reachable. C23 standard attributes use
                    // the same enumerator suffix position (`A [[deprecated]]`).
                    self.parse_attributes();
                    let enumerator_std_attrs = self.parse_c23_attribute_specifiers();
                    let previous_member = members.last().cloned();
                    members.push(mname.clone());
                    member_std_attributes.push(enumerator_std_attrs);
                    // Value: folded when the parser can compute it, kept as the
                    // parsed expression when it is a legal integer constant
                    // whose value needs type layout (`sizeof(struct S)` in the
                    // CoreServices/hfs headers). Only a genuinely
                    // non-constant value is reported.
                    let mut value_expr: Option<CstExpr> = None;
                    let mut diagnostic_initializer: Option<CstExpr> = None;
                    let mut opaque = false;
                    if self.match_token(TokenKind::Assign) {
                        // C: an enumerator value is a `constant-expression`
                        // (= `conditional-expression`, which excludes the comma
                        // operator). Parse at that level — a lone integer token
                        // is only its simplest case — then fold it.
                        //
                        // An unfoldable value is *reported*. The previous
                        // single-token path silently fell back to the
                        // auto-increment value for anything it did not
                        // recognise, so `enum { A = 1, B = 0x10, C }` compiled
                        // to A=1, B=2, C=3 with no diagnostic at all.
                        let val_token = self.current.clone();
                        match self.parse_conditional() {
                            Some(e) => match self.fold_enum_const(&e, &self.enum_consts) {
                                Folded::Value(v) => {
                                    next_val = v;
                                    diagnostic_initializer = Some(e);
                                }
                                Folded::Opaque => {
                                    opaque = true;
                                    diagnostic_initializer = Some(e.clone());
                                    value_expr = Some(e);
                                }
                                Folded::NotConstant => self.error_at(
                                    &val_token,
                                    "enumerator value is not an integer constant expression",
                                ),
                            },
                            None => self.error_at(
                                &val_token,
                                "enumerator value is not an integer constant expression",
                            ),
                        }
                    } else if self.c23 && self.tuir_constexpr_enums {
                        if let Some(previous) = previous_member.filter(|name| {
                            self.lookup_enum_constant(name, &self.enum_consts) == Some(None)
                        }) {
                            let token = &self.previous;
                            let expression = |kind, data| CstExpr {
                                kind,
                                expr_type: None,
                                data,
                                line: token.line,
                                col: token.column,
                                end_line: token.end_line,
                                end_col: token.end_col,
                            };
                            value_expr = Some(expression(
                                CstExprKind::Binary,
                                CstExprData::Binary {
                                    op: 4,
                                    left: Box::new(expression(
                                        CstExprKind::Ident,
                                        CstExprData::Ident(previous),
                                    )),
                                    right: Box::new(expression(
                                        CstExprKind::Integer,
                                        CstExprData::Integer(1),
                                    )),
                                },
                            ));
                            opaque = true;
                        }
                    }
                    let value = if opaque { None } else { Some(next_val) };
                    if let Some(locals) = self.local_enum_consts.last_mut() {
                        locals.insert(mname, value);
                    } else if namespace.is_empty() {
                        self.enum_consts.insert(mname, value);
                    } else {
                        if let Some(tag) = &name {
                            self.enum_consts
                                .insert(format!("{namespace}::{tag}::{mname}"), value);
                        }
                        self.enum_consts
                            .insert(format!("{namespace}::{mname}"), value);
                    }
                    initializers.push(diagnostic_initializer);
                    values.push(value_expr.unwrap_or_else(|| CstExpr {
                        kind: CstExprKind::Integer,
                        expr_type: None,
                        line: self.previous.line,
                        col: self.previous.column,
                        data: CstExprData::Integer(next_val),

                        end_line: self.previous.end_line,
                        end_col: self.previous.end_col,
                    }));
                    // C enumerators are ints, but headers fold values up to
                    // LONG_MAX (and clang tolerates it), so the auto-increment
                    // must wrap instead of panicking in debug builds.
                    next_val = next_val.wrapping_add(1);
                    self.parse_attributes();
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
            // Do NOT consume `;` here — `typedef enum {...} Alias;` flow needs
            // to read the trailing alias identifier first (handled by caller
            // `parse_typedef`). For a bare `enum Foo {...};` decl, the caller
            // (`parse_declaration`) consumes the `;`.
            return Some(CstDecl {
                kind: CstDeclKind::Enum,
                line: en_line,
                column: en_col,
                name,
                next: None,
                data: CstDeclData::Enum {
                    members,
                    values,
                    initializers,
                    member_std_attributes,
                    underlying,
                    underlying_line: ul_line,
                    underlying_col: ul_col,
                    underlying_end_line: ul_end_line,
                    underlying_end_col: ul_end_col,
                    is_forward: false,
                },
                attributes: enum_attrs,
                std_attributes: enum_std_attrs,

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        None
    }

    // ─── @interface / @implementation / @protocol parsing ──────────────

    fn value_struct_name(&self, name: &str) -> String {
        if name.contains("::") || self.enum_namespace.is_empty() {
            name.to_owned()
        } else {
            format!("{}::{name}", self.enum_namespace)
        }
    }

    fn register_value_struct_tag(&mut self, name: &str, is_union: bool) {
        if !is_union && self.block_depth == 0 {
            self.value_struct_tags.insert(self.value_struct_name(name));
        }
    }

    fn parse_value_receiver(&mut self, name: &str, struct_target: bool) -> Option<String> {
        let receiver = self.value_struct_name(name);
        let declared = self.value_struct_tags.contains(&receiver);
        if self.check_keyword(KeywordKind::For) {
            self.error(
                "'for' is no longer supported here; write 'struct' before the receiver name",
            );
            self.advance();
            if self.current.kind == TokenKind::Identifier {
                self.parse_qualified_name();
            }
        } else if struct_target && !declared {
            self.error("value methods require a previously declared struct tag");
        } else if !struct_target && declared {
            self.error("value methods require 'struct' before the receiver name");
        }
        (struct_target || declared).then_some(receiver)
    }

    fn parse_class_interface(&mut self) -> Option<CstDecl> {
        let (ci_line, ci_col) = (self.current.line, self.current.column);
        self.advance(); // consume @interface

        let struct_target = self.check_keyword(KeywordKind::Struct);
        if struct_target {
            self.advance();
        }
        if !self.match_name() {
            self.error(i18n::expected_interface_name());
            return None;
        }
        let mut name = self.previous_text().to_string();
        // Check for qualified name (Namespace::ClassName)
        while self.match_token(TokenKind::ColonColon) {
            name.push_str("::");
            if self.match_name() {
                name.push_str(self.previous_text());
            } else {
                self.error(i18n::expected_qualified_identifier());
                return None;
            }
        }
        self.add_type_name(&name);

        // Check for category: @interface ClassName (CategoryName)
        let mut category_name = None;
        if self.match_token(TokenKind::LParen) {
            // Category name — may contain non-ASCII characters, consume until )
            let mut cat = String::new();
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if self.current.kind == TokenKind::Identifier
                    || self.current.kind == TokenKind::Keyword
                {
                    cat.push_str(self.current_text());
                } else {
                    // Non-ASCII chars: just consume the raw text
                    let start = self.current.start;
                    let end = if self.current.length > 0 {
                        start + self.current.length
                    } else {
                        start
                    };
                    if end > start {
                        if let Some(s) = self.source.get(start..end) {
                            cat.push_str(s);
                        }
                    }
                }
                self.advance();
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            category_name = if cat.is_empty() { None } else { Some(cat) };
        }

        // Generic type params: <T> — OR protocol list: <Proto1, Proto2>.
        // ObjC has no generics; a `<...>` block whose names are already
        // declared types (e.g. an earlier `@protocol Drawable`) is a protocol
        // conformance list, not type params. `@protocol` registers its name
        // via add_type_name, so is_type_name disambiguates. Unknown names
        // (e.g. `Box<T>`) stay generic type params.
        let mut type_params = Vec::new();
        let mut type_bounds: Vec<(String, String)> = Vec::new();
        let mut protocols = Vec::new();
        if self.match_token(TokenKind::Less) {
            let mut names: Vec<String> = Vec::new();
            let mut bounds: Vec<(String, String)> = Vec::new();
            while self.current.kind == TokenKind::Identifier
                || (self.current.kind == TokenKind::Keyword
                    && matches!(
                        self.current.keyword,
                        KeywordKind::Id
                            | KeywordKind::Class
                            | KeywordKind::Sel
                            | KeywordKind::Instancetype
                    ))
            {
                let tp = self.current_text().to_string();
                self.advance();
                names.push(tp.clone());
                // Optional bound: `T : Greetable` (bare protocol), `T : id<Greetable>`
                // (ObjC spelling — the shell is stripped, tuzo protocol types are
                // compile-time labels so both spellings are equivalent), or
                // `T : NSObject *` (class-pointer bound, stored bare). A protocol
                // conformance list never carries a colon, so this only fires for
                // real type params. Unknown/unresolvable bound names are kept as
                //-is; the checker's escape channel lets them pass.
                if self.match_token(TokenKind::Colon) {
                    if self.current.kind == TokenKind::Keyword
                        && self.current.keyword == KeywordKind::Id
                    {
                        // ObjC spelling `T : id<P, Q>` — the shell is stripped
                        // (tuzo protocol types are compile-time labels, so
                        // `id<P>` and bare `P` are equivalent); each protocol
                        // in the conjunction becomes its own bound entry.
                        self.advance();
                        self.consume(TokenKind::Less, i18n::expected_token("'<'"));
                        while self.current.kind == TokenKind::Identifier {
                            let bound = self.current_text().to_string();
                            self.advance();
                            bounds.push((tp.clone(), bound));
                            if !(self.match_token(TokenKind::Comma)
                                || self.match_token(TokenKind::Ampersand))
                            {
                                break;
                            }
                        }
                        self.consume(TokenKind::Greater, i18n::expected_token("'>'"));
                    } else if self.current.kind == TokenKind::Identifier {
                        // Bare protocol name, or class-pointer spelling
                        // `NSObject *` — the `*` is stripped; storage is
                        // always the bare name.
                        let bound = self.current_text().to_string();
                        self.advance();
                        while self.match_token(TokenKind::Star) {}
                        bounds.push((tp.clone(), bound));
                    }
                }
                // `<P & Q>` protocol intersection: `&` joins protocol names
                // into one conjunction list (same semantics as `,`).
                if !(self.match_token(TokenKind::Comma) || self.match_token(TokenKind::Ampersand)) {
                    break;
                }
            }
            self.consume(TokenKind::Greater, i18n::expected_token("'>'"));
            // Protocol names come from `@protocol` (add_type_name); type-param
            // names ALSO end up in type_names once their class finishes parsing
            // (below), so `@interface B<T>` after `@interface A<T>` would see
            // `T` as a "declared type" and misroute it to protocols — leaving
            // B's type_params empty even though its `B<int>` uses still
            // monomorphize. A current type-param name therefore wins over the
            // protocol reading.
            let all_protos = !names.is_empty()
                && names
                    .iter()
                    .all(|n| self.is_type_name(n) && !self.is_type_param(n));
            if all_protos {
                protocols = names;
            } else {
                for tp in &names {
                    self.add_type_param(tp);
                }
                type_params = names;
                type_bounds = bounds;
            }
        }

        // Register class as generic if it has type params
        if !type_params.is_empty() && !self.generic_class_names.contains(&name) {
            self.generic_class_names.push(name.clone());
        }

        // Superclass: : SuperClassName (may be a qualified name like Engine::Graphics::RenderNode)
        let mut superclass = None;
        if self.match_token(TokenKind::Colon) {
            if self.current.kind == TokenKind::Identifier {
                superclass = self.parse_qualified_name();
            }
        }

        let value_receiver = self.parse_value_receiver(&name, struct_target);

        // Protocols after superclass: `@interface X : Super <Proto1, Proto2>`
        // (merged with any protocol list parsed before the colon).
        if self.match_token(TokenKind::Less) {
            while self.current.kind == TokenKind::Identifier {
                let p = self.current_text().to_string();
                self.advance();
                protocols.push(p);
                // `<P & Q>` intersection joins into the same conjunction list.
                if !(self.match_token(TokenKind::Comma) || self.match_token(TokenKind::Ampersand)) {
                    break;
                }
            }
            // Check for > or >> (>> is parsed as two > tokens)
            if self.current.kind == TokenKind::Greater {
                self.advance();
            } else if self.current.kind == TokenKind::RShift {
                // >> is two > tokens
                self.advance();
            }
        }

        let ivars = self.parse_ivar_block();
        if value_receiver.is_some()
            && (superclass.is_some()
                || category_name.is_some()
                || !type_params.is_empty()
                || !protocols.is_empty()
                || !ivars.is_empty())
        {
            self.error("a value interface cannot have a superclass, category, generics, protocols or ivars");
        }

        // Properties and methods
        let mut properties = Vec::new();
        let mut methods = Vec::new();
        let mut method_access = None;
        while !self.match_block_end(
            KeywordKind::AtEnd,
            &name,
            category_name.as_deref(),
            &type_params,
        ) && !self.check(TokenKind::Eof)
        {
            if self.current.kind == TokenKind::Keyword
                && self.current.keyword == KeywordKind::Pragma
            {
                if let Some(p) = self.parse_raw_pragma_decl() {
                    methods.push(p);
                }
                continue;
            }
            if self.match_keyword(KeywordKind::AtProperty) {
                if value_receiver.is_some() {
                    self.error("a value interface cannot declare properties");
                }
                if let Some(prop) = self.parse_property() {
                    properties.push(prop);
                }
            } else if self.current.kind == TokenKind::Keyword
                && (self.current.keyword == KeywordKind::AtSynthesize
                    || self.current.keyword == KeywordKind::AtDynamic)
            {
                self.advance();
                while self.current.kind == TokenKind::Identifier
                    || (self.current.kind == TokenKind::Keyword
                        && !matches!(
                            self.current.keyword,
                            KeywordKind::AtInterface
                                | KeywordKind::AtImplementation
                                | KeywordKind::AtEnd
                                | KeywordKind::AtProperty
                                | KeywordKind::AtSynthesize
                                | KeywordKind::AtDynamic
                                | KeywordKind::AtSelector
                                | KeywordKind::AtEncode
                                | KeywordKind::AtProtocol
                                | KeywordKind::AtOptional
                                | KeywordKind::AtRequired
                                | KeywordKind::AtClass
                                | KeywordKind::AtTry
                                | KeywordKind::AtCatch
                                | KeywordKind::AtFinally
                                | KeywordKind::AtThrow
                                | KeywordKind::AtThrows
                                | KeywordKind::AtSynchronized
                                | KeywordKind::AtAutoreleasepool
                                | KeywordKind::AtDefer
                                | KeywordKind::AtNoArc
                                | KeywordKind::AtPublic
                                | KeywordKind::AtPackage
                                | KeywordKind::AtInternal
                                | KeywordKind::AtProtected
                                | KeywordKind::AtPrivate
                                | KeywordKind::AtDefs
                                | KeywordKind::AtNamespace
                                | KeywordKind::AtEndNs
                                | KeywordKind::AtUsing
                                | KeywordKind::Self_
                                | KeywordKind::Super
                                | KeywordKind::Return
                                | KeywordKind::If
                                | KeywordKind::Else
                                | KeywordKind::Switch
                                | KeywordKind::Case
                                | KeywordKind::Default
                                | KeywordKind::While
                                | KeywordKind::Do
                                | KeywordKind::For
                                | KeywordKind::Break
                                | KeywordKind::Continue
                                | KeywordKind::Goto
                                | KeywordKind::Sizeof
                                | KeywordKind::Typeof
                                | KeywordKind::TypeofUnqual
                                | KeywordKind::Typedef
                                | KeywordKind::Struct
                                | KeywordKind::Union
                                | KeywordKind::Enum
                                | KeywordKind::Const
                                | KeywordKind::Volatile
                                | KeywordKind::Extern
                                | KeywordKind::Static
                                | KeywordKind::Auto
                                | KeywordKind::Register
                                | KeywordKind::Inline
                                | KeywordKind::Restrict
                                | KeywordKind::Imp
                                | KeywordKind::NpZone
                                | KeywordKind::Import
                                | KeywordKind::Include
                                | KeywordKind::Define
                                | KeywordKind::Ifdef
                                | KeywordKind::Ifndef
                                | KeywordKind::Endif
                                | KeywordKind::Pragma
                                | KeywordKind::Elif
                                | KeywordKind::Undef
                        ))
                {
                    self.advance();
                    if self.match_token(TokenKind::Assign) {
                        if self.current.kind == TokenKind::Identifier {
                            self.advance();
                        }
                    }
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
                self.consume(
                    TokenKind::Semicolon,
                    i18n::expected_property_directive_semicolon(),
                );
            } else if self.parse_method_access_label(&mut method_access, value_receiver.is_none()) {
                continue;
            } else {
                // Method (+/-)
                if self.current.kind == TokenKind::Keyword
                    && (self.current.keyword == KeywordKind::Block
                        || self.current.keyword == KeywordKind::Weak
                        || self.current.keyword == KeywordKind::Strong)
                {
                    // This might be a __block/__weak declaration inside @interface — skip
                    // Actually, these appear inside @implementation for local variables
                    self.advance();
                    continue;
                }
                if let Some(method) = self.parse_method(false, category_name.is_none(), method_access) {
                    methods.push(method);
                } else {
                    self.advance();
                }
            }
        }

        // Register type param names
        for tp in &type_params {
            self.add_type_name(tp);
        }
        self.add_type_name(&name);

        let kind = if category_name.is_some() {
            CstDeclKind::CategoryInterface
        } else {
            CstDeclKind::ClassInterface
        };

        Some(CstDecl {
            kind,
            line: ci_line,
            column: ci_col,
            name: Some(name),
            next: None,
            data: CstDeclData::Class {
                superclass,
                category_name,
                protocols,
                type_params,
                type_bounds,
                ivars,
                properties,
                methods,
                impl_vars: Vec::new(),
            },
            attributes: value_receiver
                .map(|name| format!("__tuzo_value_receiver={name}"))
                .into_iter()
                .collect(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_ivar_block(&mut self) -> Vec<CstDecl> {
        let mut ivars = Vec::new();
        let mut access = None;
        if self.match_token(TokenKind::LBrace) {
            while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                if self.parse_member_access_label(&mut access, true, false) {
                    continue;
                }
                self.match_keyword(KeywordKind::Extension); // __extension__ prefix
                // IBOutlet qualifier
                let iboutlet = false;
                // C23 attribute specifiers and alignment specifiers may lead an
                // ivar declaration just as they lead a struct member:
                // `[[maybe_unused]] int tagged;`, `alignas(16) int x;`.
                // They ride on every declarator of the declaration.
                let mut leading_attrs = Vec::new();
                let mut leading_std_attrs = Vec::new();
                loop {
                    let before = self.current.start;
                    while self.check_keyword(KeywordKind::Alignas) {
                        self.parse_alignas_specifier();
                    }
                    leading_attrs.extend(self.parse_attributes());
                    leading_std_attrs.extend(self.parse_c23_attribute_specifiers());
                    if self.current.start == before {
                        break;
                    }
                }
                let saved_ivar = self.ivar_position;
                self.ivar_position = true;
                // Diagnostic anchor for THIS ivar: the type token, not the
                // `@interface` line. Using the class header position made every
                // ivar diagnostic'`s caret drift up to the opening `{`.
                let (iv_line, iv_col) = (self.current.line, self.current.column);
                let ivar_type = if !self.pure_c && self.match_keyword(KeywordKind::Auto) {
                    let mut ty = CstType::new(TypePrim::Named);
                    ty.name = Some("auto".into());
                    Some(ty)
                } else {
                    self.parse_type_annotated()
                };
                self.ivar_position = saved_ivar;
                let pending_alignas = std::mem::take(&mut self.pending_alignas);
                let mut ivar_attrs = leading_attrs;
                for (a, _) in &pending_alignas {
                    if a != "aligned(0)" {
                        ivar_attrs.push(a.clone());
                    }
                }
                if !pending_alignas.is_empty() {
                    ivar_attrs.push("__tuzo_alignas".into());
                }
                if let Some(ivar_type) = ivar_type {
                    // Clang SemaType.cpp, handleObjCOwnershipTypeAttr: ownership qualifies the retainable object pointer.
                    let is_weak = std::iter::successors(Some(&ivar_type), |ty| {
                        ty.is_pointer.then_some(ty.subtype.as_deref()).flatten()
                    })
                    .any(|ty| ty.is_weak_qual);
                    // Block / function-pointer ivars carry their name INSIDE
                    // the declarator — `void (^_body)(void);`,
                    // `int (*cb)(int);` — so no separate name token follows
                    // the type, and the `match_name` loop below registered
                    // nothing (probe-verified: `_body` vanished from the ivar
                    // table and every use failed "undeclared identifier").
                    if (ivar_type.is_block || ivar_type.is_fn_ptr) && ivar_type.block_name.is_some()
                    {
                        let bname = ivar_type.block_name.clone().unwrap_or_default();
                        let initializer = if self.match_token(TokenKind::Assign) {
                            self.required_expression(|p| p.parse_assignment())
                                .map(Box::new)
                        } else {
                            None
                        };
                        ivars.push(CstDecl {
                            kind: CstDeclKind::Ivar,
                            line: iv_line,
                            column: iv_col,
                            name: Some(bname),
                            next: None,
                            data: CstDeclData::Ivar {
                                ivar_type: Some(Box::new(ivar_type.clone())),
                                access,
                                name_span: None,
                                iboutlet,
                                is_weak,
                                initializer,
                            },
                            attributes: ivar_attrs.clone(),
                            std_attributes: leading_std_attrs.clone(),

                            end_line: self.previous.end_line,
                            end_column: self.previous.end_col,
                        });
                        // No consume here: the trailing `;` is consumed by the
                        // zero-progress guard below, exactly like every other
                        // ivar declaration.
                    } else {
                        while self.match_name() {
                            let ivar_name = self.previous_text().to_string();
                            let ivar_name_span = self.previous_token_span();
                            let mut final_type = ivar_type.clone();
                            while self.match_token(TokenKind::LBracket) {
                                let mut arr_type = CstType::new(TypePrim::Named);
                                arr_type.subtype = Some(Box::new(final_type));
                                arr_type.is_array = true;
                                let (size, size_name, bound) = self.parse_array_bound();
                                arr_type.array_size = size;
                                arr_type.array_size_name = size_name;
                                arr_type.array_bound = bound.map(Box::new);
                                final_type = arr_type;
                                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
                            }
                            let initializer = if self.match_token(TokenKind::Assign) {
                                self.required_expression(|p| p.parse_assignment())
                                    .map(Box::new)
                            } else {
                                None
                            };
                            ivars.push(CstDecl {
                                kind: CstDeclKind::Ivar,
                                line: iv_line,
                                column: iv_col,
                                name: Some(ivar_name),
                                next: None,
                                data: CstDeclData::Ivar {
                                    ivar_type: Some(Box::new(final_type)),
                                    access,
                                    name_span: ivar_name_span,
                                    iboutlet,
                                    is_weak,
                                    initializer,
                                },
                                attributes: ivar_attrs.clone(),
                                std_attributes: leading_std_attrs.clone(),

                                end_line: self.previous.end_line,
                                end_column: self.previous.end_col,
                            });
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                }
                // Zero-progress guard: a failed consume leaves the current
                // token in place; without this the ivar loop spins forever on
                // any unparseable declaration (observed with
                // `void (^ *b)(void);` before the block-pointer fix).
                let before = self.current.start;
                self.consume(TokenKind::Semicolon, i18n::expected_ivar_semicolon());
                if self.current.start == before
                    && !self.check(TokenKind::RBrace)
                    && !self.check(TokenKind::Eof)
                {
                    self.advance();
                }
            }
            self.consume(TokenKind::RBrace, i18n::expected_token("'}'"));
        }
        ivars
    }

    fn parse_class_implementation(&mut self) -> Option<CstDecl> {
        let (cp_line, cp_col) = (self.current.line, self.current.column);
        self.advance(); // consume @implementation
        let struct_target = self.match_keyword(KeywordKind::Struct);
        let name = match self.parse_qualified_name_with_keywords() {
            Some(n) if !n.is_empty() => n,
            _ => {
                self.error(i18n::expected_implementation_name());
                return None;
            }
        };

        let mut type_params = Vec::new();
        if self.check(TokenKind::Less) {
            let suffix = &self.source[self.current.start + self.current.length..];
            let mut lexer = Lexer::new(suffix);
            loop {
                let param = lexer.next_token();
                if param.kind != TokenKind::Identifier {
                    type_params.clear();
                    break;
                }
                type_params.push(suffix[param.start..param.start + param.length].to_owned());
                match lexer.next_token().kind {
                    TokenKind::Greater => break,
                    TokenKind::Comma => continue,
                    _ => {
                        type_params.clear();
                        break;
                    }
                }
            }
        }

        if !type_params.is_empty() {
            self.advance();
            for _ in &type_params {
                self.advance();
                if !self.match_token(TokenKind::Comma) {
                    self.consume(TokenKind::Greater, i18n::expected_type_parameters_close());
                    break;
                }
            }
        }

        // Check for category: @implementation ClassName (CategoryName)
        let mut category_name = None;
        if self.match_token(TokenKind::LParen) {
            let mut cat = String::new();
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if self.current.kind == TokenKind::Identifier
                    || self.current.kind == TokenKind::Keyword
                {
                    cat.push_str(self.current_text());
                } else {
                    let start = self.current.start;
                    let end = if self.current.length > 0 {
                        start + self.current.length
                    } else {
                        start
                    };
                    if end > start {
                        if let Some(s) = self.source.get(start..end) {
                            cat.push_str(s);
                        }
                    }
                }
                self.advance();
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            category_name = if cat.is_empty() { None } else { Some(cat) };
        }

        let mut methods = Vec::new();
        let mut impl_vars = Vec::new();
        let mut superclass = None;
        let mut superclass_separator = None;
        if self.match_token(TokenKind::Colon) {
            superclass_separator = Some(self.previous.clone());
            if self.current.kind == TokenKind::Identifier {
                superclass = self.parse_qualified_name();
            }
        }
        let value_receiver = self.parse_value_receiver(&name, struct_target);
        // Clang SemaDeclObjC.cpp, CheckImplementationIvars: warns on this suffix when ivars are present.
        if let Some(separator) = superclass_separator
            .filter(|_| superclass.is_some() && value_receiver.is_none() && category_name.is_none())
        {
            let (file, line) = self.file_of_line_mapped(separator.line);
            self.diagnostics.push(
                Diagnostic::new(
                    Severity::Warning,
                    file,
                    line,
                    separator.column,
                    i18n::class_implementation_superclass(),
                )
                .with_end_col(separator.column + separator.length),
            );
        }
        if category_name.is_none() {
            // Clang SemaDeclObjC.cpp, ActOnStartClassImplementation: an implementation can introduce its class.
            self.add_type_name(&name);
        }
        let mut method_access = None;
        // Clang ParseObjc.cpp, ParseObjCClassInstanceVariables: both class forms share ivar parsing.
        let ivars = if category_name.is_none() {
            self.parse_ivar_block()
        } else {
            Vec::new()
        };
        if value_receiver.is_some() {
            if superclass.is_some()
                || category_name.is_some()
                || !type_params.is_empty()
                || !ivars.is_empty()
            {
                self.error(
                    "a value implementation cannot have a superclass, category, generics or ivars",
                );
            }
        }
        while !self.match_block_end(
            KeywordKind::AtEnd,
            &name,
            category_name.as_deref(),
            &type_params,
        ) && !self.check(TokenKind::Eof)
        {
            if self.current.kind == TokenKind::Keyword
                && self.current.keyword == KeywordKind::Pragma
            {
                if let Some(p) = self.parse_raw_pragma_decl() {
                    methods.push(p);
                }
                continue;
            }
            if self.current.kind == TokenKind::Keyword
                && (self.current.keyword == KeywordKind::AtProperty
                    || self.current.keyword == KeywordKind::AtSynthesize
                    || self.current.keyword == KeywordKind::AtDynamic)
            {
                if value_receiver.is_some() {
                    self.error("a value implementation cannot declare or synthesize properties");
                }
                self.advance();
                // Skip property/synthesize/dynamic in @implementation
                if self.current.kind == TokenKind::LParen {
                    // Skip property attributes
                    let mut depth = 1;
                    while depth > 0 && !self.check(TokenKind::Eof) {
                        if self.current.kind == TokenKind::LParen {
                            depth += 1;
                        }
                        if self.current.kind == TokenKind::RParen {
                            depth -= 1;
                        }
                        self.advance();
                    }
                }
                // Skip to ;
                while !self.check(TokenKind::Semicolon) && !self.check(TokenKind::Eof) {
                    self.advance();
                }
                if self.current.kind == TokenKind::Semicolon {
                    self.advance();
                }
                continue;
            }
            if self.parse_method_access_label(&mut method_access, value_receiver.is_none()) {
                continue;
            }
            // Check for variable declarations inside @implementation
            // (e.g., static globals used by categories).
            // But if the current token is + or - (method type indicators),
            // try parse_method first to avoid confusing method return types
            // (like int, void, BOOL) with declaration starts.
            if self.current.kind == TokenKind::Plus || self.current.kind == TokenKind::Minus {
                if let Some(method) = self.parse_method(category_name.is_none(), false, method_access) {
                    methods.push(method);
                    continue;
                }
            } else if self.is_declaration_start() {
                if let Some(decl) = self.parse_declaration() {
                    impl_vars.push(decl);
                    continue;
                }
            }
            if let Some(method) = self.parse_method(false, false, method_access) {
                methods.push(method);
            } else {
                // Skip to next @end or method
                if self.current.kind == TokenKind::Eof {
                    break;
                }
                self.advance();
            }
        }

        let kind = if category_name.is_some() {
            CstDeclKind::CategoryImplementation
        } else {
            CstDeclKind::ClassImplementation
        };

        Some(CstDecl {
            kind,
            line: cp_line,
            column: cp_col,
            name: Some(name),
            next: None,
            data: CstDeclData::Class {
                superclass,
                category_name,
                protocols: Vec::new(),
                type_params: Vec::new(),
                type_bounds: Vec::new(),
                ivars,
                properties: Vec::new(),
                methods,
                impl_vars,
            },
            attributes: value_receiver
                .map(|name| format!("__tuzo_value_receiver={name}"))
                .into_iter()
                .collect(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_property(&mut self) -> Option<CstDecl> {
        let (pp_line, pp_col) = (self.previous.line, self.previous.column);
        // Attributes: (readonly, weak, nonatomic, getter=xxx, setter=xxx:)
        let mut is_readonly = false;
        let mut is_weak = false;
        let mut is_assign = false;
        let mut is_retain = false;
        let mut is_copy = false;
        let mut is_nonatomic = false;
        let mut getter = None;
        let mut setter = None;
        // Nullability written as a property attribute: `@property (nullable) T *x`.
        // Kept separate from the type's own annotation until the type is parsed,
        // then merged onto it — so the annotation lives in exactly one place
        // (`prop_type.nulls`) for the elaborator and checker to read.
        let mut attr_nulls = None;

        if self.match_token(TokenKind::LParen) {
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if self.match_keyword(KeywordKind::AtReadonly) {
                    is_readonly = true;
                } else if self.match_keyword(KeywordKind::AtWeak) {
                    is_weak = true;
                } else if self.match_keyword(KeywordKind::AtAssign) {
                    is_assign = true;
                } else if self.match_keyword(KeywordKind::AtRetain) {
                    is_retain = true;
                } else if self.match_keyword(KeywordKind::AtCopy) {
                    is_copy = true;
                } else if self.match_keyword(KeywordKind::AtNonatomic) {
                    is_nonatomic = true;
                }
                // `nullable` / `nonnull` as property attributes. They arrive as
                // plain identifiers (never KW_TABLE entries — see
                // `nullability_prefix`), so read by text and consume by hand.
                // `nullable_t x;` is impossible here: this loop only ever sees
                // comma-separated attributes inside `(...)`.
                else if self.nullability_prefix().is_some() {
                    attr_nulls = self.nullability_prefix();
                    self.advance();
                } else if self.match_keyword(KeywordKind::AtGetter) {
                    self.consume(TokenKind::Assign, i18n::expected_assign());
                    if self.current.kind == TokenKind::Identifier {
                        getter = Some(self.current_text().to_string());
                        self.advance();
                    }
                } else if self.match_keyword(KeywordKind::AtSetter) {
                    self.consume(TokenKind::Assign, i18n::expected_assign());
                    if self.current.kind == TokenKind::Identifier {
                        let s = self.current_text().to_string();
                        self.advance();
                        if self.match_token(TokenKind::Colon) {
                            // setter name includes colon
                        }
                        setter = Some(s);
                    }
                } else {
                    self.advance();
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
        }

        let mut prop_type = self.parse_type_full();
        // Merge a `(nullable)` / `(nonnull)` attribute onto the parsed type.
        // Done here — after the type is parsed, before any array wrapping or
        // Property construction — so every one of the three construction sites
        // below inherits it with no per-site plumbing. An explicit annotation in
        // the type itself (`@property (nullable) nullable NPString *x`) would be
        // contradictory; the attribute wins because it is written later and is
        // the more specific of the two.
        if let (Some(n), Some(t)) = (attr_nulls, prop_type.as_mut()) {
            t.nulls = n;
        }
        // Check for array suffix: name[size]
        if self.match_name() {
            let name = self.previous_text().to_string();
            // Array suffix: name[size1][size2]... — same loop and shared dimension
            // parser as ivars/fields, so `@property int m[2][3];` and
            // `@property char buf[BUF_LEN + 1];` both parse.
            while self.match_token(TokenKind::LBracket) {
                let mut arr_type = CstType::new(TypePrim::Named);
                if let Some(ref pt) = prop_type {
                    arr_type.subtype = Some(Box::new(pt.clone()));
                }
                arr_type.is_array = true;
                let (size, size_name, bound) = self.parse_array_bound();
                arr_type.array_size = size;
                arr_type.array_size_name = size_name;
                arr_type.array_bound = bound.map(Box::new);
                prop_type = Some(arr_type);
                self.consume(TokenKind::RBracket, i18n::expected_token("']'"));
            }
            // Check for comma-separated names
            if self.match_token(TokenKind::Comma) {
                // Parse additional names with the same type
                let mut head = CstDecl {
                    kind: CstDeclKind::Property,
                    line: pp_line,
                    column: pp_col,
                    name: Some(name),
                    next: None,
                    data: CstDeclData::Property {
                        prop_type: prop_type.clone().map(Box::new),
                        getter: getter.clone(),
                        setter: setter.clone(),
                        is_readonly,
                        is_weak,
                        is_assign,
                        is_retain,
                        is_copy,
                        is_nonatomic,
                        is_dynamic: false,
                    },
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),

                    end_line: self.previous.end_line,
                    end_column: self.previous.end_col,
                };
                let mut tail = &mut head;
                while self.match_name() {
                    let nname = self.previous_text().to_string();
                    tail.next = Some(Box::new(CstDecl {
                        kind: CstDeclKind::Property,
                        line: pp_line,
                        column: pp_col,
                        name: Some(nname),
                        next: None,
                        data: CstDeclData::Property {
                            prop_type: prop_type.clone().map(Box::new),
                            getter: getter.clone(),
                            setter: setter.clone(),
                            is_readonly,
                            is_weak,
                            is_assign,
                            is_retain,
                            is_copy,
                            is_nonatomic,
                            is_dynamic: false,
                        },
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    }));
                    tail = tail.next.as_mut().unwrap();
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
                self.consume(
                    TokenKind::Semicolon,
                    i18n::expected_declaration_list_semicolon(),
                );
                return Some(head);
            }
            self.consume(
                TokenKind::Semicolon,
                i18n::expected_declaration_list_semicolon(),
            );
            return Some(CstDecl {
                kind: CstDeclKind::Property,
                line: pp_line,
                column: pp_col,
                name: Some(name),
                next: None,
                data: CstDeclData::Property {
                    prop_type: prop_type.map(Box::new),
                    getter,
                    setter,
                    is_readonly,
                    is_weak,
                    is_assign,
                    is_retain,
                    is_copy,
                    is_nonatomic,
                    is_dynamic: false,
                },
                attributes: Vec::new(),
                std_attributes: Vec::new(),

                end_line: self.previous.end_line,
                end_column: self.previous.end_col,
            });
        }
        self.consume(
            TokenKind::Semicolon,
            i18n::expected_declaration_list_semicolon(),
        );
        None
    }

    fn at_removed_method_modifier(&mut self) -> bool {
        if self.current.kind != TokenKind::Identifier
            || !matches!(self.current_text(), "final" | "async")
        {
            return false;
        }
        let saved = self.lexer.save_pos();
        let mut next = self.lexer.next_token();
        // A typedef can be followed by postfix qualifiers. Only treat the
        // contextual word as misplaced when a separate type follows.
        while next.kind == TokenKind::Keyword
            && matches!(
                next.keyword,
                KeywordKind::Const | KeywordKind::Volatile | KeywordKind::Restrict
            )
        {
            next = self.lexer.next_token();
        }
        let atomic_type = next.kind == TokenKind::Keyword
            && next.keyword == KeywordKind::Atomic
            && self.lexer.next_token().kind == TokenKind::LParen;
        self.lexer.restore_pos(saved);
        atomic_type
            || next.kind == TokenKind::Identifier
                && !matches!(
                    &self.source[next.start..next.start + next.length],
                    "_Nullable" | "_Nonnull" | "_Null_unspecified" | "nullable" | "nonnull"
                )
            || next.kind == TokenKind::Keyword && next.keyword != KeywordKind::Atomic
    }

    fn parse_method_access_label(&mut self, access: &mut Option<MethodAccess>, object: bool) -> bool {
        self.parse_member_access_label(access, object, true)
    }

    fn parse_member_access_label(&mut self, access: &mut Option<MethodAccess>, object: bool, method: bool) -> bool {
        if self.current.kind != TokenKind::Keyword {
            return false;
        }
        let label = match self.current.keyword {
            KeywordKind::AtPublic => MethodAccess::Public,
            KeywordKind::AtProtected => MethodAccess::Protected,
            KeywordKind::AtPrivate => MethodAccess::Private,
            KeywordKind::AtPackage => MethodAccess::Package,
            KeywordKind::AtInternal => MethodAccess::Internal,
            _ => return false,
        };
        let requires_primary = label == MethodAccess::Internal || (method && label == MethodAccess::Package);
        let error = if !object {
            Some("method access labels are only permitted on object classes")
        } else if requires_primary && !self.is_written_in_primary_file(&self.current) {
            Some("module-scoped member access labels must be written in the primary source file")
        } else {
            *access = Some(label);
            None
        };
        if let Some(message) = error {
            let token = self.current.clone();
            let recovering = self.panic_mode;
            self.error_at(&token, message);
            self.panic_mode = recovering;
        }
        self.advance();
        true
    }

    fn parse_method(
        &mut self,
        allow_direct: bool,
        allow_final: bool,
        access: Option<MethodAccess>,
    ) -> Option<CstDecl> {
        let (m_line, m_col) = (self.current.line, self.current.column);
        let is_class_method = if self.match_token(TokenKind::Plus) {
            true
        } else if self.match_token(TokenKind::Minus) {
            false
        } else {
            return None;
        };

        // Method modifiers precede the parenthesized return type.
        let is_final = self.current.kind == TokenKind::Identifier && self.current_text() == "final";
        if is_final {
            self.advance();
        }
        let async_modifier = self.current.kind == TokenKind::Identifier
            && self.current_text() == "async"
            && self.next_is_lparen();
        if async_modifier {
            self.advance();
        }
        let return_type = if self.match_token(TokenKind::LParen) {
            // Recover the return type and the rest of the method, but do not
            // give removed spellings the semantics of valid modifiers.
            if self.at_removed_method_modifier() {
                let token = self.current.clone();
                let was_recovering = self.panic_mode;
                self.error_at(
                    &token,
                    "method modifiers inside return-type parentheses are no longer supported; write 'final' and/or 'async' before '(' (in that order)",
                );
                self.panic_mode = was_recovering;
                while self.at_removed_method_modifier() {
                    self.advance();
                }
            }
            let rt = if self.match_keyword(KeywordKind::Auto) {
                if self.pure_c {
                    self.error_at(
                        &self.previous.clone(),
                        "method return inference requires Tuzo mode",
                    );
                }
                let mut t = CstType::new(TypePrim::Named);
                t.name = Some("auto".into());
                Some(t)
            } else {
                self.parse_type_annotated()
            };
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
            if async_modifier && rt.is_none() {
                self.error("'async' requires a return type");
            }
            rt
        } else {
            self.parse_type_annotated()
        };

        // Parse method selector and params
        let mut params: Option<Box<CstParam>> = None;
        let mut tail: &mut Option<Box<CstParam>> = &mut params;
        let mut has_keyword = false;
        let mut has_variadic = false;
        let mut typed_variadic = None;
        let mut method_name = String::new();

        // First keyword/param
        if self.current.kind == TokenKind::Identifier
            || (self.current.kind == TokenKind::Keyword
                && !matches!(
                    self.current.keyword,
                    KeywordKind::Return
                        | KeywordKind::If
                        | KeywordKind::While
                        | KeywordKind::For
                        | KeywordKind::Do
                        | KeywordKind::Switch
                        | KeywordKind::Case
                        | KeywordKind::Default
                        | KeywordKind::Break
                        | KeywordKind::Continue
                        | KeywordKind::Goto
                        | KeywordKind::Sizeof
                        | KeywordKind::Const
                        | KeywordKind::Static
                        | KeywordKind::Extern
                        | KeywordKind::Volatile
                        | KeywordKind::Struct
                        | KeywordKind::Union
                        | KeywordKind::Enum
                        | KeywordKind::Typedef
                        | KeywordKind::Void
                        | KeywordKind::Int
                        | KeywordKind::Char
                        | KeywordKind::Short
                        | KeywordKind::Long
                        | KeywordKind::Float
                        | KeywordKind::Double
                        | KeywordKind::Bool
                        | KeywordKind::Signed
                        | KeywordKind::Unsigned
                        | KeywordKind::Class
                        | KeywordKind::Sel
                        | KeywordKind::Instancetype
                        | KeywordKind::Block
                        | KeywordKind::Weak
                        | KeywordKind::Strong
                        | KeywordKind::Autoreleasing
                        | KeywordKind::UnsafeUnretained
                        | KeywordKind::AtThrow
                        | KeywordKind::AtThrows
                ))
        {
            let sel_part = self.current_text().to_string();
            self.advance();

            if self.match_token(TokenKind::Colon) {
                has_keyword = true;
                method_name.push_str(&sel_part);
                method_name.push(':');
                let mut p = CstParam {
                    par_type: None,
                    name: None,
                    external_name: Some(sel_part),
                    is_register: false,
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                    next: None,
                };
                // Type name (optional)
                if self.match_token(TokenKind::LParen) {
                    p.par_type = self.parse_type_annotated().map(Box::new);
                    self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                } else {
                    p.par_type = self.parse_type_annotated().map(Box::new);
                }
                if self.is_name_token()
                    && !self.check(TokenKind::Colon)
                    && !self.check(TokenKind::Semicolon)
                    && !self.check(TokenKind::RBrace)
                {
                    p.name = Some(self.current_text().to_string());
                    self.advance();
                }
                let suffix_start = (self.current.line, self.current.column);
                if self.match_token(TokenKind::Ellipsis) {
                    if self.pure_c {
                        self.error("typed variadic parameters require Tuzo mode");
                    }
                    let span = self.span_from_positions(
                        suffix_start.0,
                        suffix_start.1,
                        self.previous.end_line,
                        self.previous.end_col,
                    );
                    if typed_variadic.is_some() || has_variadic {
                        self.error("a method may have only one variadic tail");
                    }
                    typed_variadic = p.name.as_ref().map(|name| cst::CstTypedVariadicParam {
                        par_type: p
                            .par_type
                            .clone()
                            .unwrap_or_else(|| Box::new(CstType::new(TypePrim::Int))),
                        name: name.clone(),
                        span,
                    });
                    if typed_variadic.is_none() {
                        self.error("typed variadic parameter requires a name");
                    }
                } else {
                    tail = &mut tail.insert(Box::new(p)).next;
                }

                // More keyword:param pairs
                loop {
                    // A final selector segment has no fixed argument when its
                    // typed collection may be empty: `sum:` / `... a:1 sum:`.
                    if self.current.kind == TokenKind::Identifier
                        || self.current.kind == TokenKind::Keyword
                    {
                        let saved_lex = self.lexer.save_pos();
                        let saved_cur = self.current.clone();
                        let saved_prev = self.previous.clone();
                        let seg = self.current_text().to_string();
                        self.advance();
                        let is_empty_final = self.match_token(TokenKind::Colon)
                            && (self.check(TokenKind::Semicolon)
                                || self.check(TokenKind::LBrace)
                                || (self.current.kind == TokenKind::Identifier
                                    && self.current_text() == "throws"));
                        self.lexer.restore_pos(saved_lex);
                        self.current = saved_cur;
                        self.previous = saved_prev;
                        if is_empty_final {
                            self.advance();
                            self.consume(TokenKind::Colon, "expected ':'");
                            method_name.push_str(&seg);
                            method_name.push(':');
                            break;
                        }
                    }
                    // A comma tail does not contribute a selector segment.
                    if self.match_token(TokenKind::Comma) {
                        if typed_variadic.is_some() {
                            self.error("a method may have only one variadic tail");
                        }
                        if self.match_token(TokenKind::Ellipsis) {
                            has_variadic = true;
                        } else if self.match_token(TokenKind::LParen) {
                            if self.pure_c {
                                self.error("typed variadic parameters require Tuzo mode");
                            }
                            let start_line = self.previous.line;
                            let start_col = self.previous.column;
                            let par_type = self.parse_type_annotated();
                            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                            let name = if self.is_name_token() {
                                let name = self.current_text().to_string();
                                self.advance();
                                Some(name)
                            } else {
                                self.error("expected name for typed variadic tail");
                                None
                            };
                            if !self.match_token(TokenKind::Ellipsis) {
                                self.error("expected '...' after typed variadic parameter name");
                            }
                            if !self.check(TokenKind::Semicolon)
                                && !self.check(TokenKind::LBrace)
                                && !self.check_keyword(KeywordKind::Const)
                                && !self.check_keyword(KeywordKind::AtThrows)
                                && !(self.current.kind == TokenKind::Identifier
                                    && matches!(self.current_text(), "throws" | "async"))
                            {
                                self.error("typed variadic parameter must be final");
                            }
                            if let (Some(name), Some(par_type)) = (name, par_type) {
                                let end_line = self.previous.end_line;
                                let end_col = self.previous.end_col;
                                typed_variadic = Some(cst::CstTypedVariadicParam {
                                    par_type: Box::new(par_type),
                                    name,
                                    span: self.span_from_positions(
                                        start_line, start_col, end_line, end_col,
                                    ),
                                });
                            }
                        }
                        break;
                    }
                    if self.current.kind == TokenKind::Identifier
                        || (self.current.kind == TokenKind::Keyword
                            && !matches!(
                                self.current.keyword,
                                KeywordKind::Return
                                    | KeywordKind::If
                                    | KeywordKind::While
                                    | KeywordKind::For
                                    | KeywordKind::Do
                                    | KeywordKind::Switch
                                    | KeywordKind::Break
                                    | KeywordKind::Continue
                                    | KeywordKind::Goto
                                    | KeywordKind::Sizeof
                                    | KeywordKind::Const
                                    | KeywordKind::Static
                                    | KeywordKind::Extern
                                    | KeywordKind::Struct
                                    | KeywordKind::Union
                                    | KeywordKind::Enum
                                    | KeywordKind::Typedef
                                    | KeywordKind::Void
                                    | KeywordKind::Int
                                    | KeywordKind::Char
                                    | KeywordKind::Short
                                    | KeywordKind::Long
                                    | KeywordKind::Float
                                    | KeywordKind::Double
                                    | KeywordKind::Bool
                                    | KeywordKind::Signed
                                    | KeywordKind::Unsigned
                                    | KeywordKind::Class
                                    | KeywordKind::Sel
                                    | KeywordKind::Instancetype
                                    | KeywordKind::Block
                                    | KeywordKind::Weak
                                    | KeywordKind::Strong
                                    | KeywordKind::AtThrow
                                    | KeywordKind::AtThrows
                            ))
                    {
                        // Consume `next_part` only if it really starts another
                        // `sel:` segment (colon AFTER the identifier). Parser
                        // discipline: a failed consume must not advance —
                        // blindly eating the token here used to swallow the
                        // trailing soft keyword `throws` (§9.2) and leave the
                        // method's failable flag silently dropped.
                        let colon_follows = {
                            let saved_lex = self.lexer.save_pos();
                            let saved_cur = self.current.clone();
                            let saved_prev = self.previous.clone();
                            self.advance();
                            let c = self.match_token(TokenKind::Colon);
                            self.lexer.restore_pos(saved_lex);
                            self.current = saved_cur;
                            self.previous = saved_prev;
                            c
                        };
                        if !colon_follows {
                            break; // trailing identifier (e.g. `throws`) — not a selector segment
                        }
                        let next_part = self.current_text().to_string();
                        self.advance();
                        if self.match_token(TokenKind::Colon) {
                            has_keyword = true;
                            method_name.push_str(&next_part);
                            method_name.push(':');
                            let mut next_p = CstParam {
                                par_type: None,
                                name: None,
                                external_name: Some(next_part),
                                is_register: false,
                                attributes: Vec::new(),
                                std_attributes: Vec::new(),
                                next: None,
                            };
                            if self.match_token(TokenKind::LParen) {
                                next_p.par_type = self.parse_type_annotated().map(Box::new);
                                self.consume(TokenKind::RParen, i18n::expected_token("')'"));
                            } else {
                                next_p.par_type = self.parse_type_annotated().map(Box::new);
                            }
                            if self.is_name_token()
                                && !self.check(TokenKind::Colon)
                                && !self.check(TokenKind::Semicolon)
                                && !self.check(TokenKind::RBrace)
                            {
                                next_p.name = Some(self.current_text().to_string());
                                self.advance();
                            }
                            // The typed-tail suffix belongs to the named parameter
                            // just parsed, including selector segments after the first.
                            let suffix_start = (self.current.line, self.current.column);
                            if self.match_token(TokenKind::Ellipsis) {
                                if self.pure_c {
                                    self.error("typed variadic parameters require Tuzo mode");
                                }
                                let span = self.span_from_positions(
                                    suffix_start.0,
                                    suffix_start.1,
                                    self.previous.end_line,
                                    self.previous.end_col,
                                );
                                if typed_variadic.is_some() || has_variadic {
                                    self.error("a method may have only one variadic tail");
                                }
                                typed_variadic =
                                    next_p.name.as_ref().map(|name| cst::CstTypedVariadicParam {
                                        par_type: next_p.par_type.clone().unwrap_or_else(|| {
                                            Box::new(CstType::new(TypePrim::Int))
                                        }),
                                        name: name.clone(),
                                        span,
                                    });
                                if typed_variadic.is_none() {
                                    self.error("typed variadic parameter requires a name");
                                }
                            } else {
                                tail = &mut tail.insert(Box::new(next_p)).next;
                            }
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            } else {
                method_name = sel_part;
            }
        }

        // If no keyword params, check for C-style params: (type name, ...)
        if !has_keyword && self.match_token(TokenKind::LParen) {
            while !self.check(TokenKind::RParen) && !self.check(TokenKind::Eof) {
                if self.match_token(TokenKind::Ellipsis) {
                    has_variadic = true;
                    break;
                }
                if let Some(ptype) = self.parse_type_annotated() {
                    let pname = if self.is_name_token() {
                        let n = self.current_text().to_string();
                        self.advance();
                        n
                    } else {
                        String::new()
                    };
                    let p = CstParam {
                        par_type: Some(Box::new(ptype)),
                        name: if pname.is_empty() { None } else { Some(pname) },
                        external_name: None,
                        is_register: false,
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),
                        next: None,
                    };
                    tail = &mut tail.insert(Box::new(p)).next;
                }
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RParen, i18n::expected_token("')'"));
        }

        let async_marker = async_modifier;
        let async_position = "before the method return-type parentheses (e.g. '- async (int)f')";
        self.reject_trailing_async(async_position);
        let receiver_const = self.match_keyword(KeywordKind::Const);
        if receiver_const && is_class_method {
            self.error("receiver 'const' requires an instance method");
        }
        self.reject_trailing_async(async_position);

        // Trailing declaration annotation: bare `throws` / `throws(T *)` before
        // `;` or `{` — the SAME soft-keyword spelling on methods and functions
        // (2026-10-13 decision: the @-prefix was dropped from the annotation).
        // Compile-time only — carried in CST, never emitted to C. Position
        // disambiguation for the soft keyword (C superset: `throws` stays a
        // valid identifier everywhere else):
        //   * `throws:` in the selector area was consumed by the selector loop
        //     above as a selector segment (`throws:` param, `[t throws:1]`
        //     call sites), because that loop only continues on a following
        //     colon;
        //   * `- (int)throws;` names the METHOD `throws` — the name is the
        //     first identifier after the return type, so this tail is only
        //     reached with `throws` AFTER the parameter list, where it can
        //     only be the annotation;
        //   * anything else after `)` that is not `throws`/`@throws` leaves
        //     `throws = None` (unannotated declaration).
        let mut throws: Option<Box<CstType>> = None;
        if self.check_keyword(KeywordKind::AtThrows) {
            self.error("'@throws' was removed — spell the exception annotation bare: 'throws' or 'throws(<type>)', e.g. '- (void)f throws(NPString *);'");
            self.advance(); // consume the token for error recovery
            if self.match_token(TokenKind::LParen) {
                let _ = self.parse_type_full();
                self.consume(TokenKind::RParen, i18n::expected_throws_close());
            }
        } else if self.current.kind == TokenKind::Identifier && self.current_text() == "throws" {
            self.advance(); // consume the soft keyword
            if self.match_token(TokenKind::LParen) {
                if self.check(TokenKind::RParen) {
                    self.error("empty 'throws()' is invalid; use bare 'throws' or specify an exception type");
                } else {
                    throws = self.parse_type_full().map(Box::new);
                }
                self.consume(TokenKind::RParen, i18n::expected_throws_close());
            } else {
                // Bare `throws` — "declared to throw, type unstated". Encoded
                // as a void-typed annotation so it stays distinguishable from
                // "not annotated" (`None`); the checker then only requires the
                // body to really contain a `@throw` and does not check types.
                throws = Some(Box::new(CstType::new(TypePrim::Void)));
            }
            self.reject_trailing_async(async_position);
            if !self.check(TokenKind::LBrace) && !self.check(TokenKind::Semicolon) {
                self.error(i18n::expected_throws_type_or_semicolon());
            }
        } else if self.match_keyword(KeywordKind::AtThrow) {
            self.error("@throw is a statement (it raises an exception inside a body); use 'throws' or 'throws(<type>)' to annotate this declaration");
        }

        let direct = self.current.kind == TokenKind::Identifier && self.current_text() == "direct";
        if direct {
            self.advance();
            if !allow_direct || is_class_method || !self.check(TokenKind::LBrace) {
                self.error("'direct' requires an instance method definition in a non-category @implementation");
            }
        }

        if self.current.kind == TokenKind::Identifier && self.current_text() == "final" {
            self.error("write 'final' before the method return-type parentheses");
            self.advance();
        }
        if is_final && (!allow_final || direct || !self.check(TokenKind::Semicolon)) {
            self.error("'final' requires a method declaration in a non-category @interface");
        }

        // Body
        let body = if self.check(TokenKind::LBrace) {
            let func_name = method_name
                .split(':')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or("<anonymous>")
                .to_string();
            self.parse_named_body(&func_name).map(Box::new)
        } else {
            self.consume(TokenKind::Semicolon, i18n::expected_method_semicolon());
            None
        };

        // Build method selector name from params
        let method_name = method_name; // make it non-mut

        Some(CstDecl {
            kind: CstDeclKind::Method,
            line: m_line,
            column: m_col,
            name: if method_name.is_empty() {
                None
            } else {
                Some(method_name)
            },
            next: None,
            data: CstDeclData::Method {
                is_class_method,
                access,
                return_type: return_type.map(Box::new),
                params,
                has_variadic,
                typed_variadic,
                body,
                throws,
                async_marker,
            },
            attributes: [
                direct.then_some("__tuzo_direct"),
                is_final.then_some("__tuzo_final"),
                receiver_const.then_some("__tuzo_receiver_const"),
            ]
            .into_iter()
            .flatten()
            .map(str::to_owned)
            .collect(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_protocol(&mut self) -> Option<CstDecl> {
        let (pr_line, pr_col) = (self.current.line, self.current.column);
        self.advance(); // consume @protocol
        if !self.match_name() {
            self.error(i18n::expected_protocol_name());
            return None;
        }
        let name = self.previous_text().to_string();

        // Protocol inheritance: <Proto1, Proto2> or composition <P & Q> —
        // binder merges P's and Q's required methods into this protocol.
        let mut protocols = Vec::new();
        if self.match_token(TokenKind::Less) {
            while self.current.kind == TokenKind::Identifier {
                let p = self.current_text().to_string();
                self.advance();
                protocols.push(p);
                if !(self.match_token(TokenKind::Comma) || self.match_token(TokenKind::Ampersand)) {
                    break;
                }
            }
            if self.current.kind == TokenKind::Greater {
                self.advance();
            } else if self.current.kind == TokenKind::RShift {
                self.advance();
            }
        }

        let mut methods = Vec::new();
        let mut is_optional = false;
        while !self.match_block_end(KeywordKind::AtEnd, &name, None, &[])
            && !self.check(TokenKind::Eof)
        {
            if self.match_keyword(KeywordKind::AtOptional) {
                is_optional = true;
                continue;
            }
            if self.match_keyword(KeywordKind::AtRequired) {
                is_optional = false;
                continue;
            }
            if self.parse_method_access_label(&mut None, false) {
                continue;
            }
            if let Some(method) = self.parse_method(false, false, None) {
                methods.push(method);
            } else {
                self.advance();
            }
        }

        self.add_type_name(&name);
        Some(CstDecl {
            kind: CstDeclKind::Protocol,
            line: pr_line,
            column: pr_col,
            name: Some(name),
            next: None,
            data: CstDeclData::ProtocolData {
                protocols,
                methods,
                is_optional,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_forward_class(&mut self) -> Option<CstDecl> {
        let (fc_line, fc_col) = (self.current.line, self.current.column);
        self.advance(); // consume @class
        let mut names = Vec::new();
        // Names may be namespace-qualified — `@class Net::Remote;` declares
        // `Remote` in namespace `Net`, exactly like a bare `@class Remote;`
        // written inside `@namespace Net … @endns`.
        while self.current.kind == TokenKind::Identifier || self.current.kind == TokenKind::Keyword
        {
            match self.parse_qualified_name() {
                Some(n) => names.push(n),
                None => break,
            }
            if !self.match_token(TokenKind::Comma) {
                break;
            }
        }
        self.consume(TokenKind::Semicolon, i18n::expected_class_semicolon());
        for n in &names {
            self.add_type_name(n);
        }
        Some(CstDecl {
            kind: CstDeclKind::ForwardClass,
            line: fc_line,
            column: fc_col,
            name: None,
            next: None,
            data: CstDeclData::Forward(names),
            attributes: Vec::new(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_module_name(&mut self, directive: &Token) -> Option<(String, Option<SourceSpan>)> {
        let package = directive.keyword == KeywordKind::AtPackage;
        let mut physical = !package || self.is_written_in_primary_file(directive);
        let mut parts = Vec::new();
        let mut valid = true;
        let start = self.current_token_span();
        let mut end = start;
        if self.current.kind != TokenKind::Identifier {
            self.error_at(directive, i18n::expected_module_name());
        } else {
            physical &= !package || self.is_written_in_primary_file(&self.current);
            parts.push(self.current_text().to_string());
            self.advance();
            loop {
                if self.check(TokenKind::Dot) {
                    physical &= !package || self.is_written_in_primary_file(&self.current);
                    self.advance();
                    if self.current.kind != TokenKind::Identifier {
                        self.error(i18n::expected_module_component());
                        valid = false;
                        break;
                    }
                    physical &= !package || self.is_written_in_primary_file(&self.current);
                    parts.push(self.current_text().to_string());
                    end = self.current_token_span();
                    self.advance();
                    continue;
                }
                if self.match_token(TokenKind::ColonColon) {
                    self.error("module names use '.' separators, not '::'");
                    valid = false;
                    while self.current.kind == TokenKind::Identifier {
                        self.advance();
                        if !self.match_token(TokenKind::ColonColon) {
                            break;
                        }
                    }
                }
                break;
            }
        }
        valid &= self.check(TokenKind::Semicolon);
        physical &= !package || !self.check(TokenKind::Semicolon)
            || self.is_written_in_primary_file(&self.current);
        self.consume(TokenKind::Semicolon, i18n::expected_module_semicolon());
        if !physical {
            self.error_at(directive, "'@package' must be written directly in the primary source file");
        }
        if parts.is_empty() || !physical || (package && !valid) {
            None
        } else {
            let span = start.zip(end).and_then(|(mut start, end)| {
                if !valid || start.file != end.file || start.is_synthetic() || end.is_synthetic() {
                    return None;
                }
                start.end_line = end.end_line;
                start.end_col = end.end_col;
                start.end_byte = end.end_byte;
                Some(start)
            });
            Some((parts.join("."), span))
        }
    }

    fn parse_module_directive(&mut self) {
        let directive = self.current.clone();
        let directive_span = self.current_token_span();
        let is_module = directive.keyword == KeywordKind::AtModule;
        self.advance();
        let name = self.parse_module_name(&directive);
        if self.namespace_depth != 0 || self.block_depth != 0 || self.linkage_depth != 0 {
            self.error_at(
                &directive,
                "module directives are only allowed at file scope",
            );
            return;
        }
        if is_module {
            self.error_at(
                &directive,
                "'@module' was removed; declare module ownership in a .tuzomodmap",
            );
        } else if let Some((name, name_span)) = name {
            self.module_imports.push(CstModuleImport {
                name,
                line: directive.line,
                column: directive.column,
                name_span,
                directive_span,
            });
        }
    }

    fn parse_namespace(&mut self) -> Option<CstDecl> {
        let (ns_line, ns_col) = (self.current.line, self.current.column);
        self.advance(); // consume @namespace
                        // Namespace name may be qualified: `@namespace Core::Swarm … @endns`
        let name = self.parse_qualified_name_with_keywords();
        let name = match name {
            Some(n) if !n.is_empty() => n,
            _ => {
                self.error(i18n::expected_namespace_name());
                return None;
            }
        };
        // `@namespace Name` … `@endns` (empty namespace allowed).
        let mut decls = Vec::new();
        let outer_namespace = std::mem::take(&mut self.enum_namespace);
        self.enum_namespace = if outer_namespace.is_empty() {
            name.clone()
        } else {
            format!("{outer_namespace}::{name}")
        };
        self.namespace_depth += 1;
        while !self.check_keyword(KeywordKind::AtEndNs) && !self.check(TokenKind::Eof) {
            if self.parse_linkage_declarations(&mut decls) {
                self.panic_mode = false;
                continue;
            }
            if let Some(d) = self.parse_declaration() {
                decls.push(d);
            } else if !self.check_keyword(KeywordKind::AtEndNs) && !self.check(TokenKind::Eof) {
                self.advance();
            }
        }
        if !self.match_block_end(KeywordKind::AtEndNs, &name, None, &[]) {
            self.error(i18n::expected_namespace_end());
        }
        self.namespace_depth -= 1;
        self.enum_namespace = outer_namespace;
        Some(CstDecl {
            kind: CstDeclKind::Namespace,
            line: ns_line,
            column: ns_col,
            name: Some(name),
            next: None,
            data: CstDeclData::Namespace(decls),
            attributes: Vec::new(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    fn parse_using(&mut self) -> Option<CstDecl> {
        let (us_line, us_col) = (self.current.line, self.current.column);
        self.advance(); // consume @using

        // @using namespace Name;
        let is_ns = self.match_keyword(KeywordKind::AtNamespace)
            || (self.current.kind == TokenKind::Identifier
                && self.current_text() == "namespace"
                && {
                    self.advance();
                    true
                });
        if is_ns {
            // Namespace may be qualified: `@using namespace Network::Extensions;`
            if let Some(fqn) = self.parse_qualified_name_with_keywords() {
                if !fqn.is_empty() {
                    self.consume(
                        TokenKind::Semicolon,
                        i18n::expected_using_namespace_semicolon(),
                    );
                    return Some(CstDecl {
                        kind: CstDeclKind::Using,
                        line: us_line,
                        column: us_col,
                        name: None,
                        next: None,
                        data: CstDeclData::Using {
                            fqn,
                            alias: None,
                            target_type: None,
                        },
                        attributes: Vec::new(),
                        std_attributes: Vec::new(),

                        end_line: self.previous.end_line,
                        end_column: self.previous.end_col,
                    });
                }
            }
            self.consume(
                TokenKind::Semicolon,
                i18n::expected_using_namespace_semicolon(),
            );
            return None;
        }

        // @using Alias = FQN; or @using FQN;
        let mut alias = None;
        let mut target_type = None;
        let mut fqn = String::new();

        if self.current.kind == TokenKind::Identifier {
            let first = self.current_text().to_string();
            self.advance();

            // Check for Alias = FQN pattern
            if self.match_token(TokenKind::Assign) {
                alias = Some(first.clone());
                // Use parse_type_full (not parse_qualified_name) so that the
                // FQN may contain protocol qualifiers (`id<P>`) and generic
                // type arguments (`VectorBuffer<T*>`). Render the parsed type
                // back to a source-level fqn string for the symbol table.
                if let Some(t) = self.parse_type_full() {
                    fqn = Self::type_to_fqn(&t);
                    target_type = Some(Box::new(t));
                }
                // Register the alias as a type name so that subsequent
                // `Alias *var = ...` declarations are recognized as declarations
                // (is_declaration_start relies on type_names membership).
                self.add_type_name(&first);
            } else {
                fqn = first;
                while self.match_token(TokenKind::ColonColon) {
                    fqn.push_str("::");
                    if self.current.kind == TokenKind::Identifier {
                        fqn.push_str(self.current_text());
                        self.advance();
                    } else {
                        break;
                    }
                }
                // @using Namespace::Class; — register the short (last) name
                // as a type name so that `Class *var = ...` parses as a declaration.
                if let Some(short) = fqn.rsplit("::").next() {
                    if !short.is_empty() && short != fqn.as_str() {
                        self.add_type_name(short);
                    }
                }
            }
        }

        self.consume(TokenKind::Semicolon, i18n::expected_using_semicolon());
        Some(CstDecl {
            kind: CstDeclKind::Using,
            line: us_line,
            column: us_col,
            name: None,
            next: None,
            data: CstDeclData::Using {
                fqn,
                alias,
                target_type,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),

            end_line: self.previous.end_line,
            end_column: self.previous.end_col,
        })
    }

    // ─── Top-level ──────────────────────────────────────────────────────

    pub fn parse_translation_unit(&mut self) -> Option<TranslationUnit> {
        let mut decls = Vec::new();
        while self.current.kind != TokenKind::Eof {
            if self.parse_linkage_declarations(&mut decls) {
                self.panic_mode = false;
                continue;
            }
            // Error recovery: skip to the next declaration boundary so one bad
            // declaration does not hide every error after it. The `start` guard
            // guarantees forward progress — without it a recovery point that is
            // already current (e.g. a stray `;` we just consumed) would spin.
            let start = self.current.start;
            if let Some(d) = self.parse_declaration() {
                decls.push(d);
                // `consume` records the error but still lets the declaration
                // complete, so a bad declaration returns Some. Reset and skip to
                // the next boundary here — otherwise `panic_mode` stays set and
                // every later `error()` is suppressed, which is why one compile
                // used to report exactly one problem.
                if self.panic_mode {
                    // Reset only — do NOT skip. The parser is still inside a
                    // well-formed declaration (typically sitting on the next
                    // declarator's name after a missing ';'), and skipping to a
                    // recovery point here would swallow the following
                    // declaration whole: `int a = 1 / int b = 2` reported one
                    // error instead of two. The `start` guard is still needed so
                    // a declaration that completes without consuming anything
                    // cannot spin.
                    self.panic_mode = false;
                    if self.current.start == start && self.current.kind != TokenKind::Eof {
                        self.advance();
                    }
                }
            } else {
                self.synchronize();
                if self.current.start == start && self.current.kind != TokenKind::Eof {
                    self.advance();
                }
            }
        }
        // A region left open at EOF means every subsequent declaration silently
        // inherited `nonnull`, including ones the author never looked at. That
        // is exactly the silent-wrong direction, so report it rather than
        // letting it ride. (ObjC's macro form catches this too — clang warns on
        // an unterminated `assume_nonnull` region.)
        if self.nonnull_region {
            self.error("NP_ASSUME_NONNULL_BEGIN without a matching NP_ASSUME_NONNULL_END — every later pointer in this file would be treated as nonnull");
        }
        Some(TranslationUnit {
            decls,
            filename: String::new(),
            module_name: self.module_name.clone(),
            package_name: self.package_name.clone(),
            imports: self.module_imports.clone(),
        })
    }

    pub fn has_error(&self) -> bool {
        self.has_error
    }

    /// Number of errors recorded. Diagnostics tests use this to assert that
    /// recovery reports *every* problem instead of only the first.
    pub fn error_count(&self) -> usize {
        self.error_count
    }

    pub fn last_error(&self) -> &str {
        &self.err_msg
    }

    /// Structured diagnostics with token-width spans, for annotated rendering.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

/// Error text for a `case` label that is neither a C constant expression nor a
/// pattern. Shared by the single-value and comma-list paths so the wording
/// cannot drift.
const CASE_NON_CONSTANT_MSG: &str = "case label is not a constant expression — a message send, call or assignment cannot label a C `case`; use a pattern (`case T *x`, `case > 10`, `case @\"lit\"`) or an integer constant";

/// True when the expression is an Tuzo object literal — a *pattern* compared
/// with `isEqual:`, never a valid C case label: `@"..."` (AtString kind),
/// `@(expr)` (the Boxed marker the checker rewrites by type), `@N`/`@YES`/
/// `@'c'` (desugared by `mk_npnumber_send` into a message send on NPNumber),
/// or an explicit call to one of those factories.
///
/// The boxed-scalar clauses matter: without them `case @42:` was classified as
/// a plain constant arm, so an all-literal switch stayed on the C path and
/// emitted `case [NPNumber numberWithInt:42]:` — invalid C, reported against
/// the generated code with no source correspondence.
fn is_object_literal(e: &CstExpr) -> bool {
    if matches!(
        e.kind,
        CstExprKind::AtString | CstExprKind::Boxed | CstExprKind::NumberLit
    ) {
        return true;
    }
    if matches!(&e.data, CstExprData::Message { receiver, .. }
        if matches!(receiver.kind, CstExprKind::AtString))
    {
        return true;
    }
    matches!(&e.data, CstExprData::Message { selector, .. }
        if matches!(selector.as_str(),
            "numberWithInt:" | "numberWithDouble:" | "numberWithBool:"
            | "numberWithChar:" | "numberWithLongLong:"))
}

/// True when the expression provably cannot be a C `case` label: it contains a
/// message send, a call or an assignment. C requires an integer constant
/// expression, which none of those can be — but Tuzo let them through and
/// emitted `case [obj msg]:`, so the error surfaced from the generated C.
/// Conservative by construction: an unrecognized node shape returns false, so
/// this can only ever flag what is definitely invalid.
fn expr_is_non_constant(e: &CstExpr) -> bool {
    match &e.data {
        // A message send / call is non-constant in itself — it can never be an
        // integer constant expression, whatever its operands are.
        CstExprData::Call { callee, .. } if matches!(&callee.data, CstExprData::Ident(name) if name == "__builtin_offsetof") => {
            false
        }
        CstExprData::Message { .. } | CstExprData::Call { .. } => true,
        CstExprData::Assign { .. } => true,
        CstExprData::Binary { left, right, .. } => {
            expr_is_non_constant(left) || expr_is_non_constant(right)
        }
        CstExprData::Unary { operand, .. } => expr_is_non_constant(operand),
        CstExprData::Ternary {
            cond,
            true_expr,
            false_expr,
        } => {
            expr_is_non_constant(cond)
                || expr_is_non_constant(true_expr)
                || expr_is_non_constant(false_expr)
        }
        CstExprData::Cast { expr, .. } => expr_is_non_constant(expr),
        CstExprData::Comma(items) => items.iter().any(expr_is_non_constant),
        CstExprData::NumberLit(inner) => expr_is_non_constant(inner),
        _ => false,
    }
}

/// True when a `switch` subject is *syntactically* an object, so a dangling
/// comparison arm against it would compile to a pointer-vs-integer compare
/// (always true) instead of the intended numeric compare.
///
/// Deliberately narrow — only shapes that are objects by construction:
/// object literals (`@"..."`, `@N`, `@YES`, `@'c'`, `@(expr)`), a cast to a
/// pointer type, `nil`, and an explicit `NPObject *`/`id` cast. A bare
/// identifier is **not** flagged: `switch (o)` where `o` holds an `int` is
/// perfectly valid, and M1 has no type information to tell the two apart. That
/// residual case is a documented M1 limit, not silent-wrong by construction.
fn expr_is_definitely_object(e: &CstExpr) -> bool {
    if is_object_literal(e) {
        return true;
    }
    // `nil` / `NULL` live on the *kind*, not the data payload.
    if matches!(e.kind, CstExprKind::Nil | CstExprKind::Null) {
        return true;
    }
    match &e.data {
        CstExprData::Cast { target_type, .. } => target_type.is_pointer,
        // A message send is an object by definition in Tuzo, but its *value*
        // may be a scalar-returning method, so it is not flagged.
        _ => false,
    }
}

/// Flat pattern-arm collection state for one `switch` body.
#[derive(Default)]
struct PatternArms {
    arms: Vec<CstArm>,
    has_default: bool,
    /// `default:` body, grouped with its fallthrough siblings; the pattern
    /// crate emits it as the `__tuzo_case_d` labeled block.
    default_body: Option<Box<CstStmt>>,
    /// A plain constant `case N:` arm appeared alongside pattern arms. It is
    /// lowered as `subject == const` (M2), so it no longer blocks a shared
    /// switch; the flag survives to reject the shapes where the subject would
    /// be compared as a pointer.
    has_const_arm: bool,
    /// A REAL pattern arm (type binding, dangling comparison, object literal)
    /// is present. Only this routes the switch to the pattern path — plain
    /// constant arms alone must stay on the plain C path so they keep C
    /// fallthrough, `-Wswitch` behaviour and the checker's enum exhaustiveness.
    has_pattern_arm: bool,
    /// At least one dangling-comparison arm (`case > 10:`). Lowered to
    /// `subject > 10` — only sound when the subject stays a scalar.
    has_cond_arm: bool,
    /// At least one arm that needs the subject as an *object* (type binding or
    /// object literal). Its presence is what forces the subject to be
    /// materialized as `NPObject *`, which is what makes a coexisting
    /// `has_cond_arm` arm degenerate into a pointer comparison.
    has_object_arm: bool,
}

/// True for statements that START an arm group: a `case`/`default` label, or
/// the single-arm `SwitchPat` wrapper the Case branch builds for a pattern.
fn is_arm_node(s: &CstStmt) -> bool {
    matches!(
        s.data,
        CstStmtData::Case { .. } | CstStmtData::Default(_) | CstStmtData::SwitchPat { .. }
    )
}

/// Walk a plain switch body (as parsed by parse_statement) and pull out every
/// pattern arm (Cond / Bind / boxed literal / when guard) plus `default`.
///
/// Grouping follows C fallthrough: after a `case`/`default` label, every
/// following sibling belongs to that arm until the next label, so an arm body
/// is re-wrapped as a compound of its own statement plus those siblings.
///
/// Plain constant arms (`case 1:`) stay untouched on the C path — the collected
/// list only decides whether the switch needs pattern lowering at all. When any
/// pattern arm is found the caller converts the WHOLE switch to SwitchPat and
/// discards the original body, so a constant arm seen along the way is flagged
/// via `has_const_arm` for the caller to reject.
fn collect_pattern_arms(body: &CstStmt, st: &mut PatternArms) {
    let CstStmtData::Compound(inner) = &body.data else {
        return;
    };
    let mut i = 0;
    while i < inner.len() {
        if !is_arm_node(&inner[i]) {
            i += 1;
            continue;
        }
        // This arm owns every sibling up to the next arm node.
        let mut j = i + 1;
        while j < inner.len() && !is_arm_node(&inner[j]) {
            j += 1;
        }
        collect_arm_node(&inner[i], &inner[i + 1..j], st);
        i = j;
    }
}

/// Fold one arm label node (plus its fallthrough siblings) into the flat list.
fn collect_arm_node(node: &CstStmt, rest: &[CstStmt], st: &mut PatternArms) {
    let (line, column) = (node.line, node.column);
    // The arm body: the label's own statement, then every fallthrough sibling.
    let grouped = |own: &CstStmt| -> Box<CstStmt> {
        if rest.is_empty() {
            return Box::new(own.clone());
        }
        let mut group = Vec::with_capacity(rest.len() + 1);
        group.push(own.clone());
        group.extend(rest.iter().cloned());
        Box::new(CstStmt {
            kind: CstStmtKind::Compound,
            line,
            column,
            data: CstStmtData::Compound(group),
            end_line: node.end_line,
            end_column: node.end_column,
        })
    };

    // `case a, b:` stacks Case nodes — walk to the innermost body, then
    // register every value of the chain with that shared body.
    let mut values: Vec<&CstExpr> = Vec::new();
    let mut cur = node;
    let innermost: &CstStmt;
    loop {
        match &cur.data {
            CstStmtData::Case { value, body } => {
                values.push(value);
                cur = body;
            }
            _ => {
                innermost = cur;
                break;
            }
        }
    }
    if !values.is_empty() {
        // A bare label chain (`case 1:` immediately followed by another label)
        // parses as Case { body: <next label node> }. That nesting is a
        // FALLTHROUGH, not a body: the tail node is the next arm, and its
        // fallthrough siblings (`rest`) belong to IT. Treating the tail as a
        // body would bury a type-binding arm inside a constant arm — the
        // pointer-vs-integer guard would never see the combination, and the
        // buried arm would lower to nothing useful.
        let tail_is_arm = is_arm_node(innermost);
        let empty_body = Box::new(CstStmt {
            kind: CstStmtKind::Compound,
            line,
            column,
            data: CstStmtData::Compound(Vec::new()),
            end_line: innermost.end_line,
            end_column: innermost.end_column,
        });
        for v in values {
            // M2: plain constants (`case 1:`) lower as `Const` arms too — the
            // pattern crate emits `subject == const` for them. `has_const_arm`
            // now only marks their PRESENCE, because a plain constant arm
            // sharing a switch with an arm that needs the subject as an object
            // compares a pointer against an integer.
            if is_object_literal(v) {
                st.has_object_arm = true;
                st.has_pattern_arm = true;
            } else {
                st.has_const_arm = true;
            }
            let body = if tail_is_arm {
                empty_body.clone()
            } else {
                grouped(innermost)
            };
            st.arms.push(CstArm {
                pattern: CstPattern::Const(Box::new(v.clone())),
                guard: None,
                body,
                line,
                column,
                end_line: innermost.end_line,
                end_column: innermost.end_column,
            });
        }
        if tail_is_arm {
            collect_arm_node(innermost, rest, st);
        }
        return;
    }
    match &node.data {
        // Single-arm wrapper built by the Case branch for a pattern arm: merge
        // it (with its fallthrough siblings) into the enclosing flat list.
        CstStmtData::SwitchPat {
            arms, has_default, ..
        } => {
            for a in arms {
                st.has_pattern_arm = true;
                match &a.pattern {
                    // A type binding is an object arm for sure. A `Const` arm
                    // reaches here already filtered to object literals by the
                    // branch above, so it counts too.
                    CstPattern::Bind { .. } | CstPattern::Const(_) => st.has_object_arm = true,
                    CstPattern::Cond(_) => st.has_cond_arm = true,
                }
                let mut a = a.clone();
                a.body = grouped(&a.body);
                st.arms.push(a);
            }
            st.has_default |= *has_default;
        }
        CstStmtData::Default(own) => {
            st.has_default = true;
            if st.default_body.is_none() {
                st.default_body = Some(grouped(own));
            }
        }
        _ => {}
    }
}

mod tests {
    // `#[test]` bodies are stripped from a non-test build, so an ungated
    // `use super::*` here warns as unused in `cargo build` while being
    // required by `cargo test` (CstDeclKind/CstDeclData reach this module only
    // through the file-level `use cst::*` in the parent). Gate it.
    #[cfg(test)]
    use super::*;
    #[cfg(test)]
    use crate::Parser;

    #[test]
    fn hexadecimal_float_rounding_at_precision_and_range_boundaries() {
        for (spelling, bits) in [
            ("1.000001p0", 0x3f80_0000),
            ("1.00000100000001p0", 0x3f80_0001),
            ("1.000003p0", 0x3f80_0002),
            ("1p-150", 0),
            ("1.00000000000001p-150", 1),
            ("0.ffffffp-126", 0x0080_0000),
            ("1.fffffep127", 0x7f7f_ffff),
            ("1.ffffffp127", 0x7f80_0000),
        ] {
            assert_eq!(
                (hex_float_value(spelling, true) as f32).to_bits(),
                bits,
                "{spelling}"
            );
        }
        for (spelling, bits) in [
            ("1.00000000000008p0", 0x3ff0_0000_0000_0000),
            ("1.00000000000008001p0", 0x3ff0_0000_0000_0001),
            ("1p-1075", 0),
            (".800000000000001p-1074", 1),
            ("0.fffffffffffff8p-1022", 0x0010_0000_0000_0000),
            ("1.fffffffffffffp1023", 0x7fef_ffff_ffff_ffff),
            ("1.fffffffffffff8p1023", 0x7ff0_0000_0000_0000),
            ("0p99999999999999999999", 0),
        ] {
            assert_eq!(
                hex_float_value(spelling, false).to_bits(),
                bits,
                "{spelling}"
            );
        }
    }

    /// True iff the parsed unit contains at least one Await operator node.
    // `mod tests` itself is not cfg(test)-gated in this file (historical
    // shape); every non-`#[test]` item here must carry the gate or its body
    // gets type-checked in a normal build, where `#[cfg(test)]` uses are gone.
    #[cfg(test)]
    fn unit_has_await(src: &str) -> bool {
        let mut p = Parser::new(src);
        let unit = p.parse_translation_unit().unwrap();
        // `Await { inner }` (CST struct variant): match the variant name
        // without assuming the old tuple form `Await(`.
        let dbg = format!("{:?}", unit);
        dbg.contains("Await {") || dbg.contains("Await(")
    }

    #[test]
    fn task_outcome_payload_is_a_type_argument() {
        for (source, prim) in [
            ("NPTaskOutcome<void>", TypePrim::Void),
            ("NPTaskOutcome<Payload>", TypePrim::Named),
        ] {
            let mut parser = Parser::new(source);
            parser.add_type_name("Payload");
            let ty = parser.parse_type_full().unwrap();
            assert!(
                parser.diagnostics().is_empty(),
                "{:?}",
                parser.diagnostics()
            );
            assert_eq!(ty.name.as_deref(), Some("NPTaskOutcome"));
            assert!(!ty.is_pointer);
            assert!(ty.protocols.is_empty());
            assert_eq!(ty.type_args.len(), 1);
            assert_eq!(ty.type_args[0].prim, prim);
        }
    }

    #[test]
    fn task_outcome_is_an_ordinary_identifier_in_c() {
        let mut parser = Parser::new("int NPTaskOutcome(int n) { return n; }");
        parser.set_pure_c(true);
        assert!(!parser.is_type_name("NPTaskOutcome"));
        assert!(!parser.is_generic_class("NPTaskOutcome"));
        assert!(parser.parse_translation_unit().is_some());
        assert!(
            parser.diagnostics().is_empty(),
            "{:?}",
            parser.diagnostics()
        );
    }

    #[test]
    fn value_directives_accept_explicit_struct_receivers() {
        let source = "struct Ring { int count; };\n@interface struct Ring\n@end\n@implementation struct Ring\n@end\n";
        let mut parser = Parser::new(source);
        assert!(parser.parse_translation_unit().is_some());
        assert!(
            parser.diagnostics().is_empty(),
            "{:?}",
            parser.diagnostics()
        );
    }

    #[test]
    fn message_send_accepts_call_and_other_expression_receivers() {
        // `[f(x) sel]` died with "expected ')'" before the fix: the speculative
        // type-receiver parse (for `[[VectorBuffer<T> alloc] init]`) recorded
        // an error on the call's `(`, and the rewind restored tokens but not
        // diagnostics. The speculation is now gated on `<` following the name.
        let parse = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            (format!("{:?}", unit), p.last_error().is_empty())
        };
        let (text, ok) = parse(
            "@class NPString;\nNPString f(const char *s);\nint main(void) { return [f(\"hi\") length]; }\n",
        );
        assert!(ok, "a call as receiver must parse: {text}");
        assert!(
            text.contains("MessageSend"),
            "the send must be a MessageSend"
        );

        // Chained send and parenthesized receivers keep working.
        let (_, ok) = parse(
            "@class NPString;\nNPString f(void);\nint main(void) { return [[f() copy] length] + [(f()) length]; }\n",
        );
        assert!(ok, "chained/parenthesized receivers must parse");

        // The generic-receiver speculation itself survives the gate.
        let (_, ok) =
            parse("int main(void) { return [[[VectorBuffer<int *> alloc] init] capacity]; }\n");
        assert!(ok, "generic type receiver must still parse");
    }

    #[test]
    fn anonymous_struct_typedef_accepts_contextual_keyword_alias() {
        let mut p = Parser::new("typedef struct { const char *name; unsigned hash; } SEL;\n");
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        assert_eq!(unit.decls[0].name.as_deref(), Some("SEL"));
    }

    #[test]
    fn c_tls_storage_class_is_consumed_in_declarations() {
        let mut p =
            Parser::new("typedef int id;\nextern __thread id value;\nextern __thread int flag;\n");
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        assert_eq!(unit.decls.len(), 3);
        assert!(unit.decls[1]
            .attributes
            .iter()
            .any(|a| a == "__tuzo_thread_local"));
        assert!(unit.decls[2]
            .attributes
            .iter()
            .any(|a| a == "__tuzo_thread_local"));
    }

    #[test]
    fn enum_values_may_reference_constants_from_earlier_enums() {
        // C enumerators have file scope, so a later enum may initialize from an
        // earlier one (Security's cssmtype.h does this heavily).
        let mut p = Parser::new("enum Base { OTHER = 7 };\nenum { A = OTHER, B = A + 1 };\n");
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        let text = format!("{:?}", unit);
        assert!(text.contains("Integer(7)") && text.contains("Integer(8)"));
    }

    #[test]
    fn c_declarator_edge_shapes_from_system_headers_parse() {
        let parse = |src: &str| {
            let mut p = Parser::new(src);
            let _ = p.parse_translation_unit();
            p.last_error().is_empty()
        };
        // sqlite3.h: a parameter may be a pointer to a function pointer
        // (`void (**pxFunc)(sqlite3_context*,int,sqlite3_value**)`).
        assert!(parse(
            "struct S { int (*f)(int, void (**g)(int*,int), void *); };\n"
        ));
        // dns_sd.h: availability attributes sit between an enum body and its
        // typedef alias.
        assert!(parse(
            "typedef enum { A = 0, B = 1 } __attribute__((availability(macos,introduced=12.0))) E;\n"
        ));
        // krb5.h: attributes trail a function-pointer typedef's parameter list.
        assert!(parse(
            "typedef int (*cb)(int) __attribute__((deprecated));\n"
        ));
    }

    #[test]
    fn c_typedef_names_accept_object_type_keywords() {
        let mut p = Parser::new(
            "typedef struct objc_class *Class;\n\
             typedef struct objc_object *id;\n\
             typedef struct objc_selector *SEL;\n\
             typedef void (*IMP)(void);\n\
             typedef void instancetype(void);\n",
        );
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        let names: Vec<_> = unit
            .decls
            .iter()
            .filter_map(|d| d.name.as_deref())
            .collect();
        assert_eq!(names, ["Class", "id", "SEL", "IMP", "instancetype"]);
    }

    #[test]
    fn qualified_anonymous_typedef_keeps_trailing_attributes() {
        let mut p = Parser::new(
            "typedef volatile struct { void *opaque1; long opaque2; } \
             __attribute__((aligned(16))) OSQueueHead;",
        );
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        let decl = &unit.decls[0];
        assert_eq!(decl.name.as_deref(), Some("OSQueueHead"));
        assert!(!decl.attributes.is_empty());
        let CstDeclData::Typedef {
            alias_type: Some(ty),
            ..
        } = &decl.data
        else {
            panic!("expected typed alias");
        };
        assert!(ty.is_volatile);
        assert!(ty.anon_struct_body.as_ref().unwrap().contains("opaque2"));
    }

    #[test]
    fn block_typed_ivar_registers_its_declarator_name() {
        // `void (^_body)(void);` carries the ivar name INSIDE the declarator;
        // the ivar loop used to find no separate name token and drop the ivar
        // entirely — every use failed "undeclared identifier".
        let parse = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            let text = format!("{:?}", unit);
            (text, p.last_error().is_empty())
        };
        let (text, ok) = parse(
            "@interface B : NPObject {\n@public\n    void (^_body)(void);\n    int (*_cb)(int);\n    int _n;\n}\n@end\n",
        );
        assert!(ok, "block/fn-ptr ivars must parse: {}", text);
        assert!(
            text.contains("\"_body\""),
            "block ivar must register: {}",
            text
        );
        assert!(
            text.contains("\"_cb\""),
            "fn-ptr ivar must register: {}",
            text
        );
        assert!(
            text.contains("\"_n\""),
            "plain ivar still registers: {}",
            text
        );
    }

    #[test]
    fn block_type_void_parameter_list_is_empty() {
        let mut p = Parser::new("typedef void (^Callback)(void);\n");
        let unit = p.parse_translation_unit().unwrap();
        assert!(p.last_error().is_empty(), "{}", p.last_error());
        let CstDeclData::Typedef {
            alias_type: Some(ty),
            ..
        } = &unit.decls[0].data
        else {
            panic!("expected typed block typedef");
        };
        assert!(ty.is_block);
        assert!(ty.block_params.is_none());
    }

    #[test]
    fn unknown_typedef_cast_parses_when_type_table_is_passthrough() {
        // `(DWORD)x` with a name the table never saw: the table is NOT
        // authoritative (pass-through `#include`), so the cast shape is
        // decided textually. `(x) y` has no expression reading — the cast is
        // the only parse; operators and `(` keep the expression reading.
        let parse = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            (format!("{:?}", unit), p.last_error().is_empty())
        };

        let (text, ok) = parse("int f(int timeout) { return (DWORD)timeout * 1000; }");
        assert!(ok, "cast to a pass-through typedef must parse");
        assert!(text.contains("Cast {"), "the (DWORD) shape must be a cast");

        let (_, ok) = parse("int f(void) { int x = 1, y = 2; return (x) - y; }");
        assert!(ok, "`(x) - y` stays subtraction");

        let (text, ok) = parse("int f(void) { int x = 1, y = 2; return (x) * y; }");
        assert!(
            ok && !text.contains("Cast {"),
            "`(x) * y` stays multiplication"
        );

        let (text, ok) = parse("int f(void) { return (f)(3); }");
        assert!(ok && !text.contains("Cast {"), "`(f)(x)` stays a call");

        // The pointer shape `(T *)p` is unambiguous either way.
        let (text, ok) = parse("void *f(void *p) { return (WSADATA *)p; }");
        assert!(ok && text.contains("Cast {"), "`(T *)p` is a cast");
    }

    #[test]
    fn tentative_cast_keeps_parenthesized_message_expressions() {
        for source in [
            "(rand()%(_width-4)+2)",
            "(flag ? ((sideEffectCounter--, dequeuedFile)) : nil)",
            "(left * right)",
            "(left < right)",
            "(callback(value))",
        ] {
            let mut p = Parser::new(source);
            let expr = p.parse_expression().expect(source);
            assert!(p.diagnostics.is_empty(), "{source}: {:?}", p.diagnostics);
            assert!(p.check(TokenKind::Eof), "{source}: {:?}", p.current);
            let text = format!("{expr:?}");
            assert!(!text.contains("Cast {"), "{source}: {text}");
            assert_eq!((expr.line, expr.col), (1, 1));
            assert_eq!((expr.end_line, expr.end_col), (1, source.len() + 1));
            assert!(
                p.open_brackets.is_empty(),
                "{source}: {:?}",
                p.open_brackets
            );
            assert_eq!(p.expr_paren_depth, 0, "{source}");
            assert!(p.msg_await_stack.is_empty(), "{source}");
        }
    }

    #[test]
    fn tentative_cast_preserves_message_arguments_and_receivers() {
        for source in [
            "[[Monster alloc] initWithX:(rand()%(_width-4)+2) y:(rand()%(_height-4)+2) hp:monsterHp atk:monsterAtk]",
            "[(flag ? ((sideEffectCounter--, dequeuedFile)) : nil) nodeName]",
            "[(left * right) nodeName]",
            "[(left < right) nodeName]",
            "[(callback(value)) nodeName]",
        ] {
            let mut p = Parser::new(source);
            let expr = p.parse_expression().expect(source);
            assert!(p.diagnostics.is_empty(), "{source}: {:?}", p.diagnostics);
            assert!(p.check(TokenKind::Eof), "{source}: {:?}", p.current);
            let text = format!("{expr:?}");
            assert!(!text.contains("Cast {"), "{source}: {text}");
            assert_eq!((expr.line, expr.col), (1, 1));
            assert_eq!((expr.end_line, expr.end_col), (1, source.len() + 1));
        }
    }

    #[test]
    fn receiver_parenthesized_send_is_not_a_tentative_cast() {
        // The receiver position's parentheses hold an *expression*, not a type:
        // `[(await [api box:2]) value]` is tuzoc's receiver-position form. The
        // tentative-cast shape above (`(x) y`, the pass-through-typedef case)
        // used to claim it — no type contains a `[` — which ate the receiver
        // and left the outer send with no selector ("message send has no
        // selector"). `Parser::new` is the non-authoritative table, i.e. the
        // state the editor analyzes in when no C compiler was configured.
        let parse = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            (format!("{:?}", unit), p.last_error().is_empty())
        };
        let src = "@interface A : NPObject\n\
                   - (int)value;\n\
                   - (NPTask)box:(int)uid;\n\
                   @end\n\
                   int main(void) { A api = 0; return [(await [api box:2]) value]; }\n";
        let (text, ok) = parse(src);
        assert!(
            ok,
            "receiver-position parenthesized send must parse: {}",
            text
        );
        assert!(
            !text.contains("Cast {"),
            "the group's `[` is a send, not a type: {}",
            text
        );

        // The tentative cast itself is untouched: a pass-through typedef name
        // has no bracket anywhere in its group.
        let (text, ok) = parse("int f(int timeout) { return (DWORD)timeout * 1000; }");
        assert!(ok && text.contains("Cast {"), "`(DWORD)x` is still a cast");
    }

    #[test]
    fn test_await_soft_keyword_table() {
        // Operator: `await` followed by a unary-start token (§3.2 start set).
        assert!(unit_has_await("void f(void) { await [w m]; }"));
        assert!(unit_has_await("void f(void) { await (x); }")); // callsite: C fn `await` renamed
        assert!(unit_has_await("void f(void) { await await [f m]; }")); // nested double unwrap
        assert!(unit_has_await("void f(void) { await ++x; }"));
        assert!(unit_has_await("void f(void) { await 42; }"));

        // Identifier: C-compat boundary table (§3.4).
        assert!(!unit_has_await("void f(void) { int await = 1; }")); // decl position
        assert!(!unit_has_await("void f(void) { await = 5; }")); // `=` not in set
        assert!(!unit_has_await("void f(void) { return await; }")); // `;`
        assert!(!unit_has_await("void f(void) { int r = await + 1; }")); // `+` excluded
        assert!(!unit_has_await("void f(void) { int r = await * p; }")); // `*` excluded
        assert!(!unit_has_await("void f(void) { await -t; }")); // `-` excluded
        assert!(!unit_has_await("void f(void) { await; }")); // bare, no operand
    }

    #[test]
    fn test_at_await_spelling_removed() {
        // §6: the old `@await` spelling is no longer accepted — it must not
        // produce an Await node (lexer has no AtAwait token anymore).
        assert!(!unit_has_await("void f(void) { @await [w m]; }"));
    }

    #[test]
    fn test_async_block_literal() {
        // §5.1 shapes (2026-10-15 `async ^` layout); async blocks carry
        // is_async: true. The return type sits AFTER `^` like a plain block's.
        let async_block = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            let text = format!("{:?}", unit);
            (
                text.contains("is_async: true"),
                text.contains("is_async: false"),
                p.last_error().is_empty(),
            )
        };

        // Complete forms: `async ^` Return-type? Params? Body.
        let (a, has_plain, ok) = async_block(
            "@class NPString;\nvoid f(void) { async ^ void (NPString u) { await [self fetchUser:u]; }; }",
        );
        assert!(
            a && ok && !has_plain,
            "async void form: a={} ok={} err",
            a,
            ok
        );
        let (a, _, ok) = async_block("void f(void) { async ^ int (int x) { return x + 1; }; }");
        assert!(a && ok, "async int form");
        let (a, _, ok) = async_block(
            "@class NPString;\nvoid f(void) { async ^ NPString (NPString k) { return await [self get:k]; }; }",
        );
        assert!(a && ok, "async object-return form");

        // Ellided form (inference per §8-①: rules A-D).
        let (a, _, ok) = async_block("void f(void) { async ^ { [self performTask]; }; }");
        assert!(a && ok, "ellided form");
        // `(void)` no-param spelling.
        let (a, _, ok) = async_block("void f(void) { async ^ void (void) { [self t]; }; }");
        assert!(a && ok, "(void) param form");

        // IIFE: definition-then-call, empty and with args (user 2026-10-11).
        let (a, _, ok) = async_block("void f(void) { async ^ void (void) { [self t]; }(); }");
        assert!(a && ok, "IIFE empty-args form");
        let (a, _, ok) = async_block(
            "@class NPString;\nvoid f(void) { async ^ void (NPString u) { await [self fetchUser:u]; }(u); }",
        );
        assert!(a && ok, "IIFE with-args form");

        // The removed `async T ^…` layout (return type between flag and `^`)
        // is a migration error, not a silent reparse.
        let mut p = Parser::new("void f(void) { async void ^(void) { [self t]; }; }");
        let _ = p.parse_translation_unit().unwrap();
        assert!(
            !p.last_error().is_empty(),
            "old async T ^ spelling must error"
        );

        // Plain blocks stay is_async: false — including `^async(...)` with a
        // user typedef named `async` as the return type (the whole point of
        // the `async ^` layout: the two never share a syntax slot).
        let (_, has_plain, ok) =
            async_block("void f(void) { int (^b)(int) = ^(int x) { return x; }; }");
        assert!(has_plain && ok, "plain block not marked async");
        let (_, has_plain, ok) =
            async_block("void f(void) { int v = ^async (int x) { return x; }(3); }");
        assert!(
            has_plain && ok,
            "^async(...) is a plain block with typedef return type"
        );
    }

    #[test]
    fn test_blockon_paren_async_block_arg() {
        // 2026-10-15 regression: `[NPTask blockOn:(async ^{ … })]` — a
        // paren-wrapped async block as a message argument used to fall through
        // the blockOn bridge and emit `NPTask->blockOn_`. Parsing itself was
        // never wrong (probe-verified: the Paren(Block{is_async:true}) AST was
        // correct), but pin the message-arg shapes so a parser regression
        // here is caught at the parser layer.
        let msg_arg = |src: &str| {
            let mut p = Parser::new(src);
            let unit = p.parse_translation_unit().unwrap();
            let text = format!("{:?}", unit);
            (
                text.contains("Message"),
                text.contains("is_async: true"),
                text.contains("is_async: false"),
                p.last_error().is_empty(),
            )
        };

        // A. plain block, paren-wrapped, as message argument.
        let (msg, a, pa, ok) = msg_arg("void f(void) { [NPTask blockOn:(^{ doSomething(); })]; }");
        assert!(
            msg && !a && pa && ok,
            "A plain-block paren arg: msg={} a={} pa={} err",
            msg,
            a,
            pa
        );
        // B. async block, paren-wrapped, as message argument (the M3 shape).
        let (msg, a, pa, ok) =
            msg_arg("void f(void) { [NPTask blockOn:(async ^{ await [api run]; })]; }");
        assert!(
            msg && a && !pa && ok,
            "B async-block paren arg: msg={} a={} pa={} err",
            msg,
            a,
            pa
        );
        // C. async block as a local initializer (paren and bare).
        let (msg, a, _, ok) = msg_arg("void f(void) { id t = (async ^{ await [api run]; }); }");
        assert!(msg && a && ok, "C paren initializer");
        let (msg, a, _, ok) = msg_arg("void f(void) { id t = async ^{ await [api run]; }; }");
        assert!(msg && a && ok, "C bare initializer");
        // D. async block as a plain function-call argument.
        let (msg, a, _, ok) = msg_arg("void f(void) { sink(async ^{ await [api run]; }); }");
        assert!(msg && a && ok, "D function-call arg");
        // E. async block as an argument of another message send.
        let (msg, a, _, ok) = msg_arg("void f(void) { [box hold:(async ^{ await [api run]; })]; }");
        assert!(msg && a && ok, "E nested message arg");

        // Paren-wrapping must not regress either spelling of the bridge.
        let (msg, a, _, ok) =
            msg_arg("void f(void) { [NPTask blockOn:async ^ void { [api run]; }]; }");
        assert!(msg && a && ok, "bare blockOn arg");
        let (msg, a, _, ok) =
            msg_arg("void f(void) { [NPTask blockOn:(async ^ void { [api run]; })]; }");
        assert!(msg && a && ok, "paren blockOn arg");
    }

    #[test]
    fn test_parse_empty() {
        let mut p = Parser::new("");
        let unit = p.parse_translation_unit();
        assert!(unit.is_some());
        assert_eq!(unit.unwrap().decls.len(), 0);
    }

    #[test]
    fn test_parse_integer_var() {
        let mut p = Parser::new("int x = 42;");
        let unit = p.parse_translation_unit().unwrap();
        assert_eq!(unit.decls.len(), 1);
        let decl = &unit.decls[0];
        assert_eq!(decl.kind, CstDeclKind::Variable);
        if let CstDeclData::Variable { ref var_type, .. } = decl.data {
            assert!(var_type.is_some());
        }
    }

    #[test]
    fn test_parse_function() {
        let mut p = Parser::new("int foo() { return 0; }");
        let unit = p.parse_translation_unit().unwrap();
        assert_eq!(
            unit.decls.len(),
            1,
            "expected 1 decl, got {}, err={}",
            unit.decls.len(),
            p.last_error()
        );
        let decl = &unit.decls[0];
        assert_eq!(decl.kind, CstDeclKind::Function);
    }

    #[test]
    fn test_parse_function_with_param() {
        let mut p = Parser::new("int foo(int val) { return val; }");
        let unit = p.parse_translation_unit().unwrap();
        assert_eq!(
            unit.decls.len(),
            1,
            "expected 1 decl, got {}, err={}",
            unit.decls.len(),
            p.last_error()
        );
        let decl = &unit.decls[0];
        assert_eq!(decl.kind, CstDeclKind::Function);
    }

    #[test]
    fn test_parse_failed() {
        let mut p = Parser::new("struct { int x; }");
        let unit = p.parse_translation_unit();
        assert!(unit.is_some() || p.has_error());
    }

    #[test]
    fn test_debug_tuzo_alloc() {
        let source = r#"id tuzo_alloc(struct NPClass *cls);"#;
        let mut p = Parser::new(source);
        let unit = p.parse_translation_unit().unwrap();
        println!("decls: {}", unit.decls.len());
        for d in &unit.decls {
            println!("kind: {:?}", d.kind);
            println!("name: {:?}", d.name);
            if let cst::CstDeclData::Function {
                ref return_type,
                ref params,
                ..
            } = d.data
            {
                println!("return_type: {:?}", return_type);
                if let Some(ref p) = params {
                    let mut q: Option<&Box<cst::CstParam>> = Some(p);
                    while let Some(param) = q {
                        println!("  param name: {:?}", param.name);
                        println!("  param type: {:?}", param.par_type);
                        if let Some(ref t) = param.par_type {
                            println!("    prim: {:?}", t.prim);
                            println!("    name: {:?}", t.name);
                            println!("    is_struct: {}", t.is_struct);
                            println!("    is_pointer: {}", t.is_pointer);
                        }
                        q = param.next.as_ref();
                    }
                }
            }
        }
        assert_eq!(unit.decls.len(), 1);
    }
}
