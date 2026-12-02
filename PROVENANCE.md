# Source Provenance

This ledger records source relationships for code distributed in this repository. A reference, test comparison, or compatible behavior does not by itself make an Tuzo file a derivative of that project.

## Third-party references

| Area | Reference | Relationship | Status |
|---|---|---|---|
| C lexer/parser and semantic boundaries | LLVM/Clang, local revision `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` | Behavior, architecture, and test reference; no copied Clang source identified in the current tree | Active reference |
| Objective-C-inspired syntax and semantics | LLVM/Clang | Current evidence supports behavior, diagnostics, and semantic-boundary reference only; no parser/CST/AST/elaborator/binder source translation has been identified | Active reference; provenance review required before any source-derived claim |
| C declarators, types, and parser tests | chibicc, local `chibicc-main` checkout, Rui Ueyama | MIT-licensed behavior and implementation reference for future independent Rust modules; no chibicc source copied into the current tree | Planned migration reference |
| TUIR schema and verifier | Tuzo design | Independent implementation | Active |

## Braced string initializer for fixed character arrays

ISO C11 6.7.9p14 (C99 6.7.8p14) lets a string literal initialize an array of character type, and exactly one pair of braces is optional (`char s[4][5] = {{"abcd"}, ...}`). At LLVM revision `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1`, `clang/lib/Sema/SemaInit.cpp` (`InitListChecker::CheckArrayType` stripping the brace level, `CheckStringInit` for the length rule) was consulted, together with `clang/test/Sema/array-init.c` (`test2` accepted `{ "weird stuff" }`, `test3`/`c2` excess elements, `c3`/`c4` exact fit versus too long, `r5` brace-elided rows, `r9` too long). A second brace level is not a string initializer and is rejected as a scalar brace. Independently written C probes used Apple Clang 21.0.0 (`clang-2100.4.1.1`, `arm64-apple-darwin27.3.0`) with `-std=c89 -pedantic-errors -fsyntax-only`, and compared `-O0`/`-O2` runtime output. Tuzo reuses its existing `InitNode::Bytes` path and zero padding; the new predicate lives in `crates/tuir_builder/src/globals.rs` (`Builder::build_init_node`, `Builder::initializer_string_bytes`). No upstream code or fixtures were copied, translated, or adapted. The referenced Clang files use Apache-2.0 with LLVM exceptions, already covered by `LICENSE-LLVM`; this reference-only change needs no additional notices.

An open leftmost dimension infers the same whole-object string length: `char a[] = {"abcd"}` is an array of 5, and embedded NULs still count (`char e[] = {"a\0b"}` is 4). The same Clang references (`InitListChecker::CheckArrayType`, `CheckStringInit`, `clang/test/Sema/array-init.c`) cover the open-bound form and the excess-element diagnostic. Tuzo's `Builder::infer_array_length` (`crates/tuir_builder/src/globals.rs`) applies the identical single-brace, paren-transparent, char-like rule used by `Builder::build_init_node` and falls back to the element count when anything follows the literal, so `{"abcd", 1}` keeps the existing `excess elements in char array initializer` diagnostic at the second element's source position. Independent probes with the same Clang covered file scope, automatic and local static storage, `sizeof` and trailing/embedded bytes, transparent parentheses, char pointer arrays, numeric arrays, and `char rows[][5]` outer row inference; Clang IR and Tuzo IR at `-O0` and `-O2` agreed on the resulting global shapes and bytes.

## Typed nested aggregate constants in LLVM globals

LLVM assembly requires every element of an aggregate constant to carry its type: the LangRef "Array constants" grammar is `[<ty> <val>, ...]`, "Structure constants" likewise, and `zeroinitializer` denotes a value of a type that the surrounding declaration or element context must still spell. At LLVM revision `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1`, `llvm/docs/LangRef.md` was consulted for those forms. An independent Clang 21.0.0 (`clang-2100.4.1.1`, `arm64-apple-darwin27.3.0`) probe with `-std=c89 -pedantic-errors -S -emit-llvm -O0` emitted `@m = global [2 x [5 x i8]] [[5 x i8] c"ab\00\00\00", [5 x i8] c"cd\00\00\00"]`, `@z = internal global [3 x [5 x i8]] [[5 x i8] c"a\00\00\00\00", [5 x i8] zeroinitializer, [5 x i8] zeroinitializer]`, and `@mat = global [3 x [2 x i32]] [[2 x i32] [i32 1, i32 2], [2 x i32] zeroinitializer, [2 x i32] [i32 3, i32 0]]`. Hand-written `.ll` probes parsed with `clang -x ir -c` rejected untyped rows (`expected number in address space`) and a bare `zeroinitializer` row (`expected type`), while the typed forms parsed. Tuzo's emitter now prefixes nested `Type::Array` constants and aggregate zero rows with their storage type in `crates/llvm_backend/src/lib.rs` (`global_value`); the top-level declaration still supplies the outer type. The regression is `nested_global_array_constants_include_each_row_type` in `crates/llvm_backend/tests/symbol_globals.rs`. No upstream code or fixtures were copied, translated, or adapted. The LLVM and Clang references use Apache-2.0 with LLVM exceptions, already covered by `LICENSE-LLVM`; this reference-only change needs no additional notices.

## Migration rule

New frontend work is implemented as independent Rust code from written behavior specifications and black-box differential fixtures. Clang and chibicc may be consulted for standards behavior, algorithms, and tests, but their source code is not copied into Tuzo modules without a separate file-level provenance review. chibicc does not define or provide Tuzo's IR: its parser/type results must be adapted into Tuzo's AST/HIR and then lowered through an independent TUIR builder and verifier.

When a module is actually translated, adapted, or copied from a third-party source, record the exact upstream path, revision, relationship, and license before merging it. Mixed-source files must identify each source boundary.

## Licenses

- LLVM/Clang license text: [`LICENSE-LLVM`](LICENSE-LLVM)
- chibicc license text: [`LICENSE-CHIBICC`](LICENSE-CHIBICC)
- Tuzo project license: [`LICENSE`](LICENSE)
