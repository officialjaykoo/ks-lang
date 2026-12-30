# Design of MIR and the prover in `compiler/`

A new design, not a port of `crates/ks_mir` (16,600 lines). What must be the same as in Rust: which programs the prover accepts, its errors, and what the program does. The form of MIR, the order of the passes and the numbers of blocks may differ. Jobs 1 to 16 are built, in `compiler/mir/` and `compiler/prove/`; the rest is a plan. It reads the typed code in `compiler/check/hir.ks`; `docs/design/ks-sema.md` says how that is made.

## Measured first

With throwaway changes in a copy of the Rust compiler at `ccae44c`. "52,000 lines" is the generated program of the sema race, "the compiler" is `bench/sema/new.ks` with all of `compiler/`.

| Question | Answer | What follows |
|---|---|---|
| Does the order of locals decide what is proven? | **Yes.** With the locals compared in three other orders, 2 or 3 of 3,672 right programs lost proofs each time: `examples/imgproc` and one from the tests always, `bench/graph-bfs` once. None gained one. | Locals are numbered as in Rust: see "Order of terms". |
| How large are the states? | At a block 41 facts at most, in half of the functions no more than 3; the longest fact has 4 terms. The most work was 1.3% of `MAX_WORK`. No function gave up or came to 512 facts. | Short sorted lists, no matrices. The limits are far away and stay as they are. |
| How many functions need the prover? | 1,732 of 17,845 in 52,000 lines, 1,118 of 5,487 in the compiler. | Ask for goals before anything is set up. |
| How much MIR is there more than once? | Of the 13,334 functions in 52,000 lines that share their source with another one, 2,776 are different but for types. All statements: 591,000, of which 283,000 are left. In the compiler 279,000 and 204,000. | One MIR for each form, not for each instance. |
| Where does the time go? | 52,000 lines on one thread: 1,095 to 1,175 ms and 354 to 456 ms for the verifier. Of the first, lowering 315, prover and copies of loops 457, `alias` 84. The compiler: 3.5 to 4.3 s and 3.5 s, of which **3.1 s are `exclusive_lists` alone**. | Facts about the program are found from callee to caller, not by reading all bodies again until nothing changes. |
| Does the base case work before LLVM? | binary-trees, depth 19, best of 9: 116.4 ms without, 96.4 with the LLVM pass, 96.1 written by hand in the source. `fib` written by hand without a condition takes 1.43 times as long. | It can move to MIR, but only with its conditions. |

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

For all inputs, 27,616 of 180,378 functions share their code: 2.23 million instructions, and 3.01 million without it. In the compiler 2,196 of 5,742.

**For the prover** the instances that share code are not the same yet: the range of an integer and the most elements of a list depend on the type. It can take over what it proved only for one with the same answers there, and else proves it again. So sharing can only save work. Two entries in the table of an instance can be the same type: compare the types, never their numbers in the table.

## What sema leaves open

| What | Made by | How |
|---|---|---|
| Drops at exits and assignments (done) | MIR | The typed code has the moves, but not the drops. Lowering writes a `Drop` for each variable at each exit. A walk over the finished blocks then finds what may still be there: all, nothing, some parts, or "on some ways", and only the last one gets a flag. This is rustc's drop elaboration. A value of which only a *part* is there on some ways cannot occur: `moves.ks` makes that an error. Sema stays as it is, and its bodies can be taken over without a second list. |
| Drop code of a type, `__ptr_drop_in_place` | MIR | One function for each type with something to drop, like any other in MIR. So the checks for waiting (E0060) and aliasing see what a drop does without a special case. Small ones have a mark that they are to be inlined, with the limits of `drop.rs`: written out everywhere, they doubled with each level of types. |
| Methods of `@soa` lists | MIR (`columns.ks`) | Built from the list of columns: grow once, then one read, write or move for each column. In source this would need a loop over fields, which the language does not have. Rust makes 1,300 lines of typed code for it. |
| `SortColumns` | MIR | The loop for the keys, and the calls of the functions that sema has already picked. The sorts themselves are normal bodies of std. |
| Body of a `par for` | MIR | Sema's kernel runs one round. MIR puts the loop from `low` to `high` around it, and the function that takes the captures out of memory. A list of atomics or locks is copied there, as in `push_captures`: otherwise its pointer is loaded in each round. Other lists are not, since that made a sparse matrix product 1.3 times slower. |
| Start of threads and tasks | MIR | A function that takes the captures, runs the closure, gives away the result with the functions of `cells.ks`. |
| Frames of functions that wait | Codegen | MIR says where a function waits and what it still needs then. Offsets need sizes. |
| Channels, `Condvar`, the scheduler | std | They are bodies of std already, on top of atomics and `TaskPark`. |
| Allocator, slow way of a mutex, printing | Codegen | Rust writes them as LLVM code by hand (3,300 lines). Better as KS in std; question 4. |

