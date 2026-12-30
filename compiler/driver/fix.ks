// `ksc fix`: puts the fixes of the errors into the files, again and again, because each round finds what the errors before it did hide.

use base.errors.Applicability
use base.errors.Fix
use base.errors.TextEdit
use driver.commands
use driver.options.Options
use driver.show
use driver.show.Shown
use driver.system.System

comptime let ROUNDS: usize = 50

type Changed {
    path: String,
    src: String,
    edits: List[TextEdit],
}

// The text after all edits, or nothing if they cannot be made or change nothing.
fn edited(src: Str, edits: List[TextEdit]) -> Option[String] {
    var order = edits.clone()
    // Several new lines at one place are in the order of the alphabet.
    order.sort_by_key(fn(edit) => (edit.span.start, edit.span.end, edit.replacement.clone()))
    var made = String.new()
    var at = 0usize
    for edit in order {
        let (start, end) = (edit.span.start.to_usize(), edit.span.end.to_usize())
        if start < at || end < start || !is_boundary(src, start) || !is_boundary(src, end) { return None }
        made.push_str(src[checked at..start])
        made.push_str(edit.replacement.as_str())
        at = end
    }
    made.push_str(src[checked at..])
    if made.as_str() == src { None } else { Some(made) }
}

fn is_boundary(text: Str, at: usize) -> bool {
    if at >= text.byte_len() { return at == text.byte_len() }
    text.as_bytes()[at] & 0xC0 != 0x80
}

fn is_new_line(edit: TextEdit) -> bool { edit.span.start == edit.span.end && edit.replacement.ends_with("\n") }

fn overlap(a: TextEdit, b: TextEdit) -> bool {
    if a.span.start < b.span.end && b.span.start < a.span.end { return true }
    a.span.start == b.span.start && !(is_new_line(a) && is_new_line(b) && a.replacement != b.replacement)
}

fn picked(of: Shown, takes_unsure: bool) -> Option[Fix] {
    for fix in of.report.fixes {
        if !fix.edits.is_empty() && (takes_unsure || fix.applicability == Applicability.MachineApplicable) { return Some(fix.clone()) }
    }
    None
}

// Takes a fix for each error that has one, in the order of the errors, except where it overlaps one before it. Gives how many, and the files.
fn collect(errors: List[Shown], o: Options) -> (usize, List[Changed]) {
    var (count, files) = (0usize, List[Changed].new())
    for of in errors {
        // An error in std or in another package has no file to change.
        if of.is_std || o.packages.iter().skip(1).any(fn(other) => of.path.starts_with(other.folder.as_str())) { continue }
        let src = match of.src {
            Some(src) => src.clone(),
            None => continue,
        }
        let fix = match picked(of, o.takes_unsure) {
            Some(fix) => fix,
            None => continue,
        }
        if edited(src.as_str(), fix.edits).is_none() { continue }
        var which = 0usize
        while which < files.len() && files[which].path != of.path { which += 1 }
        if which == files.len() { files.push(Changed(path: of.path.clone(), src: src, edits: List.new())) }
        if fix.edits.iter().any(fn(edit) => files[checked which].edits.iter().any(fn(other) => overlap(edit, other))) { continue }
        for edit in fix.edits { files[checked which].edits.push(edit.clone()) }
        count += 1
    }
    (count, files)
}

fn line(lines: List[String], at: usize) -> Option[Str] { if at < lines.len() { Some(lines[at].as_str()) } else { None } }

fn is_same(old: List[String], new: List[String], at: usize) -> bool {
    match line(old, at) {
        Some(one) => match line(new, at) {
            Some(other) => one == other,
            None => false,
        },
        None => line(new, at).is_none(),
    }
}

fn smaller(a: usize, b: usize) -> usize { if a < b { a } else { b } }

fn difference(path: Str, old_text: Str, new_text: Str) -> String {
    var made = f"--- a/{path}\n+++ b/{path}\n".to_string()
    var (old, new) = (List[String].new(), List[String].new())
    for text in old_text.lines() { old.push(text.to_string()) }
    for text in new_text.lines() { new.push(text.to_string()) }
    let most = if old.len() > new.len() { old.len() } else { new.len() }
    var i = 0usize
    while i < most {
        if is_same(old, new, i) {
            i += 1
            continue
        }
        let start = i
        while i < most && !is_same(old, new, i) { i += 1 }
        let (gone, come) = (smaller(old.len(), i), smaller(new.len(), i))
        made.write_format(f"@@ -{start + 1},{if gone > start { gone - start } else { 0 }} +{start + 1},{if come > start { come - start } else { 0 }} @@\n")
        for k in start..gone { made.write_format(f"-{old[checked k]}\n") }
        for k in start..come { made.write_format(f"+{new[checked k]}\n") }
    }
    made
}

pub fn fix[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[(), String] {
    let rounds = os.variable("KSC_FIX_MAX_ROUNDS").unwrap_or(String.new()).try_parse_usize().unwrap_or(ROUNDS)
    var (before, now) = (Map[String, String].new(), Map[String, String].new())
    var (made, round) = (0usize, 0usize)
    var errors = List[Shown].new()
    loop {
        errors = commands.errors_of(os, io, o, now)
        if round == rounds { break }
        round += 1
        let (count, files) = collect(errors, o)
        var is_changed = false
        for of in files {
            match edited(of.src.as_str(), of.edits) {
                Some(text) => {
                    if !before.contains_key(of.path) { let _ = before.insert(of.path.clone(), of.src.clone()) }
                    let _ = now.insert(of.path.clone(), move text)
                    is_changed = true
                }
                None => {}
            }
        }
        if !is_changed { break }
        made += count
    }
    var paths = List[String].new()
    for (path, old) in before.iter() { if now.get(path).unwrap() != old { paths.push(path.clone()) } }
    paths.sort()
    for path in paths {
        let text = now.get(path).unwrap().clone()
        if o.is_dry { io.print(difference(path.as_str(), before.get(path).unwrap().as_str(), text.as_str()).as_str()) } else if io.write_file(path.as_str(), text.as_str()).is_err() { return Err(f"cannot write {path}".to_string()) }
    }
    if o.is_dry { io.eprintln(f"ksc fix: {made} fix(es) would be applied across {paths.len()} file(s) (dry run)") } else { io.eprintln(f"ksc fix: applied {made} fix(es) to {paths.len()} file(s)") }
    if errors.is_empty() { return Ok(()) }
    io.eprint(show.all(errors, o.is_json).as_str())
    Err(String.new())
}
