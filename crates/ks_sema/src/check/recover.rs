//! Goes on after an error, so that one run shows every mistake.
//!
//! There is no error type and no typed tree for wrong code. A statement that fails is left out, and
//! the names it declares are *broken*: a statement that looks one up fails too, without an error
//! of its own. A block with a statement that failed fails as a whole with [`reported`], so what is
//! around it is not checked against a type that nobody knows. All of this costs a correct program
//! one copy of the move state per statement.

use std::collections::HashSet;

use ks_syntax::{Expr, ExprKind, ItemKind, Span, Stmt, StmtKind};

use crate::hir::Ty;
use crate::std_index::is_in_std;

use super::modules::PRELUDE_MOD;
use super::mono::MonoContext;
use super::{FnChecker, ModuleError, SemaError, SourceModule};

/// What a check that failed returns if its error is in `MonoContext::errors` already, or follows
/// from one that is.
pub(super) fn reported() -> SemaError {
    SemaError { code: "", message: String::new(), hint: None, span: Span::new(0, 0), fixes: Vec::new() }
}

impl SemaError {
    pub(super) fn is_reported(&self) -> bool {
        self.code.is_empty()
    }

    /// The error at its use `span` if its place is in std, without the fixes that would edit std.
    fn out_of_std(mut self, span: Span) -> Self {
        if is_in_std(self.span) {
            self.span = span;
        }
        if !is_in_std(span) {
            self.fixes.retain(|f| !f.edits.iter().any(|edit| is_in_std(edit.span)));
        }
        self
    }
}

/// True if one of `names` is a word in `text`.
fn has_word(text: &str, names: &HashSet<String>) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| names.contains(word))
}

/// True if one of `names` is in the syntax tree that `text` shows with `{:?}`. The words outside of quotes are
/// names of the compiler: a type of the program may be called `Binary` too.
fn has_name(text: &str, names: &HashSet<String>) -> bool {
    let is_end = |c: Option<char>| matches!(c, Some('"' | '.'));
    names.iter().any(|name| {
        text.match_indices(name.as_str())
            .any(|(at, _)| {
                let before = &text[..at];
                is_end(before.chars().next_back()) && is_end(text[at + name.len()..].chars().next()) && !before.ends_with("StrLit(\"")
            })
    })
}

/// The functions and methods of the program, with their module.
pub(super) fn written_functions(modules: &[SourceModule]) -> Vec<(Option<usize>, Span)> {
    let mut out = Vec::new();
    for (idx, sm) in modules.iter().enumerate() {
        for item in &sm.ast.items {
            match &item.kind {
                ItemKind::Fn(f) => out.push((Some(idx), f.span)),
                ItemKind::Impl(i) => out.extend(i.methods.iter().map(|m| (Some(idx), m.def.span))),
                ItemKind::Trait(t) => out.extend(t.methods.iter().map(|m| (Some(idx), m.span))),
                _ => {}
            }
        }
    }
    out
}

/// A name that is not declared, or a binding that should be `var`, is one mistake, however often it
/// is used. Expects the errors in the order of the source.
pub(super) fn keep_first_of_each_mistake(errors: &mut Vec<ModuleError>, written: &[(Option<usize>, Span)]) {
    let function = |e: &ModuleError| {
        written.iter().position(|(m, s)| *m == e.mod_idx && s.start <= e.span.start && e.span.end <= s.end)
    };
    // Types with an unknown name in their declaration cannot be inferred where they are used.
    let is_wrong_declaration = errors.iter().any(|e| e.code == "E0005");
    let mut seen = HashSet::new();
    errors.retain(|e| {
        let immutable = ["immutable `", "immutable binding `"].iter().find_map(|t| e.message.split_once(t));
        let (what, function) = if let Some((_, name)) = immutable {
            (format!("immutable {}", name.split(['`', '.', '[']).next().unwrap_or_default()), function(e))
        } else if e.code == "E0003" {
            (e.message.split(" in closure").next().unwrap_or_default().to_string(), function(e))
        } else if matches!(e.code, "E0004" | "E0005") || e.message.starts_with("no field") || e.message.starts_with("no variant") {
            (e.message.clone(), None)
        } else {
            let needs_type = e.code == "E0014" || e.message.contains("requires a type annotation");
            return !needs_type || !is_wrong_declaration;
        };
        seen.insert((e.mod_idx, function, what))
    });
}

