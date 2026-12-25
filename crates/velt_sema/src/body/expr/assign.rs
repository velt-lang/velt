//! Assignment, compound assignment and `++`/`--` (the ternary operator is ternary.rs's).
//! Targets that name a setter are handed to [`setters`](super::setters).

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::Rmw;
use super::any_text::Hint;
use super::dynamic_arith::DynRmw;
use super::element_value::ElementWrite;
use super::ops::hir_binop;
use super::{assign_checks::assigned_literal, assign_paths::is_plain_path};
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::hir::{self, BinOp, ExprKind as H, TyId};

/// What an assignment writes to.
pub(super) enum AssignTarget {
    /// A writable place (`BorrowMut` modes).
    Place(hir::Expr),
    /// `obj.name` where `name` is a setter, or a field written through an interface
    /// (`iface_write`): the checked receiver.
    Setter(hir::Expr),
    /// `r[k]` / `r.name` of a `Record`: the checked record.
    Record(hir::Expr),
    /// `xs[i]` of a std class with `[INDEX]` / `[SET_INDEX]` (`indexers`): the checked object.
    Indexer(hir::Expr),
    /// `x.f` / `x[k]` of an `any` (`dynamic_write`): the checked receiver, and the type a value
    /// written is checked as first (`(x as Record<K, V>)[k]`, `any_record_cast.rs`).
    Dynamic(hir::Expr, Option<TyId>),
    /// `x[k]` of a type parameter's value by a key known per instantiation (`key_index.rs`).
    Keyed(hir::Expr, hir::Expr),
}

