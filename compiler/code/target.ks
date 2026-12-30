// What depends on the CPU that a program is made for, `Cpu`, and on its system, `Platform`. Nothing else in `code` asks for either.

comptime let APPLE: Str = "apple-m1"

// The other CPUs that `--target-cpu` knows, as LLVM names them, with their features, and whether they are for ARM.
pub comptime let CPUS: Array[(Str, Str, Str, bool), 6] = [
    ("x86-64", "x86-64", "", false), ("x86-64-v2", "x86-64-v2", "", false), ("x86-64-v3", "x86-64-v3", "", false), ("x86-64-v4", "x86-64-v4", "", false),
    // All 64-bit ARM CPUs have this much, with NEON.
    ("armv8-a", "generic", "+neon", true),
    // The first Mac with ARM. This one says the system too, so that another one can make programs for macOS.
    (APPLE, APPLE, "", true),
]

// What a CPU can do that this compiler asks for.
@derive(Copy)
pub type Abilities {
    pub has_avx2: bool,
    pub has_avx512: bool,
    // `Cpu.look_up`.
    pub has_look_up: bool,
}

// Of an x86 CPU of `CPUS`, or of the features that LLVM names.
fn x86_abilities(cpu: Str, features: Str) -> Abilities {
    if cpu != "x86-64" && !cpu.starts_with("x86-64-v") { return Abilities(has_avx2: has(features, "avx2"), has_avx512: has(features, "avx512f"), has_look_up: has(features, "ssse3")) }
    Abilities(has_avx2: cpu == "x86-64-v3" || cpu == "x86-64-v4", has_avx512: cpu == "x86-64-v4", has_look_up: cpu != "x86-64")
}

// What `@multiversion` can name on x86, from the least to the most, as LLVM knows it.
@derive(Copy)
pub type Version {
    pub name: Str,
    pub features: Str,
    pub can: Abilities,
}

