//! `Object.values(o)` and `Object.entries(o)` of an object that is no `Record`, typed as in
//! TypeScript:
//!
//! - of an object type (`{ a: number; b: string }`, an alias of one, a literal's own): the union
//!   of its fields' types, `(string | number)[]`. The values follow the names `Object.keys(o)`
//!   gives, which has JavaScript's order and leaves out an absent optional field:
//!   `Object.keys(o).map((k) => k === "a" ? o.a : o.b)`;
//! - of a class instance, or a value of an interface, `any[]`: TypeScript gives neither an index
//!   signature. They are listed as those of an `any` are.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, TyKind};

/// The parameter of the callback: no name a program can have.
const KEY: &str = "<key>";

impl FnCx<'_, '_> {
    /// Is `arg`, an object literal, of an object type without fields or with fields of several
    /// types? Any other is read as a record.
    pub(super) fn mixed_values(&mut self, arg: &ast::Expr) -> bool {
        let Some(t) = self.trial_type(arg) else {
            return false;
        };
        let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
            return false;
        };
        let tys = self.cx.anon_field_tys(d);
        tys.is_empty() || tys.windows(2).any(|w| w[0] != w[1])
    }

    /// `Object.values(arg)` or `Object.entries(arg)` (`helper`) of an object that is no `Record`
    /// (module docs). `None`: `arg` is something else.
    pub(super) fn object_values(
        &mut self,
        callee: &ast::Expr,
        helper: &str,
        arg: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_type(arg)?;
        if self.record_args(t).is_some() {
            return None;
        }
        let dynamic = match self.cx.ty.kind(t) {
            TyKind::Dyn(..) => true,
            TyKind::Adt(d, _) => {
                let a = self.cx.adt(*d)?;
                if self.cx.scopes[a.module].is_std && a.kind != AdtKind::Anon {
                    return None;
                }
                a.kind == AdtKind::Class || self.cx.field_only_of.contains_key(d)
            }
            _ => return None,
        };
        if dynamic {
            let any = named("any", arg.span);
            let cast = E::Cast {
                expr: Box::new(arg.clone()),
                ty: any,
            };
            return self.any_values(helper, &synth(cast, arg.span), span);
        }
        let keys = self.object_key_names(t, arg.span)?;
        let names: Vec<String> = keys.into_iter().map(|k| k.name).collect();
        let mut tys = vec![];
        for n in &names {
            tys.push(self.field_of(t, n)?.1);
        }
        let value = match tys.is_empty() {
            true => self.cx.ty.never,
            false => self.cx.union_of(&tys, false, span),
        };
        let (str_, callee) = (self.cx.ty.str_, callee.clone());
        let elem = match helper {
            "values" => value,
            _ => self.cx.ty.intern(TyKind::Tuple(vec![str_, value])),
        };
        let out = self.cx.ty.array(elem);
        let entries = helper == "entries";
        Some(self.operand_once(arg, span, |cx, o| {
            let call = by_key(callee, o, &names, entries, span);
            cx.expr_coerce(&call, out, Want::Move)
        }))
    }
}

/// `Object.keys(o).map((k) => k === "a" ? o.a : … : o.z)`, or with `[k, …]` for `entries`.
fn by_key(
    callee: ast::Expr,
    o: &ast::Expr,
    names: &[String],
    entries: bool,
    span: Span,
) -> ast::Expr {
    let mk = |kind| synth(kind, span);
    let ident = |name: &str| ast::Ident {
        name: name.to_string(),
        span,
    };
    let key = || mk(E::Ident(ident(KEY)));
    let field = |n: &str| {
        mk(E::Member {
            object: Box::new(o.clone()),
            prop: ident(n),
            optional: false,
        })
    };
    let mut keys_of = callee;
    if let E::Member { prop, .. } = &mut keys_of.kind {
        prop.name = "keys".to_string();
    }
    let call = |callee: ast::Expr, args| {
        mk(E::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        })
    };
    let keys = call(keys_of, vec![o.clone()]);
    let Some((last, rest)) = names.split_last() else {
        return mk(E::Array(vec![]));
    };
    let mut value = field(last);
    for n in rest.iter().rev() {
        value = mk(E::Cond {
            cond: Box::new(mk(E::Binary {
                op: ast::BinaryOp::StrictEq,
                lhs: Box::new(key()),
                rhs: Box::new(mk(E::Lit(ast::Lit::Str(n.clone())))),
            })),
            then: Box::new(field(n)),
            els: Box::new(value),
        });
    }
    let body = match entries {
        true => mk(E::Array(vec![key(), value])),
        false => value,
    };
    let arrow = mk(E::Arrow {
        type_params: vec![],
        params: vec![ast::ArrowParam {
            name: ident(KEY),
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        }],
        ret: None,
        throws: None,
        body: ast::ArrowBody::Expr(Box::new(body)),
        is_async: false,
    });
    let map = mk(E::Member {
        object: Box::new(keys),
        prop: ident("map"),
        optional: false,
    });
    call(map, vec![arrow])
}

fn named(name: &str, span: Span) -> ast::TypeExpr {
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.to_string(),
                span,
            }],
            args: vec![],
        },
        span,
    }
}
