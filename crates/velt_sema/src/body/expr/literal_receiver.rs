//! An object literal's member that uses `this`, for another object as its `this` (#1732, #823).
//! In JavaScript a getter reached through `Reflect.get(o, k, receiver)` runs with the receiver as
//! `this`, and so does a method called on a proxy of the literal. The function the literal stores
//! for the member takes the literal itself, by its own type (`literal_this.rs`), whose fields it
//! reads by place. So in a program that can pass another object ([`FnCx::passes_receivers`]) the
//! literal stores the member a second time, with `this` an `any`, in a field no program names
//! ([`GET`], [`SET`], [`CALL`] and the member's name): what velt_vir (`any_receiver.rs`,
//! `literal_method.rs`) gives `Reflect` and a method read as a value. A read, write or call of the
//! literal itself runs the first, as before.
//!
//! A member whose body doesn't check with `this` an `any` is stored once: for another object it
//! is a `TypeError`. So is a member of a literal that such a second function makes.

use velt_syntax::ast;

use super::iface_object::Written;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The bit of `object_copies.trap_proxies` for [`FnCx::passes_receivers`], below `GETTER_ONLY`'s.
const RECEIVERS: u16 = 1 << 14;

/// The names of the hidden fields start with these (as a private field's, so that no key, copy or
/// text of the literal has them).
const GET: &str = "#get ";
const SET: &str = "#set ";
const CALL: &str = "#call ";

impl FnCx<'_, '_> {
    /// Can the program run a member of an object with another object as its `this`: has it a proxy
    /// with a `get` or `set` trap, or a `Reflect.get` or `Reflect.set` with a receiver?
    fn passes_receivers(&mut self) -> bool {
        self.program_has_traps() || self.program_facts() & RECEIVERS != 0
    }

    /// Whether a `Reflect.get` or `Reflect.set` of the program's own code has a receiver, looked
    /// for once: [`RECEIVERS`] or 0.
    pub(super) fn find_receivers(&self) -> u16 {
        let mut find = Find(false);
        for m in self.cx.modules.iter().filter(|m| !m.is_std) {
            velt_syntax::visit::walk_module(&m.ast, &mut find);
        }
        match find.0 {
            true => RECEIVERS,
            false => 0,
        }
    }

    /// The hidden field of the member `name`, written `w`, that the literal stores as a function of
    /// type `stored` (its `this` first): the function with `this` an `any` (module docs).
    pub(super) fn receiver_member(
        &mut self,
        name: &str,
        w: Written<'_>,
        stored: TyId,
    ) -> Option<(String, hir::Expr)> {
        // Not in a try, whose answer is a type, nor in such a copy of a member around the literal:
        // each level of nested literals would be checked twice as often as the one around it.
        let skip = self.receiver_copy || self.cx.rec.keeping_tries > 0;
        if skip || self.cx.scopes[self.module].is_std || !self.passes_receivers() {
            return None;
        }
        let (start, e) = match w {
            Written::Get(e) => (GET, e),
            Written::Set(e) => (SET, e),
            Written::Value(e) => (CALL, e?),
        };
        let ast::ExprKind::Arrow { ret, is_async, .. } = &e.kind else {
            return None;
        };
        let any = self.any_ty()?;
        let TyKind::FnPtr {
            mut params,
            ret: result,
            rest,
            ..
        } = self.cx.ty.kind(stored).clone()
        else {
            return None;
        };
        *params.first_mut()? = any;
        // Another object's members may be of other types, so what the member gives may be too.
        let fixed = ret.is_some() || *is_async || result == self.cx.ty.unit;
        let throws = self.cx.ty.error;
        let exp = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret: if fixed { result } else { any },
            throws,
            rest,
        });
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let temps = self.call_temps.len();
        let saved = self.method_this.replace((e.span, any));
        self.receiver_copy = true;
        let h = self.expr(e, Some(exp), Want::Move);
        self.receiver_copy = false;
        self.method_this = saved;
        if mark.own_failed(self.cx) || self.cx.ty.has_error(h.ty) {
            mark.rollback_keeping_bodies(self.cx);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            return None;
        }
        Some((format!("{start}{name}"), h))
    }
}

/// Finds a `Reflect.get(o, k, receiver)` or `Reflect.set(o, k, v, receiver)`, or one with a
/// spread, which may give it.
struct Find(bool);

impl<'a> velt_syntax::visit::Visit<'a> for Find {
    fn expr(&mut self, e: &'a ast::Expr) {
        let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
            return;
        };
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return;
        };
        let most = match prop.name.as_str() {
            "get" => 2,
            "set" => 3,
            _ => return,
        };
        let reflect = matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "Reflect");
        let spread = |a: &ast::Expr| matches!(a.kind, ast::ExprKind::Spread(_));
        self.0 |= reflect && (args.len() > most || args.iter().any(spread));
    }
}
