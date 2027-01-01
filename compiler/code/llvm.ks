// LLVM, through its C API: takes the text of a module and makes an object file of it. Nothing else calls LLVM.
//
//     llvm.start(is_large)                                  // once for the program
//     let machine = Machine.of(cpu, features)               // one for each thread
//     machine.make_object(text, passes, path)?

use code.remarks.Module
use code.remarks.Remarks
use code.target
use std.ffi.CString
use std.ffi.cstr_to_string
use std.time.Duration

extern "C" fn LLVMParseCommandLineOptions(count: i32, args: **u8, about: *u8) -> ()
extern "C" fn LLVMGetHostCPUName() -> *u8
extern "C" fn LLVMGetHostCPUFeatures() -> *u8
extern "C" fn LLVMGetDefaultTargetTriple() -> *u8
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
// `pgo.cpp` and `base_cases.cpp`: the passes of LLVM, `ks-base-cases` and `ks-wide-masks`, which C cannot add to them.
extern "C" fn ks_run_passes(module: *u8, passes: *u8, machine: *u8, profile: *u8, trains: bool, stale: *u32) -> *u8
// `compiler/driver/lld.cpp` and `compiler/driver/clang_cc.cpp`.
extern "C" fn ks_link(args: **u8, count: usize) -> i32
extern "C" fn ks_symbolize(args: **u8, count: usize) -> i32
extern "C" fn ks_clang_cc(args: **u8, count: usize) -> i32
extern "C" fn ks_clang_inspect(args: **u8, count: usize) -> i32
extern "C" fn LLVMLinkModules2(dest: *u8, src: *u8) -> i32
extern "C" fn ks_merge_profiles(files: **u8, count: usize, out: *u8, bad: **u8) -> *u8
extern "C" fn LLVMContextSetDiagnosticHandler(context: *u8, handler: extern "C" fn(*u8, *u8) -> (), to: *u8) -> ()
extern "C" fn LLVMGetDiagInfoDescription(info: *u8) -> *u8
extern "C" fn LLVMGetDiagInfoSeverity(info: *u8) -> i32
extern "C" fn LLVMGetVersion(major: *u32, minor: *u32, patch: *u32) -> ()
extern "C" fn LLVMTargetMachineEmitToFile(machine: *u8, module: *u8, path: *u8, kind: i32, error: **u8) -> i32

// `LLVMCodeGenLevelAggressive`, `LLVMRelocPIC`, `LLVMCodeModelDefault`, `LLVMObjectFile` and `LLVMReturnStatusAction`.
comptime let AGGRESSIVE: i32 = 3
comptime let POSITION_INDEPENDENT: i32 = 2
comptime let DEFAULT_MODEL: i32 = 0
comptime let OBJECT_FILE: i32 = 1
comptime let RETURN_STATUS: i32 = 2
// `LLVMDSRemark`.
comptime let REMARK: i32 = 2

// The same limits as in Rust: `set_llvm_tuning_flags`.
comptime let LIMITS: Array[Str, 3] = ["ksc", "-slp-phi-vectorization-budget=8", "-unroll-threshold=350"]
comptime let LIMIT_OF_LARGE: Str = "-unroll-full-max-count=16"

// Which passes say why they did nothing.
comptime let REMARKS: Array[Str, 2] = ["-pass-remarks-missed=loop-vectorize|slp-vectorizer|inline|licm|gvn|loop-load-elim|loop-unroll|loop-interchange", "-pass-remarks-analysis=loop-vectorize|slp-vectorizer|inline|licm|gvn|loop-load-elim|loop-unroll|loop-interchange"]

