# ROADMAP

> What is **actually not done yet**. Completed features are not listed here.
> For the current architecture see `docs/plans/architecture.md`; historical decision
> records live in `docs/plans/stable_slots_plan.md` and `docs/plans/arc_intern_uaf.md`.

## Next increment (decided 2026-11-10)

Scope accepted from the "modern language capabilities" review, in execution order:

1. [x] **Pattern switch M2** — constant arms mixed with pattern arms in one
   `switch` and conservative enum exhaustiveness are in (checker
   `check_switch_exhaustiveness` / `check_switch_pat_exhaustiveness`;
   `tests/golden/41_switch_pat/`).
2. [x] **LSP analysis caching / coalescing** — edits are debounced into one
   front-end run (`dirty_since` / `flush_due`), requests reuse the index from
   that run, and the text-hash cache republishes an analysis when an edit lands
   back on the analyzed text. Cross-edit header caching was measured and
   deliberately declined: imports are ~5% of a large file's analysis cost (see
   `docs/plans/source_locations_debug_lsp_plan.md`).
3. [x] **Structured concurrency (v1 scope)** — the `await` task+frame leak is
   fixed (`tuzo_task_await_consume` for fresh handles, verified by
   `tests/standalone/async_task_ownership_test.tuzo`), and `+[NPTask spawn:<async block>]`
   is in: spawn enqueues the task, records the creating task as `parent`
   (identity only), and returns the handle. Ownership is explicit — a held
   handle may be awaited repeatedly and is released with `tuzo_task_dispose`;
   `await [NPTask spawn:…]` joins and consumes. Scope exit never joins or
   disposes and an unawaited spawn's failure stays unobserved (unstructured
   `Task {}` model, frozen in `docs/plans/async_semantics_v1.md` §5 stage 3).
   Evidence: `tests/golden/61_async_spawn/`. Task groups, cancel and whenAll
   remain a separate spec.
4. **Debugger adapter** — `tuzoc map`, the LLDB front end
   (`tools/tuzo_lldb.py`: breakpoints, stack frames), the user variable view
   (`tuzo-vars`, hides `__tuzo_*` lowering temporaries) and source-level
   `tuzo-next`/`tuzo-step` are delivered; async captured fields and
   state-machine locals are visible in `tuzo-vars`, and optimized-out variables
   render as `<optimized out>` instead of a misleading type name; `tuzo-step`
   keeps step-in across a same-line breakpoint so `await` lines reach the async
   method body. `.tuzo.map` v2 records `(async state function, state)` →
   `await` source line; `tuzoc map async` and `tuzo-async` query it. `.tuzo.map`
   v3 adds `expr_points[]` (generated `(line, col)` → innermost expression
   start), queried by `tuzoc map column`; `tuzo-step-expr [--over]` steps one
   instruction until the mapped `(line, column)` changes and `tuzo-where`
   prints it with a source caret. A
   multi-input build writes one sidecar per `.tuzo` input; the LLDB front end
   loads them together and selects by source file (sibling-TU breakpoints and
   cross-TU frames verified). Async resume positions are now real: hosted
   checked builds run each task on its own `ucontext` stack (M3, see
   `docs/plans/async_semantics_v1.md` §5 stage 3), so a breakpoint on the line
   after `await` stops with the suspended frame's locals intact; legacy
   (`-eh legacy`) and freestanding builds keep the synchronous M2 driver.
   Stage 5 in `docs/plans/source_locations_debug_lsp_plan.md` is complete.

Explicitly deferred (do not start without a concrete need):

- **Flow-sensitive nullability narrowing** — today the checker only rejects a `nil`
  argument passed to a `nonnull` parameter (`checker/src/lib.rs`, `check_nullability_transfer`);
  cheap to extend, but deprioritized.
- **Package / build manifest** — `#import` + multi-TU + the `.slots` / `.templates`
  sidecars already describe a project; only the dependency list is missing.

## Typed named variadic parameters

**Implemented for the TUIR/LLVM path.** The name-suffix form replaces the
provisional `, ...(Type)name` spelling from the original design. Typed-tail
metadata remains separate from anonymous C varargs; see the [function fixture](tests/golden/68_typed_variadic/typed_tail.tuzo)
and [method fixture](tests/golden/68_typed_variadic/method_tail.tuzo).

