use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::{ptr, slice, sync::Once};

use tuir::Module;

type Handle = *mut c_void;
type Message = *mut c_char;
type ByteSink = unsafe extern "C" fn(Handle, *const u8, usize);

// ABI declarations from LLVM 23's llvm-c headers.
extern "C" {
    fn LLVMInitializeAArch64TargetInfo();
    fn LLVMInitializeAArch64Target();
    fn LLVMInitializeAArch64TargetMC();
    fn LLVMInitializeAArch64AsmPrinter();
    fn LLVMInitializeAArch64AsmParser();
    fn LLVMGetDefaultTargetTriple() -> Message;
    fn LLVMDisposeMessage(message: Message);
    fn LLVMContextCreate() -> Handle;
    fn LLVMContextDispose(context: Handle);
    fn LLVMCreateMemoryBufferWithMemoryRangeCopy(
        data: *const c_char,
        len: usize,
        name: *const c_char,
    ) -> Handle;
    fn LLVMDisposeMemoryBuffer(buffer: Handle);
    fn LLVMGetBufferStart(buffer: Handle) -> *const u8;
    fn LLVMGetBufferSize(buffer: Handle) -> usize;
    fn LLVMParseIRInContext2(
        context: Handle,
        buffer: Handle,
        module: *mut Handle,
        error: *mut Message,
    ) -> c_int;
    fn LLVMDisposeModule(module: Handle);
    fn LLVMSetTarget(module: Handle, triple: *const c_char);
    fn LLVMGetTarget(module: Handle) -> *const c_char;
    fn LLVMGetDataLayoutStr(module: Handle) -> *const c_char;
    fn LLVMVerifyModule(module: Handle, action: c_uint, error: *mut Message) -> c_int;
    fn LLVMGetTargetFromTriple(
        triple: *const c_char,
        target: *mut Handle,
        error: *mut Message,
    ) -> c_int;
    fn LLVMCreateTargetMachine(
        target: Handle,
        triple: *const c_char,
        cpu: *const c_char,
        features: *const c_char,
        level: c_uint,
        reloc: c_uint,
        model: c_uint,
    ) -> Handle;
    fn LLVMDisposeTargetMachine(machine: Handle);
    fn tuzo_llvm_enable_init_array(machine: Handle);
    fn tuzo_llvm_compatible_layout(machine: Handle, module: Handle) -> c_int;
    fn tuzo_llvm_assemble(
        path: *const c_char,
        source: *const u8,
        source_size: usize,
        target: *const c_char,
        pic: c_int,
        output: Handle,
        write_object: ByteSink,
        diagnostics: Handle,
        write_diagnostic: ByteSink,
    ) -> c_int;
    fn LLVMCreateTargetDataLayout(machine: Handle) -> Handle;
    fn LLVMSetModuleDataLayout(module: Handle, layout: Handle);
    fn LLVMDisposeTargetData(layout: Handle);
    fn LLVMCreatePassBuilderOptions() -> Handle;
    fn LLVMDisposePassBuilderOptions(options: Handle);
    fn LLVMRunPasses(
        module: Handle,
        passes: *const c_char,
        machine: Handle,
        options: Handle,
    ) -> Handle;
    fn LLVMGetErrorMessage(error: Handle) -> Message;
    fn LLVMDisposeErrorMessage(message: Message);
    fn LLVMTargetMachineEmitToMemoryBuffer(
        machine: Handle,
        module: Handle,
        file_type: c_uint,
        error: *mut Message,
        buffer: *mut Handle,
    ) -> c_int;
}

const RETURN_STATUS: c_uint = 2; // LLVMReturnStatusAction
const RELOC_STATIC: c_uint = 1;
const RELOC_PIC: c_uint = 2; // LLVMRelocPIC
const CODE_MODEL_DEFAULT: c_uint = 0; // LLVMCodeModelDefault
const ASSEMBLY_FILE: c_uint = 0; // LLVMAssemblyFile (llvm-c/TargetMachine.h)
const OBJECT_FILE: c_uint = 1; // LLVMObjectFile

struct Owned(Handle, unsafe extern "C" fn(Handle));

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) };
    }
}

unsafe fn take_message(message: Message, dispose: unsafe extern "C" fn(Message)) -> String {
    if message.is_null() {
        return String::new();
    }
    let text = CStr::from_ptr(message).to_string_lossy().into_owned();
    dispose(message);
    text
}

pub fn default_target() -> String {
    unsafe { take_message(LLVMGetDefaultTargetTriple(), LLVMDisposeMessage) }
}

fn initialize_aarch64() {
    static INITIALIZE: Once = Once::new();
    INITIALIZE.call_once(|| unsafe {
        LLVMInitializeAArch64TargetInfo();
        LLVMInitializeAArch64Target();
        LLVMInitializeAArch64TargetMC();
        LLVMInitializeAArch64AsmPrinter();
        LLVMInitializeAArch64AsmParser();
    });
}

fn deployment_target((major, minor, patch): (u32, u32, u32)) -> String {
    format!("arm64-apple-macosx{major}.{minor}.{patch}")
}

