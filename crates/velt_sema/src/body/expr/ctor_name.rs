//! `x.constructor.name` and `x.constructor?.name` of an `any`, `object` or `Function` `x`
//! (issues #924, #926): the name of the constructor of the value held, as JavaScript gives it.
//! A class instance gives its class's name (a subclass's when it was converted through its
//! base); an object literal or a record `"Object"`, an array `"Array"`, a primitive its
//! wrapper's name (`"Number"`); the hook `anyCtorName` answers what is not a class
//! instance. A class instance reads it the same way, as `(x as object).constructor.name`
//! (#4120): a value of a class type, a cast to one or a type parameter bounded by one, as a path
//! or any other expression (`new C()`, a call, an element: checked once into a hidden local); a
//! union of classes and an interface's value by the class held. A class no class extends gives its
//! name as a constant, as an array gives `"Array"`. A type parameter known to be an object
//! (`T & object`, `T extends object`) reads it at run time too. `x.constructor` of these is the
//! class's object (`ctor_objects.rs`), as `(x as object).constructor`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::setters::synth;
use crate::any::Dynamic;
use crate::body::{FnCx, LocalKind, Want};
use crate::defs::Bound;
use crate::hir::{self, AdtKind, DefId, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::units::asked::Question;

/// The standard library's classes whose instances JavaScript gives a constructor of the same
/// name.
const STD_CTORS: &[&str] = &[
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "Date",
    "RegExp",
    "Promise",
    "URL",
    "URLSearchParams",
    "TextEncoder",
    "TextDecoder",
    "ArrayBuffer",
    "DataView",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float32Array",
    "Float64Array",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "EvalError",
    "URIError",
    "AggregateError",
];

impl FnCx<'_, '_> {
    /// `X.constructor.name` / `X.constructor?.name` where `X` is an `any`, `object`,
    /// `Function` or class instance (`None`: another member read, checked as usual).
    pub(crate) fn ctor_name_read(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "name" {
            return None;
        }
        let ast::ExprKind::Member {
            object: inner,
            prop: ctor,
            optional: false,
        } = &strip(object).kind
        else {
            return None;
        };
        if ctor.name != "constructor" {
            return None;
        }
        // Another expression than a path (`new C()`, a call, an element) is checked once, held in
        // a hidden local, and read as that path: its type then decides as a path's does.
        if !super::method_value::is_path(inner)
            && !matches!(strip(inner).kind, ast::ExprKind::Cast { .. })
        {
            return Some(self.ctor_read_of_held(inner, ctor, Some(prop), span));
        }
        // A class instance reads its constructor's name as an `object` does (`x as object`):
        // its class's, a subclass's when it holds one (a type parameter's by its class bound);
        // a class no class extends, and an array, have a constant one.
        let as_object;
        let inner = match self.ctor_receiver(inner) {
            true => inner,
            false => match self.typed_receiver(inner) {
                Receiver::Constant(name) => {
                    let s = self.expr(inner, None, Want::Borrow);
                    if self.cx.ty.is_bottom(s.ty) {
                        return Some(self.bottom_operand(vec![], s, span));
                    }
                    let stmt = hir::Stmt {
                        kind: hir::StmtKind::Expr(s),
                        span: inner.span,
                    };
                    let lit = self.str_lit(&name, span);
                    return Some(self.with_lets(vec![stmt], lit));
                }
                Receiver::Family(names) => {
                    let s = self.expr(inner, None, Want::Borrow);
                    return Some(match self.cx.ty.is_bottom(s.ty) {
                        true => self.bottom_operand(vec![], s, span),
                        false => self.family_ctor_name(s, names, span),
                    });
                }
                Receiver::Dynamic => {
                    as_object = cast_expr(inner, "object");
                    &as_object
                }
                Receiver::Other => return None,
            },
        };
        let s = self.expr(inner, None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return Some(self.bottom_operand(vec![], s, span));
        }
        Some(self.dynamic_ctor_name(s, span))
    }

    /// Is `e` (checked an extra time when it is a path) an `any`, `object` or `Function`? A
    /// cast is answered by its written type.
    fn ctor_receiver(&mut self, e: &ast::Expr) -> bool {
        let e = strip(e);
        let t = match &e.kind {
            ast::ExprKind::Cast { ty, .. } => {
                // Resolved again where the cast is checked: its errors are reported there.
                let mark = self.cx.diags.len();
                let t = self.resolve(ty);
                self.cx.diags.truncate(mark);
                Some(t)
            }
            _ => self.peek_ty(e),
        };
        t.is_some_and(|t| {
            matches!(
                self.cx.dynamic(t),
                Some(Dynamic::Any | Dynamic::Object | Dynamic::Function)
            )
        })
    }

    /// `inner.constructor` (`ctor` its name), or `inner.constructor.name` with `prop`, for an
    /// `inner` that is no path: `inner` checked once into a hidden local, then the read of that
    /// local's.
    fn ctor_read_of_held(
        &mut self,
        inner: &ast::Expr,
        ctor: &ast::Ident,
        prop: Option<&ast::Ident>,
        span: Span,
    ) -> hir::Expr {
        self.push_scope_until(span.hi);
        let held = self.expr(inner, None, Want::Move);
        let name = ast::Ident {
            name: "<receiver>".into(),
            span: inner.span,
        };
        let local = self.declare_local(&name, held.ty, LocalKind::Const);
        let init = hir::Stmt {
            kind: hir::StmtKind::Let {
                local,
                init: Some(held),
            },
            span: inner.span,
        };
        let member = |object: ast::Expr, prop: &ast::Ident| {
            let kind = ast::ExprKind::Member {
                object: Box::new(object),
                prop: prop.clone(),
                optional: false,
            };
            synth(kind, span)
        };
        let path = synth(ast::ExprKind::Ident(name), inner.span);
        let read = match prop {
            Some(prop) => member(member(path, ctor), prop),
            None => member(path, ctor),
        };
        let value = self.expr(&read, None, Want::Borrow);
        self.pop_scope();
        self.with_lets(vec![init], value)
    }

    /// `X.constructor` as a value where `X` is a class instance, a union of classes, an
    /// interface's value or an array (`None`: another member read, checked as usual): the
    /// object of the class it holds, as `(X as object).constructor` (`ctor_objects.rs`), typed
    /// `any`. `x.constructor === C`, `typeof` and `.name` then read it as in Node.
    /// `X?.constructor` (`optional`) of one that may be missing is that of `X as any`.
    pub(crate) fn ctor_value_read(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "constructor" || self.ctor_receiver(object) {
            return None;
        }
        if optional && super::method_value::is_path(object) {
            let present = (self.ctor_receiver_ty(object)).and_then(|t| self.cx.ty.opt_payload(t));
            if let Some(t) = present {
                if matches!(self.receiver_of(t, 0), Receiver::Other)
                    || self.local_class_held(t, 0).is_some()
                {
                    return None;
                }
                let kind = ast::ExprKind::Member {
                    object: Box::new(cast_expr(object, "any")),
                    prop: prop.clone(),
                    optional,
                };
                return Some(self.expr(&synth(kind, span), None, Want::Move));
            }
        }
        if !super::method_value::is_path(object)
            && !matches!(strip(object).kind, ast::ExprKind::Cast { .. })
        {
            // Held once, if its type turns out to be none of these: a member read of the hidden
            // local then reports what it reports for the expression.
            return Some(self.ctor_read_of_held(object, prop, None, span));
        }
        if matches!(self.typed_receiver(object), Receiver::Other) {
            return None;
        }
        // The object of a class declared in a function: JavaScript makes another class each
        // time its declaration runs, which no one value stands for (as `ctor_objects.rs`).
        if let Some(c) = (self.ctor_receiver_ty(object)).and_then(|t| self.local_class_held(t, 0)) {
            let name = self.cx.adt(c).map_or(String::new(), |a| a.name.clone());
            self.cx.error(
                Diagnostic::error(
                    format!("`constructor` of a value that may hold an instance of class `{name}`, declared in a function or a block, can't be read as a value yet"),
                    span,
                )
                .with_note("JavaScript makes another class each time its declaration runs, which one value can't stand for (#926)")
                .with_note("declare the class at the top level of the module, or read `constructor.name`"),
            );
            return Some(self.error_expr(span));
        }
        let s = self.expr(&cast_expr(object, "object"), None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return Some(self.bottom_operand(vec![], s, span));
        }
        Some(match self.dynamic_constructor(s, span) {
            Ok(h) | Err(h) => h,
        })
    }

    /// How `e` (a path or a cast) reads its constructor's name: a class's instance (of a class
    /// type, a cast to one, or a type parameter bounded by one), a union of them or an
    /// interface's value by its class, at run time; a class no class extends, or an array, by a
    /// constant. A path is peeked at, a cast answered by its written type.
    fn typed_receiver(&mut self, e: &ast::Expr) -> Receiver {
        match self.ctor_receiver_ty(e) {
            Some(t) => self.receiver_of(t, 0),
            None => Receiver::Other,
        }
    }

    /// The union bounding type parameter `t` (`A | B` for `T extends A | B`) when it has no
    /// interface bounds.
    pub(crate) fn union_bound(&mut self, t: TyId) -> Option<TyId> {
        let hir::TyKind::Param(p) = *self.cx.ty.kind(t) else {
            return None;
        };
        if self.bounds.get(p as usize).is_some_and(|b| !b.is_empty()) {
            return None;
        }
        let c = self.cx.constraint_of(p)?;
        self.cx.union_members(c).is_some().then_some(c)
    }

    /// The type of receiver `e` (a path or a cast) without checking it: a path's, peeked at,
    /// or the type a cast writes.
    fn ctor_receiver_ty(&mut self, e: &ast::Expr) -> Option<TyId> {
        let e = strip(e);
        match &e.kind {
            ast::ExprKind::Cast { ty, .. } => {
                // Resolved again where the cast is checked: its errors are reported there.
                let mark = self.cx.diags.len();
                let t = self.resolve(ty);
                self.cx.diags.truncate(mark);
                Some(t)
            }
            _ => self.peek_ty(e),
        }
    }

    /// [`Self::typed_receiver`] of type `t` (`depth`: of nested unions).
    fn receiver_of(&mut self, t: TyId, depth: u32) -> Receiver {
        // A type parameter bounded by a union (`T extends A | B`) reads as a value of that
        // union does: by its value's class at run time.
        if let Some(u) = self.union_bound(t).filter(|_| depth < 8) {
            return match self.receiver_of(u, depth + 1) {
                Receiver::Other => Receiver::Other,
                _ => Receiver::Dynamic,
            };
        }
        if let Some(names) = self.family_names(t) {
            return Receiver::Family(names);
        }
        let t = self.class_bound(t).unwrap_or(t);
        if self.object_param(t) {
            return Receiver::Dynamic;
        }
        if let Some((c, _)) = self.cx.class_of(t) {
            return match (self.extended(c), self.class_ctor_name(c)) {
                (false, Some(name)) => Receiver::Constant(name),
                _ => Receiver::Dynamic,
            };
        }
        match self.cx.ty.kind(t) {
            hir::TyKind::Array(_) => return Receiver::Constant("Array".to_string()),
            hir::TyKind::Dyn(..) if self.cx.dynamic(t).is_none() => return Receiver::Dynamic,
            _ => {}
        }
        match self.cx.union_members(t) {
            Some(members) if depth < 8 => {
                let each = members
                    .into_iter()
                    .all(|m| !matches!(self.receiver_of(m, depth + 1), Receiver::Other));
                match each {
                    true => Receiver::Dynamic,
                    false => Receiver::Other,
                }
            }
            _ => Receiver::Other,
        }
    }

    /// Is `t` a type parameter known only to be an object: `T extends object`, or an intersection
    /// of type parameters and `object` (`T & object`)? A part that is an object type may declare a
    /// `constructor` of its own.
    fn object_param(&self, t: TyId) -> bool {
        let object = |t: TyId| self.cx.dynamic(t) == Some(Dynamic::Object);
        let open = |t: TyId| matches!(self.cx.ty.kind(t), hir::TyKind::Param(_));
        match self.cx.ty.kind(t) {
            hir::TyKind::Param(p) => (self.bounds.get(*p as usize)).is_some_and(|bounds| {
                let of_object = |b: &Bound| self.cx.any.is_some_and(|d| d.object == b.iface);
                !bounds.is_empty() && bounds.iter().all(of_object)
            }),
            hir::TyKind::Op(hir::TyOp::Intersect, parts) => {
                parts.iter().all(|&p| open(p) || object(p))
                    && parts.iter().any(|&p| object(p) || self.object_param(p))
            }
            _ => false,
        }
    }

    /// A class declared in a function (`declared_in_fn`) of which a value of type `t` may hold
    /// an instance: its class or one below it, a union member's, an interface's implementation's.
    fn local_class_held(&mut self, t: TyId, depth: u32) -> Option<DefId> {
        if depth > 8 {
            return None;
        }
        if let Some(u) = self.union_bound(t) {
            return self.local_class_held(u, depth + 1);
        }
        let t = self.class_bound(t).unwrap_or(t);
        let classes: Vec<DefId> = match (self.cx.class_of(t), self.cx.ty.kind(t).clone()) {
            (Some((c, _)), _) => vec![c],
            (None, hir::TyKind::Dyn(i, _)) => {
                (self.cx.impls_asked(Question::Implementers(i)).iter())
                    .filter(|m| m.iface == i)
                    .filter_map(|m| self.cx.class_of(m.ty).map(|(c, _)| c))
                    .collect()
            }
            _ => {
                let members = self.cx.union_members(t).unwrap_or_default();
                return members
                    .into_iter()
                    .find_map(|m| self.local_class_held(m, depth + 1));
            }
        };
        let n = self.cx.info.len() as u32;
        (0..n).map(DefId).find(|&d| {
            self.declared_in_fn(d) && classes.iter().any(|&c| self.class_at_or_below(d, c))
        })
    }

    /// Is class `d` class `c` or a class below it?
    fn class_at_or_below(&self, d: DefId, c: DefId) -> bool {
        let mut at = Some(d);
        for _ in 0..64 {
            let Some(x) = at else {
                return false;
            };
            if x == c {
                return true;
            }
            at = (self.cx.adt(x))
                .and_then(|a| a.base)
                .and_then(|b| self.cx.class_of(b))
                .map(|(b, _)| b);
        }
        false
    }

    /// Does a class extend class `c`?
    fn extended(&self, c: DefId) -> bool {
        (self
            .cx
            .classes_asked(Question::Subclasses(c))
            .iter()
            .copied())
        .any(|d| {
            self.cx
                .adt(d)
                .and_then(|a| a.base)
                .and_then(|b| self.cx.class_of(b))
                .is_some_and(|(b, _)| b == c)
        })
    }

    /// The classes below class type `t`, a class before its bases, then `t`'s own, each with its
    /// constructor's name, where `t` has subclasses and they are few. `None` in a program with
    /// `Proxy` too: a value of type `t` may be one.
    fn family_names(&mut self, t: TyId) -> Option<Vec<(DefId, String)>> {
        const FEW: usize = 8;
        if self.uses_proxy() {
            return None;
        }
        let (own, _) = self.cx.class_of(t)?;
        let classes = self.class_subclasses(t).filter(|c| c.len() <= FEW)?;
        (classes.into_iter().chain([own]))
            .map(|c| Some((c, self.class_ctor_name(c)?)))
            .collect()
    }

    /// The constructor's name of the class instance `s`, whose class is one of `names`
    /// ([`Self::family_names`]): written in place, as it doesn't grow with the program, which
    /// then may need no dispatch at all.
    fn family_ctor_name(
        &mut self,
        s: hir::Expr,
        names: Vec<(DefId, String)>,
        span: Span,
    ) -> hir::Expr {
        let (sty, last) = (s.ty, names.len() - 1);
        let mut arms = vec![];
        for (i, (c, name)) in names.into_iter().enumerate() {
            let pat = match i == last {
                true => hir::PatKind::Wildcard,
                false => hir::PatKind::InstanceOf(c),
            };
            arms.push(hir::Arm {
                pat: self.pat(pat, sty, span),
                guard: None,
                body: self.str_lit(&name, span),
            });
        }
        let scrutinee = Box::new(s);
        let str_ = self.cx.ty.str_;
        self.mk(hir::ExprKind::Match { scrutinee, arms }, str_, span)
    }

    /// The constructor's name of the value of the dynamic `s`, by its class: the hook
    /// `anyConstructorName`, which reads it from the class's table, or calls the function whose body
    /// (the same read) is the dispatch over the program's classes.
    fn dynamic_ctor_name(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        if !self.in_hook(velt_common::std_hook!(any_constructor_name_by_class)) {
            return self.in_one_body(s, str_, span, |v| {
                hooks::any_constructor_name(ty::Any::of(v))
            });
        }
        self.dynamic_class_match(
            s,
            str_,
            |v| hooks::any_ctor_name(ty::Any::of(v)),
            |lw, c, _| match lw.class_ctor_name(c) {
                Some(n) => lw.str_lit(&n, span),
                None => {
                    let name = lw.cx.adt(c).map_or(String::new(), |a| a.name.clone());
                    let lit = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span);
                    hooks::any_ctor_name_unsupported(ty::Str::of(lit)).check(lw, span)
                }
            },
            span,
        )
    }

    /// The name JavaScript gives the constructor of class `c`'s instances (`None`: a class of
    /// the standard library Velt has no JavaScript name for).
    pub(super) fn class_ctor_name(&mut self, c: DefId) -> Option<String> {
        let a = self.cx.adt(c)?;
        if a.kind != AdtKind::Class {
            return None;
        }
        let name = a.name.clone();
        if !self.cx.scopes[a.module].is_std {
            return Some(name.rsplit('.').next().unwrap_or(&name).to_string());
        }
        if self.record_def(c) {
            return Some("Object".to_string());
        }
        STD_CTORS.contains(&name.as_str()).then_some(name)
    }

    /// Is `c` the prelude's `Record`?
    fn record_def(&self, c: DefId) -> bool {
        self.cx.prelude_adt("Record") == Some(c)
    }
}

/// How a typed receiver reads `constructor.name` ([`FnCx::typed_receiver`]).
enum Receiver {
    Constant(String),
    /// One of these classes' names, by the class of the instance.
    Family(Vec<(DefId, String)>),
    Dynamic,
    Other,
}

/// `(e as ty)`, `ty` a type's name.
fn cast_expr(e: &ast::Expr, ty: &str) -> ast::Expr {
    let ty = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: ty.into(),
                span: e.span,
            }],
            args: vec![],
        },
        span: e.span,
    };
    let kind = ast::ExprKind::Cast {
        expr: Box::new(e.clone()),
        ty: Box::new(ty),
    };
    synth(kind, e.span)
}

/// `e` without parentheses.
fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip(inner),
        _ => e,
    }
}
