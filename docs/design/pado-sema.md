# The type checker in `compiler/check/`

From the trees of `parse/` to typed code for MIR, with all errors but those of the prover and of waits. `pado-compiler.md` has the form of the tree it reads.

## The files

| Files | What they do |
|---|---|
| `decls.pa` | Rows for all declarations, names declared twice, `use` lines |
| `types.pa`, `abilities.pa`, `sizes.pa`, `copies.pa` | The pool of types and values, what is known about a type, types that contain themselves (E0061), `@derive(Copy)` |
| `heads.pa`, `head_errors.pa`, `type_exprs.pa`, `substs.pa` | The types in heads, and their errors |
| `impls.pa`, `coherence.pa`, `signatures.pa`, `bounds.pa`, `arg_bounds.pa`, `lookup.pa` | Which impls there are, methods against their trait, bounds, which method a call means |
| `mod.pa`, `exprs.pa`, `stmts.pa`, `calls.pa`, `methods.pa`, `operators.pa`, `places.pa`, `casts.pa`, `loops.pa`, `matches.pa`, `requires.pa` | Bodies |
| `mistakes.pa`, `similar.pa`, `hints.pa` | What is right but surely not meant (E0049 to E0056), what a misspelled name was meant to be, hints for faster code |
| `instances.pa`, `std_bodies.pa`, `by_bounds.pa`, `same.pa`, `raw.pa`, `inside.pa` | Generic bodies, their instances (E0064), bodies of std, and all of these for a test |
| `closures.pa`, `callables.pa`, `iters.pa`, `formats.pa`, `derived.pa`, `derived_data.pa` | Closures and function values, adapters, f-strings, derives |
| `early.pa`, `machine.pa`, `numbers.pa`, `values.pa` | Code at compile time, constants, `comptime` parameters |
| `access.pa`, `views.pa`, `moves.pa`, `loans.pa`, `loan_calls.pa`, `reach.pa`, `regions.pa` | Moves, loans, regions (below) |
| `spawn.pa`, `locks.pa`, `addresses.pa`, `parallel.pa`, `iter_index.pa` | Threads, tasks, locks, `par for` |
| `lanes.pa`, `lane_reports.pa`, `vector_loops.pa`, `columns.pa`, `column_bodies.pa` | `Simd`, `vector for`, `@soa` |
| `attributes.pa`, `c_calls.pa`, `references.pa` | Attributes, C functions, `@reference` |
| `reports.pa`, `shown_types.pa` | The text of errors |
| `program.pa`, `edits.pa`, `rounds.pa`, `hidden.pa` | A whole program, checking again after an edit, threads, what only the compiler calls |

## Tables

- **Types and values** (`types.pa`): one pool, each type or compile-time value once, as a `u32` id with a kind, two numbers and a list `extra`. Equal types have equal ids, so comparing and hashing cost nothing. Fixed ids for the primitives, `()`, `Never` and `ERROR`. Values are in the same pool because they are arguments of types (`Array[T, 4]`). The comments of `types.pa` have the layout.
- A `type` or `enum` with arguments is (declaration, arguments). Type parameters (owner, number) and `T.Item` are types too, so a generic body has real types.
- **What is known about a type** (`Copy`, does it hold a view, and the other answers for the loan check) are lists beside the pool with one entry for each id, filled when something asks (`abilities.pa`). An answer can also be *impls*: only the lookup of impls can say (an own `Drop`, a bound). The pool itself never needs a declaration.
- **Declarations** (`decls.pa`): one row for each part of the tree: kind, flags, name, file, owner. The number of a row is the first of its file plus the number of the part. Files of std come first, so their rows are the same in every program; rows, files and modules have numbers of types of their own (`base/ids.pa`), and the lists of them are `Table`s; `parse_part` keeps the parts and so the rows. After a full parse, rows are matched again by owner, kind, name and head, so that ids stay. A row has up to three results, each with a state *new*, *running* or *done*: **signature**, **shape** (fields, variants, `Copy`, drop) and **body**. To ask for one that is *running* is the error for a cycle.
- **Heads** (`heads.pa`): the types in the head of a row are a list of ids: of a function the result and the parameters, of a type its fields, of an impl its `Self`, of a constant its type. The list is made when something asks for it, with the parameters of the row as types; `replaced` puts arguments in. Beside *right* and *wrong* a head can be *no views*, right for all arguments that hold no view, *needs*, right as it is written but not yet checked for all arguments, and *open*, where a check is still missing. A head ends at its first error, so nothing behind an open check is reported.
- **Sizes** (`sizes.pa`): a type with its arguments is *made* where its name is written, with all that its fields need, and all new ones are then checked for one that contains itself (E0061). Which cycle is found first, and which errors behind it are lost, depends on this order, so it is the same in both compilers. Nothing is made for a row with parameters.
- **Lookup:** one map each for (module, name), (type, member) and (trait, *head* of the type) to its impl (`impls.pa`). A head is the row of a type or a number for each built-in one: an impl is for all arguments, so there are no blanket impls. The same map has the members of traits and of their impls by row and name, and one more has the methods of all traits by name. A type that derives a trait is in the map with its own row. Coherence is checked where an impl goes in (`coherence.pa`), before the types in heads. All of std is entered like a program, its bodies are checked only when something reaches them. To read and parse std takes less than 10 ms in each run, so there is no index of it.

