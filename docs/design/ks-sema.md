# Design of the type checker in `compiler/`

A new design, not a port of `crates/ks_sema` (37,000 lines). What must be the same as in Rust: which programs are right, the errors, and what the typed code means. Built so far: `loader.ks` (job 1), `types.ks` (job 2), `decls.ks` with `std_files.ks` (job 3a), `heads.ks` (job 4), `impls.ks` with `coherence.ks`, `bounds.ks`, `copies.ks`, `signatures.ks`, `lookup.ks` and `hir.ks` (job 5), and `check/` for bodies (from job 6 on). `docs/design/ks-compiler.md` has the form and the rules of the tree it reads.

## Tables

- **Types and values** (`types.ks`): one pool, each type or compile-time value once, as a `u32` id with a kind, two numbers and a list `extra`. Equal types have equal ids, so comparing and hashing cost nothing. Fixed ids for the primitives, `()`, `Never` and `ERROR`. Values are in the same pool because they are arguments of types (`Array[T, 4]`). The comments of `types.ks` have the layout.
- A `type` or `enum` with arguments is (declaration, arguments), not a number of a copy as `Ty::Struct(usize)` is now. Type parameters (owner, number) and `T.Item` are types too, so a generic body has real types.
- **What is known about a type** (`Copy`, does it hold a view, and the other answers for the loan check) are lists beside the pool with one entry for each id, filled when something asks (`abilities.ks`). An answer can also be *impls*: only the lookup of impls can say (an own `Drop`, a bound), so until job 5 no `type` or `enum` is known to need no drop. The pool itself never needs a declaration.
- **Declarations** (`decls.ks`): one row for each part of the tree: kind, flags, name, file, owner. The number of a row is the first of its file plus the number of the part. Files of std come first, so their rows are the same in every program; `parse_part` keeps the parts and so the rows. After a full parse (job 27), rows are matched again by owner, kind, name and head, so that ids stay. A row has up to three results, each with a state *new*, *running* or *done*: **signature**, **shape** (fields, variants, `Copy`, drop) and **body**. To ask for one that is *running* is the error for a cycle.
- **Heads** (`heads.ks`): the types in the head of a row are a list of ids: of a function the result and the parameters, of a type its fields, of an impl its `Self`, of a constant its type. The list is made when something asks for it, with the parameters of the row as types; `replaced` puts arguments in. Beside *right* and *wrong* a head can be *no views*, right for all arguments that hold no view, *needs*, right as it is written but not yet checked for all arguments, and *open*, where a check is still missing. A head ends at its first error, so nothing behind an open check is reported. Rust shows errors in a head with type parameters only in some programs, depending on the uses in bodies; KS does not record them before the bodies are there (jobs 12 and 13).
- **Sizes** (`sizes.ks`): a type with its arguments is *made* where its name is written, with all that its fields need, and all new ones are then checked for one that contains itself (E0061). Which cycle is found first, and which errors behind it are lost, depends on this order, so it is the one of Rust. Nothing is made for a row with parameters.
- **Lookup:** one map each for (module, name), (type, member) and (trait, *head* of the type) to its impl (`impls.ks`). A head is the row of a type or a number for each built-in one: an impl is for all arguments, so there are no blanket impls. The same map has the members of traits and of their impls by row and name, and one more has the methods of all traits by name. A type that derives a trait is in the map with its own row. Coherence is checked where an impl goes in (`coherence.ks`), before the types in heads. All of std is entered like a program, its bodies are checked only when something reaches them. To read and parse std (557 KB, 40 files on Windows) takes 6 to 10 ms, to enter its 1,847 rows 0.1 ms. That is fine for each run, so there is no index. If it ever counts, keep the tokens and trees of std in a file made at build time: the rows need no index.

## Typed output (HIR)

One `Body` for each function part, with its closures: flat `@soa` nodes, children first, with kind, `a`, `b`, type and place (first and last token, counted from the part), then `extra` and the locals (`compiler/check/hir.ks`). The fields of a literal stand in the order of the declaration, and their numbers say in which order they run. A place and the value in it are the same nodes: a place that is read is copied or looked at, and `Move` takes the value out. A body owns its lists, so it can be made on any thread and replaced alone.

It is a tree of its own, not types beside the syntax tree: operators, `for`, f-strings, `?` and methods are calls or a few plain nodes there, and MIR should see each meaning once. It has what MIR needs:
- for each use: copy, move, lend or lend for writing; for each call: the declaration and its type arguments, or a trait method with the type it is for;
- std functions that the compiler knows are calls with the id of their `@lang` item. `RcAccess`, `ThreadSpawn` and the like are no nodes of their own;
- from the move check: what is still to drop at each exit and assignment, and which locals need a drop flag;
- `requires`, `checked` marks, what a loop holds still, regions, and the marks of the function.

