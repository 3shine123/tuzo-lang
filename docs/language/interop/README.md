# Namespaces, modules, and C linkage

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Namespaces, modules, and C linkage

Use `@namespace Name` with `@endns` and qualify names as `Name::member`. `@using` can bring namespace names into scope. A `.tuzomodmap` assigns headers and implementation sources to dotted modules; source code keeps `@import Support.Values;` to import a module.

```text
package Acme {
    module Core {
        header "Core/Core.htu"
        source "Core/Core.tuzo"
        export *
    }
    module Tools {
        header "Tools/Tools.htu"
        source "Tools/Inspect.tuzo"
        use Core
        export Core
    }
}
```

Paths are relative to the map file. `header` files provide an importable interface; `source` files are implementation inputs. `private header`, `textual header`, `umbrella header`, and `exclude header` refine header handling. `use` declares a dependency for the module itself; `export *` re-exports all used modules, while `export Core` re-exports one used module. A package name is explicit identity and does not make sibling modules depend on each other. When a mapped source is compiled, `tuzoc` adds the same module's other implementation sources and avoids adding a physical source twice; sources from sibling modules are not mixed in, so a final build target explicitly combines the modules it needs. Namespace names remain source-level names. See the [module map contract](../../plans/package_identity_design.md) for validation rules and the [module tests](../../../crates/tuzoc/tests/modules.rs) for examples.

`extern "C"` controls linkage independently of module visibility. Include C declarations and link `.o` or `.a` inputs as needed. The source-to-C pipeline can generate C-facing wrappers with `-emit-bridge-header`. Generated headers and libraries should be rebuilt together when the compiler ABI changes.

### C23 declarations and compatibility

Tuzo defaults to C23; use `-std=c17` for a C17 dialect. The following rules follow C declaration semantics, not Tuzo's receiver or task rules. Check the [frontend capability matrix](../../plans/c_frontend_capability_matrix.md) before relying on a particular backend or target.

- **Enums and declarators.** `enum Mode : unsigned char { Off, On } current, next;` defines one type and declares both objects in the surrounding scope. The anonymous form `enum : unsigned char { Idle, Busy } state;` likewise keeps the enum type for `state`. Trailing objects obey normal block shadowing. A fixed underlying type controls representation; later declarations of the same tag must agree with it and cannot switch between fixed and non-fixed forms. Fixed underlying type syntax requires C23.
- **Deprecated enumerators.** An enumerator marked `[[deprecated]]`, as in `enum Mode { Old [[deprecated]], New };`, warns on use, including in checked constant expressions such as a `constexpr` initializer, array bound, `case`, `static_assert` or another enum initializer. Diagnostics follow the binding, so a local variable named `Old` does not inherit that marker. This preserves normal C lookup rather than reserving the spelling.
- **`constexpr` objects.** `constexpr int count = 7;` requires a constant initializer and makes the object const-qualified. Initializers must fit the destination type exactly where the compiler can establish the value. Checks cover supported integer arithmetic, finite `float`/`double` arithmetic in the default rounding mode, and reads of known initialized scalar members of `constexpr` aggregates. Evaluation follows the expression's C conversions before checking the destination; braces and designators select which subobject is checked. This is not full translation-time floating-point or integer constant-expression support.
- **`typeof` and `typeof_unqual`.** `typeof` preserves top-level qualifiers; `typeof_unqual` removes the operand type's top-level `const`, `volatile` and `restrict`, not qualifiers below a pointer or qualifiers written explicitly on the new declaration. A direct bit-field operand is invalid, but an expression that computes an ordinary value from a bit-field is not forbidden by that rule. Block typedef names bind where used, with ordinary C shadowing. On supported LLVM automatic VLA declarations, `typeof` can reuse captured bounds without sharing the original array's storage; variably modified type operands may be evaluated, whereas non-variably-modified expression operands are not. Support depends on declarator shape. This is C type qualification, not an object-level immutable guarantee.
