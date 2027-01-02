//! Object literals where a `Record<K, V>` is expected (docs/internals/design/record.md):
//! `{ let t = new Record(); t[RECORD_SET]("a", ..); t[RECORD_EXTEND](spread); t }`. A closed record's literal
//! must have every key. Where the expected record's type arguments are not known yet (a generic
//! callee such as `Object.values({ a: 1 })`), an unknown key type is `string`, as in TypeScript
//! (an object's keys are strings), and an unknown value type is the first value's (widened), which
//! every other value must have. A spread of an `any` or `object` (`{ ...a }`) makes the literal
//! a `Record<string, any>`, filled at run time by the hook `spreadAny` with the keys of the
//! value held (`Intrinsic::AnyKeys`, then a member read of each).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::record::RecordKey;
use super::setters::synth;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, StmtKind as S, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The temporary a record literal is built in: no other value holds the record while its keys are
/// written, so no view of it does (`record_call.rs` `note_view_write`).
pub(crate) const FRESH_RECORD: &str = "<record literal>";

impl FnCx<'_, '_> {
    /// Reports why an object literal cannot build a `Record<k, ...>`, if it cannot: a bad key, an
    /// enum key, or a type-parameter key without a spread (which would bring every key).
    fn record_literal_unsupported(
        &mut self,
        k: TyId,
        props: &[ast::ObjectProp],
        span: Span,
    ) -> bool {
        if !self.check_record_key(k, span) {
            return true;
        }
        let enum_keys =
            matches!(self.cx.ty.kind(k), TyKind::Adt(..)) && self.cx.union_def(k).is_none();
        if enum_keys {
            let kn = self.cx.display(k);
            self.cx.err(
                format!("a `Record` keyed by the enum `{kn}` cannot be written as an object literal yet"),
                span,
            );
            return true;
        }
        let spread = props.iter().any(is_spread);
        !spread
            && self.reject_generic_key(
                k,
                "cannot build a {R} from an object literal without a spread",
                span,
            )
    }

    /// An object literal where `Record<K, V>` (`d`) is expected (`K` or `V` may be unknown:
    /// the error type).
    pub(super) fn record_literal(
        &mut self,
        d: DefId,
        k: TyId,
        v: TyId,
        props: &[ast::ObjectProp],
        span: Span,
    ) -> hir::Expr {
        let error = self.cx.ty.error;
        // `{ ...a }` of an `any`: a `Record<string, any>`.
        let dynamic = props.iter().any(|p| match p {
            ast::ObjectProp::Spread(e) if computed_entry(e).is_none() => {
                self.trial_type(e).is_some_and(|t| self.spreads_dynamic(t))
            }
            _ => false,
        });
        let (k, v) = match (dynamic, self.any_ty()) {
            (true, Some(any)) if v == error => (if k == error { self.cx.ty.str_ } else { k }, any),
            _ => (k, self.open_value(v, props)),
        };
        let spread = props.iter().any(is_spread);
        if (k != error && v != error) || (spread && v != error) || props.is_empty() {
            return self.record_literal_with(d, k, v, props, vec![], span);
        }
        let k = if k == error { self.cx.ty.str_ } else { k };
        if v != error {
            return self.record_literal_with(d, k, v, props, vec![], span);
        }
        // `{ ...r, a: 1 }` spreading a record: its value type (the first such record's).
        let spread_v = props.iter().find_map(|p| match p {
            ast::ObjectProp::Spread(e) if computed_entry(e).is_none() => self
                .trial_type(e)
                .and_then(|t| self.record_args(self.cx.ty.core(t).unwrap_or(t)))
                .map(|(_, v)| v),
            _ => None,
        });
        if let Some(v) = spread_v {
            return self.record_literal_with(d, k, v, props, vec![], span);
        }
        if !props.iter().any(|p| !is_spread(p)) {
            // Only spreads (`{ ...a, ...b }` where a `Record` of unknown value type is built).
            self.cx.error(
                Diagnostic::error("cannot infer the value type of this object literal", span)
                    .with_note("annotate it (`const o: Record<string, V> = { ... }`)"),
            );
            return self.error_expr(span);
        }
        // The value type is the first value's; the spreads must have it too (`[RECORD_EXTEND]`).
        let (v, pre) = self.record_literal_values(props, span);
        self.record_literal_with(d, k, v, props, pre, span)
    }

