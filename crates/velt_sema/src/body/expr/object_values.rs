//! `Object.values(o)` and `Object.entries(o)` of an object that is no `Record`, typed as in
//! TypeScript:
//!
//! - of an object type (`{ a: number; b: string }`, an alias of one, a literal's own): the union
//!   of its fields' types, `(string | number)[]`. The values follow the names `Object.keys(o)`
//!   gives, which has JavaScript's order and leaves out an absent optional field:
//!   `Object.keys(o).map((k) => k === "a" ? o.a : o.b)`. So does a literal with accessors or
//!   methods, whose type is an interface of its own. An object with keys its type lacks is listed
//!   as an `any` is (`kept_lists.rs`). One of a type without fields has only such keys: `any[]` in a
//!   program that gives one some;
//! - of a class instance, or a value of an interface, `any[]`: TypeScript gives neither an index
//!   signature. They are listed as those of an `any` are.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::object_builtins::strip_parens;
use super::setters::synth;
use super::spread::has_spread;
use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The parameter of the callback: no name a program can have.
const KEY: &str = "<key>";

impl FnCx<'_, '_> {
    /// Is `arg`, an object literal, of an object type with fields of several types, or does it spread
    /// an object, which may have keys its type lacks (`kept_lists.rs`)? Any other is read as a record.
    pub(super) fn mixed_values(&mut self, arg: &ast::Expr) -> bool {
        if spreads(arg) {
            return true;
        }
        let Some(t) = self.trial_type(arg) else {
            return false;
        };
        let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
            return false;
        };
        let tys = self.cx.anon_field_tys(d);
        tys.windows(2).any(|w| w[0] != w[1])
    }

    /// `Object.values(arg)` or `Object.entries(arg)` (`helper`) of an object that is no `Record`
    /// (module docs). `None`: `arg` is something else.
    pub(super) fn object_values(
        &mut self,
        callee: &ast::Expr,
        helper: &str,
        arg: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_type(arg)?;
        if self.record_args(t).is_some() {
            return None;
        }
        let own = self.literal_members(t, arg);
        let dynamic = match self.cx.ty.kind(t) {
            TyKind::Dyn(..) => own.is_none(),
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
                ty: Box::new(any),
            };
            return self.any_values(helper, &synth(cast, arg.span), span);
        }
        let (names, tys) = match own {
            Some(own) => own,
            None => {
                let keys = self.object_key_names(t, arg.span)?;
                let names: Vec<String> = keys.into_iter().map(|k| k.name).collect();
                let mut tys = vec![];
                for n in &names {
                    tys.push(self.field_of(t, n)?.1);
                }
                (names, tys)
            }
        };
        let value = match tys.is_empty() {
            true => self.beyond_value(helper, exp),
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
            let list = cx.expr_coerce(&call, out, Want::Move);
            cx.kept_list(o, list, entries, span)
        }))
    }

    /// The type of the values of an object whose type has no field: what is listed are keys it was
    /// given beyond its type. They are what the list is expected to hold (`exp`), as TypeScript
    /// infers them, else `any`; in a program that gives no such object a key there are none, and the
    /// list fits every type.
    fn beyond_value(&mut self, helper: &str, exp: Option<TyId>) -> TyId {
        let list = exp.map(|e| self.cx.ty.core(e).unwrap_or(e));
        let held =
            list.and_then(|l| (self.cx.ty.array_elem(l)).or_else(|| self.cx.iterable_elem(l)));
        let value = held.and_then(|t| match (helper, self.cx.ty.kind(t)) {
            ("values", _) => Some(t),
            (_, TyKind::Tuple(pair)) => pair.get(1).copied(),
            _ => None,
        });
        let known = |t: &TyId| !self.cx.ty.mentions_param(*t) && !self.cx.ty.has_error(*t);
        if let Some(t) = value.filter(known) {
            return t;
        }
        match self.cx.added_keys.lists_any() {
            true => self.any_ty().unwrap_or(self.cx.ty.never),
            false => self.cx.ty.never,
        }
    }

    /// `Object.values(x)` / `Object.entries(x)` (`helper`) of an `any`, `object` or `Function`
    /// `x`: the hook `anyValues(x)` / `anyEntries(x)` (an `any[]` / `[string, any][]`,
    /// as TypeScript types them). `None`: `x` is not dynamic.
    pub(super) fn any_values(
        &mut self,
        helper: &str,
        arg: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        self.any_values_mapped(helper, arg, span, |call| call)
    }

    /// `map` of [`Self::any_values`]' list.
    pub(super) fn any_values_mapped(
        &mut self,
        helper: &str,
        arg: &ast::Expr,
        span: Span,
        map: impl FnOnce(ast::Expr) -> ast::Expr,
    ) -> Option<hir::Expr> {
        let t = self.trial_type(arg)?;
        let t = self.cx.ty.core(t).unwrap_or(t);
        let d = self.cx.dynamic(t)?;
        if d == crate::any::Dynamic::Unknown {
            self.expr(arg, None, Want::Borrow);
            self.unknown_use_error(arg.span);
            return Some(self.error_expr(span));
        }
        // The keys and values are read through the value's descriptor.
        self.note_dyn_members();
        // Their hooks throw what a trap throws, and Node's error for a nothing with it.
        if self.uses_proxy() {
            let x = ty::Any::of(arg.clone());
            let call = match helper {
                "values" => hooks::any_values_proxy(x).ast(span),
                _ => hooks::any_entries_proxy(x).ast(span),
            };
            return Some(self.expr(&map(call), None, Want::Move));
        }
        let listed = |cx: &mut Self, arg: &ast::Expr| {
            let x = ty::Any::of(arg.clone());
            let call = match helper {
                "values" => hooks::any_values(x).ast(span),
                _ => hooks::any_entries(x).ast(span),
            };
            let list = cx.expr(&map(call), None, Want::Move);
            cx.unless_nothing(arg, list, span)
        };
        // A variable is read again; anything else is evaluated once.
        Some(match strip_parens(arg).kind {
            E::Ident(_) => listed(self, arg),
            _ => self.operand_once(arg, span, listed),
        })
    }

    /// `arg == null ? throw new TypeError(…) : list`: Node's error for the keys of a nothing, which a
    /// `catch` takes (#7616). `arg` may be read again.
    fn unless_nothing(&mut self, arg: &ast::Expr, list: hir::Expr, span: Span) -> hir::Expr {
        let syn = Synth::new(span, span.lo as usize);
        let null = syn.expr(E::Lit(ast::Lit::Null));
        let nothing = syn.binary(ast::BinaryOp::Eq, arg.clone(), null);
        let cond = self.expr(&nothing, None, Want::Borrow);
        let text = "Cannot convert undefined or null to object".to_string();
        let throw = self.type_error_fault(syn.expr(E::Lit(ast::Lit::Str(text))), span);
        let ty = list.ty;
        let kind = hir::ExprKind::If {
            cond: Box::new(cond),
            then: Box::new(throw),
            els: Box::new(list),
        };
        self.mk(kind, ty, span)
    }

    /// The names and types of the members of `arg`, whose type `t` is the interface of an object
    /// literal. `None` for another type, and when a member can't be read as a value (a method
    /// using `this`, a setter without a getter).
    fn literal_members(&mut self, t: TyId, arg: &ast::Expr) -> Option<(Vec<String>, Vec<TyId>)> {
        if !self.own_literal_iface(t) {
            return None;
        }
        let TyKind::Dyn(d, _) = *self.cx.ty.kind(t) else {
            return None;
        };
        let i = self.cx.iface(d)?;
        let fields = i.fields.iter().map(|f| &f.name);
        let methods = i.methods.iter().map(|m| &m.name);
        let all: Vec<&String> = fields.chain(methods).collect();
        // The setter of `w` is `set w`: one name with its getter.
        let mut names: Vec<String> = vec![];
        for n in &all {
            match n.strip_prefix("set ") {
                Some(w) if all.iter().any(|m| *m == w) => {}
                Some(_) => return None,
                None => names.push(n.to_string()),
            }
        }
        let mut tys = vec![];
        for n in &names {
            let member = E::Member {
                object: Box::new(arg.clone()),
                prop: ast::Ident {
                    name: n.clone(),
                    span: arg.span,
                },
                optional: false,
            };
            tys.push(self.trial_type(&synth(member, arg.span))?);
        }
        Some((names, tys))
    }
}

