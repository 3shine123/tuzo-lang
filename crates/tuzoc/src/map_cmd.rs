//! `tuzoc map` — the debugger adapter over the versioned `.tuzo.map` sidecar
//! (`docs/plans/source_locations_debug_lsp_plan.md` 阶段 6).
//!
//! LLDB/GDB speak in generated-C file/line; Tuzo speaks in `.tuzo`/`.htu`
//! file/line. This subcommand is the single translation point between them,
//! reading the same sidecar the compiler writes — no second mapping mechanism
//! (`SourceMapFile` is shared with the LSP path).
//!
//! ```text
//! tuzoc map to-tuzo <sidecar> <c-line|file:line> [--generated <c.c>] [--json]
//! tuzoc map to-c    <sidecar> <source-path:line> [--json]
//! tuzoc map async   <sidecar> <function> <state> [--json]
//! tuzoc map column  <sidecar> <source-path:line> <c-column> [--json]
//! tuzoc map info    <sidecar> [--generated <c.c>] [--json]
//! ```
//!
//! A multi-input build writes one sidecar per translated TU; each invocation
//! reads the one that covers the source or generated file it was given.
//!
//! Exit codes: 0 = answer printed, 1 = no answer (unmapped/out of range) or a
//! stale sidecar, 2 = usage error. A stale map is a hard error by default: a
//! debugger pointed at the wrong lines is worse than no answer, so
//! `--ignore-stale` is required to proceed anyway.
//!
//! `tools/tuzo_lldb.py` is the LLDB front end for these lookups (断点/栈帧
//! 回映); this subcommand is also usable on its own from a shell script.

use std::fs;
use std::process::exit;

use tuzo_cst::source_map_file::SourceMapFile;

const EXIT_NO_ANSWER: i32 = 1;
const EXIT_USAGE: i32 = 2;

fn usage() {
    eprintln!("usage: tuzoc map to-tuzo <sidecar.tuzo.map> <c-line|file.c:line> [--generated <c.c>] [--json]");
    eprintln!("       tuzoc map to-c    <sidecar.tuzo.map> <source-path:line> [--json]");
    eprintln!("       tuzoc map async   <sidecar.tuzo.map> <function> <state> [--json]");
    eprintln!(
        "       tuzoc map column  <sidecar.tuzo.map> <source-path:line> <c-column> [--json]"
    );
    eprintln!("       tuzoc map info    <sidecar.tuzo.map> [--generated <c.c>] [--json]");
    eprintln!();
    eprintln!(
        "Maps generated-C positions back to Tuzo source and Tuzo breakpoints to generated C,"
    );
    eprintln!("reading the versioned sidecar written by `tuzoc -np-map`. Exit 0 = answer printed,");
    eprintln!("1 = no answer or stale sidecar, 2 = usage error.");
}

/// Parsed invocation: subcommand, positional arguments, flags.
struct Args {
    json: bool,
    generated: Option<String>,
    ignore_stale: bool,
    positional: Vec<String>,
}

fn parse_args(raw: &[String]) -> Result<Args, String> {
    let mut out = Args {
        json: false,
        generated: None,
        ignore_stale: false,
        positional: Vec::new(),
    };
    let mut i = 0;
    while i < raw.len() {
        match raw[i].as_str() {
            "--json" => out.json = true,
            "--ignore-stale" => out.ignore_stale = true,
            "--generated" => {
                let value = raw.get(i + 1).ok_or("--generated requires a path")?;
                out.generated = Some(value.clone());
                i += 1;
            }
            "-h" | "--help" => return Err(String::new()),
            other if other.starts_with('-') => {
                return Err(format!("unknown flag '{other}'"));
            }
            other => out.positional.push(other.to_string()),
        }
        i += 1;
    }
    Ok(out)
}

/// A load failure. `code` follows the documented exit convention: a stale
/// sidecar is "no answer" (1), while a missing/garbled one is a usage error.
struct LoadError {
    code: i32,
    message: String,
}

