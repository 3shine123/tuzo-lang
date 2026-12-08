# AGENTS.md — Tuzo Language Project

> **Read first:** `docs/plans/architecture.md` is the single source of truth for the current
> architecture (pipeline, `.htu`/`.tuzo` semantics, Foundation modes, owner/strong/weak
> metadata, vtable rules, EH backends). This file covers layout, commands, and the
> rules code changes must follow.
> **Source locations / debugging / LSP plan:** `docs/plans/source_locations_debug_lsp_plan.md`
> describes SourceSpan, generated-C `#line`, DWARF-backed debugging, versioned source
> maps, and LSP/debugger reuse. It is a plan, not implemented behavior; check
> `docs/plans/architecture.md` and `ROADMAP.md` for current status.
>
> **History:** detailed implementation logs and decision records live in
> `docs/plans/stable_slots_plan.md`, `docs/plans/arc_intern_uaf.md`, and
> `docs/archive/agents-history-2026-10.md` (the pre-2026-10 version of this file,
> including the legacy C-era project map). Do not re-derive them here.

## Current Phase

Maintenance + incremental features on the Rust implementation. The legacy C
version (`transpiler/`) is **gone** — the compiler is entirely Rust under `crates/`.

## Project Layout

```text
tuzo-lang/
├── crates/                  # Rust workspace — the compiler
│   ├── lexer/ parser/ cst/ cst_visit/ elaborator/ binder/   # front end
│   ├── checker/             # type checker (default on)
│   ├── codegen/             # AST → C99
│   ├── arc/ eh/ async/ defer/ pattern/ trace/               # lowering passes (pipeline order)
│   ├── ownership/ preprocessor/ cpp/ symbol/ ast/ attrs/ cfg/ layout/
│   ├── lsp/                 # tuzo-lsp: LSP server (stdio JSON-RPC, diagnostics)
│   └── tuzoc/               # CLI driver + pipeline (main.rs, pipeline.rs)
├── .vscode/extensions/tuzo-lang-support/   # VS Code extension: grammar + LSP client
│                            #   (extension.js glue, lsp-client.js transport, test/ node harness)
├── include/
│   ├── tuzo/                # runtime.h / runtime.c / runtime_freestanding.c
│   └── Foundation/          # 9 classes, each as a .htu (decl) + .tuzo (impl) pair,
│                            #   plus Foundation.htu (decl umbrella) and
│                            #   Foundation.tuzo (self-contained umbrella)
├── tests/
│   ├── multi_tu/            # 12 cross-TU scenarios (vtable/metadata rules)
│   ├── eh_diff/ eh_matrix/ arc_order/ strong_metadata/ arc_intern/
│   ├── golden/              # .tuzo + expected .out pairs
│   ├── stress/              # baremetal / hosted / interop (own runners)
│   └── *.tuzo                 # individual integration programs
├── compile_flags.txt        # editor flags (tuzo-lsp, clangd-style); shipped fully
│                            #   commented — see its header before touching it
├── tools/build-foundation-lib.sh   # → target/foundation/libtuzofoundation.a
├── test_all.py              # full integration suite (test_all.sh = parallel wrapper)
├── docs/                    # plans/ (architecture.md — start here), archive/ (history)
└── ROADMAP.md               # what is actually not done yet
```

## File Extension Convention

- **`.htu`** — Tuzo header: declarations (`@interface`, `@protocol`, typedefs, structs).
  Inlined by the preprocessor via `#import`, never compiled directly.
- **`.tuzo`** — Tuzo implementation: `@implementation`, functions, `int main`.
  Two uses: compiled as its own translation unit (multi-TU mode), or inlined via
  `#import` (self-contained mode).
- `#import` supports both Tuzo and C headers. `.htu`/`.tuzo` imports are inlined;
  C header imports/includes are retained for generated C and recursively parsed by
  the Rust header index (partial: typedef names feed the parser; extern function
  prototypes, non-static objects and enum constants feed the checker as declared
  names). Header `#import` is once-only by canonical path. `.htu` avoids
  C/ObjC system-header collisions.
- tuzoc always defines `__TUZO__`; headers shared with plain C compilers guard
  tuzo-only syntax with `#ifdef __TUZO__` / `#else`.
- A `.htu` consumed in multi-TU mode must keep **full struct layouts** (ivar section) —
  Tuzo prioritizes C interoperability, so `@public` ivars, struct fields, and member
  function pointers require clients to see the layout. Do not treat opaque structs as the default rule.

## Build & Test Commands

