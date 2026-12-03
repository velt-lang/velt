//! Object spread in literals (https://veltlang.com/docs/reference/types/ "Objects, arrays, tuples and maps"),
//! desugared without new HIR: `{ ...a, b: 1 }` is a compile-time merged struct: the fields of
//! each spread source, then the explicit properties, where a later name overrides an earlier one
//! but keeps its position (JS key order). Typed by context it fills that struct (extra spread
//! fields are ignored); otherwise it is an anonymous object. A struct/object *local* is consumed
//! field by field (partial moves: fields that are overridden stay in it and are dropped with
//! it); a class instance or a projected place is copied from (Copy fields) or cloned (the
//! others); any other value is bound to a temporary first. Fields private to another type are
//! skipped. An optional source field (`a?: T`) is copied only while present, as JavaScript copies
//! only the keys an object has. Array spread is in `spread_array.rs`.
//!
//! Everything is evaluated in written order, as in JS: an explicit property with effects that
//! would otherwise run out of order is held in a temporary first (`written_order.rs`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::written_order::Part;
use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{
    self, AdtKind, DefId, ExprKind as H, Intrinsic, StmtKind as S, TyId, TyKind, UseMode,
};

pub(super) fn has_spread(props: &[ast::ObjectProp]) -> bool {
    props
        .iter()
        .any(|p| matches!(p, ast::ObjectProp::Spread(_)))
}

/// Where a spread field's value comes from.
#[derive(Clone)]
pub(super) struct Src {
    /// The source field is optional (`a?: T`): it may be absent.
    pub(super) optional: bool,
    /// It keeps "absent" apart from a present `null` (`a?: T | null`, `hir::FieldDef::presence`).
    pub(super) presence: bool,
    /// A class's optional field: an own property even while unset (holding `undefined`), so
    /// it is always copied (`anon::has_presence`).
    pub(super) own: bool,
    /// The source field as a place, for the presence or null test of an optional one.
    pub(super) place: Option<hir::Expr>,
    /// For a source that may be `undefined` or `null` itself (`...o` with `o: T | undefined`):
    /// whether the field is there (the source is present, and so is an optional field).
    pub(super) guard: Option<hir::Expr>,
}

