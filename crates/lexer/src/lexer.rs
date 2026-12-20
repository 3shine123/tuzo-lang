use crate::token::{KeywordKind, Token, TokenKind, INT_SUFFIX_L, INT_SUFFIX_LL, INT_SUFFIX_U};

// Clang SemaCodeComplete.cpp AddTypeSpecifierResults keeps __auto_type available across C dialects.
pub fn keyword_completions(prefix: &str, c23: bool) -> Vec<&'static str> {
    let mut words: Vec<&'static str> = KW_TABLE
        .iter()
        .map(|(word, _)| *word)
        .filter(|word| word.starts_with(prefix) && lookup_keyword(word, c23) != KeywordKind::None)
        .collect();
    words.extend(
        ["_Alignas", "_Static_assert", "__auto_type", "_Noreturn"]
            .into_iter()
            .filter(|word| word.starts_with(prefix)),
    );
    if c23 {
        words.extend(
            ["alignas", "alignof", "#embed", "#elifdef", "#elifndef", "static_assert", "thread_local"]
                .into_iter()
                .filter(|word| word.starts_with(prefix)),
        );
    }
    words.sort_unstable();
    words.dedup();
    words
}

const KW_TABLE: &[(&str, KeywordKind)] = &[
    ("@interface", KeywordKind::AtInterface),
    ("@implementation", KeywordKind::AtImplementation),
    ("@end", KeywordKind::AtEnd),
    ("@property", KeywordKind::AtProperty),
    ("@synthesize", KeywordKind::AtSynthesize),
    ("@dynamic", KeywordKind::AtDynamic),
    ("@selector", KeywordKind::AtSelector),
    ("@encode", KeywordKind::AtEncode),
    ("@protocol", KeywordKind::AtProtocol),
    ("@optional", KeywordKind::AtOptional),
    ("@required", KeywordKind::AtRequired),
    ("@class", KeywordKind::AtClass),
    ("@try", KeywordKind::AtTry),
    ("@defer", KeywordKind::AtDefer),
    ("@catch", KeywordKind::AtCatch),
    ("@finally", KeywordKind::AtFinally),
    ("@throw", KeywordKind::AtThrow),
    ("@throws", KeywordKind::AtThrows),
    ("@synchronized", KeywordKind::AtSynchronized),
    ("@autoreleasepool", KeywordKind::AtAutoreleasepool),
    ("@public", KeywordKind::AtPublic),
    ("@package", KeywordKind::AtPackage),
    ("@protected", KeywordKind::AtProtected),
    ("@private", KeywordKind::AtPrivate),
    ("@defs", KeywordKind::AtDefs),
    ("@namespace", KeywordKind::AtNamespace),
    ("@endns", KeywordKind::AtEndNs),
    ("@using", KeywordKind::AtUsing),
    ("@module", KeywordKind::AtModule),
    ("@import", KeywordKind::AtImport),
    ("@export", KeywordKind::AtExport),
    ("@noarc", KeywordKind::AtNoArc),
    ("readwrite", KeywordKind::AtReadwrite),
    ("readonly", KeywordKind::AtReadonly),
    ("weak", KeywordKind::AtWeak),
    ("strong", KeywordKind::AtStrong),
    ("assign", KeywordKind::AtAssign),
    ("retain", KeywordKind::AtRetain),
    ("copy", KeywordKind::AtCopy),
    ("nonatomic", KeywordKind::AtNonatomic),
    ("getter", KeywordKind::AtGetter),
    ("setter", KeywordKind::AtSetter),
    ("YES", KeywordKind::Yes),
    ("NO", KeywordKind::No),
    ("nil", KeywordKind::Nil),
    ("NULL", KeywordKind::Null),
    ("self", KeywordKind::Self_),
    ("super", KeywordKind::Super),
    ("_cmd", KeywordKind::Cmd),
    ("__block", KeywordKind::Block),
    ("__weak", KeywordKind::Weak),
    ("__strong", KeywordKind::Strong),
    ("__autoreleasing", KeywordKind::Autoreleasing),
    ("__unsafe_unretained", KeywordKind::UnsafeUnretained),
    ("instancetype", KeywordKind::Instancetype),
    ("id", KeywordKind::Id),
    ("Class", KeywordKind::Class),
    ("SEL", KeywordKind::Sel),
    ("BOOL", KeywordKind::Bool),
    ("tuzo_BOOL", KeywordKind::Bool),
    // C99 `_Bool` (§6.2.5) — the spelling codegen emits for `_Bool` return
    // types and `_Bool (*)(...)` function-pointer casts in vtables. Mapped to
    // the same kind as `BOOL`, so it shares TypePrim::Bool (which codegen
    // renders back as `_Bool`).
    ("_Bool", KeywordKind::Bool),
    ("IMP", KeywordKind::Imp),
    ("NPZone", KeywordKind::NpZone),
    ("return", KeywordKind::Return),
    ("if", KeywordKind::If),
    ("else", KeywordKind::Else),
    ("switch", KeywordKind::Switch),
    ("case", KeywordKind::Case),
    ("default", KeywordKind::Default),
    ("while", KeywordKind::While),
    ("do", KeywordKind::Do),
    ("for", KeywordKind::For),
    // `in` is deliberately NOT a keyword: ObjC/clang treat it as a contextual
    // keyword recognised only inside a for-in header (position-based), so C
    // identifiers named `in` remain usable in the supported identifier contexts.
    // The parser matches the token TEXT `in` at the for-header position instead.
    ("break", KeywordKind::Break),
    ("continue", KeywordKind::Continue),
    ("goto", KeywordKind::Goto),
    ("sizeof", KeywordKind::Sizeof),
    ("typeof", KeywordKind::Typeof),
    ("_Atomic", KeywordKind::Atomic),
    ("struct", KeywordKind::Struct),
    ("union", KeywordKind::Union),
    ("enum", KeywordKind::Enum),
    ("typedef", KeywordKind::Typedef),
    ("void", KeywordKind::Void),
    ("char", KeywordKind::Char),
    ("short", KeywordKind::Short),
    ("int", KeywordKind::Int),
    ("long", KeywordKind::Long),
    ("float", KeywordKind::Float),
    ("double", KeywordKind::Double),
    // C99 `_Complex` (§6.2.5p13) — a type qualifier-ish keyword that follows
    // `float`/`double` (`float _Complex x`). Kept as a keyword so
    // `is_declaration_start` treats `float _Complex x` as a declaration.
    ("_Complex", KeywordKind::Complex),
    ("signed", KeywordKind::Signed),
    ("unsigned", KeywordKind::Unsigned),
    ("const", KeywordKind::Const),
    ("volatile", KeywordKind::Volatile),
    ("static", KeywordKind::Static),
    ("extern", KeywordKind::Extern),
    ("auto", KeywordKind::Auto),
    ("register", KeywordKind::Register),
    ("inline", KeywordKind::Inline),
    ("restrict", KeywordKind::Restrict),
    ("#import", KeywordKind::Import),
    ("#include", KeywordKind::Include),
    ("#define", KeywordKind::Define),
    ("#ifdef", KeywordKind::Ifdef),
    ("#ifndef", KeywordKind::Ifndef),
    ("#endif", KeywordKind::Endif),
    ("#pragma", KeywordKind::Pragma),
    // `_Pragma` (ISO/IEC 9899:2011 §6.10.9, C99) is the operator spelling of a
    // pragma. It shares `#pragma`'s handling: the parser parks the whole source
    // line in a RawLine node and codegen re-emits it verbatim at the same
    // position, so the C compiler applies it exactly where it was written.
    ("_Pragma", KeywordKind::Pragma),
    ("#if", KeywordKind::If),
    ("#else", KeywordKind::Else),
    ("#elif", KeywordKind::Elif),
    ("#undef", KeywordKind::Undef),
    ("asm", KeywordKind::Asm),
    ("__asm", KeywordKind::Asm),
    ("__asm__", KeywordKind::Asm),
    ("__volatile", KeywordKind::Volatile),
    ("__volatile__", KeywordKind::Volatile),
    ("__typeof", KeywordKind::Typeof),
    ("__typeof__", KeywordKind::Typeof),
    ("__const", KeywordKind::Const),
    ("__const__", KeywordKind::Const),
    ("__inline", KeywordKind::Inline),
    ("__inline__", KeywordKind::Inline),
    ("__signed", KeywordKind::Signed),
    ("__signed__", KeywordKind::Signed),
    ("__restrict", KeywordKind::Restrict),
    ("__restrict__", KeywordKind::Restrict),
    ("__extension__", KeywordKind::Extension),
    ("__alignof", KeywordKind::Alignof),
    ("__alignof__", KeywordKind::Alignof),
    // C11 alignment specifier (§6.7.5) and its standard `_Alignof` spelling.
    // `_Alignof` shares the existing Alignof handling/codegen; `_Alignas` is
    // parsed as a declaration specifier and lowered onto the attribute
    // pipeline as `aligned(...)`.
    ("_Alignas", KeywordKind::Alignas),
    ("_Alignof", KeywordKind::Alignof),
    // C11 generic selection (§6.5.1). Parsed structurally and emitted
    // verbatim; the controlling expression's type is resolved by the C
    // compiler, not by tuzoc.
    ("_Generic", KeywordKind::Generic),
    // C23 `_BitInt` (ISO/IEC 9899:2024 6.7.3.1). Listed here but only
    // classified when the C23 dialect is on (the default; `-std=c17` turns it
    // off): in C17 `_BitInt` is a legal identifier, and reclassifying it
    // unconditionally would break the C-compatibility behavior.
    ("_BitInt", KeywordKind::BitInt),
    // C23 predefined constant `nullptr` (ISO/IEC 9899:2024 6.4.4.6). Same
    // dialect rule as `_BitInt`: under `-std=c17` it stays a legal identifier.
    ("nullptr", KeywordKind::Nullptr),
    // C23 `constexpr` (ISO/IEC 9899:2024 6.7.1). C23-only: in C17 the word
    // remains an ordinary identifier, exactly as with `_BitInt`.
    ("constexpr", KeywordKind::Constexpr),
    // C23 `typeof_unqual` (ISO/IEC 9899:2024 6.7.3.6) and its reserved
    // `__typeof_unqual` / `__typeof_unqual__` spellings. C23-only here: the
    // plain spelling is an ordinary identifier in C17 (clang keeps the
    // double-underscore forms as extensions, but they are reserved names).
    ("typeof_unqual", KeywordKind::TypeofUnqual),
    ("__typeof_unqual", KeywordKind::TypeofUnqual),
    ("__typeof_unqual__", KeywordKind::TypeofUnqual),
];

