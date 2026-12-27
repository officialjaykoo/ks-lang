# Stage 4 Session History (newest first)

For current state, stage plan, open questions, and known issues, see `docs/HANDOFF.md`.

## 2026-12-27: No error in a file of the program has a place in std
- **Cause:** `at_declaration` returned an error of a std declaration as it was, and the caller recorded its place under the module of the user. One error in the inputs of `bench/sema` had that (`Some(s)` with a `Slice[i64]`), none has it now. On the same inputs all other errors are the same as before.
- **Places in std start at `STD_START` (2^40),** so one is known in a file of any length. `at_declaration` moves such an error to the use and drops fixes that would edit std; the ways around it (associated types, functions with `fn` parameters, `extern` functions, constants of std, types of `comptime` parameters) go through it now. `ModuleError::new` asserts it in debug builds.
- `bench/sema/run.py` has no exception for it any more, and checks the places of fixes too.
- Only 8 test files of `ksc`, the unit tests of `ks_sema` and `ks_syntax`, and `compare` (0 different) ran.

## 2026-12-27: The length of a `Str` is followed
- **Proven now:** ranges of a `Str`, a `String`, a literal and a field of one, from conditions on `byte_len()`, `is_empty()` and `as_bytes().len()`, and through `as_str()`, `to_string()`, `String.from_str`, `new`, `with_capacity`, `clear` and `t = s[a..b]`. A `String` counts as the list in it, as `Bytes` did. `ksc` still checks at run time that no character is cut.
- **Left out:** `push` and `push_str` (all that is known about the length is dropped, unlike `push` of a list), `truncate` (dropped, as for a list), the results of `find`, `trim` and `char_indices`, the length of `s.copy()`, and `byte_len()` in `requires` (HANDOFF, open questions).
- **`checked` removed:** 7 in `bench/parser` (55 to 48 left) and 1 in `examples/http` (18 to 17). None in std, where no range is one of a `Str`.
- `check_proofs.py gen` makes ranges of text too: `gen 30 0`, 176 functions, 696 accesses proven, 0 false. The programs of older seeds are others now.

## 2026-12-26: `struct-buffers` at 6 threads: a diagnosis, no fix
- **The language freeze is declared** (J; `docs/DECISIONS.md`).
- **Where it starts:** `b6d3409`. Medians of 15 rounds in turns, x-times Rust-safe: `b6d3409~1` (C pool) 0.925x, `b6d3409` 0.793x, `01035a7` 0.759x, `2423b53` 0.761x, today 0.787x; sigma 8 to 14%, Rust 5.9%. 384 runs of all kinds in this diagnosis.
- **It depends on the size of the data,** with the same total work (C pool, today): 1024 cells 2.64x, 2.97x; 4096 cells 1.63x, 1.63x; 8192 cells 1.16x, 0.77x; 16384 cells 0.93x, 0.79x; 32768 cells 0.92x, 0.85x. A cell has 1.2 KB, and the L3 cache 10 MB. So opening, sharing out and closing loops is not what got slower.
- **Ruled out,** with copies of the program that measure themselves (C pool, today): the machine code of the loop body is the same; workers are busy for 4.6 and 4.6 of 6 threads (8192 cells), 5.0 and 5.0 (16384), so they do not wait longer; a cell runs on the same core as in the loop before in 43% and 44%. The number of parts first stood here as the same, 103 and 92. That was wrong: it took neighboring parts that one thread ran for one. Counted where a part starts, over 9 runs, a median loop has 187 and 238 parts (16384 cells), and half of all parts are single cells. But that is not the cause either: a build that split only while more workers were idle than its deque had parts made 155 parts for each loop, and was no faster (0.781x Rust-safe, today 0.786x, C pool 0.963x; 15 rounds, sigma 9 to 13%), so it was dropped.
- **What is left:** each cell takes 12 to 15% longer, on P-cores and E-cores alike, so memory answers later. The time of a loop has two modes, about 0.85 ms and 2.35 ms, for the C pool too, and today's build is in the slow one more often. The cause was not found.
- **So nothing was changed.** Fewer pauses, fewer notifications or another budget for splitting would act on the waiting, which is the same, and on the parts, which are not the cause. `mandelbrot` at 6 threads is not explained by this: it has no trend over these commits.

## 2026-12-26: Full suite and full benchmark run, the end of the language freeze
- **Suite (`verify.ps1` at `6d01fce`):** 597 passed, 0 failed, 0 ignored, 100 suites, no warnings.
- **Soundness (`check_proofs.py`; sizes of earlier runs were not recorded, so these are new):** `alias`: 27 programs, no difference. `gen 200 0`: 1318 functions, 4024 accesses proven, 0 false (1082 functions left out; those looked at compare a value with itself, E0054). `loans 200 0`: 4111 functions, one stop, in seed 118. There the generator had put a `break` between a write through a view and the new hash, so its own assert was wrong, with and without alias facts. `e4ccc4c` puts the `break` after the hash; seed 118 and `loans 100 200` (2045 functions) are clean.
- **Benchmarks (`e4ccc4c`):** `bench/run.ps1` over 29 problems in 10 batches: 51 configurations, 1,859 runs, none repeated; then `bench/tasks/run.py` (11 rounds) and `bench/parser/run.py race` (10 runs). AC power, Best performance. Numbers, gate and causes: `docs/BENCH.md` §6.
- **Gate missed.** To find out why, the programs of the Stage 3 compiler, of `b6d3409~1`, `2423b53`, `9f70b9c~1` and of today ran in turns with Rust-safe. Only `struct-buffers` at 6 threads got slower with the compiler (0.945x, 0.897x, 0.785x, 0.770x, 0.780x). The entry of 2026-12-25 says that no 6-thread benchmark changed with the new scheduler; for this one that does not hold.
- **Canceling (`9f70b9c`) costs nothing that shows:** task programs from before and after it, two runs of 7 rounds each, x-times Rust: mixed 1.12/1.11 and 1.12/1.12, channel-many 5.64/5.03 and 5.12/5.20, tasks-start 7.07/7.08 and 7.06/6.98, tasks-sleep 2.26/2.52 and 2.32/2.26, http-1c 0.94/0.97 and 0.95/0.95. http-64c 1.52/1.28 and 1.40/1.20 and http-512c 3.35/2.47 and 2.56/2.42 are lower after it, but with sigma up to 48%, so a loss there is not ruled out.
- **HTTP with 1 connection, 0.88x (0.94x to 0.97x in the diagnostic runs):** KS stays at about 61,000 requests per second and Tokio varies between 64,000 and 70,000. The cause was not found; canceling is not it.
- SPEC §9: a task's frame lies in a block of the scheduler, from `malloc` the first time.

