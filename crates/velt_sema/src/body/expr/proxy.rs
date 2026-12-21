//! `new Proxy(target, handler)` and `Reflect.*` (issue #823; std/lang/proxy/index.velt, a global loaded on
//! demand: std/prelude/global/proxy.velt; hir_encodings.md "Proxy and Reflect").
//!
//! A program that never names `Proxy` or `Reflect` doesn't load them, and no value of it can be a
//! proxy: its operations on `any` call the prelude's helpers (std/lang/hooks), which
//! don't test for one. Once loaded, `proxy_op` picks the versions that do (velt/lang/hooks/proxy).
//!
//! A proxy is a dynamic value: the `Proxy` object `new Proxy(...)` builds is converted to `any`
//! at once, so every operation on it goes through the descriptor of the `Proxy` class, whose
//! slots call the handler's traps (velt_vir `lower/any_proxy.rs`). TypeScript gives the
//! expression the target's type `T`; here it is an `any`, which converts to the typed value the
//! context expects: a tagged pointer to the same `Proxy` object (velt_vir
//! `lower/proxy_typed.rs`), so typed reads and writes still run the traps.
//!
//! The prelude's own dynamic operations do not count as the program using `any` members
//! (`FnCx::note_dyn_members`); constructing a `Proxy` or calling `Reflect` in the program's
//! own code does, here.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

pub(crate) use velt_common::std_modules::PROXY_MODULES;

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H};
use crate::hook_calls::{self as hooks, ty, Call, HookTy};

/// What [`FnCx::uses_proxy`] answers for code of std module `path` in std's stage of a check by
/// units. std's unit holds all of std, `Proxy` too, but most programs don't load it: std's code
/// is checked as such a program has it, apart from the code that implements `Proxy` and
/// `Reflect` (std/lang/proxy) and the hooks' versions that ask a proxy's traps
/// (std/lang/hooks/proxy*), which a program has with `Proxy`. A program whose answer differs
/// checks the bodies that asked again (`units::glue`), so this only decides which programs do.
pub(crate) fn proxy_in_std_stage(path: &str) -> bool {
    path.starts_with("std/lang/proxy") || path.starts_with("std/lang/hooks/proxy")
}

impl FnCx<'_, '_> {
    /// Has the program loaded `Proxy` (a module names it: std/prelude/global/proxy.velt)? Only
    /// then can a value be a proxy. In std's stage of a check by units, [`proxy_in_std_stage`].
    pub(crate) fn uses_proxy(&self) -> bool {
        self.asked_proxy.set(true);
        match self.cx.units_stage {
            crate::units::Stage::Std => proxy_in_std_stage(&self.cx.modules[self.module].path),
            _ => self.cx.loads_adt("Proxy"),
        }
    }

    /// The prelude class `name` for an operation on `any`, or, in a program that has loaded
    /// `Proxy`, its version that asks a proxy's traps (`<name>Proxy`, velt/lang/hooks/proxy).
    /// The function hooks with a proxy version are chosen where they are called, by
    /// [`Self::uses_proxy`], through their typed builders (`hook_calls.rs`).
    pub(crate) fn proxy_op(&self, name: &'static str) -> &'static str {
        if !self.uses_proxy() {
            return name;
        }
        match name {
            velt_common::std_hook!(has_own_property) => {
                velt_common::std_hook!(has_own_property_proxy)
            }
            _ => panic!("ICE: no proxy version of `{name}`"),
        }
    }

    /// The `Proxy` method an operation on `any` runs on a proxy, whose errors (its trap's) the
    /// operation throws: `[PROXY_GET]` for a read, `[PROXY_SET]` for a write, `[PROXY_HAS]` for
    /// `in`, `[PROXY_KEYS]` for `Object.keys` and `[PROXY_APPLY]` for a call `f(args)`, `o.m(args)`
    /// or `o[k](args)` (the `apply` trap; std/lang/hooks/keys.velt). `None` for another
    /// intrinsic.
    pub(crate) fn proxy_method_of(i: hir::Intrinsic) -> Option<&'static str> {
        use hir::Intrinsic as I;
        Some(match i {
            I::AnyGet | I::AnyIndex => velt_common::std_key!(proxy_get),
            I::AnySet | I::AnySetIndex => velt_common::std_key!(proxy_set),
            I::AnyHas => velt_common::std_key!(proxy_has),
            I::AnyKeys => velt_common::std_key!(proxy_keys),
            // `o.m(x)` (`AnyCall`) and `o[k](x)` (`AnyApplyThis`) run a proxy member's trap with
            // `o` as its `thisArg` (velt_vir proxy_apply.rs).
            I::AnyApply | I::AnyApplyThis | I::AnyCall => velt_common::std_key!(proxy_apply),
            _ => return None,
        })
    }

