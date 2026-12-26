//! Prototypes as values (object_builtins.rs): `Object.getPrototypeOf(v)`, `Object.prototype` and
//! `C.prototype` are `ObjectPrototype`s (std/prelude/object_prototype.velt) naming the prototype by a tag,
//! which `===` compares (`prototypeSame`, called from `binary`), and which print, convert to a
//! string and to JSON as Node does. A record made by `Object.create(null)` has none (`null`,
//! tested at run time), a class with subclasses the one of the class it holds.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::global_this::global_spelling;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, PatKind as P, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// A prototype Velt names: what tells it apart, and what `console.log`, `String` and
/// `JSON.stringify` make of it, as in Node.
struct Proto {
    tag: String,
    shown: String,
    text: String,
    array: bool,
    /// The prototype of this one; `None` for `Object.prototype`.
    base: Option<Box<Proto>>,
}

impl Proto {
    /// One whose own prototype is `Object.prototype`.
    fn new(tag: &str, shown: &str, text: &str) -> Proto {
        Proto {
            tag: tag.to_string(),
            shown: shown.to_string(),
            text: text.to_string(),
            array: false,
            base: Some(Box::new(Proto::object())),
        }
    }

    /// `Object.prototype`.
    fn object() -> Proto {
        Proto {
            tag: "Object".to_string(),
            shown: "[Object: null prototype] {}".to_string(),
            text: "[object Object]".to_string(),
            array: false,
            base: None,
        }
    }

    /// The prototype of a built-in collection, by its class name (`Map`, `Set`, ...).
    fn builtin(name: &str) -> Option<Proto> {
        Some(match name {
            "Array" => Proto {
                array: true,
                ..Proto::new("Array", "Object(0) []", "")
            },
            "Map" | "Set" | "WeakMap" | "WeakSet" | "Promise" => Proto::new(
                name,
                &format!("Object [{name}] {{}}"),
                &format!("[object {name}]"),
            ),
            _ => return None,
        })
    }
}

/// How the prototype of a value of one type is found.
enum ProtoOf {
    /// Known from the type.
    Static(Proto),
    /// A class with subclasses, or an interface value: tested against these classes (deepest
    /// first), then the static type's own prototype (if a class).
    Classes(Vec<DefId>, Option<Proto>),
}

impl FnCx<'_, '_> {
    /// `X.prototype` or `X.prototype.m` read (`None`: another member read).
    pub(crate) fn prototype_read(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        if optional {
            return None;
        }
        match &object.kind {
            ast::ExprKind::Ident(id) if prop.name == "prototype" => self.prototype_member(id, span),
            _ => self.prototype_method_value(object, prop, span),
        }
    }