    /// The value type `v` where the expected record's holds a type argument still to be found
    /// (`T | undefined` in `g({ a: 1 })` for `g<T>(r: Partial<Record<string, T>>)`, or a
    /// `Record<string, T | undefined>`): the type of the first value that is there, widened, with
    /// `v`'s nothing. Any other `v`, or an unknown one, is itself.
    fn open_value(&mut self, v: TyId, props: &[ast::ObjectProp]) -> TyId {
        let (error, never) = (self.cx.ty.error, self.cx.ty.never);
        if v == error || !self.cx.ty.has_error(v) {
            return v;
        }
        let (p, n) = match *self.cx.ty.kind(v) {
            TyKind::Option(p, n) => (p, Some(n)),
            _ => (v, None),
        };
        let exp = Some(p).filter(|p| *p != error);
        let typed = |s: &mut Self, e: &ast::Expr| {
            s.trial_with(|lw| lw.expr(e, exp, crate::body::Want::Borrow).ty)
        };
        let found = props.iter().find_map(|p| {
            let t = match p {
                ast::ObjectProp::KeyValue(_, e) => typed(self, e)?,
                ast::ObjectProp::Shorthand(name) => {
                    let e = synth(ast::ExprKind::Ident(name.clone()), name.span);
                    typed(self, &e)?
                }
                ast::ObjectProp::Spread(e) => match computed_entry(e) {
                    Some((_, value)) => typed(self, value)?,
                    None => {
                        let t = self.trial_type(e)?;
                        self.record_args(self.cx.ty.core(t).unwrap_or(t))?.1
                    }
                },
                ast::ObjectProp::Method(_) => return None,
            };
            let t = self.cx.ty.core(t).unwrap_or(t);
            // `undefined` and `[]` say nothing of it.
            let empty = matches!(self.cx.ty.kind(t), TyKind::Array(e) if *e == never);
            (!empty && t != never && t != self.cx.ty.unit && !self.cx.ty.has_error(t))
                .then(|| self.cx.widened(t))
        });
        match (found, n) {
            (Some(t), Some(n)) => self.cx.ty.option_of(t, n),
            (Some(t), None) => t,
            // Only nothings (`g({})`): `undefined`.
            (None, Some(n)) if exp.is_none() => self.cx.ty.option_of(never, n),
            _ => v,
        }
    }

    /// The values of a record literal (with at least one key; spreads are skipped) whose value type
    /// is not known yet, checked: the first one gives the type, and the others must have it
    /// (a value that has not is reported, and replaced by an error expression).
    fn record_literal_values(
        &mut self,
        props: &[ast::ObjectProp],
        span: Span,
    ) -> (TyId, Vec<Option<hir::Expr>>) {
        let mut v = None;
        let mut pre = vec![];
        let mut other = None;
        for p in props {
            let h = match p {
                ast::ObjectProp::KeyValue(name, value) => {
                    self.prop_value(name, Some(value), v, true)
                }
                ast::ObjectProp::Shorthand(name) => self.prop_value(name, None, v, true),
                ast::ObjectProp::Spread(e) if computed_entry(e).is_some() => {
                    let (_, value) = computed_entry(e).expect("ICE: a computed entry");
                    self.expr(value, v, crate::body::Want::Move)
                }
                ast::ObjectProp::Spread(_) | ast::ObjectProp::Method(_) => {
                    pre.push(None);
                    continue;
                }
            };
            // `{ a: "x", b: "y" }` holds `string`s: literal types widen, as in array literals.
            let vt = match v {
                Some(vt) => vt,
                None => *v.insert(self.cx.widened(h.ty)),
            };
            let h = self.try_coerce(h, vt).unwrap_or_else(|h| {
                other.get_or_insert(h.ty);
                self.error_expr(h.span)
            });
            pre.push(Some(h));
        }
        let v = v.unwrap_or(self.cx.ty.error);
        if let Some(other) = other {
            self.mixed_record_values(v, other, span);
        }
        (v, pre)
    }

