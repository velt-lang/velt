//! The dispatch over the program's classes by the class of the value in an `any`, written once: in the
//! body of a std hook (std/lang/hooks/class_object.velt), which every place that asks calls.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::expr::setters::synth;
use crate::body::places::{is_place, set_place_mode};
use crate::body::FnCx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, UseMode};
use crate::hook_calls::{self as hooks, ty, Call, HookTy};
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// What the value of the `any` (or `object`) `s` is, by its class: `match (s) {
    /// InstanceOf(C) => class(C, s), ..., _ => <fallback>(s) }` over every class of the program
    /// (the standard library's too), deepest first, of type `ret`; `fallback` is the call of a
    /// hook given the value (`<fallback>(s)`), for values that are no class instances. A proxy is
    /// what its target is, through proxies of proxies, and none of its traps is asked.
    pub(in crate::body::expr) fn dynamic_class_match<R>(
        &mut self,
        s: hir::Expr,
        ret: TyId,
        fallback: impl FnOnce(ast::Expr) -> Call<R, ast::Expr>,
        class: impl FnMut(&mut Self, DefId, ast::Expr) -> hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let s = self.unproxied(s, span);
        let proxy = self.cx.prelude_adt("Proxy");
        let only = |_: &mut Self, c| Some(c) != proxy;
        self.dynamic_class_match_where(s, ret, fallback, only, class, span)
    }

    /// The dynamic `s`, or what it is a proxy of, through proxies of proxies; no trap is asked.
    pub(in crate::body::expr) fn unproxied(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        if !self.uses_proxy() {
            return s;
        }
        let (any, s) = (self.any_ty().unwrap_or(s.ty), self.share_if_place(s));
        let s = self.dynamic_operand(s, any);
        hooks::proxy_target_of(ty::Any::of(s)).emit(self, any, span)
    }

    /// Is this the body of std's hook `name`, which holds a [`Self::dynamic_class_match`] for all
    /// of the program's code ([`Self::in_one_body`])?
    pub(in crate::body::expr) fn in_hook(&self, name: &str) -> bool {
        self.cx.scopes[self.module].is_std && self.fn_name.ends_with(name)
    }

    /// The call of the hook (`hook` of its argument) whose body holds the dispatch over the
    /// program's classes, given the dynamic `s`. Every place that asks calls it: the dispatch grows
    /// with the program's classes, and written at each place it made a method of fifteen lines the
    /// largest function of a large program.
    pub(in crate::body::expr) fn in_one_body<R>(
        &mut self,
        s: hir::Expr,
        ret: TyId,
        span: Span,
        hook: impl FnOnce(hir::Expr) -> Call<R, hir::Expr>,
    ) -> hir::Expr {
        let any = self.any_ty().unwrap_or(s.ty);
        self.note_dyn_members();
        // A variable's `any` is lent, as the argument of any other call: a share of it is a call of
        // its class's copy and one of its drop, more than what the hook itself does.
        let s = if s.ty == any && is_place(&s) {
            let mut lent = s;
            set_place_mode(&mut lent, UseMode::Borrow);
            lent
        } else {
            let s = self.share_if_place(s);
            self.coerce(s, any)
        };
        hook(s).emit(self, ret, span)
    }

    /// [`Self::dynamic_class_match`] over the classes `only` keeps; the others go to `fallback`
    /// (the hook call given the value).
    pub(in crate::body::expr) fn dynamic_class_match_where<R>(
        &mut self,
        s: hir::Expr,
        ret: TyId,
        fallback: impl FnOnce(ast::Expr) -> Call<R, ast::Expr>,
        only: impl Fn(&mut Self, DefId) -> bool,
        mut class: impl FnMut(&mut Self, DefId, ast::Expr) -> hir::Expr,
        span: Span,
    ) -> hir::Expr {
        self.dynamic_held(s, ret, span, |lw, inner, read| {
            let sty = inner.ty;
            let mut arms = vec![];
            for c in lw.dynamic_classes(only) {
                arms.push(hir::Arm {
                    pat: lw.pat(hir::PatKind::InstanceOf(c), sty, span),
                    guard: None,
                    body: class(lw, c, read.clone()),
                });
            }
            arms.push(hir::Arm {
                pat: lw.pat(hir::PatKind::Wildcard, sty, span),
                guard: None,
                body: fallback(read).check(lw, span),
            });
            let scrutinee = Box::new(inner);
            lw.mk(H::Match { scrutinee, arms }, ret, span)
        })
    }

    /// `match (s) { held => <body> }` of type `ret` for a dispatch over the program's classes:
    /// `body` is given the value held, lent, and a name for it.
    pub(in crate::body::expr) fn dynamic_held(
        &mut self,
        s: hir::Expr,
        ret: TyId,
        span: Span,
        body: impl FnOnce(&mut Self, hir::Expr, ast::Expr) -> hir::Expr,
    ) -> hir::Expr {
        // A library body with a dispatch over the program's classes is the program's glue.
        if self.cx.scopes[self.module].is_library {
            if let Some(d) = self.body_def {
                self.cx.note_dispatch(d);
            }
        }
        let sty = s.ty;
        let (l, mode) = self.option_binding(&s, sty, "<dyn>", false);
        let name = format!("<dyn@{}>", span.lo);
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.names.insert(name.clone(), l);
        }
        let read = synth(ast::ExprKind::Ident(ast::Ident { name, span }), span);
        // The value's members are read through its descriptor.
        self.note_dyn_members();
        let inner = self.mk(H::Local(l, hir::UseMode::Borrow), sty, span);
        let body = body(self, inner, read);
        let pat = self.pat(hir::PatKind::Binding(l, mode), sty, span);
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms: vec![hir::Arm {
                pat,
                guard: None,
                body,
            }],
        };
        self.mk(kind, ret, span)
    }

    /// The classes of the program (the standard library's too) that a dynamic value may be an
    /// instance of and `only` keeps, a class before its bases.
    pub(in crate::body::expr) fn dynamic_classes(
        &mut self,
        only: impl Fn(&mut Self, DefId) -> bool,
    ) -> Vec<DefId> {
        // A record view's source (`velt_vir` `record_view.rs`) is held only by the view's
        // record, and the state of `console.log`'s line breaking only by its own functions,
        // never in a dynamic value: listed, they would make the dispatch depend on whether
        // their hook modules are loaded. Nor is an opaque C type (`declare c type`), which has
        // no values, only pointers to them: std's writer declares `timespec` in a module a
        // program reads on demand (std/lang/hooks/out_linux.velt).
        let held_by_std: Vec<DefId> = NEVER_DYNAMIC
            .iter()
            .filter_map(|name| match self.cx.std_def(name) {
                Some(crate::ctx::Item::Def(d)) => Some(d),
                _ => None,
            })
            .collect();
        let adts = self.cx.classes_asked(Question::Classes).clone();
        let mut classes: Vec<(usize, DefId)> = (adts.into_iter())
            .filter(|&d| {
                // By units, std's classes of modules the program doesn't load have no values.
                crate::body::lazy_std::exists(self.cx, d)
                    && !held_by_std.contains(&d)
                    && self.cx.adt(d).is_some_and(|a| {
                        // A `declare c type` is never an object (#4125).
                        a.kind == AdtKind::Class && !a.c_type
                    })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|&d| only(self, d))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|d| (self.class_depth(d), d))
            .collect();
        // `instanceof` asks a proxy's target, so a proxy fits its target's class too: its own arm,
        // where there is one, asks its traps and comes first. No other value fits two classes of
        // one depth, whose order is that of their numbers: by units std's come before the program's.
        let proxy = self.cx.prelude_adt("Proxy");
        classes.sort_by_key(|&(depth, d)| (Some(d) != proxy, std::cmp::Reverse(depth), d.0));
        classes.into_iter().map(|(_, d)| d).collect()
    }
}

