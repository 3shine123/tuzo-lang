# Tuzo Naming Convention

> Status: updated 2026-11-10 (adds the segmented linkage-symbol ABI for function / method implementations)
> Tuzo is an independent language. Objective-C can inform syntax and naming style. Use `NP` for Tuzo Foundation names and `tuzo_` for Tuzo runtime exports. The examples below illustrate the prefix convention. Tuzo defines its own APIs and ABI; external C SDK names keep their declared spelling and ABI.

---

## 1. Classification Overview

| Category | ObjC example | Tuzo example | Naming rule |
|---|---|---|---|
| Framework classes | `NSObject`, `NSString` | `NPObject`, `NPString`, `NPArray` | CamelCase + `NP` prefix |
| Runtime C API (basic) | `objc_alloc`, `objc_release` | `tuzo_alloc`, `tuzo_release` | snake_case + `tuzo_` prefix |
| Runtime C API (method-level) | `objc_autoreleasePoolPush` | `tuzo_autoreleasepool_push` | `tuzo_` prefix with a camelCase suffix |
| Runtime metadata variables | `objc_class` external symbols | `TUZO_CLASS_$_X` | ALL CAPS + `_` / `$_` separators |
| Runtime types | `objc_object`, `objc_class` | `struct tuzo_vtable`, `struct tuzo_root` | snake_case + `tuzo_` prefix |
| Compiler-internal symbols | `__block_impl`, `_cmd` | `__tuzo_byref_X`, `_cmd` | `__` prefix (compiler-reserved) |
| Block expansion (gcc/ptuzoble) | `__block_invoke_(...)` | `__tuzo_block_{N}` | `__tuzo_` prefix |
| Private ivars | `_name` (property synthesis) | `_name` (@synthesize) | single `_` prefix |

---

## 2. Framework Classes (CamelCase + NP prefix)

ObjC's `NS`/`CF`/`CG` prefixes → Tuzo uses `NP`.

| Current | Canonical | ObjC counterpart |
|---|---|---|
| `NPObject` | ✅ | `NSObject` |
| `NPClass` | ✅ | runtime metatype |
| `NPString` | ✅ | `NSString` |
| `NPMutableString` | ✅ | `NSMutableString` |
| `NPArray` | ✅ | `NSArray` |
| `NPMutableArray` | ✅ | `NSMutableArray` |
| `NPDictionary` | ✅ | `NSDictionary` |
| `NPMutableDictionary` | ✅ | `NSMutableDictionary` |

> Classes keep the `NP` prefix. New Foundation types follow the same prefix convention according to Tuzo's own API design.

---

## 3. Runtime C API (`tuzo_` prefix)

Tuzo runtime exports use `tuzo_`. The Tuzo selector constructor is `tuzo_sel_register_name`. Regenerate bridge headers and rebuild callers that used its former spelling, `sel_registerName`, which is also the name of an unrelated libobjc entry point with a different ABI.

`tuzo_BOOL` is the canonical Tuzo boolean type. Tuzo source also accepts `BOOL` as its usual shorthand. The generated C and runtime header use `tuzo_BOOL`, represented as C `_Bool`. The C names for Tuzo `SEL` and `id` are `tuzo_SEL` and `tuzo_id_t` (an alias for `NPObject *`). These names describe Tuzo runtime types.

### 3.1 Basic memory / reference counting (snake_case)

| Symbol | Counterpart | Purpose |
|---|---|---|
| `tuzo_alloc` | `objc_alloc` | allocate an instance |
| `tuzo_init` | `objc_init` | initialize |
| `tuzo_retain` / `tuzo_release` | `objc_retain`/`objc_release` | RC +/−1 |
| `tuzo_autorelease` | `objc_autorelease` | pool the release |
| `tuzo_free` / `tuzo_malloc` | bare-metal allocator | bump allocator |

### 3.2 Method helpers, pools, and metadata

| Symbol | Purpose |
|---|---|
| `tuzo_metaInit` | initialize class metadata (weak symbol) |
| `tuzo_autoreleasepool_push` / `tuzo_autoreleasepool_pop` | autorelease pool |
| `tuzo_stringFromCstr` | C string → `NPString` (weakly emitted by codegen) |
| `tuzo_isKindOf` | type check (keeps CamelCase, not snake) |
| `tuzo_array_create` | runtime construction of `@[...]` literals |
| `tuzo_dictionary_create` | runtime construction of `@{...}` literals (alternating key/value varargs) |
| `tuzo_weakRegister` / `tuzo_weakUnregister` / `tuzo_weakClearAll` | weak references |

