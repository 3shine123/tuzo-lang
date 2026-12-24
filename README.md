[简体中文](README.zh-CN.md)

<div align="center">

<img src="docs/assets/logo/tuzo_tree_rings.svg" alt="Tuzo logo" width="160">

# The Tuzo Programming Language

Tuzo is an ahead-of-time compiled programming language built on Objective-C syntax. It keeps the familiar object and message syntax, extends it with modern language features, and interoperates with C. Tuzo also draws selectively on the syntax and semantic models of C++, Java, C#, Swift, and Go.

[Language guide](docs/language-guide.md) · [Examples](examples/) · [Roadmap](ROADMAP.md)

</div>

## How Tuzo Came to Be

I kept coming back to one question: **Could Objective-C-style messages work in low-level systems programming?** I even imagined writing bare-metal programs for a development board that way. That part is still an idea; what I've actually tried with Tuzo is developing an operating system kernel.

I like Objective-C's square brackets, and not just because they look different. You can see at a glance who receives a message, and the selector tells you what the arguments mean right at the call site. Imagine a kernel getting a process ready to run (the APIs here are illustrative):

```tuzo
[process setName:"init"];

[[process addressSpace] mapPage:stackPage
                             at:stackTop - pageSize
                    permissions:PageRead | PageWrite];

[scheduler enqueue:[process mainThread] withPriority:NormalPriority];
```

The first message tells you right away which object gets named. Read the second from the inside out: get the process's address space, then map its stack page. The address calculation and bitwise OR are still plain C. The third uses the result of one message as an argument to another: get the process's main thread and add it to the scheduler's queue.

It was a little sad to watch Objective-C fade from the mainstream. Some of its syntax could have been easier to use, and the runtime that gave it so much dynamism was heavier than I wanted for low-level systems code. Could I keep that readable message syntax and modernize the parts that needed it without bringing along the whole dynamic runtime?

After turning that question over for a while, I finally went and designed Tuzo myself—in a bit of a huff, you could say.

**Tuzo is a compiled, statically typed superset of C. It keeps Objective-C's expressive message syntax, but resolves method calls at compile time instead of relying on a large dynamic runtime.** Most valid C code is also valid Tuzo code. `tuzoc` can compile C source files directly and parse C headers itself. Supporting C23 as fully as possible is an ongoing goal.

## Hello, Tuzo!

```tuzo
#include <stdio.h>
@import Foundation;

int main(void) {
    char name[64];
    printf("What is your name? ");
    if (scanf("%63s", name) != 1) return 1;
    NPPrintln(@"Hello, {}!", name);
    return 0;
}
```