pub comptime let VERSIONS: Array[Version, 2] = [
    Version(name: "avx2", features: "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave", can: Abilities(has_avx2: true, has_avx512: false, has_look_up: true)),
    Version(name: "avx512", features: "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave,+avx512f,+avx512bw,+avx512cd,+avx512dq,+avx512vl", can: Abilities(has_avx2: true, has_avx512: true, has_look_up: true)),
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

// What a program needs of its CPU: names of instructions that LLVM has only for one kind of CPU, and how they differ.
@derive(Copy)
pub type Cpu {
    pub is_arm: bool,
    // The estimates of `1 / sqrt(x)` and `1 / x` for four lanes. With 12 bits they are good enough. One of fewer bits needs a step in between,
    // which is `x * step(v * x, x)` for the root and `x * step(v, x)` for the other.
    pub recip_sqrt: Str,
    pub recip_sqrt_step: Str,
    pub recip: Str,
    pub recip_step: Str,
    // A look up of 16 bytes. An index from 128 on gives 0, and one from 16 on counts as its lowest 4 bits, or it gives 0 too.
    pub look_up: Str,
    pub finds_none_from_16: bool,
    // A pause while a loop waits.
    pub pause: Str,
    pub pause_declared: Str,
}

comptime let X86: Cpu = Cpu(
    is_arm: false,
    recip_sqrt: "@llvm.x86.sse.rsqrt.ps", recip_sqrt_step: "", recip: "@llvm.x86.sse.rcp.ps", recip_step: "",
    look_up: "@llvm.x86.ssse3.pshuf.b.128", finds_none_from_16: false,
    pause: "call void @llvm.x86.sse2.pause()", pause_declared: "declare void @llvm.x86.sse2.pause()",
)

// ARM with 64 bits, for every system. The estimates have 8 bits. `isb` waits longer than `yield`, which does nothing on most CPUs; Rust takes it too.
comptime let ARM: Cpu = Cpu(
    is_arm: true,
    recip_sqrt: "@llvm.aarch64.neon.frsqrte.v4f32", recip_sqrt_step: "@llvm.aarch64.neon.frsqrts.v4f32",
    recip: "@llvm.aarch64.neon.frecpe.v4f32", recip_step: "@llvm.aarch64.neon.frecps.v4f32",
    look_up: "@llvm.aarch64.neon.tbl1.v16i8", finds_none_from_16: true,
    pause: "call void @llvm.aarch64.isb(i32 15)", pause_declared: "declare void @llvm.aarch64.isb(i32)",
)

impl Cpu {
    pub fn abilities(self, cpu: Str, features: Str) -> Abilities {
        if self.is_arm { Abilities(has_avx2: false, has_avx512: false, has_look_up: true) } else { x86_abilities(cpu, features) }
    }
}

// With AVX2: a look up of two times 16 bytes, and eight lanes in another order.
pub comptime let LOOK_UP_TWICE: Str = "@llvm.x86.avx2.pshuf.b"
pub comptime let PERMUTE: Str = "@llvm.x86.avx2.permd"

// Whether LLVM has a function only for one kind of CPU.
pub fn is_own(function: Str) -> bool {
    function.starts_with("@llvm.x86") || function.starts_with("@llvm.aarch64")
}

// The bytes of a cache line.
pub comptime let CACHE_LINE: u32 = 64
// The largest vector that a copy of an `enum` uses.
pub comptime let MOST_COPIED: u32 = 64
// A result of more bytes, or of more numbers, goes to memory that the caller has.
pub comptime let MOST_RETURNED: u32 = 16
pub comptime let MOST_RETURNED_NUMBERS: u32 = 4

// The system that a program is made for, with the kind of its CPU. `driver/system.ks` says which one the compiler runs on.
@derive(Copy, Eq)
pub enum SystemKind { Windows, Linux, LinuxArm, MacArm }

impl SystemKind {
    pub fn platform(self) -> Platform {
        match self {
            SystemKind.Windows => WINDOWS,
            SystemKind.Linux => LINUX,
            SystemKind.LinuxArm => LINUX_ARM,
            SystemKind.MacArm => MAC_ARM,
        }
    }

    // The system for one of `CPUS`: this one on that kind of CPU, if programs can be made for it.
    pub fn on(self, cpu: Str, is_arm: bool) -> Option[SystemKind] {
        if cpu == APPLE { return Some(SystemKind.MacArm) }
        match self {
            SystemKind.Windows => if is_arm { None } else { Some(self) },
            SystemKind.MacArm => if is_arm { Some(self) } else { None },
            _ => Some(if is_arm { SystemKind.LinuxArm } else { SystemKind.Linux }),
        }
    }
}

// What depends on it.
@derive(Copy)
pub type Platform {
    pub cpu: Cpu,
    // Which files of std it takes: see `std_files.ks`.
    pub system: Str,
    pub triple: Str,
    pub data_layout: Str,
    // What the runtime calls of the system.
    pub declared: Str,
    // The function that gives `stdout` of C, and its argument. Without an argument it is a variable.
    pub stdout: Str,
    pub stdout_number: Str,
    // Whether C looks for the arguments behind `...` in another place than for others: see `VARIADIC`.
    pub parts_variadic: bool,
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
    cpu: X86,
    system: "windows_x86",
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
    parts_variadic: false,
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

comptime let OF_LINUX: Str = "declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
declare i32 @sched_yield()
declare i64 @write(i32, ptr, i64)
"

comptime let WITH_PTHREADS: Str = "define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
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

"

comptime let LINUX: Platform = Platform(
    cpu: X86,
    system: "linux_x86",
    triple: "x86_64-pc-linux-gnu",
    data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    declared: OF_LINUX,
    stdout: "@stdout",
    stdout_number: "",
    parts_variadic: false,
    gives_way: "@sched_yield",
    first_of_main: "",
    functions: WITH_PTHREADS,
    manifest: "",
)

comptime let LINUX_ARM: Platform = Platform(
    cpu: ARM,
    system: "linux_arm",
    triple: "aarch64-unknown-linux-gnu",
    data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32",
    declared: OF_LINUX,
    stdout: "@stdout",
    stdout_number: "",
    parts_variadic: false,
    gives_way: "@sched_yield",
    first_of_main: "",
    functions: WITH_PTHREADS,
    manifest: "",
)

// With the stack for a new thread that the main one may have, as glibc does it. By itself it would have 512 KiB. `__thread_attr` of std is the same.
comptime let MAC_ARM: Platform = Platform(
    cpu: ARM,
    system: "macos_arm",
    // The oldest version with `os_sync_wait_on_address`.
    triple: "arm64-apple-macosx14.4.0",
    data_layout: "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-n32:64-S128-Fn32",
    declared: "declare i32 @getrlimit(i32, ptr)
declare i32 @pthread_attr_init(ptr)
declare i32 @pthread_attr_setstacksize(ptr, i64)
declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
declare i32 @sched_yield()
declare i64 @write(i32, ptr, i64)
",
    stdout: "@__stdoutp",
    stdout_number: "",
    parts_variadic: true,
    gives_way: "@sched_yield",
    first_of_main: "",
    functions: "define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
entry:
  %tid = alloca i64, align 8
  %limit = alloca [2 x i64], align 8
  %attr = alloca [8 x i64], align 8
  %got = call i32 @getrlimit(i32 3, ptr %limit)
  %soft = load i64, ptr %limit, align 8
  %is.large = icmp ugt i64 %soft, 67108864
  %most = select i1 %is.large, i64 67108864, i64 %soft
  %is.small = icmp ult i64 %most, 1048576
  %least = select i1 %is.small, i64 1048576, i64 %most
  %size = and i64 %least, -65536
  %made = call i32 @pthread_attr_init(ptr %attr)
  %set = call i32 @pthread_attr_setstacksize(ptr %attr, i64 %size)
  %rc = call i32 @pthread_create(ptr %tid, ptr %attr, ptr %0, ptr %1)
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

// The functions of C with `...` that a program may declare with the arguments that it gives them, and how many stand in front of that. Others
// in `check/c_calls.ks` cannot be declared so.
pub comptime let VARIADIC: Array[(Str, u32), 4] = [("fcntl", 2), ("ioctl", 2), ("open", 2), ("openat", 3)]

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

// Prepares LLVM to make code for both kinds of CPU.
extern "C" fn LLVMInitializeX86TargetInfo() -> ()
extern "C" fn LLVMInitializeX86Target() -> ()
extern "C" fn LLVMInitializeX86TargetMC() -> ()
extern "C" fn LLVMInitializeX86AsmPrinter() -> ()
extern "C" fn LLVMInitializeX86AsmParser() -> ()
extern "C" fn LLVMInitializeAArch64TargetInfo() -> ()
extern "C" fn LLVMInitializeAArch64Target() -> ()
extern "C" fn LLVMInitializeAArch64TargetMC() -> ()
extern "C" fn LLVMInitializeAArch64AsmPrinter() -> ()
extern "C" fn LLVMInitializeAArch64AsmParser() -> ()

pub fn start() {
    // SAFETY: they need nothing.
    unsafe {
        LLVMInitializeX86TargetInfo()
        LLVMInitializeX86Target()
        LLVMInitializeX86TargetMC()
        LLVMInitializeX86AsmPrinter()
        LLVMInitializeX86AsmParser()
        LLVMInitializeAArch64TargetInfo()
        LLVMInitializeAArch64Target()
        LLVMInitializeAArch64TargetMC()
        LLVMInitializeAArch64AsmPrinter()
        LLVMInitializeAArch64AsmParser()
    }
}
