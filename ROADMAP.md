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
   `tests/async_task_ownership_test.tuzo`), and `+[NPTask spawn:<async block>]`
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

## Language / compiler gaps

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
- [ ] **TUIR LLVM backend** — typed TUIR (`tuir 0.1`, strict verifier) with a
  differential-tested LLVM backend: scalars/control flow, pointers and pointer
  arithmetic, C strings, structs, function pointers, the O1 object-message
  slice (static vtable dispatch), and the O1 Block-capture slice (clang Blocks
  ABI subset, by-value captures incl. `self`, internal invoke thunks). The
  TUIR→C backend is frozen at its verified slices and rejects the rest
  explicitly. Remaining: ARC/EH/async slices, `__block`/copy-dispose Block
  support, and the C SDK scalar/header/aggregate capability ladder. C1 (C
  scalar types, constants, explicit conversions, promotions, `sizeof`/
  `_Alignof`, Darwin LP64 checks) is implemented and differential-tested
  against clang through the builder and the LLVM backend per
  `docs/plans/tuir_spec.md` §8.10; C2a–C2e, C3a–C3d (including the
  layout-only struct function-pointer slice) and C4a (switch/goto/label,
  do-while, comma, ++/--, compound assignment, ternary — frozen in §8.21) and
  C4b (by-value aggregate ABI, Darwin arm64 — frozen in §8.22) are implemented
  and differential-tested against clang; C4c (variadic definitions and scalar
  `va_list`, Darwin arm64 — frozen in §8.23) has its schema, LLVM lowering and
  source-level `va_start`/`va_arg`/`va_copy`/`va_end` lowering in place, with
  aggregate variadic arguments and the full Clang ABI oracle still open. The
  staging order is recorded in `docs/plans/tuir_c_sdk_plan.md`.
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
  and the cross-TU generic section in `README.md` / `README_CHINESE.md`.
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
  predicate is the identity). Covered by `tests/predicate_filter_test.tuzo` and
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

## EH known limitations (accepted, not scheduled)

- **`-eh legacy` (sjlj)**: a cross-function `@throw` skips scope-end releases in intermediate frames (leak). The default `checked` backend does not have this issue.
- **Bare generics are a warning, not an error**: bare container spellings (`NPArray` without type args) keep erased-compat behavior; use explicit type args for element-type checking.

## Checker known limitations (accepted, not scheduled)

- **Undeclared selector is a compile-time error on the static paths** (no longer a warning). A statically typed receiver whose class chain does not declare the selector is rejected — that send would dispatch through a NULL vtable slot and segfault; ObjC rejects the same shape. Three shape-based escapes keep established idiom alive: selectors that never dispatch through the receiver slot (`respondsToSelector:`, `conformsToProtocol:`, root methods), `[obj ivar]` (C field access via the bracket form, never a send), and senders typed as an ancestor where some subclass in the TU declares the selector (`NPObject *o; [o speak]` with `Dog : NPObject` — the guarded `respondsToSelector:` idiom and `NPObject<P> *` receivers). `id` / `instancetype` receivers have no class chain, so they only reject a selector declared *nowhere* in the unit. Private cross-TU methods are caught by the same rule: a method absent from the shared `.htu` is invisible in the client TU.

## Tooling

- [ ] **Windows native validation** — `tuzoc.exe` builds and cross-compiles, but runtime behavior on real Windows is untested (zig cc backend, `__thread` semantics).
