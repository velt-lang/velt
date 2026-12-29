//! The methods of an object type's implementation of an interface (`crate::object_ifaces`)
//! filled by a `Function` field: a function expression using `this` (`function (this: any, …)
//! { … }`, `body/expr/this_fn_expr.rs`), called with the object as `this`, as Node calls
//! `o.m(…)`. The method is `callOn(<the field>, <the object>, [<the arguments>])`
//! (std/lang/this_fn/index.velt), its arguments and its result passed through `any`: so each parameter is
//! of a type that goes into an `any` as it is (a number, a string, a boolean, an object, an
//! array, a function, an interface value or a dynamic value; no union, optional or literal type)
//! and the result is `void`, a dynamic value or a number, string or boolean.
//!
//! Through `any`, an object's field of another type than the interface's (`props:
//! Record<string, any>` for `props: PropsAccessor<{}>`, `renderFn: any` for
//! `renderFn: ViewFn | null`) is read and written through `any` the same way: the getter
//! converts the field's value to the interface field's type, checked at each read, and the
//! setter the value written to the field's. So is a method called whose function takes or gives
//! other types than the interface's (`match(arms: any): any` for `match<R>(arms: Arms<T, R>): R`):
//! each argument is passed as the function's parameter type and the result is checked as the
//! method's. A generic method is only filled this way, with its type parameters as they are: a
//! value of type `R` goes into an `any` as the value it is, and one that comes out is checked.

use crate::any::Dynamic;
use crate::collect::getters::{value_getter, value_setter};
use crate::ctx::Ctx;
use crate::defs::{IfaceMethod, ThrowSrc};
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, Intrinsic, LocalId, StmtKind, TyId, TyKind, UseMode,
};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::object_ifaces::literal_values::{lits_match, Lits};

