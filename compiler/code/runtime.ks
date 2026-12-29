// What each program has beside its own code: printing, memory, threads, locks, the line of a stop, and `main` for C. It is IR as text, and only what is
// called stays in the program.
//
// TODO of job 7 in ks-codegen.md: most of it becomes a part of std.

// What it calls of C and Windows.
pub comptime let DECLARED: Str = "declare i32 @CloseHandle(ptr)
declare i32 @WaitForSingleObject(ptr, i32)
declare i32 @WaitOnAddress(ptr, ptr, i64, i32)
declare i32 @_isatty(i32)
declare i32 @_setmode(i32, i32)
declare i32 @_write(i32, ptr, i32)
declare i32 @fflush(ptr)
declare i32 @printf(ptr, ...)
declare i32 @snprintf(ptr, i64, ptr, ...)
declare i64 @clock()
declare i64 @fwrite(ptr, i64, i64, ptr)
declare i64 @strlen(ptr)
declare i64 @time(ptr)
declare ptr @CreateThread(ptr, i64, ptr, ptr, i32, ptr)
declare ptr @__acrt_iob_func(i32)
declare ptr @calloc(i64, i64)
declare ptr @malloc(i64)
declare ptr @realloc(ptr, i64)
declare void @AcquireSRWLockExclusive(ptr)
declare void @AcquireSRWLockShared(ptr)
declare void @ReleaseSRWLockExclusive(ptr)
declare void @ReleaseSRWLockShared(ptr)
declare void @WakeByAddressAll(ptr)
declare void @WakeByAddressSingle(ptr)
declare void @_lock_file(ptr)
declare void @_unlock_file(ptr)
declare void @free(ptr)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
declare void @llvm.trap()
declare void @llvm.x86.sse2.pause()
"

comptime let FUNCTIONS: Str = "@stop.text = private unnamed_addr constant [17 x i8] c\"%s: stopped: %s\\0A\\00\", align 1
@line.end = private unnamed_addr constant [2 x i8] c\"\\0A\\00\", align 1
@stop.memory = private unnamed_addr constant [50 x i8] c\"out of memory: an allocation of %llu bytes failed\\00\", align 1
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

define private void @__ks_print(ptr %0, i64 %1) noinline nounwind #0 {
entry:
  %stdout = call ptr @__acrt_iob_func(i32 1)
  %tty = call i32 @_isatty(i32 1)
  %is.tty = icmp ne i32 %tty, 0
  %fits = icmp ule i64 %1, 4096
  %direct = and i1 %is.tty, %fits
  br i1 %direct, label %console, label %stream

console:
  call void @_lock_file(ptr %stdout)
  %2 = call i32 @fflush(ptr %stdout)
  %count = trunc i64 %1 to i32
  %3 = call i32 @_write(i32 1, ptr %0, i32 %count)
  call void @_unlock_file(ptr %stdout)
  ret void

stream:
  %4 = call i64 @fwrite(ptr %0, i64 1, i64 %1, ptr %stdout)
  ret void
}

define private void @__ks_println(ptr %0, i64 %1) noinline nounwind #0 {
entry:
  %line = alloca [512 x i8], align 1
  %is.short = icmp ult i64 %1, 512
  br i1 %is.short, label %short, label %long

short:
  call void @llvm.memcpy.p0.p0.i64(ptr align 1 %line, ptr align 1 %0, i64 %1, i1 false)
  %end = getelementptr i8, ptr %line, i64 %1
  store i8 10, ptr %end, align 1
  %size = add i64 %1, 1
  call void @__ks_print(ptr %line, i64 %size)
  ret void

long:
  %stdout = call ptr @__acrt_iob_func(i32 1)
  call void @_lock_file(ptr %stdout)
  %2 = call i64 @fwrite(ptr %0, i64 1, i64 %1, ptr %stdout)
  %3 = call i64 @fwrite(ptr @line.end, i64 1, i64 1, ptr %stdout)
  call void @_unlock_file(ptr %stdout)
  ret void
}

define private void @__ks_write_error(ptr %0, i64 %1) noinline nounwind #0 {
entry:
  %any = icmp ne i64 %1, 0
  br i1 %any, label %next, label %done

