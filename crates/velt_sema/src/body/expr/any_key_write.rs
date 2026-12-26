//! Reads and writes of a record under a key typed `any` (`in_any_key.rs` converts the key), where
//! more than the key's conversion is needed: a write converts the key after its value has run, as
//! JavaScript does; the value of an assignment is the value assigned, not the entry read again,
//! which would convert the key once more; and what the key holds picks the call, so that a string
//! costs what a string key does.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::{block, stmt};
use super::assign_paths::is_pure_value;
use super::dynamic_arith::DynRmw;
use super::method_value::{path_text, strip_parens};
use super::record::{record_parts, RecordKey};
use super::setters::synth;
use crate::body::places::{is_place, quiet_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, LocalId, TyId, UseMode};

const RECORD: &str = "<any-key record>";
const KEY: &str = "<any-key key>";
const VALUE: &str = "<any-key value>";
const NAME: &str = "<any-key name>";

/// [`FnCx::string_key_set`]'s assignment under a string key.
pub(super) struct StringKeySet {
    /// Whether the key holds a string.
    test: hir::Expr,
    set: hir::Expr,
    /// The variable naming the array's element, where the key is one, and the element.
    bound: Option<(LocalId, hir::Expr)>,
}

impl FnCx<'_, '_> {
    /// The value type of the record `obj` where this is a write `obj[k] = v` with a key `k` typed
    /// `any` whose value runs something: JavaScript converts the key (a `toString()` of the
    /// object held) only after the value.
    pub(super) fn converts_after_value(
        &mut self,
        obj: &hir::Expr,
        method: &str,
        k: &ast::Expr,
        rest: &[ast::Expr],
        checked: Option<&hir::Expr>,
    ) -> Option<TyId> {
        let runs = match checked {
            Some(v) => !runs_nothing(v),
            // `r[k] + 1` of `r[k] += 1` converts the key to read the entry.
            None => (rest.iter()).any(|v| !is_pure_value(v) || reads_element(v)),
        };
        let (key, v) = self.record_args(obj.ty)?;
        let write = method == velt_common::std_key!(record_set) && key == self.cx.ty.str_;
        let late = write && runs && self.trial_type(k).is_some_and(|t| self.any_key_type(t));
        late.then_some(v)
    }

    /// A write [`Self::converts_after_value`] found: the record, the key and the value (of type
    /// `v`) are evaluated first, then the key converted and the entry written.
    pub(super) fn any_key_after_value(
        &mut self,
        obj: hir::Expr,
        k: &ast::Expr,
        v: TyId,
        rest: &[ast::Expr],
        checked: Option<hir::Expr>,
        span: Span,
    ) -> hir::Expr {
        self.push_scope();
        let mut stmts = vec![];
        let fixed = !rest.is_empty() && rest.iter().all(assigns_nothing);
        let obj = self.any_key_record(obj, fixed, &mut stmts);
        let key = self.any_key_held(k, fixed, &mut stmts);
        let value = match (checked, rest) {
            (None, [value]) => self.expr_coerce(value, v, Want::Move),
            (checked, _) => checked.expect("ICE: a record write without a value"),
        };
        let ty = value.ty;
        let l = self.bind_temp(VALUE, value, &mut stmts);
        let value = self.read_temp(l, ty, span);
        let set = velt_common::std_key!(record_set);
        let set = self.record_call_at(obj, set, RecordKey::Index(&key), &[], Some(value), span);
        self.pop_scope();
        let ty = set.ty;
        self.mk(H::Block(block(stmts, Some(set), span)), ty, span)
    }

