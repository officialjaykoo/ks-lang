# Strings

`String`, `Str` and `Bytes`.

`String` owns its text, `Str` is a view of one, and `Bytes` is not checked to be UTF-8. Lengths and positions are in bytes. A range such as `s[a..b]` needs a proof that it is in the text ([proofs](proofs.md)); that it does not cut a character is checked at run time, and the program stops if it does. Methods: [`String`](std/strings.md), [`Str`](std/strings.md), [`Bytes`](std/strings.md).

```pado
@test
fn test_strings() {
    var s = String.from_str("hello")
    s.push(' ')
    s.push_str("world")
    assert(s.byte_len() == 11usize)
    assert(s[0usize..5usize] == "hello")
    assert(s.uppercased().as_str() == "HELLO WORLD")
    assert("a,bb,ccc".split(",").count() == 3usize)
    assert("one\ntwo\nthree".lines().count() == 3usize)
    let copy: String = "Pado🦀".chars().collect()
    assert(copy.as_str() == "Pado🦀")
}
```

<!-- also: string, str, text, utf8, substring -->
