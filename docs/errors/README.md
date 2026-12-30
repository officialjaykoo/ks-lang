# KS-Lang Error Code Index

Run `ksc explain <code>` from the CLI to view any page, or `ksc explain --list` to list all codes.

| Code | Title |
| --- | --- |
| [E0001](E0001.md) | Lexical error |
| [E0002](E0002.md) | Syntax error |
| [E0003](E0003.md) | Undefined variable |
| [E0004](E0004.md) | Undefined function or method |
| [E0005](E0005.md) | Unknown type or trait |
| [E0006](E0006.md) | Type mismatch |
| [E0007](E0007.md) | Duplicate definition |
| [E0008](E0008.md) | Cannot mutate immutable binding |
| [E0009](E0009.md) | Parameter convention mismatch |
| [E0010](E0010.md) | Exclusivity violation |
| [E0011](E0011.md) | Use of moved value |
| [E0012](E0012.md) | Non-exhaustive match |
| [E0013](E0013.md) | Unqualified enum variant |
| [E0014](E0014.md) | Generic argument or inference error |
| [E0015](E0015.md) | Unsatisfied trait bound |
| [E0016](E0016.md) | Invalid trait implementation |
| [E0017](E0017.md) | Trait coherence violation |
| [E0018](E0018.md) | Orphan rule violation |
| [E0019](E0019.md) | Invalid `?` operator usage |
| [E0020](E0020.md) | Module or item not found |
| [E0021](E0021.md) | Private item access |
| [E0022](E0022.md) | Invalid operator or numeric conversion |
| [E0023](E0023.md) | Invalid defer or errdefer usage |
| [E0024](E0024.md) | Second-class view escape |
| [E0025](E0025.md) | Invalid Drop or internal intrinsic usage |
| [E0026](E0026.md) | Invalid closure capture or escape |
| [E0027](E0027.md) | Invalid format string or placeholder |
| [E0028](E0028.md) | Invalid @derive attribute |
| [E0029](E0029.md) | Compile-time evaluation error |
| [E0030](E0030.md) | Compile-time evaluation limit exceeded |
| [E0031](E0031.md) | Unsafe operation outside `unsafe` |
| [E0032](E0032.md) | Invalid FFI, `@c`, `@export`, or `@link` usage |
| [E0033](E0033.md) | Data-race safety violation (not Sendable or Sync) |
| [E0034](E0034.md) | Parallel loop (`par for`) disjointness or safety violation |
| [E0035](E0035.md) | Region escape or invalid region allocation |
| [E0036](E0036.md) | Vector loop (`vector for`) cannot be vectorized |
| [E0037](E0037.md) | Invalid `@soa` attribute or contiguous view |
| [E0038](E0038.md) | Conflicting extern declaration |
| [E0039](E0039.md) | Rust syntax habit in KS-Lang |
| [E0040](E0040.md) | Value used by a call and by a closure it can run |
| [E0041](E0041.md) | View used after the value it borrows from changed |
| [E0042](E0042.md) | `BlockingIo.new()` outside `main` and tests |
| [E0043](E0043.md) | `Mutex` or `RwLock` locked during an `Io` call |
| [E0044](E0044.md) | `Io` used in `drop` |
| [E0045](E0045.md) | `Io` kept in a `Box[fn]` |
| [E0046](E0046.md) | Condition not proven |
| [E0047](E0047.md) | Invalid `requires` or `checked` |
| [E0048](E0048.md) | Divisor not proven |
| [E0049](E0049.md) | Value not used |
| [E0050](E0050.md) | Two things on one line |
| [E0051](E0051.md) | Code that never runs |
| [E0052](E0052.md) | Variable never read |
| [E0053](E0053.md) | Number out of range |
| [E0054](E0054.md) | Value used with itself |
| [E0055](E0055.md) | Shift too far |
| [E0056](E0056.md) | Lock guard dropped at once |
| [E0057](E0057.md) | Placeholder in a plain string |
| [E0058](E0058.md) | Function that may wait calls itself |
| [E0059](E0059.md) | Wait where nothing can be interrupted |
| [E0060](E0060.md) | Thread blocked in a function that waits |
| [E0061](E0061.md) | Type that contains itself |
| [E0062](E0062.md) | `break` or `continue` outside of a loop |
| [E0063](E0063.md) | Type that cannot be `Copy` |
| [E0064](E0064.md) | Function that needs itself with larger types |
| [E0065](E0065.md) | Name in the wrong casing |
