//! AST-level `@derive(...)` expansion for `Eq`, `Ord`, `Hash`, `Show`, `Debug`, and `Copyable`.
//! `Copy` has no methods: `check/copies.rs` looks for it. It includes `Copyable`.
//!
//! Expanding derives at the AST level before semantic analysis ensures that generated
//! `impl` blocks go through the exact same coherence, orphan-rule, trait-bound,
//! type-checking, move-checking, and monomorphization passes as hand-written `impl`s.

use ks_syntax::*;

use std::collections::HashSet;

use crate::check::{err, SemaError, OF_STD};

/// What `@derive` writes an `impl` for, also for tuples.
pub(crate) const SUPPORTED_DERIVES: &[&str] = &["Eq", "Ord", "Hash", "Show", "Debug", "Copyable"];

/// What derived code calls for the number of the variant that a `Self` has. No source can have this name.
pub(crate) const VARIANT_OF: &str = "std.__variant_of";

/// The method next to a derived `eq` that compares the fields of two values of the same variant.
pub(crate) const SAME_FIELDS: &str = "__eq.fields";

/// Expands all `@derive(...)` attributes in a module into appended `ItemKind::Impl` items.
pub fn expand_derives(module: &Module) -> (Module, Vec<(usize, SemaError)>) {
    let mut out_items = module.items.clone();
    let mut generated: Vec<Item> = Vec::new();
    let mut errors = Vec::new();
    let names = names_of(module);
    for (i, item) in module.items.iter().enumerate() {
        for attr in item.attrs.iter().filter(|a| a.name == "derive") {
            if let Err(e) = expand_derive(item, attr, &names, &mut generated) {
                errors.push((i, e));
            }
        }
    }
    out_items.extend(generated);
    (Module { items: out_items }, errors)
}

/// The names that the module declares and imports.
fn names_of(module: &Module) -> HashSet<&str> {
    let name = |item| match item {
        &ItemKind::Type(TypeDef { ref name, .. })
        | &ItemKind::Enum(EnumDef { ref name, .. })
        | &ItemKind::Trait(TraitDef { ref name, .. }) => Some(name.as_str()),
        &ItemKind::Use(ref path) => path.last().map(String::as_str),
        _ => None,
    };
    module.items.iter().filter_map(|i| name(&i.kind)).collect()
}

/// `item` with `std.` in front of the names of std that the module uses for something else.
fn with_std_names(mut item: Item, names: &HashSet<&str>) -> Item {
    let rename = |name: &mut String| {
        if names.contains(name.as_str()) {
            name.insert_str(0, OF_STD);
        }
    };
    if let ItemKind::Impl(imp) = &mut item.kind {
        imp.trait_name.iter_mut().for_each(rename);
        for p in imp.methods.iter_mut().flat_map(|m| &mut m.def.params) {
            if let TypeExprKind::Named { name, .. } = &mut p.ty.kind {
                rename(name);
            }
        }
    }
    item
}