> **On mixing snake and Camel**: the basic memory/RC functions keep the early snake_case (`tuzo_alloc`…); later functions that directly mirror an ObjC method's semantics take the method's CamelCase (`tuzo_metaInit`, `tuzo_autoreleasepool_push`). Both start with `tuzo_` and do not collide.

---

## 4. Runtime Types (snake_case + tuzo_ prefix)

| Current | Purpose |
|---|---|
| `struct tuzo_root` | implicit root class |
| `struct tuzo_vtable` | uniform instance vtable |
| `struct tuzo_X_meta_vtable` | class (meta) vtable |
| `enum tuzo_vtable_index` | global method-index enum |
| `tuzo_autoreleasepool_t` | autorelease pool handle |

### 4.1 Runtime-internal implementation types use the `np_` prefix (imptuzont: namespace layering)

| Current | Purpose |
|---|---|
| `struct np_vtable` / `np_vtable_t` | runtime-internal vtable (isa + method-pointer array) |
| `struct np_class` / `np_class_t` | runtime-internal class |
| `struct np_object` / `np_object_t` | runtime-internal object header |
| `np_class_register` / `np_class_create` / `np_object_alloc` … | internal implementation API |

> **Why not `tuzo_`**: codegen's per-class instance vtable is also called
> `struct tuzo_vtable`, but its fields are concrete method slots (`dealloc`,
> `count`…), while the runtime-internal `struct np_vtable` only has `isa` +
> a method-pointer array — different layouts. If the internal type were also
> named `tuzo_vtable`, the two structs would collide and the generated C would
> fail with `field designator does not refer to any field in type 'struct tuzo_vtable'`.
> Internal implementation types therefore uniformly use `np_`, isolated from
> codegen's generated `tuzo_` namespace.

---

## 5. Class Metadata Variables (ALL CAPS + `$_` / `_` separators)

Tuzo generates a set of ALL-CAPS metadata symbols per class; the separator depends on the backend:

| Backend | Separator | Example |
|---|---|---|
| clang / gcc | `$_` | `TUZO_CLASS_$_NPString` |
| ptuzoble | `_` | `TUZO_CLASS_NPString` |

| Symbol | Example (NPString) | Purpose |
|---|---|---|
| `TUZO_CLASS_$_X` | `TUZO_CLASS_$_NPString` | class object instance |
| `TUZO_VTABLE_$_X` | `TUZO_VTABLE_$_NPString` | instance vtable |
| `TUZO_META_VTABLE_$_X` | `TUZO_META_VTABLE_$_NPString` | class (meta) vtable |
| `TUZO_GETCLASS_$_X` | `TUZO_GETCLASS_$_NPString` | returns `&TUZO_CLASS_$_X` |

> Root class: `TUZO_CLASS_$_tuzo_root`; the `TUZO_ROOT_DEFINED` macro marks the root class as defined.

---

## 5.1 Linkage-Symbol ABI for Function and Method Implementations

Implementation linkage names use the GNU extension allowing `$` in identifiers, rather than strict ISO C identifiers. Join typed segments with a single `$` (without wrapping the whole name): `N_name` for each namespace, `F_name` for a namespace function, `CL_name` for the owning object class, `ST_tag` for a struct value-method receiver, and `IM_base` / `CM_base` for an instance / class method's selector base. No `tuzo_` prefix is added. Global C functions, including `main`, keep their original names.

The `CL_` (class) segment replaces `T_`. Rebuild precompiled libraries and object files that define or reference object methods, and regenerate their C bridge headers before linking.

Source names (namespaces, functions, classes, selector bases, and later selector labels) are preserved verbatim, including all original underscores. For example, `-[A::B::C hello_world]` becomes `N_A$N_B$CL_C$IM_hello_world$A_0`. Namespace path `A::B` and the single namespace `A__N_B` now encode differently, as `N_A$N_B` and `N_A__N_B`. This does not guarantee collision-free encoding: the source lexer allows `$`, so names containing `$` need an additional strategy and are not currently guaranteed; generic-name flattening also retains its existing rules.

Every method appends `A_n`, where `n` is the total selector argument count (the number of colons), including `A_0` for a method with no arguments. Each second and later argument then appends `A_label` using its verbatim selector label. An empty later label appends `A_`. There is no separate empty segment for the first argument: its label is already the selector base. Parameter variable names do not participate in the ABI.

