// Errors as they are shown, of all stages: a code, a text, a place and fixes.

@derive(Copy, Eq, Debug)
pub type Span {
    pub start: u32,
    pub end: u32,
}

@derive(Copy, Eq, Show)
pub enum Code { E0001, E0002, E0003, E0004, E0005, E0006, E0007, E0008, E0009, E0010, E0011, E0012, E0013, E0014, E0015, E0016, E0017, E0018, E0019, E0020, E0021, E0022, E0023, E0024, E0025, E0026, E0027, E0028, E0029, E0030, E0031, E0032, E0033, E0034, E0035, E0036, E0037, E0038, E0039, E0040, E0041, E0042, E0043, E0044, E0045, E0046, E0047, E0048, E0049, E0050, E0051, E0052, E0053, E0054, E0055, E0056, E0057, E0058, E0059, E0060, E0061, E0062, E0063, E0064, E0065 }

// How safe a fix is to apply without a look at it.
@derive(Copy, Eq, Show)
pub enum Applicability { MachineApplicable, MaybeIncorrect }

@derive(Clone)
pub type TextEdit {
    pub span: Span,
    pub replacement: String,
    pub label: String,
}

@derive(Clone)
pub type Fix {
    pub label: String,
    pub applicability: Applicability,
    pub edits: List[TextEdit],
    // Those in other files.
    pub elsewhere: List[FarEdit],
}

@derive(Clone)
pub type FarEdit {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub edit: TextEdit,
}

// An error as it is shown.
pub type Report {
    pub code: Code,
    pub message: String,
    pub hint: Option[String],
    pub span: Span,
    pub fixes: List[Fix],
}

impl Clone for Report {
    fn clone(self) -> Report {
        let hint = match self.hint {
            Some(text) => Some(text.clone()),
            None => None,
        }
        Report(code: self.code, message: self.message.clone(), hint: hint, span: self.span, fixes: self.fixes.clone())
    }
}

impl Report {
    pub fn new(code: Code, message: Str, move hint: Option[String], span: Span) -> Report {
        Report(code: code, message: message.to_string(), hint: hint, span: span, fixes: List.new())
    }

    pub fn plain(move message: String, span: Span) -> Report {
        Report(code: Code.E0002, message: message, hint: None, span: span, fixes: List.new())
    }

    pub fn hinted(code: Code, message: Str, hint: Str, span: Span) -> Report {
        Report(code: code, message: message.to_string(), hint: Some(hint.to_string()), span: span, fixes: List.new())
    }

    // With one fix that replaces `span`.
    pub fn replacing(move self, label: Str, replacement: Str) -> Report {
        let span = self.span
        self.replacing_at(span, label, replacement)
    }

    pub fn replacing_at(move self, span: Span, label: Str, replacement: Str) -> Report {
        self.fixed(label, one_edit(span, label, replacement))
    }

    // The same for a fix that may be wrong: only the programmer knows.
    pub fn maybe_replacing_at(move self, span: Span, label: Str, replacement: Str) -> Report {
        var fixed = self.replacing_at(span, label, replacement)
        fixed.fixes[checked 0].applicability = Applicability.MaybeIncorrect
        fixed
    }

    pub fn fixed(move self, label: Str, move edits: List[TextEdit]) -> Report {
        var fixes = List[Fix].with_capacity(1)
        fixes.push(Fix(label: label.to_string(), applicability: Applicability.MachineApplicable, edits: edits, elsewhere: List.new()))
        Report(code: self.code, message: self.message, hint: self.hint, span: self.span, fixes: fixes)
    }
}

pub fn one_edit(span: Span, label: Str, replacement: Str) -> List[TextEdit] {
    var edits = List[TextEdit].with_capacity(2)
    edits.push(TextEdit(span: span, replacement: replacement.to_string(), label: label.to_string()))
    edits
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
            var best = replace.min(d[checked at - width] + 1).min(d[checked at - 1] + 1)
            if i > 1 && j > 1 && a[checked i - 1] == b[checked j - 2] && a[checked i - 2] == b[checked j - 1] {
                best = best.min(d[checked at - 2 * width - 2] + 1)
            }
            d[checked at] = best
        }
    }
    d[checked a.len() * width + b.len()]
}

// How far a name is from one that exists: 0 also for other upper and lower case, and for the same words in another order.
pub fn name_distance(name: Str, known: Str) -> usize {
    if words_of(name) == words_of(known) { 0 } else { edit_distance(name, known) }
}

fn words_of(name: Str) -> String {
    let small = name.to_string().lowercased()
    var words = List[Str].new()
    for word in small.as_str().split("_") { words.push(move word) }
    words.sort()
    var all = String.new()
    for word in words { all.write_format(f"{word}_") }
    all
}