```tuzo
int sum(int values...);
- (int)sum:(int)values... const throws;
```

- `...` after a parameter name is a **call-site collection marker**. A function
  or method may have one such parameter, in the final position; it may be the
  only parameter. Earlier fixed parameters are allowed but not required, e.g.
  `int sumFrom(int first, int values...);`. For methods, an explicit label
  (`values:(int)rest...`) introduces a selector part for the tail, while a comma
  after the last fixed argument introduces a tail with no new selector part:
  `- (int)sumFrom:(int)first, (int)rest...;`, called as
  `[calculator sumFrom:1, 2, 3]`. The tail values continue the preceding selector
  argument list; a selector label is added only when it is written in the declaration.
- `sum(1, 2, 3)` and `[calculator sum:1, 2, 3]` collect all three values.
  `sum()` and `[calculator sum:]` collect an empty sequence. The method
  selector remains `sum:` even when the sequence is empty; `[calculator sum]`
  names a different selector. If there are preceding selector segments, their
  fixed arguments remain required. Existing method suffixes such as `const`,
  `throws`, and `throws(ErrorType)` retain their usual rules.
- Each collected expression is checked against the declared element type.
  Inside the body, `values` is one length-aware, homogeneous sequence usable
  with `for (int value in values)`. No sentinel, `va_list`, or C default
  argument promotions are involved. This does not introduce a standalone
  `int...` type or a new `int[]` slice spelling.
- Keep traditional anonymous `, ...` and its C ABI unchanged. Do not mix the
  two forms in one signature, or treat the typed form as a C varargs signature.