    /// `Object.getPrototypeOf(v)`.
    pub(super) fn get_prototype_of(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let [v] = args else {
            return self.arity_error("Object.getPrototypeOf", 1, args, span);
        };
        let s = self.expr(v, None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return self.bottom_operand(vec![], s, span);
        }
        let Some(proto_ty) = self.prototype_ty(span) else {
            return self.error_expr(span);
        };
        let ret = self.cx.ty.option(proto_ty);
        let sty = s.ty;
        let dynamic = self.spreads_dynamic(sty) || self.cx.dynamic(sty).is_some();
        if dynamic && self.cx.ty.opt_payload(sty).is_none() {
            return self.any_prototype_of(s, ret, span);
        }
        if self.cx.ty.opt_payload(sty).is_some() {
            let tn = self.cx.display(sty);
            self.cx.error(
                Diagnostic::error(
                    format!("`Object.getPrototypeOf` of a `{tn}` is not supported yet"),
                    v.span,
                )
                .with_note("test for `null` first (Node throws a `TypeError` for `null`)"),
            );
            return self.error_expr(span);
        }
        let members = self.cx.union_members(sty);
        let parts = members.clone().unwrap_or_else(|| vec![sty]);
        let mut found = vec![];
        for t in &parts {
            match self.proto_of(*t) {
                Some(p) => found.push(p),
                None => {
                    let tn = self.cx.display(*t);
                    self.cx.error(
                        Diagnostic::error(
                            format!("`Object.getPrototypeOf` of a `{tn}` is not supported yet"),
                            v.span,
                        )
                        .with_note("Velt names the prototypes of objects, records, class instances, arrays, `Map`, `Set`, `WeakMap`, `WeakSet` and promises"),
                    );
                    return self.error_expr(span);
                }
            }
        }
        if members.is_some() {
            // A union: one arm per member (a member that needs a test of its own is bound).
            let def = self.cx.union_def(sty).map(|(d, _)| d);
            let Some(def) = def else {
                return self.error_expr(span);
            };
            let mut arms = vec![];
            for (v, (t, p)) in parts.iter().zip(found).enumerate() {
                let l = self.new_local(
                    &format!("<proto@{}:{v}>", span.lo),
                    *t,
                    false,
                    span,
                    crate::body::LocalKind::Temp,
                );
                let mode = match self.cx.is_copy(*t) {
                    true => hir::UseMode::Copy,
                    false => hir::UseMode::Borrow,
                };
                let inner = self.pat(P::Binding(l, mode), *t, span);
                let pat = self.pat(
                    P::Variant {
                        def,
                        variant: v as u32,
                        args: vec![inner],
                    },
                    sty,
                    span,
                );
                let body = self.proto_value(l, *t, p, ret, span);
                arms.push(hir::Arm {
                    pat,
                    guard: None,
                    body,
                });
            }
            let kind = H::Match {
                scrutinee: Box::new(s),
                arms,
            };
            return self.mk(kind, ret, span);
        }
        let p = found.pop().expect("ICE: one prototype");
        let (l, mode) = self.option_binding(&s, sty, "<proto>", false);
        let body = self.proto_value(l, sty, p, ret, span);
        let pat = self.pat(P::Binding(l, mode), sty, span);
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

    /// `Object.getPrototypeOf(v)` of an `any`, `unknown` or `object` `v` (of type `ret`): a call of
    /// the hook `anyPrototypeOf`, whose own body alone holds the test of the program's classes
    /// ([`Self::dynamic_prototype`]). Written out at each call, it was a few hundred arms, 160 KB of
    /// code in a large program (#7066).
    fn any_prototype_of(&mut self, s: hir::Expr, ret: TyId, span: Span) -> hir::Expr {
        let hook = self.cx.prelude_fn(velt_common::std_hook!(any_prototype_of));
        if hook.is_none() || self.body_def == hook {
            return self.dynamic_prototype(s, ret, span);
        }
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        let s = match s.ty == any {
            true => s,
            false => {
                let s = self.share_if_place(s);
                self.dynamic_operand(s, any)
            }
        };
        hooks::any_prototype_of(ty::Any::of(s)).emit(self, ret, span)
    }

    /// `Object.getPrototypeOf(v)` in the hook `anyPrototypeOf` (`v` of type `any`, the result of type `ret`): its
    /// class's prototype, a record's (`null` when made by `Object.create(null)`), else the
    /// prelude's `anyPrototype(v)`. The prototype of a class Velt doesn't name (std's `Date`)
    /// compares with others, and stops with a `TypeError` where it is shown.
    fn dynamic_prototype(&mut self, s: hir::Expr, ret: TyId, span: Span) -> hir::Expr {
        let record = self.cx.prelude_adt("Record");
        let proto = self.cx.prelude_adt("ObjectPrototype");
        // A proxy's is its target's (`new Proxy(t, { getPrototypeOf })` is refused).
        let s = match self.uses_proxy() {
            true => {
                let (any, s) = (self.any_ty().unwrap_or(s.ty), self.share_if_place(s));
                let s = self.dynamic_operand(s, any);
                hooks::proxy_target_of(ty::Any::of(s)).emit(self, any, span)
            }
            false => s,
        };
        self.dynamic_class_match(
            s,
            ret,
            |v| hooks::any_prototype(ty::Any::of(v)),
            |lw, c, read| {
                if Some(c) == record {
                    return hooks::any_record_prototype(ty::Any::of(read)).check(lw, span);
                }
                if Some(c) == proto {
                    return hooks::any_prototype_base(ty::Any::of(read)).check(lw, span);
                }
                let p = lw.any_class_proto(c);
                lw.new_prototype(&p, ret, span)
            },
            span,
        )
    }

    /// How the prototype of a value of type `t` (not a union) is found (`None`: Velt doesn't
    /// name it).
    fn proto_of(&mut self, t: TyId) -> Option<ProtoOf> {
        match self.cx.ty.kind(t).clone() {
            TyKind::Array(_) => Some(ProtoOf::Static(Proto::builtin("Array")?)),
            TyKind::Promise(..) => Some(ProtoOf::Static(Proto::builtin("Promise")?)),
            TyKind::Dyn(i, _) => {
                let classes = self.iface_classes(i, t, Span::DUMMY)?;
                Some(ProtoOf::Classes(classes, None))
            }
            TyKind::Adt(d, _) => {
                let a = self.cx.adt(d)?;
                if a.kind == AdtKind::Anon {
                    return Some(ProtoOf::Static(Proto::object()));
                }
                if self.record_args(t).is_some() {
                    // A record made by `Object.create(null)` has none: tested at run time.
                    return Some(ProtoOf::Static(Proto::object()));
                }
                if a.kind != AdtKind::Class {
                    return None;
                }
                let own = self.class_proto(d)?;
                match self.class_subclasses(t) {
                    None => Some(ProtoOf::Static(own)),
                    Some(subs) => {
                        // Every subclass must have a prototype Velt names too.
                        for s in &subs {
                            self.class_proto(*s)?;
                        }
                        Some(ProtoOf::Classes(subs, Some(own)))
                    }
                }
            }
            _ => None,
        }
    }

    /// The prototype of class `d`'s instances (`None`: a standard library class Velt doesn't
    /// name, or a class extending one).
    fn class_proto(&mut self, d: DefId) -> Option<Proto> {
        let a = self.cx.adt(d)?;
        if self.cx.scopes[a.module].is_std {
            let name = a.name.clone();
            return Proto::builtin(&name)
                .filter(|_| self.cx.prelude_adt(&name) == Some(d) || name == "Set");
        }
        let base = a.base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
        let shown = match base {
            None => "{}".to_string(),
            Some(b) => {
                // A class extending a standard library class: not named yet.
                let ba = self.cx.adt(b)?;
                if self.cx.scopes[ba.module].is_std {
                    return None;
                }
                format!("{} {{}}", ba.name)
            }
        };
        let of = base.map(|b| Box::new(self.any_class_proto(b)));
        Some(Proto {
            base: of.or(Some(Box::new(Proto::object()))),
            ..Proto::new(&self.class_tag(d), &shown, "[object Object]")
        })
    }

    /// [`Self::class_proto`] of any class: one Velt doesn't name has no texts.
    fn any_class_proto(&mut self, d: DefId) -> Proto {
        if let Some(p) = self.class_proto(d) {
            return p;
        }
        let base = self.cx.adt(d).and_then(|a| a.base);
        let base = base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
        let mut p = Proto::new(&self.class_tag(d), "", "");
        if let Some(b) = base {
            p.base = Some(Box::new(self.any_class_proto(b)));
        }
        p
    }

    /// What tells the prototype of class `d` apart: where the class is written, not its `DefId`:
    /// std modules loaded earlier or later must not change the VIR. A std module by its path, the
    /// program's own by their order, which is one however std loads. Two classes at one place are
    /// the same class to `===` (no source rewrite copies a class under its own name).
    fn class_tag(&self, d: DefId) -> String {
        let Some(a) = self.cx.adt(d) else {
            return String::new();
        };
        let before = &self.cx.modules[..a.module.min(self.cx.modules.len())];
        let module = match self.cx.modules.get(a.module) {
            Some(m) if m.is_std => m.path.clone(),
            _ => before.iter().filter(|m| !m.is_std).count().to_string(),
        };
        format!("class#{module}:{}:{}", a.span.lo, a.name)
    }

    /// The prelude's `ObjectPrototype` type (`None`, reported: no prelude).
    fn prototype_ty(&mut self, span: Span) -> Option<TyId> {
        let Some(d) = self.cx.prelude_adt("ObjectPrototype") else {
            self.cx
                .err("prototypes need the prelude (std/prelude)", span);
            return None;
        };
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// `new ObjectPrototype(...)` for `p`, of type `ty` (`ObjectPrototype` or `| null`).
    fn new_prototype(&mut self, p: &Proto, ty: TyId, span: Span) -> hir::Expr {
        let e = prototype_new(p, span);
        self.expr(&e, Some(ty), Want::Move)
    }

    /// The prototype of the value bound to `l` (of type `t`), found as `how` says, as a value
    /// of type `ret`.
    fn proto_value(
        &mut self,
        l: hir::LocalId,
        t: TyId,
        how: ProtoOf,
        ret: TyId,
        span: Span,
    ) -> hir::Expr {
        match how {
            ProtoOf::Static(p) if self.record_args(t).is_some() => {
                // `r[RECORD_IS_NULL_PROTO]() ? null : Object.prototype`.
                let obj = self.mk(H::Local(l, hir::UseMode::Borrow), t, span);
                let test =
                    self.record_call(obj, velt_common::std_key!(record_is_null_proto), &[], span);
                let none = self.mk(H::Lit(hir::Lit::Null), ret, span);
                let some = self.new_prototype(&p, ret, span);
                self.mk(
                    H::If {
                        cond: Box::new(test),
                        then: Box::new(none),
                        els: Box::new(some),
                    },
                    ret,
                    span,
                )
            }
            ProtoOf::Static(p) => self.new_prototype(&p, ret, span),
            ProtoOf::Classes(classes, own) => {
                let mut arms = vec![];
                for c in classes {
                    let Some(p) = self.class_proto(c) else {
                        continue;
                    };
                    let body = self.new_prototype(&p, ret, span);
                    arms.push(hir::Arm {
                        pat: self.pat(P::InstanceOf(c), t, span),
                        guard: None,
                        body,
                    });
                }
                let last = match own {
                    Some(p) => self.new_prototype(&p, ret, span),
                    // An interface value holds an instance of one of the classes.
                    None => match arms.pop() {
                        Some(arm) => arm.body,
                        None => self.mk(H::Lit(hir::Lit::Null), ret, span),
                    },
                };
                arms.push(hir::Arm {
                    pat: self.pat(P::Wildcard, t, span),
                    guard: None,
                    body: last,
                });
                let obj = self.mk(H::Local(l, hir::UseMode::Borrow), t, span);
                let kind = H::Match {
                    scrutinee: Box::new(obj),
                    arms,
                };
                self.mk(kind, ret, span)
            }
        }
    }

    /// `X.prototype.m` read as a value (not called through `.call`): not supported yet
    /// (`None`: `object` is not `X.prototype`).
    pub(crate) fn prototype_method_value(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object: o,
            prop: p,
            optional: false,
        } = &object.kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(id) = &o.kind else {
            return None;
        };
        if p.name != "prototype" || self.is_local_name(&id.name) {
            return None;
        }
        let item = self.cx.lookup_item_at(self.module, &id.name, id.span);
        let known = match item {
            Some(Item::Def(d)) => self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class),
            None => matches!(global_spelling(&id.name), "Array" | "Promise"),
            _ => false,
        };
        if !known {
            return None;
        }
        if prop.name == "hasOwnProperty" && self.is_prelude_object(id) {
            // `const hasOwn = Object.prototype.hasOwnProperty; hasOwn.call(o, k)`: a prelude
            // object whose `call(o, k)` is `Object.hasOwn(o, k)`.
            let class = ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ast::Ident {
                        name: self
                            .proxy_op(velt_common::std_hook!(has_own_property))
                            .to_string(),
                        span: id.span,
                    }],
                    args: vec![],
                },
                span: id.span,
            };
            // Its `call` lists the keys through the value's descriptor.
            self.note_dyn_members();
            let new = synth(
                ast::ExprKind::New {
                    class,
                    args: vec![],
                },
                span,
            );
            return Some(self.expr(&new, None, crate::body::Want::Move));
        }
        let what = format!("{}.prototype.{}", global_spelling(&id.name), prop.name);
        let mut d = Diagnostic::error(format!("`{what}` as a value is not supported yet"), span);
        if global_spelling(&id.name) == "Object"
            && matches!(prop.name.as_str(), "hasOwnProperty" | "toString")
        {
            d = d.with_note(format!("call it directly: `{what}.call(o, ...)`"));
        }
        self.cx.error(d);
        Some(self.error_expr(span))
    }

    /// `X.prototype` as a value: `Object.prototype`, a class's, or a built-in collection's
    /// (`None`: `object` is not a name of one of them).
    pub(crate) fn prototype_member(&mut self, id: &ast::Ident, span: Span) -> Option<hir::Expr> {
        if self.is_local_name(&id.name) {
            return None;
        }
        let item = self.cx.lookup_item_at(self.module, &id.name, id.span);
        let proto = match item {
            Some(Item::Def(d)) if Some(d) == self.cx.prelude_adt("Object") => Some(Proto::object()),
            Some(Item::Def(d)) if self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class) => {
                self.class_proto(d)
            }
            None if matches!(global_spelling(&id.name), "Array" | "Promise") => {
                if global_spelling(&id.name) == "Array" {
                    self.note_array_prototype();
                }
                Proto::builtin(global_spelling(&id.name))
            }
            _ => return None,
        };
        let Some(proto) = proto else {
            self.cx.err(
                format!(
                    "`{}.prototype` is not supported yet",
                    global_spelling(&id.name)
                ),
                span,
            );
            return Some(self.error_expr(span));
        };
        let ty = self.prototype_ty(span)?;
        Some(self.new_prototype(&proto, ty, span))
    }

    /// Are values of types `l` and `r` both prototypes (or `null`), which `===` compares by the
    /// prototype they name ([`Self::prototype_eq`])?
    pub(crate) fn prototype_operands(&self, l: TyId, r: TyId) -> bool {
        let Some(d) = self.cx.prelude_adt("ObjectPrototype") else {
            return false;
        };
        let is_proto = |t: TyId| {
            let t = self.cx.ty.opt_payload(t).unwrap_or(t);
            matches!(self.cx.ty.kind(t), TyKind::Adt(x, _) if *x == d)
        };
        is_proto(l) && is_proto(r)
    }

    /// `a === b` (`negate`: `!==`) of two prototypes ([`Self::prototype_operands`]): whether
    /// they name the same prototype.
    pub(crate) fn prototype_eq(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        use velt_common::std_hooks::{hook_index, HOOKS};
        // std without them is an ICE (`hook_fn` reports a missing hook).
        let same = self.cx.hook_fn(&HOOKS[hook_index::prototype_same], span);
        let Some((d, _)) = self.cx.prelude_adt("ObjectPrototype").zip(same) else {
            if same.is_some() {
                self.cx
                    .err("ICE: the prelude without `ObjectPrototype`", span);
            }
            return self.error_expr(span);
        };
        let proto = self.cx.ty.intern(TyKind::Adt(d, vec![]));
        let opt = self.cx.ty.option(proto);
        let (l, r) = (self.coerce(l, opt), self.coerce(r, opt));
        let b = self.cx.ty.bool_;
        let (l, r) = (ty::OrNull::<ty::ObjectPrototype>::of(l), ty::OrNull::of(r));
        let call = (hooks::prototype_same(l, r).plain(self.cx, b, span))
            .unwrap_or_else(|| panic!("ICE: `prototypeSame` is gone"));
        self.negated(call, negate, span)
    }
}

/// `new ObjectPrototype(…)` of `p` and of the prototypes above it.
fn prototype_new(p: &Proto, span: Span) -> ast::Expr {
    let lit = |s: &str| synth(ast::ExprKind::Lit(ast::Lit::Str(s.to_string())), span);
    let base = match &p.base {
        Some(b) => prototype_new(b, span),
        None => synth(ast::ExprKind::Lit(ast::Lit::Null), span),
    };
    synth(
        ast::ExprKind::New {
            class: ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ast::Ident {
                        name: "ObjectPrototype".to_string(),
                        span,
                    }],
                    args: vec![],
                },
                span,
            },
            args: vec![
                lit(&p.tag),
                lit(&p.shown),
                lit(&p.text),
                synth(ast::ExprKind::Lit(ast::Lit::Bool(p.array)), span),
                base,
            ],
        },
        span,
    )
}
