// What depends on the system and the CPU that a program is made for. Nothing else in `code` asks for it. Now this is Windows on x86-64.

pub comptime let TRIPLE: Str = "x86_64-w64-windows-gnu"
pub comptime let DATA_LAYOUT: Str = "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"

// The other CPUs that `--target-cpu` knows.
pub comptime let CPUS: Array[Str, 4] = ["x86-64", "x86-64-v2", "x86-64-v3", "x86-64-v4"]

// What a CPU can do that this compiler asks for.
@derive(Copy)
pub type Abilities {
    pub has_avx2: bool,
    // `pshufb`.
    pub has_ssse3: bool,
}

// Of one of `CPUS`, or of the features that LLVM names.
pub fn abilities(cpu: Str, features: Str) -> Abilities {
    if !CPUS[..].iter().any(fn(name) => name == cpu) { return Abilities(has_avx2: has(features, "avx2"), has_ssse3: has(features, "ssse3")) }
    Abilities(has_avx2: cpu == "x86-64-v3" || cpu == "x86-64-v4", has_ssse3: cpu != "x86-64")
}

// Instructions that LLVM has only for this CPU. All begin with `OWN`: the estimates of `1 / sqrt(x)` and `1 / x` with 12 bits for four
// lanes, a look up of 16 or 2 times 16 bytes, eight lanes in another order, and a pause while a loop waits.
pub comptime let OWN: Str = "@llvm.x86"
pub comptime let RECIP_SQRT: Str = "@llvm.x86.sse.rsqrt.ps"
pub comptime let RECIP: Str = "@llvm.x86.sse.rcp.ps"
pub comptime let LOOK_UP: Str = "@llvm.x86.ssse3.pshuf.b.128"
pub comptime let LOOK_UP_TWICE: Str = "@llvm.x86.avx2.pshuf.b"
pub comptime let PERMUTE: Str = "@llvm.x86.avx2.permd"
pub comptime let PAUSE: Str = "@llvm.x86.sse2.pause"

// The bytes of a cache line.
pub comptime let CACHE_LINE: u32 = 64
// The largest vector that a copy of an `enum` uses.
pub comptime let MOST_COPIED: u32 = 64
// A result of more bytes, or of more numbers, goes to memory that the caller has.
pub comptime let MOST_RETURNED: u32 = 16
pub comptime let MOST_RETURNED_NUMBERS: u32 = 4

// Which files of std it takes.
pub comptime let IS_WINDOWS: bool = true

// What the runtime calls of the system.
pub comptime let DECLARED: Str = "declare i32 @CloseHandle(ptr)
declare i32 @SwitchToThread()
declare i32 @WaitForSingleObject(ptr, i32)
declare i32 @_setmode(i32, i32)
declare i32 @_write(i32, ptr, i32)
declare ptr @CreateThread(ptr, i64, ptr, ptr, i32, ptr)
declare ptr @__acrt_iob_func(i32)
declare void @llvm.x86.sse2.pause()
"

// The function that gives `stdout` of C and its argument, and the one that lets another thread run.
pub comptime let STDOUT: Str = "@__acrt_iob_func"
pub comptime let STDOUT_NUMBER: Str = "i32 1"
pub comptime let YIELD: Str = "@SwitchToThread"

// The first lines of `main`: what it reads and prints stays as it is, without another end for each line.
pub comptime let FIRST_OF_MAIN: Str = "  %2 = call i32 @_setmode(i32 0, i32 32768)
  %3 = call i32 @_setmode(i32 1, i32 32768)
"

// Threads, and how a text comes to the errors without the buffers of C.
pub comptime let FUNCTIONS: Str = "define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
entry:
  %th = call ptr @CreateThread(ptr null, i64 0, ptr %0, ptr %1, i32 0, ptr null)
  %th.null = icmp eq ptr %th, null
  br i1 %th.null, label %fail, label %ok

fail:
  call void @__ks_stop(ptr @stop.thread, ptr @stop.runtime, i64 0, i64 0, i64 0)
  call void @llvm.trap()
  unreachable

ok:
  %th.i = ptrtoint ptr %th to i64
  ret i64 %th.i
}

define private void @__ks_thread_join(i64 %0) #0 {
entry:
  %th.p = inttoptr i64 %0 to ptr
  %1 = call i32 @WaitForSingleObject(ptr %th.p, i32 -1)
  %2 = call i32 @CloseHandle(ptr %th.p)
  ret void
}

define private void @__ks_write_error(ptr %0, i64 %1) #0 {
entry:
  %count = trunc i64 %1 to i32
  %2 = call i32 @_write(i32 2, ptr %0, i32 %count)
  ret void
}

"

// What the program says to the system: its texts for the system are UTF-8, whatever Windows has set. Without it a path or an argument that is not
// ASCII is another one for `fopen`, `getenv` and `main`. It is a table of resources with one entry, a manifest, in the format of PE files. The
// linker puts it next to those of other objects.
pub comptime let MANIFEST: Str = "module asm \".section .rsrc,\\22dr\\22\"
module asm \".p2align 3\"
module asm \".long 0, 0, 0, 0x10000, 24, 0x80000018\"
module asm \".long 0, 0, 0, 0x10000, 1, 0x80000030\"
module asm \".long 0, 0, 0, 0x10000, 1033, 72\"
module asm \".rva .Lks_manifest\"
module asm \".long .Lks_manifest_end - .Lks_manifest, 0, 0\"
module asm \".Lks_manifest:\"
module asm \".ascii \\22<assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'><application xmlns='urn:schemas-microsoft-com:asm.v3'><windowsSettings><activeCodePage xmlns='http://schemas.microsoft.com/SMI/2019/WindowsSettings'>UTF-8</activeCodePage></windowsSettings></application></assembly>\\22\"
module asm \".Lks_manifest_end:\"
module asm \".p2align 3\"
"

fn has(features: Str, name: Str) -> bool {
    var from = 0usize
    let all = features.as_bytes()
    let wanted = name.as_bytes()
    for i in 0..all.len() + 1 {
        if i < all.len() && all[checked i] != ','.to_u32().wrapping_to_u8() { continue }
        if i - from == wanted.len() + 1 && all[checked from] == '+'.to_u32().wrapping_to_u8() && all[checked from + 1..i] == wanted { return true }
        from = i + 1
    }
    false
}

// Reads what LLVM can say of this CPU, and prepares it to make code.
extern "C" fn LLVMInitializeX86TargetInfo() -> ()
extern "C" fn LLVMInitializeX86Target() -> ()
extern "C" fn LLVMInitializeX86TargetMC() -> ()
extern "C" fn LLVMInitializeX86AsmPrinter() -> ()
extern "C" fn LLVMInitializeX86AsmParser() -> ()

pub fn start() {
    // SAFETY: they need nothing.
    unsafe {
        LLVMInitializeX86TargetInfo()
        LLVMInitializeX86Target()
        LLVMInitializeX86TargetMC()
        LLVMInitializeX86AsmPrinter()
        LLVMInitializeX86AsmParser()
    }
}