pub fn assemble(
    path: &str,
    deployment: (u32, u32, u32),
    pic: bool,
) -> Result<(Vec<u8>, String), String> {
    assemble_source(path, None, deployment, pic)
}

pub fn assemble_source(
    path: &str,
    source: Option<&[u8]>,
    deployment: (u32, u32, u32),
    pic: bool,
) -> Result<(Vec<u8>, String), String> {
    unsafe extern "C" fn append(output: Handle, data: *const u8, len: usize) {
        if len != 0 {
            (*output.cast::<Vec<u8>>()).extend_from_slice(slice::from_raw_parts(data, len));
        }
    }
    let path = CString::new(path).map_err(|e| e.to_string())?;
    let (data, len) = source.map_or((ptr::null(), 0), |bytes| (bytes.as_ptr(), bytes.len()));
    let target = CString::new(deployment_target(deployment)).unwrap();
    let mut object = Vec::new();
    let mut diagnostics = Vec::new();
    initialize_aarch64();
    // Both sinks are called synchronously with borrowed buffers.
    let failed = unsafe {
        tuzo_llvm_assemble(
            path.as_ptr(),
            data,
            len,
            target.as_ptr(),
            c_int::from(pic),
            ptr::from_mut(&mut object).cast(),
            append,
            ptr::from_mut(&mut diagnostics).cast(),
            append,
        )
    };
    let diagnostics = String::from_utf8_lossy(&diagnostics).into_owned();
    if failed != 0 {
        Err(diagnostics.trim_end().to_owned())
    } else {
        Ok((object, diagnostics))
    }
}

#[cfg(test)]
mod assembly_tests {
    use std::{fs, process, time::SystemTime};

    #[test]
    fn llvm_mc_assembles_macho_assembly_in_process() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("tuzo-llvm-mc-{}-{nonce}.S", process::id()));
        fs::write(&path, ".globl _tuzo_probe\n_tuzo_probe:\n  ret\n").unwrap();
        let path_arg = path.to_str().unwrap();
        let result = super::assemble(path_arg, (13, 0, 0), true);
        let _ = fs::remove_file(&path);
        let (object, diagnostics) = result.unwrap_or_else(|error| panic!("{error}"));
        assert!(
            object.starts_with(&[0xcf, 0xfa, 0xed, 0xfe]),
            "not a Mach-O object"
        );
        assert!(diagnostics.is_empty(), "{diagnostics}");
    }
}

pub fn emit_object(
    module: &Module,
    target: &str,
    optimization: &str,
    macos_deployment: Option<(u32, u32, u32)>,
    debug_symbols: bool,
) -> Result<Vec<u8>, String> {
    emit_machine_code(
        module,
        target,
        optimization,
        macos_deployment,
        OBJECT_FILE,
        debug_symbols,
    )
}

pub fn emit_assembly(
    module: &Module,
    target: &str,
    optimization: &str,
    macos_deployment: Option<(u32, u32, u32)>,
    debug_symbols: bool,
) -> Result<Vec<u8>, String> {
    emit_machine_code(
        module,
        target,
        optimization,
        macos_deployment,
        ASSEMBLY_FILE,
        debug_symbols,
    )
}

fn emit_machine_code(
    module: &Module,
    target: &str,
    optimization: &str,
    macos_deployment: Option<(u32, u32, u32)>,
    file_type: c_uint,
    debug_symbols: bool,
) -> Result<Vec<u8>, String> {
    let ir = super::emit_llvm_ir_with_debug(
        module,
        Some(target),
        debug_symbols.then_some(optimization != "-O0"),
    )?;
    emit_ir(
        &ir,
        "tuzo.ll",
        target,
        optimization,
        macos_deployment,
        file_type == ASSEMBLY_FILE,
        false,
        None,
    )
}