## Typed output (HIR)

One `Body` for each function part, with its closures: flat `@soa` nodes, children first, with kind, `a`, `b`, type and place (first and last token, counted from the part), then `extra` and the locals (`compiler/check/body/hir.pa`). The fields of a literal stand in the order of the declaration, and their numbers say in which order they run. A place and the value in it are the same nodes: a place that is read is copied or looked at, and `Move` takes the value out. A body owns its lists, so it can be made on any thread and replaced alone.

It is a tree of its own, not types beside the syntax tree: operators, `for`, f-strings, `?` and methods are calls or a few plain nodes there, and MIR should see each meaning once. It has what MIR needs:
- for each use: copy, move, lend or lend for writing; for each call: the declaration and its type arguments, or a trait method with the type it is for;
- std functions that the compiler knows are calls with the id of their `@lang` item. A closure on what an `Rc` or a `Pool` holds is one form (`Op.Inside`), and so is the start of a thread or a task (`Op.Spawn`);
- `requires`, `checked` marks, what a loop holds still, regions, and the marks of the function.

## Generics, compile time, derives

- **A generic body is checked once,** with its parameters as types that can do what the bounds say. It notes each answer that depends on its parameters. An instance with the same answers takes the body with its types put in; any other, one with a view as argument, is checked again, and so is a function for each function or value that it gets as a parameter. What the language checks only for the types in use (SPEC §6: a copy without `Copy`, `I.Item`, the elements of `Simd`) is a list of *needs* of the body, which each instance checks.
- **A line that prints a type parameter** has no code of its own, so such an instance is always checked again. A body with `T: SimdElem` is checked with each of the ten types.
- **Compile-time evaluation** (`machine.pa`) runs the typed code as it is, on a stack of numbers, with fixed limits. A value that is known is a value of the pool, like a type, so equal values have one id. A `comptime n: T` parameter is one more type parameter whose argument is such a value.
- **Derives** are made as typed code directly, without syntax, for each type that uses them. The impl is a normal row, marked as derived. An error in one is a missing trait of a part, found by asking for the traits of the parts in the order of the attribute. The methods of `Encode` and `Decode` have the format as a parameter, so at the attribute only the parts are looked at, and the bodies are made for the formats in use: calls of the functions at the end of `std/data.pa`.
- **`match`:** the arms are checked once. The first move of a part marks the `match`, and those around it whose parts it is in, as taking the value. Whether the arms cover all values is one walk over the variants; only patterns that look into parts need the matrix of Maranget.

## Moves and loans

They run on **the typed code, not on MIR and not while types are checked**, and for a generic body once for each set of answers about its types (below). After the types of a body are known, one walk writes its **access list**: flat, in evaluation order, with branches, loops and exits. Moves, loans and regions are three readers of it. Reasons:
- MIR has a body for each instance and has lost what a message says.
- Moves inside of the type check need a state to save, merge and roll back, and `match` is checked up to three times. Here the check only notes which bindings a body moves out of; then the `match` lends or takes its value.
- Bodies of closures are in the same list, as the loan check needs them.

