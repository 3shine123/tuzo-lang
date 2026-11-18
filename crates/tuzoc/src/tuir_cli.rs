use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

#[derive(Default)]
pub(super) struct Options {
    pub enabled: bool,
    pub action: Option<String>,
    backend: Option<String>,
    target: Option<String>,
}

impl Options {
    pub fn extract(args: &mut Vec<String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut pipeline = None;
        let mut retained = vec![args[0].clone()];
        let mut i = 1;
        let mut run = false;
        while i < args.len() {
            if args[i] == "run" {
                run = true;
                retained.push(args[i].clone());
                i += 1;
                continue;
            }
            if run && !args[i].starts_with('-') {
                retained.extend_from_slice(&args[i..]);
                break;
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
                    | "-S"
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
            let (flag, inline) = args[i]
                .split_once('=')
                .map_or((args[i].as_str(), None), |(a, b)| (a, Some(b)));
            let flag = flag.trim_start_matches('-');
            if args[i].starts_with('-') && matches!(flag, "pipeline" | "tuir-backend" | "target") {
                let value = if let Some(value) = inline {
                    value.to_string()
                } else {
                    i += 1;
                    args.get(i)
                        .filter(|v| !v.starts_with('-'))
                        .cloned()
                        .ok_or_else(|| format!("-{flag} requires a value"))?
                };
                match flag {
                    "pipeline" => pipeline = Some(value),
                    "tuir-backend" => options.backend = Some(value),
                    _ => options.target = Some(value),
                }
            } else if args[i].starts_with('-') && matches!(flag, "emit-c" | "emit-llvm" | "c") {
                if inline.is_some() || options.action.replace(flag.to_string()).is_some() {
                    return Err(
                        "TUIR output actions are mutually exclusive and take no value".into(),
                    );
                }
            } else {
                retained.push(args[i].clone());
            }
            i += 1;
        }
        match pipeline.as_deref() {
            Some("tuir") => options.enabled = true,
            Some("legacy") | None => {}
            Some(_) => return Err("-pipeline expects legacy or tuir".into()),
        }
        if !options.enabled
            && (options.backend.is_some() || options.target.is_some() || options.action.is_some())
        {
            return Err("TUIR backend, target and output options require -pipeline tuir".into());
        }
        if let Some(backend) = &options.backend {
            if !matches!(backend.as_str(), "c" | "llvm") {
                return Err("-tuir-backend expects c or llvm".into());
            }
        }
        if let Some(action) = &options.action {
            let backend = options.backend.as_deref().unwrap_or("c");
            if (action == "emit-c" && backend != "c")
                || (action == "emit-llvm" && backend != "llvm")
            {
                return Err("output action does not match -tuir-backend".into());
            }
        }
        if options.enabled {
            let actions = retained
                .iter()
                .filter(|arg| {
                    matches!(
                        arg.as_str(),
                        "-emit-tuir" | "--emit-tuir" | "-rewrite-tuzo" | "--rewrite-tuzo"
                    )
                })
                .count();
            if actions + usize::from(options.action.is_some()) > 1 {
                return Err("TUIR output actions are mutually exclusive".into());
            }
            if actions > 0 && options.target.is_some() {
                return Err(
                    "target-bound TUIR text export is not implemented; omit -target".into(),
                );
            }
        }
        *args = retained;
        Ok(options)
    }

    pub fn validate_compiler(&self, backend: Option<&str>) -> Result<(), String> {
        if self.backend.as_deref() == Some("llvm") && backend.is_some_and(|b| b != "clang") {
            return Err("TUIR LLVM requires the clang toolchain".into());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn emit(
        &self,
        module: &tuir::Module,
        input: &str,
        output: Option<&str>,
        cc: &[String],
        optimization: Option<&str>,
        objects: &[String],
        lib_dirs: &[String],
        libs: &[String],
        verbose: bool,
    ) -> Result<(), String> {
        let llvm = self.backend.as_deref() == Some("llvm");
        let text_only = matches!(self.action.as_deref(), Some("emit-c" | "emit-llvm"));
        let object_only = self.action.as_deref() == Some("c");
        if (text_only || object_only)
            && (!objects.is_empty() || !lib_dirs.is_empty() || !libs.is_empty())
        {
            return Err("link inputs require TUIR executable output".into());
        }
        let target_output = Command::new(&cc[0])
            .args(&cc[1..])
            .arg("-dumpmachine")
            .output()
            .map_err(|e| format!("cannot query target: {e}"))?;
        if !target_output.status.success() {
            return Err(format!(
                "target query failed: {}",
                String::from_utf8_lossy(&target_output.stderr)
            ));
        }
        let native = String::from_utf8(target_output.stdout)
            .map_err(|_| "invalid toolchain target")?
            .trim()
            .to_string();
        let target = self.target.as_deref().unwrap_or(&native);
        if target != native {
            return Err(format!(
                "TUIR scalar CLI currently requires toolchain target {native}; requested {target}"
            ));
        }
        if !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || !(target.starts_with("arm64-apple-darwin")
                || target.starts_with("aarch64-apple-darwin")
                || target.starts_with("x86_64-apple-darwin")
                || target.starts_with("x86_64-unknown-linux-gnu")
                || target.starts_with("x86_64-pc-linux-gnu")
                || target.starts_with("aarch64-unknown-linux-gnu"))
        {
            return Err(format!("unsupported TUIR scalar target {target}"));
        }
        if verbose {
            eprintln!(
                "[tuzoc] TUIR {} target {target}",
                if llvm { "llvm" } else { "c" }
            );
        }
        let text = if llvm {
            tuzo_llvm_backend::emit_llvm_ir(module, Some(target))?
        } else {
            tuzo_c_backend::emit_c(module)?
        };
        let default_output = if text_only || object_only {
            Path::new(input).with_extension(if object_only {
                "o"
            } else if llvm {
                "ll"
            } else {
                "c"
            })
        } else {
            Path::new(input).with_extension("")
        };
        let destination = output.map(Path::new).unwrap_or(&default_output);
        if destination == Path::new(input)
            || (destination.exists()
                && fs::canonicalize(destination).ok() == fs::canonicalize(input).ok())
        {
            return Err("output must not overwrite the input source".into());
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
                Err(e) => return Err(format!("cannot create output: {e}")),
            }
        };
        let result = (|| {
            if text_only {
                file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                drop(file);
            } else {
                drop(file);
                let source = super::write_clang_temp_file(&text).map_err(|e| e.to_string())?;
                let result = Command::new(&cc[0])
                    .args(&cc[1..])
                    .args(["-x", if llvm { "ir" } else { "c" }])
                    .arg(&source)
                    .args(["-x", "none"])
                    .args(if object_only { vec!["-c"] } else { vec![] })
                    .arg(optimization.unwrap_or("-O0"))
                    .args(objects)
                    .args(lib_dirs.iter().flat_map(|d| ["-L".to_string(), d.clone()]))
                    .args(libs.iter().map(|l| format!("-l{l}")))
                    .arg("-o")
                    .arg(&temporary)
                    .output();
                let _ = fs::remove_file(source);
                let result = result.map_err(|e| format!("cannot execute toolchain: {e}"))?;
                std::io::stderr()
                    .write_all(&result.stderr)
                    .map_err(|e| e.to_string())?;
                if !result.status.success() {
                    return Err("TUIR toolchain compilation failed".into());
                }
            }
            fs::rename(&temporary, destination).map_err(|e| format!("cannot publish output: {e}"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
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
        let original = args.clone();
        assert!(!Options::extract(&mut args).unwrap().enabled);
        assert_eq!(args, original);
    }
}