impl MonoContext<'_> {
    /// Adds an error of module `mod_id`, unless it is about an item that is wrong itself.
    pub(super) fn record(&mut self, mod_id: usize, mut e: SemaError) {
        if let Some((span, ty)) = self.lacks_copy.take()
            && span == e.span
            && matches!(e.code, "E0015" | "E0037")
        {
            e = self.or_derive_copy(mod_id, e, &ty);
        }
        let follows = has_word(&e.message, &self.broken_names);
        let is_retry = self.hide_borrowed_moves.as_ref().is_some_and(|around| borrowed_move(&e).is_some_and(|name| !around.contains(name)));
        self.hid_borrowed_move |= is_retry;
        self.failed = true;
        if e.is_reported() {
            return;
        }
        let e = ModuleError::new(mod_id, e);
        if follows || is_retry {
            self.hidden.get_or_insert(e);
        } else {
            self.errors.push(e);
        }
    }

    /// Adds errors that were found with stand-ins, except those that follow from a wrong declaration.
    pub(super) fn extend_errors(&mut self, found: Vec<ModuleError>) {
        for e in found {
            if has_word(&e.message, &self.broken_names) {
                self.failed = true;
                self.hidden.get_or_insert(e);
            } else {
                self.errors.push(e);
            }
        }
    }

    /// For an error in the declaration of an item of `mod_id`, found where it is used: records it
    /// there. The others are about the use at `span`, and so are those in std: nobody can mend them
    /// there, and the caller takes the place for one in its own module.
    pub(super) fn at_declaration<T>(&mut self, mod_id: usize, span: Span, r: Result<T, SemaError>) -> Result<T, SemaError> {
        r.map_err(|e| {
            let e = e.out_of_std(span);
            if mod_id == PRELUDE_MOD || e.is_reported() || e.span == span {
                return e;
            }
            self.record(mod_id, e);
            reported()
        })
    }

    /// Forgets the errors in a body from `from` on if it has some from another instance already.
    pub(super) fn keep_first_instance(&mut self, from: usize, mod_id: usize, body: Span) {
        let is_inside = |e: &ModuleError| {
            e.mod_idx == mod_id.checked_sub(1) && body.start <= e.span.start && e.span.end <= body.end
        };
        let key = (mod_id, body.start);
        if self.failed_bodies.contains(&key) {
            let mut i = 0;
            self.errors.retain(|e| {
                i += 1;
                i <= from || !is_inside(e)
            });
        } else if self.errors[from..].iter().any(is_inside) {
            self.failed_bodies.insert(key);
        }
    }
}

/// What a statement may have changed when it fails.
pub(super) struct Point {
    scopes: usize,
    loops: usize,
    region_depth: usize,
    modes: [bool; 6],
    moved: Vec<bool>,
    /// `None` if no field is moved.
    partial_moved: Option<Vec<HashSet<Vec<usize>>>>,
    uses_broken: bool,
    moved_in_defer: usize,
}

impl FnChecker<'_, '_> {
    /// True where an error does not end the check of the body.
    pub(super) fn recovers(&self) -> bool {
        !self.mono.first_error_only && self.mod_id != PRELUDE_MOD
    }

    pub(super) fn point(&self) -> Point {
        Point {
            scopes: self.scopes.len(),
            loops: self.loops.len(),
            region_depth: self.region_depth,
            modes: [
                self.in_defer,
                self.in_unsafe,
                self.in_relaxed,
                self.in_runtime_branch,
                self.starts_once,
                self.freezes_captures,
            ],
            moved: self.moved.clone(),
            partial_moved: self.partial_moved.iter().any(|p| !p.is_empty()).then(|| self.partial_moved.clone()),
            uses_broken: self.uses_broken.replace(false),
            moved_in_defer: self.moved_in_defer.len(),
        }
    }

    /// Ends the check of a statement or an expression that began at `point`. `Err` if it failed;
    /// its error is recorded then, and the state is that of `point`.
    pub(super) fn settle<T>(
        &mut self,
        point: Point,
        r: Result<T, SemaError>,
        text: impl FnOnce() -> String,
    ) -> Result<T, ()> {
        let uses_broken = self.uses_broken.replace(point.uses_broken);
        let e = match r {
            Ok(value) if !uses_broken => return Ok(value),
            Ok(_) => reported(),
            Err(e) => e,
        };
        self.scopes.truncate(point.scopes);
        self.loops.truncate(point.loops);
        self.moved_in_defer.truncate(point.moved_in_defer);
        self.region_depth = point.region_depth;
        [
            self.in_defer,
            self.in_unsafe,
            self.in_relaxed,
            self.in_runtime_branch,
            self.starts_once,
            self.freezes_captures,
        ] = point.modes;
        if e.code == "E0011" {
            self.forgive_moves(&e.message);
        }
        let known = point.moved.len().min(self.moved.len());
        for id in 0..self.moved.len() {
            let is_open = id >= known || self.forgiven.contains(&id);
            self.moved[id] = !is_open && point.moved[id];
            match &point.partial_moved {
                Some(before) if !is_open => self.partial_moved[id].clone_from(&before[id]),
                _ => self.partial_moved[id].clear(),
            }
        }
        if !e.is_reported() && !uses_broken && !(self.has_broken_names() && has_name(&text(), &self.mono.broken_names)) {
            self.mono.record(self.mod_id, e);
        }
        Err(())
    }