    /// Operation `i` on an `any` (`Intrinsic::AnyGet`, ...): in a user module (or std/lang/proxy,
    /// whose `Reflect` functions forward to a target that may be a proxy) of a program that has
    /// loaded `Proxy`, it throws what the `Proxy` method it runs on a proxy throws
    /// (`proxy_method_of`; what the handler's traps throw), as in JavaScript, where an error
    /// thrown by a trap leaves the operation. velt_vir routes that error the same way
    /// (`lower/proxy_throws.rs`). Elsewhere in the standard library, and for the operations
    /// reached through glue, a trap's error ends the process as uncaught (hir_encodings.md
    /// "Proxy and Reflect").
    pub(crate) fn any_op(
        &mut self,
        i: hir::Intrinsic,
        args: Vec<hir::Expr>,
        ty: crate::hir::TyId,
        span: Span,
    ) -> hir::Expr {
        let std = self.cx.scopes[self.module].is_std;
        if i == hir::Intrinsic::AnyGet {
            match args.get(1).map(|k| &k.kind) {
                Some(H::Lit(hir::Lit::Str(name))) => self.note_named_read(&name.clone()),
                _ => self.note_computed_read(span),
            }
        }
        if !std || PROXY_MODULES.contains(&self.cx.modules[self.module].path.as_str()) {
            let mut names: Vec<&'static str> = Self::proxy_method_of(i).into_iter().collect();
            let own = names.len();
            // `o.m(args)` in a user module: a proxy with traps is called at the call site, its
            // `get` trap first, then an array method's algorithm (velt_vir
            // `proxy_member_call.rs`); what the traps throw is what the call throws.
            let call = matches!(i, hir::Intrinsic::AnyCall | hir::Intrinsic::AnyApplyThis);
            if call && !std && self.uses_proxy() && self.proxy_errors_carried() {
                names.extend(match i {
                    hir::Intrinsic::AnyCall => Self::proxy_call_traps(args.get(1)),
                    // `o[k](args)`, where `o[k]` (read on its own) may be an array method.
                    _ => std::iter::once(velt_common::std_key!(proxy_get))
                        .chain(Self::ARRAY_TRAPS)
                        .collect(),
                });
            }
            for (k, name) in names.into_iter().enumerate() {
                if self.proxy_src_named(name, span) && k >= own {
                    self.f.proxy_call_srcs.push(span);
                }
            }
        }
        self.intrinsic(i, args, ty, span)
    }

    /// The body throws what the `Proxy` method behind operation `i` throws (what the handler's
    /// traps throw; nothing when no trap throws), once per method in each list: the operations
    /// of a body throw the same set.
    pub(crate) fn proxy_trap_src(&mut self, i: hir::Intrinsic, span: Span) {
        if let Some(name) = Self::proxy_method_of(i) {
            self.proxy_src_named(name, span);
        }
    }