    /// `target = value` / `target op= value` (`op` not logical) for a key of the checked record
    /// `obj`, and whether the result is the assignment's value: under a key typed `any` it is,
    /// where a value is wanted (`as_value`), as reading the entry back would convert the key again.
    pub(super) fn record_assign_as(
        &mut self,
        obj: hir::Expr,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> (hir::Expr, bool) {
        let obj = match op {
            Some(op) => {
                let rmw = DynRmw::Assign(op, value);
                match self.any_record_rmw(obj, target, rmw, as_value, span) {
                    Ok(h) => return (h, as_value),
                    Err(obj) => obj,
                }
            }
            None => obj,
        };
        let obj = match as_value {
            true => match self.any_key_assign_value(obj, op, target, value, span) {
                Ok(h) => return (h, true),
                Err(obj) => obj,
            },
            false => obj,
        };
        let (object, key) = record_parts(target);
        let set = self.record_assign(obj, object, key, op, target, value, span);
        (set, false)
    }

    /// `r[k] = v` or `r[k] op= v` used as a value, `k` typed `any`: the value assigned (module
    /// docs). `Err` gives the checked record `obj` back for any other target.
    fn any_key_assign_value(
        &mut self,
        obj: hir::Expr,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let (_, RecordKey::Index(k)) = record_parts(target) else {
            return Err(obj);
        };
        let Some((key, v)) = self.record_args(obj.ty) else {
            return Err(obj);
        };
        if key != self.cx.ty.str_
            || (op.is_some() && !self.open_compound_reads(v))
            || !(self.trial_type(k)).is_some_and(|t| self.any_key_type(t))
        {
            return Err(obj);
        }
        if !self.require_mutable(&obj, "assign to a key of") {
            self.check_args_loose(std::slice::from_ref(value));
            return Ok(self.error_expr(span));
        }
        let site = self.site_of_value(&obj).map(|s| (value.span, s));
        self.push_scope();
        let mut stmts = vec![];
        let fixed = assigns_nothing(value);
        let named_record = op.is_some();
        let obj = self.any_key_record(obj, fixed && !named_record, &mut stmts);
        let key = self.any_key_held(k, fixed, &mut stmts);
        let new = match op {
            None => value.clone(),
            Some(op) => {
                let old = ast::ExprKind::Index {
                    object: Box::new(named(RECORD, span)),
                    index: Box::new(key.clone()),
                    more: vec![],
                    optional: false,
                };
                let kind = ast::ExprKind::Binary {
                    op,
                    lhs: Box::new(synth(old, target.span)),
                    rhs: Box::new(value.clone()),
                };
                synth(kind, span)
            }
        };
        let outer = std::mem::replace(&mut self.cx.fn_sites.push, site);
        let new = self.expr_coerce(&new, v, Want::Move);
        let l = self.bind_temp(VALUE, new, &mut stmts);
        let mut stored = self.mk(H::Local(l, UseMode::Borrow), v, span);
        stored = self.share_if_place(stored);
        let set = self.record_set_checked(obj, RecordKey::Index(&key), stored, span);
        self.cx.fn_sites.push = outer;
        stmts.push(stmt(hir::StmtKind::Expr(set), span));
        let value = self.read_temp(l, v, span);
        self.pop_scope();
        self.unnarrow_fields(target);
        Ok(self.mk(H::Block(block(stmts, Some(value), span)), v, span))
    }

    /// `r[k] op= n` for a number `n` under a key typed `any`, a variable or an element of one:
    /// `set` of the variable naming the string `k` holds, read in the box holding it, once for
    /// the read and the write (`value`: `n`, or `None` for `r[k]++`). (Any other key is converted
    /// for each of them, as JavaScript does.) `None` where something else runs or `k` may be
    /// assigned meanwhile.
    pub(super) fn string_key_set(
        &mut self,
        obj: &hir::Expr,
        key: &RecordKey<'_>,
        value: Option<&ast::Expr>,
        span: Span,
        set: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> Option<StringKeySet> {
        let RecordKey::Index(k) = key else {
            return None;
        };
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let number = value.is_none_or(|value| match &value.kind {
            ast::ExprKind::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. }) => true,
            ast::ExprKind::Ident(_) => self.trial_type(value) == Some(f64_),
            _ => false,
        });
        let element = matches!(k.kind, ast::ExprKind::Index { .. });
        if !number
            || !(element || matches!(k.kind, ast::ExprKind::Ident(_)))
            || self.record_args(obj.ty) != Some((str_, f64_))
            || !(self.trial_type(k)).is_some_and(|t| self.any_key_type(t))
        {
            return None;
        }
        let mut held = unshared_place(self.expr(k, None, Want::Borrow));
        set_place_mode(&mut held, UseMode::Borrow);
        let stays = match &held.kind {
            // Only a proxy's trap could change the array between the read and the write.
            H::Index { base, .. } => {
                quiet_place(&held) && self.only_written_here(base) && !self.uses_proxy()
            }
            _ => self.only_written_here(&held),
        };
        if !stays {
            return None;
        }
        let mut bound = None;
        if element {
            let l = self.new_local(KEY, held.ty, false, span, LocalKind::Elem);
            let at = self.mk(H::Local(l, UseMode::Borrow), held.ty, span);
            bound = Some((l, std::mem::replace(&mut held, at)));
        }
        let test = self.holds_string(&held);
        let text = self.mk(H::Downcast(Box::new(held)), str_, span);
        self.push_scope();
        let l = self.text_name(span);
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        scope.names.insert(NAME.to_string(), l);
        let name = named(NAME, span);
        let set = set(self, &name);
        self.pop_scope();
        let set = self.bound_to(Some((l, text)), set);
        Some(StringKeySet { test, set, bound })
    }

