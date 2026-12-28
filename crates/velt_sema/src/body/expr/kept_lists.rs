//! `Object.values(o)` and `Object.entries(o)` of an object that has keys its type lacks
//! (`crate::extra_keys`, #7252). They are listed for the names the type has (`object_values.rs`), so an
//! object with others is listed as an `any` is, by a function for each such type and list:
//!
//! ```text
//! IsTypedProxy(o) || KeepsKeys(o) ? <listed>(o) : Object.keys(o).map((k) => k === "a" ? o.a : o.b)
//! function <listed>(o: T): Out { return Object.values(o as any) as any as Out; }
//! function <listed>(o: T): Out { return Object.entries(o as any).map((e) => e as any as Out[0]); }
//! ```
//!
//! Its values are converted to the types TypeScript gives the list where the program reads them
//! (velt_vir lower/lazy_parts.rs), so one that is of none of them is a `TypeError` where it is
//! used. The body is written once the program's bodies are checked and only for a type whose
//! objects may keep such keys, or in a program with proxies, which an object converted from an
//! `any` may be a view through ([`fill`]): any other program has none of that code, and lowering
//! leaves the tests out (velt_vir `FnLower::const_cond`).

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::readonly_arrays::PAIR_VALUE;
use crate::body::recheck::made_once;
use crate::body::{FnCx, Frame, LocalKind};
use crate::collect::getters::getter_def;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ParamSig};
use crate::hir::{self, Def, DefId, ExprKind as H, Intrinsic, PassMode, TyId, TyKind};
use crate::resolve::TyEnv;

#[path = "kept_pairs.rs"]
mod kept_pairs;

/// The functions written for a check (`Ctx::kept_lists`).
#[derive(Clone, Default)]
pub(crate) struct KeptLists {
    lists: Vec<KeptList>,
    /// Those putting what a spread gives into a host element's attributes.
    pub(super) open: Vec<super::jsx::open_spread::OpenAttrs>,
}

impl KeptLists {
    pub(crate) fn len(&self) -> usize {
        self.lists.len() + self.open.len()
    }

    /// The functions among `made`, those of bodies that are checked again: the ones not written yet,
    /// which are taken out to be made again (`body/made_again.rs`), and those for a spread that are.
    /// (Another one that is written stays out of both: its closure would be another in the edited
    /// program, and the edit is refused, `body/once_done.rs`.)
    pub(crate) fn take_made(&mut self, made: &[DefId]) -> (Vec<DefId>, Vec<DefId>) {
        let (mut again, mut written) = (vec![], vec![]);
        let mut stays = |def: DefId, filled: bool| {
            let own = made.contains(&def);
            if own {
                if filled { &mut written } else { &mut again }.push(def);
            }
            !own || filled
        };
        (self.lists).retain(|l| l.filled && !l.spread || stays(l.def, l.filled));
        self.open.retain(|o| stays(o.def, o.filled));
        (again, written)
    }

    /// Is one for a spread into a host element? What it gives is known with the program.
    pub(crate) fn spreads(&self) -> bool {
        !self.open.is_empty() || self.lists.iter().any(|l| l.spread)
    }
}

/// The function that lists the values or the entries of an object with other keys (module docs).
#[derive(Clone)]
pub(crate) struct KeptList {
    def: DefId,
    object: TyId,
    out: TyId,
    entries: bool,
    span: Span,
    filled: bool,
    /// For a spread into a host element (`super::jsx::open_spread`): only for a type whose objects the
    /// program's own code gives other keys or that may stand for another object, and empty else.
    spread: bool,
}

/// The name of the functions here. A pair they make converts each part where it is read (velt_vir
/// lower/lazy_parts.rs).
pub const KEPT_LIST: &str = "<listed>";

/// That of one for a spread into a host element, whose pairs hold any value as it is.
const SPREAD_LIST: &str = "<spread>";

/// The names of its parameter, of the type of its pairs and of one of them: no program can write them.
const OBJECT: &str = "<object>";
const PAIR: &str = "<pair>";
const ENTRY: &str = "<entry>";

/// Is `f`, one of the functions here, for a type whose objects may keep such keys: is it written?
pub fn lists_kept(f: &hir::FnDef) -> bool {
    !(f.body.block.stmts.iter()).any(|s| match &s.kind {
        hir::StmtKind::Return(Some(e)) => matches!(
            &e.kind,
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Panic),
                ..
            }
        ),
        _ => false,
    })
}