fn expand_derive(item: &Item, attr: &Attr, names: &HashSet<&str>, generated: &mut Vec<Item>) -> Result<(), SemaError> {
    if attr.args.is_empty() {
        return Err(err(
            "`@derive` requires at least one trait name (e.g. `@derive(Eq, Debug)`)",
            attr.span,
        ));
    }
    for trait_name in &attr.args {
        if !SUPPORTED_DERIVES.contains(&trait_name.as_str()) && trait_name != "Copy" {
            return Err(err(
                format!(
                    "unknown `@derive` trait `{trait_name}` (supported: `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Copyable`, `Copy`)"
                ),
                attr.span,
            ));
        }
        let is_listed = |name: &str| item.attrs.iter().any(|a| a.name == "derive" && a.args.iter().any(|t| t == name));
        let trait_name = match trait_name.as_str() {
            "Copy" if is_listed("Copyable") => continue,
            "Copy" => "Copyable",
            name => name,
        };
        match &item.kind {
            ItemKind::Type(tdef) => {
                generated.push(with_std_names(derive_for_struct(tdef, trait_name, names, attr.span), names));
            }
            ItemKind::Enum(edef) => {
                generated.extend(derive_for_enum(edef, trait_name, names, attr.span).into_iter().map(|i| with_std_names(i, names)));
            }
            _ => {
                return Err(err(
                    "`@derive` is only supported on `type` structs and `enum` definitions",
                    attr.span,
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// AST construction helpers
// ---------------------------------------------------------------------------

fn ty_named(name: &str, span: Span) -> TypeExpr {
    TypeExpr {
        kind: TypeExprKind::Named {
            qualifier: None,
            name: name.to_string(),
            args: Vec::new(),
        },
        span,
    }
}

fn e_ident(name: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Ident(name.to_string()),
        span,
    }
}

fn e_bool(v: bool, span: Span) -> Expr {
    Expr {
        kind: ExprKind::BoolLit(v),
        span,
    }
}

fn e_u64(v: u128, span: Span) -> Expr {
    Expr {
        kind: ExprKind::IntLit(v, Some("u64".into())),
        span,
    }
}

fn e_str(s: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::StrLit(s.to_string()),
        span,
    }
}

/// `base.field`; the fields of a tuple are numbers.
fn e_field(base: Expr, field: &str, span: Span) -> Expr {
    let base = Box::new(base);
    let kind = match field.parse() {
        Ok(index) => ExprKind::TupleIndex { base, index },
        Err(_) => ExprKind::Field { base, field: field.to_string() },
    };
    Expr { kind, span }
}

fn e_bin(op: BinOp, lhs: Expr, rhs: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

fn e_method(base: Expr, method: &str, args: Vec<CallArg>, span: Span) -> Expr {
    Expr {
        kind: ExprKind::MethodCall {
            base: Box::new(base),
            method: method.to_string(),
            type_args: Vec::new(),
            args,
        },
        span,
    }
}

fn e_call(callee: &str, args: Vec<CallArg>, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Call {
            callee: callee.to_string(),
            type_args: Vec::new(),
            args,
        },
        span,
    }
}

fn arg_val(expr: Expr) -> CallArg {
    let span = expr.span;
    CallArg {
        name: None,
        value_at: 0,
        mark: ArgMark::None,
        expr,
        span,
    }
}

fn arg_inout(expr: Expr) -> CallArg {
    let span = expr.span;
    CallArg {
        name: None,
        value_at: 0,
        mark: ArgMark::Inout,
        expr,
        span,
    }
}

fn stmt_expr(expr: Expr) -> Stmt {
    let span = expr.span;
    Stmt {
        kind: StmtKind::Expr(expr),
        span,
    }
}

fn stmt_push_str(lit: &str, span: Span) -> Stmt {
    stmt_expr(e_method(
        e_ident("buf", span),
        "std.push_str",
        vec![arg_val(e_str(lit, span))],
        span,
    ))
}

fn stmt_fmt_call(target: Expr, debug: bool, span: Span) -> Stmt {
    let m = if debug { "std.debug" } else { "std.show" };
    stmt_expr(e_method(
        target,
        m,
        vec![arg_inout(e_ident("buf", span))],
        span,
    ))
}

fn self_param(span: Span) -> Param {
    Param {
        conv: ParamConv::Let,
        name: "self".into(),
        is_self: true,
        ty: ty_named("Self", span),
        span,
    }
}

fn param(conv: ParamConv, name: &str, ty_name: &str, span: Span) -> Param {
    Param {
        conv,
        name: name.into(),
        is_self: false,
        ty: ty_named(ty_name, span),
        span,
    }
}

fn build_impl_generics(generics: &[GenericParam], extra_bounds: &[&str], names: &HashSet<&str>, span: Span) -> (Vec<GenericParam>, Vec<TypeArg>) {
    let mut impl_gens = Vec::with_capacity(generics.len());
    let mut target_args = Vec::with_capacity(generics.len());
    for g in generics {
        let mut gp = g.clone();
        if !gp.is_comptime {
            for &b in extra_bounds {
                let b = if names.contains(b) { format!("{OF_STD}{b}") } else { b.to_string() };
                if !gp.bounds.contains(&b) {
                    gp.bounds.push(b);
                }
            }
        }
        impl_gens.push(gp);
        target_args.push(TypeArg::Type(ty_named(&g.name, span)));
    }
    (impl_gens, target_args)
}

fn wrap_impl(
    generics: Vec<GenericParam>,
    trait_name: Option<&str>,
    target: &str,
    target_args: Vec<TypeArg>,
    method: FnDef,
    span: Span,
) -> Item {
    Item {
        attrs: Vec::new(),
        is_pub: false,
        kind: ItemKind::Impl(ImplDef {
            is_unsafe: false,
            generics,
            trait_mod: None,
            trait_name: trait_name.map(str::to_string),
            target_mod: None,
            target: target.to_string(),
            target_args,
            assoc_types: Vec::new(),
            methods: vec![ImplMethod {
                is_pub: false,
                def: method,
            }],
            span,
        }),
        span,
    }
}

// ---------------------------------------------------------------------------
// Struct derives
// ---------------------------------------------------------------------------

fn derive_for_struct(tdef: &TypeDef, trait_name: &str, names: &HashSet<&str>, span: Span) -> Item {
    let bounds: &[&str] = match trait_name {
        "Ord" => &["Eq", "Ord"],
        other => &[other],
    };
    let (impl_gens, target_args) = build_impl_generics(&tdef.generics, bounds, names, span);
    let method = match trait_name {
        "Eq" => derive_struct_eq(tdef, span),
        "Ord" => derive_struct_ord(tdef, span),
        "Hash" => derive_struct_hash(tdef, span),
        "Show" => derive_struct_fmt(tdef, false, span),
        "Debug" => derive_struct_fmt(tdef, true, span),
        "Copyable" => derive_struct_copyable(tdef, span),
        _ => unreachable!(),
    };
    wrap_impl(impl_gens, Some(trait_name), &tdef.name, target_args, method, span)
}

/// Tuples with more parts than this have no `Eq`, `Ord` and `Hash`, and only `Copy` ones can be copied.
pub(crate) const MAX_TUPLE: usize = 12;

/// The `impl` of a trait for tuples of `n` parts, as `@derive` writes it for a type with the fields
/// `0`, `1` and so on.
pub(crate) fn tuple_impl(n: usize, trait_name: &str) -> Item {
    let span = Span::new(0, 0);
    let part = |i: usize| format!("T{i}");
    let generic = |i| GenericParam {
        is_comptime: false,
        name: part(i),
        const_ty: None,
        bounds: Vec::new(),
        assoc: Vec::new(),
        span,
    };
    let tdef = TypeDef {
        name: format!("({n})"),
        generics: (0..n).map(generic).collect(),
        fields: (0..n).map(|i| FieldDef { is_pub: false, name: i.to_string(), ty: ty_named(&part(i), span), span }).collect(),
        span,
    };
    derive_for_struct(&tdef, trait_name, &HashSet::new(), span)
}

fn derive_struct_eq(tdef: &TypeDef, span: Span) -> FnDef {
    let tail = if tdef.fields.is_empty() {
        e_bool(true, span)
    } else {
        let mut iter = tdef.fields.iter().map(|f| {
            e_bin(
                BinOp::Eq,
                e_field(e_ident("self", span), &f.name, span),
                e_field(e_ident("rhs", span), &f.name, span),
                span,
            )
        });
        let first = iter.next().unwrap();
        iter.fold(first, |acc, cmp| e_bin(BinOp::And, acc, cmp, span))
    };
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "eq".into(),
        generics: Vec::new(),
        params: vec![self_param(span), param(ParamConv::Let, "rhs", "Self", span)],
        ret_ty: Some(ty_named("bool", span)),
        ret_place: None,
        body: Block {
            stmts: Vec::new(),
            tail: Some(Box::new(tail)),
            span,
        },
        span,
    }
}

fn derive_struct_ord(tdef: &TypeDef, span: Span) -> FnDef {
    let mut stmts = Vec::new();
    for f in &tdef.fields {
        let lhs = e_field(e_ident("self", span), &f.name, span);
        let rhs = e_field(e_ident("rhs", span), &f.name, span);
        let cond = e_bin(BinOp::Ne, lhs.clone(), rhs.clone(), span);
        let ret_lt = Expr {
            kind: ExprKind::Return(Some(Box::new(e_bin(BinOp::Lt, lhs, rhs, span)))),
            span,
        };
        stmts.push(stmt_expr(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block: Block {
                    stmts: vec![stmt_expr(ret_lt)],
                    tail: None,
                    span,
                },
                else_branch: None,
            },
            span,
        }));
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "lt".into(),
        generics: Vec::new(),
        params: vec![self_param(span), param(ParamConv::Let, "rhs", "Self", span)],
        ret_ty: Some(ty_named("bool", span)),
        ret_place: None,
        body: Block {
            stmts,
            tail: Some(Box::new(e_bool(false, span))),
            span,
        },
        span,
    }
}

fn derive_struct_hash(tdef: &TypeDef, span: Span) -> FnDef {
    let mut stmts = vec![Stmt {
        kind: StmtKind::Binding {
            mutable: true,
            name: "__h".into(),
            ty: Some(ty_named("u64", span)),
            value: e_u64(0xcbf29ce484222325, span),
        },
        span,
    }];
    for f in &tdef.fields {
        let fh = e_method(e_field(e_ident("self", span), &f.name, span), "std.hash", Vec::new(), span);
        let comb = e_call(
            "std.__hash_combine",
            vec![arg_val(e_ident("__h", span)), arg_val(fh)],
            span,
        );
        stmts.push(Stmt {
            kind: StmtKind::Assign {
                target: e_ident("__h", span),
                op: AssignOp::Assign,
                value: comb,
            },
            span,
        });
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "hash".into(),
        generics: Vec::new(),
        params: vec![self_param(span)],
        ret_ty: Some(ty_named("u64", span)),
        ret_place: None,
        body: Block {
            stmts,
            tail: Some(Box::new(e_ident("__h", span))),
            span,
        },
        span,
    }
}

fn derive_struct_fmt(tdef: &TypeDef, debug: bool, span: Span) -> FnDef {
    let mut stmts = Vec::new();
    if tdef.name.starts_with('(') {
        stmts.push(stmt_push_str("(", span));
        for (i, f) in tdef.fields.iter().enumerate() {
            if i > 0 {
                stmts.push(stmt_push_str(", ", span));
            }
            stmts.push(stmt_fmt_call(e_field(e_ident("self", span), &f.name, span), debug, span));
        }
        stmts.push(stmt_push_str(if tdef.fields.len() == 1 { ",)" } else { ")" }, span));
    } else if tdef.fields.is_empty() {
        stmts.push(stmt_push_str(&tdef.name, span));
    } else if debug {
        stmts.push(stmt_push_str(&format!("{} {{ ", tdef.name), span));
        for (i, f) in tdef.fields.iter().enumerate() {
            if i > 0 {
                stmts.push(stmt_push_str(", ", span));
            }
            stmts.push(stmt_push_str(&format!("{}: ", f.name), span));
            stmts.push(stmt_fmt_call(
                e_field(e_ident("self", span), &f.name, span),
                true,
                span,
            ));
        }
        stmts.push(stmt_push_str(" }", span));
    } else {
        stmts.push(stmt_push_str(&format!("{}(", tdef.name), span));
        for (i, f) in tdef.fields.iter().enumerate() {
            if i > 0 {
                stmts.push(stmt_push_str(", ", span));
            }
            stmts.push(stmt_push_str(&format!("{}: ", f.name), span));
            stmts.push(stmt_fmt_call(
                e_field(e_ident("self", span), &f.name, span),
                false,
                span,
            ));
        }
        stmts.push(stmt_push_str(")", span));
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: if debug { "debug" } else { "show" }.into(),
        generics: Vec::new(),
        params: vec![
            self_param(span),
            param(ParamConv::Inout, "buf", "String", span),
        ],
        ret_ty: None,
        ret_place: None,
        body: Block {
            stmts,
            tail: None,
            span,
        },
        span,
    }
}

fn derive_struct_copyable(tdef: &TypeDef, span: Span) -> FnDef {
    let fields: Vec<FieldInit> = tdef
        .fields
        .iter()
        .map(|f| FieldInit {
            name: f.name.clone(),
            value_at: 0,
            value: e_method(
                e_field(e_ident("self", span), &f.name, span),
                "std.copy",
                Vec::new(),
                span,
            ),
            span,
        })
        .collect();
    let kind = if tdef.name.starts_with('(') {
        ExprKind::TupleLit(fields.into_iter().map(|f| f.value).collect())
    } else {
        ExprKind::StructLit { name: tdef.name.clone(), type_args: Vec::new(), fields }
    };
    let tail = Expr { kind, span };
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "copy".into(),
        generics: Vec::new(),
        params: vec![self_param(span)],
        ret_ty: Some(ty_named("Self", span)),
        ret_place: None,
        body: Block {
            stmts: Vec::new(),
            tail: Some(Box::new(tail)),
            span,
        },
        span,
    }
}