impl Ctx<'_> {
    /// Can a `Function` field fill method `m` (whose interface arguments and implementor are
    /// `full`) through `callOn` (module docs)?
    pub(crate) fn call_on_fills(&mut self, m: &IfaceMethod, full: &[TyId]) -> bool {
        if !self.loads_fn(velt_common::std_hook!(call_on)) || self.any.is_none() {
            return false;
        }
        for p in &m.params {
            let t = self.subst(p.ty, full);
            if !self.boxes_as_is(t) {
                return false;
            }
        }
        let ret = self.subst(m.ret, full);
        ret == self.ty.unit
            || self.dynamic(ret).is_some()
            || matches!(
                self.ty.kind(ret),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
            )
    }

    /// Does a field of type `from` convert to and from an interface field of type `to` through
    /// `any` (module docs)? Each is a type that goes into an `any` as it is, or an option of one
    /// (`undefined` alone too, an option of `never`: `reason: undefined` for `reason: unknown`).
    pub(crate) fn converts_via_any(&self, from: TyId, to: TyId) -> bool {
        let plain = |t: TyId| {
            self.dynamic(t).is_some()
                || self.boxes_as_is(t)
                || self.literal_only(t)
                || matches!(self.ty.kind(t), TyKind::Never | TyKind::Param(_))
        };
        let core = |t: TyId| match self.ty.kind(t) {
            TyKind::Option(p, _) => *p,
            _ => t,
        };
        self.any.is_some() && plain(core(from)) && plain(core(to))
    }

    /// The interface arguments and implementor `full` with the own type parameters of method `m`
    /// (`Param(0)` on, in a method of an object type, which has none).
    pub(crate) fn method_args(&mut self, full: &[TyId], m: &IfaceMethod) -> Vec<TyId> {
        let own = m.generics.names.len() as u32;
        let own: Vec<TyId> = (0..own).map(|i| self.ty.param(i)).collect();
        full.iter().copied().chain(own).collect()
    }

    /// The number of arguments a field of type `f` takes when it fills method `m` (whose
    /// interface arguments, implementor and own type parameters are `full`) through `any`
    /// (module docs).
    pub(crate) fn fn_fills_via_any(
        &mut self,
        f: TyId,
        m: &IfaceMethod,
        full: &[TyId],
    ) -> Option<usize> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.ty.kind(f).clone()
        else {
            return None;
        };
        let throws_fit = throws == self.ty.never
            || m.throws.is_none()
            || self.ty.table.one_error.is_some()
            || self.ty.promise_payload(m.ret).is_some();
        if rest || m.rest || !throws_fit || params.len() > m.params.len() {
            return None;
        }
        for (p, want) in params.iter().zip(&m.params) {
            let want = self.subst(want.ty, full);
            if *p != want && !self.converts_via_any(want, *p) {
                return None;
            }
        }
        let want = self.slot_ret(m, full);
        let fits = want == self.ty.unit
            || want == ret
            || self.converts_via_any(ret, want)
            || self.promise_via_any(ret, want);
        fits.then_some(params.len())
    }

    /// Make the call in synthesized method `def`, whose arguments from `first` on are its
    /// parameters, pass the first `takes` of them, each converted through `any` to the callee's
    /// parameter type in `tys`, and convert the result `gives` to `ret` (module docs).
    pub(crate) fn args_via_any(
        &mut self,
        def: DefId,
        (first, takes): (usize, usize),
        tys: &[TyId],
        (gives, ret): (TyId, TyId),
    ) {
        let given: Vec<TyId> = self.fn_info(def).params.iter().map(|p| p.ty).collect();
        let vias: Vec<Option<(bool, ViaAny)>> = (tys.iter().zip(&given))
            .map(|(&to, &from)| {
                (to != from).then(|| (self.is_copy(from), self.call_via_any_parts(from, to)))
            })
            .collect();
        let Some(Def::Fn(f)) = &mut self.defs[def.0 as usize] else {
            panic!("ICE: a synthesized method without a body");
        };
        for s in &mut f.body.block.stmts {
            let (StmtKind::Expr(call) | StmtKind::Return(Some(call))) = &mut s.kind else {
                continue;
            };
            let span = call.span;
            call.ty = gives;
            if let H::Call { args, .. } = &mut call.kind {
                args.truncate(first + takes);
                for (a, via) in args.iter_mut().skip(first).zip(&vias) {
                    if let Some((copy, via)) = via.clone() {
                        *a = via_any(set_borrow(a.clone()), copy, via, span);
                    }
                }
            }
        }
        if ret != self.ty.unit {
            self.result_via_any(def, gives, ret);
        }
    }

    /// Convert what synthesized function `def` returns, a `from`, to a `to` through `any`.
    pub(crate) fn result_via_any(&mut self, def: DefId, from: TyId, to: TyId) {
        if from == to {
            return;
        }
        let via = self.call_via_any_parts(from, to);
        let copied = via.option.is_some_and(|(_, copy, _)| copy);
        let Some(Def::Fn(f)) = &mut self.defs[def.0 as usize] else {
            panic!("ICE: a synthesized method without a body");
        };
        let l = LocalId(f.body.locals.len() as u32);
        let block = &mut f.body.block;
        let last = block
            .stmts
            .iter_mut()
            .rev()
            .find_map(|s| match &mut s.kind {
                StmtKind::Return(Some(v)) => Some(v),
                _ => None,
            });
        let Some(value) = last.or(block.value.as_deref_mut()) else {
            panic!("ICE: a synthesized method that returns nothing");
        };
        let span = value.span;
        let to_dyn = |e: hir::Expr| via.boxed(e, span);
        let mut bound = None;
        let boxed = match (via.dynamic, via.option) {
            (true, _) => value.clone(),
            (false, None) => to_dyn(value.clone()),
            (false, Some((payload, _, nothing))) => {
                bound = Some(payload);
                let none = hir::Expr {
                    kind: H::Lit(hir::Lit::Null),
                    ty: nothing,
                    span,
                };
                let mode = if copied { UseMode::Copy } else { UseMode::Move };
                let some = hir::Expr {
                    kind: H::Local(l, mode),
                    ty: payload,
                    span,
                };
                let pat = |kind, ty| hir::Pat { kind, ty, span };
                let bind = pat(hir::PatKind::Binding(l, mode), payload);
                let arms = vec![
                    hir::Arm {
                        pat: pat(hir::PatKind::None, from),
                        guard: None,
                        body: to_dyn(none),
                    },
                    hir::Arm {
                        pat: pat(hir::PatKind::Some(Box::new(bind)), from),
                        guard: None,
                        body: to_dyn(some),
                    },
                ];
                hir::Expr {
                    kind: H::Match {
                        scrutinee: Box::new(value.clone()),
                        arms,
                    },
                    ty: via.any,
                    span,
                }
            }
        };
        *value = match boxed.ty == to {
            true => boxed,
            false => intrinsic(Intrinsic::AnyTo, boxed, to, span),
        };
        if let Some(ty) = bound {
            f.body.locals.push(hir::LocalDef {
                name: "<held>".into(),
                ty,
                mutable: false,
                boxed: false,
                weak: false,
                cursor: false,
                span,
            });
            (self.fn_info_mut(def).local_kinds).push(crate::body::LocalKind::Bind);
        }
    }

    /// The getter of an interface field of type `want` reading field `index` (of type `ty`)
    /// through `any` (module docs).
    pub(crate) fn convert_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        index: usize,
        ty: TyId,
        want: TyId,
    ) -> DefId {
        let fname = self.adt(d).expect("ICE: adt").fields[index].name.clone();
        // Through a view, every read is the field's own object (`Ctx::field_views`).
        let view = self.field_views(ty, want);
        self.object_impls.views.fields.push(fname.clone());
        let via = self.via_any_parts(ty, want);
        let copy = self.is_copy(ty);
        let def = value_getter(self, d, self_ty, &fname, want, |span| {
            let this = hir::Expr {
                kind: H::Local(LocalId(0), UseMode::Borrow),
                ty: self_ty,
                span,
            };
            let read = hir::Expr {
                kind: H::Field {
                    base: Box::new(this),
                    index: index as u32,
                    mode: UseMode::Borrow,
                },
                ty,
                span,
            };
            via_any(read, copy, via, span)
        });
        if view {
            self.object_impls.views.getters.push(def);
        }
        def
    }

    /// The getter of an interface field of type `want` reading field `index` (of type `ty`, an
    /// object type of the same layout): the same object (`Upcast`).
    pub(crate) fn layout_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        index: usize,
        ty: TyId,
        want: TyId,
    ) -> DefId {
        let fname = self.adt(d).expect("ICE: adt").fields[index].name.clone();
        value_getter(self, d, self_ty, &fname, want, |span| {
            let this = hir::Expr {
                kind: H::Local(LocalId(0), UseMode::Borrow),
                ty: self_ty,
                span,
            };
            let read = hir::Expr {
                kind: H::Field {
                    base: Box::new(this),
                    index: index as u32,
                    mode: UseMode::Borrow,
                },
                ty,
                span,
            };
            hir::Expr {
                kind: H::Upcast(Box::new(intrinsic(Intrinsic::Share, read, ty, span))),
                ty: want,
                span,
            }
        })
    }

    /// The setter of an interface field of type `want` writing field `index` (of type `ty`)
    /// through `any` (module docs).
    pub(crate) fn convert_setter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        index: usize,
        ty: TyId,
        want: TyId,
    ) -> DefId {
        let via = self.via_any_parts(want, ty);
        let copy = self.is_copy(want);
        let def = value_setter(self, d, self_ty, index, want, |v, span| {
            via_any(set_borrow(v), copy, via, span)
        });
        // Read through a view, the field is the object's own: a write into a part of it reaches
        // the object (`Ctx::field_views`).
        if self.field_views(ty, want) {
            self.object_impls.assign_setters.insert(def);
        }
        def
    }

    /// The getter of an optional interface field of a dynamic type `want` (`x?: any`) the
    /// object lacks: the dynamic `undefined`.
    pub(crate) fn absent_dynamic_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        fname: &str,
        want: TyId,
    ) -> DefId {
        let nothing = self.dynamic_nothing_ty(hir::Nothing::Undefined);
        let via = self.via_any_parts(nothing, want);
        value_getter(self, d, self_ty, fname, want, |span| {
            let none = hir::Expr {
                kind: H::Lit(hir::Lit::Null),
                ty: nothing,
                span,
            };
            let boxed = hir::Expr {
                kind: H::ToDyn {
                    expr: Box::new(none),
                    impl_index: via.imp,
                },
                ty: via.any,
                span,
            };
            match boxed.ty == want {
                true => boxed,
                false => intrinsic(Intrinsic::AnyTo, boxed, want, span),
            }
        })
    }

    /// The value of type `from` at place `e` as a `to`: itself, or converted through `any`.
    pub(crate) fn place_via_any(&mut self, e: hir::Expr, from: TyId, to: TyId) -> hir::Expr {
        let copy = self.is_copy(from);
        let via = self.via_any_parts(from, to);
        let span = e.span;
        via_any(set_borrow(e), copy, via, span)
    }

    /// [`Self::via_any_parts`] of a method's argument or result: an object with functions
    /// (`match({ ready: () => … })`) comes out as another object type built from its members, its
    /// functions called through `any` (`dynamic_fill.rs`, `dynamic_fn_views.rs`). Not a field's
    /// value: read as a copy, a write into it would be lost.
    fn call_via_any_parts(&mut self, from: TyId, to: TyId) -> ViaAny {
        let core = self.ty.opt_payload(to).unwrap_or(to);
        if let TyKind::Adt(d, _) = *self.ty.kind(core) {
            let module = self.adt(d).map(|a| a.module);
            if let Some(module) = module.filter(|_| !self.fn_types_in(core).is_empty()) {
                self.note_dyn_members(None);
                self.note_fn_views_in(core, module, velt_common::Span::DUMMY);
            }
        }
        self.via_any_parts(from, to)
    }

    /// How a value of type `from` becomes a `to` through `any` ([`via_any`]).
    fn via_any_parts(&mut self, from: TyId, to: TyId) -> ViaAny {
        let defs = self.any.expect("ICE: any");
        // As a conversion the program writes: an object that comes out as an interface, and one
        // (or a function taking an interface) that goes in, may need an implementation.
        self.note_dyn_object_source(from);
        self.note_dyn_object_target(to);
        let option = match *self.ty.kind(from) {
            TyKind::Option(p, n) => Some((p, self.is_copy(p), self.dynamic_nothing_ty(n))),
            _ => None,
        };
        let lits = self.lits_boxed(option.map_or(from, |o| o.0));
        ViaAny {
            any: self.ty.intern(TyKind::Dyn(defs.any, vec![])),
            imp: self.any_impl().expect("ICE: any"),
            dynamic: self.dynamic(from).is_some(),
            option,
            lits,
            to,
        }
    }

    /// Does a value of type `t` go into an `any` as it is (module docs)?
    fn boxes_as_is(&self, t: TyId) -> bool {
        if self.lit_value(t).is_some() {
            return false;
        }
        match self.ty.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => true,
            TyKind::Array(_) | TyKind::Map(..) | TyKind::Dyn(..) | TyKind::FnPtr { .. } => true,
            TyKind::Adt(d, _) => self.adt(*d).is_some(),
            _ => false,
        }
    }

    /// Make synthesized method `def` (of self type `self_ty`, its parameters those of the
    /// interface method) call the `Function` in field `index` (of type `fn_ty`) with the object
    /// as `this` (module docs).
    pub(crate) fn call_on_body(&mut self, def: DefId, self_ty: TyId, index: usize, fn_ty: TyId) {
        let (Some(call_on), Some(any_impl)) = (
            self.prelude_fn(velt_common::std_hook!(call_on)),
            self.any_impl(),
        ) else {
            panic!("ICE: a `this` function slot without std/this_fn");
        };
        let any = self
            .ty
            .intern(TyKind::Dyn(self.any.expect("ICE: any").any, vec![]));
        let list_ty = self.ty.intern(TyKind::Array(any));
        let info = self.fn_info(def);
        let (params, ret, span) = (info.params.clone(), info.ret, info.span);
        let this = |mode| hir::Expr {
            kind: H::Local(LocalId(0), mode),
            ty: self_ty,
            span,
        };
        let share = |e: hir::Expr| hir::Expr {
            ty: e.ty,
            span,
            kind: H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args: vec![e],
            },
        };
        let field = hir::Expr {
            kind: H::Field {
                base: Box::new(this(UseMode::Borrow)),
                index: index as u32,
                mode: UseMode::Borrow,
            },
            ty: fn_ty,
            span,
        };
        let f = hir::Expr {
            kind: H::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args: vec![share(field)],
            },
            ty: any,
            span,
        };
        let to_any = |e: hir::Expr| hir::Expr {
            kind: H::ToDyn {
                expr: Box::new(e),
                impl_index: any_impl,
            },
            ty: any,
            span,
        };
        let me = to_any(share(this(UseMode::Borrow)));
        let mut items = vec![];
        for (k, p) in params.iter().enumerate() {
            let copy = self.is_copy(p.ty);
            let read = hir::Expr {
                kind: H::Local(
                    LocalId(k as u32 + 1),
                    if copy { UseMode::Copy } else { UseMode::Borrow },
                ),
                ty: p.ty,
                span,
            };
            let value = if copy { read } else { share(read) };
            items.push(match self.dynamic(p.ty) {
                Some(Dynamic::Any | Dynamic::Unknown) => value,
                _ => to_any(value),
            });
        }
        let list = hir::Expr {
            kind: H::ArrayLit(items),
            ty: list_ty,
            span,
        };
        let call = hooks::call_on(
            ty::Any::of(f),
            ty::Any::of(me),
            ty::Array::<ty::Any>::of(list),
        );
        let call = (call.plain(self, any, span)).unwrap_or_else(|| panic!("ICE: `callOn` is gone"));
        let kind = match ret == self.ty.unit || self.dynamic(ret) == Some(Dynamic::Any) {
            true if ret == self.ty.unit => StmtKind::Expr(call),
            true => StmtKind::Return(Some(call)),
            false => StmtKind::Return(Some(hir::Expr {
                kind: H::Call {
                    callee: Callee::Intrinsic(Intrinsic::AnyTo),
                    args: vec![call],
                },
                ty: ret,
                span,
            })),
        };
        self.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(call_on, vec![], span)];
        let Some(Def::Fn(f)) = &mut self.defs[def.0 as usize] else {
            panic!("ICE: a synthesized method without a body");
        };
        f.body.block.stmts = vec![hir::Stmt { kind, span }];
    }
}