## Generics, compile time, derives

- **A generic body is checked once,** with its parameters as types that can do what the bounds say. What the language checks only for the types in use (SPEC §6: a copy without `Copy`, `I.Item`, the elements of `Simd`) goes into a list of **needs** of that body. An instance is (declaration, arguments); making one checks the needs, with those of its calls. MIR puts the arguments in when it lowers. Today each copy is checked in full, and generic bodies once more with made-up types: for the KS parser that phase takes 114 ms, all other checks 9 ms (`ksc build --time-report`).
- A branch on a compile-time value stays in the HIR with both sides; the instance picks one.
- **Compile-time evaluation** is an interpreter over HIR and arguments, with the limits of `comptime.rs`. A signature that needs a function has its body checked at that moment; for bodies see "Parallel checking".
- **Derives** make the HIR of a method from the shape, without syntax. The impl is a normal row, marked as derived. A field without the trait is an error at the place Rust gives.

## Moves and loans

They run on **HIR, not on MIR and not while types are checked**, and for a generic body once for each set of answers about its types (below). After the types of a body are known, one walk writes its **access list**: flat, in evaluation order, with branches, loops and exits. Moves, loans and regions are three readers of it. Reasons:
- `access.rs` proves the form for loans and regions, so errors and places can stay the same. MIR has a body for each instance and has lost what a message says.
- Moves inside of the type check need a state to save, merge and roll back, and `match` is checked up to three times. Here the check only notes which bindings a body moves out of; then the `match` lends or takes its value.
- Bodies of closures are in the same list, as the loan check needs them.

**When `T` itself holds a view.** The check asks the types only small questions: is it `Copy`, does it hold a view, can one be written through it, does its drop look through one, is it a lock guard, can a view in A end up in B, can a view in A point into what B owns. While it runs on a generic body, each question about an open type is noted with its answer. An instance answers the noted questions for its own arguments; if a stored run got the same answers, its errors and drops hold, else the check runs again with these types. So the result is the one that Rust gets by checking each copy: nothing wrong is accepted and nothing right is rejected, and most instances share one run. The first run is that for a `T` that owns something and holds no view, or is `Copy` if a bound says so. Loans with conditions in them would need no second run, but an exclusive view ends other loans when it is read, so conditions would also have to say "not". One check for each kind of view is not exact:
- With `T = u8`, a `Str` can point into a `List[T]`; with `T = i64` it cannot. `T` holds no view in either. `let v = pick(xs, s)`, `xs.push(move x)`, then a use of `v` is an error (E0041) for `u8` only.
- Hardest is a `T` that is an exclusive view (`SliceMut[i64]`, `MutElem`): a read of it lends it, so the access list has other steps. So a run includes writing the list.
- Closures that come in from outside are easy: `closures_in` looks only at bodies in this function, others count by their signature. A run for each closure is not needed.

## Checking per function

A result is stored with **what it asked for**: the source of its part, the signature, shape, value or body of a declaration, or a lookup, also one that found nothing. A body depends on the body of another only through compile-time evaluation.

After a change, the parts with new text run again. If the new result is equal to the old one, nothing behind it runs; if not, what asked for it does. So a new body of a normal function makes only itself stale, a new signature its callers, and a new name those that looked for it. Places count from the part, so moved text changes nothing. Facts about the whole program (`cancels`) are collected after the check.

In one run, ids are compared. **To skip tests** between runs, results get a hash made of texts, not ids: a test has the hashes of all bodies, shapes and values it reaches, with compiler and options, and is skipped if they are as in its last good run. A test that makes an `Io` or reaches a C function outside of std always runs.

## Errors

As in the parser: a kind, places, and ids of types and names; text, hint and fixes only in the end. Codes belong to kinds. A wrong type in a head is `ERROR`, which fits everywhere and gives no second error. In a body a statement that fails is left out, and the names that it declares are *broken*: another statement that uses one fails too, without an error. A part that waits for a later job fails the same way and makes the body *open*, so the errors around it are found already. The filters of Rust (one mistake once, order, errors in std) run over kinds. A name with an error hides later errors that name it; Rust compares the words of the message, so there a wrong item called `name` also hides "duplicate name", which KS does not copy. A place in std is never one in a file of the program: its number is `STD_START` or more, and an error there that a use causes moves to the use (`at_declaration`).

