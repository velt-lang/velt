//! What the code of the program and its libraries names, for [`super::holds`]: the types of generic
//! classes, of what is thrown, and of what is converted to dynamic values and back.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::body::expr::any_text::TEXT_FNS;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::throws::common::{thrown_error, unwrapped};

use super::converts::{
    any_call_args, called_with, dynamic_from_packages, in_library_module, Converts,
};
use super::gives::{code, parts};
use super::types;

/// What the program converts to dynamic values and back.
pub(super) struct Dynamic {
    /// The types of what the program's dynamic values may hold ([`Named::dynamic`]).
    pub converted: Vec<TyId>,
    /// The types it converts one to ([`Named::extracted`]).
    pub extracted: Vec<TyId>,
    /// `super::passed::taken_out`, found once per check.
    pub taken: std::cell::OnceCell<Vec<TyId>>,
}

impl Dynamic {
    pub(super) fn new(converted: Vec<TyId>, extracted: Vec<TyId>) -> Dynamic {
        Dynamic {
            converted,
            extracted,
            taken: std::cell::OnceCell::new(),
        }
    }
}

/// Types, each once: every expression of the program says one.
#[derive(Default)]
struct TySet {
    has: Vec<bool>,
    list: Vec<TyId>,
}

impl TySet {
    fn insert(&mut self, t: TyId) -> bool {
        let at = t.0 as usize;
        if at >= self.has.len() {
            self.has.resize((at + 1).next_power_of_two(), false);
        }
        let new = !std::mem::replace(&mut self.has[at], true);
        if new {
            self.list.push(t);
        }
        new
    }
}

pub(super) fn dynamic(cx: &Ctx) -> Dynamic {
    let n = named(cx);
    Dynamic::new(n.dynamic, n.extracted)
}

/// What the code of the program and its libraries names.
pub(super) struct Named {
    /// The types of each generic class. One over a type parameter is left out in std's code.
    pub(super) instances: FxHashMap<DefId, Vec<TyId>>,
    /// The types of what the program and its packages throw.
    pub(super) thrown: Vec<TyId>,
    /// The type arguments of the program's and packages' functions and classes.
    pub(super) args: Vec<TyId>,
    /// The types of what the program converts to a dynamic value: where it is written, by an
    /// intrinsic (a generic function's value, a spread argument), and in a generic function of
    /// std's (`Object.assign(o, { cb })`), whose type parameters its caller says.
    pub(super) converted: Vec<TyId>,
    /// Those of them the program's own code converts, and its packages' when it gets dynamic
    /// values from one.
    pub(super) dynamic: Vec<TyId>,
    /// The types a dynamic value is converted to: where it is written, in a generic function of
    /// std's, and, when the program calls through dynamic values, the parameters of what it
    /// converted to one.
    pub(super) extracted: Vec<TyId>,
}

/// What a body names, as it is written.
#[derive(Default)]
pub(super) struct Types {
    all: TySet,
    pub(super) thrown: Vec<TyId>,
    pub(super) converted: Converts,
    pub(super) calls: Vec<(DefId, Vec<TyId>)>,
    pub(super) extracted: Vec<TyId>,
    pub(super) any_args: Vec<TyId>,
    /// std's code, of which neither what it throws nor what it gives dynamic calls is asked.
    pub(super) std: bool,
    /// `thrownError`.
    wrap: Option<DefId>,
}
impl Visit for Types {
    fn expr(&mut self, e: &Expr) {
        self.all.insert(e.ty);
        match &e.kind {
            E::Downcast(_)
            | E::Call {
                callee: Callee::Intrinsic(I::AnyTo | I::AnyToExact),
                ..
            } => self.extracted.push(e.ty),
            _ if self.std => {}
            _ => any_call_args(e, &mut |t| self.any_args.push(t)),
        }
        match &e.kind {
            E::Throw(_) if self.std => {}
            E::Throw(x) => parts(x, &mut |x| self.thrown.push(unwrapped(x, self.wrap).ty)),
            E::Call {
                callee: Callee::Def(d, args),
                ..
            } if !args.is_empty() => self.calls.push((*d, args.clone())),
            _ => self.converted.expr(e),
        }
    }
}

impl Types {
    pub(super) fn new(cx: &Ctx, texts: &[DefId]) -> Types {
        Types {
            converted: Converts::new(texts),
            wrap: thrown_error(cx),
            ..Types::default()
        }
    }

    /// The types of its expressions, each once.
    pub(super) fn all(&self) -> &[TyId] {
        &self.all.list
    }
}

/// std's functions that write the text of an `any`.
pub(super) fn texts(cx: &Ctx) -> Vec<DefId> {
    (TEXT_FNS.iter()).filter_map(|f| cx.prelude_fn(f)).collect()
}

