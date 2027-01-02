# Program arguments

`io.args()` gives a `List[String]`; the first one is the path of the program.

```pado
@test
fn test_args_api() {
    let io = BlockingIo.new()
    let a = io.args()
    assert(a.len() >= 1usize)
}
```

<!-- also: argv, arguments, env -->
