//! Interface fields a class fills with something else than a field or an accessor of its own, as
//! TypeScript allows:
//! - an optional member (`b?: string`, `setup?(n: number): string`) the class does not have: it
//!   reads as `undefined`;
//! - a field of function type (an optional method is one) the class has a method for: it reads
//!   as the method bound to the object, as `obj.setup` does (`body/expr/method_value.rs`).
//!
//! The object gets no property for either, so a write through the interface stops with a
//! `TypeError`, as one to an object type without the field does.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast;

use super::getters::{absent_getter, fixed_shape_setter, setter_def, value_getter};
use super::lookup::{lookup_method, Found};
use crate::body::{FnCx, Frame, LocalKind, Want};
use crate::ctx::Ctx;
use crate::defs::{member_key, FnKind};
use crate::hir::{self, Def, DefId, ExprKind as H, LocalId, StmtKind, TyId, TyKind};
use crate::iface_writes::SetterSrc;

/// The object of [`getter_through`]'s getter as a value of the interface.
const OBJECT: &str = "<object>";

/// A getter whose method value is checked with the bodies ([`build_method_getters`]).
#[derive(Clone, Debug)]
pub(crate) struct MethodGetter {
    getter: DefId,
    class: DefId,
    name: String,
    /// Where the method's name is written, for errors.
    at: velt_common::Span,
    want: TyId,
    /// The interface's field, whose function type takes what the method throws.
    field: velt_common::Span,
    /// The method is read through this interface, which the class implements with this
    /// implementation ([`getter_through`]).
    via: Option<(TyId, u32)>,
}

/// The slots of interface field `f` (of type `want`) for class `d`, which has no field or
/// accessor for it. `None`: the class must have one.
pub(super) fn slots(
    cx: &mut Ctx,
    (d, self_ty): (DefId, TyId),
    f: &crate::defs::FieldInfo,
    want: TyId,
    below: &mut Below,
) -> Option<(DefId, SetterSrc)> {
    let name = &f.name;
    let args = match cx.ty.kind(self_ty) {
        TyKind::Adt(_, args) => args.clone(),
        _ => vec![],
    };
    let core = cx.ty.core(want).unwrap_or(want);
    let is_fn = matches!(cx.ty.kind(core), TyKind::FnPtr { .. });
    let getter = match lookup_method(cx, d, &args, name).filter(|m| !m.is_static()) {
        Some(m @ Found::Class { .. }) if is_fn => {
            let info = cx.fn_info(m.def());
            if info.is_getter || info.is_private {
                return None;
            }
            let at = info.name_span;
            let getter = value_getter(cx, d, self_ty, name, want, |span| hir::Expr {
                kind: H::Lit(hir::Lit::Null),
                ty: want,
                span,
            });
            cx.method_filled.insert(f.span);
            cx.method_getters.push(MethodGetter {
                getter,
                class: d,
                name: name.clone(),
                at,
                want,
                field: f.span,
                via: None,
            });
            getter
        }
        None if f.optional
            && cx.ty.opt_payload(want).is_some()
            && below.declares(cx, d, name).is_none() =>
        {
            absent_getter(cx, d, self_ty, name, want)
        }
        _ => return None,
    };
    let def = fixed_shape_setter(cx, d, self_ty, name, want);
    let name = name.clone();
    Some((getter, SetterSrc::Method { def, d, name }))
}

/// The getter of a `Partial<I>`'s field `name` (of type `want`; the member is declared at `at`) for a
/// type `d` implementing an interface with that member (`via`: that interface and the implementation): the member of the
/// object's value of the interface, a method bound to it.
pub(crate) fn getter_through(
    cx: &mut Ctx,
    (d, self_ty): (DefId, TyId),
    (name, at): (&str, velt_common::Span),
    want: TyId,
    via: (TyId, u32),
) -> DefId {
    let getter = value_getter(cx, d, self_ty, name, want, |span| hir::Expr {
        kind: H::Lit(hir::Lit::Null),
        ty: want,
        span,
    });
    cx.method_getters.push(MethodGetter {
        getter,
        class: d,
        name: name.to_string(),
        at,
        want,
        field: at,
        via: Some(via),
    });
    getter
}

