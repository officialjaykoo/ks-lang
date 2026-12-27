//! Canonical diagnostic error code catalog and structured fix types for KS-Lang (`ksc explain <code>`).

use crate::lexer::Span;

/// How safe a suggested fix is to apply automatically (mirrors `rustc`'s `Applicability`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applicability {
    /// Safe to apply automatically without changing user intent.
    MachineApplicable,
    /// Likely right, but may need human review.
    MaybeIncorrect,
}

impl Applicability {
    pub fn as_str(self) -> &'static str {
        match self {
            Applicability::MachineApplicable => "machine-applicable",
            Applicability::MaybeIncorrect => "maybe-incorrect",
        }
    }
}

/// One byte-span text replacement within a diagnostic fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub span: Span,
    pub replacement: String,
    pub label: String,
}

/// A structured fix suggestion attached to a compiler diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub label: String,
    pub applicability: Applicability,
    pub edits: Vec<TextEdit>,
}

impl Fix {
    /// Convenience constructor for a single-edit fix.
    pub fn single(
        label: impl Into<String>,
        applicability: Applicability,
        span: Span,
        replacement: impl Into<String>,
    ) -> Self {
        let label = label.into();
        Self {
            edits: vec![TextEdit {
                span,
                replacement: replacement.into(),
                label: label.clone(),
            }],
            label,
            applicability,
        }
    }
}

/// Escapes a string as a JSON string literal (including surrounding quotes).
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub struct ErrorInfo {
    pub code: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
}

macro_rules! error_entry {
    ($code:literal, $title:literal) => {
        ErrorInfo {
            code: $code,
            title: $title,
            explanation: include_str!(concat!("../../../docs/errors/", $code, ".md")),
        }
    };
}

pub const ERROR_CATALOG: &[ErrorInfo] = &[
    error_entry!("E0001", "Lexical error"),
    error_entry!("E0002", "Syntax error"),
    error_entry!("E0003", "Undefined variable"),
    error_entry!("E0004", "Undefined function or method"),
    error_entry!("E0005", "Unknown type or trait"),
    error_entry!("E0006", "Type mismatch"),
    error_entry!("E0007", "Duplicate definition"),
    error_entry!("E0008", "Cannot mutate immutable binding"),
    error_entry!("E0009", "Parameter convention mismatch"),
    error_entry!("E0010", "Exclusivity violation"),
    error_entry!("E0011", "Use of moved value"),
    error_entry!("E0012", "Non-exhaustive match"),
    error_entry!("E0013", "Unqualified enum variant"),
    error_entry!("E0014", "Generic argument or inference error"),
    error_entry!("E0015", "Unsatisfied trait bound"),
    error_entry!("E0016", "Invalid trait implementation"),
    error_entry!("E0017", "Trait coherence violation"),
    error_entry!("E0018", "Orphan rule violation"),
    error_entry!("E0019", "Invalid `?` operator usage"),
    error_entry!("E0020", "Module or item not found"),
    error_entry!("E0021", "Private item access"),
    error_entry!("E0022", "Invalid operator or numeric conversion"),
    error_entry!("E0023", "Invalid defer or errdefer usage"),
    error_entry!("E0024", "Second-class view escape"),
    error_entry!("E0025", "Invalid Drop or internal intrinsic usage"),
    error_entry!("E0026", "Invalid closure capture or escape"),
    error_entry!("E0027", "Invalid format string or placeholder"),
    error_entry!("E0028", "Invalid @derive attribute"),
    error_entry!("E0029", "Compile-time evaluation error"),
    error_entry!("E0030", "Compile-time evaluation limit exceeded"),
    error_entry!("E0031", "Unsafe operation outside `unsafe`"),
    error_entry!("E0032", "Invalid FFI, `@c`, `@export`, or `@link` usage"),
    error_entry!("E0033", "Data-race safety violation (not Sendable or Sync)"),
    error_entry!("E0034", "Parallel loop (`par for`) disjointness or safety violation"),
    error_entry!("E0035", "Region escape or invalid region allocation"),
    error_entry!("E0036", "Vector loop (`vector for`) cannot be vectorized"),
    error_entry!("E0037", "Invalid `@soa` attribute or contiguous view"),
    error_entry!("E0038", "Conflicting extern declaration"),
    error_entry!("E0039", "Rust syntax habit in KS-Lang"),
    error_entry!("E0040", "Value used by a call and by a closure it can run"),
    error_entry!("E0041", "View used after the value it borrows from changed"),
    error_entry!("E0042", "`BlockingIo.new()` outside `main` and tests"),
    error_entry!("E0043", "`Mutex` or `RwLock` locked during an `Io` call"),
    error_entry!("E0044", "`Io` used in `drop`"),
    error_entry!("E0045", "`Io` kept in a `Box[fn]`"),
    error_entry!("E0046", "Condition not proven"),
    error_entry!("E0047", "Invalid `requires` or `checked`"),
    error_entry!("E0048", "Divisor not proven"),
    error_entry!("E0049", "Value not used"),
    error_entry!("E0050", "Two things on one line"),
    error_entry!("E0051", "Code that never runs"),
    error_entry!("E0052", "Variable never read"),
    error_entry!("E0053", "Number out of range"),
    error_entry!("E0054", "Value used with itself"),
    error_entry!("E0055", "Shift too far"),
    error_entry!("E0056", "Lock guard dropped at once"),
    error_entry!("E0057", "Placeholder in a plain string"),
    error_entry!("E0058", "Function that may wait calls itself"),
    error_entry!("E0059", "Wait where nothing can be interrupted"),
    error_entry!("E0060", "Thread blocked in a function that waits"),
    error_entry!("E0061", "Type that contains itself"),
    error_entry!("E0062", "`break` or `continue` outside of a loop"),
    error_entry!("E0063", "Type that cannot be `Copy`"),
    error_entry!("E0064", "Function that needs itself with larger types"),
];

/// What to read about an error, as `ksc doc TOPIC`. Only where the rule behind it needs more than the message
/// and its hint.
pub const ERROR_TOPICS: &[(&str, &str)] = &[
    ("E0002", "start"),
    ("E0011", "parameters"),
    ("E0019", "errors"),
    ("E0020", "modules"),
    ("E0023", "drop"),
    ("E0026", "closures"),
    ("E0027", "formatting"),
    ("E0029", "comptime"),
    ("E0031", "unsafe"),
    ("E0032", "c-calls"),
    ("E0033", "threads"),
    ("E0034", "par-for"),
    ("E0035", "regions"),
    ("E0036", "vector-for"),
    ("E0039", "habits"),
    ("E0046", "proofs"),
    ("E0047", "proofs"),
    ("E0048", "proofs"),
];

/// The topic of `ksc doc` that helps with this error.
pub fn error_topic(code: &str) -> Option<&'static str> {
    ERROR_TOPICS.iter().find(|(c, _)| *c == code).map(|(_, topic)| *topic)
}

pub fn lookup_error(code: &str) -> Option<&'static ErrorInfo> {
    let normalized = code.trim().to_ascii_uppercase();
    ERROR_CATALOG.iter().find(|e| e.code == normalized)
}
