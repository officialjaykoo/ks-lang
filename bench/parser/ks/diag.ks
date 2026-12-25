// Structured fixes of an error: `crates/ks_syntax/src/diag.rs` without the catalog of error pages.

use lexer.Span

// How safe a suggested fix is to apply automatically.
@derive(Eq, Show, Copy)
pub enum Applicability {
    // Safe to apply automatically without changing user intent.
    MachineApplicable,
    // Likely right, but may need human review.
    MaybeIncorrect,
}

// One byte-span text replacement within a diagnostic fix.
@derive(Debug)
pub type TextEdit {
    pub span: Span,
    pub replacement: String,
    pub label: String,
}

// A structured fix suggestion attached to a compiler diagnostic.
@derive(Debug)
pub type Fix {
    pub label: String,
    pub applicability: Applicability,
    pub edits: List[TextEdit],
}

impl Fix {
    // A fix with a single edit.
    pub fn single(label: Str, applicability: Applicability, span: Span, replacement: Str) -> Fix {
        var edits = List[TextEdit].with_capacity(1)
        edits.push(TextEdit(span: span, replacement: replacement.to_string(), label: label.to_string()))
        Fix(label: label.to_string(), applicability: applicability, edits: edits)
    }
}

// A list of one fix.
pub fn one_fix(move fix: Fix) -> List[Fix] {
    var fixes = List[Fix].with_capacity(1)
    fixes.push(move fix)
    fixes
}
