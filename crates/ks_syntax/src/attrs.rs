//! The attributes KS-Lang knows. An attribute must never be ignored: any other name is an error.

use crate::diag::{Applicability, Fix};
use crate::lexer::Span;
use crate::parser::ParseError;

/// Attributes of top-level items.
pub const ITEM_ATTRS: &[&str] = &[
    "align",
    "c",
    "cold",
    "derive",
    "export",
    "fast_math",
    "link",
    "multiversion",
    "reference",
    "reference_case",
    "soa",
    "test",
];

/// Attributes of methods in `impl` blocks.
pub const METHOD_ATTRS: &[&str] = &["cold", "fast_math"];

/// Attributes of top-level items that only std may use.
pub const STD_ATTRS: &[&str] = &["lang", "noinline"];

/// Attributes that may be repeated on one item.
const REPEATABLE: &[&str] = &["derive", "link", "reference_case"];

/// `@name` at `span` is not one of `known`.
pub(crate) fn unknown_attr(what: &str, name: &str, known: &[&str], span: Span) -> ParseError {
    let list = known.iter().map(|k| format!("`@{k}`")).collect::<Vec<_>>().join(", ");
    let close = known
        .iter()
        .map(|k| (edit_distance(name, k), *k))
        .filter(|(d, k)| *d <= k.len().max(name.len()).div_ceil(3))
        .min();
    let (hint, fixes) = match close {
        Some((_, k)) => {
            let title = format!("replace `@{name}` with `@{k}`");
            let fix = Fix::single(title, Applicability::MaybeIncorrect, span, format!("@{k}"));
            (format!("did you mean `@{k}`? The known attributes here are {list}"), vec![fix])
        }
        None => (format!("the known attributes here are {list}"), Vec::new()),
    };
    ParseError {
        code: "E0002",
        message: format!("unknown {what} `@{name}`"),
        hint: Some(hint),
        span,
        fixes,
    }
}

/// `@name` at `span` was already given to the same item.
pub(crate) fn repeated_attr(name: &str, span: Span) -> Option<ParseError> {
    (!REPEATABLE.contains(&name)).then(|| ParseError {
        code: "E0002",
        message: format!("duplicate attribute `@{name}`"),
        hint: Some("remove one of them".into()),
        span,
        fixes: Vec::new(),
    })
}

/// Edits that turn `a` into `b`; swapping two neighbours is one edit.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if i == 0 || j == 0 {
                d[i][j] = i + j;
                continue;
            }
            let replace = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = replace.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}