## Lowering

Out of the typed code in one walk, in the order in which the program runs. What must not get lost:
- **Order of evaluation.** An operand that a later one may change is read at once (`order.rs`). Programs were wrong without it (`40b7a43`).
- **`x[i] = f()`** checks and holds as in Rust, and the left side of an operator is checked before the right side is read. The prover relies on it (`Facts::passed`).
- **A `match` is one switch** for its first test, however many arms there are. Rust writes one test after the other and joins more than 64 of them at the end (`switches.rs`), because LLVM made slow code of long chains. The prover learns only from a `bool`, so it loses nothing. Tests of nested patterns stay a chain behind the switch.
- **`vector for`** becomes a loop over lanes and one for the rest here, as in Rust. The six instructions in front of the main loop are one op, `Lanes`, so the prover does not have to recognize them (`facts/loops.rs`, `stride`).
- Constants are folded, and jumps to jumps left out, while instructions are written. There is no pass for it.

## The passes of Rust

| Rust | Lines | Here | Why it is there, and what must stay |
|---|---|---|---|
| `soa` | 182 | in lowering | An element has no address, so each field is an access. Only the first field that is not `()` is checked, and an access to a `()` still checks its index (`4bb5207`). |
| `state_machine` | 318 | merged into `seal` | `state = C` and then the loop's `match`: jump to the arm. For the JSON parser. With one switch for a `match` this is one look at the target of a jump. |
| `switches` | 118 | dropped | See above. |
| `cfg` | 108 | in `seal` | |
| `par` | 267 | split | A capture that is the same constant at each start is that constant in the kernel, which gives inner loops a known length. A unit has the kernels, so it is a step before proving. The waves of functions are gone. |
| `lengths` | 84 | summary | A function that gets a list as `inout` keeps its length. |
| `facts` | 3,000 | prover | |
| `bounds` | 1,207 | prover, and `proofs.ks` for the check | |
| `unproven` | 621 | split | The goals are those of the prover: one walk instead of two. Only the words for errors are left. |
| `versioning` | 517 | kept | A copy of a loop nest without checks behind one check of the largest indices. It matters only for `checked` accesses, as all others are proven. It is never a proof: the copies are made after the errors. |
| `alias` | 571 | summary, and facts for each instance | `noalias`, `readonly`, lists that stay apart (`struct-buffers`). Must stay: no `noalias` on any `let` parameter if a closure among them changes what it captured, as one call may get it twice (`09ef2ee`); none where a type has a view, a raw pointer or a cell in it. |
| `regions` | 412 | kept | A `region` in a loop keeps its memory (binary-trees). Not if the loop can come back to this function while the region is closed: each level would hold memory. The question is one bit in the summary. |
| `drops` | 194 | merged into the walk over drops | Which drops can run, for E0060. The iterator of a `for` is empty after its `None`. |
| `suspend` | 602 | kept | E0058 to E0060, and what lives across a wait. Whether a function waits is a summary. |
| `in_place` | 664 | with codegen, for each instance | Large values are made where they end up. It needs sizes. Two wrong uses of shared memory were found by generated programs (`387b473`): their rules move over with their tests. It can use the liveness of `suspend`. |
| `base_cases.cpp` | 213 | stays, and most of it in MIR too (job 20) | See below. |
| `verify` | 483 | kept | Blocks, places and types only in the tests of the compiler; proofs always, because SPEC §7.1 promises it. |

Left are, in this order: lower, `seal`, drops, constants of kernels; then summaries; then prove, check the proofs, copy loops, regions, waits, base cases.

**Summaries** (`mir/summaries.ks`) are what others may know about a function without its body. Each mark says that it *may* do something, so nothing known is all marks, and more marks are never wrong. For each parameter: a list in it changes its length; its own memory is written; the elements of a list in it go to another list. For the function: it waits; it starts something that waits; it does more than read. `group` is its number in the graph of calls, callees first: a callee can come back to its caller only if both have the same one. The size is the number of instructions of the unit. A walk over each unit writes what it does itself, and a link for each thing that depends on a callee; marks go along the links, callees first, until nothing changes, so no body is read twice. Closures in boxes, functions that C can call, and what threads and tasks run are three nodes of their own in the graph. `Summaries.wrong` checks one unit against the marks of all others. It uses the same walk, so it finds a mark that is lost on the way, not a mistake in the walk itself; that is what the comparison with Rust is for.

## The prover

**Its power is frozen.** Same sources of facts, same steps, same limits, same fuel. Only the form is new.

