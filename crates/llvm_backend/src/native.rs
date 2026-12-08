use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::{ptr, slice, sync::Once};

use tuir::Module;

type Handle = *mut c_void;
type Message = *mut c_char;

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
    let darwin = target
        .strip_prefix("arm64-apple-darwin")
        .or_else(|| target.strip_prefix("aarch64-apple-darwin"));
    if !darwin.is_some_and(|version| {
        version.is_empty()
            || version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    }) {
        return Err(format!(
            "in-process LLVM object emission requires an arm64 Apple Darwin target, got {target}"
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
    let ir =
        super::emit_llvm_ir_with_debug(module, Some(target), debug_symbols.then_some(level != 0))?;
    let machine_target = macos_deployment.map_or_else(
        || target.to_owned(),
        |(major, minor, patch)| format!("arm64-apple-macosx{major}.{minor}.{patch}"),
    );
    let triple = CString::new(machine_target).map_err(|e| e.to_string())?;
    static INITIALIZE: Once = Once::new();
    // Only the target registry is shared. All owned handles below belong to this invocation.
    unsafe {
        INITIALIZE.call_once(|| {
            LLVMInitializeAArch64TargetInfo();
            LLVMInitializeAArch64Target();
            LLVMInitializeAArch64TargetMC();
            LLVMInitializeAArch64AsmPrinter();
            LLVMInitializeAArch64AsmParser();
        });
        let context = Owned(LLVMContextCreate(), LLVMContextDispose);
        let input = Owned(
            LLVMCreateMemoryBufferWithMemoryRangeCopy(
                ir.as_ptr().cast(),
                ir.len(),
                c"tuzo.ll".as_ptr(),
            ),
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
            c"".as_ptr(),
            level,
            RELOC_PIC,
            CODE_MODEL_DEFAULT,
        );
        if machine.is_null() {
            return Err("LLVM could not create an AArch64 TargetMachine".into());
        }
        let machine = Owned(machine, LLVMDisposeTargetMachine);
        let layout = Owned(LLVMCreateTargetDataLayout(machine.0), LLVMDisposeTargetData);
        LLVMSetModuleDataLayout(module.0, layout.0);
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
                "LLVM object emission failed: {}",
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
