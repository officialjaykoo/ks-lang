//! What the program may have meant by a name that a type does not have.

use ks_syntax::attrs::edit_distance;
use ks_syntax::{Applicability, Expr, ExprKind, Fix, Span};

use crate::hir::{HirExpr, LangItem, Ty};

use crate::std_index::{self, Kind};
use super::modules::{is_visible, TargetKey};
use super::{err, FnChecker, SemaError};

/// Names from other languages, and what they may be called here. The first one that the type has is
/// meant. An operator is always one that it has.
const OTHER_NAMES: &[(&[&str], &[&str])] = &[
    (&["read_to_end", "read_bytes"], &["read_all_bytes"]),
    (&["read_to_string", "read_stdin", "read_input", "stdin", "read", "slurp"], &["read_all"]),
    (&["readline", "getline", "gets", "input", "next_line", "read_until"], &["read_line"]),
    (&["lines", "read_lines"], &["read_line"]),
    (&["write", "write_all", "write_str", "puts", "printf"], &["print", "write_bytes"]),
    (&["reduce_sum", "reduce_add", "reduce_plus", "horizontal_sum", "horizontal_add", "hsum", "hadd", "add_across", "sum_across"], &["sum"]),
    (&["reduce_mul", "reduce_product", "horizontal_product"], &["product"]),
    (&["hmin", "horizontal_min", "min_across", "min_element"], &["reduce_min"]),
    (&["hmax", "horizontal_max", "max_across", "max_element"], &["reduce_max"]),
    (&["movemask", "move_mask", "to_bits", "bitmask"], &["to_bitmask"]),
    (&["blend", "if_then_else"], &["select"]),
    (&["fma", "fmadd"], &["mul_add"]),
    (&["reduce_or", "any_true"], &["any"]),
    (&["reduce_and", "all_true"], &["all"]),
    (&["from_slice", "loadu"], &["load"]),
    (&["broadcast", "set1"], &["splat"]),
    (&["lt", "simd_lt", "cmp_lt", "cmplt"], &["<"]),
    (&["le", "simd_le", "cmp_le", "cmple"], &["<="]),
    (&["gt", "simd_gt", "cmp_gt", "cmpgt"], &[">"]),
    (&["ge", "simd_ge", "cmp_ge", "cmpge"], &[">="]),
    (&["eq", "simd_eq", "cmp_eq", "cmpeq"], &["=="]),
    (&["ne", "simd_ne", "cmp_ne", "cmpne"], &["!="]),
    (&["append", "add", "push_back", "emplace_back"], &["push", "push_str", "push_back", "insert"]),
    (&["extend", "append_all", "push_all", "add_all"], &["extend_from_slice", "push_slice", "push_str"]),
    (&["shift", "popleft"], &["pop_front"]),
    (&["unshift", "appendleft"], &["push_front"]),
    (&["pop_last"], &["pop", "pop_back"]),
    (&["length", "size"], &["len", "byte_len"]),
    (&["char_count", "num_chars"], &["count_chars"]),
    (&["empty"], &["is_empty"]),
    (&["has_key", "has", "containsKey", "includes"], &["contains_key", "contains"]),
    (&["put", "set_item"], &["insert", "set"]),
    (&["delete", "erase", "del"], &["remove"]),
    (&["entry", "get_or_insert", "setdefault"], &["update"]),
    (&["copy", "dup"], &["clone"]),
    (&["get"], &["value"]),
    (&["index_of", "indexOf", "position"], &["find", "binary_search"]),
    (&["parse", "to_int", "atoi"], &["try_parse_i64", "try_parse"]),
    (&["split_whitespace", "split_ascii_whitespace"], &["split"]),
    (&["strip"], &["trim"]),
    (&["lstrip", "trim_left"], &["trim_start"]),
    (&["rstrip", "trim_right", "trim_end_matches"], &["trim_end"]),
    (&["upper", "to_upper", "to_uppercase", "toupper"], &["uppercased"]),
    (&["lower", "to_lower", "to_lowercase", "tolower"], &["lowercased"]),
    (&["repeat"], &["repeated"]),
    (&["replace", "replace_all"], &["replaced"]),
    (&["join", "concat"], &["joined"]),
    (&["atof", "to_float", "parse_float"], &["try_parse_f64"]),
    (&["to_owned"], &["to_string"]),
    (&["to_str"], &["as_str"]),
    (&["shrink_to_fit"], &["shrink"]),
    (&["expect"], &["unwrap"]),
    (&["get_or", "value_or"], &["unwrap_or"]),
    (&["is_digit", "isdigit", "is_numeric"], &["is_ascii_digit"]),
    (&["is_hexdigit", "is_hex_digit", "isxdigit"], &["is_ascii_hexdigit"]),
    (&["is_alphabetic", "is_alpha", "isalpha"], &["is_ascii_alphabetic"]),
    (&["is_alphanumeric", "is_alnum", "isalnum"], &["is_ascii_alphanumeric"]),
    (&["is_uppercase", "is_upper", "isupper"], &["is_ascii_uppercase"]),
    (&["is_lowercase", "is_lower", "islower"], &["is_ascii_lowercase"]),
];