    /// The body throws what the `Proxy` method `name` throws, unless the list it goes to has it
    /// already. Returns whether it was added.
    fn proxy_src_named(&mut self, name: &'static str, span: Span) -> bool {
        if !self.uses_proxy() {
            return false;
        }
        let m = self.cx.prelude_adt("Proxy").and_then(|p| {
            let a = self.cx.adt(p)?;
            a.methods.get(name).filter(|m| !m.is_static).map(|m| m.def)
        });
        let list = self.f.tries.last().unwrap_or(&self.f.uncaught);
        let seen = |s: &crate::defs::ThrowSrc| matches!(s, crate::defs::ThrowSrc::Call(d, a, _) if Some(*d) == m && a.is_empty());
        let Some(m) = m.filter(|_| !list.iter().any(seen)) else {
            return false;
        };
        self.throw_src(crate::defs::ThrowSrc::Call(m, vec![], span));
        true
    }

    /// A field of a value of type `t` read (and written, with `write`) in a user module: when
    /// the value may be a typed proxy, the body throws what its `get` (and `set`) trap throws,
    /// as an `any`'s member does, so a caller's `catch` takes a trap's error as in JavaScript
    /// (#4396). Nothing in a program that makes no proxy, or whose traps throw nothing.
    ///
    /// What a closure throws must fit the function type it is checked against, which a
    /// callback's (a `then` handler, a `sort` comparator) doesn't allow: in one, the read throws
    /// only to a `catch` of its body (`Frame::proxy_kept`), as a call through `any` does.
    /// Elsewhere the trap's error ends the process as uncaught, as before (velt_vir
    /// `trap_error_goes` keeps the glue). Neither in code a generator wrote (a JSON writer of the
    /// type), whose declaration lists what it throws.
    ///
    /// These errors are never a compile error: a check that counted them and reports errors
    /// (a function reading a field passed where a function type allows no throw) checks the
    /// program again without them (`Ctx::without_proxy_fields`).
    pub(crate) fn proxy_field_src(&mut self, t: hir::TyId, write: bool, span: Span) {
        let m = self.module;
        if self.cx.fn_sites.seeds.proxy_fields_off || self.cx.scopes[m].is_std {
            return;
        }
        if self.f.proxy_kept && self.f.catch_depth == 0 {
            return;
        }
        // In a function refused as a value, a read in a `catch` of its own still counts: the
        // error goes to that `catch`, not out of the function (`throws::proxy_field_fns`).
        if self.f.catch_depth == 0 && self.proxy_fields_off_here() {
            return;
        }
        if self.cx.is_generated_module(m) || !self.program_has_traps() {
            return;
        }
        // A type parameter's value whose field is read (`T extends { name: string }`) may be one
        // in any program that makes proxies.
        let may = match self.cx.ty.kind(t) {
            hir::TyKind::Param(_) => self.program_makes_proxies(),
            _ => self.may_be_typed_proxy(t),
        };
        if !may {
            return;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        if write {
            self.proxy_trap_src(hir::Intrinsic::AnySet, span);
        }
        if !write || self.f.update_target {
            self.proxy_trap_src(hir::Intrinsic::AnyGet, span);
        }
    }

    /// Is `d` the prelude's `Proxy` class, used outside the standard library?
    fn user_proxy(&self, d: DefId) -> bool {
        Some(d) == self.cx.prelude_adt("Proxy") && !self.cx.scopes[self.module].is_std
    }

    /// `new Proxy<T>(...)`: `Proxy` takes no type arguments in Velt (the result is an `any`);
    /// the class name without them.
    pub(crate) fn proxy_class_name(&mut self, class: &ast::TypeExpr) -> Option<ast::TypeExpr> {
        let ast::TypeExprKind::Named { path, args } = &class.kind else {
            return None;
        };
        if path.len() != 1 || path[0].name != "Proxy" || args.is_empty() {
            return None;
        }
        let d = self.cx.prelude_adt("Proxy")?;
        match self.lookup_type_path(path) {
            Some(crate::ctx::Item::Def(x)) if x == d => {}
            _ => return None,
        }
        Some(ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: path.clone(),
                args: vec![],
            },
            span: class.span,
        })
    }

    /// Does `new Proxy<A>(...)` name a struct as `A`? A literal target needn't have its type.
    pub(crate) fn proxy_of_written_struct(&mut self, class: &ast::TypeExpr) -> bool {
        let ast::TypeExprKind::Named { args, .. } = &class.kind else {
            return false;
        };
        let Some(a) = args.first() else {
            return false;
        };
        let t = self.resolve(a);
        self.proxy_target(t)
    }

    /// `new Proxy(target, handler)` with a handler typed `any` (`handler as any`): the prelude's
    /// `proxyNewAny(target, handler)`, which reads the traps the handler has through `any`.
    /// `None` for another `new`.
    pub(crate) fn proxy_new_any(
        &mut self,
        class: &ast::TypeExpr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::TypeExprKind::Named { path, .. } = &class.kind else {
            return None;
        };
        let [_, handler] = args else {
            return None;
        };
        let d = self.cx.prelude_adt("Proxy")?;
        if path.len() != 1 || path[0].name != "Proxy" || !self.user_proxy(d) {
            return None;
        }
        match self.lookup_type_path(path) {
            Some(crate::ctx::Item::Def(x)) if x == d => {}
            _ => return None,
        }
        let t = self.trial_type(handler)?;
        if self.cx.dynamic(t) != Some(crate::any::Dynamic::Any) {
            return None;
        }
        if let Some(t) = self.trial_type(&args[0]) {
            if self.proxy_target(t) {
                return Some(self.proxy_of_struct(span));
            }
        }
        self.cx.any_impl();
        self.cx.note_dyn_members(self.body_def);
        self.cx.object_copies.proxies = true;
        let target = ty::Any::of(args[0].clone());
        let call = hooks::proxy_new_any(target, ty::Any::of(handler.clone()));
        Some(call.check(self, span))
    }

    /// Is `t`, the type of a `Proxy`'s target, a struct? A type parameter may be one: that is
    /// refused where a struct is given for it (`struct_tuples::check_proxy_targets`).
    fn proxy_target(&mut self, t: hir::TyId) -> bool {
        if let (hir::TyKind::Param(_), Some(f)) = (self.cx.ty.kind(t), self.body_def) {
            self.cx.param_proxy_targets.push((f, t));
        }
        self.struct_value(t)
    }

    /// A struct, C structs included, is a value: it has no identity for a proxy to stand for,
    /// and a proxy isn't a struct wherever one is expected (#641).
    pub(crate) fn proxy_of_struct(&mut self, span: Span) -> hir::Expr {
        self.cx.error(
            Diagnostic::error("a struct can't be the target of a `Proxy`", span)
                .with_note("a struct is a value, with no identity for a proxy to stand for; make the type a class"),
        );
        self.error_expr(span)
    }

    /// The `Proxy` object `h` (`new Proxy(...)` of class `d`) as an `any`; `h` itself for
    /// another class.
    pub(crate) fn proxy_new(&mut self, d: DefId, h: hir::Expr, span: Span) -> hir::Expr {
        if !self.user_proxy(d) {
            return h;
        }
        // The target is an argument, an `any` by then.
        let target = match &h.kind {
            H::New { args, .. } => args.first().map(|a| match &a.kind {
                H::ToDyn { expr, .. } => expr.ty,
                _ => a.ty,
            }),
            _ => None,
        };
        if target.is_some_and(|t| self.proxy_target(t)) {
            return self.proxy_of_struct(span);
        }
        let Some(defs) = self.cx.any else {
            return h;
        };
        let Some(impl_index) = self.cx.any_impl() else {
            return h;
        };
        // No write is noted here: every write that reaches the target through a proxy starts
        // at a write the program's own code makes (`p.k = v`, `Reflect.set`), noted there.
        self.cx.note_dyn_members(self.body_def);
        self.cx.object_copies.proxies = true;
        let any = self.cx.ty.intern(hir::TyKind::Dyn(defs.any, vec![]));
        let kind = H::ToDyn {
            expr: Box::new(h),
            impl_index,
        };
        self.mk(kind, any, span)
    }

    /// A call of the static method `name` of class `d`: `Reflect.*` in the program's own code
    /// makes it use `any` members (the prelude's bodies read and write through `any`), and
    /// `Reflect.set` writes a field through `any`.
    pub(crate) fn note_reflect_call(
        &mut self,
        d: DefId,
        name: &str,
        args: &[ast::Expr],
        span: Span,
    ) {
        if Some(d) == self.cx.prelude_adt("Reflect") && !self.cx.scopes[self.module].is_std {
            match name {
                "get" => self.note_reflect_get(args, span),
                "getOwnPropertyDescriptor" | "getOwnPropertyDescriptors" => {
                    self.note_descriptor_read()
                }
                _ => {}
            }
            self.cx.any_impl();
            self.cx.note_dyn_members(self.body_def);
            // Each of these changes its target, which a copy made of it would miss.
            let changes = [
                "set",
                "deleteProperty",
                "defineProperty",
                "setPrototypeOf",
                "preventExtensions",
            ];
            if changes.contains(&name) {
                self.note_dynamic_write("", span);
            }
        }
    }

    /// Does the program's own code construct a `Proxy` anywhere (`new Proxy(...)`)? Then a
    /// value of a class or object type may be a typed proxy, whose keys its traps list.
    pub(crate) fn constructs_proxies(&mut self) -> bool {
        if let Some(b) = self.cx.object_copies.makes_proxies {
            return b;
        }
        if !self.uses_proxy() {
            self.cx.object_copies.makes_proxies = Some(false);
            return false;
        }
        self.cx.program_constructs_proxies()
    }

    /// May a value be a typed proxy: one the program constructs, or a view of an object of
    /// another layout (`crate::object_view_demand`)?
    pub(crate) fn program_makes_proxies(&mut self) -> bool {
        self.cx.object_impls.views.expected && self.uses_proxy() || self.constructs_proxies()
    }
}

