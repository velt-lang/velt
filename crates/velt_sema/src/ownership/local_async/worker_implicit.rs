//! The code of a class that runs with no call written for it (E1 and E2, #5224): the
//! initializers of its fields, which `new` runs, and its hooks, which the language, the
//! formatters or std call: `[Symbol.dispose]()` when a value is dropped, `toString()`,
//! `toJSON()`, `valueOf()` and the like when one is converted. Also the methods a call or a read
//! by name through an `any` (`v.run()`, `v[k]`) may run.

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast::{SYMBOL_ASYNC_ITERATOR, SYMBOL_ITERATOR};

use crate::collect::{ASYNC_DISPOSE, DISPOSE};
use crate::ctx::Ctx;
use crate::defs::member_key;
use crate::hir::{
    Block, Body, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalDef, LocalId,
    Stmt, StmtKind as S, TyId, TyKind,
};
use crate::hooks;
use crate::ownership::local_closures::walk::{self, Visit};

use super::targets::{held_adts, literal_fns, object_type, program_values, Literals, Read};
use super::types::held_parts;

/// The methods called with no call written (module docs).
const HOOKS: [&str; 8] = [
    DISPOSE,
    ASYNC_DISPOSE,
    hooks::TO_STRING,
    hooks::TO_JSON,
    hooks::INSPECT,
    "valueOf",
    "[Symbol.toPrimitive]",
    "compareTo",
];

/// The hooks class `c` declares.
pub(super) fn hook_methods(cx: &Ctx, c: DefId) -> Vec<DefId> {
    let Some(a) = cx.adt(c) else { return vec![] };
    (HOOKS.iter())
        .filter_map(|h| a.methods.get(*h).filter(|m| !m.is_static).map(|m| m.def))
        .collect()
}

/// The functions the fields of object type `c` named like a hook, or an iterator, may hold
/// (`{ toString: () => … }`): the program's when the fields' literals don't say them all.
pub(super) fn hook_fields(cx: &mut Ctx, lits: &Literals, c: DefId) -> Vec<DefId> {
    let Some(a) = cx.adt(c).filter(|a| object_type(a)) else {
        return vec![];
    };
    let iterators = [SYMBOL_ITERATOR, SYMBOL_ASYNC_ITERATOR];
    let fields: Vec<(String, TyId)> = (a.fields.iter())
        .filter(|f| HOOKS.contains(&&*f.name) || iterators.contains(&&*f.name))
        .map(|f| (f.name.to_string(), f.ty))
        .collect();
    let mut out = vec![];
    for (name, ty) in fields {
        if let Some(fns) = literal_fns(cx, lits, c, &name) {
            out.extend(fns.into_iter().map(|(g, _)| g));
            continue;
        }
        let ty = match cx.ty.kind(ty) {
            TyKind::Option(t, _) => *t,
            _ => ty,
        };
        if let TyKind::FnPtr { params, .. } = cx.ty.kind(ty).clone() {
            out.extend(program_values(cx, lits, &params, Read::Typed));
        }
    }
    out
}

/// The name of method `d` of a class, by its class's table, when it is one.
pub(super) fn method_key<'a>(cx: &'a Ctx, d: DefId) -> Option<(DefId, &'a str)> {
    let owner = cx.try_fn(d)?.owner?;
    let methods = &cx.adt(owner)?.methods;
    let found = methods.iter().find(|(_, m)| m.def == d && !m.is_static)?;
    Some((owner, found.0.as_str()))
}

/// Is `d` a method std or the language may call: a hook, one that implements an interface of
/// std's (`next` of an `Iterator`), or one that overrides a method of a class of std's?
pub(super) fn called_by_std(cx: &Ctx, d: DefId) -> bool {
    let is_std = |m: usize| cx.modules.get(m).is_some_and(|m| m.is_std);
    let Some((owner, key)) = method_key(cx, d) else {
        return false;
    };
    let implements = || {
        (cx.impls.iter())
            .any(|i| i.methods.contains(&d) && cx.iface(i.iface).is_some_and(|f| is_std(f.module)))
    };
    let overrides = || {
        let bases = with_bases(cx, owner);
        (bases.iter().skip(1).filter_map(|&b| cx.adt(b)))
            .any(|a| is_std(a.module) && a.methods.contains_key(key))
    };
    HOOKS.contains(&key) || implements() || overrides()
}

/// Class `c` and the classes it extends, itself first.
pub(super) fn with_bases(cx: &Ctx, c: DefId) -> Vec<DefId> {
    let mut out = vec![c];
    while let Some(TyKind::Adt(b, _)) = (out.last())
        .and_then(|&c| cx.adt(c)?.base)
        .map(|b| cx.ty.kind(b))
    {
        if out.contains(b) {
            break;
        }
        out.push(*b);
    }
    out
}