next:
  %from = phi i64 [ 0, %entry ], [ %to, %next ]
  %left = sub i64 %1, %from
  %is.long = icmp ugt i64 %left, 1073741824
  %part = select i1 %is.long, i64 1073741824, i64 %left
  %at = getelementptr inbounds i8, ptr %0, i64 %from
  %count = trunc i64 %part to i32
  %wrote = call i32 @_write(i32 2, ptr %at, i32 %count)
  %some = icmp sgt i32 %wrote, 0
  %long = sext i32 %wrote to i64
  %to = add i64 %from, %long
  %is.more = icmp ult i64 %to, %1
  %again = and i1 %some, %is.more
  br i1 %again, label %next, label %done

done:
  ret void
}

define private noalias ptr @__ks_alloc_big(i64 %0, i64 %1, ptr %2) noinline #0 {
entry:
  %is_over = icmp ugt i64 %1, 16
  %room = add i64 %1, 8
  %room1 = select i1 %is_over, i64 %room, i64 0
  %total = add i64 %0, %room1
  %raw = call ptr @malloc(i64 %total)
  %is_null = icmp eq ptr %raw, null
  br i1 %is_null, label %oom, label %ok

oom:
  call void @__ks_stop(ptr @stop.memory, ptr %2, i64 %0, i64 %0, i64 %0)
  call void @llvm.trap()
  unreachable

ok:
  %raw_i = ptrtoint ptr %raw to i64
  %after = add i64 %raw_i, 8
  %mask = sub i64 %1, 1
  %up = add i64 %after, %mask
  %down = xor i64 %mask, -1
  %start = and i64 %up, %down
  %by = sub i64 %start, %raw_i
  %is_over2 = icmp ugt i64 %1, 16
  %start_in = select i1 %is_over2, i64 %by, i64 0
  %p = getelementptr inbounds i8, ptr %raw, i64 %start_in
  %back = getelementptr inbounds i8, ptr %p, i64 -8
  store ptr %raw, ptr %back, align 8
  ret ptr %p
}

define private noalias ptr @__ks_alloc_zeroed_big(i64 %0, i64 %1, ptr %2) noinline #0 {
entry:
  %is_over = icmp ugt i64 %1, 16
  %room = add i64 %1, 8
  %room1 = select i1 %is_over, i64 %room, i64 0
  %total = add i64 %0, %room1
  %raw = call ptr @calloc(i64 %total, i64 1)
  %is_null = icmp eq ptr %raw, null
  br i1 %is_null, label %oom, label %ok

oom:
  call void @__ks_stop(ptr @stop.memory, ptr %2, i64 %0, i64 %0, i64 %0)
  call void @llvm.trap()
  unreachable

ok:
  %raw_i = ptrtoint ptr %raw to i64
  %after = add i64 %raw_i, 8
  %mask = sub i64 %1, 1
  %up = add i64 %after, %mask
  %down = xor i64 %mask, -1
  %start = and i64 %up, %down
  %by = sub i64 %start, %raw_i
  %is_over2 = icmp ugt i64 %1, 16
  %start_in = select i1 %is_over2, i64 %by, i64 0
  %p = getelementptr inbounds i8, ptr %raw, i64 %start_in
  %back = getelementptr inbounds i8, ptr %p, i64 -8
  store ptr %raw, ptr %back, align 8
  ret ptr %p
}

define private void @__ks_dealloc_big(ptr %0) noinline #0 {
entry:
  %back = getelementptr inbounds i8, ptr %0, i64 -8
  %raw = load ptr, ptr %back, align 8
  call void @free(ptr %raw)
  ret void
}

define private ptr @__ks_realloc_big(ptr %0, i64 %1, i64 %2, i64 %3, ptr %4) noinline #0 {
entry:
  %is_large = icmp uge i64 %1, 4096
  %below_line = icmp ult i64 %3, 64
  %raise = and i1 %is_large, %below_line
  %elems_align = select i1 %raise, i64 64, i64 %3
  %is_large1 = icmp uge i64 %2, 4096
  %below_line2 = icmp ult i64 %3, 64
  %raise3 = and i1 %is_large1, %below_line2
  %elems_align4 = select i1 %raise3, i64 64, i64 %3
  %less = icmp ult i64 %1, %2
  %kept = select i1 %less, i64 %1, i64 %2
  %old_over = icmp ugt i64 %elems_align, 16
  br i1 %old_over, label %old_big, label %next