## 2026-12-26: Docs brought up to date
- The docs from 2026-12-22 on were behind the code. This pass brought HANDOFF, ROADMAP, SCOPE, DESIGN, SPEC, BENCH, FASTEST, SETUP and TESTS up to date, added the entries of 2026-12-22 to 12-25 below, and the decisions of 2026-12-22 to 12-26 to `docs/DECISIONS.md`. No code changed.
- **Decided by J:** an error that leaves a group cancels the rest, and a `defer` or `errdefer` that uses an `Io` is shielded by itself. Both stay as built in part 2 of the freeze. `g.start` without a result stays `()`; `Task[()]` can come later.

## 2026-12-26: Language freeze, part 2 — canceling tasks
- **Rules (SPEC §9.3; proposals of this session, two of them decided since, see above):** a cancel is a request and stays until the task ends (Trio, Swift; Zig delivers it once, and code that drops that error hangs). A wait with an `Io` returns its result or `Canceled`, never both. `t.wait` and the end of a group wait to the end, since tasks borrow. An error that leaves a group cancels its other tasks; an error that a task returns does nothing by itself. `cancel_shield { }` is a block with a value; a `defer` that uses an `Io` has a shield by itself, as `?` is not allowed there. Threads and the body of a `par for` are not canceled.
- **Changed for programs:** `io.sleep` and `cv.wait_on` return `Result[(), IoError]`; `RecvError` and `SendError` have `Canceled`; `cancel_shield` is a keyword.
- **How (`std/core/cancel.ks`):** a task has flags at 12 of its block (canceled, and how many shields are open), and a place in the list of its group; a group has a place in the list of its task. A cancel goes down these lists and wakes whoever sleeps. The current task is in the storage of the thread. `IocpIo` asks the system to give up an operation (`CancelIoEx`) and still waits until it is done with the buffer. A thread of `BlockingIo` sleeps on a word that the cancel changes.
- **Cost:** `__cancels()` is known when the program is built, and conditions with it are decided before the frames are laid out. Of 36 programs of `bench` and `examples` 28 have the same IR. The parser differs as its source does. The other 7 use tasks that wait, channels or results of tasks: `io.sleep` returns a value now, and the frame of a wait for a channel is 8 to 16 bytes larger. Not measured in time.
- **Found on the way:** a cancel added 1 to the word a thread slept on, which for the result of a task meant "done", so a wait returned an old value once in 15 runs; it adds 256 now. With `BlockingIo` a thread that waited for a task could start another one of the group that ends only when it is canceled after that wait; in programs that cancel it runs only the task it waits for.
- **Tests:** five programs in `tests/waiting` (`cancel_*.ks`), with random schedules, 1, 2 and all threads, and both `Io`s: every wait, races of the cancel with a value, a timer and an answer from the network, buffers after a canceled read, nested groups, an `Io` of the program.
- **`select` and `timeout`** (not built): a timeout is a cancel by a timer for one block; `select` puts one node into several lists and takes it out of the others, which a canceled wait does already.

## 2026-12-26: `Copy` only with `@derive(Copy)`
- **The rule (decided by J):** a `type` or `enum` of a program is `Copy` only with `@derive(Copy)`, which includes `Copyable`. A part that is not `Copy`, or a `Drop`, is an error at the declaration (E0063). A generic type is `Copy` if its arguments are. Numbers, tuples, arrays, `Simd`, closures and the types of std are as before. So a new field of type `String` breaks the declaration of a type and not its users.
- **Two questions instead of one:** `ty_is_copy` was `!ty_needs_drop`, and also chose how values are read. Now `ty_is_copy` (`check/copies.rs`) says what a program may do, and `owns_nothing` how it is done. The IR of all 36 programs of `bench` and `examples` is the same. In between, `aliasing-kernel` had lost the proof for an index, as a loop over a type without the derive lent its elements instead of reading them; loops read whatever owns nothing by value now.
- **Errors:** a use after a move names `@derive(Copy)`, and `ksc fix` adds it to the type and to the types in it, if all of them are in the same file and none has an `impl Copyable`. It converted `bench` and `examples` by itself.
- **Converted:** 2 types in `bench/aliasing-kernel`, 1 in `nbody`, 3 files of the KS parser, `examples/json`, and about 30 programs in the tests. Of 6545 programs and pieces of programs in the repository 32 give another result; all of these were looked at.
- SPEC says too that the text of a derived `Debug` may change, and that a program must not rely on overflow outside of `wrapping_*`.