/// The initializers class `c` gives its own fields, and those it gives fields it inherits, as a
/// function `new` calls: `this` is its first local. `None` when it has none.
pub(super) fn initializers(cx: &mut Ctx, c: DefId) -> Option<FnDef> {
    let a = cx.adt(c)?;
    let own = (a.fields.iter().skip(a.own_fields_start)).filter_map(|f| f.default.as_ref());
    let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
    let inits: Vec<Expr> = own.chain(redefined).cloned().collect();
    let (name, span, generics) = (
        format!("{}.<fields>", a.name),
        a.span,
        a.generics.len() as u32,
    );
    if inits.is_empty() {
        return None;
    }
    let args: Vec<TyId> = (0..generics).map(|n| cx.ty.param(n)).collect();
    let this = cx.ty.intern(TyKind::Adt(c, args));
    Some(as_function(cx, name, this, inits, span))
}

/// The expressions `run` as the body of a function, whose first local is of type `this`.
pub(super) fn as_function(cx: &Ctx, name: String, this: TyId, run: Vec<Expr>, span: Span) -> FnDef {
    // An initializer names no local but `this`; any other index it holds gets one too.
    let mut top = Top(0);
    for e in &run {
        walk::expr(e, &mut top);
    }
    let local = LocalDef {
        name: "this".into(),
        ty: this,
        mutable: false,
        boxed: false,
        weak: false,
        cursor: false,
        span,
    };
    let stmts = (run.into_iter())
        .map(|e| Stmt {
            span: e.span,
            kind: S::Expr(e),
        })
        .collect();
    FnDef {
        name,
        generics: 0,
        params: vec![],
        ret: cx.ty.unit,
        is_async: false,
        is_generator: false,
        self_ty: Some(this),
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: Body {
            locals: vec![local; top.0 as usize + 1],
            block: Block {
                stmts,
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }
}

/// The highest local an expression names.
struct Top(u32);

impl Visit for Top {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let { local, .. } = &s.kind {
            self.0 = self.0.max(local.0);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Local(LocalId(l), _) = e.kind {
            self.0 = self.0.max(l);
        }
    }
}

/// The classes a value of type `t` may be an instance of or hold one of, each type looked at once
/// (`seen`).
pub(super) fn classes_in(
    cx: &mut Ctx,
    lits: &Literals,
    t: TyId,
    seen: &mut FxHashSet<TyId>,
) -> Vec<DefId> {
    let mut out = vec![];
    let mut work = vec![t];
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        if cx.dynamic(t).is_some() {
            out.extend(held_adts(cx, lits));
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => {
                let below = lits.below(d);
                out.extend(below.iter().copied());
                let below: Vec<DefId> = below.into_iter().filter(|&c| c != d).collect();
                work.extend(held_parts(cx, t, &below));
                work.extend(cx.ty.table.args_but_errors(d, args));
            }
            TyKind::Dyn(iface, args) => {
                let impls = (cx.impls.iter()).filter(|i| i.iface == iface && cx.has_impl(i));
                work.extend(impls.map(|i| i.ty));
                work.extend(cx.ty.table.args_but_errors(iface, args));
            }
            // A function value holds what it captured, which its own body names.
            TyKind::FnPtr { .. } => {}
            _ => work.extend(held_parts(cx, t, &[])),
        }
    }
    out
}

/// The member a call through an `any` names: its key in a class's table, or `None` when only the
/// running program knows it.
pub(super) type Member = Option<String>;

/// The member `callee` given `args` reads, writes or calls by name on an `any`, if it is such an
/// operation.
pub(super) fn any_member(callee: &Callee, args: &[Expr]) -> Option<Member> {
    let Callee::Intrinsic(i) = callee else {
        return None;
    };
    let set = matches!(i, Intrinsic::AnySet);
    if !set && !matches!(i, Intrinsic::AnyGet | Intrinsic::AnyCall) {
        return None;
    }
    Some(match args.get(1).map(|k| &k.kind) {
        Some(E::Lit(Lit::Str(s))) => Some(member_key(s, set)),
        _ => None,
    })
}

/// The methods an operation on `member` of an `any` may run.
pub(super) fn any_targets(cx: &mut Ctx, lits: &Literals, member: &Member) -> Vec<DefId> {
    let mut out = vec![];
    for c in held_adts(cx, lits) {
        for c in with_bases(cx, c) {
            let Some(a) = cx.adt(c) else { continue };
            match member {
                Some(k) => out.extend(a.methods.get(k).filter(|m| !m.is_static).map(|m| m.def)),
                None => out.extend(a.methods.values().filter(|m| !m.is_static).map(|m| m.def)),
            }
        }
    }
    out.sort_by_key(|d| d.0);
    out.dedup();
    out
}
