//! `k in o` with a string key known only at run time on a class, an object type or an
//! interface of the program. Velt objects have fixed fields, so the names `o` can have are
//! known while compiling: those of its type, of the classes (and other types) its value may
//! hold, and `Object.prototype`'s. The key is matched on each of them, and each arm is the
//! answer the literal key gives (`"name" in o`, in_keys.rs): constant, or a run-time test of an
//! optional member or of the value's class. Any other key is `false`, as in JavaScript for a
//! name no such object has.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E};

use super::in_keys::{InKey, OBJECT_PROTOTYPE};
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};
use crate::symbols::Presence;
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// `k in o` (`lhs`, `rhs`) for a string key known only at run time, where `o`'s type `t`
    /// is the program's class, object type or interface, or a union of them; `None` (nothing
    /// checked) elsewhere, or where a name's answer can't be told while compiling (its literal
    /// key's error says why).
    /// A key that may be a number, or is of another type than `string` (`converted`), is tested
    /// as `String(k)`: a number as JavaScript converts it, a string enum as its value.
    pub(super) fn member_key_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        t: TyId,
        converted: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        // A union's members each (`k in (a ?? b)` of `A | B`), as the literal key tests them.
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        let mut names = vec![];
        for &m in &members {
            names.extend(self.key_in_names(m)?);
        }
        // A string key never names a symbol-keyed member (`[TAG]?: T` in an interface extending
        // the type's).
        names.retain(|n| crate::property_order::symbol_key(n).is_none());
        names.sort_unstable();
        names.dedup();
        // A key known only at run time may be any name the value has: a value converted to `t`
        // by copying its fields lacks the original's others, which Node would find
        // (object_copies).
        for &m in &members {
            (self.cx.object_copies).observe(m, span, crate::object_copies::Seen::InAny);
        }
        let (mut always, mut tested) = (vec![], vec![]);
        for n in names {
            let (mut yes, mut no) = (true, true);
            for &m in &members {
                let (p, held) = self.in_test(m, &InKey::Str(n.clone()), span, false)?;
                yes &= p == Presence::Yes;
                no &= p == Presence::No && held.is_empty();
            }
            match (yes, no) {
                (true, _) => always.push(n),
                (_, true) => {}
                _ => tested.push(n),
            }
        }
        // The key first, as JavaScript evaluates it, then the object.
        let k = match converted {
            true => {
                let at = Span::new(span.file, span.lo, span.lo);
                let callee = ast::Ident {
                    name: "String".into(),
                    span: at,
                };
                let call = E::Call {
                    callee: Box::new(synth(E::Ident(callee), at)),
                    type_args: vec![],
                    args: vec![lhs.clone()],
                    optional: false,
                };
                self.expr(&synth(call, lhs.span), None, Want::Move)
            }
            false => self.expr(lhs, None, Want::Borrow),
        };
        Some(self.with_temp("<key>", k, lhs.span, span, |cx, k| {
            let o = cx.expr(rhs, None, Want::Borrow);
            cx.with_temp("<object>", o, rhs.span, span, |cx, o| {
                if let (true, Some(any)) =
                    (members.iter().any(|&m| cx.may_gain_keys(m)), cx.any_ty())
                {
                    // The object itself tells: a view may have added any key.
                    let o = cx.expr(o, None, Want::Borrow);
                    let o = cx.share_if_place(o);
                    let o = cx.coerce(o, any);
                    let k = cx.expr(k, None, Want::Borrow);
                    return cx.any_has(o, k, span, span);
                }
                // A typed proxy, or a view of an object with more keys, answers itself.
                if let Some(h) = cx.proxy_in(k, o, span) {
                    return h;
                }
                let test = key_test(k, o, &always, &tested, span);
                let b = cx.cx.ty.bool_;
                let test = cx.expr(&test, Some(b), Want::Move);
                if !cx.may_keep_keys(t) {
                    return test;
                }
                // A key the type lacks too, of an object converted from an `any`.
                let o = cx.expr(o, None, Want::Borrow);
                let k = cx.expr(k, None, Want::Borrow);
                cx.intrinsic(hir::Intrinsic::KeptKey, vec![o, k, test], b, span)
            })
        }))
    }

    /// Is `t` an object type whose objects may keep keys it lacks (`crate::extra_keys`), so far as
    /// the type tells?
    pub(super) fn may_keep_keys(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => crate::extra_keys::may_get_keys(self.cx, *d),
            TyKind::Dyn(i, _) => self.cx.iface(*i).is_some_and(|x| x.methods.is_empty()),
            _ => false,
        }
    }

    /// Is `t` an interface with methods in a program where a write through a cast adds a field to
    /// an object (`Views::extends`, #5791, #5159), or a class one adds a field to an instance of (#7208), or of
    /// one that extends it?
    /// One of its objects may have a key no type of the interface's, or the class, declares.
    pub(super) fn may_gain_keys(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Dyn(i, _) => {
                let own = (self.cx.iface(*i))
                    .is_some_and(|x| !x.methods.is_empty() && !self.cx.scopes[x.module].is_std);
                own && crate::view_refusal::early::extends(
                    self.cx,
                    "mark: views asked: gained keys",
                )
            }
            TyKind::Adt(d, _) => self.cx.may_be_given_keys(*d),
            _ => false,
        }
    }

    /// The names a value of type `t` may have as members: `Object.prototype`'s, its type's,
    /// and those of the types its value may hold (a class's subclasses; the classes, object
    /// types and interfaces an interface value may hold). `None` for another type, or one of
    /// std's (but an interface whose values only the program makes, `in_std_types`).
    fn key_in_names(&mut self, t: TyId) -> Option<Vec<String>> {
        let mut names: Vec<String> = OBJECT_PROTOTYPE.iter().map(|s| s.to_string()).collect();
        let mut adts = vec![];
        match self.cx.ty.kind(t).clone() {
            TyKind::Adt(d, _) => {
                let a = self.cx.adt(d)?;
                if a.kind != AdtKind::Anon && self.cx.scopes[a.module].is_std {
                    return None;
                }
                adts.push(d);
                adts.extend(self.class_subclasses(t).unwrap_or_default());
            }
            TyKind::Dyn(i, _) => {
                let x = self.cx.iface(i)?;
                if self.cx.scopes[x.module].is_std && !self.program_valued_iface(i) {
                    return None;
                }
                iface_names(self.cx, i, &mut names);
                for d in self.cx.types_asked(Question::Implementers(i)) {
                    if let Some(x) = self.cx.iface(d) {
                        // Not one the program makes no value of (`crate::never_made`).
                        if !self.cx.scopes[x.module].is_std
                            && self.cx.iface_extends_def(d, i, 0)
                            && !self.cx.never_made(d)
                        {
                            iface_names(self.cx, d, &mut names);
                        }
                        continue;
                    }
                    let Some(a) = self.cx.adt(d) else { continue };
                    if self.cx.scopes[a.module].is_std {
                        continue;
                    }
                    let held = match a.kind {
                        AdtKind::Class => self.holds_class(d, i),
                        _ => self.implements(d, i),
                    };
                    if held {
                        adts.push(d);
                    }
                }
            }
            _ => return None,
        }
        for d in adts {
            adt_names(self.cx, d, &mut names);
        }
        names.sort_unstable();
        names.dedup();
        Some(names)
    }
}

