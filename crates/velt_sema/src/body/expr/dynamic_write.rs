//! Member writes on an `any` (phase 1b of #924; hir_encodings.md "any and unknown"):
//! `x.f = v`, `x["f"] = v` and `x[k] = v` become `Intrinsic::AnySet` / `AnySetIndex`, which
//! lowering sends through the descriptor of the value held. The value is boxed; the slot
//! converts it to the member's type (a `TypeError` when it is of another type) or passes it to
//! the member's setter. On an `unknown` they are errors until it is narrowed, as in TypeScript.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::any::Dynamic;
use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, Lit, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The key of a dynamic write.
pub(super) enum WriteKey {
    /// `x.f` / `x["f"]`, or a `string` / `any` key.
    Str(hir::Expr),
    /// A number key.
    Num(hir::Expr),
    /// A symbol constant: the name of the member it keys and the symbol (`anySetSym`, so a
    /// proxy's `set` trap sees the symbol).
    Sym(hir::Expr, hir::Expr),
    /// A key that is a symbol or `string | symbol` at run time, as an `any`, in a program with
    /// proxies (`anySetKey`, velt/lang/hooks/proxy: a proxy's traps and a record see the symbol).
    Keyed(hir::Expr),
}

impl FnCx<'_, '_> {
    /// The receiver of an assignment `obj.f = v` / `obj[k] = v`: `Err(obj)` when it is not
    /// dynamic, `Ok(Some(obj))` for an `any`, `Ok(None)` for an `unknown` (reported).
    pub(crate) fn dynamic_write_receiver(
        &mut self,
        obj: hir::Expr,
    ) -> Result<Option<hir::Expr>, hir::Expr> {
        // A parameter declared `never`, held as an `any`, has no members (never_params.rs).
        if self.holds_never_param(&obj) {
            let ty = self.cx.ty.never;
            return Err(hir::Expr { ty, ..obj });
        }
        match self.cx.dynamic(obj.ty) {
            None => Err(obj),
            Some(Dynamic::Unknown) => {
                self.unknown_use_error(obj.span);
                Ok(None)
            }
            Some(d @ (Dynamic::Object | Dynamic::Function)) => {
                self.narrow_dynamic_error(d, None, obj.span);
                Ok(None)
            }
            Some(Dynamic::Any) => {
                let mut obj = obj;
                set_place_mode(&mut obj, UseMode::Borrow);
                self.note_dyn_members();
                Ok(Some(obj))
            }
        }
    }

