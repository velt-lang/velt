//! The attributes of a host element with a spread that may give names no type has (#6973): a
//! `Record`'s keys, and those an object has that its type lacks (`crate::extra_keys`). The element's
//! names and values are lists the program is compiled with, so what such a spread gives is put into
//! them at run time, each name in the place JavaScript gives it (std/lang/hooks/attrs_spread.velt):
//!
//! ```text
//! const given = KeepsKeys(o) ? <spread>(o) : [];
//! const names = ["id", "class"], values = [o.id, "c"];         // <p {...o} class="c">
//! if (KeepsKeys(o)) <open>(names, values, ["*id", "class"], [given]);
//! jsx("p", names, values, …)
//! ```
//!
//! Which objects have other keys is known once every body is checked, and nothing the check gives a
//! type depends on it: `<spread>`, `Object.entries(o as any)`, and `<open>`, std's `attrsSpread`, are
//! functions whose bodies are written then ([`fill`], `kept_lists::fill`), for a type whose objects the
//! program's own code gives other keys. Of any other type lowering takes `KeepsKeys(o)` as false and
//! leaves all of it out.
//!
//! In a program with a `Proxy` the object may be one, or a view of another object, which a cast makes
//! there. Its entries are its traps', read once for the names of its type too (`spread_proxy.rs`), and
//! those are what it gives:
//!
//! ```text
//! const given = <proxy> ? proxySpreadRest(<listed>, 1) : KeepsKeys(o) ? <spread>(o) : [];
//! ```

use velt_common::Span;
use velt_syntax::ast;

use super::super::setters::synth;
use super::provider::Provider;
use crate::any::Dynamic;
use crate::body::object_rest::ReadEntries;
use crate::body::places::set_place_mode;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, PassMode, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The function that calls `attrsSpread` for a provider's values (module docs).
#[derive(Clone)]
pub(crate) struct OpenAttrs {
    pub(in crate::body::expr) def: DefId,
    value: TyId,
    /// The provider's values may be anything: it is given everything.
    every: bool,
    pub(in crate::body::expr) filled: bool,
}

const OPEN: &str = "<open>";
/// The names of its parameters.
const PARAMS: [&str; 4] = ["<names>", "<values>", "<plan>", "<given>"];

/// What the attributes of an element are written as, for one with such a spread.
#[derive(Default)]
pub(super) struct Open {
    /// A name written, or `*` and the names, a `\0` after each, that the type of the next such spread
    /// gives.
    plan: Vec<String>,
    /// The keys and values of each such spread.
    given: Vec<hir::Expr>,
    /// Whether one has other keys: none for a record, which may have any.
    tests: Vec<hir::Expr>,
    /// May one be a proxy or a view?
    proxied: bool,
    /// Is one a record?
    always: bool,
}

impl Open {
    /// The names `names` are given next.
    pub(super) fn written(&mut self, names: impl IntoIterator<Item = String>) {
        self.plan.extend(names);
    }
}

impl FnCx<'_, '_> {
    /// Notes the spread that was read last, whose type gives `names`, in `open`.
    pub(super) fn open_spread(
        &mut self,
        names: Vec<String>,
        open: &mut Open,
        lets: &mut Vec<hir::Stmt>,
    ) {
        let entries = self.spread_read.entries.take();
        let base = self.spread_read.base.take();
        let mut given = base.and_then(|(base, there)| self.given_names(base, there, open));
        if let Some(entries) = entries {
            given = self.given_entries(entries, given, open);
        }
        let Some(given) = given else {
            return open.written(names);
        };
        let given = self.temp("<given>", given, lets);
        open.given.push(given);
        let names: String = names.iter().map(|n| format!("{n}\0")).collect();
        open.plan.push(format!("*{names}"));
    }

