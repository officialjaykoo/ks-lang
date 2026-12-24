# Program arguments

`env.args()` and `io.args()`.

Both give a `List[String]`; the first one is the path of the program.

```ks
@test
fn test_args_api() {
    let a = env.args()
    assert(a.len() >= 1usize)
}
```

<!-- also: argv, arguments -->
