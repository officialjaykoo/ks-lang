// The attributes KS-Lang knows. An attribute must never be ignored: any other name is an error.

use diag
use diag.Applicability
use diag.Fix
use lexer.Span
use parser.Code
use parser.ParseError

// Attributes of top-level items.
pub comptime let ITEM_ATTRS: Array[Str, 12] = [
    "align", "c", "cold", "derive", "export", "fast_math", "link", "multiversion", "reference", "reference_case", "soa", "test",
]

// Attributes of methods in `impl` blocks.
pub comptime let METHOD_ATTRS: Array[Str, 2] = ["cold", "fast_math"]

// Attributes of top-level items that only std may use.
pub comptime let STD_ATTRS: Array[Str, 2] = ["lang", "noinline"]

// Attributes that may be repeated on one item.
comptime let REPEATABLE: Array[Str, 3] = ["derive", "link", "reference_case"]

pub fn is_one_of(name: Str, known: Slice[Str]) -> bool {
    known.iter().any(fn(k) => k == name)
}

// `@name` at `span` is not one of `known`.
pub fn unknown_attr(what: Str, name: Str, known: Slice[Str], span: Span) -> ParseError {
    var list = String.new()
    for (i, k) in known.iter().enumerate() {
        if i > 0 { list.push_str(", ") }
        list.write_format(f"`@{k}`")
    }
    var close: Option[(usize, Str)] = None
    for k in known {
        let d = edit_distance(name, k)
        let longer = if k.byte_len() > name.byte_len() { k.byte_len() } else { name.byte_len() }
        if d <= (longer + 2) / 3 {
            let is_closer = match close {
                Some((best, best_k)) => (d, k) < (best, best_k),
                None => true,
            }
            if is_closer { close = Some((d, k)) }
        }
    }
    let (hint, fixes) = match close {
        Some((_, k)) => {
            let title = f"replace `@{name}` with `@{k}`".to_string()
            let fix = Fix.single(title.as_str(), Applicability.MaybeIncorrect, span, f"@{k}".to_string().as_str())
            (f"did you mean `@{k}`? The known attributes here are {list}".to_string(), diag.one_fix(move fix))
        }
        None => (f"the known attributes here are {list}".to_string(), List[Fix].new())
    }
    ParseError(
        code: Code.E0002,
        message: f"unknown {what} `@{name}`".to_string(),
        hint: Some(hint),
        span: span,
        fixes: fixes,
    )
}

// `@name` at `span` was already given to the same item.
pub fn repeated_attr(name: Str, span: Span) -> Option[ParseError] {
    if is_one_of(name, REPEATABLE[..]) {
        return None
    }
    Some(ParseError(
        code: Code.E0002,
        message: f"duplicate attribute `@{name}`".to_string(),
        hint: Some("remove one of them".to_string()),
        span: span,
        fixes: List.new(),
    ))
}

fn smaller(a: usize, b: usize) -> usize {
    if b < a { b } else { a }
}

// Edits that turn `a` into `b`; swapping two neighbours is one edit.
pub fn edit_distance(a_text: Str, b_text: Str) -> usize {
    let (a, b) = (a_text.as_bytes(), b_text.as_bytes())
    let width = b.len() + 1
    var d = List[usize].filled((a.len() + 1) * width, 0)
    for i in 0..a.len() + 1 {
        for j in 0..b.len() + 1 {
            let at = i * width + j
            if i == 0 || j == 0 {
                d[checked at] = i + j
                continue
            }
            let replace = d[checked at - width - 1] + (if a[checked i - 1] != b[checked j - 1] { 1 } else { 0 })
            var best = smaller(smaller(replace, d[checked at - width] + 1), d[checked at - 1] + 1)
            if i > 1 && j > 1 && a[checked i - 1] == b[checked j - 2] && a[checked i - 2] == b[checked j - 1] {
                best = smaller(best, d[checked at - 2 * width - 2] + 1)
            }
            d[checked at] = best
        }
    }
    d[checked a.len() * width + b.len()]
}
