# The KS compiler in `compiler/`

The main compiler of KS-Lang, about 74,000 lines. This page has the overview and the tree of the source. The others: `ks-sema.md` (types, moves, loans), `ks-mir.md` (MIR and the prover), `ks-codegen.md` (LLVM and the driver). What a file does is said at its top, and the comments there are more exact than these pages.

## The folders

| Folder | What it does | Start with |
|---|---|---|
| `base/` | Names as numbers, texts, errors, hashes | `names.ks`, `errors.ks` |
| `parse/` | Tokens, the tree, the files of a program and of std | `tree.ks`, `files.ks`, `loader.ks` |
| `check/` | Declarations, types, bodies, moves, loans, regions, code at compile time, all their errors, hints | `mod.ks`, `heads.ks`, `hir.ks`, `program.ks` |
| `mir/` | Blocks of instructions, drops, summaries, the verifier | `form.ks`, `lower.ks`, `verify.ks` |
| `prove/` | Proofs for indices, ranges and divisors, their check, E0046 and E0048 | `prover.ks`, `state.ks`, `check_proofs.ks` |
| `finish/` | What happens behind the proofs, the order of all that is between the check and codegen | `middle.ks`, `finish.ks` |
| `code/` | LLVM IR as text, modules, `target.ks` | `writer.ks`, `function.ks` |
| `driver/` | Commands, objects that are kept, linking, one file for each system | `start.ks`, `commands.ks`, `system.ks` |

`ksc.ks` starts it on Windows, `ksc_linux.ks` on Linux. Std is not here but in `crates/ks_sema/src/std`, for both compilers; a new file of it also goes into `parse/std_files.ks`.

## To build and test it

In the dev environment (`docs/SETUP.md`), with a Rust `ksc` in `target/release` or named by `KSC_RUST`:

| Command | What it does |
|---|---|
| `python bench/code/run.py build` | Makes `bench/code/build/ksc-ks[.exe]`. Needed after each change of `compiler/`, std, `docs/errors` or `docs/guide`: they are in the executable |
| `python bench/code/run.py itself` | It builds itself, the result builds it again: the same bytes? |
| `python bench/code/run.py programs` | 272 small programs do the same, built by it and by the Rust one |
| `python bench/code/run.py speed` | The benchmarks, built by it and by the Rust one |
| `ksc-ks test compiler/NAME_test.ks` | The tests written in KS |

The suite in `crates/ksc/tests` with this compiler: `docs/TESTS.md`.

**The Rust compiler has to build `compiler/` and std** on a new machine. So they cannot use a feature that only the KS compiler has. A bug that both have is fixed in both.

**Comparing with Rust.** `bench/parser/run.py`, `bench/sema/run.py` and `bench/mir/run.py` hold each stage against the one in Rust: tokens, trees, types, bodies, access lists, errors, proofs, and what is left after an edit. They are for bug fixes: where the KS compiler has a feature that the Rust one lacks, they differ. `bench/mir/rust` does not compile now, see `docs/HANDOFF.md`.

## The tokens and the tree

- **Tokens** (`parse/lexer.ks`, `Token`): kind, start and a value of 4 bytes, each in its own list. The value is the id of a name, an index into `ints`, `floats`, `chars` or `strs`, or the length. So the end is not stored: `Tokens.end` finds it. A token owns no text.
- **Names** (`base/names.ks`): each text is there once, and names are compared as numbers. The fixed names have the same ids in every table: `KEYWORDS`, `RESERVED`, then `KNOWN`, which the parser and the later stages look for. Some checks are ranges of ids (`is_reserved`, `is_primitive`, `is_item_attribute` in `parse/items.ks`), so the order of these lists matters. A new fixed name also needs its constant and `test_names`, and a keyword its place in `KEYWORD_KINDS`.
- **Nodes** (`parse/tree.ks`, `Node`): flat lists without boxes. Children come before their parent, so a loop over the ids sees them first. That is not the order of scopes: a pass over names has to walk from the root.
- **Parts** (`parse/tree.ks`, `Part`): each item is one, and each member of an impl or trait, whose own part is only its head. All numbers in a part count from its start, so other parts keep their nodes when one changes.
- **f-strings** (`parse/fstr.ks`): the tokens in placeholders are in a second list, `File.inner`. Their token numbers have the bit `INNER`. In front of those of each f-string of the file stands a token `Comment`, whose value is the token number of that f-string in its part. The starts count from there, and `File.span` goes back to it. The way through the escapes, also of f-strings in f-strings, is already in the starts (`Places`).
- **Errors** (`parse/syntax_errors.ks`): while the parser runs, an error is a kind and its tokens (`ParseError`), because many are thrown away. `syntax_errors.report` makes text and fixes for those that are left. Those of f-strings are made at once and wait in `Parser.ready`.

