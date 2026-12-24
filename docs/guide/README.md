# KS-Lang User Guide

Each file is one topic and can be read alone. `ksc` has all of them built in:

```text
ksc doc start              # what to read first
ksc doc                    # list the topics and types
ksc doc proofs stdin       # show topics
ksc doc List Map.update    # show a type, or one method
```

- `docs/guide/NAME.md`: a title, one line for the list, the text, and other words for the topic (`<!-- also: ... -->`).
- `docs/guide/std/`: every public type, function and method of std. `ksc doc List` shows the lines of `List`.

A new file needs no entry anywhere. The tests `doc_examples`, `guide_reference` and `doc_command` run every `ks` example, compare `std/` with the sources, and follow every link.

See also: [Error Code Index](../errors/README.md) (`ksc explain <code>`).
