// What depends on the CPU that a program is made for, which is x86-64 now, and `Platform` for what depends on the system. Nothing else in `code`
// asks for either.

// The other CPUs that `--target-cpu` knows.
pub comptime let CPUS: Array[Str, 4] = ["x86-64", "x86-64-v2", "x86-64-v3", "x86-64-v4"]

// What a CPU can do that this compiler asks for.
@derive(Copy)
pub type Abilities {
    pub has_avx2: bool,
    pub has_avx512: bool,
    // `pshufb`.
    pub has_ssse3: bool,
}

// Of one of `CPUS`, or of the features that LLVM names.
pub fn abilities(cpu: Str, features: Str) -> Abilities {
    if !CPUS[..].iter().any(fn(name) => name == cpu) { return Abilities(has_avx2: has(features, "avx2"), has_avx512: has(features, "avx512f"), has_ssse3: has(features, "ssse3")) }
    Abilities(has_avx2: cpu == "x86-64-v3" || cpu == "x86-64-v4", has_avx512: cpu == "x86-64-v4", has_ssse3: cpu != "x86-64")
}

// What `@multiversion` can name, from the least to the most, as LLVM knows it.
@derive(Copy)
pub type Version {
    pub name: Str,
    pub features: Str,
    pub can: Abilities,
}

pub comptime let VERSIONS: Array[Version, 2] = [
    Version(name: "avx2", features: "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave", can: Abilities(has_avx2: true, has_avx512: false, has_ssse3: true)),
    Version(name: "avx512", features: "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave,+avx512f,+avx512bw,+avx512cd,+avx512dq,+avx512vl", can: Abilities(has_avx2: true, has_avx512: true, has_ssse3: true)),
]

// Asks the CPU, and the system whether it keeps the large registers, once: how many of `VERSIONS` it can run.
pub comptime let LEVEL: Str = "@__ks_cpu_level"
pub comptime let ASK_CPU: Str = "@__ks_cpu_level_cache = private global i32 -1, align 4

define private i32 @__ks_cpu_level() cold noinline nounwind #0 {
entry:
  %kept = load atomic i32, ptr @__ks_cpu_level_cache monotonic, align 4
  %is.kept = icmp sge i32 %kept, 0
  br i1 %is.kept, label %done, label %ask

done:
  ret i32 %kept

ask:
  %l0 = call { i32, i32, i32, i32 } asm \"cpuid\", \"={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}\"(i32 0, i32 0)
  %most = extractvalue { i32, i32, i32, i32 } %l0, 0
  %has.7 = icmp uge i32 %most, 7
  %l1 = call { i32, i32, i32, i32 } asm \"cpuid\", \"={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}\"(i32 1, i32 0)
  %l1.ecx = extractvalue { i32, i32, i32, i32 } %l1, 2
  %l1.these = and i32 %l1.ecx, 953683968
  %l1.all = icmp eq i32 %l1.these, 953683968
  %goes.on = and i1 %has.7, %l1.all
  br i1 %goes.on, label %system, label %store

system:
  %saved = call i32 asm \"xgetbv\", \"={eax},{ecx},~{edx},~{dirflag},~{fpsr},~{flags}\"(i32 0)
  %ymm = and i32 %saved, 6
  %saves.ymm = icmp eq i32 %ymm, 6
  %zmm = and i32 %saved, 230
  %saves.zmm = icmp eq i32 %zmm, 230
  br i1 %saves.ymm, label %more, label %store

more:
  %e0 = call { i32, i32, i32, i32 } asm \"cpuid\", \"={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}\"(i32 -2147483648, i32 0)
  %most.e = extractvalue { i32, i32, i32, i32 } %e0, 0
  %has.e1 = icmp uge i32 %most.e, -2147483647
  %e1 = call { i32, i32, i32, i32 } asm \"cpuid\", \"={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}\"(i32 -2147483647, i32 0)
  %e1.ecx = extractvalue { i32, i32, i32, i32 } %e1, 2
  %lzcnt = and i32 %e1.ecx, 32
  %has.lzcnt = icmp ne i32 %lzcnt, 0
  %has.more = and i1 %has.e1, %has.lzcnt
  br i1 %has.more, label %last, label %store

last:
  %l7 = call { i32, i32, i32, i32 } asm \"cpuid\", \"={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}\"(i32 7, i32 0)
  %l7.ebx = extractvalue { i32, i32, i32, i32 } %l7, 1
  %v3 = and i32 %l7.ebx, 296
  %has.v3 = icmp eq i32 %v3, 296
  %v4 = and i32 %l7.ebx, -805109464
  %has.v4 = icmp eq i32 %v4, -805109464
  %is.v4 = and i1 %has.v4, %saves.zmm
  %one = zext i1 %has.v3 to i32
  %best = select i1 %is.v4, i32 2, i32 %one
  br label %store

store:
  %level = phi i32 [ 0, %ask ], [ 0, %system ], [ 0, %more ], [ %best, %last ]
  store atomic i32 %level, ptr @__ks_cpu_level_cache monotonic, align 4
  ret i32 %level
}