impl crate::ctx::Ctx<'_> {
    /// [`FnCx::constructs_proxies`] after the bodies are checked.
    pub(crate) fn program_constructs_proxies(&mut self) -> bool {
        if let Some(b) = self.object_copies.makes_proxies {
            return b;
        }
        if !self.loads_adt("Proxy") {
            self.object_copies.makes_proxies = Some(false);
            return false;
        }
        struct Find(bool);
        impl<'a> velt_syntax::visit::Visit<'a> for Find {
            fn expr(&mut self, e: &'a ast::Expr) {
                if let ast::ExprKind::New { class, .. } = &e.kind {
                    if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                        self.0 |= path.len() == 1 && path[0].name == "Proxy";
                    }
                }
            }
        }
        let mut f = Find(false);
        for m in self.modules.iter().filter(|m| !m.is_std) {
            velt_syntax::visit::walk_module(&m.ast, &mut f);
        }
        self.object_copies.makes_proxies = Some(f.0);
        f.0
    }
}

impl FnCx<'_, '_> {
    /// Can a value of type `t` be a typed proxy (a class instance or an object, not a record)
    /// in a program that makes proxies?
    pub(crate) fn may_be_typed_proxy(&mut self, t: hir::TyId) -> bool {
        let object = match self.cx.ty.kind(t) {
            hir::TyKind::Adt(d, _) => {
                let d = *d;
                self.record_args(t).is_none()
                    && self.cx.adt(d).is_some_and(|a| match a.kind {
                        hir::AdtKind::Class | hir::AdtKind::Anon => true,
                        // A fields-only interface; not a Velt `struct`, a value type.
                        hir::AdtKind::Struct => a.decl.get().is_none(),
                    })
            }
            _ => false,
        };
        object && self.program_makes_proxies()
    }