/// A field value of a spread object literal.
pub(super) enum Value<'e> {
    /// Read out of a spread source.
    Read(hir::Expr, Src),
    /// An optional source field over an earlier value: the earlier value stays when the field
    /// is absent, as a JavaScript spread copies only the keys an object has.
    Over(hir::Expr, Src, Box<Value<'e>>),
    /// An explicit property (`key: value` or shorthand `key`).
    Prop(ast::Ident, Option<&'e ast::Expr>),
    /// An explicit property evaluated into a temporary where it is written: its value as
    /// written, and the read of the temporary.
    Held(ast::Ident, Option<&'e ast::Expr>, hir::Expr),
}

impl FnCx<'_, '_> {
    /// Object literal with `...` properties; `target` = struct typed by name or context.
    pub(super) fn spread_object(
        &mut self,
        props: &[ast::ObjectProp],
        target: Option<(DefId, Vec<Option<TyId>>)>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if self.spreads_deferred(props) {
            return self.deferred_spread(props, exp, span);
        }
        let mut lets = vec![];
        let mut entries: Vec<(String, Value)> = vec![];
        let mut explicit: Vec<String> = vec![];
        let mut parts = vec![];
        // The looks each spread recorded (`Seen::Spread`), given the literal's type at the end, and
        // the fields each property writes (for what is written after a spread).
        let mut looks: Vec<(usize, usize, Span)> = vec![];
        let mut writes: Vec<(Option<Span>, Vec<String>)> = vec![];
        // Each key's first source field when a spread adds it: `(key, (source type, index))`.
        let mut sources: Vec<(String, (DefId, u32))> = vec![];
        let mut first: Vec<(String, (DefId, u32))> = vec![];
        for p in props {
            let new: Vec<(String, Value)> = match p {
                ast::ObjectProp::Spread(e) => {
                    let before = lets.len();
                    // `const o: any = { ...{ q: c ? 1 : a.q } }`: the literal spread is checked
                    // as one an `any` holds, so its values keep their `any` (`any_join`).
                    let any = match (&e.kind, exp) {
                        (ast::ExprKind::Object(_), Some(t)) if self.cx.dynamic(t).is_some() => {
                            Some(t)
                        }
                        _ => None,
                    };
                    // A conditional spread over earlier keys (`spread_cond.rs`).
                    let called = self.getters_called(e);
                    let e = called.as_ref().unwrap_or(e);
                    let any = match any {
                        None if super::spread_cond::is_cond(e) => {
                            let earlier = self.entry_types(&entries);
                            self.cond_spread_hint_over(e, &earlier)
                        }
                        any => any,
                    };
                    let seen = self.cx.object_copies.seen.len();
                    let fields = self.spread_fields(e, any, &mut lets, false);
                    // The source field each key reads, for the order the keys come in (#1593).
                    for (n, h, _) in &fields {
                        if let Some(at) = self.source_field(h) {
                            sources.push((n.clone(), at));
                        }
                    }
                    looks.push((seen, self.cx.object_copies.seen.len(), e.span));
                    // Only the fields it surely sets: not an optional one, nor one of a source
                    // that may be missing (`T | undefined`, one branch of a conditional).
                    let sure = fields
                        .iter()
                        .filter(|f| !f.2.optional && f.2.guard.is_none());
                    writes.push((Some(e.span), sure.map(|f| f.0.clone()).collect()));
                    parts.push(self.spread_part(e.span, &lets[before..], lets.len()));
                    (fields.into_iter())
                        .map(|(n, h, src)| (n, Value::Read(h, src)))
                        .collect()
                }
                ast::ObjectProp::KeyValue(k, v) => {
                    writes.push((None, vec![k.name.clone()]));
                    let effects = self.effects(v);
                    parts.push(Part::prop(k, Some(v), effects, lets.len()));
                    vec![(k.name.clone(), Value::Prop(k.clone(), Some(v)))]
                }
                ast::ObjectProp::Shorthand(k) => {
                    writes.push((None, vec![k.name.clone()]));
                    let effects = self.name_effects(k);
                    parts.push(Part::prop(k, None, effects, lets.len()));
                    vec![(k.name.clone(), Value::Prop(k.clone(), None))]
                }
                ast::ObjectProp::Method(_) => vec![],
            };
            for (name, v) in new {
                if let Value::Prop(k, _) = &v {
                    if explicit.contains(&name) {
                        self.cx.err(
                            format!("duplicate field `{name}` in object literal"),
                            k.span,
                        );
                        continue;
                    }
                    explicit.push(name.clone());
                }
                match entries.iter_mut().find(|(n, _)| *n == name) {
                    Some(slot) => {
                        let none = Src {
                            optional: false,
                            presence: false,
                            own: false,
                            place: None,
                            guard: None,
                        };
                        let prev = std::mem::replace(
                            &mut slot.1,
                            Value::Read(self.error_expr(span), none),
                        );
                        slot.1 = match v {
                            Value::Read(h, src) if src.optional => {
                                Value::Over(h, src, Box::new(prev))
                            }
                            v => v,
                        };
                    }
                    None => {
                        if let Some((_, at)) = sources.iter().find(|(n, _)| *n == name) {
                            first.push((name.clone(), *at));
                        }
                        entries.push((name, v))
                    }
                }
            }
            sources.clear();
        }
        self.order_written(parts, &mut entries, target.as_ref(), &mut lets);
        let lit = match target {
            Some((d, slots)) => self.spread_struct(d, slots, entries, exp, span, &mut lets),
            None => {
                let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
                let lit = self.spread_anon(entries, span, &mut lets);
                self.note_spread_order(lit.ty, &names, &first);
                lit
            }
        };
        self.cx.object_copies.spread_into(&looks, lit.ty);
        self.cx.object_copies.written_after(&writes);
        self.with_lets(lets, lit)
    }

    /// The `Record` def and value type `V` of the first spread source of `props` that is a
    /// `Record<string, V>` (or `Record<string, V> | null`).
    pub(super) fn spread_string_record(
        &mut self,
        props: &[ast::ObjectProp],
    ) -> Option<(DefId, TyId)> {
        let str_ = self.cx.ty.str_;
        props.iter().find_map(|p| {
            let ast::ObjectProp::Spread(e) = p else {
                return None;
            };
            // A `Record<string, V> | null` too: spreading `null` or `undefined` adds nothing.
            // A path is typed in place; any other expression (`{ ...get() }`) by a trial check,
            // and evaluated once where the literal is built.
            let t = match self.peek_ty(e) {
                Some(t) => t,
                None if super::record_literal::computed_entry(e).is_none() => self.trial_type(e)?,
                None => return None,
            };
            let t = self.cx.ty.core(t).unwrap_or(t);
            let t = self.cx.record_view(t).map_or(t, |(base, _)| base);
            let (k, v) = self.record_args(t)?;
            let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
                return None;
            };
            (k == str_).then_some((*d, v))
        })
    }

    /// `{ stmts; value }` (or just `value` when there are no statements).
    pub(crate) fn with_lets(&mut self, lets: Vec<hir::Stmt>, value: hir::Expr) -> hir::Expr {
        if lets.is_empty() {
            return value;
        }
        let (ty, span) = (value.ty, value.span);
        let block = hir::Block {
            stmts: lets,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// A fresh temporary initialized with `init` (appended to `lets`), read as `Local(Borrow)`.
    pub(super) fn temp(
        &mut self,
        name: &str,
        init: hir::Expr,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let (ty, span) = (init.ty, init.span);
        let l = self.new_local(name, ty, false, span, LocalKind::Temp);
        lets.push(hir::Stmt {
            kind: S::Let {
                local: l,
                init: Some(init),
            },
            span,
        });
        self.mk(H::Local(l, UseMode::Borrow), ty, span)
    }

    /// The accessible fields of spread source `e`, each read per the module docs, with whether
    /// the field is optional (`a?: T`: absent when it holds its nothing; an `a?: T | null` is
    /// absent when it holds `undefined` and passes a present `null`).
    pub(super) fn spread_source(
        &mut self,
        e: &ast::Expr,
        lets: &mut Vec<hir::Stmt>,
    ) -> Vec<(String, hir::Expr, bool)> {
        self.spread_fields(e, None, lets, true)
            .into_iter()
            .map(|(n, h, src)| {
                let optional = src.optional && !(src.presence && self.is_three_state(h.ty));
                (n, h, optional)
            })
            .collect()
    }

    /// [`spread_source`](Self::spread_source), with whether each field is optional;
    /// `record_ok`: a `Record` source gives no fields (else it is reported: its entries are no
    /// fields of an object type).
    pub(super) fn spread_fields(
        &mut self,
        e: &ast::Expr,
        hint: Option<TyId>,
        lets: &mut Vec<hir::Stmt>,
        record_ok: bool,
    ) -> Vec<(String, hir::Expr, Src)> {
        let called = self.getters_called(e);
        let e = called.as_ref().unwrap_or(e);
        let hint = hint.or_else(|| self.cond_spread_hint(e));
        let h = self.expr(e, hint, Want::Borrow);
        if !record_ok && self.record_args(h.ty).is_some() {
            let tn = self.cx.display(h.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("cannot spread the `{tn}` into an object of a fixed shape"),
                    e.span,
                )
                .with_note("a record's keys are known only at run time: build a `Record` (`const o: Record<string, V> = { ...r }`)"),
            );
            return vec![];
        }
        let seen = crate::object_copies::Seen::Spread(None);
        self.cx.object_copies.observe(h.ty, e.span, seen);
        if super::object_keys::reevaluable(e) && self.may_be_typed_proxy(h.ty) {
            // A typed proxy's keys are what its traps list (`proxySpreadCheck`).
            let check = self.proxy_spread_check(e, h.ty);
            lets.push(hir::Stmt {
                kind: hir::StmtKind::Expr(check),
                span: e.span,
            });
        }
        let h = match self.optional_source(h, e.span, lets) {
            Ok(fields) => return fields,
            Err(h) => h,
        };
        let Some((d, args)) = self.adt_of(h.ty) else {
            if !self.cx.ty.is_bottom(h.ty) {
                let tn = self.cx.display(h.ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("cannot spread a value of type `{tn}` into an object"),
                        e.span,
                    )
                    .with_note(match self.cx.has_type_params(h.ty) {
                        // `...x` with `x: T | undefined`.
                        true => "a spread of a type parameter's value that may be `undefined` or `null` is not supported yet (#350); test it first (`x === undefined ? {} : { ...x }`)",
                        false => "object spread works on structs, classes and object literals",
                    }),
                );
            }
            return vec![];
        };
        let is_class = self.is_class_def(d);
        let (mut base, moves) = match &h.kind {
            H::Local(..) => (h, !is_class),
            _ if is_place(&h) => (h, false),
            _ => (self.temp("<spread>", h, lets), !is_class),
        };
        set_place_mode(&mut base, UseMode::Borrow);
        let (fields, kind) = self
            .cx
            .adt(d)
            .map(|a| (a.fields.clone(), a.kind))
            .unwrap_or((vec![], crate::hir::AdtKind::Struct));
        let mut out = vec![];
        let hidden = self.cx.hidden_keys();
        for (i, f) in fields.iter().enumerate() {
            // ES private fields (`#x`) are never copied, as in JavaScript, and neither are
            // non-enumerable brands (`crate::defined_props`).
            if f.name.starts_with(ast::PRIVATE_NAME_PREFIX)
                || f.private_to.is_some_and(|o| !self.private_allowed(o))
                || hidden.contains(&f.name)
            {
                continue;
            }
            let fty = self.cx.subst(f.ty, &args);
            let presence = crate::anon::has_presence(&self.cx.ty, kind, f);
            // An optional field is read only when present, so it is shared rather than moved
            // (a conditional move would leave the source half-owned).
            let read = self.field_read(&base, i as u32, fty, moves && !f.optional, e.span);
            let place = f.optional.then(|| {
                let field = H::Field {
                    base: Box::new(base.clone()),
                    index: i as u32,
                    mode: UseMode::Borrow,
                };
                self.mk(field, fty, e.span)
            });
            let src = Src {
                optional: f.optional,
                presence,
                own: f.optional && kind == crate::hir::AdtKind::Class,
                place,
                guard: None,
            };
            out.push((f.name.clone(), read, src));
        }
        out
    }

    /// Field `index` of `base`: copied, moved out (`moves`), or cloned.
    pub(super) fn field_read(
        &mut self,
        base: &hir::Expr,
        index: u32,
        ty: TyId,
        moves: bool,
        span: Span,
    ) -> hir::Expr {
        let copy = self.cx.is_copy(ty);
        let mode = match (copy, moves) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let field = self.mk(
            H::Field {
                base: Box::new(base.clone()),
                index,
                mode,
            },
            ty,
            span,
        );
        if mode != UseMode::Borrow {
            return field;
        }
        self.intrinsic(Intrinsic::Share, vec![field], ty, span)
    }

    /// `{ ...h }` with `h` an object that may be `undefined` or `null` (`V | undefined`): an
    /// object of its fields, each absent while `h` is missing, for a spread in a generic body
    /// (`body/expr/generic_spread.rs`). `Err` gives back any other value.
    pub(super) fn optional_part(
        &mut self,
        h: hir::Expr,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Result<hir::Expr, hir::Expr> {
        let fields = self.optional_source(h, span, lets)?;
        let entries = fields
            .into_iter()
            .map(|(n, h, src)| (n, Value::Read(h, src)))
            .collect();
        Ok(self.spread_anon(entries, span, lets))
    }

    fn spread_anon(
        &mut self,
        entries: Vec<(String, Value)>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let mut fields: Vec<crate::anon::ShapeField> = vec![];
        let mut hs = vec![];
        let mut posts = vec![];
        for (i, (name, v)) in entries.into_iter().enumerate() {
            // A field that may still be absent stays optional (`{ ...p }` with `p: Partial<T>`),
            // and keeps "absent" apart from `null` when a source does (`a?: T | null`).
            let (absent, presence) = (may_be_absent(&v), any_presence(&v));
            let h = if absent && presence {
                let rt = last_read_ty(&v).expect("ICE: an absent field is read");
                posts.push((i as u32, v));
                self.intrinsic(hir::Intrinsic::FieldAbsent, vec![], rt, span)
            } else {
                self.spread_value(v, None, false, span, lets)
            };
            let (declared, optional) = match self.cx.ty.opt_payload(h.ty) {
                _ if absent && presence => (h.ty, true),
                Some(p) if absent => (p, true),
                // `q?: any`: the `any` holds the `undefined` itself.
                None if absent && self.cx.dynamic(h.ty).is_some() => (h.ty, true),
                _ => (h.ty, false),
            };
            fields.push(crate::anon::ShapeField {
                name,
                ty: declared,
                readonly: false,
                optional,
            });
            hs.push(h);
        }
        let (def, type_args) = self.cx.anon_def_with(&fields, self.module);
        let ty = self.cx.ty.intern(TyKind::Adt(def, type_args.clone()));
        let kind = H::AdtLit {
            def,
            type_args,
            fields: hs,
            converted: hir::Conversion::No,
        };
        let lit = self.mk(kind, ty, span);
        self.apply_posts(lit, posts, span, lets)
    }

    /// The struct or object type field `h` reads (a spread's read of its source), as
    /// `(type, field index)`.
    fn source_field(&self, h: &hir::Expr) -> Option<(DefId, u32)> {
        let h = match &h.kind {
            // A borrowed field is shared (`field_read`).
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => h,
        };
        let H::Field { base, index, .. } = &h.kind else {
            return None;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return None;
        };
        let a = self.cx.adt(*d)?;
        (a.kind != AdtKind::Class).then_some((*d, *index))
    }

    /// The order the keys of `{ ...a, ... }` (of type `ty`, keys `names` in the order written)
    /// come in: those a spread added first follow the order of their source's keys, which
    /// lowering knows (`hir::Program::key_orders`, #1593): `[u32::MAX - 1, source, (index in
    /// `ty`, index in the source)...]` per source.
    fn note_spread_order(&mut self, ty: TyId, names: &[String], first: &[(String, (DefId, u32))]) {
        let TyKind::Adt(r, _) = self.cx.ty.kind(ty) else {
            return;
        };
        let r = *r;
        let Some(fields) = self.cx.adt(r).map(|a| a.fields.clone()) else {
            return;
        };
        if fields.len() < 2 || first.is_empty() {
            return;
        }
        let mut by_source: Vec<(DefId, Vec<u32>)> = vec![];
        for name in names {
            let Some((_, (d, j))) = first.iter().find(|(n, _)| n == name) else {
                continue;
            };
            let Some(k) = fields.iter().position(|f| f.name == *name) else {
                continue;
            };
            match by_source.iter_mut().find(|(s, _)| s == d) {
                Some((_, pairs)) => pairs.extend([k as u32, *j]),
                None => by_source.push((*d, vec![k as u32, *j])),
            }
        }
        for (d, pairs) in by_source {
            let mut order = vec![u32::MAX - 1, d.0];
            order.extend(pairs);
            self.cx.key_orders.push((r, order));
        }
    }

    fn spread_struct(
        &mut self,
        d: DefId,
        mut slots: Vec<Option<TyId>>,
        entries: Vec<(String, Value)>,
        exp: Option<TyId>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let a = self.cx.adt(d).expect("ICE: struct");
        let (sname, fields, kind) = (a.name.clone(), a.fields.clone(), a.kind);
        // The keys a spread adds come in its source's order: the type keeps its declaration
        // order (`hir::Program::key_orders`, #1593).
        if fields.len() > 1 {
            self.cx.key_orders.push((d, vec![u32::MAX]));
        }
        let mut values: Vec<Option<hir::Expr>> = fields.iter().map(|_| None).collect();
        let mut posts = vec![];
        for (name, v) in entries {
            let i = fields.iter().position(|f| f.name == name);
            let h = match (v, i) {
                // Extra fields of a spread source are not part of the target type.
                (Value::Read(..) | Value::Over(..), None) => continue,
                // A target field that keeps "absent" apart from `null` (`a?: T | null`): left
                // absent in the literal, then set from each source that has it, in order.
                (v @ (Value::Read(..) | Value::Over(..)), Some(i))
                    if may_be_absent(&v)
                        && crate::anon::has_presence(&self.cx.ty, kind, &fields[i]) =>
                {
                    let expected = self.cx.subst_known(fields[i].ty, &slots);
                    posts.push((i as u32, v));
                    self.intrinsic(hir::Intrinsic::FieldAbsent, vec![], expected, span)
                }
                (v @ (Value::Read(..) | Value::Over(..)), Some(i)) => {
                    let expected = self.cx.subst_known(fields[i].ty, &slots);
                    let watched = crate::anon::absent_is_null(&self.cx.ty, kind, &fields[i]);
                    self.spread_value(v, Some(expected), watched, span, lets)
                }
                (Value::Prop(k, value), Some(i)) => {
                    self.check_private(fields[i].private_to, &k.name, k.span);
                    self.cx
                        .rec_ref(k.span, crate::ide::record::Target::Field(d, i as u32));
                    let expected = self.cx.subst_known(fields[i].ty, &slots);
                    if fields[i].optional {
                        let slot = crate::body::OptionalSlot::Field;
                        match value {
                            Some(v) => self.optional_slot(v, slot),
                            None => self.optional_slots.push((k.span, slot)),
                        }
                    }
                    let watched = crate::anon::absent_is_null(&self.cx.ty, kind, &fields[i]);
                    self.field_value(&k, value, Some(expected), watched)
                }
                (Value::Held(k, value, h), Some(i)) => {
                    self.check_private(fields[i].private_to, &k.name, k.span);
                    self.cx
                        .rec_ref(k.span, crate::ide::record::Target::Field(d, i as u32));
                    if fields[i].optional {
                        let slot = crate::body::OptionalSlot::Field;
                        match value {
                            Some(v) => self.optional_slot(v, slot),
                            None => self.optional_slots.push((k.span, slot)),
                        }
                    }
                    h
                }
                (Value::Prop(k, value), None) => {
                    self.no_such_field(d, &k, &sname);
                    self.prop_value(&k, value, None);
                    continue;
                }
                (Value::Held(k, ..), None) => {
                    self.no_such_field(d, &k, &sname);
                    continue;
                }
            };
            let i = i.expect("ICE: field index");
            self.cx.match_ty(fields[i].ty, h.ty, &mut slots);
            values[i] = Some(h);
        }
        let lit = self.finish_struct(d, slots, values, exp, span);
        self.apply_posts(lit, posts, span, lets)
    }

    /// `lit`, with the fields in `posts` set afterwards from their sources in order: an explicit
    /// property or a field every source has always, an optional source field only when it is
    /// present (a presence flag, or not `null`). The literal goes to a temporary in `lets`.
    fn apply_posts(
        &mut self,
        lit: hir::Expr,
        posts: Vec<(u32, Value)>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        if posts.is_empty() {
            return lit;
        }
        let ty = lit.ty;
        let field_tys: Vec<TyId> = match self.cx.ty.kind(ty).clone() {
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = self
                    .cx
                    .adt(d)
                    .map(|a| a.fields.iter().map(|f| f.ty).collect())
                    .unwrap_or_default();
                tys.into_iter().map(|t| self.cx.subst(t, &args)).collect()
            }
            _ => return lit,
        };
        let l = self.new_local("<spread>", ty, true, span, LocalKind::Temp);
        lets.push(hir::Stmt {
            kind: S::Let {
                local: l,
                init: Some(lit),
            },
            span,
        });
        for (i, v) in posts {
            let fty = field_tys[i as usize];
            for part in chain(v) {
                let stmt = self.post_assign(l, ty, i, fty, part, span);
                lets.push(stmt);
            }
        }
        self.mk(H::Local(l, UseMode::Move), ty, span)
    }

    /// `tmp.f = value` for one part of a field's spread chain, guarded when the part may be
    /// absent.
    fn post_assign(
        &mut self,
        l: hir::LocalId,
        ty: TyId,
        index: u32,
        fty: TyId,
        part: Value,
        span: Span,
    ) -> hir::Stmt {
        let (value, guard) = match part {
            Value::Prop(k, value) => (self.prop_value(&k, value, Some(fty)), None),
            Value::Held(.., h) => (self.coerce(h, fty), None),
            Value::Read(h, src) | Value::Over(h, src, _) => {
                let guard = self.source_guard(&src, span);
                (self.coerce(h, fty), guard)
            }
        };
        let base = self.mk(H::Local(l, UseMode::Borrow), ty, span);
        let place = H::Field {
            base: Box::new(base),
            index,
            mode: UseMode::Borrow,
        };
        let place = self.mk(place, fty, span);
        let unit = self.cx.ty.unit;
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value),
        };
        let assign = self.mk(assign, unit, span);
        let Some(cond) = guard else {
            return hir::Stmt {
                kind: S::Expr(assign),
                span,
            };
        };
        let then = hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Expr(assign),
                span,
            }],
            value: None,
            span,
        };
        hir::Stmt {
            kind: S::If {
                cond,
                then,
                els: None,
            },
            span,
        }
    }

    /// When a spread field is there, if that depends on the value: its source is present, and so
    /// is an optional field.
    pub(super) fn source_guard(&mut self, src: &Src, span: Span) -> Option<hir::Expr> {
        match src.place.clone() {
            _ if src.guard.is_some() => src.guard.clone(),
            Some(p) if src.presence => {
                let b = self.cx.ty.bool_;
                Some(self.intrinsic(hir::Intrinsic::FieldPresent, vec![p], b, span))
            }
            // A class's optional field is always present: copied, `undefined` too.
            Some(p) if src.optional && !src.own => Some(self.null_test(p, false, span)),
            _ => None,
        }
    }

    /// The HIR value of a spread field (`expected`: the target field's type, if known;
    /// `watched`: as for [`Self::field_value`]).
    fn spread_value(
        &mut self,
        v: Value,
        expected: Option<TyId>,
        watched: bool,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        match v {
            Value::Read(h, _) | Value::Held(.., h) => h,
            Value::Prop(k, value) => self.field_value(&k, value, expected, watched),
            Value::Over(h, src, prev) => {
                let prev = match *prev {
                    // A property under an optional field is evaluated whether or not the field
                    // is present, as in JavaScript: into a temporary, after the spread sources.
                    Value::Prop(k, value) => {
                        let p = self.field_value(&k, value, expected, watched);
                        let mode = if self.cx.is_copy(p.ty) {
                            UseMode::Copy
                        } else {
                            UseMode::Move
                        };
                        let mut t = self.temp("<spread>", p, lets);
                        set_place_mode(&mut t, mode);
                        t
                    }
                    prev => self.spread_value(prev, expected, watched, span, lets),
                };
                if self.cx.ty.opt_payload(h.ty).is_none() {
                    return h;
                }
                // A target field that cannot hold `undefined` (`name: string` from a
                // `Partial<U>`'s `name?: string`) keeps the earlier value when the source holds
                // `undefined`, present or not (TypeScript types the result so, too).
                // Without a target, the field is the earlier value's type, as TypeScript types
                // `{ ...u, ...p }` with `u.n: F` and `p.n?: F`.
                let target = expected.unwrap_or(prev.ty);
                let keeps_undefined = self.cx.dynamic(target).is_some()
                    || self
                        .cx
                        .ty
                        .nothing_of(target)
                        .is_some_and(|n| n.has_undefined());
                // A class's optional field is always present: its `undefined` overrides, and
                // is a `TypeError` over a field that can't hold it, as below.
                if src.own {
                    if keeps_undefined {
                        return h;
                    }
                    let fail = self.spread_undefined_error(target, span);
                    return self.undefined_keeps(h, fail, span);
                }
                if let Some(cond) = src.guard {
                    // A field of a source that may be missing (`...o`, `o: T | undefined`):
                    // copied only when it is there; a target field that cannot hold
                    // `undefined` takes a present one's value.
                    let then = match keeps_undefined {
                        true => h,
                        false => {
                            let fail = self.spread_undefined_error(target, span);
                            self.undefined_keeps(h, fail, span)
                        }
                    };
                    let ty = then.ty;
                    let prev = self.coerce(prev, ty);
                    let kind = H::If {
                        cond: Box::new(cond),
                        then: Box::new(then),
                        els: Box::new(prev),
                    };
                    return self.mk(kind, ty, span);
                }
                match src.place {
                    // A present `null` overrides; only an absent field keeps the earlier value.
                    Some(p) if src.presence && keeps_undefined => {
                        let b = self.cx.ty.bool_;
                        let cond = self.intrinsic(hir::Intrinsic::FieldPresent, vec![p], b, span);
                        let ty = h.ty;
                        let prev = self.coerce(prev, ty);
                        let kind = H::If {
                            cond: Box::new(cond),
                            then: Box::new(h),
                            els: Box::new(prev),
                        };
                        self.mk(kind, ty, span)
                    }
                    // A field the target can't leave `undefined` (`name: string` from a
                    // `Partial<U>`'s `name?: string`): absent, it keeps the earlier value; a
                    // present `undefined` is a `TypeError` (Node would copy it, which the type
                    // can't hold); a present value (a `null` of a `T | null`) overrides.
                    Some(p) if src.presence => {
                        let b = self.cx.ty.bool_;
                        let cond = self.intrinsic(hir::Intrinsic::FieldPresent, vec![p], b, span);
                        let fail = self.spread_undefined_error(target, span);
                        let then = self.undefined_keeps(h, fail, span);
                        let ty = then.ty;
                        let prev = self.coerce(prev, ty);
                        let kind = H::If {
                            cond: Box::new(cond),
                            then: Box::new(then),
                            els: Box::new(prev),
                        };
                        self.mk(kind, ty, span)
                    }
                    // `nick?: T | null` into a `nick: T | null` without a flag: its `undefined`
                    // keeps the earlier value, its `null` overrides.
                    _ if !keeps_undefined && self.is_three_state(h.ty) => {
                        self.undefined_keeps(h, prev, span)
                    }
                    _ => self.nullish_exprs(h, prev, span),
                }
            }
        }
    }
}

