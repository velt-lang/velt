//! Interface fields are read through getter methods (hir.rs header): for every `implements`
//! pair and interface field, sema synthesizes a method `C.<field>` returning the field (a copy
//! for Copy types, else a clone) and appends it to the impl's method slots, after the
//! interface's declared methods. `x.field` on a `T extends I` / interface-typed receiver is then
//! a `ParamMethod` / `Dyn` call of slot `methods.len() + field index`.
//!
//! An interface the program writes a field through also gets setters ([`field_setter`]), one
//! per field, after the getters (`crate::iface_writes`).

use velt_common::{Diagnostic, Span};

use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ThisSig};
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, Intrinsic, LocalDef, LocalId, PassMode, TyId, UseMode,
};

/// The getter of field `index` (type `ty`) of class/struct `d` (self type `self_ty`).
pub(crate) fn field_getter(cx: &mut Ctx, d: DefId, self_ty: TyId, index: usize, ty: TyId) -> DefId {
    getter_of(cx, d, self_ty, index, ty, None)
}

/// [`field_getter`] with the result type `want`, to which the checker converts the value once
/// bodies are checked (`body::expr::converted_results`); `unless` is the error when it can't.
pub(super) fn field_getter_converted(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    want: TyId,
    unless: Diagnostic,
) -> DefId {
    let ty = cx.adt(d).expect("ICE: adt").fields[index].ty;
    let def = getter_of(cx, d, self_ty, index, ty, None);
    cx.fn_info_mut(def).ret = want;
    if let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] {
        f.ret = want;
    }
    // The entry gives the field itself, so it stands for the method too.
    cx.converted_results.push(ConvertedResult {
        entry: def,
        method: def,
        site: None,
        unless,
    });
    def
}

/// [`field_getter`], its value wrapped as a `wrap` (an option of `ty`) when given.
fn getter_of(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    ty: TyId,
    wrap: Option<TyId>,
) -> DefId {
    let fname = cx.adt(d).expect("ICE: adt").fields[index].name.clone();
    let (def, name, n, span) = getter_info(cx, d, self_ty, &fname, wrap.unwrap_or(ty));
    let copy = cx.is_copy(ty);
    let this = hir::Expr {
        kind: H::Local(LocalId(0), UseMode::Borrow),
        ty: self_ty,
        span,
    };
    let field = |mode| hir::Expr {
        kind: H::Field {
            base: Box::new(this.clone()),
            index: index as u32,
            mode,
        },
        ty,
        span,
    };
    let hooked = crate::error_message::slot_read(cx, self_ty, &fname, &this, span);
    let value = if let Some(read) = hooked {
        read
    } else if copy {
        field(UseMode::Copy)
    } else {
        hir::Expr {
            kind: H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args: vec![field(UseMode::Borrow)],
            },
            ty,
            span,
        }
    };
    let (ret, value) = match wrap {
        Some(w) => (
            w,
            hir::Expr {
                kind: H::WrapSome(Box::new(value)),
                ty: w,
                span,
            },
        ),
        None => (ty, value),
    };
    cx.defs[def.0 as usize] = Some(Def::Fn(getter_def(name, n, self_ty, ret, value, span)));
    def
}

/// The declaration of the getter `<fname>` of class/struct `d` (self type `self_ty`) returning
/// `ret`: its definition, name, number of type parameters and span (the body comes after).
fn getter_info(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    ret: TyId,
) -> (DefId, String, u32, Span) {
    let a = cx.adt(d).expect("ICE: adt");
    let (qual, n, span, module) = (a.qual_name.clone(), a.generics.clone(), a.span, a.module);
    let name = format!("{qual}.<{fname}>");
    let mut info = super::fn_placeholder(name.clone(), span, span, module, FnKind::Method, None);
    info.generics = n.clone();
    info.this = Some(ThisSig {
        ty: self_ty,
        mode: PassMode::Borrow,
    });
    info.ret = ret;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.owner = Some(d);
    info.local_kinds = vec![crate::body::LocalKind::This];
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    (def, name, n.len() as u32, span)
}