| Source symbol | C linkage name |
|---|---|
| Global function `hello` / `main` | `hello` / `main` |
| `TestGeneric::hello` | `N_TestGeneric$F_hello` |
| `A::B::hello` | `N_A$N_B$F_hello` |
| `-[C hello]` | `CL_C$IM_hello$A_0` |
| `-[struct C hello]` | `ST_C$IM_hello$A_0` |
| `-[A::struct C hello]` | `N_A$ST_C$IM_hello$A_0` |
| `+[struct C hello]` | `ST_C$CM_hello$A_0` |
| `+[A::struct C hello]` | `N_A$ST_C$CM_hello$A_0` |
| `+[C hello]` | `CL_C$CM_hello$A_0` |
| `-[C hello:]` | `CL_C$IM_hello$A_1` |
| `-[C hello:add:]` | `CL_C$IM_hello$A_2$A_add` |
| `-[C hello:add:withB:]` | `CL_C$IM_hello$A_3$A_add$A_withB` |
| `+[C hello::]` | `CL_C$CM_hello$A_2$A_` |
| `-[A::B::C hello]` | `N_A$N_B$CL_C$IM_hello$A_0` |
| `+[A::B::C hello]` | `N_A$N_B$CL_C$CM_hello$A_0` |
| `-[C setObject:atIndex:]` | `CL_C$IM_setObject$A_2$A_atIndex` |

Instance and class methods use the same argument encoding; only `IM` / `CM` differs. For example:

```tuzo
- (void)setObject:(id)object atIndex:(int)index;
- (void)setObject:(id)object XX:(int)x atIndex:(int)index;
```

These produce `CL_Container$IM_setObject$A_2$A_atIndex` and `CL_Container$IM_setObject$A_3$A_XX$A_atIndex`, respectively, when declared on `Container`. Renaming `object`, `x`, or `index` does not change the linkage names.

Definitions, prototypes, calls, function address-of, implementation addresses stored in vtables, and internal implementation declarations and calls in bridge headers must use this encoding. C type names, metadata names, selector constants, and vtable slot keys keep their existing rules, including `$_` where already used. C bridge wrappers use the same segmented name followed by `_bridge` (see §10). Automatic bridge export of namespace free functions is not implemented yet.

Dollar signs in C identifiers are a GNU extension, not strict ISO C. For clangd, add the following to `.clangd` to suppress precisely the dollar-identifier extension warning:

```yaml
CompileFlags:
  Add: [-Wno-dollar-in-identifier-extension]
```

This ABI change requires Foundation, application object files, libraries, and bridge headers to be rebuilt or regenerated with the same compiler version, including methods on global classes. Do not mix artifacts from different implementation-symbol ABIs. Metadata still follows §5.

---

## 6. Selector Constants (`__tuzo_sel_` prefix)

```
__tuzo_sel_{selector name}   the selector's `:` becomes `_`
__tuzo_sel_init                       → init
__tuzo_sel_stringWithUTF8String_      → stringWithUTF8String:
__tuzo_SELimsort_count_using_       → timsort:count:using:
```

The constant itself is a `static const tuzo_SEL` (`.name` + FNV-1a `.hash`).

---

## 7. Block Expansion Naming (`__tuzo_` prefix, gcc/ptuzoble)

| Symbol | Example | Purpose |
|---|---|---|
| `__tuzo_block_{N}` | `__tuzo_block_0` | static invoke function for each literal |
| `struct __tuzo_block_layout_{N}` | `struct __tuzo_block_layout_0` | per-literal layout |
| `struct __tuzo_block_header` | `struct __tuzo_block_header` | header shared by all expanded blocks (isa/flags/reserved/invoke) |
| `__tuzo_byref_{variable}` | `__tuzo_byref_counter` | `__block` variable wrapper struct |

---

## 8. Compiler-Internal Symbols (`__` prefix)

| Current | Purpose |
|---|---|
| `__tuzo_sel_NAME` | selector constant |
| `__tuzo_tmp_{N}` | expression temporaries |
| `__tuzo_pool` | `@autoreleasepool` pool variable |
| `__tuzo_exception_buf` / `__tuzo_exception_value` | `@try/@catch` exception state |
| `__tuzo_saved` / `__tuzo_state` | nested-try jmp_buf saves |
| `_cmd` / `self` | same as ObjC |

---

## 9. Ivar Naming (single `_` prefix)

```tuzo
@property int age;
@synthesize age = _age;   // ivar name is _age
```

Instance-method parameters / local variables do **not** use underscores; only synthesized ivars take the `_` prefix.

---