pub fn start(is_large: bool, wants_remarks: bool) {
    var texts = List[CString].new()
    for text in LIMITS[..] { texts.push(CString.from_str(text)) }
    if is_large { texts.push(CString.from_str(LIMIT_OF_LARGE)) }
    if wants_remarks { for text in REMARKS[..] { texts.push(CString.from_str(text)) } }
    var args = List[*u8].with_capacity(texts.len())
    for text in texts { args.push(text.as_ptr()) }
    target.start()
    // SAFETY: C strings, which LLVM reads now.
    unsafe {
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

// LLVM calls it for all that it has to say. Keeps the remarks in the `String` at `to`, a line for each.
fn keep(info: *u8, to: *u8) {
    // SAFETY: `make_object` gives LLVM the address of a `String` that lives until the passes are done, and LLVM calls this in the same thread.
    unsafe {
        if LLVMGetDiagInfoSeverity(info) != REMARK { return }
        let text = take(LLVMGetDiagInfoDescription(info)).replaced("\n", " ")
        let kept = to.cast[String]()
        // It is out of its place while it grows.
        var all = kept.read()
        all.write_format(f"{text}\n")
        kept.write(move all)
    }
}

// The name of the CPU that this runs on, and what it can do.
pub fn host() -> (String, String) {
    // SAFETY: they need nothing.
    unsafe { (take(LLVMGetHostCPUName()), take(LLVMGetHostCPUFeatures())) }
}

// Whether this is an ARM CPU: LLVM knows what it was built for.
pub fn is_on_arm() -> bool {
    // SAFETY: it needs nothing.
    let triple = unsafe { take(LLVMGetDefaultTargetTriple()) }
    triple.starts_with("aarch64") || triple.starts_with("arm64")
}

pub fn version() -> String {
    let (a, b, c) = (List[u32].filled(1, 0), List[u32].filled(1, 0), List[u32].filled(1, 0))
    // SAFETY: each has room for one number.
    unsafe { LLVMGetVersion(a.as_ptr(), b.as_ptr(), c.as_ptr()) }
    f"{a[checked 0]}.{b[checked 0]}.{c[checked 0]}".to_string()
}

// Where C writes a pointer.
fn empty() -> List[*u8] {
    var made = List[*u8].new()
    unsafe { made.push(Ptr[u8].null()) }
    made
}

// Runs the linker inside of `ksc` with the arguments behind the name of the program, and gives its exit code.
pub fn link(args: List[String]) -> i32 {
    var texts = List[CString].with_capacity(args.len())
    for arg in args { texts.push(CString.from_str(arg.as_str())) }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: all texts live until the call is done, and `args` has the command `ld` as its second.
    unsafe { ks_link(all.as_ptr().offset(1), all.len() - 1) }
}

pub fn symbolize(args: List[String]) -> i32 {
    var texts = List[CString].with_capacity(args.len())
    for arg in args { texts.push(CString.from_str(arg.as_str())) }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: all texts live until the call is done, and `args` has `symbolize` as its second.
    unsafe { ks_symbolize(all.as_ptr().offset(1), all.len() - 1) }
}

// Runs the embedded Clang C compiler (codegen only) with `args[1..]`.
pub fn clang_cc(args: List[String]) -> i32 {
    var texts = List[CString].with_capacity(args.len())
    for arg in args { texts.push(CString.from_str(arg.as_str())) }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: all texts live until the call is done, and `args` has `cc` as its second.
    unsafe { ks_clang_cc(all.as_ptr().offset(1), all.len() - 1) }
}

// Runs the embedded Clang AST/macro inspector with `args[1..]`.
pub fn clang_inspect(args: List[String]) -> i32 {
    var texts = List[CString].with_capacity(args.len())
    for arg in args { texts.push(CString.from_str(arg.as_str())) }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: all texts live until the call is done, and `args` has `cc-inspect` as its second.
    unsafe { ks_clang_inspect(all.as_ptr().offset(1), all.len() - 1) }
}

// Merges what several runs counted into the file `to`. Gives what went wrong, or nothing, and which files it could not read.
pub fn merge_profiles(files: List[String], to: Str) -> (String, String) {
    var texts = List[CString].with_capacity(files.len())
    for file in files { texts.push(CString.from_str(file.as_str())) }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    let (out, bad) = (CString.from_str(to), empty())
    // SAFETY: all texts live until the call is done.
    unsafe {
        let wrong = take(ks_merge_profiles(all.as_ptr(), all.len(), out.as_ptr(), bad.as_ptr()))
        (wrong, take(bad[checked 0]))
    }
}

// What to make of a module.
pub type Job {
    pub passes: Str,
    // The file with the counts, or nothing. If the program counts, the one that it will write.
    pub profile: String,
    pub trains: bool,
    // Gives the module as it is after the passes.
    pub shows: bool,
    // For `--why-slow`: the files of the program, without their folders. Or nothing.
    pub looks_at: List[String],
    // Small C `.ll` files to link into this module before optimization passes for inlining.
    pub extra_ir: List[String],
}

pub type Object {
    pub text: String,
    // How many functions are not the same as in the profile.
    pub stale: usize,
    // How long LLVM read the text, and its passes took. The rest is the object file.
    pub reading: Duration,
    pub passes: Duration,
    pub remarks: Option[Remarks],
}

pub type Machine {
    machine: *u8,
}

impl Machine {
    pub fn of(target_triple: Str, cpu: Str, features: Str) -> Result[Machine, String] {
        let triple = CString.from_str(target_triple)
        let (cpu_text, features_text) = (CString.from_str(cpu), CString.from_str(features))
        let (found, error) = (empty(), empty())
        // SAFETY: the texts and the lists live until the calls are done.
        unsafe {
            if LLVMGetTargetFromTriple(triple.as_ptr(), found.as_ptr(), error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            Ok(Machine(machine: LLVMCreateTargetMachine(found[checked 0], triple.as_ptr(), cpu_text.as_ptr(), features_text.as_ptr(), AGGRESSIVE, POSITION_INDEPENDENT, DEFAULT_MODEL)))
        }
    }

    // Runs the passes on a module and writes its object file. LLVM checks the text first: one with a mistake
    // can end it without a word.
    pub fn make_object(self, io: BlockingIo, text: Str, job: Job, path: Str) -> Result[Object, String] {
        let (name, passes_text, path_text) = (CString.from_str("ks"), CString.from_str(job.passes), CString.from_str(path))
        let (profile, stale) = (CString.from_str(job.profile.as_str()), List[u32].filled(1, 0))
        let (made, error) = (empty(), empty())
        // SAFETY: all lives until the calls are done. The parser takes the buffer, and the module is in the context.
        unsafe {
            let start = io.now()
            let context = LLVMContextCreate()
            let buffer = LLVMCreateMemoryBufferWithMemoryRangeCopy(text.as_ptr(), text.byte_len(), name.as_ptr())
            if LLVMParseIRInContext(context, buffer, made.as_ptr(), error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            let module = made[checked 0]
            for extra in job.extra_ir {
                match io.read_file_bytes(extra.as_str()) {
                    Ok(bytes) => {
                        let ename = CString.from_str(extra.as_str())
                        let ebuf = LLVMCreateMemoryBufferWithMemoryRangeCopy(bytes.as_ptr(), bytes.len(), ename.as_ptr())
                        let emade = empty()
                        if LLVMParseIRInContext(context, ebuf, emade.as_ptr(), error.as_ptr()) != 0 {
                            LLVMDisposeModule(module)
                            LLVMContextDispose(context)
                            return Err(take(error[checked 0]))
                        }
                        if LLVMLinkModules2(module, emade[checked 0]) != 0 {
                            LLVMDisposeModule(module)
                            LLVMContextDispose(context)
                            return Err(f"failed to link C IR `{extra}` into module".to_string())
                        }
                    }
                    Err(_) => {
                        LLVMDisposeModule(module)
                        LLVMContextDispose(context)
                        return Err(f"cannot read C IR `{extra}`".to_string())
                    }
                }
            }
            if LLVMVerifyModule(module, RETURN_STATUS, error.as_ptr()) != 0 { return Err(take(error[checked 0])) }
            let looks = !job.looks_at.is_empty()
            let first = if looks { Some(Module.of(module, job.looks_at)) } else { None }
            var said = String.new()
            if looks { LLVMContextSetDiagnosticHandler(context, keep, ptr_of(&said).cast[u8]()) }
            let read = io.now()
            let from = if job.profile.is_empty() { Ptr[u8].null() } else { profile.as_ptr() }
            let wrong = ks_run_passes(module, passes_text.as_ptr(), self.machine, from, job.trains, stale.as_ptr())
            if !wrong.is_null() { return Err(take(wrong)) }
            let done = io.now()
            let remarks = match first {
                Some(before) => Some(Remarks(before: before, after: Module.of(module, job.looks_at), said: said.clone())),
                None => None,
            }
            // Writing the object changes the module.
            let shown = if job.shows { take(LLVMPrintModuleToString(module)) } else { String.new() }
            let failed = LLVMTargetMachineEmitToFile(self.machine, module, path_text.as_ptr(), OBJECT_FILE, error.as_ptr())
            LLVMDisposeModule(module)
            LLVMContextDispose(context)
            if failed != 0 { Err(take(error[checked 0])) } else { Ok(Object(text: shown, stale: stale[checked 0].to_usize(), reading: read.since(start), passes: done.since(read), remarks: remarks)) }
        }
    }
}