/// The getter of optional interface field `fname` (of type `want`, `T | null`) for an object
/// type `d` that lacks it: `undefined` (an object type converted to an interface,
/// `crate::object_ifaces`).
pub(crate) fn absent_getter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    want: TyId,
) -> DefId {
    value_getter(cx, d, self_ty, fname, want, |span| hir::Expr {
        kind: H::Lit(hir::Lit::Null),
        ty: want,
        span,
    })
}

/// A getter `<fname>` of class/struct `d` (self type `self_ty`, local 0 in the body) returning
/// `ret`, the value `value` makes at the span it is given.
pub(crate) fn value_getter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    ret: TyId,
    value: impl FnOnce(Span) -> hir::Expr,
) -> DefId {
    let (def, name, n, span) = getter_info(cx, d, self_ty, fname, ret);
    let v = value(span);
    cx.defs[def.0 as usize] = Some(Def::Fn(getter_def(name, n, self_ty, ret, v, span)));
    def
}

/// A setter of field `index` (type `ty`) of class/struct `d` taking a `want`: the field gets
/// the value `value` makes of the parameter (local 1, read as given) at the span it is given.
pub(crate) fn value_setter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    want: TyId,
    value: impl FnOnce(hir::Expr, Span) -> hir::Expr,
) -> DefId {
    let a = cx.adt(d).expect("ICE: adt");
    let (fname, ty) = (a.fields[index].name.clone(), a.fields[index].ty);
    let unit = cx.ty.unit;
    setter_def(cx, d, self_ty, &fname, want, false, |span, copy| {
        let this = hir::Expr {
            kind: H::Local(LocalId(0), UseMode::BorrowMut),
            ty: self_ty,
            span,
        };
        let place = hir::Expr {
            kind: H::Field {
                base: Box::new(this),
                index: index as u32,
                mode: UseMode::BorrowMut,
            },
            ty,
            span,
        };
        let mode = if copy { UseMode::Copy } else { UseMode::Move };
        let v = hir::Expr {
            kind: H::Local(LocalId(1), mode),
            ty: want,
            span,
        };
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value(v, span)),
        };
        Some((assign, unit))
    })
}

/// The getter of required field `index` (type `ty`) of `d` for an optional field of type
/// `want` (`ty | undefined`) of a bound's interface: the field's value, wrapped.
pub(crate) fn field_getter_some(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    ty: TyId,
    want: TyId,
) -> DefId {
    getter_of(cx, d, self_ty, index, ty, Some(want))
}

/// The setter of field `index` (type `ty`) of class/struct `d` (self type `self_ty`):
/// `this.<field> = v`, with `v` owned (copied for Copy types) and moved into the field, as a
/// class setter takes it: the caller shares a value it uses again. The old value is released by
/// the assignment.
pub(crate) fn field_setter(cx: &mut Ctx, d: DefId, self_ty: TyId, index: usize, ty: TyId) -> DefId {
    field_setter_taking(cx, d, self_ty, index, ty, false)
}