    /// `Object.keys(x)` / `for (k in x)` of a class instance or an object `x` that may be a
    /// typed proxy: `proxyKeysOf(x)` when it is one (`Intrinsic::IsTypedProxy`), so a proxy's `ownKeys` and
    /// `getOwnPropertyDescriptor` traps list its keys. `None` otherwise.
    pub(crate) fn proxy_keys(&mut self, call: ast::Expr, arg: &ast::Expr) -> Option<hir::Expr> {
        if self.proxy_keys_inner {
            return None;
        }
        if let ast::ExprKind::Ident(i) = &arg.kind {
            if i.name.starts_with(crate::body::for_in_proxy::FOR_IN_OBJECT) {
                // A `for...in` loop's plain value (for_in_proxy.rs).
                return None;
            }
        }
        let t = self.trial_type(arg)?;
        if !self.may_be_typed_proxy(t) {
            return None;
        }
        // `IsTypedProxy(x) ? proxyKeysOf(x) : Object.keys(x)`: one test of a bit, and a plain
        // value's own keys as without proxies.
        let span = call.span;
        let x = self.expr(arg, None, crate::body::Want::Borrow);
        let b = self.cx.ty.bool_;
        let cond = self.intrinsic(hir::Intrinsic::IsTypedProxy, vec![x], b, span);
        self.proxy_keys_inner = true;
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let then = hooks::proxy_keys_of(ty::Any::of(arg.clone())).check(self, span);
        self.typed_proxy_branch = outer;
        let els = self.expr(&call, None, crate::body::Want::Move);
        self.proxy_keys_inner = false;
        let ty = els.ty;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        Some(self.mk(kind, ty, span))
    }

