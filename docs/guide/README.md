# Pado User Guide

Each file is one topic and can be read alone. `pado` has all of them built in:

```text
pado doc start              # what to read first
pado doc                    # list the topics and types
pado doc proofs stdin       # show topics
pado doc List Map.update    # show a type, or one method
```

- `docs/guide/NAME.md`: a title, one line for the list, the text, and other words for the topic (`<!-- also: ... -->`).
- `docs/guide/std/`: every public type, function and method of std. `pado doc List` shows the lines of `List`.

A new file needs no entry anywhere. The tests `doc_examples` and `guide_reference` run every `pado` example, compare `std/` with the sources, and follow every link.

See also: [Error Code Index](../errors/README.md) (`pado explain <code>`).