"

// Instructions that LLVM has only for this CPU. All begin with `OWN`: the estimates of `1 / sqrt(x)` and `1 / x` with 12 bits for four
// lanes, a look up of 16 or 2 times 16 bytes, eight lanes in another order, and a pause while a loop waits.
pub comptime let OWN: Str = "@llvm.x86"
pub comptime let RECIP_SQRT: Str = "@llvm.x86.sse.rsqrt.ps"
pub comptime let RECIP: Str = "@llvm.x86.sse.rcp.ps"
pub comptime let LOOK_UP: Str = "@llvm.x86.ssse3.pshuf.b.128"
pub comptime let LOOK_UP_TWICE: Str = "@llvm.x86.avx2.pshuf.b"
pub comptime let PERMUTE: Str = "@llvm.x86.avx2.permd"
pub comptime let PAUSE: Str = "@llvm.x86.sse2.pause"
pub comptime let PAUSE_DECLARED: Str = "declare void @llvm.x86.sse2.pause()"

// The bytes of a cache line.
pub comptime let CACHE_LINE: u32 = 64
// The largest vector that a copy of an `enum` uses.
pub comptime let MOST_COPIED: u32 = 64
// A result of more bytes, or of more numbers, goes to memory that the caller has.
pub comptime let MOST_RETURNED: u32 = 16
pub comptime let MOST_RETURNED_NUMBERS: u32 = 4

// The system that a program is made for. `driver/system.ks` says which one that is.
@derive(Copy, Eq)
pub enum SystemKind { Windows, Linux }

impl SystemKind {
    pub fn platform(self) -> Platform {
        match self {
            SystemKind.Windows => WINDOWS,
            SystemKind.Linux => LINUX,
        }
    }
}

// What depends on it.
@derive(Copy)
pub type Platform {
    // Which files of std it takes: see `std_files.ks`.
    pub system: Str,
    pub triple: Str,
    pub data_layout: Str,
    // What the runtime calls of the system.
    pub declared: Str,
    // The function that gives `stdout` of C, and its argument. Without an argument it is a variable.
    pub stdout: Str,
    pub stdout_number: Str,
    // The function that lets another thread run.
    pub gives_way: Str,
    // The first lines of `main`.
    pub first_of_main: Str,
    // Threads, and how a text comes to the errors without the buffers of C.
    pub functions: Str,
    // What stands beside the code in the module with `main`.
    pub manifest: Str,
}

comptime let WINDOWS: Platform = Platform(
    system: "windows",
    triple: "x86_64-w64-windows-gnu",
    data_layout: "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    declared: "declare i32 @CloseHandle(ptr)
declare i32 @SwitchToThread()
declare i32 @WaitForSingleObject(ptr, i32)
declare i32 @_setmode(i32, i32)
declare i32 @_write(i32, ptr, i32)
declare ptr @CreateThread(ptr, i64, ptr, ptr, i32, ptr)
declare ptr @__acrt_iob_func(i32)
",
    stdout: "@__acrt_iob_func",
    stdout_number: "i32 1",
    gives_way: "@SwitchToThread",
    // What it reads and prints stays as it is, without another end for each line.
    first_of_main: "  %2 = call i32 @_setmode(i32 0, i32 32768)
  %3 = call i32 @_setmode(i32 1, i32 32768)
",
    functions: "define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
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

",
    // What the program says to the system: its texts for the system are UTF-8, whatever Windows has set. Without it a path or an argument that is not
    // ASCII is another one for `fopen`, `getenv` and `main`. It is a table of resources with one entry, a manifest, in the format of PE files. The
    // linker puts it next to those of other objects.
    manifest: "module asm \".section .rsrc,\\22dr\\22\"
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
",
)

comptime let LINUX: Platform = Platform(
    system: "linux",
    triple: "x86_64-pc-linux-gnu",
    data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    declared: "declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
declare i32 @sched_yield()
declare i64 @write(i32, ptr, i64)
",
    stdout: "@stdout",
    stdout_number: "",
    gives_way: "@sched_yield",
    first_of_main: "",
    functions: "define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
entry:
  %tid = alloca i64, align 8
  %rc = call i32 @pthread_create(ptr %tid, ptr null, ptr %0, ptr %1)
  %bad = icmp ne i32 %rc, 0
  br i1 %bad, label %fail, label %ok

fail:
  call void @__ks_stop(ptr @stop.thread, ptr @stop.runtime, i64 0, i64 0, i64 0)
  call void @llvm.trap()
  unreachable

ok:
  %tid.v = load i64, ptr %tid, align 8
  ret i64 %tid.v
}

define private void @__ks_thread_join(i64 %0) #0 {
entry:
  %1 = call i32 @pthread_join(i64 %0, ptr null)
  ret void
}

define private void @__ks_write_error(ptr %0, i64 %1) #0 {
entry:
  %2 = call i64 @write(i32 2, ptr %0, i64 %1)
  ret void
}

",
    manifest: "",
)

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