/// The methods that the compiler itself gives these types.
pub(super) const SIMD_METHODS: &[&str] = &[
    "get", "set", "store", "min", "max", "min_fast", "max_fast", "abs", "sqrt", "approx_recip_sqrt", "approx_recip", "floor", "ceil", "round", "mul_add", "sum", "product", "reduce_min",
    "reduce_max", "shuffle", "table_lookup_16", "table_lookup_16_fast",
];
pub(super) const SIMD_FUNCTIONS: &[&str] = &["splat", "from", "load"];
pub(super) const MASK_METHODS: &[&str] = &["any", "all", "to_bitmask", "select"];

/// Those of `known` that `name` is probably a mistake for, as rustc does it: the same but for upper
/// and lower case, or one edit for each three letters, or the same words in another order.
fn closest<'n>(name: &str, known: &[&'n str]) -> Vec<&'n str> {
    let words = |s: &str| {
        let mut words: Vec<String> = s.split('_').map(str::to_lowercase).collect();
        words.sort();
        words
    };
    let distance = |k: &str| if k.eq_ignore_ascii_case(name) || words(k) == words(name) { 0 } else { edit_distance(name, k) };
    let most = |k: &str| k.len().max(name.len()) / 3;
    let close: Vec<(usize, &str)> = known.iter().map(|k| (distance(k), *k)).filter(|(d, k)| *d <= most(k)).collect();
    let best = close.iter().map(|(d, _)| *d).min();
    let mut out: Vec<&str> = close.into_iter().filter(|(d, _)| Some(*d) == best).map(|(_, k)| k).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn quoted(names: &[&str], sep: &str) -> String {
    names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(sep)
}

/// The one of `known` that `name` probably means, as a hint. `ksc doc` uses it too.
pub fn name_suggestion(name: &str, on: &str, known: &[&str]) -> Option<String> {
    let is_operator = |n: &str| !n.starts_with(|c: char| c.is_ascii_alphabetic());
    let other = (OTHER_NAMES.iter().filter(|(theirs, _)| theirs.contains(&name)))
        .find_map(|(_, ours)| ours.iter().find(|o| known.contains(o) || (is_operator(o) && on.starts_with("Simd"))));
    if let Some(ours) = other {
        return Some(if is_operator(ours) {
            format!("compare with the operator `{ours}`, which gives a `Mask`")
        } else if ours.starts_with("is_ascii_") {
            // Those of Rust without `ascii` also take the letters and digits of Unicode.
            format!("in KS-Lang this is `{ours}`, which is false for all that is not ASCII")
        } else {
            format!("in KS-Lang this is `{ours}`")
        });
    }
    let close = closest(name, known);
    (!close.is_empty()).then(|| format!("did you mean {}?", quoted(&close, " or ")))
}

/// The hint for `name`, which `on` does not have. It has `known`.
pub(super) fn hint(name: &str, on: &str, known: &[&str]) -> String {
    // The compiler itself gives these a `clone`, so it is not in `known`.
    let is_built_in = on == "Str" || on.starts_with("Array[") || on.starts_with(|c: char| c == '(' || c.is_ascii_lowercase());
    if is_built_in && matches!(name, "copy" | "dup") {
        return "in KS-Lang this is `clone`".into();
    }
    if let Some(hint) = name_suggestion(name, on, known) {
        return hint;
    }
    let mut all = known.to_vec();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() { format!("`{on}` has no methods") } else { format!("`{on}` has: {}", quoted(&all, ", ")) }
}

