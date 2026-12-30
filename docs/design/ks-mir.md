# MIR and the prover in `compiler/`

What lies between the typed code (`check/hir.ks`, see `ks-sema.md`) and code generation (`ks-codegen.md`): `mir/`, `prove/` and `finish/`. It is a design of its own, not a port of `crates/ks_mir`. Which programs the prover accepts, its errors and what a program does are the same in both compilers; the form of MIR and the order of the passes are not.

The order, in `finish/middle.ks`: lower, `seal`, drops; summaries of all functions; then for each unit verify, prove, check the proofs, finish, and verify again.

## Form

**A unit** is one function. The closures and `par for` kernels of a `hir.Body` are units of their own right behind that of the body (`Program.works`), but all of them are made, proven, kept and thrown away together, because the prover brings facts from the outer body into the inner ones. The number of a closure as a function is its type; that of a kernel, or of the function that joins two parts of a loop, is `INNER` and its place in `Program.inners`.

**Lists of a function**, flat and `@soa`, with ids of 4 bytes:
- `Ins`: op, flags (`@fast_math`, `checked`, a cold side), three operands `a` `b` `c`, and the node of the typed code it comes from. It has no type: that is the one of its target. The node gives the place for errors, stops and debug info, so there is no span. What does not fit is in `extra`. An assignment is the op of its value with the target in `a`: there is no pair of statement and value.
- `Place`: a local and a path. A path is (path before it, kind, number), each one there once in a unit, by way of a small hash table. So two places are the same if their ids are, and "is a part of" goes up one list. Rust compares lists of steps in every pass.
- `Operand`: a place to copy, a place to move, a constant, or a place lent as `inout`, told apart by the two highest bits. A literal of an array or a struct with only constants in it is one constant if it is large.
- `Block`: first instruction and one behind the last, which is always the end of the block: jump, switch, check, call, drop, return, stop. Its targets are in `extra`. A *check* is the condition in front of a call with `checked` arguments: Rust has a switch and a block that stops for it.
- `Local`: type, flags and the variable it comes from. Its number is its place in the order of the prover (see "Order of terms").

It is not SSA. LLVM makes SSA out of locals better than we would, and the prover is about locals: phis would change what it finds.

**Blocks are put in order once.** Lowering writes them as it meets them, each in one piece. `seal` then copies the instructions so that each block is one range and the ids are in reverse postorder. It leaves out blocks that nothing reaches and jumps to jumps, and writes predecessors and loops. After that "comes later" is a comparison, and no pass makes a `Cfg` of its own, as in Rust.

**Types are numbers in a table of the function**, not ids of the pool: `types[7]` is `List[T]`. The same goes for the functions it calls. So an instance is (code, table of types, table of callees), and code is shared without a copy.

## One MIR for many instances

The first instance of a function is lowered. Another one shares its code (`share.ks`) if both have the same typed code, node by node, and each type of the first one always stands for the same type of the other, for which lowering does the same: whether it has something to drop and in which parts, whether it is passed by pointer, whether it is a number, `bool` or `()`, how a function takes its arguments. Then only the tables of types and functions are new. It tries the last four bodies of the function that were lowered. All units of a body are shared or none; one with a `par for` never is.

This is not the first plan, which was a MIR for the form of a body with type parameters in it. That needs an answer for types with parameters to each question that lowering asks, and a question that is forgotten makes instances wrong. Two instances have only known types, so the facts that lowering reads are compared as they are. It also works for `Copy` types, for which sema has no form. Rejected as before: one MIR with the types put in at the end in all cases, as in rustc, because then an open goal in a form would be an error in programs that Rust accepts.

**For the prover** the instances that share code are not the same yet: the range of an integer and the most elements of a list depend on the type. It can take over what it proved only for one with the same answers there, and else proves it again. So sharing can only save work. Two entries in the table of an instance can be the same type: compare the types, never their numbers in the table.

Also: a summary belongs to an instance and not to its code, since two that share it call different functions. Whatever goes through all code has to go through the units, as several have the same instructions. Units that share code are in the lists of one thread. A unit whose tables would have a type or function twice does not share, or sharing would show in the bytes.

## Lowering

Out of the typed code in one walk, in the order in which the program runs (`lower.ks`, `exprs.ks`, `stmts.ks`, `calls.ks`, `matches.ks`). What must not get lost:
- **Order of evaluation.** An operand that a later one may change is read at once. Programs were wrong without it (`40b7a43`).
- **`x[i] = f()`** checks `i` first, and the left side of an operator is checked before the right side is read. The prover relies on it.
- **A `match` is one switch** for its first test, however many arms there are. Tests of nested patterns are a chain behind it. LLVM made slow code of long chains. `seal` turns `state = C` in front of a loop's `match` into a jump to the arm (`jumps.ks`).
- **`vector for`** becomes a loop over lanes and one for the rest. `Lanes` is one instruction in front of the main loop, so the prover does not have to recognize it. Which numbers of lanes a loop can have is in `WIDTHS` in `check/vector_loops.ks`.
- **`@soa`:** an element has no address, so each field is an access, and only the first one that is not `()` is checked. `columns.ks` makes the methods of such lists, column by column.
- **`par for`, threads, tasks, `Inside`** (closures on what an `Rc` or a `Pool` holds) are one instruction each. A kernel gets its loop from `low` to `high` here. A list of atomics or locks that it captures is copied into it, others are not: that made a sparse matrix product 1.3 times slower.
- Constants are folded and jumps to jumps left out while instructions are written.
- `check/hidden.ks` adds the functions that only the compiler calls: drops of the types of std, what starts threads and loops, the allocator.