## 10. Bridge Header Naming (`--emit-bridge-header`)

**Bridge naming:** C wrappers use the full segmented method symbol from §5.1 followed by `_bridge`. Do not generate the old lossy `tuzo_{ClassName}_{method}` spelling for the new API.

| Role | Example |
|---|---|
| Method implementation | `CL_Container$IM_sum$A_2$A_with` |
| C bridge wrapper | `CL_Container$IM_sum$A_2$A_with_bridge` |
| C call | `CL_Container$IM_sum$A_2$A_with_bridge(container, 10, 20)` |
| Class-method bridge | `CL_Counter$CM_add$A_2$A_to_bridge(10, 20)` |

Instance wrappers take a typed receiver and source method parameters. Class wrappers bind the named class receiver and take only source method parameters. Both hide `SEL _cmd` and receiver conversions. Names preserve namespace, owner, method kind, selector arity and labels; generic identity must follow the eventual structured generic encoding, not a new bridge-specific flattening.

The target wrappers are external functions declared in the generated header, with definitions emitted according to owner/specialization rules. They perform normal Tuzo message dispatch, including override and nil semantics, and preserve the checked-EH boundary guard and documented ARC ownership contract. The separate-C-caller regression covers override, nil, class methods, checked EH and symbol conflicts.

`_bridge` is a role suffix, not a proof of global uniqueness. Bridge generation diagnoses collisions with declarations in the current translation unit and between generated wrappers. Cross-translation-unit duplicate definitions remain linker errors. Variadic methods currently have no bridge wrapper: forwarding their arguments requires a separately defined ABI.

**Current implementation:** the generator emits external functions with the full segmented implementation symbol followed by `_bridge`. The generated C definition dispatches through the receiver's instance vtable, or the named class's meta-vtable for class methods; instance nil receivers return the C zero value, and checked EH is guarded at the C boundary. Definitions are emitted only by the owning translation unit, while the bridge header contains declarations. `$` remains a compiler extension in C identifiers, as described in §5.1.

Explicit initialization, where required, remains `tuzo_metaInit()`.

---

## 11. ObjC Runtime Features NOT Introduced (current & future plans)

Currently **not introduced** (vtable fixed at compile time):

| ObjC feature | Reason |
|---|---|
| `objc_msgSend` | Tuzo dispatches via direct vtable indexing |
| `objc_getClass` / `objc_setClass` / `class_addMethod` | class metadata fixed at compile time |
| `objc_setAssociatedObject` / `object_setIvar` | ivar layout fixed at compile time |
| Method Swizzling | vtable fixed at compile time; no runtime replacement |
| `NSInvocation` / `NSProxy` | too dynamic |
| `respondsToSelector` / `mirroring` | vtable indices fixed; no runtime lookup |

> **Future plans (static-core, dynamic-edge)**: for mods/games, a "boundary dynamic" layer is reserved — see the planning document `~/Desktop/Tuzo-主静辅动-动态特性规划.md`. It would **add**:
> - `tuzo_classNamed(const char *)` (runtime class registry)
> - `tuzo_respondsToSelector(id, SEL)`
> - `tuzo_performSelector...` (restricted signatures)
> - `tuzo_overrideMethod(...)` (vtable slot replacement = mod override)
> Core hot paths stay static; no full `objc_msgSend` dynamic dispatch.

---

## 12. Settled Historical Namings

The following changes are **complete** and no longer open items:

| Symbol | Old → New | Status |
|---|---|---|
| Implicit root class | `__tuzo_root` → `tuzo_root` | ✅ done (`struct tuzo_root`, `tuzo_root_init`, …) |
| Root class metadata | `tuzo___tuzo_root_class` → `TUZO_CLASS_$_tuzo_root` | ✅ done (follows §5 ALL-CAPS rule) |
| Metadata variables | `tuzo_{Class}_class` → `TUZO_CLASS_$_X` | ✅ done |
| Type check | `tuzo_isKindOf` keeps CamelCase (no snake fallback) | ✅ settled |

---

## 13. Quick Reference

- **Classes**: `NP` + CamelCase (`NPArray`)
- **Runtime functions**: `tuzo_` + (basic snake / method-level Camel)
- **Metadata**: `TUZO_{KIND}_$_NAME`
- **Implementation linkage names**: typed segments joined by a single `$`, source names preserved verbatim, and method argument count `A_n` (§5.1)
- **Compiler symbols**: `__tuzo_` prefix
- **ivars**: single `_` prefix
- **C-side bridge**: full segmented method symbol + `_bridge`