**When `T` itself holds a view.** The check asks the types only small questions: is it `Copy`, does it hold a view, can one be written through it, does its drop look through one, is it a lock guard, can a view in A end up in B, can a view in A point into what B owns. While it runs on a generic body, each question about an open type is noted with its answer. An instance answers the noted questions for its own arguments; if a stored run got the same answers, its errors and drops hold, else the check runs again with these types. So the result is the one that Rust gets by checking each copy: nothing wrong is accepted and nothing right is rejected, and most instances share one run. The first run is that for a `T` that owns something and holds no view, or is `Copy` if a bound says so. One check for each kind of view would not be exact:
- With `T = u8`, a `Str` can point into a `List[T]`; with `T = i64` it cannot. `T` holds no view in either. `let v = pick(xs, s)`, `xs.push(move x)`, then a use of `v` is an error (E0041) for `u8` only.
- Hardest is a `T` that is an exclusive view (`SliceMut[i64]`, `MutElem`): a read of it lends it, so the access list has other steps. So a run includes writing the list.
- Closures that come in from outside are easy: `closures_in` looks only at bodies in this function, others count by their signature. A run for each closure is not needed.

**Reading the list.** `moves.pa` reads it from front to back with a small list of the paths that have moved; branches join, and a loop is read again until nothing new moves. In `loans.pa` the state is one sorted list of facts, "this holder has this loan, which ended here or not". An ended loan is an error only when it is used, so there is no search for later uses. `regions.pa` makes one graph for each function that opens a region: what the region reaches may point into it, and the order of the statements plays no part. The body of a `par for` is a function that runs one round; what two rounds may not do to the same thing is read from a log that the loan check keeps of the captured variables.

## After an edit, and with threads

- **After an edit** (`edits.pa`, `program.pa`): what a body asked for is not logged. Its names and the rows in its typed code say it, so a check from the start pays nothing. If only bodies changed, these are checked in their places. Else the heads are checked again in one pass, the rows are matched with the old ones, type ids stay, and marks go from each changed head to the heads that use it; a body without a mark is taken over. A body with an error, or one that ran code at compile time that is not plain, is always checked again, because its messages can depend on the whole program. Places count from the part, so moved text changes nothing. The result is that of a check from the start, to the byte.
- **Threads** (`rounds.pa`): all bodies of the program are one round, and the bodies of std that are instances one for each step from caller to callee. In a round shared data is only read, without locks: each thread has a copy of the heads and a pool of its own. After it one thread takes over, in the order of a check without threads, each body whose check left nothing else behind, and checks the others itself, so every error comes from that thread. A program with fewer than 256 functions to check starts no threads.

## Errors

As in the parser: a kind, places, and ids of types and names; text, hint and fixes only in the end (`reports.pa`). Codes belong to kinds. A wrong type in a head is `ERROR`, which fits everywhere and gives no second error. In a body a statement that fails is left out, and the names that it declares are *broken*: another statement that uses one fails too, without an error. The filters (one mistake once, order, errors in std) run over kinds. A place in std is never one in a file of the program: its number is `STD_START` or more, and an error there that a use causes moves to the use (`at_declaration`). What this compiler cannot decide is *open* and an error of its own, "this compiler cannot check `X` yet".

## MLIR

Not used: vector loops, proofs and parallel loops are decided in our MIR, so MLIR would add a second IR, a large dependency and compile time. Look at it again for a GPU target, or if a benchmark needs loops to be fused or tiled.

## What was taken

- **Zig:** types and values in one pool. Not its locked shards: rounds need no lock.
- **Carbon** (SemIR): flat typed nodes in the order they are checked, types as ids of constants, a generic checked once with a list of what depends on the arguments.
- **rustc:** an equal result stops the spread of a change. Not its queries for everything.
- **Hylo:** one store that gives equal types one identity; lending or taking in `match`.