## 2026-12-26: Language freeze, part 1b — the open questions of part 1
- **Names of arguments:** `P.mk(b: 1, a: 5)` passed `a = 1`. A name in a call of a function or method, also of std, is an error (E0009, `check/arg_names.rs`): only fields have names, as functions never took them. `ksc fix` removes names that are right. The values of a variant have all a name or none, and a field given twice is an error.
- **Generic bodies:** with `T: Q`, `t.go()` is the `go` of `Q`, not one of the type, of a field or of another trait. The check with stand-ins notes the trait of each call; only if a copy called something else is the program checked a second time with these traits (`check/bound_calls.rs`). Two bounds with the same method are ambiguous (E0006).
- **Words:** `async await as const static where yield try mod dyn macro` cannot be declared (E0002), nor `f16 bf16 f128 i256 u256` (E0007). `sink` is an ordinary name again; it was only there to say that it is called `move` now.
- **Passed over before, errors now:** a name declared twice in a file in whatever way (type and function, `use` and own item); `Some`, `None`, `Ok`, `Err` as a name; `impl Q for List[i64]`, which was there for every `List[T]` (E0016); type parameters of a trait and type arguments for one; `pub` on an `impl`, a `use`, a `comptime` block or a method of a trait; parameters and a result of `main`; methods `copy` and `drop` outside their traits; a function named like a variant, a method named like a field with a function; the same method in two `impl` blocks; a type parameter named like an associated type or used like a type of the same name.
- **Errors of std:** a `match` on any enum of std whose name ends with `Error` needs an arm for all others. `Ordering` stays closed.
- **`break` and `continue`** outside of a loop are E0062, with a place. A field moved right before a `break` is accepted if every way out of the loop agrees which fields are moved.
- **Checked:** 2356 programs of the repository, docs and tests give the same result as before, except one that uses `sink` as a name. The IR of the benchmarks is the same; only the parser in KS differs, as its source does. `bench/parser` `compare` finds no difference.

## 2026-12-26: Language freeze, part 1 — what would break programs if it changed later
- **Wrong programs that were accepted:** a value moved in a loop could be used again in a later iteration or after a `break` (E0011 now, `check/moves.rs`); a type could contain itself by value (E0061, `check/sizes.rs`); a value that a `defer` uses could be moved before the scope ends. A move in a `match` arm that returns no longer counts after the `match`. About 80 more wrong programs (moves, views, missing returns, dead code) were tried and are rejected.
- **A function named like one of C** (`sqrt`, `floor`, `pow`) was computed by LLVM as if it were that one: `fn sqrt(a: f64) -> f64 { a }` gave 2 for 4. a KS function with a name that LLVM knows now gets another symbol (`c_names.rs`).
- **Names:** in code of a program its own names come before those of std, also for methods (own methods, own traits, then std); code of std, derived code and loops see only std's. Two `use` lines with one name are an error (E0007). `self`, `Self`, `vector`, `select`, `timeout`, `cancel_shield` and `ensures` cannot be declared.
- **Syntax:** an opening `{` on a later line than its construct is an error, which `ksc fix` corrects; the parser goes on after it, so all are fixed at once. Blocks of their own (`=> {`, `= {`) may start on any line.
- **Fields** are private to their module without `pub`. A `match` on `IoError` outside std needs an arm for all others (`can_grow` in `check/patterns.rs`).
- **Output:** `{x}` of `f64` and `f32` is the shortest text that reads back (Schubfach, in `std/core/text.ks`; 400,000 random numbers compared with Python); it was `%g` with 6 digits. `{x:?}` escapes every control character.
- **Converted:** 4 `{` in `bench` and 1 in the tests; 140 `pub` in `bench/parser`, 13 in `examples`, 7 in the tests, 2 in the guide; 13 repeated `use` lines in 5 programs of the tests; 1 test function named `vector`. Nothing in std. `bench/parser/ks` has the new parser rules; `compare` finds no difference to the Rust parser.

## 2026-12-25: The parser of ksc in KS
- `a18443e`, `b0c079a`: the lexer and parser of `ks_syntax` written in KS (`bench/parser`). `run.py compare` checks that tokens, trees and errors are the same as those of the Rust one, `run.py race` compares their speed. No race result is recorded in the repository.
- `2dfcbe2`: found on the way: the result of a `match`, an `if` or a call at the end of a function is made in the return place, and a derived `Eq` of an enum compares the variants first.

## 2026-12-25: Modules of std
- `86de979`: a build script makes an index of std, and a program parses only what it uses of it. `f005a6b`: `use std.time.Duration` and `use std.time` work like the modules of a program; only the basics need no `use`. A missing line is an error that names it, and `ksc fix` adds it. A test checks all of std, also with the files of the other platform.

## 2026-12-25: Profile-guided optimization, on request
- `9daa827`: `ksc build --pgo=train`, run, `ksc build --pgo=use`. Against plain KS on 1 thread: binary-trees +9.0%, json +4.9%, graph-bfs +2.2%, **fasta-revcomp -1.0%, k-nucleotide -2.1%, fannkuch-redux -5.1%**. Without the option the IR is the same.

## 2026-12-25: Compile time
- `479201e`: LLVM no longer joins a large program into one function. `0c54b68`: a program above 70,000 LLVM instructions becomes parts that are built on all cores: 50,000 lines in 23 s instead of 165 s (Rust: 33 s in the same run). `68e56e2`: parts that did not change keep their objects (`KSC_CACHE`). `dc9ee43`: `ksc check` uses all cores. Smaller programs, with all benchmarks, stay one module.