/// [`field_setter`] taking a `from`, `any`, `unknown` or an option of the field's type `ty`: a
/// `TypeError` when it holds something no such field can. `None` for any other `from`.
pub(super) fn field_setter_converted(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    ty: TyId,
    from: TyId,
) -> Option<DefId> {
    let option = cx.ty.opt_payload(from) == Some(ty);
    if !option && cx.dynamic(from).is_none() {
        return None;
    }
    let (any, impl_index) = (cx.any_type()?, cx.any_impl()?);
    let fname = cx.adt(d).expect("ICE: adt").fields[index].name.clone();
    let unit = cx.ty.unit;
    let some = LocalId(2);
    let field_mode = match cx.is_copy(ty) {
        true => UseMode::Copy,
        false => UseMode::Move,
    };
    let def = setter_def(cx, d, self_ty, &fname, from, false, |span, copy| {
        let expr = |kind, ty| hir::Expr { kind, ty, span };
        let checked = |x| {
            let to = H::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args: vec![x],
            };
            expr(to, ty)
        };
        let this = expr(H::Local(LocalId(0), UseMode::BorrowMut), self_ty);
        let place = H::Field {
            base: Box::new(this),
            index: index as u32,
            mode: UseMode::BorrowMut,
        };
        let mode = if copy { UseMode::Copy } else { UseMode::Move };
        let value = expr(H::Local(LocalId(1), mode), from);
        let value = if option {
            let pat = |kind, ty| hir::Pat { kind, ty, span };
            let bind = pat(hir::PatKind::Binding(some, field_mode), ty);
            let arm = |pat, body| hir::Arm {
                pat,
                guard: None,
                body,
            };
            let nothing = H::ToDyn {
                expr: Box::new(expr(H::Lit(hir::Lit::Null), from)),
                impl_index,
            };
            let arms = vec![
                arm(
                    pat(hir::PatKind::Some(Box::new(bind)), from),
                    expr(H::Local(some, field_mode), ty),
                ),
                arm(pat(hir::PatKind::None, from), checked(expr(nothing, any))),
            ];
            let scrutinee = Box::new(value);
            expr(H::Match { scrutinee, arms }, ty)
        } else {
            checked(value)
        };
        let assign = H::Assign {
            place: Box::new(expr(place, ty)),
            value: Box::new(value),
        };
        Some((assign, unit))
    });
    if option {
        let span = cx.fn_info(def).span;
        if let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] {
            f.body.locals.push(local("<some>", ty, span));
        }
        (cx.fn_info_mut(def).local_kinds).push(crate::body::LocalKind::Bind);
    }
    Some(def)
}

/// [`field_setter`] named `<set {name}>` (a method member's setter, `crate::iface_method_writes`).
pub(crate) fn field_setter_named(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    ty: TyId,
    name: &str,
) -> DefId {
    let unit = cx.ty.unit;
    setter_def(cx, d, self_ty, name, ty, false, |span, copy| {
        let this = hir::Expr {
            kind: H::Local(LocalId(0), UseMode::BorrowMut),
            ty: self_ty,
            span,
        };
        let place = hir::Expr {
            kind: H::Field {
                base: Box::new(this),
                index: index as u32,
                mode: UseMode::BorrowMut,
            },
            ty,
            span,
        };
        let mode = if copy { UseMode::Copy } else { UseMode::Move };
        let value = hir::Expr {
            kind: H::Local(LocalId(1), mode),
            ty,
            span,
        };
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value),
        };
        Some((assign, unit))
    })
}

/// [`field_setter`] for the slot of an interface's `set name(v)` method, whose parameter is
/// borrowed when `borrowed` (the field gets a share of it).
pub(crate) fn field_setter_taking(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    ty: TyId,
    borrowed: bool,
) -> DefId {
    let fname = cx.adt(d).expect("ICE: adt").fields[index].name.clone();
    let unit = cx.ty.unit;
    let borrowed = borrowed && !cx.is_copy(ty);
    setter_def(cx, d, self_ty, &fname, ty, borrowed, |span, copy| {
        let this = hir::Expr {
            kind: H::Local(LocalId(0), UseMode::BorrowMut),
            ty: self_ty,
            span,
        };
        let place = hir::Expr {
            kind: H::Field {
                base: Box::new(this),
                index: index as u32,
                mode: UseMode::BorrowMut,
            },
            ty,
            span,
        };
        let mode = match (copy, borrowed) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Borrow,
            (false, false) => UseMode::Move,
        };
        let mut value = hir::Expr {
            kind: H::Local(LocalId(1), mode),
            ty,
            span,
        };
        if borrowed {
            value = hir::Expr {
                kind: H::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args: vec![value],
                },
                ty,
                span,
            };
        }
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value),
        };
        Some((assign, unit))
    })
}