```bash
cargo build                      # debug tuzoc → target/debug/tuzoc (test_all uses this)
cargo build --release
cargo test --workspace           # Rust unit tests

./test_all.sh -j8                # full integration suite (wraps test_all.py; TUZOC= overrides
                                 # binary). ALWAYS -j8 — never -j4.
./tests/multi_tu/run_multi_tu.sh
./tests/eh_matrix/run_eh_matrix.sh
./tests/eh_diff/run_eh_diff.sh           # TUZOC= must be an absolute path
./tests/strong_metadata/run_strong_metadata_test.sh
./tests/arc_intern/run_arc_intern_test.sh

cargo build -p tuzo-lsp          # → target/debug/tuzo-lsp (LSP server over stdio)
cargo test -p tuzo-lsp           # server unit tests + a real subprocess stdio session

node .vscode/extensions/tuzo-lang-support/test/client.test.js     # extension transport ↔ tuzo-lsp
node .vscode/extensions/tuzo-lang-support/test/extension.test.js  # VS Code glue, stubbed `vscode`
node .vscode/extensions/tuzo-lang-support/test/language-config.test.js  # Enter/indent rules
./tools/run-vscode-extension.sh  # Extension Development Host with the extension loaded

./tools/build-foundation-lib.sh  # build target/foundation/libtuzofoundation.a once
                                 # (FOUNDATION_SHARED=1 also emits a .dylib/.so/.dll;
                                 #  experimental — see docs/plans/architecture.md §7.2)

# Debugger adapter over the -np-map sidecar (docs/plans/source_locations_debug_lsp_plan.md 阶段 6):
tuzoc map info    app.tuzo.map                     # what the map covers; STALE if C changed
tuzoc map to-tuzo app.tuzo.map app.c:120           # generated C line  -> .tuzo/.htu file:line
tuzoc map to-c    app.tuzo.map src/main.tuzo:42    # Tuzo breakpoint   -> every generated C site
tuzoc map async   app.tuzo.map <state-fn> <state>  # async state       -> await .tuzo file:line
tuzoc map column  app.tuzo.map <path:line> <c-col> # generated C column -> expression start
#   --json for tool integration; exit 0 = answer, 1 = no answer/stale sidecar, 2 = usage.
#   LLDB front end: `command script import tools/tuzo_lldb.py`, then
#   tuzo-load <map...> (one per TU) / tuzo-breakpoint <path:line> / tuzo-frame(s) /
#   tuzo-vars / tuzo-next / tuzo-step / tuzo-step-expr [--over] / tuzo-where /
#   tuzo-async / tuzo-hook on|off.
```

## Naming Conventions (used across all docs)

- Project: **Tuzo**; compiler binary: **tuzoc**; runtime lib: **libtuzo.a**;
  Foundation library: **libtuzofoundation.a**.
- Classes keep the NP prefix: `NPObject`, `NPString`, `NPArray`, …
  The prefix comes from **"Nupa"**, the project's original working name before it
  became Tuzo. It is deliberately decoupled from the language name — language
  renames must NOT touch `NP*` class names (breaking `.tuzo` files, bridge headers,
  `TUZO_CLASS_$_NP*` symbols for zero gain). Same for lib names: `libtuzo.a` /
  `libtuzofoundation.a` (not libtuzoa*, a legacy spelling that was removed).
- Mode names: **self-contained / unity mode** (`#import <Foundation/Foundation.tuzo>`) and
  **precompiled Foundation / multi-TU mode** (`#import <Foundation/Foundation.htu>` +
  auto-linked `libtuzofoundation.a`) — the recommended mode for real projects.