**Terms** are numbers of one key of 8 bytes: kind, the local, and the second local or the path. **Sums** of terms (`a - b`) are there once in a function, as an id with a short list of (term, factor). So a fact is (sum, most, reason), and a state is a list of them, sorted by the terms: the median has 3, so it is searched from the front, and by halves above 16. The bounds are `i128` as in Rust, since factors go up to 2^40 in a goal.

- Two states meet by one walk over both lists. If the lists are the same object, there is nothing to do.
- All states of a function lie behind each other in one list of the thread. A state is a range in it, a new one is written behind the last, and all are gone at the end of the function. Rust copies trees with an `Arc` for each sum.
- The reason is an id into a list of steps. Steps are written only once and point to earlier ones; a proof is read out of them only for a goal that needs it. So the 2.9 million steps of work for 52,000 lines make no proofs that nobody reads.
- Facts under a flag, known flags, open sums and equal expressions are four more lists of the same kind, mostly empty.
- A bit for each term says which sums have it, so that an assignment to a local that is in no fact costs one test.

**Order of terms.** The search takes one term after the other until its fuel is gone, so the order decides whether a hard goal is found. It is the one of Rust: by kind, then by local, and locals in the order in which Rust makes them: result, parameters, variables of the program, then temporaries as they are evaluated. Lowering makes them in this order, so the number of a local says it, and there is no rank beside it. For that it also has to know the hidden variables that sema of Rust makes, for `f().x` and for the range of a `for`: they stand between those of the program, where the first use is. `run.py compare` checks the order of each function. It is the only thing about numbers that has to be the same, and it also orders the facts in the text of an error.

**Large functions.** The work grows with blocks times facts. Four things keep it small: only locals that an index can depend on are followed (as in Rust); a dead local leaves the state at the end of the block; blocks are taken in reverse postorder with one bit each for "again"; and a function without goals is not looked at. Functions of the compiler have up to 3,514 blocks and 1,275 locals, and the largest one is a test of every job of the prover.

**Checking proofs** is a file of its own that shares only the terms and the effect of one instruction with the search. It walks each block once and does not search: what was derived where ways meet was written down with its steps. Only if the last round of `solve` made those steps out of date does it ask the search for new ones, which it checks like all others: 3 times in the 7,600 functions of `new.ks`. In Rust the check costs a third of the rest, and here it may cost no more than that.

**Rejected: ABCD.** It walks a graph over an extended SSA form for one check at a time. That is less work, but it finds other proofs: facts under a flag, products and sums of three numbers have no place in its graph. It is an idea for after the freeze. Its question "only what a check needs" is in the set of locals that are followed.

## Base case of a recursion

It belongs in MIR: there it works for every backend, and it needs no C++. The probe says that LLVM does the rest. In front of a call of itself, the function does the tests and, if they lead there, the base case. Conditions, from `base_cases.cpp`:
- The tests have no effect. They may call a function whose summary says "only reads" and "small", as `r.get(id)`: LLVM has inlined these by the time of the pass there, MIR has not.
- A test reads memory, or the base case writes some. Without that `fib` gets slower.
- Limits for the function, the tests, the base case and all copies. They count instructions after `-O3` there, so the numbers have to be found again.
- The call that is left is not inlined again.

`base_cases.cpp` stays: job 20 has the same gains or more with other shapes, but not with binary-trees. See "After job 20".

## Checking again after an edit

A unit is kept with the summaries it asked for, by value. After an edit:
1. A unit whose typed code was checked again is lowered again. If only its node numbers are new, its MIR is equal and the rest stands.
2. The summaries of changed units are made again, and from there those of their callers, as far as they change.
3. A unit is proven again if it is new or if a summary, a `requires` or a type that it asked for is another one. These are the marks of `edits.ks`, plus one for summaries.

So a new body of a function without a new summary proves one function. As in sema, a unit with an error is always done again, and the result must be equal to one from the start, to the byte.

## Threads

What stopped sema at 1.7 to 1.9 times with 6 threads was one thread that took over all bodies, and a copy of the heads for each thread. Here:
- **Nothing is taken over.** A thread writes units into lists of its own, and they stay there. The program has a table (function, thread, place). Codegen reads them where they are.
- **Nothing shared is written.** MIR makes no types while threads run. What it asks about types (drop, copy, view, `@soa`, parts) is answered for all types of the program before, in one pass over the pool. The few new types, those of captures and of glue, are made there too. So the heads are only lent, without a copy.
- **Two rounds:** lower and first summaries; prove and all behind it. In between one thread does the summaries, a few words for each function.
- Units are handed out by size, largest first, because one function can be a tenth of all work.
- Errors get sorted by place in the source, as in Rust, so the threads cannot be seen.