## Parallel checking

Rows and lookup maps, signatures and shapes first, on one thread. Then bodies, in rounds: a round checks all bodies known to be needed, and those it reaches first are the next round. During a round everything shared is **read only**, `Names` too: the source has all names already, and those of derives have fixed ids. A body puts new types into a small pool of its own, with a bit in the id. After the round, these go into the shared pool in the order of the parts, and the ids are rewritten. So there are no locks, and the ids and output are the same with any number of threads. A body that needs a compile-time value from a function not yet checked stops, and runs again in the round after that function.

## LLVM directly, or MLIR

**Directly.** A KS program that uses the LLVM-C API through `extern "C"` works today: context, module, function, verify, target machine, object file; linked to C, the function gives the right result. Vector loops, proofs and parallel loops are decided in our MIR, so MLIR would add a second IR, a large dependency and compile time, without a benchmark that needs it. Look at it again for a GPU target, or if a benchmark needs loops to be fused or tiled.

For the codegen stage: `LLVMInitializeNative...` are only in C headers, so call `LLVMInitializeX86...`; a C out-parameter needs a `List` or array, since a local has no address in KS; handles need a dummy `@c` type; `cpp/pgo.cpp` has no C API and stays C++. Tested with `libLLVM-23.dll` on Windows, not linked statically.

## What was taken

- **Zig:** types and values in one pool; dependencies by kind (`src_hash`, `nav_ty`, `nav_val`, `namespace_name` for names not found). Not its locked shards: rounds need no lock.
- **Carbon** (SemIR): flat typed nodes in the order they are checked, types as ids of constants, a generic checked once with a list of what depends on the arguments.
- **rustc:** an equal result stops the spread of a change (red-green). Not its queries for everything: three results for each declaration are enough.
- **Hylo:** one store that gives equal types one identity, with fixed ones for common types; lending or taking in `match`.

## Accidental in `ks_sema`, should go

- Codes and hints found by searching the message (`classify_sema_error`, 90 searches), and control flow by message (`patterns.rs`, `recover.rs`).
- Types as boxed trees; tables by (module, `String`); type arguments as a map from `String`.
- A check for each copy, stand-in types (`generic_bodies.rs`), a second check of the whole program (`bound_calls.rs`).
- Derives and `io: Io` as rewritten syntax, for which each module is cloned.
- Trying a body and rolling back; flags like `first_error_only` and `hide_borrowed_moves`.
- Kinds of nodes for single std functions (`ThreadSpawn`, `RcAccess`, `AddrAccess`, ...); lengths known by the names of methods (`LenEffect::of`), which should be marks in std.

## How each step is compared with Rust

`python bench/sema/run.py compare`, with the inputs of the parser: all .ks files with their modules, the 2,400 programs in tests and docs, and damaged ones. Errors of the prover (E0046 and others from MIR) are left out. A small Rust program writes errors and HIR as text, one in KS the same:
- **Errors:** code, text, hint, place, fixes, order.
- **HIR:** by instance, named by module, path and arguments; KS puts the arguments into its generic body to write it. Locals are numbered by first use. `python bench/sema/run.py hir` has one line for each function without type arguments, each instance and each function of std that the program reaches, and KS says *open* for one that it cannot check yet. Bodies that nothing uses have no HIR; their errors are compared by their bounds (job 12). What the check of moves adds is not in it, and nodes of closures, threads and `Simd` have only a name on the Rust side until their jobs.
- **Types:** `python bench/sema/run.py types`. The Rust side lists each type in the HIR of a program without errors, what is inside of it, its values and the constants of modules. All go into one pool and come back as text. A type of std is there with its row; types of programs have only a number, as the list has no program to enter. Closures and functions that are values are named by the function in Rust's program. Not in the list: values that exist only while compile-time code runs, and `ERROR`.
- **Heads:** `python bench/sema/run.py heads`. The Rust side lists the signature of each function without type arguments and the fields of each type in its HIR; KS finds the row by module and name and writes the same, or *open*. Closures are open.
- **Errors by area:** each part of a file is one area, a function two: its head and its body; std is one more. The KS side says for each area if it is *done* or *open*. An error of Rust that KS lacks must be in an open area; one that KS has must be in Rust, or be hidden there by an earlier one with the same text in an open area. The same error at the same start, but with another end or hint, is different. A program is *same* without open areas, else *open*. *Different* must be 0. A body is *typed* when all is checked in it but for moves and loans (E0010, E0011, E0035, E0040, E0041): Rust stops a statement at such an error, so there, and in an open body with one, an error that only KS has is allowed too, until jobs 19 to 22. A view that is returned but ends with the function (one kind of E0024) is found with the loans, so it is open in a *typed* body as well. An error E0030 in a *typed* body is open: job 15 runs the bodies that constants call. An error in a body that names something of an impl that is not checked yet may be hidden by it, so the body is open.
- Without Rust: a check after an edit gives the same bytes as a new one, and so do 1 and 6 threads.