    /// `obj.f = v` / `obj[k] = v` (`target`) on an `any` `obj`. With `as_value`, the
    /// expression is also the value assigned (returned `true`), as in JavaScript (never the
    /// member read back, which might run a getter). A plain `=` checks the value as `value_ty`
    /// first, when there is one (`(x as Record<K, V>)[k] = v`, any_record_cast.rs).
    #[allow(clippy::too_many_arguments)] // target parts + assignment parts
    pub(crate) fn dynamic_assign(
        &mut self,
        obj: hir::Expr,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        value_ty: Option<hir::TyId>,
        span: Span,
    ) -> (hir::Expr, bool) {
        let Some(any) = self.any_ty() else {
            return (self.error_expr(span), false);
        };
        let logical = matches!(
            op,
            Some(ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish)
        );
        if let Some(op) = op.filter(|_| !logical) {
            if let Some(v) = value_ty.filter(|_| !self.compound_value_fits(value_ty, value)) {
                // `(x as Record<K, number>)[k] += "s"`: TypeScript's TS2322.
                let h = self.expr(value, Some(v), Want::Borrow);
                self.coerce(h, v);
                return (self.error_expr(span), false);
            }
            let rmw = super::dynamic_arith::DynRmw::Assign(op, value);
            return (
                self.dynamic_member_rmw(obj, target, rmw, as_value, span),
                as_value,
            );
        }
        let by_symbol = self.symbol_target(target);
        let key = match &strip(by_symbol.as_ref().unwrap_or(target)).kind {
            ast::ExprKind::Member { prop, .. } => {
                self.note_dynamic_write(&prop.name, prop.span);
                let ty = self.cx.ty.str_;
                WriteKey::Str(self.mk(H::Lit(Lit::Str(prop.name.clone())), ty, prop.span))
            }
            ast::ExprKind::Index { index, .. } => match self.dynamic_write_key(index) {
                Ok(k) => k,
                Err(never) => {
                    self.expr(value, None, Want::Borrow);
                    // `o[boom()] = v`: the receiver, then the key, which never comes.
                    let h = match never {
                        Some(k) => self.bottom_operand(vec![obj], k, span),
                        None => self.error_expr(span),
                    };
                    return (h, false);
                }
            },
            _ => return (self.error_expr(span), false),
        };
        self.note_named_write(&obj, target, &key);
        // Used as a value, the receiver and key are bound first: JavaScript evaluates them
        // before the right-hand side, which may replace the object the receiver names.
        let mut stmts = vec![];
        let (obj, key) = if as_value || logical {
            let obj = self.hoist_dynamic(obj, &mut stmts);
            let key = match key {
                WriteKey::Str(k) => WriteKey::Str(self.hoist_dynamic(k, &mut stmts)),
                WriteKey::Num(k) => WriteKey::Num(self.hoist_dynamic(k, &mut stmts)),
                WriteKey::Sym(n, k) => WriteKey::Sym(n, self.hoist_dynamic(k, &mut stmts)),
                WriteKey::Keyed(k) => WriteKey::Keyed(self.hoist_dynamic(k, &mut stmts)),
            };
            (obj, key)
        } else {
            (obj, key)
        };
        if let Some(op) = op {
            let assign = LogicalWrite {
                op,
                value,
                value_ty,
            };
            return (
                self.dynamic_logical_assign(obj, key, assign, stmts, span),
                as_value,
            );
        }
        // A write of a method the program also writes through an interface value
        // (`iface_method_writes`): the value is stored into that method's site (a closure made
        // here throws into it), and flows into the fields storing it, so the object's field
        // may hold it.
        let sites = match &key {
            WriteKey::Str(hir::Expr {
                kind: H::Lit(hir::Lit::Str(name)),
                ..
            }) => self.cx.method_sites_named(name),
            _ => vec![],
        };
        let outer = sites.first().map(|s| self.set_target(Some(*s)));
        let v = self.expr(value, Some(value_ty.unwrap_or(any)), Want::Move);
        if let Some(outer) = outer {
            self.set_target(outer);
        }
        for site in &sites {
            self.flow_into(&v, Some(*site));
            self.cx.add_thrown_to_site(*site, v.ty);
        }
        // The write may reach the field of any interface's method of that name (two interfaces
        // each writing `update`): their sites become one set, so the type the value goes in as
        // (the first site's, below) is every such field's.
        if let Some((&first, rest)) = sites.split_first() {
            for &s in rest {
                self.cx.site_flow(first, s);
                self.cx.site_flow(s, first);
            }
        }
        if self.cx.ty.is_bottom(v.ty) {
            return (self.bottom_operand(vec![], v, span), false);
        }
        let v = match value_ty {
            Some(t) => self.coerce(v, t),
            None => v,
        };
        // The fields storing the method hold its site's type, which the write checks at run
        // time: the function goes in as that type, its own errors being part of the set.
        let v = match sites.first() {
            Some(&s) => {
                let t = self.cx.any_method_write_ty(v.ty, s);
                if t != v.ty {
                    self.coerce(v, t)
                } else {
                    v
                }
            }
            None => v,
        };
        let v = self.coerce(v, any);
        if !as_value {
            return (self.dynamic_set(obj, key, v, span), false);
        }
        // `{ const r = x; const k = key; const t = v; r[k] = share(t); t }`.
        let tmp = self.new_local("<assigned>", any, false, span, LocalKind::Temp);
        let read = self.mk(H::Local(tmp, UseMode::Borrow), any, span);
        let share = self.intrinsic(Intrinsic::Share, vec![read], any, span);
        let set = self.dynamic_set(obj, key, share, span);
        let result = self.mk(H::Local(tmp, UseMode::Move), any, span);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(v),
            },
            span,
        });
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Expr(set),
            span,
        });
        let block = hir::Block {
            stmts,
            value: Some(Box::new(result)),
            span,
        };
        (self.mk(H::Block(block), any, span), true)
    }

    /// `obj[key] ??= v`, `||=` and `&&=` on an `any` (`obj` and `key` bound in `stmts`): the
    /// member is read once, and `v` is evaluated and written only when the operator calls for
    /// it, as in JavaScript. The value is the member read or the value written.
    fn dynamic_logical_assign(
        &mut self,
        obj: hir::Expr,
        key: WriteKey,
        assign: LogicalWrite<'_>,
        mut stmts: Vec<hir::Stmt>,
        span: Span,
    ) -> hir::Expr {
        let LogicalWrite {
            op,
            value,
            value_ty,
        } = assign;
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        let read = self.dynamic_member_read(&obj, &key, any, span);
        let cur = self.new_local("<current>", any, false, span, LocalKind::Temp);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: cur,
                init: Some(read),
            },
            span,
        });
        let b = self.cx.ty.bool_;
        let held = self.mk(H::Local(cur, UseMode::Borrow), any, span);
        let cond = match op {
            ast::BinaryOp::Nullish => {
                let null = self.dynamic_nothing(hir::Nothing::Null, any, span);
                self.intrinsic(Intrinsic::AnyLooseEq, vec![held, null], b, span)
            }
            _ => self.intrinsic(Intrinsic::AnyTruthy, vec![held], b, span),
        };
        // The write: `{ const t = v; obj[key] = share(t); t }`. A `new C()` takes its type
        // arguments from what the position expects (`const s: Set<string> = (o.k ??= new
        // Set())`), as nothing else gives them.
        let hint = self.f.assign_hint.take();
        let exp = match hint.filter(|t| self.new_of_class(value, *t)) {
            Some(t) => t,
            None => value_ty.unwrap_or(any),
        };
        let v = self.expr(value, Some(exp), Want::Move);
        if self.cx.ty.is_bottom(v.ty) {
            return self.bottom_operand(vec![], v, span);
        }
        // `(x as Record<K, V>)[k] ??= v` checks `v` as a `V` (`any_record_cast.rs`).
        let v = match value_ty {
            Some(t) => self.coerce(v, t),
            None => v,
        };
        let v = self.coerce(v, any);
        let tmp = self.new_local("<assigned>", any, false, span, LocalKind::Temp);
        let t = self.mk(H::Local(tmp, UseMode::Borrow), any, span);
        let share = self.intrinsic(Intrinsic::Share, vec![t], any, span);
        let set = self.dynamic_set(obj, key, share, span);
        let written = hir::Block {
            stmts: vec![
                hir::Stmt {
                    kind: hir::StmtKind::Let {
                        local: tmp,
                        init: Some(v),
                    },
                    span,
                },
                hir::Stmt {
                    kind: hir::StmtKind::Expr(set),
                    span,
                },
            ],
            value: Some(Box::new(self.mk(H::Local(tmp, UseMode::Move), any, span))),
            span,
        };
        let written = self.mk(H::Block(written), any, span);
        let kept = self.mk(H::Local(cur, UseMode::Move), any, span);
        // `&&=` writes when the member is truthy; `||=` and `??=` when it is not (or nullish).
        let (then, els) = match op {
            ast::BinaryOp::And => (written, kept),
            ast::BinaryOp::Or => (kept, written),
            _ => (written, kept),
        };
        let pick = self.mk(
            H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(els),
            },
            any,
            span,
        );
        let block = hir::Block {
            stmts,
            value: Some(Box::new(pick)),
            span,
        };
        self.mk(H::Block(block), any, span)
    }

    /// The read `obj[key]` of the member a dynamic write writes.
    pub(super) fn dynamic_member_read(
        &mut self,
        obj: &hir::Expr,
        key: &WriteKey,
        any: hir::TyId,
        span: Span,
    ) -> hir::Expr {
        match key {
            WriteKey::Str(k) => {
                self.any_op(Intrinsic::AnyGet, vec![obj.clone(), k.clone()], any, span)
            }
            WriteKey::Num(k) => {
                self.any_op(Intrinsic::AnyIndex, vec![obj.clone(), k.clone()], any, span)
            }
            WriteKey::Sym(n, k) => {
                let (o, n, k) = (ty::Any::of(obj.clone()), ty::Str::of(n.clone()), k.clone());
                let call = match self.uses_proxy() {
                    true => hooks::any_get_sym(o, n, ty::Symbol::of(k)),
                    false => {
                        self.demand_any_sym();
                        hooks::any_get_sym_plain(o, n, ty::Symbol::of(k))
                    }
                };
                call.emit(self, any, span)
            }
            WriteKey::Keyed(k) => {
                self.note_computed_read(span);
                let call = hooks::any_get_key(ty::Any::of(obj.clone()), ty::Any::of(k.clone()));
                call.emit(self, any, span)
            }
        }
    }

    /// Loads std/lang/hooks/any_sym.velt, which no program loads by default (`ON_DEMAND_MODULES`):
    /// only a program that keys an `any` with its own symbol gets it (#5353).
    pub(super) fn demand_any_sym(&mut self) {
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_any_sym));
    }

    /// The read `obj[sym]`, an `any`, of a symbol whose member's name is `key`: by `anyGetSym` for a
    /// proxy's `get` trap, else by `anyGetSymPlain`, which looks in a record's table of symbol keys.
    pub(super) fn any_symbol_get(
        &mut self,
        (obj, key, sym): (hir::Expr, hir::Expr, hir::Expr),
        any: hir::TyId,
        span: Span,
    ) -> hir::Expr {
        let (o, k, s) = (ty::Any::of(obj), ty::Str::of(key), ty::Symbol::of(sym));
        if self.uses_proxy() {
            return hooks::any_get_sym(o, k, s).emit(self, any, span);
        }
        self.demand_any_sym();
        hooks::any_get_sym_plain(o, k, s).emit(self, any, span)
    }

    /// The write `obj[key] = v` (`v` boxed).
    pub(super) fn dynamic_set(
        &mut self,
        obj: hir::Expr,
        key: WriteKey,
        v: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let unit = self.cx.ty.unit;
        self.note_write_fault();
        match key {
            // A setter reached through the write may throw: counted as a call through `any`
            // (`throws/any_calls.rs`), its error goes to a `catch` here (velt_vir any_set.rs).
            WriteKey::Str(k) => {
                // So may a frozen object's field (`crate::freezable`) or a property
                // `Object.defineProperty` made on a function (velt_vir any_fn_props.rs) refuse
                // it, with Node's `TypeError`, a runtime fault a `catch` here takes, also one
                // typed by what its `try` throws (`expr::catch_any`). So may a key with only a
                // getter.
                let added = self.cx.adds_props();
                if self.may_refuse_writes() || added {
                    self.note_frozen_fault();
                }
                if name_of(&k) != "length" {
                    return self.any_call_op(Intrinsic::AnySet, vec![obj, k, v], unit, span);
                }
                let (obj, v, stmts) = self.range_checked(obj, ("length", &[]), vec![v], span);
                let all = (vec![obj, k].into_iter()).chain(v).collect();
                let set = self.any_call_op(Intrinsic::AnySet, all, unit, span);
                self.with_temps(stmts, set)
            }
            WriteKey::Num(k) => self.any_op(Intrinsic::AnySetIndex, vec![obj, k, v], unit, span),
            WriteKey::Sym(n, k) => {
                let (o, n, k) = (ty::Any::of(obj), ty::Str::of(n), ty::Symbol::of(k));
                match self.uses_proxy() {
                    true => hooks::any_set_sym(o, n, k, ty::Any::of(v)).emit(self, unit, span),
                    false if self.may_refuse_writes() => {
                        self.demand_any_sym();
                        hooks::any_set_sym_fault(o, n, k, ty::Any::of(v))
                            .emit_fault(self, unit, span)
                    }
                    false => {
                        self.demand_any_sym();
                        hooks::any_set_sym_plain(o, n, k, ty::Any::of(v)).emit(self, unit, span)
                    }
                }
            }
            WriteKey::Keyed(k) => {
                let (o, k) = (ty::Any::of(obj), ty::Any::of(k));
                hooks::any_set_key(o, k, ty::Any::of(v)).emit(self, unit, span)
            }
        }
    }

    /// `e` (a receiver or key) bound to a temporary appended to `stmts`, read back by borrow: a
    /// share of it when it is a place, else the value itself. A literal stays as it is.
    pub(super) fn hoist_dynamic(
        &mut self,
        mut e: hir::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        if matches!(e.kind, H::Lit(_)) {
            return e;
        }
        let (ty, span) = (e.ty, e.span);
        let copy = self.cx.is_copy(ty);
        let init = if copy {
            set_place_mode(&mut e, UseMode::Copy);
            e
        } else if is_place(&e) {
            set_place_mode(&mut e, UseMode::Borrow);
            self.intrinsic(Intrinsic::Share, vec![e], ty, span)
        } else {
            set_place_mode(&mut e, UseMode::Move);
            e
        };
        let tmp = self.new_local("<receiver>", ty, false, span, LocalKind::Temp);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(init),
            },
            span,
        });
        let mode = if copy { UseMode::Copy } else { UseMode::Borrow };
        self.mk(H::Local(tmp, mode), ty, span)
    }

    /// The key of `x[index] = v` on an `any`: a string or `any` key names a member, a number
    /// key an element. `Err(Some(k))`: a key of a bottom type (`o[boom()] = v`), `Err(None)`
    /// after reporting an error.
    pub(super) fn dynamic_write_key(
        &mut self,
        index: &ast::Expr,
    ) -> Result<WriteKey, Option<hir::Expr>> {
        // A symbol constant (`o[KEY] = v`) names the member it keys.
        if let Some(name) = self.symbol_const_of(index) {
            self.note_dynamic_write(&name, index.span);
            let str_ = self.cx.ty.str_;
            let k = self.mk(H::Lit(Lit::Str(name)), str_, index.span);
            // One that names a method (`[Symbol.iterator]`) names a member without a proxy (#5353).
            if !self.uses_proxy() && !own_symbol_key(&name_of(&k)) {
                return Ok(WriteKey::Str(k));
            }
            let sym = self.expr(index, None, Want::Borrow);
            return Ok(WriteKey::Sym(k, sym));
        }
        let k = self.dynamic_key(index);
        if self.cx.ty.is_bottom(k.ty) {
            return Err(Some(k));
        }
        let str_ = self.cx.ty.str_;
        let f64_ = self.cx.ty.f64;
        let kt = self.cx.widened(k.ty);
        if let H::Lit(Lit::Str(name)) = &k.kind {
            let name = name.clone();
            self.note_dynamic_write(&name, index.span);
        } else {
            // A key known only at run time may name any field.
            self.note_dynamic_write("", index.span);
            // One written as a number names a new key of an object too (`o[7] = v`).
            if let Some(name) = whole_number(&k) {
                self.note_dynamic_write(&name, index.span);
            }
            if !self.cx.scopes[self.module].is_std {
                let kind = self.cx.ty.kind(kt);
                let number = matches!(kind, hir::TyKind::Int(_) | hir::TyKind::Float(_));
                let element = number && self.is_element_index(index.span);
                self.cx.object_impls.views.unknown_keys |= !element;
            }
        }
        if self.cx.dynamic(k.ty) == Some(Dynamic::Any) || kt == str_ {
            let k = if kt == str_ { self.coerce(k, str_) } else { k };
            return Ok(WriteKey::Str(k));
        }
        if self.cx.ty.is_numeric(kt) {
            return Ok(WriteKey::Num(self.coerce_number(k, f64_)));
        }
        if self.string_or_symbol(k.ty) || (self.uses_proxy() && self.symbolic_key_type(k.ty)) {
            let any = self.any_ty().ok_or(None)?;
            let k = self.coerce(k, any);
            if self.uses_proxy() {
                return Ok(WriteKey::Keyed(k));
            }
            return Ok(WriteKey::Str(k));
        }
        // A key of a type parameter's keys (`r[k] = o[k]` with `K extends keyof T`): its string.
        let k = match self.generic_key_string(k, str_) {
            Ok(s) => return Ok(WriteKey::Str(s)),
            Err(k) => k,
        };
        let tn = self.cx.display(k.ty);
        self.cx.error(
            Diagnostic::error(
                format!("indexing an `any` with a `{tn}` key is not supported yet (#924)"),
                index.span,
            )
            .with_note("use a `string` or `number` key"),
        );
        Err(None)
    }

    /// Notes the write `target` of `key` to the object `obj` (`extra_keys::named`): one the program
    /// names, or one known only when it runs (`o[k] = v`, #8399), which may be a key the object
    /// lacks.
    pub(super) fn note_named_write(&mut self, obj: &hir::Expr, target: &ast::Expr, key: &WriteKey) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        let name = match key {
            WriteKey::Str(k) | WriteKey::Sym(k, _) => name_of(k),
            WriteKey::Num(_) | WriteKey::Keyed(_) => String::new(),
        };
        if let ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } =
            &strip(target).kind
        {
            let at = self.made_of_local(obj);
            self.cx
                .note_named_write(obj, object, &name, (self.body_def, at));
        }
    }

    /// A write through `any` to field `name` (empty: a key known only at run time, which may
    /// be any field) of whatever object it holds, for the copies of `crate::object_copies`.
    pub(super) fn note_dynamic_write(&mut self, name: &str, span: Span) {
        // The standard library's own writes (`Reflect.set`, a proxy's forwarding) count where
        // the program's code reaches them (`proxy.rs`).
        if self.cx.scopes[self.module].is_std {
            return;
        }
        self.cx
            .object_copies
            .writes
            .push(crate::object_copies::Write {
                ty: None,
                name: name.to_string(),
                span,
                dynamic: true,
                checkable: false,
                view: false,
                iface: None,
                holder: None,
            });
    }

    /// `x.f++`, `x.f.push(v)` and other writes through a member of an `any` that are not an
    /// assignment.
    pub(super) fn dynamic_write_error(&mut self, span: Span) {
        self.cx.error(
            Diagnostic::error(
                "changing a member of an `any` in place is not supported yet (#924)",
                span,
            )
            .with_note("assign it instead (`x.f = v`), or convert the value to its type first (`const o = x as T;`)"),
        );
    }
}