**Memory.** Each thread has one set of lists for lowering, states, steps and terms, which are emptied and never freed. A finished unit is copied once into the list of its thread. This is a rule from job 1 on, and `alloc_count` in the race says if it holds: no more allocations than threads times a constant.

## What codegen gets

So that the form does not change again, this is all that it reads in Rust, and where it is here:
- for each access why it has no check, whether that proof is *deep* (LLVM does not see it by itself, so for an array the compare stays: LLVM takes from it how often a loop can run) and whether a divisor is positive: two bits;
- loops where two indices meet (`meeting_loops`): the most rounds. Here that is a compare in the unit (`finish/meets.ks`);
- `noalias`, `readonly` and lists that stay apart, for each instance;
- `@fast_math` for each instruction; cold targets of a switch; `noinline`, cold, `@export`, `@multiversion` on functions;
- which arithmetic may wrap; places for stops and debug info, as nodes; names of locals;
- where a function waits, with what it still needs, and what something points to;
- the graph of calls with sizes, for splitting a program into parts;
- a hash of a unit without ids, for objects that are kept between builds (`key.rs`): made of the lists in one go, as they have no pointers;
- for `KSC_CHECK_PROOFS`: the facts at each block and the steps, only if asked for.

Layouts, calling convention, `in_place` and frames are codegen's own: they need sizes, and nothing in MIR does.

## Comparing with Rust

1. **What is proven:** for all right programs of `bench/sema` and those in tests with E0046 or E0048, one line for each access, division and call with `requires`: file, place, kind, and *proven*, *checked* or *missing*. No numbers of blocks or locals in it. Until KS has a prover, the Rust one reads the functions of KS, put in place of its own, so a proof that is lost because of the lowering shows at once and not in job 12.
2. **Errors** as in sema: code, text, hint, place, order.
3. **What the program does.** There is no codegen in KS yet. So KS writes its MIR as text with all instances put in, and a small reader in `bench/mir` makes bodies of the Rust MIR out of it for the Rust codegen, and stops at anything it does not know. A function is lowered completely or reported as open with the reason; for those that are open the body is the one of Rust, so whole programs run from the start. Then real programs run: their output against that of the Rust compiler, and later the 17 benchmarks for speed. An interpreter for MIR would be about as much work, could not measure speed, and could hide a mistake that both share. The reader is thrown away when codegen is in KS.
4. **Without Rust:** the verifier; `KSC_CHECK_PROOFS` over the same way; after an edit and with 1 and 6 threads the same bytes.

The MIR itself is not compared: it is meant to be different. For each job: 1 for the accesses it can lower, 30 small new programs with their output, and nothing else. The benchmarks run in jobs 17, 20 and 23, the suite at the end.

## What was taken

- **rustc:** drop elaboration with its four kinds, places as a local with a path, generic MIR. Not its dataflow framework: there are four analyses here with different states, and one loop over blocks in reverse postorder is 20 lines.
- **Zig:** AIR as flat lists with an `extra`; `Liveness` as bits beside the code and not in it. Not its order without blocks: the prover needs places where ways meet.
- **Cranelift:** rules applied once, when an instruction is made. Not the e-graph: it solves the order of passes that rewrite pure code, which is LLVM's work here; ours look for facts and rarely rewrite. Its author reports 1.13 forms for each value on average and 0.1% faster code from keeping several.
- **Swift SIL:** a move, a lend and a drop are different instructions, and the verifier knows them. Not ownership on SSA values.
- **ABCD:** see "The prover".

## Jobs, about the size of those of sema

Each ends with `python bench/mir/run.py compare`. Lines behind a dash are what is new. **Done: 1 to 16.**

1. Frame - lists of a unit, their text, the verifier for blocks and places; the Rust side writes the lines of comparison 1. Answers about types in one pass. One set of buffers.
2. Lower 1 - numbers, variables, operators, calls, `if`, loops, `return`; `seal`; the order of locals.
3. Lower 2 - places, index, ranges, `checked`, literals, order of evaluation.
4. The way through the Rust codegen; the first programs run.
5. Lower 3 - `match` as one switch, patterns, `?`, jumps between states.
6. Drops - the walk that finds what is left, flags, `defer`, the function for each type.
7. Closures, `Inside`, threads, tasks, kernels with their loop and constants.
8. One MIR for many instances; builtins; all bodies of std.
9. `@soa` - fields, methods from columns, `SortColumns`.
10. `Simd` and `vector for`.
11. Summaries, from callee to caller.
12. Prover 1 - terms, states, conditions, copies, lengths; `chain`; goals. The set in `proven_set.rs` but for loops.
13. Prover 2 - arithmetic, casts, masks, open sums, facts under a flag.
14. Prover 3 - loops: pairs, steps, rings, lanes, the second walk.
15. Prover 4 - products, sums over two loops, the search with its fuel; divisions.
16. Prover 5 - `requires` and its checks, facts for kernels and closures; the check of proofs.
17. Copies of loops; `noalias`, lists that stay apart, regions. The benchmarks through the Rust codegen.
18. Errors E0046 and E0048 with their hints; which of them stay when the program has other errors.
19. Functions that wait: E0058 to E0060, points and what lives across them.
20. Base cases, against the LLVM pass.
21. Checking again after an edit.
22. Threads.
23. Race, the slowest parts, and the suite of tests once.