// ---------------------------------------------------------------------------
// Enum derives
// ---------------------------------------------------------------------------

fn derive_for_enum(edef: &EnumDef, trait_name: &str, names: &HashSet<&str>, span: Span) -> Vec<Item> {
    let bounds: &[&str] = match trait_name {
        "Ord" => &["Eq", "Ord"],
        other => &[other],
    };
    let (impl_gens, target_args) = build_impl_generics(&edef.generics, bounds, names, span);
    let mut items = Vec::new();
    let method = match trait_name {
        "Eq" => {
            let (eq, same_fields) = derive_enum_eq(edef, span);
            items.extend(same_fields.map(|f| wrap_impl(impl_gens.clone(), None, &edef.name, target_args.clone(), f, span)));
            eq
        }
        "Ord" => derive_enum_ord(edef, span),
        "Hash" => derive_enum_hash(edef, span),
        "Show" => derive_enum_fmt(edef, false, span),
        "Debug" => derive_enum_fmt(edef, true, span),
        "Copyable" => derive_enum_copyable(edef, span),
        _ => unreachable!(),
    };
    items.push(wrap_impl(impl_gens, Some(trait_name), &edef.name, target_args, method, span));
    items
}

fn variant_pat(enum_name: &str, vname: &str, bindings: Vec<String>, span: Span) -> Pattern {
    Pattern {
        kind: PatternKind::Variant {
            mod_name: None,
            enum_name: Some(enum_name.to_string()),
            variant: vname.to_string(),
            fields: bindings
                .into_iter()
                .map(|b| ks_syntax::FieldPattern {
                    field: None,
                    pattern: Pattern {
                        kind: if b == "_" { PatternKind::Wildcard } else { PatternKind::Ident(b) },
                        span,
                    },
                })
                .collect(),
            rest: None,
        },
        span,
    }
}