## 2026-12-25: Async (Stage 4.5) and one scheduler
- **`IocpIo` (`d935990`):** whatever gets one becomes a state machine with a frame of fixed size, and the frames of callees lie in the frame of the caller. `io.sleep`, `io.now`, `Duration`, `Instant`. E0058: a function that waits calls itself. E0059: a wait goes through something that cannot be interrupted.
- **One scheduler in KS (`b6d3409`, `2423b53`):** it runs `par for`, `task_group` and tasks that wait; `ks_pool.c` is gone. No 6-thread benchmark changed beyond noise; tiny `par for` loops are 3.5x faster than with the C pool, groups of 5000 tiny tasks 1.5x, a recursive fork-join 90x.
- **Waits (`71fc5ce`, `03bdabb`):** `Task[T]` with `t.wait(io)`; `recv_on`, `send_on`, `wait_on` and `join_on`. What blocks the thread is an error in a function that waits (E0060).
- **HTTP (`1e9419e`):** the example serves each connection in a task. `01035a7`: timers wake on time; `bench/tasks` races against Rayon and Tokio. Its results are not in the repository.
- **Fixed:** a time limit that `BlockingIo` set on a stream did not hold for `IocpIo` (`7936705`).

## 2026-12-24 to 12-25: Faster benchmarks and std
Ratios are x-times Rust-safe on 1 thread unless said otherwise, each from the commit that made the change. They are not a full run of the suite, and none of them is in `bench/results/results.csv`.
- **JSON:** 1.69x `serde_json`, was 1.13x (`10b531c`); on real files citm 1.77x, canada 1.61x, twitter 1.69x (`6e33899`). `examples/json` is exact like `serde_json` now (`1232181`).
- **nbody:** 1.015x, was 0.926x: loop-carried floats stay in one register (`8816702`). `approx_recip_sqrt` makes `nbody-simd` 1.06x faster (`d3e669a`).
- **Matmul:** `matmul_add` in std, packed: 2.71x, and 1.10x of the `gemm` crate (`614d2b3`), later 3.25x with one thread for both (`74856f9`). Element buffers from 4 KB on start at a cache line (`74856f9`): plain matmul 1.8x faster at n = 256.
- **Sort:** a vectorized quicksort after vqsort for all numbers of 32 and 64 bits; par-sort 1.34x at 1 thread, 1.03x at 6, **0.92x on 4 E-cores** (`f60c898`, `645281d`, `e0bf9ba`).
- **Fannkuch:** `fannkuch-simd`, 8 permutations together: 5.28x, 2.28x Rust-best (`aa6fa6b`), then 1.09x faster (`2390a79`).
- **Others with their own Rust-best:** `fasta-revcomp-simd` 29x, **0.86x Rust-best** (`8489527`), then 1.17x faster (`49d3076`); `spectral-norm-simd` 7.2x, 1.02x Rust-best (`bcb8adc`); `graph-bfs-dir` 7.1x, **0.93x Rust-best** (`8e37a03`); `aliasing-kernel-prefetch` 1.03x Rust-best (`c9cfea3`).
- **Against new Rust-best programs (`bc6ab7e`):** **k-nucleotide 0.87x**, par-sort 1.08x, **graph-bfs 0.26x, binary-trees 0.51x, fannkuch-simd 0.91x**. A `region` in a loop keeps its memory since then: binary-trees 18 is 1.62x Rust-safe, **0.73x Rust-best** (`d991c22`). `016cae7`: graph-bfs from 0.972x to **0.992x** Rust-safe.
- **Std:** `Map` and `Set` iterators 1.5x to 4x faster (`377b05e`), `TrustedKey` (`a78e9f5`), byte functions with vectors (`8eedcb3`), zeros from `calloc` (`49d3076`), `prefetch` (`980c187`), text and numbers: 24 of 26 small tasks as fast as Rust std or faster (`10ec920`), integers of a known length (`74bd325`), `push` in loops (`2f2e54a`).

## 2026-12-24: Audits, silent mistakes, and `ksc doc`
- **Audits (`516eba7` to `576001d`, `aaac53e`, `71e6372`):** closures that changed what the prover relied on; `par for` copied elements that are not `Copy`; `reduce` counted `init` once per chunk; a waiting thread took tasks that needed a lock held around the wait; `noalias` on parameters that a function changes; allocation sizes; lines of any length. Generated programs now check proofs, alias facts and views (`KSC_CHECK_PROOFS`, `KSC_NO_ALIAS_FACTS`, `scripts/check_proofs.py`).
- **Divisions (`25d5945`, `bfe3e00`):** an integer division whose divisor is not proven is an error (E0048).
- **Mistakes that compiled silently are errors (`93bddbd`, `dc516d3`, `d31aca0`):** E0049 to E0057. One run reports every mistake (`44385b1`). A program that stops says where and why, and `ksc test` checks overflow (`2ea3e59`, `44385b1`).
- **`ksc doc` (`b9aa7b8`, `8de1838`):** looks up topics, types and methods; the guide is one file per topic, with a start page; tests compare it with std.
- **Input and output (`5bd9c1a`):** all of stdin at once or into a buffer, one output buffer, integers from bytes.

## 2026-12-23: The prover: `requires`, `checked`, E0046
- **Proofs (`3c9140f`, `06c6494`, `5a1fff1`, `404b402`, `9821522`, `09a3f70`):** linear facts about numbers and lengths are followed along the MIR, and each check that is dropped has a proof that the verifier checks again.
- **`requires` and `checked` (`1db0cb5`, `92c35ab`, `40eb7ee`):** a function asks its callers for a condition, proven at every call; `xs[checked i]` keeps the check when the program runs.
- **E0046 (`0f112f4`):** an access that nothing proves is a compile error. All of std, benches and examples are proven or marked before that (`e5568cc`, `0e61900`, `999aab7`, `e2f2380`). `ksc check --unproven` lists what is not.
- **Limits (`7a5b236`, `067bcc9`):** the prover has a fixed work limit; what it always proves is written down in `bounds.rs` and locked by `proven_set.rs`.