**Drops** (`drops.ks`, `cleanups.ks`). The typed code has the moves, but not the drops. Lowering writes a `Drop` for each variable at each exit. A walk over the finished blocks finds what may still be there: all, nothing, some parts, or "on some ways", and only the last one gets a flag. This is rustc's drop elaboration. A value of which a part is there only on some ways cannot occur: `check/moves.ks` makes that an error. Flags stand behind all other locals, so they do not change the order of terms. Each type with something to drop has one function for it, a unit like any other.

## Summaries

`mir/summaries.ks`: what others may know about a function without its body. Each mark says that it *may* do something, so nothing known is all marks, and more marks are never wrong. For each parameter: a list in it changes its length; its own memory is written; the elements of a list in it go to another list. For the function: it waits; it starts something that waits; it does more than read. `group` is its number in the graph of calls, callees first: a callee can come back to its caller only if both have the same one. The size is the number of instructions.

A walk over each unit writes what it does itself, and a link for each thing that depends on a callee. Marks go along the links, callees first, until nothing changes, so no body is read twice. Closures in boxes, functions that C can call, and what threads and tasks run are three nodes of their own in the graph. A summary says that a length may change, not how; what std promises, such as that `Deque.reserve` keeps the length, is in `prove/promises.ks`.

`mir/alias.ks` says from them what may be `noalias` and `readonly` and which lists stay apart. No `let` parameter is `noalias` if a closure among them changes what it captured, as one call may get it twice (`09ef2ee`); nothing is where a type has a view, a raw pointer or a cell in it. The columns of an `@soa` list in a field are not told apart; `imgproc` may gain from it.

## The prover

**It has to accept all that the Rust one accepts,** with the same errors in the set of `proven_set.rs` (decided by J). So sources of facts, steps, limits and fuel are the same. SPEC §7.1 says that anything beyond the set can depend on the code around it.

**Terms** are numbers of one key of 8 bytes: kind, the local, and the second local or the path. **Sums** of terms (`a - b`) are there once in a function, as an id with a short list of (term, factor). So a fact is (sum, most, reason), and a state is a list of them, sorted by the terms: the median has 3, so it is searched from the front, and by halves above 16. The bounds are `i128` as in Rust, since factors go up to 2^40 in a goal.

- Two states meet by one walk over both lists. If the lists are the same object, there is nothing to do.
- All states of a function lie behind each other in one list of the thread. A state is a range in it, a new one is written behind the last, and all are gone at the end of the function. Rust copies trees with an `Arc` for each sum.
- The reason is an id into a list of steps. Steps are written only once and point to earlier ones; a proof is read out of them only for a goal that needs it.
- Facts under a flag, known flags, open sums and equal expressions are four more lists of the same kind, mostly empty.
- A bit for each term says which sums have it, so that an assignment to a local that is in no fact costs one test.

**Order of terms.** The search takes one term after the other until its fuel is gone, so the order decides whether a hard goal is found. It is the one of Rust: by kind, then by local, and locals in the order in which Rust makes them: result, parameters, variables of the program, then temporaries as they are evaluated. Lowering makes them in this order, so the number of a local says it, and there is no rank beside it. For that it also has to know the hidden variables that sema of Rust makes, for `f().x` and for the range of a `for`: they stand between those of the program, where the first use is. It also orders the facts in the text of an error. With other orders, a few right programs of thousands lost proofs, and none gained one.

**Large functions.** The work grows with blocks times facts. Four things keep it small: only locals that an index can depend on are followed (as in Rust); a dead local leaves the state at the end of the block; blocks are taken in reverse postorder with one bit each for "again"; and a function without goals is not looked at. The limits are far away: the largest function needs 1.3% of `MAX_WORK`, which grows by 1,000 for each block. The start of a loop is left for last, so that a `match` with thousands of arms does not use it up.

**The check of proofs** (`prove/check_proofs.ks`) shares only the terms and the effect of one instruction with the search. It walks each block once and does not search: what was derived where ways meet was written down with its steps. Only if the last round of `solve` made those steps out of date does it ask the search for new ones, which it checks like all others. It takes about 15% of the time of the prover. It cannot see a mistake in what both sides share: what an instruction does to the facts, what a goal has to say (`about`, `compared_fact`), what is given to a kernel or closure (`entry.ks`), summaries and promises.