/// `list.map((e) => e as any as <pair>)`.
fn as_pairs(list: ast::Expr, span: Span) -> ast::Expr {
    // What an arrow and a call throw is known by where they are.
    let at = Span::new(span.file, span.lo, span.lo);
    let ident = |name: &str| ast::Ident {
        name: name.to_string(),
        span: at,
    };
    let cast = |e: ast::Expr, name: &str| {
        let ty = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident(name)],
                args: vec![],
            },
            span: at,
        };
        let expr = Box::new(e);
        synth(ast::ExprKind::Cast { expr, ty }, at)
    };
    let entry = synth(ast::ExprKind::Ident(ident(ENTRY)), at);
    let arrow = super::object_values::arrow(ENTRY, cast(cast(entry, "any"), PAIR), at);
    let map = ast::ExprKind::Member {
        object: Box::new(list),
        prop: ident("map"),
        optional: false,
    };
    let call = ast::ExprKind::Call {
        callee: Box::new(synth(map, at)),
        type_args: vec![],
        args: vec![arrow],
        optional: false,
    };
    synth(call, span)
}

impl FnCx<'_, '_> {
    /// Marks the names a pattern (`pats`) binds from the pair `ty` of such a list, whose value may be
    /// none of its type.
    pub(in crate::body) fn note_pair_names(&mut self, ty: TyId, pats: &[hir::Pat]) {
        let pair = |l: &KeptList| {
            l.entries && !l.spread && matches!(self.cx.ty.kind(l.out), TyKind::Array(p) if *p == ty)
        };
        if !self.cx.kept_lists.lists.iter().any(pair) {
            return;
        }
        for p in pats.iter().skip(1) {
            if let hir::PatKind::Binding(l, _) = p.kind {
                self.mark_local(l, PAIR_VALUE);
            }
        }
    }

    /// The local `l` is read: may that be a value of none of its type?
    pub(super) fn note_pair_read(&mut self, l: hir::LocalId) {
        if self.local_marked(l, PAIR_VALUE) {
            self.f.pair_reads += 1;
        }
    }

    /// `plain`, the list `out` of the values or `entries` of `o`, for an object with its type's keys
    /// alone; else the list of all of them.
    pub(super) fn kept_list(
        &mut self,
        o: &ast::Expr,
        plain: hir::Expr,
        entries: bool,
        span: Span,
    ) -> hir::Expr {
        let object = self.expr(o, None, crate::body::Want::Borrow);
        self.kept_list_of(object, plain, entries, span)
    }

    /// [`Self::kept_list`] of the place `object`.
    pub(super) fn kept_list_of(
        &mut self,
        object: hir::Expr,
        plain: hir::Expr,
        entries: bool,
        span: Span,
    ) -> hir::Expr {
        let (out, t) = (plain.ty, object.ty);
        let keeps = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => crate::extra_keys::keeps(self.cx, *d),
            _ => false,
        };
        let known = |t: TyId| !self.cx.ty.mentions_param(t) && !self.cx.ty.has_error(t);
        if !keeps || !known(t) || !known(out) || self.cx.scopes[self.module].is_std {
            return plain;
        }
        let def = self
            .cx
            .kept_list_fn((t, out, entries), (self.module, span), false);
        let bool_ = self.cx.ty.bool_;
        // What a proxy stands for may have others too: it is asked first, as it has no keys itself.
        let mut list = plain;
        for test in [Intrinsic::KeepsKeys, Intrinsic::IsTypedProxy] {
            let call = H::Call {
                callee: hir::Callee::Def(def, vec![]),
                args: vec![object.clone()],
            };
            let cond = self.intrinsic(test, vec![object.clone()], bool_, span);
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(self.mk(call, out, span)),
                els: Box::new(list),
            };
            list = self.mk(kind, out, span);
        }
        list
    }

    /// `Object.values(o as any) as any as out`, or the entries.
    fn listed_as_any(&mut self, list: &KeptList) -> hir::Expr {
        let span = list.span;
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span,
        };
        let any = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident("any")],
                args: vec![],
            },
            span,
        };
        let cast = ast::ExprKind::Cast {
            expr: Box::new(synth(ast::ExprKind::Ident(ident(OBJECT)), span)),
            ty: any,
        };
        let o = synth(cast, span);
        if let (true, TyKind::Array(pair)) = (list.entries, self.cx.ty.kind(list.out)) {
            // Each pair is one of the list's, for good: `(e) => e as any as <pair>`.
            let bound = (PAIR.to_string(), *pair);
            self.env.locals.push(bound);
            let listed = self.any_values_mapped("entries", &o, span, |l| as_pairs(l, span));
            self.env.locals.pop();
            return listed.unwrap_or_else(|| self.error_expr(span));
        }
        let listed = self.any_values("values", &o, span);
        let (Some(listed), Some(any)) = (listed, self.any_ty()) else {
            return self.error_expr(span);
        };
        let listed = self.coerce(listed, any);
        self.unbox_dynamic(listed, list.out)
    }
}

