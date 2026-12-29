// LLVM, through its C API: takes the text of a module and makes an object file of it. Nothing else calls LLVM.
//
//     llvm.start(is_large)                                  // once for the program
//     let machine = Machine.of(cpu, features)               // one for each thread
//     machine.make_object(text, passes, path)?

use code.target
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn LLVMInitializeX86TargetInfo() -> ()
extern "C" fn LLVMInitializeX86Target() -> ()
extern "C" fn LLVMInitializeX86TargetMC() -> ()
extern "C" fn LLVMInitializeX86AsmPrinter() -> ()
extern "C" fn LLVMParseCommandLineOptions(count: i32, args: **u8, about: *u8) -> ()
extern "C" fn LLVMGetHostCPUName() -> *u8
extern "C" fn LLVMGetHostCPUFeatures() -> *u8
extern "C" fn LLVMDisposeMessage(text: *u8) -> ()
extern "C" fn LLVMGetTargetFromTriple(triple: *u8, target: **u8, error: **u8) -> i32
extern "C" fn LLVMCreateTargetMachine(target: *u8, triple: *u8, cpu: *u8, features: *u8, level: i32, reloc: i32, model: i32) -> *u8
extern "C" fn LLVMContextCreate() -> *u8
extern "C" fn LLVMContextDispose(context: *u8) -> ()
extern "C" fn LLVMCreateMemoryBufferWithMemoryRangeCopy(data: *u8, len: usize, name: *u8) -> *u8
extern "C" fn LLVMParseIRInContext(context: *u8, buffer: *u8, module: **u8, error: **u8) -> i32
extern "C" fn LLVMVerifyModule(module: *u8, action: i32, error: **u8) -> i32
extern "C" fn LLVMDisposeModule(module: *u8) -> ()
extern "C" fn LLVMPrintModuleToString(module: *u8) -> *u8
extern "C" fn LLVMCreatePassBuilderOptions() -> *u8
extern "C" fn LLVMPassBuilderOptionsSetLoopVectorization(options: *u8, on: i32) -> ()
extern "C" fn LLVMPassBuilderOptionsSetSLPVectorization(options: *u8, on: i32) -> ()
extern "C" fn LLVMPassBuilderOptionsSetLoopUnrolling(options: *u8, on: i32) -> ()
extern "C" fn LLVMPassBuilderOptionsSetLoopInterleaving(options: *u8, on: i32) -> ()
extern "C" fn LLVMDisposePassBuilderOptions(options: *u8) -> ()
extern "C" fn LLVMRunPasses(module: *u8, passes: *u8, machine: *u8, options: *u8) -> *u8
extern "C" fn LLVMGetErrorMessage(error: *u8) -> *u8
extern "C" fn LLVMTargetMachineEmitToFile(machine: *u8, module: *u8, path: *u8, kind: i32, error: **u8) -> i32

// `LLVMCodeGenLevelAggressive`, `LLVMRelocPIC`, `LLVMCodeModelDefault`, `LLVMObjectFile` and `LLVMReturnStatusAction`.
comptime let AGGRESSIVE: i32 = 3
comptime let POSITION_INDEPENDENT: i32 = 2
comptime let DEFAULT_MODEL: i32 = 0
comptime let OBJECT_FILE: i32 = 1
comptime let RETURN_STATUS: i32 = 2

// The same limits as in Rust: `set_llvm_tuning_flags`.
comptime let LIMITS: Array[Str, 3] = ["ksc", "-slp-phi-vectorization-budget=8", "-unroll-threshold=350"]
comptime let LIMIT_OF_LARGE: Str = "-unroll-full-max-count=16"