old_big:
  %back = getelementptr inbounds i8, ptr %0, i64 -8
  %raw = load ptr, ptr %back, align 8
  br label %next

next:
  %raw5 = phi ptr [ %0, %entry ], [ %raw, %old_big ]
  %shrinks = icmp ult i64 %elems_align4, %elems_align
  %p_i = ptrtoint ptr %0 to i64
  %raw_i = ptrtoint ptr %raw5 to i64
  %was_in = sub i64 %p_i, %raw_i
  br i1 %shrinks, label %move_down, label %next6

move_down:
  %raw_i7 = ptrtoint ptr %raw5 to i64
  %after = add i64 %raw_i7, 8
  %mask = sub i64 %elems_align4, 1
  %up = add i64 %after, %mask
  %down = xor i64 %mask, -1
  %start = and i64 %up, %down
  %by = sub i64 %start, %raw_i7
  %is_over = icmp ugt i64 %elems_align4, 16
  %start_in = select i1 %is_over, i64 %by, i64 0
  %down8 = getelementptr inbounds i8, ptr %raw5, i64 %start_in
  call void @llvm.memmove.p0.p0.i64(ptr align 1 %down8, ptr align 1 %0, i64 %kept, i1 false)
  br label %next6

next6:
  %old_in = phi i64 [ %was_in, %next ], [ %start_in, %move_down ]
  %is_over9 = icmp ugt i64 %elems_align4, 16
  %room = add i64 %elems_align4, 8
  %room10 = select i1 %is_over9, i64 %room, i64 0
  %total = add i64 %2, %room10
  %new_raw = call ptr @realloc(ptr %raw5, i64 %total)
  %is_null = icmp eq ptr %new_raw, null
  br i1 %is_null, label %oom, label %ok

oom:
  call void @__ks_stop(ptr @stop.memory, ptr %4, i64 %2, i64 %2, i64 %2)
  call void @llvm.trap()
  unreachable

ok:
  %raw_i11 = ptrtoint ptr %new_raw to i64
  %after12 = add i64 %raw_i11, 8
  %mask13 = sub i64 %elems_align4, 1
  %up14 = add i64 %after12, %mask13
  %down15 = xor i64 %mask13, -1
  %start16 = and i64 %up14, %down15
  %by17 = sub i64 %start16, %raw_i11
  %is_over18 = icmp ugt i64 %elems_align4, 16
  %start_in19 = select i1 %is_over18, i64 %by17, i64 0
  %new_p = getelementptr inbounds i8, ptr %new_raw, i64 %start_in19
  %moved = icmp ne i64 %start_in19, %old_in
  br i1 %moved, label %move, label %next20

move:
  %from = getelementptr inbounds i8, ptr %new_raw, i64 %old_in
  call void @llvm.memmove.p0.p0.i64(ptr align 1 %new_p, ptr align 1 %from, i64 %kept, i1 false)
  br label %next20

next20:
  %new_over = icmp ugt i64 %elems_align4, 16
  br i1 %new_over, label %new_big, label %next21

new_big:
  %back22 = getelementptr inbounds i8, ptr %new_p, i64 -8
  store ptr %new_raw, ptr %back22, align 8
  br label %next21

next21:
  ret ptr %new_p
}

define private noalias ptr @__ks_alloc(i64 %0, i64 %1, ptr %2) #0 {
entry:
  %is_zero = icmp eq i64 %0, 0
  br i1 %is_zero, label %zero, label %nonzero

zero:
  %dangling = inttoptr i64 %1 to ptr
  ret ptr %dangling

nonzero:
; allocates
  %is_over = icmp ugt i64 %1, 16
  br i1 %is_over, label %aligned_alloc, label %std_alloc

std_alloc:
  %raw = call ptr @malloc(i64 %0)
  %is_null = icmp eq ptr %raw, null
  br i1 %is_null, label %oom, label %ok

aligned_alloc:
  %big = call ptr @__ks_alloc_big(i64 %0, i64 %1, ptr %2)
  ret ptr %big

oom:
  call void @__ks_stop(ptr @stop.memory, ptr %2, i64 %0, i64 %0, i64 %0)
  call void @llvm.trap()
  unreachable

ok:
  ret ptr %raw
}

