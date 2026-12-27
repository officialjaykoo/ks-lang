# The KS compiler in `compiler/`

For sessions that build the next stages on it. It has the lexer and the parser so far. The Rust one in `crates/ks_syntax` is the reference: a change of the language goes into both.

The format of the tree is in the comments of `compiler/parse/tree.ks`: what `a`, `b` and `extra` are for each node. Read them first; this page does not repeat them.

## What is the same as in Rust

Tokens, tree, errors (code, text, hint, fixes, order) and all places. The tree has the same content in another form, which `bench/parser/lex/item_text.ks`, `expr_text.ks` and `tree_text.ks` write as Rust's `{:?}`. They are also the best examples of how to read each node.

| Command: `python bench/parser/run.py` | Compares with Rust |
|---|---|
| `file-compare` | tokens, tree and errors of whole files, right and damaged ones |
| `lex-compare` | only tokens and the errors of the lexer |

`compare` is about the older port in `bench/parser/ks`, not about `compiler/`. What these commands do not see:
- `File.parse_part`. Its test is in `compiler/parser_test.ks`.
- A mistake that both parsers make.
- What Rust's tree does not have: the order of methods among associated types, the order of bounds like `T.Item: A` among the generics, the ids of names, and unused nodes.
- All damaged pieces with an open `"`: only the first 800 of them are used.

## What is different, and why

- **Tokens** (`lexer.ks`, `Token`): kind, start and a value of 4 bytes, each in its own list. The value is the id of a name, an index into `ints`, `floats`, `chars` or `strs`, or the length. So the end is not stored: `Tokens.end` finds it. A token owns no text.
- **Names** (`names.ks`): each text is there once, and names are compared as numbers. The ids 1 to 99 are the same in every table: keywords, reserved words, then names that the parser looks for. Some checks are ranges of ids (`is_reserved`, `is_primitive`, `is_item_attribute` in `parse/items.ks`), so the order of these lists matters. A new fixed name also needs its constant and `test_names`, and a keyword its place in `KEYWORD_KINDS`.
- **Nodes** (`tree.ks`, `Node`): flat lists without boxes. Children come before their parent, so a loop over the ids sees them first. That is not the order of scopes: a pass over names has to walk from the root.
- **Parts** (`tree.ks`, `Part`): each item is one, and each member of an impl or trait, whose own part is only its head. All numbers in a part count from its start, so other parts keep their nodes when one changes.
- **f-strings** (`parse/fstr.ks`): the tokens in placeholders are in a second list, `File.inner`. Their token numbers have the bit `INNER`. In front of those of each f-string of the file stands a token `Comment`, whose value is the token number of that f-string in its part. The starts count from there, and `File.span` goes back to it. The way through the escapes, also of f-strings in f-strings, is already in the starts (`Places`).
- **Errors** (`syntax_errors.ks`): while the parser runs, an error is a kind and its tokens (`ParseError`), because many are thrown away. `syntax_errors.report` makes text and fixes for those that are left. Those of f-strings are made at once and wait in `Parser.ready`.

## Rules for the next stages

1. Keep the value of a node at `part.nodes + id`, in a list as long as `tree.nodes`. Ids are only unique within a part.
2. Go through `tree.parts`, not through all of `tree.nodes`: that list also has the nodes of replaced parts. After an error, a part can also have nodes that no other node points to.
3. A token number of a node, or one in `extra`, may have the bit `INNER`. Get places from `File.span`, and check the bit before you use `File.tokens`.
4. Do not keep a token index of the whole file: `parse_part` makes a new token list.
5. Use one `Names` for all files of a program, also for `span` and `parse_part`. Names are never removed and ids never change. Ids depend on the order of the files, so do not sort output by them.
6. `Names` is not thread safe: a lookup may add a name. While a file is parsed, the table is moved into the parser, and the caller's is empty.
7. A file must be smaller than 2 GiB (`lexer.lex_into`), because the highest bit of a token number is `INNER`. A larger one stops the program; it is no `Report`.
8. `tree.NONE` and `names.NO_NAME` are different numbers. `tree.ks` says which one a field has.
9. Look at `File.errors` before you use the tree. What has an error can be missing in it, and a wrong integer is 0.

## How to use it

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

Speed at `6f98c27`: whole files are 5.7 to 10.0x Rust, and 4.6 to 8.8x with mimalloc (`python bench/parser/run.py file-race`).