/// The setter of field `name` (of type `want`, `T | undefined`) as [`getter_through`]'s getter
/// reads it: a `T` is written to the object's member, and `undefined` stops with a `TypeError`
/// where the interface's member holds none.
pub(crate) fn setter_through(
    cx: &mut Ctx,
    (d, self_ty): (DefId, TyId),
    (name, at): (&str, velt_common::Span),
    want: TyId,
    via: (TyId, u32),
) -> DefId {
    let setter = setter_def(cx, d, self_ty, name, want, false, |_, _| None);
    let msg = format!(
        "TypeError: Cannot set property {name} to undefined: the object's `{name}` holds no `undefined`"
    );
    let takes = match cx.ty.kind(via.0) {
        TyKind::Dyn(i, _) => (cx.iface(*i).into_iter().flat_map(|i| &i.fields)).any(|f| {
            f.name == name && (f.optional || crate::any_defaults::takes_undefined(cx, f.ty))
        }),
        _ => false,
    };
    build_member(cx, setter, d, at, None, |g, at, stmts| {
        let node = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: at,
        };
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span: at,
        };
        let stop = node(ast::ExprKind::Call {
            callee: Box::new(node(ast::ExprKind::Ident(ident("panic")))),
            type_args: vec![],
            args: vec![node(ast::ExprKind::Lit(ast::Lit::Str(msg)))],
            optional: false,
        });
        let v = || Box::new(node(ast::ExprKind::Ident(ident("v"))));
        let value = match takes {
            true => *v(),
            false => node(ast::ExprKind::Cond {
                cond: Box::new(node(ast::ExprKind::Binary {
                    op: ast::BinaryOp::StrictNotEq,
                    lhs: v(),
                    rhs: Box::new(node(ast::ExprKind::Lit(ast::Lit::Undefined))),
                })),
                then: v(),
                els: Box::new(stop),
            }),
        };
        let object = object_of(g, self_ty, via, at, stmts);
        let write = node(ast::ExprKind::Assign {
            op: None,
            target: Box::new(node(ast::ExprKind::Member {
                object: Box::new(object),
                prop: ident(name),
                optional: false,
            })),
            value: Box::new(value),
        });
        stmts.push(hir::Stmt {
            kind: StmtKind::Expr(g.expr(&write, None, Want::Borrow)),
            span: at,
        });
    });
    setter
}

/// The classes that extend each class directly, found once for a batch of implementations.
#[derive(Default)]
pub(super) struct Below(Option<FxHashMap<DefId, Vec<DefId>>>);

impl Below {
    fn of(&mut self, cx: &Ctx, d: DefId) -> &[DefId] {
        let map = self.0.get_or_insert_with(|| {
            let mut map: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
            for c in (0..cx.info.len() as u32).map(DefId) {
                let base = cx.adt(c).and_then(|a| a.base).and_then(|b| cx.class_of(b));
                if let Some((base, _)) = base {
                    map.entry(base).or_default().push(c);
                }
            }
            map
        });
        map.get(&d).map_or(&[], |v| v)
    }

    /// The class below `d` (or `d`) that declares a member `name`, if one does: the
    /// implementation of `d` serves its objects too, whose member it would not read.
    pub(super) fn declares(&mut self, cx: &Ctx, d: DefId, name: &str) -> Option<DefId> {
        let setter = member_key(name, true);
        let mut seen: FxHashSet<DefId> = FxHashSet::default();
        let mut work = vec![d];
        while let Some(c) = work.pop() {
            if !seen.insert(c) {
                continue;
            }
            let declared = cx.adt(c).is_some_and(|a| {
                a.fields.iter().any(|f| f.name == name)
                    || a.methods.contains_key(name)
                    || a.methods.contains_key(&setter)
            });
            if declared {
                return Some(c);
            }
            work.extend(self.of(cx, c));
        }
        None
    }
}

