# Strings

`String`, `Str` and `Bytes`.

`String` owns its text, `Str` is a view of one, and `Bytes` is not checked to be UTF-8. Lengths and positions are in bytes. Methods: [`String`](std/strings.md), [`Str`](std/strings.md), [`Bytes`](std/strings.md).

```ks
@test
fn test_strings() {
    var s = String.from_str("hello")
    s.push(' ')
    s.push_str("world")
    assert(s.byte_len() == 11usize)
    assert(s[checked 0usize..5usize] == "hello")
    assert(s.uppercased().as_str() == "HELLO WORLD")
    assert("a,bb,ccc".split(",").count() == 3usize)
    assert("one\ntwo\nthree".lines().count() == 3usize)
    let copy: String = "KS🦀".chars().collect()
    assert(copy.as_str() == "KS🦀")
}
```

<!-- also: string, str, text, utf8, substring -->