/// The parts of a field's spread value, earliest first (an `Over` unfolds into what it is
/// over, then itself).
fn chain(v: Value) -> Vec<Value> {
    match v {
        Value::Over(h, src, prev) => {
            let mut out = chain(*prev);
            out.push(Value::Read(h, src));
            out
        }
        v => vec![v],
    }
}

/// Every part of `v` is an optional source field, so the field may be absent.
pub(super) fn may_be_absent(v: &Value) -> bool {
    match v {
        Value::Read(_, src) => src.optional,
        Value::Over(_, src, prev) => src.optional && may_be_absent(prev),
        Value::Prop(..) | Value::Held(..) => false,
    }
}

/// Some part of `v` keeps "absent" apart from `null` (`a?: T | null`).
pub(super) fn any_presence(v: &Value) -> bool {
    match v {
        Value::Read(_, src) => src.presence,
        Value::Over(_, src, prev) => src.presence || any_presence(prev),
        Value::Prop(..) | Value::Held(..) => false,
    }
}

/// The type of the latest source read in `v`.
fn last_read_ty(v: &Value) -> Option<TyId> {
    match v {
        Value::Read(h, _) | Value::Over(h, _, _) => Some(h.ty),
        Value::Prop(..) | Value::Held(..) => None,
    }
}
