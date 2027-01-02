# JSON

Reading and writing JSON, with a package.

It is not in std. In a project, `pado add github.com/officialjaykoo/pado-packages/json` gets it; that needs `git` ([modules](modules.md)).

```toml
[dependencies]
json = "github.com/officialjaykoo/pado-packages/json@0.1.0"
```

`try_u64`, `try_map` and `Kind.BigInt` are on `main` and not in 0.1.0 yet, which reads whole numbers above the largest `i64` as `Kind.Float`.

Reading gives a `Doc`, a view of the text. A `Node` is the place of a value in it. Each `try_` method gives a `json.Error` with the place in the text if the value is something else:

```text
use json

fn sum_of_scores(text: Str) -> Result[i64, json.Error] {
    let doc = json.try_parse(text)?
    var all = doc.try_array(doc.try_get(doc.root(), "scores")?)?
    var sum = 0
    loop {
        match all.next(doc) {
            Some(score) => { sum += doc.try_i64(score)? }
            None => break
        }
    }
    Ok(sum)
}
```

| To | Use |
|---|---|
| read a text, or bytes | `json.try_parse(text)`, `json.try_parse_bytes(bytes)` |
| find a member that has to be there, or may be missing | `doc.try_get(node, "id")`, `doc.get(node, "id")` |
| find many members of a large object | `let all = doc.try_map(node)?`, then `all.get("id")`: `get` looks at one name after the other |
| read a value | `try_i64`, `try_u64`, `try_f64`, `try_bool`, `try_str`, `doc.is_null(node)`, `doc.kind(node)` |
| go through an array or an object | `try_array`, `try_object`, then `next(doc)`; `doc.key(node)` is the name of a member |
| notice a whole number that neither `i64` nor `u64` has | `doc.kind(node) == json.Kind.BigInt`; `try_f64` rounds it |
| show an error as `line:column: text` | `why.to_message(text)` |

`json.Writer` writes:

```text
var out = json.Writer.new()
out.begin_object()
out.key("name")
out.push_str("Ann")
out.key("scores")
out.begin_array()
out.push_i64(7)
out.end_array()
out.end_object()
let made = out.into_string()     // {"name":"Ann","scores":[7]}
```

<!-- also: serde, parse json, stringify, dumps, loads, Doc, Writer -->