/// The parts of a conversion through `any` (`Ctx::via_any_parts`): the type `any`, its
/// implementation, whether the value is dynamic already, for an option its payload type (and
/// whether it is copied) and the type of the dynamic nothing, the target type.
#[derive(Clone)]
struct ViaAny {
    any: TyId,
    imp: u32,
    /// The source type is dynamic already.
    dynamic: bool,
    option: Option<(TyId, bool, TyId)>,
    /// What the members of a literal type, or a union of them, are as an `any`.
    lits: Option<Lits>,
    to: TyId,
}

impl ViaAny {
    /// `e`, a value of the source type or of the option's payload, as an `any`. A literal type's
    /// value holds no string or number of its own: it is the one its type says.
    fn boxed(&self, e: hir::Expr, span: velt_common::Span) -> hir::Expr {
        let plain = |e: hir::Expr| hir::Expr {
            kind: H::ToDyn {
                expr: Box::new(e),
                impl_index: self.imp,
            },
            ty: self.any,
            span,
        };
        match &self.lits {
            _ if matches!(e.kind, H::Lit(hir::Lit::Null)) => plain(e),
            Some((Some(d), lits)) => lits_match(e, *d, lits, plain),
            Some((None, lits)) => plain(lits[0].clone()),
            None => plain(e),
        }
    }
}