    /// [`Self::string_key_set`] for `r[k] = (r[k] ?? 0) + 1`: a value that only computes with the
    /// entry written (`r` being `object`) and numbers.
    pub(super) fn string_key_count(
        &mut self,
        obj: &hir::Expr,
        object: &ast::Expr,
        key: &RecordKey<'_>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<StringKeySet> {
        let RecordKey::Index(k) = key else {
            return None;
        };
        let entry = (path_text(object)?, key_text(k)?);
        // (Checked with the key itself first: nothing is made for another value.)
        if !reads_element(value) || !self.computes_with(value, &entry) {
            return None;
        }
        self.string_key_set(obj, key, None, span, |cx, name| {
            let index = ast::ExprKind::Index {
                object: Box::new(object.clone()),
                index: Box::new(name.clone()),
                more: vec![],
                optional: false,
            };
            let (at, value) = (synth(index, span), under_name(value, name));
            let name = RecordKey::Index(name);
            cx.record_assign(obj.clone(), object, name, None, &at, &value, span)
        })
    }

    /// Does `e` only compute with the `entry` (the record's and the key's text), number literals
    /// and variables that hold numbers?
    fn computes_with(&mut self, e: &ast::Expr, entry: &(String, String)) -> bool {
        use ast::ExprKind as E;
        match &e.kind {
            E::Paren(x) => self.computes_with(x, entry),
            E::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. }) => true,
            E::Ident(_) => self.trial_type(e) == Some(self.cx.ty.f64),
            E::Index { .. } => is_entry(e, entry),
            E::Binary { op, lhs, rhs } => {
                use ast::BinaryOp::{Add, Div, Mul, Nullish, Sub};
                matches!(op, Add | Sub | Mul | Div | Nullish)
                    && self.computes_with(lhs, entry)
                    && self.computes_with(rhs, entry)
            }
            _ => false,
        }
    }

    /// `set`, or the assignment `string` where the key holds a string.
    pub(super) fn pick_string_key(&mut self, string: StringKeySet, set: hir::Expr) -> hir::Expr {
        let picked = self.pick(string.test, string.set, set);
        self.bound_to(string.bound, picked)
    }

    /// The call of `Record`'s `method` on `obj` under the `any` `key` (checked, and as written):
    /// one with the string it holds, read in place, and one with any other property key, which may
    /// be a symbol in a program whose records take them. `value`: the value written, as written or
    /// checked, which runs nothing.
    pub(super) fn any_key_split(
        &mut self,
        obj: hir::Expr,
        method: &str,
        (written, key): (RecordKey<'_>, hir::Expr),
        value: (&[ast::Expr], Option<hir::Expr>),
        span: Span,
    ) -> hir::Expr {
        self.push_scope();
        let mut stmts = vec![];
        let obj = match quiet_place(&obj) {
            true => obj,
            false => self.any_key_record(obj, false, &mut stmts),
        };
        // An element (`r[ks[i]]`) is found once, and read where it is: what runs code for its text
        // takes a share first (`any_key_of`).
        let key = unshared_place(key);
        let mut element = None;
        let key = match quiet_place(&key) {
            _ if is_place(&key) && through_element(&key) => {
                let ty = key.ty;
                let l = self.new_local(KEY, ty, false, span, LocalKind::Elem);
                let mut at = key;
                set_place_mode(&mut at, UseMode::Borrow);
                element = Some((l, at));
                self.mk(H::Local(l, UseMode::Borrow), ty, span)
            }
            true => key,
            false => {
                let ty = key.ty;
                let l = self.bind_temp(KEY, key, &mut stmts);
                self.mk(H::Local(l, UseMode::Borrow), ty, span)
            }
        };
        let call = self.any_key_call(obj, method, (written, key), value, span);
        let call = self.bound_to(element, call);
        self.pop_scope();
        // No scope of its own where nothing is bound: the key's text is freed with the statement,
        // after `r[k]!` tested the entry.
        if stmts.is_empty() {
            return call;
        }
        let ty = call.ty;
        self.mk(H::Block(block(stmts, Some(call), span)), ty, span)
    }

    /// A variable for the string in an `any`'s box: as a `for…of` variable, it never owns what it
    /// names, which other values may hold too.
    fn text_name(&mut self, span: Span) -> LocalId {
        let str_ = self.cx.ty.str_;
        self.new_local(NAME, str_, false, span, LocalKind::Elem)
    }

    /// `body` with the variable of `element` naming the place there.
    fn bound_to(&mut self, element: Option<(LocalId, hir::Expr)>, body: hir::Expr) -> hir::Expr {
        let Some((l, at)) = element else {
            return body;
        };
        let (ty, span) = (body.ty, body.span);
        let pat = self.pat(hir::PatKind::Binding(l, UseMode::Borrow), at.ty, span);
        let (scrutinee, guard) = (Box::new(at), None);
        let arms = vec![hir::Arm { pat, guard, body }];
        self.mk(H::Match { scrutinee, arms }, ty, span)
    }

    /// The calls of [`Self::any_key_split`], of a record and a key that are places.
    fn any_key_call(
        &mut self,
        obj: hir::Expr,
        method: &str,
        (written, key): (RecordKey<'_>, hir::Expr),
        value: (&[ast::Expr], Option<hir::Expr>),
        span: Span,
    ) -> hir::Expr {
        let test = self.holds_string(&key);
        let str_ = self.cx.ty.str_;
        let mut place = key.clone();
        set_place_mode(&mut place, UseMode::Borrow);
        let text = self.mk(H::Downcast(Box::new(place)), str_, span);
        let (rest, checked) = value;
        // By the method: a parameter's mode is inferred later.
        let looked_up = method != velt_common::std_key!(record_set);
        // A key only looked up is read in the box holding it; one that is written is a share of the
        // text there, by a name that never owns it (`text_name`): the box may have other owners.
        let text = match looked_up {
            true => text,
            false => {
                let l = self.text_name(span);
                let name = self.mk(H::Local(l, UseMode::Borrow), str_, span);
                let name = self.share_if_place(name);
                self.bound_to(Some((l, text)), name)
            }
        };
        let other = self.any_converted_key(key, true);
        if !looked_up && other.ty == str_ {
            let text = (written, Some(self.pick(test, text, other)));
            return self.record_call_text(obj, method, text, rest, checked, span);
        }
        let text = (written, Some(text));
        let then = self.record_call_text(obj.clone(), method, text, rest, checked.clone(), span);
        let els = self.with_temp(NAME, other, span, span, |cx, name| {
            let name = RecordKey::Index(name);
            cx.record_call_at(obj, method, name, rest, checked, span)
        });
        // The hook that throws a trap's errors gives a `V | undefined`, an `any` at `V = any`.
        let els = self.coerce(els, then.ty);
        self.pick(test, then, els)
    }

    /// The record `obj` held for the statement in [`RECORD`], or itself where it stays the same
    /// one: a variable, where the value to come assigns none (`fixed`) and no call can.
    fn any_key_record(
        &mut self,
        obj: hir::Expr,
        fixed: bool,
        stmts: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let obj = self.unview(obj);
        if fixed && self.only_written_here(&obj) {
            return obj;
        }
        let obj = self.share_if_place(obj);
        let (ty, span) = (obj.ty, obj.span);
        let l = self.bind_temp(RECORD, obj, stmts);
        self.mk(H::Local(l, UseMode::Borrow), ty, span)
    }

    /// The key `k`, an `any`, held in [`KEY`], or itself where it stays the same value, as
    /// [`any_key_record`](Self::any_key_record).
    fn any_key_held(
        &mut self,
        k: &ast::Expr,
        fixed: bool,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        let mut h = self.expr(k, None, Want::Borrow);
        set_place_mode(&mut h, UseMode::Borrow);
        if fixed && self.only_written_here(&h) {
            return k.clone();
        }
        let h = self.share_if_place(h);
        self.bind_temp(KEY, h, stmts);
        named(KEY, k.span)
    }
}

/// The place `e` is a share of, else `e`.
fn unshared_place(e: hir::Expr) -> hir::Expr {
    match e.kind {
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            mut args,
        } if args.len() == 1 && is_place(&args[0]) => args.remove(0),
        kind => hir::Expr { kind, ..e },
    }
}

