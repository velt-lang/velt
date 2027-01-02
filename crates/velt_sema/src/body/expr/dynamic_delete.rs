//! `delete obj.k` / `delete obj[k]` of an `any` or `object` (split from proxy.rs for size): std's
//! delete hooks, a proxy's `deleteProperty` trap where `Proxy` is loaded, and a program's own symbol
//! as the key (std/lang/hooks/any_sym.velt, #5353).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir;
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// `delete obj[k]` with a key known only when the program runs (#8437): of a variable made of an object
    /// literal, it may delete each of the literal's properties.
    fn note_deleted_any_of(&mut self, object: &ast::Expr) {
        let mut keys = vec![];
        self.trial_with(|s| {
            let h = s.expr(object, None, crate::body::Want::Borrow);
            let at = s.made_of_local(&h);
            keys = crate::extra_keys::named::literal_keys(s.cx, &h, at);
            h.ty
        });
        for k in keys {
            self.note_deleted(None, &k);
        }
    }

    /// `delete obj.k` / `delete obj[k]` where `obj` is an `any` or `object`: std's
    /// `anyDeleteFault(obj, key)` (a proxy runs its `deleteProperty` trap), whose refusal is
    /// Node's `TypeError` as a runtime fault. `None` when `obj` is not dynamic. In a program that
    /// defines properties (`Object.defineProperty`, #2554) the refusal is thrown here instead, an
    /// ordinary throw (modules are strict code).
    pub(super) fn dynamic_delete(
        &mut self,
        object: &ast::Expr,
        key: &super::record::RecordKey<'_>,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_type(object)?;
        let dynamic = self.cx.dynamic(t)?;
        let symbol = match key {
            super::record::RecordKey::Name(p) => self.symbol_member(p),
            _ => None,
        };
        let by_symbol = symbol.as_ref().map(super::record::RecordKey::Index);
        let key = by_symbol.as_ref().unwrap_or(key);
        if dynamic == crate::any::Dynamic::Unknown {
            self.unknown_use_error(object.span);
            return Some(self.error_expr(span));
        }
        let lit = |name: String, span| {
            super::setters::synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span)
        };
        self.note_dyn_members();
        self.cx.object_impls.views.deletes |= !self.cx.scopes[self.module].is_std;
        // A delete through `any` writes whatever object the value holds (`crate::object_copies`).
        match key {
            super::record::RecordKey::Name(p) => {
                self.note_dynamic_write(&p.name, span);
                self.note_deleted(None, &p.name);
            }
            _ => {
                let name = match key {
                    super::record::RecordKey::Index(e) => match &e.kind {
                        ast::ExprKind::Lit(ast::Lit::Str(name)) => name.as_str(),
                        _ => "",
                    },
                    _ => "",
                };
                // (No name: a key known only at run time.)
                self.note_dynamic_write(name, span);
                self.note_deleted(None, name);
                if name.is_empty() {
                    self.note_deleted_any_of(object);
                }
            }
        }
        let k = match key {
            super::record::RecordKey::Name(p) => lit(p.name.clone(), p.span),
            super::record::RecordKey::Index(e) | super::record::RecordKey::Computed(e) => {
                // A symbol constant names the member it keys; a proxy's trap sees the symbol.
                match self.symbol_const_of(e) {
                    Some(name) if self.uses_proxy() => {
                        let call = hooks::any_delete_sym(
                            ty::Any::of(object.clone()),
                            ty::Str::of(lit(name, e.span)),
                            ty::Symbol::of((*e).clone()),
                        );
                        return Some(call.check(self, span));
                    }
                    // A record's table of symbol keys, else the member (#5353).
                    Some(name) if super::dynamic_write::own_symbol_key(&name) => {
                        let (o, n) = (ty::Any::of(object.clone()), ty::Str::of(lit(name, e.span)));
                        let k = ty::Symbol::of((*e).clone());
                        self.demand_any_sym();
                        if !self.cx.adds_props() {
                            return Some(hooks::any_delete_sym_fault(o, n, k).check(self, span));
                        }
                        let h = hooks::any_delete_sym_checked(o, n, k).check(self, span);
                        return Some(self.throw_message(h, span));
                    }
                    Some(name) => lit(name, e.span),
                    None => (*e).clone(),
                }
            }
        };
        // Strict code: a refused delete (an array's `length`, a string's characters, a frozen
        // object's key, a property `Object.defineProperty` made not configurable, a proxy's trap
        // answering `false`) throws Node's `TypeError`, whose message std makes from the value it
        // finds held (`anyDeleteRefused`). In a program that defines properties (#2554) the site
        // throws it, an ordinary throw: the hook answers the message, or `""` when the key is
        // gone. Anywhere else it is a runtime fault, as `ToString`'s and a proxy's own are
        // (velt_common `std_hooks/text_faults.rs`, #3917): a `catch` of this function takes it,
        // and no function's error type changes. With `Proxy` loaded that is the proxy hook, whose
        // variant (velt_vir `fault_variants.rs`) throws it where such a `catch` is, and which
        // passes a trap's own errors on as before.
        let (o, k) = (ty::Any::of(object.clone()), ty::Any::of(k));
        if !self.cx.adds_props() {
            let call = match self.uses_proxy() {
                true => hooks::any_delete_proxy(o, k),
                false => hooks::any_delete_fault(o, k),
            };
            return Some(call.check(self, span));
        }
        let call = match self.uses_proxy() {
            true => hooks::any_delete_checked_proxy(o, k),
            false => hooks::any_delete_checked(o, k),
        };
        let h = call.check(self, span);
        Some(self.throw_message(h, span))
    }
}