/// Load the sidecar and refuse a stale one unless the caller opted out.
fn load_sidecar(
    path: &str,
    generated_override: Option<&str>,
    ignore_stale: bool,
) -> Result<SourceMapFile, LoadError> {
    let text = fs::read_to_string(path).map_err(|e| LoadError {
        code: EXIT_USAGE,
        message: format!("cannot read {path}: {e}"),
    })?;
    let map = SourceMapFile::from_json(&text).map_err(|e| LoadError {
        code: EXIT_USAGE,
        message: e,
    })?;
    let c_path = generated_override
        .map(|s| s.to_string())
        .unwrap_or_else(|| map.generated.path.clone());
    if !ignore_stale && !c_path.is_empty() {
        // A missing .c is not itself staleness: the sidecar is still the
        // compiler's record of that build, and compile/run use temp files.
        if let Ok(bytes) = fs::read(&c_path) {
            if !map.generated_is_current(&bytes) {
                return Err(LoadError {
                    code: EXIT_NO_ANSWER,
                    message: format!(
                        "stale source map: {} does not match the hash recorded in {path} \
                         (rebuild with -np-map, or pass --ignore-stale)",
                        c_path
                    ),
                });
            }
        }
    }
    Ok(map)
}

/// `to-tuzo <c-line|file:line>` — the stack-frame direction.
fn cmd_to_tuzo(args: &Args) -> i32 {
    let Some(sidecar) = args.positional.first() else {
        eprintln!("error: to-tuzo needs a sidecar path");
        return EXIT_USAGE;
    };
    let Some(pos_arg) = args.positional.get(1) else {
        eprintln!("error: to-tuzo needs a generated-C line (as <line> or <file.c:line>)");
        return EXIT_USAGE;
    };
    let map = match load_sidecar(sidecar, args.generated.as_deref(), args.ignore_stale) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("error: {}", e.message);
            return e.code;
        }
    };
    // `<file.c:line>` or a bare line number. rsplit_once because a Windows
    // path contains ':' too (`C:\src\main.c:120`).
    let c_line: u32 = match pos_arg.rsplit_once(':') {
        Some((_, line)) => line.trim().parse().unwrap_or(u32::MAX),
        None => pos_arg.trim().parse().unwrap_or(u32::MAX),
    };
    match map.source_location_for_c_line(c_line) {
        Some(loc) => {
            if args.json {
                let doc = serde_json::json!({
                    "c_line": c_line,
                    "path": loc.path,
                    "line": loc.line,
                });
                println!("{doc}");
            } else {
                println!("{}:{}", loc.path, loc.line);
            }
            0
        }
        None => {
            eprintln!(
                "error: generated-C line {c_line} has no Tuzo source position \
                 (synthetic region, out of the mapped range, or past the last #line)"
            );
            EXIT_NO_ANSWER
        }
    }
}

/// `to-c <source-path:line>` — the breakpoint direction.
fn cmd_to_c(args: &Args) -> i32 {
    let Some(sidecar) = args.positional.first() else {
        eprintln!("error: to-c needs a sidecar path");
        return EXIT_USAGE;
    };
    let Some(pos_arg) = args.positional.get(1) else {
        eprintln!("error: to-c needs <source-path:line>");
        return EXIT_USAGE;
    };
    let Some((path, line)) = pos_arg.rsplit_once(':') else {
        eprintln!("error: expected <source-path:line>, got '{pos_arg}'");
        return EXIT_USAGE;
    };
    let Ok(line) = line.trim().parse::<u32>() else {
        eprintln!("error: '{}' is not a line number", line.trim());
        return EXIT_USAGE;
    };
    let map = match load_sidecar(sidecar, args.generated.as_deref(), args.ignore_stale) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("error: {}", e.message);
            return e.code;
        }
    };
    let Some(src_id) = map.source_id_for_path(path) else {
        let known: Vec<&str> = map.sources.iter().map(|s| s.path.as_str()).collect();
        eprintln!(
            "error: '{path}' is not a source of this build (sources: {})",
            known.join(", ")
        );
        return EXIT_NO_ANSWER;
    };
    let c_lines = map.c_lines_for_source_line(src_id, line);
    if c_lines.is_empty() {
        eprintln!(
            "error: {}:{line} compiled to no generated C lines (mapped range is {})",
            map.source_path(src_id).unwrap_or(path),
            map_source_range(&map, src_id),
        );
        return EXIT_NO_ANSWER;
    }
    // A line may map to several sites: a breakpoint belongs on each of them,
    // which is exactly the list a debugger front end needs.
    if args.json {
        let doc = serde_json::json!({
            "source": map.source_path(src_id).unwrap_or(path),
            "line": line,
            "generated": map.generated.path,
            "c_lines": c_lines,
        });
        println!("{doc}");
    } else {
        for c_line in &c_lines {
            println!("{}:{}", map.generated.path, c_line);
        }
    }
    0
}