/// The instance members of class or object type `d` and its base classes.
fn adt_names(cx: &crate::ctx::Ctx, d: DefId, out: &mut Vec<String>) {
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(a) = cur.and_then(|c| cx.adt(c)) else {
            return;
        };
        out.extend(a.fields.iter().map(|f| f.name.clone()));
        let methods = a
            .methods
            .iter()
            .filter(|(k, m)| !m.is_static && !k.starts_with("static "));
        out.extend(methods.map(|(k, _)| crate::defs::key_member_name(k).to_string()));
        cur = a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        });
    }
}

/// The members of interface `d`, the inherited ones too (its tables are flattened).
fn iface_names(cx: &crate::ctx::Ctx, d: DefId, out: &mut Vec<String>) {
    let Some(x) = cx.iface(d) else { return };
    out.extend(x.fields.iter().map(|f| f.name.clone()));
    out.extend(
        x.methods
            .iter()
            .map(|m| crate::defs::key_member_name(&m.name).to_string()),
    );
}

/// `k === "a" ? "a" in o : … : k === "x" || k === "y" || …`: each name of `tested` answered
/// as its literal key, then whether `k` is one of the names in `always`.
fn key_test(
    k: &ast::Expr,
    o: &ast::Expr,
    always: &[String],
    tested: &[String],
    span: Span,
) -> ast::Expr {
    let at = Span::new(span.file, span.lo, span.lo);
    let mk = |kind| synth(kind, at);
    let lit = |n: &str| mk(E::Lit(ast::Lit::Str(n.to_string())));
    let bin = |op, l, r| {
        mk(E::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        })
    };
    let is = |n: &str| bin(B::StrictEq, k.clone(), lit(n));
    let mut out = mk(E::Lit(ast::Lit::Bool(false)));
    for n in always.iter().rev() {
        out = match out.kind {
            E::Lit(ast::Lit::Bool(false)) => is(n),
            _ => bin(B::Or, is(n), out),
        };
    }
    for n in tested.iter().rev() {
        out = mk(E::Cond {
            cond: Box::new(is(n)),
            // In parentheses: a bare literal without a node id is a destructuring default's
            // presence test (`key_in`).
            then: Box::new(bin(B::In, mk(E::Paren(Box::new(lit(n)))), o.clone())),
            els: Box::new(out),
        });
    }
    out
}

fn synth(kind: E, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}
