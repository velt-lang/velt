//! Object spreads and conversions in generic bodies whose fields are known only per
//! instantiation (#350, docs/internals/design/deferred-types.md "Values of deferred types in a
//! generic body"):
//!
//! - `{ ...t, $set }` with `t: T` is the deferred type `TyOp::Spread` over its parts' types (each
//!   explicit property a one-field object type), and its value is an `Intrinsic::SpreadObject`
//!   over the parts. At an instantiation it reduces to the object type JavaScript's spread
//!   builds ([`Ctx::reduce_spread`]): the parts' public fields in order, a later part's field
//!   overriding an earlier one while keeping its position, an optional field copied only while
//!   present.
//! - A value of a generic body used as a type that differs from its own while the type
//!   parameters are unknown (`s: T & { $set }` as a `T`, `{ ...t }` as a `T`) is an `Upcast`,
//!   the same value seen as the other type, with the requirement `TyOp::Convert`: at each
//!   instantiation both must be one object type ([`Ctx::reduce_convert`]). Object types have
//!   fixed layouts, so a value can't be seen as a type with other fields without a copy, and a
//!   copy would be a different object where TypeScript passes the same one: such an
//!   instantiation is an error.

use velt_common::{Diagnostic, Span};

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Nothing, TyId, TyKind, TyOp};

/// What a deferred type that isn't an alias puts between its arguments when shown.
pub(crate) fn op_sep(o: TyOp) -> &'static str {
    match o {
        TyOp::Spread | TyOp::Assign => ", ...",
        TyOp::Convert(_) => " as ",
        _ => " & ",
    }
}