## 2026-12-23: MIR has all that codegen needs
- `f2a1941`, `29d7554`, `acd3f5b`, `ecc1f95`: codegen reads only MIR and no longer depends on `ks_sema`. `vector for` bodies, alignment, the schedule of `par for` and `@soa` accesses are explicit, `noalias`, `readonly` and separate lists are MIR data that the verifier computes again, and every function has a body. On the way, matmul at 1 thread went from 0.989x to 1.143x Rust-safe (`acd3f5b`), and an `x.to_T()` that may lose something became an error.

## 2026-12-22 to 12-23: HTTP server (Stage 4.4)
- `6e7b8a3`, `03d656e`: TCP in `Io` with Winsock, an HTTP/1.1 parser that allocates nothing, a server on threads, `Box[fn(..) + Sendable + Sync]`, and E0043 (no lock during a call that gets an `Io`). `8dc1c4d`: `Str` lookups in `Map[String, V]`, `bench/http`. `56b0c5a`: the parser scans with SIMD.
- **First result (`bench/results/http.csv`, `8dc1c4d`), requests per second against the same server on Rust `std`:** plaintext **0.998x** (1 connection) and 1.004x (2), JSON **0.999x** and 1.015x, plaintext with a pipeline of 16 1.017x.
- `37b8e57`, `d50f3ff`: no `Io` in `drop` (E0044) or in a `Box[fn]` (E0045); generic bodies are fully checked where they are defined.

## 2026-12-22: Memory rules and usability (Stage 4.3)
- **Loans and exclusivity (`253647d`, `d910ce3`, `acc476b`, `bdb8f57`, `63a9145`, `133dcfb`, `f146bba`):** one list of accesses and one loan check replace the case-by-case rules (E0040, E0041). Views are shared or exclusive; `par for` and running tasks use the same check. Functions may return `Str` and `Slice` that borrow from a parameter. Design: `docs/design/stage4.3.md`.
- **Types (`2fa13ef`, `7c15681`, `7f963d8`):** known types by language item and not by name, `UnsafeCell`, `Sendable` and `Sync` as traits, `unsafe impl`, private std.
- **Places and order (`bdc14a4`, `fda73fe`, `fc6ce98`, `40b7a43`, `975c6f9`):** `-> let T` and `-> inout T`, guards with `value` and `value_mut`, strict evaluation from left to right, moved operands dropped on early exits.
- **No silent copies (`e3772ef`, `78a4e77`, `e68fa7f`, `c013a0c`):** owning a part of a value needs `.copy()`, and iterators and accessors lend. Generic bodies are checked against their bounds.
- **Usability (`1659cb5`, `316292d`, `73a04bf`, `2f37d61`):** nested patterns, `Never`, tables at compile time, `Deque`, f-strings that print without allocating, `io: Io`, E0042.
- **Channels (`eb989de`, `0ffac22`):** lock-free, bounded and unbounded. Problem 18: **0.9987x** at 1 thread, 9.46x at 6 (`bench/results/results.csv`, `eb989de`).
- **Harness (`7306f6c`):** `run.ps1` alternates the commands every round; before, each command ran as one block. `67ccd4f`: mandelbrot and k-nucleotide are back at their speed from before MIR.

## 2026-12-22: Condvar + MPMC channels (`5215188`) and full `docs/` synchronization
- **`Condvar` & MPMC channels (`5215188`):** Added sequence-counter futex `Condvar` (`new`, `wait[T](inout guard)`, `notify_one`, `notify_all`; Win32 `WaitOnAddress`/`WakeByAddressSingle`/`WakeByAddressAll` and Linux `SYS_futex`) and bounded/unbounded MPMC channels (`channel[T](cap)`, `Sender[T]`, `Receiver[T]`, `SendError`, `RecvError`, `TryRecvError`) in `std/sync.ks`, with interior-mutability `noalias`/`readonly` suppression on `Condvar`, `Sendable`/`Sync` propagation on `Sender`/`Receiver`, and integration test `crates/ksc/tests/condvar_and_channels.rs`.
- **Full `docs/` synchronization:** Audited and updated `docs/DESIGN.md`, `docs/SPEC.md`, `docs/SCOPE.md`, `docs/ROADMAP.md`, `docs/BENCH.md`, `docs/TESTS.md`, `docs/HISTORY.md`, `docs/HANDOFF.md`, `docs/errors.md`, and `docs/guide/{README,01-getting-started,02-values-and-types,11-io,18-threads-and-sync}.md` to remove stale references and contradictions (`--explain-opt` -> `--why-slow`, `Vec[T, N]` -> `Simd[T, N]`, removed obsolete C-baseline / open-question text, synced `Rc`/`Arc` and `Io`/`BlockingIo` APIs, documented float suffixes, SIMD UTF-8, MIR `state_machine` pass, `Condvar`, and MPMC channels, and added the 5 missing integration test entries to `TESTS.md`).