    fn has_broken_names(&self) -> bool {
        !self.mono.broken_names.is_empty()
    }

    /// One use of a moved value is an error, and not each one after it.
    fn forgive_moves(&mut self, message: &str) {
        let name = message.split('`').nth(1).unwrap_or_default();
        let root = name.split(['.', '[']).next().unwrap_or_default();
        match self.lookup_local(root) {
            Some(id) => self.forgiven.extend([id]),
            None => self.forgiven.extend(0..self.moved.len()),
        }
    }

    /// Checks one statement. `Err` if it failed: the names it declares are broken then.
    pub(super) fn check_stmt_or_recover(&mut self, stmt: &Stmt, out: &mut Vec<crate::hir::HirStmt>) -> Result<(), ()> {
        let point = self.point();
        let r = self.check_stmt(stmt, out);
        let settled = self.settle(point, r, || format!("{stmt:?}"));
        if settled.is_err() {
            match &stmt.kind {
                StmtKind::Binding { name, .. } => self.declare_broken(name),
                StmtKind::TupleBinding { names, .. } => names.iter().for_each(|n| self.declare_broken(n)),
                // Its new value is gone, so an older move says nothing about it.
                StmtKind::Assign { target, .. } => {
                    if let Some(id) = assigned_name(target).and_then(|n| self.find_local(n)) {
                        self.forgiven.insert(id);
                        self.moved[id] = false;
                        self.partial_moved[id].clear();
                    }
                }
                _ => {}
            }
        }
        settled
    }

    /// Checks an expression only for its errors: something next to it failed already. `knows_type`
    /// is false if its type should have come from there.
    pub(super) fn check_for_errors(&mut self, expr: &Expr, expected: Option<&Ty>, knows_type: bool) {
        let point = self.point();
        let r = self.check_expr(expr, expected).map_err(|e| {
            let may_follow = !knows_type && matches!(e.code, "E0014" | "E0039" | "E0006" | "E0013");
            if may_follow { reported() } else { e }
        });
        let _ = self.settle(point, r, || format!("{expr:?}"));
    }

    fn declare_broken(&mut self, name: &str) {
        let id = self.add_local_with_drop(name.to_string(), Ty::Unit, true, false, false);
        self.broken.insert(id);
    }
}

/// The variable of which `e` says that it is borrowed, so that nothing moves out of it.
pub(super) fn borrowed_move(e: &SemaError) -> Option<&str> {
    let (_, rest) = e.message.split_once("cannot move out of borrowed value `")?;
    rest.split(['`', '.', '[']).next()
}

fn assigned_name(target: &Expr) -> Option<&str> {
    match &target.kind {
        ExprKind::Ident(name) => Some(name),
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } | ExprKind::Index { base, .. } => assigned_name(base),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ks_syntax::{Applicability, Fix};

    use super::*;
    use crate::std_index::STD_START;

    #[test]
    fn an_error_leaves_std_without_fixes_there() {
        let (used, in_std) = (Span::new(30, 40), Span::new(STD_START + 30, STD_START + 40));
        let fix = |span| Fix::single("a fix", Applicability::MachineApplicable, span, "x");
        let e = |span| SemaError { fixes: vec![fix(in_std), fix(used)], span, ..crate::check::err("no", span) };
        let moved = e(in_std).out_of_std(used);
        assert_eq!((moved.span, moved.fixes.len(), moved.fixes[0].edits[0].span), (used, 1, used));
        let own = e(Span::new(1, 2)).out_of_std(used);
        assert_eq!((own.span, own.fixes.len()), (Span::new(1, 2), 1));
        // One item of std that uses another.
        let inside = e(in_std).out_of_std(Span::new(STD_START, STD_START + 9));
        assert_eq!((inside.span.start, inside.fixes.len()), (STD_START, 2));
    }
}