    /// Reports a record literal whose values have the types `v` and `other`.
    fn mixed_record_values(&mut self, v: TyId, other: TyId, span: Span) {
        let (vn, on) = (self.cx.display(v), self.cx.display(other));
        self.cx.error(
            Diagnostic::error(
                format!("the values of this object literal have different types (`{vn}` and `{on}`), but a `Record` has one value type"),
                span,
            )
            .with_note("`Object.values` and `Object.entries` return one value type: list the keys with `Object.keys`, or give the values one type (a union, or `Record<string, JsonValue>`)"),
        );
    }

    /// [`Self::record_literal`] with known `K` and `V`; `pre`: the values, already checked
    /// (by property; empty: none are).
    pub(super) fn record_literal_with(
        &mut self,
        d: DefId,
        k: TyId,
        v: TyId,
        props: &[ast::ObjectProp],
        pre: Vec<Option<hir::Expr>>,
        span: Span,
    ) -> hir::Expr {
        if self.record_literal_unsupported(k, props, span) {
            return self.error_expr(span);
        }
        let keys = self.record_keys(k);
        let ty = self.cx.ty.intern(TyKind::Adt(d, vec![k, v]));
        if let Some(taken) = self.record_spread_taken(ty, k, props, span) {
            return taken;
        }
        let new = self.mk(
            H::New {
                def: d,
                type_args: vec![k, v].into(),
                args: vec![],
            },
            ty,
            span,
        );
        let t = self.new_local(FRESH_RECORD, ty, false, span, LocalKind::Temp);
        let mut stmts = vec![hir::Stmt {
            kind: S::Let {
                local: t,
                init: Some(new),
            },
            span,
        }];
        let (seen, complete) =
            self.record_literal_entries((t, ty), k, props, pre, &mut stmts, span);
        if let (Some(keys), false) = (&keys, complete) {
            self.record_missing_keys(k, keys, &seen, span);
        }
        // Keys written as names: the literal keeps them in a static shape (record_shaped.rs).
        if let Some(shaped) = self.shaped_record_literal(k, ty, props, &mut stmts, span) {
            return shaped;
        }
        let value = self.mk(H::Local(t, UseMode::Move), ty, span);
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// `{ ...r }`, a literal whose only property spreads a `Record<string, V>` of its own type
    /// `ty`: std's `recordFromSpread(r)`, which gets `r` owned (moved where this is its last use,
    /// shared elsewhere) and gives it back as it is where no other reference reaches it, instead
    /// of copying every entry into a new record (#379); a view and the like are copied there,
    /// and, as `recordFromSpreadDefined` tests per record in a program that can define them, a
    /// record with properties `Object.defineProperty` defined. `None` for any other literal.
    fn record_spread_taken(
        &mut self,
        ty: TyId,
        k: TyId,
        props: &[ast::ObjectProp],
        span: Span,
    ) -> Option<hir::Expr> {
        let [ast::ObjectProp::Spread(e)] = props else {
            return None;
        };
        if computed_entry(e).is_some() || k != self.cx.ty.str_ || self.trial_type(e) != Some(ty) {
            return None;
        }
        // A program that loads the properties `Object.defineProperty` defines on records
        // (std/lang/record/symbols.velt, with spread_takes.velt's test of them) may have records
        // with such properties, which a spread leaves out: there std tests each record.
        let defined = self.has_record_method(velt_common::std_key!(record_spread_takes));
        let index = match defined {
            true => velt_common::std_hooks::hook_index::record_from_spread_defined,
            false => velt_common::std_hooks::hook_index::record_from_spread,
        };
        // Where std lacks the hook (a check without a loader), the literal copies as before.
        self.cx
            .hook_fn(&velt_common::std_hooks::HOOKS[index], span)?;
        let r = ty::Record::of(self.record_trap_spread(e));
        Some(match defined {
            true => hooks::record_from_spread_defined(vec![], r).check_exp(self, Some(ty), span),
            false => hooks::record_from_spread(vec![], r).check_exp(self, Some(ty), span),
        })
    }

    /// The calls that fill the record in the temporary `t` (of type `ty`) from `props`, onto
    /// `stmts`. Returns the keys set, and whether a spread may have set every key.
    pub(super) fn record_literal_entries(
        &mut self,
        (t, ty): (hir::LocalId, TyId),
        k: TyId,
        props: &[ast::ObjectProp],
        mut pre: Vec<Option<hir::Expr>>,
        stmts: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> (Vec<String>, bool) {
        let mut seen: Vec<String> = vec![];
        let mut complete = false;
        for (i, p) in props.iter().enumerate() {
            let recv = self.mk(H::Local(t, UseMode::Borrow), ty, span);
            let writes_at = self.cx.object_copies.record_writes.len();
            // Does the call note its own write (first, before its arguments')?
            let mut own = true;
            let call = match p {
                ast::ObjectProp::Spread(e) if computed_entry(e).is_some() => {
                    let (key, value) = computed_entry(e).expect("ICE: a computed entry");
                    let key = RecordKey::Computed(key);
                    match pre.get_mut(i).and_then(Option::take) {
                        Some(h) => self.record_put_checked(recv, key, h, e.span),
                        None => self.record_call_keyed(
                            recv,
                            velt_common::std_key!(record_put),
                            key,
                            std::slice::from_ref(value),
                            e.span,
                        ),
                    }
                }
                ast::ObjectProp::Spread(e)
                    if self.trial_type(e).is_some_and(|t| self.spreads_dynamic(t)) =>
                {
                    complete = true;
                    own = false;
                    // Into `Record<string, number>`: each value converted, a `TypeError` for one
                    // that is no number.
                    let values = self.record_args(ty).filter(|a| a.0 == self.cx.ty.str_);
                    if values.is_some_and(|(_, v)| self.cx.dynamic(v).is_none()) {
                        self.spread_any_converted((t, ty), e, stmts);
                        continue;
                    }
                    if self.spread_any_with_symbols((t, ty), e, stmts) {
                        continue;
                    }
                    match self.spread_any(recv, ty, e) {
                        Some(call) => call,
                        None => continue,
                    }
                }
                ast::ObjectProp::Spread(e) if self.spreads_fitting_object(e, ty) => {
                    complete = true;
                    self.spread_fitting_object((t, ty), e, stmts);
                    continue;
                }
                ast::ObjectProp::Spread(e) => {
                    // `...r` of a `Record | null` (or `| undefined`) copies nothing when `r` is
                    // nothing, as in JavaScript.
                    let spread = self.trial_type(e);
                    let nullable = spread.is_some_and(|t| self.cx.ty.core(t).is_some());
                    complete = !nullable;
                    // Only `record_extend` notes its write (`record_call`).
                    own = !nullable && !spread.is_some_and(|t| self.spreads_other_values(t, ty));
                    if spread.is_some_and(|t| self.spreads_other_values(t, ty)) {
                        let x = match nullable {
                            true => self.record_trap_spread_maybe(e, stmts),
                            false => self.record_trap_spread(e),
                        };
                        let args = [x, identity_arrow(e.span), identity_arrow(e.span)];
                        self.record_call(
                            recv,
                            velt_common::std_key!(record_extend_from),
                            &args,
                            e.span,
                        )
                    } else {
                        let m = if nullable {
                            velt_common::std_key!(record_extend_maybe)
                        } else {
                            velt_common::std_key!(record_extend)
                        };
                        let x = match nullable {
                            true => self.record_trap_spread_maybe(e, stmts),
                            false => self.record_trap_spread(e),
                        };
                        self.record_call(recv, m, std::slice::from_ref(&x), e.span)
                    }
                }
                ast::ObjectProp::KeyValue(name, _) | ast::ObjectProp::Shorthand(name) => {
                    let pre = pre.get_mut(i).and_then(Option::take);
                    match self.record_literal_entry(recv, k, p, name, pre, &mut seen, span) {
                        Some(call) => call,
                        None => continue,
                    }
                }
                ast::ObjectProp::Method(_) => continue,
            };
            if own {
                self.unnote_literal_write(writes_at, ty);
            }
            stmts.push(hir::Stmt {
                kind: S::Expr(call),
                span,
            });
        }
        (seen, complete)
    }

    /// The set or spread that filled a new literal of type `ty`, noted at `at` (a call that notes
    /// its own write does so before its arguments'), is no write to a record anyone else holds:
    /// `crate::object_copies` doesn't count it (writes inside its value still count).
    pub(super) fn unnote_literal_write(&mut self, at: usize, ty: TyId) {
        let writes = &mut self.cx.object_copies.record_writes;
        if writes.get(at).is_some_and(|w| w.0 == ty) {
            writes.remove(at);
        }
    }

    /// `...e` of an `any` into the record in temporary `t` (of type `ty`) of another value type:
    /// its members into a `Record<string, any>`, then those converted one by one.
    pub(super) fn spread_any_converted(
        &mut self,
        (t, ty): (hir::LocalId, TyId),
        e: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) {
        let span = e.span;
        let (str_, Some(any)) = (self.cx.ty.str_, self.any_ty()) else {
            return;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(ty).clone() else {
            return;
        };
        let inner_ty = self.cx.ty.intern(TyKind::Adt(d, vec![str_, any]));
        let new = self.mk(
            H::New {
                def: d,
                type_args: vec![str_, any].into(),
                args: vec![],
            },
            inner_ty,
            span,
        );
        let inner = self.new_local("<spread>", inner_ty, false, span, LocalKind::Temp);
        stmts.push(hir::Stmt {
            kind: S::Let {
                local: inner,
                init: Some(new),
            },
            span,
        });
        let props = [ast::ObjectProp::Spread(e.clone())];
        self.record_literal_entries((inner, inner_ty), str_, &props, vec![], stmts, span);
        let name = format!("<converted@{}>", span.lo);
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.names.insert(name.clone(), inner);
        }
        let ident = ast::Ident { name, span };
        let source = synth(ast::ExprKind::Ident(ident), span);
        let args = [source, identity_arrow(span), identity_arrow(span)];
        let recv = self.mk(H::Local(t, UseMode::Borrow), ty, span);
        let call = self.record_call(recv, velt_common::std_key!(record_extend_from), &args, span);
        stmts.push(hir::Stmt {
            kind: S::Expr(call),
            span,
        });
    }

    /// Reports the `keys` of the closed key type `k` that a literal (at `span`) left out.
    fn record_missing_keys(&mut self, k: TyId, keys: &[String], seen: &[String], span: Span) {
        let missing: Vec<String> = keys
            .iter()
            .filter(|k| !seen.contains(k))
            .map(|k| format!("\"{k}\""))
            .collect();
        if missing.is_empty() {
            return;
        }
        let kn = self.cx.display(k);
        self.cx.err(
            format!(
                "missing key {} in a `Record<{kn}, ...>` literal",
                missing.join(", ")
            ),
            span,
        );
    }

    /// The `[RECORD_SET]` call for key `name` of a record literal (`None`: reported, or not a key of a
    /// closed record); `pre`: its value, already checked.
    #[allow(clippy::too_many_arguments)] // the entry, its literal and the keys seen so far
    fn record_literal_entry(
        &mut self,
        recv: hir::Expr,
        k: TyId,
        p: &ast::ObjectProp,
        name: &ast::Ident,
        pre: Option<hir::Expr>,
        seen: &mut Vec<String>,
        span: Span,
    ) -> Option<hir::Expr> {
        // `[KEY]` with a module constant holding a string: the string is the key.
        let resolved;
        let name = if crate::symbols::is_computed_key(name) {
            resolved = ast::Ident {
                name: self.cx.member_key(self.module, name),
                span: name.span,
            };
            &resolved
        } else {
            name
        };
        // `[KEY]` with a symbol constant: an entry of the record's symbol table.
        let computed =
            matches!(p, ast::ObjectProp::KeyValue(w, _) if crate::symbols::is_computed_key(w));
        if k == self.cx.ty.str_
            && computed
            && name
                .name
                .starts_with(crate::property_order::SYMBOL_KEY_PREFIX)
        {
            let ast::ObjectProp::KeyValue(written, value) = p else {
                return None;
            };
            let inner = written.name.trim_start_matches('[').trim_end_matches(']');
            let sym = synth(
                ast::ExprKind::Ident(ast::Ident {
                    name: inner.to_string(),
                    span: written.span,
                }),
                written.span,
            );
            let key = RecordKey::Index(&sym);
            return Some(match pre {
                Some(h) => self.record_set_checked(recv, key, h, span),
                None => self.record_call_keyed(
                    recv,
                    velt_common::std_key!(record_set),
                    key,
                    std::slice::from_ref(value),
                    span,
                ),
            });
        }
        if self.record_keys(k).is_some() && !self.record_has_key(k, &name.name, name.span) {
            return None;
        }
        if seen.contains(&name.name) {
            self.cx.err(
                format!("duplicate key `{}` in object literal", name.name),
                name.span,
            );
            return None;
        }
        seen.push(name.name.clone());
        let key = RecordKey::Name(name);
        if let Some(h) = pre {
            return Some(self.record_set_checked(recv, key, h, span));
        }
        let value = match p {
            ast::ObjectProp::KeyValue(_, value) => value.clone(),
            _ => synth(ast::ExprKind::Ident(name.clone()), name.span),
        };
        // A promise as a value of a `Record` of promises goes into the site the literal is
        // stored into, as `r[k] = p` does (`throws::promise_sites`).
        let pushed = self.cx.fn_sites.target.map(|s| (value.span, s));
        let outer = std::mem::replace(&mut self.cx.fn_sites.push, pushed);
        let set = self.record_call_keyed(
            recv,
            velt_common::std_key!(record_set),
            key,
            std::slice::from_ref(&value),
            span,
        );
        self.cx.fn_sites.push = outer;
        Some(set)
    }

    /// Is `t` (or it or nothing) a record of `to`'s key type with another value type (`...r` of
    /// a `Record<string, string>` into a `Record<string, any>`), or one keyed by string literals
    /// into a record keyed by `string` (`Record<"a" | "b", string>`)? Its keys and values are
    /// converted one by one into the new record (`[RECORD_EXTEND_FROM]`), which is a new object, as in
    /// JavaScript.
    fn spreads_other_values(&mut self, t: TyId, to: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        match (self.record_args(t), self.record_args(to)) {
            (Some((k, v)), Some((l, w))) => {
                let keys = k == l || (l == self.cx.ty.str_ && self.string_literal_keys(k));
                keys && (v != w || k != l) && !self.cx.ty.has_error(v)
            }
            _ => false,
        }
    }

    /// Is `k` a string literal type or a union of them (a closed record's keys)?
    fn string_literal_keys(&mut self, k: TyId) -> bool {
        let members = self.cx.union_members(k).unwrap_or_else(|| vec![k]);
        members
            .iter()
            .all(|m| matches!(self.cx.lit_value(*m), Some(hir::LitValue::Str(_))))
    }

    /// Is `t` a dynamic type an object spread takes (`any`, `object`; also `| null`)? An
    /// `unknown` is not one (TypeScript's TS2698).
    pub(super) fn spreads_dynamic(&self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        self.cx
            .dynamic(t)
            .is_some_and(|d| d != crate::any::Dynamic::Unknown)
    }

    /// `spreadAny(r, e)` for the spread `...e` of an `any` into the record literal whose
    /// temporary `recv` (of type `ty`) reads; `None` when reported.
    fn spread_any(&mut self, recv: hir::Expr, ty: TyId, e: &ast::Expr) -> Option<hir::Expr> {
        let value_any = self.record_args(ty).is_some_and(|(k, v)| {
            k == self.cx.ty.str_ && self.cx.dynamic(v) == Some(crate::any::Dynamic::Any)
        });
        let H::Local(t, _) = recv.kind else {
            return None;
        };
        if !value_any {
            let tn = self.cx.display(ty);
            self.cx.error(
                Diagnostic::error(
                    format!("spreading an `any` into a `{tn}` is not supported yet (#924)"),
                    e.span,
                )
                .with_note(
                    "build a `Record<string, any>` (`const o: Record<string, any> = { ...a }`)",
                ),
            );
            return None;
        }
        let name = format!("<spread@{}>", e.span.lo);
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.names.insert(name.clone(), t);
        }
        let ident = |n: &str| {
            synth(
                ast::ExprKind::Ident(ast::Ident {
                    name: n.to_string(),
                    span: e.span,
                }),
                e.span,
            )
        };
        let (r, v) = (ty::Record::of(ident(&name)), ty::Any::of(e.clone()));
        // In a program that loads `Proxy`: `spread_any_with_symbols`.
        let call = hooks::spread_any(r, v).ast(e.span);
        // The keys and values are read through the value's descriptor.
        self.note_dyn_members();
        Some(self.expr(&call, None, crate::body::Want::Move))
    }
}

/// `(#value) => #value`: converts a spread record's key or value where the new record's is
/// expected.
fn identity_arrow(span: Span) -> ast::Expr {
    let name = ast::Ident {
        name: "#value".into(),
        span,
    };
    let body = synth(ast::ExprKind::Ident(name.clone()), span);
    let param = ast::ArrowParam {
        name,
        pattern: None,
        ty: None,
        default: None,
        optional: false,
        rest: false,
    };
    synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![param].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(body)),
            is_async: false,
        },
        span,
    )
}

/// The key and value of `{ [key]: value }` with a key known only at run time, which the parser
/// writes as a spread of a call of the prelude's `computedKey` (`ast::COMPUTED_KEY_FN`).
pub(crate) fn computed_entry(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Expr)> {
    let ast::ExprKind::Call {
        callee,
        args,
        type_args,
        ..
    } = &e.kind
    else {
        return None;
    };
    match (&callee.kind, args.as_slice()) {
        (ast::ExprKind::Ident(f), [key, value])
            if f.name == ast::COMPUTED_KEY_FN && type_args.is_empty() =>
        {
            Some((key, value))
        }
        _ => None,
    }
}

/// Is `p` a spread (`...e`, not a computed-key entry)?
fn is_spread(p: &ast::ObjectProp) -> bool {
    matches!(p, ast::ObjectProp::Spread(e) if computed_entry(e).is_none())
}

/// Does an object literal have a property with a computed key known only at run time?
pub(crate) fn has_computed_entry(props: &[ast::ObjectProp]) -> bool {
    props
        .iter()
        .any(|p| matches!(p, ast::ObjectProp::Spread(e) if computed_entry(e).is_some()))
}
