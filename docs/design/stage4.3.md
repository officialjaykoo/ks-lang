# Stage 4.3 design: the memory model checkpoint

Status: **record of a proposal** from 2026-12-22, written against `7306f6c`. Stage 4.3 was built from it, with changes; the rules that hold are in `docs/SPEC.md`. The rest of this page is as it was then.

This is the memory-model checkpoint that must close before Stage 6. `ROADMAP.md` places that checkpoint at the end of Stage 4 and uses the number 4.3 for the HTTP server; [Order of work](#order-of-work) proposes how the two fit together.

Points that change what the language accepts or means are marked **[LANGUAGE RULE n]**. They are collected in [Decisions for J](#decisions-for-j).

## Summary

| Topic | Recommendation | Language rule change | Run-time effect |
|---|---|---|---|
| 1. Access model | One set of rules: paths, accesses, loans. Replace the case-by-case checks | Yes | None from the checks. `noalias` on slices becomes provable, but showed no speed gain so far |
| 2. Interior mutability | `UnsafeCell[T]`, `Sendable`/`Sync` as real traits, flags on types instead of names | Yes, additive | Restores `noalias` that a type *name* removes today |
| 3. Scoped access | Functions that return a place (`-> inout T`); no coroutines yet | Yes, additive | Expected equal or better; not measured |
| 4. Generic bodies | Check names, moves and captures once, at the definition | Yes | None |
| 5. std namespaces | `std.*` modules with a small prelude. Do not precompile std | Yes | None |

Fixed constraints, not reopened here: `let`/`inout`/`move` value semantics, no lifetime annotations, current syntax stays, performance wins ties, `noalias` only where exclusivity is proven, no proofs, no linear-by-default types, no actor-only concurrency, no own backend.

### How the evidence was made

- **Hole programs.** Every "compiles today" example was built and run with `ksc` at `7306f6c`.
- **Prototype.** The topic 1 rules were added to a throwaway copy of `check/views.rs`, one switch per rule.
- **Corpus.** 559 standalone programs taken from `bench/`, `examples/`, the guide, the error pages and the raw strings in the tests. At `7306f6c`, 288 are accepted and 271 are rejected (most on purpose).
- **Test suite.** The full `ksc` suite was run on a scratch export with every prototype rule on. Of 257 tests, 255 pass; the other two return a `read_file` result (see 1.7). Four of the 255 failed at first because the export had CRLF reference files, and passed once those were fixed.
- CPU: i3-1315U, Windows. The experiments are deleted.

---

## 1. One access and exclusivity model

### 1.1 The problem

Each hole so far got its own rule: E0010 and E0040 compare names in one call, E0041 follows views through a function, `par for` compares names on the AST, and the bounds pass works out changes a second time. The gaps between the rules are the holes.

**A data race.** `par for` does not know that `s` is a view of `xs`:

```
var xs = List[i64].filled(n, 0)
let s = xs[0usize..n]
par for i in 0usize..(n - 1usize) {
    xs[i] = s[i + 1usize]
}
```

With `n = 1000000` this gave 47 wrong elements. Reading `s[n - 1 - i]` instead gave 499,943.

**A view passed next to a change of its source.**

```
fn f(inout xs: List[i64], s: Slice[i64]) -> i64 {
    xs.push(1)
    s[0usize]
}
let r = f(&xs, xs[0usize..2usize])
```

This reads freed memory. It can still print the right number by luck; a version of `f` that replaces `xs` returned 0 instead of 7. The same happens in `f(xs[0usize..2usize], bump(&xs))` and `xs.extend_from_slice(xs[..])`. With `List[String]` the last one crashes. In the second, LLVM proves the use-after-free and deletes the rest of `main`: the program prints nothing and exits with 0.

**A view that outlives its source.** Prints 77 instead of 10:

```
var s: Slice[i64] = [0][..]
if true {
    var xs = List[i64].filled(4usize, 10)
    s = xs[0usize..4usize]
}
let ys = List[i64].filled(4usize, 77)
```

**A view stored in a container.** Prints garbage:

```
var names = List[Str].new()
var t = "hello world, long".to_string()
names.push(t.as_str())
t = "XXXXXXXXXXXXXXXXXXXX".to_string()
```

**A write through `SliceMut` that frees a viewed `String`.** Prints garbage:

```
var m = ns.as_slice_mut()
let v = m[0usize].as_str()
m[0usize] = "ZZZZZZZZZZZZZZZZZ".to_string()
io.println(v)
```

**A closure that returns a view of a capture**, and **an exclusive access that reads its own container**:

```
let f = fn() -> Slice[i64] { xs[0usize..4usize] }
let s = f()
xs = List[i64].filled(4usize, 0)        // `s` is now stale

g.with_mut(fn(inout v) {
    for i in 0..100 { v.push(i) }
    let n = g.read_with(fn(w: List[i64]) -> usize { w.len() })
})
```

**Rejected, but correct.** The result of `io.read_file(p.as_str())` counts as a view of `p`. And iterating a captured list locks every other capture:

```
let run = fn[&total]() {
    for x in xs { total += x }          // E0006: cannot mutate `__env` while it is borrowed
}
```

#### Holes not on the original list

These also compile today and should not:

| Where | Program |
|---|---|
| `par for` | Reading the written list inside `match`, a tuple literal, a closure, `xs.iter().sum()`, or `sum(xs.as_slice())`: the AST walk ends in `_ => {}` |
| `par for` | Two strides on one list: `xs[i * 2usize + 1usize]` and `xs[i * 3usize + 1usize]` |
| `par for` | A stride that differs per iteration (`let k = 8usize - i`) or is changed inside the loop |
| `par for` | `let t = m` inside the body, then `t[0usize] = ...`, for an outer `SliceMut` `m` |
| `par for` | `i * stride + j` can wrap in release builds, where overflow wraps (by reasoning, not reproduced) |
| Calls | `muts(m, m)`: `SliceMut` is freely copied, so two exclusive views alias |
| Calls | `mutread(m, m.as_slice())` and `mutread(m, xs[..])` |
| Regions | A copied region `SliceMut` passed twice |
| Temporaries | `let s = list()[..]`, `list().as_slice()`, `"abc".to_string().as_str()` |
| Returns | `-> Str` and `-> List[Str]` of a local. SPEC §10 says `Str` cannot be stored or returned; the compiler accepts both |
| Containers | A `Map[Str, i64]` key whose source is replaced; storing through a helper `fn add(inout xs: List[Str], s: Str)` or a closure that captures `&out` |
| Guards | `gg = Some(m.lock())` where `m` ends first: the guard's `drop` runs on a dead mutex |

One more false positive: `par for` writing `s.a[i] = s.b[i + 1usize]` is rejected, although the fields are different.

### 1.2 The model **[LANGUAGE RULE 1]**

**Paths.** A place is a root followed by steps: a field, a tuple index, or `[]` for "some element". Two paths overlap when one is a prefix of the other. So `v.items` and `v.n` do not overlap, and `xs` overlaps `xs[]`. Elements are not told apart, except by the `par for` rule. A view `v` also gives a path for the storage it points at, written `*v` below.

**Accesses.** Every use of a place is one of four:

| Access | Made by |
|---|---|
| read | using a value, a `let` argument, making a shared view |
| modify | assignment, an `inout` argument, making an exclusive view |
| consume | `move` |
| end | the scope of the place ends, or a temporary dies at the end of its statement |

An access is instant, or lasts for a known span: a call (for its arguments), a loop over a container, a `match` in place, a scoped access, or a `par for` or task until it is joined.

> **The law.** Two accesses to overlapping paths may overlap in time only if both are reads.

This is Swift's Law of Exclusivity ([SE-0176][se176]), checked entirely at compile time. Swift needs run-time checks for class properties, globals and escaping closures. KS has no aliasable mutable variables of that kind, so it needs none.

**Loans.** A value that holds a view carries a set of loans. A loan is a path plus *shared* or *exclusive*. The rules:

1. **Making a view.** A shared view reads its source path; an exclusive view (`SliceMut`, `iter_mut()`) modifies it.
2. **Ending loans.** A modify, consume or end access to a path ends every overlapping loan. A read ends every overlapping *exclusive* loan. Using a value with an ended loan is E0041.
3. **Views of views.** An access through `v` is an access to `*v`. A view made from `v` carries `v`'s loans plus one on `*v`.
4. **Flow.** Loans move with the value into tuples, containers, closures and results. A call that has an `inout` argument able to hold a view adds the other arguments' loans to it. A closure that writes such a capture does the same.
5. **Calls.** Arguments are evaluated left to right. All views passed must still be live when the call starts, and no `inout` argument may overlap another argument for the whole call.
6. **Closures.** Calling a closure performs its accesses to its captures. A result that can hold a view also carries loans on the captures.
7. **Ends.** Running `drop` on a value that holds a view is a use of the view. **[LANGUAGE RULE 3]** A returned view may only carry loans on `let` or `inout` parameters.
8. **Scoped access.** The container is modified, or read, until the closure returns, so the closure may not conflict with it.
9. **`par for`.** All iterations overlap in time. See 1.4.

Views need no annotations because a signature already says enough: a result can only borrow from arguments whose type can supply that kind of view. Swift made the same choice for `Span` properties, which borrow from their container with no annotation ([SE-0456][se456]). Mojo tracks more precisely, but a `ref` return must name its origin ([Mojo lifetimes][mojolife]), which the no-annotation constraint rules out.

### 1.3 How each hole is covered

| Case | Rule | Prototype |
|---|---|---|
| `par for` reads a slice of the list it writes | 9 | rejected |
| `f(&xs, view of xs)`, inline or named | 5 | rejected |
| `f(xs[0..2], bump(&xs))` | 5 | rejected |
| `xs.extend_from_slice(view of xs)` | 5 | rejected |
| View outlives its source; block value; temporaries | 2 (end) | rejected |
| `names.push(t.as_str())`, map keys, storing through a helper | 4 | rejected |
| Write through `SliceMut` frees a viewed `String` | 2, 3 | rejected |
| Closure returns a view of a capture | 6 | rejected |
| `with_mut` closure reads its container | 8 | rejected |
| `muts(m, m)`, `mutread(m, m.as_slice())`, copied region slice | 1, 3, 5 | rejected |
| Returning `Str` or `List[Str]` of a local | 7 | rejected |
| Closure stores its argument into `&out` | 4 | **not covered**; needs a summary per closure |
| Guard dropped after its mutex | 7 | **not covered**; drops were not modelled |
| `par for`: `match`, tuple, closure, method reads; strides | 9 | **not covered**; needs the move off the AST |
| `read_file` result treated as a view of the path | returns `String`, see below | not prototyped |
| Iterating a capture locks other captures | paths per capture | not prototyped |

### 1.4 `par for`

The check moves from AST names to the same accesses and loans, applied to the loop body. For each path `P` written by the body:

- every write is `P[i]` or `P[i * K + j]` with `0 <= j < K`;
- `K` has one value for the whole loop: a literal, or an immutable value made outside it. Every access to `P` uses the same `K`;
- every read that overlaps `P`, directly or through a view, uses the iteration's own index;
- `end * K` is checked for overflow once before the loop when `K` is not a literal. This is the only run-time cost in topic 1: one multiply and a branch per loop, not per iteration.

Because paths include fields, `s.a[i] = s.b[i + 1usize]` becomes legal.

### 1.5 Options

| Option | For | Against |
|---|---|---|
| A. Patch each hole | Small steps | This is how the holes appeared; the next feature opens new ones |
| **B. Loans on HIR, one source of accesses** | Extends the existing flow analysis; the prototype shows it works | Evaluation order and temporaries are modelled by hand |
| C. Loans on MIR | Drops, temporaries and order are explicit, as in rustc | The checks run in sema today, and the bounds pass also reads HIR. Moving all of it is a larger rewrite with worse error text |
| D. Run-time exclusivity flags | Accepts more programs | Costs speed on each access |
| E. Origins in signatures | Most precise | Needs annotations |

**Recommendation: B.** One module turns HIR into a list of accesses. The loan check, the `par for` check, the bounds pass and the alias metadata all read that list, so they cannot disagree. The rules do not mention HIR, so a later move to MIR would not change the language.

#### How strict should exclusive views be?

- **Weak:** a write through `m` only ends views *below* the element, such as the `Str` in the example above. Other slices of the same list stay usable.
- **Strict (recommended) [LANGUAGE RULE 2]:** `m` is exclusive. Reading or viewing the source ends `m`, and `let b = m` lends `m` to `b` until `b` is last used.

Strict matches what direct writes already do: `xs[0usize] = 1` ends all views of `xs` today, while `m[0usize] = 1` does not. It is also the only version that proves the exclusivity `noalias` needs. In the prototype, strict rejected no accepted program beyond what the other rules did. The corpus has 15 accepted programs that use `SliceMut` or `as_slice_mut` and 73 with `iter_mut` or `inout` parameters, so that is good but not exhaustive evidence.

### 1.6 Deriving `noalias` and `alias.scope`

LLVM's `noalias` promises that memory modified during the call is not also reached through an unrelated pointer ([LangRef][langref]). Under the model:

| Pointer | Condition | Emit |
|---|---|---|
| `sret`, `inout`, `let` aggregate | As in the 2026-12-18 decision, with `UnsafeCell` replacing the name list | `noalias`, plus `readonly` for `let`, as today |
| Data behind a `SliceMut` parameter | Element type has no `UnsafeCell` | Its own `alias.scope` |
| Data behind `Slice` and `Str` parameters | Element type has no `UnsafeCell` | **One scope shared by all of them**: two shared views may overlap |
| `with_ref` closure parameter | Shared | Nothing, as today |
| Raw and FFI pointers | Not proven | Nothing |

- Slices are passed as `{ptr, i64}`, so a parameter attribute cannot be attached. Scoped metadata extends what `List` parameters already get and needs no ABI change.
- Views with the same loan root must never get different scopes.
- The LLVM 24 development docs describe domains with disjoint scopes, which would simplify the metadata. The 23.1 LangRef does not have them, so do not rely on them.
- rustc had to turn off `noalias` on `&mut` because of LLVM miscompiles before re-enabling it ([rust#54878][r54878]). Keep a compiler switch that turns the slice metadata off.

**Payoff measured: none yet.** KS programs only, on three kernels, each with `List` parameters (scoped metadata today) and with slices (none), at three sizes:

| Kernel | Difference in IR for slices | Slice time vs `List` time |
|---|---|---|
| 1 output, 7 inputs | Run-time overlap check added | 0.0% to +0.8% |
| 3 outputs, 4 inputs | Run-time overlap check added | −1.4% to +2.8% |
| Accumulate into `y[r]` | 56 `store double` in the program instead of 4 | −2.7% to +1.0% |

All of it is within noise on this CPU. These are KS against KS, not a Rust ratio. The reason to do topic 1 is soundness; slice metadata goes last and stays only if a benchmark moves.

### 1.7 What breaks

- **Corpus:** one of the 288 accepted programs is newly rejected: the example in `docs/guide/11-io.md`, which returns a `read_file` result. The prototype counts that result as a view of `io`, the known false positive, and also treats a `Copy` `let` parameter as a local, which rule 7 does not. The example must change to `String` in any case. No already-rejected program changed its error code or became accepted.
- **Test suite:** two tests fail with every prototype rule on, both for that same reason: `all_guide_examples_compile_and_pass` (the example above) and `ksc_test_primitives_casts_index_and_blocking_io` (`roundtrip_io` returns the `read_file` result).
- **Check time:** 7.74 s without the rules, 7.79 s with them for all 559 programs (medians of 7). That is within the spread.
- **`read_file` and `read_line` returning `String` [LANGUAGE RULE 4]** changes the two benches that call them (`json`, `k-nucleotide`), `examples/json/main.ks`, `primitives_io_diag.rs` and the guide page. Today the buffer comes from `malloc` and nothing frees it, so this also fixes a leak. It must take over the buffer, not copy it, and both benches must be re-measured against Rust.
- **Not covered by the prototype:** the `par for` rewrite, `drop` as a use, and per-closure summaries. Their breakage is unknown until chunk 1C.

### 1.8 Plan

| Chunk | Work | Tests |
|---|---|---|
| 1A | Access list from HIR; loans with rules 2 to 7 except strict; `read_file`/`read_line` return `String` | `access_model.rs`: every hole above as a reject test, plus an accepted twin for each |
| 1B | Exclusive loans (strict), scoped access, a lock per capture | Same file; the `SliceMut`, region, guard and `Rc` cases |
| 1C | `par for` on accesses and loans; the stride rule | `par_and_sort.rs`: the par rows above, `s.a[i] = s.b[i + 1]`, a race check that compares with a serial run |
| 1D | Bounds pass reads the access list; delete `check_exclusivity`, `check_closure_exclusivity` and `Invalidations`; rewrite SPEC §4, §6 and the error pages | Bounds tests; IR diff over all benches must be empty or explained |
| 1E | Slice metadata, behind a switch | `heap_and_alias.rs` IR tests; the aliasing-kernel bench. Drop it if nothing moves |

To catch what the rules miss, add a test-only allocator mode that fills freed blocks with a pattern, and run every accepted test program with it. A stale read then gives a wrong result instead of passing by luck.

---

## 2. Interior mutability and marker traits

### 2.1 The problem

The compiler recognises std types by comparing strings. Codegen compares the *mangled* name, and names in the main module get no prefix, so a user type can match by accident:

```
type Condvar { a: i64, b: i64, c: i64 }
fn bump(n: usize, inout c: Condvar, d: Condvar) -> i64 { ... }
```

```
; the type is called Vec3
define private fastcc i64 @bump(i64 %0, ptr noalias nonnull %1)
; the same program, the type is called Condvar
define private fastcc i64 @bump(i64 %0, ptr nonnull %1, ptr nonnull %2)
```

The name alone removes `noalias` and an argument optimisation: a silent slowdown. Sema compares the module as well, so it does not have this bug, but it has other limits:

- `Sendable` and `Sync` cannot be written: `fn need[T: Sendable](x: T)` gives E0005, although SPEC describes types as `Sendable` "iff `T: Sendable`".
- Nobody outside std can write a lock, a cell or an `Arc`.
- **The default is unsafe.** Std types keep pointers in `usize` fields, and an integer is `Sendable`. A new std type that is missing from the list can be sent to another thread without an error.
- The lists in sema and codegen are maintained separately.

### 2.2 Every name match

Found by search at `7306f6c`; paths are under `crates/`.

**What a type means: replace with flags and traits**

| Place | Names | Decides |
|---|---|---|
| `ks_codegen/src/lower/mod.rs:64-74` | `AtomicI64/U64/Usize/Bool`, `AtomicPtr`, `Condvar`, `ThreadScope`, `TaskGroup`, `Mutex`, `RwLock`, their guards, `Rc`, `RcWeak`, `Arc`, `ArcWeak` | Interior mutability |
| `ks_codegen/src/lower/mod.rs:139-153` | `Region`, `RegionBox`, `RegionId`; `List`, `Box`, `Bytes`, `String`, `Map`, `Set`, `Pool` | May alias, or owns its memory |
| `ks_sema/src/check/traits.rs:325-346` | 22 iterators, guards and scopes, from `SliceIter` to `RegionBox` | Second-class |
| `ks_sema/src/check/traits.rs:430-479` | The same, plus `RegionId`, `Rc`, `Atomic*`, `Handle`, `Arc`, `Mutex`, `JoinHandle`, containers, channels | `Sendable`, `Sync` |
| `ks_sema/src/check/traits.rs:552-558` | `Region`, `RegionBox`, `RegionId`, `SliceIter`, `SliceRevIter`, `SliceMutIter`, `MutElem` | Carries a region reference |
| `ks_sema/src/check/mono.rs:603, 721, 798, 1097` | `Mutex`, `RwLock` | `T` must be `Sendable`; the same code four times |
| `ks_sema/src/check/par/analyze.rs:395` | `Atomic*`, `Mutex`, `RwLock` | Allowed in `par for` |
| `ks_sema/src/check/par/analyze.rs` | 16 method names (`push`, `pop`, `set`, ...) | "Mutating method"; goes away with 1C |

**Std types with special methods: replace with language item ids**

| Place | Names |
|---|---|
| `ks_sema/src/check/methods/mod.rs:108, 731, 755, 789, 824, 827, 970, 989, 998, 1005, 1012, 1019, 1026, 1033, 1168` | `JoinHandle`, `env`, `Str`, `Array`, `Ptr`, `Simd`, `Box`, `TaskGroup`, guards and `MutElem`, `Rc`/`Arc`, `Region`, `Pool`, `RegionBox`, `ThreadScope`, `String` |
| `ks_sema/src/check/methods/sync.rs:188, 305` | `MutElem`, `ThreadScope` |
| `ks_sema/src/check/methods/handles.rs:28, 244, 307, 320, 374, 391` | Dispatch on the type name; `Region`, `RegionId`, `Handle`, `Pool` |
| `ks_sema/src/check/methods/iter_dispatch.rs:407, 726-744` | `MapAdapter`; `List`, `Set`, `Map`, `String` for `collect` |
| `ks_sema/src/check/exprs.rs:1184`, `stmts.rs:918`, `par/mod.rs:53` | `Region`, `MutElem`, `TaskGroup` |

**Types the compiler must know: keep, but by id**

| Place | Names |
|---|---|
| `ks_sema/src/check/traits.rs:259`; `mono.rs:626`; `stmts.rs:791, 983`; `par/chunks.rs:132, 414`; `par/mod.rs:274, 470`; `intrinsics.rs:1092` | `List` |
| `ks_sema/src/check/mono.rs:316-417, 1323-1400`; `modules.rs:50, 277` | `Slice`, `SliceMut`, `Array`, `Simd`, `Mask`, `Box[fn]` |
| `ks_sema/src/check/exprs.rs:469, 477, 498, 506`; `stmts.rs:558`; `methods/mod.rs:183, 197`; `methods/handles.rs:138, 472`; `intrinsics.rs:1256`; `soa.rs:682` | `Option`, `Result` |
| `ks_sema/src/check/fmt.rs:19, 161, 196, 232`; `methods/mod.rs:1040`; `intrinsics.rs:1090` | `String` |
| `ks_sema/src/check/prelude.rs:44-57` | `Some`/`None`/`Ok`/`Err` and the operator traits |

**Name prefixes: replace with ids and flags**

| Place | Match |
|---|---|
| `ks_sema/src/check/vec_for.rs:42`; `ks_mir/src/lower/expr.rs:59, 1227`; `ks_mir/src/passes/bounds.rs:917`; `ks_codegen/src/lower/mod.rs:971, 980, 1238`; `lower/mir/place.rs:134`; `lower/mir/rvalue.rs:593`; `lower/simd/vec_for.rs:1681, 2007` | `List__` |
| `ks_mir/src/lower/mod.rs:162` | `Result__` |
| `ks_mir/src/passes/bounds.rs:623-626` | `List__len__`, `__soa_List__len__`, `Slice__len__`, `SliceMut__len__` |
| `ks_codegen/src/lower/mir/special.rs:41` | `MutElem__` |
| `ks_codegen/src/lower/mir/call.rs:104` | `__closure_` |
| `ks_codegen/src/lower/mod.rs:396-398` | Three sort functions made `noinline` by name: use an attribute |
| `ks_codegen/src/remarks.rs:613, 1643` | `__ks_`, `__grow`, `__rehash`, `__bump_alloc_slow`: report text only, may stay |
| `ks_sema/src/check/views.rs:238, 743-746` | A local called `__for_ptr`; goes away with 1A |

`ks_sema/src/check/ctors.rs:34, 81, 167` compares the names of two types with each other, not with a fixed name, so it can stay.

### 2.3 Options

| Option | For | Against |
|---|---|---|
| A. Compare the module too | Fixes the slowdown in an hour | Keeps every list |
| B. Attributes only (`@interior`, `@sendable`) | No new types | The attribute covers a whole struct, not the field that is shared |
| **C. `UnsafeCell[T]`, marker traits, flags for the rest** | Follows from the fields; users can write their own types | Std pointer fields must stop being `usize` |

Rust is the model for C. `UnsafeCell` removes only the guarantee that shared data is immutable; it does not affect the uniqueness of `&mut` ([UnsafeCell][unsafecell]). `Send` and `Sync` follow from the fields, raw pointers have neither, and `unsafe impl` opts in ([Nomicon][nomicon]).

### 2.4 Recommendation

**[LANGUAGE RULE 5] `UnsafeCell[T]`** (*proposal*: the name). A struct with an `UnsafeCell` field anywhere inside, not behind a pointer, has interior mutability. A `let` parameter of that type gets no `readonly` and no `noalias`. An `inout` parameter follows the same rule at first, as today; relaxing it needs its own proof and a benchmark.

```
// proposed
pub type Mutex[T] {
    state: UnsafeCell[u32],
    data: UnsafeCell[T],
}
```

**[LANGUAGE RULE 6] `Sendable` and `Sync` are real traits.** They follow from the fields. `*T` has neither and `UnsafeCell[T]` is not `Sync`. A type opts in with `unsafe impl`, which is new syntax:

```
// proposed
unsafe impl[T: Sendable] Sendable for Mutex[T] {}
unsafe impl[T: Sendable] Sync for Mutex[T] {}
```

`Rc` needs no negative impl once its field is `*u8` instead of `usize`. About 40 std fields hold an address in a `usize`. Changing them makes the default safe: forgetting an `unsafe impl` becomes a compile error instead of a race.

**No language change for the rest.** `HirStruct` gets flags set once in sema: `interior`, `second_class`, `owns_memory`, and an optional language item id. Std marks the types with attributes only it may use. MIR and codegen never look at a name again.

**Run-time effect:** types outside std regain `noalias`. Everything else should give identical IR, and the test plan checks that.

**What breaks:** no accepted program is expected to. A struct with a raw pointer is already not `Sendable`. Error text that lists types may change.

### 2.5 Plan

| Chunk | Work | Tests |
|---|---|---|
| 2A | Flags and language item ids; remove every match in the last three tables | IR diff over all benches must be empty; the `Condvar`/`Vec3` pair must match; a test that fails if a crate after sema compares a type name |
| 2B | `UnsafeCell`, the traits, `unsafe impl`, `*T` fields in std | `rc_and_arc.rs` and the E0033/E0034 tests unchanged; a user-written lock and cell; reject an `Rc`-like type without an impl |

---

## 3. Scoped access

### 3.1 The problem

A closure cannot hand its value to something else for a moment. `Condvar.wait` needs the guard, but inside `g.with_mut(...)` the guard is in use, and rule 8 rightly rejects touching it. So std copies the whole value out and back by hand on every path (`sync.ks`, `Receiver.recv`, shortened):

```
loop {
    var inner = __mem_read[ChannelInner[T]](g.data, 0usize)
    if inner.len > 0usize {
        let elem = inner.pop_ring()
        __mem_write[ChannelInner[T]](g.data, 0usize, move inner)
        out = Some(elem)
        break
    }
    __mem_write[ChannelInner[T]](g.data, 0usize, move inner)
    sh.not_empty.wait[ChannelInner[T]](&g)
}
```

Forgetting one write-back is a double free or a lost item. `sync.ks` has 56 such raw calls. User code cannot do this at all, and a closure also cannot `return`, `break` or use `?` for the function around it.

### 3.2 What others do

| Language | Mechanism | Cost and limits |
|---|---|---|
| [Hylo subscripts][hylosub] | `yield` a value to the caller; code after the `yield` runs when the projection ends | Exactly one `yield` on each path. Parameters are marked `yielded` |
| [Swift SE-0474][se474] | `yielding borrow`/`yielding mutate`, a coroutine with one `yield` | Code after the `yield` always runs. The proposal says a plain call is likely to stay somewhat faster |
| [Swift SE-0507][se507] | `borrow`/`mutate` return a place that outlives the call | No coroutine and no code afterwards. May not return a local or temporary |
| [Mojo][mojolife] | `ref` results that name an origin | Needs annotations |

### 3.3 Options

| Option | For | Against |
|---|---|---|
| A. Keep closures and raw calls | No work | The problem above |
| **B. Functions that return a place** | An address and a load or store; nothing to optimise away. Loans already cover it | No code after the access |
| C. Yielding accessors | Handles cases that need code afterwards | More syntax and lowering. A guard's `drop` already covers unlock |
| D. References with origins | Most general | Needs annotations |

### 3.4 Recommendation

**[LANGUAGE RULE 7] Allow `let T` and `inout T` as a return convention.** The keywords exist; using them there is new. The syntax is a *proposal*.

```
// proposed
impl[T] MutexGuard[T] {
    pub fn value(self) -> let T { ... }
    pub fn value_mut(inout self) -> inout T { ... }
}

impl Scene {
    fn first(self) -> let Body { self.bodies[0usize] }     // no copy
}
```

- The body must end in a place inside `self` or an `inout`/`let` parameter. Std may use a raw address.
- The call is a place: read it, assign to it, call methods on it, pass it with `&`.
- It carries a loan on `self`, shared or exclusive, exactly like a view.
- It cannot be stored. It lasts for the expression it appears in. `let x = g.value()` copies a `Copy` value, or gives E0011 as a field would.
- The pair follows `as_slice`/`as_slice_mut`, so no overloading is needed.

The loop of `recv` then needs no raw memory calls:

```
// proposed
loop {
    if g.value().len > 0usize {
        out = Some(g.value_mut().pop_ring())
        break
    }
    if g.value().closed || g.value().senders == 0usize { break }
    sh.not_empty.wait[ChannelInner[T]](&g)
}
```

Each access ends within its statement, so `wait(&g)` is free to modify the guard. The compiler must not keep a value loaded through `g` across `wait`. The atomic lock operations should prevent that, but it is not tested yet; chunk 3A must include an IR test.

**Leave C for later.** Its one clear use is `@soa` lists, where an element must be gathered and written back. The compiler already handles that with `with_mut`. If it is ever needed, KS can expand the body around the use at compile time, so no coroutine is required.

**Run-time effect:** two copies of `ChannelInner` per operation go away. This is *not measured*; chunk 3B must show channel and thread-contention results against Rust in the same run.

**What breaks:** nothing at first. **[LANGUAGE RULE 8]** then asks whether to remove `with_mut`/`read_with`/`get`/`set` from guards, since SPEC §5 wants one name per feature. 22 of the 288 accepted programs call some closure accessor, on guards or elsewhere. `Rc`, `Pool` and `@soa` keep theirs: a stale pool handle must return `None`, which a place cannot express.

### 3.5 Plan

| Chunk | Work | Tests |
|---|---|---|
| 3A | Parser, sema and MIR support for place results; loans on them | Read, assign, `&`, nested calls; reject a local, a temporary, storing, and use after a change; an IR test that a value is reloaded after `wait` |
| 3B | `value`/`value_mut` on guards, `Box` and `RegionBox`; rewrite `sync.ks` | Channel and condvar tests; count of raw calls in `sync.ks`; thread-contention bench |

---

## 4. Checking generic bodies at the definition

### 4.1 The problem

A generic body is checked only when something instantiates it. This program compiles, runs and prints `ok`:

```
fn broken[T](x: T) -> i64 {
    let y = no_such_name + 1
    also_missing(y, x.nope)
}
fn use_after_move[T](move x: T) -> T {
    let a = move x
    x
}
fn main() {
    BlockingIo.new().println("ok")
}
```

The same mistakes in a non-generic function are reported even when nothing calls it. In a library the author never sees the error; the first user does.

### 4.2 Options

| Option | Finds | Cost |
|---|---|---|
| A. Nothing (today) | Errors at each use | None |
| **B. Light check once per definition** | Names, argument counts, moves, captures | One walk over each generic body |
| C. Full checking against trait bounds (Rust, Swift) | Everything | Every operation on `T` needs a bound. Much existing code and std would need new bounds |

C++ templates work like B: names that do not depend on a parameter are looked up at the definition, the rest at instantiation ([dependent names][cpp]).

### 4.3 Recommendation

**[LANGUAGE RULE 9] Choose B.** A generic function that is never used must still pass:

- every name resolves, unless it is a member of a value whose type depends on `T`;
- calls to known functions have the right number of arguments, and `&`/`move` marks match;
- a variable is not used after an explicit `move`. This already holds for `Copy` types: `f[i64]` with the body above gives E0011;
- captures exist, `&` captures are of `var` variables, and an escaping closure has no `&` capture;
- `break`, `return`, `?` and `defer` are in legal places.

Anything that depends on `T` waits for instantiation, as today: `x.nope`, operators on `T`, whether `T` is `Copy`, and views inside `T`. The loan check also stays per instance.

**Run-time effect:** none. The check runs on user modules only; std (666 functions) is checked by a test, so programs do not pay for it.

**What breaks:** only generic functions that fail for every type. None are expected in the repository, but this was *not* prototyped; the first step of the chunk is to count them, including std.

### 4.4 Plan

One chunk: the walk, then errors that name the definition and not an instance. Tests: `generics_option_result.rs` with each rule in an uninstantiated function, each `T`-dependent form that must still be accepted, and all of std.

---

## 5. Namespaces for std

### 5.1 The problem

All of std is one flat prelude: 18 files, 10,961 lines, 95 public top-level names. SPEC §2 and §3 show `use std.io` and `use std.math`, but `use std.math` gives E0020. Every new std type takes a name from every program. The HTTP server and async will add many.

### 5.2 Prelude cost, measured

`--time-report`, one run per real program, three for the empty one:

| Program | Semantic check, including std | Total | Share |
|---|---|---|---|
| Empty | 20.6 to 20.9 ms | 124 to 137 ms | 15 to 17% |
| json | 13.3 ms | 450 ms | 2.9% |
| imgproc | 20.9 ms | 916 ms | 2.3% |
| k-nucleotide | 21.3 ms | 521 ms | 4.1% |
| par-sort | 16.3 ms | 621 ms | 2.6% |
| nbody | 12.9 ms | 192 ms | 6.7% |
| thread-contention | 12.9 ms | 280 ms | 4.6% |

Linking is 64 to 69% of the empty program. In a separate harness, parsing the prelude took 15.4 ms and checking an empty program, which includes that parse, took 15.3 ms: almost all the cost is parsing. Parsing the 18 files one by one adds up to only 9.2 ms, so parsing gets slower as the source grows. The two SIMD sort files are 3.0 ms of it.

**Conclusion: do not precompile std.** It would save at most about 20 ms, 2 to 7% of a real build, and needs a cache format that must track every compiler change. It only matters for `ksc check` in an editor. Parsing std per module recovers a good part for free, and `std.sort` can be loaded on demand.

### 5.3 Options

| Option | For | Against |
|---|---|---|
| A. Stay flat | Nothing breaks | Names run out |
| B. Modules, everything still visible | Nothing breaks | No real benefit |
| **C. Modules with a small prelude** | Clear names; each program parses what it uses | Existing programs need `use` lines |

### 5.4 Recommendation

**[LANGUAGE RULE 10] Choose C.** The split is a *proposal*:

| Module | Contents | Accepted corpus programs that use it |
|---|---|---|
| Prelude (automatic) | `Option`, `Result`, `List`, `Map`, `Set`, `String`, `Str`, `Bytes`, `Box`, slices, operator and marker traits, iterators, sorting methods | all |
| `std.io` | `Io`, `BlockingIo`, `IoError` | 101 of 288 |
| `std.sync` | `Mutex`, `RwLock`, `Condvar`, channels, atomics | 24 |
| `std.thread` | `thread_spawn`, `thread_scope`, `JoinHandle` | 20, including `task_group` |
| `std.rc` | `Rc`, `Arc` and their weak forms | 10 |
| `std.pool` | `Pool`, `Handle` | 5 |
| `std.mem` | `alloc_count`, `UnsafeCell`, raw helpers for std | not counted |

Rust's rule for its prelude fits: as small as possible, limited to things used in almost every program ([Rust prelude][rustprelude]). `task_group` and `region` are syntax and need no import.

- Imports resolve to the embedded sources first, so a user folder called `std` cannot replace them.
- `__` intrinsics are allowed for every std module, not only module 0.
- A missing import gives an error that names the `use` line, and `ksc fix` adds it.

**Run-time effect:** none.

**What breaks:** at least the 101 programs that use `std.io`, plus benches, examples and the guide. `ksc fix` can do the edit. **Topic 2 must land first:** codegen finds types by unprefixed names, and moving `Mutex` out of module 0 would silently change its aliasing rules.

### 5.5 Plan

| Chunk | Work | Tests |
|---|---|---|
| 5A | Std as several modules, all still visible; parse per module, sort on demand | IR diff must be empty; `--time-report` before and after |
| 5B | Small prelude, the error with its fix, edit all programs and docs | `modules.rs`; `ksc fix` on every old program; the guide tests |

---

## Order of work

1. **1A, 1B, 1C** before the HTTP server. The server is the first large program with threads, channels and `Str` views of buffers, which is where the holes are.
2. **2A**, then **3A and 3B**. The server is also the first real user of `Condvar` outside std.
3. HTTP server.
4. **1D, 2B, 4, 5A, 5B, 1E**, then freeze the memory model.

Topics 1 to 3 are the frozen part. Topics 4 and 5 can still change after Stage 6 starts, but parser self-hosting is easier with them.

## Decisions for J

| # | Question | Recommendation |
|---|---|---|
| 1 | **[LANGUAGE RULE 1]** Adopt the law and rules 1 to 9 as the memory model to freeze? | Yes |
| 2 | **[LANGUAGE RULE 2]** Strict exclusive views: reading the source ends a `SliceMut`, and `let b = m` lends it? | Strict |
| 3 | **[LANGUAGE RULE 3]** Allow returning `Str` and `Slice` that borrow from `let`/`inout` parameters? SPEC forbids both; the compiler accepts `Str` and rejects `Slice`; `examples/json` uses `Option[Str]` | Allow both, and storing `Str` in containers; change SPEC |
| 4 | **[LANGUAGE RULE 4]** `read_file` and `read_line` return `Result[String, IoError]`? | Yes, taking over the buffer |
| 5 | **[LANGUAGE RULE 5]** Add `UnsafeCell[T]`? Under that name? | Yes |
| 6 | **[LANGUAGE RULE 6]** `Sendable`/`Sync` as traits, `unsafe impl`, raw pointers not `Sendable` | Yes |
| 7 | **[LANGUAGE RULE 7]** Functions that return a place, written `-> let T` and `-> inout T`? | Yes; no yielding accessors for now |
| 8 | **[LANGUAGE RULE 8]** Remove closure accessors from guards once places exist? | Yes, guards only |
| 9 | **[LANGUAGE RULE 9]** Unused generic functions must pass the light check? | Yes |
| 10 | **[LANGUAGE RULE 10]** Std modules with a small prelude, and the split in 5.4? | Yes |
| 11 | No precompiled std? | Agreed by the numbers |
| 12 | Slice alias metadata only if a benchmark improves? | Yes |
| 13 | 1A to 1C, 2A and 3 before the HTTP server? | Yes |

Found on the way, outside these topics: an unknown attribute such as `@noinline` is accepted without an error or a warning.

## References

- Swift: [SE-0176 exclusivity][se176], [SE-0456 `Span` properties][se456], [SE-0474 yielding accessors][se474], [SE-0507 borrow and mutate accessors][se507], [SE-0446 non-escapable types][se446]
- Hylo: [subscripts][hylosub], [bindings][hylobind], [open discussion on overlapping projections][hylo1868]
- Mojo: [lifetimes and origins][mojolife], [ownership and argument exclusivity][mojoown]
- Rust: [`UnsafeCell`][unsafecell], [`Send` and `Sync`][nomicon], [two-phase borrows][twophase], [Polonius loan analysis][polonius], [`noalias` history][r54878], [prelude][rustprelude]
- LLVM 23.1: [LangRef, `noalias` and scoped alias metadata][langref]
- C++: [dependent names][cpp]

Two-phase borrows are why `xs.push(xs.len())` stays legal: the `inout` access to the receiver starts after the arguments are evaluated. Polonius describes the same idea as the loans here: a view holds a set of loans, and conflicting accesses invalidate them.

[se176]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0176-enforce-exclusive-access-to-memory.md
[se446]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0446-non-escapable.md
[se456]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0456-stdlib-span-properties.md
[se474]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0474-yielding-accessors.md
[se507]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0507-borrow-accessors.md
[hylosub]: https://docs.hylo-lang.org/language-tour/subscripts
[hylobind]: https://docs.hylo-lang.org/language-tour/bindings
[hylo1868]: https://github.com/orgs/hylo-lang/discussions/1868
[mojolife]: https://mojolang.org/docs/manual/values/lifetimes/
[mojoown]: https://mojolang.org/docs/manual/values/ownership/
[unsafecell]: https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html
[nomicon]: https://doc.rust-lang.org/nomicon/send-and-sync.html
[twophase]: https://rustc-dev-guide.rust-lang.org/borrow-check/two-phase-borrows.html
[polonius]: https://rust-lang.github.io/polonius/rules/loans.html
[r54878]: https://github.com/rust-lang/rust/issues/54878
[rustprelude]: https://doc.rust-lang.org/std/prelude/index.html
[langref]: https://releases.llvm.org/23.1.0/docs/LangRef.html#noalias-and-alias-scope-metadata
[cpp]: https://en.cppreference.com/w/cpp/language/dependent_name.html