fn wildcard_arm(body: Expr, span: Span) -> MatchArm {
    MatchArm {
        pattern: Pattern {
            kind: PatternKind::Wildcard,
            span,
        },
        body,
        span,
    }
}

/// The number of the variant that `scrut`, a `Self`, has. A `match` for it would be code for each
/// variant, too much for `eq` to be inlined.
fn enum_tag(scrut: &str, span: Span) -> Expr {
    e_call(VARIANT_OF, vec![arg_val(e_ident(scrut, span))], span)
}

/// `if cond { return value }`
fn stmt_return_if(cond: Expr, value: Expr, span: Span) -> Stmt {
    stmt_expr(Expr {
        kind: ExprKind::If {
            cond: Box::new(cond),
            then_block: Block {
                stmts: vec![stmt_expr(Expr { kind: ExprKind::Return(Some(Box::new(value))), span })],
                tail: None,
                span,
            },
            else_branch: None,
        },
        span,
    })
}

/// `eq`, and `__eq.fields` if a variant has fields. `eq` compares which variants they are first, as a
/// jump by the variant of `self` costs more than most comparisons, which find two different ones. It
/// is small, so that it is inlined: `kind == Kind.Comma` is then only a compare of the variant.
fn derive_enum_eq(edef: &EnumDef, span: Span) -> (FnDef, Option<FnDef>) {
    let has_more = edef.variants.len() > 1;
    let same_tag = |op| e_bin(op, enum_tag("self", span), enum_tag("rhs", span), span);
    let mut arms = Vec::new();
    for v in edef.variants.iter().filter(|v| !v.fields.is_empty()) {
        let a_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__a{i}")).collect();
        let b_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__b{i}")).collect();
        let cmp = a_names
            .iter()
            .zip(b_names.iter())
            .map(|(a, b)| e_bin(BinOp::Eq, e_ident(a, span), e_ident(b, span), span))
            .reduce(|acc, c| e_bin(BinOp::And, acc, c, span))
            .unwrap();
        let mut inner_arms = vec![MatchArm {
            pattern: variant_pat(&edef.name, &v.name, b_names, span),
            body: cmp,
            span,
        }];
        if has_more {
            inner_arms.push(wildcard_arm(e_bool(false, span), span));
        }
        arms.push(MatchArm {
            pattern: variant_pat(&edef.name, &v.name, a_names, span),
            body: Expr {
                kind: ExprKind::Match {
                    scrutinee: Box::new(e_ident("rhs", span)),
                    arms: inner_arms,
                },
                span,
            },
            span,
        });
    }
    let eq_fn = |name: &str, stmts, tail| FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: name.into(),
        generics: Vec::new(),
        params: vec![self_param(span), param(ParamConv::Let, "rhs", "Self", span)],
        ret_ty: Some(ty_named("bool", span)),
        ret_place: None,
        body: Block {
            stmts,
            tail: Some(Box::new(tail)),
            span,
        },
        span,
    };
    if arms.is_empty() {
        let same = if has_more { same_tag(BinOp::Eq) } else { e_bool(true, span) };
        return (eq_fn("eq", Vec::new(), same), None);
    }
    let of_self = |arms| Expr {
        kind: ExprKind::Match {
            scrutinee: Box::new(e_ident("self", span)),
            arms,
        },
        span,
    };
    let mut same = e_method(e_ident("self", span), SAME_FIELDS, vec![arg_val(e_ident("rhs", span))], span);
    let count = arms.len();
    if count < edef.variants.len() {
        arms.push(wildcard_arm(e_bool(true, span), span));
        // Names those with or those without fields, of which there are fewer.
        let names_empty = count * 2 > edef.variants.len();
        let mut kinds: Vec<MatchArm> = edef
            .variants
            .iter()
            .filter(|v| v.fields.is_empty() == names_empty)
            .map(|v| MatchArm {
                pattern: variant_pat(&edef.name, &v.name, vec!["_".into(); v.fields.len()], span),
                body: e_bool(names_empty, span),
                span,
            })
            .collect();
        kinds.push(wildcard_arm(e_bool(!names_empty, span), span));
        same = e_bin(BinOp::Or, of_self(kinds), same, span);
    }
    let first = has_more.then(|| stmt_return_if(same_tag(BinOp::Ne), e_bool(false, span), span));
    (eq_fn("eq", first.into_iter().collect(), same), Some(eq_fn(SAME_FIELDS, Vec::new(), of_self(arms))))
}

