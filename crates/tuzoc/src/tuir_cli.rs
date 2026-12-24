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
        return Err(i18n::target_query_failed(String::from_utf8_lossy(
            &output.stderr,
        )));
    }
    String::from_utf8(output.stdout)
        .map(|target| target.trim().to_owned())
        .map_err(|_| i18n::invalid_toolchain_target())
}

pub(super) fn link_input_extension(path: &str) -> Option<&str> {
    Path::new(path).extension().and_then(|ext| ext.to_str())
}

pub(super) struct MacosLink {
    sdk: PathBuf,
    sdk_version: String,
    deployment: (u32, u32, u32),
}

fn macos_version(version: &str) -> Result<(u32, u32, u32), String> {
    let mut parts = version.split('.');
    let parse = |part: &str| {
        part.parse::<u32>()
            .map_err(|_| format!("invalid macOS version: {version}"))
    };
    let major = parse(parts.next().unwrap_or_default())?;
    let minor = parse(parts.next().unwrap_or("0"))?;
    let patch = parse(parts.next().unwrap_or("0"))?;
    if parts.next().is_some() {
        return Err(format!("invalid macOS version: {version}"));
    }
    Ok((major, minor, patch))
}

impl MacosLink {
    pub(super) fn discover() -> Result<Self, String> {
        let sdk = if let Some(path) =
            std::env::var_os("SDKROOT").filter(|p| Path::new(p).is_absolute() && p != "/")
        {
            PathBuf::from(path)
        } else {
            let output = Command::new("/usr/bin/xcrun")
                .args(["--sdk", "macosx", "--show-sdk-path"])
                .output()
                .map_err(i18n::cannot_execute_toolchain)?;
            if !output.status.success() {
                return Err(format!(
                    "macOS SDK discovery failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            PathBuf::from(String::from_utf8_lossy(&output.stdout).trim())
        };
        let settings = fs::read(sdk.join("SDKSettings.json"))
            .map_err(|error| format!("cannot read macOS SDK settings: {error}"))?;
        let settings: serde_json::Value = serde_json::from_slice(&settings)
            .map_err(|error| format!("invalid macOS SDK settings: {error}"))?;
        let sdk_version = settings["Version"]
            .as_str()
            .ok_or("macOS SDK settings have no Version field")?;
        let maximum = macos_version(sdk_version)?;
        let deployment = match std::env::var("MACOSX_DEPLOYMENT_TARGET") {
            Ok(value) if !value.is_empty() => macos_version(&value)?,
            _ => maximum,
        };
        if deployment < (11, 0, 0) || deployment > maximum {
            return Err(
                "macOS arm64 deployment target must be between 11.0 and the SDK version".into(),
            );
        }
        Ok(Self {
            sdk,
            sdk_version: sdk_version.into(),
            deployment,
        })
    }

    #[cfg(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    ))]
    fn system_header_dirs(&self, nostdinc: bool) -> Result<Vec<String>, String> {
        let mut dirs = Vec::new();
        if !nostdinc {
            // Darwin.cpp:DarwinClang::AddClangSystemIncludeArgs searches the toolchain resource headers before the SDK.
            let resource = Command::new("/usr/bin/xcrun")
                .args(["--sdk", "macosx", "--find", "ld"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .and_then(|output| {
                    let path = String::from_utf8(output.stdout).ok()?;
                    let root = Path::new(path.trim()).parent()?.parent()?.join("lib/clang");
                    fs::read_dir(root)
                        .ok()?
                        .filter_map(Result::ok)
                        .filter_map(|entry| {
                            let version = macos_version(entry.file_name().to_str()?).ok()?;
                            let include = entry.path().join("include");
                            include
                                .join("stdarg.h")
                                .is_file()
                                .then_some((version, include))
                        })
                        .max()
                        .map(|(_, include)| include)
                });
            dirs.extend(resource);
            dirs.push(self.sdk.join("usr/include"));
            dirs.push(self.sdk.join("System/Library/Frameworks"));
        }
        dirs.into_iter()
            .map(|dir| {
                dir.into_os_string()
                    .into_string()
                    .map_err(|_| "macOS system header path is not valid UTF-8".to_owned())
            })
            .collect()
    }

    #[cfg(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    ))]
    pub(super) fn header_environment(
        &self,
        c23: bool,
        nostdinc: bool,
        freestanding: bool,
    ) -> Result<tuzoc::pipeline::CHeaderEnvironment, String> {
        let system_dirs = self.system_header_dirs(nostdinc)?;
        let (major, minor, patch) = self.deployment;
        // clang/lib/Basic/Targets/OSTargets.cpp:getDarwinDefines describes the SDK's deployment guard.
        let version = major * 10000 + minor * 100 + patch;
        let mut predefines: Vec<String> = [
            "__APPLE__ 1",
            "__MACH__ 1",
            "__APPLE_CC__ 6000",
            "__aarch64__ 1",
            "__arm64 1",
            "__arm64__ 1",
            "__AARCH64EL__ 1",
            "__ARM_ARCH 8",
            "__ARM_ARCH_ISA_A64 1",
            "__LP64__ 1",
            "_LP64 1",
            "__LITTLE_ENDIAN__ 1",
            "__ORDER_LITTLE_ENDIAN__ 1234",
            "__ORDER_BIG_ENDIAN__ 4321",
            "__BYTE_ORDER__ __ORDER_LITTLE_ENDIAN__",
            "__BLOCKS__ 1",
            "__GNUC__ 4",
            "__GNUC_MINOR__ 2",
            "__GNUC_PATCHLEVEL__ 1",
            "__STDC__ 1",
            "__CHAR_BIT__ 8",
            "__SIZEOF_POINTER__ 8",
            "__LONG_WIDTH__ 64",
            "__SIZEOF_INT128__ 16",
            "__SIZE_TYPE__ long unsigned int",
            "__PTRDIFF_TYPE__ long int",
            "__WCHAR_TYPE__ int",
            "__WINT_TYPE__ int",
            "__BITINT_MAXWIDTH__ 128",
            "__ATOMIC_RELAXED 0",
            "__ATOMIC_CONSUME 1",
            "__ATOMIC_ACQUIRE 2",
            "__ATOMIC_RELEASE 3",
            "__ATOMIC_ACQ_REL 4",
            "__ATOMIC_SEQ_CST 5",
        ]
        .into_iter()
        .map(|def| format!("#define {def}"))
        .collect();
        predefines.extend([
            format!("#define __ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__ {version}"),
            format!("#define __ENVIRONMENT_OS_VERSION_MIN_REQUIRED__ {version}"),
            format!(
                "#define __STDC_VERSION__ {}",
                if c23 { "202311L" } else { "201710L" }
            ),
            format!("#define __STDC_HOSTED__ {}", u8::from(!freestanding)),
        ]);
        Ok(tuzoc::pipeline::CHeaderEnvironment {
            system_dirs,
            predefines,
        })
    }

    #[cfg(all(
        feature = "in-process-llvm",
        target_os = "macos",
        target_arch = "aarch64"
    ))]
    fn assemble_input(
        &self,
        path: &str,
        include_dirs: &[String],
        pic: bool,
    ) -> Result<(Vec<u8>, String), String> {
        if link_input_extension(path) == Some("s") {
            return llvm_backend::native::assemble(path, self.deployment, pic);
        }
        let source = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        let environment = self.header_environment(false, false, false)?;
        let dirs: Vec<_> = include_dirs
            .iter()
            .chain(&environment.system_dirs)
            .cloned()
            .collect();
        let preprocessed = preprocessor::Preprocessor::process_c_header_with_prelude(
            &source,
            path,
            &dirs,
            &["__ASSEMBLER__"],
            &environment.predefines,
        )?;
        let mut assembly = String::new();
        let mut previous = (String::new(), 0u32);
        for (index, text) in preprocessed.resolved_tuzo.lines().enumerate() {
            let origin = preprocessed.source_map.locate(index + 1);
            if !origin.0.is_empty() && (origin.0 != previous.0 || origin.1 != previous.1 + 1) {
                // LLVM MC's AsmParser::parseCppHashLineFilenameComment reads these markers.
                assembly.push_str(&format!("# {} {:?}\n", origin.1, origin.0));
            }
            assembly.push_str(text);
            assembly.push('\n');
            previous = origin;
        }
        llvm_backend::native::assemble_source(path, Some(assembly.as_bytes()), self.deployment, pic)
    }

    pub(super) fn command(&self) -> Command {
        let (major, minor, patch) = self.deployment;
        // Darwin.cpp (addPlatformVersionArgs) passes deployment and SDK as distinct versions.
        let mut command = Command::new("/usr/bin/xcrun");
        command
            .args([
                "--sdk",
                "macosx",
                "ld",
                "-arch",
                "arm64",
                "-platform_version",
                "macos",
            ])
            .arg(format!("{major}.{minor}.{patch}"))
            .arg(&self.sdk_version)
            .arg("-syslibroot")
            .arg(&self.sdk);
        command
    }
}

pub(super) fn publish_macos_debug_output(
    directory: &Path,
    linked_output: &Path,
    destination: &Path,
    preserve_staging: &mut bool,
) -> Result<(), String> {
    let bundle = |path: &Path| {
        let mut name = path.as_os_str().to_os_string();
        name.push(".dSYM");
        PathBuf::from(name)
    };
    let staged_bundle = bundle(linked_output);
    if !staged_bundle.is_dir() {
        let status = Command::new("/usr/bin/xcrun")
            .args(["--sdk", "macosx", "dsymutil"])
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
    let published = fs::rename(&staged_bundle, &destination_bundle).and_then(|()| {
        fs::rename(linked_output, destination).inspect_err(|_| {
            let _ = fs::rename(&destination_bundle, &staged_bundle);
        })
    });
    if let Err(error) = published {
        if previous {
            if let Err(restore) = fs::rename(&backup, &destination_bundle) {
                let backup = backup.display().to_string();
                *preserve_staging = true;
                return Err(i18n::cannot_restore_dsym(error, backup, restore));
            }
        }
        return Err(i18n::cannot_publish_debug_output(error));
    }
    Ok(())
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
        return Err(i18n::llvm_target_query_failed(String::from_utf8_lossy(
            &output.stderr,
        )));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("target triple = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| i18n::missing_llvm_target())
}

#[derive(Clone, Copy)]
pub(super) enum IrInput {
    Tuir,
    Llvm,
}

#[derive(Default)]
pub(super) struct Options {
    pub enabled: bool,
    pub action: Option<String>,
    backend: Option<String>,
    target: Option<String>,
    pub header_report: bool,
    pub pure_c: bool,
    pub ir_input: Option<IrInput>,
    pub native_link: bool,
    native_static: bool,
    native_entry: Option<String>,
    pub run_pos: Option<usize>,
    pub program_args: Vec<String>,
    pub defines: Vec<preprocessor::CommandLineDefine>,
}

impl Options {
    pub fn extract(args: &mut Vec<String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut pipeline = None;
        let mut rewrite = false;
        let mut stop_at_text = false;
        let mut emit_tuir = false;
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
            if let Some(joined) = args[i].strip_prefix("-D") {
                let operand = if joined.is_empty() {
                    i += 1;
                    args.get(i).ok_or_else(|| "missing macro operand for -D".to_string())?
                } else {
                    joined
                };
                options.defines.push(preprocessor::CommandLineDefine::parse(operand)?);
                i += 1;
                continue;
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
                    args.get(i)
                        .map(String::as_str)
                        .ok_or_else(i18n::missing_source_language)?
                };
                options.pure_c = language == "c";
                options.ir_input = match language {
                    "c" | "tuzo" => None,
                    "tuir" => Some(IrInput::Tuir),
                    "llvm-ir" => Some(IrInput::Llvm),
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
            } else if args[i].starts_with('-') && flag == "native-link" {
                if inline.is_some() {
                    return Err("-native-link does not take a value".into());
                }
                options.native_link = true;
            } else if args[i].starts_with('-') && flag == "static" {
                if inline.is_some() {
                    return Err("-static does not take a value".into());
                }
                options.native_static = true;
            } else if args[i] == "-e" || args[i].starts_with("-e=") {
                let entry = if let Some(value) = inline {
                    value
                } else {
                    i += 1;
                    args.get(i).map(String::as_str).unwrap_or_default()
                };
                if entry.is_empty() || entry.starts_with('-') {
                    return Err(i18n::missing_value("-e"));
                }
                options.native_entry = Some(entry.to_owned());
            } else if args[i].starts_with('-') && flag == "header-report" {
                if inline.is_some() || options.header_report {
                    return Err(i18n::header_report_once());
                }
                options.header_report = true;
            } else if args[i].starts_with('-') && flag == "S" {
                if inline.is_some() || stop_at_text {
                    return Err(i18n::exclusive_outputs());
                }
                stop_at_text = true;
            } else if matches!(args[i].as_str(), "-emit-tuir" | "--emit-tuir") {
                emit_tuir = true;
                retained.push(args[i].clone());
            } else if args[i].starts_with('-') && matches!(flag, "emit-c" | "emit-llvm" | "c") {
                if inline.is_some() || options.action.replace(flag.to_string()).is_some() {
                    return Err(i18n::exclusive_outputs());
                }
            } else {
                retained.push(args[i].clone());
            }
            i += 1;
        }
        if emit_tuir && (rewrite || options.action.is_some()) {
            return Err(i18n::conflicting_actions());
        }
        let ir_output = if emit_tuir {
            Some("-emit-tuir")
        } else if options.action.as_deref() == Some("emit-llvm") {
            Some("-emit-llvm")
        } else {
            None
        };
        if let Some(flag) = ir_output {
            if !stop_at_text {
                return Err(i18n::ir_output_requires_s(flag));
            }
        } else if stop_at_text {
            if options.action.is_some() {
                return Err(i18n::exclusive_outputs());
            }
            options.action = Some("S".into());
        }
        options.enabled = match pipeline.as_deref() {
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
                || options
                    .action
                    .as_deref()
                    .is_some_and(|action| action != "S"))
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
        if options.has_native_link_options()
            && (!options.enabled || emit_tuir || options.action.is_some())
        {
            return Err(i18n::native_link_options_require_executable());
        }
        if options.native_link
            && (!cfg!(all(
                feature = "in-process-llvm",
                target_os = "macos",
                target_arch = "aarch64"
            )) || !options.enabled
                || !options.uses_llvm()
                || options.action.is_some()
                || options.target.is_some())
        {
            return Err(
                "-native-link requires an in-process LLVM build and a host executable output"
                    .into(),
            );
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
                while retained
                    .get(end)
                    .is_some_and(|arg| matches!(arg.as_str(), "-asm" | "--asm"))
                {
                    if retained
                        .get(end + 1)
                        .is_none_or(|path| path.starts_with('-'))
                    {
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

    pub fn emit_ir_input(
        &mut self,
        kind: IrInput,
        source: &str,
        input: &str,
        output: Option<&Path>,
        optimization: Option<&str>,
        objects: &[String],
        lib_dirs: &[String],
        libs: &[String],
        verbose: bool,
        debug_symbols: bool,
        freestanding: bool,
    ) -> Result<(), String> {
        if !cfg!(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        )) {
            return Err("IR input requires a build with in-process LLVM support".into());
        }
        if !self.uses_llvm() || !matches!(self.action.as_deref(), None | Some("S" | "c")) {
            return Err(
                "IR input requires the LLVM backend and supports -S, -c or executable output"
                    .into(),
            );
        }
        let mut modules = Vec::new();
        let llvm_text = match kind {
            IrInput::Tuir => {
                let parsed =
                    tuir::parse_text(source).map_err(|error| format!("{input}: {error}"))?;
                if let Some(target) = parsed.target {
                    if self
                        .target
                        .as_ref()
                        .is_some_and(|requested| requested != &target)
                    {
                        return Err(format!(
                            "{input}: TUIR target {target} conflicts with -target"
                        ));
                    }
                    self.target = Some(target);
                }
                modules.push(parsed.module);
                None
            }
            IrInput::Llvm => Some(source),
        };
        let native = self
            .action
            .is_none()
            .then(MacosLink::discover)
            .transpose()?;
        self.emit(
            &modules,
            llvm_text,
            input,
            &[],
            output,
            &[],
            native.as_ref(),
            false,
            optimization,
            objects,
            &[],
            &[],
            lib_dirs,
            libs,
            verbose,
            debug_symbols,
            freestanding,
            false,
            false,
        )
    }

    fn has_native_link_options(&self) -> bool {
        self.native_static || self.native_entry.is_some()
    }

    pub fn uses_llvm(&self) -> bool {
        self.backend.as_deref() == Some("llvm")
    }

    pub fn targets_aarch64_elf(&self) -> bool {
        self.target.as_deref() == Some("aarch64-none-elf")
    }

    pub fn uses_host_llvm(&self) -> bool {
        self.enabled && self.uses_llvm() && self.target.is_none()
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
        llvm_text: Option<&str>,
        input: &str,
        extra_inputs: &[String],
        output: Option<&Path>,
        cc: &[String],
        native_macos: Option<&MacosLink>,
        _c23: bool,
        optimization: Option<&str>,
        objects: &[String],
        _include_dirs: &[String],
        extra_link_args: &[String],
        lib_dirs: &[String],
        libs: &[String],
        verbose: bool,
        debug_symbols: bool,
        freestanding: bool,
        dead_strip: bool,
        run: bool,
    ) -> Result<(), String> {
        let llvm = self.backend.as_deref() == Some("llvm");
        let text_only = matches!(self.action.as_deref(), Some("emit-c" | "emit-llvm"));
        let object_only = self.action.as_deref() == Some("c");
        let assembly_only = self.action.as_deref() == Some("S");
        let native_link = native_macos.filter(|_| self.action.is_none());
        if (text_only || object_only || assembly_only)
            && (!objects.is_empty()
                || !extra_link_args.is_empty()
                || !lib_dirs.is_empty()
                || !libs.is_empty())
        {
            return Err(i18n::link_inputs_require_executable());
        }
        let in_process = cfg!(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        )) && llvm
            && !text_only;
        let standalone = in_process && (object_only || assembly_only);
        let bare_elf = self.targets_aarch64_elf();
        if bare_elf && (!freestanding || !llvm || !object_only || self.ir_input.is_some()) {
            return Err("aarch64-none-elf requires LLVM source compilation with -ffreestanding -c".into());
        }
        if native_link.is_some()
            && objects.iter().any(|path| {
                !matches!(
                    link_input_extension(path),
                    Some("o" | "a" | "dylib" | "s" | "S")
                )
            })
        {
            return Err("native linking accepts .o, .a, .dylib, .s and .S inputs".into());
        }
        if self.has_native_link_options() && native_link.is_none() {
            return Err(i18n::native_link_options_require_executable());
        }
        if self.native_static && !freestanding {
            return Err(i18n::native_static_requires_freestanding());
        }
        #[cfg(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        ))]
        let native = if standalone || native_macos.is_some() {
            llvm_backend::native::default_target()
        } else {
            query_compiler_target(cc)?
        };
        #[cfg(not(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        )))]
        let native = query_compiler_target(cc)?;
        let optimization = optimization.unwrap_or("-O0");
        let effective = if llvm && !bare_elf && !in_process && native_macos.is_none() {
            Some(query_llvm_target(cc, optimization)?)
        } else {
            None
        };
        if let Some(requested) = self.target.as_deref() {
            if self.ir_input.is_none()
                && !bare_elf
                && !standalone
                && requested != native
                && effective.as_deref() != Some(requested)
            {
                let target = effective.as_deref().unwrap_or(&native);
                return Err(i18n::toolchain_target_mismatch(target, requested));
            }
        }
        let target = effective
            .as_deref()
            .or(self.target.as_deref())
            .unwrap_or(&native);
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
                || target == "x86_64-linux-gnu"
                || target.starts_with("aarch64-unknown-linux-gnu")
                || bare_elf)
        {
            return Err(i18n::unsupported_tuir_target(target));
        }
        if verbose {
            eprintln!(
                "[tuzoc] {}",
                i18n::verbose_tuir_target(
                    if in_process {
                        "llvm (in-process)"
                    } else if llvm {
                        "llvm"
                    } else {
                        "c"
                    },
                    target
                )
            );
        }
        let emit_artifact = |module: Option<&tuir::Module>| -> Result<Vec<u8>, String> {
            if let Some(ir) = llvm_text {
                #[cfg(all(
                    feature = "in-process-llvm",
                    target_os = "macos",
                    target_arch = "aarch64"
                ))]
                return llvm_backend::native::emit_ir(
                    ir,
                    input,
                    target,
                    optimization,
                    native_macos.map(|link| link.deployment),
                    assembly_only,
                    true,
                    self.target.as_deref(),
                );
                #[cfg(not(all(
                    feature = "in-process-llvm",
                    target_os = "macos",
                    target_arch = "aarch64"
                )))]
                {
                    let _ = ir;
                    return Err("IR input requires a build with in-process LLVM support".into());
                }
            }
            let module = module.ok_or_else(i18n::tuir_no_modules)?;
            if in_process {
                #[cfg(all(
                    feature = "in-process-llvm",
                    target_os = "macos",
                    target_arch = "aarch64"
                ))]
                {
                    let macos_deployment = if let Some(macos) = native_macos {
                        Some(macos.deployment)
                    } else if standalone {
                        None
                    } else {
                        tuzoc::ctype_probe::predefined_macros(cc, None, _c23, freestanding)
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
                            module,
                            target,
                            optimization,
                            macos_deployment
                                .filter(|_| self.ir_input.is_none() || self.target.is_none()),
                            debug_symbols,
                        );
                    }
                    return llvm_backend::native::emit_object(
                        module,
                        target,
                        optimization,
                        macos_deployment
                            .filter(|_| self.ir_input.is_none() || self.target.is_none()),
                        debug_symbols,
                    );
                }
                #[cfg(not(all(
                    feature = "in-process-llvm",
                    target_os = "macos",
                    target_arch = "aarch64"
                )))]
                unreachable!()
            } else if llvm {
                llvm_backend::emit_llvm_ir_with_debug(
                    module,
                    Some(target),
                    debug_symbols.then_some(optimization != "-O0"),
                )
                .map(String::into_bytes)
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
        let darwin_debug = debug_symbols
            && !run
            && !text_only
            && !object_only
            && !assembly_only
            && (target.contains("-apple-darwin") || target.contains("-apple-macosx"));
        let mut staging = None;
        let mut toolchain_inputs = Vec::new();
        #[cfg(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        ))]
        let mut assembly_objects = Vec::new();
        let result = (|| {
            if text_only || standalone {
                file.write_all(&emit_artifact(modules.first())?)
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
                let inputs = modules
                    .iter()
                    .map(Some)
                    .chain(llvm_text.iter().map(|_| None));
                for module in inputs {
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
                    builder
                        .create(&directory)
                        .map_err(i18n::cannot_stage_debug_output)?;
                    let output_dir = directory.join("output");
                    staging = Some(directory);
                    fs::create_dir(&output_dir).map_err(i18n::cannot_stage_debug_output)?;
                    output_dir.join(
                        destination
                            .file_name()
                            .ok_or_else(i18n::missing_output_filename)?,
                    )
                } else {
                    temporary.clone()
                };
                let mut command = if let Some(link) = &native_link {
                    link.command()
                } else {
                    let mut driver = Command::new(&cc[0]);
                    driver.args(&cc[1..]);
                    driver
                };
                if target.ends_with("-linux-gnu") && !freestanding {
                    command.arg("-D_DEFAULT_SOURCE");
                }
                if bare_elf {
                    command.args(["--target=aarch64-none-elf", "-mstrict-align", "-mgeneral-regs-only"]);
                }
                command.args(&toolchain_inputs);
                if !llvm && native_link.is_none() {
                    command.args(self.defines.iter().map(preprocessor::CommandLineDefine::flag));
                }
                if dead_strip
                    && !freestanding
                    && !object_only
                    && !assembly_only
                    && (target.contains("-apple-darwin") || target.contains("-apple-macosx"))
                {
                    if native_link.is_some() {
                        command.arg("-dead_strip");
                    } else {
                        command.args(["-Xlinker", "-dead_strip"]);
                    }
                }
                if native_link.is_some() {
                    if self.native_static {
                        command.arg("-static");
                    }
                    if let Some(entry) = &self.native_entry {
                        command.args(["-e", entry]);
                    }
                } else if freestanding {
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
                if darwin_debug && !in_process && native_link.is_none() {
                    command.arg("-g");
                }
                if assembly_only {
                    command.arg("-S");
                } else if object_only {
                    command.arg("-c");
                }
                if !in_process && native_link.is_none() {
                    command.arg(optimization);
                }
                for path in objects {
                    #[cfg(all(
                        feature = "in-process-llvm",
                        target_os = "macos",
                        target_arch = "aarch64"
                    ))]
                    if let Some(link) = native_link
                        .filter(|_| matches!(link_input_extension(path), Some("s" | "S")))
                    {
                        let (bytes, diagnostics) =
                            link.assemble_input(path, _include_dirs, !self.native_static)?;
                        std::io::stderr()
                            .write_all(diagnostics.as_bytes())
                            .map_err(i18n::cannot_forward_output)?;
                        let object = super::write_clang_temp_file(&bytes, "o")
                            .map_err(i18n::cannot_write_toolchain_input)?;
                        command.arg(&object);
                        assembly_objects.push(object);
                        continue;
                    }
                    command.arg(path);
                }
                if native_link.is_some() {
                    // Foundation passes linker arguments as -Xlinker/value pairs.
                    for pair in extra_link_args.chunks(2) {
                        match pair {
                            [flag, value] if flag == "-Xlinker" => {
                                command.arg(value);
                            }
                            _ => return Err("invalid native linker arguments".into()),
                        }
                    }
                } else {
                    command.args(extra_link_args);
                }
                command
                    .args(lib_dirs.iter().flat_map(|d| ["-L".to_string(), d.clone()]))
                    .args(libs.iter().map(|l| format!("-l{l}")));
                if llvm
                    && target.ends_with("-linux-gnu")
                    && !freestanding
                    && !object_only
                    && !assembly_only
                {
                    if !libs.iter().any(|lib| lib == "m") {
                        command.arg("-lm");
                    }
                    if !libs.iter().any(|lib| lib == "BlocksRuntime") {
                        command.arg("-lBlocksRuntime");
                    }
                    if target.starts_with("aarch64-")
                        && !libs.iter().any(|lib| lib == "atomic")
                    {
                        // LLVM emits libatomic calls when an atomic address lacks natural alignment.
                        command.arg("-latomic");
                    }
                }
                // Darwin.cpp Linker::ConstructJob skips default runtime libraries for -nostdlib.
                if native_link.is_some() && !freestanding {
                    command.arg("-lSystem");
                }
                let output = command
                    .arg("-o")
                    .arg(&linked_output)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .output()
                    .map_err(i18n::cannot_execute_toolchain)?;
                std::io::stderr()
                    .write_all(&output.stderr)
                    .map_err(i18n::cannot_forward_output)?;
                if !output.status.success() {
                    let diagnostics = String::from_utf8_lossy(&output.stderr);
                    let link_only = in_process
                        && objects.iter().all(|path| {
                            matches!(
                                Path::new(path).extension().and_then(|ext| ext.to_str()),
                                Some("o" | "a" | "dylib")
                            )
                        });
                    let link_failed = !object_only
                        && !assembly_only
                        && (native_link.is_some()
                            || link_only
                            || diagnostics.lines().any(|line| {
                                line.contains(": error: linker command failed with exit code ")
                                    || line.starts_with("collect2: error: ld returned ")
                            }));
                    if link_failed {
                        for (artifact, source) in toolchain_inputs.iter().zip(
                            std::iter::once(input).chain(extra_inputs.iter().map(String::as_str)),
                        ) {
                            let Some(stem) = artifact.file_stem().and_then(|s| s.to_str()) else {
                                continue;
                            };
                            // Clang can add a random suffix when it compiles IR to a link input.
                            let object = diagnostics
                                .split(|ch: char| {
                                    !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_' | '.')
                                })
                                .find(|word| {
                                    let Some(suffix) = word
                                        .strip_prefix(stem)
                                        .and_then(|tail| tail.strip_suffix(".o"))
                                    else {
                                        return false;
                                    };
                                    suffix.is_empty()
                                        || (!in_process
                                            && suffix.strip_prefix('-').is_some_and(|hex| {
                                                !hex.is_empty()
                                                    && hex.bytes().all(|b| b.is_ascii_hexdigit())
                                            }))
                                });
                            if let Some(object) = object {
                                eprintln!("{}", i18n::link_input_source(object, source));
                            }
                        }
                        return Err(i18n::link_failed());
                    }
                    return Err(i18n::tuir_toolchain_failed());
                }
                if let Some(directory) = &staging {
                    let mut preserve_staging = false;
                    let published = publish_macos_debug_output(
                        directory,
                        &linked_output,
                        destination,
                        &mut preserve_staging,
                    );
                    if preserve_staging {
                        staging = None;
                    }
                    published?;
                    return Ok(());
                }
            }
            fs::rename(&temporary, destination).map_err(i18n::cannot_publish_output)
        })();
        for source in toolchain_inputs {
            let _ = fs::remove_file(source);
        }
        #[cfg(all(
            feature = "in-process-llvm",
            target_os = "macos",
            target_arch = "aarch64"
        ))]
        for object in assembly_objects {
            let _ = fs::remove_file(object);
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
            (&["-pipeline", "legacy"][..], false, false),
            (&["-rewrite-tuzo"][..], false, false),
            (&["-emit-c"][..], true, false),
            (&["-c"][..], true, true),
        ] {
            let mut args = ["tuzoc"]
                .into_iter()
                .chain(flags.iter().copied())
                .chain(["main.tuzo"])
                .map(str::to_owned)
                .collect();
            let options = Options::extract(&mut args).unwrap();
            assert_eq!(
                (options.enabled, options.uses_llvm()),
                (enabled, llvm),
                "{flags:?}"
            );
        }
    }
}