**The verifier** (`mir/verify.ks`) looks at the form of a unit: blocks, places, types. Both run in every build, on each unit before and after `finish/`. What they find is an error of the compiler, E0006 "the MIR of `f` is wrong", and nothing is built.

**To know when you change it:**
- A fact that is checked right before a call is no goal of the call, also when that check is proven.
- `goals`, `proofs` and `given` belong to the unit that was proven last. Whoever needs them later has to copy them.
- The units of a function are proven in order, as `Passed` gives a kernel or closure what holds where it starts.
- Some rules can be broken without any program showing it, as something else also guards them: the pointer and shared captures in `enter_closure` and `drop_changed`, `starts_at_zero`, the `inout` captures of kernels, constants that differ between two starts of one kernel, `keep_unchanged`, the function in `is_checked_before`, and one bound of `Lanes`. Look at them again if what guards them changes.
- In `bench/mir/programs/prove_*.ks` the name of a function says what the prover has to find: `yes_` all, `no_` nothing, `half_` half. `wrong_*.ks` have errors.

**Rejected: ABCD.** It walks a graph over an extended SSA form for one check at a time. That is less work, but it finds other proofs: facts under a flag, products and sums of three numbers have no place in its graph.

**Errors** (`unproven.ks`, `errors.ks`): what is missing and what is known, for E0046 and E0048. With other errors in a program, only functions count that reach none of them.

## Behind the proofs

`finish/finish.ks` turns a proven unit into the one for codegen. A unit without a change is given back as it is.
- `marks.ks` takes checks away, only for proofs that were accepted. An index of an array with a deep proof keeps its compare, as LLVM needs it to count the turns of a loop.
- `copies.ks` copies a loop nest without its checks behind one check of the largest indices. It matters only for `checked` accesses. The copy is sealed, proven and checked again, and rests on the condition in front of it (`Copies.guard`); nothing proves that this condition is enough. The errors are found before.
- `meets.ks` writes how often a loop runs whose two indices meet, as a compare, so that LLVM unrolls it (fannkuch-redux 0.90x without). `var (lo, hi) = (0, k)` and an index that says `checked` are not seen by it.
- `regions.ks`: a `region` in a loop keeps its memory, but not if the loop can come back to this function while the region is closed: each level would hold memory.
- `waits.ks` finds the errors of waits (E0058 to E0060, and E0043 where a value ends), only if there is no other error. `frames.ks` says for codegen where a function waits, what has to survive each place and which locals need an address there.
- `base_cases.ks` puts the base case of a recursion where the function calls itself. **It is off** (`Middle.peels`), as the pass of LLVM in C++ does better for binary-trees: LLVM turns `1 + f(a) + f(b)` into a loop with a sum, but not once a base case is in it, and the pass runs after that. A backend without LLVM would need it, and that loop first.

## After an edit, and with threads

A function and what is in it are one group. `Body.made` says which group a body was made to, so sema decides what is new and no text is compared. A group is lowered again if its body was checked again, and proven again if its MIR is new or if a summary, a `requires` or a type that it asked for says something else. Which marks follow from the walks is found from the start each time; that takes most of the time after an edit. The lists only grow, and once they are twice as long as after the last whole run, all is made from the start. The result is equal to one from the start, to the byte.

Threads take the largest group that is left, write into lists of their own, and what they wrote stays there: codegen reads it where it is. What all read is only read, after all of them are done, so there are no locks. One thread puts the groups together in the order of the program, so neither the number of threads nor their speed shows in the result. Each thread has one set of lists for lowering, states, steps and terms, which are emptied and never freed.

## What was taken

- **rustc:** drop elaboration with its four kinds, places as a local with a path. Not its dataflow framework: one loop over blocks in reverse postorder is 20 lines.
- **Zig:** AIR as flat lists with an `extra`; `Liveness` as bits beside the code. Not its order without blocks: the prover needs places where ways meet.
- **Cranelift:** rules applied once, when an instruction is made. Not the e-graph: it solves the order of passes that rewrite pure code, which is LLVM's work here.
- **Swift SIL:** a move, a lend and a drop are different instructions, and the verifier knows them. Not ownership on SSA values.

## Comparing with the Rust compiler

`bench/mir/run.py` holds proofs, errors, summaries, facts about aliases, places of waits and whole programs against Rust, and results after edits and with threads against those from the start. Its helper in Rust does not compile now (`docs/HANDOFF.md`), so today only `bench/code/run.py programs` and the test suite compare. In that helper `LEVEL` turns off later rules of the Rust prover (`Cx::level` in `crates/ks_mir/src/passes`): 12 has terms, states, conditions, copies and lengths; 13 arithmetic, casts, masks and facts under a flag; 14 loops; 15 products, sums over two loops and divisions; 16 `requires`, kernels and closures; 17 copies of loops and `state_machine`.
