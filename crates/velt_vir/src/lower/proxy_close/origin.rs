//! What a proxy may stand for: the classes the target of a `new Proxy` of the program can be an
//! instance of, and those such a proxy is cast to where it is made. Only a value of these classes
//! may hold a tagged proxy (`close_proxies`).

use velt_sema::hir::{self, ExprKind as H, LocalId, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// What an `any` holds, by the expression that made it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::lower) enum Origin {
    /// A value of this type.
    Of(TyId),
    /// A proxy made here.
    Proxy,
    Unknown,
}

/// What each `const` of type `any` of a function holds.
pub(in crate::lower) type Origins = rustc_hash::FxHashMap<LocalId, Origin>;

impl FnLower<'_, '_> {
    fn origin(&mut self, e: &hir::Expr) -> Origin {
        match &e.kind {
            H::ToDyn { expr, .. } => {
                let t = self.sub(expr.ty);
                if self.cx.mentions_ph(t) {
                    return Origin::Unknown;
                }
                if self.is_proxy(t) {
                    return Origin::Proxy;
                }
                match self.cx.kind(t) {
                    TyKind::Dyn(..) => self.origin(expr),
                    // A function is no instance of a class.
                    TyKind::FnPtr { .. } => Origin::Of(t),
                    _ if self.cx.is_class(t) => Origin::Of(t),
                    _ if matches!(expr.kind, H::AdtLit { .. } | H::ArrayLit(_) | H::Closure(_)) => {
                        Origin::Of(t)
                    }
                    // An object or interface type: an instance of any class may be seen as it.
                    _ => Origin::Unknown,
                }
            }
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share | hir::Intrinsic::Clone),
                args,
            } if args.len() == 1 => self.origin(&args[0]),
            H::Local(l, _) if (self.info.get(l.0 as usize)).is_some_and(|i| i.fixed) => {
                self.origins.get(l).copied().unwrap_or(Origin::Unknown)
            }
            H::Block(b) => match &b.value {
                Some(v) => self.origin(v),
                None => Origin::Unknown,
            },
            _ => Origin::Unknown,
        }
    }

    /// `const local = init` of an `any`: what it holds from then on.
    pub(in crate::lower) fn note_origin(&mut self, local: LocalId, init: &hir::Expr) {
        if !self.cx.proxy_loaded {
            return;
        }
        let t = self.sub(init.ty);
        if !self.cx.mentions_ph(t) && self.cx.is_dynamic(t) {
            let o = self.origin(init);
            self.origins.insert(local, o);
        }
    }

    /// `new Proxy(target, handler)`, `made`, becomes an `any`.
    pub(in crate::lower) fn note_proxied(&mut self, made: &hir::Expr) {
        let t = self.sub(made.ty);
        if self.cx.mentions_ph(t) || !self.is_proxy(t) || self.cx.in_proxy_std() {
            return;
        }
        let o = match &made.kind {
            H::New { args, .. } if !args.is_empty() => self.origin(&args[0]),
            _ => Origin::Unknown,
        };
        self.note_stand(o);
    }

    /// The `any` `a` is cast to `ty`.
    pub(in crate::lower) fn note_proxy_as(&mut self, a: &hir::Expr, ty: TyId) {
        if self.cx.proxy_loaded && self.origin(a) == Origin::Proxy {
            // Also as an option of the class, or a member of a union.
            let mut held = vec![];
            self.cx.proxy_held(ty, &mut held, &mut Default::default());
            self.cx.facts.proxied.extend(held);
        }
    }

    fn note_stand(&mut self, o: Origin) {
        match o {
            Origin::Of(t) => {
                self.cx.facts.proxied.insert(t);
            }
            Origin::Proxy => {}
            Origin::Unknown => self.cx.facts.proxied_any.set(),
        }
    }

    /// In `AnyTo` of the `any` at `p`, of type `from`, to `ty`, a class no proxy may stand for by what the program's
    /// own proxies tell: one that was given back as an `any` is refused by a `TypeError` that says so.
    pub(in crate::lower) fn refuse_other_proxy(&mut self, p: &Place, (from, ty): (TyId, TyId)) {
        let b = &self.cx.boxing;
        let any = b.proxies_anywhere.get() && b.proxy_class.get().is_some();
        if !any || !self.cx.is_class(ty) || self.is_proxy(ty) {
            return;
        }
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let table = self.proxy_table();
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        let (proxy, other) = (self.new_block(), self.new_block());
        self.branch(is, proxy, other);
        self.switch_to(proxy);
        self.drop_refused(p, from);
        let class = self.any_target_name(ty);
        self.cast_failed(&format!(
            "the value is a Proxy of an object that is no `{class}`. Cast it to `{class}` where the \
             Proxy is made, give the Proxy a `{class}` as its target, or cast it to an object type \
             or an interface"
        ));
        self.switch_to(other);
    }
}

impl Cx<'_> {
    /// May a proxy of the program's own stand for a value of type `t`? For an object type always
    /// yes.
    pub(in crate::lower) fn may_stand(&self, t: TyId) -> bool {
        if self.facts.proxied_any.get()
            || self.hir.nothing_slots()
            || self.hir.object_views().anywhere()
            || !self.is_class(t)
        {
            return true;
        }
        let root = self.class_root_of(t);
        (self.facts.proxied.iter()).any(|&p| self.is_class(p) && self.class_root_of(p) == root)
    }
}