/// Does the place `e` go through an element (`xs[i]`, `xs[i].f`), which is looked up at each read?
fn through_element(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Index { .. } => true,
        H::Field { base, .. } | H::UnwrapSome(base, _) | H::Downcast(base) => through_element(base),
        H::UnwrapVariant { expr: base, .. } => through_element(base),
        _ => false,
    }
}

/// Does evaluating `v` run nothing: a literal, a variable, or a share of one?
fn runs_nothing(v: &hir::Expr) -> bool {
    match &v.kind {
        H::Lit(_) | H::Local(..) => true,
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => args.iter().all(runs_nothing),
        _ => false,
    }
}

/// The variable `name`.
fn named(name: &str, span: Span) -> ast::Expr {
    let name = name.into();
    synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
}

/// Does `e` read an element or an entry (`xs[i]`, `r[k]`)?
fn reads_element(e: &ast::Expr) -> bool {
    holds(e, |e| matches!(e, ast::ExprKind::Index { .. }))
}

/// Does `e` assign no variable (nor a nested function in it, which may run in it)?
pub(super) fn assigns_nothing(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    !holds(e, |e| matches!(e, E::Assign { .. } | E::Update { .. }))
}

/// Is `e` or an expression in it one `is` takes?
fn holds(e: &ast::Expr, is: fn(&ast::ExprKind) -> bool) -> bool {
    struct Holds(fn(&ast::ExprKind) -> bool, bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Holds {
        fn expr(&mut self, e: &'a ast::Expr) {
            self.1 |= (self.0)(&e.kind);
        }
    }
    let mut found = Holds(is, false);
    velt_syntax::visit::walk_expr(e, &mut found);
    found.1
}

/// The text of a key that is a variable, a path of fields, or an element of one (`ks[i]`).
fn key_text(k: &ast::Expr) -> Option<String> {
    match &strip_parens(k).kind {
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } if more.is_empty() => Some(format!("{}[{}]", path_text(object)?, path_text(index)?)),
        _ => path_text(k),
    }
}

/// Is `e` the read `r[k]` of the record and the key with these texts?
fn is_entry(e: &ast::Expr, (record, key): &(String, String)) -> bool {
    match &e.kind {
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } => {
            more.is_empty()
                && path_text(object).as_ref() == Some(record)
                && key_text(index).as_ref() == Some(key)
        }
        _ => false,
    }
}

/// `e`, which [`FnCx::computes_with`] took, reading the entry under the key `name`.
fn under_name(e: &ast::Expr, name: &ast::Expr) -> ast::Expr {
    use ast::ExprKind as E;
    let mut e = e.clone();
    match &mut e.kind {
        E::Index { index, .. } => **index = name.clone(),
        E::Paren(x) => **x = under_name(x, name),
        E::Binary { lhs, rhs, .. } => {
            **lhs = under_name(lhs, name);
            **rhs = under_name(rhs, name);
        }
        _ => {}
    }
    e
}
