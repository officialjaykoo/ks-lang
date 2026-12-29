// What each program has beside its own code and std: threads, the line of a stop, and `main` for C. It is IR as text, and only what is
// called stays in the program.

// What it calls of C and Windows.
pub comptime let DECLARED: Str = "declare i32 @CloseHandle(ptr)
declare i32 @WaitForSingleObject(ptr, i32)
declare i32 @_setmode(i32, i32)
declare i32 @_write(i32, ptr, i32)
declare i32 @fflush(ptr)
declare i32 @printf(ptr, ...)
declare i32 @snprintf(ptr, i64, ptr, ...)
declare i64 @clock()
declare i64 @strlen(ptr)
declare i64 @time(ptr)
declare ptr @CreateThread(ptr, i64, ptr, ptr, i32, ptr)
declare ptr @__acrt_iob_func(i32)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
declare void @llvm.trap()
declare void @llvm.x86.sse2.pause()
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
  %count = trunc i64 %len to i32
  %7 = call i32 @_write(i32 2, ptr %line, i32 %count)
  ret void
}

define private i64 @__ks_thread_spawn(ptr %0, ptr %1) #0 {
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

"

// `FUNCTIONS`, also for a program that names the test in which it stops.
pub fn functions(tests: bool) -> String {
    var made = FUNCTIONS.to_string()
    if tests {
        made = made.replaced("i64 %4) cold noinline nounwind memory(inaccessiblemem: readwrite) #0", "i64 %4) cold noinline nounwind #0")
        made = made.replaced("ptr %0, i64 %2, i64 %3, i64 %4)\n", STOP_OF_TEST)
        made.push_str("@line.end = private unnamed_addr constant [2 x i8] c\"\\0A\\00\", align 1\n")
        made.push_str("@stop.test = private unnamed_addr constant [30 x i8] c\"test %s ... FAILED at %s: %s\\0A\\00\", align 1\n")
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
pub fn start(tests: bool) -> String {
    if tests { MAIN.replaced("  call void @__ks_main()\n  ret i32 0\n", "  %code = call i32 @__ks_main()\n  ret i32 %code\n") } else { MAIN.to_string() }
}

comptime let MAIN: Str = "define i32 @main(i32 %0, ptr %1) #0 {
entry:
  %2 = call i32 @_setmode(i32 0, i32 32768)
  %3 = call i32 @_setmode(i32 1, i32 32768)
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
