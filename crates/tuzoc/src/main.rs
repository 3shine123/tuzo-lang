use std::env;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CLANG_INPUT: AtomicU64 = AtomicU64::new(0);

fn write_clang_temp_file(contents: &[u8], extension: &str) -> std::io::Result<PathBuf> {
    loop {
        let id = NEXT_CLANG_INPUT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("tuzoc-{}-{id}.{extension}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(contents) {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}
use cst::source_map_file::SourceMapFile;
use tuir::print_text;
use tuir_builder::{build_module_and_header_report, ObjectOptions};

mod map_cmd;
mod tuir_cli;

/// Collect concrete generic spellings from source text for a multi-TU build.
/// This is deliberately conservative: only angle-bracket forms whose argument
/// list is not a single declaration parameter are forwarded. The parser/codegen
/// remains authoritative when turning a spelling into an AstType.
fn scan_generic_instantiations(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let mut b = i;
        while b > 0
            && (bytes[b - 1].is_ascii_alphanumeric()
                || bytes[b - 1] == b'_'
                || bytes[b - 1] == b':')
        {
            b -= 1;
        }
        if b == i {
            i += 1;
            continue;
        }
        let mut depth = 1usize;
        let mut j = i + 1;
        while j < bytes.len() && depth > 0 {
            if bytes[j] == b'<' {
                depth += 1;
            } else if bytes[j] == b'>' {
                depth -= 1;
            }
            j += 1;
        }
        if depth == 0 {
            let spelling = &source[b..j];
            let args = &source[i + 1..j - 1];
            let base_name = &source[b..i];
            let arg_trim = args.trim();
            let looks_like_param = !arg_trim.is_empty()
                && arg_trim
                    .chars()
                    .next()
                    .map_or(false, |c| c.is_ascii_uppercase())
                && arg_trim
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_');
            let concrete = base_name
                .chars()
                .next()
                .map_or(false, |c| c.is_ascii_uppercase())
                && !looks_like_param
                && (args.contains('*')
                    || args.contains("::")
                    || args.chars().any(|c| c.is_ascii_lowercase()));
            if concrete && !out.iter().any(|s| s == spelling) {
                out.push(spelling.to_string());
            }
            i = j;
        } else {
            break;
        }
    }
    out
}
/// Transpile-affecting flags forwarded to a per-TU `tuzoc` subprocess.
///
/// One process per translation unit is required: codegen's method-metadata
/// tables are process-global (`OnceLock`), so a second in-process transpile is
/// not possible. Link-only flags (-L/-l/-asm/-framework) are not needed by the
/// transpile step and are deliberately absent.
#[derive(Clone, Copy)]
struct TuPass<'a> {
    exe: &'a str,
    include_dirs: &'a [String],
    no_arc: bool,
    no_checker: bool,
    werror: bool,
    eh_checked: bool,
    slots_manifest: Option<&'a String>,
    slots_seed: Option<&'a String>,
    backend: Option<&'a String>,
    arch: Option<&'a String>,
    no_libc: bool,
    nostdinc: bool,
    no_comments: bool,
    /// C23 source dialect (the default); `-std=c17` opts out. Child TUs must
    /// parse with the same dialect as the main one or a C23 spelling could
    /// disagree, so the choice is forwarded explicitly in both directions.
    source_dialect: SourceDialect,
    /// Ask a sibling TU's rewrite pass for its own `.tuzo.map`, so a
    /// multi-input debug build has a sidecar for every source, not just main.
    tuzo_map: bool,
    verbose: bool,
}

impl TuPass<'_> {
    /// Transpile one TU in a child `tuzoc`, writing the generated C to `out_c`
    /// and this unit's specialization manifest to `out_demands`. Returns the
    /// manifest (empty when the child wrote none).
    ///
    /// `capture` swallows the child's stderr on success: used for the main
    /// TU's manifest-only pre-pass, whose diagnostics the in-process transpile
    /// reports anyway.
    /// Flags every child transpile shares: include paths plus the passes' own
    /// switches (ARC, checker, EH backend, slots manifest, target/backend).
    /// Extracted so the template-instantiation pass below cannot drift from the
    /// per-TU pass — a specialization compiled with different ABI switches than
    /// its siblings would be a silent layout disagreement.
    fn common_args(&self) -> Vec<String> {
        let mut cmd: Vec<String> = Vec::new();
        for d in self.include_dirs {
            cmd.push("-I".into());
            cmd.push(d.clone());
        }
        if self.no_arc {
            cmd.push("-fno-tuzo-arc".into());
        }
        if self.no_checker {
            cmd.push("-fno-checker".into());
        }
        if self.werror {
            cmd.push("-Werror".into());
        }
        cmd.push("-eh".into());
        cmd.push(if self.eh_checked {
            "checked".into()
        } else {
            "legacy".into()
        });
        if let Some(slots) = self.slots_manifest {
            cmd.push("--slots".into());
            cmd.push(slots.clone());
        }
        // A child TU (sibling or template instantiation) must lay its vtable
        // out on the same frozen prefix as its siblings, or the two would
        // disagree exactly like mismatched headers do.
        if let Some(seed) = self.slots_seed {
            cmd.push("--slots-seed".into());
            cmd.push(seed.clone());
        }
        if let Some(b) = self.backend {
            cmd.push("-backend".into());
            cmd.push(b.clone());
        }
        if let Some(a) = self.arch {
            cmd.push("-arch".into());
            cmd.push(a.clone());
        }
        if self.no_libc {
            cmd.push("-ffreestanding".into());
        }
        if self.nostdinc {
            cmd.push("-nostdinc".into());
        }
        if self.no_comments {
            cmd.push("-no-comments".into());
        }
        // Children default to the same dialect as the parent; spell c17 out
        // because the child's own default is c23.
        cmd.push(self.source_dialect.flag().into());
        if self.verbose {
            cmd.push("-v".into());
        }
        cmd
    }

    fn run(
        &self,
        tu: &str,
        out_c: &str,
        out_demands: &str,
        forced: &[String],
        capture: bool,
    ) -> Vec<String> {
        let mut cmd: Vec<String> = vec![
            self.exe.to_string(),
            "-rewrite-tuzo".into(),
            tu.to_string(),
            "-o".into(),
            out_c.to_string(),
            "--emit-generic-demands".into(),
            out_demands.to_string(),
        ];
        cmd.extend(self.common_args());
        // The main TU's manifest-only pre-pass (capture) is not a build
        // artifact; writing its sidecar would just be overwritten by the
        // in-process transpile, and a failure in between would leave a map
        // for code that was never compiled.
        if self.tuzo_map && !capture {
            cmd.push("-np-map".into());
        }
        for inst in forced {
            cmd.push("--generic-instantiation".into());
            cmd.push(inst.clone());
        }
        if self.verbose {
            eprintln!("[tuzoc] {}", i18n::verbose_transpile(tu));
        }
        let mut child = Command::new(&cmd[0]);
        let running = child.args(&cmd[1..]);
        let ok = if capture {
            match running.output() {
                Ok(out) => {
                    if !out.status.success() {
                        // The child's diagnostics ARE the user's: forwarding the
                        // captured stderr is what makes a pre-pass failure look
                        // exactly like the in-process one.
                        let _ = std::io::stderr().write_all(&out.stderr);
                    }
                    out.status.success()
                }
                Err(e) => {
                    i18n::error(i18n::spawn_failed(tu, e));
                    std::process::exit(1);
                }
            }
        } else {
            match running.status() {
                Ok(st) => st.success(),
                Err(e) => {
                    i18n::error(i18n::spawn_failed(tu, e));
                    std::process::exit(1);
                }
            }
        };
        if !ok {
            i18n::error(i18n::transpile_failed(tu));
            std::process::exit(1);
        }
        fs::read_to_string(out_demands)
            .map(|s| {
                s.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Compile ONE demanded specialization out of a template source that a
    /// precompiled library ships (manifest `template` line). `--instantiate-
    /// only` keeps this TU's metadata weak, so the archive remains the owner of
    /// the bare class and only the new specialization is contributed here.
    fn run_template(&self, wrapper: &str, out_c: &str, demand: &str, out_demands: &str) -> bool {
        let mut cmd: Vec<String> = vec![
            self.exe.to_string(),
            "-rewrite-tuzo".into(),
            wrapper.to_string(),
            "-o".into(),
            out_c.to_string(),
            "--generic-instantiation".into(),
            demand.to_string(),
            "--emit-generic-demands".into(),
            out_demands.to_string(),
            "--instantiate-only".into(),
        ];
        cmd.extend(self.common_args());
        if self.verbose {
            eprintln!("[tuzoc] {}", i18n::verbose_instantiate(demand));
        }
        // The generated C for a specialization is machine-made glue, and the
        // library it came from is compiled `-w`. Keep its warnings out of the
        // user's build; a real failure still forwards the child's stderr.
        match Command::new(&cmd[0]).args(&cmd[1..]).output() {
            Ok(out) => {
                if !out.status.success() {
                    let _ = std::io::stderr().write_all(&out.stderr);
                }
                out.status.success()
            }
            Err(e) => {
                i18n::error(i18n::spawn_failed(wrapper, e));
                std::process::exit(1);
            }
        }
    }
}
use attrs;
use clap::{Arg, Command as ClapCommand};
use clap_complete::{generate, Shell};
use tuzoc::i18n;
use tuzoc::pipeline::{Pipeline, SourceDialect, DEFAULT_EH_CHECKED};

/// Locate the installed tuzoc bundle root (the directory containing `include/`).
///
/// Resolution order (first candidate containing `include/tuzo/runtime.h` wins):
///   1. `$TUZO_HOME` — explicit override (also works when installed anywhere)
///   2. the executable's own directory (bundle layout: `bin/tuzoc` + `include/`)
///   3. up to three parent directories (dev layout: `target/<profile>/tuzoc`)
///   4. the current directory (last-resort fallback)
///
/// This replaces the old hard-coded "three parents up" guess, which broke once
/// the install layout (e.g. on Windows) differed from `target/release/tuzoc`.
fn resolve_bundle_root() -> std::path::PathBuf {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(home) = env::var("TUZO_HOME") {
        if !home.trim().is_empty() {
            candidates.push(std::path::PathBuf::from(home));
        }
    }
    if let Ok(exe) = env::current_exe() {
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(dir) = exe.parent() {
            // Prefer the bundle root (`PREFIX`, where `bin/tuzoc` lives →
            // `PREFIX/include`) and the dev root (`target/<profile>/tuzoc` →
            // `project/include`) BEFORE the executable's own directory. The
            // latter may contain a *stale* `include/` copied by build.rs, which
            // must not shadow the source tree.
            let mut cur = dir.to_path_buf();
            for _ in 0..3 {
                match cur.parent() {
                    Some(p) => {
                        cur = p.to_path_buf();
                        candidates.push(cur.clone());
                    }
                    None => break,
                }
            }
            candidates.push(dir.to_path_buf());
        }
    }
    candidates.push(std::path::PathBuf::from("."));
    for c in &candidates {
        if c.join("include").join("tuzo").join("runtime.h").exists() {
            return c.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// Pick the C compiler for the chosen codegen backend, as a command word list
/// (so multi-word compilers like `zig cc` work).
///
/// - `$TUZO_CC` overrides everything (may contain spaces, e.g. `zig cc`).
/// - `-backend gcc` → `gcc`.
/// - Otherwise: on Windows the default is `zig cc` (a single self-contained
///   toolchain that bundles libc for `windows-gnu`); on other platforms the
///   default is `clang`.
fn select_c_compiler(backend: attrs::Backend) -> Vec<String> {
    if let Ok(cc) = env::var("TUZO_CC") {
        let words: Vec<String> = cc.split_whitespace().map(|s| s.to_string()).collect();
        if !words.is_empty() {
            return words;
        }
    }
    match backend {
        attrs::Backend::Gcc => vec!["gcc".to_string()],
        _ => {
            if cfg!(windows) {
                vec!["zig".to_string(), "cc".to_string()]
            } else {
                vec!["clang".to_string()]
            }
        }
    }
}

/// clap Command describing the tuzoc CLI — used to generate shell completions.
///
/// NOTE: tuzoc's real CLI uses *single-dash* long flags (`-rewrite-tuzo`,
/// `-fno-tuzo-arc`, `-arch`), which clap would normally normalize to
/// `--rewrite-tuzo` etc. We declare the clap options, then post-process the
/// generated script in `gen_completions` to emit the single-dash forms.
fn clap_command() -> ClapCommand {
    ClapCommand::new("tuzoc")
        .version(env!("TUZO_VERSION"))
        .about("Tuzo language compiler")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .arg(Arg::new("rewrite-tuzo").long("rewrite-tuzo")
            .help("transpile to C only (no link)"))
        .arg(Arg::new("emit-tuir").long("emit-tuir")
            .help("emit typed TUIR text (.tuir; requires -S)"))
        .arg(Arg::new("header-report").long("header-report")
            .help("report parsed C header declaration coverage as JSON"))
        .arg(Arg::new("pipeline").long("pipeline").value_name("LEGACY"))
        .arg(Arg::new("x").short('x').value_parser(["c", "tuzo", "tuir", "llvm-ir"]))
        .arg(Arg::new("tuir-backend").long("tuir-backend").value_name("C|LLVM"))
        .arg(Arg::new("target").long("target").value_name("TRIPLE"))
        .arg(Arg::new("emit-c").long("emit-c"))
        .arg(Arg::new("emit-llvm").long("emit-llvm").help("emit LLVM IR text (requires -S)"))
        .arg(Arg::new("compile-only").short('c'))
        .arg(Arg::new("verbose").short('v').long("verbose")
            .help("show verbose transpilation info"))
        .arg(Arg::new("version").long("version")
            .help("print version and exit"))
        .arg(Arg::new("arc").long("ftuzo-arc")
            .help("enable ARC (default)"))
        .arg(Arg::new("no-arc").long("fno-tuzo-arc")
            .help("disable ARC (MRC)"))
        .arg(Arg::new("no-checker").long("fno-checker")
            .help("skip type checking"))
        .arg(Arg::new("eh").long("eh").value_name("CHECKED|SJLJ")
            .help("exception backend: checked (Swift-scheme, no cross-frame leak) or sjlj (setjmp/longjmp, default; 'legacy' is an alias)"))
        .arg(Arg::new("ffreestanding").long("ffreestanding")
            .help("bare-metal/freestanding output"))
        .arg(Arg::new("nostdinc").long("nostdinc")
            .help("pass -nostdinc to the C compiler (orthogonal; -ffreestanding does NOT imply it)"))
        .arg(Arg::new("std").long("std").value_name("c23|c17")
            .help("source dialect (`-std=<dialect>`, clang-style joined value): default c23 (C23-only syntax such as _BitInt and attributes); c17 opts back into the C17-compatible front end"))
        .arg(Arg::new("no-comments").long("no-comments")
            .help("omit readability comments in generated C (default: on)"))
        .arg(Arg::new("trace-refcount").long("trace-refcount")
            .help("print a static reference-count trace (no codegen)"))
        .arg(Arg::new("trace-max-iters").long("trace-max-iters").value_name("N")
            .help("loop iterations simulated in the refcount trace (default 2)"))
        .arg(Arg::new("trace-no-color").long("trace-no-color")
            .help("disable colors in the refcount trace"))
        .arg(Arg::new("backend").long("backend").value_name("CLANG|PTUZOBLE|GCC")
            .help("C compiler backend (clang is the default)"))
        .arg(Arg::new("output").short('o').value_name("PATH")
            .help("output path (binary or .c)"))
        .arg(Arg::new("include").short('I').value_name("DIR")
            .help("add include dir").action(clap::ArgAction::Append))
        .arg(Arg::new("lib").short('L').value_name("DIR")
            .help("add lib dir").action(clap::ArgAction::Append))
        .arg(Arg::new("emit-assembly").short('S').help("Emit assembly and stop"))
        .arg(Arg::new("asm").long("asm").value_name("FILE")
            .help("link a real assembly file (repeatable)").action(clap::ArgAction::Append))
        .arg(Arg::new("arch").long("arch").value_name("TARGET")
            .help("target arch (e.g. -arch x86_64)"))
        .arg(Arg::new("gen-completions").long("gen-completions").value_name("SHELL")
            .help("generate shell completion script (bash|zsh|fish|powershell|elvish)"))
        .arg(Arg::new("input").value_name("INPUT")
            .value_hint(clap::ValueHint::FilePath)
            .num_args(1..)
            .help("input .tuzo file(s): first = main TU; each extra .tuzo is an \
                   additional TU compiled and linked in (compile mode); .o/.a \
                   are linked as-is"))
        .subcommand(ClapCommand::new("run")
            .about("compile + run, then delete binary")
            .disable_help_flag(true)
            .arg(Arg::new("input").value_name("INPUT")
                .value_hint(clap::ValueHint::FilePath).required(true))
            .arg(Arg::new("args").value_name("ARGS").num_args(0..).last(true)))
        .subcommand(ClapCommand::new("map")
            .about("translate between generated C and .tuzo positions (debugger adapter)")
            .disable_help_flag(true)
            .arg(Arg::new("subcommand").value_name("TO-TUZO|TO-C|INFO").required(true))
            .arg(Arg::new("sidecar").value_name("SIDECAR").required(true))
            .arg(Arg::new("position").value_name("POSITION").required(false))
            .arg(Arg::new("json").long("json")
                .help("machine-readable output"))
            .arg(Arg::new("generated").long("generated").value_name("PATH")
                .help("generated C to verify against (default: the map's own path)"))
            .arg(Arg::new("ignore-stale").long("ignore-stale")
                .help("use the map even when it does not match the generated C")))
}

/// Map clap's double-dash normalization back to tuzoc's single-dash flags.
const DOUBLE_TO_SINGLE: &[(&str, &str)] = &[
    ("--rewrite-tuzo", "-rewrite-tuzo"),
    ("--emit-tuir", "-emit-tuir"),
    ("--header-report", "-header-report"),
    ("--pipeline", "-pipeline"),
    ("--tuir-backend", "-tuir-backend"),
    ("--target", "-target"),
    ("--emit-c", "-emit-c"),
    ("--emit-llvm", "-emit-llvm"),
    ("--ftuzo-arc", "-ftuzo-arc"),
    ("--fno-tuzo-arc", "-fno-tuzo-arc"),
    ("--fno-checker", "-fno-checker"),
    ("--eh", "-eh"),
    ("--ffreestanding", "-ffreestanding"),
    ("--nostdinc", "-nostdinc"),
    ("--std", "-std"),
    ("--no-comments", "-no-comments"),
    ("--trace-refcount", "-trace-refcount"),
    ("--trace-max-iters", "-trace-max-iters"),
    ("--trace-no-color", "-trace-no-color"),
    ("--backend", "-backend"),
    ("--arch", "-arch"),
    ("--asm", "-asm"),
    ("--output", "-o"),
];

/// -gen-completions <shell>: emit a completion script for the given shell.
fn gen_completions(shell: &str) {
    let shell = match shell {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        "powershell" | "pwsh" => Shell::PowerShell,
        "elvish" => Shell::Elvish,
        other => {
            i18n::error(i18n::unsupported_shell(other));
            std::process::exit(1);
        }
    };
    let mut cmd = clap_command();
    for flag in [
        "rewrite-tuzo",
        "emit-tuir",
        "header-report",
        "emit-c",
        "emit-llvm",
        "compile-only",
        "emit-assembly",
        "verbose",
        "version",
        "arc",
        "no-arc",
        "no-checker",
        "ffreestanding",
        "nostdinc",
        "no-comments",
        "trace-refcount",
        "trace-no-color",
    ] {
        cmd = cmd.mut_arg(flag, |arg| arg.action(clap::ArgAction::SetTrue));
    }
    cmd = cmd.mut_subcommand("map", |command| {
        command
            .mut_arg("json", |arg| arg.action(clap::ArgAction::SetTrue))
            .mut_arg("ignore-stale", |arg| arg.action(clap::ArgAction::SetTrue))
    });
    cmd = cmd.mut_arg("pipeline", |arg| arg.value_parser(["legacy"]));
    cmd = cmd.mut_arg("tuir-backend", |arg| arg.value_parser(["c", "llvm"]));
    let mut buf: Vec<u8> = Vec::new();
    generate(shell, &mut cmd, "tuzoc", &mut buf);
    let text = String::from_utf8_lossy(&buf).to_string();
    let mut out = text;
    for (from, to) in DOUBLE_TO_SINGLE {
        out = out.replace(from, to);
    }
    if matches!(shell, Shell::Zsh) {
        out = out
            .lines()
            .filter(|line| !line.starts_with("'::input -- "))
            .collect::<Vec<_>>()
            .join("\n");
        out = out.replace("$line[2]", "$line[1]");
        out = out.replace(
            "    _describe -t commands 'tuzoc commands' commands \"$@\"",
            "    _describe -t commands 'tuzoc commands' commands \"$@\"\n    _files",
        );
    }
    // Deduplicate consecutive identical lines (e.g. the `-o` spec left after
    // `--output` → `-o`, which clap emits once for the short and once for long).
    let mut dedup: Vec<&str> = Vec::new();
    for line in out.lines() {
        if dedup.last().map_or(true, |last| *last != line) {
            dedup.push(line);
        }
    }
    println!("{}", dedup.join("\n"));
}

fn compiler_executable() -> std::io::Result<PathBuf> {
    let path = env::current_exe()?;
    Ok(fs::canonicalize(&path).unwrap_or(path))
}

fn find_libtuzo(custom_libs: &[String]) -> Option<String> {
    if let Ok(exe_path) = compiler_executable() {
        if let Some(exe_dir) = exe_path.parent() {
            let lib_path = exe_dir.join("libtuzo.a");
            if lib_path.exists() {
                return Some(exe_dir.to_string_lossy().to_string());
            }
            if let Some(prefix) = exe_dir.parent() {
                let lib_dir = prefix.join("lib");
                if lib_dir.join("libtuzo.a").is_file() {
                    return Some(lib_dir.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut paths = vec![
        "builddir".to_string(),
        "/opt/tuzo/lib".to_string(),
        "/usr/local/lib/tuzo".to_string(),
    ];
    for p in custom_libs {
        paths.push(p.clone());
    }
    for p in &paths {
        let libpath = format!("{}/libtuzo.a", p);
        if std::path::Path::new(&libpath).exists() {
            return Some(p.clone());
        }
    }
    None
}

/// The shared-Foundation file name for this platform, if `dir` holds one.
///
/// NOT consulted by the default link path — see the KNOWN ISSUE note below.
/// The helper stays because the build script can produce the artifact and the
/// investigation is expected to resume.
///
/// KNOWN ISSUE (measured, 2026-10): linking a client against a shared
/// Foundation gives correct results for ordinary dispatch but breaks the
/// KVC-driven paths — `NPPredicate` filtering returns 0 matches even for pure
/// Foundation objects (`@[ @1, @2, @3 ]` filtered by `intValue > 1`). Cause: a
/// declaration-only client emits the non-owned classes' `NPClass` metadata as
/// ZEROED tentative definitions (their `.kvc_entries` is deliberately NULL —
/// see the "KVC table pointer — owner static metadata only" note in codegen).
/// Statically the archive's STRONG definition wins the weak merge, so the
/// client's objects carry the real tables; dynamically the client's own
/// definition is what its own objects point at, so the library's
/// `tuzo_kvc_value` walk finds no table and returns NULL. Enabling this
/// therefore needs a metadata-interposition design first, not just a link
/// flag.
#[allow(dead_code)]
fn foundation_shared_name(dir: &str) -> Option<&'static str> {
    let names: &[&'static str] = if cfg!(target_os = "macos") {
        &["libtuzofoundation.dylib"]
    } else if cfg!(target_os = "windows") {
        &["libtuzofoundation.dll", "tuzofoundation.dll"]
    } else {
        &["libtuzofoundation.so"]
    };
    let d = std::path::Path::new(dir);
    names.iter().copied().find(|n| d.join(n).is_file())
}

/// Find a precompiled Foundation library, same policy as `find_libtuzo`:
/// next to the binary first, then known install/dev locations, then the
/// user's `-L` dirs. Returns the DIRECTORY that holds `libtuzofoundation.a`.
fn find_libtuzofoundation(custom_libs: &[String]) -> Option<String> {
    if let Ok(exe_path) = compiler_executable() {
        if let Some(exe_dir) = exe_path.parent() {
            let lib_path = exe_dir.join("libtuzofoundation.a");
            if lib_path.exists() {
                return Some(exe_dir.to_string_lossy().to_string());
            }
            if let Some(prefix) = exe_dir.parent() {
                let lib_dir = prefix.join("lib");
                if lib_dir.join("libtuzofoundation.a").is_file() {
                    return Some(lib_dir.to_string_lossy().into_owned());
                }
            }
            // In-repo dev layout: target/debug/tuzoc → target/foundation —
            // derived from the BINARY's location, not the process cwd, so
            // the auto-link holds no matter which directory tuzoc runs from
            // (harnesses and test runners cd into test directories).
            if let Some(repo_target) = exe_dir.parent() {
                let lib_path = repo_target.join("foundation/libtuzofoundation.a");
                if lib_path.exists() {
                    return Some(lib_path.parent().unwrap().to_string_lossy().to_string());
                }
            }
        }
    }
    let mut paths = vec![
        "target/foundation".to_string(), // in-repo dev location (build-foundation-lib.sh default)
        "/opt/tuzo/lib".to_string(),
        "/usr/local/lib/tuzo".to_string(),
    ];
    for p in custom_libs {
        paths.push(p.clone());
    }
    for p in &paths {
        let libpath = format!("{}/libtuzofoundation.a", p);
        if std::path::Path::new(&libpath).exists() {
            return Some(p.clone());
        }
    }
    None
}

/// Force every member of the static Foundation archive into the link.
///
/// Weak class metadata emitted by a declaration-only client resolves but does
/// not trigger ordinary archive extraction, so the archive's strong tables
/// would never be pulled in. `-force_load` / `--whole-archive` make the
/// archive the source of truth. `-Xlinker` is used for the path because the
/// `-Wl,-force_load,<path>` spelling breaks on directories containing commas.
fn push_foundation_force_link(args: &mut Vec<String>, archive: &std::path::Path) -> bool {
    match std::env::consts::OS {
        "macos" => {
            args.push("-Xlinker".to_string());
            args.push("-force_load".to_string());
            args.push("-Xlinker".to_string());
            args.push(archive.to_string_lossy().into_owned());
            true
        }
        "linux" => {
            args.push("-Xlinker".to_string());
            args.push("--whole-archive".to_string());
            args.push("-Xlinker".to_string());
            args.push(archive.to_string_lossy().into_owned());
            args.push("-Xlinker".to_string());
            args.push("--no-whole-archive".to_string());
            args.push("-lBlocksRuntime".to_string());
            true
        }
        _ => false,
    }
}

/// The archive an explicit `-ltuzofoundation` will actually resolve to:
/// the user's `-L` dirs first (linker search order), then the default lookup.
fn explicit_foundation_archive(lib_dirs: &[String]) -> Option<std::path::PathBuf> {
    for dir in lib_dirs {
        let p = std::path::Path::new(dir).join("libtuzofoundation.a");
        if p.is_file() {
            return Some(p);
        }
    }
    find_libtuzofoundation(lib_dirs)
        .map(|d| std::path::Path::new(&d).join("libtuzofoundation.a"))
        .filter(|p| p.is_file())
}

fn find_foundation_slots(lib_dirs: &[String], libs: &[String]) -> Option<String> {
    let archive = if libs.iter().any(|lib| lib == "tuzofoundation") {
        explicit_foundation_archive(lib_dirs)
    } else {
        find_libtuzofoundation(lib_dirs).map(|dir| Path::new(&dir).join("libtuzofoundation.a"))
    }?;
    let seed = archive.with_extension("slots");
    seed.is_file().then(|| seed.to_string_lossy().into_owned())
}

/// A `lib<name>.templates` manifest shipped beside a precompiled archive.
///
/// WHY THIS EXISTS
/// ---------------
/// A precompiled library carries only the specializations its own TUs demanded
/// when it was built. A client that spells a NEW one (`Box<MyType *>`) gets no
/// method body out of the archive: codegen can only emit an empty weak stub, so
/// the link succeeds and the first dispatch jumps to NULL. The manifest names
/// the template sources the library was built from, so the driver can compile
/// just the demanded specialization and link it in — the library keeps shipping
/// binaries, its templates stay the source of truth.
///
/// Format (line-oriented, `#` starts a comment):
///   root     <dir relative to this manifest, or absolute>
///   surface  <header imported first, relative to root>
///   template <Class> <TypeParam...> <source .tuzo, relative to root>
///   defined  <flat>   (metadata symbol the archive already defines)
struct TemplateManifest {
    /// Directory every path in this manifest is relative to (already joined).
    root: std::path::PathBuf,
    /// Declaration header the library TU was compiled against. Importing the
    /// same one keeps this specialization's public vtable segment — and so its
    /// `__sig` — identical to the archive's TUs.
    surface: String,
    /// (class name, type parameters, source path relative to `root`).
    templates: Vec<(String, Vec<String>, String)>,
    /// Metadata flats the archive already defines; a demand matching one needs
    /// no instantiation (and would otherwise be a duplicate definition).
    defined: std::collections::HashSet<String>,
}

impl TemplateManifest {
    fn parse(path: &str) -> Option<TemplateManifest> {
        let text = fs::read_to_string(path).ok()?;
        let dir = Path::new(path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let mut root = dir.clone();
        let mut surface = String::new();
        let mut templates: Vec<(String, Vec<String>, String)> = Vec::new();
        let mut defined = std::collections::HashSet::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split_whitespace();
            match it.next() {
                Some("root") => {
                    if let Some(p) = it.next() {
                        let p = Path::new(p);
                        root = if p.is_absolute() {
                            p.to_path_buf()
                        } else {
                            dir.join(p)
                        };
                    }
                }
                Some("surface") => {
                    if let Some(p) = it.next() {
                        surface = p.to_string();
                    }
                }
                Some("template") => {
                    let class = it.next()?.to_string();
                    let rest: Vec<&str> = it.collect();
                    // One type parameter and a source path is the minimum a
                    // usable entry can have (`template Box T Box.tuzo`).
                    if rest.len() < 2 {
                        continue;
                    }
                    let src = rest[rest.len() - 1].to_string();
                    let params = rest[..rest.len() - 1]
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                    templates.push((class, params, src));
                }
                Some("defined") => {
                    if let Some(f) = it.next() {
                        defined.insert(f.to_string());
                    }
                }
                _ => {}
            }
        }
        // No surface or no template entry: the file cannot drive an
        // instantiation, so treat it as absent instead of failing a build.
        if surface.is_empty() || templates.is_empty() {
            return None;
        }
        Some(TemplateManifest {
            root,
            surface,
            templates,
            defined,
        })
    }

    fn template_for(&self, base: &str) -> Option<&(String, Vec<String>, String)> {
        self.templates.iter().find(|(c, _, _)| c == base)
    }
}

/// Every template manifest this link can use: an explicit `--template-manifest`
/// wins, otherwise `lib<name>.templates` next to each archive the link pulls in.
/// No manifest simply means "the library shipped binaries only" — exactly the
/// pre-#3 behaviour, no new failure mode.
fn find_template_manifests(
    explicit: Option<&String>,
    lib_dirs: &[String],
    libs: &[String],
) -> Vec<TemplateManifest> {
    if let Some(p) = explicit {
        return match TemplateManifest::parse(p) {
            Some(m) => vec![m],
            None => {
                i18n::error(i18n::invalid_manifest(p));
                std::process::exit(1);
            }
        };
    }
    let mut names: Vec<String> = libs.to_vec();
    // The Foundation archive is auto-linked for declaration-only clients, so
    // its manifest has to be discovered the same way (by lib name, not by the
    // user spelling `-ltuzofoundation`).
    names.push("tuzofoundation".to_string());
    names.sort();
    names.dedup();
    let mut dirs: Vec<String> = lib_dirs.to_vec();
    if let Some(fdir) = find_libtuzofoundation(lib_dirs) {
        dirs.push(fdir);
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in &dirs {
        for n in &names {
            let p = format!("{}/lib{}.templates", d, n);
            if !seen.insert(p.clone()) {
                continue;
            }
            if let Some(m) = TemplateManifest::parse(&p) {
                out.push(m);
            }
        }
    }
    out
}

/// Layout base shipped beside an archive (`lib<name>.slots`). A library that
/// pins its slot assignment freezes a prefix every client TU must reproduce:
/// without it, a client whose own imports add ANY selector can shift a library
/// class's slot indices and trip R3 at startup. Only consulted when the user
/// passed no `--slots`; never written back (the file belongs to the library).
fn find_slots_seed(lib_dirs: &[String], libs: &[String]) -> Option<String> {
    let mut names: Vec<String> = libs.to_vec();
    // Same reasoning as find_template_manifests: the Foundation archive is
    // auto-linked by name, so it is never spelled `-ltuzofoundation`.
    names.push("tuzofoundation".to_string());
    names.sort();
    names.dedup();
    let mut dirs: Vec<String> = lib_dirs.to_vec();
    if let Some(fdir) = find_libtuzofoundation(lib_dirs) {
        dirs.push(fdir);
    }
    for d in &dirs {
        for n in &names {
            let p = format!("{}/lib{}.slots", d, n);
            if std::path::Path::new(&p).is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn spelling_is_erased_template(spelling: &str, params: &[String]) -> bool {
    let Some(lt) = spelling.find('<') else {
        return true;
    };
    let Some(gt) = spelling.rfind('>') else {
        return true;
    };
    if gt < lt {
        return true;
    }
    let mut depth = 0usize;
    let mut cur = String::new();
    let mut args = Vec::new();
    for ch in spelling[lt + 1..gt].chars() {
        match ch {
            '<' => {
                depth += 1;
                cur.push(ch);
            }
            '>' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                args.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    args.push(cur);
    args.iter().all(|a| {
        let bare = a.trim().trim_end_matches('*').trim();
        params.iter().any(|p| p == bare)
    })
}

fn create_run_dir() -> std::io::Result<PathBuf> {
    create_run_dir_in(&env::temp_dir())
}

fn create_run_dir_in(parent: &Path) -> std::io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    for id in 0u64.. {
        let path = parent.join(format!("tuzoc-run-{}-{id}", std::process::id()));
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

fn run_binary(path: &Path, args: &[String]) -> i32 {
    let executable = if path.is_absolute() {
        path.to_path_buf()
    } else {
        Path::new(".").join(path)
    };
    let status = Command::new(executable).args(args).status();
    let _ = fs::remove_file(path);
    match status {
        Ok(status) => match status.code() {
            Some(code) => code,
            None => match exit_signal(&status) {
                Some(signal) => {
                    i18n::error(i18n::program_signal(signal, signal_name(signal)));
                    128 + signal
                }
                None => {
                    i18n::error(i18n::program_abnormal());
                    1
                }
            },
        },
        Err(error) => {
            i18n::error(i18n::cannot_execute(path.display(), error));
            1
        }
    }
}

/// The signal that killed a child, if it was killed rather than exiting.
/// `ExitStatus::code()` is `None` in that case — which is how a crash used to
/// reach the user as a bare `1` with no explanation at all.
#[cfg(unix)]
fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn exit_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// Name for the signals a crashing program realistically dies of. Only the
/// numbers that agree across platforms are named (SIGBUS is 7 on Linux and 10
/// on Darwin, so it stays unnamed rather than lying on one of them); anything
/// else reports the bare number.
fn signal_name(n: i32) -> &'static str {
    match n {
        2 => "SIGINT",
        4 => "SIGILL",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => "signal",
    }
}

/// The C for a specialization is machine-made glue compiled for a concrete
/// type argument — the library it came from is built `-w` for exactly that
/// reason. Keep its diagnostics out of the user's build without silencing the
/// user's own translation units: the pragma is scoped to this one file and sits
/// above the inlined headers.
fn quiet_generated_glue(path: &str) {
    let Ok(src) = fs::read_to_string(path) else {
        return;
    };
    if src.starts_with("/* tuzoc: generated glue") {
        return;
    }
    let guarded = "/* tuzoc: generated glue — see instantiate_shipped_templates */\n\
#if defined(__clang__)\n\
#pragma clang diagnostic ignored \"-Weverything\"\n\
#elif defined(__GNUC__)\n\
#pragma GCC diagnostic ignored \"-Wall\"\n\
#endif\n";
    let _ = fs::write(path, format!("{}{}", guarded, src));
}

/// Compile one specialization per satisfied demand straight out of the shipped
/// template sources, returning the generated C files for the link step.
///
/// Only spelling strings travel between processes; the type substitution stays
/// inside the compiler, so every specialization still has exactly one
/// authoritative definition (R2). Transitively demanded specializations are
/// followed through the child's own demand manifest, the same closure the
/// multi-TU driver runs for source TUs.
fn instantiate_shipped_templates(
    pass: &TuPass,
    manifests: &[TemplateManifest],
    demands: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut queue: Vec<String> = demands
        .iter()
        .filter(|d| !d.trim().is_empty())
        .cloned()
        .collect();
    queue.sort();
    queue.dedup();
    while let Some(demand) = queue.pop() {
        if !done.insert(demand.clone()) {
            continue;
        }
        let base = demand
            .split('<')
            .next()
            .unwrap_or(&demand)
            .trim()
            .to_string();
        let Some(m) = manifests.iter().find(|m| m.template_for(&base).is_some()) else {
            continue;
        };
        let (_, params, rel_src) = m.template_for(&base).unwrap();
        // `Box<T>` inside the template body is the erased template, not a
        // specialization of it.
        if spelling_is_erased_template(&demand, params) {
            continue;
        }
        let flat = codegen::symbol_flat_name(&demand);
        // The archive already defines this one: instantiating it again would
        // collide with the library's own body.
        if m.defined.contains(&flat) {
            continue;
        }
        let src_path = m.root.join(rel_src);
        let body = match fs::read_to_string(&src_path) {
            Ok(b) => b,
            Err(e) => {
                i18n::error(i18n::cannot_read_template(src_path.display(), base, e));
                std::process::exit(1);
            }
        };
        // The wrapper mirrors how the library itself was built: the shared
        // declaration surface first, then the template source. That keeps this
        // TU's public vtable segment (and `__sig`) identical to the archive's.
        let tmp = std::env::temp_dir().join(format!("tuzoc-inst-{}-{}", std::process::id(), flat));
        let _ = fs::create_dir_all(&tmp);
        let wrapper = tmp.join(format!("{}.template.tuzo", flat));
        let out_c = tmp.join(format!("{}.c", flat));
        let dem = tmp.join(format!("{}.demands", flat));
        let text = format!(
            "// generated: specialization of {} out of a shipped template source\n#import <{}>\n{}",
            base, m.surface, body
        );
        if let Err(e) = fs::write(&wrapper, text) {
            i18n::error(i18n::cannot_write_wrapper(wrapper.display(), e));
            std::process::exit(1);
        }
        // Include order matters: the manifest root (its `surface`) first, then
        // the library's own directory, then whatever the user passed.
        let mut incs: Vec<String> = vec![m.root.to_string_lossy().to_string()];
        let inner = m.root.join("Foundation");
        if inner.is_dir() {
            incs.push(inner.to_string_lossy().to_string());
        }
        incs.extend(pass.include_dirs.iter().cloned());
        let tpass = TuPass {
            include_dirs: &incs,
            ..*pass
        };
        if pass.verbose {
            eprintln!(
                "[tuzoc] {}",
                i18n::verbose_template_pass(&demand, out_c.display())
            );
        }
        if !tpass.run_template(
            &wrapper.to_string_lossy(),
            &out_c.to_string_lossy(),
            &demand,
            &dem.to_string_lossy(),
        ) {
            i18n::error(i18n::cannot_instantiate(demand, src_path.display()));
            std::process::exit(1);
        }
        quiet_generated_glue(&out_c.to_string_lossy());
        // A cloned body may itself demand further specializations (the same
        // transitive chain the multi-TU closure follows between processes).
        if let Ok(ds) = fs::read_to_string(&dem) {
            for d in ds.lines().map(|l| l.trim()).filter(|l| !l.is_empty()) {
                if !done.contains(d) {
                    queue.push(d.to_string());
                }
            }
        }
        out.push(out_c.to_string_lossy().to_string());
    }
    out
}

/// Extract the target of an `#import <...>` directive, if any.
fn import_angle_target(t: &str) -> Option<&str> {
    let start = t.find('<')?;
    let end = start + t[start..].find('>')?;
    Some(&t[start + 1..end])
}

/// Extract the target of an `#import "..."` directive, if any.
fn import_quoted_target(t: &str) -> Option<&str> {
    let start = t.find('"')?;
    let rest = &t[start + 1..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// What a TU — or anything it transitively `#import`s — pulls in from
/// Foundation. `Surface` means declarations only (`Foundation.htu` or a
/// per-class `.htu`): such a client needs the precompiled library, and its
/// weak metadata needs the archive force-extracted. `Implementation` means a
/// Foundation `*.tuzo` is inlined (the self-contained umbrella
/// `Foundation.tuzo` or a per-class `NPString.tuzo`); auto-linking the
/// precompiled library would add a competing strong copy of the class tables
/// whose Foundation-only vtable sig wins the weak merge and trips the
/// cross-TU `__sig` check (tests/multi_tu/12_native_multi_input, and
/// cross_file_test.tuzo whose Foundation arrives via `diamond_base.htu`).
///
/// Checked at the SOURCE level on purpose: generated-C text markers cannot
/// distinguish definitions from references (prototypes, vtable slots and
/// stub instances all mention `NP<Class>_*`). Resolution mirrors the
/// preprocessor's search roots (the importing file's directory, bundle
/// `include/` + `include/Foundation/`), and only imports resolving INTO the
/// real Foundation count — a user's own `X.tuzo` or a shadowing directory is
/// ignored. Commented-out `#import` lines never match (they do not start
/// with `#import`); block comments are not handled (none in the bundled
/// headers).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FoundationImportKind {
    None,
    Surface,
    Implementation,
}

fn is_foundation_named_import(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("@import")
        .is_some_and(|rest| {
            rest.starts_with(char::is_whitespace)
                && rest
                    .trim()
                    .strip_suffix(';')
                    .is_some_and(|name| name.trim_end() == "Foundation")
        })
}

fn tu_foundation_imports(path: &str) -> FoundationImportKind {
    let bundle = resolve_bundle_root();
    let mut visited = std::collections::HashSet::new();
    foundation_import_scan(std::path::Path::new(path), &bundle, &mut visited)
}

fn foundation_import_scan(
    path: &std::path::Path,
    bundle: &std::path::Path,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
) -> FoundationImportKind {
    if !visited.insert(path.to_path_buf()) {
        return FoundationImportKind::None;
    }
    let Ok(src) = fs::read_to_string(path) else {
        return FoundationImportKind::None;
    };
    let foundation = bundle.join("include").join("Foundation");
    let file_dir = path.parent();
    let mut kind = FoundationImportKind::None;
    for line in src.lines() {
        let t = line.trim_start();
        if is_foundation_named_import(t) {
            kind = kind.max(FoundationImportKind::Surface);
            continue;
        }
        if !t.starts_with("#import") {
            continue;
        }
        let target = match import_angle_target(t).or_else(|| import_quoted_target(t)) {
            Some(x) => x,
            None => continue,
        };
        if !(target.ends_with(".htu") || target.ends_with(".tuzo")) {
            continue;
        }
        // Resolution order mirrors the preprocessor: the importing file's
        // own directory first, then the bundle's include roots.
        let mut roots: Vec<std::path::PathBuf> = Vec::new();
        if let Some(d) = file_dir {
            roots.push(d.to_path_buf());
        }
        roots.push(bundle.join("include"));
        roots.push(foundation.clone());
        let Some(resolved) = roots.iter().map(|r| r.join(target)).find(|p| p.exists()) else {
            continue;
        };
        if resolved.starts_with(&foundation) {
            kind = kind.max(if target.ends_with(".tuzo") {
                FoundationImportKind::Implementation
            } else {
                FoundationImportKind::Surface
            });
        }
        kind = kind.max(foundation_import_scan(&resolved, bundle, visited));
        if kind == FoundationImportKind::Implementation {
            return kind;
        }
    }
    kind
}

fn clang_line_column_to_offset(text: &str, line_no: usize, column_no: usize) -> Option<usize> {
    if line_no == 0 || column_no == 0 {
        return None;
    }
    let line_start = text
        .split_inclusive('\n')
        .take(line_no - 1)
        .try_fold(0usize, |sum, line| sum.checked_add(line.len()))?;
    let line = text.split_inclusive('\n').nth(line_no - 1)?;
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let offset = column_no - 1;
    (offset <= line.len() && line.is_char_boundary(offset)).then(|| line_start + offset)
}

fn remap_clang_diagnostics(
    diagnostics: &str,
    c_text: &str,
    map: &SourceMapFile,
    source_contents: &[(String, String)],
) -> String {
    let mut output = String::with_capacity(diagnostics.len());
    for line in diagnostics.split_inclusive('\n') {
        // clang wraps the location in SGR escapes when color is on; match on
        // the plain text and put the escapes back in front of the rewrite.
        let (style, body) = split_leading_ansi(line);
        let physical_rest = (!map.generated.path.is_empty())
            .then(|| body.strip_prefix(&format!("{}:", map.generated.path)))
            .flatten();
        let logical = map.sources.iter().find_map(|source| {
            body.strip_prefix(&format!("{}:", source.path))
                .map(|rest| (source, rest))
        });
        let Some(rest) = physical_rest.or_else(|| logical.map(|(_, rest)| rest)) else {
            output.push_str(line);
            continue;
        };
        let Some((line_text, rest)) = rest.split_once(':') else {
            output.push_str(line);
            continue;
        };
        let Some((col_text, tail)) = rest.split_once(':') else {
            output.push_str(line);
            continue;
        };
        let (Ok(source_line), Ok(col_no)) = (line_text.parse::<u32>(), col_text.parse::<usize>())
        else {
            output.push_str(line);
            continue;
        };
        let c_offset = if physical_rest.is_some() {
            clang_line_column_to_offset(c_text, source_line as usize, col_no)
        } else {
            let mut candidates = map.mappings.iter().filter_map(|mapping| {
                if mapping.synthetic || mapping.src_id != Some(logical?.0.id) {
                    return None;
                }
                let start = mapping.src_line_start?;
                let end = mapping.src_line_end?;
                if source_line < start || source_line > end {
                    return None;
                }
                let c_line = mapping.c_start_line.checked_add(source_line - start)?;
                (c_line <= mapping.c_end_line).then_some(c_line)
            });
            let first = candidates.next();
            if candidates.next().is_some() {
                None
            } else {
                first.and_then(|line| clang_line_column_to_offset(c_text, line as usize, col_no))
            }
        };
        let Some(c_offset) = c_offset else {
            output.push_str(line);
            continue;
        };
        let Some((src_id, src_offset)) = map.source_offset(c_offset as u64) else {
            output.push_str(line);
            continue;
        };
        let Some(source) = map.sources.iter().find(|entry| entry.id == src_id) else {
            output.push_str(line);
            continue;
        };
        let Some((_, source_text)) = source_contents
            .iter()
            .find(|(path, _)| path == &source.path)
        else {
            output.push_str(line);
            continue;
        };
        let Ok(offset) = usize::try_from(src_offset) else {
            output.push_str(line);
            continue;
        };
        if offset > source_text.len() || !source_text.is_char_boundary(offset) {
            output.push_str(line);
            continue;
        }
        let source_line = source_text[..offset]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        let source_col = offset
            - source_text[..offset]
                .rfind('\n')
                .map_or(0, |index| index + 1)
            + 1;
        output.push_str(style);
        output.push_str(&format!(
            "{}:{}:{}:{}",
            source.path, source_line, source_col, tail
        ));
    }
    output
}

/// Split the SGR/CSI escape prefix clang puts before a diagnostic location
/// (`\x1b[1m`) from the text that follows.
fn split_leading_ansi(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut end = 0;
    while bytes.get(end) == Some(&0x1b) {
        let mut next = end + 1;
        if bytes.get(next) == Some(&b'[') {
            next += 1;
            while next < bytes.len() && !(0x40..=0x7e).contains(&bytes[next]) {
                next += 1;
            }
            if next < bytes.len() {
                next += 1;
            }
        } else if next < bytes.len() {
            next += 1;
        }
        end = next;
    }
    line.split_at(end)
}

fn merge_compiler_diagnostics(frontend: &mut [cst::Diagnostic], compiler: Vec<u8>) -> Vec<u8> {
    use tuzoc::pipeline::{render_cli_diagnostics, sort_by_source_position};

    let Ok(native) = std::str::from_utf8(&compiler) else {
        if frontend.is_empty() {
            return compiler;
        }
        let mut output = render_cli_diagnostics(frontend).into_bytes();
        output.push(b'\n');
        output.extend(compiler);
        return output;
    };

    let mut blocks = Vec::new();
    let color = std::io::stderr().is_terminal();
    for diagnostic in frontend {
        let position = (diagnostic.file.as_str(), diagnostic.line, diagnostic.col);
        let text =
            tuzoc::pipeline::render_cli_diagnostic_lines(std::slice::from_ref(diagnostic), color);
        blocks.push((position, text + "\n"));
    }
    let mut prefix = String::new();
    let mut trailer = String::new();
    let mut primary = None::<usize>;
    for line in native.split_inclusive('\n') {
        let (_, body) = split_leading_ansi(line);
        let located = body.split_once(": ").and_then(|(location, rest)| {
            let (file_and_line, col) = location.rsplit_once(':')?;
            let (file, row) = file_and_line.rsplit_once(':')?;
            let (_, message) = split_leading_ansi(rest);
            Some((
                file,
                row.parse::<usize>().ok()?,
                col.parse::<usize>().ok()?,
                message,
            ))
        });
        if let Some((file, row, col, _)) = located.filter(|(_, _, _, message)| {
            ["error:", "warning:", "fatal error:"]
                .iter()
                .any(|tag| message.starts_with(tag))
        }) {
            prefix.push_str(line);
            blocks.push(((file, row, col), std::mem::take(&mut prefix)));
            primary = Some(blocks.len() - 1);
        } else if let Some(index) = primary.filter(|_| {
            body.starts_with(char::is_whitespace)
                || located.is_some_and(|(_, _, _, message)| message.starts_with("note:"))
                || body.starts_with("fix-it:")
        }) {
            blocks[index].1.push_str(line);
        } else if body.starts_with("In file included from ")
            || body.contains(": In function ")
            || !prefix.is_empty()
        {
            primary = None;
            prefix.push_str(line);
        } else {
            primary = None;
            trailer.push_str(line);
        }
    }
    sort_by_source_position(&mut blocks, |(position, _)| *position);
    let mut output = blocks.into_iter().map(|(_, text)| text).collect::<String>();
    output.push_str(&trailer);
    output.push_str(&prefix);
    output.into_bytes()
}

fn compile_to_binary(
    cc: &[String],
    c_code: &str,
    bin_path: &str,
    include_dirs: &[String],
    lib_dirs: &[String],
    libs: &[String],
    asm_files: &[String],
    extra_c_files: &[String],
    extra_objects: &[String],
    frameworks: &[String],
    arch: Option<&str>,
    verbose: bool,
    no_libc: bool,
    nostdinc: bool,
    shared: bool,
    assembly_only: bool,
    foundation_impl_inlined: bool,
    foundation_surface_imported: bool,
    debug_symbols: bool,
    opt_level: Option<&str>,
    dead_strip: bool,
    eh_checked: bool,
    c23: bool,
    source_map: Option<&SourceMapFile>,
    source_contents: &[(String, String)],
    sidecar_path: Option<&str>,
    frontend: &mut [cst::Diagnostic],
) {
    // Compiler may be multi-word (e.g. `zig cc`): program + leading args.
    let program = cc.first().map(|s| s.as_str()).unwrap_or("clang");
    let cc_extra: Vec<String> = cc.get(1..).unwrap_or(&[]).to_vec();
    if verbose {
        eprintln!("[tuzoc] {}", i18n::verbose_compiling(cc.join(" ")));
    }
    let self_dir = resolve_bundle_root();
    let include_root = self_dir.join("include");
    let foundation_include = self_dir.join("include").join("Foundation");
    let runtime_c = self_dir.join("include").join("tuzo").join("runtime.c");
    if verbose {
        eprintln!("[tuzoc]   self_dir={:?}", self_dir);
        eprintln!("[tuzoc]   runtime_c={:?}", runtime_c);
    }
    // `-x none` resets the language mode after the stdin code so the file
    // inputs below compile as their own languages. Only add it when something
    // actually follows: a trailing `-x none` with no input files makes clang
    // warn "'-x none' after last input file has no effect" — which real clang
    // backends surface in stderr diffs (the removed `-w` force-feed used to
    // silence even this).
    let has_file_inputs =
        !extra_c_files.is_empty() || !extra_objects.is_empty() || !asm_files.is_empty();
    let clang_c = c_code.to_string();
    let clang_c_path = match write_clang_temp_file(clang_c.as_bytes(), "c") {
        Ok(path) => path,
        Err(e) => {
            i18n::error(i18n::cannot_write_temp_c(e));
            std::process::exit(1);
        }
    };
    let clang_c_path = clang_c_path.to_string_lossy().to_string();
    let mut compile_map = source_map.cloned();
    if let Some(map) = compile_map.as_mut() {
        map.generated.path = clang_c_path.clone();
        if let Some(path) = sidecar_path {
            if let Err(error) = fs::write(path, map.to_json()) {
                let _ = fs::remove_file(&clang_c_path);
                i18n::error(i18n::cannot_write(path, error));
                std::process::exit(1);
            }
        }
    }
    let mut clang_args = vec!["-x".to_string(), "c".to_string(), clang_c_path.clone()];
    // clang colors diagnostics only when ITS stderr is a terminal, and tuzoc
    // captures stderr to remap locations — so a terminal user would otherwise
    // always get uncolored backend warnings. Ask for color explicitly and let
    // `remap_clang_diagnostics` carry the SGR prefix through the rewrite.
    if std::io::stderr().is_terminal() {
        clang_args.push("-fdiagnostics-color=always".to_string());
    }
    if foundation_impl_inlined {
        // A self-contained TU compiles the Foundation implementation sources
        // itself. Their ObjC-style up/down object-pointer conversions are
        // valid (NPObject is the common prefix), but upstream Clang 23 treats
        // -Wincompatible-pointer-types as a hard error even under -w. Keep the
        // compatibility waiver scoped to Foundation-bearing compiles.
        clang_args.push("-Wno-incompatible-pointer-types".to_string());
    }
    // `-std=c23` selects the source dialect for the Tuzo front end; the
    // generated C keeps C23-only spellings verbatim (`_BitInt`, `constexpr`,
    // `typeof_unqual`, fixed-underlying enums), so the backend must read the
    // same dialect or reject its own input.
    if c23 {
        clang_args.push("-std=c23".to_string());
    }
    if has_file_inputs {
        clang_args.push("-x".to_string());
        clang_args.push("none".to_string());
    }
    if shared {
        // `-shared` is a gcc/clang shared flag (Linux → .so). Darwin's clang
        // accepts it too, but `-dynamiclib` is the platform convention for a
        // Mach-O .dylib. Pick per-OS so both toolchains stay in their idiom.
        if std::env::consts::OS == "macos" {
            clang_args.push("-dynamiclib".to_string());
        } else {
            clang_args.push("-shared".to_string());
        }
    }
    if no_libc {
        // Bare-metal freestanding flags
        clang_args.push("-ffreestanding".to_string());
        clang_args.push("-fno-builtin".to_string());
        clang_args.push("-fno-stack-protector".to_string());
        clang_args.push("-fno-pic".to_string());
        clang_args.push("-fno-pie".to_string());
        clang_args.push("-fno-asynchronous-unwind-tables".to_string());
        clang_args.push("-nostdlib".to_string());
        if let Some(a) = arch {
            if a.contains("86") || a.contains("x86_64") {
                clang_args.push("-mno-sse".to_string());
                clang_args.push("-mno-mmx".to_string());
                clang_args.push("-mno-red-zone".to_string());
            }
        }
    }
    if nostdinc {
        // Orthogonal include-path control: strip the system include search
        // path only (no other bare-metal flags). Headers must come from the
        // user's -I dirs — note -nostdinc also removes the compiler's builtin
        // freestanding set, so stdint.h/stddef.h/stdbool.h must be supplied.
        clang_args.push("-nostdinc".to_string());
    }
    // Cross-target ARCH selection (e.g. `-arch x86_64` to build via Rosetta).
    if let Some(a) = arch {
        clang_args.push("-arch".to_string());
        clang_args.push(a.to_string());
    }
    // Optimization level. Left to the C compiler, the default is -O0, which
    // made every build ~2x slower than it needs to be: measured on
    // tests/tuzo_foundation_bfs_benchmark, -O0 → -O2 is 1.48x on the
    // Foundation-container path and 2.08x on the raw C path, and -O2 → -O3
    // another 14–17% — at an unchanged binary size (the class metadata, not the
    // code, dominates the file). -O3 is also what the precompiled Foundation
    // library is built with (`FOUNDATION_CFLAGS` defaults to -O3), so the client
    // and the library now agree.
    //
    // Debug symbols (plan 阶段 3): `-g` keeps its historical `-g -O0` preset so
    // DWARF (via the `#line` directives when enabled) points back at a
    // debuggable .tuzo/.htu frame. An explicit -O<level> overrides either
    // default — clang takes the last -O on the line, and this is that last one.
    if debug_symbols {
        clang_args.push("-g".to_string());
    }
    clang_args.push(match opt_level {
        Some(level) => level.to_string(),
        None if debug_symbols => "-O0".to_string(),
        // The sjlj (legacy) backend keeps its historical -O0 default: its
        // generated `setjmp`/`longjmp` state machine leaves locals that survive
        // a longjmp non-volatile, so the optimizer caches them in registers and
        // the handler reads stale values. Measured on tests/full_syntax_test.tuzo
        // §4.8/4.9/4.10 (bare-metal and hosted alike): -O0 gives the documented
        // 211/11/11, while -O2/-O3 give 210/10/10 — silently wrong, no
        // diagnostic. `checked` (the default backend) has no such coupling and
        // keeps -O3. An explicit -O<level> still wins here.
        None if !eh_checked => "-O0".to_string(),
        None => "-O3".to_string(),
    });
    // Additional translation units (multi-input mode): plain file inputs on
    // the driver line — the C compiler compiles each TU and links everything
    // in the same invocation (same shape as the bundled runtime.c below).
    for c in extra_c_files {
        clang_args.push(c.clone());
    }
    // Precompiled objects/archives (positional extra inputs): linked as-is.
    for obj in extra_objects {
        clang_args.push(obj.clone());
    }
    // Real assembly (.s) / object (.o) files: assembled/linked alongside.
    for asm_file in asm_files {
        clang_args.push(asm_file.clone());
    }
    // Apple frameworks to link (e.g. `-framework Cocoa`): lets Tuzo programs
    // link against ObjC bridges (or the runtime) via a thin C API.
    for fw in frameworks {
        clang_args.push("-framework".to_string());
        clang_args.push(fw.clone());
    }
    // Legacy (sjlj) EH keeps the synchronous async driver: longjmp cannot
    // unwind across a coroutine stack, so runtime.c must not switch to the
    // stackful scheduler on those builds.
    if !eh_checked {
        clang_args.push("-D__TUZO_ASYNC_M2".to_string());
    }
    clang_args.push("-I".to_string());
    clang_args.push(include_root.to_string_lossy().to_string());
    clang_args.push("-I".to_string());
    clang_args.push(foundation_include.to_string_lossy().to_string());
    clang_args.push("-o".to_string());
    clang_args.push(bin_path.to_string());
    for d in include_dirs {
        clang_args.push("-I".to_string());
        clang_args.push(d.clone());
    }
    if assembly_only {
        // Clang Driver.cpp: Driver::getFinalPhase stops -S before assembly/linking.
        clang_args.push("-S".to_string());
    } else if no_libc {
        // Freestanding: user provides their own runtime (TUZO_CLASS_$_tuzo_root,
        // exception state, etc.).  Do NOT link the bundled runtime.c (which
        // depends on libc malloc, __thread, etc.).
        if verbose {
            eprintln!("[tuzoc] {}", i18n::verbose_bare_metal());
        }
    } else if shared {
        // Shared library: the runtime lives in the host executable — a module
        // must not carry its own copy (duplicate symbols / two metas). It talks
        // to the host through the ModAPI function-pointer table instead.
        if verbose {
            eprintln!("[tuzoc] {}", i18n::verbose_shared());
        }
    } else {
        // Link a prebuilt static libtuzo if one is available; otherwise compile
        // the bundled runtime.c source. Never both (duplicate symbols).
        // Legacy (sjlj) EH needs the source build: the prebuilt archive always
        // carries the stackful scheduler, and longjmp cannot cross its stacks.
        let source_runtime = if !eh_checked {
            if verbose {
                eprintln!("[tuzoc] {}", i18n::verbose_legacy_eh());
            }
            true
        } else if let Some(lib_path) = find_libtuzo(lib_dirs) {
            clang_args.push("-L".to_string());
            clang_args.push(lib_path);
            clang_args.push("-ltuzo".to_string());
            false
        } else {
            true
        };
        if source_runtime {
            if !has_file_inputs {
                // Reset the language mode after the stdin code before the
                // runtime source (no other file inputs followed).
                clang_args.push("-x".to_string());
                clang_args.push("none".to_string());
            }
            clang_args.push(runtime_c.to_string_lossy().to_string());
        }
    }
    // Platform link conveniences (host mode only). Detected from the GENERATED
    // code, so the ptuzoble (gcc) backend — which expands blocks away — is
    // automatically exempt. Extra TUs count too: a block literal in any TU
    // needs the blocks runtime at link time.
    let extras_have_blocks = extra_c_files
        .iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .any(|s| s.contains("(^"));
    if !no_libc && (c_code.contains("(^") || extras_have_blocks) {
        // Blocks: Apple's clang enables them by default, upstream clang (Linux)
        // does not — and needs the separate BlocksRuntime at link time
        // (apt install libblocksruntime-dev).
        clang_args.push("-fblocks".to_string());
        if std::env::consts::OS == "linux" && !shared && !assembly_only {
            clang_args.push("-lBlocksRuntime".to_string());
        }
    }
    if !assembly_only && !no_libc && !shared && std::env::consts::OS == "linux" {
        // macOS folds libm into libSystem (sin/cos link implicitly); Linux
        // needs an explicit -lm. The linker drops it when unused (--as-needed).
        clang_args.push("-lm".to_string());
    }
    // Dead stripping: drop functions/data the program never reaches. Tuzo's
    // link model pulls WHOLE archive members — a declaration-only client
    // references every class it sees, and each Foundation member's KVC wrapper
    // table references more classes — so a Foundation hello-world carries most
    // of Foundation. Measured: macOS `-dead_strip` 880 KB → 674 KB (−23%);
    // Linux `--gc-sections` 5.13 MB → 4.18 MB (−19%).
    //
    // Skipped for freestanding (the bare-metal user owns the link script and
    // may rely on sections `--gc-sections` would collect) and for shared-library
    // output (the host may call symbols this TU never references). `-fno-dead-strip`
    // opts out everywhere.
    if !assembly_only && !no_libc && !shared && dead_strip {
        if std::env::consts::OS == "macos" {
            // ld64 collects at symbol/section granularity; per-function sections
            // add nothing (measured identical output).
            clang_args.push("-Wl,-dead_strip".to_string());
        } else {
            // GNU ld / lld / mingw: --gc-sections only sees whole sections, so
            // the compiler must emit one section per function/variable first.
            clang_args.push("-ffunction-sections".to_string());
            clang_args.push("-fdata-sections".to_string());
            clang_args.push("-Wl,--gc-sections".to_string());
        }
    }
    // Link the precompiled Foundation library when one is findable — same
    // policy as libtuzo: found → its real tables win the link; not found →
    // silent no-op (a TU that imports Foundation.tuzo inlines the
    // implementations itself and needs no library). Skipped in freestanding
    // (the bare-metal user provides everything), shared mode (the host owns
    // the Foundation), and when any TU already inlines Foundation
    // implementations (`foundation_impl_inlined`, computed at the source
    // level in main): the archive's STRONG Foundation-only vtable would win
    // the weak merge and trip the __sig cross-TU check (multi_tu case 12).
    // Auto-link is for declaration-only clients (`Foundation.htu`) — the
    // ObjC model. An explicit `-l tuzofoundation` suppresses the auto one
    // (no duplicate), but still needs forced extraction for the same weak
    // metadata reason.
    //
    // A declaration-only client emits WEAK metadata for every class it does
    // not own, so its own references no longer satisfy the definition: the
    // link needs the archive's STRONG metadata. But an ordinary `-l` only
    // extracts archive members that resolve an undefined symbol, and weak
    // definitions are not "undefined" — the class's object would stay in the
    // archive and the client would dispatch through its zeroed weak table.
    // Force the archive in so the owner TU's strong tables win the merge.
    //
    // Static archive only, deliberately: linking the shared Foundation is
    // prototyped but broken for KVC-driven code — see the KNOWN ISSUE note on
    // `foundation_shared_name` above. Do not switch this to the shared library
    // without fixing the metadata interposition first.
    if !assembly_only && !no_libc && !shared && !foundation_impl_inlined {
        if libs.iter().any(|l| l == "tuzofoundation") {
            if foundation_surface_imported {
                if let Some(archive) = explicit_foundation_archive(lib_dirs) {
                    if verbose {
                        eprintln!(
                            "[tuzoc] {}",
                            i18n::verbose_force_foundation(archive.display())
                        );
                    }
                    if !push_foundation_force_link(&mut clang_args, &archive) {
                        if verbose {
                            eprintln!("[tuzoc] {}", i18n::verbose_force_load());
                        }
                    }
                }
            }
        } else if let Some(fdir) = find_libtuzofoundation(lib_dirs) {
            let archive = std::path::Path::new(&fdir).join("libtuzofoundation.a");
            if verbose {
                eprintln!("[tuzoc] {}", i18n::verbose_auto_foundation(&fdir));
            }
            if !foundation_surface_imported
                || !archive.is_file()
                || !push_foundation_force_link(&mut clang_args, &archive)
            {
                clang_args.push("-L".to_string());
                clang_args.push(fdir);
                clang_args.push("-ltuzofoundation".to_string());
            }
        }
    }
    // User link flags: -L dirs then -l libs, right before the implicit-libs
    // tail — linker resolution order matters (libs must follow the objects,
    // which are streamed via stdin at the end of clang_args).
    for d in lib_dirs {
        clang_args.push("-L".to_string());
        clang_args.push(d.clone());
    }
    for l in libs {
        clang_args.push(format!("-l{}", l));
    }
    // Backend diagnostics are NOT suppressed by default: `-w` used to hide
    // codegen-quality noise, but that also hid every C-standard violation
    // the front end doesn't catch yet. The generated C must be warning-clean
    // for a clean .tuzo — fix codegen at the source instead of silencing cc.

    let output = match Command::new(program)
        .args(&cc_extra)
        .args(&clang_args)
        .output()
    {
        Ok(output) => output,
        Err(e) => {
            let _ = fs::remove_file(&clang_c_path);
            i18n::error(i18n::cannot_execute_clang(e));
            std::process::exit(1);
        }
    };
    let render = |bytes: &[u8]| {
        let Ok(diagnostics) = std::str::from_utf8(bytes) else {
            return bytes.to_vec();
        };
        compile_map.as_ref().map_or_else(
            || bytes.to_vec(),
            |map| remap_clang_diagnostics(diagnostics, &clang_c, map, source_contents).into_bytes(),
        )
    };
    let rendered_stdout = render(&output.stdout);
    let rendered_stderr = merge_compiler_diagnostics(frontend, render(&output.stderr));
    let stdout_result = std::io::stdout().write_all(&rendered_stdout);
    let stderr_result = std::io::stderr().write_all(&rendered_stderr);
    let _ = fs::remove_file(&clang_c_path);
    if let Err(error) = stdout_result.and(stderr_result) {
        i18n::error(i18n::cannot_forward_output(error));
        std::process::exit(1);
    }
    if !output.status.success() {
        eprintln!("{}", i18n::compile_failed());
        std::process::exit(1);
    }
}

/// Interactive flag picker: shows all matching flags and lets the user select one.
/// `prefix` is either "-" or "--". Returns the chosen flag, or None on cancel/error.
fn interactive_flag_picker(prefix: &str) -> Option<&'static str> {
    let (single, double) = i18n::tuzoc_flags();
    let double_dash = prefix == "--";
    let list = if double_dash { double } else { single };
    let label = i18n::flag_group(double_dash);

    if list.is_empty() {
        eprintln!("{}", i18n::no_flags(label));
        return None;
    }

    println!("{}", i18n::flag_picker_title(label));
    for (i, (flag, desc)) in list.iter().enumerate() {
        println!("  {:>2}) {}  \x1b[2m{}\x1b[0m", i + 1, flag, desc);
    }
    println!("{}", i18n::flag_picker_cancel_item(list.len() + 1));
    print!("{}", i18n::flag_picker_prompt(list.len() + 1));
    let _ = std::io::stdout().flush();

    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        eprintln!("{}", i18n::cannot_read_selection());
        return None;
    }
    let trimmed = line.trim();

    if trimmed.is_empty() || trimmed == "0" || trimmed == (list.len() + 1).to_string() {
        println!("{}", i18n::flag_picker_cancelled());
        return None;
    }

    if let Ok(n) = trimmed.parse::<usize>() {
        if n >= 1 && n <= list.len() {
            let (flag, _) = list[n - 1];
            println!("{}", i18n::flag_picker_selected(flag));
            return Some(flag);
        }
    }

    // Allow typing the flag name directly
    if let Some((flag, _)) = list.iter().find(|(f, _)| *f == trimmed) {
        println!("{}", i18n::flag_picker_selected(flag));
        return Some(flag);
    }

    eprintln!("{}", i18n::invalid_selection(trimmed));
    None
}

fn norm_flag(s: &str) -> &str {
    if s.starts_with("--") {
        match s {
            "--rewrite-tuzo" => "-rewrite-tuzo",
            "--emit-tuir" => "-emit-tuir",
            "--pipeline" => "-pipeline",
            "--tuir-backend" => "-tuir-backend",
            "--target" => "-target",
            "--emit-c" => "-emit-c",
            "--emit-llvm" => "-emit-llvm",
            "--ftuzo-arc" => "-ftuzo-arc",
            "--fno-tuzo-arc" => "-fno-tuzo-arc",
            "--fno-checker" => "-fno-checker",
            "--eh" => "-eh",
            "--ffreestanding" => "-ffreestanding",
            "--nostdinc" => "-nostdinc",
            "--std" => "-std",
            "--no-comments" => "-no-comments",
            "--trace-refcount" => "-trace-refcount",
            "--trace-max-iters" => "-trace-max-iters",
            "--trace-no-color" => "-trace-no-color",
            "--Werror" | "--werror" => "-Werror",
            "--Wall" | "--wall" => "-Wall",
            "--emit-bridge-header" => "-emit-bridge-header",
            "--backend" => "-backend",
            "--arch" => "-arch",
            "--asm" => "-asm",
            "--verbose" => "-v",
            "--version" => "-V",
            _ => s,
        }
    } else {
        s
    }
}

/// Split `-flag=value` / `--flag=value` into a normalized flag and its inline
/// value. Without `=`, returns (normalized_flag, None) so callers fall back to
/// consuming the next argument. Currently applied to `-backend=<mode>`.
/// Optimization level accepted as a pure passthrough to the C compiler:
/// `-O`, `-O0`, `-O1`, `-O2`, `-O3`, `-Og`, `-Os`, `-Oz`, `-Ofast`.
///
/// tuzoc itself has no optimization level — it emits the same C either way — so
/// without the flag nothing is forwarded and the C compiler's own default
/// applies, exactly as before. Accepting the flag only stops these spellings
/// from being mistaken for input file names.
fn is_opt_flag(a: &str) -> bool {
    matches!(
        a,
        "-O" | "-O0" | "-O1" | "-O2" | "-O3" | "-Og" | "-Os" | "-Oz" | "-Ofast"
    )
}

/// `-std=<dialect>`: selects the tuzoc source dialect.
///
/// The value is joined with `=`, as in clang.
fn std_dialect(value: &str) -> SourceDialect {
    SourceDialect::from_flag(value).unwrap_or_else(|| {
        i18n::error(i18n::unsupported_standard(value.trim()));
        std::process::exit(1);
    })
}

fn missing_std_value() -> ! {
    i18n::error(i18n::missing_standard());
    std::process::exit(1);
}

fn split_flag_value(arg: &str) -> (&str, Option<&str>) {
    match arg.find('=') {
        Some(eq) => {
            let flag = norm_flag(&arg[..eq]);
            (flag, arg.get(eq + 1..))
        }
        None => (norm_flag(arg), None),
    }
}

fn is_tuzo_source(path: &str) -> bool {
    matches!(
        Path::new(path).extension().and_then(|ext| ext.to_str()),
        Some("tuzo" | "tuzom")
    )
}

fn main() {
    let mut args: Vec<String> = env::args().collect();
    let mut tuir_options = tuir_cli::Options::extract(&mut args).unwrap_or_else(|error| {
        i18n::error(error);
        std::process::exit(1);
    });
    let version = env!("TUZO_VERSION");

    // Bare "-" or "--" triggers an interactive flag picker.
    if args.len() > 1 && (args[1] == "-" || args[1] == "--") {
        if let Some(flag) = interactive_flag_picker(&args[1]) {
            // Re-execute with the chosen flag in place of the bare "-"/"--".
            let mut new_args: Vec<String> = Vec::with_capacity(args.len());
            new_args.push(args[0].clone());
            new_args.push(flag.to_string());
            new_args.extend_from_slice(&args[2..]);
            let status = std::process::Command::new(&new_args[0])
                .args(&new_args[1..])
                .status();
            match status {
                Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                Err(e) => {
                    eprintln!("{}", i18n::cannot_restart(e));
                    std::process::exit(1);
                }
            }
        } else {
            std::process::exit(1);
        }
    }

    // `tuzoc map …`: debugger adapter over the `.tuzo.map` sidecar (阶段 6).
    // Dispatched before flag parsing so it never collides with the compiler's
    // single-dash options and does not need an input .tuzo file.
    if args.len() > 1 && (args[1] == "map" || args[1] == "--map") {
        std::process::exit(map_cmd::run(&args[2..]));
    }

    // Check for --version / -V first (before any other parsing)
    if args.len() > 1 && (args[1] == "--version" || args[1] == "-V") {
        println!("{}", i18n::version(version));
        return;
    }

    // -gen-completions <shell> / --gen-completions <shell>: emit a completion script.
    if let Some(idx) = args
        .iter()
        .position(|a| a == "--gen-completions" || a == "-gen-completions")
    {
        if let Some(shell) = args.get(idx + 1) {
            gen_completions(shell);
        } else {
            i18n::error(i18n::missing_shell());
            std::process::exit(1);
        }
        return;
    }

    // Hidden --autocomplete mode (mirrors clang): prints matching flags for shell Tab completion.
    // The shell script calls `tuzoc --autocomplete=<whole-command-so-far>` or
    // `tuzoc --autocomplete "<whole-command-so-far>"`.
    if let Some(ac_arg) = args.iter().find(|a| a.starts_with("--autocomplete")) {
        // Strip the "--autocomplete[...]" prefix to get the raw command line.
        let raw = ac_arg.trim_start_matches("--autocomplete");
        let joined = match raw.strip_prefix('=') {
            Some(rest) => rest.to_string(),
            None => {
                // Could be `--autocomplete <args>`: collect following args.
                let idx = args.iter().position(|a| a == "--autocomplete");
                match idx {
                    Some(i) => args[i + 1..].join(" "),
                    None => String::new(),
                }
            }
        };
        let (single, double) = i18n::tuzoc_flags();
        let all = single.iter().chain(double.iter());
        // The word being completed is the last token — the shell joins words with
        // commas (like clang), so split on commas and whitespace.
        let cur = joined
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .last()
            .unwrap_or("");
        for (flag, desc) in all {
            if flag.starts_with(cur) && !cur.is_empty() {
                println!("{}\t{}", flag, desc);
            }
        }
        return;
    }

    if args.len() < 2 || args[1] == "-h" || args[1] == "--help" {
        print!("{}", i18n::help());
        std::process::exit(0);
    }

    let mut i = 1;
    let mut mode = "compile";
    let mut input = None;
    let mut output = None;
    let mut include_dirs = Vec::new();
    let mut lib_dirs = Vec::new();
    let mut libs = Vec::new(); // -l <name> → clang -l<name>
    let mut asm_files = Vec::new();
    // Multi-TU mode: positional .tuzo inputs after the first. Each is transpiled
    // in its own tuzoc pass and linked into the same binary.
    let mut extra_inputs: Vec<String> = Vec::new();
    // Precompiled objects/archives passed as extra positionals: linked as-is.
    let mut extra_objects: Vec<String> = Vec::new();
    let mut frameworks = Vec::new();
    let mut no_arc = false;
    let mut no_checker = false; // ARC mode by default
    let mut no_libc = false; // bare-metal / freestanding mode
    let mut debug_symbols = false; // -g: emit DWARF via -g -O0 (plan 阶段 3)
                                   // -O<level>: a pure passthrough to the C compiler. tuzoc emits the same C
                                   // whatever the level, so leaving it unset keeps today's behaviour exactly
                                   // (the C compiler's own default applies).
    let mut opt_level: Option<String> = None;
    let mut nostdinc = false; // strip system include paths (orthogonal flag)
    let mut source_dialect = SourceDialect::C23;
    let mut no_comments = false; // readability comments in generated C (on by default)
    let mut tuzo_map = false; // -np-map: emit a .tuzo.map sidecar source map
    let mut shared = false; // dynamic library output (-shared/-dynamiclib)
                            // Drop unreferenced functions/data at link time. ON by default: Tuzo's
                            // linking model pulls whole archive members (a declaration-only client
                            // references every Foundation class it sees), so plenty of the linked
                            // Foundation is never reached — measured on a Foundation hello-world,
                            // `-Wl,-dead_strip` alone takes 880 KB → 674 KB (−23%). `-fno-dead-strip`
                            // opts out (freestanding and shared-library links skip it regardless).
    let mut dead_strip = true;
    let mut werror = false;
    let mut wall = false; // unused family (unused variable & friends)
    let mut verbose = false;
    let mut program_args = Vec::new();
    let mut arch: Option<String> = None;
    let mut backend: Option<String> = None;
    let mut trace_refcount = false;
    let mut trace_max_iters = 2;
    let mut trace_no_color = false;
    let mut bridge_header: Option<String> = None;
    // DEFAULT is the checked backend (pipeline::DEFAULT_EH_CHECKED). `-eh
    // legacy` / `-eh sjlj` select the old setjmp/longjmp backend for rollback.
    let mut eh_checked = DEFAULT_EH_CHECKED;
    let mut slots_manifest: Option<String> = None; // --slots <file> (stable cross-TU vtable layout)
                                                   // --slots-seed <file> (internal): a library's read-only layout base,
                                                   // discovered from `lib<name>.slots` and forwarded to every child TU.
    let mut slots_seed: Option<String> = None;
    // Internal multi-TU transport for true-generic specialization demands.
    let mut forced_generic_instantiations: Vec<String> = Vec::new();
    // `--instantiate-only`: this TU only contributes specializations out of a
    // template source shipped with a precompiled library, so it must not claim
    // R2 ownership of the classes it implements (see Pipeline::instantiate_only).
    let mut instantiate_only = false;
    // `--template-manifest <file>`: use this manifest instead of discovering
    // `lib<name>.templates` next to the archives the link pulls in.
    let mut template_manifest: Option<String> = None;
    // Internal multi-TU transport: where to write this TU's demand manifest
    // (`--emit-generic-demands`). Only the driver inside tuzoc sets it.
    let mut generic_demands_out: Option<String> = None;

    // Check for "run" subcommand: look for `run` that is not preceded by a flag
    // taking the next word as its value (i.e. not `-o run` or `-I run`). A flag
    // whose value is joined (`-std=c23`, `-arch=x86_64`) cannot own it, so
    // `tuzoc -std=c23 run file` still finds the subcommand.
    let legacy_run_pos = (1..args.len()).find(|&pos| {
        args[pos] == "run"
            && (pos == 1
                || !args[pos - 1].starts_with('-')
                || args[pos - 1].contains('=')
                || matches!(args[pos - 1].as_str(), "-v" | "--verbose"))
    });
    if tuir_options.enabled {
        if let Some(pos) = tuir_options.run_pos {
            args.remove(pos);
            mode = "run";
        }
    } else if let Some(pos) = legacy_run_pos {
        mode = "run";
        i = pos + 1;
        // Re-process flags before "run"
        for j in 1..pos {
            let (nj, inline_val) = split_flag_value(&args[j]);
            if nj == "-v" {
                verbose = true;
            } else if nj == "-fno-tuzo-arc" {
                no_arc = true;
            } else if nj == "-ftuzo-arc" {
                no_arc = false;
            } else if nj == "-fno-checker" {
                no_checker = true;
            } else if nj == "-ffreestanding" {
                no_libc = true;
            } else if nj == "-g" {
                debug_symbols = true;
            } else if is_opt_flag(nj) {
                opt_level = Some(nj.to_string());
            } else if nj == "-nostdinc" {
                nostdinc = true;
            } else if nj == "-std" {
                match inline_val {
                    Some(v) => source_dialect = std_dialect(v),
                    None => missing_std_value(),
                }
            } else if nj == "-no-comments" {
                no_comments = true;
            } else if nj == "-fdead-strip" {
                dead_strip = true;
            } else if nj == "-fno-dead-strip" {
                dead_strip = false;
            } else if nj == "-Werror" {
                werror = true;
            } else if nj == "-Wall" {
                // tuzoc's own flag, consumed here: it is NOT forwarded to the C
                // compiler (the backend's generated C has its own warnings).
                wall = true;
            } else if nj == "-arch" && j + 1 < pos {
                arch = Some(args[j + 1].clone());
            } else if nj == "-backend" && j + 1 < pos {
                backend = Some(args[j + 1].clone());
            } else if nj == "-backend" && inline_val.is_some() {
                backend = inline_val.map(|s| s.to_string());
            } else if nj == "-trace-refcount" {
                trace_refcount = true;
            } else if nj == "-trace-max-iters" && j + 1 < pos {
                trace_max_iters = args[j + 1].parse().unwrap_or(2);
            } else if nj == "-trace-no-color" {
                trace_no_color = true;
            } else if nj == "-emit-bridge-header" && j + 1 < pos {
                bridge_header = Some(args[j + 1].clone());
            } else if nj == "-eh" {
                let v = inline_val
                    .map(|s| s.to_string())
                    .or_else(|| {
                        if j + 1 < pos {
                            Some(args[j + 1].clone())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();
                match v.as_str() {
                    "checked" => eh_checked = true,
                    // 'legacy' is the sjlj backend's official alias: the escape
                    // hatch for the checked-by-default flip. Explicitly sets the
                    // flag to false (the default is now true).
                    "sjlj" | "legacy" | "" => eh_checked = false,
                    other => {
                        i18n::error(i18n::exception_mode(other));
                        std::process::exit(1);
                    }
                }
            } else if nj == "--slots" {
                slots_manifest = inline_val.map(|s| s.to_string()).or_else(|| {
                    if j + 1 < pos {
                        Some(args[j + 1].clone())
                    } else {
                        None
                    }
                });
                if slots_manifest.is_none() {
                    i18n::error(i18n::manifest_path("--slots"));
                    std::process::exit(1);
                }
            } else if nj == "--slots-seed" {
                slots_seed = inline_val.map(|s| s.to_string()).or_else(|| {
                    if j + 1 < pos {
                        Some(args[j + 1].clone())
                    } else {
                        None
                    }
                });
                if slots_seed.is_none() {
                    i18n::error(i18n::manifest_path("--slots-seed"));
                    std::process::exit(1);
                }
            } else if nj == "--generic-instantiation" {
                if let Some(v) = inline_val.map(|s| s.to_string()).or_else(|| {
                    if j + 1 < pos {
                        Some(args[j + 1].clone())
                    } else {
                        None
                    }
                }) {
                    forced_generic_instantiations.push(v);
                } else {
                    i18n::error(i18n::generic_instantiation());
                    std::process::exit(1);
                }
            } else if nj == "--emit-generic-demands" {
                generic_demands_out = inline_val.map(|s| s.to_string()).or_else(|| {
                    if j + 1 < pos {
                        Some(args[j + 1].clone())
                    } else {
                        None
                    }
                });
                if generic_demands_out.is_none() {
                    i18n::error(i18n::file_path("--emit-generic-demands"));
                    std::process::exit(1);
                }
            }
        }
    }

    while i < args.len() {
        let (normalized, inline_val) = split_flag_value(&args[i]);
        if normalized == "-rewrite-tuzo" {
            mode = "rewrite";
            i += 1;
        } else if normalized == "-emit-tuir" {
            mode = "tuir";
            i += 1;
        } else if normalized == "-fno-tuzo-arc" {
            no_arc = true;
            i += 1;
        } else if normalized == "-ftuzo-arc" {
            no_arc = false;
            i += 1;
        } else if normalized == "-fno-checker" {
            no_checker = true;
            i += 1;
        } else if normalized == "-ffreestanding" {
            no_libc = true;
            i += 1;
        } else if normalized == "-g" {
            debug_symbols = true;
            i += 1;
        } else if is_opt_flag(normalized) {
            opt_level = Some(normalized.to_string());
            i += 1;
        } else if normalized == "-nostdinc" {
            nostdinc = true;
            i += 1;
        } else if normalized == "-std" {
            match inline_val {
                Some(v) => source_dialect = std_dialect(v),
                None => missing_std_value(),
            }
            i += 1;
        } else if normalized == "-no-comments" {
            no_comments = true;
            i += 1;
        } else if normalized == "-fdead-strip" {
            dead_strip = true;
            i += 1;
        } else if normalized == "-fno-dead-strip" {
            dead_strip = false;
            i += 1;
        } else if normalized == "-shared" {
            shared = true;
            i += 1;
        } else if normalized == "-Werror" {
            werror = true;
            i += 1;
        } else if normalized == "-Wall" {
            wall = true;
            i += 1;
        } else if normalized == "-trace-refcount" {
            trace_refcount = true;
            i += 1;
        } else if normalized == "-trace-max-iters" && i + 1 < args.len() {
            trace_max_iters = args[i + 1].parse().unwrap_or(2);
            i += 2;
        } else if normalized == "-trace-no-color" {
            trace_no_color = true;
            i += 1;
        } else if normalized == "-eh" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val.as_deref() {
                Some("checked") => {
                    eh_checked = true;
                    i += adv;
                }
                // 'legacy' = sjlj alias — the rollback for the checked default.
                Some("sjlj") | Some("legacy") => {
                    eh_checked = false;
                    i += adv;
                }
                other => {
                    i18n::error(i18n::exception_mode(other.unwrap_or("(missing)")));
                    std::process::exit(1);
                }
            }
        } else if normalized == "--slots" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val {
                Some(v) => {
                    slots_manifest = Some(v);
                    i += adv;
                }
                None => {
                    i18n::error(i18n::manifest_path("--slots"));
                    std::process::exit(1);
                }
            }
        } else if normalized == "--slots-seed" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val {
                Some(v) => {
                    slots_seed = Some(v);
                    i += adv;
                }
                None => {
                    i18n::error(i18n::manifest_path("--slots-seed"));
                    std::process::exit(1);
                }
            }
        } else if normalized == "--generic-instantiation" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val {
                Some(v) => {
                    forced_generic_instantiations.push(v);
                    i += adv;
                }
                None => {
                    i18n::error(i18n::generic_instantiation());
                    std::process::exit(1);
                }
            }
        } else if normalized == "--instantiate-only" {
            instantiate_only = true;
            i += 1;
        } else if normalized == "--template-manifest" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val {
                Some(v) => {
                    template_manifest = Some(v);
                    i += adv;
                }
                None => {
                    i18n::error(i18n::file_path("--template-manifest"));
                    std::process::exit(1);
                }
            }
        } else if normalized == "-arch" && i + 1 < args.len() {
            arch = Some(args[i + 1].clone());
            i += 2;
        } else if normalized == "-backend" {
            let (val, adv) = if let Some(iv) = inline_val {
                (Some(iv.to_string()), 1)
            } else if i + 1 < args.len() {
                (Some(args[i + 1].clone()), 2)
            } else {
                (None, 1)
            };
            match val {
                Some(b) => {
                    backend = Some(b);
                    i += adv;
                }
                None => {
                    i18n::error(i18n::missing_backend());
                    std::process::exit(1);
                }
            }
        } else if normalized == "-v" {
            verbose = true;
            i += 1;
        } else if normalized == "-o" && i + 1 < args.len() {
            output = Some(args[i + 1].clone());
            i += 2;
        } else if normalized == "-I" && i + 1 < args.len() {
            include_dirs.push(args[i + 1].clone());
            i += 2;
        } else if normalized.starts_with("-I") && normalized.len() > 2 {
            // Joined form `-I/path` (clang/GCC convention)
            include_dirs.push(normalized[2..].to_string());
            i += 1;
        } else if normalized == "-l" && i + 1 < args.len() {
            libs.push(args[i + 1].clone());
            i += 2;
        } else if normalized == "-line-directives" || normalized == "--line-directives" {
            // Must be matched BEFORE the joined `-l…` branch below — the flag
            // starts with `-l`, and `-lgmp`-style parsing would turn it into
            // `link library "ine-directives"`. The flag value itself is read
            // after this loop (pipeline.line_directives).
            i += 1;
        } else if normalized == "-fno-line-directives" || normalized == "--fno-line-directives" {
            i += 1;
        } else if normalized == "-np-map" || normalized == "--np-map" {
            // Plan 阶段 4: emit the versioned sidecar source map.
            tuzo_map = true;
            i += 1;
        } else if normalized.starts_with("-l")
            && normalized.len() > 2
            && normalized[2..]
                .chars()
                .next()
                .map_or(false, |c| c.is_ascii_alphanumeric())
        {
            // Joined form `-lgmp`. Must come AFTER `-lgmp`-shaped unknown-flag
            // handling would reject it — accepted here so link libraries follow
            // the usual clang spelling. (Plain identifiers only: `-last`-style
            // ambiguity is the user's to resolve with the spaced form.)
            libs.push(normalized[2..].to_string());
            i += 1;
        } else if normalized == "-asm" && i + 1 < args.len() {
            asm_files.push(args[i + 1].clone());
            i += 2;
        } else if normalized == "-framework" && i + 1 < args.len() {
            frameworks.push(args[i + 1].clone());
            i += 2;
        } else if normalized == "-L" && i + 1 < args.len() {
            lib_dirs.push(args[i + 1].clone());
            i += 2;
        } else if normalized.starts_with("-L") && normalized.len() > 2 {
            // Joined form `-L/path` (clang/GCC convention)
            lib_dirs.push(normalized[2..].to_string());
            i += 1;
        } else if normalized == "-emit-bridge-header" && i + 1 < args.len() {
            bridge_header = Some(args[i + 1].clone());
            i += 2;
        } else if normalized == "--emit-generic-demands" && i + 1 < args.len() {
            // Internal multi-TU transport: write the specialization manifest
            // this TU demands (direct + transitively derived) so the driver can
            // feed it back to the sibling TUs.
            generic_demands_out = Some(args[i + 1].clone());
            i += 2;
        } else if tuir_options.enabled && normalized.starts_with('-') {
            i18n::error(i18n::unsupported_option(&args[i]));
            std::process::exit(1);
        } else if input.is_none() {
            input = Some(args[i].clone());
            i += 1;
        } else if mode == "compile"
            && (is_tuzo_source(&args[i]) || args[i].ends_with(".o") || args[i].ends_with(".a"))
        {
            // Additional input (multi-input mode). .tuzo → an extra translation
            // unit (transpiled in its own tuzoc pass); .o/.a → linked as-is.
            // Compile mode only: in run mode positionals are program arguments,
            // and -rewrite-tuzo emits one .c per invocation.
            if is_tuzo_source(&args[i]) {
                extra_inputs.push(args[i].clone());
            } else {
                extra_objects.push(args[i].clone());
            }
            i += 1;
        } else if mode == "rewrite" && is_tuzo_source(&args[i]) {
            i18n::error(i18n::multiple_rewrite_inputs());
            std::process::exit(1);
        } else if mode == "run" {
            program_args.push(args[i].clone());
            i += 1;
        } else {
            eprintln!("{}", i18n::unknown_argument(&args[i]));
            std::process::exit(1);
        }
    }

    if tuir_options.header_report
        && (mode != "tuir" || !extra_inputs.is_empty() || !extra_objects.is_empty())
    {
        i18n::error(i18n::header_report_input());
        std::process::exit(1);
    }

    let input_path = input.unwrap_or_else(|| {
        i18n::error(i18n::no_input());
        std::process::exit(1);
    });

    let assembly_only = tuir_options.action.as_deref() == Some("S");
    if assembly_only {
        if mode != "compile" || shared || trace_refcount || instantiate_only {
            i18n::error(i18n::assembly_mode());
            std::process::exit(1);
        }
        if !extra_inputs.is_empty()
            || !extra_objects.is_empty()
            || !asm_files.is_empty()
            || !frameworks.is_empty()
            || !lib_dirs.is_empty()
            || !libs.is_empty()
        {
            i18n::error(i18n::assembly_single_source());
            std::process::exit(1);
        }
    }

    if tuir_options.enabled {
        if args.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "-line-directives"
                    | "--line-directives"
                    | "-fno-line-directives"
                    | "--fno-line-directives"
                    | "-no-comments"
                    | "--no-comments"
            ) || (cfg!(not(target_os = "macos"))
                && matches!(arg.as_str(), "-fdead-strip" | "-fno-dead-strip"))
        }) {
            i18n::error(i18n::scalar_codegen_option());
            std::process::exit(1);
        }
        if mode == "run" && !tuir_options.uses_llvm() {
            i18n::error(i18n::llvm_run());
            std::process::exit(1);
        }
        if mode == "rewrite"
            || no_checker
            || nostdinc
            || (debug_symbols && (!tuir_options.uses_llvm() || mode == "tuir"))
            || shared
            || trace_refcount
            || tuzo_map
            || !eh_checked
            || arch.is_some()
            || bridge_header.is_some()
            || instantiate_only
            || template_manifest.is_some()
            || generic_demands_out.is_some()
            || !forced_generic_instantiations.is_empty()
            || !frameworks.is_empty()
        {
            i18n::error(i18n::use_legacy_pipeline());
            std::process::exit(1);
        }
        if no_libc && !tuir_options.uses_llvm() {
            i18n::error(i18n::freestanding_backend());
            std::process::exit(1);
        }
        if mode == "tuir" && tuir_options.action.is_some() {
            i18n::error(i18n::conflicting_actions());
            std::process::exit(1);
        }
        if (!asm_files.is_empty() && mode == "tuir")
            || (mode != "compile" && !extra_objects.is_empty())
        {
            i18n::error(i18n::object_link_mode());
            std::process::exit(1);
        }
    }

    if !extra_inputs.is_empty()
        && (mode == "tuir" || tuir_options.enabled)
        && !(mode == "compile" && tuir_options.uses_llvm() && tuir_options.action.is_none())
    {
        i18n::error(i18n::multiple_llvm_inputs());
        std::process::exit(1);
    }

    if trace_refcount && !extra_inputs.is_empty() {
        i18n::error(i18n::trace_single_source());
        std::process::exit(1);
    }

    let source = match fs::read_to_string(&input_path) {
        Ok(s) => s,
        Err(e) => {
            i18n::error(i18n::cannot_read(input_path, e));
            std::process::exit(1);
        }
    };

    if let Some(kind) = tuir_options.ir_input {
        if !tuir_options.enabled
            || mode != "compile"
            || !extra_inputs.is_empty()
            || backend.is_some()
            || slots_manifest.is_some()
            || slots_seed.is_some()
        {
            i18n::error(
                "IR input requires a single IR module in compile mode with the LLVM backend",
            );
            std::process::exit(1);
        }
        extra_objects.extend(asm_files);
        if let Err(error) = tuir_options.emit_ir_input(
            kind,
            &source,
            &input_path,
            output.as_deref().map(Path::new),
            opt_level.as_deref(),
            &extra_objects,
            &lib_dirs,
            &libs,
            verbose,
            debug_symbols,
            no_libc,
        ) {
            i18n::error(error);
            std::process::exit(1);
        }
        return;
    }

    // In a multi-TU build, specialization demand is a property of the whole
    // link unit. Forward every concrete `Box<T>` spelling seen in any source
    // to every transpilation pass; a TU emits it only when it also contains the
    // generic implementation body.
    if !extra_inputs.is_empty() && !tuir_options.enabled {
        let mut all = forced_generic_instantiations;
        all.extend(scan_generic_instantiations(&source));
        for tu in &extra_inputs {
            if let Ok(s) = fs::read_to_string(tu) {
                all.extend(scan_generic_instantiations(&s));
            }
        }
        all.sort();
        all.dedup();
        forced_generic_instantiations = all;
    }

    // ── Multi-TU specialization closure (Cfront-style manifest iteration) ──
    //
    // Direct demand (`ChainBox<NPString *>` spelled in a source file) is found
    // by the text scan above. Transitive demand is not: cloning
    // `ChainBox<NPString *>` inside its owner TU discovers `ChainArray<T>` in
    // the body and demands `ChainArray<NPString *>`, while the sibling TU that
    // owns `ChainArray` spells it param-keyed — invisible to any text scan.
    //
    // So each TU publishes what it demanded (`--emit-generic-demands`) and the
    // driver feeds the union back as `--generic-instantiation` until the set
    // stops growing. Only spellings travel between processes; the type
    // substitution stays inside the compiler, so every specialization still has
    // exactly one authoritative definition (R2).
    //
    // The main TU takes part in the loop too — a closure demand can land on a
    // template IT owns — so it runs as a child as well; its own C output is
    // still produced by the in-process transpile below (the child pass only
    // contributes its manifest).
    // A precompiled library may ship its pinned slot assignment beside the
    // archive (`lib<name>.slots`). Freeze this build onto that prefix unless the
    // user chose a manifest explicitly — otherwise the client's own imports can
    // shift a library class's slot indices and R3 aborts at startup. Discovered
    // before any child TU is spawned so siblings and template instantiations
    // inherit the identical base.
    if slots_seed.is_none() && slots_manifest.is_none() {
        slots_seed = find_slots_seed(&lib_dirs, &libs);
        // An auto-linked Foundation archive ships its frozen slot assignment
        // beside the `.a` (R6). Without it, a client that adds its own
        // selectors shifts the Foundation prefix; once the archive is actually
        // extracted, the strong tables and the client's `__sig` disagree and
        // startup aborts. Discover the archive the same way the link step
        // will, and freeze this build onto its prefix.
        if slots_seed.is_none() && !tuir_options.enabled && mode != "tuir" {
            let mut imports = tu_foundation_imports(&input_path);
            for t in &extra_inputs {
                imports = imports.max(tu_foundation_imports(t));
            }
            if imports == FoundationImportKind::Surface {
                slots_seed = find_foundation_slots(&lib_dirs, &libs);
            }
        }
    }
    let mut extra_c_files: Vec<String> = Vec::new();
    if !extra_inputs.is_empty() && !tuir_options.enabled {
        let exe = std::env::current_exe().unwrap_or_else(|e| {
            i18n::error(i18n::cannot_locate_for_multi_tu(e));
            std::process::exit(1);
        });
        let exe = exe.to_string_lossy().to_string();
        let pass = TuPass {
            exe: &exe,
            include_dirs: &include_dirs,
            no_arc,
            no_checker,
            werror,
            eh_checked,
            slots_manifest: slots_manifest.as_ref(),
            slots_seed: slots_seed.as_ref(),
            backend: backend.as_ref(),
            arch: arch.as_ref(),
            no_libc,
            nostdinc,
            no_comments,
            source_dialect,
            tuzo_map,
            verbose,
        };
        let tmp_base = |tag: &str| {
            let mut p = std::env::temp_dir();
            p.push(format!("{}-{}-tuzoc", tag, std::process::id()));
            p.to_string_lossy().to_string()
        };
        for (n, tu) in extra_inputs.iter().enumerate() {
            let stem = Path::new(tu)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("tu");
            extra_c_files.push(format!("{}-{}-{}.c", tmp_base(stem), n, stem));
        }
        // Nothing to close without a single concrete demand: keep the plain
        // one-pass transpile (no extra child runs at all).
        let closure = !forced_generic_instantiations.is_empty();
        let mut forced = forced_generic_instantiations.clone();
        // Fixed point: each round transcribes every TU with the current set and
        // unions what they demand. Monotone growth over a finite spelling space
        // guarantees termination; the cap only guards a pathological input.
        let mut rounds = if closure { 8 } else { 1 };
        while rounds > 0 {
            rounds -= 1;
            let mut next: Vec<String> = forced.clone();
            if closure {
                next.extend(pass.run(
                    &input_path,
                    &format!("{}-main.c", tmp_base("main")),
                    &format!("{}-main.demands", tmp_base("main")),
                    &forced,
                    true,
                ));
            }
            for (n, tu) in extra_inputs.iter().enumerate() {
                let demands = format!("{}-{}.demands", tmp_base("tu"), n);
                // stderr stays connected: an extra TU's warnings are the user's
                // and were visible before the closure loop existed.
                next.extend(pass.run(tu, &extra_c_files[n], &demands, &forced, false));
            }
            next.sort();
            next.dedup();
            if next == forced {
                break;
            }
            forced = next;
        }
        forced_generic_instantiations = forced;
    }

    let self_dir = resolve_bundle_root();
    let include_root = self_dir.join("include");
    let foundation_include = self_dir.join("include").join("Foundation");

    let mut pipeline = Pipeline::new();
    pipeline.search_dirs.clear();
    pipeline
        .search_dirs
        .push(include_root.to_string_lossy().to_string());
    pipeline
        .search_dirs
        .push(foundation_include.to_string_lossy().to_string());
    pipeline.search_dirs.push(".".to_string());
    pipeline.search_dirs.extend(include_dirs.clone());
    pipeline.no_arc = no_arc;
    pipeline.llvm_strong_ivar_arc = tuir_options.uses_llvm();
    pipeline.llvm_constexpr_enums = tuir_options.enabled && tuir_options.uses_llvm();
    pipeline.llvm_auto_for_in = tuir_options.enabled && tuir_options.uses_llvm();
    pipeline.llvm_pointer_equality = tuir_options.enabled && tuir_options.uses_llvm();
    pipeline.no_checker = no_checker;
    pipeline.no_libc = no_libc;
    pipeline.nostdinc = nostdinc;
    pipeline.no_comments = no_comments;
    pipeline.werror = werror;
    pipeline.wall = wall;
    pipeline.bridge_header = bridge_header;
    pipeline.verbose = verbose;
    pipeline.trace_refcount = trace_refcount;
    pipeline.trace_max_iters = trace_max_iters;
    pipeline.trace_color = !trace_no_color;
    pipeline.eh_checked = eh_checked;
    pipeline.slots_manifest = slots_manifest.clone();
    pipeline.slots_seed = slots_seed.clone();
    pipeline.forced_generic_instantiations = forced_generic_instantiations.clone();
    pipeline.instantiate_only = instantiate_only;
    if let Some(ref b) = backend {
        match attrs::Backend::parse(b) {
            Some(be) => pipeline.backend = be,
            None => {
                i18n::error(i18n::unknown_backend(b));
                std::process::exit(1);
            }
        }
    }

    // C compiler for the link step: default `clang`; `-backend gcc` → `gcc`;
    // `$TUZO_CC` overrides. (Windows default is also clang.)
    let cc = select_c_compiler(pipeline.backend);
    // The C type-name probe (see `ctype_probe`) runs the same compiler's
    // preprocessor, so it needs the same program and target arch.
    let native_target_available = cfg!(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    )) && matches!(mode, "compile" | "run")
        && tuir_options.uses_host_llvm()
        && arch.is_none()
        && backend.is_none()
        && env::var_os("TUZO_CC").is_none();
    let use_native_macos = tuir_options.native_link
        || (native_target_available
            && (tuir_options.action.as_deref() == Some("emit-llvm")
                || extra_objects.iter().chain(&asm_files).all(|path| {
                    matches!(
                        tuir_cli::link_input_extension(path),
                        Some("o" | "a" | "dylib" | "s" | "S")
                    )
                })));
    let native_macos = use_native_macos.then(|| {
        tuir_cli::MacosLink::discover().unwrap_or_else(|error| {
            i18n::error(error);
            std::process::exit(1);
        })
    });
    if native_macos.is_none() {
        pipeline.c_cc = cc.clone();
    }
    pipeline.c_arch = arch.clone();
    // C23 source dialect (the default since 2026-11-14; `-std=c17` opts out).
    // The parser decides the target's BITINT_MAXWIDTH from the same `-arch`
    // handed to the probe.
    let c23 = source_dialect == SourceDialect::C23;
    pipeline.c23 = c23;
    #[cfg(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    ))]
    if let Some(macos) = &native_macos {
        pipeline.native_c_headers = Some(
            macos
                .header_environment(c23, nostdinc, no_libc)
                .unwrap_or_else(|error| {
                    i18n::error(error);
                    std::process::exit(1);
                }),
        );
    }
    pipeline.source_dialect = source_dialect;
    pipeline.pure_c = tuir_options.pure_c;
    if pipeline.pure_c {
        pipeline.no_arc = true;
    }
    // Escape hatch, same spirit as `$TUZO_CC`: skip the probe entirely (no
    // compiler is spawned, no header is read). The parser then falls back to
    // the builtin type list and its shape heuristics.
    pipeline.no_ctype_probe = std::env::var_os("TUZO_NO_CTYPE_PROBE").is_some();
    // `-line-directives` (plan 阶段 2, DEFAULT ON): emit `#line` in the
    // generated C so clang diagnostics point back at the .tuzo/.htu.
    // `-fno-line-directives` turns it off.
    pipeline.line_directives = !args
        .iter()
        .any(|a| a == "-fno-line-directives" || a == "--fno-line-directives");
    // `-np-map` (plan 阶段 4): the pipeline extracts the sidecar from the final
    // generated C; the CLI decides where (and whether) it lands on disk.
    pipeline.tuzo_map = tuzo_map || mode != "rewrite";

    if mode == "tuir" || tuir_options.enabled {
        let checked_eh = pipeline.eh_checked && (mode == "tuir" || tuir_options.uses_llvm());
        pipeline.eh_checked = checked_eh;
        pipeline.ordered_c_macros = true;
        if tuir_options.enabled {
            tuir_options
                .validate_compiler(backend.as_deref())
                .unwrap_or_else(|error| {
                    i18n::error(error);
                    std::process::exit(1);
                });
        }
        let mut modules = Vec::new();
        let mut header_entries = Vec::new();
        let mut header_available = false;
        let foundation_dir = fs::canonicalize(&foundation_include).ok();
        let mut foundation_imports = FoundationImportKind::None;
        let mut analyses = Vec::new();
        for path in std::iter::once(&input_path).chain(&extra_inputs) {
            let extra_source;
            let text = if path == &input_path {
                &source
            } else {
                extra_source = fs::read_to_string(path).unwrap_or_else(|error| {
                    i18n::error(i18n::cannot_read(path, error));
                    std::process::exit(1);
                });
                &extra_source
            };
            let mut analysis = pipeline.analyze_document(text, path);
            if let Some(ast) = &analysis.ast {
                let backend = if mode == "tuir" || tuir_options.uses_llvm() {
                    "llvm"
                } else {
                    "c"
                };
                analysis
                    .diagnostics
                    .extend(tuzoc::pipeline::syntax_backend_diagnostics(
                        ast,
                        &analysis.source_map,
                        Some(backend),
                    ));
            }
            if werror {
                for diagnostic in &mut analysis.diagnostics {
                    if diagnostic.severity == cst::diagnostic::Severity::Warning {
                        diagnostic.severity = cst::diagnostic::Severity::Error;
                    }
                }
            }
            let frontend_failed = analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == cst::diagnostic::Severity::Error);
            if frontend_failed || analysis.ast.is_none() {
                if !analysis.diagnostics.is_empty() {
                    eprintln!(
                        "{}",
                        tuzoc::pipeline::render_cli_diagnostics(&mut analysis.diagnostics)
                    );
                }
                if !frontend_failed {
                    i18n::error(i18n::missing_ast());
                }
                std::process::exit(1);
            }
            if let Some(dir) = &foundation_dir {
                for file in &analysis.source_map.registry().files {
                    let path = Path::new(&file.path);
                    if !matches!(
                        path.extension().and_then(|ext| ext.to_str()),
                        Some("htu" | "tuzo")
                    ) {
                        continue;
                    }
                    if fs::canonicalize(path).is_ok_and(|path| path.starts_with(dir)) {
                        foundation_imports = foundation_imports.max(
                            if path.extension().is_some_and(|ext| ext == "tuzo") {
                                FoundationImportKind::Implementation
                            } else {
                                FoundationImportKind::Surface
                            },
                        );
                    }
                }
            }
            analyses.push((path, analysis));
        }
        if slots_seed.is_none()
            && slots_manifest.is_none()
            && foundation_imports == FoundationImportKind::Surface
        {
            slots_seed = find_foundation_slots(&lib_dirs, &libs);
        }
        let slots = slots_manifest
            .as_ref()
            .or(slots_seed.as_ref())
            .and_then(|path| {
                fs::read_to_string(path).ok().map(|content| {
                    content
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
            });
        for (path, mut analysis) in analyses {
            let ast = analysis.ast.take().unwrap();
            let object_options = ObjectOptions {
                checked_eh,
                uses_checked_eh_runtime: checked_eh && eh::uses_checked_runtime(&ast),
                local_arc: !no_arc && tuir_options.uses_llvm(),
                emit_c: mode != "tuir" && !tuir_options.uses_llvm(),
                freestanding: no_libc,
                slots: slots.clone(),
                public_methods: tuzoc::pipeline::collect_public_methods(
                    &ast,
                    path,
                    &analysis.source_map,
                ),
                owned_classes: tuzoc::pipeline::collect_owned_classes(
                    &ast,
                    path,
                    &analysis.source_map,
                ),
            };
            let mut entries = Vec::new();
            let result = build_module_and_header_report(
                &ast,
                &analysis.source_map,
                analysis.header_source_map.as_ref(),
                &object_options,
                analysis.header_ast.as_ref(),
                &analysis.header_macros,
                pipeline.c23,
                tuir_options.header_report.then_some(&mut entries),
            );
            let module = result.map_err(|errors| {
                analysis.diagnostics.extend(errors.into_iter().map(|error| {
                    let mut diagnostic = cst::diagnostic::Diagnostic::error(
                        error.file,
                        error.line,
                        error.column,
                        error.message,
                    );
                    diagnostic.chinese_message = error.chinese_message;
                    diagnostic
                }));
            });
            if !analysis.diagnostics.is_empty() {
                eprintln!(
                    "{}",
                    tuzoc::pipeline::render_cli_diagnostics(&mut analysis.diagnostics)
                );
            }
            let Ok(mut module) = module else {
                std::process::exit(1);
            };
            if tuir_options.enabled && mode != "tuir" && object_options.local_arc && !debug_symbols
            {
                if let Err(errors) = module.elide_arc_slot_self_assignments() {
                    for error in errors {
                        i18n::error(error);
                    }
                    std::process::exit(1);
                }
            }
            header_entries.extend(entries);
            header_available |= analysis.header_ast.is_some();
            modules.push(module);
        }
        if tuir_options.enabled && mode != "tuir" {
            let mut link_dirs = lib_dirs.clone();
            let mut link_libs = libs.clone();
            let mut foundation_link_args: Vec<String> = Vec::new();
            let foundation_impl_inlined =
                foundation_imports == FoundationImportKind::Implementation;
            let foundation_surface_imported = foundation_imports != FoundationImportKind::None;
            // Freestanding owns the link: no Foundation/libtuzo auto-link, same
            // policy as the legacy bare-metal path.
            if tuir_options.action.is_none() && !no_libc {
                let explicit_foundation = link_libs.iter().any(|lib| lib == "tuzofoundation");
                if explicit_foundation {
                    if let Some(archive) = explicit_foundation_archive(&link_dirs) {
                        if verbose {
                            eprintln!(
                                "[tuzoc] {}",
                                i18n::verbose_force_foundation(archive.display())
                            );
                        }
                        if push_foundation_force_link(&mut foundation_link_args, &archive) {
                            link_libs.retain(|lib| lib != "tuzofoundation");
                        }
                    }
                } else if !foundation_impl_inlined {
                    if let Some(dir) = find_libtuzofoundation(&link_dirs) {
                        if verbose {
                            eprintln!("[tuzoc] {}", i18n::verbose_auto_foundation(&dir));
                        }
                        if foundation_surface_imported {
                            let archive = std::path::Path::new(&dir).join("libtuzofoundation.a");
                            if push_foundation_force_link(&mut foundation_link_args, &archive) {
                                // Forced extraction replaces the ordinary -l.
                            } else {
                                link_dirs.push(dir);
                                link_libs.push("tuzofoundation".into());
                            }
                        } else {
                            link_dirs.push(dir);
                            link_libs.push("tuzofoundation".into());
                        }
                    }
                }
                if !link_libs.iter().any(|lib| lib == "tuzo") {
                    if let Some(dir) = find_libtuzo(&link_dirs) {
                        link_dirs.push(dir);
                        link_libs.push("tuzo".into());
                    }
                }
            }
            let run_dir = if mode == "run" && output.is_none() {
                Some(create_run_dir().unwrap_or_else(|error| {
                    i18n::error(i18n::cannot_create_run_dir(error));
                    std::process::exit(1);
                }))
            } else {
                None
            };
            let run_output = run_dir
                .as_ref()
                .map(|dir| dir.join(format!("program{}", env::consts::EXE_SUFFIX)));
            let destination = output.as_deref().map(Path::new).or(run_output.as_deref());
            extra_objects.extend(asm_files);
            let result = tuir_options.emit(
                &modules,
                None,
                &input_path,
                &extra_inputs,
                destination,
                &cc,
                native_macos.as_ref(),
                c23,
                opt_level.as_deref(),
                &extra_objects,
                &include_dirs,
                &foundation_link_args,
                &link_dirs,
                &link_libs,
                verbose,
                debug_symbols,
                no_libc,
                dead_strip,
                mode == "run",
            );
            let exit_code = if mode == "run" && result.is_ok() {
                Some(run_binary(destination.unwrap(), &tuir_options.program_args))
            } else {
                None
            };
            if let Some(dir) = run_dir {
                let _ = fs::remove_dir(dir);
            }
            if let Some(code) = exit_code {
                std::process::exit(code);
            }
            if let Err(error) = result {
                i18n::error(error);
                std::process::exit(1);
            }
            return;
        }
        let text = match print_text(&modules[0], None) {
            Ok(text) => text,
            Err(errors) => {
                for error in errors {
                    eprintln!("{}", error);
                }
                std::process::exit(1);
            }
        };
        let output_path = output.unwrap_or_else(|| {
            Path::new(&input_path)
                .with_extension("tuir")
                .display()
                .to_string()
        });
        if let Some(parent) = Path::new(&output_path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        if let Err(error) = fs::write(&output_path, text) {
            i18n::error(i18n::cannot_write(output_path, error));
            std::process::exit(1);
        }
        if tuir_options.header_report {
            let modeled = header_entries
                .iter()
                .filter(|entry| entry.status == "modeled")
                .count();
            let lazy = header_entries
                .iter()
                .filter(|entry| entry.status == "lazy")
                .count();
            let total = header_entries.len();
            let declarations: Vec<_> = header_entries
                .iter()
                .map(|entry| {
                    serde_json::json!({
                        "name": entry.name, "kind": entry.kind, "file": entry.file,
                        "line": entry.line, "column": entry.column,
                        "status": entry.status, "reason": entry.reason,
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::json!({
                    "schema_version": 1,
                    "scope": "parsed_header_ast",
                    "header_ast_available": header_available,
                    "counts": {"total": total, "modeled": modeled, "lazy": lazy, "unsupported": total - modeled - lazy},
                    "modeled_fraction": (total != 0).then(|| modeled as f64 / total as f64),
                    "declarations": declarations,
                })
            );
        }
        return;
    }

    let (c_code, mut diagnostics) = match pipeline.transpile_with_diagnostics(&source, &input_path)
    {
        Ok(result) => result,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    if (mode == "rewrite" || trace_refcount) && !diagnostics.is_empty() {
        eprintln!(
            "{}",
            tuzoc::pipeline::render_cli_diagnostics(&mut diagnostics)
        );
    }

    // Internal multi-TU transport: publish what this TU demanded (direct +
    // transitively derived) so the driver can close the specialization chain
    // across sibling TUs. Not part of the public CLI surface.
    if let Some(ref path) = generic_demands_out {
        let mut manifest = pipeline.last_generic_demands.join("\n");
        if !manifest.is_empty() {
            manifest.push('\n');
        }
        if let Err(e) = fs::write(path, manifest) {
            i18n::error(i18n::cannot_write_demands(path, e));
            std::process::exit(1);
        }
    }

    if trace_refcount {
        println!("{}", c_code);
        return;
    }

    // Multi-TU extra TUs were transpiled above by the closure driver, which
    // also owns their output paths (`extra_c_files`).

    // What do the TUs in this binary import from Foundation? Checked at the
    // SOURCE level (see tu_foundation_imports) across the main input and every
    // extra TU — a mixed binary must not auto-link either.
    let mut foundation_imports = tu_foundation_imports(&input_path);
    for t in &extra_inputs {
        foundation_imports = foundation_imports.max(tu_foundation_imports(t));
    }
    let foundation_impl_inlined = foundation_imports == FoundationImportKind::Implementation;
    let foundation_surface_imported = foundation_imports != FoundationImportKind::None;

    // ── Specializations a precompiled archive cannot satisfy by itself ──
    //
    // An archive ships metadata only for the specializations its own TUs were
    // built with. A client that spells a NEW one gets codegen's empty weak stub,
    // which links fine and jumps to NULL on the first dispatch. If the library
    // also shipped its template sources (`lib<name>.templates`), close the gap
    // by compiling just those demands — the same Cfront-style manifest closure
    // the multi-TU path runs between source TUs, one level down.
    if mode != "rewrite" && !instantiate_only && !assembly_only {
        let manifests = find_template_manifests(template_manifest.as_ref(), &lib_dirs, &libs);
        if !manifests.is_empty() {
            let mut demands = forced_generic_instantiations.clone();
            demands.extend(pipeline.last_generic_demands.iter().cloned());
            demands.sort();
            demands.dedup();
            if !demands.is_empty() {
                let exe = std::env::current_exe().unwrap_or_else(|e| {
                    i18n::error(i18n::cannot_locate_for_template(e));
                    std::process::exit(1);
                });
                let exe = exe.to_string_lossy().to_string();
                let pass = TuPass {
                    exe: &exe,
                    include_dirs: &include_dirs,
                    no_arc,
                    no_checker,
                    werror,
                    eh_checked,
                    slots_manifest: slots_manifest.as_ref(),
                    slots_seed: slots_seed.as_ref(),
                    backend: backend.as_ref(),
                    arch: arch.as_ref(),
                    no_libc,
                    nostdinc,
                    no_comments,
                    source_dialect,
                    tuzo_map: false,
                    verbose,
                };
                extra_c_files.extend(instantiate_shipped_templates(&pass, &manifests, &demands));
            }
        }
    }

    let compile_source_map = if mode != "rewrite" {
        pipeline.last_source_map.clone()
    } else {
        None
    };

    // Plan 阶段 4: write the versioned sidecar source map (.tuzo.map) next to
    // the .tuzo source. The generated C's location differs per mode:
    // -rewrite-tuzo writes a real .c; compile/run use a temporary named C file
    // so clang diagnostics have a stable file/line/column location.
    let compile_sidecar_path =
        (tuzo_map && mode != "rewrite").then(|| format!("{}.map", input_path));
    if tuzo_map && mode == "rewrite" {
        if let Some(mut map) = pipeline.last_source_map.clone() {
            map.generated.path = output.clone().unwrap_or_else(|| {
                if is_tuzo_source(&input_path) {
                    Path::new(&input_path)
                        .with_extension("c")
                        .display()
                        .to_string()
                } else {
                    input_path.clone() + ".c"
                }
            });
            let sidecar_path = format!("{}.map", input_path);
            if let Some(parent) = Path::new(&sidecar_path).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            match fs::write(&sidecar_path, map.to_json()) {
                Ok(_) => {
                    if verbose {
                        eprintln!("[tuzoc] {}", i18n::verbose_source_map(sidecar_path));
                    }
                }
                Err(e) => {
                    i18n::error(i18n::cannot_write(sidecar_path, e));
                    std::process::exit(1);
                }
            }
        }
    }

    match mode {
        "rewrite" => {
            // -rewrite-tuzo: output C code to file
            let output_path = output.unwrap_or_else(|| {
                if is_tuzo_source(&input_path) {
                    Path::new(&input_path)
                        .with_extension("c")
                        .display()
                        .to_string()
                } else {
                    input_path.clone() + ".c"
                }
            });
            if let Some(parent) = Path::new(&output_path).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            match fs::write(&output_path, &c_code) {
                Ok(_) => {}
                Err(e) => {
                    i18n::error(i18n::cannot_write(output_path, e));
                    std::process::exit(1);
                }
            }
        }
        "run" => {
            // run mode: compile, run, then kill + delete binary
            let input_stem = Path::new(&input_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("a.out");
            let bin_path = output.unwrap_or_else(|| {
                let mut p = std::env::temp_dir();
                p.push(format!("{}{}", input_stem, std::env::consts::EXE_SUFFIX));
                p.to_string_lossy().to_string()
            });

            compile_to_binary(
                &cc,
                &c_code,
                &bin_path,
                &include_dirs,
                &lib_dirs,
                &libs,
                &asm_files,
                &extra_c_files,
                &extra_objects,
                &frameworks,
                arch.as_deref(),
                verbose,
                no_libc,
                nostdinc,
                false,
                false,
                foundation_impl_inlined,
                foundation_surface_imported,
                debug_symbols,
                opt_level.as_deref(),
                dead_strip,
                eh_checked,
                c23,
                compile_source_map.as_ref(),
                &pipeline.last_source_contents,
                compile_sidecar_path.as_deref(),
                &mut diagnostics,
            );

            for t in &extra_c_files {
                let _ = fs::remove_file(t);
            }

            std::process::exit(run_binary(Path::new(&bin_path), &program_args));
        }
        _ => {
            // compile mode: compile to binary, keep it
            let bin_path = output.unwrap_or_else(|| {
                if assembly_only {
                    Path::new(&input_path)
                        .with_extension("s")
                        .to_string_lossy()
                        .into_owned()
                } else {
                    format!("a.out{}", std::env::consts::EXE_SUFFIX)
                }
            });
            if assembly_only
                && (bin_path == input_path
                    || fs::canonicalize(&bin_path).ok().is_some_and(|path| {
                        fs::canonicalize(&input_path).ok().as_ref() == Some(&path)
                    }))
            {
                i18n::error(i18n::output_overwrites_input());
                std::process::exit(1);
            }

            if !assembly_only && bin_path.ends_with(".c") {
                i18n::error(i18n::rewrite_for_c_output());
                std::process::exit(1);
            }
            let shared = !assembly_only
                && (shared
                    || bin_path.ends_with(".dylib")
                    || bin_path.ends_with(".so")
                    || bin_path.ends_with(".dll"));

            compile_to_binary(
                &cc,
                &c_code,
                &bin_path,
                &include_dirs,
                &lib_dirs,
                &libs,
                &asm_files,
                &extra_c_files,
                &extra_objects,
                &frameworks,
                arch.as_deref(),
                verbose,
                no_libc,
                nostdinc,
                shared,
                assembly_only,
                foundation_impl_inlined,
                foundation_surface_imported,
                debug_symbols,
                opt_level.as_deref(),
                dead_strip,
                eh_checked,
                c23,
                compile_source_map.as_ref(),
                &pipeline.last_source_contents,
                compile_sidecar_path.as_deref(),
                &mut diagnostics,
            );

            for t in &extra_c_files {
                let _ = fs::remove_file(t);
            }
        }
    }
}
#[cfg(test)]
mod clang_diagnostic_mapping_tests {
    use super::*;
    use cst::source_map_file::{ColumnMapping, GeneratedArtifact, SourceEntry};
    use std::process::Stdio;

    #[test]
    fn compiler_diagnostics_keep_notes_and_source_with_their_primary() {
        let mut frontend = [cst::Diagnostic::warning("probe.tuzo", 5, 2, "frontend")];
        let native = concat!(
            "\x1b[1mprobe.tuzo:9:2: \x1b[0m\x1b[31merror: later\x1b[0m\n",
            "    9 | later();\n",
            "      | ^\n",
            "probe.tuzo:1:2: note: declared here\n",
            "In file included from probe.tuzo:1:\n",
            "probe.tuzo:3:2: warning: earlier\n",
            "    3 | earlier();\n",
            "1 warning and 1 error generated.\n",
        );
        let merged = String::from_utf8(merge_compiler_diagnostics(
            &mut frontend,
            native.as_bytes().to_vec(),
        ))
        .unwrap();
        let earlier = "In file included from probe.tuzo:1:\nprobe.tuzo:3:2: warning: earlier\n    3 | earlier();\n";
        let later = "error: later\x1b[0m\n    9 | later();\n      | ^\nprobe.tuzo:1:2: note: declared here\n";
        assert!(
            merged.find(earlier).unwrap() < merged.find("probe.tuzo:5:2:").unwrap(),
            "{merged}"
        );
        assert!(
            merged.find("probe.tuzo:5:2:").unwrap() < merged.find(later).unwrap(),
            "{merged}"
        );
        assert!(
            merged.ends_with("1 warning and 1 error generated.\n"),
            "{merged}"
        );
    }

    #[test]
    fn clang_columns_count_utf8_bytes_and_reject_non_boundary_offsets() {
        let text = "int café; nope\n";
        let column = text.find("nope").unwrap() + 1;
        assert_eq!(
            clang_line_column_to_offset(text, 1, column),
            text.find("nope")
        );
        assert_eq!(clang_line_column_to_offset("éx\n", 1, 2), None);
        assert_eq!(clang_line_column_to_offset(text, 1, 0), None);
        assert_eq!(clang_line_column_to_offset(text, 2, 1), None);
    }

    #[test]
    fn remapper_uses_line_directives_and_exact_token_ranges() {
        let source_path = "source.tuzo";
        let source_text = "/* é */ int nope;\n";
        let c_text = "#line 40 \"source.tuzo\"\n    int nope;\n";
        let c_start = c_text.find("nope").unwrap() as u64;
        let source_start = source_text.find("nope").unwrap() as u64;
        let map = SourceMapFile {
            version: 2,
            generator: "test".into(),
            primary_source: source_path.into(),
            generated: GeneratedArtifact {
                path: "test.c".into(),
                hash: String::new(),
            },
            sources: vec![SourceEntry {
                id: 0,
                path: source_path.into(),
                hash: String::new(),
            }],
            mappings: vec![cst::source_map_file::Mapping {
                c_start: 20,
                c_end: c_text.len() as u64,
                c_start_line: 2,
                c_start_col: 1,
                c_end_line: 3,
                c_end_col: 1,
                src_id: Some(0),
                src_line_start: Some(40),
                src_line_end: Some(40),
                kind: "source".into(),
                synthetic: false,
            }],
            column_mappings: vec![ColumnMapping {
                c_start,
                c_end: c_start + 4,
                src_id: 0,
                src_start: source_start,
                src_end: source_start + 4,
            }],
            async_states: Vec::new(),
            expr_points: Vec::new(),
        };
        let sources = vec![(source_path.into(), source_text.into())];
        let diagnostics = "source.tuzo:40:10: error: bad\nsource.tuzo:40:1: warning: synthetic\nexternal.c:1:1: error: external\n";
        let expected = "source.tuzo:1:15: error: bad\nsource.tuzo:40:1: warning: synthetic\nexternal.c:1:1: error: external\n";
        assert_eq!(
            remap_clang_diagnostics(diagnostics, c_text, &map, &sources),
            expected
        );
        assert_eq!(
            remap_clang_diagnostics(diagnostics, c_text, &map, &[]),
            diagnostics
        );
        let physical = "test.c:2:10: error: bad\n";
        assert_eq!(
            remap_clang_diagnostics(physical, c_text, &map, &sources),
            "source.tuzo:1:15: error: bad\n"
        );
        let mut ambiguous = map.clone();
        ambiguous.mappings.push(map.mappings[0].clone());
        assert_eq!(
            remap_clang_diagnostics(diagnostics, c_text, &ambiguous, &sources),
            diagnostics
        );
        let colored = "\x1b[1msource.tuzo:40:10: \x1b[0m\x1b[1;35mwarning: \x1b[0mbad\n";
        assert_eq!(
            remap_clang_diagnostics(colored, c_text, &map, &sources),
            "\x1b[1msource.tuzo:1:15: \x1b[0m\x1b[1;35mwarning: \x1b[0mbad\n"
        );
    }

    #[test]
    fn clang_line_directives_preserve_logical_file_line_and_utf8_byte_column() {
        let mut command = Command::new("clang");
        command.args(["-x", "c", "-fsyntax-only", "-"]);
        let source = "int main(void) {\n    const char *s = \"é\"; return missing;\n}\n";
        let c_source = format!("#line 70 \"imported.htu\"\n{}", source);
        let output = command
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null());
        let mut child = output.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(c_source.as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(stderr.contains("imported.htu:71:"), "{stderr}");
        let physical_column = source.lines().nth(1).unwrap().find("missing").unwrap() + 1;
        assert!(
            stderr.contains(&format!("imported.htu:71:{}:", physical_column)),
            "{stderr}"
        );
        assert!(stderr.contains("missing"), "{stderr}");
    }

    #[test]
    fn emitted_c_diagnostic_maps_back_using_only_compilation_snapshot() {
        let imported_text = "int imported(void) { /* é */ return missing; }\n";
        let imported = std::env::temp_dir().join(format!(
            "diagnostic-snapshot-{}-{}.tuzo",
            std::process::id(),
            NEXT_CLANG_INPUT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&imported, imported_text).unwrap();
        let imported_path = imported.to_str().unwrap();
        let source = format!(
            "#import \"{}\"\nint main(void) {{ return imported(); }}\n",
            imported_path
        );
        let mut pipeline = Pipeline::new();
        pipeline.no_checker = true;
        pipeline.tuzo_map = true;
        let result = pipeline.transpile(&source, "memory-only.tuzo");
        fs::remove_file(&imported).unwrap();
        let c = result.unwrap();
        let map = pipeline.last_source_map.as_ref().unwrap();
        assert!(!map.column_mappings.is_empty());
        let mut child = Command::new("clang")
            .args(["-x", "c", "-fsyntax-only", "-"])
            .arg("-I")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../include"))
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(c.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(!output.status.success());
        let diagnostics = String::from_utf8(output.stderr).unwrap();
        let remapped =
            remap_clang_diagnostics(&diagnostics, &c, map, &pipeline.last_source_contents);
        let expected_column = imported_text.find("missing").unwrap() + 1;
        assert!(
            remapped.contains(&format!("{}:1:{}:", imported_path, expected_column)),
            "raw: {diagnostics}\nmapped: {remapped}"
        );
    }
}