- TU roles: **owner TU** (its main file holds the class's `@implementation`) and
  **declaration-only client** (imports `.htu` only). Historical synonyms
  (`decl-only`, `pure header`, `P3 header`) are deprecated.

## Multi-TU / Metadata / Vtable Constraints (iron laws)

1. **Owner rule (R2):** the TU whose **main file** holds `@implementation X` emits
   X's metadata (`TUZO_VTABLE_$_X`, `TUZO_CLASS_$_X`, getClass, …) as **strong**
   symbols; declaration-only clients emit **weak stubs**. Two main-file
   implementations of the same class fail at link time with a duplicate symbol —
   by design. `-fstrong-metadata` **does not exist**; ownership is derived.
2. **vtable layout (R1):** `[public segment]` = methods declared in the expanded
   `#import` set (shared `.htu`), sorted; `[private segment]` = methods only in this
   TU's main file, appended at the end. Public-segment offsets are identical in all
   TUs. **Private methods only dispatch inside their owner TU** — cross-TU methods
   must be declared in the shared `.htu`.
3. **`__sig` (R3):** the startup layout-signature check covers the **public segment
   only**; private tail differences are legal. A mismatch aborts loudly (never
   silently misdispatches).
4. **`tuzo_metaInit`** is an idempotent compat backfill for self-contained umbrella
   builds only; owner/multi-TU paths rely on statically initialized `NPClass`
   metadata and do **not** call it.
5. **Static dispatch:** there is no `objc_msgSend`. All message sends compile to
   static vtable indexing; selector symbols are stored with **every colon stripped**
   (`setObject:atIndex:` → `setObjectatIndex`) — any code that looks up a selector
   by name must strip all colons, not just a trailing one.
6. **Variadic methods:** the vtable fn-ptr cast must include `, ...` (signature-exact).
7. **File-level RawLine vs structs:** emitted in source order (Section 5 walks source
   order); otherwise `#pragma mark` / `_Pragma` placement silently breaks.
8. **EH default is `checked`** (flag + call-site guards, zero setjmp); `-eh legacy`
   (alias `-eh sjlj`) is the old setjmp/longjmp backend, kept as an explicit fallback.
9. **Generics:** compile-time monomorphization is the primary model; bare container
   spellings keep erased-compat behavior (warning, not error).
10. **Async suspension (M3):** hosted + checked-EH builds run each task on its own
    `ucontext` stack (`runtime.c`, guarded by `TUZO_STACKFUL_ASYNC`); `await` swaps
    out and the resume point is the `await` expression itself. `-eh legacy` and
    freestanding builds use the synchronous M2 driver instead. **`-eh legacy`
    compiles `runtime.c` from source with `-D__TUZO_ASYNC_M2`** — the prebuilt
    `libtuzo.a` always carries the stackful scheduler, and `longjmp` must never
    cross a coroutine stack. Do not wire `tuzo_sched_run`/`tuzo_task_resume` to
    re-enter a parked task: `coro.waiting` guards it, `coro_finish` wakes waiters.
    `.tuzo.map` async states remain the ordinal bookkeeping they always were.

### `#line` emission

- `maybe_emit_line` dedups by the line the **next physical line will actually
  carry**: newlines written since the last directive advance the effective source
  line, and a directive is re-emitted when drift would misattribute scaffolding
  (async `case` labels, `__tuzo_f` decls) to a real source line. Keep this
  invariant when adding multi-line structural emission (switch/case/braces).

## Compiler References

- `/Users/cactus/Desktop/Cuik` is an MIT-licensed architecture reference for a modular C frontend and optional IR/backend pipeline. Its README describes the C frontend (`libCuik`) and backend (`tb`) as separately buildable; `docs/STRUCTURE.txt` shows preprocessing, parsing, semantic analysis, and IR generation boundaries. Consult it when designing Tuzo's future multi-backend/IR interfaces. Learn the boundaries and behavior; do not copy implementation code.
- `/Users/cactus/Desktop/slimcc` is an MIT-licensed C implementation reference, forked from chibicc and substantially extended. Its README reports support from C89 through C23, with C2Y work in progress; inspect its parser, type system, preprocessor, and tests for C23 behavior and compatibility cases. It is the **primary behavioral reference for C header self-parsing** (chibicc is only the attribution source for code already translated in `crates/preprocessor/src/c_headers.rs`); prefer slimcc when the two differ. Use it for behavioral alignment and tests, not as a source to copy.
- Preserve the applicable MIT notices and source attribution if any code is ever adapted. No Cuik or slimcc implementation code is currently included in Tuzo.

### Clang and LLVM reference workflow for C changes

For every C syntax, semantic, lowering, or ABI change, consult the applicable ISO C rules and the relevant official Clang documentation and LLVM project source before implementation. Use the [Clang Internals Manual](https://clang.llvm.org/docs/InternalsManual.html), [Language Extensions](https://clang.llvm.org/docs/LanguageExtensions.html), and [Attribute Reference](https://clang.llvm.org/docs/AttributeReference.html) to locate the relevant behavior. In the [LLVM project source](https://github.com/llvm/llvm-project), trace the applicable code under `clang/lib/Parse`, `clang/lib/Sema`, `clang/lib/AST`, and `clang/lib/CodeGen`, and consult matching `clang/test` cases. Check the [LLVM Language Reference](https://llvm.org/docs/LangRef.html) and the applicable target ABI for the emitted contract. Distinguish ISO C requirements, compiler extensions, target-specific ABI, and optional optimizer choices.

Use independently written C probes and record the Clang version, dialect, and target. Check acceptance and diagnostic locations with `-fsyntax-only` and inspect type and implicit-conversion evidence with `-Xclang -ast-dump` when relevant. For lowering changes, compare observable behavior and relevant LLVM IR at `-O0` and `-O2`, including evaluation order, memory layout, alignment, lifetime, and calling convention as applicable. For ABI changes, link across separately compiled Clang and Tuzo translation units. Generated C is another implementation under test. Prefer `/Users/cactus/Desktop/llvm-project` for source inspection when available. For every change informed by Clang source, record its Git revision, exact files and functions or test cases, and the behavior or design used in `PROVENANCE.md`. Beside the affected implementation, add an inline comment naming the exact Clang file and function (or test) and the behavior referenced. State whether any material was copied, translated, or adapted. Check the license of the exact upstream files and whether the distributed changes require license text or notices. Preserve the applicable license and attribution for source-derived material.

## Rules for Code Changes

- **ASCII paths and commands:** Do not use Cyrillic characters in source text, test fixtures,
  shell commands, or file paths. Spell Tuzo source extensions using ASCII letters only.
- **C compatibility principle:** Tuzo prioritizes compatibility and interoperability with C,
  while allowing deliberate language extensions, including names that may overlap with
  C identifiers. Before changing an established C interpretation, define the scope,
  dialect behavior, diagnostics, and migration path; prefer contextual recognition when
  it preserves clarity without compromising the feature. Never silently misparse or
  discard a declaration. C23 scope, semantic boundaries, phase gates, and provenance
  requirements are frozen in `docs/plans/c23_frontend_contract.md`; consult it before
  C23 implementation. In particular, translated/adapted pycparser code requires
  per-file provenance and BSD-3-Clause review before merging.
- **Verify before claiming done:** judge "feature works / not implemented" with a
  minimal probe first (past "not implemented" verdicts were disproven by probes);
  before reporting success run the regression baselines (`cargo test --workspace`,
  `./test_all.sh`, `multi_tu`, plus the affected specialized suite). Never mark an
  unverified fix complete.
- **Debug via generated C:** first step for miscompiles is
  `tuzoc -rewrite-tuzo file.tuzo -o file.c` and reading the C. `-asm` must come after
  `run` on the command line.
- **Parser discipline:** a failed `consume()` must not advance (it would eat the next
  declaration's first token); avoid positional line-number surgery when editing
  `parser.rs` (stale line numbers cut files — match content or diff against git).
  A `[` after an expression is a **subscript** unless two adjacent words sit inside
  it — that shape is a message send (`[recv sel]`), which is what lets a missing
  `;` on the previous line report *that* mistake instead of a subscript cascade
  (`bracket_opens_a_message_send`).
- **Do not resurrect deleted things:** `Foundation.decl.htu`, `make-decl-headers.sh`,
  and `-fstrong-metadata` are gone on purpose. `Foundation.htu` = declarations only,
  `Foundation.tuzo` = self-contained umbrella.
- **auto-link gating:** tuzoc auto-links `libtuzofoundation.a` only for
  declaration-only clients (source-level transitive `#import` scan decides); a TU
  that inlines Foundation implementations is skipped on purpose — do not "simplify"
  this to a generated-C text heuristic (two such heuristics were already falsified).
  The auto-link is **static by design**: linking the shared Foundation is
  prototyped but breaks KVC-driven code (`NPPredicate` filtering returns 0) —
  see `docs/plans/architecture.md` §7.2 before touching this.
- **Source location preservation:** when adding or changing AST/HIR nodes or lowering
  passes, preserve their source origin. New synthesized nodes should be marked or
  documented as synthetic and retain the originating Tuzo span when one exists.
  Do not add a parallel line-number/source-map mechanism: follow
  `docs/plans/source_locations_debug_lsp_plan.md` and keep diagnostics, generated-C mappings,
  LSP, and debugger support on the shared SourceSpan/SourceMap model.
- **One position projection, at the boundary:** internal positions are 1-based
  lines with **byte** columns; LSP needs 0-based UTF-16 code units. The crossing
  happens exactly once, in `SourceSpan::to_lsp_range` (fed by
  `Diagnostic::to_source_span` / `SourceMap::span_from_node`). Never re-derive a
  column in a consumer, never mix the two unit systems, and never invent a range
  for a node without a source origin (`end == 0` → zero-width, at the start).
- **LSP requests come from the compiler front end:** `Pipeline::analyze_document` is
  the single entry — `crates/lsp` must not grow its own parser/checker chain, and a
  request must never re-parse the buffer. It runs the same stage order as
  `transpile`, sharing `Pipeline::prepare`, and every request (diagnostics, outline,
  definition) answers from that one run's AST and `SourceMap` (walking the AST it
  was handed is the consumer's job, as it is for codegen). New front-end
  stages/fatality rules must be mirrored there, not duplicated — the one deliberate
  difference is a **parse error**: the editor hands the recovered CST to the later
  stages (fix one error, see them all, and the AST still answers outline/definition),
  while `transpile` refuses to emit code at all. It runs the same analysis first, so
  the terminal prints the same list the editor publishes (ordered by source position,
  not by stage).
- **Destructive git ops need user approval.**