fn derive_enum_ord(edef: &EnumDef, span: Span) -> FnDef {
    let stmts = vec![
        Stmt {
            kind: StmtKind::Binding {
                mutable: false,
                name: "__t1".into(),
                ty: None,
                value: enum_tag("self", span),
            },
            span,
        },
        Stmt {
            kind: StmtKind::Binding {
                mutable: false,
                name: "__t2".into(),
                ty: None,
                value: enum_tag("rhs", span),
            },
            span,
        },
        stmt_expr(Expr {
            kind: ExprKind::If {
                cond: Box::new(e_bin(
                    BinOp::Ne,
                    e_ident("__t1", span),
                    e_ident("__t2", span),
                    span,
                )),
                then_block: Block {
                    stmts: vec![stmt_expr(Expr {
                        kind: ExprKind::Return(Some(Box::new(e_bin(
                            BinOp::Lt,
                            e_ident("__t1", span),
                            e_ident("__t2", span),
                            span,
                        )))),
                        span,
                    })],
                    tail: None,
                    span,
                },
                else_branch: None,
            },
            span,
        }),
    ];

    let mut arms = Vec::with_capacity(edef.variants.len());
    for v in &edef.variants {
        let a_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__a{i}")).collect();
        let b_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__b{i}")).collect();
        let body = if v.fields.is_empty() {
            e_bool(false, span)
        } else {
            let mut cmp_stmts = Vec::new();
            for (a, b) in a_names.iter().zip(b_names.iter()) {
                cmp_stmts.push(stmt_expr(Expr {
                    kind: ExprKind::If {
                        cond: Box::new(e_bin(BinOp::Ne, e_ident(a, span), e_ident(b, span), span)),
                        then_block: Block {
                            stmts: vec![stmt_expr(Expr {
                                kind: ExprKind::Return(Some(Box::new(e_bin(
                                    BinOp::Lt,
                                    e_ident(a, span),
                                    e_ident(b, span),
                                    span,
                                )))),
                                span,
                            })],
                            tail: None,
                            span,
                        },
                        else_branch: None,
                    },
                    span,
                }));
            }
            let cmp_block = Expr {
                kind: ExprKind::Block(Block {
                    stmts: cmp_stmts,
                    tail: Some(Box::new(e_bool(false, span))),
                    span,
                }),
                span,
            };
            let mut inner_arms = vec![MatchArm {
                pattern: variant_pat(&edef.name, &v.name, b_names, span),
                body: cmp_block,
                span,
            }];
            if edef.variants.len() > 1 {
                inner_arms.push(wildcard_arm(e_bool(false, span), span));
            }
            Expr {
                kind: ExprKind::Match {
                    scrutinee: Box::new(e_ident("rhs", span)),
                    arms: inner_arms,
                },
                span,
            }
        };
        arms.push(MatchArm {
            pattern: variant_pat(&edef.name, &v.name, a_names, span),
            body,
            span,
        });
    }

    let tail = Expr {
        kind: ExprKind::Match {
            scrutinee: Box::new(e_ident("self", span)),
            arms,
        },
        span,
    };

    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "lt".into(),
        generics: Vec::new(),
        params: vec![self_param(span), param(ParamConv::Let, "rhs", "Self", span)],
        ret_ty: Some(ty_named("bool", span)),
        ret_place: None,
        body: Block {
            stmts,
            tail: Some(Box::new(tail)),
            span,
        },
        span,
    }
}