define private noalias ptr @__ks_alloc_zeroed(i64 %0, i64 %1, ptr %2) #0 {
entry:
  %is_large = icmp uge i64 %0, 65536
  br i1 %is_large, label %from_calloc, label %fill

fill:
  %p = call ptr @__ks_alloc(i64 %0, i64 %1, ptr %2)
  call void @llvm.memset.p0.i64(ptr align 1 %p, i8 0, i64 %0, i1 false)
  ret ptr %p

from_calloc:
; allocates
  %big = call ptr @__ks_alloc_zeroed_big(i64 %0, i64 %1, ptr %2)
  ret ptr %big
}

define private void @__ks_dealloc(ptr %0, i64 %1, i64 %2) #0 {
entry:
  %nz = icmp ne i64 %1, 0
  %nn = icmp ne ptr %0, null
  %should_free = and i1 %nz, %nn
  br i1 %should_free, label %do_free, label %done

do_free:
; frees
  %is_over = icmp ugt i64 %2, 16
  br i1 %is_over, label %aligned_free, label %std_free

std_free:
  call void @free(ptr %0)
  br label %done

aligned_free:
  call void @__ks_dealloc_big(ptr %0)
  br label %done

done:
  ret void
}

define private ptr @__ks_realloc(ptr %0, i64 %1, i64 %2, i64 %3, ptr %4) #0 {
entry:
  %old_z = icmp eq i64 %1, 0
  br i1 %old_z, label %old_zero, label %check_new

old_zero:
  %is_large = icmp uge i64 %2, 4096
  %below_line = icmp ult i64 %3, 64
  %raise = and i1 %is_large, %below_line
  %elems_align = select i1 %raise, i64 64, i64 %3
  %fresh = call ptr @__ks_alloc(i64 %2, i64 %elems_align, ptr %4)
  ret ptr %fresh

check_new:
  %new_z = icmp eq i64 %2, 0
  br i1 %new_z, label %new_zero, label %do_realloc

new_zero:
  %is_large1 = icmp uge i64 %1, 4096
  %below_line2 = icmp ult i64 %3, 64
  %raise3 = and i1 %is_large1, %below_line2
  %elems_align4 = select i1 %raise3, i64 64, i64 %3
  call void @__ks_dealloc(ptr %0, i64 %1, i64 %elems_align4)
  %dangling = inttoptr i64 %3 to ptr
  ret ptr %dangling

do_realloc:
  %is_over = icmp ugt i64 %3, 16
  %falls = icmp ugt i64 %1, %2
  %most = select i1 %falls, i64 %1, i64 %2
  %is_large5 = icmp uge i64 %most, 4096
  %is_big = or i1 %is_over, %is_large5
  br i1 %is_big, label %aligned_realloc, label %std_realloc

std_realloc:
  %raw_r = call ptr @realloc(ptr %0, i64 %2)
  %is_null = icmp eq ptr %raw_r, null
  br i1 %is_null, label %oom, label %ok

aligned_realloc:
  %big = call ptr @__ks_realloc_big(ptr %0, i64 %1, i64 %2, i64 %3, ptr %4)
  ret ptr %big

oom:
  call void @__ks_stop(ptr @stop.memory, ptr %4, i64 %2, i64 %2, i64 %2)
  call void @llvm.trap()
  unreachable

ok:
  ret ptr %raw_r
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

define private void @__ks_mutex_lock_contended(ptr %0) cold noinline nounwind #0 {
entry:
  %state = alloca i32, align 4
  %spin = alloca i32, align 4
  %exp2 = alloca i32, align 4
  store i32 2, ptr %exp2, align 4
  store i32 100, ptr %spin, align 4
  br label %spin1.hdr

spin1.hdr:
  %st1 = load atomic i32, ptr %0 monotonic, align 4
  store i32 %st1, ptr %state, align 4
  %is1 = icmp eq i32 %st1, 1
  %rem1 = load i32, ptr %spin, align 4
  %hs1 = icmp ne i32 %rem1, 0
  %keep1 = and i1 %is1, %hs1
  br i1 %keep1, label %spin1.body, label %spin1.done

spin1.body:
  call void @llvm.x86.sse2.pause()
  %rem1b = load i32, ptr %spin, align 4
  %next1 = sub i32 %rem1b, 1
  store i32 %next1, ptr %spin, align 4
  br label %spin1.hdr

