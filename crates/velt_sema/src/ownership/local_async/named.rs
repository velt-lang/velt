//! What the code of the program and its libraries names, for [`super::holds`]: the types of generic
//! classes, of what is thrown, and of what is converted to dynamic values and back.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::body::expr::any_text::TEXT_FNS;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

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

pub(super) fn named(cx: &Ctx) -> Named {
    #[derive(Default)]
    struct Types {
        all: FxHashSet<TyId>,
        thrown: Vec<TyId>,
        converted: Converts,
        calls: Vec<(DefId, Vec<TyId>)>,
        extracted: Vec<TyId>,
        any_args: Vec<TyId>,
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
                _ => any_call_args(e, &mut |t| self.any_args.push(t)),
            }
            match &e.kind {
                E::Throw(x) => parts(x, &mut |x| self.thrown.push(x.ty)),
                E::Call {
                    callee: Callee::Def(d, args),
                    ..
                } if !args.is_empty() => self.calls.push((*d, args.clone())),
                _ => self.converted.expr(e),
            }
        }
    }
    let texts: Vec<DefId> = (TEXT_FNS.iter()).filter_map(|f| cx.prelude_fn(f)).collect();
    let new = || Types {
        converted: Converts::new(&texts),
        ..Types::default()
    };
    let (mut own, mut std) = (new(), new());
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
        let types = match module.is_some_and(|m| cx.scopes[m].is_std) {
            true => &mut std,
            false => &mut own,
        };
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
        if own.extracted[from.0.min(own.extracted.len())..]
            .iter()
            .any(|&t| types::mentions_param(cx, t))
        {
            closes.insert(d);
        }
        let converted = &own.converted.types[from.2.min(own.converted.types.len())..];
        if converted.iter().any(|&t| types::mentions_param(cx, t)) {
            opens.insert(d);
        }
        let ours = module.is_some_and(|m| !in_library_module(cx, m));
        for (to, args) in &own.calls[from.1.min(own.calls.len())..] {
            if ours {
                app_calls.push((*to, args.clone()));
            }
            if args.iter().any(|&t| types::mentions_param(cx, t)) {
                passes.push((d, *to));
            }
        }
        // What this body of std's added.
        for t in std.converted.types.drain(..) {
            if types::mentions_param(cx, t) {
                opens.insert(d);
            }
        }
        for t in std.extracted.drain(..) {
            if types::mentions_param(cx, t) {
                closes.insert(d);
            }
        }
        for (to, args) in std.calls.drain(..) {
            if args.iter().any(|&t| types::mentions_param(cx, t)) {
                passes.push((d, to));
            }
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
    let mut found = Converts::new(&texts);
    code(cx, &|m| !cx.scopes[m].is_std, &mut found);
    let mut converted = found.types;
    let mut dynamic = match dynamic_from_packages(cx) {
        true => converted.clone(),
        false => {
            let mut found = Converts::new(&texts);
            code(cx, &|m| !in_library_module(cx, m), &mut found);
            for (_, args) in app_calls.iter().filter(|(d, _)| opens.contains(d)) {
                found.types.extend(args);
            }
            found.types
        }
    };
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
    let mut seen = FxHashSet::default();
    for (types, std) in [(own.all, false), (std.all, true)] {
        let mut work: Vec<TyId> = types.into_iter().collect();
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