/// The setter slot of field `fname` (type `ty`) of class `d` that has a `get` accessor and no
/// `set` (written through an interface another implementation stores the field for): it
/// stops with Node's `TypeError`, as strict code does (`iface_writes`).
pub(crate) fn getter_only_setter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    ty: TyId,
) -> DefId {
    let cname = cx.adt(d).expect("ICE: adt").name.clone();
    let msg =
        format!("TypeError: Cannot set property {fname} of #<{cname}> which has only a getter");
    let (str_, never) = (cx.ty.str_, cx.ty.never);
    setter_def(cx, d, self_ty, fname, ty, false, |span, _| {
        let call = H::Call {
            callee: Callee::Intrinsic(Intrinsic::Panic),
            args: vec![hir::Expr {
                kind: H::Lit(hir::Lit::Str(msg)),
                ty: str_,
                span,
            }],
        };
        Some((call, never))
    })
}

/// The setter slot of optional interface field `fname` (of type `want`, `T | null`) stored in
/// field `index` of type `T` of object type `d` (`crate::object_ifaces`): a `T` is written, and
/// `undefined`, which the field cannot hold, stops with a `TypeError`.
pub(crate) fn some_setter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    want: TyId,
) -> DefId {
    let a = cx.adt(d).expect("ICE: adt");
    let (fname, ty) = (a.fields[index].name.clone(), a.fields[index].ty);
    let msg = format!(
        "TypeError: Cannot set property {fname} to undefined: the object's `{fname}` holds no `undefined`"
    );
    let (str_, never, unit) = (cx.ty.str_, cx.ty.never, cx.ty.unit);
    let copy = cx.is_copy(ty);
    setter_def(cx, d, self_ty, &fname, want, false, |span, _| {
        let v = |mode| hir::Expr {
            kind: H::Local(LocalId(1), mode),
            ty: want,
            span,
        };
        let stop = hir::Expr {
            kind: H::Call {
                callee: Callee::Intrinsic(Intrinsic::Panic),
                args: vec![hir::Expr {
                    kind: H::Lit(hir::Lit::Str(msg)),
                    ty: str_,
                    span,
                }],
            },
            ty: never,
            span,
        };
        let this = hir::Expr {
            kind: H::Local(LocalId(0), UseMode::BorrowMut),
            ty: self_ty,
            span,
        };
        let place = hir::Expr {
            kind: H::Field {
                base: Box::new(this),
                index: index as u32,
                mode: UseMode::BorrowMut,
            },
            ty,
            span,
        };
        let payload = hir::Expr {
            kind: H::UnwrapSome(
                Box::new(v(UseMode::Borrow)),
                if copy { UseMode::Copy } else { UseMode::Move },
            ),
            ty,
            span,
        };
        let assign = hir::Expr {
            kind: H::Assign {
                place: Box::new(place),
                value: Box::new(payload),
            },
            ty: unit,
            span,
        };
        let pat = |kind| hir::Pat {
            kind,
            ty: want,
            span,
        };
        let arms = vec![
            hir::Arm {
                pat: pat(hir::PatKind::None),
                guard: None,
                body: stop,
            },
            hir::Arm {
                pat: pat(hir::PatKind::Wildcard),
                guard: None,
                body: assign,
            },
        ];
        let scrutinee = Box::new(v(UseMode::Borrow));
        Some((H::Match { scrutinee, arms }, unit))
    })
}

/// The setter slot of optional interface field `fname` (type `ty`) for an object type `d` that
/// lacks it (`crate::object_ifaces`): an object of a fixed shape gets no new properties, so a
/// write stops with a `TypeError`, as one through `any` does (#924).
pub(crate) fn fixed_shape_setter(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    ty: TyId,
) -> DefId {
    let msg = format!(
        "TypeError: Cannot add property {fname}: an object of a fixed shape gets no new properties (#924)"
    );
    let (str_, never) = (cx.ty.str_, cx.ty.never);
    setter_def(cx, d, self_ty, fname, ty, false, |span, _| {
        let call = H::Call {
            callee: Callee::Intrinsic(Intrinsic::Panic),
            args: vec![hir::Expr {
                kind: H::Lit(hir::Lit::Str(msg)),
                ty: str_,
                span,
            }],
        };
        Some((call, never))
    })
}