pub(super) fn named(cx: &Ctx) -> Named {
    let texts = texts(cx);
    let new = || Types::new(cx, &texts);
    let (mut own, mut std) = (new(), new());
    std.std = true;
    // std's functions that convert a value of a type parameter of theirs, and the calls that
    // give one's type parameter to another.
    let mut opens: FxHashSet<DefId> = FxHashSet::default();
    // Those that convert a dynamic value to one.
    let mut closes: FxHashSet<DefId> = FxHashSet::default();
    let mut passes: Vec<(DefId, DefId)> = vec![];
    let mut app_calls: Vec<(DefId, Vec<TyId>)> = vec![];
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        let module = (cx.try_fn(d).map(|f| f.module)).or_else(|| cx.global(d).map(|g| g.module));
        let is_std = module.is_some_and(|m| cx.scopes[m].is_std);
        let types = if is_std { &mut std } else { &mut own };
        // What this body adds: std's lists are emptied after each.
        let from = (
            types.extracted.len(),
            types.calls.len(),
            types.converted.types.len(),
        );
        match &cx.defs[i] {
            Some(Def::Fn(f)) => walk::block(&f.body.block, types),
            Some(Def::Global(g)) => walk::expr(&g.init, types),
            _ => {}
        }
        // A generic function's callers say what its type parameters are.
        let open = |t: &TyId| types::mentions_param(cx, *t);
        if types.extracted[from.0..].iter().any(open) {
            closes.insert(d);
        }
        if types.converted.types[from.2..].iter().any(open) {
            opens.insert(d);
        }
        let ours = module.is_some_and(|m| !in_library_module(cx, m));
        for (to, args) in &types.calls[from.1..] {
            if ours {
                app_calls.push((*to, args.clone()));
            }
            if args.iter().any(open) {
                passes.push((d, *to));
            }
        }
        if is_std {
            types.converted.types.clear();
            types.extracted.clear();
            types.calls.clear();
        }
    }
    let mut grew = true;
    while grew {
        grew = false;
        for (d, to) in &passes {
            grew |= opens.contains(to) && opens.insert(*d);
            grew |= closes.contains(to) && closes.insert(*d);
        }
    }
    let of = |takes: &dyn Fn(usize) -> bool| {
        let mut found = Converts::new(&texts);
        code(cx, takes, &mut found);
        found.types
    };
    // The app's own, then its packages'.
    let mut dynamic = of(&|m| !in_library_module(cx, m));
    let mut converted = of(&|m| in_library_module(cx, m) && !cx.scopes[m].is_std);
    converted.extend(&dynamic);
    match dynamic_from_packages(cx) {
        true => dynamic.clone_from(&converted),
        false => {
            for (_, args) in app_calls.iter().filter(|(d, _)| opens.contains(d)) {
                dynamic.extend(args);
            }
        }
    }
    for (_, args) in own.calls.iter().filter(|(d, _)| opens.contains(d)) {
        converted.extend(args);
    }
    if dynamic.len() >= converted.len() {
        dynamic.extend(&converted);
    }
    converted.sort_unstable_by_key(|t| t.0);
    converted.dedup();
    converted.retain(|&t| cx.dynamic(t).is_none());
    let mut extracted = own.extracted;
    for (_, args) in own.calls.iter().filter(|(d, _)| closes.contains(d)) {
        extracted.extend(args);
    }
    // Only a dynamic value given to such a call is converted to the type of the parameter.
    let any = |t: TyId| {
        cx.dynamic(t).is_some()
            || (crate::types::contents(cx.ty.kind(t)).iter()).any(|&x| cx.dynamic(x).is_some())
    };
    if own.any_args.iter().any(|&t| any(t)) {
        for &t in &converted {
            extracted.extend(called_with(cx, t));
        }
    }
    let known = |t: &TyId| cx.dynamic(*t).is_none();
    let mut thrown = own.thrown;
    if !thrown.iter().all(known) {
        thrown.retain(known);
        thrown.extend(&converted);
    }
    let mut args: Vec<TyId> = (own.calls.into_iter())
        .filter(|(d, _)| cx.try_fn(*d).is_some_and(|f| !cx.scopes[f.module].is_std))
        .flat_map(|(_, args)| args)
        .collect();
    let mut instances: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    let mut seen = TySet::default();
    for (types, std) in [(own.all, false), (std.all, true)] {
        let mut work: Vec<TyId> = types.list;
        while let Some(t) = work.pop() {
            if std && types::mentions_param(cx, t) || !seen.insert(t) {
                continue;
            }
            let k = cx.ty.kind(t);
            if let TyKind::Adt(d, of) = k {
                if !of.is_empty() {
                    instances.entry(*d).or_default().push(t);
                    if cx.adt(*d).is_some_and(|a| !cx.scopes[a.module].is_std) {
                        args.extend(of);
                    }
                }
            }
            work.extend(crate::types::contents(k));
        }
    }
    // A method of a generic class: what the class is named with.
    let methods = (closes.iter().map(|d| (d, true))).chain(opens.iter().map(|d| (d, false)));
    for (&d, closes) in methods {
        let of = match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if !cx.modules[cx.fn_info(d).module].is_std => f.self_ty,
            _ => None,
        };
        if let Some(TyKind::Adt(c, _)) = of.map(|t| cx.ty.kind(t)) {
            for &t in instances.get(c).into_iter().flatten() {
                let of = crate::types::contents(cx.ty.kind(t));
                match closes {
                    true => extracted.extend(of),
                    false => dynamic.extend(of),
                }
            }
        }
    }
    dynamic.sort_unstable_by_key(|t| t.0);
    dynamic.dedup();
    dynamic.retain(|&t| cx.dynamic(t).is_none() && !types::mentions_param(cx, t));
    extracted.sort_unstable_by_key(|t| t.0);
    extracted.dedup();
    extracted.retain(|&t| cx.dynamic(t).is_none() && !types::mentions_param(cx, t));
    // One that is a type parameter itself stands for another of these.
    args.retain(|&t| !matches!(cx.ty.kind(t), TyKind::Param(_)));
    args.sort_unstable_by_key(|t| t.0);
    args.dedup();
    Named {
        instances,
        thrown,
        args,
        converted,
        dynamic,
        extracted,
    }
}