impl Ctx<'_> {
    /// Deferred type `t` (`o` over the known `args`, not an alias) reduced.
    pub(crate) fn reduce_part_op(&mut self, o: TyOp, t: TyId, args: Vec<TyId>, span: Span) -> TyId {
        match o {
            TyOp::Spread => self.reduce_spread(t, args, span),
            TyOp::Assign => self.reduce_assign(t, args, span),
            TyOp::Convert(c) => self.reduce_convert(c, args, span),
            TyOp::TupleRest(k) => self.reduce_tuple_rest(k, args, span),
            _ => self.reduce_intersection(t, args, span),
        }
    }

    /// The deferred spread `op` (`TyOp::Spread`) with known parts `args`, reduced: the object
    /// type of the merged fields, or `Error` (reported at `span`) when a part isn't an object.
    pub(crate) fn reduce_spread(&mut self, op: TyId, args: Vec<TyId>, span: Span) -> TyId {
        let module = self.type_level.op_modules.get(&op).copied().unwrap_or(0);
        let mut out: Vec<ShapeField> = vec![];
        let parts = args.clone();
        for part in args {
            // A class's optional field is an own property even while unset, so it is always
            // copied, its `undefined` too (`anon::has_presence`).
            let class = matches!(self.ty.kind(part), TyKind::Adt(d, _)
                if self.adt(*d).is_some_and(|a| a.kind == AdtKind::Class));
            let Some(fields) = self.spread_part_fields(part) else {
                let tn = self.display(part);
                let mut d = Diagnostic::error(
                    format!("cannot spread a value of type `{tn}` into an object"),
                    span,
                );
                let optional = self
                    .ty
                    .opt_payload(part)
                    .is_some_and(|p| self.spread_part_fields(p).is_some());
                d = match optional {
                    // `...x` with `x: T | undefined` (JavaScript spreads nothing when it is
                    // missing): its fields are known only per instantiation.
                    true => d.with_note("in this generic function the spread's source may be `undefined` or `null`, and its type has a type parameter: such a spread is not supported yet (#350); test the source first (`x === undefined ? { ...a } : { ...a, ...x }`)"),
                    false => d.with_note("in this generic function the spread's source is a type parameter; at this instantiation it is not an object type (object spread works on structs, classes and object types)"),
                };
                if self.is_method_iface(part) {
                    d = d.with_note(format!("`{tn}` is an interface with methods: a spread copies an object's own properties, which are its methods too for an object literal but not for a class instance, and an interface value can be either; spread a value of an object type, or build the object from the fields (`{{ a: x.a }}`)"));
                }
                self.error(d);
                return self.ty.error;
            };
            for f in fields {
                match out.iter_mut().find(|g| g.name == f.name) {
                    // An optional field overrides the earlier value only while present, so the
                    // field keeps the earlier one's optionality and type (`F` under a later
                    // `F | undefined`), as TypeScript types it and as for a concrete spread
                    // (`spread_object`); a present `undefined` over a required field is a
                    // `TypeError` (lowering). TypeScript's `number | string` for one of another
                    // type is a union Velt doesn't build here.
                    Some(g) if f.optional => {
                        let read = self.ty.option_of(f.ty, Nothing::Undefined);
                        // `a?: F | undefined` (a field of a source that may be missing) over
                        // `a: F`: absent, the earlier value stays; a present `undefined` is a
                        // `TypeError` (lowering), as for a concrete spread.
                        let payload = self.ty.opt_payload(f.ty).map(|p| self.canon(p));
                        let fits = (class && self.canon(g.ty) == self.canon(read))
                            || payload == Some(self.canon(g.ty));
                        if self.canon(g.ty) != self.canon(f.ty) && !fits {
                            let (gt, ft) = (self.display(g.ty), self.display(f.ty));
                            let msg = format!("this generic function spreads an optional field `{}` of type `{ft}` over an earlier value of type `{gt}`, which is not supported yet at this instantiation (#350)", f.name);
                            self.error(Diagnostic::error(msg, span).with_note(
                                "JavaScript keeps the earlier value while the field is absent, so the field would hold either type; give both the same type",
                            ));
                            return self.ty.error;
                        }
                        g.readonly = false;
                    }
                    Some(g) => {
                        g.ty = f.ty;
                        g.optional = false;
                        g.readonly = false;
                    }
                    None => out.push(ShapeField {
                        readonly: false,
                        ..f
                    }),
                }
            }
        }
        let into = self.anon_type_with(&out, module);
        // A converted value spread here shows the copy only where the object made is looked at
        // (object_copies.rs `derived_targets`).
        // Each part's later parts' fields: set after it, in Node as here. Only the fields a part
        // surely sets: not an optional one, nor any of a part that may be missing.
        let names: Vec<Vec<String>> = (parts.iter())
            .map(|&p| match self.ty.opt_payload(p) {
                Some(_) => vec![],
                None => (self.spread_part_fields(p).unwrap_or_default().iter())
                    .filter(|f| !f.optional)
                    .map(|f| f.name.clone())
                    .collect(),
            })
            .collect();
        self.note_parts_order(&parts, into);
        self.note_generic_spread(&parts, into);
        for (i, &p) in parts.iter().enumerate() {
            let after: Vec<String> = names[i + 1..].iter().flatten().cloned().collect();
            self.object_copies.type_spreads.push((p, span, into, after));
        }
        into
    }

    /// The deferred `Object.assign` result `op` (`TyOp::Assign`) with known parts `args`: the
    /// spread of the parts, with the first part's function first when it is a callable object
    /// (`crate::callables`), as a callable object type. JavaScript adds the sources' fields to
    /// the target itself; Velt's objects have fixed fields, so the result is a new object, and
    /// that copy of the target is checked like any other (`crate::object_copies`): the program
    /// must not be able to tell it from the target (owner decision q374).
    pub(crate) fn reduce_assign(&mut self, op: TyId, args: Vec<TyId>, span: Span) -> TyId {
        let Some(&target) = args.first() else {
            return self.ty.error;
        };
        // A source's field the target has: JavaScript writes it into the target, which the new
        // object would leave as it was.
        let own: Vec<String> = (self
            .spread_part_fields(target)
            .unwrap_or_default()
            .into_iter())
        .map(|f| f.name)
        .collect();
        for &source in &args[1..] {
            let fields = self.spread_part_fields(source).unwrap_or_default();
            if let Some(f) = fields.iter().find(|f| own.contains(&f.name)) {
                let (tn, sn) = (self.display(target), self.display(source));
                self.error(
                    Diagnostic::error(
                        format!("this generic function's `Object.assign` writes field `{}` of a `{sn}` into a `{tn}`, which has it, at this instantiation: not supported yet", f.name),
                        span,
                    )
                    .with_note("JavaScript writes the field into the target object itself; Velt's objects have fixed fields, so the result is a new object and the target would keep its old value (#379)")
                    .with_note("help: give the source only fields the target doesn't have, or build the result as an object literal (`{ ...t, ...s }`)"),
                );
                return self.ty.error;
            }
        }
        // The parts' spreads `reduce_spread` records are not looks of the program: the copy of
        // the target is checked as one (below).
        let spreads = self.object_copies.type_spreads.len();
        let spread = self.reduce_spread(op, args.clone(), span);
        self.object_copies.type_spreads.truncate(spreads);
        if spread == self.ty.error {
            return spread;
        }
        let call = (self.public_fields(target).into_iter())
            .find(|f| f.name == crate::callables::CALL_FIELD);
        let into = match call {
            Some(call) => {
                let module = self.type_level.op_modules.get(&op).copied().unwrap_or(0);
                let mut fields = vec![ShapeField {
                    readonly: false,
                    optional: false,
                    ..call
                }];
                fields.extend(self.public_fields(spread));
                self.anon_type_with(&fields, module)
            }
            None => spread,
        };
        let fields: Vec<String> = (self.public_fields(target).into_iter())
            .map(|f| f.name)
            .collect();
        self.object_copies.copies.push(crate::object_copies::Copy {
            from: target,
            to: into,
            fields,
            absent: vec![],
            span,
            source: None,
            fresh: false,
            in_order: false,
            generic: true,
            record: false,
            assign: true,
            literal: false,
            callees: vec![],
        });
        into
    }

    /// Can a spread of object type `from` be built as object type `to`: the same field names,
    /// each of `to`'s type, or of that type or `undefined` (a present `undefined` is a
    /// `TypeError` then, as for a concrete spread with an expected type)?
    fn spread_fits(&mut self, from: TyId, to: TyId) -> bool {
        let (have, want) = (self.public_fields(from), self.public_fields(to));
        if have.len() != want.len() || !self.is_object_type(to) {
            return false;
        }
        want.iter().all(|w| {
            have.iter().find(|h| h.name == w.name).is_some_and(|h| {
                let (ht, wt) = (self.canon(h.ty), self.canon(w.ty));
                let relaxed = self.ty.option_of(w.ty, Nothing::Undefined);
                (ht == wt || ht == self.canon(relaxed)) && (w.optional || !h.optional)
            })
        })
    }

    /// The fields a spread copies out of a value of concrete type `t` (its public fields, not
    /// ES private ones or hidden brands), or `None` when `t` is not an object type that lowering
    /// can read fields of by name.
    pub(crate) fn spread_part_fields(&mut self, t: TyId) -> Option<Vec<ShapeField>> {
        let TyKind::Adt(d, _) = self.ty.kind(t).clone() else {
            return None;
        };
        let kind = self.adt(d)?.kind;
        if !matches!(kind, AdtKind::Anon | AdtKind::Struct | AdtKind::Class)
            || Some(d) == self.prelude_adt("Record")
        {
            return None;
        }
        let hidden = self.hidden_keys();
        let mut fields = self.public_fields(t);
        fields.retain(|f| {
            !f.name.starts_with(velt_syntax::ast::PRIVATE_NAME_PREFIX) && !hidden.contains(&f.name)
        });
        Some(fields)
    }

    /// The fields of object type `to` when object type `from` has each of them, of the same
    /// type and optionality (`from` has more): a copy of them converts a `from` to a `to`.
    /// `None` for anything else (a class, a record, a missing or different field).
    fn part_copy(&mut self, from: TyId, to: TyId) -> Option<Vec<String>> {
        let object = |cx: &Self, t: TyId| match cx.ty.kind(t) {
            TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| {
                (a.kind == AdtKind::Anon || cx.field_only_of.contains_key(d))
                    && Some(*d) != cx.prelude_adt("Record")
            }),
            _ => false,
        };
        if !(object(self, from) && object(self, to)) {
            return None;
        }
        let (have, want) = (self.public_fields(from), self.public_fields(to));
        if want.is_empty() || want.len() >= have.len() {
            return None;
        }
        let mut names = vec![];
        for w in &want {
            let f = have.iter().find(|f| f.name == w.name)?;
            let same = self.canon(f.ty) == self.canon(w.ty) || self.same_ty(f.ty, w.ty);
            if !same || f.optional != w.optional {
                return None;
            }
            names.push(w.name.clone());
        }
        Some(names)
    }

    /// The requirement of a `...rest` of a value of type `from`, which is a `rest`: `from` is an
    /// object type whose fields are all there is of its values (a class without `private` or `protected` fields).
    fn reduce_rest(&mut self, from: TyId, rest: TyId, span: Span) -> TyId {
        let hidden = self.class_of(from).is_some_and(|(d, _)| {
            let fields = self.adt(d).map(|a| &a.fields[..]).unwrap_or_default();
            (fields.iter())
                .filter(|f| !f.name.starts_with(velt_syntax::ast::PRIVATE_NAME_PREFIX))
                .any(|f| f.private_to.is_some() || self.protected_field(d, &f.name).is_some())
        });
        let whole = self.spread_part_fields(from).is_some() && !hidden;
        if !whole || self.spread_part_fields(rest).is_none() {
            let tn = self.display(from);
            self.error(
                Diagnostic::error(
                    format!("`...rest` of a value of type `{tn}` is not supported yet in a generic function"),
                    span,
                )
                .with_note("`...rest` of a type parameter takes the rest of an object type, an interface of fields or a class instance without `private` or `protected` fields"),
            );
            return self.ty.error;
        }
        self.note_generic_spread(&[from], rest);
        let spreads = &mut self.object_copies.type_spreads;
        spreads.push((from, span, rest, vec![]));
        rest
    }

    /// The requirement `TyOp::Convert` number `c` with known arguments `[from, to]`: `to` when
    /// a value of `from` is a `to` without a copy (or, for a spread built as `to`, has its
    /// fields), else `Error`, reported at `span`.
    pub(crate) fn reduce_convert(&mut self, c: u32, args: Vec<TyId>, span: Span) -> TyId {
        // An access of an intersection's part has the member's name too, twice for a write
        // (`crate::part_access`).
        let (from, to, member) = match args[..] {
            [from, to] => (from, to, None),
            [from, to, name] => (from, to, Some((name, false))),
            [from, to, name, _] => (from, to, Some((name, true))),
            // The sources of an `Object.assign` (`FnCx::one_class_source`).
            [sources] => return self.reduce_assign_sources(sources, span),
            // A `...rest` of a value of the first (`FnCx::parameter_rest`).
            [from, rest, _, _, _] => return self.reduce_rest(from, rest, span),
            _ => return self.ty.error,
        };
        // A value of a generic body converted to a dynamic type (`never_call`): at this
        // instantiation it must not hold a function with properties seen as one whose call
        // can't be made, whose box couldn't call it.
        let part = self
            .part_iface_args(to)
            .or_else(|| self.union_bound_args(to).filter(|_| member.is_some()));
        if let Some(part) = part {
            let Some(member) = member else {
                return self.ty.error;
            };
            return self.reduce_part_access(from, part, member, span);
        }
        if self.dynamic(to).is_some() {
            return self.never_call_dynamic_instance(from, to, span);
        }
        let (a, b) = (self.canon(from), self.canon(to));
        // A brand is its primitive once brands are erased (`Brand<T>` as `T` at `T = string`).
        let unbranded = |cx: &Self, t: TyId| cx.brand_base(t).unwrap_or(t);
        if a == b || self.same_layout(a, b) || unbranded(self, a) == unbranded(self, b) {
            return to;
        }
        if self.type_level.spread_into.contains(&c) && self.spread_fits(a, b) {
            self.note_parts_order(&[a], b);
            self.whole.generic_made_as(a, b);
            return to;
        }
        // An object type with the target's fields and more (`T & { $set }` as `T`, or as its
        // object part): lowering copies those fields into a new object, and the copy is checked
        // like any other (`crate::object_copies`): the program must not be able to tell it from
        // the original, which TypeScript passes as it is.
        if let Some(fields) = self.part_copy(a, b) {
            let in_order = self
                .public_fields(a)
                .iter()
                .map(|f| &f.name)
                .eq(fields.iter());
            self.object_copies.copies.push(crate::object_copies::Copy {
                from: a,
                to: b,
                fields,
                absent: vec![],
                span,
                source: None,
                fresh: false,
                in_order,
                generic: true,
                record: false,
                assign: false,
                literal: false,
                callees: vec![],
            });
            return to;
        }
        let (fa, tb) = (self.display(a), self.display(b));
        self.error(
            Diagnostic::error(
                format!("this generic function uses a `{fa}` as a `{tb}`, which are different object types at this instantiation"),
                span,
            )
            .with_note("TypeScript passes the same object; Velt's object types have fixed layouts, so the value would have to be copied, and a copy is a different object (#350)")
            .with_note("help: give the type parameter the fields the value has, or build the value the function returns from its fields"),
        );
        self.ty.error
    }
}

/// Is copy `c` a generic `Object.assign`'s (`Ctx::reduce_assign`), which has the sources' fields
/// as well as its target's, as Node's target does after the call?
pub(crate) fn adds_fields(c: &crate::object_copies::Copy) -> bool {
    c.assign
}