## 2026-12-21: Stage 4.2 — Image processing CLI filters, binary file I/O, float literal suffixes complete
- **Float literal suffixes (`ks_syntax` + `ks_sema`):** Added Rust-style optional `_?(f32|f64)` suffixes on float literals across `lexer.rs`, `ast.rs`, `parser/{exprs,items}.rs`, `check/exprs.rs`, and `check/reference.rs` while preserving contextual inference when omitted.
- **Binary file I/O (`ks_sema/src/std/core.ks`):** Added `BlockingIo.read_file_bytes(path) -> Result[Bytes, IoError]` and `write_file_bytes(path, Slice[u8]) -> Result[(), IoError]`.
- **Image processing library & CLI (`examples/imgproc/imgproc.ks`, `examples/imgproc/main.ks`):** Pure-KS binary PPM (`P6`) decoder/encoder, `@soa type Pixel { r: f32, g: f32, b: f32 }`, `@fast_math` color filters (`grayscale`, `contrast`, `sepia`), and 2D `vector for` + `@fast_math` separable 5-tap Gaussian `blur` and 3×3 `sobel` edge detection.
- **Verification:** Added `crates/ksc/tests/stage4_imgproc.rs` (scalar reference equivalence, `<4 x double>`/`<8 x double>` SIMD IR check, and `ks_imgproc.exe` PPM roundtrip across all 5 filters) and ran `.\scripts\verify.ps1 -Bench` (`0 failed, 0 warnings` across 68 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`).

## 2026-12-21: Stage 4.1 — JSON parser, MIR Direct State-Machine Jumps, SIMD UTF-8 complete
- **MIR Direct State-Machine Jumps (`ks_mir/src/passes/state_machine.rs`):** Added first post-lowering MIR pass (`passes::run_passes`) recognizing pure `SwitchInt` dispatch chains over scalar or unit-`enum` locals and threading constant-state `Goto` transitions (including through empty trampoline blocks) directly to target arm blocks. Verified 0 central-switch back-edges in `crates/ksc/tests/state_machine_jumps.rs` and `stage4_json.rs`.
- **SIMD UTF-8 Validation (`ks_sema/src/std/bytes_string.ks`):** Upgraded `__is_utf8_valid` from 8B SWAR to a 32-byte `Simd[u8, 32]` ASCII fast path + 16-byte Keiser-Lemire `table_lookup_16` (`pshufb`) non-ASCII validator with 3-byte boundary rewind and scalar tail. Verified across all chunk alignments and 9 invalid UTF-8 classes in `crates/ksc/tests/simd_utf8.rs`.
- **RFC 8259 JSON Parser (`examples/json/json.ks`, `examples/json/main.ks`):** Flat-arena Tape (`JsonDoc`) with zero per-node heap allocations, O(1) container subtree-skip pointers, zero-copy raw string slices, 32B SIMD plain-string scanning, UTF-16 surrogate pair unescaping, 512 max nesting depth, and `loop { match state { ... } }` direct-jump state machine. Verified in `crates/ksc/tests/stage4_json.rs` and on 108 MB `bench/json/input_500k.json`.
- **Memory-model checkpoint note (Stage 4 log):** Plain value-only structs like `JsonNode(tag: u8, a: u64, b: u64)` without `Drop` still require explicit `move` when passed to `List.push(move x)` from a tuple field (`nodes.push(move pair.1)`).
- **Verification:** `.\scripts\verify.ps1 -Bench` green (`244 passed, 0 failed, 0 warnings` across 67 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`).

## 2026-12-21: Pre-4.1 Priority 3 — Per-crate architectural refactor complete
- **`ks_codegen` ↔ `ks_mir` boundary & `ks_codegen` cleanup:**
  - Moved `vector for` scalar tail (`vec_end..end`) to `ks_mir/src/lower/expr.rs` (`emit_for_loop`) and replaced remaining `lower_expr`/`lower_place_ptr` calls in `vec_for.rs` with self-contained uniform helpers.
  - Deleted 5 obsolete legacy HIR codegen files (`bounds.rs`, `closures.rs`, `control.rs`, `enums.rs`, `exprs.rs`, ~186 KB), ~1,000 lines of dead HIR wrapper methods across `alloc.rs`/`builtins.rs`/`par.rs`/`simd_val.rs`/`sync.rs`, and 13 dead `Lowerer` fields; simplified `BuiltinArgs` to `&[EvalArg<'ctx>]`.
  - Reorganized `crates/ks_codegen/src/lower/` into `mir/{mod,place,rvalue,call,special}.rs`, `runtime/{mod,alloc,builtins,par,sync}.rs`, and `simd/{mod,intrinsics,values,vec_for,multiversion}.rs`.