/// `async <function> <state>` — async state number -> `await` source line.
fn cmd_async_state(args: &Args) -> i32 {
    let Some(sidecar) = args.positional.first() else {
        eprintln!("error: async needs a sidecar path");
        return EXIT_USAGE;
    };
    let Some(function) = args.positional.get(1) else {
        eprintln!("error: async needs an async state-machine function name");
        return EXIT_USAGE;
    };
    let Some(state_arg) = args.positional.get(2) else {
        eprintln!("error: async needs a state number");
        return EXIT_USAGE;
    };
    let Ok(state) = state_arg.trim().parse::<u32>() else {
        eprintln!("error: '{}' is not a state number", state_arg.trim());
        return EXIT_USAGE;
    };
    let map = match load_sidecar(sidecar, args.generated.as_deref(), args.ignore_stale) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("error: {}", e.message);
            return e.code;
        }
    };
    let Some(found) = map
        .async_states
        .iter()
        .find(|entry| entry.function == *function && entry.state == state)
    else {
        let mut functions: Vec<&str> = map
            .async_states
            .iter()
            .map(|entry| entry.function.as_str())
            .collect();
        functions.sort_unstable();
        functions.dedup();
        let hint = if functions.is_empty() {
            "this sidecar has no async states (non-async build, or map version 1)".to_string()
        } else {
            format!("known async functions: {}", functions.join(", "))
        };
        eprintln!("error: no async state {state} for function '{function}' ({hint})");
        return EXIT_NO_ANSWER;
    };
    let Some(path) = map.source_path(found.src_id) else {
        eprintln!(
            "error: state {state} refers to unknown source id {}",
            found.src_id
        );
        return EXIT_NO_ANSWER;
    };
    if args.json {
        let doc = serde_json::json!({
            "function": found.function.clone(),
            "state": found.state,
            "path": path,
            "line": found.src_line,
        });
        println!("{doc}");
    } else {
        println!("{path}:{}", found.src_line);
    }
    0
}

/// `column <source-path:line> <c-column>` — expression-level position.
///
/// LLDB keeps the `#line` file/line but reports the physical generated-C
/// column. This resolves that column to the innermost expression start on the
/// same Tuzo line (the lookup used by `tuzo-step-expr`).
fn cmd_column(args: &Args) -> i32 {
    let Some(sidecar) = args.positional.first() else {
        eprintln!("error: column needs a sidecar path");
        return EXIT_USAGE;
    };
    let Some(pos_arg) = args.positional.get(1) else {
        eprintln!("error: column needs <source-path:line>");
        return EXIT_USAGE;
    };
    let Some(col_arg) = args.positional.get(2) else {
        eprintln!("error: column needs a generated-C column number");
        return EXIT_USAGE;
    };
    let Some((path, line)) = pos_arg.rsplit_once(':') else {
        eprintln!("error: expected <source-path:line>, got '{pos_arg}'");
        return EXIT_USAGE;
    };
    let Ok(line) = line.trim().parse::<u32>() else {
        eprintln!("error: '{}' is not a line number", line.trim());
        return EXIT_USAGE;
    };
    let Ok(c_col) = col_arg.trim().parse::<u32>() else {
        eprintln!("error: '{}' is not a column number", col_arg.trim());
        return EXIT_USAGE;
    };
    let map = match load_sidecar(sidecar, args.generated.as_deref(), args.ignore_stale) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("error: {}", e.message);
            return e.code;
        }
    };
    let Some(src_id) = map.source_id_for_path(path) else {
        let known: Vec<&str> = map.sources.iter().map(|s| s.path.as_str()).collect();
        eprintln!(
            "error: '{path}' is not a source of this build (sources: {})",
            known.join(", ")
        );
        return EXIT_NO_ANSWER;
    };
    match map.source_column_for_c_column(src_id, line, c_col) {
        Some(loc) => {
            if args.json {
                let doc = serde_json::json!({
                    "path": loc.path,
                    "line": loc.line,
                    "column": loc.col,
                    "c_column": c_col,
                });
                println!("{doc}");
            } else {
                println!("{}:{}:{}", loc.path, loc.line, loc.col);
            }
            0
        }
        None => {
            eprintln!(
                "error: no expression starts at or before column {c_col} on {}:{line}",
                map.source_path(src_id).unwrap_or(path)
            );
            EXIT_NO_ANSWER
        }
    }
}