**Batches:** 1 to 4, up to the first program that runs. 5 to 8: all of std without columns and lanes. 9 to 11. 12 and 13; then 14 to 16, as loops and products need the most care. 17 to 20. 21 to 23. Most likely to need two: 8, 14, 15.

**The riskiest parts**
- *The order of terms* (jobs 2, 12, 15). If KS evaluates one temporary earlier than Rust, a product may be lost, and nothing says why. The probe above is the way to find it: the same program with other orders.
- *Fewer blocks than in Rust* give the prover fewer places where ways meet, so it can know more, or stop a loop at another fact. See question 1.
- *Shared code* (job 8). A difference between two types that `is_alike` does not ask for makes an instance wrong without a message. In the comparison, each instance is also made by itself, and both must be equal once the types are put in. This found one: the parts of a value that are left when another one has moved.
- *Drops* (job 6). A mistake is a double free or a leak, which small programs do not show. The programs count their drops.
- *Shared memory of values*, when codegen takes `in_place` over.

**After job 11:** in 3,015 programs, all 124,766 functions are lowered in the same way as in Rust; none is open. For the 28,048 accesses, divisions and calls with `requires` in them the answer is the same as in Rust, so there is no case for question 1 yet. In 25 functions a local without a use, or one that is made in a branch, has another place in the order; no proof changed.

Of 850,789 answers in summaries, 420 say less than Rust knows. KS never says less about lengths or waits. Most of the 420 are "comes back" of functions that start tasks or wait: KS follows what the scheduler runs, Rust does not. 2,843 say more, nearly all because Rust counts the `Drop` of a parameter that has moved away, or the constants that a kernel puts into its own parameters, as writes.

How it is built, where that is not said above:
- `Drop` is an instruction and not the end of a block. A walk behind lowering leaves it out or makes it a `DropIf` with a flag. Flags stand behind all other locals, so they do not change the order of terms. There is one function for each type that something drops.
- `ParFor`, `Spawn` and `Inside` are one instruction each. The function that starts a thread is left to codegen, and constant captures of kernels to the prover.
- A builtin has its name, two places for types, and its arguments. `Tag` is the number of a variant.
- `check/hidden.ks` adds the functions that only the compiler calls: `drop` of the types of std, what starts threads and loops, `__reset` of a region. A stage behind sema calls it once. A check alone does not.

- `mir/columns.ks` splits lists of an `@soa` type into their columns, in a pass behind lowering. The list methods work on each column in turn.
- `Lanes` is one instruction in front of the main loop of a `vector for`. The numbers of lanes come only from the typed code. Which ones a loop can have stands in `WIDTHS` in `check/vector_loops.ks`, so AVX-512 needs no change in MIR. A body with a `vector for` never shares its code.

To know before jobs 12 and 13:
- A summary belongs to an instance and not to its code: two that share it call different functions. The same is true of facts that come from summaries.
- `lower_drops` and everything else that goes through all code has to go through the units, as several have the same instructions.
- Units that share code must be in the lists of one thread. So job 22 gives all bodies of a function to the same thread.
- A summary says that a length may change, not how. What std promises, such as that `Deque.reserve` keeps the length, belongs to job 12.
- "Does more than read" has no counterpart in Rust, so nothing has compared it yet. The first user of it (base cases) has to.
- Whether a function blocks its thread (E0060) needs the drops that really happen, and is left to job 19. `noalias`, `readonly` and the lists that stay apart in one function are left to job 17.
- `__copies_bits` stays a call. Codegen needs its answer, which sema of KS has not yet.

**After job 13:** of 23,415 goals in 3,035 programs, KS proves 10,365, the same ones as the Rust prover with the rules of jobs 12 and 13 on the same functions: none missing, none more. Rust proves 2,546 others with later rules: 710 in job 14, 223 in job 15, 1,609 in job 16 and 4 in job 17. (Counted before the last changes to the small programs.)

**After job 14:** of 23,768 goals in 3,068 programs, KS proves 11,205, again none missing and none more. Of the others Rust proves 232 in job 15, 1,602 in job 16 and 4 in job 17.