spin1.done:
  %st0 = load i32, ptr %state, align 4
  %is0 = icmp eq i32 %st0, 0
  br i1 %is0, label %try.acq, label %wait.loop

try.acq:
  %1 = cmpxchg ptr %0, i32 0, i32 1 acquire monotonic, align 4
  %cx.p = extractvalue { i32, i1 } %1, 0
  %cx.ok = extractvalue { i32, i1 } %1, 1
  store i32 %cx.p, ptr %state, align 4
  br i1 %cx.ok, label %ret, label %wait.loop

wait.loop:
  %stw = load i32, ptr %state, align 4
  %ne2 = icmp ne i32 %stw, 2
  br i1 %ne2, label %do.swap, label %do.wait

do.swap:
  %2 = atomicrmw xchg ptr %0, i32 2 acquire, align 4
  %got = icmp eq i32 %2, 0
  br i1 %got, label %ret, label %do.wait

do.wait:
  %3 = call i32 @WaitOnAddress(ptr %0, ptr %exp2, i64 4, i32 -1)
  store i32 100, ptr %spin, align 4
  br label %spin2.hdr

spin2.hdr:
  %st2 = load atomic i32, ptr %0 monotonic, align 4
  store i32 %st2, ptr %state, align 4
  %is1.2 = icmp eq i32 %st2, 1
  %rem2 = load i32, ptr %spin, align 4
  %hs2 = icmp ne i32 %rem2, 0
  %keep2 = and i1 %is1.2, %hs2
  br i1 %keep2, label %spin2.body, label %wait.loop

spin2.body:
  call void @llvm.x86.sse2.pause()
  %rem2b = load i32, ptr %spin, align 4
  %next2 = sub i32 %rem2b, 1
  store i32 %next2, ptr %spin, align 4
  br label %spin2.hdr

ret:
  ret void
}

define private void @__ks_mutex_wake(ptr %0) cold noinline nounwind #0 {
entry:
  call void @WakeByAddressSingle(ptr %0)
  ret void
}

define private void @__ks_futex_wait(ptr %0, i32 %1) #0 {
entry:
  %exp = alloca i32, align 4
  store i32 %1, ptr %exp, align 4
  %2 = call i32 @WaitOnAddress(ptr %0, ptr %exp, i64 4, i32 -1)
  ret void
}

define private void @__ks_futex_wake_one(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @WakeByAddressSingle(ptr %lk.p)
  ret void
}

define private void @__ks_futex_wake_all(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @WakeByAddressAll(ptr %lk.p)
  ret void
}

define private i64 @__ks_rwlock_new() #0 {
entry:
  %lk = call ptr @malloc(i64 8)
  store i64 0, ptr %lk, align 4
  %lk.i = ptrtoint ptr %lk to i64
  ret i64 %lk.i
}

define private void @__ks_rwlock_read(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @AcquireSRWLockShared(ptr %lk.p)
  ret void
}

define private void @__ks_rwlock_write(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @AcquireSRWLockExclusive(ptr %lk.p)
  ret void
}

define private void @__ks_rwlock_unlock_read(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @ReleaseSRWLockShared(ptr %lk.p)
  ret void
}

define private void @__ks_rwlock_unlock_write(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @ReleaseSRWLockExclusive(ptr %lk.p)
  ret void
}

define private void @__ks_rwlock_free(i64 %0) #0 {
entry:
  %lk.p = inttoptr i64 %0 to ptr
  call void @free(ptr %lk.p)
  ret void
}
"

// `FUNCTIONS` for a program that counts what it allocates, or names the test in which it stops.
pub fn functions(counts: bool, tests: bool) -> String {
    var made = FUNCTIONS.to_string()
    if counts {
        made = made.replaced("; allocates\n", "  %counted = atomicrmw add ptr @__ks_alloc_calls, i64 1 monotonic, align 8\n")
        made = made.replaced("; frees\n", "  %counted = atomicrmw add ptr @__ks_dealloc_calls, i64 1 monotonic, align 8\n")
    }
    if tests {
        made = made.replaced("i64 %4) cold noinline nounwind memory(inaccessiblemem: readwrite) #0", "i64 %4) cold noinline nounwind #0")
        made = made.replaced("ptr %0, i64 %2, i64 %3, i64 %4)\n", STOP_OF_TEST)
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
