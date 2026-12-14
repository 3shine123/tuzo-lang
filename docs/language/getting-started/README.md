# Files, imports, and compilation

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Build and install

`cargo build` produces `target/debug/tuzoc`. For an optimized compiler, use `cargo build --release` and `target/release/tuzoc`. The build places an `install.sh` next to the executable. Run it from that directory to install the compiler, runtime library, and headers. The default prefix is `/opt/tuzo`; pass a destination such as `./install.sh "$HOME/.local"` to select another prefix. Add the installed `bin` directory to `PATH`, or invoke the build-tree compiler directly in the commands below.

## Files, imports, and compilation

Use `.tuzo` for implementations and executable code. Use `.htu` for shared declarations such as class interfaces, protocols, typedefs, and structs. Import Tuzo headers with `#import`. A `.htu` is consumed by a source file rather than compiled on its own. You can also include C headers with `#include` and link C object files and libraries.

Default compilation and `tuzoc run` use TUIR and LLVM. Select `-pipeline legacy` explicitly for the source-to-C pipeline. Use `-rewrite-tuzo` to inspect that pipeline's generated C, or `-S -emit-llvm` to inspect LLVM IR. The pipelines differ in feature and target coverage.

```sh
tuzoc main.tuzo helper.tuzo -o app
tuzoc -pipeline legacy main.tuzo -o app
tuzoc -rewrite-tuzo main.tuzo -o main.c
tuzoc -S -emit-llvm main.tuzo -o main.ll
```

C23 is the default source dialect. `-std=c17` selects C17-compatible parsing. Current C23 support includes selected features such as `_BitInt`, `nullptr`, fixed-underlying-type enums, and `constexpr`. Check the [C support results and TUIR backlog](../../tuir_pending_support.md) and [frontend matrix](../../plans/c_frontend_capability_matrix.md) for semantics and backend coverage. For target limits and build details, see the [architecture](../../plans/architecture.md).