impl Ctx<'_> {
    /// The function for these lists: one of a type, a list and a result.
    pub(super) fn kept_list_fn(
        &mut self,
        (object, out, entries): (TyId, TyId, bool),
        (module, span): (usize, Span),
        spread: bool,
    ) -> DefId {
        let asked = (object, out, entries, spread);
        let same = |l: &&KeptList| (l.object, l.out, l.entries, l.spread) == asked;
        if let Some(def) = self.kept_lists.lists.iter().find(same).map(|l| l.def) {
            self.list_stays(def, span);
            return def;
        }
        made_once(self, |cx| {
            let name = if spread { SPREAD_LIST } else { KEPT_LIST };
            let params = [(OBJECT, object, PassMode::Borrow)];
            let def = cx.late_fn(name, &params, out, (module, span));
            let list = KeptList {
                def,
                object,
                out,
                entries,
                span,
                filled: false,
                spread,
            };
            cx.write_kept_list(&list, |g| {
                if spread {
                    return g.mk(H::ArrayLit(vec![]), out, span);
                }
                let msg = "ICE: an object has keys that its type was not found to keep";
                let msg = g.str_lit(msg, span);
                let never = g.cx.ty.never;
                g.intrinsic(Intrinsic::Panic, vec![msg], never, span)
            });
            cx.kept_lists.lists.push(list);
            def
        })
    }

    /// Writes the body of `list`'s function: what `value` makes, with its parameter in scope.
    fn write_kept_list(&mut self, list: &KeptList, value: impl FnOnce(&mut FnCx) -> hir::Expr) {
        self.write_late_fn(list.def, value);
    }

    /// A function of the check's own, `name(params): ret`, whose body [`Self::write_late_fn`] writes.
    pub(super) fn late_fn(
        &mut self,
        name: &str,
        params: &[(&str, TyId, PassMode)],
        ret: TyId,
        (module, span): (usize, Span),
    ) -> DefId {
        let name = name.to_string();
        let mut info = crate::collect::fn_placeholder(name, span, span, module, FnKind::Free, None);
        info.params = (params.iter())
            .map(|&(name, ty, mode)| ParamSig {
                name: name.to_string(),
                span,
                ty,
                mode,
                default: None,
            })
            .collect();
        info.ret = ret;
        info.fixed_modes = true;
        info.state = BodyState::Done;
        info.local_kinds = vec![LocalKind::Param; params.len()];
        self.alloc_def(span, DefInfo::Fn(Box::new(info)))
    }

    /// Writes the body of the function `def` ([`Self::late_fn`]): what `value` makes, with its
    /// parameters in scope.
    pub(super) fn write_late_fn(&mut self, def: DefId, value: impl FnOnce(&mut FnCx) -> hir::Expr) {
        let info = self.fn_info(def);
        let (name, span, module, ret) = (info.name.clone(), info.span, info.module, info.ret);
        let sigs: Vec<(String, TyId, PassMode)> = (info.params.iter())
            .map(|p| (p.name.clone(), p.ty, p.mode))
            .collect();
        let env = TyEnv::new(module, &[]);
        let mut g = FnCx::new(self, module, env, Frame::new(FnKind::Free, Some(ret)));
        g.fn_name = name.clone();
        g.body_def = Some(def);
        g.cx.checking.push(def);
        let mut params = vec![];
        for (name, ty, mode) in sigs {
            let local = g.new_local(&name, ty, false, span, LocalKind::Param);
            if let Some(scope) = g.f.scopes.last_mut() {
                scope.names.insert(name, local);
            }
            params.push(hir::Param { local, ty, mode });
        }
        let value = value(&mut g);
        g.cx.checking.pop();
        let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Free, None));
        drop(g);
        let mut body = getter_def(name, 0, params[0].ty, ret, value, span);
        body.self_ty = None;
        body.params = params;
        for s in &mut body.body.block.stmts {
            if let hir::StmtKind::Return(Some(v)) = &mut s.kind {
                if v.ty == self.ty.unit {
                    s.kind = hir::StmtKind::Expr(v.clone());
                }
            }
        }
        body.body.locals = frame.locals;
        if let DefInfo::Fn(i) = &mut self.info[def.0 as usize] {
            i.local_kinds = frame.kinds;
            i.throw_srcs = frame.uncaught;
        }
        self.defs[def.0 as usize] = Some(Def::Fn(body));
    }
}