**After job 15:** 11,634 of 24,011 goals in 3,075 programs, none missing and none more. Left are 1,602 for job 16 and 4 for job 17.

**After job 16:** 13,624 of 24,639 goals in 3,079 programs, none missing and none more; 4 are left for job 17. The check of proofs accepts all of them. (The programs with random errors are others whenever a file in `bench/` changes, so the totals move a little.)

How it is compared: `Cx::level` turns off the rules of later jobs in the Rust prover, which reads the functions of KS. `LEVEL` in `bench/mir/rust/src/main.rs` is the last job that is done: raise it with each. `run.py compare` writes `missing` (KS should have it), `early` and `extra` (KS must not have it) to `mir.txt`, and what a later job has to find to `mir-later.txt`. Level 17 also has `state_machine`, without which 4 goals in `json.ks` are lost: job 17 or `seal` has to bring it. In `bench/mir/programs/prove_*.ks` the name of a function says what the prover has to find: `yes_` all, `no_` nothing, `half_` half. `later_` becomes `yes_` in its job.

**The check of proofs** is `compiler/prove/check_proofs.ks`. `run.py compare` runs it over every proof. `run.py alter` damages finished proofs of `prove_*.ks`, one place at a time: a wrong bound, a step left out or taken twice, a step or a fact from another place, the proof of another goal, a reason of another rule. Of 13,293 it found 12,934; in the other 359 the changed fact is true too, and the check got steps for it. None was missed. Of 16 rules of the search that were broken on purpose it found all 16.

What it cannot see, because both sides share it: what an instruction does to the facts, what a goal has to say (`about`, `compared_fact`, the bounds of slices), what is given to a kernel or closure (`entry.ks`), summaries and promises of std, and which numbers are constant. Only the comparison with Rust and the small programs find a mistake there.

**Time:** 89.5 ms for 7,601 functions on one thread, 3.11 x Rust; with the check 103.4 ms (15% more). 70% of it is `solve`, spread over all blocks.

**After job 23:** `run.py speed` runs all 28 benchmarks with the functions of KS and of Rust through the same codegen: one thread, first fast core, in turns, 15 s of pause in front of each, 10 rounds (30 for `spectral-norm` and `json`). All outputs are the same. x-times Rust:

| 1.00 or more | Below 1.00 |
|---|---|
| graph-bfs 1.030, graph-bfs-dir 1.030, fannkuch-simd 1.028, par-sort-duplicates 1.019, matmul 1.009, aliasing-kernel-prefetch 1.008, matmul-packed 1.004, binary-trees 1.003, nbody-simd 1.003, par-sort 1.003, arc-contention 1.002, struct-buffers 1.001, mandelbrot 1.001, particles 1.001 | fannkuch-redux 0.974, fasta-revcomp-simd 0.985, aliasing-kernel 0.991 (noisy), spectral-norm-simd 0.994, par-sort-sorted 0.994, float-reduce 0.994, thread-contention 0.995, json 0.997, channel 0.997, spectral-norm 0.998, nbody 0.998, k-nucleotide 0.998, fasta-revcomp 0.999, par-sort-nearly-sorted 0.999 |

- `fannkuch-redux` was 0.899 in the race: `finish` did not say how often a loop runs whose two indices meet, so LLVM did not unroll it. `finish/meets.ks` writes that as a compare in MIR (`Less`, `Switch`, `Stop`), so codegen needs no rule of its own for it. The 0.974 is from after that, with 20 rounds. The hot loops are now the same instructions, at another place in a cache line: moved to where those of Rust are, they come to 0.993.
- As in Rust, `var (lo, hi) = (0, k)` and an index that says `checked` are not seen by that rule.

**After job 22:** 1 and 6 threads give the same bytes: units, summaries, proofs, errors, also after edits (`run.py threads`, which has a second program that starts the threads for a few functions too). `run.py race` counts all that KS needs between sema and codegen, with its check of proofs, against `lower_and_verify` of Rust. Medians of 21, one run:

| Program | Threads | KS | Rust | x-times Rust | Without the verifier of Rust |
|---|---|---|---|---|---|
| generated, 50,000 lines | 1 | 158 ms (noisy) | 1,261 ms | 7.97 | 5.88 |
| | 6 | 72 ms (noisy) | 665 ms | 9.20 | 6.66 |
| `new.ks` with `compiler/` | 1 | 261 ms | 3,768 ms | 14.44 | 8.63 |
| | 6 | 106 ms (noisy) | 1,665 ms | 15.70 | 9.50 |