## Rules for what reads the tree

1. Keep the value of a node at `part.nodes + id`, in a list as long as `tree.nodes`. Ids are only unique within a part.
2. Go through `tree.parts`, not through all of `tree.nodes`: that list also has the nodes of replaced parts. After an error, a part can also have nodes that no other node points to.
3. A token number of a node, or one in `extra`, may have the bit `INNER`. Get places from `File.span`, and check the bit before you use `File.tokens`.
4. Do not keep a token index of the whole file: `parse_part` makes a new token list.
5. Use one `Names` for all files of a program, also for `span` and `parse_part`. Names are never removed and ids never change. Ids depend on the order of the files, so do not sort output by them.
6. `Names` is not thread safe: a lookup may add a name. While a file is parsed, the table is moved into the parser, and the caller's is empty.
7. A file must be smaller than 2 GiB (`lexer.lex_into`), because the highest bit of a token number is `INNER`. A larger one stops the program; it is no `Report`.
8. `tree.NONE` and `names.NO_NAME` are different numbers. `tree.ks` says which one a field has.
9. Look at `File.errors` before you use the tree. What has an error can be missing in it, and a wrong integer is 0.

## How to use the parser

- **A file:** `files.parse_file(src, &names)` always gives a `File`: `src`, `tokens`, `inner`, `tree` and `errors`. If a plain string has no closing `"`, the tree is empty and that is the only error. An f-string without it is only left out by the lexer, and the rest is parsed. `parse_tokens` is the same behind the lexer.
- **Parts:** start at part 0. The next item is `1 + members` parts further, and the parts between are the members. The root is node `node_count - 1`: an `Item`, whose `a` is the declaration, or for a member a `Fn` or `AssocType`. `Tree.root_kind` skips the `Item`, `Tree.node` and `Tree.number` read a part, and `File.owner` gives the impl or trait of a member.
- **A literal:** a node has no value of it, only its token. The token is `tokens.list[part.token + first]` (`last` for a `TupleField`), or `inner.list[files.inner_index(part, first)]` with the bit `INNER`. Its value is the index into `ints`, `floats`, `chars` or `strs` of the same `Tokens`. The text of a string is `Tokens.str_text`. For an `FStrText`, cut its range out of that and give it to `fstr.unescaped`. `bench/parser/lex/expr_text.ks` has all cases. In patterns and `ConstInt` the value is in the node.
- **One part again:** `file.parse_part(which, src, &names)` takes the whole new text.
  - `true`: part `which` has new nodes at the end of the lists. All others keep theirs, and only their `token` and `close` can change. Values of other parts stay valid.
  - `false`: the whole file was parsed again, so throw all values away.
  - It is `false` if the file had an error or has one now, the text outside of the part changed, the part ends somewhere else, or it became two parts or another kind.

## Known limits

- `parse_part` runs the lexer over the whole file.
- Old nodes, numbers and f-string tokens stay in the lists until the whole file is parsed again.
- One error anywhere in the file means that `parse_part` parses all of it.
- An error in an f-string in an f-string has the prefix "invalid expression in f-string placeholder:" once for each depth. Rust does the same.
