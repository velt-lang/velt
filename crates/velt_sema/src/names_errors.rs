//! What may the dynamic fields of std's errors hold: the `errors` of an `AggregateError`, and the value
//! in a `ThrownValue`, which carries a thrown value that is no `Error` (`throws::common`)? The latter
//! holds nothing in a program that throws errors alone.
//!
//! The field `errors` is an `any[]`, so in a program that has the class (one that calls `Promise.any`)
//! every `Error` could hold any value. Where the program makes no such error itself and writes no
//! `errors`, what is in them is what the promises given to `Promise.any` were rejected with, and the
//! types of those are known.
//!
//! A program that reads or writes a member by a key known only at run time, of an `any` or of a
//! record (which may view an error), may get at the array: then the field may hold anything.

use velt_syntax::ast::{self, Expr, ExprKind as E, Lit, ObjectProp as P, TypeExpr};
use velt_syntax::ast::{TypeExprKind as T, VarDecl};
use velt_syntax::visit::{walk_module, Visit};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FieldInfo};
use crate::hir::{self, Callee, Def, DefId, TyId};

const CLASS: &str = "AggregateError";
const FIELD: &str = "#errors";
/// The class of the error that carries a thrown value, and its field (std/lang/hooks/thrown.velt).
const CARRIER: &str = "ThrownValue";
const CARRIED: &str = "value";
/// Names by which a program gets at the class or the field, or that write keys they are given.
const NAMES: &[&str] = &[
    CLASS,
    "errors",
    "constructor",
    "assign",
    "defineProperty",
    "defineProperties",
    "Reflect",
];

/// The types of what the fields `of` hold: as declared, but for the `errors` of an
/// `AggregateError`, whose are the reasons it can have, and for the value of a `ThrownValue` where no
/// `throw` of the program is given one (module docs).
pub(crate) fn field_types(cx: &Ctx, of: &[FieldInfo]) -> Vec<TyId> {
    let mut out = vec![];
    for f in of {
        match errors_field(cx, f) {
            Some(known) => out.extend(known),
            None if carried(cx, f) && !carries_values(cx) => {}
            None => out.push(f.ty),
        }
    }
    out
}

/// What `f` holds if it is the `errors` of an `AggregateError` and that is known (module docs): the
/// types of the reasons. `None` for another field.
pub(crate) fn errors_field<'c>(cx: &'c Ctx, f: &FieldInfo) -> Option<&'c Vec<TyId>> {
    let class = cx.prelude_adt(CLASS);
    let errors = f.name == FIELD && class.is_some() && f.private_to == class;
    errors.then(|| reasons(cx)).flatten()
}

/// Is `f` the field of a `ThrownValue` with what was thrown?
fn carried(cx: &Ctx, f: &FieldInfo) -> bool {
    f.name == CARRIED
        && (cx.adt_defs().iter()).any(|&d| {
            let class = |a: &crate::defs::AdtInfo| {
                a.name == CARRIER && a.fields.iter().any(|own| own.span == f.span)
            };
            cx.adt(d).is_some_and(class) && cx.declared_in_std(d)
        })
}

/// May the program's code throw a value that is no `Error`, or reject a promise with one? Asked first
/// while every body is in its definition: a check may take the one it looks at out.
pub(crate) fn carries_values(cx: &Ctx) -> bool {
    *cx.values_thrown.get_or_init(|| {
        let Some(wrap) = crate::throws::common::thrown_error(cx) else {
            return true;
        };
        let mut found = false;
        each_expr(cx, &mut |e| {
            found |= rejected(cx, e, wrap).is_some_and(|x| !is_error(cx, x))
        });
        found
    })
}

/// What `e` throws through `wrap` (`thrownError`), or may reject a promise with: `Promise.reject(x)`,
/// and the call of a function value that takes one value of a dynamic type and returns nothing.
fn rejected<'e>(cx: &Ctx, e: &'e hir::Expr, wrap: DefId) -> Option<&'e hir::Expr> {
    let hir::ExprKind::Call { callee, args } = &e.kind else {
        return None;
    };
    let [x] = args.as_slice() else {
        return None;
    };
    let gives = match callee {
        Callee::Def(d, _) => *d == wrap || is_std_fn(cx, *d, "promiseReject"),
        Callee::Indirect(_) => e.ty == cx.ty.unit && cx.dynamic(x.ty).is_some(),
        _ => false,
    };
    gives.then_some(x)
}

/// Is `x`, before it became a value of a dynamic type, an `Error`?
fn is_error(cx: &Ctx, x: &hir::Expr) -> bool {
    let x = crate::weak_threads::peel(x);
    let error = cx.prelude_adt("Error");
    let class = cx.class_of(x.ty).map(|(d, _)| d);
    class.is_some_and(|d| error.is_some_and(|e| cx.class_extends(d, e)))
}

/// The types of what the program's `Promise.any` calls may be rejected with; `None` when an
/// `errors` may hold anything else.
fn reasons<'c>(cx: &'c Ctx) -> Option<&'c Vec<TyId>> {
    (cx.any_reasons.get_or_init(|| find_reasons(cx))).as_ref()
}