impl FnChecker<'_, '_> {
    /// The names of what can be called on a value of type `ty`, or, without `on_value`, on `ty`.
    fn names_on(&self, tk: &TargetKey, ty: Option<&Ty>, on_value: bool) -> Vec<&str> {
        let mono = &self.mono;
        let mut names = Vec::new();
        for (module, name, is_pub, has_self) in mono.impls.methods(tk) {
            if has_self == on_value && is_visible(self.mod_id, module, is_pub) {
                names.push(name);
            }
        }
        for key in &mono.impls.traits_of(tk) {
            if *key == mono.lang_key(LangItem::Drop) {
                continue;
            }
            if mono.is_private_of_std(self.mod_id, key) {
                continue;
            }
            let methods = mono.trait_defs[key].1.methods.iter();
            names.extend(methods.filter(|m| m.params.first().is_some_and(|p| p.is_self) == on_value).map(|m| m.name.as_str()));
        }
        if ty.is_some_and(|ty| on_value && mono.implements_trait(&mono.lang_key(LangItem::Iter), ty)) {
            names.extend(super::methods::ITER_METHODS);
        }
        names.retain(|n| !n.starts_with("__"));
        names
    }

    /// The hint for `x.method()`, where `x` has type `ty`.
    pub(super) fn method_hint(&self, ty: &Ty, method: &str) -> Option<String> {
        let on = self.show(ty);
        if let Ty::Array { .. } = ty {
            let known = self.names_on(&TargetKey::Slice, None, true);
            let hint = if known.contains(&method) { format!("`[..]` makes a view, which has it: `xs[..].{method}(..)`") } else { hint(method, &on, &known) };
            return Some(hint);
        }
        let tk = TargetKey::from_ty(ty, self.mono)?;
        if self.names_on(&tk, None, false).contains(&method) {
            let name = tk.display_name();
            return Some(format!("`{method}` belongs to the type, not to a value: `{name}.{method}(..)`"));
        }
        Some(hint(method, &on, &self.names_on(&tk, Some(ty), true)))
    }

    /// The error for `Type.name()`, which is not there. `variants` are those of an enum.
    pub(super) fn no_function_on(&self, tk: &TargetKey, name: &str, variants: &[&str], span: Span) -> SemaError {
        let on = tk.display_name();
        let mut e = err(format!("undefined function `{on}.{name}`"), span);
        let mut known = self.names_on(tk, None, false);
        known.extend(variants);
        e.hint = Some(if self.names_on(tk, None, true).contains(&name) {
            format!("`{name}` is called on a value, not on the type: `x.{name}(..)`")
        } else {
            hint(name, on, &known)
        });
        e
    }

    pub(super) fn function_hint(&self, name: &str) -> Option<String> {
        let imported = self.mono.mod_scopes[self.mod_id].imported_items.keys().map(String::as_str);
        let own = self.mono.fn_defs.own().filter(|((module, _), _)| *module == self.mod_id).map(|((_, n), _)| n.as_str());
        let std = std_index::decls().iter().filter(|d| d.kind == Kind::Fn && d.is_pub);
        let known: Vec<&str> = own.chain(std.map(|d| d.name)).chain(imported).filter(|n| !n.starts_with("__")).collect();
        let close = closest(name, &known);
        (!close.is_empty()).then(|| format!("did you mean {}?", quoted(&close, " or ")))
    }