## Jobs, about 30 minutes each

Each ends with `compare`; behind the colon is what is new in it.

1. `bench/sema`: Rust side writes the errors; KS side loads all modules of a program and says *open* for what it has not checked. Done.
2. Pool of types and values, with its text: every type in Rust's HIR, written and read back, is the same. The Rust side writes only a list of types for this. Done.
3. Declarations, modules, `use`, visibility: errors of names and imports.
   - 3a: rows, lookup, names declared twice or not allowed, all errors of `use` lines, also about private items. Inputs: 4,721 small programs of `use` lines and items, with the modules in `bench/sema/modules`. Done. A `use` line with an attribute stays open until job 25.
   - There is no 3b: `module.name` in types is in 4a, `pub` of fields and methods comes with the bodies (jobs 7 and 11).
4. Signatures, shapes, type expressions: the signature of each function, the fields of each type.
   - 4a: type parameters, names declared twice in a head, type expressions with their errors, signatures and fields. Inputs: 3,676 small programs with errors in types. `python bench/sema/run.py heads` compares with the HIR of Rust. Done, but for what is open: lengths that need evaluation (job 15), bounds, `T.Item` and `Mutex[T]` (job 5), which types C functions can take (job 25), attributes other than a few known ones.
   - 4b: types that contain themselves (E0061), `Copy` and drop as far as they need no impls. Inputs: 2,300 small programs of types in each other. `heads` compares the drops too; for `Copy` the HIR of Rust has no answer. Done. Types with parameters that nothing uses wait for job 12.
5. Traits, impls, coherence, lookup of members: their errors, the impl for each (trait, type) in Rust. With the heads of traits and impls, bounds, `T.Item`, and own `Drop`s for the answers of 4b. Types in the signatures of a trait are errors like those of a generic function, with stand-ins for `Self` and the type parameters (`collect_signatures` in `generic_bodies.rs`), also if another declaration is wrong. A method of an impl has the signature of the trait: `signatures.rs` compares them before any body is checked, one error for each method at the first part that differs, in the order number of type parameters, their bounds, parameters, result. The body of such a method is not checked, and a call of it fails without an error. Types with a constant wait until constants have values.
   - 5a: the maps, which impls are right, and members that are missing or too many. Inputs: 3,936 small programs with impls. Done. The heads of impls with bounds or `comptime` parameters stay open.
   - 5b: signatures of impl methods against those of the trait (`compiler/check/signatures.ks`), the types in the methods of traits, and heads of methods in impls of traits. Both signatures become types of the same pool, those of the trait with the type of the impl for `Self`, so two parts are the same if their ids are. No second form of types is needed as in Rust, only a mode that looks up names and checks nothing else. Inputs: 3,000 small programs. Done. Open: signatures with constants (job 15).
   - 5c: which types have which traits (`compiler/check/bounds.ks`), the bounds of the type arguments of a type, `T.Item` of a type parameter, `Mutex` and `RwLock`, own `Drop` in the answers about drops, and `@derive(Copy)` with its fix (`compiler/copies.ks`). The answers are kept by the ids of the trait and the type. Inputs: 3,000 small programs. Done. Heads with bounds on type parameters outside of traits are checked with their bodies, as in Rust: the errors there depend on the bodies before them.
   - 5d: which method a call means (`compiler/check/lookup.ks`), and what its types are for a type. `heads` compares each method of a trait that a program uses: the module of the impl, whether it is the default one, and its types. Elements that std lends (`__Lent[T]`) have a kind of their own until `T` is known. Done. Which of two methods with the same name a call takes is also compared with the bodies since job 11.
   - 5e: a text for the body of a function (`bench/sema/rust/src/hir_text.rs`), the form of a body in KS (`compiler/check/hir.ks`), and the same text from it. `python bench/sema/run.py hir` compares them. Done; all bodies are open.