/// The classes of std modules loaded on demand whose objects never reach an `any`, by their
/// qualified names: a record view's source (std/lang/hooks/any_record.velt), the layout of a
/// value being printed (std/lang/hooks/inspect_layout_container.velt), a tuple view's state
/// (std/lang/hooks/tuple_view.velt; a view converts to `any` as the value it views), the
/// properties added to an object (std/lang/hooks/added_props.velt) and a function property's
/// descriptor (std/lang/hooks/fn_props_define.velt; only std passes one through `any`), and the
/// keys an object has that its type lacks (std/lang/hooks/extra_keys.velt, #5360). A
/// dispatch over the classes a dynamic value may hold leaves them out, so it is the same whether
/// their modules were loaded when it was written or not.
const NEVER_DYNAMIC: [&str; 10] = [
    // A view converts to `any` as its original array. The marker of a class object's rest
    // parameter is never made. Use the definitions, since a program can use either short name.
    velt_common::std_hook!(array_view),
    velt_common::std_hook!(class_marker),
    velt_common::std_hook!(record_view_source),
    velt_common::std_hooks::INSPECT_LAYOUT_STATE,
    velt_common::std_hook!(tuple_view),
    velt_common::std_hooks::ADDED_PROPS_ENTRY,
    velt_common::std_hooks::FN_PROP_DEFINE,
    velt_common::std_hook!(extra_keys),
    velt_common::std_hooks::ANY_WALK,
    velt_common::std_hooks::ISOLATE_MAKING,
];
