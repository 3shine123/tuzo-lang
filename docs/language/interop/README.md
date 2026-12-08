# Namespaces, modules, and C linkage

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Namespaces, modules, and C linkage

Use `@namespace Name` with `@endns` and qualify names as `Name::member`. `@using` can bring namespace names into scope. In `.tuzom` modules, `@module Support.Values;` declares a dotted module name, `@import Support.Values;` imports it, and `@export` publishes a supported declaration or namespace. Modules and namespaces serve separate purposes. See the [module tests](../../../crates/tuzoc/tests/modules.rs) for resolution and export examples.

`extern "C"` controls linkage independently of module visibility. Include C declarations and link `.o` or `.a` inputs as needed. The source-to-C pipeline can generate C-facing wrappers with `-emit-bridge-header`. Generated headers and libraries should be rebuilt together when the compiler ABI changes.