See [Quick Start](#quick-start) for build and run instructions.

## Tuzo at a Glance

This program sums the numbers 1 through 3 and prints the result. In an ordinary C `main`, `@using` lets you refer to `Demo::Counter` as `Counter`, while `Demo::Reporter` is used by its qualified name.

```tuzo
#import <Foundation/Foundation.htu>

@namespace Demo
    @interface Counter : NPObject {
        int _total;
    }
    - (int)add:(int)amount;
    @end

    @implementation Counter
    - (int)add:(int)amount {
        _total += amount;
        return _total;
    }
    @end

    @interface Reporter : NPObject
    + (void)printTotal:(int)total;
    @end

    @implementation Reporter
    + (void)printTotal:(int)total {
        NPPrintln(@"Total: {}", total);
    }
    @end
@endns

@using Demo::Counter;

int main(void) {
    Counter counter = [[Counter alloc] init];
    auto total = 0;
    for (int n in 1...3) {
        total = [counter add:n];
    }
    [Demo::Reporter printTotal:total];
    return 0;
}
```

Save this example as `counter.tuzo`. After [building the compiler](#quick-start), run these commands from the repository root. The program prints `Total: 6`.

```sh
./tools/build-foundation-lib.sh
target/debug/tuzoc run counter.tuzo
```

## Language Features

- **Objects and protocols.** Define classes with `@interface` and `@implementation`, describe contracts with `@protocol`, and extend types with categories and properties. A class name such as `Counter` is an object reference; `Counter *` is a pointer to that reference. Mark methods `final` when they should not be overridden. [Objects guide](docs/language/objects/README.md)
- **Static inference and generics.** Let `auto` infer a type from an initializer. Use typed containers such as `NPArray<NPString>` and define generics that specialize at compile time. [Type deduction and generics](docs/language/objects/README.md#static-type-deduction-and-generics)
- **Ranges and cleanup.** Iterate over collections and ranges with `for … in`: `1...3` includes `3`, while `1..<3` excludes it. Use `@defer` to schedule cleanup at scope exit. [Control flow guide](docs/language/control-flow/README.md)
- **ARC, Blocks, and async.** Use strong and weak object references, capture values with Blocks, and write asynchronous functions and methods with `async` and `await`, including an async `main` in hosted builds. Tuzo also supports checked exceptions. [Runtime guide](docs/language/runtime/README.md)
- **C interoperability and modules.** Import C headers and link C code alongside Tuzo. Organize Tuzo APIs with namespaces, named modules, and explicit exports; use `extern "C"` when an API needs C linkage. [Interop guide](docs/language/interop/README.md)
- **Foundation and tools.** Foundation provides strings, collections, JSON, and arbitrary-precision integers. The project includes a VS Code extension, a language server, and LLDB helpers. [Foundation guide](docs/language/foundation/README.md) · [Tooling guide](docs/language/tooling/README.md)

## Quick Start

**Build prerequisites**

- **Stable Rust and Cargo** build `tuzoc` from source.
- **Clang and the host C toolchain**, including C standard library headers, a linker, and an archiver (`ar`). Cargo also builds the Tuzo C runtime (`libtuzo.a`). On Apple Silicon, the default Tuzo backend generates native code with embedded LLVM and links with the system linker. On macOS, install the system SDK and tools with `xcode-select --install`; on Linux, install Clang and your distribution's C development tools and libc headers.
- **Bash** runs the Foundation build script. `hello.tuzo` does not need Foundation, but `counter.tuzo` uses the separate static library built by `./tools/build-foundation-lib.sh`.

With `rustc`, `cargo`, and `clang` on `PATH`, save the Hello example above as `hello.tuzo` and run these commands from the repository root:

```sh
cargo build
target/debug/tuzoc run hello.tuzo
```

`cargo build` produces `target/debug/tuzoc`. The `run` command compiles and runs the example, which prints `Hello, Tuzo!`. To build a standalone executable, use `target/debug/tuzoc hello.tuzo -o hello`, then run `./hello`.

On Apple Silicon macOS, `cargo build` statically links LLVM 23 into `tuzoc`. The source build requires LLVM 23 development files and `llvm-config`, which is found in the Homebrew `llvm@23` installation or on `PATH` and can be set explicitly with `LLVM_CONFIG`. Homebrew builds also use `pkg-config` to locate static zstd. The resulting `tuzoc` needs no separate LLVM installation. Default native compilation and `run` use embedded LLVM without linking or invoking Clang. The explicit legacy generated-C path still uses an external C compiler. Native hosted builds still need the macOS SDK, Apple toolchain headers, and system linker. Debug bundles use `dsymutil`. Use `cargo build -p tuzoc --no-default-features` for the external-driver build. See the [build and installation guide](docs/language/getting-started/README.md#build-and-install) for release builds and installation.

### Install from the Repository

On macOS or Linux, run [the root installer](install.sh) after installing the prerequisites above. To install without administrator privileges or copying headers into a system directory:

```sh
./install.sh "$HOME/.local/tuzo" "$HOME/.local/tuzo/include"
export PATH="$HOME/.local/tuzo/bin:$PATH"
tuzoc run hello.tuzo
```

The script builds the release compiler and Foundation, then installs `tuzoc`, both static libraries, headers, and shell completion files. With no arguments, it uses `/opt/tuzo` and `/usr/local/include`; the install prefix must be writable. The same script in a release bundle installs the bundled artifacts without building from source.

## Repository Tools

- [Build Foundation](tools/build-foundation-lib.sh): `./tools/build-foundation-lib.sh -j 8` builds `target/foundation/libtuzofoundation.a` for programs that import `Foundation.htu`. Build `tuzoc` first, or select a compiler with `TUZOC`.
- [Open the VS Code development host](tools/run-vscode-extension.sh): `./tools/run-vscode-extension.sh` opens a separate window with the Tuzo extension from this checkout. It requires VS Code's `code` command and Cargo.
- [Debug with LLDB](tools/tuzo_lldb.py): build with `tuzoc -pipeline legacy -g -np-map app.tuzo -o app`, then open the executable in LLDB from the repository root. Run `command script import tools/tuzo_lldb.py` and `tuzo-load app.tuzo.map`, then use `tuzo-breakpoint app.tuzo:12` to set a source breakpoint.
- [Regenerate the C attribute table](tools/scrape_clang_gcc_attrs.py): `python3 tools/scrape_clang_gcc_attrs.py` fetches Clang and GCC documentation and rewrites the compiler's attribute table. `--offline` uses cached pages. This is a maintainer tool, not a build step.

## Object references and C pointers

Tuzo uses one ordinary declaration spelling for both values and object references. With the old spelling, an unfamiliar type raised two questions: whether it had value or reference semantics, and whether its ordinary declaration needed a `*`. Now `Counter counter` declares an object reference, and an explicit `*` always adds a pointer level, as in `Counter *slot`. Struct values and C pointers keep their usual meaning. See [object references and value types](docs/language/objects/README.md#object-references-and-value-types) for details and migration examples.

## Objective-C Syntax and Dispatch

Tuzo follows Objective-C forms for class and protocol declarations and bracketed message sends. This syntactic compatibility covers those forms. Tuzo has its own runtime and object model.

For a virtual message send, the compiler fixes the vtable slot. At runtime, the receiver's vtable supplies the implementation at that slot, so overrides still work without a selector lookup. Some Objective-C features that rely on runtime selector lookup are unavailable. [Objects guide](docs/language/objects/README.md)

## Explore the Project

- [JSON Editor](examples/01_JSONEditor/) and the [LibUI examples](examples/03_LibUI/) use C GUI libraries, while the [ncurses examples](examples/02_ncurses/) use a C terminal library. The [SDL2 image viewer](examples/05_SDL2/) uses Tuzo objects for window and texture lifetimes and a value type for preview sizing. It reads the public SDL2 headers directly without a C adapter. With SDL2 installed, run `bash examples/05_SDL2/run_sdl2_image.sh` to preview the sample, or pass your own BMP path.
- The compiler uses LLVM by default. Use `tuzoc -rewrite-tuzo` to inspect generated C or `tuzoc -S -emit-llvm` to inspect LLVM IR. [Compilation guide](docs/language/getting-started/README.md)
- Tuzo is under active development. C23 support is partial, and feature availability varies by compilation path. [TUIR support and backlog](docs/tuir_pending_support.md) · [Roadmap](ROADMAP.md)

## How Tuzo Is Developed

Tuzo's author and AI tools both contributed to the language's syntax design and technical decisions. With limited time to spend on implementation, the author used AI to turn these language ideas into a working compiler. AI tools carried out nearly all of the implementation.

We welcome more developers to review the code, especially to verify the behavior of the compiler and runtime. If you find a problem, please open an issue. Fixes, tests, and new features are welcome too.

## License

[Apache License 2.0](LICENSE) · [Notice](NOTICE) · [Source provenance](PROVENANCE.md)