fn derive_enum_hash(edef: &EnumDef, span: Span) -> FnDef {
    let mut arms = Vec::with_capacity(edef.variants.len());
    for (idx, v) in edef.variants.iter().enumerate() {
        let a_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__a{i}")).collect();
        let mut stmts = vec![Stmt {
            kind: StmtKind::Binding {
                mutable: true,
                name: "__h".into(),
                ty: Some(ty_named("u64", span)),
                value: e_call(
                    "std.__hash_combine",
                    vec![
                        arg_val(e_u64(0xcbf29ce484222325, span)),
                        arg_val(e_u64(idx as u128, span)),
                    ],
                    span,
                ),
            },
            span,
        }];
        for a in &a_names {
            let fh = e_method(e_ident(a, span), "std.hash", Vec::new(), span);
            let comb = e_call(
                "std.__hash_combine",
                vec![arg_val(e_ident("__h", span)), arg_val(fh)],
                span,
            );
            stmts.push(Stmt {
                kind: StmtKind::Assign {
                    target: e_ident("__h", span),
                    op: AssignOp::Assign,
                    value: comb,
                },
                span,
            });
        }
        arms.push(MatchArm {
            pattern: variant_pat(&edef.name, &v.name, a_names, span),
            body: Expr {
                kind: ExprKind::Block(Block {
                    stmts,
                    tail: Some(Box::new(e_ident("__h", span))),
                    span,
                }),
                span,
            },
            span,
        });
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "hash".into(),
        generics: Vec::new(),
        params: vec![self_param(span)],
        ret_ty: Some(ty_named("u64", span)),
        ret_place: None,
        body: Block {
            stmts: Vec::new(),
            tail: Some(Box::new(Expr {
                kind: ExprKind::Match {
                    scrutinee: Box::new(e_ident("self", span)),
                    arms,
                },
                span,
            })),
            span,
        },
        span,
    }
}