- **`ks_mir` reorganization:** Split `lower.rs` (118 KB) into `lower/{mod,stmt,expr,pattern}.rs` and introduced `passes/{mod,bounds}.rs` as the extension point for future CFG/copy/async passes (re-exporting `bounds` from `lib.rs`).
- **`ks_sema` reorganization:** Grouped 10 flat files in `crates/ks_sema/src/check/` into `methods/{mod,handles,ptr,simd,soa,sync,iter_dispatch}.rs` and `par/{mod,analyze,chunks}.rs`.
- **`ksc` driver split:** Split `crates/ksc/src/main.rs` (50 KB) into `{main,diag,driver,fix,link}.rs`. (`ks_syntax` audited and already cleanly structured.)
- **Tooling & verification:** Added `scripts/verify.ps1` (live per-suite progress + `target\verify.log` + optional `-Bench`); verified `241 passed, 0 failed, 0 warnings` across 64 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`.

## 2026-12-21: Pre-4.1 Priority 2 — MIR (`ks_mir`) complete & default codegen cutover
- Built `crates/ks_mir` (CFG IR, verifier, `--emit-mir` pretty-printer, `BoundsEnv` + RyuJIT-style outermost-nest loop cloning) and `crates/ks_codegen/src/lower/mir.rs` across 6 stages:
  - Stage 1 (`mir_stage1.rs`): scalars, control flow, loops, `inout`, short-circuit `&&`/`||`, `@fast_math`, `cold_path()`.
  - Stage 2 (`mir_stage2.rs`): aggregates, `match`, `?`, `try_to_*`, slicing, `BindBorrow`, `sret` vs 16 B register returns.
  - Stage 3 (`mir_stage3.rs`): ownership, moves, partial moves, drop flags, `defer`/`errdefer`, `alloc_count`/`dealloc_count`.
  - Stage 4 (`mir_stage4.rs`): closures, `Box[fn]`, iterators, `List__*` indexing, `Region`/`Pool`, `Rc`/`Arc`, threads, `Mutex`/`RwLock`.
  - Stage 5 (`mir_stage5.rs`): `Simd`/`Mask`, `@soa` (`PlaceElem::SoaField` + whole-element gather/scatter), `vector for`, `par for` + `reduce`, `@multiversion`, MIR bounds-check elimination, and `!alias.scope`/`!noalias`.
  - Stage 6-A..D: connected all remaining prelude/stdlib builtins via shared `BuiltinArgs` (**0 `Unlowered` functions** across the entire compiled module), ported full `BoundsEnv` + loop-nest versioning into `ks_mir/src/bounds.rs`, switched default `ksc`/`ks_codegen` codegen to MIR, fixed all workspace edge cases (drop hoisting for f-string `MoveLocal` blocks, `Tuple` pattern wildcard drops, `__for_item` scrutinee drop-flag clearing, `is_param_ptr` slice-loop `Let` stores, shared `mir.ret` scalarized register returns, `VectorFor` `vf_counter` reset across cloned fast/slow loops).
- Verified `cargo test --workspace -j 1` 100% green and `ir-ab.ps1 -Base pre-mir-baseline` across all 17 benchmarks (0 `vector.memcheck`, all hot-loop SIMD vectorization and `llvm.trap` counts preserved).
- Removed legacy HIR `lower_fn`/`lower_fn_with_name` paths and `--no-mir` fallback; synced `docs/HANDOFF.md`, `docs/TESTS.md`, `docs/DESIGN.md`, and `docs/history/stage4.md`.

## 2026-12-21: Pre-4.1 Priority 1 — Per-feature code review complete (pre-MIR baseline)
- Audited the entire compiler and stdlib across 13 feature chunks plus 2 deep-dives (`@soa` and SIMD/Radix sort) to establish a bug-free safety net before MIR migration:
  - Chunks 1–7: moves/drops/partial moves (`review_moves_drops.rs`), bounds-check elim/`vector for` (`review_bounds_vec_for.rs`), containers/sort (`review_containers_sort.rs`), enums/match/`?` (`review_enums_match_try.rs`), generics/traits/comptime (`review_generics_traits_comptime.rs`), `Region`/`Pool`/`Rc`/`Arc`/`unsafe`/FFI (`review_handles_unsafe.rs`), threads/locks/`par for`/`task_group` (`review_threads_par.rs`).
  - Chunk 8 + Deep-dive 8 (`Simd`, `@multiversion`, `@soa`, `@fast_math`, `review_simd_mv_soa.rs`): fixed `Simd.load` temp `List` leak, x86-64 SSSE3 `table_lookup_16` gate, `Simd.store` `inout` closure mutability, `@soa` whole-element `lower_place_ptr` heap corruption, whole-element `@soa` `inout` rejection (`E0037`), and `sort_by_key` non-`Copy` key UAF.
  - Deep-dive 3 (SIMD/Radix sort): audited `std/sort_radix.ks`, `std/sort_simd_32.ks`, `std/sort_simd_64.ks`, `lower/simd.rs`, `SortKeyEncode`, `std/sort.ks` — clean (0 real bugs).
  - Chunk 9 (`review_parser_diag_fmt.rs`): fixed `i64::MIN` pattern overflow panic & range checks, UTF-8 byte-to-char span conversion for `ariadne`, `write_format`/tuple formatting mutability, and parser syntax error code `E0002`.
  - Chunk 10 (`review_closures_iter.rs`): fixed `Box[fn]` temp aggregate arg leak + `@soa` passing, rejected `inout` params in `Box[fn]` and higher-order/iter callables, validated `take`/`skip`/`zip`/`chain` types, and fixed `ParFor` header free-variable capture.
  - Chunk 11 (`review_modules_derive_ops.rs`): fixed float-to-int `truncated_to_*` UB via `llvm.fptosi.sat`/`llvm.fptoui.sat`, fixed `try_to_*` power-of-two round-up UB with exclusive `OLT` bounds, and fixed `u128` `try_to_u128` above `i128::MAX`.
  - Chunk 12 (`review_debug_ref_remarks.rs`): added integer literal range and suffix validation in `@reference_case` (`eval_ref_scalar`).
  - Chunk 13 (`review_runtime_abi.rs`): fixed external-thread `deques[0]` SPMC data race, `stack_acc` 64-byte alignment, and unsigned range subtraction in `ks_pool.c`; unified `Lowerer::ty_align` with `types::ty_abi_size_align` to fix `Enum` and over-aligned `Closure` alignment.
- Full workspace test suite (`cargo test --workspace -j 1`) verified green. Synced `docs/HANDOFF.md`, `docs/TESTS.md`, and `docs/history/stage4.md` to lock the `pre-mir-baseline`.

## 2026-12-20: Stage 4.0 complete (`bb1394d`)

### Step 9a — `@multiversion(avx2, avx512)` & `--target-cpu` (`bb1394d`)
- Added opt-in `@multiversion(avx2, avx512)` with inline x86-64 `cpuid` + `xgetbv` OS-support detection (`@__ks_cpu_level`), monotonic atomic pointer dispatch, per-clone `target-cpu`/`target-features`, and `KS_MV_DEBUG` one-time tracing inside `@<name>.__mv_resolve`.
- Added `ksc --target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>` (default `native`).
- Self-review fixes: unique alias-scope domains per clone, suffixed trampolines (`__ks_par_*`, `__ks_tg_tramp_*`, `__ks_thread_tramp_*`, `__ks_scope_tramp_*`), `resolve_mv_helper` / `flush_pending_mv_helpers` so outlined `par for` and closure helpers inherit clone `target-features`, and pointer-indirect ABI across the internal dispatch boundary for `Simd`/`Mask` params and returns.
- Test: `crates/ksc/tests/multiversion.rs`. All 17 bench IRs byte-identical vs `611eef4`.
- Step 9b (NEON multiversioning) deferred to Stage 5 (ARM targets).

### Step 8b — `nbody-simd` edge benchmark (`4114878`)
- J decision (option D, 2026-12-20): keep official `nbody` scalar vs `Rust-safe`; add edge problem `bench/nbody/ks/nbody-simd.ks` (Sun scalar + 4 planets SoA `Simd[f64, 4]`, exact `sqrt`, `@fast_math` on `advance`, no `unsafe`).
- Reuses `nbody`'s Rust programs, inputs, and `expected.txt` via the `KsFile` field in `bench/run.ps1`; not part of the closed Stage 3 verdict.
- Run at `4114878`, 1t, Best performance: `nbody` `0.927×` Rust-safe (`0.875×` Rust-best); `nbody-simd` `1.211×` Rust-safe, `1.149×` Rust-best.

### Step 8a — `Simd[T, N]` and `Mask[T, N]` (`ac75aec`)
- Added portable `Simd[T, N]` and `Mask[T, N]` value types (`Copy`, power-of-two lane count `2..=64`, elements `i8`/`i16`/`i32`/`i64`/`u8`/`u16`/`u32`/`u64`/`f32`/`f64`).
- Semantics: `table_lookup_16` operates per 16-byte half (`u8x16`/`u8x32`), shifts masked to bit width, integer arithmetic wraps (no `nsw`/`nuw`), `Mask` stored in memory as `<N x i8>`, disallowed in `extern`/`@export` signatures.
- Handled over-aligned `alloca`/heap/enum payloads, DWARF vector types in `debug.rs`, `bounds.rs` invalidation on `SimdStore`, and `Copy` predicate consistency.
- Test: `crates/ksc/tests/simd_type.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 7 — `@reference` light equivalence testing (`c6a85bf`, `a0b83c5`)
- Added `@reference(plain_fn[, tol = x])` and `@reference_case(...)` executed by `ksc test` over fixed deterministic edge inputs (scalars and slices/arrays of numerics).
- Test: `crates/ksc/tests/light_equivalence.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 6 — Partial field moves out of owned structs (`29e8288`)
- Implemented partial field moves out of owned structs (eliminating implicit `Copyable.copy` fallback).
- Non-`Copy` `let`/`inout` parameters are now treated as borrowed (returning/moving a `let` param is an error); prelude diagnostics report std file and line.
- Test: `crates/ksc/tests/partial_moves.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 5 — JSON diagnostics, Coming-from-Rust errors, `ksc fix`, `ksc check`, VS Code extension (`1abdb1a`, `611eef4`, `992b653`)
- Added `--error-format=json` with structured fix suggestions (`1abdb1a`).
- Added Coming-from-Rust diagnostics (`E0039`), `ksc fix`, `ksc check`, `String.len()` hint + fix, and VS Code extension under `editors/vscode` (`611eef4`, `992b653`).
- Tests: `crates/ksc/tests/diag_json.rs`, `crates/ksc/tests/rust_habits_and_fix.rs`.

