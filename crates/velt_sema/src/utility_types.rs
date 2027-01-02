//! `Partial<T>`, `Required<T>`, `Readonly<T>`, `Pick<T, K>` and `Omit<T, K>`: built-in type
//! operators on a concrete object type (docs/internals/design/shared-models.md "Utility
//! types"). Each result is an ordinary anonymous object type, so `Pick<User, "name">` and
//! `{ name: string }` are the same type.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::anon::{shape_field, ShapeField};
use crate::ctx::Ctx;
use crate::hir::{DefId, LitValue, Nothing, TyId, TyKind};
use crate::resolve::TyEnv;

/// The operators, by name (a user type of the same name wins, as for every built-in).
pub(crate) const OPERATORS: [&str; 5] = ["Partial", "Required", "Readonly", "Pick", "Omit"];

/// What a utility type of a record is (`Ctx::record_utility`): a type, or the fields the operator
/// works on.
enum RecordUtility {
    Type(TyId),
    Fields(Vec<ShapeField>),
}

impl Ctx<'_> {
    /// The type `name<args>` for one of [`OPERATORS`].
    pub(crate) fn resolve_utility(
        &mut self,
        t: &ast::TypeExpr,
        name: &str,
        args: &[ast::TypeExpr],
        env: &TyEnv,
    ) -> TyId {
        let want = if matches!(name, "Pick" | "Omit") {
            2
        } else {
            1
        };
        let tys: Vec<TyId> = args
            .iter()
            .map(|a| {
                let t = self.resolve_type(a, env);
                self.subst(t, &env.args)
            })
            .collect();
        if tys.len() != want {
            self.err(
                format!(
                    "type `{name}` takes {want} type argument(s) but {} were supplied",
                    tys.len()
                ),
                t.span,
            );
            return self.ty.error;
        }
        if tys.contains(&self.ty.error) {
            return self.ty.error;
        }
        // Of `any`, each is `any` (TypeScript; `T extends any ? Omit<T, K> : never` at `any`).
        if self.dynamic(tys[0]) == Some(crate::any::Dynamic::Any) {
            return tys[0];
        }
        // `Readonly<T[]>` is `readonly T[]` (#3061), as `ReadonlyArray<T>` is.
        if let ("Readonly", &TyKind::Array(e)) = (name, self.ty.kind(tys[0])) {
            return match self.ty.is_readonly_array(tys[0]) {
                true => tys[0],
                false => self.ty.readonly_array(e),
            };
        }
        let written = match &args[0].kind {
            ast::TypeExprKind::Named { path, .. } if path.len() == 1 => Some(path[0].name.clone()),
            _ => None,
        };
        // `Pick` / `Omit` of an interface with methods: an interface with those members
        // (`crate::synth_ifaces`).
        if name == "Partial" {
            if let Some(t) = self.partial_iface(tys[0], env.module, t.span) {
                return t;
            }
        }
        if matches!(name, "Pick" | "Omit") && self.is_method_iface(tys[0]) {
            let Some(keys) = self.literal_strings(tys[1]) else {
                let shown = self.display(tys[1]);
                self.err(
                    format!(
                        "`{name}` takes the member names as a string literal type; found `{shown}`"
                    ),
                    args[1].span,
                );
                return self.ty.error;
            };
            return self.pick_iface(tys[0], keys, name == "Omit", env.module, t.span);
        }
        // Of a record with named members: of those members and of the record.
        let view = self.record_view(tys[0]);
        let of = view.map_or(tys[0], |(record, members)| match name {
            "Pick" | "Omit" => record,
            _ => members,
        });
        let fields = match self.record_type_args(of) {
            Some((k, v)) => match self.record_utility(name, (of, k, v), &tys[1..], args[0].span) {
                RecordUtility::Type(t) => return t,
                RecordUtility::Fields(mut fields) => {
                    if let Some((_, members)) = view {
                        self.as_named_members(&mut fields, members);
                    }
                    Some(fields)
                }
            },
            None => self.object_fields(name, of, written, args[0].span),
        };
        let Some(mut fields) = fields else {
            return self.ty.error;
        };
        match name {
            // `?` is a flag over the declared type: `Partial` sets it and `Required` clears it,
            // keeping a written `| null`, as in TypeScript (`Required<{ a?: string | null }>` is
            // `{ a: string | null }`).
            "Partial" => fields.iter_mut().for_each(|f| f.optional = true),
            "Required" => (fields.iter_mut())
                .filter(|f| ast::key_pattern(&f.name).is_none())
                .for_each(|f| f.optional = false),
            "Readonly" => fields.iter_mut().for_each(|f| f.readonly = true),
            _ => {
                let Some(keys) = self.utility_keys(name, tys[0], &fields, tys[1], args[1].span)
                else {
                    return self.ty.error;
                };
                let pick = name == "Pick";
                fields.retain(|f| keys.contains(&f.name) == pick);
            }
        }
        let object = self.anon_type_with(&fields, env.module);
        let Some((record, k, v)) = view
            .filter(|_| !matches!(name, "Pick" | "Omit"))
            .and_then(|(record, _)| self.record_type_args(record).map(|(k, v)| (record, k, v)))
        else {
            return object;
        };
        match self.record_utility(name, (record, k, v), &[], args[0].span) {
            RecordUtility::Type(record) => {
                self.record_view_type(record, object, env.module, t.span)
            }
            RecordUtility::Fields(_) => object,
        }
    }

    /// `Pick` of a record with named members: those of `fields` that are one of the object type
    /// `members` are that member, any other a value of the record.
    fn as_named_members(&mut self, fields: &mut [ShapeField], members: TyId) {
        let named = self.relatable_fields(members).unwrap_or_default();
        for f in fields {
            if let Some(member) = named.iter().find(|m| m.name == f.name) {
                *f = member.clone();
            }
        }
    }

    /// `name<Record<K, V>, …>`, `record` being the record type with its `K` and `V` (#5677). With
    /// literal keys it has a field for each, as TypeScript's record is; of a record with string
    /// keys the result is one again. A record's `readonly` is not checked yet, as an index
    /// signature's is not (`crate::index_signatures`).
    fn record_utility(
        &mut self,
        name: &str,
        (record, k, v): (TyId, TyId, TyId),
        keys: &[TyId],
        span: Span,
    ) -> RecordUtility {
        if self.is_generic_key(k) {
            if !self.defer_param_form() {
                let shown = self.display(record);
                self.error(
                    Diagnostic::error(
                        format!("`{name}` needs a concrete object type; the keys of `{shown}` are a type parameter"),
                        span,
                    )
                    .with_note("utility types on type parameters are not supported yet (#350)"),
                );
            }
            return RecordUtility::Type(self.ty.error);
        }
        // Every key of a record is there already, so `Required` changes nothing.
        if matches!(name, "Required" | "Readonly") {
            return RecordUtility::Type(record);
        }
        if let Some(fields) = self.relatable_fields(record) {
            return RecordUtility::Fields(fields);
        }
        match (name, keys) {
            ("Partial", _) if self.dynamic(v).is_none() => {
                let TyKind::Adt(d, _) = *self.ty.kind(record) else {
                    return RecordUtility::Type(record);
                };
                let v = self.ty.option_of(v, Nothing::Undefined);
                RecordUtility::Type(self.ty.intern(TyKind::Adt(d, vec![k, v])))
            }
            // `Pick<Record<string, V>, "a" | "b">` is `{ a: V; b: V }`.
            ("Pick", &[picked]) => match self.literal_strings(picked) {
                Some(names) => RecordUtility::Fields(
                    (names.into_iter())
                        .map(|name| ShapeField {
                            name,
                            ty: v,
                            readonly: false,
                            optional: false,
                        })
                        .collect(),
                ),
                None if picked == self.ty.str_ => RecordUtility::Type(record),
                // Reported with the operator's other wrong keys (`utility_keys`).
                None => RecordUtility::Fields(vec![]),
            },
            // `string` without some literals is `string`.
            _ => RecordUtility::Type(record),
        }
    }

    /// `T["k"]` (or `T["a" | "b"]`): the type of field `k` of concrete object type `T` (the
    /// union of the fields' types for several keys), as TypeScript's indexed access.
    pub(crate) fn resolve_indexed(
        &mut self,
        object: &ast::TypeExpr,
        key: &ast::TypeExpr,
        env: &TyEnv,
    ) -> TyId {
        let t = self.resolve_type(object, env);
        let t = self.subst(t, &env.args);
        let k = self.resolve_type(key, env);
        let k = self.subst(k, &env.args);
        if t == self.ty.error || k == self.ty.error {
            return self.ty.error;
        }
        let written = match &object.kind {
            ast::TypeExprKind::Named { path, .. } if path.len() == 1 => Some(path[0].name.clone()),
            _ => None,
        };
        // Of a union of object types (`Event["type"]`): what each of them gives.
        let objects = self.union_members(t).filter(|ms| {
            (ms.iter()).all(|m| matches!(self.ty.kind(*m), TyKind::Adt(..) | TyKind::Dyn(..)))
        });
        let Some(members) = objects else {
            return self.indexed_type(t, k, written, (object.span, key.span));
        };
        let mut tys = vec![];
        for m in members {
            match self.indexed_type(m, k, None, (object.span, key.span)) {
                one if one == self.ty.error => return one,
                one => tys.push(one),
            }
        }
        self.union_of(&tys, false, key.span)
    }

    /// `t[k]`, of one object type, an array or a tuple `t`, which is `written` so.
    fn indexed_type(
        &mut self,
        t: TyId,
        k: TyId,
        written: Option<String>,
        (object_span, key_span): (Span, Span),
    ) -> TyId {
        // `any[K]` is `any`, and `never[K]` is `never`: what a conditional type gives of a type argument
        // it doesn't match, in a body or signature it is open in.
        if self.dynamic(t) == Some(crate::any::Dynamic::Any) || t == self.ty.never {
            return t;
        }
        // `[A, B][1]` (`Parameters<typeof f>[1]`): the element, as in TypeScript.
        if let TyKind::Tuple(elems) = self.ty.kind(t).clone() {
            let at = match self.ty.kind(k) {
                TyKind::Literal(crate::hir::LitValue::Float(_, bits)) => f64::from_bits(*bits),
                TyKind::Literal(crate::hir::LitValue::Int(_, n)) => *n as f64,
                _ => -1.0,
            };
            if at >= 0.0 && at.fract() == 0.0 {
                if let Some(&e) = elems.get(at as usize) {
                    return e;
                }
            }
        }
        if let Some(e) = self.array_rest_key(t, k, key_span) {
            return e;
        }
        if let Some(f) = self.class_member_type(t, k, key_span) {
            return f;
        }
        if let Some(e) = self.element_type(t, k, key_span) {
            return e;
        }
        let op = "an indexed access type";
        // `Events["change"]` of a record with named members (`crate::index_signatures`).
        if let Some((base, _)) = self.record_view(t) {
            let v = self.record_type_args(base).map(|(_, v)| v);
            let reads: Option<Vec<TyId>> = (self.literal_strings(k))
                .filter(|names| !names.is_empty())
                .and_then(|names| {
                    (names.iter())
                        .map(|n| self.record_view_member(t, n).or(v))
                        .collect()
                });
            match (reads.as_deref(), v) {
                (Some([one]), _) => return *one,
                (Some(tys), _) => return self.union_of(tys, false, key_span),
                (None, Some(v)) if k == self.ty.str_ => return v,
                _ => {}
            }
        }
        // A record: a closed one (`Record<"a" | "b", V>`) has those keys as fields; an open
        // one (`Record<string, V>`) gives `V` for any string key.
        let fields = match self.record_type_args(t) {
            Some((rk, rv)) if self.record_key_names(rk).is_none() => {
                // `keyof Record<string, V>` is `string | number`.
                let members = self.union_members(k).unwrap_or_else(|| vec![k]);
                let any_key = members.iter().all(|m| {
                    matches!(
                        self.ty.kind(*m),
                        TyKind::Str | TyKind::Int(_) | TyKind::Float(_)
                    )
                }) || self.literal_strings(k).is_some_and(|ks| !ks.is_empty());
                if any_key && *self.ty.kind(rk) == TyKind::Str {
                    return rv;
                }
                let (shown, key_shown) = (self.display(t), self.display(k));
                self.err(
                    format!("`{shown}[{key_shown}]` is not supported yet (#934)"),
                    key_span,
                );
                return self.ty.error;
            }
            Some(_) => self.relatable_fields(t),
            None => match self.indexed_iface_members(t) {
                Some(members) => Some(members),
                None => self.object_fields(op, t, written, object_span),
            },
        };
        let Some(fields) = fields else {
            return self.ty.error;
        };
        let Some(keys) = self.utility_keys(op, t, &fields, k, key_span) else {
            return self.ty.error;
        };
        let tys: Vec<TyId> = keys
            .iter()
            .filter_map(|k| fields.iter().find(|f| &f.name == k))
            // `{ [K in keyof T]: … }[keyof T]` reads the mapped type as TypeScript does too.
            // An optional field is `F | undefined`, as TypeScript reads it (#930).
            .map(|f| match f.optional {
                false => f.ty,
                true => match *self.ty.kind(f.ty) {
                    TyKind::Option(p, n) => self.ty.option_of(p, n.join(Nothing::Undefined)),
                    _ => self.ty.option_of(f.ty, Nothing::Undefined),
                },
            })
            .collect();
        match tys.as_slice() {
            [one] => *one,
            _ => self.union_of(&tys, false, key_span),
        }
    }

    /// `T[number]` of an array or a tuple `t` (`(typeof KEYS)[number]`): its element type, the
    /// union of a tuple's; `T[0]` of an array is the element type too, and its `T["length"]` a number.
    fn element_type(&mut self, t: TyId, k: TyId, at: Span) -> Option<TyId> {
        let elems = match self.ty.kind(t) {
            TyKind::Array(e) => vec![*e],
            TyKind::Tuple(es) => es.clone(),
            _ => return None,
        };
        let array = matches!(self.ty.kind(t), TyKind::Array(_));
        match self.lit_value(k) {
            Some(LitValue::Str(s)) if array && s == "length" => return Some(self.ty.f64),
            Some(LitValue::Float(..) | LitValue::Int(..)) if array => {}
            None if k == self.ty.f64 => {}
            _ => return None,
        }
        match elems.as_slice() {
            [] => Some(self.ty.never),
            [one] => Some(*one),
            _ => Some(self.union_of(&elems, false, at)),
        }
    }

    /// The fields and getters of interface type `t` (one with methods), as an indexed access
    /// type reads them (`I["k"]`), with `t`'s type arguments substituted.
    pub(crate) fn indexed_iface_members(&mut self, t: TyId) -> Option<Vec<ShapeField>> {
        let TyKind::Dyn(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if self.dynamic(t).is_some() {
            return None;
        }
        let info = self.iface(d)?;
        let mut out: Vec<ShapeField> = (info.fields.iter())
            .map(|f| ShapeField {
                name: f.name.clone(),
                ty: f.declared,
                readonly: f.readonly,
                optional: f.optional,
            })
            .collect();
        let setters: Vec<&str> = (info.methods.iter())
            .filter_map(|m| m.name.strip_prefix("set "))
            .collect();
        out.extend(
            info.methods
                .iter()
                .filter(|m| m.is_getter)
                .map(|m| ShapeField {
                    name: m.name.clone(),
                    ty: m.ret,
                    readonly: !setters.contains(&m.name.as_str()),
                    optional: false,
                }),
        );
        // The implementing type, which member types don't mention, follows the arguments.
        let mut sargs = args;
        sargs.push(self.ty.error);
        for f in &mut out {
            f.ty = self.subst(f.ty, &sargs);
        }
        Some(out)
    }

    /// The public fields of object type `t` (anonymous, a field-only interface, a struct or a
    /// class), with `t`'s type arguments substituted.
    pub(crate) fn object_fields(
        &mut self,
        op: &str,
        t: TyId,
        written: Option<String>,
        span: Span,
    ) -> Option<Vec<ShapeField>> {
        let shown = self.display(t);
        // `Omit<unknown, K>` and the like are `{}`, as in TypeScript (`keyof unknown` is `never`).
        if self.dynamic(t) == Some(crate::any::Dynamic::Unknown) {
            return Some(vec![]);
        }
        match self.ty.kind(t).clone() {
            TyKind::Adt(d, args) if self.adt(d).is_some() => {
                let fields = match self.fields_now(d) {
                    Ok(fields) => fields,
                    Err(cycle) => {
                        let name = match (self.adt(cycle), self.iface(cycle)) {
                            (Some(a), _) => a.name.clone(),
                            (_, Some(i)) => i.name.clone(),
                            _ => shown.clone(),
                        };
                        self.error(
                            Diagnostic::error(
                                format!("`{op}<{shown}>` needs the fields of `{name}` while they are being resolved"),
                                span,
                            )
                            .with_note(format!(
                                "`{name}` refers to itself through a utility type in a field; TypeScript allows this, but Velt doesn't yet: write the fields out"
                            )),
                        );
                        return None;
                    }
                };
                Some(
                    fields
                        .into_iter()
                        .filter(|(_, public)| *public)
                        .map(|(f, _)| ShapeField {
                            ty: self.subst(f.ty, &args),
                            ..f
                        })
                        .collect(),
                )
            }
            TyKind::Param(_) | TyKind::Op(..) if self.defer_param_form() => None,
            TyKind::Param(_) | TyKind::Op(..) => {
                let shown = written.unwrap_or(shown);
                self.error(
                    Diagnostic::error(
                        format!(
                            "`{op}` needs a concrete object type; `{shown}` is a type parameter"
                        ),
                        span,
                    )
                    .with_note("utility types on type parameters are not supported yet (#350)"),
                );
                None
            }
            // (The type of a `...rest`, which is reported at it: `Ctx::reduce_rest`.)
            _ if span == Span::DUMMY => None,
            _ => {
                self.err(
                    format!("`{op}` needs an object type; found `{shown}`"),
                    span,
                );
                None
            }
        }
    }

    /// Object type `d`'s fields as (name, type, readonly, public). While declarations are
    /// shaped, `d` (and what it inherits from) is shaped first, whatever the declaration order;
    /// `Err` names a type whose fields are needed while they are being resolved. A field-only
    /// interface's object type is filled after interfaces are flattened, so until then its
    /// fields come from the interface and the ones it extends (inherited first, as
    /// `collect::field_only` orders them).
    pub(crate) fn fields_now(&mut self, d: DefId) -> Result<Vec<(ShapeField, bool)>, DefId> {
        crate::collect::shapes::ensure_fields(self, d)?;
        let a = self.adt(d).expect("ICE: adt");
        if let Some(&iface) = self.field_only_of.get(&d) {
            if a.fields.is_empty() {
                return Ok(self.iface_fields_now(iface, &[], &mut vec![]));
            }
        }
        Ok(a.fields
            .iter()
            .map(|f| {
                let hidden = f.private_to.is_some() || self.protected_field(d, &f.name).is_some();
                (shape_field(f), !hidden)
            })
            .collect())
    }

    /// Adds to `fields`, the public ones of class instance type `t`, its `protected` ones in their
    /// places: a copy has them, as in JavaScript.
    pub(crate) fn add_protected_fields(&mut self, t: TyId, fields: &mut Vec<ShapeField>) {
        let Some((d, args)) = self.class_of(t) else {
            return;
        };
        let all = self.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
        let mut at = 0;
        for f in &all {
            if self.protected_field(d, &f.name).is_some() {
                let ty = self.subst(f.ty, &args);
                fields.insert(
                    at,
                    ShapeField {
                        ty,
                        ..shape_field(f)
                    },
                );
            }
            at += usize::from(fields.get(at).is_some_and(|x| x.name == f.name));
        }
    }

    /// Interface `iface`'s fields with `args` substituted, inherited ones first, before
    /// inheritance is flattened (the interfaces are shaped: `ensure_fields`).
    fn iface_fields_now(
        &mut self,
        iface: DefId,
        args: &[TyId],
        stack: &mut Vec<DefId>,
    ) -> Vec<(ShapeField, bool)> {
        let Some(i) = self.iface(iface).filter(|_| !stack.contains(&iface)) else {
            return vec![]; // a cycle is reported by `collect::iface_extends`
        };
        let declared = i.decl.get().map_or(0, |d| d.fields.len());
        let parents = i.parents.clone();
        let own: Vec<ShapeField> = i.fields.iter().take(declared).map(shape_field).collect();
        stack.push(iface);
        let mut out = vec![];
        for p in parents {
            let pargs: Vec<TyId> = p.args.iter().map(|t| self.subst(*t, args)).collect();
            for f in self.iface_fields_now(p.iface, &pargs, stack) {
                if !out
                    .iter()
                    .any(|g: &(ShapeField, bool)| g.0.name == f.0.name)
                {
                    out.push(f);
                }
            }
        }
        stack.pop();
        for f in own {
            let ty = self.subst(f.ty, args);
            out.retain(|g| g.0.name != f.name);
            out.push((ShapeField { ty, ..f }, true));
        }
        out
    }

    /// The field names `k` lists for `Pick` / `Omit` (a string literal type or a union of them).
    /// In `Pick` each must be a field of `t`; `Omit` accepts other names, as TypeScript does
    /// (`Omit<P, "children">` in an alias used on types without `children`), with a warning.
    fn utility_keys(
        &mut self,
        op: &str,
        t: TyId,
        fields: &[ShapeField],
        k: TyId,
        span: Span,
    ) -> Option<Vec<String>> {
        // `never` lists no names (`Omit<T, never>` is `T`).
        if k == self.ty.never {
            return Some(vec![]);
        }
        let members = self.union_members(k).unwrap_or_else(|| vec![k]);
        let keys: Option<Vec<String>> = members
            .iter()
            .map(|m| match self.ty.kind(*m) {
                TyKind::Literal(LitValue::Str(s)) => Some(s.clone()),
                // A number names the property it spells (`T[1]` is `T["1"]`).
                TyKind::Literal(LitValue::Int(_, i)) => Some(i.to_string()),
                TyKind::Literal(LitValue::Float(_, bits)) => {
                    Some(crate::type_level::js_number(f64::from_bits(*bits)))
                }
                _ => None,
            })
            .collect();
        let Some(keys) = keys else {
            let shown = self.display(k);
            self.error(
                Diagnostic::error(
                    format!(
                        "`{op}` takes the field names as a string literal type; found `{shown}`"
                    ),
                    span,
                )
                .with_note("write them like `\"id\" | \"email\"`"),
            );
            return None;
        };
        let names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
        let mut ok = true;
        // Nothing to omit from an `unknown`, and no mistake to warn about: `keyof unknown` is
        // `never`, and a generic alias reaches this with any key.
        let unknown = self.dynamic(t) == Some(crate::any::Dynamic::Unknown);
        for key in &keys {
            // Nor in the type of a `...rest` (`FnCx::parameter_rest`, which is written nowhere).
            if names.contains(key) || ((unknown || span == Span::DUMMY) && op == "Omit") {
                continue;
            }
            let shown = self.display(t);
            let mut d = Diagnostic::error(
                format!("`{shown}` has no field `{key}` ({})", in_op(op)),
                span,
            );
            if op == "Omit" {
                d.severity = velt_common::Severity::Warning;
                d = d.with_note("there is nothing to omit; TypeScript accepts this too");
            } else {
                ok = false;
            }
            if let Some(s) = crate::suggest::closest(key, &names) {
                d = d.with_note(format!("did you mean `{s}`?"));
            }
            self.error(d);
        }
        ok.then_some(keys)
    }
}