- 6 threads are 2.2 and 2.5 times as fast as 1. Six programs with one thread each, side by side, do 3.6 times the work of one on this laptop (2 fast and 4 slow cores), so more is not there. The proofs come to 3.0, lowering to 2.7. The rest is what one thread does: drop functions, types, and the marks of the summaries, about 25 of 106 ms.
- Memory: lowering, types and summaries keep the rule but for new types and lists of fields. In the proofs fewer than one of two functions asks for memory, mostly those with copies of loops.

**After job 21:** `finish/middle.ks` does all that is between sema and codegen, and after an edit only what the edit can reach. `bench/mir/run.py edits` holds MIR, summaries, facts, proofs, errors and finished units after 464 edits against those from the start: all are the same bytes. An edit of the compiler itself (8,991 units), one thread, medians of 24:

| Edit | Lowered | Proven | Time | From the start |
|---|---|---|---|---|
| A line with numbers in a function | 1 | 2 | 17.4 ms | 393 ms |
| A line with a new call, for which sema checks all heads again | 305 | 6 | 31.4 ms | 370 ms |

How it is built:
- A function and what is in it are one group. `Body.made` says which group a body was made to, so sema decides what is new and no text is compared.
- What a unit asked for is compared, not where the edit was: heads of other units, whether they come back to it, answers about types, each `requires`. If the new MIR is the same as the old one, the rest stays.
- Which marks follow from the walks, and `Aliases`, are found from the start each time. That, with `Program.of`, is most of the 17 ms.
- The lists only grow. Once they are twice as long as after the last whole run, all is made from the start again: one slow edit now and then.
- A unit whose tables would have a type or function twice does not share code, or sharing would show in the bytes.
- `edit_cases.py` has the edits made by hand. Each of eight rules for what may stay was broken once, and a case showed it.

**After job 20:** `finish/base_cases.ks` puts the base case of a recursion where the function calls itself, as the last step (`Finisher.peel`). `bench/mir/run.py base NAME…` measures it with and without the pass of LLVM. x-times Rust, one thread, one run:

| | KS and the pass | KS alone | the pass alone | neither |
|---|---|---|---|---|
| binary-trees | 1.017 | 0.955 | 1.002 | 0.740 |
| tree-sum (noisy) | 0.929 | 0.950 | 0.924 | 1.013 |
| tree-depth (noisy) | 1.233 | 1.395 | 0.981 | 0.852 |
| tree-collect (noisy) | 1.254 | 1.177 | 0.985 | 1.025 |
| tree-four (noisy) | 1.012 | 0.819 | 0.969 | 0.821 |
| fib | 1.032 | 0.990 | 0.998 | 1.016 |

- So the pass stays (`KSC_NO_BASE_CASES=1` leaves it out, only to measure). Alone, KS loses with binary-trees and tree-four.
- The reason: LLVM turns `1 + f(a) + f(b)` into a loop with a sum, but not once a base case is in it. With one, binary-trees was at 0.907. The pass comes after that loop is made, MIR before. So KS leaves functions alone whose result is only added up. A backend without LLVM would have to make that loop first.
- KS gains where the pass does nothing: a test that only looks at a parameter which is a struct, as `id.is_valid()`, is work enough here, and not for the pass.
- `fib` is left alone. Its machine code is the same with and without the step, and still one build was 1.18 times as fast as another: that is only where the code lies.
- The copy is not proven again: it runs after all checks are decided, and `verify` looks at its form. `run.py compare` holds the units without base cases against Rust.

**After job 19:** the errors of waits (E0058, E0059, E0060, and E0043 where a value ends) are the same in all 9,282 programs of `run.py errors`: which, in which order, with which text. `run.py compare` holds each place where a function waits against Rust, with the values that have to survive it: 377 functions with 565 places.

How it is built:
- `finish/waits.ks` finds the errors from the summaries and the ends of values. It runs only if there is no other error. Where a value ends with a block, KS names the block and Rust the function around it.
- `finish/frames.ks` says for codegen where a function waits, what has to survive each place and which locals need an address there. Nothing calls it yet but `bench/mir`.
- Lowering has already decided which values end, so KS needs no `live_drops` of Rust. Only the iterator of a `for` is empty where `next` gave `None`, and that needs a walk.
- Left, in both: a boxed closure that blocks when it is called gives no E0060, and an error in a generic function of std has its place in std.

**After job 18:** `run.py errors` compares E0046 and E0048 with their places, order and hints, also in programs with other errors, and each access that says `checked`: 10,309 accesses and 17,316 errors in 9,266 programs.

How it is built:
- `prove/unproven.ks` writes what is missing and what is known. A goal keeps the number of the state in which it failed, only if `keeps_states`. Facts about values without a name are first carried over to those with one.
- `prove/errors.ks` puts them in the order of the program. With other errors, only functions count that reach none of them.
- Left: a generic function or one with a closure that only a wrong function calls has no instance in KS, so it has no E0046 yet. Rust also looks for moved values in a function with an error in its types, KS does not (from sema). The number in `fn#N` differs.

