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

use super::getters::{absent_getter, fixed_shape_setter, value_getter};
use super::lookup::{lookup_method, Found};
use crate::ctx::Ctx;
use crate::defs::{member_key, FnKind};
use crate::hir::{self, Def, DefId, ExprKind as H, LocalId, StmtKind, TyId, TyKind};
use crate::iface_writes::SetterSrc;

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
    use crate::body::{FnCx, Frame, LocalKind};
    use velt_syntax::ast;
    for m in std::mem::take(&mut cx.method_getters) {
        let (span, self_ty) = match &cx.defs[m.getter.0 as usize] {
            Some(Def::Fn(f)) => (f.span, f.params[0].ty),
            _ => continue,
        };
        let a = cx.adt(m.class).expect("ICE: adt");
        let (module, generics) = (a.module, a.generics.clone());
        let env = crate::resolve::TyEnv::new(module, &generics.names);
        let site = cx.decl_site(m.field, m.want);
        let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Method, Some(m.want)));
        g.body_def = Some(m.getter);
        g.bounds = generics.bounds;
        g.constraints = generics.constraints;
        g.owner = Some(m.class);
        g.cx.checking.push(m.getter);
        let this = g.new_local("this", self_ty, false, span, LocalKind::This);
        debug_assert_eq!(this, LocalId(0));
        g.f.scopes[0].names.insert("this".to_string(), this);
        let span = m.at;
        let node = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let read = node(ast::ExprKind::Member {
            object: Box::new(node(ast::ExprKind::This)),
            prop: ast::Ident {
                name: m.name.clone(),
                span,
            },
            optional: false,
        });
        let value = g.stored_into(site, |g| {
            g.expr_coerce(&read, m.want, crate::body::Want::Move)
        });
        g.cx.checking.pop();
        let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
        drop(g);
        if let Some(Def::Fn(f)) = &mut cx.defs[m.getter.0 as usize] {
            f.body.locals = frame.locals;
            f.body.block.stmts = vec![hir::Stmt {
                kind: StmtKind::Return(Some(value)),
                span,
            }];
        }
    }
}
