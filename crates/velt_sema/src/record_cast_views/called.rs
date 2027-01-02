//! What a function of the program's gives where it isn't called by its name: through a method's table, an
//! interface or a function value (#8452). All those calls give one of what all such functions return,
//! [`CALLED`]. So an object that one of them makes and only hands back is the caller's alone, as with a
//! call by name, and a cast of it that is only read stays a copy.
//!
//! What a function returns goes elsewhere where a call's result does (`kept.push(api.get())`), and
//! where something else than the program may run it: std that is given the function, or what holds it
//! as an `any`.

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::{Sites, Var};
use super::{looks, result};
use crate::any_iface_sites::std_def;
use crate::collect::base_class;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, TyId, TyKind,
};
use crate::units::{kind, NO_MODULE};

/// What a call gives whose function isn't known, as a variable.
const CALLED: Var = (DefId(u32::MAX - 1), LocalId(u32::MAX));

/// The methods of std's that parse JSON each time they are called.
const PARSING: [&str; 2] = ["Response.json", "Request.json"];

/// The functions that something else than the program's calls may run.
#[derive(Default)]
pub(super) struct Lent {
    /// Any that is held somewhere: std was given one from a variable, say.
    any: bool,
    /// The types of what the program holds as an `any`: whoever has one may call its methods.
    held: FxHashSet<TyId>,
    /// Which parameters of a function of std's are, or hold, a function that it may take a value from.
    takes: FxHashMap<DefId, Vec<bool>>,
}

/// Is `d` a definition of std's, an interface too?
fn is_std(cx: &Ctx, d: DefId) -> bool {
    // (Told by the unit's summary, where std is one: reading an interface would decode it.)
    let of_unit = match cx.units_stage == crate::units::Stage::App {
        true => cx.unit_sums.places.get(d.0 as usize),
        false => None,
    };
    match of_unit {
        Some((kind::IFACE, m)) if m != NO_MODULE => cx.is_std_module(m as usize),
        _ => match cx.iface(d) {
            Some(i) => cx.is_std_module(i.module),
            None => std_def(cx, d),
        },
    }
}

fn function<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a FnDef> {
    match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => Some(f),
        _ => None,
    }
}

/// May a function that returns `t` give a dynamic value? (One of a type parameter may.)
fn may_give(cx: &Ctx, t: TyId) -> bool {
    looks::gives_dynamic(cx, t) || matches!(cx.ty.kind(looks::given(cx, t)), TyKind::Param(_))
}

/// Is `t` a function's type that may give a dynamic value?
fn is_giver(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(cx.present(t)) {
        TyKind::FnPtr { ret, .. } => may_give(cx, *ret),
        TyKind::Closure(d) => function(cx, *d).is_none_or(|f| may_give(cx, f.ret)),
        _ => false,
    }
}

/// What a value of some types holds that may be run.
#[derive(Default)]
struct Parts {
    seen: FxHashSet<TyId>,
    /// A function that may give a dynamic value.
    giver: bool,
    classes: FxHashSet<DefId>,
    /// Something of any class: an interface's value, one of a type parameter.
    any_class: bool,
}

impl Parts {
    fn add(&mut self, cx: &Ctx, t: TyId) {
        if !self.seen.insert(t) {
            return;
        }
        if let Some(base) = cx.brand_base(t) {
            return self.add(cx, base);
        }
        self.giver |= is_giver(cx, t);
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::Dyn(d, _) => self.any_class |= cx.dynamic(t).is_none() && !is_std(cx, *d),
            TyKind::Param(_) | TyKind::Op(..) => self.any_class = true,
            TyKind::Adt(d, _) => {
                self.classes.insert(*d);
                if let Some(a) = cx.adt(*d) {
                    // (A type parameter's place holds one of the arguments, which are looked at below.)
                    let fields = a.fields.iter().map(|f| f.ty);
                    let fields: Vec<_> = fields
                        .filter(|f| !matches!(cx.ty.kind(cx.present(*f)), TyKind::Param(_)))
                        .collect();
                    fields.into_iter().for_each(|f| self.add(cx, f));
                }
                if let Some(e) = cx.enum_info(*d) {
                    let all = e.variants.iter().flat_map(|v| v.payload.iter().copied());
                    all.for_each(|p| self.add(cx, p));
                }
            }
            _ => {}
        }
        for part in crate::types::contents(kind) {
            self.add(cx, part);
        }
    }
}

