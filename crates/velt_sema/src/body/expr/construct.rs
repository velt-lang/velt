//! `new C(args)`: class instantiation (explicit or inferred type args; the constructor may be
//! inherited from a base class).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::ThrowSrc;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    pub(crate) fn new_expr(
        &mut self,
        class: &ast::TypeExpr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if let Some(c) = self.global_this_class(class) {
            return self.new_expr(&c, args, exp, span);
        }
        self.note_direct_handler(class, args);
        if let Some(h) = self.new_through_value(class, args, span) {
            self.note_new_through_value();
            return h;
        }
        if let Some(c) = self.proxy_class_name(class) {
            if self.proxy_of_written_struct(class) {
                self.check_args_loose(args);
                return self.proxy_of_struct(span);
            }
            return self.new_expr(&c, args, exp, span);
        }
        if let Some(h) = self.proxy_new_any(class, args, span) {
            return h;
        }
        if let Some(h) = self.mutex_new(class, args, exp, span) {
            return h;
        }
        if let Some(h) = self.promise_new(class, args, exp, span) {
            return h;
        }
        if self.bare_new_array(class, span) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let Some((d, slots)) = self.class_name(class) else {
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let targs = match &class.kind {
            ast::TypeExprKind::Named { args: targs, .. } => Some(&targs[..]),
            _ => None,
        };
        // `new NativeCallback<F>(closure)` (velt/ffi, #2187 step 5).
        if let Some(h) = self.native_callback_new(d, targs, args, span) {
            return h;
        }
        self.new_class(d, slots, (class.span, targs), args, exp, span)
    }

    /// `new C(args)` of the class `d` (`slots`: its explicit type arguments, `written` the
    /// span of the class's name and the type arguments written after it, `None` for a class
    /// the program doesn't name there: `body::expr::species`).
    pub(crate) fn new_class(
        &mut self,
        d: DefId,
        mut slots: Vec<Option<TyId>>,
        written: (Span, Option<&[ast::TypeExpr]>),
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let (class_span, targs) = written;
        if self.cx.is_generator_class(d) && !self.cx.scopes[self.module].is_std {
            let fix = match Some(d) == self.cx.generator_class() {
                true => "write a generator function (`function* f(): Generator<T> { ... }`) and call it",
                false => "write an async generator function (`async function* f(): AsyncGenerator<T> { ... }`) and call it",
            };
            self.cx.error(
                Diagnostic::error("generators cannot be created with `new`", span).with_note(fix),
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if let Some(a) = self.cx.adt(d).filter(|a| a.c_type) {
            let msg = format!(
                "`{0}` is a C type: it exists only behind a `Ptr<{0}>`, which C functions give",
                a.name
            );
            self.cx.error(Diagnostic::error(msg, class_span));
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if let Some(a) = self
            .cx
            .adt(d)
            .filter(|a| a.decl.get().is_some_and(|t| t.is_abstract))
        {
            let msg = format!(
                "cannot create an instance of abstract class `{}` (TypeScript's TS2511)",
                a.name
            );
            self.cx.error(Diagnostic::error(msg, class_span).with_note(
                "create an instance of a subclass that implements its abstract members",
            ));
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        self.cx.error_param_slots(d, &mut slots);
        let n = slots.len();
        let self_ty = crate::collect::self_type(self.cx, d, n);
        let ctor = self.cx.adt(d).and_then(|a| a.ctor);
        let cname = self.cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
        // The constructor's type args in terms of the class's params: an inherited constructor
        // takes those its declaring base class gets (`class D<U> extends B<U[]>`: `[U[]]`).
        let mut ctor_args = vec![];
        let (params, what) = match ctor {
            Some(c) => {
                self.check_ctor_access(c, class_span);
                let owner = self.cx.fn_info(c).owner.expect("ICE: ctor owner");
                let owner_ty = self.ancestor(self_ty, owner);
                let oargs = match self.cx.ty.kind(owner_ty) {
                    TyKind::Adt(_, a) => a.clone(),
                    _ => vec![],
                };
                crate::body::defaults::param_defaults(self.cx, c);
                let mut ps = self.cx.declared_params(c);
                for p in &mut ps {
                    p.ty = self.cx.subst(p.ty, &oargs);
                    // An inherited constructor's defaults are in its class's terms too
                    // (`class S extends Set<string>`: `values: T[] = []`, issue #1096).
                    if let Some(e) = p.default.as_mut().filter(|_| owner != d) {
                        crate::visit::map_expr_types(e, &mut |t| self.cx.subst(t, &oargs));
                        crate::body::defaults::inherited_default(self.cx, e, &oargs);
                    }
                }
                ctor_args = oargs;
                (ps, format!("the constructor of `{cname}`"))
            }
            None => (vec![], format!("class `{cname}` (it has no constructor)")),
        };
        let names = self
            .cx
            .adt(d)
            .map(|a| a.generics.clone())
            .unwrap_or_default();
        let c = Callable {
            what,
            params,
            ret: self_ty,
            slot_names: names.names,
            bounds: names.bounds,
            constraints: names.constraints,
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: ctor.is_some_and(|c| crate::body::defaults::has_rest(self.cx, c)),
            defaults: self.cx.adt_param_defaults(d),
            consts: names.consts,
        };
        self.collect_iterable_args = self.takes_iterable(d);
        self.weak_key_args = Some(d) == self.cx.prelude_adt("WeakRef");
        // A type bound an explicit type argument breaks is reported there (`tsc` TS2344).
        if let Some(targs) = targs {
            let spans = targs.iter().enumerate().map(|(i, t)| (i, t.span));
            self.explicit_type_spans = Some((span, spans.collect()));
        }
        self.holds_args(false);
        let ck = self.check_call(&c, slots, args, self.hint(exp), span);
        if !self.cx.scopes[self.module].is_std {
            // Also for a subclass, whose base class names the key type (`class Cache extends
            // WeakMap<K, V>`).
            if let Some((root, wname)) = self.cx.weak_root(ck.ret) {
                let key = match self.cx.ty.kind(root) {
                    TyKind::Adt(_, args) => args.first().copied(),
                    _ => None,
                };
                if key.is_some_and(|k| !self.weak_key_type(k, wname, span)) {
                    return self.error_expr(span);
                }
            }
        }
        if Some(d) == self.cx.prelude_adt("Record") && self.owner != Some(d) {
            let rec = self.cx.ty.intern(TyKind::Adt(d, ck.type_args.clone()));
            if !self.check_new_record(rec, span) {
                return self.error_expr(span);
            }
        }
        // `new` runs the constructor, which runs the field initializers of its class and the
        // classes above it, then those of the classes below the one declaring it.
        let owner = ctor.and_then(|c| self.cx.fn_info(c).owner);
        for s in self.class_default_throws(ck.ret, owner, span) {
            self.throw_src(s);
        }
        if let Some(c) = ctor {
            let targs = ctor_args
                .iter()
                .map(|&t| self.cx.subst(t, &ck.type_args))
                .collect();
            self.throw_src(ThrowSrc::Call(c, targs, span));
        }
        let kind = H::New {
            def: d,
            type_args: ck.type_args.into(),
            args: ck.args,
        };
        let h = self.mk(kind, ck.ret, span);
        let h = self.proxy_new(d, h, span);
        let h = match ctor {
            Some(c) => self.noting_regex_tables(h, c, args),
            None => h,
        };
        self.guarded_call(h, ck.guard)
    }

    /// Can `k` be the key type of a `WeakMap` or `WeakSet`, or a `WeakRef`'s target type
    /// (`class`: which)? JavaScript requires an object (TS2344 / TS2345 for a primitive); Velt
    /// takes class instances, object types, arrays, `object` and interface values. Reports the
    /// error if not.
    fn weak_key_type(&mut self, k: TyId, class: &str, span: Span) -> bool {
        let what = match class {
            "WeakRef" => "the target of a `WeakRef`",
            "WeakSet" => "a member of a `WeakSet`",
            _ => "a `WeakMap` key",
        };
        let primitive = match self.cx.ty.kind(k) {
            TyKind::Param(_) | TyKind::Error | TyKind::Array(_) => return true,
            // Classes, object types and field-only interfaces (which are object types).
            TyKind::Adt(d, _) => match self.cx.adt(*d) {
                Some(a) if a.kind != AdtKind::Struct || self.cx.field_only_of.contains_key(d) => {
                    return true
                }
                _ => false,
            },
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Literal(_)
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Option(..) => true,
            _ => false,
        };
        let tn = self.cx.display(k);
        match self.cx.dynamic(k) {
            // `object` (issue #926): the types converted to it become weak-capable; a value
            // that is not a counted object is checked where it is used (`TypeError`).
            Some(crate::any::Dynamic::Object) => return true,
            Some(crate::any::Dynamic::Function) => {
                self.cx.error(
                    Diagnostic::error(
                        format!("`{tn}` as {what} is not supported yet (#926)"),
                        span,
                    )
                    .with_note("use `object`, or the class or object type of the values it holds"),
                );
                return false;
            }
            // An interface value: keyed by the object it holds (velt_vir weak_object.rs).
            None if matches!(self.cx.ty.kind(k), TyKind::Dyn(..)) => return true,
            _ => {}
        }
        let d = match primitive {
            true => Diagnostic::error(
                format!("type `{tn}` does not satisfy the constraint `object`"),
                span,
            )
            .with_note(format!(
                "{what} must be an object (a class instance, an object or an array), as in JavaScript"
            )),
            false => Diagnostic::error(
                format!("`{tn}` as {what} is not supported yet"),
                span,
            )
            .with_note(
                "use a class instance, an object type, an array or an interface (unions, tuples, structs and function values are not supported yet, #823)",
            ),
        };
        self.cx.error(d);
        false
    }

    /// Is `d` the prelude's `Map` or std's `Set`, whose constructors also take an iterable
    /// (`new Set(gen())`, `new Map(pairs())`) as JS's do? Their parameter is an array; an
    /// iterable argument is collected into one (`consume.rs`).
    fn takes_iterable(&self, d: DefId) -> bool {
        Some(d) == self.cx.prelude_adt("Map")
            || self
                .cx
                .adt(d)
                .is_some_and(|a| a.qual_name == velt_common::std_item!(collections_set, "Set"))
    }

    /// What the field initializers of class type `ty` and of its base classes up to (not
    /// including) class `stop` may throw, as thrown at `span`: one deferred source per class.
    /// The initializers are checked first (diagnostics in source order); what they throw is
    /// resolved later, since initializers that construct each other in a cycle are still
    /// being checked here (`crate::throws::defaults_srcs`).
    pub(crate) fn class_default_throws(
        &mut self,
        ty: TyId,
        stop: Option<DefId>,
        span: Span,
    ) -> Vec<ThrowSrc> {
        let mut out = vec![];
        let mut cur = Some(ty);
        while let Some((d, args)) = cur.and_then(|t| self.cx.class_of(t)) {
            // Inheritance cycles are broken when layouts are computed (`class inheritance
            // cycle`), so the chain ends; the check on classes already listed only guards that
            // invariant (unlike a depth limit, it never cuts a deep but finite chain short).
            let listed = out
                .iter()
                .any(|s| matches!(s, ThrowSrc::Defaults(o, ..) if *o == d));
            if Some(d) == stop || listed {
                break;
            }
            crate::body::field_defaults(self.cx, d);
            cur = self
                .cx
                .adt(d)
                .and_then(|a| a.base)
                .map(|b| self.cx.subst(b, &args));
            out.push(ThrowSrc::Defaults(d, args, span));
        }
        out
    }

    /// `new globalThis.X(args)` of a global class (#4369) is `new X(args)` where the name `X`
    /// means that class, so the forms `new_expr` gives a global its own meaning in (`Promise`,
    /// `Array`, `Proxy`, ...) apply. Where a declaration of the program hides `X`,
    /// [`Self::class_name`] finds the global class.
    fn global_this_class(&self, class: &ast::TypeExpr) -> Option<ast::TypeExpr> {
        let ast::TypeExprKind::Named { path, args } = &class.kind else {
            return None;
        };
        let [ns, name] = path.as_slice() else {
            return None;
        };
        if ns.name != "globalThis" {
            return None;
        }
        let global = self.cx.global_this_type(self.module, path);
        let bare = self.cx.lookup_item_at(self.module, &name.name, name.span);
        // `Array` and `Promise` are the compiler's own types, not the prelude's classes.
        let builtin = super::NODE_GLOBALS.contains(&(name.name.as_str(), "function"))
            && bare == self.cx.prelude_or_hook(&name.name);
        (global.is_some_and(|g| bare == Some(g)) || builtin).then(|| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![name.clone()],
                args: args.clone(),
            },
            span: class.span,
        })
    }

    fn class_name(&mut self, t: &ast::TypeExpr) -> Option<(DefId, Vec<Option<TyId>>)> {
        let ast::TypeExprKind::Named { path, args } = &t.kind else {
            self.cx.err("expected a class name after `new`", t.span);
            return None;
        };
        let name = path
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let item = self.lookup_type_path(path).or_else(|| {
            // A local class can hide the bare name. In that case the lookup
            // above did not record the class at the end of globalThis.C.
            let global = self.cx.global_this_type(self.module, path)?;
            self.cx.rec_item(path.last()?.span, Some(global));
            Some(global)
        });
        let Some(Item::Def(d)) = item else {
            let msg = format!("cannot find class `{name}` in this scope");
            match item {
                // Not reported when its import was not (`Ctx::poisoned`).
                None => self.cx.not_found(msg, &name, t.span),
                Some(_) => self.cx.err(msg, t.span),
            }
            return None;
        };
        let Some(a) = self.cx.adt(d) else {
            self.cx.err(format!("`{name}` is not a class"), t.span);
            return None;
        };
        if a.kind != AdtKind::Class {
            self.cx.error(
                Diagnostic::error(format!("`{name}` is a struct, not a class"), t.span).with_note(
                    format!("create it with a struct literal: `{name} {{ ... }}`"),
                ),
            );
            return None;
        }
        let n = a.generics.len();
        if args.is_empty() {
            return Some((d, vec![None; n]));
        }
        let written: Vec<TyId> = args.iter().map(|a| self.resolve(a)).collect();
        let full = self.cx.adt_with_defaults(d, written);
        if full.len() != n {
            self.cx
                .err(format!("class `{name}` takes {n} type argument(s)"), t.span);
            return None;
        }
        Some((d, full.into_iter().map(Some).collect()))
    }

    /// The ancestor type of class type `t` whose def is `owner` (`t` itself if none).
    pub(crate) fn ancestor(&mut self, t: TyId, owner: DefId) -> TyId {
        let mut cur = t;
        for _ in 0..64 {
            if self.cx.class_of(cur).is_some_and(|(d, _)| d == owner) {
                return cur;
            }
            match self.cx.base_of(cur) {
                Some(b) => cur = b,
                None => break,
            }
        }
        t
    }
}
