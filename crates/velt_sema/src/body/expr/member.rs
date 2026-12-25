//! Member access (fields, `length`, unit enum variants) and indexing; `as` casts are in
//! `member_cast.rs`.

use super::cast_literal::{At, FieldRead};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

pub(crate) use super::member_keys::{literal_key, member_view};

use crate::any::Dynamic;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};
use crate::ide::record::Target;

pub(super) fn base_mode(want: Want) -> UseMode {
    if want == Want::BorrowMut {
        UseMode::BorrowMut
    } else {
        UseMode::Borrow
    }
}

impl FnCx<'_, '_> {
    /// Struct / class / anonymous-object type: (def, type args).
    pub(crate) fn adt_of(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, args) if self.cx.adt(*d).is_some() => Some((*d, args.clone())),
            _ => None,
        }
    }

    /// Field `name` of struct / class / object values of type `t`: (index, field type).
    pub(crate) fn field_of(&mut self, t: TyId, name: &str) -> Option<(u32, TyId)> {
        // A class and its subclass may each have a field `#x` (`Ctx::field_seen_from`).
        let owner = self.name_owner(name);
        let found = self.cx.field_seen_from(t, name, owner);
        if found.is_some_and(|(_, f)| f == self.cx.ty.error) {
            let class = self.cx.class_of(t).map(|(d, _)| d);
            if class.is_some_and(|d| crate::field_inference::demand(self.cx, d, name)) {
                return self.cx.field_seen_from(t, name, owner);
            }
        }
        found
    }

    /// `obj.prop` as a field place used per `want`.
    pub(crate) fn field_access(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if obj.ty == self.cx.ty.never {
            // A value narrowed to `never` (a read that panics): its fields are unreachable too.
            return Some(obj);
        }
        if self.cx.ty.is_bottom(obj.ty) {
            return None;
        }
        let obj = self.without_trap_vars(obj);
        // An open record's read (`r[k].value`, also as a test's operand or a write's target):
        // its `V`, checked (`record_present`).
        let obj = match want {
            _ if self.trusted_value(&obj).is_none() => obj,
            Want::BorrowMut if self.f.write_target && !self.f.update_target => {
                let msg = format!(
                    "TypeError: Cannot set properties of undefined (setting '{}')",
                    prop.name
                );
                self.record_present(obj, &msg)
            }
            _ => self.record_present_member(obj, &prop.name),
        };
        if self.always_nothing(&obj, Some(&prop.name)) {
            return None;
        }
        if self.cx.ty.opt_payload(obj.ty).is_some() {
            let tn = self.cx.display(obj.ty);
            // `null` for a `T | null`, `undefined` for a `T | undefined`.
            let what = self.cx.ty.nothing_of(obj.ty).map_or("null", |n| n.word());
            self.cx.error(
                Diagnostic::error(format!("value of type `{tn}` may be {what}"), obj.span)
                    .with_note(format!("use `?.{}` or check `!= null` first", prop.name)),
            );
            return None;
        }
        // `x.f = v` on an `any` (reads were handled by `member_value`).
        let obj = match self.dynamic_get(obj, &prop.name, want, span) {
            Ok(h) => return Some(h),
            Err(obj) => obj,
        };
        let mut obj = match self.iface_field(obj, prop, want, span) {
            Ok(call) => return Some(call),
            Err(obj) => obj,
        };
        if prop.name == "message" {
            match self.error_message_read(obj, want, span) {
                Ok(h) => return Some(h),
                Err(o) => obj = o,
            }
        }
        if self.cx.union_def(obj.ty).is_some() {
            match self.union_field(obj, prop, want, span) {
                Ok(h) => return Some(h),
                Err(o) => obj = o,
            }
        }
        let renamed = self.ctor_member(obj.ty, prop); // `C.name` of a class value
        let prop = renamed.as_ref().unwrap_or(prop);
        let Some((index, fty)) = self.field_of(obj.ty, &prop.name) else {
            return self.fn_own_member(&obj, prop, want, span);
        };
        self.check_field_private(obj.ty, index, prop);
        if let Some((d, _)) = self.adt_of(obj.ty) {
            self.cx.rec_ref(prop.span, Target::Field(d, index));
        }
        if fty == self.cx.ty.never && !self.f.write_target {
            return Some(self.never_field_read(obj, &prop.name, span));
        }
        let write = matches!(want, Want::BorrowMut) && self.f.write_target;
        self.proxy_field_src(obj.ty, write, span);
        set_place_mode(&mut obj, base_mode(want));
        let mode = self.use_mode(fty, want);
        Some(self.mk(
            H::Field {
                base: Box::new(obj),
                index,
                mode,
            },
            fty,
            span,
        ))
    }

    /// Is `length` of a `t` the intrinsic length of a string or array?
    pub(super) fn has_length(&self, t: TyId) -> bool {
        t == self.cx.ty.str_ || self.cx.ty.array_elem(t).is_some()
    }

    pub(crate) fn member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if self.never_member_read(object, prop) {
            return self.error_expr(span);
        }
        if matches!(object.kind, ast::ExprKind::Super) {
            let read = self.super_error_message(prop, span);
            if let Some(h) = read.or_else(|| self.super_property(prop, span)) {
                return h;
            }
        }
        match self.namespace_member(object, prop) {
            Some(id) if !optional => return self.ident_expr(&id, exp, want),
            _ => {}
        }
        if !optional {
            if let Some(h) = self.process_env_member(object, prop, exp, span) {
                return h;
            }
            if let Some(h) = self.process_argv_member(object, prop, exp, span) {
                return h;
            }
            if let Some(h) = self.process_pid_member(object, prop, exp, span) {
                return h;
            }
        }
        if let Some(object) = self.without_namespace(object) {
            return self.member(&object, prop, optional, exp, want, span);
        }
        if let Some(h) = self.any_as_record_member(object, prop, optional, exp, want, span) {
            return h;
        }
        if let (ast::ExprKind::This, Some((this, declaring))) = (&object.kind, self.static_this) {
            // `this.NAME` / `this.f` in a static method: the class it was called on.
            if let Some(h) = self.this_static_field(this, declaring, prop, want, span) {
                return h;
            }
            if let Some(h) = self.static_method_value(this, this, prop, exp, span) {
                return h;
            }
            let cname = self
                .cx
                .adt(this)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            self.cx.err(
                format!("`{cname}` has no static member `{}`", prop.name),
                prop.span,
            );
            return self.error_expr(span);
        }
        if let (ast::ExprKind::This, Some(prim)) = (&object.kind, self.this_primitive) {
            // `this.f` in a static of `extend f64`: `f64.f`.
            return self.primitive_static_value(prim, prop, exp, span);
        }
        if let ast::ExprKind::Ident(id) = &object.kind {
            if !self.is_local_name(&id.name) {
                if matches!(
                    crate::global_this::global_spelling(&id.name),
                    "console" | "process" | "Promise" | "performance" | "Date"
                ) && self.lookup_item(&id.name, id.span).is_none()
                {
                    let what = format!("`{}.{}`", id.name, prop.name);
                    let msg = match (
                        crate::global_this::global_spelling(&id.name),
                        prop.name.as_str(),
                    ) {
                        ("process", "stdout" | "stderr" | "env") => {
                            format!("{what} is not a value: use its members")
                        }
                        ("process", p) if !matches!(p, "exit" | "memoryUsage") => {
                            format!("{what} is not supported")
                        }
                        _ => format!("{what} can only be called"),
                    };
                    let mut d = Diagnostic::error(msg, span);
                    if crate::global_this::global_spelling(&id.name) == "process"
                        && !matches!(prop.name.as_str(), "exit" | "memoryUsage")
                    {
                        d = d.with_note(super::process::process_note(&prop.name));
                    }
                    self.cx.error(d);
                    return self.error_expr(span);
                }
                let item = self.lookup_item(&id.name, id.span);
                if let (None, Some(ty)) = (item, self.primitive_named(&id.name)) {
                    return self.primitive_static_value((id.name.as_str(), ty), prop, exp, span);
                }
                if let Some(c) = item.and_then(|it| self.companion_class(&id.name, it)) {
                    if let Some(h) = self.static_field(c, prop, want, span) {
                        return h;
                    }
                    // `Number.parseFloat` and `Number.parseInt` are the global functions
                    // themselves (`Number.parseInt === parseInt` in JavaScript).
                    if id.name == "Number"
                        && matches!(prop.name.as_str(), "parseFloat" | "parseInt")
                    {
                        if let Some(d) = self.cx.prelude_fn(&prop.name) {
                            return self.def_value(d, prop, exp, want);
                        }
                    }
                    // A static method held as a value (`const pf = Number.parseFloat`).
                    if let Some(h) = self.static_method_value(c, c, prop, exp, span) {
                        return h;
                    }
                }
                if let Some(Item::Def(d)) = item {
                    if self.cx.prelude_adt("Date") == Some(d) {
                        if let Some(f) = self.clock_value(d, prop, exp, span) {
                            return f;
                        }
                    }
                    if self.cx.enum_info(d).is_some() {
                        return self.variant_value(d, prop, &[], exp, span);
                    }
                    if let Some(h) = self.inherited_static_field(d, prop, want, span) {
                        return h;
                    }
                    if let Some(h) = self.static_method_value(d, d, prop, exp, span) {
                        return h;
                    }
                    if let Some(h) = self.class_name_read(d, prop, span) {
                        return h;
                    }
                    if self.cx.adt(d).is_some() {
                        self.cx.err(
                            format!(
                                "`{}.{}` is not a value; static members must be called",
                                id.name, prop.name
                            ),
                            span,
                        );
                        return self.error_expr(span);
                    }
                }
            }
        }
        let read = FieldRead {
            object,
            at: At::Prop(prop),
            optional,
        };
        if let Some(h) = self.cast_literal_read(read, exp, want, span) {
            return h;
        }
        let cast = self.cast_member_read(object, prop, optional, want, span);
        // `x?.k` where a test found `k` in `x`, which is an object then.
        let cast = match cast {
            None if optional => self.known_key_member(object, prop, want, span),
            cast => cast,
        };
        if let (true, None) = (optional, &cast) {
            // `a?.b` reads `b` as a test of the path narrowed it (`typeof a?.b === "function"`
            // failed: not the function member).
            return self.chain_with(exp, object, span, |s, v| {
                let h = s.member_of(v, prop, want, span);
                s.narrowed_field(object, prop, h, want, None)
            });
        }
        if let Some(h) = cast.or_else(|| self.narrowed_dynamic_member(object, prop, want, span)) {
            return h;
        }
        // A union local narrowed to one member is read as the union here, so that a view it may
        // hold is read through its getters (`union_view`).
        self.view_receiver = want != Want::BorrowMut && is_name(object);
        let shared = self.shared_prop_object(object, prop, exp, want, span);
        let obj = shared.unwrap_or_else(|| match want {
            Want::BorrowMut => self.receiver_expr(object),
            _ => self.member_receiver(object, prop, false),
        });
        self.view_receiver = false;
        let obj = self.record_present_member(obj, &prop.name);
        if want != Want::BorrowMut && self.is_method_value(obj.ty, &prop.name) {
            return self.method_value(obj, object, prop, exp, span);
        }
        let r = self.in_place_receiver(object, obj);
        let h = self.member_of(r.recv, prop, want, span);
        let h = self.after_receiver(r.before, h);
        let h = self.narrowed_field(object, prop, h, want, exp);
        self.downcast_field(object, prop, h)
    }

    /// `.prop` on an already checked value.
    pub(crate) fn member_of(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        // `xs.length`, a `size` getter: a number in user code (`numbers`).
        let h = self.member_value(obj, prop, want, span);
        self.std_number(h)
    }

    fn member_value(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let obj = match want {
            Want::BorrowMut => obj,
            _ => match self.per_branch_member(obj, prop, span) {
                Ok(h) => return h,
                Err(obj) => obj,
            },
        };
        let obj = match self.dynamic_or_brand_get(obj, &prop.name, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        if self.record_args(obj.ty).is_some() {
            return self.record_member_read(obj, prop, span);
        }
        let obj = self.unbrand(obj);
        let obj = self.widen_literal_receiver(obj, &prop.name);
        // `xs.length` on a `number[] | string[]` (#5142): each member's own length.
        let obj = match prop.name == "length" && want != Want::BorrowMut {
            true => match (self.array_union_length(obj, span))
                .or_else(|obj| self.text_or_array_length(obj, prop, span))
            {
                Ok(h) => return h,
                Err(obj) => obj,
            },
            false => obj,
        };
        let obj = self.array_union_read(obj, want, span);
        // `s.length` on a `shared<string>` or `shared<T[]>`: the length of the value inside.
        let obj = match self.cx.ty.kind(obj.ty) {
            TyKind::Shared(t) if prop.name == "length" && self.has_length(*t) => {
                self.frozen_view(obj, Some("length"))
            }
            _ => obj,
        };
        if prop.name == "length" {
            let t = obj.ty;
            if t == self.cx.ty.str_ {
                return self.intrinsic(Intrinsic::StrLen, vec![obj], self.cx.ty.usize, span);
            }
            if self.cx.ty.array_elem(t).is_some() {
                self.array_used_in_place(&obj);
                return self.intrinsic(Intrinsic::ArrayLen, vec![obj], self.cx.ty.usize, span);
            }
            if matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) {
                return self.tuple_length(obj, span);
            }
        }
        let obj = self.shared_member_view(obj, &prop.name);
        if self.cx.frozen_reads && self.frozen_buffer_view(&obj, &prop.name, span) {
            return self.error_expr(span);
        }
        let obj = self.without_trap_vars(obj);
        let obj = self.error_union_accessor(obj, &prop.name);
        let obj = match self.getter_read(obj, prop, span) {
            Ok(call) => return call,
            Err(obj) => obj,
        };
        let obj = match self.bound_member(obj, &prop.name, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = match self.tuple_rest_member(obj, &prop.name, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = match self.form_member(obj, &prop.name, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        match self.field_access(obj, prop, want, span) {
            Some(h) => h,
            None => self.error_expr(span),
        }
    }

    pub(crate) fn index_expr(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        optional: bool,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if let Some((o, i)) = self.enum_index(object, index) {
            return self.index_expr(&o, &i, optional, exp, want, span);
        }
        let read = FieldRead {
            object,
            at: At::Index(index),
            optional,
        };
        let cast = self.cast_literal_read(read, exp, want, span);
        if let Some(h) = cast.or_else(|| self.cast_index_read(object, index, optional, want, span))
        {
            return h;
        }
        if optional {
            if let Some(h) = self.any_as_record_index(object, (index, true), exp, want, span) {
                return h;
            }
            return self.chain_with(exp, object, span, |s, v| {
                if let Some(h) = s.match_group_read(&v, index, want, span) {
                    return h;
                }
                if want != Want::BorrowMut {
                    s.array_used_in_place(&v);
                }
                let mut v = s.widen_str_literals(v);
                if s.element_asked(span) {
                    v = match s.chained_element(v, index, span) {
                        Ok(h) => return h,
                        Err(v) => v,
                    };
                }
                let exp = s.open_read_type(v.ty, index, exp, span);
                // The chain's own nothing is an `undefined` too.
                let undefined = Some(s.cx.ty.undefined());
                s.past_link(object, true, |s| {
                    let v = match s.cast_key_of_value(v, index, undefined, span) {
                        Ok(h) => return h,
                        Err(v) => v,
                    };
                    match s.checked_array_read(v, index, exp, want, span) {
                        Ok(h) => h,
                        Err(v) => s.index_of(v, index, want, span),
                    }
                })
            });
        }
        let key = self.key_const_index(object, index);
        let index = key.as_ref().unwrap_or(index);
        if let Some(h) = self.asked_element(object, index, want, span) {
            return h;
        }
        let h = self.process_env_index(object, index, span);
        if let Some(h) =
            h.or_else(|| self.any_as_record_index(object, (index, false), exp, want, span))
        {
            return h;
        }
        if let Some(h) = self.symbol_record_read(object, index, span) {
            return h;
        }
        if let Some(h) = self.keyed_read(object, index, exp, want, span) {
            return h;
        }
        if let Some(h) = self.generic_key_index(object, index, want, span) {
            return h;
        }
        if let Some(h) = self.known_key_index(object, index, want, span) {
            return h;
        }
        let obj = self.receiver_expr(object);
        let obj = self.widen_str_literals(obj);
        let obj = self.record_present_index(obj, index, false);
        if want != Want::BorrowMut {
            self.array_used_in_place(&obj);
        }
        let obj = match self.cast_key_of_value(obj, index, exp, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let r = self.in_place_receiver(object, obj);
        let read_as = self.open_read_type(r.recv.ty, index, exp, span);
        let h = match self.checked_array_read(r.recv, index, read_as, want, span) {
            Ok(h) => h,
            Err(recv) => self.index_of(recv, index, want, span),
        };
        let h = self.after_receiver(r.before, h);
        // `o["a"]` narrows like `o.a`: after `if (o["a"] !== null)` or `if (o.a !== null)`.
        match self.path_key(index) {
            Some(name) => {
                let prop = ast::Ident {
                    name,
                    span: index.span,
                };
                let h = self.narrowed_field(object, &prop, h, want, exp);
                self.downcast_field(object, &prop, h)
            }
            // `r[k]` with a `const` key (`key_narrow`).
            None if !self.f.field_tokens.is_empty() => match self.key_prop(index) {
                Some(prop) => self.narrowed_field(object, &prop, h, want, exp),
                None => h,
            },
            None => h,
        }
    }

    /// Does `o[name]` on a value of type `t` name a field (an object type, struct, interface,
    /// union or type parameter, possibly nullable or shared; a class only for one of its fields,
    /// getters or setters, so `m["k"]` on a `Map` keeps the indexing error)?
    fn has_fields(&mut self, t: TyId, name: &str) -> bool {
        if self.cx.class_of(t).is_some() {
            return crate::reserved_key(name)
                || self.field_of(t, name).is_some()
                || self.has_getter(t, name)
                || self.has_setter(t, name);
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Adt(..) | TyKind::Dyn(..) | TyKind::Param(_) => true,
            TyKind::Option(inner, _) | TyKind::Shared(inner) => self.has_fields(inner, name),
            _ => false,
        }
    }

    pub(super) fn index_of(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        // `xs[i]` on a `number[] | string[]` (#5142): the element of the member's own array.
        let obj = match self.array_union_index(obj, index, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = self.array_union_read(obj, want, span);
        let obj = match self.tuple_rest_index(obj, index, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = match self.array_rest_index(obj, index, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = match self.dynamic_index(obj, index, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        // `m[i]` on a type with `[Symbol.index]` (a typed array, a regex match, a user class,
        // vector or bounded type parameter, `indexers`); a key naming a member stays the member.
        if self.indexes_through(obj.ty, index) {
            return self.indexer_read(obj, index, span);
        }
        let obj = match self.generic_index(obj, index, want, span) {
            Ok(h) => return h,
            Err(obj) => obj,
        };
        let obj = match matches!(self.cx.ty.kind(obj.ty), TyKind::Shared(_)) {
            true => match self.shared_indexed(obj, index, want, span) {
                Ok(obj) => obj,
                Err(e) => return e,
            },
            false => obj,
        };
        let t = obj.ty;
        // A shared value's indexer, read through the frozen view (`shared_indexed`).
        if self.indexes_through(t, index) {
            return self.indexer_read(obj, index, span);
        }
        // `o[KEY]` with a symbol constant: the member the symbol names (a record's symbol
        // table, `record_index_read`, holds its symbol keys).
        if let Some(key) = self.symbol_key_of(index) {
            if self.has_fields(t, &key) && self.record_args(t).is_none() {
                return self.symbol_index(obj, key, index, want, span);
            }
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Adt(..) if self.record_args(t).is_some() => {
                self.record_index_read(obj, index, span)
            }
            TyKind::Array(elem) => self.array_index(obj, elem, index, want, span),
            // `s[i]` is `s.charAt(i)`, whose `""` past the end is `undefined` (str_index.rs).
            TyKind::Str => {
                let prop = ast::Ident {
                    name: "charAt".into(),
                    span,
                };
                let args = std::slice::from_ref(index);
                let read = self.method_call_on(obj, &prop, &[], args, None, span);
                let read = self.whole_index(read, index);
                self.note_index_read(&read);
                read
            }
            TyKind::Tuple(ts) => {
                let literal = matches!(index.kind, ast::ExprKind::Lit(ast::Lit::Int { .. }));
                let obj = match literal || want == Want::BorrowMut {
                    true => obj,
                    false => match self.tuple_computed_index(obj, ts.len(), index, span) {
                        Ok(h) => return h,
                        Err(obj) => obj,
                    },
                };
                self.tuple_index(obj, &ts, index, want, span)
            }
            TyKind::Error | TyKind::Never => {
                // Checked, and never evaluated: `obj` gives no value to index.
                self.expr(index, None, Want::Borrow);
                self.bottom_operand(vec![], obj, span)
            }
            // `o["content-type"]`: a constant key names a field, as `o.name` does (JS reads the
            // same property either way; the quoted form allows any name). Only on a type with
            // fields: a `Map` keeps its "use a method" error.
            _ if self
                .single_key(index)
                .is_some_and(|k| self.has_fields(t, &k)) =>
            {
                let prop = ast::Ident {
                    name: self.single_key(index).unwrap_or_default(),
                    span: index.span,
                };
                if literal_key(index).is_none() {
                    // `o[k]` with `const k = "a"`: `k` counts as used.
                    self.expr(index, None, Want::Borrow);
                }
                if crate::reserved_key(&prop.name) {
                    // Not the private field `#x`, a symbol-keyed member or the prototype.
                    self.cx
                        .err(crate::reserved_key_message(&prop.name), index.span);
                    return self.error_expr(span);
                }
                if matches!(want, Want::BorrowMut) {
                    let Some(place) = self.field_access(obj, &prop, want, span) else {
                        return self.error_expr(span);
                    };
                    self.check_readonly(&place, &prop);
                    return place;
                }
                self.member_of(obj, &prop, want, span)
            }
            // `obj(os)[key(ks, 0)]` in a generic body: a key known only per instantiation.
            TyKind::Param(_) if want != Want::BorrowMut && literal_key(index).is_none() => {
                self.param_key_read(obj, index, span)
            }
            _ => {
                self.cx.ask_some_literal(index.span);
                self.cannot_index(&obj);
                self.expr(index, None, Want::Borrow);
                self.error_expr(span)
            }
        }
    }

    /// `xs[i]`: the index is converted to `usize`.
    pub(super) fn array_index(
        &mut self,
        mut obj: hir::Expr,
        elem: TyId,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let usize_ = self.cx.ty.usize;
        let i = self.expr(index, Some(usize_), Want::Borrow);
        // A value of a type parameter bounded by `number` is one (#4025).
        let i = self.bound_operand(i);
        let mut i = self.enum_as_number(i);
        // A float index is a JS number (`xs[i]` with `i: number`), except a quotient: `xs[n / 2]`
        // is almost always a forgotten `Math.trunc`, so it stays an error below.
        if self.cx.ty.is_float(i.ty) && self.float_division_note(&i).is_none() {
            // One that is no position (`xs[-1]`) reads `undefined` where one past the end does
            // (velt_vir `undefined_past_end`).
            let holds = matches!(self.cx.dynamic(elem), Some(Dynamic::Any | Dynamic::Unknown));
            let undefined = holds && want != Want::BorrowMut;
            i = match undefined && !self.cx.scopes[self.module].is_std {
                true => self.float_position(i),
                false => self.float_index(i),
            };
        }
        if self.cx.ty.is_int(i.ty) && i.ty != usize_ {
            let is = i.span;
            i = self.mk(H::Cast(Box::new(i)), usize_, is);
        } else if !self.cx.ty.is_bottom(i.ty) && i.ty != usize_ {
            let tn = self.cx.display(i.ty);
            let mut d = velt_common::Diagnostic::error(
                format!("array index must be an integer, found `{tn}`"),
                i.span,
            );
            if let Some(note) = self.float_division_note(&i) {
                d = d.with_note(note);
            }
            self.cx.error(d);
        }
        set_place_mode(&mut obj, base_mode(want));
        let mode = self.use_mode(elem, want);
        let kind = H::Index {
            base: Box::new(obj),
            index: Box::new(i),
            mode,
        };
        self.mk(kind, elem, span)
    }

    /// `pair[0]` with a literal index: a field of the tuple.
    fn tuple_index(
        &mut self,
        mut obj: hir::Expr,
        ts: &[TyId],
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let n = match &index.kind {
            ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => Some(*value as usize),
            _ => None,
        };
        let Some((n, ety)) = n.and_then(|n| ts.get(n).map(|t| (n, *t))) else {
            self.cx.err(
                "tuple index must be an integer literal within the tuple's length",
                index.span,
            );
            return self.error_expr(span);
        };
        set_place_mode(&mut obj, base_mode(want));
        let mode = self.use_mode(ety, want);
        let kind = H::Field {
            base: Box::new(obj),
            index: n as u32,
            mode,
        };
        self.mk(kind, ety, span)
    }

    /// Enum without payloads (casts to its discriminant).
    pub(crate) fn is_c_like_enum(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => self
                .cx
                .enum_info(*d)
                .is_some_and(|e| e.variants.iter().all(|v| v.payload.is_empty())),
            _ => false,
        }
    }

    /// Is `t` a class type (for "use `new`" hints)?
    pub(crate) fn is_class_def(&self, d: DefId) -> bool {
        self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
    }
}

/// The type of `x as const` (the parser's `const` type name).
pub(crate) fn is_as_const(ty: &ast::TypeExpr) -> bool {
    matches!(&ty.kind, ast::TypeExprKind::Named { path, args } if args.is_empty() && path.len() == 1 && path[0].name == "const")
}

/// An integer literal without a suffix, possibly negated or in parentheses (`-1`, `(300)`).
pub(super) fn untyped_int(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Int { suffix: None, .. }) => true,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        }
        | ast::ExprKind::Paren(expr) => untyped_int(expr),
        _ => false,
    }
}

/// Is `e` a name (in parentheses or not)?
pub(crate) fn is_name(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Paren(inner) => is_name(inner),
        _ => false,
    }
}