    fn is_string(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(id) if self.mono.structs[*id].lang == Some(LangItem::String))
    }

    /// Says how to get from a `String` to a `Str` and back, where one stands for the other.
    pub(super) fn text_hint(&self, e: &mut SemaError, wanted: &Ty, found: &Ty, expr: &Expr) {
        let (call, hint) = if *wanted == Ty::Str && self.is_string(found) {
            (".as_str()", "`.as_str()` is a view of a `String`; it copies nothing")
        } else if *found == Ty::Str && self.is_string(wanted) {
            (".to_string()", "`.to_string()` makes a `String` with a copy of the text")
        } else {
            return;
        };
        e.hint = Some(hint.into());
        // A view of a value without a name may not live long enough.
        let has_name = matches!(expr.kind, ExprKind::Ident(_) | ExprKind::Field { .. });
        if has_name || (call == ".to_string()" && matches!(expr.kind, ExprKind::StrLit(_) | ExprKind::Call { .. } | ExprKind::MethodCall { .. })) {
            let at = Span { start: expr.span.end, end: expr.span.end };
            e.fixes.push(Fix::single(format!("add `{call}`"), Applicability::MachineApplicable, at, call));
        }
    }

    /// Like `consume_if_non_copy`, for a value that has to be a `wanted`. A `String` that cannot be
    /// moved here, where a `Str` is needed, does not have to be moved.
    pub(super) fn consume_for(&mut self, value: HirExpr, wanted: Option<&Ty>, expr: &Expr, what: &str) -> Result<HirExpr, SemaError> {
        let found = value.ty.clone();
        let moved = self.consume_if_non_copy(value);
        match wanted {
            Some(wanted) if moved.is_err() && *wanted == Ty::Str && self.is_string(&found) => Err(self.mismatch(what, wanted, &found, expr, expr.span)),
            _ => moved,
        }
    }

    /// `message` is about the local `root`, which would have to be a `var`.
    pub(super) fn immutable(&self, message: String, root: usize, span: Span) -> SemaError {
        let mut e = err(message, span);
        if matches!(self.locals[root].ty, Ty::SliceMut(_)) {
            e.hint = Some("this needs a `SliceMut` that is a `var`: after `var w = v`, `w` writes to the same elements".into());
        }
        e
    }

    /// `expr`, of type `found`, is passed or assigned where `wanted` is needed.
    pub(super) fn mismatch(&mut self, what: &str, wanted: &Ty, found: &Ty, expr: &Expr, span: Span) -> SemaError {
        let mut e = err(format!("{what}: expected `{}`, found `{}`", self.show(wanted), self.show(found)), span);
        self.text_hint(&mut e, wanted, found, expr);
        let (Ty::SliceMut(a), Ty::Slice(b), ExprKind::Slice { base, .. }) = (wanted, found, &expr.kind) else { return e };
        let Ok(ty) = self.peek_expr_type(base) else { return e };
        let has_view = |tk: &TargetKey| self.names_on(tk, None, true).contains(&"as_slice_mut");
        if a != b || !TargetKey::from_ty(&ty, self.mono).is_some_and(|tk| has_view(&tk)) {
            return e;
        }
        let at = Span { start: base.span.end, end: base.span.end };
        let is_mutable = super::moves::try_expr_root_local(base, self).is_some_and(|l| self.locals[l].mutable);
        let needs = if is_mutable { "" } else { ", where the list is a `var` or an `inout` parameter" };
        e.hint = Some(format!("a range of a `{}` can only be read; one to write in is `xs.as_slice_mut()[a..b]`{needs}", self.show(&ty)));
        // An element of a variable may be behind a view that can only be read.
        let mut root = &**base;
        while let ExprKind::Field { base, .. } = &root.kind {
            root = base;
        }
        if is_mutable && matches!(root.kind, ExprKind::Ident(_)) {
            e.fixes.push(Fix::single("take the range of `.as_slice_mut()`", Applicability::MachineApplicable, at, ".as_slice_mut()"));
        }
        e
    }

    /// `for x in expr`, where `expr` is a temporary of type `ty`, which is not an `Iter`.
    pub(super) fn not_a_loop(&self, expr: &Expr, ty: &Ty) -> SemaError {
        let mut e = err(format!("type `{}` does not implement trait `Iter` (required by `for ... in`)", self.show(ty)), expr.span);
        let is_text = matches!(ty, Ty::Str) || matches!(ty, Ty::Struct(id) if self.mono.structs[*id].lang == Some(LangItem::String));
        let names = TargetKey::from_ty(ty, self.mono).map_or(Vec::new(), |tk| self.names_on(&tk, None, true));
        if is_text {
            e.hint = Some("say what to go through: `.chars()`, `.bytes()`, `.lines()` or `.split(..)`".into());
        } else if matches!(ty, Ty::Array { .. }) {
            e.hint = Some("go through a view of the array, `a[..]`, where `a` is a variable".into());
        } else if names.contains(&"into_iter") {
            e.hint = Some("this value has no name, so the loop has to take its elements: add `.into_iter()`".into());
            if matches!(expr.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. }) {
                let at = Span { start: expr.span.end, end: expr.span.end };
                e.fixes.push(Fix::single("add `.into_iter()`", Applicability::MachineApplicable, at, ".into_iter()"));
            }
        }
        e
    }
}
