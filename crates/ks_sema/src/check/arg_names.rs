//! `x.go(a: 1)`: only the fields of structs and of enum variants have names in a call. A name that
//! the compiler passed over could be wrong, and two of them could be the wrong way round.

use ks_syntax::{Applicability, CallArg, Expr, ExprKind, Fix, Param, Span, TextEdit};

use super::modules::{side, ResolvedTypeTarget, TargetKey};
use super::{err, FnChecker, SemaError};

impl FnChecker<'_, '_> {
    /// Fails if a value in `base.method(args)` has a name but is not the field of a struct or variant.
    pub(super) fn check_names_of_args(&mut self, base: &Expr, method: &str, args: &[CallArg]) -> Result<(), SemaError> {
        let Some(first) = args.iter().find(|a| a.name.is_some()) else {
            return Ok(());
        };
        let (_, method) = side(self.mod_id, method);
        let params = match &base.kind {
            ExprKind::Ident(module) if self.names_module(module) => match self.params_of_fn(Some(module), method, base.span) {
                Some(params) => Some(params),
                // A struct, or nothing.
                None => return Ok(()),
            },
            _ => {
                let of_type = match self.named_type(base) {
                    Some((module, name, _)) => self.type_in_expr(module, name, base.span)?,
                    None => None,
                };
                if let Some(ResolvedTypeTarget::Enum(owner, name)) = &of_type
                    && self.mono.enum_defs[&(*owner, name.clone())].1.variants.iter().any(|v| v.name == method)
                {
                    return Ok(());
                }
                self.params_of_method(base, of_type, method)
            }
        };
        let given: Vec<_> =
            args.iter().filter_map(|a| Some((a.name.as_deref()?, a.span.start, a.value_at))).collect();
        // The names of the last values, if there are fewer names than values.
        let in_order = params.filter(|_| args.iter().skip_while(|a| a.name.is_none()).all(|a| a.name.is_some()));
        Err(names_of_args(method, &given, args.len(), in_order.as_deref(), first.span))
    }

    /// The names of the parameters of a function.
    pub(super) fn params_of_fn(&self, module: Option<&str>, name: &str, span: Span) -> Option<Vec<String>> {
        if let Ok(Some(key)) = self.mono.resolve_fn_target(self.mod_id, module, name, span) {
            return Some(names(&self.mono.fn_defs[&key].2.params));
        }
        let key = self.mono.resolve_extern_fn_target(self.mod_id, module, name, span).ok()??;
        Some(names(&self.mono.extern_fn_defs[&key].1.params))
    }

    /// The names of the parameters of a method after `self`, or of a function of a type.
    fn params_of_method(&mut self, base: &Expr, of_type: Option<ResolvedTypeTarget>, method: &str) -> Option<Vec<String>> {
        let params = match of_type {
            Some(ResolvedTypeTarget::Struct(owner, name) | ResolvedTypeTarget::Enum(owner, name)) => {
                &self.mono.inherent_method(self.mod_id, &TargetKey::Named(owner, name), method)?.2.def.params
            }
            None => {
                let ty = self.peek_expr_type(base).ok()?;
                self.mono.method_signature(self.mod_id, &ty, method)?.2
            }
        };
        Some(names(&params[usize::from(params.first().is_some_and(|p| p.is_self))..]))
    }
}

fn names(params: &[Param]) -> Vec<String> {
    params.iter().map(|p| p.name.clone()).collect()
}

/// The error for `callee(a: 1)`. `given` has the names, each with its start and the start of its value;
/// they belong to the last of `count` values.
pub(super) fn names_of_args(callee: &str, given: &[(&str, usize, usize)], count: usize, params: Option<&[String]>, span: Span) -> SemaError {
    let mut e = err(format!("the arguments of `{callee}` have no names: only the fields of a struct or an enum variant do"), span);
    e.code = "E0009";
    e.hint = Some(match params {
        Some(params) if !params.is_empty() => {
            format!("write only the values, in the order of the parameters: `{callee}({})`", params.join(", "))
        }
        _ => "write only the values, in the order of the parameters".into(),
    });
    // Other names, or another order, need a person.
    let is_right = params.is_some_and(|p| p.len() == count && p[count - given.len()..].iter().eq(given.iter().map(|g| g.0)));
    if is_right {
        let label = "remove the names of the arguments".to_string();
        let edits = given
            .iter()
            .map(|(name, start, value)| TextEdit {
                span: Span::new(*start, *value),
                replacement: String::new(),
                label: format!("remove `{name}:`"),
            })
            .collect();
        e.fixes.push(Fix { label, applicability: Applicability::MachineApplicable, edits });
    }
    e
}