/// The key that the number literal `k` names, a whole one.
fn whole_number(k: &hir::Expr) -> Option<String> {
    match k.kind {
        H::Lit(Lit::Int(n)) => Some(n.to_string()),
        H::Lit(Lit::Float(x)) if x >= 0.0 && x.fract() == 0.0 && x < 9_007_199_254_740_992.0 => {
            Some((x as u64).to_string())
        }
        _ => None,
    }
}

pub(super) fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip(inner),
        _ => e,
    }
}

impl FnCx<'_, '_> {
    /// Is `value` a `new C(...)` without type arguments, and `t` an instance of the class `C`?
    fn new_of_class(&mut self, value: &ast::Expr, t: hir::TyId) -> bool {
        let ast::ExprKind::New { class, .. } = &strip(value).kind else {
            return false;
        };
        let ast::TypeExprKind::Named { path, args } = &class.kind else {
            return false;
        };
        let (Some(name), true) = (path.last(), args.is_empty()) else {
            return false;
        };
        matches!(self.cx.ty.kind(t), hir::TyKind::Adt(..))
            && self.cx.display(t).starts_with(&format!("{}<", name.name))
    }
}

/// `obj[key] ??= v` (`||=`, `&&=`) on an `any`: the operator, the value, and the type the value
/// is checked as first (`(x as Record<K, V>)[k] ??= v`, any_record_cast.rs).
pub(super) struct LogicalWrite<'a> {
    pub op: ast::BinaryOp,
    pub value: &'a ast::Expr,
    pub value_ty: Option<hir::TyId>,
}