impl FnCx<'_, '_> {
    /// Resolve an assignment target to a writable place or a setter. Reports errors.
    pub(super) fn assign_target(&mut self, target: &ast::Expr, span: Span) -> Option<AssignTarget> {
        if self.reject_env_assign(target)
            || self.reject_argv_assign(target)
            || self.per_use_const_write(target)
        {
            return None;
        }
        if let ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } =
            &target.kind
        {
            let object = crate::body::switch::cases::strip_parens(object);
            let cast = matches!(object.kind, ast::ExprKind::Cast { .. });
            self.written_cast = cast.then_some(object.span);
            self.cx.added_keys.expect(object);
        }
        let place = match &target.kind {
            ast::ExprKind::Paren(inner) => return self.assign_target(inner, span),
            ast::ExprKind::Ident(id) => self.assign_local(id, span),
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } => {
                if let Some(place) = self.static_field_target(object, prop) {
                    return place.map(AssignTarget::Place);
                }
                if let Some(t) = self.any_as_record_target(object) {
                    return t;
                }
                let obj = self.member_assign_receiver(object, &prop.name);
                let obj = match self.dynamic_write_receiver(obj) {
                    Ok(d) => return d.map(|d| AssignTarget::Dynamic(d, None)),
                    // A class instance brand's fields are its class's (`crate::brands`).
                    Err(obj) => self.unbrand_instance(obj),
                };
                let obj = self.record_in_record(obj, &prop.name);
                if self.record_args(obj.ty).is_some() {
                    return Some(AssignTarget::Record(obj));
                }
                self.note_field_write(obj.ty, prop);
                self.frozen_write_check(object, obj.ty, prop, target.span);
                if prop.name == "length" && self.cx.ty.array_elem(obj.ty).is_some() {
                    self.frozen_array_write_check(object, obj.ty, None, target.span);
                }
                if let Some(ok) = self.iface_write_target(obj.ty, prop) {
                    return ok.then_some(AssignTarget::Setter(obj));
                }
                if self.has_setter(obj.ty, &prop.name) {
                    return Some(AssignTarget::Setter(obj));
                }
                if self.reject_getter_assign(obj.ty, prop) {
                    return None;
                }
                let place = self.written_field(obj, prop, target.span)?;
                if self.temp_tuple_write(&place, target.span) {
                    return None;
                }
                self.check_readonly(&place, prop);
                self.require_mutable(&place, "assign to a field of");
                Some(place)
            }
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional: false,
            } if !more.is_empty() => return self.multi_index_target(object, index, more, span),
            ast::ExprKind::Index {
                object,
                index,
                optional: false,
                ..
            } => {
                if let Some(t) = self.any_as_record_target(object) {
                    if t.is_none() {
                        self.expr(index, None, Want::Borrow);
                    }
                    return t;
                }
                let obj = self.assign_receiver(object);
                let obj = match self.dynamic_write_receiver(obj) {
                    Ok(d) => {
                        if d.is_none() {
                            self.expr(index, None, Want::Borrow);
                        }
                        return d.map(|d| AssignTarget::Dynamic(d, None));
                    }
                    Err(obj) => self.unbrand_instance(obj),
                };
                let obj = self.record_present_index(obj, index, !self.f.update_target);
                if self.record_args(obj.ty).is_some() {
                    return Some(AssignTarget::Record(obj));
                }
                if self.indexes_through(obj.ty, index) {
                    return Some(AssignTarget::Indexer(obj));
                }
                // `c["v"] = x` with a constant key is `c.v = x`, and `c[KEY] = x` with a symbol key
                // the member it names: a setter or a getter-only accessor is handled the same way.
                let key = match self.symbol_key_of(index) {
                    Some(key) => Some(key),
                    None => self.single_key(index),
                };
                if let Some(name) = key {
                    let prop = ast::Ident {
                        name,
                        span: index.span,
                    };
                    // A field write for the copies of `crate::object_copies`, as for `o.k = v`.
                    self.note_field_write(obj.ty, &prop);
                    self.frozen_write_check(object, obj.ty, &prop, target.span);
                    if let Some(ok) = self.iface_write_target(obj.ty, &prop) {
                        return ok.then_some(AssignTarget::Setter(obj));
                    }
                    if self.has_setter(obj.ty, &prop.name) {
                        return Some(AssignTarget::Setter(obj));
                    }
                    if self.reject_getter_assign(obj.ty, &prop) {
                        return None;
                    }
                }
                let obj = match self.generic_key_target(obj, index) {
                    Ok(k) => return k.map(|(obj, key)| AssignTarget::Keyed(obj, key)),
                    Err(obj) => obj,
                };
                // An element of a frozen array (`frozen_array.rs`).
                self.frozen_array_write_check(object, obj.ty, Some(index), target.span);
                let place = self.written_element(obj, index, target.span);
                if self.cx.ty.is_bottom(place.ty) || self.temp_tuple_write(&place, target.span) {
                    return None;
                }
                self.require_mutable(&place, crate::body::places::ELEMENT_WRITE);
                Some(place)
            }
            ast::ExprKind::This => {
                self.cx.err("cannot assign to `this`", target.span);
                None
            }
            _ => {
                self.cx
                    .err("invalid left-hand side of assignment", target.span);
                None
            }
        };
        if let Some(p) = &place {
            self.note_optional_write(p);
        }
        place.map(AssignTarget::Place)
    }

    /// A read of a place that was built for writing (compound assignment / `++` value).
    pub(super) fn place_read(&mut self, place: &hir::Expr, want: Want) -> hir::Expr {
        let mut r = place.clone();
        set_place_mode(&mut r, self.use_mode(place.ty, want));
        r
    }

    /// An assignment whose value is used (`(line = next()) != null`): the assignment, then the
    /// target read again; a statement where no value is wanted (`void` expected). Other targets
    /// than variables or fields of them would be evaluated twice: not supported as values.
    pub(crate) fn assign_value(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let wanted = exp != Some(self.cx.ty.unit);
        let saved = std::mem::replace(&mut self.f.assign_hint, exp.filter(|_| wanted));
        let r = self.assign_value_hinted(op, target, value, exp, wanted, span);
        self.f.assign_hint = saved;
        r
    }

    /// [`Self::assign_value`] with `f.assign_hint` set.
    fn assign_value_hinted(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        exp: Option<TyId>,
        wanted: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.class_accessor_assign(op, target, value, wanted, span) {
            return h;
        }
        if wanted && self.not_read_back(target, value) {
            if let Some(h) = self.element_assign_value(op, target, value, span) {
                return h;
            }
        }
        let (a, valued) = self.assign_as(op, target, value, wanted, span);
        if valued || !wanted || self.cx.ty.is_bottom(a.ty) {
            return a;
        }
        if !is_plain_path(target) {
            self.cx
                .err(super::assign_pattern::value_use_message(target), span);
            return self.error_expr(span);
        }
        // `a = b = null`: the value of `b = null` is the `null` assigned, not `b` read back (of
        // `b`'s type, which `a`'s may not take), as in TypeScript; a literal is evaluated again,
        // typed by what the outer position expects (without one, `b` is read back).
        let v = match assigned_literal(op, value).filter(|_| exp.is_some()) {
            Some(lit) => self.expr(lit, exp, Want::Move),
            None => {
                let v = self.payload_expr(target, None, Want::Borrow);
                self.note_index_assigned(op, &a, &v);
                self.nullish_assigned_read(op, &a, v, value, span)
            }
        };
        let ty = v.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(a),
                span,
            }],
            value: Some(Box::new(v)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    pub(crate) fn assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        self.assign_as(op, target, value, false, span).0
    }

    /// [`Self::assign`]; with `as_value`, an accessor's read-modify-write also gives the value
    /// (returned `true`); a destructuring target is `assign_pattern`'s.
    pub(in crate::body) fn assign_as(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> (hir::Expr, bool) {
        self.note_target_use(target);
        if let Some(h) = self.write_never_param(op.is_none(), target, value) {
            return (h, false);
        }
        if let Some(h) = self.class_accessor_assign(op, target, value, as_value, span) {
            return (h, as_value);
        }
        if let Some(r) = self.logical_prelude(op, target, value, as_value, span) {
            return r;
        }
        // The target's hidden statements (`assign_receiver`) run before the assignment.
        use ast::BinaryOp::{And, Nullish, Or};
        let rmw = !matches!(op, None | Some(And | Or | Nullish));
        let ((h, valued), mut temps) = self.with_asserted(rmw, span, |cx| {
            cx.target_scope(|cx| cx.assign_as_here(op, target, value, as_value, span))
        });
        self.enum_changed(op.is_some(), target);
        let h = self.frozen_after_value(target.span, h, &mut temps);
        (self.with_lets(temps, h), valued)
    }

    fn assign_as_here(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> (hir::Expr, bool) {
        if let Some(h) = self.never_receiver_write(target, Some(value), span) {
            return (h, false);
        }
        if let Some(h) = self.pattern_or_global_assign(op, target, value, span) {
            return (h, false);
        }
        if let Some(h) = self.keyed_assign(op, target, value, span) {
            return (h, false);
        }
        let w = super::iface_nested::NestedWrite::Assign(op, value);
        if let Some(r) = self.iface_nested_write(target, w, as_value, span) {
            return r;
        }
        if let Some(op @ (ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish)) = op {
            if !as_value {
                if let Some(h) = self.method_kept(op, target, value, span) {
                    return (h, false);
                }
            }
            let reported = self.cx.diags.len();
            let checked = self.assign_target(target, span);
            if let Some(AssignTarget::Setter(obj)) = checked {
                let e = self.setter_assign(obj, Some(op), target, value, as_value, span);
                return (e, as_value);
            }
            if let Some(AssignTarget::Indexer(obj)) = checked {
                let e = self.indexer_assign(obj, Some(op), target, value, as_value, span);
                return (e, as_value);
            }
            if let Some(AssignTarget::Dynamic(obj, vty)) = checked {
                return self.dynamic_assign(obj, Some(op), target, value, as_value, vty, span);
            }
            // A record key has rules of its own (a key may be missing; `record_logical.rs`).
            if let Some(AssignTarget::Record(obj)) = checked {
                let e = self.record_logical(obj, target, op, value, as_value, span);
                return (e, as_value);
            }
            if as_value && super::assign_paths::is_pure_place(target) {
                if let Some(AssignTarget::Place(p)) = &checked {
                    if self.cx.ty.is_storage_float(p.ty) {
                        return (self.storage_logical_value(op, target, value, span), true);
                    }
                    // `(b[i] ||= v)` on an integer array is `v` when it stores (#3435).
                    if self.logical_element_store(p) && self.cx.diags.len() == reported {
                        let (w, elem) = (ElementWrite::Logical(op), p.ty);
                        let e = self.element_write_value(w, elem, target, value, span);
                        return (e, true);
                    }
                }
            }
            if let Some(AssignTarget::Place(p)) = &checked {
                if self.weak_field_place(p) && super::assign_paths::is_pure_place(target) {
                    return (self.weak_logical_assign(op, target, value, span), true);
                }
            }
            (self.logical_assign(op, checked, target, value, span), false)
        } else {
            self.plain_or_compound_assign(op, target, value, as_value, span)
        }
    }

    /// `target = value` / `target op= value` (`op` not logical).
    fn plain_or_compound_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> (hir::Expr, bool) {
        let reported = self.cx.diags.len();
        let e = match self.assign_target(target, span) {
            // `e! op= v` on a target that may be nullish reads it as `e!` (`asserted_rmw.rs`).
            Some(AssignTarget::Place(place)) if op.is_some() && self.take_asserted(place.ty) => {
                let rmw = Rmw::Compound(op.expect("ICE: checked above"), value);
                return (
                    self.asserted_place_rmw(place, rmw, as_value, span),
                    as_value,
                );
            }
            Some(AssignTarget::Record(obj)) if op.is_some() && self.asserted_target => {
                let rmw = Rmw::Compound(op.expect("ICE: checked above"), value);
                match self.asserted_record_rmw(obj, target, rmw, as_value, span) {
                    Ok(h) => return (h, as_value),
                    Err(obj) => {
                        let (object, key) = super::record::record_parts(target);
                        self.record_assign(obj, object, key, op, target, value, span)
                    }
                }
            }
            // Used as a value, an integer array's element gives the value assigned, not the
            // element its store converts it to (#3453). It checks the target again, so a target
            // in error (`ro[0] = v` on a `readonly u8[]`) takes the usual path, reported once.
            Some(AssignTarget::Place(place))
                if as_value
                    && super::assign_paths::is_pure_place(target)
                    && self.logical_element_store(&place)
                    && self.cx.diags.len() == reported =>
            {
                let w = match op {
                    None => ElementWrite::Plain,
                    Some(op) => ElementWrite::Compound(op),
                };
                let e = self.element_write_value(w, place.ty, target, value, span);
                return (e, true);
            }
            // Used as a value, an `f16`/`bf16` place's assignment gives the unrounded number.
            Some(AssignTarget::Place(place))
                if as_value && self.cx.ty.is_storage_float(place.ty) =>
            {
                match self.storage_assign_value(place, op, value, span) {
                    Ok(h) => return (h, true),
                    Err(place) => self.place_assign(place, op, target, value, span),
                }
            }
            Some(AssignTarget::Place(place)) => self.place_assign(place, op, target, value, span),
            Some(AssignTarget::Setter(obj)) => {
                let e = self.setter_assign(obj, op, target, value, as_value, span);
                return (e, as_value);
            }
            Some(AssignTarget::Indexer(obj)) => {
                let e = self.indexer_assign(obj, op, target, value, as_value, span);
                return (e, as_value);
            }
            Some(AssignTarget::Record(obj)) => {
                return self.record_assign_as(obj, op, target, value, as_value, span);
            }
            Some(AssignTarget::Dynamic(obj, vty)) => {
                return self.dynamic_assign(obj, op, target, value, as_value, vty, span);
            }
            Some(AssignTarget::Keyed(obj, key)) => self.key_write_of(obj, key, op, value, span),
            None => {
                self.expr(value, None, Want::Borrow);
                self.error_expr(span)
            }
        };
        (e, false)
    }

    /// `place = value` / `place op= value` on a writable place.
    fn place_assign(
        &mut self,
        mut place: hir::Expr,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let unit = self.cx.ty.unit;
        if op.is_some() && self.untyped_update(&place, span) {
            self.expr(value, None, Want::Borrow);
            return self.error_expr(span);
        }
        let first = match op {
            None => self.first_assign(&mut place, value),
            Some(_) => None,
        };
        let lty = place.ty;
        let Some(op) = op else {
            let v = match first {
                Some(v) => v,
                // Stored into the place's site (`throws::fn_flows`).
                None => self.stored_into(self.place_site(&place), |s| {
                    // A `weak` field keeps no reference: the value stays its owner's (a variable
                    // assigned to it keeps its object alive, as in JavaScript).
                    let want = match s.weak_field_place(&place) {
                        true => Want::Borrow,
                        false => Want::Move,
                    };
                    let v = s.expr(value, Some(s.store_hint(&place, None, value)), want);
                    let v = s.void_store(&place, v);
                    let v = s.stored_overload(v, lty);
                    s.join_stored(&place, &v);
                    // A local declared from a literal takes the type of what it is assigned
                    // (`literal_locals`); other places are a typed position.
                    if s.literal_assign(&place, &v) {
                        s.try_coerce(v, lty).unwrap_or_else(|v| {
                            s.report_mismatch(lty, &v);
                            v
                        })
                    } else if s.converting_store(&place, &v) || s.number_store(&place, &v) {
                        s.element_value(v, lty)
                    } else {
                        s.coerce(v, lty)
                    }
                }),
            };
            self.unnarrow_fields(target);
            if let H::Local(l, _) = place.kind {
                self.note_let_store(l, &v);
                self.check_capture_assign(l, target.span);
                self.unnarrow_assigned(l);
                self.note_index_assign(l, value, &v, span.hi);
            }
            self.narrow_after_assign(&place, target, value, &v);
            let (mut place, mut stmts) = (place, Vec::new());
            let v = match place.kind {
                H::Local(l, _) => self.group_assign(l, v, &mut stmts),
                _ => v,
            };
            self.hoist_checked_object(&mut place, &v, &mut stmts);
            let kind = H::Assign {
                place: Box::new(place),
                value: Box::new(self.held_rechecked(v)),
            };
            let assign = self.mk(kind, unit, span);
            return self.with_temps(stmts, assign);
        };
        if self.cx.dynamic(lty) == Some(crate::any::Dynamic::Any) {
            return self.dynamic_place_rmw(place, DynRmw::Assign(op, value), false, span);
        }
        if let Some(h) = self.narrowed_compound(&place, op, target, value, span) {
            return h;
        }
        // A class, struct, vector or type parameter: its operator methods (`operator_assign`).
        let place = match self.place_compound_operator(place, op, (target, value), span) {
            Ok(h) => return h,
            Err(place) => place,
        };
        if lty == self.cx.ty.str_ && op == ast::BinaryOp::Add {
            // `rows[f()].out += x` / `g().out += x`: the object and indices are evaluated once,
            // before `x`, as in JS (`ns[f()] += 1` on numbers is one `CompoundAssign`).
            let mut place = place;
            let mut stmts = Vec::new();
            self.hoist_indices(&mut place, &mut stmts);
            // `s += n`: the number is appended as `String(n)` writes it (#740), a narrowed value
            // as it is (`checked_copies`); `n` typed as in `s + n` (`concat_side`, #4506).
            let v = self.as_is_concat_side(value);
            // (A `c = s[i]` past the end is `undefined` in the text, `str_index.rs`.)
            stmts.extend(self.missing_set(&place));
            let v = match self.append_missing(&place, v, span) {
                Ok(h) => return self.with_temps(stmts, h),
                Err(v) => v,
            };
            // `s += a` with an `any` `a` appends `String(a)`, as `s + a` does (not a checked
            // conversion to `string`).
            let v = match self.any_to_source(v) {
                Ok(a) => self.implicit_any_text(a, "a string concatenation", Hint::Default),
                Err(v) if self.cx.dynamic(v.ty) == Some(crate::any::Dynamic::Object) => {
                    self.implicit_any_text(v, "a string concatenation", Hint::Default)
                }
                Err(v) => self.concat_operand(v),
            };
            let v = self.coerce(v, lty);
            let v = self.held_rechecked(v);
            self.hoist_checked_object(&mut place, &v, &mut stmts);
            let mut cur = self.place_read(&place, Want::Borrow);
            if crate::effects::may_change_memory(&v) && Self::through_element(&place) {
                // The right-hand side may change or move what holds the string (`rows[0].out +=
                // grow(rows)`): take the current value first, as JS reads it before `v` (#580).
                // A variable or field path is appended in place by lowering, which keeps its old
                // value alive itself.
                cur = self.hoist_value(cur, &mut stmts);
            }
            let cat = self.concat(cur, v, span);
            let kind = H::Assign {
                place: Box::new(place),
                value: Box::new(cat),
            };
            let assign = self.mk(kind, unit, span);
            return self.with_temps(stmts, assign);
        }
        // On an `f16`/`bf16` place the right side is a `number`: `x op= v` is `x = (x op v) as
        // f16`, computed in f64 (#2049; `=` alone types a literal as the place).
        let storage = self.cx.ty.is_storage_float(lty);
        let hint = match storage {
            true => Some(self.cx.ty.f64),
            false => Some(self.store_hint(&place, Some(op), value)),
        };
        let v = self.expr(value, hint, Want::Borrow);
        self.place_compound_checked(place, op, v, span)
    }

    /// `place op= v` with `v` checked (at the place's type, or `number` on an `f16`/`bf16`
    /// place): the numeric compound assignments of [`Self::place_assign`].
    pub(super) fn place_compound_checked(
        &mut self,
        place: hir::Expr,
        op: ast::BinaryOp,
        v: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let (lty, unit) = (place.ty, self.cx.ty.unit);
        let storage = self.cx.ty.is_storage_float(lty);
        // A brand, and a value of a type parameter bounded by a primitive (`s -= x` with `T
        // extends number`, #4025), as its primitive, as for `s - x`.
        let v = self.compound_primitive(v, lty);
        // An `any` on the right needs `as`, as for `=`.
        if storage && self.cx.dynamic(v.ty).is_some() {
            return self.any_as_storage(lty, span);
        }
        // On an `f16`/`bf16`: computed as a `number`, rounded once on the store (#2049).
        if storage {
            let mut stmts = Vec::new();
            return match self.storage_rmw(place, op, v, &mut stmts, span) {
                Some(assign) => self.with_temps(stmts, assign),
                None => self.error_expr(span),
            };
        }
        if self.cx.dynamic(v.ty) == Some(crate::any::Dynamic::Any) {
            return self.number_place_any_rmw(place, op, v, span);
        }
        if self.number_store(&place, &v) {
            return self.number_element_rmw(place, op, v, span);
        }
        // `depth += xs.length` on an integer that holds it: the integer (`numbers::std_int_fits`).
        let v = self.std_int_coerce(v, lty).unwrap_or_else(|v| v);
        self.join_stored(&place, &v);
        self.literal_operands(op, &place, &v);
        let v = self.compound_literal_operand(lty, v);
        // `x |= v` and the other bitwise assignments on numbers: `x = x | v` (`int32.rs`).
        let v = match self.js_bitwise_operands(op, &place, v) {
            Ok(v) => {
                // The index of `xs[next()] |= 1` is evaluated once, before the value.
                let mut place = place;
                let mut stmts = Vec::new();
                self.hoist_indices(&mut place, &mut stmts);
                let cur = self.place_read(&place, Want::Borrow);
                let value = self.js_bitwise_assign(op, cur, v, span);
                let kind = H::Assign {
                    place: Box::new(place),
                    value: Box::new(self.held_rechecked(value)),
                };
                let assign = self.mk(kind, unit, span);
                return self.with_temps(stmts, assign);
            }
            Err(v) => v,
        };
        let v = self.compound_operand(&place, v);
        if self.check_operands(op, lty, &v, span).is_none() {
            return self.error_expr(span);
        }
        let bop = hir_binop(op).expect("ICE: logical compound op");
        let mut place = place;
        let mut stmts = Vec::new();
        if Self::has_value_object(&place) {
            self.hoist_indices(&mut place, &mut stmts);
        }
        self.hoist_checked_object(&mut place, &v, &mut stmts);
        let kind = H::CompoundAssign {
            op: bop,
            place: Box::new(place),
            value: Box::new(self.held_rechecked(v)),
        };
        let assign = self.mk(kind, unit, span);
        self.with_temps(stmts, assign)
    }

    /// `++x` / `x--`. `as_value`: the result is used (needs the Block encoding).
    pub(crate) fn update(
        &mut self,
        op: ast::UpdateOp,
        prefix: bool,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        self.note_target_use(target);
        if let Some(h) = self.class_accessor_update(op, target, as_value && !prefix, as_value, span)
        {
            return h;
        }
        if let Some(h) = self.trusted_update(op, prefix, target, as_value, span) {
            return h;
        }
        let (h, temps) = self.with_asserted(true, span, |cx| {
            cx.target_scope(|cx| cx.update_here(op, prefix, target, as_value, span))
        });
        self.enum_changed(true, target);
        self.with_lets(temps, h)
    }

    fn update_here(
        &mut self,
        op: ast::UpdateOp,
        prefix: bool,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.never_receiver_write(target, None, span) {
            return h;
        }
        if let Some(h) = self.keyed_update(op, prefix, target, as_value, span) {
            return h;
        }
        let w = super::iface_nested::NestedWrite::Update(op, prefix);
        if let Some((h, _)) = self.iface_nested_write(target, w, as_value, span) {
            return h;
        }
        let place = match self.assign_target(target, span) {
            // `e!++` on a target that may be nullish reads it as `e!` (`asserted_rmw.rs`).
            Some(AssignTarget::Place(place)) if self.take_asserted(place.ty) => {
                let rmw = Rmw::Update(op, prefix);
                return self.asserted_place_rmw(place, rmw, as_value, span);
            }
            Some(AssignTarget::Place(p)) if as_value && prefix && self.int_update(&p) => {
                return self.element_update_value(op, target, span);
            }
            Some(AssignTarget::Place(place)) => place,
            Some(AssignTarget::Setter(obj)) => {
                return self.setter_update(obj, op, prefix, target, as_value, span)
            }
            Some(AssignTarget::Record(obj)) => {
                let rmw = Rmw::Update(op, prefix);
                return match self.asserted_record_rmw(obj, target, rmw, as_value, span) {
                    Ok(h) => h,
                    Err(obj) => {
                        let rmw = DynRmw::Update(op, prefix);
                        match self.any_record_rmw(obj, target, rmw, as_value, span) {
                            Ok(h) => h,
                            Err(obj) => self.record_update(obj, op, target, as_value, span),
                        }
                    }
                };
            }
            Some(AssignTarget::Indexer(obj)) => {
                return self.indexer_update(obj, op, prefix, target, as_value, span)
            }
            Some(AssignTarget::Dynamic(obj, _)) => {
                let rmw = DynRmw::Update(op, prefix);
                return self.dynamic_member_rmw(obj, target, rmw, as_value, span);
            }
            Some(AssignTarget::Keyed(obj, _)) => return self.index_error(&obj, span),
            None => return self.error_expr(span),
        };
        if self.cx.dynamic(place.ty) == Some(crate::any::Dynamic::Any) {
            return self.dynamic_place_rmw(place, DynRmw::Update(op, prefix), as_value, span);
        }
        if let Some(h) = self.narrowed_update(&place, (op, prefix), target, as_value, span) {
            return h;
        }
        let place = match self.place_update_operator(place, op, prefix, as_value, span) {
            Ok(h) => return h,
            Err(place) => place,
        };
        let lty = place.ty;
        self.literal_use_arith(&place);
        let opname = if op == ast::UpdateOp::Inc { "++" } else { "--" };
        // `w++` on an `f16`/`bf16`: `w += 1`, computed in f64 and rounded once (#2049).
        if self.cx.ty.is_storage_float(lty) {
            let f64_ = self.cx.ty.f64;
            let one = self.mk(H::Lit(hir::Lit::Float(1.0)), f64_, span);
            let bop = if op == ast::UpdateOp::Inc {
                ast::BinaryOp::Add
            } else {
                ast::BinaryOp::Sub
            };
            let mut stmts = Vec::new();
            if as_value {
                // As in JS: `++w` is the f64 result, `w++` the old value; the place stores the
                // result rounded (`Float16Array`'s `++e[0]` is `e[0] + 1`, unrounded).
                return self.storage_update_value(place, bop, prefix, span);
            }
            let Some(ca) = self.storage_rmw(place, bop, one, &mut stmts, span) else {
                return self.error_expr(span);
            };
            return self.with_temps(stmts, ca);
        }
        if !self.cx.ty.is_numeric(lty) {
            let Some(tn) = (!self.cx.ty.is_bottom(lty)).then(|| self.cx.display(lty)) else {
                return self.bottom_place(&place, span);
            };
            self.cx
                .err(format!("cannot apply `{opname}` to type `{tn}`"), span);
            return self.error_expr(span);
        }
        let one = if self.cx.ty.is_float(lty) {
            hir::Lit::Float(1.0)
        } else {
            hir::Lit::Int(1)
        };
        let one = self.mk(H::Lit(one), lty, span);
        let bop = if op == ast::UpdateOp::Inc {
            BinOp::Add
        } else {
            BinOp::Sub
        };
        let unit = self.cx.ty.unit;
        // `f().n++`, and `xs[f()]++` as a value (read, then updated): evaluated once.
        let mut place = place;
        let mut stmts = Vec::new();
        if as_value || Self::has_value_object(&place) {
            self.hoist_indices(&mut place, &mut stmts);
        }
        let read = self.place_read(&place, Want::Borrow);
        let ca = self.mk(
            H::CompoundAssign {
                op: bop,
                place: Box::new(place),
                value: Box::new(one),
            },
            unit,
            span,
        );
        if !as_value {
            return self.with_temps(stmts, ca);
        }
        let value = self.update_value(ca, read, prefix, span);
        self.with_temps_value(stmts, value)
    }
}