/// The bodies of the getters that read a method: `return this.<name>`, checked as in a method of
/// the class. Before the function bodies, which only see the getters' types.
pub(crate) fn build_method_getters(cx: &mut Ctx) {
    for m in std::mem::take(&mut cx.method_getters) {
        let self_ty = match &cx.defs[m.getter.0 as usize] {
            Some(Def::Fn(f)) => f.params[0].ty,
            _ => continue,
        };
        let site = match m.via {
            Some(_) => cx.made_site(m.field, m.want),
            None => cx.decl_site(m.field, m.want),
        };
        let (getter, class, at) = (m.getter, m.class, m.at);
        build_member(cx, getter, class, at, Some(m.want), |g, span, stmts| {
            let node = |kind| ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind,
                span,
            };
            let object = match m.via {
                None => node(ast::ExprKind::This),
                Some(via) => object_of(g, self_ty, via, span, stmts),
            };
            let prop = ast::Ident {
                name: m.name.clone(),
                span,
            };
            let core = g.cx.ty.core(m.want).unwrap_or(m.want);
            let method = m.via.is_some_and(|(t, _)| g.is_method_value(t, &m.name));
            let read = match g.cx.ty.kind(core) {
                // A function calling the method, as the program would write it: what a promise it
                // returns rejects with reaches the field's type, and a rest parameter passes on.
                TyKind::FnPtr { params, rest, .. } if method => {
                    let n = (params.len(), *rest);
                    crate::body::expr::passing_arrow(object, &prop, n, span)
                }
                _ => node(ast::ExprKind::Member {
                    object: Box::new(object),
                    prop,
                    optional: false,
                }),
            };
            // The function itself is what is stored into the site, not the option of it.
            let value = match method {
                true => {
                    let f = g.stored_into(site, |g| g.expr_coerce(&read, core, Want::Move));
                    g.coerce(f, m.want)
                }
                false => g.stored_into(site, |g| g.expr_coerce(&read, m.want, Want::Move)),
            };
            stmts.push(hir::Stmt {
                kind: StmtKind::Return(Some(value)),
                span,
            });
        });
    }
}

/// The body of `def`, a getter or a setter (whose value is `v`) of `class` made without one: the
/// statements `body` checks as a method's of the class, at `at`.
fn build_member(
    cx: &mut Ctx,
    def: DefId,
    class: DefId,
    at: velt_common::Span,
    ret: Option<TyId>,
    body: impl FnOnce(&mut FnCx, velt_common::Span, &mut Vec<hir::Stmt>),
) {
    let (span, params) = match &cx.defs[def.0 as usize] {
        Some(Def::Fn(f)) => (f.span, f.params.iter().map(|p| p.ty).collect::<Vec<_>>()),
        _ => return,
    };
    let a = cx.adt(class).expect("ICE: adt");
    let (module, generics) = (a.module, a.generics.clone());
    let env = crate::resolve::TyEnv::new(module, &generics.names);
    let ret = ret.unwrap_or(cx.ty.unit);
    let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Method, Some(ret)));
    g.body_def = Some(def);
    g.bounds = generics.bounds;
    g.constraints = generics.constraints;
    g.owner = Some(class);
    g.cx.checking.push(def);
    for (i, ty) in params.into_iter().enumerate() {
        let (name, kind) = match i {
            0 => ("this", LocalKind::This),
            _ => ("v", LocalKind::Param),
        };
        let l = g.new_local(name, ty, false, span, kind);
        debug_assert_eq!(l, LocalId(i as u32));
        g.f.scopes[0].names.insert(name.to_string(), l);
    }
    let mut stmts = vec![];
    body(&mut g, at, &mut stmts);
    g.cx.checking.pop();
    let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
    drop(g);
    if let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] {
        f.body.locals = frame.locals;
        f.body.block.stmts = stmts;
    }
}

/// The object (`this`, of type `self_ty`) as a value of the interface `via.0` through
/// implementation `via.1`, in a local `stmts` declares: a read of it.
fn object_of(
    g: &mut FnCx,
    self_ty: TyId,
    (iface, impl_index): (TyId, u32),
    span: velt_common::Span,
    stmts: &mut Vec<hir::Stmt>,
) -> ast::Expr {
    let this = g.share_if_place(hir::Expr {
        kind: H::Local(LocalId(0), hir::UseMode::Borrow),
        ty: self_ty,
        span,
    });
    let object = hir::Expr {
        kind: H::ToDyn {
            expr: Box::new(this),
            impl_index,
        },
        ty: iface,
        span,
    };
    let local = g.new_local(OBJECT, iface, false, span, LocalKind::Let);
    g.f.scopes[0].names.insert(OBJECT.to_string(), local);
    stmts.push(hir::Stmt {
        kind: StmtKind::Let {
            local,
            init: Some(object),
        },
        span,
    });
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(ast::Ident {
            name: OBJECT.to_string(),
            span,
        }),
        span,
    }
}