impl FnCx<'_, '_> {
    /// Can `x op= value` keep a member of type `value_ty` (`(x as Record<K, V>)[k] += v`)? A
    /// number member takes only a number (`n += "s"` makes a string: TypeScript's TS2322); other
    /// member types are checked at run time, as before.
    fn compound_value_fits(&mut self, value_ty: Option<hir::TyId>, value: &ast::Expr) -> bool {
        if !value_ty.is_some_and(|v| self.cx.ty.is_numeric(v)) {
            return true;
        }
        let Some(t) = self.trial_type(value) else {
            return true;
        };
        let t = self.cx.widened(t);
        self.cx.ty.is_numeric(t) || self.cx.ty.is_bottom(t) || self.cx.dynamic(t).is_some()
    }
}

/// Is `name` the member name of a symbol by which an `any` is asked for a value a record keeps in its
/// table of symbol keys: a program's own or registered one (`Symbol("d")`, `Symbol.for("k")`), or a
/// well-known one that says something of an object (`Symbol.toStringTag`)? Not one that names a method
/// (`Symbol.iterator`, `Symbol.toPrimitive`, `Symbol.replace`): a call of it, and std, go by the text.
pub(super) fn own_symbol_key(name: &str) -> bool {
    !name.starts_with("[Symbol.")
        || matches!(
            name,
            "[Symbol.toStringTag]"
                | "[Symbol.isConcatSpreadable]"
                | "[Symbol.species]"
                | "[Symbol.unscopables]"
        )
}

/// The string of a key literal made from a symbol's member name.
fn name_of(k: &hir::Expr) -> String {
    match &k.kind {
        H::Lit(Lit::Str(n)) => n.clone(),
        _ => String::new(),
    }
}