fn map_source_range(map: &SourceMapFile, src_id: u64) -> String {
    let mut lo = u32::MAX;
    let mut hi = 0u32;
    for m in &map.mappings {
        if m.synthetic || m.src_id != Some(src_id) {
            continue;
        }
        if let (Some(s), Some(e)) = (m.src_line_start, m.src_line_end) {
            lo = lo.min(s);
            hi = hi.max(e);
        }
    }
    if hi == 0 {
        "empty".to_string()
    } else {
        format!("{lo}..{hi}")
    }
}

/// `info` — what this sidecar covers, and whether it still matches its C.
fn cmd_info(args: &Args) -> i32 {
    let Some(sidecar) = args.positional.first() else {
        eprintln!("error: info needs a sidecar path");
        return EXIT_USAGE;
    };
    let map = match load_sidecar(sidecar, args.generated.as_deref(), true) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("error: {}", e.message);
            return e.code;
        }
    };
    let c_path = args
        .generated
        .clone()
        .unwrap_or_else(|| map.generated.path.clone());
    let stale = match fs::read(&c_path) {
        Ok(bytes) => !map.generated_is_current(&bytes),
        Err(_) => false,
    };
    let synthetic = map.mappings.iter().filter(|m| m.synthetic).count();
    let mut async_functions: Vec<&str> = map
        .async_states
        .iter()
        .map(|entry| entry.function.as_str())
        .collect();
    async_functions.sort_unstable();
    async_functions.dedup();
    if args.json {
        let doc = serde_json::json!({
            "version": map.version,
            "generator": map.generator,
            "primary_source": map.primary_source,
            "generated_path": map.generated.path,
            "generated_hash": map.generated.hash,
            "sources": map.sources.iter()
                .map(|s| serde_json::json!({"id": s.id, "path": s.path, "hash": s.hash}))
                .collect::<Vec<_>>(),
            "mappings": map.mappings.len() - synthetic,
            "synthetic_mappings": synthetic,
            "column_mappings": map.column_mappings.len(),
            "expr_points": map.expr_points.len(),
            "async_states": map.async_states.len(),
            "async_functions": async_functions,
            "stale": stale,
        });
        println!("{doc}");
    } else {
        println!("version:        {}", map.version);
        println!("generator:      {}", map.generator);
        println!("primary source: {}", map.primary_source);
        println!("generated C:    {}", map.generated.path);
        println!("sources:        {}", map.sources.len());
        println!(
            "mappings:       {} source, {synthetic} synthetic",
            map.mappings.len() - synthetic
        );
        println!("expr points:    {}", map.expr_points.len());
        if !map.async_states.is_empty() {
            println!("async states:   {}", map.async_states.len());
            println!("async functions: {}", async_functions.join(", "));
        }
        if stale {
            println!("status:         STALE (generated C no longer matches the recorded hash)");
        }
    }
    0
}

/// Entry point for `tuzoc map …` (arguments after the `map` word).
pub fn run(args: &[String]) -> i32 {
    let parsed = match parse_args(args) {
        Ok(parsed) => parsed,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            usage();
            return EXIT_USAGE;
        }
    };
    let Some(sub) = parsed.positional.first().cloned() else {
        usage();
        return EXIT_USAGE;
    };
    // Drop the subcommand word from the positionals the handlers read.
    let rest = Args {
        json: parsed.json,
        generated: parsed.generated.clone(),
        ignore_stale: parsed.ignore_stale,
        positional: parsed.positional[1..].to_vec(),
    };
    let code = match sub.as_str() {
        "to-tuzo" | "c-to-tuzo" => cmd_to_tuzo(&rest),
        "to-c" | "tuzo-to-c" => cmd_to_c(&rest),
        "async" => cmd_async_state(&rest),
        "column" => cmd_column(&rest),
        "info" => cmd_info(&rest),
        other => {
            eprintln!("error: unknown map subcommand '{other}'");
            usage();
            EXIT_USAGE
        }
    };
    // `exit` rather than a return code keeps the CLI path uniform with the
    // compiler's other early-exit subcommands.
    if code != 0 {
        exit(code);
    }
    0
}
