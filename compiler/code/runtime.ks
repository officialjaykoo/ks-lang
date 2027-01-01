// What each program has beside its own code and std: threads, the line of a stop, and `main` for C. It is IR as text, and only what is
// called stays in the program.

use code.target.Platform

// What it calls of C. `Platform` has what it calls of the system.
pub comptime let DECLARED: Str = "declare i32 @fflush(ptr)
declare i32 @printf(ptr, ...)
declare i32 @snprintf(ptr, i64, ptr, ...)
declare i64 @clock()
declare i64 @strlen(ptr)
declare i64 @time(ptr)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
declare void @llvm.trap()
"

comptime let FUNCTIONS: Str = "@stop.text = private unnamed_addr constant [17 x i8] c\"%s: stopped: %s\\0A\\00\", align 1
@stop.runtime = private unnamed_addr constant [12 x i8] c\"the runtime\\00\", align 1
@stop.thread = private unnamed_addr constant [22 x i8] c\"cannot start a thread\\00\", align 1

define private void @__ks_flush_before_trap() cold noinline nounwind memory(inaccessiblemem: readwrite) #0 {
entry:
  %0 = call i32 @fflush(ptr null)
  ret void
}

define private void @__ks_stop(ptr %0, ptr %1, i64 %2, i64 %3, i64 %4) cold noinline nounwind memory(inaccessiblemem: readwrite) #0 {
entry:
  %reason = alloca [512 x i8], align 1
  %line = alloca [1024 x i8], align 1
  %5 = call i32 (ptr, i64, ptr, ...) @snprintf(ptr %reason, i64 512, ptr %0, i64 %2, i64 %3, i64 %4)
  call void @__ks_flush_before_trap()
  %6 = call i32 (ptr, i64, ptr, ...) @snprintf(ptr %line, i64 1024, ptr @stop.text, ptr %1, ptr %reason)
  %len = call i64 @strlen(ptr %line)
  call void @__ks_write_error(ptr %line, i64 %len)
  ret void
}

"

// Its functions, also for a program that names the test in which it stops (and prints call paths with `-g`/`-g1`).
pub fn functions(platform: Platform, tests: bool, has_trace: bool) -> String {
    var made = f"{FUNCTIONS}{platform.functions}".to_string()
    if tests {
        made = made.replaced("i64 %4) cold noinline nounwind memory(inaccessiblemem: readwrite) #0", "i64 %4) cold noinline nounwind #0")
        made = made.replaced("ptr %0, i64 %2, i64 %3, i64 %4)\n", STOP_OF_TEST)
        made.push_str("@line.end = private unnamed_addr constant [2 x i8] c\"\\0A\\00\", align 1\n")
        made.push_str("@stop.test = private unnamed_addr constant [30 x i8] c\"test %s ... FAILED at %s: %s\\0A\\00\", align 1\n")
    }
    if has_trace {
        made = made.replaced("i64 %4) cold noinline nounwind memory(inaccessiblemem: readwrite) #0", "i64 %4) cold noinline nounwind #0")
        made = made.replaced("  call void @__ks_write_error(ptr %line, i64 %len)\n", "  call void @__ks_write_error(ptr %line, i64 %len)\n  call void @__ks_print_trace()\n")
        made.push_str("declare void @__ks_trace_init()\ndeclare void @__ks_print_trace()\n")
    }
    made
}

// Behind the text of the reason. What `@reference` compares runs outside of a test.
comptime let STOP_OF_TEST: Str = "ptr %0, i64 %2, i64 %3, i64 %4)
  %name = load ptr, ptr @__ks_test_name, align 8
  %no.test = icmp eq ptr %name, null
  br i1 %no.test, label %said, label %say

say:
  %printed = call i32 (ptr, ...) @printf(ptr @stop.test, ptr %name, ptr %1, ptr %reason)
  br label %said

said:
"

// The arguments of the program, the start of all hashes, the running test and the counts. Another module than that with the start only
// declares them.
pub fn state(how: Str, counts: bool, tests: bool) -> String {
    var made = String.new()
    for (name, body, start) in [("argc", "i32", "0"), ("argv", "ptr", "null"), ("hash_seed", "i64", "3257665815644502181"), ("test_name", "ptr", "null"), ("alloc_calls", "i64", "0"), ("dealloc_calls", "i64", "0")][..] {
        if (name == "test_name" && !tests) || (name.ends_with("_calls") && !counts) { continue }
        made.write_format(f"@__ks_{name} = {how} global {body}")
        if !how.starts_with("external") { made.write_format(f" {start}") }
        made.push('\n')
    }
    made
}

// Its start, which calls `__ks_main`. For tests that gives the exit code.
pub fn start(platform: Platform, tests: bool, has_trace: bool) -> String {
    let init = if has_trace { "  call void @__ks_trace_init()\n" } else { "" }
    let made = MAIN.replaced("entry:\n", f"entry:\n{platform.first_of_main}{init}".to_string().as_str())
    if tests { made.replaced("  call void @__ks_main()\n  ret i32 0\n", "  %code = call i32 @__ks_main()\n  ret i32 %code\n") } else { made }
}

// Behind `entry:` it has `Platform.first_of_main`.
comptime let MAIN: Str = "define i32 @main(i32 %0, ptr %1) #0 {
entry:
  %hs.t = call i64 @time(ptr null)
  %hs.c = call i64 @clock()
  %hs.sp = alloca i64, align 8
  %hs.spa = ptrtoint ptr %hs.sp to i64
  %hs.x1 = xor i64 %hs.t, %hs.spa
  %hs.x2 = xor i64 %hs.x1, ptrtoint (ptr @__ks_hash_seed to i64)
  %hs.a1 = add i64 %hs.x2, -7046029254386353131
  %hs.z1 = zext i64 %hs.a1 to i128
  %hs.p = mul i128 %hs.z1, 3257665815644502181
  %hs.lo = trunc i128 %hs.p to i64
  %hs.hi128 = lshr i128 %hs.p, 64
  %hs.hi = trunc i128 %hs.hi128 to i64
  %hs.f = xor i64 %hs.lo, %hs.hi
  %hs.xc = xor i64 %hs.f, %hs.c
  %hs.z11 = zext i64 %hs.xc to i128
  %hs.p2 = mul i128 %hs.z11, 10067880064238660809
  %hs.lo3 = trunc i128 %hs.p2 to i64
  %hs.hi1284 = lshr i128 %hs.p2, 64
  %hs.hi5 = trunc i128 %hs.hi1284 to i64
  %hs.f6 = xor i64 %hs.lo3, %hs.hi5
  %hs.xc7 = xor i64 %hs.f6, %hs.c
  %hs.odd = or i64 %hs.xc7, 1
  store i64 %hs.odd, ptr @__ks_hash_seed, align 4
  store i32 %0, ptr @__ks_argc, align 4
  store ptr %1, ptr @__ks_argv, align 8
  call void @__ks_main()
  ret i32 0
}
"