### Step 4 — `--why-slow` and `--why-slow-json` (`cdfa393`, `cb816f0`)
- Added LLVM optimization remarks mapped to KS source lines, remaining bounds-check/copy reporting, and JSON output.
- Test: `crates/ksc/tests/why_slow.rs`.

### Step 3 — Debug info `-g` / `-g1` (`60c66e1`)
- Added DWARF (Linux) / CodeView-PDB (Windows) line tables and local variables via LLVM `DIBuilder`.
- Test: `crates/ksc/tests/debug_info.rs`.

### Step 2 — `ksc build --time-report` (`47d95b9`)
- Prints per-phase compile timings (parse, sema, codegen, LLVM passes, link) and largest/slowest functions.
- Test: `crates/ksc/tests/time_report.rs`.

### Step 1 — `@cold` + `cold_path()` (`1b05329`, `2212d5c`)
- Replaced hardcoded cold function name list with `@cold` attribute and `cold_path()` branch-weight hint.
- Test: `crates/ksc/tests/cold_attr.rs`.

### Pre-4.1 plan decision (2026-12-20)
- J decided to run (1) per-feature code review & bug fixes with regression tests, (2) MIR (CFG IR between HIR and LLVM) in chunks checked with the full `ksc` test suite + IR diff (and bench A/B on later chunks), and (3) per-crate refactor of what remains after MIR before starting Stage 4.1.

## 2026-12-20: Stage 3 closed (`183c44b`, verdict `75ca61e`)
- 1t verdict (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot` (`1.008×`), `aliasing-kernel` (`1.030×`); floor miss: `nbody` only (`0.890×`); 6t geomean **1.16×**.
- Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