/// `Object.keys(o).map((k) => k === "a" ? o.a : … : o.z)`, or with `[k, …]` for `entries`. The
/// arrow is where the name `values` is and the list of keys where `Object.values` is: what a call
/// and a function throw is known by where they are.
fn by_key(
    callee: ast::Expr,
    o: &ast::Expr,
    names: &[String],
    entries: bool,
    span: Span,
) -> ast::Expr {
    let mut keys_of = callee;
    let keys_at = keys_of.span;
    let mut arrow_at = span;
    if let E::Member { prop, .. } = &mut keys_of.kind {
        prop.name = "keys".to_string();
        arrow_at = prop.span;
    }
    // In the arrow.
    let mk = |kind| synth(kind, arrow_at);
    let ident = |name: &str| ast::Ident {
        name: name.to_string(),
        span: arrow_at,
    };
    let key = || mk(E::Ident(ident(KEY)));
    let field = |n: &str| {
        mk(E::Member {
            object: Box::new(o.clone()),
            prop: ident(n),
            optional: false,
        })
    };
    let call = |callee: ast::Expr, args, at| {
        let call = E::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        };
        synth(call, at)
    };
    let keys = call(keys_of, vec![o.clone()], keys_at);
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
    let arrow = arrow(KEY, body, arrow_at);
    let map = E::Member {
        object: Box::new(keys),
        prop: ident("map"),
        optional: false,
    };
    call(synth(map, keys_at), vec![arrow], span)
}

/// `(param) => body`.
pub(super) fn arrow(param: &str, body: ast::Expr, span: Span) -> ast::Expr {
    let arrow = E::Arrow {
        type_params: vec![].into(),
        params: vec![ast::ArrowParam {
            name: ast::Ident {
                name: param.to_string(),
                span,
            },
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        }]
        .into(),
        ret: None,
        throws: None,
        body: ast::ArrowBody::Expr(Box::new(body)),
        is_async: false,
    };
    synth(arrow, span)
}

/// Is `e` an object literal with a spread?
fn spreads(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        E::Object(props) => has_spread(props),
        _ => false,
    }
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