fn is_macos_arm64(triple: &str) -> bool {
    let platform = triple
        .strip_prefix("arm64-apple-")
        .or_else(|| triple.strip_prefix("aarch64-apple-"));
    platform
        .and_then(|os| {
            os.strip_prefix("darwin")
                .or_else(|| os.strip_prefix("macosx"))
        })
        .is_some_and(|version| {
            version.is_empty()
                || version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
}

pub fn emit_ir(
    ir: &str,
    input: &str,
    target: &str,
    optimization: &str,
    macos_deployment: Option<(u32, u32, u32)>,
    assembly: bool,
    preserve_target: bool,
    requested_target: Option<&str>,
) -> Result<Vec<u8>, String> {
    let bare_elf = target == "aarch64-none-elf" && !preserve_target;
    if !is_macos_arm64(target) && !bare_elf {
        return Err(format!(
            "in-process LLVM requires an arm64 Apple target, got {target}"
        ));
    }
    let (level, passes) = match optimization {
        "-O0" => (0, None),
        "-O" | "-O1" | "-Og" => (1, Some(c"default<O1>")),
        "-O2" => (2, Some(c"default<O2>")),
        "-O3" | "-Ofast" => (3, Some(c"default<O3>")),
        "-Os" => (2, Some(c"default<Os>")),
        "-Oz" => (2, Some(c"default<Oz>")),
        _ => {
            return Err(format!(
                "unsupported LLVM optimization level {optimization}"
            ))
        }
    };
    let input_name = input;
    let input = CString::new(input_name).map_err(|e| e.to_string())?;
    let file_type = if assembly { ASSEMBLY_FILE } else { OBJECT_FILE };
    let machine_target = requested_target
        .map(str::to_owned)
        .unwrap_or_else(|| macos_deployment.map_or_else(|| target.to_owned(), deployment_target));
    initialize_aarch64();
    // Only the target registry is shared. All owned handles below belong to this invocation.
    unsafe {
        let context = Owned(LLVMContextCreate(), LLVMContextDispose);
        let input = Owned(
            LLVMCreateMemoryBufferWithMemoryRangeCopy(ir.as_ptr().cast(), ir.len(), input.as_ptr()),
            LLVMDisposeMemoryBuffer,
        );
        let mut module = ptr::null_mut();
        let mut error = ptr::null_mut();
        if LLVMParseIRInContext2(context.0, input.0, &mut module, &mut error) != 0 {
            return Err(format!(
                "LLVM IR parsing failed: {}",
                take_message(error, LLVMDisposeMessage)
            ));
        }
        let module = Owned(module, LLVMDisposeModule);
        drop(input);
        let declared_target = CStr::from_ptr(LLVMGetTarget(module.0)).to_string_lossy();
        let machine_target = if preserve_target && !declared_target.is_empty() {
            if !is_macos_arm64(&declared_target) {
                return Err(format!(
                    "{input_name}: unsupported LLVM IR target: {declared_target}"
                ));
            }
            if requested_target.is_some_and(|requested| requested != declared_target) {
                return Err(format!(
                    "{input_name}: LLVM IR target {declared_target} conflicts with -target"
                ));
            }
            declared_target.as_ref()
        } else {
            &machine_target
        };
        let triple = CString::new(machine_target).map_err(|e| e.to_string())?;
        LLVMSetTarget(module.0, triple.as_ptr());

        let mut target = ptr::null_mut();
        if LLVMGetTargetFromTriple(triple.as_ptr(), &mut target, &mut error) != 0 {
            return Err(format!(
                "LLVM target lookup failed: {}",
                take_message(error, LLVMDisposeMessage)
            ));
        }
        let machine = LLVMCreateTargetMachine(
            target,
            triple.as_ptr(),
            c"generic".as_ptr(),
            // Clang Driver/ToolChains/Arch/AArch64.cpp:getAArch64TargetFeatures disables FP/NEON for -mgeneral-regs-only.
            if bare_elf { c"+strict-align,-fp-armv8,-neon" } else { c"" }.as_ptr(),
            level,
            if bare_elf { RELOC_STATIC } else { RELOC_PIC },
            CODE_MODEL_DEFAULT,
        );
        if machine.is_null() {
            return Err("LLVM could not create an AArch64 TargetMachine".into());
        }
        let machine = Owned(machine, LLVMDisposeTargetMachine);
        // Match Clang BackendUtil.cpp:initTargetOptions; AsmPrinter::emitXXStructorList reverses the Mach-O list without UseInitArray.
        tuzo_llvm_enable_init_array(machine.0);
        let layout = Owned(LLVMCreateTargetDataLayout(machine.0), LLVMDisposeTargetData);
        if !preserve_target
            || CStr::from_ptr(LLVMGetDataLayoutStr(module.0))
                .to_bytes()
                .is_empty()
        {
            LLVMSetModuleDataLayout(module.0, layout.0);
        } else if tuzo_llvm_compatible_layout(machine.0, module.0) == 0 {
            return Err(format!(
                "{input_name}: LLVM IR data layout is incompatible with {machine_target}"
            ));
        }
        let invalid = LLVMVerifyModule(module.0, RETURN_STATUS, &mut error);
        let message = take_message(error, LLVMDisposeMessage);
        if invalid != 0 {
            return Err(format!("LLVM IR verification failed: {message}"));
        }

        if let Some(passes) = passes {
            let options = Owned(
                LLVMCreatePassBuilderOptions(),
                LLVMDisposePassBuilderOptions,
            );
            let error = LLVMRunPasses(module.0, passes.as_ptr(), machine.0, options.0);
            if !error.is_null() {
                let message = take_message(LLVMGetErrorMessage(error), LLVMDisposeErrorMessage);
                return Err(format!("LLVM optimization failed: {message}"));
            }
        }
        let mut output = ptr::null_mut();
        let mut error = ptr::null_mut();
        if LLVMTargetMachineEmitToMemoryBuffer(
            machine.0,
            module.0,
            file_type,
            &mut error,
            &mut output,
        ) != 0
        {
            return Err(format!(
                "LLVM machine code emission failed: {}",
                take_message(error, LLVMDisposeMessage)
            ));
        }
        let output = Owned(output, LLVMDisposeMemoryBuffer);
        Ok(
            slice::from_raw_parts(LLVMGetBufferStart(output.0), LLVMGetBufferSize(output.0))
                .to_vec(),
        )
    }
}
