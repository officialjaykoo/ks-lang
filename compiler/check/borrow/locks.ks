// A `Mutex` or `RwLock` may not be locked while something waits: everyone who wants the lock would wait with it. A function that gets an
// `Io` may wait, and the guard of a lock is a value that borrows from it, so the check of loans knows which locks are held. The `drop` of
// a type may not wait either.

use base.names
use check.borrow.access
use check.borrow.access.Accesses
use check.borrow.access.Arg
use check.borrow.access.Conv
use check.borrow.access.Step
use check.ty.bounds
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Body
use check.borrow.loans.Loans
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.views
use parse.tree.NONE
use parse.tree.NodeKind

pub comptime let OF_MUTEX: u32 = 0
pub comptime let OF_RW_LOCK: u32 = 1

// The kind of lock that a value of the type holds, because it is a guard or has one as a part, or `NONE`. An `enum`, like the result of
// `try_lock`, may hold none, so only what its patterns bind counts.
pub fn lock_in(inout h: Heads, s: Sources, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.Declared => {
            let lang = views.lang_of(h, s, ty)
            if lang == names.MUTEX_GUARD { return OF_MUTEX }
            if lang == names.READ_GUARD || lang == names.WRITE_GUARD { return OF_RW_LOCK }
            if h.is_std(ty) || h.decls.rows[checked item.row()].kind != NodeKind.Type { return NONE }
            for i in 0..h.fields_of(s, ty).unwrap_or(0) {
                let part = h.field(s, ty, i).unwrap_or(ty)
                let found = if part == ty { NONE } else { lock_in(&h, s, part) }
                if found != NONE { return found }
            }
        }
        Kind.Tuple => {
            for i in 0..h.pool.list(item).len() {
                let part = h.pool.list(item)[checked i]
                let found = lock_in(&h, s, part)
                if found != NONE { return found }
            }
        }
        Kind.Closure => {
            match h.closure(s, ty) {
                Some(info) => return lock_in(&h, s, info.taken),
                None => {}
            }
        }
        _ => {}
    }
    NONE
}

// The same, found out once for each type.
fn can_give_io(inout h: Heads, s: Sources, ty: u32) -> bool {
    if ty < check_types.FIXED_COUNT { return false }
    match h.io_givers.get(ty) {
        Some(gives) => return gives,
        None => {}
    }
    var seen = List[u32].new()
    let gives = gives_io(&h, s, ty, &seen)
    let _ = h.io_givers.insert(ty, gives)
    // If it does not, neither does anything in it.
    if !gives { for part in seen { let _ = h.io_givers.insert(part, false) } }
    gives
}

// Whether a function that gets a value of the type can wait with it. Std containers only store what they get.
fn gives_io(inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> bool {
    if bounds.implements(&h, s, h.decls.std_item(names.IO), ty).unwrap_or(false) { return true }
    let item = h.pool.item(ty)
    let is_declared = item.kind == Kind.Declared
    if item.kind == Kind.Array || item.kind == Kind.Slice || item.kind == Kind.SliceMut { return gives_io(&h, s, item.a, &seen) }
    if !is_declared && item.kind != Kind.Tuple { return false }
    if is_declared {
        if seen.contains(ty) { return false }
        seen.push(ty)
    }
    if is_declared && !h.is_std(ty) {
        for i in 0..h.fields_of(s, ty).unwrap_or(0) {
            let part = h.field(s, ty, i).unwrap_or(ty)
            if gives_io(&h, s, part, &seen) { return true }
        }
        return false
    }
    for i in 0..h.pool.list(item).len() {
        let part = h.pool.list(item)[checked i]
        if !h.is_value_id(part) && gives_io(&h, s, part, &seen) { return true }
    }
    false
}

impl Loans {
    // Notes that the result of a call holds a lock. An argument that moved into the call does not any more.
    pub fn note_lock(inout self, inout h: Heads, s: Sources, args: Slice[Arg], ret: u32, out: u32) {
        if !self.locks.is_empty() { self.locks.retain(fn(l) => !args.iter().any(fn(arg) => arg.conv == Conv.Move && arg.val == l.0)) }
        if out == NONE { return }
        let kind = lock_in(&h, s, ret)
        if kind != NONE { self.locks.push((out, kind)) }
    }

    // Fails if the call gets an `Io` while a lock is held, or in a `drop`.
    pub fn may_wait(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, of: access.Call, args: Slice[Arg], at: u32) -> bool {
        // Most calls get none.
        var gets = false
        for arg in args {
            gets |= if of.is_std { bounds.implements(&h, s, h.decls.std_item(names.IO), arg.ty).unwrap_or(false) } else { can_give_io(&h, s, arg.ty) }
        }
        if !gets { return true }
        // `Condvar.wait_on` unlocks the one that it gets.
        var unlocked = NONE
        for arg in args {
            if unlocked != NONE || !of.is_std || arg.place == NONE || views.lang_of(h, s, arg.ty) != names.MUTEX_GUARD { continue }
            if a.path(arg.place).depth == 0 && a.path(arg.place).step == Step.Local { unlocked = a.path(arg.place).number }
        }
        let (holder, kind) = self.held_lock(&h, s, body, &a, unlocked)
        if kind == NONE && !self.in_drop { return true }
        if self.in_drop { return self.fail_at(Wrong.DropWaits, NONE, NONE, 0, at) }
        self.fail_at(Wrong.LockedCall, holder, NONE, kind, at)
    }
}