    /// The `entries` of a spread that may be a proxy or a view, where it is one, else what is `given`.
    fn given_entries(
        &mut self,
        entries: ReadEntries,
        given: Option<hir::Expr>,
        open: &mut Open,
    ) -> Option<hir::Expr> {
        let any = self.any_ty()?;
        let span = entries.list.span;
        let pair = self.cx.ty.intern(TyKind::Tuple(vec![self.cx.ty.str_, any]));
        let list = self.cx.ty.array(pair);
        let fields = hir::Lit::Float(entries.fields as f64);
        let fields = self.mk(H::Lit(fields), self.cx.ty.f64, span);
        let rest = hooks::proxy_spread_rest(ty::Array::of(entries.list), ty::F64::of(fields));
        let rest = rest.emit(self, list, span);
        let none = self.mk(H::ArrayLit(vec![]), list, span);
        open.proxied = true;
        open.tests.push(entries.proxy.clone());
        Some(self.spread_if(entries.proxy, rest, given.unwrap_or(none), span))
    }

    /// The entries of `base` (where `there`, of one that may be missing, says it is): all of a
    /// record's, and of an object with keys its type lacks, else none. `None` for any other type.
    fn given_names(
        &mut self,
        base: hir::Expr,
        there: Option<hir::Expr>,
        open: &mut Open,
    ) -> Option<hir::Expr> {
        let any = self.any_ty()?;
        let (span, str_, bool_) = (base.span, self.cx.ty.str_, self.cx.ty.bool_);
        let pair = self.cx.ty.intern(TyKind::Tuple(vec![str_, any]));
        let list = self.cx.ty.array(pair);
        let none = self.mk(H::ArrayLit(vec![]), list, span);
        let given = if self.record_args(base.ty).is_some() {
            open.always = true;
            let shared = self.share_if_place(base);
            let held = self.coerce(shared, any);
            // The keys and values are read through the value's descriptor.
            self.note_dyn_members();
            (self.cx).demand_std(velt_common::std_module!(lang_hooks_any_object));
            hooks::any_entries(ty::Any::of(held)).emit(self, list, span)
        } else {
            let known = !self.cx.ty.mentions_param(base.ty) && !self.cx.scopes[self.module].is_std;
            let keeps = |d: DefId| crate::extra_keys::keeps(self.cx, d);
            if !known || !matches!(self.cx.ty.kind(base.ty), TyKind::Adt(d, _) if keeps(*d)) {
                return None;
            }
            let def = (self.cx).kept_list_fn((base.ty, list, true), (self.module, span), true);
            let has = self.intrinsic(Intrinsic::KeepsKeys, vec![base.clone()], bool_, span);
            let call = H::Call {
                callee: Callee::Def(def, vec![]),
                args: vec![base],
            };
            let listed = self.mk(call, list, span);
            open.tests.push(match &there {
                Some(there) => {
                    let kind = H::Logical {
                        op: hir::LogicOp::And,
                        lhs: Box::new(there.clone()),
                        rhs: Box::new(has.clone()),
                    };
                    self.mk(kind, bool_, span)
                }
                None => has.clone(),
            });
            self.spread_if(has, listed, none.clone(), span)
        };
        Some(match there {
            Some(there) => self.spread_if(there, given, none, span),
            None => given,
        })
    }

    /// The `names` and `values` of an element, the lists `jsx` is given, with what the spreads of
    /// `open` give.
    pub(super) fn open_attrs(
        &mut self,
        p: &Provider,
        [names, values]: [hir::Expr; 2],
        open: Open,
        lets: &mut Vec<hir::Stmt>,
    ) -> [hir::Expr; 2] {
        let Some(given_ty) = open.given.first().map(|g| g.ty) else {
            return [names, values];
        };
        let (span, names_ty, unit) = (names.span, names.ty, self.cx.ty.unit);
        let tys = [names_ty, values.ty, names_ty, self.cx.ty.array(given_ty)];
        let lists = [("<names>", names), ("<values>", values)];
        let lists = lists.map(|(name, list)| self.temp(name, list, lets));
        let used = |mode: UseMode| {
            lists.clone().map(|mut l| {
                set_place_mode(&mut l, mode);
                l
            })
        };
        let list = |cx: &Self, items: Vec<hir::Expr>, t: TyId| cx.mk(H::ArrayLit(items), t, span);
        let plan = open.plan.iter().map(|n| self.str_lit(n, span)).collect();
        let plan = list(self, plan, names_ty);
        let always = open.always;
        let mut given = open.given;
        for g in &mut given {
            set_place_mode(g, UseMode::Move);
        }
        let given = list(self, given, tys[3]);
        let every = self.cx.dynamic(p.attr_value) == Some(Dynamic::Any);
        let [n, v] = used(UseMode::BorrowMut);
        let call = if always || open.proxied {
            let every = self.mk(H::Lit(hir::Lit::Bool(every)), self.cx.ty.bool_, span);
            (self.cx).demand_std(velt_common::std_module!(lang_hooks_attrs_spread));
            let call = hooks::attrs_spread(
                [p.attr_value],
                ty::Array::<ty::Str>::of(n),
                ty::Array::<ty::Gen>::of(v),
                ty::Array::<ty::Str>::of(plan),
                ty::Array::<ty::Array<ty::Tuple>>::of(given),
                ty::Bool::of(every),
            );
            call.emit(self, unit, span)
        } else {
            let def = (self.cx).open_attrs_fn((p.attr_value, every), tys, (self.module, span));
            let call = H::Call {
                callee: Callee::Def(def, vec![]),
                args: vec![n, v, plan, given],
            };
            self.mk(call, unit, span)
        };
        // A record's keys are always asked for, an object's where one of them has some.
        let run = if always {
            call
        } else {
            let nothing = nothing(self.cx, span);
            (open.tests.into_iter().rev()).fold(nothing, |els, test| {
                self.spread_if(test, call.clone(), els, span)
            })
        };
        lets.push(hir::Stmt {
            kind: hir::StmtKind::Expr(run),
            span,
        });
        used(UseMode::Move)
    }
}