fn derive_enum_fmt(edef: &EnumDef, debug: bool, span: Span) -> FnDef {
    let mut arms = Vec::with_capacity(edef.variants.len());
    for v in &edef.variants {
        let a_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__a{i}")).collect();
        let prefix = if debug {
            format!("{}.{}", edef.name, v.name)
        } else {
            v.name.clone()
        };
        let mut stmts = Vec::new();
        if v.fields.is_empty() {
            stmts.push(stmt_push_str(&prefix, span));
        } else {
            stmts.push(stmt_push_str(&format!("{prefix}("), span));
            for (i, a) in a_names.iter().enumerate() {
                if i > 0 {
                    stmts.push(stmt_push_str(", ", span));
                }
                stmts.push(stmt_fmt_call(e_ident(a, span), debug, span));
            }
            stmts.push(stmt_push_str(")", span));
        }
        arms.push(MatchArm {
            pattern: variant_pat(&edef.name, &v.name, a_names, span),
            body: Expr {
                kind: ExprKind::Block(Block {
                    stmts,
                    tail: None,
                    span,
                }),
                span,
            },
            span,
        });
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: if debug { "debug" } else { "show" }.into(),
        generics: Vec::new(),
        params: vec![
            self_param(span),
            param(ParamConv::Inout, "buf", "String", span),
        ],
        ret_ty: None,
        ret_place: None,
        body: Block {
            stmts: vec![stmt_expr(Expr {
                kind: ExprKind::Match {
                    scrutinee: Box::new(e_ident("self", span)),
                    arms,
                },
                span,
            })],
            tail: None,
            span,
        },
        span,
    }
}