impl Sites<'_, '_> {
    /// The variable for what the call `e` gives, where that is dynamic.
    pub(in super::super) fn called(&self, e: &Expr) -> Option<Var> {
        let E::Call { callee, args } = &e.kind else {
            return None;
        };
        if !looks::gives_dynamic(self.cx, e.ty) {
            return None;
        }
        match callee {
            Callee::Def(d, _) => (!std_def(self.cx, *d)).then(|| result(*d)),
            Callee::Indirect(_) => Some(CALLED),
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                // (A value of std's own interface may be one of std's.)
                let of = args.first().map(|a| self.cx.ty.kind(self.cx.present(a.ty)));
                let std = matches!(of, Some(TyKind::Dyn(d, _) | TyKind::Adt(d, _)) if std_def(self.cx, *d));
                (!std).then_some(CALLED)
            }
            Callee::Intrinsic(_) => None,
        }
    }

    /// Is `e` what was just parsed, which nobody else has?
    pub(in super::super) fn is_fresh(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Await(x) | E::ToDyn { expr: x, .. } => self.is_fresh(x),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } if std_def(self.cx, *d) => {
                let name = match self.cx.info.get(d.0 as usize) {
                    Some(DefInfo::Fn(f)) => f.name.rsplit("::").next().unwrap_or_default(),
                    _ => "",
                };
                PARSING.contains(&name) || self.is_parse(e)
            }
            _ => false,
        }
    }

    /// The value of `e` is let go of.
    pub(in super::super) fn drops(&mut self, e: &Expr) {
        let of = self.of(e).map(|o| o.at);
        self.flow.followed.extend(of);
    }

    /// Notes what `e` does with a call's result that nothing around it follows, and with functions.
    pub(in super::super) fn note_calls(&mut self, e: &Expr) {
        if matches!(e.kind, E::Call { .. }) {
            let of = self.of(e).filter(|o| o.var.1 == CALLED.1);
            if let Some(o) = of.filter(|o| self.flow.followed.insert(o.at)) {
                let to = match o.part {
                    true => &mut self.flow.parts,
                    false => &mut self.flow.goes,
                };
                to.insert(o.var);
            }
        }
        match &e.kind {
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) if std_def(self.cx, *d) => {
                    self.lends_to_std(*d, args);
                    // A function std made may give what std has; one the program gave it doesn't.
                    let made = match self.cx.info.get(d.0 as usize) {
                        Some(DefInfo::Fn(f)) => is_giver(self.cx, f.ret),
                        _ => false,
                    };
                    if made {
                        self.flow.came.insert(CALLED);
                    }
                }
                Callee::Intrinsic(i) => {
                    let own = |a: &&Expr| matches!(a.kind, E::Closure(_) | E::FnRef(..));
                    args.iter().filter(own).for_each(|a| self.lends(a));
                    if *i == Intrinsic::AnyTo && is_giver(self.cx, e.ty) {
                        self.flow.came.insert(CALLED);
                    }
                }
                // (In a generic function nothing tells what the call gives.)
                _ if !looks::gives_dynamic(self.cx, e.ty) && may_give(self.cx, e.ty) => {
                    self.flow.goes.insert(CALLED);
                }
                _ => {}
            },
            E::New { def, args, .. }
            | E::AdtLit {
                def, fields: args, ..
            } if std_def(self.cx, *def) => args.iter().for_each(|a| self.lends(a)),
            E::ToDyn { expr, .. } => {
                self.lends(expr);
                if self.cx.dynamic(e.ty).is_some() {
                    self.flow.lent.held.insert(expr.ty);
                }
            }
            E::FnRef(d, _) if std_def(self.cx, *d) => {
                let gives = |f: &FnDef| may_give(self.cx, f.ret);
                if function(self.cx, *d).is_none_or(gives) {
                    self.flow.came.insert(CALLED);
                }
            }
            _ => {}
        }
    }

    /// The function `d` of std's is given `args`: it runs no more than what it takes as a function.
    fn lends_to_std(&mut self, d: DefId, args: &[Expr]) {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return args.iter().for_each(|a| self.lends(a));
        };
        let cx = self.cx;
        let takes = self.flow.lent.takes.entry(d).or_insert_with(|| {
            let all = f.params.iter().map(|p| {
                let mut parts = Parts::default();
                parts.add(cx, p.ty);
                parts.giver
            });
            all.collect()
        });
        let given: Vec<&Expr> = (args.iter().rev().zip(takes.iter().rev()))
            .filter(|(_, takes)| **takes)
            .map(|(a, _)| a)
            .collect();
        given.into_iter().for_each(|a| self.lends(a));
    }

    /// Std is given `e`, and may run the functions in it.
    fn lends(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(d) | E::FnRef(d, _) => _ = self.flow.goes.insert(result(*d)),
            E::WrapSome(x) | E::Upcast(x) | E::ToDyn { expr: x, .. } => self.lends(x),
            E::AdtLit {
                fields: all,
                spread: None,
                ..
            }
            | E::ArrayLit(all)
            | E::Tuple(all)
            | E::Variant { args: all, .. } => all.iter().for_each(|x| self.lends(x)),
            _ => {
                let mut parts = Parts::default();
                parts.add(self.cx, e.ty);
                self.flow.lent.any |= parts.giver;
            }
        }
    }

    /// Joins what the functions `values` and the methods `methods` return with what the calls give that
    /// may be of any of them (module docs).
    pub(in super::super) fn calls_by_value(
        &mut self,
        values: &FxHashSet<DefId>,
        methods: &[DefId],
    ) {
        let cx = self.cx;
        let lent = std::mem::take(&mut self.flow.lent);
        let mut held = Parts::default();
        lent.held.iter().for_each(|t| held.add(cx, *t));
        if lent.any || held.giver {
            self.flow.goes.insert(CALLED);
        }
        let gives = |d: &DefId| function(cx, *d).is_some_and(|f| may_give(cx, f.ret));
        let gives_known = |d: &DefId| match cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) => may_give(cx, f.ret),
            _ => true,
        };
        let all: Vec<DefId> = (values.iter().chain(methods).copied())
            .filter(gives)
            .collect();
        for &d in &all {
            let (v, dynamic) = (
                result(d),
                function(cx, d).is_some_and(|f| looks::gives_dynamic(cx, f.ret)),
            );
            // One that only throws gives nothing.
            if dynamic && !self.flow.from.contains_key(&v) && !self.flow.came.contains(&v) {
                self.flow.made.insert(v);
            }
            self.flow.step(v, CALLED, None, false);
        }
        // Std calls what implements an interface of its, and the methods of a class that extends its own.
        for i in &cx.impls {
            let (iface, own) = (is_std(cx, i.iface), i.methods.iter().filter(|d| gives(d)));
            if iface {
                self.flow.goes.extend(own.map(|d| result(*d)));
            } else if i.methods.iter().any(|d| std_def(cx, *d) && gives_known(d)) {
                self.flow.came.insert(CALLED);
            }
        }
        for &d in methods.iter().filter(|d| gives(d)) {
            let own = function(cx, d).and_then(|f| f.self_ty);
            let mut class = match own.map(|t| cx.ty.kind(t)) {
                Some(TyKind::Adt(c, _)) => Some(*c),
                _ => None,
            };
            let mut open = held.any_class;
            while let Some(c) = class {
                open |= held.classes.contains(&c) || std_def(cx, c);
                class = base_class(cx, c);
            }
            if open {
                self.flow.goes.insert(result(d));
            }
        }
    }
}
