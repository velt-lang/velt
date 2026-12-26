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

const CLASS: &str = "AggregateError";
const FIELD: &str = "#errors";
/// The class of the error that carries a thrown value, and its field (std/lang/hooks/thrown.velt).
const CARRIER: &str = "ThrownValue";
const CARRIED: &str = "value";
/// The error that carries two (std/lang/suppressed_error), and its fields.
const PAIR: &str = "SuppressedError";
const PAIRED: &[&str] = &["error", "suppressed"];
/// The names of std's parameters for an error.
const REASONS: &[&str] = &["e", "err", "error", "reason", "suppressed"];
/// Its methods that take one.
const REJECTS: &[&str] = &["abort", "cancel", "error", "reject", "throw"];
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

/// Is `f` the field of a `ThrownValue` with what was thrown, or one of a `SuppressedError`'s?
fn carried(cx: &Ctx, f: &FieldInfo) -> bool {
    let of = match f.name.as_str() {
        CARRIED => CARRIER,
        n if PAIRED.contains(&n) => PAIR,
        _ => return false,
    };
    (cx.adt_defs().iter()).any(|&d| {
        let class = |a: &crate::defs::AdtInfo| {
            a.name == of && a.fields.iter().any(|own| own.span == f.span)
        };
        cx.adt(d).is_some_and(class) && cx.declared_in_std(d)
    })
}

/// May the program's code throw a value that is no `Error`, or give std one to throw?
pub(crate) fn carries_values(cx: &Ctx) -> bool {
    values_thrown(cx).is_none_or(|ts| !ts.is_empty())
}

/// The types of the values that are no `Error` and that the program's code throws, or gives std to
/// throw; `None` where one may be anything. Asked first while every body is in its definition: a check
/// may take the one it looks at out.
fn values_thrown<'c>(cx: &'c Ctx) -> Option<&'c Vec<TyId>> {
    // Std's own stage doesn't know the program.
    if cx.units_stage == crate::units::Stage::Std {
        return None;
    }
    (cx.values_thrown.get_or_init(|| find_thrown(cx))).as_ref()
}

fn find_thrown(cx: &Ctx) -> Option<Vec<TyId>> {
    let wrap = crate::throws::common::thrown_error(cx)?;
    let inside = crate::throws::common::thrown_inside(cx);
    let takes_out = |x: &hir::Expr| {
        matches!(&crate::weak_threads::peel(x).kind, hir::ExprKind::Call { callee: Callee::Def(d, _), .. }
            if Some(*d) == inside)
    };
    let mut out: Vec<TyId> = vec![];
    let mut known = true;
    each_expr(cx, &mut |f, e| {
        for x in reasons_given(cx, e, wrap) {
            // What a `catch` took is counted where it was thrown.
            let again = match &crate::weak_threads::peel(x).kind {
                hir::ExprKind::Local(l, _) => f.is_some_and(|f| {
                    !f.body.locals[l.0 as usize].mutable && holds(&f.body.block, *l, &takes_out)
                }),
                _ => takes_out(x),
            };
            if again || is_error(cx, x) {
                continue;
            }
            let t = crate::weak_threads::peel(x).ty;
            match cx.dynamic(t).is_some() || cx.has_type_params(t) {
                true => known = false,
                false if !out.contains(&t) => out.push(t),
                false => {}
            }
        }
    });
    known.then_some(out)
}

/// Is local `l` declared in `b` with a value that `with` says yes to?
fn holds(b: &hir::Block, l: hir::LocalId, with: &dyn Fn(&hir::Expr) -> bool) -> bool {
    struct Find<'a>(hir::LocalId, &'a dyn Fn(&hir::Expr) -> bool, bool);
    impl crate::visit_ref::Visit for Find<'_> {
        fn stmt(&mut self, s: &hir::Stmt) {
            if let hir::StmtKind::Let {
                local,
                init: Some(x),
            } = &s.kind
            {
                self.2 |= *local == self.0 && (self.1)(x);
            }
        }
    }
    let mut find = Find(l, with, false);
    crate::visit_ref::block(b, &mut find);
    find.2
}