fn derive_enum_copyable(edef: &EnumDef, span: Span) -> FnDef {
    let mut arms = Vec::with_capacity(edef.variants.len());
    for v in &edef.variants {
        let a_names: Vec<String> = (0..v.fields.len()).map(|i| format!("__a{i}")).collect();
        let ctor = if v.fields.is_empty() {
            e_field(e_ident(&edef.name, span), &v.name, span)
        } else {
            let args = a_names
                .iter()
                .map(|a| arg_val(e_method(e_ident(a, span), "std.copy", Vec::new(), span)))
                .collect();
            e_method(e_ident(&edef.name, span), &v.name, args, span)
        };
        arms.push(MatchArm {
            pattern: variant_pat(&edef.name, &v.name, a_names, span),
            body: ctor,
            span,
        });
    }
    FnDef {
        is_unsafe: false,
        is_relaxed: false,
        is_cold: false,
        name: "copy".into(),
        generics: Vec::new(),
        params: vec![self_param(span)],
        ret_ty: Some(ty_named("Self", span)),
        ret_place: None,
        body: Block {
            stmts: Vec::new(),
            tail: Some(Box::new(Expr {
                kind: ExprKind::Match {
                    scrutinee: Box::new(e_ident("self", span)),
                    arms,
                },
                span,
            })),
            span,
        },
        span,
    }
}