pub fn start(is_large: bool) {
    var texts = List[CString].new()
    for text in LIMITS[..] { texts.push(CString.from_str(text)) }
    if is_large { texts.push(CString.from_str(LIMIT_OF_LARGE)) }
    var args = List[*u8].new()
    for text in texts { args.push(text.as_ptr()) }
    // SAFETY: C strings, which LLVM reads now.
    unsafe {
        LLVMInitializeX86TargetInfo()
        LLVMInitializeX86Target()
        LLVMInitializeX86TargetMC()
        LLVMInitializeX86AsmPrinter()
        LLVMParseCommandLineOptions(args.len().wrapping_to_i32(), args.as_ptr(), Ptr[u8].null())
    }
}

// Takes a text that LLVM made.
fn take(text: *u8) -> String {
    // SAFETY: it ends with a 0, and nobody else has it.
    unsafe {
        let made = cstr_to_string(text)
        if !text.is_null() { LLVMDisposeMessage(text) }
        made
    }
}

// The name of the CPU that this runs on, and what it can do.
pub fn host() -> (String, String) {
    // SAFETY: they need nothing.
    unsafe { (take(LLVMGetHostCPUName()), take(LLVMGetHostCPUFeatures())) }
}

// Where C writes a pointer.
fn empty() -> List[*u8] {
    var made = List[*u8].new()
    unsafe { made.push(Ptr[u8].null()) }
    made
}

pub type Machine {
    machine: *u8,
}

impl Machine {
    pub fn of(cpu: Str, features: Str) -> Result[Machine, String] {
        let triple = CString.from_str(target.TRIPLE)
        let (cpu_text, features_text) = (CString.from_str(cpu), CString.from_str(features))
        let (found, error) = (empty(), empty())
        // SAFETY: the texts and the lists live until the calls are done.
        unsafe {
            if LLVMGetTargetFromTriple(triple.as_ptr(), found.as_ptr(), error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            Ok(Machine(machine: LLVMCreateTargetMachine(found[checked 0], triple.as_ptr(), cpu_text.as_ptr(), features_text.as_ptr(), AGGRESSIVE, POSITION_INDEPENDENT, DEFAULT_MODEL)))
        }
    }

    // Runs the passes on a module and writes its object file. With `shows` it gives the module as it is after the passes. `checks` is for tests:
    // a text with a mistake can end LLVM without a word.
    pub fn make_object(self, text: Str, passes: Str, path: Str, checks: bool, shows: bool) -> Result[String, String] {
        let (name, passes_text, path_text) = (CString.from_str("ks"), CString.from_str(passes), CString.from_str(path))
        let (made, error) = (empty(), empty())
        // SAFETY: all lives until the calls are done. The parser takes the buffer, and the module is in the context.
        unsafe {
            let context = LLVMContextCreate()
            let buffer = LLVMCreateMemoryBufferWithMemoryRangeCopy(text.as_ptr(), text.byte_len(), name.as_ptr())
            if LLVMParseIRInContext(context, buffer, made.as_ptr(), error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            let module = made[checked 0]
            if checks && LLVMVerifyModule(module, RETURN_STATUS, error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            let options = LLVMCreatePassBuilderOptions()
            LLVMPassBuilderOptionsSetLoopVectorization(options, 1)
            LLVMPassBuilderOptionsSetSLPVectorization(options, 1)
            LLVMPassBuilderOptionsSetLoopUnrolling(options, 1)
            LLVMPassBuilderOptionsSetLoopInterleaving(options, 1)
            let wrong = LLVMRunPasses(module, passes_text.as_ptr(), self.machine, options)
            LLVMDisposePassBuilderOptions(options)
            if !wrong.is_null() { return Err(cstr_to_string(LLVMGetErrorMessage(wrong))) }
            // Writing the object changes the module.
            let shown = if shows { take(LLVMPrintModuleToString(module)) } else { String.new() }
            let failed = LLVMTargetMachineEmitToFile(self.machine, module, path_text.as_ptr(), OBJECT_FILE, error.as_ptr())
            LLVMDisposeModule(module)
            LLVMContextDispose(context)
            if failed != 0 { Err(take(error[checked 0])) } else { Ok(shown) }
        }
    }
}