fn find_reasons(cx: &Ctx) -> Option<Vec<TyId>> {
    if cx.modules.iter().any(|m| !m.is_std && names(&m.ast)) {
        return None;
    }
    let mut out: Vec<TyId> = vec![];
    let mut known = true;
    let mut look = |e: &hir::Expr| {
        let hir::ExprKind::Call { callee, args } = &e.kind else {
            return;
        };
        // A member by a key known only at run time may be the array (`(e as any)[k]`).
        if by_key(cx, callee) && !args.get(1).is_some_and(other_name) {
            known = false;
        }
        let Callee::Def(d, targs) = callee else {
            return;
        };
        if !is_std_fn(cx, *d, "promiseAny") {
            return;
        }
        match targs.as_slice() {
            [_, e] if !cx.has_type_params(*e) => out.push(*e),
            // With one error type: an `Error`, whose class says what it holds.
            [_] if !carries_values(cx) => out.extend(cx.ty.table.one_error),
            _ => known = false,
        }
    };
    each_expr(cx, &mut look);
    known.then_some(out)
}

/// Every expression of the program's own code.
fn each_expr(cx: &Ctx, look: &mut dyn FnMut(&hir::Expr)) {
    // None of std's unit: reading a definition of it decodes it.
    for i in cx.defs_past_std_unit().map(|d| d.0 as usize) {
        if std_def(cx, DefId(i as u32)) {
            continue;
        }
        match cx.defs.get(i).and_then(|d| d.as_ref()) {
            Some(Def::Fn(f)) => crate::visit::exprs(&f.body.block, &mut |e| look(e)),
            Some(Def::Global(g)) => crate::visit_ref::exprs_in(&g.init, &mut |e| look(e)),
            Some(Def::Adt(a)) => {
                let defaults = a.fields.iter().filter_map(|f| f.default.as_ref());
                let inits = a.inherited_inits.iter().map(|i| &i.init);
                for e in defaults.chain(inits) {
                    crate::visit_ref::exprs_in(e, &mut |e| look(e));
                }
            }
            _ => {}
        }
    }
    // Initializers as they were checked, which are no definition's body.
    for i in cx.defs_past_std_unit().map(|d| d.0 as usize) {
        if std_def(cx, DefId(i as u32)) {
            continue;
        }
        let exprs: Vec<&hir::Expr> = match &cx.info[i] {
            DefInfo::Global(g) => g.init.iter().collect(),
            DefInfo::Adt(a) => (a.fields.iter().filter_map(|f| f.default.as_ref()))
                .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()))
                .collect(),
            _ => vec![],
        };
        for e in exprs {
            crate::visit_ref::exprs_in(e, &mut |e| look(e));
        }
    }
}

/// Does a call of `callee` read or write the member its second argument names: of an `any`, of a
/// record, which may be a view of an error, or of a `T` of a generic function (`t[k]`), which may be
/// an `any` in a call of it?
fn by_key(cx: &Ctx, callee: &Callee) -> bool {
    use hir::Intrinsic as I;
    match callee {
        Callee::Intrinsic(i) => matches!(
            i,
            I::AnyGet | I::AnySet | I::AnyCall | I::AnyApplyThis | I::KeyRead | I::KeyWrite
        ),
        Callee::Def(m, _) => {
            let record = cx.prelude_adt("Record");
            record.is_some() && cx.try_fn(*m).is_some_and(|f| f.owner == record)
        }
        _ => false,
    }
}

/// Is `key` known and none of [`NAMES`]? The compiler puts constant texts together (`"err" + "ors"`),
/// which the source doesn't show as a name.
fn other_name(key: &hir::Expr) -> bool {
    match &key.kind {
        hir::ExprKind::Lit(hir::Lit::Str(s)) => !NAMES.contains(&s.as_str()),
        k => matches!(k, hir::ExprKind::Lit(_)),
    }
}

/// Is `d` std's function `name`?
fn is_std_fn(cx: &Ctx, d: DefId, name: &str) -> bool {
    let named = |f: &crate::defs::FnInfo| f.name.rsplit("::").next() == Some(name);
    cx.try_fn(d).is_some_and(named) && std_def(cx, d)
}

/// Does module `m` name something of [`NAMES`] in code, other than in a type, or extend the class?
fn names(m: &ast::Module) -> bool {
    let mut v = Named(false);
    walk_module(m, &mut v);
    v.0
}

struct Named(bool);

impl Named {
    fn name(&mut self, n: &str) {
        self.0 |= NAMES.contains(&n);
    }

    fn class(&mut self, t: &TypeExpr) {
        if let T::Named { path, .. } = &t.kind {
            path.iter().for_each(|p| self.name(&p.name));
        }
    }

    fn pattern(&mut self, p: &ast::Pattern) {
        use ast::PatternKind as K;
        match &p.kind {
            K::Object { fields, .. } => fields.iter().for_each(|(k, p)| {
                self.name(&k.name);
                self.pattern(p);
            }),
            K::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
            K::Default { pattern, .. } => self.pattern(pattern),
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Named {
    fn item(&mut self, i: &'a ast::Item) {
        if let ast::ItemKind::Class(t) = &i.kind {
            t.extends.iter().for_each(|b| self.class(b));
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        let patterns = sig.params.iter().filter_map(|p| p.pattern.as_ref());
        patterns.for_each(|p| self.pattern(p));
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => self.pattern(pattern),
            ast::StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.pattern(p),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a VarDecl) {
        self.pattern(&v.pattern);
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            E::Ident(n) => self.name(&n.name),
            E::Member { prop, .. } => self.name(&prop.name),
            E::New { class, .. } => self.class(class),
            E::Lit(Lit::Str(s)) => self.name(s),
            E::Object(props) => props.iter().for_each(|p| {
                if let P::KeyValue(k, _) | P::Shorthand(k) = p {
                    self.name(&k.name);
                }
            }),
            E::Arrow { params, .. } => {
                let patterns = params.iter().filter_map(|p| p.pattern.as_ref());
                patterns.for_each(|p| self.pattern(p));
            }
            _ => {}
        }
    }
}