6. Bodies 1: literals, locals, operators on primitives, blocks, `if`, `return`: first equal HIR. Also what would quietly do something else, as unused values, unread variables and code that never runs (E0049 to E0056): a statement with such an error fails like any other, so it hides later errors. Inputs: 6,000 small programs. Done. Functions as values with job 14, constants with job 15.
7. Bodies 2: calls, argument marks, `requires` and `checked`, fields, tuples, struct and enum literals (`check/calls.ks`, `check/places.ks`, `check/requires.ks`). Rust checks a value twice where it gives a type argument; here the first check counts if its type is the right one. A condition of `requires` is kept as sums, without a text: that is made when an error needs it. Whether a `checked` argument is one that the function requires something of is looked up after all bodies. Inputs: 6,000 small programs. Done. Open: functions with parameters for types, values or functions (jobs 13 to 15), functions as values, `len()` in a condition (job 11).
8. Bodies 3: places, index, ranges, assignment, casts (`check/casts.ks`). The names of the casts are known names in one block, so a method name gives the kind of cast and the type without its text. An assignment to a variable that nobody has read yet does not count as reading it. Inputs: 6,000 small programs. Done. Open: tables that are constants (job 15).
9. Bodies 4: loops, `defer`, iterators, `?` (`check/loops.ks`). The variable of a loop over an `@soa` list is a name for `list[index]`, looked up only for locals with a bit of their own. Whether a `defer` names an `Io`, and so needs a shield, is read from the nodes that its block made. `@soa` on a type is a known attribute now, so such types are no longer open. Inputs: 6,000 small programs. Done.
10. `match`, patterns, missing and useless arms (`check/matches.ks`). Rust checks the arms with lent parts, and all of them once more if one moves a part away. Here they are checked once: the first move of a part marks the `match`, and those around it whose parts it is in, as taking the value; the move of the value and the names for `_` that own something are added then. Whether the arms cover all values is one walk over the variants with a bit for each; only patterns that look into parts need the matrix of Maranget, which is one flat list of patterns. Inputs: 6,000 small programs. Done.
11. Methods, traits with operators, `-> let` and `-> inout` (`check/methods.ks`), and what a misspelled method was meant to be (`check/similar.ks`). A call of a method is the same check of arguments as that of a function, with the types of the method for the type of the value: they wait on the stack, so there is no list for each call. The type arguments of `T.f(..)` that are not written follow from the type that is needed and the arguments, checked once as in job 7. `a += b` with a trait keeps an index with a call in it, or the place that a function returned, in a local, and only if something could change it. `hir` compares the methods of impls of traits too. Inputs: 6,000 small programs. Done. Open: methods with type, `comptime` or function parameters and those that take an `Io` (jobs 12, 14, 15 and 23), adapters of iterators and fields that are functions (job 14), `Simd` and `Mask` (job 24), `Ptr` (job 25), text (job 17), `Rc`, `Arc`, `Pool`, `Region` and `TaskGroup`, methods of `@soa` lists, tuples over 12 parts, `env.args()`.
12. Generics 1: parameters as types, inferred arguments, bounds. A generic head or body is checked once, with its parameters as types that can do what their bounds say, and `bench/sema` lets Rust do the same (`check_modules_by_bounds`). Inputs: 1,500 small programs. Done. Open: parameters that are functions or values (jobs 14 and 15), `SimdElem`, and what the uses add (job 13).
13. Generics 2: needs, instances, associated types; bodies of std (`check/instances.ks`, `check/raw.ks`). A generic body notes each answer that depends on its parameters. An instance with the same answers takes the body with its types put in; any other, one with a view as argument, and every body of std is checked again. Inputs: 500 small programs. Done. Open: E0024 at a type that a generic head uses with a view, errors of raw pointer methods (job 25), methods of `@soa` lists (job 24).
14. Closures and function types.
15. Compile-time evaluation, constants, `comptime` parameters.
16. Derives and `Copy`.
17. f-strings and `Show`.
18. Access list, compared as text with `access.rs`.
19. Moves and drops: E0011, drops at exits.
20. Loans 1: views, calls, loops. 21. Loans 2: closures, `Rc`, `Pool`, threads.
22. Regions.
23. `par for`, task groups, `Sendable`, `Io` rules. 24. `vector for`, `Simd`, `@soa`.
25. `unsafe`, C functions, attributes, `@reference`, `@multiversion`. No body is *open* now.
26. Errors: filters, similar names, fixes; damaged programs all the same.
27. Dependencies and checking again after an edit. 28. Rounds on several threads.
29. Race with Rust, and the slowest parts made faster.

By lines of Rust for each job of the parser this would be about 40 jobs; 30 counts on what goes away. Jobs 13, 14, 20 and 21 are the ones most likely to need two.