/// A setter slot of `readonly` field `fname` (type `ty`) for an implementation that cannot be
/// written through (an object literal's `get f()` without `set f(v)`): it does nothing, and is
/// never called (a write into a part of the field reports the literal,
/// `crate::iface_writes`).
pub(crate) fn unused_setter(cx: &mut Ctx, d: DefId, self_ty: TyId, fname: &str, ty: TyId) -> DefId {
    setter_def(cx, d, self_ty, fname, ty, false, |_, _| None)
}

/// A setter method `<set fname>(v: ty)` of class/struct `d` whose body is the statement
/// `body(span, ty is Copy)` (its kind and type), or empty for `None`.
pub(crate) fn setter_def(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    fname: &str,
    ty: TyId,
    borrowed: bool,
    body: impl FnOnce(Span, bool) -> Option<(H, TyId)>,
) -> DefId {
    let a = cx.adt(d).expect("ICE: adt");
    let (qual, n, span, module) = (a.qual_name.clone(), a.generics.clone(), a.span, a.module);
    let name = format!("{qual}.<set {fname}>");
    let copy = cx.is_copy(ty);
    let mode = match (copy, borrowed) {
        (true, _) => PassMode::Copy,
        (false, true) => PassMode::Borrow,
        (false, false) => PassMode::Owned,
    };
    let mut info = super::fn_placeholder(name.clone(), span, span, module, FnKind::Method, None);
    info.generics = n.clone();
    info.this = Some(ThisSig {
        ty: self_ty,
        mode: PassMode::BorrowMut,
    });
    info.params = vec![crate::defs::ParamSig {
        name: "v".into(),
        span,
        ty,
        mode,
        default: None,
    }];
    info.ret = cx.ty.unit;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.owner = Some(d);
    info.local_kinds = vec![crate::body::LocalKind::This, crate::body::LocalKind::Param];
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let unit = cx.ty.unit;
    let stmts: Vec<hir::Stmt> = body(span, copy)
        .map(|(kind, ty_of)| hir::Stmt {
            kind: hir::StmtKind::Expr(hir::Expr {
                kind,
                ty: ty_of,
                span,
            }),
            span,
        })
        .into_iter()
        .collect();
    cx.defs[def.0 as usize] = Some(Def::Fn(hir::FnDef {
        name,
        generics: n.len() as u32,
        params: vec![
            hir::Param {
                local: LocalId(0),
                ty: self_ty,
                mode: PassMode::BorrowMut,
            },
            hir::Param {
                local: LocalId(1),
                ty,
                mode,
            },
        ],
        ret: unit,
        is_async: false,
        is_generator: false,
        self_ty: Some(self_ty),
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body: hir::Body {
            locals: vec![local("this", self_ty, span), local("v", ty, span)],
            block: hir::Block {
                stmts,
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }));
    def
}

fn local(name: &str, ty: TyId, span: Span) -> LocalDef {
    LocalDef {
        name: name.into(),
        ty,
        mutable: false,
        boxed: false,
        weak: false,
        cursor: false,
        span,
    }
}

pub(crate) fn getter_def(
    name: String,
    generics: u32,
    self_ty: TyId,
    ret: TyId,
    value: hir::Expr,
    span: Span,
) -> hir::FnDef {
    hir::FnDef {
        name,
        generics,
        params: vec![hir::Param {
            local: LocalId(0),
            ty: self_ty,
            mode: PassMode::Borrow,
        }],
        ret,
        is_async: false,
        is_generator: false,
        self_ty: Some(self_ty),
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body: hir::Body {
            locals: vec![local("this", self_ty, span)],
            block: hir::Block {
                stmts: vec![hir::Stmt {
                    kind: hir::StmtKind::Return(Some(value)),
                    span,
                }],
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }
}