fn lookup_keyword(s: &str, c23: bool) -> KeywordKind {
    // C23 standardized the unprefixed `alignas` / `alignof` spellings
    // (ISO/IEC 9899:2024 6.7.5). In C17 they are ordinary identifiers (the
    // macros live in stdalign.h), so they are classified only in the C23
    // dialect — same rule as `_BitInt` / `nullptr` / `constexpr`.
    if c23 {
        match s {
            "alignas" => return KeywordKind::Alignas,
            "alignof" => return KeywordKind::Alignof,
            _ => {}
        }
    }
    for (kstr, kw) in KW_TABLE {
        if *kstr == s {
            if !c23
                && matches!(
                    *kw,
                    KeywordKind::BitInt
                        | KeywordKind::Nullptr
                        | KeywordKind::Constexpr
                        | KeywordKind::TypeofUnqual
                )
            {
                return KeywordKind::None;
            }
            return *kw;
        }
    }
    KeywordKind::None
}

pub struct Lexer<'a> {
    source: &'a str,
    pos: usize,
    line: usize,
    column: usize,
    /// C23 dialect: C23-only keywords (`_BitInt`) are recognised. The lexer
    /// starts at `false` (dialect-neutral); the driver turns it on unless
    /// `-std=c17` is given.
    pub c23: bool,
    pub range_bounds: bool,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self::with_dialect(source, false)
    }

    pub fn with_dialect(source: &'a str, c23: bool) -> Self {
        Lexer {
            source,
            pos: 0,
            line: 1,
            column: 1,
            c23,
            range_bounds: false,
        }
    }

    // Snapshot the full lexer position so a parser can try a speculative parse
    // and then rewind (e.g. when `<` might be a generic arg opener or a comparison).
    pub fn save_pos(&self) -> (usize, usize, usize) {
        (self.pos, self.line, self.column)
    }
    pub fn restore_pos(&mut self, saved: (usize, usize, usize)) {
        self.pos = saved.0;
        self.line = saved.1;
        self.column = saved.2;
    }

    fn peek(&self) -> Option<u8> {
        self.source.as_bytes().get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<u8> {
        self.source.as_bytes().get(self.pos + 1).copied()
    }

    fn advance(&mut self) -> Option<u8> {
        let c = self.source.as_bytes().get(self.pos).copied()?;
        self.pos += 1;
        if c == b'\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn skip_line_comment(&mut self) {
        while self.pos < self.source.len() && self.source.as_bytes()[self.pos] != b'\n' {
            self.advance();
        }
    }

    fn skip_block_comment(&mut self) {
        while self.pos + 1 < self.source.len() {
            if self.source.as_bytes()[self.pos] == b'*'
                && self.source.as_bytes()[self.pos + 1] == b'/'
            {
                self.advance();
                self.advance();
                return;
            }
            self.advance();
        }
    }

    fn skip_whitespace(&mut self) {
        loop {
            let c = match self.peek() {
                Some(c) => c,
                None => break,
            };
            match c {
                b' ' | b'\t' | b'\n' | b'\r' => {
                    self.advance();
                }
                b'/' => match self.peek_next() {
                    Some(b'/') => {
                        self.advance();
                        self.advance();
                        self.skip_line_comment();
                    }
                    Some(b'*') => {
                        self.advance();
                        self.advance();
                        self.skip_block_comment();
                    }
                    _ => break,
                },
                _ => break,
            }
        }
    }

    fn make_token(
        &self,
        kind: TokenKind,
        start: usize,
        length: usize,
        keyword: KeywordKind,
    ) -> Token {
        Token {
            kind,
            keyword,
            start,
            length,
            line: self.line,
            column: self.column.saturating_sub(length),
            char_val: 0,
            end_line: self.line,
            end_col: self.column,
            int_suffix: 0,
        }
    }

    fn make_integer_token(&self, start: usize, suffix_len: usize, suffix_bits: u8) -> Token {
        // Clang Lexer.cpp, LexNumericConstant: the source range includes the suffix.
        let mut token = self.make_token(TokenKind::Integer, start, self.pos - start, KeywordKind::None);
        token.length -= suffix_len;
        token.int_suffix = suffix_bits;
        token
    }

    fn make_eof(&self) -> Token {
        Token {
            kind: TokenKind::Eof,
            keyword: KeywordKind::None,
            start: self.pos,
            length: 0,
            line: self.line,
            column: self.column,
            char_val: 0,
            end_line: self.line,
            end_col: self.column,
            int_suffix: 0,
        }
    }

    /// The body of a `"…"` literal (the quotes are not part of the token).
    ///
    /// A raw newline ends it, the way it does in C. Without that, an unclosed
    /// quote swallowed everything up to the next `"` *anywhere in the buffer* —
    /// through the thousands of lines an inlined `#import` contributes — so the
    /// one diagnostic it produced pointed at the end of the file and every error
    /// after the literal was lost with it. The token still stops at the newline,
    /// so what follows parses normally; the missing quote is reported by the
    /// parser, which is where diagnostics live.
    fn read_string(&mut self, start: usize, line: usize, col: usize) -> Token {
        while self.pos < self.source.len() {
            let c = self.source.as_bytes()[self.pos];
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                self.advance(); // the escaped character, newline included
            } else if c == b'\n' {
                break; // unclosed: the literal ends here
            }
            self.advance();
        }
        let end = self.pos;
        if self.pos < self.source.len() && self.source.as_bytes()[self.pos] == b'"' {
            self.advance();
        }
        Token {
            kind: TokenKind::String,
            keyword: KeywordKind::None,
            start,
            length: end - start,
            line,
            column: col,
            char_val: 0,
            end_line: self.line,
            end_col: self.column,
            int_suffix: 0,
        }
    }

    fn read_at_string(&mut self, start: usize, line: usize, col: usize) -> Token {
        let token = self.read_string(start, line, col);
        Token {
            kind: TokenKind::AtString,
            ..token
        }
    }

    /// The body of a character constant; the opening `'` is already consumed
    /// and `start` points at the literal's first byte (`u` for `u8'c'`).
    ///
    /// A C23 UTF-8 constant holds exactly one c-char (6.4.4.4), so anything
    /// else becomes an invalid-constant token: the value of a packed
    /// multi-character constant would silently change the program's type and
    /// value. Plain `'ntlm'` keeps its packed-value behavior.
    fn scan_char_literal(&mut self, start: usize, line: usize, col: usize, utf8: bool) -> Token {
        let mut val = 0i64;
        let mut count = 0;
        while self.pos < self.source.len() {
            let next = self.peek();
            if next == Some(b'\'') {
                self.advance();
                break;
            }
            // Unterminated literal: stop at the end of the line like
            // read_string does, rather than eating the rest of the file.
            if next == Some(b'\n') {
                break;
            }
            let ch = self.read_char_value();
            val = if count == 0 {
                ch
            } else {
                (val << 8) | (ch & 0xff)
            };
            count += 1;
        }
        let kind = if utf8 && count != 1 {
            TokenKind::InvalidCharConstant
        } else {
            TokenKind::Char
        };
        Token {
            kind,
            keyword: KeywordKind::None,
            start,
            length: self.pos - start,
            line,
            column: col,
            char_val: val,
            end_line: self.line,
            end_col: self.column,
            int_suffix: 0,
        }
    }

    /// Consume the rest of a malformed literal so the invalid token covers the
    /// whole spelling and the next token starts where the literal really ends.
    /// The shape is C's preprocessing number (6.4.4): alphanumerics, `_`, `'`,
    /// `.`, and a sign right after an exponent marker.
    fn consume_pp_number_tail(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'\'' || c == b'.' => {
                    self.advance();
                }
                Some(b'+') | Some(b'-')
                    if self
                        .source
                        .as_bytes()
                        .get(self.pos.wrapping_sub(1))
                        .map_or(false, |p| matches!(*p | 32, b'e' | b'p')) =>
                {
                    self.advance();
                }
                _ => break,
            }
        }
    }

    /// The literal's digits with C23 `'` separators removed, ready for a radix
    /// parse.
    fn without_separators(text: &str) -> String {
        text.chars().filter(|c| *c != '\'').collect()
    }

    /// C's octal spelling (`0` followed by digits) allows only 0-7. `08` used
    /// to parse as decimal 8 through the old value fallback.
    fn octal_spelling_is_valid(text: &str) -> bool {
        let clean = Self::without_separators(text);
        let mut chars = clean.chars();
        match chars.next() {
            Some('0') => chars.all(|c| ('0'..='7').contains(&c)),
            _ => true,
        }
    }

    /// Consume the `u`/`U`/`l`/`L` run after a number and return (byte count,
    /// [`Token`] suffix bits). Shared by every integer spelling so hex, binary
    /// and decimal keep identical suffix handling.
    fn scan_int_suffix(&mut self) -> (usize, u8) {
        let mut count = 0;
        let mut bits: u8 = 0;
        while let Some(n) = self.peek() {
            match n {
                b'u' | b'U' => {
                    self.advance();
                    count += 1;
                    bits |= INT_SUFFIX_U;
                }
                b'l' | b'L' => {
                    self.advance();
                    count += 1;
                    if bits & (INT_SUFFIX_L | INT_SUFFIX_LL) != 0 {
                        bits |= INT_SUFFIX_LL;
                    } else {
                        bits |= INT_SUFFIX_L;
                    }
                }
                _ => break,
            }
        }
        (count, bits)
    }

    /// A digit separator is legal only between two digits of the same digit
    /// sequence: `1'000` yes, `1'`, `1''0`, `1.'5`, `0x'F` no. `in_digit` is
    /// the digit predicate of the sequence being scanned (decimal, hex or
    /// binary).
    fn separator_is_legal(&self, in_digit: fn(u8) -> bool) -> bool {
        let prev_is_digit = self
            .source
            .as_bytes()
            .get(self.pos.wrapping_sub(1))
            .map_or(false, |c| in_digit(*c));
        let next_is_digit = self
            .source
            .as_bytes()
            .get(self.pos + 1)
            .map_or(false, |c| in_digit(*c));
        prev_is_digit && next_is_digit
    }

    fn scan_digit_sequence(&mut self, is_digit: fn(u8) -> bool) -> Option<bool> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_digit(c) || (c == b'\'' && self.c23 && self.separator_is_legal(is_digit)) {
                self.advance();
            } else if c == b'\'' && self.c23 {
                return None;
            } else {
                break;
            }
        }
        Some(self.pos != start)
    }

    // clang/lib/Lex/LiteralSupport.cpp, ParseNumberStartingWithZero: a hex point requires a p/P exponent.
    fn scan_hex_number(&mut self, start: usize) -> Option<Token> {
        let mut has_digits = self.scan_digit_sequence(|c| c.is_ascii_hexdigit())?;
        let has_point =
            self.peek() == Some(b'.') && !(self.range_bounds && self.peek_next() == Some(b'.'));
        if has_point {
            self.advance();
            has_digits |= self.scan_digit_sequence(|c| c.is_ascii_hexdigit())?;
        }
        if !has_digits {
            return None;
        }
        if !has_point && !matches!(self.peek(), Some(b'p' | b'P')) {
            let (suffix, bits) = self.scan_int_suffix();
            return Some(self.make_integer_token(start, suffix, bits));
        }
        if !matches!(self.peek(), Some(b'p' | b'P')) {
            return None;
        }
        self.advance();
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.advance();
        }
        if !self.scan_digit_sequence(|c| c.is_ascii_digit())? {
            return None;
        }
        self.scan_float_suffix();
        if self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'\''))
            || (self.peek() == Some(b'.') && !(self.range_bounds && self.peek_next() == Some(b'.')))
        {
            return None;
        }
        Some(self.make_token(TokenKind::Float, start, self.pos - start, KeywordKind::None))
    }

    // clang/lib/Lex/LiteralSupport.cpp, NumericLiteralParser: the precision
    // and GNU imaginary suffixes may appear in either order.
    fn scan_float_suffix(&mut self) {
        let precision_first = matches!(self.peek(), Some(b'f' | b'F' | b'l' | b'L'));
        if precision_first {
            self.advance();
        }
        if matches!(self.peek(), Some(b'i' | b'I' | b'j' | b'J')) {
            self.advance();
            if !precision_first && matches!(self.peek(), Some(b'f' | b'F' | b'l' | b'L')) {
                self.advance();
            }
        }
    }

    /// One character (or escape sequence) of a character constant, decoded to
    /// its value. Shared by single-character literals and ObjC's `@'c'`; the
    /// multi-character path in `next_token` builds its packed value from these.
    fn read_char_value(&mut self) -> i64 {
        let val = match self.advance() {
            Some(v) => v,
            None => return 0,
        };
        if val != b'\\' {
            return val as i64;
        }
        match self.advance() {
            Some(b'n') => b'\n' as i64,
            Some(b't') => b'\t' as i64,
            Some(b'r') => b'\r' as i64,
            // C octal escape: `\` + 1..3 octal digits (`\101` = 'A',
            // `\0` = NUL). The old table carried only a literal `\0` arm, so
            // every other octal escape fell through with the backslash
            // unconsumed and the literal failed to lex at all (`'\101'` was a
            // parse error while `'\x41'` worked).
            Some(d) if (b'0'..=b'7').contains(&d) => {
                let mut oct = (d - b'0') as u32;
                for _ in 0..2 {
                    match self.peek() {
                        Some(e) if (b'0'..=b'7').contains(&e) => {
                            oct = oct * 8 + (e - b'0') as u32;
                            self.advance();
                        }
                        _ => break,
                    }
                }
                oct as i64
            }
            Some(b'b') => 8,
            Some(b'f') => 12,
            Some(b'v') => 11,
            Some(b'\\') => b'\\' as i64,
            Some(b'\'') => b'\'' as i64,
            Some(b'"') => b'"' as i64,
            Some(b'x') | Some(b'X') => {
                let mut hex_val = 0i64;
                for _ in 0..2 {
                    match self.peek() {
                        Some(d) if d.is_ascii_hexdigit() => {
                            hex_val = hex_val * 16 + (d as char).to_digit(16).unwrap() as i64;
                            self.advance();
                        }
                        _ => break,
                    }
                }
                hex_val
            }
            Some(other) => other as i64,
            None => 0,
        }
    }

    pub fn next_token(&mut self) -> Token {
        self.skip_whitespace();

        let line = self.line;
        let col = self.column;
        let start = self.pos;

        let c = match self.peek() {
            Some(c) => c,
            None => return self.make_eof(),
        };

        // Identifier or keyword
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            // C23 UTF-8 character constant `u8'c'` (6.4.4.4): the prefix and
            // the quotes form ONE token, whose type is `unsigned char`
            // (`char8_t`). Only the C23 dialect gives `u8` this meaning; in
            // C17 `u8` stays an identifier and the old parse error stands.
            if self.c23
                && c == b'u'
                && self.peek_next() == Some(b'8')
                && self.source.as_bytes().get(self.pos + 2) == Some(&b'\'')
            {
                self.advance(); // u
                self.advance(); // 8
                self.advance(); // '
                return self.scan_char_literal(start, line, col, true);
            }
            while self.pos < self.source.len() {
                let nc = self.source.as_bytes()[self.pos];
                // `$` is accepted mid-identifier (GNU C extension, and the
                // compiler's own symbol convention — TUZO_CLASS_$_X /
                // TUZO_VTABLE_$_X): generated C must re-parse cleanly.
                if nc.is_ascii_alphanumeric() || nc == b'_' || nc == b'$' {
                    self.advance();
                } else {
                    break;
                }
            }
            let token_text = &self.source[start..self.pos];
            let kw = lookup_keyword(token_text, self.c23);
            let kind = if kw != KeywordKind::None {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            return self.make_token(kind, start, self.pos - start, kw);
        }

        // @-prefixed keywords / literals
        if c == b'@' {
            self.advance();
            match self.peek() {
                Some(b'"') => {
                    self.advance();
                    // `start` is the `@`; the body starts one byte past the
                    // quote. The position is the `@`'s, not the quote's: a
                    // node's span begins where its source begins, and anything
                    // anchored to it — an inlay hint, a diagnostic — would
                    // otherwise land inside the literal, right after the `@`.
                    return self.read_at_string(start + 2, line, col);
                }
                Some(b'[') => {
                    self.advance(); // consume [
                    return Token {
                        kind: TokenKind::AtArray,
                        keyword: KeywordKind::None,
                        start,
                        length: 2,
                        line,
                        column: col,
                        char_val: 0,
                        end_line: self.line,
                        end_col: self.column,
                        int_suffix: 0,
                    };
                }
                Some(b'{') => {
                    self.advance(); // consume {
                    return Token {
                        kind: TokenKind::AtDict,
                        keyword: KeywordKind::None,
                        start,
                        length: 2,
                        line,
                        column: col,
                        char_val: 0,
                        end_line: self.line,
                        end_col: self.column,
                        int_suffix: 0,
                    };
                }
                Some(b'(') => {
                    self.advance(); // consume (
                    return Token {
                        kind: TokenKind::AtLParen,
                        keyword: KeywordKind::None,
                        start,
                        length: 2,
                        line,
                        column: col,
                        char_val: 0,
                        end_line: self.line,
                        end_col: self.column,
                        int_suffix: 0,
                    };
                }
                Some(b'\'') => {
                    // `@'c'` — boxed character literal (NPNumber char).
                    self.advance(); // consume opening '
                    let val = self.read_char_value();
                    if self.peek() == Some(b'\'') {
                        self.advance();
                    }
                    return Token {
                        kind: TokenKind::AtChar,
                        keyword: KeywordKind::None,
                        start,
                        length: self.pos - start,
                        line,
                        column: col,
                        char_val: val,
                        end_line: self.line,
                        end_col: self.column,
                        int_suffix: 0,
                    };
                }
                Some(nc) if nc.is_ascii_alphabetic() || nc == b'_' => {
                    while self.pos < self.source.len() {
                        let ncc = self.source.as_bytes()[self.pos];
                        if ncc.is_ascii_alphanumeric() || ncc == b'_' {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    let token_text = &self.source[start..self.pos];
                    let kw = lookup_keyword(token_text, self.c23);
                    if kw == KeywordKind::None {
                        // `@YES` / `@NO` / `@true` / `@false` — boxed BOOL
                        // literal. Any other `@Ident` stays a loud Error token
                        // rather than silently degrading.
                        let bool_val = match token_text {
                            "@YES" | "@true" => Some(1u8),
                            "@NO" | "@false" => Some(0u8),
                            _ => None,
                        };
                        if let Some(v) = bool_val {
                            return Token {
                                kind: TokenKind::AtBool,
                                keyword: KeywordKind::None,
                                start,
                                length: self.pos - start,
                                line,
                                column: col,
                                char_val: v as i64,
                                end_line: self.line,
                                end_col: self.column,
                                int_suffix: 0,
                            };
                        }
                        return self.make_token(
                            TokenKind::Error,
                            start,
                            self.pos - start,
                            KeywordKind::None,
                        );
                    }
                    return self.make_token(TokenKind::Keyword, start, self.pos - start, kw);
                }
                Some(nc) if nc.is_ascii_digit() => {
                    // `@123` / `@1.5` — NPNumber boxing literal. The `@` has
                    // already been consumed; scan the numeric text.
                    while self.pos < self.source.len()
                        && self.source.as_bytes()[self.pos].is_ascii_digit()
                    {
                        self.advance();
                    }
                    // Fractional part: only consume `.` when followed by a digit,
                    // so `@1.foo` never swallows the dot.
                    if self.source.as_bytes().get(self.pos) == Some(&b'.')
                        && self
                            .source
                            .as_bytes()
                            .get(self.pos + 1)
                            .map_or(false, |b| b.is_ascii_digit())
                    {
                        self.advance(); // '.'
                        while self.pos < self.source.len()
                            && self.source.as_bytes()[self.pos].is_ascii_digit()
                        {
                            self.advance();
                        }
                    }
                    // Exponent: e/E [sign] digits.
                    if matches!(
                        self.source.as_bytes().get(self.pos),
                        Some(b'e') | Some(b'E')
                    ) {
                        let save = self.pos;
                        self.advance();
                        if matches!(
                            self.source.as_bytes().get(self.pos),
                            Some(b'+') | Some(b'-')
                        ) {
                            self.advance();
                        }
                        if self
                            .source
                            .as_bytes()
                            .get(self.pos)
                            .map_or(false, |b| b.is_ascii_digit())
                        {
                            while self.pos < self.source.len()
                                && self.source.as_bytes()[self.pos].is_ascii_digit()
                            {
                                self.advance();
                            }
                        } else {
                            self.pos = save; // not actually an exponent
                        }
                    }
                    // Integer suffix (u/U/l/L, `@7L`): consumed and recorded in
                    // int_suffix, stripped from the token text — same rule as
                    // bare integer literals, so the boxed literal keeps its
                    // width instead of degrading to `int`.
                    let mut suf = 0;
                    let mut suf_bits: u8 = 0;
                    while let Some(n) = self.peek() {
                        match n {
                            b'u' | b'U' => {
                                self.advance();
                                suf += 1;
                                suf_bits |= INT_SUFFIX_U;
                            }
                            b'l' | b'L' => {
                                self.advance();
                                suf += 1;
                                if suf_bits & (INT_SUFFIX_L | INT_SUFFIX_LL) != 0 {
                                    suf_bits |= INT_SUFFIX_LL;
                                } else {
                                    suf_bits |= INT_SUFFIX_L;
                                }
                            }
                            _ => break,
                        }
                    }
                    return Token {
                        kind: TokenKind::AtNumber,
                        keyword: KeywordKind::None,
                        start: start + 1, // exclude the leading '@'
                        length: self.pos - (start + 1) - suf,
                        line,
                        column: col,
                        char_val: 0,
                        end_line: self.line,
                        end_col: self.column,
                        int_suffix: suf_bits,
                    };
                }
                _ => {
                    return self.make_token(TokenKind::Error, start, 1, KeywordKind::None);
                }
            }
        }

        // #-prefixed directives
        if c == b'#' {
            self.advance();
            while self.pos < self.source.len() {
                let nc = self.source.as_bytes()[self.pos];
                if nc.is_ascii_alphabetic() || nc == b'_' {
                    self.advance();
                } else {
                    break;
                }
            }
            let token_text = &self.source[start..self.pos];
            let kw = lookup_keyword(token_text, self.c23);
            let kind = if kw != KeywordKind::None {
                TokenKind::Keyword
            } else {
                TokenKind::PpHash
            };
            return self.make_token(kind, start, self.pos - start, kw);
        }

        // String literal
        if c == b'"' {
            self.advance();
            return self.read_string(start + 1, line, col);
        }

        // Char literal — a single character or a multi-character constant such
        // as Apple's FourCC literals (`'ntlm'`). C types both as `int`; a
        // multi-character constant packs its bytes big-endian
        // (`'ntlm'` == 0x6e746c6d, same as clang).
        if c == b'\'' {
            self.advance();
            return self.scan_char_literal(start, line, col, false);
        }

        // Number
        if c.is_ascii_digit()
            || (c == b'.' && self.peek_next().map_or(false, |d| d.is_ascii_digit()))
        {
            // C23 binary constants (6.4.4.1): `0b1010`, `0B11`, `'` digit
            // separators and the usual uUlL suffixes. With `c23` off the old
            // lexing stays (`0` then an identifier), so `-std=c17` behavior
            // does not change.
            if self.c23 && c == b'0' && matches!(self.peek_next(), Some(b'b') | Some(b'B')) {
                self.advance();
                self.advance();
                let mut digits_ok = false;
                let mut bad = false;
                loop {
                    match self.peek() {
                        Some(b'0') | Some(b'1') => {
                            digits_ok = true;
                            self.advance();
                        }
                        Some(b'\'') if self.c23 => {
                            if self.separator_is_legal(|d| d == b'0' || d == b'1') {
                                self.advance();
                            } else {
                                bad = true;
                                break;
                            }
                        }
                        Some(n) if n.is_ascii_digit() => {
                            // `0b102`: a digit outside the base.
                            bad = true;
                            break;
                        }
                        _ => break,
                    }
                }
                if !digits_ok || bad {
                    self.consume_pp_number_tail();
                    return self.make_token(
                        TokenKind::InvalidNumber,
                        start,
                        self.pos - start,
                        KeywordKind::None,
                    );
                }
                let (suf, suf_bits) = self.scan_int_suffix();
                return self.make_integer_token(start, suf, suf_bits);
            }

            // Detect 0x / 0X prefix
            if c == b'0' && self.peek_next().map_or(false, |n| n == b'x' || n == b'X') {
                self.advance();
                self.advance();
                if let Some(token) = self.scan_hex_number(start) {
                    return token;
                }
                self.consume_pp_number_tail();
                return self.make_token(
                    TokenKind::InvalidNumber,
                    start,
                    self.pos - start,
                    KeywordKind::None,
                );
            }

            let mut is_float = c == b'.';

            if c == b'.' {
                self.advance();
            }

            let mut bad_separator = false;
            let mut suf = 0;
            let mut suf_bits: u8 = 0;
            let mut int_suffix = false;
            loop {
                match self.peek() {
                    Some(n) if n.is_ascii_digit() => {
                        self.advance();
                    }
                    Some(b'\'') if self.c23 => {
                        if self.separator_is_legal(|d| d.is_ascii_digit()) {
                            self.advance();
                        } else {
                            bad_separator = true;
                            break;
                        }
                    }
                    Some(b'.') if self.range_bounds && self.peek_next() == Some(b'.') => break,
                    Some(b'.') if !is_float => {
                        is_float = true;
                        self.advance();
                    }
                    Some(b'e') | Some(b'E') => {
                        is_float = true;
                        self.advance();
                        if self.peek() == Some(b'+') || self.peek() == Some(b'-') {
                            self.advance();
                        }
                    }
                    Some(b'l' | b'L') if is_float => {
                        let suffix_start = self.pos;
                        self.scan_float_suffix();
                        // Preserve the existing real-literal spelling, but keep
                        // the precision suffix when an imaginary marker follows.
                        let end = if self.pos == suffix_start + 1 {
                            suffix_start
                        } else {
                            self.pos
                        };
                        return self.make_token(
                            TokenKind::Float,
                            start,
                            end - start,
                            KeywordKind::None,
                        );
                    }
                    Some(b'u') | Some(b'U') | Some(b'l') | Some(b'L') => {
                        (suf, suf_bits) = self.scan_int_suffix();
                        int_suffix = true;
                        break;
                    }
                    Some(b'f') | Some(b'F') => {
                        // Float suffix: the token kind is already known.
                        self.scan_float_suffix();
                        let end = self.pos;
                        return self.make_token(
                            TokenKind::Float,
                            start,
                            end - start,
                            KeywordKind::None,
                        );
                    }
                    Some(b'i') | Some(b'I') | Some(b'j') | Some(b'J') => {
                        // The parser preserves the GNU imaginary suffix.
                        self.scan_float_suffix();
                        let end = self.pos;
                        return self.make_token(
                            TokenKind::Float,
                            start,
                            end - start,
                            KeywordKind::None,
                        );
                    }
                    _ => break,
                }
            }
            if bad_separator {
                self.consume_pp_number_tail();
                return self.make_token(
                    TokenKind::InvalidNumber,
                    start,
                    self.pos - start,
                    KeywordKind::None,
                );
            }
            let digits_end = self.pos - suf;
            if !is_float && !Self::octal_spelling_is_valid(&self.source[start..digits_end]) {
                self.consume_pp_number_tail();
                return self.make_token(
                    TokenKind::InvalidNumber,
                    start,
                    self.pos - start,
                    KeywordKind::None,
                );
            }
            if int_suffix {
                return self.make_integer_token(start, suf, suf_bits);
            }
            let kind = if is_float {
                TokenKind::Float
            } else {
                TokenKind::Integer
            };
            let end = self.pos;
            return self.make_token(kind, start, end - start, KeywordKind::None);
        }

        // Operators and punctuation
        let kind = match c {
            b'+' => {
                if self.peek_next() == Some(b'+') {
                    self.advance();
                    self.advance();
                    TokenKind::Incr
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::PlusAssign
                } else {
                    self.advance();
                    TokenKind::Plus
                }
            }
            b'-' => {
                if self.peek_next() == Some(b'-') {
                    self.advance();
                    self.advance();
                    TokenKind::Decr
                } else if self.peek_next() == Some(b'>') {
                    self.advance();
                    self.advance();
                    if self.peek() == Some(b'*') {
                        self.advance();
                        TokenKind::ArrowStar
                    } else {
                        TokenKind::Arrow
                    }
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::MinusAssign
                } else {
                    self.advance();
                    TokenKind::Minus
                }
            }
            b'*' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::StarAssign
                } else {
                    self.advance();
                    TokenKind::Star
                }
            }
            b'/' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::SlashAssign
                } else {
                    self.advance();
                    TokenKind::Slash
                }
            }
            b'%' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::PercentAssign
                } else {
                    self.advance();
                    TokenKind::Percent
                }
            }
            b'&' => {
                if self.peek_next() == Some(b'&') {
                    self.advance();
                    self.advance();
                    TokenKind::LogicalAnd
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::AndAssign
                } else {
                    self.advance();
                    TokenKind::Ampersand
                }
            }
            b'|' => {
                if self.peek_next() == Some(b'|') {
                    self.advance();
                    self.advance();
                    TokenKind::LogicalOr
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::OrAssign
                } else {
                    self.advance();
                    TokenKind::Pipe
                }
            }
            b'^' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::XorAssign
                } else {
                    self.advance();
                    TokenKind::Caret
                }
            }
            b'~' => {
                self.advance();
                TokenKind::Tilde
            }
            b'!' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::Neq
                } else {
                    self.advance();
                    TokenKind::Exclam
                }
            }
            b'<' => {
                if self.peek_next() == Some(b'<') {
                    self.advance();
                    self.advance();
                    if self.peek() == Some(b'=') {
                        self.advance();
                        TokenKind::LShiftAssign
                    } else {
                        TokenKind::LShift
                    }
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::Leq
                } else {
                    self.advance();
                    TokenKind::Less
                }
            }
            b'>' => {
                if self.peek_next() == Some(b'>') {
                    self.advance();
                    self.advance();
                    if self.peek() == Some(b'=') {
                        self.advance();
                        TokenKind::RShiftAssign
                    } else {
                        TokenKind::RShift
                    }
                } else if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::Geq
                } else {
                    self.advance();
                    TokenKind::Greater
                }
            }
            b'=' => {
                if self.peek_next() == Some(b'=') {
                    self.advance();
                    self.advance();
                    TokenKind::Eq
                } else {
                    self.advance();
                    TokenKind::Assign
                }
            }
            b',' => {
                self.advance();
                TokenKind::Comma
            }
            b'.' => {
                if self.peek_next() == Some(b'.') {
                    self.advance();
                    self.advance();
                    match self.peek() {
                        Some(b'.') => {
                            self.advance();
                            TokenKind::Ellipsis
                        }
                        Some(b'<') if self.range_bounds => {
                            self.advance();
                            TokenKind::HalfOpenRange
                        }
                        _ => TokenKind::Error,
                    }
                } else if self.peek_next().map_or(false, |d| d.is_ascii_digit()) {
                    self.advance();
                    while self.peek().map_or(false, |d| d.is_ascii_digit()) {
                        self.advance();
                    }
                    self.scan_float_suffix();
                    return self.make_token(
                        TokenKind::Float,
                        start,
                        self.pos - start,
                        KeywordKind::None,
                    );
                } else {
                    self.advance();
                    TokenKind::Dot
                }
            }
            b';' => {
                self.advance();
                TokenKind::Semicolon
            }
            b':' => {
                if self.peek_next() == Some(b':') {
                    self.advance();
                    self.advance();
                    TokenKind::ColonColon
                } else {
                    self.advance();
                    TokenKind::Colon
                }
            }
            b'?' => {
                self.advance();
                TokenKind::Question
            }
            b'[' => {
                self.advance();
                TokenKind::LBracket
            }
            b']' => {
                self.advance();
                TokenKind::RBracket
            }
            b'{' => {
                self.advance();
                TokenKind::LBrace
            }
            b'}' => {
                self.advance();
                TokenKind::RBrace
            }
            b'(' => {
                self.advance();
                TokenKind::LParen
            }
            b')' => {
                self.advance();
                TokenKind::RParen
            }
            _ => {
                self.advance();
                TokenKind::Error
            }
        };

        self.make_token(kind, start, self.pos - start, KeywordKind::None)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn completion_candidates_cover_supported_c_spellings() {
        for c23 in [false, true] {
            let words = super::keyword_completions("", c23);
            for spelling in ["_Alignas", "_Static_assert", "__auto_type", "_Noreturn"] {
                assert!(words.contains(&spelling), "missing completion for {spelling} (c23={c23})");
            }
            assert_eq!(words.contains(&"static_assert"), c23);
            assert_eq!(words.contains(&"thread_local"), c23);
        }
    }
    use super::*;

    #[test]
    fn test_empty() {
        let mut l = Lexer::new("");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Eof);
    }

    #[test]
    fn test_identifiers() {
        let mut l = Lexer::new("foo bar _baz");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Identifier);
        assert_eq!(t.text("foo bar _baz"), "foo");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Identifier);
        assert_eq!(t.text("foo bar _baz"), "bar");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Identifier);
        assert_eq!(t.text("foo bar _baz"), "_baz");
    }

    #[test]
    fn test_keywords() {
        let mut l = Lexer::new("return int if @interface void");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::Return);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::Int);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::If);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::AtInterface);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::Void);
    }

    #[test]
    fn test_integers() {
        let mut l = Lexer::new("42 0x1A 0XFF");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Integer);
        assert_eq!(t.text("42 0x1A 0XFF"), "42");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Integer);
        assert_eq!(t.text("42 0x1A 0XFF"), "0x1A");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Integer);
        assert_eq!(t.text("42 0x1A 0XFF"), "0XFF");
    }

    #[test]
    fn integer_source_ranges_include_suffixes() {
        for (literal, digits) in [("42UL", "42"), ("0x2ALL", "0x2A"), ("0b101U", "0b101")] {
            let source = format!("  {literal};");
            let mut lexer = Lexer::with_dialect(&source, true);
            let token = lexer.next_token();
            assert_eq!(token.kind, TokenKind::Integer);
            assert_eq!(token.text(&source), digits);
            assert_eq!((token.column, token.end_col), (3, 3 + literal.len()));
            assert_eq!(lexer.next_token().column, token.end_col);
        }
    }

    #[test]
    fn test_floats() {
        let mut l = Lexer::new("3.14 .5 1e10 2.5e-3");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Float);
        assert_eq!(t.text("3.14 .5 1e10 2.5e-3"), "3.14");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Float);
        assert_eq!(t.text("3.14 .5 1e10 2.5e-3"), ".5");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Float);
        assert_eq!(t.text("3.14 .5 1e10 2.5e-3"), "1e10");
    }

    #[test]
    fn test_float_long_double_suffix() {
        let source = "1.5L 3.5l 1e3L .5L 2.0E+2l";
        let expected = [
            ("1.5", 1.5),
            ("3.5", 3.5),
            ("1e3", 1000.0),
            (".5", 0.5),
            ("2.0E+2", 200.0),
        ];
        let mut lexer = Lexer::new(source);
        for (text, value) in expected {
            let token = lexer.next_token();
            assert_eq!(token.kind, TokenKind::Float, "{text}");
            assert_eq!(token.text(source), text);
            assert_eq!(token.text(source).parse::<f64>().unwrap(), value);
        }

        let source = "123L 123l";
        let mut lexer = Lexer::new(source);
        for _ in 0..2 {
            let token = lexer.next_token();
            assert_eq!(token.kind, TokenKind::Integer);
            assert_eq!(token.text(source), "123");
            assert_ne!(token.int_suffix & INT_SUFFIX_L, 0);
            assert_eq!(token.int_suffix & INT_SUFFIX_LL, 0);
        }
    }

    #[test]
    fn test_strings() {
        let mut l = Lexer::new(r#""hello" "world""#);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::String);
        assert_eq!(t.text(r#""hello" "world""#), "hello");

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::String);
        assert_eq!(t.text(r#""hello" "world""#), "world");
    }

    #[test]
    fn test_at_string() {
        let mut l = Lexer::new(r#"@"test""#);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtString);
        assert_eq!(t.text(r#"@"test""#), "test");
        assert_eq!(t.line, 1);
        // The literal is one thing that starts at the `@`; the body is the text
        // after the quote, but the position belongs to the `@`.
        assert_eq!(t.column, 1);
    }

    /// A `"…"` left open at the end of a line stops there: scanning on for a
    /// quote would swallow every line that follows into one token (the whole
    /// inlined `#import` set, in a real file), so the rest of the file -- and
    /// every diagnostic in it -- was lost. The body is what the author wrote up
    /// to the newline, and the token keeps the literal's own position.
    #[test]
    fn test_unclosed_string_stops_at_the_newline() {
        let src = "    printf(\"a %s\\n, [x tag]);\n    return 0;\n}\n";
        let mut l = Lexer::new(src);
        let t = loop {
            let t = l.next_token();
            assert_ne!(t.kind, TokenKind::Eof, "no string literal in {src:?}");
            if t.kind == TokenKind::String {
                break t;
            }
        };
        assert_eq!(t.text(src), r"a %s\n, [x tag]);");
        assert_eq!(t.line, 1);
        assert_eq!(t.column, 12); // the opening quote
                                  // The rest of the file is still lexed as its own tokens.
        assert_eq!(l.next_token().kind, TokenKind::Keyword); // return
    }

    #[test]
    fn test_chars() {
        let src = "'a' '\\n' '\\x41' 'ntlm'";
        let mut l = Lexer::new(src);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.char_val, b'a' as i64);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.char_val, b'\n' as i64);

        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.char_val, 0x41);

        // Multi-character constant (`'ntlm'`, Apple FourCC): one token whose
        // value packs the bytes big-endian, matching clang.
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.text(src), "'ntlm'");
        assert_eq!(t.char_val, 0x6e74_6c6d);
        assert_eq!(l.next_token().kind, TokenKind::Eof);
    }

    #[test]
    fn generated_link_symbols_are_single_identifiers() {
        for name in [
            "$CL_Node$$IM_value$",
            "$N_A$$N_B$$CL_C$$CM_hello$$A_$$A_addX$",
            "$N_TestGeneric$$F_hello$",
        ] {
            let mut lexer = Lexer::new(name);
            let token = lexer.next_token();
            assert_eq!(token.kind, TokenKind::Identifier, "{name}");
            assert_eq!(token.length, name.len(), "{name}");
            assert_eq!(lexer.next_token().kind, TokenKind::Eof);
        }
    }

    #[test]
    fn test_operators() {
        let mut l =
            Lexer::new("+ - * / % ++ -- -> += -= *= /= == != < > <= >= << >> && || ! ~ & | ^");
        assert_eq!(l.next_token().kind, TokenKind::Plus);
        assert_eq!(l.next_token().kind, TokenKind::Minus);
        assert_eq!(l.next_token().kind, TokenKind::Star);
        assert_eq!(l.next_token().kind, TokenKind::Slash);
        assert_eq!(l.next_token().kind, TokenKind::Percent);
        assert_eq!(l.next_token().kind, TokenKind::Incr);
        assert_eq!(l.next_token().kind, TokenKind::Decr);
        assert_eq!(l.next_token().kind, TokenKind::Arrow);
        assert_eq!(l.next_token().kind, TokenKind::PlusAssign);
        assert_eq!(l.next_token().kind, TokenKind::MinusAssign);
        assert_eq!(l.next_token().kind, TokenKind::StarAssign);
        assert_eq!(l.next_token().kind, TokenKind::SlashAssign);
        assert_eq!(l.next_token().kind, TokenKind::Eq);
        assert_eq!(l.next_token().kind, TokenKind::Neq);
        assert_eq!(l.next_token().kind, TokenKind::Less);
        assert_eq!(l.next_token().kind, TokenKind::Greater);
        assert_eq!(l.next_token().kind, TokenKind::Leq);
        assert_eq!(l.next_token().kind, TokenKind::Geq);
        assert_eq!(l.next_token().kind, TokenKind::LShift);
        assert_eq!(l.next_token().kind, TokenKind::RShift);
        assert_eq!(l.next_token().kind, TokenKind::LogicalAnd);
        assert_eq!(l.next_token().kind, TokenKind::LogicalOr);
        assert_eq!(l.next_token().kind, TokenKind::Exclam);
        assert_eq!(l.next_token().kind, TokenKind::Tilde);
        assert_eq!(l.next_token().kind, TokenKind::Ampersand);
        assert_eq!(l.next_token().kind, TokenKind::Pipe);
        assert_eq!(l.next_token().kind, TokenKind::Caret);
    }

    #[test]
    fn test_punctuation() {
        // @[ @{ @( each produce TWO tokens: @-prefix (LBracket/LBrace/LParen) and the bracket itself
        let mut l = Lexer::new("( ) { } [ ] ; : :: , . ?");
        assert_eq!(l.next_token().kind, TokenKind::LParen);
        assert_eq!(l.next_token().kind, TokenKind::RParen);
        assert_eq!(l.next_token().kind, TokenKind::LBrace);
        assert_eq!(l.next_token().kind, TokenKind::RBrace);
        assert_eq!(l.next_token().kind, TokenKind::LBracket);
        assert_eq!(l.next_token().kind, TokenKind::RBracket);
        assert_eq!(l.next_token().kind, TokenKind::Semicolon);
        assert_eq!(l.next_token().kind, TokenKind::Colon);
        assert_eq!(l.next_token().kind, TokenKind::ColonColon);
        assert_eq!(l.next_token().kind, TokenKind::Comma);
        assert_eq!(l.next_token().kind, TokenKind::Dot);
        assert_eq!(l.next_token().kind, TokenKind::Question);
    }

    #[test]
    fn test_at_array_dict_num() {
        // @[ → AtArray, @{ → AtDict, @( → AtLParen (boxed expression)
        let mut l = Lexer::new("@[ @{ @(");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtArray);
        assert_eq!(t.text("@[ @{ @("), "@[");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtDict);
        assert_eq!(t.text("@[ @{ @("), "@{");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtLParen);
        assert_eq!(t.text("@[ @{ @("), "@(");
    }

    #[test]
    fn test_at_boxing_tokens() {
        let src = "@'A' @'\\n' @YES @NO @true @false @Foo";
        let mut l = Lexer::new(src);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtChar);
        assert_eq!(t.char_val, b'A' as i64);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtChar);
        assert_eq!(t.char_val, b'\n' as i64);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtBool);
        assert_eq!(t.char_val, 1);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::AtBool);
        assert_eq!(t.char_val, 0);
        assert_eq!(l.next_token().kind, TokenKind::AtBool); // @true
        assert_eq!(l.next_token().kind, TokenKind::AtBool); // @false
                                                            // Unknown `@Ident` stays a loud error instead of silently degrading.
        assert_eq!(l.next_token().kind, TokenKind::Error);
    }

    #[test]
    fn test_comments() {
        let mut l = Lexer::new("a // line comment\nb /* block */ c");
        assert_eq!(
            l.next_token().text("a // line comment\nb /* block */ c"),
            "a"
        );
        assert_eq!(
            l.next_token().text("a // line comment\nb /* block */ c"),
            "b"
        );
        assert_eq!(
            l.next_token().text("a // line comment\nb /* block */ c"),
            "c"
        );
    }

    #[test]
    fn test_preprocessor() {
        let mut l = Lexer::new("#include <stdio.h>");
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Keyword);
        assert_eq!(t.keyword, KeywordKind::Include);
    }

    #[test]
    fn test_param_tokens() {
        let src = "int foo(int x) { return x; }";
        let mut l = Lexer::new(src);
        assert_eq!(l.next_token().kind, TokenKind::Keyword);
        assert_eq!(l.next_token().kind, TokenKind::Identifier);
        assert_eq!(l.next_token().kind, TokenKind::LParen);
        assert_eq!(l.next_token().kind, TokenKind::Keyword);
        assert_eq!(l.next_token().kind, TokenKind::Identifier);
        assert_eq!(l.next_token().kind, TokenKind::RParen);
    }

    #[test]
    fn c23_binary_and_separator_literals_lex() {
        let src = "0b1010 0B11 1'000'000 0x1'FF 0'7 1'000.5 1e1'0 0b1'0u";
        let mut l = Lexer::with_dialect(src, true);
        let expected = [
            ("0b1010", TokenKind::Integer),
            ("0B11", TokenKind::Integer),
            ("1'000'000", TokenKind::Integer),
            ("0x1'FF", TokenKind::Integer),
            ("0'7", TokenKind::Integer),
            ("1'000.5", TokenKind::Float),
            ("1e1'0", TokenKind::Float),
            ("0b1'0", TokenKind::Integer),
        ];
        for (text, kind) in expected {
            let t = l.next_token();
            assert_eq!(t.kind, kind, "{text}: {:?}", t.kind);
            assert_eq!(t.text(src), text);
        }
    }

    #[test]
    fn separators_and_binary_stay_c17_lexing_without_the_dialect() {
        // `0b…` is `0` + identifier and `1'000` is `1` + a char constant;
        // both then fail to parse loudly. Nothing is silently re-valued.
        let mut l = Lexer::new("0b1010 1'000");
        let t = l.next_token();
        assert_eq!((t.kind, t.text("0b1010 1'000")), (TokenKind::Integer, "0"));
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Identifier);
        assert_eq!(t.text("0b1010 1'000"), "b1010");
        let t = l.next_token();
        assert_eq!((t.kind, t.text("0b1010 1'000")), (TokenKind::Integer, "1"));
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
    }

    #[test]
    fn malformed_c23_literals_are_invalid_tokens() {
        for (src, expected) in [
            ("0b102", "0b102"),
            ("0b", "0b"),
            ("1''000", "1''000"),
            ("1'000'", "1'000'"),
            ("1.'5", "1.'5"),
            ("0x'FF", "0x'FF"),
            ("08", "08"),
        ] {
            let mut l = Lexer::with_dialect(src, true);
            let t = l.next_token();
            assert_eq!(t.kind, TokenKind::InvalidNumber, "{src}");
            assert_eq!(t.text(src), expected);
        }
    }

    #[test]
    fn hexadecimal_float_tokens_preserve_integer_and_range_boundaries() {
        let source = "0x1fUL 0x1p0F 0X.A'Bp-1'2 0x2..<0x3p0...0x4";
        let mut lexer = Lexer::with_dialect(source, true);
        lexer.range_bounds = true;
        for (kind, text) in [
            (TokenKind::Integer, "0x1f"),
            (TokenKind::Float, "0x1p0F"),
            (TokenKind::Float, "0X.A'Bp-1'2"),
            (TokenKind::Integer, "0x2"),
        ] {
            let token = lexer.next_token();
            assert_eq!((token.kind, token.text(source)), (kind, text));
        }
        assert_eq!(lexer.next_token().kind, TokenKind::HalfOpenRange);
        assert_eq!(lexer.next_token().text(source), "0x3p0");
        assert_eq!(lexer.next_token().text(source), "...");
        assert_eq!(lexer.next_token().text(source), "0x4");

        for source in ["0x1.8", "0x1p+", "0x.p2", "0x1p2u", "0x1p'2", "0x1.'2p0"] {
            let token = Lexer::with_dialect(source, true).next_token();
            assert_eq!(
                (token.kind, token.text(source)),
                (TokenKind::InvalidNumber, source)
            );
        }
        assert_eq!(
            Lexer::new("0x1p1'2").next_token().kind,
            TokenKind::InvalidNumber
        );
    }

    #[test]
    fn c23_utf8_character_constants_are_one_token() {
        let mut l = Lexer::with_dialect("u8'a' u8'\\x41'", true);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.text("u8'a' u8'\\x41'"), "u8'a'");
        assert_eq!(t.char_val, b'a' as i64);
        let t = l.next_token();
        assert_eq!(t.kind, TokenKind::Char);
        assert_eq!(t.char_val, 0x41);

        for src in ["u8'ab'", "u8''"] {
            let mut l = Lexer::with_dialect(src, true);
            assert_eq!(l.next_token().kind, TokenKind::InvalidCharConstant, "{src}");
        }
    }

    #[test]
    fn c23_constexpr_and_typeof_unqual_are_dialect_keywords() {
        let src = "constexpr typeof_unqual __typeof_unqual __typeof_unqual__";
        let mut l = Lexer::with_dialect(src, true);
        for _ in 0..4 {
            let t = l.next_token();
            assert_eq!(t.kind, TokenKind::Keyword, "{:?}", t.kind);
            assert!(matches!(
                t.keyword,
                KeywordKind::Constexpr | KeywordKind::TypeofUnqual
            ));
        }
        // C17: all four spellings stay ordinary identifiers.
        let mut l = Lexer::new(src);
        for _ in 0..4 {
            assert_eq!(l.next_token().kind, TokenKind::Identifier);
        }
    }

    #[test]
    fn utf8_character_prefix_needs_the_c23_dialect() {
        let mut l = Lexer::new("u8'a'");
        assert_eq!(l.next_token().kind, TokenKind::Identifier);
        assert_eq!(l.next_token().kind, TokenKind::Char);
    }
}