impl Ctx<'_> {
    /// The type of the `private` field (not a `#name`) or the getter of class type `t` that key
    /// type `k` names: an indexed access type reaches those too, as in TypeScript. A `#name` only
    /// where the key, at `at`, is the field's own name: the parser's, for a setter's parameter
    /// (velt_syntax `setter_types`).
    fn class_member_type(&mut self, t: TyId, k: TyId, at: Span) -> Option<TyId> {
        let TyKind::Literal(LitValue::Str(name)) = self.ty.kind(k).clone() else {
            return None;
        };
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        self.class_of(t)?;
        let fields = self.fields_now(d).ok()?;
        if name.starts_with(ast::PRIVATE_NAME_PREFIX) {
            let mut own = self.adt(d)?.fields.iter();
            own.find(|f| f.name == name && f.span == at)?;
        }
        let private = (fields.into_iter()).find(|(f, public)| !public && f.name == name);
        let Some((f, _)) = private else {
            let found = crate::collect::lookup_method(self, d, &args, &name)?;
            let get = self.fn_info(found.def());
            let ret = Some(get.ret).filter(|r| get.is_getter && *r != self.ty.error)?;
            return Some(self.subst(ret, &found.owner_args()));
        };
        let ty = self.subst(f.ty, &args);
        Some(match f.optional {
            true => self.ty.option_of(ty, crate::hir::Nothing::Undefined),
            false => ty,
        })
    }
}

/// Where a key is used, for messages: "in `Pick`", "in an indexed access type".
fn in_op(op: &str) -> String {
    match op.starts_with(char::is_uppercase) {
        true => format!("in `{op}`"),
        false => format!("in {op}"),
    }
}