/// Writes the functions for the types whose objects may keep keys these lack, as far as live code
/// tells now (module docs).
pub(crate) fn fill(cx: &mut Ctx) {
    let found = to_fill(cx);
    if !found.is_empty() {
        for hook in [hook_index::any_values, hook_index::any_entries] {
            cx.demand_std(&HOOKS[hook].module());
        }
    }
    let written = !found.is_empty();
    for i in found {
        let list = cx.kept_lists.lists[i].clone();
        cx.write_kept_list(&list, |g| g.listed_as_any(&list));
        cx.kept_lists.lists[i].filled = true;
        crate::body::lazy_std::walk_again(cx, list.def);
        if list.spread {
            super::jsx::open_spread::fill(cx);
        }
    }
    let changed = kept_pairs::loosen(cx);
    if !written && changed.is_empty() {
        return;
    }
    for d in changed {
        crate::body::lazy_std::walk_again(cx, d);
    }
    crate::body::lazy_std::forget_walk(cx);
    crate::body::lazy_std::reach(cx);
}

/// Would [`fill`] write other functions of the bodies as they are now?
pub(crate) fn differ(cx: &mut Ctx) -> bool {
    !to_fill(cx).is_empty() || kept_pairs::differ(cx)
}

/// The types of the lists of entries written by [`fill`].
fn found_entries<'a>(cx: &'a Ctx) -> impl Iterator<Item = TyId> + 'a {
    (cx.kept_lists
        .lists
        .iter()
        .filter(|l| l.filled && l.entries && !l.spread))
    .map(|l| l.out)
}

/// The functions of [`Ctx::kept_lists`] to write.
fn to_fill(cx: &mut Ctx) -> Vec<usize> {
    if cx.kept_lists.lists.iter().all(|l| l.filled) {
        return vec![];
    }
    let proxies = cx.prelude_adt("Proxy").is_some();
    // With proxies every list but a spread's is written, whoever keeps keys.
    let keepers = match proxies {
        true => Default::default(),
        false => {
            crate::view_refusal::early::told_all_fields(cx);
            crate::body::lazy_std::live_keepers(cx)
        }
    };
    let own = match cx.kept_lists.lists.iter().any(|l| l.spread && !l.filled) {
        true => crate::body::lazy_std::own_keepers(cx),
        false => Default::default(),
    };
    // A spread's where an object may stand for another: a proxy, or a view, which any cast makes in a
    // program that makes proxies.
    let stands = cx.sees_through_objects();
    let keeps = |d: DefId, spread: bool| {
        let keepers = if spread { &own } else { &keepers };
        (if spread { stands } else { proxies })
            || keepers.contains(&d)
            || crate::extra_keys::twin_of(cx, d).is_some_and(|t| keepers.contains(&t))
    };
    (cx.kept_lists.lists.iter().enumerate())
        .filter(|(_, l)| !l.filled)
        .filter(|(_, l)| matches!(cx.ty.kind(l.object), TyKind::Adt(d, _) if keeps(*d, l.spread)))
        .map(|(i, _)| i)
        .collect()
}

// The encoding of a finished unit (`units::codec`). Those of a package in std's unit are all written:
// the unit has `Proxy`, with which `to_fill` finds each, and none is for a spread
// (`units::fit`). A program's own lists of the same type take them.
crate::units::codec::structs! {
    KeptLists { lists, open }
    KeptList { def, object, out, entries, span, filled, spread }
}