/// What `e` throws through `wrap` (`thrownError`), or gives std that may throw it:
/// - an argument for a parameter of a dynamic type that says it is an error ([`REASONS`]):
///   `Promise.reject(x)`, `g.throw(x)`, `controller.abort(x)`, a stream's `error(x)` and `cancel(x)`;
/// - the arguments of a call through an `any` by such a method's name ([`REJECTS`]), or by none that is
///   known, and of an interface's method of such a name;
/// - the argument of a function value that takes one value of a dynamic type and returns nothing
///   (`reject` of a `new Promise`).
fn reasons_given<'e>(
    cx: &Ctx,
    e: &'e hir::Expr,
    wrap: DefId,
) -> impl Iterator<Item = &'e hir::Expr> {
    let (callee, args) = match &e.kind {
        hir::ExprKind::Call { callee, args } => (Some(callee), args.as_slice()),
        hir::ExprKind::New { args, .. } => (None, args.as_slice()),
        hir::ExprKind::Assign { place, value } => match &place.kind {
            hir::ExprKind::Field { base, index, .. } if pair_field(cx, base.ty, *index) => {
                (None, std::slice::from_ref(&**value))
            }
            _ => (None, &[][..]),
        },
        _ => (None, &[][..]),
    };
    let of = |d: DefId| {
        let f = cx.try_fn(d).filter(|_| std_def(cx, d))?;
        // The receiver comes first, and is no parameter.
        let skip = args.len().saturating_sub(f.params.len());
        let named = f.params.iter().enumerate().filter(|(_, p)| {
            let ty = cx.ty.opt_payload(p.ty).unwrap_or(p.ty);
            REASONS.contains(&p.name.as_str()) && cx.dynamic(ty).is_some()
        });
        Some(named.map(|(i, _)| i + skip).collect())
    };
    let made = |d: DefId| cx.adt(d).and_then(|a| a.ctor).and_then(of);
    let at: Vec<usize> = match callee {
        None => match &e.kind {
            hir::ExprKind::New { def, .. } => made(*def).unwrap_or_default(),
            _ => (0..args.len()).collect(),
        },
        Some(Callee::Def(d, _)) if *d == wrap => vec![0],
        Some(Callee::Def(d, _)) => of(*d).unwrap_or_default(),
        Some(Callee::Virtual { slot }) => {
            let class = args.first().and_then(|a| cx.class_of(a.ty));
            let table = class.and_then(|(c, _)| cx.vtable_of(c));
            let method = table.and_then(|t| t.get(*slot as usize).copied());
            method.and_then(of).unwrap_or_default()
        }
        // An interface's method that std may implement.
        Some(Callee::Dyn { slot, .. } | Callee::ParamMethod { slot, .. }) => {
            let iface = match (callee, args.first().map(|a| cx.ty.kind(a.ty))) {
                (Some(Callee::ParamMethod { iface, .. }), _) => Some(*iface),
                (_, Some(hir::TyKind::Dyn(d, _))) => Some(*d),
                _ => None,
            };
            let methods = iface.and_then(|d| cx.iface(d)).map(|i| &i.methods);
            let name = methods
                .and_then(|m| m.get(*slot as usize))
                .map(|m| m.name.as_str());
            let takes = |&i: &usize| {
                name.is_some_and(|n| REJECTS.contains(&n)) && cx.dynamic(args[i].ty).is_some()
            };
            (1..args.len()).filter(takes).collect()
        }
        Some(Callee::Indirect(_)) if e.ty == cx.ty.unit && args.len() == 1 => {
            vec![0; usize::from(cx.dynamic(args[0].ty).is_some())]
        }
        Some(Callee::Intrinsic(hir::Intrinsic::GeneratorThrow)) => vec![args.len() - 1],
        Some(Callee::Intrinsic(hir::Intrinsic::AnySet)) => {
            let key = args.get(1).map(|k| &k.kind);
            let known = matches!(key, Some(hir::ExprKind::Lit(hir::Lit::Str(s))) if PAIRED.contains(&s.as_str()));
            (2..args.len()).filter(|_| known).collect()
        }
        Some(Callee::Intrinsic(hir::Intrinsic::AnyCall)) => {
            let known = args.get(1).and_then(|k| match &k.kind {
                hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(REJECTS.contains(&s.as_str())),
                _ => None,
            });
            (3..args.len()).filter(|_| known != Some(false)).collect()
        }
        _ => vec![],
    };
    at.into_iter().filter_map(move |i| args.get(i))
}

/// Is field `index` of a `t` one of a `SuppressedError`'s?
fn pair_field(cx: &Ctx, t: TyId, index: u32) -> bool {
    let class = cx.class_of(t).and_then(|(d, _)| cx.adt(d));
    class
        .and_then(|a| a.fields.get(index as usize))
        .is_some_and(|f| f.name != CARRIED && carried(cx, f))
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
    each_expr(cx, &mut |_, e| look(e));
    known.then_some(out)
}

/// Every expression of the program's own code, with the function whose body it is in.
fn each_expr(cx: &Ctx, look: &mut dyn FnMut(Option<&hir::FnDef>, &hir::Expr)) {
    // None of std's unit: reading a definition of it decodes it.
    for i in cx.defs_past_std_unit(Question::Pass).map(|d| d.0 as usize) {
        if std_def(cx, DefId(i as u32)) {
            continue;
        }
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
    }
    // Initializers as they were checked, which are no definition's body.
    for i in cx.defs_past_std_unit(Question::Pass).map(|d| d.0 as usize) {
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
            crate::visit_ref::exprs_in(e, &mut |e| look(None, e));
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
