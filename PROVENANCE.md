# Source Provenance

This ledger records source relationships for code distributed in this repository. A reference, test comparison, or compatible behavior does not by itself make an Tuzo file a derivative of that project.

## Third-party references

| Area | Reference | Relationship | Status |
|---|---|---|---|
| C lexer/parser and semantic boundaries | LLVM/Clang, local revision `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` | Behavior, architecture, and test reference; no copied Clang source identified in the current tree | Active reference |
| Objective-C-inspired syntax and semantics | LLVM/Clang | Current evidence supports behavior, diagnostics, and semantic-boundary reference only; no parser/CST/AST/elaborator/binder source translation has been identified | Active reference; provenance review required before any source-derived claim |
| C declarators, types, and parser tests | chibicc, local `chibicc-main` checkout, Rui Ueyama | MIT-licensed behavior and implementation reference for future independent Rust modules; no chibicc source copied into the current tree | Planned migration reference |
| TUIR schema and verifier | Tuzo design | Independent implementation | Active |

## Migration rule

New frontend work is implemented as independent Rust code from written behavior specifications and black-box differential fixtures. Clang and chibicc may be consulted for standards behavior, algorithms, and tests, but their source code is not copied into Tuzo modules without a separate file-level provenance review. chibicc does not define or provide Tuzo's IR: its parser/type results must be adapted into Tuzo's AST/HIR and then lowered through an independent TUIR builder and verifier.

When a module is actually translated, adapted, or copied from a third-party source, record the exact upstream path, revision, relationship, and license before merging it. Mixed-source files must identify each source boundary.

## Licenses

- LLVM/Clang license text: [`LICENSE-LLVM`](LICENSE-LLVM)
- chibicc license text: [`LICENSE-CHIBICC`](LICENSE-CHIBICC)
- Tuzo project license: [`LICENSE`](LICENSE)
