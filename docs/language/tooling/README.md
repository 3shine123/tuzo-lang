# Tooling and further reading

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Tooling and further reading

- [VS Code extension](../../../.vscode/extensions/tuzo-lang-support) provides syntax highlighting and uses `tuzo-lsp` for editor features. Build the server with `cargo build -p tuzo-lsp`. Inlay hints are configured under `tuzo.inlayHints`: the master switch, parameter-name mode (`none`, `literals`, `all`), and independent inferred type, variable type, member type, postfix type, designator, and block-end switches. Defaults keep inferred types, literal parameter names, and block-end labels enabled. See the [inlay hints contract](../../plans/lsp_inlay_hints_contract.md) for exact behavior and project-level `tuzo.inlay.json` settings.
- [Source locations and debugging](../../plans/source_locations_debug_lsp_plan.md) describes generated-C `#line`, source maps, and debugger integration. Check the architecture and roadmap for implementation status.
- [Examples](../../../examples) contains larger projects, including a terminal UI, a GUI, and a freestanding kernel example that uses the legacy pipeline.
- [Roadmap](../../../ROADMAP.md) tracks open implementation work. Use `tuzoc --help` for current command-line options.