**After job 17:** of 24,853 goals in 3,106 programs, KS proves 13,718: none missing, none more, and the 4 of `json.ks` are found. The check of proofs accepts all of them, also in the copies of loops.

How it is built:
- `compiler/finish/` turns a proven unit into the one for codegen: `marks` takes checks away, only for proofs that were accepted; `copies` makes the copies of loops; the copy is sealed, proven and checked again; `regions` comes last. A unit without a change is given back as it is.
- A copy of a loop rests on the condition in front of it (`Copies.guard`). Nothing proves that this condition is enough, as in Rust.
- An index of an array with a deep proof keeps its compare, as LLVM needs it to count the turns of a loop.
- `seal` keeps an empty block where several ways back to the start of a loop meet (`GOES_BACK`). Without it, facts cannot agree there.
- `mir/alias.ks` says what may be `noalias` and `readonly` and which lists stay apart. `run.py compare` holds each answer against Rust. None is only in KS. Only in Rust are `readonly` for a `ThreadScope` whose closures start threads, and the columns of an `@soa` list in a field.
- `run.py programs` runs each program with the functions of KS, of KS without facts about memory (`KSC_NO_ALIAS_FACTS`), and of Rust. `run.py bench NAME` measures KS against Rust functions through the same codegen.

To know before jobs 21 to 23:
- Codegen takes the unit that `Finisher.peel` gives. It has to give LLVM no `noalias` for the locals of a copied base case that it does not give for the parameters of the call.
- `ksc check` does not show the errors of waits, only `build` does. The driver in KS can show them in both.
- `bench/mir/run.py compare` cuts its group "race errors" out of all programs under `bench`, so its counts move when a file is added there.
- The columns of an `@soa` list in a field are not told apart, as no program could show a mistake yet. `imgproc` may gain from it once codegen is there.
- Rust copies a loop in `check_loans__Loans__find_kept` and KS does not: there the checks are in blocks that leave the loop, so a copy gains nothing.
- Rules of `Lanes`: what is learned when the loop is over is guarded by `prove_loop_lanes.ks`, and an upper bound that is two too small by `prove_loop_lanes_start.ks`. One that is one too small says `i <= end - 2` in the main loop, where the stride says `i <= end - n` with `n` of 2 or more, and nothing else reads that place: no program can show it. The check of the sign only holds back a fact that is true, and the way out of the main loop says the same.

To know before jobs 17 to 20:
- A `Check` that is proven stays in the code. Its goal, of the kind `Check`, says that it goes away: Rust turns it into a `Goto` and solves again, KS solves once. Job 17 or `seal` has to remove it.
- A fact that is checked right before a call is no goal of the call, also when that check is proven.
- `goals`, `proofs` and `given` belong to the unit that was proven last. Whoever needs them later has to copy them.
- Units have to be proven in order, as `Passed` gives a kernel or closure what holds where it starts. For threads (job 22) all units of a function stay together.
- Some rules can be broken without any program showing it, as something else also guards them: the pointer and shared captures in `enter_closure` and `drop_changed`, `starts_at_zero`, the `inout` captures of kernels, constants that differ between two starts of one kernel, `keep_unchanged`, and the function in `is_checked_before`. Look at them again if what guards them changes.
- Neither compiler follows an `i64` in a tuple (`let (i, sum) = (0i64, 0i64)`), nor a capture of a capture.
- `bench/mir/programs/wrong_*.ks` have errors (E0046). Job 18 can use them for its messages.

## Questions for J

1. **Decided: yes.** KS must accept all that Rust accepts, and give the same errors in the set of `proven_set.rs`. Where KS proves more only because its MIR has fewer blocks, that is written down for each program and allowed, if the check of proofs passes. SPEC §7.1 already says that anything beyond the set can depend on the code around it.
2. *Proposal, used until J says otherwise:* the limits `MAX_WORK`, `MAX_FACTS` and the fuel stay the same numbers, but a program that comes to `MAX_WORK` in only one of the two is no difference. The largest function so far needs 1.3% of it. Later the KS prover got 1,000 more for each block, and leaves the start of a loop for last, so that a `match` with thousands of arms does not use it up.
3. **Decided: yes, and done** (`4f7a2e9`). `exclusive_lists` in the Rust compiler reads each body once; the verifier does the same instead of calling it again.
4. **Decided: yes** (2026-12-29). The allocator, the slow way of a mutex and printing become KS code in std. Where a benchmark gets slower with it, that part stays: `docs/design/ks-codegen.md`.