/// A statement's value that does nothing.
fn nothing(cx: &Ctx, span: Span) -> hir::Expr {
    let block = hir::Block {
        stmts: vec![],
        value: None,
        span,
    };
    hir::Expr {
        kind: H::Block(block),
        ty: cx.ty.unit,
        span,
    }
}

impl Ctx<'_> {
    /// The function for attributes of type `value`, whose parameters are of `tys`.
    fn open_attrs_fn(
        &mut self,
        (value, every): (TyId, bool),
        tys: [TyId; 4],
        at: (usize, Span),
    ) -> DefId {
        let same = |o: &&OpenAttrs| (o.value, o.every) == (value, every);
        if let Some(def) = self.kept_lists.open.iter().find(same).map(|o| o.def) {
            self.list_stays(def, at.1);
            return def;
        }
        crate::body::recheck::made_once(self, |cx| {
            use PassMode::{Borrow, BorrowMut};
            let modes = [BorrowMut, BorrowMut, Borrow, Borrow];
            let params: Vec<_> = (PARAMS.into_iter().zip(tys).zip(modes))
                .map(|((name, ty), mode)| (name, ty, mode))
                .collect();
            let def = cx.late_fn(OPEN, &params, cx.ty.unit, at);
            cx.write_late_fn(def, |g| nothing(g.cx, at.1));
            cx.kept_lists.open.push(OpenAttrs {
                def,
                value,
                every,
                filled: false,
            });
            def
        })
    }
}

/// Writes the functions calling `attrsSpread` (module docs), once a spread has something to give.
pub(crate) fn fill(cx: &mut Ctx) {
    if cx.kept_lists.open.iter().all(|o| o.filled) {
        return;
    }
    cx.demand_std(velt_common::std_module!(lang_hooks_attrs_spread));
    for i in 0..cx.kept_lists.open.len() {
        let OpenAttrs {
            def, every, filled, ..
        } = cx.kept_lists.open[i];
        if std::mem::replace(&mut cx.kept_lists.open[i].filled, true) || filled {
            continue;
        }
        let span = cx.fn_info(def).span;
        cx.write_late_fn(def, |g| {
            let name = |i: usize| {
                let name = PARAMS[i].to_string();
                synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
            };
            let every = synth(ast::ExprKind::Lit(ast::Lit::Bool(every)), span);
            hooks::attrs_spread(
                vec![],
                ty::Array::<ty::Str>::of(name(0)),
                ty::Array::<ty::Gen>::of(name(1)),
                ty::Array::<ty::Str>::of(name(2)),
                ty::Array::<ty::Array<ty::Tuple>>::of(name(3)),
                ty::Bool::of(every),
            )
            .check(g, span)
        });
        crate::body::lazy_std::walk_again(cx, def);
    }
}

// The encoding of a finished unit (`units::codec`).
crate::units::codec::structs! {
    OpenAttrs { def, value, every, filled }
}
