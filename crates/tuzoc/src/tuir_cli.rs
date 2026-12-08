use tuzoc::i18n;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn query_compiler_target(cc: &[String]) -> Result<String, String> {
    let output = Command::new(&cc[0])
        .args(&cc[1..])
        .arg("-dumpmachine")
        .output()
        .map_err(i18n::cannot_query_target)?;
    if !output.status.success() {
        return Err(i18n::target_query_failed(String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8(output.stdout)
        .map(|target| target.trim().to_owned())
        .map_err(|_| i18n::invalid_toolchain_target())
}

fn query_llvm_target(cc: &[String], optimization: &str) -> Result<String, String> {
    // The Darwin driver can select a deployment triple after handling -dumpmachine.
    let output = Command::new(&cc[0])
        .args(&cc[1..])
        .args([
            "-x",
            "ir",
            "-S",
            "-emit-llvm",
            "-Wno-override-module",
            optimization,
            "-o",
            "-",
            "-",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(i18n::cannot_query_llvm_target)?;
    if !output.status.success() {
        return Err(i18n::llvm_target_query_failed(String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("target triple = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| i18n::missing_llvm_target())
}

#[derive(Default)]
pub(super) struct Options {
    pub enabled: bool,
    pub action: Option<String>,
    backend: Option<String>,
    target: Option<String>,
    pub header_report: bool,
    pub pure_c: bool,
    pub run_pos: Option<usize>,
    pub program_args: Vec<String>,
}

impl Options {
    pub fn extract(args: &mut Vec<String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut pipeline = None;
        let mut rewrite = false;
        let mut retained = vec![args[0].clone()];
        let mut i = 1;
        let mut run_input_end = None;
        while i < args.len() {
            if options.run_pos.is_some() && !args[i].starts_with('-') {
                run_input_end = Some(retained.len() + 1);
                retained.extend_from_slice(&args[i..]);
                break;
            }
            if args[i] == "run" {
                options.run_pos = Some(retained.len());
                retained.push(args[i].clone());
                i += 1;
                continue;
            }
            if args[i] == "--" {
                retained.extend_from_slice(&args[i..]);
                break;
            }
            if matches!(
                args[i].as_str(),
                "-o" | "-I"
                    | "-L"
                    | "-l"
                    | "-arch"
                    | "--arch"
                    | "-backend"
                    | "--backend"
                    | "-eh"
                    | "--eh"
                    | "-asm"
                    | "--asm"
                    | "-framework"
                    | "--slots"
                    | "--slots-seed"
                    | "-emit-bridge-header"
                    | "--emit-bridge-header"
                    | "-trace-max-iters"
                    | "--trace-max-iters"
                    | "--template-manifest"
                    | "--generic-instantiation"
                    | "--emit-generic-demands"
                    | "-gen-completions"
                    | "--gen-completions"
            ) {
                retained.push(args[i].clone());
                i += 1;
                if let Some(value) = args.get(i) {
                    retained.push(value.clone());
                    i += 1;
                }
                continue;
            }
            rewrite |= matches!(args[i].as_str(), "-rewrite-tuzo" | "--rewrite-tuzo");
            let (flag, inline) = args[i]
                .split_once('=')
                .map_or((args[i].as_str(), None), |(a, b)| (a, Some(b)));
            let flag = flag.trim_start_matches('-');
            if args[i] == "-x" || args[i].starts_with("-x=") {
                let language = if let Some(value) = inline {
                    value
                } else {
                    i += 1;
                    args.get(i).map(String::as_str).ok_or_else(i18n::missing_source_language)?
                };
                options.pure_c = match language {
                    "c" => true,
                    "tuzo" => false,
                    _ => return Err(i18n::source_language(language)),
                };
                i += 1;
                continue;
            }
            if args[i].starts_with('-') && matches!(flag, "pipeline" | "tuir-backend" | "target") {
                let value = if let Some(value) = inline {
                    value.to_string()
                } else {
                    i += 1;
                    args.get(i)
                        .filter(|v| !v.starts_with('-'))
                        .cloned()
                        .ok_or_else(|| i18n::missing_value(flag))?
                };
                match flag {
                    "pipeline" => pipeline = Some(value),
                    "tuir-backend" => options.backend = Some(value),
                    _ => options.target = Some(value),
                }
            } else if args[i].starts_with('-') && flag == "header-report" {
                if inline.is_some() || options.header_report {
                    return Err(i18n::header_report_once());
                }
                options.header_report = true;
            } else if args[i].starts_with('-') && matches!(flag, "emit-c" | "emit-llvm" | "c" | "S") {
                if inline.is_some() || options.action.replace(flag.to_string()).is_some() {
                    return Err(
                        i18n::exclusive_outputs(),
                    );
                }
            } else {
                retained.push(args[i].clone());
            }
            i += 1;
        }
        options.enabled = match pipeline.as_deref() {
            Some("tuir") => true,
            Some("legacy") => false,
            None => !rewrite,
            Some(_) => return Err(i18n::pipeline()),
        };
        if options.action.as_deref() == Some("emit-llvm") && !options.enabled {
            return Err(i18n::llvm_pipeline());
        }
        if !options.enabled
            && (options.backend.is_some()
                || options.target.is_some()
                || options.action.as_deref().is_some_and(|action| action != "S"))
        {
            return Err(i18n::tuir_pipeline());
        }
        if let Some(backend) = &options.backend {
            if !matches!(backend.as_str(), "c" | "llvm") {
                return Err(i18n::tuir_backend());
            }
        }
        if options.enabled && options.backend.is_none() {
            options.backend = Some(if options.action.as_deref() == Some("emit-c") {
                "c".into()
            } else {
                "llvm".into()
            });
        }
        if let Some(action) = &options.action {
            let backend = options.backend.as_deref().unwrap_or("llvm");
            if (action == "emit-c" && backend != "c")
                || (action == "emit-llvm" && backend != "llvm")
            {
                return Err(i18n::output_backend());
            }
        }
        if options.enabled {
            if let Some(mut end) = run_input_end {
                while retained.get(end).is_some_and(|arg| matches!(arg.as_str(), "-asm" | "--asm")) {
                    if retained.get(end + 1).is_none_or(|path| path.starts_with('-')) {
                        return Err(i18n::assembly_input());
                    }
                    end += 2;
                }
                options.program_args = retained.split_off(end);
            }
            let actions = retained
                .iter()
                .filter(|arg| {
                    matches!(
                        arg.as_str(),
                        "-emit-tuir" | "--emit-tuir" | "-rewrite-tuzo" | "--rewrite-tuzo"
                    )
                })
                .count();
            if options.run_pos.is_some() && (actions > 0 || options.action.is_some()) {
                return Err(i18n::run_with_output_action());
            }
            if actions + usize::from(options.action.is_some()) > 1 {
                return Err(i18n::conflicting_actions());
            }
            if actions > 0 && options.target.is_some() {
                return Err(i18n::target_bound_text_export());
            }
        }
        *args = retained;
        Ok(options)
    }

    pub fn uses_llvm(&self) -> bool {
        self.backend.as_deref() == Some("llvm")
    }

    pub fn validate_compiler(&self, backend: Option<&str>) -> Result<(), String> {
        if self.backend.as_deref() == Some("llvm") && backend.is_some_and(|b| b != "clang") {
            return Err(i18n::llvm_requires_clang());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn emit(
        &self,
        modules: &[tuir::Module],
        input: &str,
        extra_inputs: &[String],
        output: Option<&Path>,
        cc: &[String],
        _c23: bool,
        optimization: Option<&str>,
        objects: &[String],
        extra_link_args: &[String],
        lib_dirs: &[String],
        libs: &[String],
        verbose: bool,
        debug_symbols: bool,
        freestanding: bool,
        run: bool,
    ) -> Result<(), String> {
        let llvm = self.backend.as_deref() == Some("llvm");
        let text_only = matches!(self.action.as_deref(), Some("emit-c" | "emit-llvm"));
        let object_only = self.action.as_deref() == Some("c");
        let assembly_only = self.action.as_deref() == Some("S");
        if (text_only || object_only || assembly_only)
            && (!objects.is_empty()
                || !extra_link_args.is_empty()
                || !lib_dirs.is_empty()
                || !libs.is_empty())
        {
            return Err(i18n::link_inputs_require_executable());
        }
        let in_process = cfg!(feature = "in-process-llvm") && llvm && !text_only;
        let standalone = in_process && (object_only || assembly_only);
        #[cfg(feature = "in-process-llvm")]
        let native = if standalone {
            llvm_backend::native::default_target()
        } else {
            query_compiler_target(cc)?
        };
        #[cfg(not(feature = "in-process-llvm"))]
        let native = query_compiler_target(cc)?;
        let optimization = optimization.unwrap_or("-O0");
        let effective = if llvm && !in_process {
            Some(query_llvm_target(cc, optimization)?)
        } else {
            None
        };
        if let Some(requested) = self.target.as_deref() {
            if !standalone && requested != native && effective.as_deref() != Some(requested) {
                let target = effective.as_deref().unwrap_or(&native);
                return Err(i18n::toolchain_target_mismatch(target, requested));
            }
        }
        let target = effective.as_deref().or(self.target.as_deref()).unwrap_or(&native);
        if !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || !(target.starts_with("arm64-apple-darwin")
                || target.starts_with("aarch64-apple-darwin")
                || target.starts_with("x86_64-apple-darwin")
                || target.starts_with("arm64-apple-macosx")
                || target.starts_with("aarch64-apple-macosx")
                || target.starts_with("x86_64-apple-macosx")
                || target.starts_with("x86_64-unknown-linux-gnu")
                || target.starts_with("x86_64-pc-linux-gnu")
                || target.starts_with("aarch64-unknown-linux-gnu"))
        {
            return Err(i18n::unsupported_tuir_target(target));
        }
        if verbose {
            eprintln!(
                "[tuzoc] {}",
                i18n::verbose_tuir_target(if in_process {
                    "llvm (in-process)"
                } else if llvm {
                    "llvm"
                } else {
                    "c"
                }, target)
            );
        }
        let emit_artifact = |module: &tuir::Module| -> Result<Vec<u8>, String> {
            if in_process {
                #[cfg(feature = "in-process-llvm")]
                {
                    let macos_deployment = if standalone {
                        None
                    } else {
                        tuzoc::ctype_probe::predefined_macros(cc, None, _c23)
                            .iter()
                            .find_map(|line| {
                                line.strip_prefix(
                                    "#define __ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__ ",
                                )?
                                .trim()
                                .parse::<u32>()
                                .ok()
                                .map(|version| {
                                    (version / 10000, version / 100 % 100, version % 100)
                                })
                            })
                    };
                    if assembly_only {
                        return llvm_backend::native::emit_assembly(
                            module, target, optimization, macos_deployment, debug_symbols,
                        );
                    }
                    return llvm_backend::native::emit_object(
                        module,
                        target,
                        optimization,
                        macos_deployment,
                        debug_symbols,
                    );
                }
                #[cfg(not(feature = "in-process-llvm"))]
                unreachable!()
            } else if llvm {
                llvm_backend::emit_llvm_ir_with_debug(
                    module, Some(target), debug_symbols.then_some(optimization != "-O0"),
                ).map(String::into_bytes)
            } else {
                c_backend::emit_c(module).map(String::into_bytes)
            }
        };
        let default_output = if text_only || object_only || assembly_only {
            Path::new(input).with_extension(if assembly_only {
                "s"
            } else if object_only {
                "o"
            } else if llvm {
                "ll"
            } else {
                "c"
            })
        } else {
            PathBuf::from(format!("a.out{}", std::env::consts::EXE_SUFFIX))
        };
        let destination = output.unwrap_or(&default_output);
        let canonical_destination = fs::canonicalize(destination).ok();
        let overwrites_input = std::iter::once(input)
            .chain(extra_inputs.iter().chain(objects).map(String::as_str))
            .any(|source| {
                destination == Path::new(source)
                    || canonical_destination.as_ref().is_some_and(|destination| {
                        fs::canonicalize(source).ok().as_ref() == Some(destination)
                    })
            });
        if overwrites_input {
            return Err(i18n::output_overwrites_input());
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut id = 0u64;
        let (temporary, mut file) = loop {
            let temporary = parent.join(format!(".tuzoc-tuir-{}-{id}", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => break (temporary, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => id += 1,
                Err(e) => return Err(i18n::cannot_create_output(e)),
            }
        };
        let darwin_debug = debug_symbols && !run && !text_only && !object_only && !assembly_only
            && (target.contains("-apple-darwin") || target.contains("-apple-macosx"));
        let mut staging = None;
        let mut toolchain_inputs = Vec::new();
        let result = (|| {
            if text_only || standalone {
                let module = modules
                    .first()
                    .ok_or_else(i18n::tuir_no_modules)?;
                file.write_all(&emit_artifact(module)?)
                    .map_err(i18n::cannot_write_output)?;
                drop(file);
            } else {
                drop(file);
                let extension = if in_process {
                    "o"
                } else if llvm {
                    "ll"
                } else {
                    "c"
                };
                for module in modules {
                    let artifact = emit_artifact(module)?;
                    let source = super::write_clang_temp_file(&artifact, extension)
                        .map_err(i18n::cannot_write_toolchain_input)?;
                    toolchain_inputs.push(source);
                }
                let linked_output = if darwin_debug {
                    let directory = temporary.with_extension("link");
                    let mut builder = fs::DirBuilder::new();
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::DirBuilderExt;
                        builder.mode(0o700);
                    }
                    builder.create(&directory).map_err(i18n::cannot_stage_debug_output)?;
                    let output_dir = directory.join("output");
                    staging = Some(directory);
                    fs::create_dir(&output_dir)
                        .map_err(i18n::cannot_stage_debug_output)?;
                    output_dir.join(destination.file_name().ok_or_else(i18n::missing_output_filename)?)
                } else {
                    temporary.clone()
                };
                let mut command = Command::new(&cc[0]);
                command.args(&cc[1..]).args(&toolchain_inputs);
                if freestanding {
                    // Mirrors the legacy bare-metal compile flags. `-nostdlib`
                    // is a link-time decision: it must not leak into `-c`/`-S`
                    // object output, which never links.
                    command.args([
                        "-ffreestanding",
                        "-fno-builtin",
                        "-fno-stack-protector",
                        "-fno-pic",
                        "-fno-pie",
                        "-fno-asynchronous-unwind-tables",
                    ]);
                    if target.starts_with("x86_64") {
                        // Same bare-metal register/SIMD contract as the legacy
                        // path's `-arch`-driven flags.
                        command.args(["-mno-sse", "-mno-mmx", "-mno-red-zone"]);
                    }
                    if !object_only && !assembly_only {
                        command.arg("-nostdlib");
                    }
                }
                if darwin_debug && !in_process {
                    command.arg("-g");
                }
                if assembly_only {
                    command.arg("-S");
                } else if object_only {
                    command.arg("-c");
                }
                if !in_process {
                    command.arg(optimization);
                }
                let status = command
                    .args(objects)
                    .args(extra_link_args)
                    .args(lib_dirs.iter().flat_map(|d| ["-L".to_string(), d.clone()]))
                    .args(libs.iter().map(|l| format!("-l{l}")))
                    .arg("-o")
                    .arg(&linked_output)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .status()
                    .map_err(i18n::cannot_execute_toolchain)?;
                if !status.success() {
                    return Err(i18n::tuir_toolchain_failed());
                }
                if let Some(directory) = &staging {
                    let bundle = |path: &Path| {
                        let mut name = path.as_os_str().to_os_string();
                        name.push(".dSYM");
                        PathBuf::from(name)
                    };
                    let staged_bundle = bundle(&linked_output);
                    if !staged_bundle.is_dir() {
                        let status = Command::new("dsymutil")
                            .arg(&linked_output)
                            .status()
                            .map_err(i18n::cannot_execute_dsymutil)?;
                        if !status.success() {
                            return Err(i18n::dsymutil_failed());
                        }
                    }
                    let destination_bundle = bundle(destination);
                    let backup = directory.join("previous.dSYM");
                    let previous = destination_bundle.symlink_metadata().is_ok();
                    if previous {
                        if !destination_bundle.join("Contents/Info.plist").is_file()
                            || !destination_bundle.join("Contents/Resources/DWARF").is_dir()
                        {
                            return Err(i18n::invalid_dsym_bundle());
                        }
                        fs::rename(&destination_bundle, &backup)
                            .map_err(i18n::cannot_stage_existing_debug_output)?;
                    }
                    let published = fs::rename(&staged_bundle, &destination_bundle)
                        .and_then(|()| fs::rename(&linked_output, destination).inspect_err(|_| {
                            let _ = fs::rename(&destination_bundle, &staged_bundle);
                        }));
                    if let Err(error) = published {
                        if previous {
                            if let Err(restore) = fs::rename(&backup, &destination_bundle) {
                                let backup = backup.display().to_string();
                                staging = None;
                                return Err(i18n::cannot_restore_dsym(error, backup, restore));
                            }
                        }
                        return Err(i18n::cannot_publish_debug_output(error));
                    }
                    return Ok(());
                }
            }
            fs::rename(&temporary, destination).map_err(i18n::cannot_publish_output)
        })();
        for source in toolchain_inputs {
            let _ = fs::remove_file(source);
        }
        if let Some(directory) = staging {
            let _ = fs::remove_dir_all(directory);
        }
        let _ = fs::remove_file(temporary);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn run_program_arguments_are_preserved() {
        let mut args = [
            "tuzoc",
            "run",
            "-O2",
            "main.tuzo",
            "-c",
            "-target",
            "anything",
        ]
        .map(String::from)
        .to_vec();
        let options = Options::extract(&mut args).unwrap();
        assert!(options.enabled && options.uses_llvm());
        assert_eq!(args, ["tuzoc", "run", "-O2", "main.tuzo"]);
        assert_eq!(options.run_pos, Some(1));
        assert_eq!(options.program_args, ["-c", "-target", "anything"]);
    }

    #[test]
    fn pipeline_selection_keeps_c_explicit() {
        for (flags, enabled, llvm) in [
            (&[][..], true, true),
            (&["-pipeline", "tuir"][..], true, true),
            (&["-pipeline", "legacy"][..], false, false),
            (&["-rewrite-tuzo"][..], false, false),
            (&["-emit-c"][..], true, false),
            (&["-c"][..], true, true),
        ] {
            let mut args = ["tuzoc"].into_iter().chain(flags.iter().copied())
                .chain(["main.tuzo"]).map(str::to_owned).collect();
            let options = Options::extract(&mut args).unwrap();
            assert_eq!((options.enabled, options.uses_llvm()), (enabled, llvm), "{flags:?}");
        }
    }
}