**Design evidence.** The [D language specification, Typesafe Variadic
Functions](https://dlang.org/spec/function.html#typesafe_variadic_functions),
shows `int sum(int[] ar ...)`, including both `sum(1, 2, 3)` and `sum()`.
D's `[]` declares the array type; its trailing `...` requests argument
collection. They are not equivalent. The [Java Language Specification,
§8.4.1](https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.4.1)
puts `...` after the element type, yet names the resulting formal parameter
with an array type. Together these examples show that the marker's position
and the body-visible sequence representation are independent choices. Tuzo
puts the marker after the name to read as `values` collects multiple inputs,
using the same convention for functions and selector parameters. The visual
analogy to C's `name[]` is not a claim that the two share a type or ABI.

**Implementation and acceptance.** Keep typed collection metadata separate
from the C variadic flag, including the element type, name, and source span.
For the first runnable slice, prioritize synchronous scalar calls on the
TUIR/LLVM path and a lightweight, call-scoped data-and-length view. Check
signature agreement across declarations, definitions, and dispatched methods;
reject unsupported combinations rather than dropping the marker during lowering.
Test zero, one, and multiple elements (including a literal zero), body
iteration, element type errors at the offending expression, rejection of the
superseded spelling, selector identity, method suffixes, and unchanged C varargs.
Sequence escape/ownership, forwarding an existing sequence, async capture,
and unsupported backend or interop cases need explicit rules before support
is claimed.

## Long-term goal: standalone C23 + Tuzo compiler

`tuzoc` will compile standard C23 `.c` sources and `.tuzo` sources, including
Tuzo's advanced language features, with its own preprocessor, parser, semantic
analysis, and lowering. The native pipeline will use LLVM as a library and
produce objects and linked executables without invoking Clang, GCC, or external
LLVM tools. Hosted builds will still use the target platform's SDK, system
libraries, and linker.

- [x] **Compile to objects in process on macOS arm64.** The default
  `in-process-llvm` feature uses LLVM 23 to parse IR in memory, run optimization
  passes, and emit Mach-O objects with `TargetMachine`.
- [x] **Drive the macOS arm64 system linker directly.** Default host LLVM
  executable builds use Apple `ld` with the SDK, deployment target, and applicable
  system, runtime, and Foundation libraries. The explicit `-native-link` option
  also selects this path.
- [ ] **Extend native object emission and direct linking to other supported targets.**
- [ ] **Validate language coverage and make native compilation the default.**
  Run C23 conformance tests and the existing Tuzo regressions through the native
  pipeline, including ARC, Blocks, exceptions, `defer`, `async/await`, and
  cross-TU metadata. On each supported target, verify that a clean installation
  can compile, link, and run representative C23 and Tuzo programs with the
  platform SDK and linker available and no Clang, GCC, or external LLVM tools.

## Language / compiler gaps

- [x] **值语义消息语法** — 用 `@interface struct Type` 声明跨编译单元可用的方法，用 `@implementation struct Type` 定义方法。参见[架构文档 §2.1](docs/plans/architecture.md#21-值语义-struct-与-objective-c-风格消息)和 [`Person` 示例](examples/person_value.tuzo)。

- [ ] **C23 frontend** — semantic and implementation contract frozen in
  `docs/plans/c23_frontend_contract.md`; observed support is tracked in
  `docs/plans/c_frontend_capability_matrix.md`. Delivered slices: structured
  standard attributes (semantic `StdAttrKind`, canonical C23 regeneration,
  layout consumption), `_BitInt(N)`, `nullptr`, fixed-underlying-type enums, C23
  lexical forms (binary constants / digit separators / `u8` character
  constants), `#elifdef` / `#elifndef`, `constexpr`, `typeof_unqual`, and
  Tuzo's `autotype`. Remaining: `constexpr` value-domain / exact-representability
  checks and translation-time floating environment, complete standard-attribute
  semantics, target-aware ABI/layout, and the TUIR contract for new
  types/operations.
- [ ] **TUIR LLVM backend** — verified typed IR with experimental text versions
  `0.1`–`0.15`, selected by module features. Differential-tested slices include
  scalars and control flow, pointers and pointer arithmetic, C strings, structs,
  function pointers, O1 static vtable dispatch (including same-TU virtual and
  external/direct instance `super` calls), and O1 Block captures (a subset
  of the Clang Blocks ABI with by-value captures including `self` and internal
  invoke thunks). Local ARC operations, strong slots, and result-ownership
  signatures are implemented as limited slices (§8.7). Remaining work includes
  general object and ARC semantics, EH and async, `__block` and Block copy/dispose,
  and broader C and SDK coverage. The TUIR→C backend stays at its verified slices
  and explicitly rejects unsupported operations. C1 (C
  scalar types, constants, explicit conversions, promotions, `sizeof`/
  `_Alignof`, Darwin LP64 checks) is implemented and differential-tested
  against clang through the builder and the LLVM backend per
  `docs/plans/tuir_spec.md` §8.10; C2a–C2e, C3a–C3d (including the
  layout-only struct function-pointer slice) and C4a (switch/goto/label,
  do-while, comma, ++/--, compound assignment, ternary — frozen in §8.21) and
  C4b (by-value aggregate ABI, Darwin arm64 and the verified Linux AArch64
  fixed-aggregate slice — frozen in §8.22) are implemented and differential-tested
  against clang; C4c (variadic definitions, `va_list`, and aggregate variadic
  arguments/`va_arg`, Darwin arm64 — frozen in §8.23) is implemented and
  differential-tested against independent handwritten C oracles (direct calls,
  register-spill fixed-param overflow, HFA, small, pair, indirect, packed and
  16-byte-aligned aggregates; O0/O2). Linux AArch64 additionally supports
  binary128 `long double`, scalar/pointer `va_arg`, and prototyped variadic
  indirect calls; aggregate varargs and aggregate `va_arg` remain explicit
  rejections there. The staging
  order is recorded in `docs/plans/tuir_c_sdk_plan.md`; the C5 capability
  boundary is frozen in §8.24. C5a is implemented — the capability fence names
  `file:line: capability` rejections with no silent type degradation (main TU
  eager, header declarations lazy until used), and
  the front end now keeps leading/trailing `_Complex`, `_Atomic` qualifier
  spelling, `unsigned __int128`, vector typedef attributes and GNU asm labels
  representable. C5b is implemented — a header `static`/`static inline`
  definition referenced by the main TU is lowered on first use into a TUIR
  `internal` function (`tuir 0.10`, lazy reachable closure; unreferenced bodies
  stay uncompiled/unchecked, prototype-only statics and out-of-fence bodies are
  named rejections with body + reference positions), with header-buffer
  body positions resolved through the header `SourceMap`. Review follow-ups
  are fixed: C5a `declared at` now resolves real C-header positions, duplicate
  header `static` definitions and header/main linkage conflicts are diagnosed
  at file-scope merge (referenced or not, both positions named), and the
  reader again accepts the `internal` suffix at every version while the
  printer tags such a module `0.10`. The C5c `_Atomic` scalar `seq_cst` subset
  (`tuir 0.11`) and the C5d CoreFoundation/`CFSTR` subset are implemented and
  pass their Darwin arm64 Clang differential tests at `-O0` and `-O2`.
  C6 SDK acceptance tooling is implemented: `tests/sdk/run_sdk.py` runs the Darwin
  arm64 L0 SDK probe, L1 filesystem/time probe, and an L2 two-TU SQLite/zlib client
  through the default TUIR-to-LLVM pipeline. It checks JSON declaration
  reports against expected modeled declarations for each fixture and compares
  runtime output and exit status with independent Clang C oracles. A fourth
  case links TUIR objects with a Clang caller built at `-O0` and `-O2` to check
  `ldiv_t`, `struct stat`, CoreGraphics aggregates and callbacks, and `va_list`
  forwarding to `vsnprintf`. `.github/workflows/sdk.yml` runs the suite alongside
  workspace, multi-TU, EH and ARC baselines. `test_all.py` includes it on macOS
  and excludes SDK fixtures from the legacy C-backend scan.
  - [x] Accept `_Bool` parameters and results in external C prototypes; preserve
    the Darwin ABI extension on LLVM declarations, definitions and calls.
  - [x] Recompile regenerated Snake C with TUIR LLVM and explicit
    `-ltuzofoundation`. Member and indirect-call typing, static callback tables,
    GNU statement expressions with nested blocks, `if`/`else`, `while`, `do`, `for`,
    and internal `break`/`continue`, plus default-priority hosted GNU constructors
    support this case. Constructor attributes can also appear on declarations preceding
    the definition in the same translation unit. See [TUIR pending support](docs/tuir_pending_support.md).
  - [x] Extend GNU startup attributes to explicit constant-expression priorities and
    `destructor`. Support `switch`, labels, `goto`, and `return` in GNU statement
    expressions while preserving statement-expression boundaries and scope cleanup.
    Validate macOS SDK fortified `memcpy`, including constant-offset destinations,
    against Clang at `-O0` and `-O2`.
- [ ] **Source locations, debug info, and LSP foundation** — shared `SourceSpan` (CST/AST nodes carry 1-based line + byte columns + half-open end), UTF-16 conversion, `#line` emission, `-g`/`-O0` debug builds and the versioned `.tuzo.map` sidecar are in. **The LSP serves diagnostics, an outline, go-to-definition, hover, completion and signature help** (`crates/lsp`, binary `tuzo-lsp`; VS Code client wired): one `Pipeline::analyze_document` run per edit feeds `publishDiagnostics` plus a symbol index that answers `textDocument/documentSymbol`, `definition`, `hover`, `completion` and `signatureHelp` (no request re-parses the buffer), with every position projected through `SourceSpan::to_lsp_range`. Completion covers global names *and* the receiver's members (through the class chain, `[Worker ` for class methods, `obj.` too). Still open: `id<P>` protocol members and generic argument substitution in completion, caching/coalescing of analyses (projects can already state their own analysis flags through `compile_commands.json` / `compile_flags.txt`) (incremental sync and edit debounce are in, but every edit still re-runs the front end), workspace folders, ARC-only diagnostics, and variable-level debugging (Tuzo breakpoints and stack frames are delivered through `tuzoc map` + `tools/tuzo_lldb.py`). Plan: `docs/plans/source_locations_debug_lsp_plan.md`.
- [x] **Generic class-method return instantiation (single TU)** — `[Box<NPString *> defaultValue]`
  substitutes T in the checker's result type and in the specialized vtable fn-ptr casts;
  ARC ownership on the returned T is correct (no extra release at the call site).
  Evidence: `probes/genret/` g1 (multi-instantiation), g3 (function pointers), g4 (ARC).
- [x] **Generic class-method return across TUs** — a multi-input build now collects
  concrete specializations from all `.tuzo` inputs and forwards the demand to the TU
  containing the generic implementation, so `[Factory<NPString *> make]` no longer
  needs a dummy variable in the library TU. This remains true monomorphization: the
  generated class, methods, vtable, metadata, and ABI are specialized per argument
  list. A separately precompiled library can only provide the specializations it
  shipped; it cannot invent a new method body for an unseen type. See `probes/genret/g2/`
  and the cross-TU generic section in `README.md` / `README.zh-CN.md`.
- [x] **Categories across TUs** — implemented (weak-definition/strong-extern vtable slots, ownership excluded for category impls); see `docs/plans/categories_protocol_plan.md` §8 and `tests/multi_tu/14`/`15`.
- [x] **Protocol inheritance across TUs** — implemented: weak-coalesced `NPProtocol` identity, static metadata + `conformsToProtocol:` runtime query. Category-only conformances are merged by a constructor registration path (`tests/multi_tu/16_category_protocol`).
- [x] **Pattern switch M2** — constant arms mixed with pattern arms in one
  `switch`, plus conservative enum exhaustiveness: an error only when the subject
  is an enum visible in this TU, every arm is a plain known-member constant, and
  there is no `default:`. Type bindings, dangling comparisons, object literals,
  `when` guards, and non-member constants opt out. Evidence:
  `tests/golden/41_switch_pat/` (`enum_exhaustiveness_test.tuzo`,
  `enum_missing_member-F.tuzo`) and the checker unit tests
  `switch_pat_enum_exhaustiveness_*`.

## Foundation library gaps

- [x] **Container classes** — `NPSet` / `NPMutableSet` / `NPOrderedSet` exist
  (isEqual: value semantics, insertion order preserved by NPOrderedSet;
  mutator slots live on NPSet so the subclass vtables resolve — see the
  notes in `NPSet.htu`).
- [x] **`NPPredicate`** (the `NSPredicate` model) — shipped: a runtime
  format-string parser + evaluation engine (`NPPredicate.tuzo`), compile-time KVC
  accessor tables (`TUZO_KVC_$_X`, see `docs/plans/architecture.md` §12) and the host
  filtering API (`filteredArrayUsingPredicate:` /
  `indexOfObjectMatchingPredicate:` / `filterUsingPredicate:`; a `nil`
  predicate is the identity). Covered by `tests/standalone/predicate_filter_test.tuzo` and
  `tests/multi_tu/13_kvc_predicate`. Block-based filtering
  (`indexesOfObjectsPassingTest:`) stays a valid alternative for one-off tests.
- [ ] **Variadic convenience constructors** — only `arrayWithObjects:count:`-style signatures exist; the variadic `initWithObjects:..., nil` form is not declared. Related known quirk: `[NPMutableArray arrayWithObjects:...]` desugars to the immutable array path.
- [x] **`NPAssert`** assertion macro (fixed-arity: `NPAssert(cond, "desc")`,
  throws NPError; variadic format-string form waits on preprocessor
  `__VA_ARGS__` support).
- [x] **Object subscripting on dictionaries** — `d[@"k"]` reads via
  `objectForKey:` and `md[@"k"] = v` writes via `setObject:forKey:`; the
  checker's subscript rewrite picks the selector from what the receiver class
  actually declares (indexed arrays keep `objectAtIndex:` / `setObject:atIndex:`).
- [x] **`conformsToProtocol:` runtime** — class metadata now carries a populated protocol table and the runtime query walks class + protocol parent chains (`docs/plans/categories_protocol_plan.md` §8).
- [ ] **Shared (dynamic) Foundation library** — *accepted as a future direction, gated on a metadata-interposition design.* The current default is **static linking by design** (the weak-merge model depends on it; see `docs/plans/architecture.md` §7.2). A prototype exists (`tools/build-foundation-lib.sh` with `FOUNDATION_SHARED=1`) but it breaks KVC-driven code: declaration-only clients emit non-owned classes' `NPClass` as zeroed tentative definitions with a NULL `.kvc_entries`, and without cross-module weak-merge those stubs win. Prerequisite: a codegen mode (`-flink-foundation=shared`) that emits pure `extern` declarations for manifest-listed classes instead of tentative definitions. Not scheduled — the trigger is a real "multiple Tuzo apps sharing one Foundation install" need.

## Generated-C maintenance backlog (deferred)

This section tracks the legacy generated-C pipeline (`-pipeline legacy`,
`-rewrite-tuzo`), not the separate TUIR-to-C adapter. Stabilize the default
TUIR-to-LLVM pipeline first; do not fall back to legacy or change LLVM expected
failures to hide missing support. Record new legacy issues here with the affected
path, reproducer, expected and observed behavior, and verification status.

- [ ] **Cross-TU synthesized property accessor slots (needs current recheck).**
  Use the `properties.htu`, `property_owner.tuzo`, and `properties.tuzo` sources
  in [`llvm_synthesized_accessors_match_the_c_pipeline`](crates/tuzoc/tests/tuir_cli.rs).
  Build both `.tuzo` files with `tuzoc -pipeline legacy properties.tuzo property_owner.tuzo -o properties`.
  Expected stdout: `12 0 42 0`. The suspected issue is an owner-only method
  interfering with slots for properties declared in the shared header. The
  existing regression checks cross-TU LLVM and single-TU legacy, not cross-TU
  legacy; inspect both generated vtables before attributing the failure.
- [ ] **Experimental shared Foundation loses KVC metadata.** With
  `FOUNDATION_SHARED=1` and explicit dynamic linking in the generated-C prototype,
  `NPPredicate` filtering of `@[ @1, @2, @3 ]` by `intValue > 1` yielded zero
  matches instead of two. See [architecture section 7.2](docs/plans/architecture.md)
  for the zeroed client metadata and the static-linking workaround. This does
  not affect the default static Foundation link.

## EH known limitations (accepted, not scheduled)

- **`-eh legacy` (sjlj)**: a cross-function `@throw` skips scope-end releases in intermediate frames (leak). The default `checked` backend does not have this issue.
- **Bare generics are a warning, not an error**: bare container spellings (`NPArray` without type args) keep erased-compat behavior; use explicit type args for element-type checking.

## Checker known limitations (accepted, not scheduled)

- **Undeclared selector is a compile-time error on the static paths** (no longer a warning). A statically typed receiver whose class chain does not declare the selector is rejected — that send would dispatch through a NULL vtable slot and segfault; ObjC rejects the same shape. Three shape-based escapes keep established idiom alive: selectors that never dispatch through the receiver slot (`respondsToSelector:`, `conformsToProtocol:`, root methods), `[obj ivar]` (C field access via the bracket form, never a send), and senders typed as an ancestor where some subclass in the TU declares the selector (`NPObject *o; [o speak]` with `Dog : NPObject` — the guarded `respondsToSelector:` idiom and `NPObject<P> *` receivers). `id` / `instancetype` receivers have no class chain, so they only reject a selector declared *nowhere* in the unit. Private cross-TU methods are caught by the same rule: a method absent from the shared `.htu` is invisible in the client TU.

## Tooling

- [ ] **Windows native validation** — `tuzoc.exe` builds and cross-compiles, but runtime behavior on real Windows is untested (zig cc backend, `__thread` semantics).

## Deferred optimizations

- [ ] **General TUIR ARC optimization** — a narrow explicit-call prototype now
  removes same-block `arc.acquire`/`arc.release` pairs for a proven null pointer,
  allowing ordinary instructions between them but never crossing another ARC
  operation. It runs `Module::verify` before and after and has an independent
  Clang differential test. Ordinary TUIR → LLVM builds also elide borrowed
  self-assignment of a verified local strong slot when its RHS is supplied by a
  preceding load; matching may cross pure integer constants/operations, but stops
  at memory effects, calls, ARC actions, and control-flow boundaries. `-g` preserves
  the original ARC operations for runtime tracing. Cross-branch, cross-call, and
  alias-based optimization remain deferred until the TUIR ownership-flow verifier
  can validate parameter/return transfers; the first result-ownership signature
  schema is frozen in `docs/plans/tuir_spec.md` §8.7. MRC must continue to emit no
  compiler-generated ARC actions.