/// The place `e` read as a borrow.
pub(crate) fn set_borrow(mut e: hir::Expr) -> hir::Expr {
    match &mut e.kind {
        H::Local(_, m) | H::Field { mode: m, .. } => *m = UseMode::Borrow,
        _ => {}
    }
    e
}

/// The value at the borrowed place `e` (of a type copied when `copy`) converted to `via.to`
/// through `any`: boxed (unless it is dynamic; an option's payload, or the dynamic nothing),
/// then checked as a `to`.
fn via_any(e: hir::Expr, copy: bool, via: ViaAny, span: velt_common::Span) -> hir::Expr {
    let to_dyn = |e: hir::Expr| via.boxed(e, span);
    let value = |e: hir::Expr, copy: bool| match copy {
        true => match e.kind {
            H::Local(l, _) => hir::Expr {
                kind: H::Local(l, UseMode::Copy),
                ..e
            },
            H::Field { base, index, .. } => hir::Expr {
                kind: H::Field {
                    base,
                    index,
                    mode: UseMode::Copy,
                },
                ..e
            },
            kind => hir::Expr { kind, ..e },
        },
        false => {
            let ty = e.ty;
            intrinsic(Intrinsic::Share, e, ty, span)
        }
    };
    let boxed = match (via.dynamic, via.option) {
        (true, _) => value(e, copy),
        (false, None) => to_dyn(value(e, copy)),
        (false, Some((payload, copy, nothing))) => {
            let some = hir::Expr {
                kind: H::UnwrapSome(
                    Box::new(e.clone()),
                    if copy { UseMode::Copy } else { UseMode::Borrow },
                ),
                ty: payload,
                span,
            };
            let some = match copy {
                true => some,
                false => intrinsic(Intrinsic::Share, some, payload, span),
            };
            let none = hir::Expr {
                kind: H::Lit(hir::Lit::Null),
                ty: nothing,
                span,
            };
            let pat = |kind| hir::Pat {
                kind,
                ty: e.ty,
                span,
            };
            let arms = vec![
                hir::Arm {
                    pat: pat(hir::PatKind::None),
                    guard: None,
                    body: to_dyn(none),
                },
                hir::Arm {
                    pat: pat(hir::PatKind::Wildcard),
                    guard: None,
                    body: to_dyn(some),
                },
            ];
            hir::Expr {
                kind: H::Match {
                    scrutinee: Box::new(e),
                    arms,
                },
                ty: via.any,
                span,
            }
        }
    };
    if boxed.ty == via.to {
        return boxed;
    }
    intrinsic(Intrinsic::AnyTo, boxed, via.to, span)
}

fn intrinsic(i: Intrinsic, arg: hir::Expr, ty: TyId, span: velt_common::Span) -> hir::Expr {
    hir::Expr {
        kind: H::Call {
            callee: Callee::Intrinsic(i),
            args: vec![arg],
        },
        ty,
        span,
    }
}
