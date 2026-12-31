//! What code converts to dynamic values (`any`, `unknown`, `object`) that may be kept, and what
//! those are given when they are called (`super::holds`).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::StmtKind as S;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::ownership::local_closures::walk::Visit;
use crate::WorkerClass;

use super::gives::{code, parts};
use super::graph::inspects_only;

/// The types of the parameters of function type `t`, or of the methods of class `t`.
pub(super) fn called_with(cx: &Ctx, t: TyId) -> Vec<TyId> {
    let params = |d: DefId| match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => f.params.iter().map(|p| p.ty).collect(),
        _ => vec![],
    };
    match cx.ty.kind(t) {
        TyKind::FnPtr { params, .. } => params.clone(),
        TyKind::Closure(d) => params(*d),
        TyKind::Adt(d, _) => (cx.adt(*d).into_iter())
            .flat_map(|a| a.methods.values().flat_map(|m| params(m.def)))
            .collect(),
        _ => vec![],
    }
}

/// Does the program's code get a dynamic value from a package: what a call returns, a field holds,
/// or a function it gives one takes? Then it may hold what the package converted.
pub(super) fn dynamic_from_packages(cx: &Ctx) -> bool {
    gets_dynamic(cx, &mut |found| {
        code(cx, &|m| !in_library_module(cx, m), found)
    })
}

/// [`dynamic_from_packages`] of the code `walk` goes through.
pub(super) fn gets_dynamic(cx: &Ctx, walk: &mut dyn FnMut(&mut dyn Visit)) -> bool {
    struct From<'a, 'm>(&'a Ctx<'m>, bool);
    impl From<'_, '_> {
        fn dynamic(&self, t: TyId) -> bool {
            let held = crate::types::contents(self.0.ty.kind(t));
            self.0.dynamic(t).is_some() || held.iter().any(|&x| self.0.dynamic(x).is_some())
        }

        fn package(&self, module: Option<usize>) -> bool {
            module.is_some_and(|m| self.0.scopes[m].is_library && !self.0.scopes[m].is_std)
        }

        fn of_package(&self, t: Option<TyId>) -> bool {
            matches!(t.map(|t| self.0.ty.kind(t)), Some(TyKind::Adt(d, _) | TyKind::Dyn(d, _))
                if self.package(self.0.adt(*d).map(|a| a.module))
                    || self.package(self.0.iface(*d).map(|i| i.module)))
        }
    }
    impl Visit for From<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            let args = match &e.kind {
                E::Field { base, .. } => {
                    self.1 |= self.dynamic(e.ty) && self.of_package(Some(base.ty));
                    return;
                }
                E::Call { callee, args } => {
                    let package = match callee {
                        Callee::Def(d, _) => self.package(self.0.try_fn(*d).map(|f| f.module)),
                        Callee::Intrinsic(_) => false,
                        _ => self.of_package(args.first().map(|a| a.ty)),
                    };
                    if !package {
                        return;
                    }
                    self.1 |= self.dynamic(e.ty);
                    args
                }
                E::New { def, args, .. } if self.package(self.0.adt(*def).map(|a| a.module)) => {
                    args
                }
                _ => return,
            };
            for a in args {
                parts(a, &mut |x| {
                    if let E::Closure(k) | E::FnRef(k, _) = &x.kind {
                        if let Some(Def::Fn(f)) = &self.0.defs[k.0 as usize] {
                            let own = f.params.iter().skip(f.captures.len());
                            self.1 |= own.into_iter().any(|p| self.dynamic(p.ty));
                        }
                    }
                });
            }
        }
    }
    let mut from = From(cx, false);
    walk(&mut from);
    from.1
}

/// Is module `m` a library's, whose module state is not the app's to check?
pub(super) fn in_library_module(cx: &Ctx, m: usize) -> bool {
    cx.scopes[m].is_library && cx.modules[m].worker_class != WorkerClass::App
}

/// The types of the values a call `e` through a dynamic value is given, before a conversion.
pub(super) fn any_call_args(e: &Expr, f: &mut dyn FnMut(TyId)) {
    if let E::Call {
        callee: Callee::Intrinsic(i @ (I::AnyCall | I::AnyApply | I::AnyApplyThis)),
        args,
    } = &e.kind
    {
        // What comes before them: the callee, a method's name, the text of an error.
        let fixed = if matches!(i, I::AnyApply) { 2 } else { 3 };
        for a in args.iter().skip(fixed) {
            parts(a, &mut |x| f(x.ty));
        }
    }
}

/// The types of what a body converts to a dynamic value that may be kept.
#[derive(Default)]
pub(super) struct Converts {
    pub(super) types: Vec<TyId>,
    /// The conversions of a value that is only read, by address: the body stays as it is while
    /// it is walked.
    read: FxHashSet<usize>,
    /// std's functions that write the text of an `any`.
    texts: Vec<DefId>,
}

impl Converts {
    pub(super) fn new(texts: &[DefId]) -> Converts {
        Converts {
            texts: texts.to_vec(),
            ..Converts::default()
        }
    }

    /// Is `e` the text of a dynamic value (`String(x)`, a template literal's part)?
    fn writes_text(&self, e: &Expr) -> bool {
        matches!(&e.kind, E::Call { callee: Callee::Def(d, _), .. } if self.texts.contains(d))
    }

    /// The conversion `e`, if it is one, is of a value that is only read.
    fn only_read(&mut self, e: &Expr) {
        if let E::ToDyn { .. } = e.kind {
            self.read.insert(std::ptr::from_ref(e).addr());
        }
    }
}

impl Visit for Converts {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::ToDyn { expr, .. } if !self.read.remove(&std::ptr::from_ref(e).addr()) => {
                self.types.push(expr.ty)
            }
            E::Call {
                callee: Callee::Intrinsic(I::ToAny | I::SpreadParam | I::SpreadObject),
                args,
            } => self.types.extend(args.iter().map(|a| a.ty)),
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } if inspects_only(*i)
                || matches!(i, I::ToString | I::ConcatToString | I::Print | I::PrintErr) =>
            {
                args.iter().for_each(|a| self.only_read(a))
            }
            E::Call { args, .. } if self.writes_text(e) => {
                args.iter().for_each(|a| self.only_read(a))
            }
            // `{ const <text> = x as any; anyString(<text>, at) }`: nothing else reads it.
            E::Block(b) => {
                if let ([s], Some(v)) = (&b.stmts[..], &b.value) {
                    if let S::Let { init: Some(x), .. } = &s.kind {
                        if self.writes_text(v) {
                            self.only_read(x);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