    /// `"k" in x` of a class instance or an object `x` that may be a typed proxy:
    /// `IsTypedProxy(x) ? proxyHas(x, "k") : "k" in x`, so a proxy's `has` trap answers and a
    /// plain value keeps its own test (and its type stays uncounted: only a proxy is converted
    /// to `any`). `None` otherwise.
    pub(crate) fn proxy_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.proxy_keys_inner || !super::object_keys::reevaluable(rhs) {
            return None;
        }
        let t = self.trial_type(rhs)?;
        if !self.may_be_typed_proxy(t) {
            return None;
        }
        let plain = super::setters::synth(
            ast::ExprKind::Binary {
                op: ast::BinaryOp::In,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(rhs.clone()),
            },
            span,
        );
        let proxy = hooks::proxy_has(ty::Any::of(rhs.clone()), ty::Str::of(lhs.clone()));
        Some(self.proxy_split(rhs, proxy, &plain, span))
    }

    /// `Object.hasOwn(x, k)` of a class instance or an object `x` that may be a typed proxy:
    /// `IsTypedProxy(x) ? proxyHasOwnOf(x, k) : plain`, so a proxy's
    /// `getOwnPropertyDescriptor` trap answers for `k` alone. `None` otherwise.
    pub(crate) fn proxy_has_own(
        &mut self,
        o: &ast::Expr,
        k: &ast::Expr,
        plain: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.proxy_keys_inner || !super::object_keys::reevaluable(o) {
            return None;
        }
        let t = self.trial_type(o)?;
        if !self.may_be_typed_proxy(t) {
            return None;
        }
        let proxy = hooks::proxy_has_own_of(ty::Any::of(o.clone()), ty::Str::of(k.clone()));
        Some(self.proxy_split(o, proxy, plain, span))
    }

    /// `IsTypedProxy(x) ? proxy : plain`, both checked without the typed proxy hooks.
    fn proxy_split(
        &mut self,
        x: &ast::Expr,
        proxy: Call<ty::Bool, ast::Expr>,
        plain: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let xv = self.expr(x, None, crate::body::Want::Borrow);
        let b = self.cx.ty.bool_;
        let cond = self.intrinsic(hir::Intrinsic::IsTypedProxy, vec![xv], b, span);
        self.proxy_keys_inner = true;
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let then = proxy.check(self, span);
        self.typed_proxy_branch = outer;
        let els = self.expr(plain, None, crate::body::Want::Move);
        self.proxy_keys_inner = false;
        let ty = els.ty;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, ty, span)
    }

    /// Is `e` a value that may be a typed proxy but is not safe to evaluate again (a call)? The
    /// hooks above then bind it to a temporary first (`with_temp`).
    pub(crate) fn typed_proxy_once(&mut self, e: &ast::Expr) -> bool {
        if self.proxy_keys_inner || super::object_keys::reevaluable(e) {
            return false;
        }
        match self.trial_type(e) {
            Some(t) => self.may_be_typed_proxy(t),
            None => false,
        }
    }

    /// `{ const <operand> = e; f(<operand>) }`: `f` checked with `e` evaluated once.
    pub(crate) fn operand_once(
        &mut self,
        e: &ast::Expr,
        span: Span,
        f: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let h = self.expr(e, None, crate::body::Want::Move);
        self.with_temp("<operand>", h, e.span, span, f)
    }

    /// `{ ...e }` of a value of type `t` that may be a typed proxy: `proxySpreadCheck(e)`. A
    /// value whose type holds a lock cannot convert to `any` (`coerce_dynamic`), so for one
    /// only a typed proxy (or a view) is converted, under the test of its tag:
    /// `if (IsTypedProxy(e)) proxySpreadCheck(e)`. Its fields are its traps' or the viewed
    /// object's, which no lock guards.
    pub(super) fn proxy_spread_check(&mut self, e: &ast::Expr, t: hir::TyId) -> hir::Expr {
        let hook = |e: ast::Expr| hooks::proxy_spread_check(ty::Any::of(e));
        let (Some(any), true) = (self.any_ty(), self.cx.holds_lock(t)) else {
            return hook(e.clone()).check(self, e.span);
        };
        let span = e.span;
        let x = self.expr(e, None, crate::body::Want::Borrow);
        let cond = self.intrinsic(
            hir::Intrinsic::IsTypedProxy,
            vec![x],
            self.cx.ty.bool_,
            span,
        );
        let x = self.expr(e, None, crate::body::Want::Borrow);
        let x = self.share_if_place(x);
        let Ok(boxed) = self.box_value_dynamic(x, any, crate::any::Dynamic::Any) else {
            return hook(e.clone()).check(self, span);
        };
        let unit = self.cx.ty.unit;
        let then = hooks::proxy_spread_check(ty::Any::of(boxed)).emit(self, unit, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(self.unit_expr(span)),
        };
        self.mk(kind, unit, span)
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
        if dynamic == crate::any::Dynamic::Unknown {
            self.unknown_use_error(object.span);
            return Some(self.error_expr(span));
        }
        let lit = |name: String, span| {
            super::setters::synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span)
        };
        self.note_dyn_members();
        // A delete through `any` writes whatever object the value holds (`crate::object_copies`).
        match key {
            super::record::RecordKey::Name(p) => self.note_dynamic_write(&p.name, span),
            _ => self.note_dynamic_write("", span),
        }
        let k = match key {
            super::record::RecordKey::Name(p) => lit(p.name.clone(), p.span),
            super::record::RecordKey::Index(e) | super::record::RecordKey::Computed(e) => {
                // A symbol constant names the member it keys; a proxy's trap sees the symbol.
                match self.symbol_key_of(e) {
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
                        if self.cx.objects.brands.added.is_empty() {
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
        if self.cx.objects.brands.added.is_empty() {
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

    /// `key in obj` where `obj` is an `any`: `Intrinsic::AnyHas` (a proxy runs its `has`
    /// trap). `None` when `obj` is not dynamic. The key is evaluated first, as in JavaScript.
    pub(crate) fn dynamic_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_expr(rhs).ty;
        let dynamic = self.cx.dynamic(t)?;
        // A symbol constant (`KEY in o`) names the member it keys; a proxy's `has` trap sees the
        // symbol itself.
        // So does a record's table of symbol keys, for a program's own symbols (#5353).
        if dynamic == crate::any::Dynamic::Any {
            if let Some(name) = self.symbol_key_of(lhs) {
                let proxy = self.uses_proxy();
                if proxy || super::dynamic_write::own_symbol_key(&name) {
                    self.note_dyn_members();
                    let name =
                        super::setters::synth(ast::ExprKind::Lit(ast::Lit::Str(name)), lhs.span);
                    let (o, k) = (ty::Any::of(rhs.clone()), ty::Symbol::of(lhs.clone()));
                    let call = match proxy {
                        true => hooks::any_has_sym(o, ty::Str::of(name), k),
                        false => {
                            self.demand_any_sym();
                            hooks::any_has_sym_plain(o, ty::Str::of(name), k)
                        }
                    };
                    return Some(call.check(self, span));
                }
            }
        }
        let k = match self.symbol_key_of(lhs) {
            Some(name) => self.str_lit(&name, lhs.span),
            None => self.expr(lhs, None, crate::body::Want::Borrow),
        };
        let mut obj = self.expr(rhs, None, crate::body::Want::Borrow);
        if dynamic == crate::any::Dynamic::Unknown {
            self.unknown_use_error(rhs.span);
            return Some(self.error_expr(span));
        }
        if self.cx.ty.is_bottom(k.ty) {
            return Some(self.bottom_operand(vec![], k, span));
        }
        if self.cx.ty.is_bottom(obj.ty) {
            return Some(self.bottom_operand(vec![k], obj, span));
        }
        crate::body::places::set_place_mode(&mut obj, hir::UseMode::Borrow);
        Some(self.any_has(obj, k, lhs.span, span))
    }

    /// `key in obj` where `obj`'s type is known only per instantiation (`T`, `T & object`,
    /// issue #1212): `Intrinsic::AnyHas` on the value boxed as an `any`. `None` for any other
    /// `obj`.
    pub(crate) fn generic_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_expr(rhs).ty;
        if !self.per_instance(t) {
            return None;
        }
        let k = match self.symbol_key_of(lhs) {
            Some(name) => self.str_lit(&name, lhs.span),
            None => self.expr(lhs, None, crate::body::Want::Borrow),
        };
        let obj = self.expr(rhs, None, crate::body::Want::Borrow);
        if self.cx.ty.is_bottom(k.ty) {
            return Some(self.bottom_operand(vec![], k, span));
        }
        if self.cx.ty.is_bottom(obj.ty) {
            return Some(self.bottom_operand(vec![k], obj, span));
        }
        let obj = match self.generic_as_any(obj) {
            Ok(boxed) => boxed,
            Err(_) => return Some(self.error_expr(span)),
        };
        Some(self.any_has(obj, k, lhs.span, span))
    }

    /// `k in obj` of a checked key and `any` (`Intrinsic::AnyHas`).
    pub(super) fn any_has(
        &mut self,
        obj: hir::Expr,
        k: hir::Expr,
        key_span: Span,
        span: Span,
    ) -> hir::Expr {
        self.note_dyn_members();
        let str_ = self.cx.ty.str_;
        let kt = self.cx.widened(k.ty);
        let kty_of_key = k.ty;
        let k = if kt == str_ {
            self.coerce(k, str_)
        } else if self.cx.dynamic(k.ty).is_some()
            || self.cx.ty.is_numeric(kt)
            || self.string_or_symbol(k.ty)
            || (self.uses_proxy() && self.symbolic_key_type(k.ty))
        {
            self.coerce(k, obj.ty)
        } else {
            let tn = self.cx.display(k.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`in` with a `{tn}` key on an `any` is not supported yet (#823)"),
                    key_span,
                )
                .with_note("use a `string` or `number` key"),
            );
            return self.error_expr(span);
        };
        let b = self.cx.ty.bool_;
        if self.uses_proxy() && self.symbolic_key_type(kty_of_key) {
            return hooks::any_has_key(ty::Any::of(obj), ty::Any::of(k)).emit(self, b, span);
        }
        self.any_op(hir::Intrinsic::AnyHas, vec![obj, k], b, span)
    }
}
