//! What may the dynamic fields of std's errors hold: the `errors` of an `AggregateError`, and the value
//! in a `ThrownValue`, which carries a thrown value that is no `Error` (`throws::common`)? The latter
//! holds one of the values the program throws, or gives std to throw.
//!
//! The field `errors` is an `any[]`, so in a program that has the class (one that calls `Promise.any`)
//! every `Error` could hold any value. Where the program makes no such error itself and writes no
//! `errors`, what is in them is what the promises given to `Promise.any` were rejected with, and the
//! types of those are known.
//!
//! A program that reads or writes a member by a key known only at run time, of an `any` or of a
//! record (which may view an error), may get at the array: then the field may hold anything.

use crate::units::asked::Question;
use velt_syntax::ast::{self, Expr, ExprKind as E, Lit, ObjectProp as P, TypeExpr};
use velt_syntax::ast::{TypeExprKind as T, VarDecl};
use velt_syntax::visit::{walk_module, Visit};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FieldInfo};
use crate::hir::{self, Callee, Def, DefId, TyId};
use crate::values_thrown::{carried, carries_values, values_thrown};

const CLASS: &str = "AggregateError";
const FIELD: &str = "#errors";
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
/// `AggregateError`, whose are the reasons it can have, and for a thrown value in a `ThrownValue` or a
/// `SuppressedError`, which is one of those the program throws (or an `Error`; module docs).
pub(crate) fn field_types(cx: &Ctx, of: &[FieldInfo]) -> Vec<TyId> {
    let mut out = vec![];
    for f in of {
        match errors_field(cx, f) {
            Some(known) => out.extend(known),
            None if carried(cx, f) => match values_thrown(cx) {
                Some(known) => out.extend(known),
                None => out.push(f.ty),
            },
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
    each_expr(cx, &mut |_, e| look(e));
    known.then_some(out)
}

/// Every expression of the program's own code, with the function whose body it is in.
pub(crate) fn each_expr(cx: &Ctx, look: &mut dyn FnMut(Option<&hir::FnDef>, &hir::Expr)) {
    // None of std's unit: reading a definition of it decodes it.
    for d in cx.defs_past_std_unit(Question::Pass) {
        if !std_def(cx, d) {
            exprs_of(cx, d, look);
        }
    }
}

/// Every expression of definition `d`.
pub(crate) fn exprs_of(cx: &Ctx, d: DefId, look: &mut dyn FnMut(Option<&hir::FnDef>, &hir::Expr)) {
    let i = d.0 as usize;
    match cx.defs.get(i).and_then(|d| d.as_ref()) {
        Some(Def::Fn(f)) => crate::visit::exprs(&f.body.block, &mut |e| look(Some(f), e)),
        Some(Def::Global(g)) => crate::visit_ref::exprs_in(&g.init, &mut |e| look(None, e)),
        Some(Def::Adt(a)) => {
            let defaults = a.fields.iter().filter_map(|f| f.default.as_ref());
            let inits = a.inherited_inits.iter().map(|i| &i.init);
            for e in defaults.chain(inits) {
                crate::visit_ref::exprs_in(e, &mut |e| look(None, e));
            }
        }
        _ => {}
    }
    // Initializers as they were checked, which are no definition's body.
    let exprs: Vec<&hir::Expr> = match &cx.info[i] {
        DefInfo::Global(g) => g.init.iter().collect(),
        DefInfo::Adt(a) => (a.fields.iter().filter_map(|f| f.default.as_ref()))
            .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()))
            .collect(),
        _ => vec![],
    };
    for e in exprs {
        crate::visit_ref::exprs_in(e, &mut |e| look(None, e));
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
